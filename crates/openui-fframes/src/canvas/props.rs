//! Readers for the props of an OpenUI element node.
use super::Props;
use serde_json::Value;

// ---------- Reading the parsed script ----------

/// An OpenUI element node: `{ "type": "element", "typeName": ..., "props": {...} }`.
pub(crate) fn element(value: &Value) -> Option<(&str, &Props)> {
    Some((value.get("typeName")?.as_str()?, value.get("props")?.as_object()?))
}

pub(crate) fn num(props: &Props, key: &str) -> Option<f32> {
    props.get(key)?.as_f64().map(|v| v as f32).filter(|v| v.is_finite())
}

pub(crate) fn string(props: &Props, key: &str) -> Option<String> {
    props.get(key)?.as_str().map(str::to_owned)
}

pub(crate) fn items<'v>(props: &'v Props, key: &str) -> impl Iterator<Item = &'v Value> {
    props.get(key).and_then(Value::as_array).into_iter().flatten()
}
