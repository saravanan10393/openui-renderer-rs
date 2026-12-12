//! The dynamic values a parsed program is made of.
//!
//! The reference passes untyped JavaScript values around: plain data, element nodes and
//! AST nodes that survive to runtime. [`Value`] is that union. It serialises to exactly
//! the JSON `JSON.stringify` produces for the JavaScript value.

use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};

use crate::ast::AstNode;
use crate::js;

/// A string-keyed map with JavaScript's own-property order: canonical array-index keys
/// first in numeric order, then the others in insertion order.
#[derive(Debug, Clone, PartialEq)]
pub struct JsMap<V> {
    entries: Vec<(String, V)>,
    index_keys: usize,
    /// Set on action steps the evaluator built itself (see `eval::own_steps`).
    pub(crate) branded: bool,
}

/// A plain JavaScript object.
pub type Object = JsMap<Value>;

impl<V> Default for JsMap<V> {
    fn default() -> Self {
        JsMap { entries: Vec::new(), index_keys: 0, branded: false }
    }
}

impl<V> JsMap<V> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&V> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.entries.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// `obj[key] = value` for an own data property: an existing key keeps its position.
    pub fn insert(&mut self, key: impl Into<String>, value: V) {
        let key = key.into();
        if let Some(slot) = self.get_mut(&key) {
            *slot = value;
            return;
        }
        match js::array_index(&key) {
            Some(index) => {
                let at = self.entries[..self.index_keys]
                    .partition_point(|(k, _)| js::array_index(k).is_some_and(|other| other < index));
                self.entries.insert(at, (key, value));
                self.index_keys += 1;
            }
            None => self.entries.push((key, value)),
        }
    }

    /// `delete obj[key]`.
    pub fn remove(&mut self, key: &str) -> Option<V> {
        let at = self.entries.iter().position(|(k, _)| k == key)?;
        if at < self.index_keys {
            self.index_keys -= 1;
        }
        Some(self.entries.remove(at).1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_str())
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }
}

impl<V, K: Into<String>> FromIterator<(K, V)> for JsMap<V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut map = JsMap::new();
        for (k, v) in iter {
            map.insert(k, v);
        }
        map
    }
}

impl<V> IntoIterator for JsMap<V> {
    type Item = (String, V);
    type IntoIter = std::vec::IntoIter<(String, V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

/// One component call, with positional arguments mapped to named props.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementNode {
    /// The statement this element came from (`header` in `header = Title(...)`); `None`
    /// for an inline call.
    pub statement_id: Option<String>,
    /// The call's id: its statement's name, or `name.n` for the nth call inside it.
    pub component_id: Option<String>,
    /// Component name as the library defines it.
    pub type_name: String,
    /// Named props. A value may be data, another element, or an AST node still to be
    /// evaluated.
    pub props: Object,
    /// True while the input that produced this node was still incomplete.
    pub partial: bool,
    /// False when every prop is a static literal; `None` is treated as dynamic.
    pub has_dynamic_props: Option<bool>,
}

/// Any value a program can hold.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// JavaScript `undefined`. Only evaluation produces it. Serialises as an omitted
    /// object key, or `null` inside an array.
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Object),
    Element(Box<ElementNode>),
    /// An expression kept for runtime evaluation.
    Ast(Box<AstNode>),
    /// A built-in JavaScript method reached by member access (`"abc".trim`). Opaque; it
    /// serialises like `undefined`.
    Function(String),
}

impl Value {
    pub fn string(s: impl Into<String>) -> Value {
        Value::String(s.into())
    }

    pub fn is_nullish(&self) -> bool {
        matches!(self, Value::Undefined | Value::Null)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn as_element(&self) -> Option<&ElementNode> {
        match self {
            Value::Element(e) => Some(e),
            _ => None,
        }
    }

    /// JavaScript `typeof`.
    pub fn type_of(&self) -> &'static str {
        match self {
            Value::Undefined => "undefined",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Function(_) => "function",
            _ => "object",
        }
    }

    /// `typeof v === "object" && v !== null`, arrays included.
    pub fn is_object_like(&self) -> bool {
        matches!(self, Value::Array(_) | Value::Object(_) | Value::Element(_) | Value::Ast(_))
    }

