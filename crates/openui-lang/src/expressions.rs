//! Pratt (operator precedence) expression parser.

use crate::ast::AstNode;
use crate::builtins::is_builtin;
use crate::js::{self, MAX_DEPTH};
use crate::lexer::{Token, TokenKind};

const PREC_TERNARY: u8 = 1;
const PREC_OR: u8 = 2;
const PREC_AND: u8 = 3;
const PREC_EQ: u8 = 4;
const PREC_CMP: u8 = 5;
const PREC_ADD: u8 = 6;
const PREC_MUL: u8 = 7;
const PREC_UNARY: u8 = 8;
const PREC_MEMBER: u8 = 9;

/// A node and the height of its tree.
type Parsed = (AstNode, usize);

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    recursion: usize,
}

const EOF: TokenKind = TokenKind::Eof;

/// A node over the depth limit is replaced by `null`.
fn capped(node: AstNode, depth: usize) -> Parsed {
    if depth > MAX_DEPTH { (AstNode::Null, 1) } else { (node, depth) }
}

fn infix_prec(kind: &TokenKind) -> u8 {
    use TokenKind as K;
    match kind {
        K::Question => PREC_TERNARY,
        K::Or => PREC_OR,
        K::And => PREC_AND,
        K::EqEq | K::NotEq => PREC_EQ,
        K::Greater | K::Less | K::GreaterEq | K::LessEq => PREC_CMP,
        K::Plus | K::Minus => PREC_ADD,
        K::Star | K::Slash | K::Percent => PREC_MUL,
        K::Dot | K::LBrack => PREC_MEMBER,
        _ => 0,
    }
}

