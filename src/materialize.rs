//! Schema-aware materialisation: one pass that resolves references, maps positional
//! args to named props, validates, applies defaults and lowers literals to plain values.
//! Runtime expressions stay AST.

use std::collections::{HashMap, HashSet};

use crate::ast::{AstNode, RefType, assign_property, is_ast_node, is_element_node};
use crate::builtins::{CallDef, CallKind, ParamDef, is_reserved_call};
use crate::js::MAX_DEPTH;
use crate::validation::{
    Invalid, ParamMap, ValidationIssue, ValidationSink, build_params_signature, has_property, resolve_invalid,
    validate_schema_value,
};
use crate::value::{ElementNode, JsMap, Object, Value};

/// How many nested materialisation steps are followed before the rest is `null`.
const MAX_MATERIALIZE_DEPTH: usize = MAX_DEPTH + 56;

/// How much one parse may expand: reference lookups, plus nodes copied when a statement
/// is used again. A statement used twice appears twice in the output tree, so a chain of
/// statements that each use the next one twice doubles in size at every link. The
/// reference shares the objects instead and fails later (or never returns); here the
/// references past the budget are `null`.
const EXPANSION_BUDGET: usize = 4_000_000;

fn value_weight(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(value_weight).sum::<usize>(),
        Value::Object(obj) => 1 + obj.values().map(value_weight).sum::<usize>(),
        Value::Element(el) => 1 + el.props.values().map(value_weight).sum::<usize>(),
        Value::Ast(node) => ast_weight(node),
        _ => 1,
    }
}

fn ast_weight(node: &AstNode) -> usize {
    let mut n = 0;
    node.walk(&mut |_| n += 1);
    n
}

/// State of one materialisation pass over a program.
pub(crate) struct MaterializeCtx<'a> {
    pub syms: &'a HashMap<&'a str, &'a AstNode>,
    pub sink: ValidationSink<'a>,
    pub unres: Vec<String>,
    visited: HashSet<String>,
    /// Statement ids in order, and which of them no reference has reached yet.
    pub unreached_order: Vec<String>,
    pub unreached: HashSet<String>,
    memo_value: HashMap<String, (Value, usize)>,
    memo_expr: HashMap<String, (AstNode, usize)>,
    depth: usize,
    budget: usize,
}

impl<'a> MaterializeCtx<'a> {
    pub fn new(syms: &'a HashMap<&'a str, &'a AstNode>, cat: Option<&'a ParamMap>, partial: bool) -> Self {
        MaterializeCtx {
            syms,
            sink: ValidationSink { cat, errors: Vec::new(), partial, current_statement_id: None },
            unres: Vec::new(),
            visited: HashSet::new(),
            unreached_order: Vec::new(),
            unreached: HashSet::new(),
            memo_value: HashMap::new(),
            memo_expr: HashMap::new(),
            depth: 0,
            budget: EXPANSION_BUDGET,
        }
    }

    /// Take `cost` from the expansion budget; false once it is spent.
    fn spend(&mut self, cost: usize) -> bool {
        match self.budget.checked_sub(cost) {
            Some(left) => {
                self.budget = left;
                true
            }
            None => {
                self.budget = 0;
                false
            }
        }
    }

    fn call_def(&self, name: &str) -> Option<&'a CallDef> {
        self.sink.cat.and_then(|cat| cat.call_def(name))
    }

    /// Registry calls and reserved calls stay AST for the runtime.
    fn is_runtime_call(&self, name: &str) -> bool {
        self.call_def(name).is_some() || is_reserved_call(name)
    }

    fn available(&self) -> Option<Vec<String>> {
        self.sink.cat.map(|cat| cat.component_names().map(str::to_owned).collect())
    }

    /// Run `f` with the current statement set to `id`, so issues it reports name it.
    pub fn with_statement<R>(&mut self, id: &str, f: impl FnOnce(&mut Self) -> R) -> R {
        let prev = self.sink.current_statement_id.replace(id.to_owned());
        let out = f(self);
        self.sink.current_statement_id = prev;
        out
    }
}

