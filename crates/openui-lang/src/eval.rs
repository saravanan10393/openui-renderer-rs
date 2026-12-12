//! The expression and tree evaluator: AST nodes to runtime values.
//!
//! Pure: no network, no tool execution. A `Query` or `Mutation` result is whatever the
//! host's `resolve_ref` returns (see [`ProgramHost`] and [`evaluate_program`]).

use std::cell::RefCell;
use std::collections::HashMap;

use serde::ser::{Serialize, SerializeMap, Serializer};

use crate::ast::AstNode;
use crate::builtins::{BUILTIN_FUNCTIONS, BUILTIN_STEPS, ParamDef, is_builtin_function, is_builtin_step, to_number};
use crate::js;
use crate::materialize::name_args;
use crate::parser::ParseResult;
use crate::validation::{Invalid, ValidationSink, get_property, schema_default, validate_schema_value};
use crate::value::{ElementNode, JsMap, Object, Value};

/// An evaluation that the reference aborts with a thrown JavaScript exception.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalError(pub String);

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EvalError {}

/// A library function as the evaluator runs it: its schema entry plus an implementation.
pub struct RuntimeFunction {
    /// JSON Schema object of the params; property order is the positional order.
    pub params: Value,
    /// JSON Schema of the return value, checked after each call.
    pub returns: Option<Value>,
    /// Receives the args by name. An `Err` is reported and the call evaluates to `null`.
    pub func: FunctionImpl,
}

/// The implementation of a library function: args by name in, a value or a message out.
pub type FunctionImpl = Box<dyn Fn(&Object) -> Result<Value, String>>;

/// What the evaluator needs from its host.
#[derive(Clone, Copy)]
pub struct EvalContext<'a> {
    /// Read a `$variable`.
    pub get_state: &'a dyn Fn(&str) -> Value,
    /// Resolve a reference to another declaration's value: a Query or Mutation result.
    pub resolve_ref: &'a dyn Fn(&str) -> Value,
    /// Extra `$name` bindings that win over `get_state` (the reference injects `$value`).
    pub extra_scope: Option<&'a Object>,
    /// Library functions by name.
    pub functions: Option<&'a HashMap<String, RuntimeFunction>>,
    /// Custom actions: the library schema's `actions` object.
    pub actions: Option<&'a Object>,
    /// Receives runtime errors such as a library function call that evaluated to null.
    pub report_error: Option<&'a dyn Fn(&str)>,
}

impl<'a> EvalContext<'a> {
    /// A context with only state and reference lookups.
    pub fn new(get_state: &'a dyn Fn(&str) -> Value, resolve_ref: &'a dyn Fn(&str) -> Value) -> Self {
        EvalContext { get_state, resolve_ref, extra_scope: None, functions: None, actions: None, report_error: None }
    }

    fn report(&self, message: &str) {
        if let Some(report) = self.report_error {
            report(message);
        }
    }
}

/// Schema knowledge for evaluation: which props are reactive (`$binding`) props.
#[derive(Clone, Copy)]
pub struct SchemaContext<'a> {
    /// `(component, prop)` → whether the prop keeps its `$variable` binding.
    pub is_reactive: &'a dyn Fn(&str, &str) -> bool,
}

fn reactive_assign(target: &str, expr: AstNode) -> Value {
    let mut obj = Object::new();
    obj.insert("__reactive", Value::string("assign"));
    obj.insert("target", Value::string(target));
    obj.insert("expr", Value::Ast(Box::new(expr)));
    Value::Object(obj)
}

/// The target of a `{__reactive: "assign"}` marker, if `value` is one.
pub fn reactive_assign_target(value: &Value) -> Option<String> {
    match value {
        Value::Object(o) if matches!(o.get("__reactive"), Some(Value::String(s)) if s == "assign") => {
            Some(o.get("target").map(Value::to_js_string).unwrap_or_else(|| "undefined".into()))
        }
        _ => None,
    }
}

/// True for an evaluated action plan (`{ steps: [...] }`).
pub fn is_action_plan(value: &Value) -> bool {
    matches!(value, Value::Object(o) if matches!(o.get("steps"), Some(Value::Array(_))))
}

fn plan(steps: Vec<Value>) -> Value {
    let mut obj = Object::new();
    obj.insert("steps", Value::Array(steps));
    Value::Object(obj)
}

/// Drop the custom steps no real call made, so data cannot pose as a custom action.
fn own_steps(value: Value) -> Value {
    let Value::Object(mut obj) = value else { return value };
    if let Some(Value::Array(steps)) = obj.get_mut("steps") {
        steps.retain(|s| match s {
            Value::Object(step) => {
                !matches!(step.get("type"), Some(Value::String(t)) if t == "custom_action") || step.branded
            }
            Value::Element(_) => true,
            _ => true,
        });
    }
    Value::Object(obj)
}

const STRING_METHODS: [&str; 49] = [
    "at", "charAt", "charCodeAt", "codePointAt", "concat", "endsWith", "includes", "indexOf", "lastIndexOf",
    "localeCompare", "match", "matchAll", "normalize", "padEnd", "padStart", "repeat", "replace", "replaceAll",
    "search", "slice", "split", "startsWith", "substring", "substr", "toLocaleLowerCase", "toLocaleUpperCase",
    "toLowerCase", "toUpperCase", "trim", "trimEnd", "trimStart", "trimLeft", "trimRight", "isWellFormed",
    "toWellFormed", "anchor", "big", "blink", "bold", "fixed", "fontcolor", "fontsize", "italics", "link", "small",
    "strike", "sub", "sup", "toString",
];
const ARRAY_METHODS: [&str; 38] = [
    "at", "concat", "copyWithin", "entries", "every", "fill", "filter", "find", "findIndex", "findLast",
    "findLastIndex", "flat", "flatMap", "forEach", "includes", "indexOf", "join", "keys", "lastIndexOf", "map", "pop",
    "push", "reduce", "reduceRight", "reverse", "shift", "slice", "some", "sort", "splice", "toLocaleString",
    "toReversed", "toSorted", "toSpliced", "toString", "unshift", "values", "with",
];
const NUMBER_METHODS: [&str; 3] = ["toExponential", "toFixed", "toPrecision"];

