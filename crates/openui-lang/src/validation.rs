//! Validation of materialised values against the library's JSON Schema, and the error
//! messages the parser reports.

use std::collections::HashMap;

use serde::Serialize;

use crate::ast::{is_ast_node, is_element_node};
use crate::builtins::{CallDef, ParamDef};
use crate::js;
use crate::value::{Object, Value, json_stringify};

/// Machine-readable validation error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ValidationErrorCode {
    MissingRequired,
    NullRequired,
    UnknownComponent,
    InlineReserved,
    ExcessArgs,
    TypeMismatch,
    UnknownFunction,
    QueryCycle,
    NoRoot,
}

impl ValidationErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingRequired => "missing-required",
            Self::NullRequired => "null-required",
            Self::UnknownComponent => "unknown-component",
            Self::InlineReserved => "inline-reserved",
            Self::ExcessArgs => "excess-args",
            Self::TypeMismatch => "type-mismatch",
            Self::UnknownFunction => "unknown-function",
            Self::QueryCycle => "query-cycle",
            Self::NoRoot => "no-root",
        }
    }
}

/// `"warning"` when the program still renders; errors carry no severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
}

/// One problem found while materialising a program.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationError {
    pub code: ValidationErrorCode,
    /// Component (or call) name the error is about.
    pub component: String,
    /// JSON Pointer into the props, e.g. `/title`; empty for the call itself.
    pub path: String,
    /// Human-readable message, self-sufficient for a correction loop.
    pub message: String,
    /// The statement being materialised when the error was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
}

/// Why a `no-root` error was raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoRootReason {
    Missing,
    NotComponent,
    Fallback,
}

/// A structured validation issue; its message is derived in one place.
#[derive(Debug, Clone, PartialEq)]
pub enum ValidationIssue {
    TypeMismatch { expected: String, actual: String },
    MissingRequired { signature: Option<String> },
    NullRequired { signature: Option<String> },
    UnknownComponent { available: Option<Vec<String>> },
    InlineReserved,
    ExcessArgs { declared: usize, got: usize },
    UnknownFunction,
    QueryCycle { cycle: Vec<String> },
    NoRoot { reason: NoRootReason },
}

impl ValidationIssue {
    fn code(&self) -> ValidationErrorCode {
        use ValidationErrorCode as C;
        match self {
            Self::TypeMismatch { .. } => C::TypeMismatch,
            Self::MissingRequired { .. } => C::MissingRequired,
            Self::NullRequired { .. } => C::NullRequired,
            Self::UnknownComponent { .. } => C::UnknownComponent,
            Self::InlineReserved => C::InlineReserved,
            Self::ExcessArgs { .. } => C::ExcessArgs,
            Self::UnknownFunction => C::UnknownFunction,
            Self::QueryCycle { .. } => C::QueryCycle,
            Self::NoRoot { .. } => C::NoRoot,
        }
    }

    fn message(&self, component: &str, path: &str) -> String {
        let with_signature =
            |signature: &Option<String>| signature.as_ref().map(|s| format!(" — signature: {s}")).unwrap_or_default();
        match self {
            Self::TypeMismatch { expected, actual } => format!("field \"{path}\" expects {expected} but got {actual}"),
            Self::MissingRequired { signature } => {
                format!("missing required field \"{path}\"{}", with_signature(signature))
            }
            Self::NullRequired { signature } => {
                format!("required field \"{path}\" cannot be null{}", with_signature(signature))
            }
            Self::UnknownComponent { available } => {
                let list = match available {
                    Some(names) if !names.is_empty() => format!(". Available components: {}", names.join(", ")),
                    _ => String::new(),
                };
                format!("Unknown component \"{component}\" — not found in catalog or builtins{list}")
            }
            Self::InlineReserved => {
                format!("{component}() must be declared as a top-level statement, not used inline as a value")
            }
            Self::ExcessArgs { declared, got } => format!(
                "{component} takes {declared} arg(s), got {got} ({} excess dropped)",
                got.saturating_sub(*declared)
            ),
            Self::UnknownFunction => format!(
                "Unknown function \"@{component}\": not a built-in or action step. The call evaluates to null"
            ),
            Self::QueryCycle { cycle } => format!(
                "Queries {} read each other's results, so none of them can run first. They do not run",
                cycle.join(", ")
            ),
            Self::NoRoot { reason: NoRootReason::NotComponent } => "root does not evaluate to a component".into(),
            Self::NoRoot { reason: NoRootReason::Fallback } => {
                format!("No root statement. Rendering the first statement that calls the root component {component}")
            }
            Self::NoRoot { reason: NoRootReason::Missing } => {
                if component.is_empty() {
                    "No root statement".into()
                } else {
                    format!("No root statement, and no statement calls the root component {component}")
                }
            }
        }
    }
}