/// True if a prop value holds anything that needs runtime evaluation.
pub fn contains_dynamic_value(v: &Value) -> bool {
    if is_ast_node(v) {
        return true;
    }
    match v {
        Value::Array(items) => items.iter().any(contains_dynamic_value),
        Value::Element(el) => {
            el.has_dynamic_props.unwrap_or_else(|| el.props.values().any(contains_dynamic_value))
        }
        Value::Object(obj) => {
            if is_element_node(v) {
                return match obj.get("hasDynamicProps") {
                    Some(flag) if !flag.is_nullish() => flag.truthy(),
                    _ => match obj.get("props") {
                        Some(Value::Object(props)) => props.values().any(contains_dynamic_value),
                        Some(Value::Array(props)) => props.iter().any(contains_dynamic_value),
                        _ => false,
                    },
                };
            }
            // A `{steps: [...]}` literal is evaluated too, so data cannot pose as action steps.
            matches!(obj.get("steps"), Some(Value::Array(_))) || obj.values().any(contains_dynamic_value)
        }
        _ => false,
    }
}

/// Tag an element with the statement it came from.
pub(crate) fn set_statement_id(value: &mut Value, id: &str) {
    match value {
        Value::Element(el) => el.statement_id = Some(id.to_owned()),
        Value::Object(obj) => obj.insert("statementId", Value::string(id)),
        _ => {}
    }
}

/// A reference that cannot be followed: unknown, or part of a cycle.
fn unresolvable(name: &str, ctx: &MaterializeCtx) -> bool {
    ctx.visited.contains(name) || !ctx.syms.contains_key(name)
}

/// A reference to a Query or Mutation statement is resolved at runtime.
fn runtime_ref(name: &str, target: &AstNode) -> Option<AstNode> {
    match target {
        AstNode::Comp { name: callee, .. } if is_reserved_call(callee) => Some(AstNode::RuntimeRef {
            n: name.to_owned(),
            ref_type: if callee == "Mutation" { RefType::Mutation } else { RefType::Query },
        }),
        _ => None,
    }
}

// A statement used many times materialises once and reports its errors once. A result
// that met an unresolved or cyclic reference depends on the path, so it is not cached.
fn resolve_ref_value(name: &str, ctx: &mut MaterializeCtx) -> Value {
    if unresolvable(name, ctx) {
        ctx.unres.push(name.to_owned());
        return Value::Null;
    }
    let target = ctx.syms[name];
    ctx.unreached.remove(name);
    if let Some(node) = runtime_ref(name, target) {
        return Value::Ast(Box::new(node));
    }
    let cost = ctx.memo_value.get(name).map_or(1, |(_, weight)| *weight);
    if !ctx.spend(cost) {
        return Value::Null;
    }
    if let Some((hit, _)) = ctx.memo_value.get(name) {
        return hit.clone();
    }
    ctx.visited.insert(name.to_owned());
    let value = ctx.with_statement(name, |ctx| {
        let unres_before = ctx.unres.len();
        let mut value = materialize_value(target, ctx);
        if is_element_node(&value) {
            set_statement_id(&mut value, name);
        }
        if ctx.unres.len() == unres_before {
            ctx.memo_value.insert(name.to_owned(), (value.clone(), value_weight(&value)));
        }
        value
    });
    ctx.visited.remove(name);
    value
}

fn resolve_ref_expr(name: &str, ctx: &mut MaterializeCtx) -> AstNode {
    if unresolvable(name, ctx) {
        ctx.unres.push(name.to_owned());
        return AstNode::Ph(name.to_owned());
    }
    let target = ctx.syms[name];
    ctx.unreached.remove(name);
    if let Some(node) = runtime_ref(name, target) {
        return node;
    }
    let cost = ctx.memo_expr.get(name).map_or(1, |(_, weight)| *weight);
    if !ctx.spend(cost) {
        return AstNode::Null;
    }
    if let Some((hit, _)) = ctx.memo_expr.get(name) {
        return hit.clone();
    }
    ctx.visited.insert(name.to_owned());
    let node = ctx.with_statement(name, |ctx| {
        let unres_before = ctx.unres.len();
        let node = materialize_expr(target, ctx);
        if ctx.unres.len() == unres_before {
            ctx.memo_expr.insert(name.to_owned(), (node.clone(), ast_weight(&node)));
        }
        node
    });
    ctx.visited.remove(name);
    node
}

/// Positional args by parameter name; extra args are dropped.
pub(crate) fn name_args(args: &[AstNode], params: &[ParamDef]) -> JsMap<AstNode> {
    let mut named = JsMap::new();
    for (param, arg) in params.iter().zip(args) {
        if param.name != "__proto__" {
            named.insert(param.name.clone(), arg.clone());
        }
    }
    named
}