fn inherited(key: &str, own_methods: &[&str]) -> Value {
    if key == "__proto__" {
        Value::Object(Object::new())
    } else if own_methods.contains(&key) || js::OBJECT_PROTOTYPE_KEYS.contains(&key) {
        Value::Function(key.to_owned())
    } else {
        Value::Undefined
    }
}

/// `value[key]` for any non-null JavaScript value.
fn get_member(value: &Value, key: &str) -> Value {
    match value {
        Value::Undefined | Value::Null | Value::Function(_) => Value::Undefined,
        Value::String(s) => {
            if key == "length" {
                return Value::Number(s.encode_utf16().count() as f64);
            }
            if let Some(i) = js::array_index(key) {
                return match s.encode_utf16().nth(i as usize) {
                    Some(unit) => Value::String(String::from_utf16_lossy(&[unit])),
                    None => Value::Undefined,
                };
            }
            inherited(key, &STRING_METHODS)
        }
        Value::Number(_) => inherited(key, &NUMBER_METHODS),
        Value::Bool(_) => inherited(key, &[]),
        Value::Array(items) => {
            if key == "length" {
                return Value::Number(items.len() as f64);
            }
            if let Some(i) = js::array_index(key) {
                return items.get(i as usize).cloned().unwrap_or(Value::Undefined);
            }
            inherited(key, &ARRAY_METHODS)
        }
        Value::Object(obj) => get_property(obj, key),
        Value::Element(_) | Value::Ast(_) => {
            let entries = value.plain_entries().unwrap_or_default();
            match entries.into_iter().find(|(k, _)| k == key) {
                Some((_, v)) => v,
                None => inherited(key, &[]),
            }
        }
    }
}

/// JavaScript `==`. Two distinct objects are never equal; the reference compares object
/// identity, which owned values do not have, so an object compared with itself is also
/// unequal here.
pub fn loose_equals(a: &Value, b: &Value) -> bool {
    use Value as V;
    match (a, b) {
        (V::Undefined | V::Null, V::Undefined | V::Null) => true,
        (V::Undefined | V::Null, _) | (_, V::Undefined | V::Null) => false,
        (V::Number(x), V::Number(y)) => x == y,
        (V::String(x), V::String(y)) => x == y,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::Number(x), V::String(s)) | (V::String(s), V::Number(x)) => *x == js::string_to_number(s),
        (V::Bool(x), other) | (other, V::Bool(x)) => loose_equals(&V::Number(f64::from(u8::from(*x))), other),
        (V::Number(_) | V::String(_), other) if other.type_of() != "number" && other.type_of() != "string" => {
            loose_equals(a, &V::String(other.to_js_string()))
        }
        (other, V::Number(_) | V::String(_)) => loose_equals(&V::String(other.to_js_string()), b),
        _ => false,
    }
}

/// `Math.min` / `Math.max` on two numbers: NaN wins.
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a == 0.0 && b == 0.0 && (a.is_sign_negative() || b.is_sign_negative()) { -0.0 } else { a.min(b) }
}

fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a == 0.0 && b == 0.0 && (a.is_sign_positive() || b.is_sign_positive()) { 0.0 } else { a.max(b) }
}

/// A field path on a value; `"state.name"` reads `value.state.name`.
fn resolve_field(obj: &Value, path: &str) -> Value {
    if path.is_empty() || obj.is_nullish() {
        return Value::Undefined;
    }
    if !path.contains('.') {
        return get_member(obj, path);
    }
    let mut cur = obj.clone();
    for part in path.split('.') {
        if cur.is_nullish() {
            return Value::Undefined;
        }
        cur = get_member(&cur, part);
    }
    cur
}

fn elementwise(value: &Value, f: &dyn Fn(f64) -> f64) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|item| elementwise(item, f)).collect()),
        other => Value::Number(f(to_number(other))),
    }
}

/// A stable merge sort. `Array.prototype.sort` is stable, treats a NaN comparison as
/// equal and moves `undefined` to the end without comparing it.
fn stable_sort(items: Vec<Value>, cmp: &dyn Fn(&Value, &Value) -> f64) -> Vec<Value> {
    let (mut defined, undefined): (Vec<Value>, Vec<Value>) =
        items.into_iter().partition(|v| !matches!(v, Value::Undefined));
    let mut width = 1;
    let n = defined.len();
    let mut buffer: Vec<Value> = Vec::with_capacity(n);
    while width < n {
        let mut start = 0;
        while start < n {
            let mid = (start + width).min(n);
            let end = (start + 2 * width).min(n);
            let (mut i, mut j) = (start, mid);
            while i < mid && j < end {
                if cmp(&defined[j], &defined[i]) < 0.0 {
                    buffer.push(defined[j].clone());
                    j += 1;
                } else {
                    buffer.push(defined[i].clone());
                    i += 1;
                }
            }
            buffer.extend_from_slice(&defined[i..mid]);
            buffer.extend_from_slice(&defined[j..end]);
            start = end;
        }
        std::mem::swap(&mut defined, &mut buffer);
        buffer.clear();
        width *= 2;
    }
    defined.extend(undefined);
    defined
}