impl<'a> Parser<'a> {
    fn cur(&self) -> &'a TokenKind {
        self.tokens.get(self.pos).map_or(&EOF, |t| &t.kind)
    }

    fn next_is_lparen(&self) -> bool {
        matches!(self.tokens.get(self.pos + 1), Some(Token { kind: TokenKind::LParen, .. }))
    }

    fn adv(&mut self) {
        self.pos += 1;
    }

    fn eat(&mut self, kind: &TokenKind) {
        if self.cur() == kind {
            self.pos += 1;
        }
    }

    fn parse_expr(&mut self, min_prec: u8) -> Parsed {
        if self.recursion >= MAX_DEPTH {
            self.adv();
            return (AstNode::Null, 1);
        }
        self.recursion += 1;
        let mut left = self.parse_prefix();
        while infix_prec(self.cur()) > min_prec {
            left = self.parse_infix(left);
        }
        self.recursion -= 1;
        left
    }

    fn parse_prefix(&mut self) -> Parsed {
        use TokenKind as K;
        match self.cur() {
            K::Str(v) => {
                self.adv();
                (AstNode::Str(v.clone()), 1)
            }
            K::Num(v) => {
                self.adv();
                (AstNode::Num(*v), 1)
            }
            K::True => {
                self.adv();
                (AstNode::Bool(true), 1)
            }
            K::False => {
                self.adv();
                (AstNode::Bool(false), 1)
            }
            K::Null => {
                self.adv();
                (AstNode::Null, 1)
            }
            K::LBrack => {
                self.adv();
                let (els, depth) = self.parse_list(&K::RBrack);
                capped(AstNode::Arr(els), depth + 1)
            }
            K::LBrace => self.parse_obj(),
            K::StateVar(name) => {
                self.adv();
                if *self.cur() == K::Equals {
                    self.adv();
                    let (value, depth) = self.parse_expr(0);
                    return capped(AstNode::Assign { target: name.clone(), value: Box::new(value) }, depth + 1);
                }
                (AstNode::StateRef(name.clone()), 1)
            }
            K::Type(name) => {
                // Built-ins need the @ prefix; only Action is exempt.
                if self.next_is_lparen() && (!is_builtin(name) || name == "Action") {
                    return self.parse_comp(name, false);
                }
                self.adv();
                (AstNode::Ref(name.clone()), 1)
            }
            K::BuiltinCall(name) => {
                if self.next_is_lparen() {
                    return self.parse_comp(name, !is_builtin(name));
                }
                self.adv();
                (AstNode::Ref(name.clone()), 1)
            }
            K::Ident(name) => {
                self.adv();
                (AstNode::Ref(name.clone()), 1)
            }
            K::Not => {
                self.adv();
                let (operand, depth) = self.parse_expr(PREC_UNARY);
                capped(AstNode::UnaryOp { op: "!".into(), operand: Box::new(operand) }, depth + 1)
            }
            K::Minus => {
                self.adv();
                let (operand, depth) = self.parse_expr(PREC_UNARY);
                capped(AstNode::UnaryOp { op: "-".into(), operand: Box::new(operand) }, depth + 1)
            }
            K::LParen => {
                self.adv();
                let inner = self.parse_expr(0);
                self.eat(&K::RParen);
                inner
            }
            _ => {
                self.adv();
                (AstNode::Null, 1)
            }
        }
    }

    /// A member name or object key: identifiers, strings and numbers as written, `$x`
    /// without its `$`, anything else `?`.
    fn parse_key(&mut self) -> String {
        use TokenKind as K;
        let key = match self.cur() {
            K::Ident(v) | K::Type(v) | K::Str(v) => v.clone(),
            K::Num(v) => js::number_to_string(*v),
            K::StateVar(v) => v.strip_prefix('$').unwrap_or(v).to_owned(),
            _ => "?".to_owned(),
        };
        self.adv();
        key
    }

    fn parse_infix(&mut self, (left, left_depth): Parsed) -> Parsed {
        use TokenKind as K;
        let binary = |kind: &K| -> Option<(&'static str, u8)> {
            Some(match kind {
                K::Plus => ("+", PREC_ADD),
                K::Minus => ("-", PREC_ADD),
                K::Star => ("*", PREC_MUL),
                K::Slash => ("/", PREC_MUL),
                K::Percent => ("%", PREC_MUL),
                K::EqEq => ("==", PREC_EQ),
                K::NotEq => ("!=", PREC_EQ),
                K::Greater => (">", PREC_CMP),
                K::Less => ("<", PREC_CMP),
                K::GreaterEq => (">=", PREC_CMP),
                K::LessEq => ("<=", PREC_CMP),
                K::And => ("&&", PREC_AND),
                K::Or => ("||", PREC_OR),
                _ => return None,
            })
        };
        let kind = self.cur();
        if let Some((op, prec)) = binary(kind) {
            self.adv();
            let (right, right_depth) = self.parse_expr(prec);
            return capped(
                AstNode::BinOp { op: op.into(), left: Box::new(left), right: Box::new(right) },
                left_depth.max(right_depth) + 1,
            );
        }
        match kind {
            K::Question => {
                self.adv();
                let (then, then_depth) = self.parse_expr(0);
                self.eat(&K::Colon);
                let (els, else_depth) = self.parse_expr(0);
                capped(
                    AstNode::Ternary { cond: Box::new(left), then: Box::new(then), els: Box::new(els) },
                    left_depth.max(then_depth).max(else_depth) + 1,
                )
            }
            K::Dot => {
                self.adv();
                let field = self.parse_key();
                capped(AstNode::Member { obj: Box::new(left), field }, left_depth + 1)
            }
            K::LBrack => {
                self.adv();
                let (index, index_depth) = self.parse_expr(0);
                self.eat(&K::RBrack);
                capped(AstNode::Index { obj: Box::new(left), index: Box::new(index) }, left_depth.max(index_depth) + 1)
            }
            _ => (left, left_depth),
        }
    }

    /// Comma-separated expressions up to `close`. Commas are optional.
    fn parse_list(&mut self, close: &TokenKind) -> (Vec<AstNode>, usize) {
        let mut items = Vec::new();
        let mut depth = 0;
        while self.cur() != close && *self.cur() != EOF {
            let (item, item_depth) = self.parse_expr(0);
            items.push(item);
            depth = depth.max(item_depth);
            if *self.cur() == TokenKind::Comma {
                self.adv();
            }
        }
        self.eat(close);
        (items, depth)
    }

    fn parse_comp(&mut self, name: &str, is_fn: bool) -> Parsed {
        self.adv();
        self.eat(&TokenKind::LParen);
        let (args, depth) = self.parse_list(&TokenKind::RParen);
        let node = AstNode::Comp { name: name.to_owned(), args, mapped_props: None, is_fn, component_id: None };
        capped(node, depth + 1)
    }

    fn parse_obj(&mut self) -> Parsed {
        use TokenKind as K;
        self.adv();
        let mut entries = Vec::new();
        let mut depth = 0;
        while *self.cur() != K::RBrace && *self.cur() != EOF {
            let key = self.parse_key();
            self.eat(&K::Colon);
            let (value, value_depth) = self.parse_expr(0);
            entries.push((key, value));
            depth = depth.max(value_depth);
            if *self.cur() == K::Comma {
                self.adv();
            }
        }
        self.eat(&K::RBrace);
        capped(AstNode::Obj(entries), depth + 1)
    }
}

/// Parse one expression from a statement's tokens. Never fails: an unexpected token is
/// `null`, and tokens after the first complete expression are ignored.
///
/// Nesting deeper than [`MAX_DEPTH`] is replaced by `null`.
pub fn parse_expression(tokens: &[Token]) -> AstNode {
    Parser { tokens, pos: 0, recursion: 0 }.parse_expr(0).0
}
