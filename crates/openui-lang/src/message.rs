//! The OpenUI message protocol: marker lines around a stored response, e.g.
//! `]]>openui:content?library=x`, `]]>openui:context`, `]]>openui:end`.

use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};

use crate::value::{JsMap, Value, json_stringify};

const PREFIX: &str = "]]>openui:";
const CONTENT_MARKER: &str = "]]>openui:content";

/// A stored message split into its parts.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedMessage {
    /// Body of the last `content` section, or the whole text when there is none.
    pub content: String,
    /// Body of the `context` section: parsed JSON, else the raw text as a JSON string.
    /// `Null` when absent.
    pub context: serde_json::Value,
    /// Attributes of the winning `content` marker.
    pub attributes: JsMap<String>,
    /// An `end` line follows the winning `content` section.
    pub end: bool,
}

impl Serialize for ParsedMessage {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let attributes: serde_json::Map<String, serde_json::Value> =
            self.attributes.iter().map(|(k, v)| (k.to_owned(), serde_json::Value::String(v.clone()))).collect();
        let mut map = s.serialize_map(Some(4))?;
        map.serialize_entry("content", &self.content)?;
        map.serialize_entry("context", &self.context)?;
        map.serialize_entry("attributes", &attributes)?;
        map.serialize_entry("end", &self.end)?;
        map.end()
    }
}

/// What to write with [`build_message`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BuildMessageInput<'a> {
    pub content: &'a str,
    /// Written as is when a string, else as JSON. Omitted when `None` or null.
    pub context: Option<&'a serde_json::Value>,
    pub attributes: &'a [(&'a str, &'a str)],
    pub end: bool,
}

/// The bytes `URLSearchParams` writes.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(char::from(b)),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `decodeURIComponent`; `None` where it throws.
fn decode_uri_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let hex = |at: usize| -> Option<u8> {
        if b.get(at) != Some(&b'%') {
            return None;
        }
        let digit = |c: &u8| char::from(*c).to_digit(16);
        Some((digit(b.get(at + 1)?)? * 16 + digit(b.get(at + 2)?)?) as u8)
    };
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'%' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let first = hex(i)?;
        i += 3;
        let len = match first {
            0x00..=0x7F => 1,
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => return None,
        };
        let mut seq = vec![first];
        for _ in 1..len {
            seq.push(hex(i)?);
            i += 3;
        }
        // Rejects overlong forms and surrogates, as the JavaScript function does.
        std::str::from_utf8(&seq).ok()?;
        out.extend(seq);
    }
    String::from_utf8(out).ok()
}

fn decode(s: &str) -> String {
    decode_uri_component(&s.replace('+', " ")).unwrap_or_else(|| s.to_owned())
}

fn read_attributes(query: &str) -> JsMap<String> {
    let mut out = JsMap::new();
    for pair in query.split('&') {
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (decode(key), decode(value)),
            None => (decode(pair), String::new()),
        };
        // Assigning `__proto__` a string on a JavaScript object does nothing.
        if !key.is_empty() && key != "__proto__" {
            out.insert(key, value);
        }
    }
    out
}

/// `^\]\]>openui:([a-z]+)(?:\?(.*))?$`: the marker's kind and its query.
fn marker(line: &str) -> Option<(&str, Option<&str>)> {
    let rest = line.strip_prefix(PREFIX)?;
    let kind_end = rest.find(|c: char| !c.is_ascii_lowercase()).unwrap_or(rest.len());
    let (kind, after) = rest.split_at(kind_end);
    if kind.is_empty() {
        return None;
    }
    if after.is_empty() {
        return Some((kind, None));
    }
    let query = after.strip_prefix('?')?;
    (!query.contains(['\r', '\n', '\u{2028}', '\u{2029}'])).then_some((kind, Some(query)))
}

fn strip_cr(s: &str) -> &str {
    s.strip_suffix('\r').unwrap_or(s)
}

/// A regenerated response writes its content line right after the cut-off text, with no
/// newline before it. Start it on its own line so the last content wins.
fn split_retries(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut from = 0;
    for (at, _) in raw.match_indices(CONTENT_MARKER) {
        let after = &raw[at + CONTENT_MARKER.len()..];
        let ends = after.is_empty() || after.starts_with('?') || after.starts_with('\n') || after.starts_with("\r\n");
        if ends && at > 0 && !raw[..at].ends_with('\n') {
            out.push_str(&raw[from..at]);
            out.push('\n');
            from = at;
        }
    }
    out.push_str(&raw[from..]);
    out
}