fn or_empty(v: &Value) -> String {
    if v.is_nullish() { String::new() } else { v.to_js_string() }
}

fn call_builtin(name: &str, args: &Object) -> Value {
    let arg = |key: &str| args.get(key).cloned().unwrap_or(Value::Undefined);
    let sum = |items: &[Value]| items.iter().fold(0.0, |acc, v| acc + to_number(v));
    match name {
        "Count" => Value::Number(arg("array").as_array().map_or(0.0, |a| a.len() as f64)),
        "First" | "Last" => match arg("array") {
            Value::Array(items) => {
                let item = if name == "First" { items.first() } else { items.last() };
                item.filter(|v| !v.is_nullish()).cloned().unwrap_or(Value::Null)
            }
            _ => Value::Null,
        },
        "Sum" => Value::Number(arg("numbers").as_array().map_or(0.0, sum)),
        "Avg" => Value::Number(match arg("numbers").as_array() {
            Some(items) if !items.is_empty() => sum(items) / items.len() as f64,
            _ => 0.0,
        }),
        "Min" | "Max" => Value::Number(match arg("numbers").as_array() {
            Some(items) if !items.is_empty() => {
                let pick = if name == "Min" { js_min } else { js_max };
                items.iter().fold(to_number(&items[0]), |acc, v| pick(acc, to_number(v)))
            }
            _ => 0.0,
        }),
        "Sort" => {
            let Value::Array(items) = arg("array") else { return arg("array") };
            let field = or_empty(&arg("field"));
            let direction = arg("direction");
            let desc = !direction.is_nullish() && direction.to_js_string() == "desc";
            let numeric = |v: &Value| match v {
                Value::Number(_) => true,
                Value::String(s) => !s.is_empty() && !js::string_to_number(s).is_nan(),
                _ => false,
            };
            let key = |v: &Value| if field.is_empty() { v.clone() } else { resolve_field(v, &field) };
            Value::Array(stable_sort(items, &|a, b| {
                let (av, bv) = (key(a), key(b));
                let diff = if numeric(&av) && numeric(&bv) {
                    to_number(&av) - to_number(&bv)
                } else {
                    js::locale_compare(&or_empty(&av), &or_empty(&bv)) as i8 as f64
                };
                if desc { -diff } else { diff }
            }))
        }
        "Filter" => {
            let Value::Array(items) = arg("array") else { return Value::Array(Vec::new()) };
            let field = or_empty(&arg("field"));
            let operator = arg("operator");
            let operator = if operator.is_nullish() { "==".to_owned() } else { operator.to_js_string() };
            let value = arg("value");
            Value::Array(
                items
                    .into_iter()
                    .filter(|item| {
                        let v = if field.is_empty() { item.clone() } else { resolve_field(item, &field) };
                        match operator.as_str() {
                            "==" => loose_equals(&v, &value),
                            "!=" => !loose_equals(&v, &value),
                            ">" => to_number(&v) > to_number(&value),
                            "<" => to_number(&v) < to_number(&value),
                            ">=" => to_number(&v) >= to_number(&value),
                            "<=" => to_number(&v) <= to_number(&value),
                            "contains" => or_empty(&v).contains(&or_empty(&value)),
                            _ => false,
                        }
                    })
                    .collect(),
            )
        }
        "Round" => {
            let decimals = arg("decimals");
            let factor = js::pow10(if decimals.is_nullish() { 0.0 } else { to_number(&decimals) });
            elementwise(&arg("number"), &|n| js::math_round(n * factor) / factor)
        }
        "Abs" => elementwise(&arg("number"), &f64::abs),
        "Floor" => elementwise(&arg("number"), &f64::floor),
        "Ceil" => elementwise(&arg("number"), &f64::ceil),
        _ => Value::Null,
    }
}

fn builtin_params(name: &str) -> Vec<ParamDef> {
    BUILTIN_FUNCTIONS
        .iter()
        .chain(BUILTIN_STEPS.iter())
        .find(|(n, _, _)| *n == name)
        .map(|(_, params, _)| *params)
        .unwrap_or(if name == "Action" { &["steps"] } else { &[] })
        .iter()
        .map(|p| ParamDef { name: (*p).to_owned(), required: false, default_value: None, schema: None })
        .collect()
}

/// A call's args by name, evaluated. The parser names them in `mappedProps`; a bare AST
/// is named here.
fn evaluate_args(
    args: &[AstNode],
    mapped: Option<&JsMap<AstNode>>,
    params: &[ParamDef],
    ctx: &EvalContext,
) -> Result<Object, EvalError> {
    let named;
    let named = match mapped {
        Some(mapped) => mapped,
        None => {
            named = name_args(args, params);
            &named
        }
    };
    let mut out = Object::new();
    for (key, node) in named.iter() {
        out.insert(key, evaluate(node, ctx, None)?);
    }
    Ok(out)
}

fn schema_keys(schema: &Value, key: &str) -> Vec<String> {
    match schema.as_object().and_then(|s| s.get(key)) {
        Some(Value::Object(props)) => props.keys().map(str::to_owned).collect(),
        Some(Value::Array(items)) => items.iter().map(Value::to_js_string).collect(),
        _ => Vec::new(),
    }
}