    /// JavaScript truthiness.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Undefined | Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::String(s) => !s.is_empty(),
            _ => true,
        }
    }

    /// JavaScript `String(value)`.
    pub fn to_js_string(&self) -> String {
        match self {
            Value::Undefined => "undefined".into(),
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => js::number_to_string(*n),
            Value::String(s) => s.clone(),
            Value::Array(items) => items
                .iter()
                .map(|v| if v.is_nullish() { String::new() } else { v.to_js_string() })
                .collect::<Vec<_>>()
                .join(","),
            Value::Function(name) => format!("function {name}() {{ [native code] }}"),
            Value::Object(_) | Value::Element(_) | Value::Ast(_) => "[object Object]".into(),
        }
    }

    /// The fields of an object-like value as JavaScript sees them. Elements and AST
    /// nodes are plain objects in the reference; this is their shape.
    pub fn plain_entries(&self) -> Option<Vec<(String, Value)>> {
        match self {
            Value::Object(o) => Some(o.iter().map(|(k, v)| (k.to_owned(), v.clone())).collect()),
            Value::Element(e) => Some(e.plain_entries()),
            Value::Ast(a) => Some(a.plain_entries()),
            _ => None,
        }
    }

    /// The value as `serde_json` data, exactly as `JSON.parse(JSON.stringify(v))`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Recognise an object literal that has the exact shape of an element or AST node.
    /// The reference duck-types these, so `{type: "element", ...}` written in a program
    /// is an element there too.
    pub(crate) fn normalize_object(obj: Object) -> Value {
        if let Some(el) = ElementNode::from_canonical_object(&obj) {
            return Value::Element(Box::new(el));
        }
        if let Some(ast) = AstNode::from_canonical_object(&obj) {
            return Value::Ast(Box::new(ast));
        }
        Value::Object(obj)
    }
}

impl ElementNode {
    /// An object literal with an element's fields in a layout the typed node does not
    /// hold (extra or reordered keys). The reference passes such an object through as
    /// an element; here it is coerced to the typed node.
    pub(crate) fn from_loose_object(value: &Value) -> ElementNode {
        let obj = value.as_object().cloned().unwrap_or_default();
        let text = |key: &str| obj.get(key).and_then(Value::as_str).map(str::to_owned);
        ElementNode {
            statement_id: text("statementId"),
            component_id: text("componentId"),
            type_name: text("typeName").unwrap_or_default(),
            props: obj.get("props").and_then(Value::as_object).cloned().unwrap_or_default(),
            partial: obj.get("partial").and_then(Value::as_bool).unwrap_or(false),
            has_dynamic_props: obj.get("hasDynamicProps").and_then(Value::as_bool),
        }
    }

    pub(crate) fn plain_entries(&self) -> Vec<(String, Value)> {
        let mut out = vec![
            ("type".to_owned(), Value::string("element")),
            ("typeName".to_owned(), Value::string(&self.type_name)),
            ("props".to_owned(), Value::Object(self.props.clone())),
            ("partial".to_owned(), Value::Bool(self.partial)),
        ];
        if let Some(dynamic) = self.has_dynamic_props {
            out.push(("hasDynamicProps".to_owned(), Value::Bool(dynamic)));
        }
        if let Some(id) = &self.component_id {
            out.push(("componentId".to_owned(), Value::string(id)));
        }
        if let Some(id) = &self.statement_id {
            out.push(("statementId".to_owned(), Value::string(id)));
        }
        out
    }

