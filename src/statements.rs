//! Statement splitter: the token stream to `name = expression` statements.

use crate::lexer::{Token, TokenKind};

/// What kind of token named a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdKind {
    Ident,
    Type,
    StateVar,
}

/// One statement before its expression is parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct RawStmt {
    pub id: String,
    pub id_kind: IdKind,
    /// The expression's tokens.
    pub tokens: Vec<Token>,
    /// Byte offset of the identifier.
    pub start: usize,
    /// Byte offset of the newline (or end of input) closing the statement.
    pub end: usize,
}

/// Close unterminated strings and brackets so partial (streaming) input parses.
/// Returns the closed text and whether anything had to be closed.
pub fn auto_close(input: &str) -> (String, bool) {
    let mut stack: Vec<char> = Vec::new();
    let mut in_str: Option<char> = None;
    let mut esc = false;

    for c in input.chars() {
        if esc {
            esc = false;
            continue;
        }
        if c == '\\' && in_str.is_some() {
            esc = true;
            continue;
        }
        if let Some(q) = in_str {
            if c == q {
                in_str = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => in_str = Some(c),
            '(' | '[' | '{' => stack.push(c),
            ')' if stack.last() == Some(&'(') => {
                stack.pop();
            }
            ']' if stack.last() == Some(&'[') => {
                stack.pop();
            }
            '}' if stack.last() == Some(&'{') => {
                stack.pop();
            }
            _ => {}
        }
    }

    if in_str.is_none() && stack.is_empty() {
        return (input.to_owned(), false);
    }
    let mut out = input.to_owned();
    if let Some(q) = in_str {
        if esc {
            out.push('\\');
        }
        out.push(q);
    }
    for open in stack.iter().rev() {
        out.push(match open {
            '(' => ')',
            '[' => ']',
            _ => '}',
        });
    }
    (out, true)
}

/// Split tokens into statements. A statement ends at a newline outside brackets, unless
/// a ternary continues on the next line. Lines that are not `name = ...` are skipped.
pub fn split(tokens: &[Token]) -> Vec<RawStmt> {
    use TokenKind as K;
    let mut stmts = Vec::new();
    let mut pos = 0;
    let is_end = |t: &Token| matches!(t.kind, K::Newline | K::Eof);

    while pos < tokens.len() {
        while pos < tokens.len() && tokens[pos].kind == K::Newline {
            pos += 1;
        }
        if pos >= tokens.len() || tokens[pos].kind == K::Eof {
            break;
        }

        let tok = &tokens[pos];
        let (id, id_kind) = match &tok.kind {
            K::Ident(v) => (v.clone(), IdKind::Ident),
            K::Type(v) => (v.clone(), IdKind::Type),
            K::StateVar(v) => (v.clone(), IdKind::StateVar),
            _ => {
                while pos < tokens.len() && !is_end(&tokens[pos]) {
                    pos += 1;
                }
                continue;
            }
        };
        pos += 1;

        if pos >= tokens.len() || tokens[pos].kind != K::Equals {
            while pos < tokens.len() && !is_end(&tokens[pos]) {
                pos += 1;
            }
            continue;
        }
        pos += 1;

        let mut expr: Vec<Token> = Vec::new();
        let mut depth = 0usize;
        let mut ternary_depth = 0usize;
        while pos < tokens.len() && tokens[pos].kind != K::Eof {
            let kind = &tokens[pos].kind;
            if *kind == K::Newline && depth == 0 && ternary_depth == 0 {
                // A ternary may continue on the next line with `?` (or `:`).
                let mut peek = pos + 1;
                while peek < tokens.len() && tokens[peek].kind == K::Newline {
                    peek += 1;
                }
                if peek < tokens.len() && tokens[peek].kind == K::Question {
                    pos += 1;
                    continue;
                }
                break;
            }
            match kind {
                K::Newline => {
                    pos += 1;
                    continue;
                }
                K::LParen | K::LBrack | K::LBrace => depth += 1,
                K::RParen | K::RBrack | K::RBrace if depth > 0 => depth -= 1,
                K::Question if depth == 0 => ternary_depth += 1,
                K::Colon if depth == 0 && ternary_depth > 0 => ternary_depth -= 1,
                _ => {}
            }
            expr.push(tokens[pos].clone());
            pos += 1;
        }

        if !expr.is_empty() {
            let end = tokens.get(pos).map_or(tok.start, |t| t.start);
            stmts.push(RawStmt { id, id_kind, tokens: expr, start: tok.start, end });
        }
    }

    stmts
}