/// `[^\n](\]\]>[a-z:]*)$`: where a mid-line marker that ends the text starts.
fn trailing_marker(text: &str) -> Option<usize> {
    text.match_indices("]]>").map(|(at, _)| at).find(|&at| {
        at > 0
            && !text[..at].ends_with('\n')
            && text[at + 3..].bytes().all(|c| c.is_ascii_lowercase() || c == b':')
    })
}

struct Section<'a> {
    kind: Option<&'a str>,
    attributes: JsMap<String>,
    lines: Vec<&'a str>,
}

/// Split a stored message into its content, context, attributes and end flag.
///
/// With `streaming`, a last line that may be a marker cut mid-stream is held back.
pub fn parse_message(raw: &str, streaming: bool) -> ParsedMessage {
    // No marker: all content, except a streaming last line that may still become one.
    if !raw.contains("]]>") {
        let nl = raw.rfind('\n');
        let last = &raw[nl.map_or(0, |nl| nl + 1)..];
        let held = streaming && !last.is_empty() && PREFIX.starts_with(last);
        let content = if held { strip_cr(&raw[..nl.unwrap_or(0)]) } else { raw };
        return ParsedMessage {
            content: content.to_owned(),
            context: serde_json::Value::Null,
            attributes: JsMap::new(),
            end: false,
        };
    }
    let mut text = split_retries(raw);
    if streaming {
        if let Some(at) = trailing_marker(&text).filter(|&at| CONTENT_MARKER.starts_with(&text[at..])) {
            text.truncate(at);
        }
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    let last = lines.last().copied().unwrap_or("");
    let held = streaming && !last.is_empty() && (last.starts_with(PREFIX) || PREFIX.starts_with(last));
    if held {
        lines.pop();
    }

    let mut sections: Vec<Section> = vec![Section { kind: None, attributes: JsMap::new(), lines: Vec::new() }];
    // The newline (and its `\r`) before a marker is not part of the body.
    fn close(sections: &mut [Section]) {
        if let Some(last) = sections.last_mut().and_then(|s| s.lines.last_mut()) {
            *last = strip_cr(last);
        }
    }
    let mut end_at: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        let Some((kind, query)) = marker(strip_cr(line)) else {
            if let Some(section) = sections.last_mut() {
                section.lines.push(line);
            }
            continue;
        };
        close(&mut sections);
        if kind == "end" {
            end_at = Some(sections.len() - 1);
            if i + 2 == lines.len() && lines[i + 1].is_empty() {
                break;
            }
            continue;
        }
        sections.push(Section { kind: Some(kind), attributes: read_attributes(query.unwrap_or("")), lines: Vec::new() });
    }
    if held {
        close(&mut sections);
    }

    // Last content wins; text before the first marker is content only when there is none.
    let win = sections.iter().rposition(|s| s.kind == Some("content")).unwrap_or(0);
    let context = match sections.iter().rposition(|s| s.kind == Some("context")).filter(|&ctx| ctx > win) {
        Some(ctx) => {
            let raw = sections[ctx].lines.join("\n");
            // Not JSON (yet): keep the raw text.
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(parsed) => Value::from(&parsed).to_json(),
                Err(_) => serde_json::Value::String(raw),
            }
        }
        None => serde_json::Value::Null,
    };
    // Like context, an `end` before the winning content belongs to an earlier attempt.
    let end = end_at.is_some_and(|at| at >= win);
    let winner = sections.swap_remove(win);
    ParsedMessage { content: winner.lines.join("\n"), context, attributes: winner.attributes, end }
}

/// Write a stored message with its marker lines.
pub fn build_message(input: &BuildMessageInput) -> String {
    // A JavaScript object lists integer-like keys first and holds each key once.
    let attributes: JsMap<&str> = input.attributes.iter().map(|(k, v)| (*k, *v)).collect();
    let query: Vec<String> = attributes.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect();
    let mut out = format!("{PREFIX}content");
    if !query.is_empty() {
        out.push('?');
        out.push_str(&query.join("&"));
    }
    out.push('\n');
    out.push_str(input.content);
    match input.context {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::String(text)) => out.push_str(&format!("\n{PREFIX}context\n{text}")),
        Some(other) => out.push_str(&format!("\n{PREFIX}context\n{}", json_stringify(&Value::from(other)))),
    }
    if input.end {
        out.push_str(&format!("\n{PREFIX}end"));
    }
    out
}
