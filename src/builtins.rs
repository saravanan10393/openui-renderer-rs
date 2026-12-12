//! The call registry: built-in functions, action steps and reserved calls.

use crate::js;
use crate::value::Value;

/// One positional parameter of a component, function or action.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDef {
    pub name: String,
    pub required: bool,
    /// The schema's `default`, used when a required value is missing or invalid.
    pub default_value: Option<Value>,
    /// The JSON Schema fragment for this parameter. `None` for built-ins.
    pub schema: Option<Value>,
}

/// Whether a call computes a value or is an action step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallKind {
    Function,
    Action,
}

/// A registered `@Name(...)` call.
#[derive(Debug, Clone, PartialEq)]
pub struct CallDef {
    pub kind: CallKind,
    pub params: Vec<ParamDef>,
    /// Built-ins coerce their args; they are mapped by name without validation.
    pub builtin: bool,
    /// Lazy calls (`@Each`, `Action`, `@Run`, `@Set`, `@Reset`) get their args unevaluated.
    pub lazy: bool,
}

/// Built-in functions: name, parameter names, lazy.
pub const BUILTIN_FUNCTIONS: [(&str, &[&str], bool); 14] = [
    ("Count", &["array"], false),
    ("First", &["array"], false),
    ("Last", &["array"], false),
    ("Sum", &["numbers"], false),
    ("Avg", &["numbers"], false),
    ("Min", &["numbers"], false),
    ("Max", &["numbers"], false),
    ("Sort", &["array", "field", "direction"], false),
    ("Filter", &["array", "field", "operator", "value"], false),
    ("Round", &["number", "decimals"], false),
    ("Abs", &["number"], false),
    ("Floor", &["number"], false),
    ("Ceil", &["number"], false),
    ("Each", &["array", "varName", "template"], true),
];

/// Built-in action steps: name, parameter names, lazy.
pub const BUILTIN_STEPS: [(&str, &[&str], bool); 5] = [
    ("Run", &["ref"], true),
    ("ToAssistant", &["message", "context"], false),
    ("OpenUrl", &["url"], false),
    ("Set", &["variable", "value"], true),
    ("Reset", &["variable"], true),
];

/// `$defs` names that are always action data shapes, never components.
pub const ACTION_DEF_NAMES: [&str; 3] = ["ActionExpression", "OpenUrl", "ToAssistant"];

fn builtin_def(kind: CallKind, params: &[&str], lazy: bool) -> CallDef {
    CallDef {
        kind,
        params: params
            .iter()
            .map(|name| ParamDef { name: (*name).to_owned(), required: false, default_value: None, schema: None })
            .collect(),
        builtin: true,
        lazy,
    }
}

/// The built-in functions, steps and `Action`, in registry order.
pub fn builtin_calls() -> Vec<(String, CallDef)> {
    let mut out: Vec<(String, CallDef)> = Vec::new();
    for (name, params, lazy) in BUILTIN_FUNCTIONS {
        out.push((name.to_owned(), builtin_def(CallKind::Function, params, lazy)));
    }
    for (name, params, lazy) in BUILTIN_STEPS {
        out.push((name.to_owned(), builtin_def(CallKind::Action, params, lazy)));
    }
    let mut action = builtin_def(CallKind::Action, &["steps"], true);
    action.params[0].required = true;
    out.push(("Action".to_owned(), action));
    out
}

/// True for a built-in function.
pub fn is_builtin_function(name: &str) -> bool {
    BUILTIN_FUNCTIONS.iter().any(|(n, _, _)| *n == name)
}

/// True for a built-in step or `Action`.
pub fn is_builtin_step(name: &str) -> bool {
    name == "Action" || BUILTIN_STEPS.iter().any(|(n, _, _)| *n == name)
}

/// True for a built-in function, step, or `Action` (not a component).
pub fn is_builtin(name: &str) -> bool {
    is_builtin_function(name) || is_builtin_step(name)
}

/// True for `Query` and `Mutation`.
///
/// The reference tests `name in RESERVED_CALLS` on a plain object, so the names every
/// object inherits (`toString`, `constructor`, ...) count as reserved too. They are only
/// reachable through `@toString(...)`, and are kept for parity.
pub fn is_reserved_call(name: &str) -> bool {
    name == "Query" || name == "Mutation" || js::OBJECT_PROTOTYPE_KEYS.contains(&name)
}

/// `toNumber` of the reference: numbers as is, numeric strings parsed, booleans 0/1,
/// everything else (and NaN from a string) 0.
pub fn to_number(v: &Value) -> f64 {
    match v {
        Value::Number(n) => *n,
        Value::String(s) => {
            let n = js::string_to_number(s);
            if n.is_nan() { 0.0 } else { n }
        }
        Value::Bool(b) => f64::from(u8::from(*b)),
        _ => 0.0,
    }
}