/// The compiled library: each component's positional parameters, and the call registry.
#[derive(Debug, Clone, Default)]
pub struct ParamMap {
    components: Vec<(String, Vec<ParamDef>)>,
    index: HashMap<String, usize>,
    pub(crate) call_defs: HashMap<String, CallDef>,
}

impl ParamMap {
    pub(crate) fn insert(&mut self, name: String, params: Vec<ParamDef>) {
        match self.index.get(&name) {
            Some(&at) => self.components[at].1 = params,
            None => {
                self.index.insert(name.clone(), self.components.len());
                self.components.push((name, params));
            }
        }
    }

    /// A component's parameters, in positional order.
    pub fn get(&self, name: &str) -> Option<&[ParamDef]> {
        self.index.get(name).map(|&at| self.components[at].1.as_slice())
    }

    pub fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    /// Component names in library order.
    pub fn component_names(&self) -> impl Iterator<Item = &str> {
        self.components.iter().map(|(name, _)| name.as_str())
    }

    /// A registered call: a built-in, or one of the library's functions or actions.
    pub fn call_def(&self, name: &str) -> Option<&CallDef> {
        self.call_defs.get(name)
    }
}

/// Where validation reports to. The parser and the evaluator both validate.
pub(crate) struct ValidationSink<'a> {
    pub cat: Option<&'a ParamMap>,
    pub errors: Vec<ValidationError>,
    pub partial: bool,
    pub current_statement_id: Option<String>,
}

impl ValidationSink<'_> {
    pub fn push(&mut self, component: &str, path: &str, issue: ValidationIssue) {
        let severity = matches!(issue, ValidationIssue::NoRoot { reason: NoRootReason::Fallback })
            .then_some(Severity::Warning);
        self.errors.push(ValidationError {
            code: issue.code(),
            component: component.to_owned(),
            path: path.to_owned(),
            message: issue.message(component, path),
            statement_id: self.current_statement_id.clone(),
            severity,
        });
    }
}

/// `key in obj` for a plain object: own keys plus what `Object.prototype` provides.
pub(crate) fn has_property(obj: &Object, key: &str) -> bool {
    obj.contains_key(key) || js::OBJECT_PROTOTYPE_KEYS.contains(&key)
}

/// `obj[key]` for a plain object.
pub(crate) fn get_property(obj: &Object, key: &str) -> Value {
    match obj.get(key) {
        Some(v) => v.clone(),
        None if key == "__proto__" => Value::Object(Object::new()),
        None if js::OBJECT_PROTOTYPE_KEYS.contains(&key) => Value::Function(key.to_owned()),
        None => Value::Undefined,
    }
}

fn js_type(value: &Value) -> &'static str {
    if matches!(value, Value::Array(_)) { "array" } else { value.type_of() }
}

fn ref_name(schema: &Value) -> Option<String> {
    match schema.as_object()?.get("$ref")? {
        Value::String(r) => Some(r.rsplit('/').next().unwrap_or("").to_owned()),
        _ => None,
    }
}

fn is_composite(s: &Object) -> bool {
    ["$ref", "anyOf", "oneOf", "allOf"].iter().any(|k| s.contains_key(k))
}

/// The scalar type or allowed literals of a schema leaf.
#[derive(Default)]
struct ScalarTypeInfo<'a> {
    expected_type: Option<&'static str>,
    enum_values: Option<Vec<&'a Value>>,
}

fn scalar_type_info(s: &Object) -> ScalarTypeInfo<'_> {
    if let Some(Value::Array(values)) = s.get("enum") {
        return ScalarTypeInfo { expected_type: None, enum_values: Some(values.iter().collect()) };
    }
    if let Some(value) = s.get("const") {
        return ScalarTypeInfo { expected_type: None, enum_values: Some(vec![value]) };
    }
    let expected_type = match s.get("type").and_then(Value::as_str) {
        Some("string") => Some("string"),
        Some("number" | "integer") => Some("number"),
        Some("boolean") => Some("boolean"),
        _ => None,
    };
    ScalarTypeInfo { expected_type, enum_values: None }
}

/// A schema fragment's `default`, if it has one.
pub fn schema_default(property: Option<&Value>) -> Option<Value> {
    property?.as_object()?.get("default").cloned()
}