/// Map and check a library function's or action's args. `None` when the call is invalid.
fn map_call_args(name: &str, args: &[AstNode], def: &CallDef, ctx: &mut MaterializeCtx) -> Option<JsMap<AstNode>> {
    let params = &def.params;
    if args.len() > params.len() {
        ctx.sink.push(name, "", ValidationIssue::ExcessArgs { declared: params.len(), got: args.len() });
    }
    let mut mapped = name_args(args, params);
    let mut invalid = false;
    let errors_before = ctx.sink.errors.len();
    for p in params {
        let arg = mapped.get(&p.name);
        let lit = match arg {
            Some(arg) => match arg.literal_value() {
                Some(v) => v,
                None => continue,
            },
            None => Value::Undefined,
        };
        let path = format!("/{}", p.name);
        if lit.is_nullish() {
            if !p.required || p.default_value.is_some() {
                continue;
            }
            let signature = Some(build_params_signature(name, params));
            let issue = if arg.is_some() {
                ValidationIssue::NullRequired { signature }
            } else {
                ValidationIssue::MissingRequired { signature }
            };
            ctx.sink.push(name, &path, issue);
            invalid = true;
            continue;
        }
        let next = match validate_schema_value(&lit, p.schema.as_ref(), name, &path, &mut ctx.sink) {
            Ok(next) => Ok(next),
            Err(Invalid) => resolve_invalid(p.required, p.default_value.as_ref()).map(Some),
        };
        match next {
            Err(Invalid) => invalid = true,
            Ok(Some(Value::Undefined)) => {
                mapped.remove(&p.name);
            }
            Ok(Some(v)) => mapped.insert(p.name.clone(), AstNode::from_literal(&v)),
            Ok(None) => {}
        }
    }
    // An action never runs with a value the model did not write.
    if def.kind == CallKind::Action && ctx.sink.errors.len() > errors_before {
        invalid = true;
    }
    if invalid { None } else { Some(mapped) }
}

fn with_args(node: &AstNode, new_args: Vec<AstNode>, new_mapped: Option<JsMap<AstNode>>) -> AstNode {
    match node {
        AstNode::Comp { name, mapped_props, is_fn, component_id, .. } => AstNode::Comp {
            name: name.clone(),
            args: new_args,
            mapped_props: new_mapped.or_else(|| mapped_props.clone()),
            is_fn: *is_fn,
            component_id: component_id.clone(),
        },
        other => other.clone(),
    }
}

/// A registry call stays AST, with its args named in `mappedProps`.
fn materialize_call(node: &AstNode, name: &str, args: Vec<AstNode>, ctx: &mut MaterializeCtx) -> AstNode {
    let Some(def) = ctx.call_def(name).filter(|def| !def.lazy) else {
        return with_args(node, args, None);
    };
    // Built-ins coerce their args, so only library calls are checked.
    let mapped = if def.builtin { Some(name_args(&args, &def.params)) } else { map_call_args(name, &args, def, ctx) };
    match mapped {
        Some(mapped) => with_args(node, args, Some(mapped)),
        // An invalid action step is an empty plan, a no-op.
        None if def.kind == CallKind::Action => AstNode::comp("Action", vec![AstNode::Arr(Vec::new())]),
        None => AstNode::Null,
    }
}

/// `@Each(array, varName, template)`: the loop variable is in scope inside the call, so
/// references to it are left alone. `None` if the node is not such a call.
fn materialize_lazy_builtin(
    node: &AstNode,
    name: &str,
    args: &[AstNode],
    ctx: &mut MaterializeCtx,
    scoped: &mut Vec<String>,
) -> Option<AstNode> {
    let def = ctx.call_def(name)?;
    if def.kind != CallKind::Function || !def.lazy || args.len() < 3 {
        return None;
    }
    let var_name = match &args[1] {
        AstNode::Ref(n) => n.clone(),
        AstNode::Str(v) => v.clone(),
        _ => return None,
    };
    if var_name.is_empty() {
        return None;
    }
    scoped.push(var_name);
    let recursed: Vec<AstNode> = args
        .iter()
        .enumerate()
        .map(|(i, a)| if i == 1 { a.clone() } else { materialize_expr_internal(a, ctx, scoped) })
        .collect();
    scoped.pop();
    Some(with_args(node, recursed, None))
}

fn materialize_expr_internal(node: &AstNode, ctx: &mut MaterializeCtx, scoped: &mut Vec<String>) -> AstNode {
    if ctx.depth >= MAX_MATERIALIZE_DEPTH {
        return AstNode::Null;
    }
    ctx.depth += 1;
    let out = materialize_expr_node(node, ctx, scoped);
    ctx.depth -= 1;
    out
}