/// A library call's args; an explicit null for an optional param is omitted so its
/// default applies.
fn call_args(
    args: &[AstNode],
    mapped: Option<&JsMap<AstNode>>,
    params: &Value,
    ctx: &EvalContext,
) -> Result<Object, EvalError> {
    let defs: Vec<ParamDef> = schema_keys(params, "properties")
        .into_iter()
        .map(|name| ParamDef { name, required: false, default_value: None, schema: None })
        .collect();
    let mut out = evaluate_args(args, mapped, &defs, ctx)?;
    let required = schema_keys(params, "required");
    let nulls: Vec<String> =
        out.iter().filter(|(k, v)| v.is_null() && !required.iter().any(|r| r == k)).map(|(k, _)| k.to_owned()).collect();
    for key in nulls {
        out.remove(&key);
    }
    Ok(out)
}

fn misses_required(args: &Object, params: &Value) -> bool {
    let properties = params.as_object().and_then(|p| p.get("properties")).and_then(Value::as_object);
    schema_keys(params, "required").iter().any(|key| {
        args.get(key).is_none_or(Value::is_nullish)
            && schema_default(properties.and_then(|props| props.get(key))).is_none()
    })
}

/// Validate a value against a schema, reporting each problem. `strict` turns any
/// reported problem into `Invalid` instead of falling back to a default.
fn check_value(
    value: &Value,
    schema: &Value,
    name: &str,
    path: &str,
    ctx: &EvalContext,
    strict: bool,
) -> Result<Value, Invalid> {
    let mut sink = ValidationSink { cat: None, errors: Vec::new(), partial: false, current_statement_id: None };
    let checked = validate_schema_value(value, Some(schema), name, path, &mut sink);
    for e in &sink.errors {
        ctx.report(&format!("@{name}: {}", e.message));
    }
    if strict && !sink.errors.is_empty() {
        return Err(Invalid);
    }
    checked.map(|cleaned| cleaned.unwrap_or_else(|| value.clone()))
}

fn evaluate_lazy_step(name: &str, args: &[AstNode]) -> Option<Value> {
    let mut step = Object::new();
    match name {
        "Run" => {
            let Some(AstNode::RuntimeRef { n, ref_type }) = args.first() else { return None };
            step.insert("type", Value::string("run"));
            step.insert("statementId", Value::string(n));
            step.insert("refType", Value::string(ref_type.as_str()));
        }
        "Set" => {
            let (Some(AstNode::StateRef(target)), Some(value)) = (args.first(), args.get(1)) else { return None };
            step.insert("type", Value::string("set"));
            step.insert("target", Value::string(target));
            step.insert("valueAST", Value::Ast(Box::new(value.clone())));
        }
        "Reset" => {
            let targets: Vec<Value> = args
                .iter()
                .filter_map(|a| if let AstNode::StateRef(n) = a { Some(Value::string(n)) } else { None })
                .collect();
            if targets.is_empty() {
                return None;
            }
            step.insert("type", Value::string("reset"));
            step.insert("targets", Value::Array(targets));
        }
        _ => return None,
    }
    Some(Value::Object(step))
}

/// A step call is a one-step plan, an invalid step an empty plan; `Action([...])` flattens.
fn evaluate_action_call(
    name: &str,
    args: &[AstNode],
    mapped: Option<&JsMap<AstNode>>,
    ctx: &EvalContext,
) -> Result<Value, EvalError> {
    if name == "Action" {
        let list = match args.first() {
            Some(first) => evaluate(first, ctx, None)?,
            None => Value::Array(Vec::new()),
        };
        let mut steps = Vec::new();
        if let Value::Array(items) = list {
            for item in items {
                match item {
                    Value::Object(mut obj) if is_action_plan(&Value::Object(obj.clone())) => {
                        if let Some(Value::Array(inner)) = obj.remove("steps") {
                            steps.extend(inner);
                        }
                    }
                    Value::Object(obj) if obj.contains_key("type") => steps.push(Value::Object(obj)),
                    Value::Element(el) => steps.push(Value::Element(el)),
                    _ => {}
                }
            }
        }
        return Ok(own_steps(plan(steps)));
    }
    let step = match name {
        "ToAssistant" => {
            let named = evaluate_args(args, mapped, &builtin_params(name), ctx)?;
            let mut step = Object::new();
            step.insert("type", Value::string("continue_conversation"));
            step.insert("message", Value::String(named.get("message").map(or_empty).unwrap_or_default()));
            let context = named.get("context").cloned().unwrap_or(Value::Undefined);
            step.insert("context", if context.is_nullish() { Value::Undefined } else { context });
            Some(Value::Object(step))
        }
        "OpenUrl" => {
            let named = evaluate_args(args, mapped, &builtin_params(name), ctx)?;
            let mut step = Object::new();
            step.insert("type", Value::string("open_url"));
            step.insert("url", Value::String(named.get("url").map(or_empty).unwrap_or_default()));
            Some(Value::Object(step))
        }
        _ => evaluate_lazy_step(name, args),
    };
    Ok(plan(step.into_iter().collect()))
}

