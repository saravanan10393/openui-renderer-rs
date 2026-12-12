//! Shared helpers for the conformance tests.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;

use openui_lang::{Parser, StreamingParser};
use serde_json::Value as Json;

/// Load a fixture written by `tests/reference/generate.mjs`.
pub fn fixture(name: &str) -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The text `JSON.stringify` writes: keys in order, numbers as JavaScript prints them.
pub fn canonical(value: &Json) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Number(n) => out.push_str(&openui_lang::js::number_to_string(n.as_f64().unwrap_or(f64::NAN))),
        Json::String(s) => out.push_str(&serde_json::to_string(s).expect("a string serialises")),
        Json::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Json::Object(map) => {
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).expect("a string serialises"));
                out.push(':');
                write_canonical(item, out);
            }
            out.push('}');
        }
    }
}

/// `canonical` of anything serialisable.
pub fn canonical_of<T: serde::Serialize>(value: &T) -> String {
    canonical(&serde_json::to_value(value).expect("serialisable"))
}

/// The generator's hash: FNV-1a (32 bit) of the canonical text, plus its length.
pub fn hash_text(text: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in text.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    format!("{h:x}:{}", text.len())
}

pub fn hash_of<T: serde::Serialize>(value: &T) -> String {
    hash_text(&canonical_of(value))
}

/// Where two texts first differ, with some context.
pub fn first_difference(expected: &str, actual: &str) -> String {
    let at = expected.bytes().zip(actual.bytes()).position(|(a, b)| a != b).unwrap_or(expected.len().min(actual.len()));
    let window = |s: &str| {
        let mut start = at.saturating_sub(60);
        while !s.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = (at + 100).min(s.len());
        while !s.is_char_boundary(end) {
            end += 1;
        }
        s[start..end].to_owned()
    };
    format!("at byte {at}\n    expected: …{}…\n    actual:   …{}…", window(expected), window(actual))
}

/// Counts comparisons and fails the test at the end if any did not match.
pub struct Tally {
    what: &'static str,
    total: usize,
    failures: Vec<String>,
}

impl Tally {
    pub fn new(what: &'static str) -> Self {
        Tally { what, total: 0, failures: Vec::new() }
    }

    pub fn check(&mut self, name: &str, expected: &str, actual: &str) {
        self.total += 1;
        if expected != actual {
            self.failures.push(format!("{name}: {}", first_difference(expected, actual)));
        }
    }

    pub fn check_with(&mut self, name: impl FnOnce() -> String, expected: &str, actual: &str) {
        self.total += 1;
        if expected != actual {
            self.failures.push(format!("{}: {}", name(), first_difference(expected, actual)));
        }
    }

    pub fn finish(self) {
        let failed = self.failures.len();
        println!("{}: {} compared, {} passed, {} failed", self.what, self.total, self.total - failed, failed);
        for failure in self.failures.iter().take(40) {
            println!("  FAIL {failure}");
        }
        assert!(self.total > 0, "{}: nothing was compared", self.what);
        assert_eq!(failed, 0, "{}: {failed} of {} comparisons differ from the reference", self.what, self.total);
    }
}

/// The library schemas of `parse.json`, by name.
pub struct Schemas {
    json: Json,
}

impl Schemas {
    pub fn load() -> Self {
        Schemas { json: fixture("parse.json")["schemas"].clone() }
    }

    pub fn names(&self) -> Vec<String> {
        self.json.as_object().expect("schemas").keys().cloned().collect()
    }

    pub fn schema(&self, name: &str) -> &Json {
        &self.json[name]["schema"]
    }

    pub fn root(&self, name: &str) -> Option<&str> {
        self.json[name]["root"].as_str()
    }

    pub fn reactive(&self, name: &str) -> Vec<(String, String)> {
        self.json[name]["reactive"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|pair| (pair[0].as_str().unwrap_or("").to_owned(), pair[1].as_str().unwrap_or("").to_owned()))
            .collect()
    }

    pub fn parsers(&self) -> HashMap<String, Parser> {
        self.names().into_iter().map(|n| (n.clone(), Parser::new(self.schema(&n), self.root(&n)))).collect()
    }

    pub fn streaming(&self, name: &str) -> StreamingParser {
        StreamingParser::new(self.schema(name), self.root(name))
    }
}

pub fn text<'a>(case: &'a Json, key: &str) -> &'a str {
    case[key].as_str().unwrap_or_else(|| panic!("fixture case has no string `{key}`"))
}
