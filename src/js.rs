//! JavaScript semantics the reference implementation relies on implicitly: number
//! formatting and parsing, whitespace, JSON string quoting and locale comparison.
//!
//! The reference is TypeScript, so `String(n)`, `Number(s)`, `trim()` and friends leak
//! into observable output. Everything here reproduces the ECMAScript behaviour.

use std::cmp::Ordering;

/// Deepest expression or value nesting the crate will recurse into. Deeper input is
/// replaced by `null` so that no input can overflow the stack.
pub const MAX_DEPTH: usize = 200;

/// ECMAScript `WhiteSpace` plus `LineTerminator`: what `trim()` and regex `\s` match.
pub fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// `String.prototype.trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_whitespace)
}

/// `String.prototype.trimEnd`.
pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_whitespace)
}

/// `String.prototype.trimStart`.
pub fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_whitespace)
}

/// Regex `\w`.
pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Regex `\w` on a byte.
pub fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `Number::toString(10)`: `1e21` → `"1e+21"`, `0.1` → `"0.1"`, `-0` → `"0"`.
pub fn number_to_string(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if v < 0.0 {
        return format!("-{}", number_to_string(-v));
    }
    // `{:e}` prints the shortest digits that round-trip, as ECMAScript requires.
    let sci = format!("{v:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    let exp: i32 = exp.parse().unwrap_or(0);
    let k = digits.len() as i32;
    let n = exp + 1;
    if k <= n && n <= 21 {
        return format!("{digits}{}", "0".repeat((n - k) as usize));
    }
    if 0 < n && n <= 21 {
        return format!("{}.{}", &digits[..n as usize], &digits[n as usize..]);
    }
    if -6 < n && n <= 0 {
        return format!("0.{}{digits}", "0".repeat((-n) as usize));
    }
    let e = n - 1;
    let sign = if e < 0 { '-' } else { '+' };
    if k == 1 {
        format!("{digits}e{sign}{}", e.abs())
    } else {
        format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], e.abs())
    }
}

/// `Number(string)`: whitespace is trimmed, `""` is 0, anything malformed is NaN.
pub fn string_to_number(s: &str) -> f64 {
    let t = trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let bytes = t.as_bytes();
    if bytes.len() > 2 && bytes[0] == b'0' {
        let radix = match bytes[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if radix != 0 {
            let mut value = 0f64;
            for &b in &bytes[2..] {
                match (b as char).to_digit(radix) {
                    Some(d) => value = value * radix as f64 + d as f64,
                    None => return f64::NAN,
                }
            }
            return value;
        }
    }
    let (sign, rest) = match bytes[0] {
        b'+' => (1.0, &t[1..]),
        b'-' => (-1.0, &t[1..]),
        _ => (1.0, t),
    };
    if rest == "Infinity" {
        return sign * f64::INFINITY;
    }
    if !is_decimal_literal(rest) {
        return f64::NAN;
    }
    // Rust rejects a bare trailing dot before an exponent ("1.e5"); pad it.
    let normalized = if let Some(pos) = rest.find('.') {
        let after = rest.as_bytes().get(pos + 1).copied();
        let mut out = String::with_capacity(rest.len() + 2);
        if pos == 0 {
            out.push('0');
        }
        out.push_str(&rest[..=pos]);
        if !matches!(after, Some(b'0'..=b'9')) {
            out.push('0');
        }
        out.push_str(&rest[pos + 1..]);
        out
    } else {
        rest.to_owned()
    };
    sign * normalized.parse::<f64>().unwrap_or(f64::NAN)
}

/// `digits [. digits] [e[+-]digits]` with at least one mantissa digit.
fn is_decimal_literal(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    let mut mantissa = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        mantissa += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            mantissa += 1;
        }
    }
    if mantissa == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    i == b.len()
}