/// Replace every `Ref(var_name)` in a template with a literal value, so deferred
/// expressions (action steps evaluated at click time) keep the loop item.
fn substitute_ref(node: &AstNode, var_name: &str, value: &Value) -> AstNode {
    let sub = |n: &AstNode| substitute_ref(n, var_name, value);
    let boxed = |n: &AstNode| Box::new(substitute_ref(n, var_name, value));
    match node {
        AstNode::Ref(n) if n == var_name => AstNode::from_literal(value),
        AstNode::Member { obj, field } => {
            let sub_obj = sub(obj);
            if let AstNode::Obj(entries) = &sub_obj {
                if let Some((_, hit)) = entries.iter().find(|(k, _)| k == field) {
                    return hit.clone();
                }
            }
            AstNode::Member { obj: Box::new(sub_obj), field: field.clone() }
        }
        AstNode::Index { obj, index } => AstNode::Index { obj: boxed(obj), index: boxed(index) },
        AstNode::BinOp { op, left, right } => AstNode::BinOp { op: op.clone(), left: boxed(left), right: boxed(right) },
        AstNode::UnaryOp { op, operand } => AstNode::UnaryOp { op: op.clone(), operand: boxed(operand) },
        AstNode::Ternary { cond, then, els } => {
            AstNode::Ternary { cond: boxed(cond), then: boxed(then), els: boxed(els) }
        }
        AstNode::Arr(els) => AstNode::Arr(els.iter().map(sub).collect()),
        AstNode::Obj(entries) => AstNode::Obj(entries.iter().map(|(k, v)| (k.clone(), sub(v))).collect()),
        AstNode::Comp { name, args, mapped_props, is_fn, component_id } => AstNode::Comp {
            name: name.clone(),
            args: args.iter().map(sub).collect(),
            mapped_props: mapped_props.as_ref().map(|m| m.iter().map(|(k, v)| (k, sub(v))).collect()),
            is_fn: *is_fn,
            component_id: component_id.clone(),
        },
        AstNode::Assign { target, value: v } => AstNode::Assign { target: target.clone(), value: boxed(v) },
        other => other.clone(),
    }
}

/// `@Each(array, varName, template)`: the template evaluated once per item.
fn evaluate_each(args: &[AstNode], ctx: &EvalContext, schema: Option<&SchemaContext>) -> Result<Value, EvalError> {
    if args.len() < 3 {
        return Ok(Value::Array(Vec::new()));
    }
    let Value::Array(items) = evaluate(&args[0], ctx, None)? else {
        return Ok(Value::Array(Vec::new()));
    };
    let var_name = match &args[1] {
        AstNode::Ref(n) => n.as_str(),
        AstNode::Str(v) => v.as_str(),
        _ => "",
    };
    if var_name.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        let substituted = substitute_ref(&args[2], var_name, item);
        let resolve = |name: &str| if name == var_name { item.clone() } else { (ctx.resolve_ref)(name) };
        let child = EvalContext { resolve_ref: &resolve, ..*ctx };
        let result = evaluate(&substituted, &child, schema)?;
        out.push(match (schema, result) {
            (Some(schema), Value::Element(el)) => Value::Element(Box::new(evaluate_element_inline(&el, &child, schema)?)),
            (_, result) => result,
        });
    }
    Ok(Value::Array(out))
}

