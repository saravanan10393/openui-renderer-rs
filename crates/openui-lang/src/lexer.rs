//! Lexer: source text to a flat token list.

use crate::js;

/// A token's kind and payload.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Newline,
    LParen,
    RParen,
    LBrack,
    RBrack,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Equals,
    EqEq,
    Not,
    NotEq,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    And,
    Or,
    Dot,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Str(String),
    Num(f64),
    True,
    False,
    Null,
    /// A lowercase-initial identifier: a reference.
    Ident(String),
    /// An uppercase-initial identifier: a component name.
    Type(String),
    /// `$name`, including the `$`.
    StateVar(String),
    /// `@name`, without the `@`.
    BuiltinCall(String),
    Eof,
}

/// One token and the byte offset it starts at.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

/// Tokenize source text. Never fails: unknown characters are skipped and an unterminated
/// string runs to the end of the input.
pub fn tokenize(src: &str) -> Vec<Token> {
    use TokenKind as K;
    let b = src.as_bytes();
    let n = b.len();
    let mut tokens: Vec<Token> = Vec::new();
    let mut i = 0;
    let at = |i: usize| b.get(i).copied().unwrap_or(0);

    while i < n {
        while i < n && matches!(b[i], b' ' | b'\t' | b'\r') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let c = b[i];
        let start = i;
        let pair = at(i + 1);
        let simple = match c {
            b'\n' => Some((K::Newline, 1)),
            b'(' => Some((K::LParen, 1)),
            b')' => Some((K::RParen, 1)),
            b'[' => Some((K::LBrack, 1)),
            b']' => Some((K::RBrack, 1)),
            b'{' => Some((K::LBrace, 1)),
            b'}' => Some((K::RBrace, 1)),
            b',' => Some((K::Comma, 1)),
            b':' => Some((K::Colon, 1)),
            b'=' if pair == b'=' => Some((K::EqEq, 2)),
            b'=' => Some((K::Equals, 1)),
            b'!' if pair == b'=' => Some((K::NotEq, 2)),
            b'!' => Some((K::Not, 1)),
            b'>' if pair == b'=' => Some((K::GreaterEq, 2)),
            b'>' => Some((K::Greater, 1)),
            b'<' if pair == b'=' => Some((K::LessEq, 2)),
            b'<' => Some((K::Less, 1)),
            // A single & or | is accepted as the logical operator.
            b'&' => Some((K::And, if pair == b'&' { 2 } else { 1 })),
            b'|' => Some((K::Or, if pair == b'|' { 2 } else { 1 })),
            b'.' => Some((K::Dot, 1)),
            b'?' => Some((K::Question, 1)),
            b'+' => Some((K::Plus, 1)),
            b'*' => Some((K::Star, 1)),
            b'%' => Some((K::Percent, 1)),
            _ => None,
        };
        if let Some((kind, len)) = simple {
            tokens.push(Token { kind, start });
            i += len;
            continue;
        }

        if c == b'#' || (c == b'/' && pair == b'/') {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' {
            tokens.push(Token { kind: K::Slash, start });
            i += 1;
            continue;
        }

        if c == b'"' {
            i += 1;
            let mut closed = false;
            while i < n {
                if b[i] == b'\\' {
                    i += 2;
                } else if b[i] == b'"' {
                    i += 1;
                    closed = true;
                    break;
                } else {
                    i += 1;
                }
            }
            i = i.min(n);
            let raw = &src[start..i];
            // An unterminated string (streaming) is parsed as if it ended here.
            let parsed = if closed { js::parse_json_string(raw) } else { js::parse_json_string(&format!("{raw}\"")) };
            let value = parsed.unwrap_or_else(|| {
                let stripped = raw.strip_prefix('"').unwrap_or(raw);
                stripped.strip_suffix('"').unwrap_or(stripped).to_owned()
            });
            tokens.push(Token { kind: K::Str(value), start });
            continue;
        }

        if c == b'\'' {
            i += 1;
            let mut out: Vec<u8> = Vec::new();
            while i < n {
                if b[i] == b'\\' {
                    i += 1;
                    if i < n {
                        out.push(match b[i] {
                            b'n' => b'\n',
                            b't' => b'\t',
                            other => other,
                        });
                        i += 1;
                    }
                } else if b[i] == b'\'' {
                    i += 1;
                    break;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            tokens.push(Token { kind: K::Str(String::from_utf8_lossy(&out).into_owned()), start });
            continue;
        }

        if c == b'-' {
            let after_value = matches!(
                tokens.last().map(|t| &t.kind),
                Some(
                    K::Num(_)
                        | K::Str(_)
                        | K::Ident(_)
                        | K::Type(_)
                        | K::RParen
                        | K::RBrack
                        | K::True
                        | K::False
                        | K::Null
                        | K::StateVar(_)
                        | K::BuiltinCall(_)
                )
            );
            if after_value || !pair.is_ascii_digit() {
                tokens.push(Token { kind: K::Minus, start });
                i += 1;
                continue;
            }
        }

        if c.is_ascii_digit() || (c == b'-' && pair.is_ascii_digit()) {
            if b[i] == b'-' {
                i += 1;
            }
            while i < n && b[i].is_ascii_digit() {
                i += 1;
            }
            if i < n && b[i] == b'.' && at(i + 1).is_ascii_digit() {
                i += 1;
                while i < n && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < n && (b[i] == b'e' || b[i] == b'E') {
                i += 1;
                if i < n && (b[i] == b'+' || b[i] == b'-') {
                    i += 1;
                }
                while i < n && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            tokens.push(Token { kind: K::Num(js::string_to_number(&src[start..i])), start });
            continue;
        }

        if c == b'$' && is_ident_start(pair) {
            i += 1;
            while i < n && js::is_word_byte(b[i]) {
                i += 1;
            }
            tokens.push(Token { kind: K::StateVar(src[start..i].to_owned()), start });
            continue;
        }

        if is_ident_start(c) {
            while i < n && js::is_word_byte(b[i]) {
                i += 1;
            }
            let word = &src[start..i];
            let kind = match word {
                "true" => K::True,
                "false" => K::False,
                "null" => K::Null,
                _ if c.is_ascii_uppercase() => K::Type(word.to_owned()),
                _ => K::Ident(word.to_owned()),
            };
            tokens.push(Token { kind, start });
            continue;
        }

        if c == b'@' && is_ident_start(pair) {
            i += 1;
            let name_start = i;
            while i < n && js::is_word_byte(b[i]) {
                i += 1;
            }
            tokens.push(Token { kind: K::BuiltinCall(src[name_start..i].to_owned()), start });
            continue;
        }

        i += 1;
    }

    tokens.push(Token { kind: K::Eof, start: n });
    tokens
}