fn materialize_expr_node(node: &AstNode, ctx: &mut MaterializeCtx, scoped: &mut Vec<String>) -> AstNode {
    match node {
        AstNode::Ref(n) => {
            if scoped.iter().any(|s| s == n) {
                node.clone()
            } else {
                resolve_ref_expr(n, ctx)
            }
        }
        AstNode::Comp { name, args, is_fn, .. } => {
            if *is_fn && !ctx.is_runtime_call(name) {
                ctx.sink.push(name, "", ValidationIssue::UnknownFunction);
                return AstNode::Null;
            }
            if let Some(lazy) = materialize_lazy_builtin(node, name, args, ctx, scoped) {
                return lazy;
            }
            let recursed: Vec<AstNode> = args.iter().map(|a| materialize_expr_internal(a, ctx, scoped)).collect();
            if ctx.is_runtime_call(name) {
                return materialize_call(node, name, recursed, ctx);
            }
            // A catalog component gets mappedProps for the evaluator.
            if let Some(params) = ctx.sink.cat.and_then(|cat| cat.get(name)) {
                let mapped = name_args(&recursed, params);
                return with_args(node, recursed, Some(mapped));
            }
            let available = ctx.available();
            ctx.sink.push(name, "", ValidationIssue::UnknownComponent { available });
            with_args(node, recursed, None)
        }
        AstNode::Arr(els) => AstNode::Arr(els.iter().map(|e| materialize_expr_internal(e, ctx, scoped)).collect()),
        AstNode::Obj(entries) => AstNode::Obj(
            entries.iter().map(|(k, v)| (k.clone(), materialize_expr_internal(v, ctx, scoped))).collect(),
        ),
        AstNode::BinOp { op, left, right } => {
            let left = Box::new(materialize_expr_internal(left, ctx, scoped));
            let right = Box::new(materialize_expr_internal(right, ctx, scoped));
            AstNode::BinOp { op: op.clone(), left, right }
        }
        AstNode::UnaryOp { op, operand } => AstNode::UnaryOp { op: op.clone(), operand: Box::new(materialize_expr_internal(operand, ctx, scoped)) },
        AstNode::Ternary { cond, then, els } => {
            let cond = Box::new(materialize_expr_internal(cond, ctx, scoped));
            let then = Box::new(materialize_expr_internal(then, ctx, scoped));
            let els = Box::new(materialize_expr_internal(els, ctx, scoped));
            AstNode::Ternary { cond, then, els }
        }
        AstNode::Member { obj, field } => AstNode::Member { obj: Box::new(materialize_expr_internal(obj, ctx, scoped)), field: field.clone() },
        AstNode::Index { obj, index } => {
            let obj = Box::new(materialize_expr_internal(obj, ctx, scoped));
            let index = Box::new(materialize_expr_internal(index, ctx, scoped));
            AstNode::Index { obj, index }
        }
        AstNode::Assign { target, value } => AstNode::Assign { target: target.clone(), value: Box::new(materialize_expr_internal(value, ctx, scoped)) },
        // Literals, placeholders, StateRef and RuntimeRef pass through.
        _ => node.clone(),
    }
}

/// Normalise a node for use inside a runtime expression: references are resolved and
/// calls get `mappedProps`. The structure stays AST for the evaluator.
pub(crate) fn materialize_expr(node: &AstNode, ctx: &mut MaterializeCtx) -> AstNode {
    materialize_expr_internal(node, ctx, &mut Vec::new())
}

/// Materialise a node to a value: an element for a component call, plain data for
/// literals, AST for built-in calls and runtime expressions, `null` for anything dropped.
pub(crate) fn materialize_value(node: &AstNode, ctx: &mut MaterializeCtx) -> Value {
    if ctx.depth >= MAX_MATERIALIZE_DEPTH {
        return Value::Null;
    }
    ctx.depth += 1;
    let out = materialize_value_node(node, ctx);
    ctx.depth -= 1;
    out
}