/// Evaluate an AST node to a runtime value.
///
/// `schema` enables reactive-prop handling for component calls. The only error is the
/// one case where the reference throws: a call named like an `Object.prototype` member
/// (`@toString(...)`) reaching the evaluator.
pub fn evaluate(node: &AstNode, ctx: &EvalContext, schema: Option<&SchemaContext>) -> Result<Value, EvalError> {
    Ok(match node {
        AstNode::Str(v) => Value::String(v.clone()),
        AstNode::Num(v) => Value::Number(*v),
        AstNode::Bool(v) => Value::Bool(*v),
        AstNode::Null | AstNode::Ph(_) => Value::Null,
        AstNode::StateRef(n) => match ctx.extra_scope.and_then(|scope| scope.get(n)).filter(|v| !v.is_nullish()) {
            Some(v) => v.clone(),
            None => (ctx.get_state)(n),
        },
        AstNode::Ref(n) | AstNode::RuntimeRef { n, .. } => (ctx.resolve_ref)(n),
        AstNode::Arr(els) => {
            Value::Array(els.iter().map(|el| evaluate(el, ctx, None)).collect::<Result<Vec<_>, _>>()?)
        }
        AstNode::Obj(entries) => {
            let mut obj = Object::new();
            for (k, v) in entries {
                obj.insert(k.clone(), evaluate(v, ctx, None)?);
            }
            Value::normalize_object(obj)
        }
        AstNode::Comp { name, args, mapped_props, component_id, .. } => {
            let mapped = mapped_props.as_ref();
            if is_builtin_function(name) {
                if name == "Each" {
                    return evaluate_each(args, ctx, schema);
                }
                return Ok(call_builtin(name, &evaluate_args(args, mapped, &builtin_params(name), ctx)?));
            }
            if js::OBJECT_PROTOTYPE_KEYS.contains(&name.as_str()) {
                evaluate_args(args, mapped, &[], ctx)?;
                return Err(EvalError("builtin.fn is not a function".into()));
            }
            if is_builtin_step(name) {
                return evaluate_action_call(name, args, mapped, ctx);
            }
            if let Some(def) = ctx.functions.and_then(|fns| fns.get(name)) {
                return call_function(name, def, args, mapped, ctx);
            }
            if let Some(def) = ctx.actions.and_then(|acts| acts.get(name)) {
                let params = def.as_object().and_then(|d| d.get("params")).cloned().unwrap_or(Value::Undefined);
                let named = call_args(args, mapped, &params, ctx)?;
                if misses_required(&named, &params) {
                    return Ok(plan(Vec::new()));
                }
                let Ok(checked) = check_value(&Value::Object(named), &params, name, "", ctx, true) else {
                    return Ok(plan(Vec::new()));
                };
                let mut step = Object::new();
                step.insert("type", Value::string("custom_action"));
                step.insert("name", Value::string(name));
                step.insert("params", checked);
                step.branded = true;
                return Ok(plan(vec![Value::Object(step)]));
            }
            let Some(mapped) = mapped else {
                // Catalog components are lowered to elements at parse time; an unmapped
                // call here is one the library does not know.
                return Ok(Value::Null);
            };
            let mut props = Object::new();
            for (key, val) in mapped.iter() {
                let value = match val {
                    AstNode::StateRef(n) if schema.is_some_and(|s| (s.is_reactive)(name, key)) => {
                        reactive_assign(n, AstNode::StateRef("$value".into()))
                    }
                    AstNode::StateRef(n) if schema.is_some() => (ctx.get_state)(n),
                    AstNode::StateRef(_) => Value::Ast(Box::new(val.clone())),
                    other => evaluate(other, ctx, schema)?,
                };
                props.insert(key, value);
            }
            if let Some(schema) = schema {
                let keys: Vec<String> = props.keys().map(str::to_owned).collect();
                for key in keys {
                    let updated = match props.get(&key) {
                        Some(Value::Element(el)) => Value::Element(Box::new(evaluate_element_inline(el, ctx, schema)?)),
                        Some(Value::Array(items)) => Value::Array(
                            items
                                .iter()
                                .map(|item| match item {
                                    Value::Element(el) => {
                                        evaluate_element_inline(el, ctx, schema).map(|e| Value::Element(Box::new(e)))
                                    }
                                    other => Ok(other.clone()),
                                })
                                .collect::<Result<Vec<_>, _>>()?,
                        ),
                        _ => continue,
                    };
                    props.insert(key, updated);
                }
            }
            Value::Element(Box::new(ElementNode {
                statement_id: None,
                component_id: component_id.clone().filter(|id| !id.is_empty()),
                type_name: name.clone(),
                props,
                partial: false,
                has_dynamic_props: Some(true),
            }))
        }
        AstNode::BinOp { op, left, right } => {
            if op == "&&" {
                let l = evaluate(left, ctx, None)?;
                return if l.truthy() { evaluate(right, ctx, None) } else { Ok(l) };
            }
            if op == "||" {
                let l = evaluate(left, ctx, None)?;
                return if l.truthy() { Ok(l) } else { evaluate(right, ctx, None) };
            }
            let l = evaluate(left, ctx, None)?;
            let r = evaluate(right, ctx, None)?;
            let (ln, rn) = (to_number(&l), to_number(&r));
            match op.as_str() {
                // null reads as "" in a concatenation, to avoid "textnull".
                "+" if matches!(l, Value::String(_)) || matches!(r, Value::String(_)) => {
                    Value::String(or_empty(&l) + &or_empty(&r))
                }
                "+" => Value::Number(ln + rn),
                "-" => Value::Number(ln - rn),
                "*" => Value::Number(ln * rn),
                // Division by zero is 0 by design, not Infinity or NaN.
                "/" => Value::Number(if rn == 0.0 { 0.0 } else { ln / rn }),
                "%" => Value::Number(if rn == 0.0 { 0.0 } else { ln % rn }),
                "==" => Value::Bool(loose_equals(&l, &r)),
                "!=" => Value::Bool(!loose_equals(&l, &r)),
                ">" => Value::Bool(ln > rn),
                "<" => Value::Bool(ln < rn),
                ">=" => Value::Bool(ln >= rn),
                "<=" => Value::Bool(ln <= rn),
                _ => Value::Null,
            }
        }
        AstNode::UnaryOp { op, operand } => match op.as_str() {
            "!" => Value::Bool(!evaluate(operand, ctx, None)?.truthy()),
            "-" => Value::Number(-to_number(&evaluate(operand, ctx, None)?)),
            _ => Value::Null,
        },
        AstNode::Ternary { cond, then, els } => {
            return if evaluate(cond, ctx, None)?.truthy() { evaluate(then, ctx, None) } else { evaluate(els, ctx, None) };
        }
        AstNode::Member { obj, field } => {
            let target = evaluate(obj, ctx, None)?;
            match &target {
                Value::Undefined | Value::Null => Value::Null,
                // Array pluck: the field of every element.
                Value::Array(items) if field == "length" => Value::Number(items.len() as f64),
                Value::Array(items) => Value::Array(
                    items
                        .iter()
                        .map(|item| match get_member(item, field) {
                            v if v.is_nullish() => Value::Null,
                            v => v,
                        })
                        .collect(),
                ),
                other => get_member(other, field),
            }
        }
        AstNode::Index { obj, index } => {
            let target = evaluate(obj, ctx, None)?;
            let idx = evaluate(index, ctx, None)?;
            if target.is_nullish() || idx.is_nullish() {
                return Ok(Value::Null);
            }
            match &target {
                Value::Array(items) => {
                    let n = to_number(&idx);
                    if n >= 0.0 && n.fract() == 0.0 && n < items.len() as f64 {
                        items[n as usize].clone()
                    } else {
                        get_member(&target, &js::number_to_string(n))
                    }
                }
                other => get_member(other, &idx.to_js_string()),
            }
        }
        AstNode::Assign { target, value } => reactive_assign(target, (**value).clone()),
    })
}

fn call_function(
    name: &str,
    def: &RuntimeFunction,
    args: &[AstNode],
    mapped: Option<&JsMap<AstNode>>,
    ctx: &EvalContext,
) -> Result<Value, EvalError> {
    let raw = call_args(args, mapped, &def.params, ctx)?;
    if misses_required(&raw, &def.params) {
        return Ok(Value::Null);
    }
    let Ok(Value::Object(checked)) = check_value(&Value::Object(raw), &def.params, name, "", ctx, false) else {
        return Ok(Value::Null);
    };
    let result = match (def.func)(&checked) {
        Ok(result) => result,
        Err(message) => {
            ctx.report(&format!("@{name} threw: {message}"));
            return Ok(Value::Null);
        }
    };
    let Some(returns) = &def.returns else { return Ok(result) };
    Ok(match check_value(&result, returns, name, "/returns", ctx, false) {
        Ok(checked) if !checked.is_nullish() => checked,
        _ => Value::Null,
    })
}