    /// An object whose keys are exactly an element's, in an element's order.
    fn from_canonical_object(obj: &Object) -> Option<ElementNode> {
        let mut it = obj.iter().peekable();
        let mut take = |name: &str| match it.peek() {
            Some((k, _)) if *k == name => it.next().map(|(_, v)| v),
            _ => None,
        };
        if take("type")?.as_str()? != "element" {
            return None;
        }
        let type_name = take("typeName")?.as_str()?.to_owned();
        let props = take("props")?.as_object()?.clone();
        let partial = take("partial")?.as_bool()?;
        let has_dynamic_props = match take("hasDynamicProps") {
            Some(v) => Some(v.as_bool()?),
            None => None,
        };
        let component_id = match take("componentId") {
            Some(v) => Some(v.as_str().filter(|s| !s.is_empty())?.to_owned()),
            None => None,
        };
        let statement_id = match take("statementId") {
            Some(v) => Some(v.as_str()?.to_owned()),
            None => None,
        };
        if it.next().is_some() {
            return None;
        }
        Some(ElementNode { statement_id, component_id, type_name, props, partial, has_dynamic_props })
    }
}

impl From<&serde_json::Value> for Value {
    fn from(v: &serde_json::Value) -> Self {
        match v {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap_or(f64::NAN)),
            serde_json::Value::String(s) => Value::String(s.clone()),
            serde_json::Value::Array(a) => Value::Array(a.iter().map(Value::from).collect()),
            serde_json::Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), Value::from(v))).collect()),
        }
    }
}

impl From<serde_json::Value> for Value {
    fn from(v: serde_json::Value) -> Self {
        Value::from(&v)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::String(s.to_owned())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::String(s)
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Number(n)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

/// Serialise a number as `JSON.stringify` then `JSON.parse` leaves it: non-finite values
/// become `null`, integral values become JSON integers.
pub(crate) fn serialize_number<S: Serializer>(n: f64, s: S) -> Result<S::Ok, S::Error> {
    if !n.is_finite() {
        return s.serialize_unit();
    }
    if n.fract() == 0.0 {
        if (0.0..18_446_744_073_709_551_616.0).contains(&n) {
            return s.serialize_u64(n as u64);
        }
        if (-9_223_372_036_854_775_808.0..0.0).contains(&n) {
            return s.serialize_i64(n as i64);
        }
    }
    s.serialize_f64(n)
}

fn is_omitted(v: &Value) -> bool {
    matches!(v, Value::Undefined | Value::Function(_))
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Undefined | Value::Function(_) | Value::Null => s.serialize_unit(),
            Value::Bool(b) => s.serialize_bool(*b),
            Value::Number(n) => serialize_number(*n, s),
            Value::String(v) => s.serialize_str(v),
            Value::Array(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Value::Object(o) => o.serialize(s),
            Value::Element(e) => e.serialize(s),
            Value::Ast(a) => a.serialize(s),
        }
    }
}

impl Serialize for JsMap<Value> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        for (k, v) in self.iter() {
            if !is_omitted(v) {
                map.serialize_entry(k, v)?;
            }
        }
        map.end()
    }
}

impl Serialize for JsMap<AstNode> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.len()))?;
        for (k, v) in self.iter() {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

impl Serialize for ElementNode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        map.serialize_entry("type", "element")?;
        map.serialize_entry("typeName", &self.type_name)?;
        map.serialize_entry("props", &self.props)?;
        map.serialize_entry("partial", &self.partial)?;
        if let Some(dynamic) = self.has_dynamic_props {
            map.serialize_entry("hasDynamicProps", &dynamic)?;
        }
        if let Some(id) = &self.component_id {
            map.serialize_entry("componentId", id)?;
        }
        if let Some(id) = &self.statement_id {
            map.serialize_entry("statementId", id)?;
        }
        map.end()
    }
}

/// `JSON.stringify(value)` as text, with JavaScript number formatting.
pub fn json_stringify(v: &Value) -> String {
    let mut out = String::new();
    write_json(v, &mut out);
    out
}

fn write_json(v: &Value, out: &mut String) {
    match v {
        Value::Undefined | Value::Function(_) | Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) if n.is_finite() => out.push_str(&js::number_to_string(*n)),
        Value::Number(_) => out.push_str("null"),
        Value::String(s) => out.push_str(&js::quote(s)),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        Value::Object(_) | Value::Element(_) | Value::Ast(_) => {
            out.push('{');
            let mut first = true;
            for (k, item) in v.plain_entries().unwrap_or_default() {
                if is_omitted(&item) {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str(&js::quote(&k));
                out.push(':');
                write_json(&item, out);
            }
            out.push('}');
        }
    }
}
