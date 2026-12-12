//! Parser validation errors as [`OpenUIError`]s with hints.

use crate::eval::OpenUIError;
use crate::validation::{ValidationError, ValidationErrorCode};
use crate::value::Value;

/// `Signature: Header(title*, subtitle) — * marks required`, from the JSON Schema.
fn signature_hint(component: &str, def: Option<&Value>) -> Option<String> {
    let def = def?.as_object()?;
    let properties = def.get("properties").filter(|p| p.truthy())?;
    // `new Set(required)`: the elements of an array, or the characters of a string.
    let required: Vec<String> = match def.get("required") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Some(Value::String(text)) => text.chars().map(String::from).collect(),
        _ => Vec::new(),
    };
    let keys: Vec<String> = match properties {
        Value::Object(props) => props.keys().map(str::to_owned).collect(),
        Value::Array(items) => (0..items.len()).map(|i| i.to_string()).collect(),
        _ => Vec::new(),
    };
    let params: Vec<String> =
        keys.into_iter().map(|k| if required.contains(&k) { format!("{k}*") } else { k }).collect();
    Some(format!("Signature: {component}({}) — * marks required", params.join(", ")))
}

/// Convert parser errors into [`OpenUIError`]s with hints.
///
/// Deprecated in the reference: `ValidationError::message` is already self-sufficient.
/// Ported for parity.
pub fn enrich_errors(errors: &[ValidationError], schema: &serde_json::Value, component_names: &[&str]) -> Vec<OpenUIError> {
    let schema = Value::from(schema);
    let defs = schema.as_object().and_then(|s| s.get("$defs")).and_then(Value::as_object);
    errors
        .iter()
        .map(|ve| {
            let hint = match ve.code {
                ValidationErrorCode::UnknownComponent if !component_names.is_empty() => {
                    Some(format!("Available components: {}", component_names.join(", ")))
                }
                ValidationErrorCode::MissingRequired | ValidationErrorCode::NullRequired => {
                    signature_hint(&ve.component, defs.and_then(|d| d.get(&ve.component)))
                }
                ValidationErrorCode::InlineReserved => {
                    Some(format!("Declare as a top-level statement: myVar = {}(...)", ve.component))
                }
                _ => None,
            };
            OpenUIError {
                source: "parser".into(),
                code: ve.code.as_str().into(),
                message: ve.message.clone(),
                component: Some(ve.component.clone()),
                path: Some(ve.path.clone()).filter(|p| !p.is_empty()),
                statement_id: ve.statement_id.clone(),
                severity: ve.severity.map(|_| "warning".to_owned()),
                hint,
                ..OpenUIError::default()
            }
        })
        .collect()
}