/// How prop evaluation recurses into a nested element.
type RecurseElement<'a> = &'a dyn Fn(&ElementNode) -> Result<ElementNode, EvalError>;

/// Evaluate one prop value: AST nodes are evaluated, nested elements recursed into,
/// reactive markers kept only on reactive props, action plans preserved.
fn evaluate_prop(
    value: &Value,
    ctx: &EvalContext,
    schema: &SchemaContext,
    reactive: bool,
    recurse_element: RecurseElement,
) -> Result<Value, EvalError> {
    let result = evaluate_prop_value(value, ctx, schema, reactive, recurse_element)?;
    Ok(if is_action_plan(&result) { own_steps(result) } else { result })
}

fn state_or_null(ctx: &EvalContext, target: &str) -> Value {
    match (ctx.get_state)(target) {
        v if v.is_nullish() => Value::Null,
        v => v,
    }
}

fn evaluate_prop_value(
    value: &Value,
    ctx: &EvalContext,
    schema: &SchemaContext,
    reactive: bool,
    recurse_element: RecurseElement,
) -> Result<Value, EvalError> {
    let element = |el: &ElementNode| recurse_element(el).map(|e| Value::Element(Box::new(e)));
    match value {
        Value::Ast(node) => {
            if let (AstNode::StateRef(n), true) = (&**node, reactive) {
                return Ok(reactive_assign(n, AstNode::StateRef("$value".into())));
            }
            let result = evaluate(node, ctx, Some(schema))?;
            match &result {
                Value::Element(el) => element(el),
                Value::Array(items) => items
                    .iter()
                    .map(|item| match item {
                        Value::Element(el) => element(el),
                        other => Ok(other.clone()),
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Array),
                other => match reactive_assign_target(other) {
                    Some(target) if !reactive => Ok(state_or_null(ctx, &target)),
                    _ => Ok(result),
                },
            }
        }
        Value::Array(items) => items
            .iter()
            .map(|v| evaluate_prop(v, ctx, schema, reactive, recurse_element))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Value::Element(el) => element(el),
        Value::Object(obj) => {
            if let Some(target) = reactive_assign_target(value) {
                return Ok(if reactive { value.clone() } else { state_or_null(ctx, &target) });
            }
            // An action plan is kept as is: its steps are evaluated at click time.
            if is_action_plan(value) || !obj.values().any(Value::is_object_like) {
                return Ok(value.clone());
            }
            let mut out = Object::new();
            for (k, v) in obj.iter() {
                crate::ast::assign_property(&mut out, k, evaluate_prop(v, ctx, schema, reactive, recurse_element)?);
            }
            Ok(Value::Object(out))
        }
        other => Ok(other.clone()),
    }
}

fn evaluate_element_inline(el: &ElementNode, ctx: &EvalContext, schema: &SchemaContext) -> Result<ElementNode, EvalError> {
    if el.has_dynamic_props == Some(false) {
        return Ok(el.clone());
    }
    let recurse = |child: &ElementNode| evaluate_element_inline(child, ctx, schema);
    let mut props = Object::new();
    for (key, value) in el.props.iter() {
        let reactive = (schema.is_reactive)(&el.type_name, key);
        props.insert(key, evaluate_prop(value, ctx, schema, reactive, &recurse)?);
    }
    Ok(ElementNode { props, ..el.clone() })
}

/// A structured error from the pipeline, meant to be sent back to the model.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OpenUIError {
    /// `"parser"`, `"runtime"`, `"query"` or `"mutation"`.
    pub source: String,
    pub code: String,
    pub message: String,
    pub statement_id: Option<String>,
    pub component: Option<String>,
    pub path: Option<String>,
    pub tool_name: Option<String>,
    pub hint: Option<String>,
    /// `"warning"` when the program still renders.
    pub severity: Option<String>,
}

