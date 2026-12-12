//! AST node types.

use serde::ser::{Serialize, SerializeMap, Serializer};

use crate::value::{JsMap, Object, Value, serialize_number};

/// Whether a runtime reference names a `Query` or a `Mutation` statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefType {
    Query,
    Mutation,
}

impl RefType {
    pub fn as_str(self) -> &'static str {
        match self {
            RefType::Query => "query",
            RefType::Mutation => "mutation",
        }
    }
}

/// Every value that can appear in an expression. Serialises with the reference's `k`
/// discriminant and field names.
#[derive(Debug, Clone, PartialEq)]
pub enum AstNode {
    /// A call: `Header("Hello")`, `@Count(rows)`, `Query(...)`.
    Comp {
        name: String,
        args: Vec<AstNode>,
        /// Positional args by parameter name, added during materialisation.
        mapped_props: Option<JsMap<AstNode>>,
        /// Set on an `@Name(...)` call whose name is not a built-in.
        is_fn: bool,
        /// The statement's name, or `name.n` for the nth component call inside it.
        component_id: Option<String>,
    },
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Arr(Vec<AstNode>),
    Obj(Vec<(String, AstNode)>),
    /// A reference to another statement.
    Ref(String),
    /// A placeholder for an unresolvable reference.
    Ph(String),
    /// `$name`, including the `$`.
    StateRef(String),
    /// A reference to a Query or Mutation statement, resolved at runtime.
    RuntimeRef { n: String, ref_type: RefType },
    BinOp { op: String, left: Box<AstNode>, right: Box<AstNode> },
    UnaryOp { op: String, operand: Box<AstNode> },
    Ternary { cond: Box<AstNode>, then: Box<AstNode>, els: Box<AstNode> },
    Member { obj: Box<AstNode>, field: String },
    Index { obj: Box<AstNode>, index: Box<AstNode> },
    /// `$name = value` inside an expression.
    Assign { target: String, value: Box<AstNode> },
}

const AST_KINDS: [&str; 17] = [
    "Comp", "Ref", "StateRef", "RuntimeRef", "BinOp", "UnaryOp", "Ternary", "Member", "Index", "Assign", "Str",
    "Num", "Bool", "Null", "Arr", "Obj", "Ph",
];

impl AstNode {
    /// A plain call node, as the expression parser builds it.
    pub fn comp(name: impl Into<String>, args: Vec<AstNode>) -> AstNode {
        AstNode::Comp { name: name.into(), args, mapped_props: None, is_fn: false, component_id: None }
    }