/// The type a signature shows for a parameter.
pub fn type_from_schema(property: Option<&Value>) -> Option<String> {
    let property = property?;
    let p = property.as_object()?;
    if let Some(name) = ref_name(property) {
        if !name.is_empty() {
            return Some(name);
        }
    }
    let leaf = scalar_type_info(p);
    if let Some(values) = leaf.enum_values {
        return Some(values.iter().map(|v| json_stringify(v)).collect::<Vec<_>>().join("|"));
    }
    if let Some(t) = leaf.expected_type {
        return Some(t.to_owned());
    }
    p.get("type").and_then(Value::as_str).map(str::to_owned)
}

/// `Header(title*: string, variant: "a"|"b")`; `*` marks required parameters.
pub fn build_params_signature(component: &str, params: &[ParamDef]) -> String {
    let rendered: Vec<String> = params
        .iter()
        .map(|p| {
            let marked = if p.required { format!("{}*", p.name) } else { p.name.clone() };
            match type_from_schema(p.schema.as_ref()) {
                Some(t) if !t.is_empty() => format!("{marked}: {t}"),
                _ => marked,
            }
        })
        .collect();
    format!("{component}({})", rendered.join(", "))
}

/// SameValueZero between a schema literal and a scalar value.
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Bool(x), Value::Bool(y)) => x == y,
        _ => false,
    }
}

/// A value that failed validation with no way to repair it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Invalid;

/// `Ok(None)`: the value stands. `Ok(Some(v))`: use the cleaned copy `v`.
pub(crate) type Validated = Result<Option<Value>, Invalid>;

/// What replaces an invalid value: its default, else nothing (`Value::Undefined`) when
/// optional, else `Invalid`.
pub(crate) fn resolve_invalid(required: bool, default_value: Option<&Value>) -> Result<Value, Invalid> {
    match default_value {
        Some(v) => Ok(v.clone()),
        None if required => Err(Invalid),
        None => Ok(Value::Undefined),
    }
}

fn element_type_name(value: &Value) -> String {
    match value {
        Value::Element(e) => e.type_name.clone(),
        Value::Object(o) => o.get("typeName").and_then(Value::as_str).unwrap_or("").to_owned(),
        _ => String::new(),
    }
}

fn slot_ref_names(s: &Object) -> Vec<Option<String>> {
    match s.get("anyOf").filter(|v| !v.is_nullish()).or_else(|| s.get("oneOf").filter(|v| !v.is_nullish())) {
        Some(Value::Array(options)) => options.iter().map(ref_name).collect(),
        Some(_) => Vec::new(),
        None => vec![ref_name(&Value::Object(s.clone()))],
    }
}

fn required_includes(required: Option<&Value>, key: &str) -> bool {
    match required {
        Some(Value::Array(items)) => items.iter().any(|v| v.as_str() == Some(key)),
        Some(Value::String(s)) => s.contains(key),
        _ => false,
    }
}

fn validate_object(value: &Value, s: &Object, component: &str, path: &str, ctx: &mut ValidationSink) -> Validated {
    let Value::Object(obj) = value else {
        ctx.push(
            component,
            path,
            ValidationIssue::TypeMismatch { expected: "object".into(), actual: js_type(value).into() },
        );
        return Err(Invalid);
    };
    let empty = Object::new();
    let props = s.get("properties").and_then(Value::as_object).unwrap_or(&empty);
    let required = s.get("required").filter(|v| matches!(v, Value::Array(_)));
    let mut out: Option<Object> = None;
    let mut invalid = false;
    // Structural checks would misfire on a half-streamed object.
    if !ctx.partial {
        if let Some(Value::Array(keys)) = required {
            for key in keys {
                let key = key.to_js_string();
                let present = has_property(obj, &key);
                if !present || get_property(obj, &key).is_nullish() {
                    if let Some(fallback) = schema_default(props.get(&key)) {
                        crate::ast::assign_property(out.get_or_insert_with(|| obj.clone()), &key, fallback);
                        continue;
                    }
                    let issue = if present {
                        ValidationIssue::NullRequired { signature: None }
                    } else {
                        ValidationIssue::MissingRequired { signature: None }
                    };
                    ctx.push(component, &format!("{path}/{key}"), issue);
                    invalid = true;
                }
            }
        }
    }
    for (key, sub) in props.iter() {
        if !has_property(obj, key) {
            continue;
        }
        let current = get_property(obj, key);
        let next = match validate_schema_value(&current, Some(sub), component, &format!("{path}/{key}"), ctx) {
            Ok(None) => continue,
            Ok(Some(v)) => v,
            Err(Invalid) => match resolve_invalid(required_includes(required, key), schema_default(Some(sub)).as_ref()) {
                Ok(v) => v,
                Err(Invalid) => {
                    invalid = true;
                    continue;
                }
            },
        };
        let out = out.get_or_insert_with(|| obj.clone());
        if matches!(next, Value::Undefined) {
            out.remove(key);
        } else {
            crate::ast::assign_property(out, key, next);
        }
    }
    if invalid { Err(Invalid) } else { Ok(out.map(Value::Object)) }
}