impl Serialize for OpenUIError {
    /// Keys in the order the reference writes them, which differs by source.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        map.serialize_entry("source", &self.source)?;
        map.serialize_entry("code", &self.code)?;
        let message = ("message", Some(&self.message));
        let fields = if self.source == "runtime" {
            [
                ("component", self.component.as_ref()),
                ("statementId", self.statement_id.as_ref()),
                message,
                ("path", self.path.as_ref()),
                ("toolName", self.tool_name.as_ref()),
                ("severity", self.severity.as_ref()),
                ("hint", self.hint.as_ref()),
            ]
        } else {
            [
                message,
                ("component", self.component.as_ref()),
                ("path", self.path.as_ref()),
                ("statementId", self.statement_id.as_ref()),
                ("toolName", self.tool_name.as_ref()),
                ("severity", self.severity.as_ref()),
                ("hint", self.hint.as_ref()),
            ]
        };
        for (key, value) in fields {
            if let Some(value) = value {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

/// Everything tree evaluation needs.
pub struct EvalTreeContext<'a> {
    pub ctx: EvalContext<'a>,
    pub schema: SchemaContext<'a>,
    /// Runtime errors found while evaluating props are appended here.
    pub errors: Option<&'a RefCell<Vec<OpenUIError>>>,
}

/// Evaluate every AST node in an element tree's props. A prop whose evaluation fails
/// keeps its raw value and an error is recorded.
pub fn evaluate_element_props(el: &ElementNode, tree: &EvalTreeContext) -> ElementNode {
    if el.has_dynamic_props == Some(false) {
        return el.clone();
    }
    let recurse = |child: &ElementNode| Ok(evaluate_element_props(child, tree));
    let mut props = Object::new();
    for (key, value) in el.props.iter() {
        let report = |message: &str| {
            if let Some(errors) = tree.errors {
                errors.borrow_mut().push(OpenUIError {
                    source: "runtime".into(),
                    code: "runtime-error".into(),
                    component: Some(el.type_name.clone()),
                    statement_id: el.statement_id.clone(),
                    message: format!("Evaluating prop \"{key}\" on {} failed: {message}", el.type_name),
                    hint: Some(format!("Check the expression used for prop \"{key}\"")),
                    ..OpenUIError::default()
                });
            }
        };
        // Library function calls and actions that fail report why here.
        let prop_ctx = if tree.ctx.functions.is_some() || tree.ctx.actions.is_some() {
            EvalContext { report_error: Some(&report), ..tree.ctx }
        } else {
            tree.ctx
        };
        let reactive = (tree.schema.is_reactive)(&el.type_name, key);
        match evaluate_prop(value, &prop_ctx, &tree.schema, reactive, &recurse) {
            Ok(evaluated) => props.insert(key, evaluated),
            Err(e) => {
                props.insert(key, value.clone());
                report(&e.0);
            }
        }
    }
    ElementNode { props, ..el.clone() }
}

/// Evaluate a parse result's root, or the component its `rootExpression` picks.
pub fn evaluate_root(result: &ParseResult, tree: &EvalTreeContext) -> Option<ElementNode> {
    if let Some(root) = &result.root {
        return Some(evaluate_element_props(root, tree));
    }
    let expr = result.root_expression.as_ref()?;
    if let Ok(Value::Element(el)) = evaluate(expr, &tree.ctx, Some(&tree.schema)) {
        return Some(evaluate_element_props(&el, tree));
    }
    if let Some(errors) = tree.errors {
        errors.borrow_mut().push(OpenUIError {
            source: "runtime".into(),
            code: "no-root".into(),
            statement_id: Some("root".into()),
            message: "root does not evaluate to a component".into(),
            ..OpenUIError::default()
        });
    }
    None
}

/// The host side of a program: results of its `Query` and `Mutation` statements.
///
/// This crate executes no tools. Implement this to supply results you fetched yourself.
/// With the default methods a query reads as its declared defaults (the third `Query`
/// argument, as in the reference before a fetch resolves) and a mutation as
/// `{status: "idle"}`.
pub trait ProgramHost {
    /// The current result of the query statement `statement_id`, if one is available.
    fn query_result(&self, _statement_id: &str) -> Option<Value> {
        None
    }

    /// The current result of the mutation statement `statement_id`.
    fn mutation_result(&self, _statement_id: &str) -> Option<Value> {
        None
    }

    /// Whether `prop` of `component` is a reactive (`$binding`) prop.
    fn is_reactive(&self, _component: &str, _prop: &str) -> bool {
        false
    }

    /// Implementations of the library's functions, by name.
    fn functions(&self) -> Option<&HashMap<String, RuntimeFunction>> {
        None
    }

    /// The library's custom actions: the `actions` object of its JSON Schema.
    fn actions(&self) -> Option<&Object> {
        None
    }
}

/// A host with no data: queries read as their defaults.
pub struct NoHost;

impl ProgramHost for NoHost {}

/// The outcome of [`evaluate_program`].
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluated {
    /// The evaluated tree, or `None` when the program has no renderable root.
    pub root: Option<ElementNode>,
    /// Runtime errors found on the way.
    pub errors: Vec<OpenUIError>,
}

/// Evaluate a parsed program to a concrete element tree.
///
/// `state` overrides the program's `$variable` defaults. Query and Mutation results come
/// from `host`.
pub fn evaluate_program(result: &ParseResult, state: &Object, host: &dyn ProgramHost) -> Evaluated {
    let errors = RefCell::new(Vec::new());
    let get_state = |name: &str| {
        state.get(name).or_else(|| result.state_declarations.get(name)).cloned().unwrap_or(Value::Undefined)
    };
    let null_ref = |_: &str| Value::Null;
    let resolve_ref = |name: &str| {
        if let Some(mutation) = result.mutation_statements.iter().find(|m| m.statement_id == name) {
            return host.mutation_result(&mutation.statement_id).unwrap_or_else(|| {
                let mut idle = Object::new();
                idle.insert("status", Value::string("idle"));
                Value::Object(idle)
            });
        }
        let Some(query) = result.query_statements.iter().find(|q| q.statement_id == name) else {
            return Value::Undefined;
        };
        host.query_result(name).unwrap_or_else(|| match &query.defaults_ast {
            Some(defaults) => {
                evaluate(defaults, &EvalContext::new(&get_state, &null_ref), None).unwrap_or(Value::Null)
            }
            None => Value::Null,
        })
    };
    let is_reactive = |component: &str, prop: &str| host.is_reactive(component, prop);
    let tree = EvalTreeContext {
        ctx: EvalContext {
            functions: host.functions(),
            actions: host.actions(),
            ..EvalContext::new(&get_state, &resolve_ref)
        },
        schema: SchemaContext { is_reactive: &is_reactive },
        errors: Some(&errors),
    };
    let root = evaluate_root(result, &tree);
    Evaluated { root, errors: errors.into_inner() }
}