    /// The `k` discriminant.
    pub fn kind(&self) -> &'static str {
        match self {
            AstNode::Comp { .. } => "Comp",
            AstNode::Str(_) => "Str",
            AstNode::Num(_) => "Num",
            AstNode::Bool(_) => "Bool",
            AstNode::Null => "Null",
            AstNode::Arr(_) => "Arr",
            AstNode::Obj(_) => "Obj",
            AstNode::Ref(_) => "Ref",
            AstNode::Ph(_) => "Ph",
            AstNode::StateRef(_) => "StateRef",
            AstNode::RuntimeRef { .. } => "RuntimeRef",
            AstNode::BinOp { .. } => "BinOp",
            AstNode::UnaryOp { .. } => "UnaryOp",
            AstNode::Ternary { .. } => "Ternary",
            AstNode::Member { .. } => "Member",
            AstNode::Index { .. } => "Index",
            AstNode::Assign { .. } => "Assign",
        }
    }

    /// Nodes that survive parser lowering and are resolved by the evaluator.
    pub fn is_runtime_expr(&self) -> bool {
        matches!(
            self,
            AstNode::StateRef(_)
                | AstNode::RuntimeRef { .. }
                | AstNode::BinOp { .. }
                | AstNode::UnaryOp { .. }
                | AstNode::Ternary { .. }
                | AstNode::Member { .. }
                | AstNode::Index { .. }
                | AstNode::Assign { .. }
        )
    }

    /// Visit this node and every node below it, parents first.
    pub fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a AstNode)) {
        visit(self);
        match self {
            AstNode::Comp { args, mapped_props, .. } => {
                for a in args {
                    a.walk(visit);
                }
                if let Some(mapped) = mapped_props {
                    for v in mapped.values() {
                        v.walk(visit);
                    }
                }
            }
            AstNode::Arr(els) => els.iter().for_each(|e| e.walk(visit)),
            AstNode::Obj(entries) => entries.iter().for_each(|(_, v)| v.walk(visit)),
            AstNode::BinOp { left, right, .. } => {
                left.walk(visit);
                right.walk(visit);
            }
            AstNode::UnaryOp { operand, .. } => operand.walk(visit),
            AstNode::Ternary { cond, then, els } => {
                cond.walk(visit);
                then.walk(visit);
                els.walk(visit);
            }
            AstNode::Member { obj, .. } => obj.walk(visit),
            AstNode::Index { obj, index } => {
                obj.walk(visit);
                index.walk(visit);
            }
            AstNode::Assign { value, .. } => value.walk(visit),
            _ => {}
        }
    }

    /// Like [`walk`](Self::walk), with mutable access. Children are visited after the
    /// callback returns.
    pub(crate) fn walk_mut(&mut self, visit: &mut dyn FnMut(&mut AstNode)) {
        visit(self);
        match self {
            AstNode::Comp { args, mapped_props, .. } => {
                for a in args {
                    a.walk_mut(visit);
                }
                if let Some(mapped) = mapped_props {
                    let keys: Vec<String> = mapped.keys().map(str::to_owned).collect();
                    for key in keys {
                        if let Some(v) = mapped.get_mut(&key) {
                            v.walk_mut(visit);
                        }
                    }
                }
            }
            AstNode::Arr(els) => els.iter_mut().for_each(|e| e.walk_mut(visit)),
            AstNode::Obj(entries) => entries.iter_mut().for_each(|(_, v)| v.walk_mut(visit)),
            AstNode::BinOp { left, right, .. } => {
                left.walk_mut(visit);
                right.walk_mut(visit);
            }
            AstNode::UnaryOp { operand, .. } => operand.walk_mut(visit),
            AstNode::Ternary { cond, then, els } => {
                cond.walk_mut(visit);
                then.walk_mut(visit);
                els.walk_mut(visit);
            }
            AstNode::Member { obj, .. } => obj.walk_mut(visit),
            AstNode::Index { obj, index } => {
                obj.walk_mut(visit);
                index.walk_mut(visit);
            }
            AstNode::Assign { value, .. } => value.walk_mut(visit),
            _ => {}
        }
    }

    /// A runtime value as a literal AST: `{n: [1]}` becomes `Obj [n: Arr [Num 1]]`.
    pub fn from_literal(value: &Value) -> AstNode {
        match value {
            Value::Undefined | Value::Null | Value::Function(_) => AstNode::Null,
            Value::String(s) => AstNode::Str(s.clone()),
            Value::Number(n) => AstNode::Num(*n),
            Value::Bool(b) => AstNode::Bool(*b),
            Value::Array(items) => AstNode::Arr(items.iter().map(AstNode::from_literal).collect()),
            other => AstNode::Obj(
                other
                    .plain_entries()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(k, v)| (k, AstNode::from_literal(&v)))
                    .collect(),
            ),
        }
    }

    /// The value of a node made only of literals; `None` if it holds a reference, call
    /// or expression.
    pub fn literal_value(&self) -> Option<Value> {
        match self {
            AstNode::Str(s) => Some(Value::String(s.clone())),
            AstNode::Num(n) => Some(Value::Number(*n)),
            AstNode::Bool(b) => Some(Value::Bool(*b)),
            AstNode::Null => Some(Value::Null),
            AstNode::Arr(els) => els.iter().map(AstNode::literal_value).collect::<Option<Vec<_>>>().map(Value::Array),
            AstNode::Obj(entries) => {
                let mut obj = Object::new();
                for (k, e) in entries {
                    let v = e.literal_value()?;
                    assign_property(&mut obj, k, v);
                }
                Some(Value::Object(obj))
            }
            _ => None,
        }
    }

    /// This node as the plain object the reference represents it with.
    pub(crate) fn plain_entries(&self) -> Vec<(String, Value)> {
        let ast = |n: &AstNode| Value::Ast(Box::new(n.clone()));
        let list = |ns: &[AstNode]| Value::Array(ns.iter().map(ast).collect());
        let mut out = vec![("k".to_owned(), Value::string(self.kind()))];
        let mut push = |k: &str, v: Value| out.push((k.to_owned(), v));
        match self {
            AstNode::Comp { name, args, mapped_props, is_fn, component_id } => {
                push("name", Value::string(name));
                push("args", list(args));
                if *is_fn {
                    push("fn", Value::Bool(true));
                }
                if let Some(id) = component_id {
                    push("componentId", Value::string(id));
                }
                if let Some(mapped) = mapped_props {
                    push("mappedProps", Value::Object(mapped.iter().map(|(k, v)| (k, ast(v))).collect()));
                }
            }
            AstNode::Str(v) => push("v", Value::string(v)),
            AstNode::Num(v) => push("v", Value::Number(*v)),
            AstNode::Bool(v) => push("v", Value::Bool(*v)),
            AstNode::Null => {}
            AstNode::Arr(els) => push("els", list(els)),
            AstNode::Obj(entries) => push(
                "entries",
                Value::Array(entries.iter().map(|(k, v)| Value::Array(vec![Value::string(k), ast(v)])).collect()),
            ),
            AstNode::Ref(n) | AstNode::Ph(n) | AstNode::StateRef(n) => push("n", Value::string(n)),
            AstNode::RuntimeRef { n, ref_type } => {
                push("n", Value::string(n));
                push("refType", Value::string(ref_type.as_str()));
            }
            AstNode::BinOp { op, left, right } => {
                push("op", Value::string(op));
                push("left", ast(left));
                push("right", ast(right));
            }
            AstNode::UnaryOp { op, operand } => {
                push("op", Value::string(op));
                push("operand", ast(operand));
            }
            AstNode::Ternary { cond, then, els } => {
                push("cond", ast(cond));
                push("then", ast(then));
                push("else", ast(els));
            }
            AstNode::Member { obj, field } => {
                push("obj", ast(obj));
                push("field", Value::string(field));
            }
            AstNode::Index { obj, index } => {
                push("obj", ast(obj));
                push("index", ast(index));
            }
            AstNode::Assign { target, value } => {
                push("target", Value::string(target));
                push("value", ast(value));
            }
        }
        out
    }

    /// An object whose keys are exactly those of one AST node, in the node's own order.
    pub(crate) fn from_canonical_object(obj: &Object) -> Option<AstNode> {
        let entries: Vec<(&str, &Value)> = obj.iter().collect();
        let kind = match entries.first() {
            Some(("k", Value::String(k))) => k.as_str(),
            _ => return None,
        };
        let keys: Vec<&str> = entries.iter().skip(1).map(|(k, _)| *k).collect();
        let at = |i: usize| entries.get(i + 1).map(|(_, v)| *v);
        let node = |i: usize| match at(i) {
            Some(Value::Ast(a)) => Some(Box::new((**a).clone())),
            _ => None,
        };
        let text = |i: usize| at(i).and_then(Value::as_str).map(str::to_owned);
        let nodes = |i: usize| {
            at(i)?.as_array()?.iter().map(|v| if let Value::Ast(a) = v { Some((**a).clone()) } else { None }).collect::<Option<Vec<_>>>()
        };
        Some(match (kind, keys.as_slice()) {
            ("Str", ["v"]) => AstNode::Str(text(0)?),
            ("Num", ["v"]) => AstNode::Num(at(0)?.as_f64()?),
            ("Bool", ["v"]) => AstNode::Bool(at(0)?.as_bool()?),
            ("Null", []) => AstNode::Null,
            ("Arr", ["els"]) => AstNode::Arr(nodes(0)?),
            ("Obj", ["entries"]) => AstNode::Obj(
                at(0)?
                    .as_array()?
                    .iter()
                    .map(|pair| match pair.as_array()? {
                        [Value::String(k), Value::Ast(v)] => Some((k.clone(), (**v).clone())),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?,
            ),
            ("Ref", ["n"]) => AstNode::Ref(text(0)?),
            ("Ph", ["n"]) => AstNode::Ph(text(0)?),
            ("StateRef", ["n"]) => AstNode::StateRef(text(0)?),
            ("RuntimeRef", ["n", "refType"]) => AstNode::RuntimeRef {
                n: text(0)?,
                ref_type: match text(1)?.as_str() {
                    "query" => RefType::Query,
                    "mutation" => RefType::Mutation,
                    _ => return None,
                },
            },
            ("BinOp", ["op", "left", "right"]) => AstNode::BinOp { op: text(0)?, left: node(1)?, right: node(2)? },
            ("UnaryOp", ["op", "operand"]) => AstNode::UnaryOp { op: text(0)?, operand: node(1)? },
            ("Ternary", ["cond", "then", "else"]) => AstNode::Ternary { cond: node(0)?, then: node(1)?, els: node(2)? },
            ("Member", ["obj", "field"]) => AstNode::Member { obj: node(0)?, field: text(1)? },
            ("Index", ["obj", "index"]) => AstNode::Index { obj: node(0)?, index: node(1)? },
            ("Assign", ["target", "value"]) => AstNode::Assign { target: text(0)?, value: node(1)? },
            ("Comp", ["name", "args"]) => AstNode::comp(text(0)?, nodes(1)?),
            _ => return None,
        })
    }
}

/// `obj[key] = value` on a plain object. Assigning `__proto__` sets the prototype in
/// JavaScript and creates no own property.
pub(crate) fn assign_property(obj: &mut Object, key: &str, value: Value) {
    if key != "__proto__" {
        obj.insert(key, value);
    }
}

/// True for an AST node, or an object literal posing as one (a valid `k` field).
pub fn is_ast_node(value: &Value) -> bool {
    match value {
        Value::Ast(_) => true,
        Value::Object(o) => matches!(o.get("k"), Some(Value::String(k)) if AST_KINDS.contains(&k.as_str())),
        _ => false,
    }
}

/// True for an element node, or an object literal with an element's fields.
pub fn is_element_node(value: &Value) -> bool {
    match value {
        Value::Element(_) => true,
        Value::Object(o) => {
            matches!(o.get("type"), Some(Value::String(t)) if t == "element")
                && matches!(o.get("typeName"), Some(Value::String(_)))
                && o.get("props").is_some_and(Value::is_object_like)
                && matches!(o.get("partial"), Some(Value::Bool(_)))
        }
        _ => false,
    }
}

impl Serialize for AstNode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        map.serialize_entry("k", self.kind())?;
        match self {
            AstNode::Comp { name, args, mapped_props, is_fn, component_id } => {
                map.serialize_entry("name", name)?;
                map.serialize_entry("args", args)?;
                if *is_fn {
                    map.serialize_entry("fn", &true)?;
                }
                if let Some(id) = component_id {
                    map.serialize_entry("componentId", id)?;
                }
                if let Some(mapped) = mapped_props {
                    map.serialize_entry("mappedProps", mapped)?;
                }
            }
            AstNode::Str(v) => map.serialize_entry("v", v)?,
            AstNode::Num(v) => map.serialize_entry("v", &JsNumber(*v))?,
            AstNode::Bool(v) => map.serialize_entry("v", v)?,
            AstNode::Null => {}
            AstNode::Arr(els) => map.serialize_entry("els", els)?,
            AstNode::Obj(entries) => {
                let pairs: Vec<(&String, &AstNode)> = entries.iter().map(|(k, v)| (k, v)).collect();
                map.serialize_entry("entries", &pairs)?;
            }
            AstNode::Ref(n) | AstNode::Ph(n) | AstNode::StateRef(n) => map.serialize_entry("n", n)?,
            AstNode::RuntimeRef { n, ref_type } => {
                map.serialize_entry("n", n)?;
                map.serialize_entry("refType", ref_type.as_str())?;
            }
            AstNode::BinOp { op, left, right } => {
                map.serialize_entry("op", op)?;
                map.serialize_entry("left", left)?;
                map.serialize_entry("right", right)?;
            }
            AstNode::UnaryOp { op, operand } => {
                map.serialize_entry("op", op)?;
                map.serialize_entry("operand", operand)?;
            }
            AstNode::Ternary { cond, then, els } => {
                map.serialize_entry("cond", cond)?;
                map.serialize_entry("then", then)?;
                map.serialize_entry("else", els)?;
            }
            AstNode::Member { obj, field } => {
                map.serialize_entry("obj", obj)?;
                map.serialize_entry("field", field)?;
            }
            AstNode::Index { obj, index } => {
                map.serialize_entry("obj", obj)?;
                map.serialize_entry("index", index)?;
            }
            AstNode::Assign { target, value } => {
                map.serialize_entry("target", target)?;
                map.serialize_entry("value", value)?;
            }
        }
        map.end()
    }
}

struct JsNumber(f64);

impl Serialize for JsNumber {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        serialize_number(self.0, s)
    }
}

/// A `Query(...)` or `Mutation(...)` call's shape.
#[derive(Debug, Clone, PartialEq)]
pub struct CallNode {
    pub callee: String,
    pub args: Vec<AstNode>,
}

/// One `name = expression` statement, classified at parse time.
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Value { id: String, expr: AstNode },
    State { id: String, init: AstNode },
    Query { id: String, call: CallNode, expr: AstNode },
    Mutation { id: String, call: CallNode, expr: AstNode },
}

impl Statement {
    pub fn id(&self) -> &str {
        match self {
            Statement::Value { id, .. }
            | Statement::State { id, .. }
            | Statement::Query { id, .. }
            | Statement::Mutation { id, .. } => id,
        }
    }

    /// The statement's right-hand side.
    pub fn expr(&self) -> &AstNode {
        match self {
            Statement::Value { expr, .. } | Statement::Query { expr, .. } | Statement::Mutation { expr, .. } => expr,
            Statement::State { init, .. } => init,
        }
    }
}
