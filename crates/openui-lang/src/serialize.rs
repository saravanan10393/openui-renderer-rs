//! Element tree back to source text: the inverse of parse + materialise.

use std::collections::HashSet;

use crate::ast::{AstNode, is_element_node};
use crate::js;
use crate::parser::compile_schema;
use crate::validation::ParamMap;
use crate::value::{ElementNode, Object, Value};

fn precedence(op: &str) -> u8 {
    match op {
        "||" => 2,
        "&&" => 3,
        "==" | "!=" => 4,
        ">" | "<" | ">=" | "<=" => 5,
        "+" | "-" => 6,
        "*" | "/" | "%" => 7,
        _ => 0,
    }
}

/// `^[A-Za-z_$][\w$]*$`
fn is_plain_key(k: &str) -> bool {
    let mut chars = k.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| js::is_word(c) || c == '$')
}

/// An operand, in parens when it binds looser than `min`.
fn operand(node: &AstNode, min: u8, cat: &ParamMap) -> String {
    let inner = serialize_ast_node(node, cat);
    let prec = match node {
        AstNode::Ternary { .. } => 1,
        AstNode::BinOp { op, .. } => precedence(op),
        AstNode::UnaryOp { .. } => 8,
        _ => 10,
    };
    if prec < min { format!("({inner})") } else { inner }
}

/// One AST node as source text. Calls the library registers (built-ins, functions,
/// actions) are written with `@`.
pub fn serialize_ast_node(node: &AstNode, cat: &ParamMap) -> String {
    let list = |nodes: &[AstNode]| nodes.iter().map(|n| serialize_ast_node(n, cat)).collect::<Vec<_>>().join(", ");
    match node {
        AstNode::Str(v) => js::quote(v),
        AstNode::Num(v) => js::number_to_string(*v),
        AstNode::Bool(v) => v.to_string(),
        AstNode::Null => "null".into(),
        AstNode::Ph(n) | AstNode::StateRef(n) | AstNode::Ref(n) | AstNode::RuntimeRef { n, .. } => n.clone(),
        AstNode::Arr(els) => format!("[{}]", list(els)),
        AstNode::Obj(entries) => {
            let body: Vec<String> = entries
                .iter()
                .map(|(k, v)| {
                    let key = if is_plain_key(k) { k.clone() } else { js::quote(k) };
                    format!("{key}: {}", serialize_ast_node(v, cat))
                })
                .collect();
            format!("{{{}}}", body.join(", "))
        }
        AstNode::BinOp { op, left, right } => {
            // Left-associative: a right operand that binds no tighter needs its parens.
            let prec = precedence(op);
            format!("{} {op} {}", operand(left, prec, cat), operand(right, prec + 1, cat))
        }
        AstNode::UnaryOp { op, operand: inner } => format!("{op}{}", operand(inner, 8, cat)),
        AstNode::Ternary { cond, then, els } => {
            format!("{} ? {} : {}", operand(cond, 2, cat), operand(then, 2, cat), operand(els, 2, cat))
        }
        AstNode::Member { obj, field } => format!("{}.{field}", operand(obj, 9, cat)),
        AstNode::Index { obj, index } => format!("{}[{}]", operand(obj, 9, cat), serialize_ast_node(index, cat)),
        AstNode::Assign { target, value } => format!("{target} = {}", serialize_ast_node(value, cat)),
        AstNode::Comp { name, args, .. } => {
            let prefix = if cat.call_def(name).is_some() && name != "Action" { "@" } else { "" };
            format!("{prefix}{name}({})", list(args))
        }
    }
}

/// Statements collected while walking the tree, in depth-first post-order.
#[derive(Default)]
struct Collector {
    statements: Vec<(String, String)>,
    registered: HashSet<String>,
}

fn serialize_value(value: &Value, cat: &ParamMap, collector: &mut Collector) -> String {
    match value {
        Value::Undefined | Value::Null | Value::Function(_) => "null".into(),
        Value::String(s) => js::quote(s),
        Value::Number(n) => js::number_to_string(*n),
        Value::Bool(b) => b.to_string(),
        Value::Element(el) => serialize_element_value(el, cat, collector),
        Value::Ast(node) => serialize_ast_node(node, cat),
        Value::Array(items) => {
            format!("[{}]", items.iter().map(|v| serialize_value(v, cat, collector)).collect::<Vec<_>>().join(", "))
        }
        Value::Object(_) if is_element_node(value) => {
            serialize_element_value(&ElementNode::from_loose_object(value), cat, collector)
        }
        Value::Object(obj) => {
            let entries: Vec<String> =
                obj.iter().map(|(k, v)| format!("{k}: {}", serialize_value(v, cat, collector))).collect();
            format!("{{{}}}", entries.join(", "))
        }
    }
}

/// An element with a statement id becomes its own statement and is written as a
/// reference; one without is written inline.
fn serialize_element_value(node: &ElementNode, cat: &ParamMap, collector: &mut Collector) -> String {
    match node.statement_id.as_deref().filter(|id| !id.is_empty()) {
        Some(id) => {
            if !collector.registered.contains(id) {
                let expr = serialize_element_expr(node, cat, collector);
                if collector.registered.insert(id.to_owned()) {
                    collector.statements.push((id.to_owned(), format!("{id} = {expr}")));
                }
            }
            id.to_owned()
        }
        None => serialize_element_expr(node, cat, collector),
    }
}

fn serialize_element_expr(node: &ElementNode, cat: &ParamMap, collector: &mut Collector) -> String {
    let null = Value::Undefined;
    let args: Vec<String> = match cat.get(&node.type_name) {
        Some(params) => {
            let mut args: Vec<String> =
                params.iter().map(|p| serialize_value(node.props.get(&p.name).unwrap_or(&null), cat, collector)).collect();
            // Trailing nulls of optional params are left out.
            while args.last().is_some_and(|last| last == "null") && !params[args.len() - 1].required {
                args.pop();
            }
            args
        }
        // Unknown component: props in their own order.
        None => node.props.values().map(|v| serialize_value(v, cat, collector)).collect(),
    };
    format!("{}({})", node.type_name, args.join(", "))
}

/// Convert an element tree back to source text, one statement per line: the root first,
/// then child statements depth-first, then non-null `$state` declarations.
///
/// `schema` is the library's JSON Schema; it gives the positional order of each
/// component's props.
pub fn json_to_openui(root: &ElementNode, schema: &serde_json::Value, state_declarations: Option<&Object>) -> String {
    let cat = compile_schema(schema);
    let mut collector = Collector::default();
    let root_expr = serialize_element_expr(root, &cat, &mut collector);
    let root_id = root.statement_id.as_deref().filter(|id| !id.is_empty()).unwrap_or("root");

    let mut lines = vec![format!("{root_id} = {root_expr}")];
    lines.extend(collector.statements.iter().filter(|(id, _)| id != root_id).map(|(_, text)| text.clone()));
    // As in the reference, an element first met inside a state value is written as a
    // reference only: its own statement is not emitted.
    if let Some(state) = state_declarations {
        for (name, value) in state.iter() {
            // Auto-declared null defaults need no statement.
            if !value.is_null() {
                lines.push(format!("{name} = {}", serialize_value(value, &cat, &mut collector)));
            }
        }
    }
    lines.join("\n")
}