/// `JSON.stringify(string)`.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `JSON.parse` of one string literal, quotes included. `None` where JavaScript throws.
///
/// A lone surrogate escape (`"\ud83d"`) is valid in JavaScript and has no Rust `String`
/// equivalent; it becomes U+FFFD.
pub fn parse_json_string(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    let mut pending_high: Option<u16> = None;
    let flush = |out: &mut String, pending: &mut Option<u16>| {
        if pending.take().is_some() {
            out.push('\u{FFFD}');
        }
    };
    while let Some(c) = chars.next() {
        if c == '"' || (c as u32) < 0x20 {
            return None;
        }
        if c != '\\' {
            flush(&mut out, &mut pending_high);
            out.push(c);
            continue;
        }
        let esc = chars.next()?;
        if esc == 'u' {
            let mut unit = 0u16;
            for _ in 0..4 {
                unit = unit * 16 + chars.next()?.to_digit(16)? as u16;
            }
            match unit {
                0xD800..=0xDBFF => {
                    flush(&mut out, &mut pending_high);
                    pending_high = Some(unit);
                }
                0xDC00..=0xDFFF => match pending_high.take() {
                    Some(high) => {
                        let cp = 0x10000 + (((high as u32) - 0xD800) << 10) + ((unit as u32) - 0xDC00);
                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    }
                    None => out.push('\u{FFFD}'),
                },
                _ => {
                    flush(&mut out, &mut pending_high);
                    out.push(char::from_u32(unit as u32).unwrap_or('\u{FFFD}'));
                }
            }
            continue;
        }
        flush(&mut out, &mut pending_high);
        out.push(match esc {
            '"' => '"',
            '\\' => '\\',
            '/' => '/',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            _ => return None,
        });
    }
    flush(&mut out, &mut pending_high);
    Some(out)
}

/// A canonical array index (`"0"`, `"17"`): the keys JavaScript objects list first, in
/// numeric order.
pub fn array_index(key: &str) -> Option<u32> {
    let b = key.as_bytes();
    if b.is_empty() || b.len() > 10 || (b.len() > 1 && b[0] == b'0') || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n: u64 = key.parse().ok()?;
    (n <= 4_294_967_294).then_some(n as u32)
}

/// Names every JavaScript object inherits from `Object.prototype`. The reference tests
/// membership with `in` on plain objects, so these names leak into its behaviour.
pub const OBJECT_PROTOTYPE_KEYS: [&str; 12] = [
    "constructor",
    "__defineGetter__",
    "__defineSetter__",
    "hasOwnProperty",
    "__lookupGetter__",
    "__lookupSetter__",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toString",
    "valueOf",
    "__proto__",
    "toLocaleString",
];

/// `Math.round`: halves round towards positive infinity.
pub fn math_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// `Math.pow(10, d)`, exact for the integer exponents `@Round` is used with.
pub fn pow10(d: f64) -> f64 {
    if d.fract() == 0.0 && d.abs() <= 22.0 {
        let mut p = 1f64;
        for _ in 0..d.abs() as u32 {
            p *= 10.0;
        }
        return if d < 0.0 { 1.0 / p } else { p };
    }
    10f64.powf(d)
}

// Primary collation order of printable ASCII in ICU's root locale, which
// `String.prototype.localeCompare` uses for English: whitespace, punctuation, symbols,
// digits, then letters with case ignored.
const ASCII_COLLATION: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789";

fn primary_weight(c: char) -> (u32, u32) {
    if c == ' ' {
        return (0, 0);
    }
    if c.is_ascii_alphabetic() {
        return (2, c.to_ascii_lowercase() as u32);
    }
    if let Some(pos) = ASCII_COLLATION.find(c).filter(|_| c.is_ascii()) {
        return (1, pos as u32);
    }
    (3, c as u32)
}

/// `a.localeCompare(b)` for the default English collation.
///
/// Exact for printable ASCII. Other characters compare by code point after all ASCII,
/// which differs from ICU (accents, non-Latin scripts).
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    let visible = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<Vec<char>>();
    let (ca, cb) = (visible(a), visible(b));
    let primary = ca.iter().map(|c| primary_weight(*c)).cmp(cb.iter().map(|c| primary_weight(*c)));
    if primary != Ordering::Equal {
        return primary;
    }
    // Tertiary level: lowercase sorts before uppercase at the first case difference.
    for (x, y) in ca.iter().zip(cb.iter()) {
        if x != y {
            return x.is_ascii_uppercase().cmp(&y.is_ascii_uppercase()).then(x.cmp(y));
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_like_javascript() {
        for (v, s) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (-1.5, "-1.5"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (1e-7, "1e-7"),
            (0.000001, "0.000001"),
            (123456.789, "123456.789"),
            (1.5e-10, "1.5e-10"),
            (0.1 + 0.2, "0.30000000000000004"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            assert_eq!(number_to_string(v), s);
        }
    }

    #[test]
    fn strings_parse_like_number() {
        assert_eq!(string_to_number(" 12 "), 12.0);
        assert_eq!(string_to_number(""), 0.0);
        assert_eq!(string_to_number("0x1F"), 31.0);
        assert_eq!(string_to_number("1."), 1.0);
        assert_eq!(string_to_number(".5"), 0.5);
        assert_eq!(string_to_number("-1e3"), -1000.0);
        assert!(string_to_number("12px").is_nan());
        assert!(string_to_number("inf").is_nan());
        assert!(string_to_number("1e").is_nan());
        assert_eq!(string_to_number("-Infinity"), f64::NEG_INFINITY);
    }
}