fn materialize_value_node(node: &AstNode, ctx: &mut MaterializeCtx) -> Value {
    match node {
        AstNode::Ref(n) => resolve_ref_value(n, ctx),
        AstNode::Str(v) => Value::String(v.clone()),
        AstNode::Num(v) => Value::Number(*v),
        AstNode::Bool(v) => Value::Bool(*v),
        AstNode::Null | AstNode::Ph(_) => Value::Null,
        AstNode::Arr(els) => {
            let mut items = Vec::with_capacity(els.len());
            for e in els {
                if matches!(e, AstNode::Ph(_)) {
                    continue;
                }
                let value = materialize_value(e, ctx);
                // A component or reference that came to nothing leaves no hole.
                if value.is_null() && matches!(e, AstNode::Comp { .. } | AstNode::Ref(_)) {
                    continue;
                }
                items.push(value);
            }
            Value::Array(items)
        }
        AstNode::Obj(entries) => {
            let mut obj = Object::new();
            for (k, v) in entries {
                let value = materialize_value(v, ctx);
                assign_property(&mut obj, k, value);
            }
            Value::normalize_object(obj)
        }
        AstNode::Comp { name, args, is_fn, component_id, .. } => {
            if *is_fn && !ctx.is_runtime_call(name) {
                ctx.sink.push(name, "", ValidationIssue::UnknownFunction);
                return Value::Null;
            }
            if is_reserved_call(name) {
                ctx.sink.push(name, "", ValidationIssue::InlineReserved);
                return Value::Null;
            }
            if ctx.is_runtime_call(name) {
                if let Some(lazy) = materialize_lazy_builtin(node, name, args, ctx, &mut Vec::new()) {
                    return Value::Ast(Box::new(lazy));
                }
                let recursed: Vec<AstNode> = args.iter().map(|a| materialize_expr(a, ctx)).collect();
                return Value::Ast(Box::new(materialize_call(node, name, recursed, ctx)));
            }
            let Some(params) = ctx.sink.cat.and_then(|cat| cat.get(name)) else {
                let available = ctx.available();
                ctx.sink.push(name, "", ValidationIssue::UnknownComponent { available });
                return Value::Null;
            };
            materialize_component(name, args, params, component_id.as_deref(), ctx)
        }
        _ => Value::Ast(Box::new(materialize_expr(node, ctx))),
    }
}

fn materialize_component(
    name: &str,
    args: &[AstNode],
    params: &[ParamDef],
    component_id: Option<&str>,
    ctx: &mut MaterializeCtx,
) -> Value {
    let mut props = Object::new();
    // Set when a required prop holds invalid data with no default to fall back on.
    let mut drop_component = false;
    for (param, arg) in params.iter().zip(args) {
        let value = materialize_value(arg, ctx);
        if param.schema.is_some() {
            let path = format!("/{}", param.name);
            match validate_schema_value(&value, param.schema.as_ref(), name, &path, &mut ctx.sink) {
                Ok(None) => assign_property(&mut props, &param.name, value),
                Ok(Some(cleaned)) => assign_property(&mut props, &param.name, cleaned),
                Err(Invalid) => match resolve_invalid(param.required, param.default_value.as_ref()) {
                    Err(Invalid) => {
                        drop_component = true;
                        assign_property(&mut props, &param.name, value);
                    }
                    Ok(Value::Undefined) => {
                        props.remove(&param.name);
                    }
                    Ok(fallback) => assign_property(&mut props, &param.name, fallback),
                },
            }
        } else {
            assign_property(&mut props, &param.name, value);
        }
    }

    if args.len() > params.len() {
        ctx.sink.push(name, "", ValidationIssue::ExcessArgs { declared: params.len(), got: args.len() });
    }

    // A missing or null required prop takes its default, else the component is dropped.
    let mut still_invalid: Vec<&ParamDef> = Vec::new();
    for p in params {
        let missing = p.required && (!has_property(&props, &p.name) || props.get(&p.name).is_some_and(Value::is_null));
        if !missing {
            continue;
        }
        match &p.default_value {
            Some(default) => assign_property(&mut props, &p.name, default.clone()),
            None => still_invalid.push(p),
        }
    }
    if !still_invalid.is_empty() {
        for p in still_invalid {
            let signature = Some(build_params_signature(name, params));
            let issue = if has_property(&props, &p.name) {
                ValidationIssue::NullRequired { signature }
            } else {
                ValidationIssue::MissingRequired { signature }
            };
            ctx.sink.push(name, &format!("/{}", p.name), issue);
        }
        return Value::Null;
    }
    if drop_component {
        return Value::Null;
    }

    let has_dynamic_props = props.values().any(contains_dynamic_value);
    Value::Element(Box::new(ElementNode {
        statement_id: None,
        component_id: component_id.filter(|id| !id.is_empty()).map(str::to_owned),
        type_name: name.to_owned(),
        props,
        partial: ctx.sink.partial,
        has_dynamic_props: Some(has_dynamic_props),
    }))
}