fn validate_array(value: &Value, s: &Object, component: &str, path: &str, ctx: &mut ValidationSink) -> Validated {
    let Value::Array(items) = value else {
        ctx.push(
            component,
            path,
            ValidationIssue::TypeMismatch { expected: "array".into(), actual: js_type(value).into() },
        );
        return Err(Invalid);
    };
    let Some(item_schema @ Value::Object(_)) = s.get("items") else {
        return Ok(None);
    };
    let mut out: Option<Vec<Value>> = None;
    for (i, item) in items.iter().enumerate() {
        let next = validate_schema_value(item, Some(item_schema), component, &format!("{path}/{i}"), ctx);
        match next {
            Ok(None) => {
                if let Some(out) = out.as_mut() {
                    out.push(item.clone());
                }
            }
            Ok(Some(v)) => out.get_or_insert_with(|| items[..i].to_vec()).push(v),
            // Invalid items are pruned; error paths keep the original indices.
            Err(Invalid) => {
                out.get_or_insert_with(|| items[..i].to_vec());
            }
        }
    }
    Ok(out.map(Value::Array))
}

/// Check a materialised value against a schema fragment.
///
/// Every violation is reported. At each edge an invalid child is replaced by its schema
/// default, pruned when optional, or makes the parent invalid when required. Array items
/// are always pruned. The input is never mutated.
pub(crate) fn validate_schema_value(
    value: &Value,
    schema: Option<&Value>,
    component: &str,
    path: &str,
    ctx: &mut ValidationSink,
) -> Validated {
    let Some(Value::Object(s)) = schema else {
        return Ok(None);
    };
    if value.is_nullish() || is_ast_node(value) {
        return Ok(None);
    }
    if is_element_node(value) {
        // A child component validates its own args; here only its position is checked.
        if is_composite(s) {
            return Ok(None);
        }
        let type_name = s.get("type").and_then(Value::as_str);
        if type_name.is_some() || matches!(s.get("enum"), Some(Value::Array(_))) || s.contains_key("const") {
            ctx.push(
                component,
                path,
                ValidationIssue::TypeMismatch {
                    expected: type_name.unwrap_or("a literal value").to_owned(),
                    actual: format!("component \"{}\"", element_type_name(value)),
                },
            );
            return Err(Invalid);
        }
        return Ok(None);
    }
    if is_composite(s) {
        let names = slot_ref_names(s);
        let only_components = !names.is_empty()
            && names.iter().all(|n| n.as_ref().is_some_and(|n| ctx.cat.is_some_and(|cat| cat.has(n))));
        if !only_components {
            return Ok(None);
        }
        let actual = match value {
            Value::Array(_) => "array",
            v if v.type_of() == "object" => "plain object",
            v => v.type_of(),
        };
        ctx.push(
            component,
            path,
            ValidationIssue::TypeMismatch {
                expected: names.into_iter().map(Option::unwrap_or_default).collect::<Vec<_>>().join(" | "),
                actual: actual.into(),
            },
        );
        return Err(Invalid);
    }

    match s.get("type").and_then(Value::as_str) {
        Some("object") => return validate_object(value, s, component, path, ctx),
        Some("array") => return validate_array(value, s, component, path, ctx),
        _ => {}
    }

    let leaf = scalar_type_info(s);
    let actual = value.type_of();
    if let Some(values) = &leaf.enum_values {
        // A partial literal may still grow into a valid member.
        if ctx.partial || !["string", "number", "boolean"].contains(&actual) {
            return Ok(None);
        }
        if values.iter().any(|v| same_value(v, value)) {
            return Ok(None);
        }
        let expected =
            format!("one of [{}]", values.iter().map(|v| json_stringify(v)).collect::<Vec<_>>().join(", "));
        ctx.push(component, path, ValidationIssue::TypeMismatch { expected, actual: json_stringify(value) });
        return Err(Invalid);
    }
    if let Some(expected) = leaf.expected_type {
        if expected != actual {
            ctx.push(
                component,
                path,
                ValidationIssue::TypeMismatch { expected: expected.into(), actual: js_type(value).into() },
            );
            return Err(Invalid);
        }
    }
    Ok(None)
}
