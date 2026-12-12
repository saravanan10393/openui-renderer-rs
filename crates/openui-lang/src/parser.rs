//! The parser: source text to a [`ParseResult`], in one pass or incrementally.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};

use crate::ast::{AstNode, CallNode, Statement, is_ast_node, is_element_node};
use crate::builtins::{
    ACTION_DEF_NAMES, CallDef, CallKind, ParamDef, builtin_calls, is_builtin, is_builtin_function, is_reserved_call,
};
use crate::eval::{EvalContext, evaluate};
use crate::expressions::parse_expression;
use crate::js;
use crate::lexer::tokenize;
use crate::materialize::{MaterializeCtx, materialize_expr, materialize_value, set_statement_id};
use crate::statements::{IdKind, RawStmt, auto_close, split};
use crate::validation::{NoRootReason, ParamMap, ValidationError, ValidationIssue, schema_default};
use crate::value::{ElementNode, Object, Value};

/// A `Query(tool, args, defaults, refresh)` statement, args as materialised AST.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QueryStatementInfo {
    #[serde(rename = "statementId")]
    pub statement_id: String,
    /// The tool name expression.
    #[serde(rename = "toolAST")]
    pub tool_ast: Option<AstNode>,
    /// The arguments object; may read `$variables` and other queries.
    #[serde(rename = "argsAST")]
    pub args_ast: Option<AstNode>,
    /// Data to show before a result is available.
    #[serde(rename = "defaultsAST")]
    pub defaults_ast: Option<AstNode>,
    /// Refresh interval in seconds.
    #[serde(rename = "refreshAST")]
    pub refresh_ast: Option<AstNode>,
    /// `$variables` the args read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deps: Option<Vec<String>>,
    /// Queries whose results the tool name or args read.
    #[serde(rename = "waitFor", skip_serializing_if = "Option::is_none")]
    pub wait_for: Option<Vec<String>>,
    pub complete: bool,
}

/// A `Mutation(tool, args)` statement.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MutationStatementInfo {
    #[serde(rename = "statementId")]
    pub statement_id: String,
    #[serde(rename = "toolAST")]
    pub tool_ast: Option<AstNode>,
    #[serde(rename = "argsAST")]
    pub args_ast: Option<AstNode>,
}

/// Facts about a parse.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseMeta {
    /// True if the input was truncated: an open string or bracket had to be closed.
    pub incomplete: bool,
    /// References used but not defined (or part of a cycle), once per use.
    pub unresolved: Vec<String>,
    /// Value statements not reachable from the entry.
    pub orphaned: Vec<String>,
    pub statement_count: usize,
    pub errors: Vec<ValidationError>,
}

/// The output of one parse.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseResult {
    /// The root element, or `None` if the input has not produced one.
    pub root: Option<ElementNode>,
    /// Set instead of `root` when the entry picks a component at runtime
    /// (`root = $t ? A() : B()`).
    pub root_expression: Option<AstNode>,
    pub meta: ParseMeta,
    /// `$variable` → default value, declared or auto-declared (`null`).
    pub state_declarations: Object,
    pub query_statements: Vec<QueryStatementInfo>,
    pub mutation_statements: Vec<MutationStatementInfo>,
}

impl Serialize for ParseResult {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        map.serialize_entry("root", &self.root)?;
        if let Some(expr) = &self.root_expression {
            map.serialize_entry("rootExpression", expr)?;
        }
        map.serialize_entry("meta", &self.meta)?;
        map.serialize_entry("stateDeclarations", &self.state_declarations)?;
        map.serialize_entry("queryStatements", &self.query_statements)?;
        map.serialize_entry("mutationStatements", &self.mutation_statements)?;
        map.end()
    }
}

fn empty_result(incomplete: bool) -> ParseResult {
    ParseResult {
        root: None,
        root_expression: None,
        meta: ParseMeta { incomplete, unresolved: Vec::new(), orphaned: Vec::new(), statement_count: 0, errors: Vec::new() },
        state_declarations: Object::new(),
        query_statements: Vec::new(),
        mutation_statements: Vec::new(),
    }
}

/// Statements by name. A redefinition replaces the value and keeps the first position.
#[derive(Debug, Clone, Default)]
struct StmtMap {
    order: Vec<String>,
    map: HashMap<String, Statement>,
}

impl StmtMap {
    fn set(&mut self, stmt: Statement) {
        let id = stmt.id().to_owned();
        if self.map.insert(id.clone(), stmt).is_none() {
            self.order.push(id);
        }
    }

    fn has(&self, id: &str) -> bool {
        self.map.contains_key(id)
    }

    fn iter(&self) -> impl Iterator<Item = &Statement> {
        self.order.iter().filter_map(|id| self.map.get(id))
    }

    fn clear(&mut self) {
        self.order.clear();
        self.map.clear();
    }
}

/// `$variable` names referenced in a node, in first-use order.
pub fn collect_state_refs(node: &AstNode) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    node.walk(&mut |current| {
        if let AstNode::StateRef(n) = current {
            if !refs.contains(n) {
                refs.push(n.clone());
            }
        }
    });
    refs
}

/// Names of the queries whose results the given expressions read.
fn collect_query_reads(nodes: &[Option<&AstNode>]) -> Vec<String> {
    let mut reads: Vec<String> = Vec::new();
    for node in nodes.iter().flatten() {
        node.walk(&mut |current| {
            if let AstNode::RuntimeRef { n, ref_type: crate::ast::RefType::Query } = current {
                if !reads.contains(n) {
                    reads.push(n.clone());
                }
            }
        });
    }
    reads
}

/// Queries that read each other's results, directly or around a loop, can never run
/// first. Returns each loop found, members in statement order.
fn find_query_cycles(queries: &[QueryStatementInfo]) -> Vec<Vec<String>> {
    let order: HashMap<&str, usize> = queries.iter().enumerate().map(|(i, q)| (q.statement_id.as_str(), i)).collect();
    let reads: HashMap<&str, &[String]> =
        queries.iter().map(|q| (q.statement_id.as_str(), q.wait_for.as_deref().unwrap_or(&[]))).collect();
    let mut done: HashSet<&str> = HashSet::new();
    let mut cycles: Vec<Vec<String>> = Vec::new();
    for q in queries {
        if done.contains(q.statement_id.as_str()) {
            continue;
        }
        // Depth-first walk with an explicit stack: (query, next dependency to look at).
        let mut path: Vec<(&str, usize)> = vec![(q.statement_id.as_str(), 0)];
        while let Some(&(id, next)) = path.last() {
            let deps = reads.get(id).copied().unwrap_or(&[]);
            let Some(dep) = deps.get(next) else {
                path.pop();
                done.insert(id);
                continue;
            };
            if let Some(top) = path.last_mut() {
                top.1 += 1;
            }
            let dep = dep.as_str();
            if let Some(at) = path.iter().position(|(p, _)| *p == dep) {
                let mut cycle: Vec<&str> = path[at..].iter().map(|(p, _)| *p).collect();
                cycle.sort_by_key(|id| order.get(id).copied().unwrap_or(usize::MAX));
                cycles.push(cycle.into_iter().map(str::to_owned).collect());
            } else if let Some((key, _)) = reads.get_key_value(dep) {
                if !done.contains(dep) {
                    path.push((key, 0));
                }
            }
        }
    }
    cycles
}

/// A state default is evaluated once, with the defaults declared above it. Query results
/// read as null, and a default that calls anything but a built-in function is null:
/// library functions and actions only exist in the host.
fn state_default(value: Value, declared: &Object) -> Value {
    match value {
        Value::Ast(node) => {
            let mut only_builtins = true;
            node.walk(&mut |current| {
                if let AstNode::Comp { name, .. } = current {
                    only_builtins &= is_builtin_function(name);
                }
            });
            if !only_builtins {
                return Value::Null;
            }
            let get_state = |name: &str| declared.get(name).filter(|v| !v.is_nullish()).cloned().unwrap_or(Value::Null);
            let resolve_ref = |_: &str| Value::Null;
            evaluate(&node, &EvalContext::new(&get_state, &resolve_ref), None).unwrap_or(Value::Null)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(|item| state_default(item, declared)).collect()),
        Value::Object(obj) => {
            let value = Value::Object(obj);
            // An object posing as an AST node that is not a well-formed one.
            if is_ast_node(&value) {
                return Value::Null;
            }
            if is_element_node(&value) {
                return value;
            }
            let Value::Object(obj) = value else { return Value::Null };
            Value::Object(obj.into_iter().map(|(k, v)| (k, state_default(v, declared))).collect())
        }
        other => other,
    }
}

/// A call to a library component: not an `@` function, built-in, Query or Mutation.
fn is_component_call(node: &AstNode) -> bool {
    matches!(node, AstNode::Comp { name, is_fn: false, .. } if !is_builtin(name) && !is_reserved_call(name))
}

/// Give each component call its id: the statement's own call its name, an inline one
/// its position.
fn stamp_component_ids(id: &str, expr: &mut AstNode) {
    let mut n = 0usize;
    let mut first = true;
    expr.walk_mut(&mut |node| {
        let is_top = std::mem::replace(&mut first, false);
        if !is_component_call(node) {
            return;
        }
        if let AstNode::Comp { component_id, .. } = node {
            *component_id = Some(if is_top {
                id.to_owned()
            } else {
                n += 1;
                format!("{id}.{}", n - 1)
            });
        }
    });
}

/// Classify a statement from its name token and expression shape.
fn classify_statement(raw: &RawStmt, mut expr: AstNode) -> Statement {
    stamp_component_ids(&raw.id, &mut expr);
    let id = raw.id.clone();
    // Checked before `$var`, so `$foo = Query(...)` is a query.
    if let AstNode::Comp { name, args, .. } = &expr {
        if name == "Query" || name == "Mutation" {
            let call = CallNode { callee: name.clone(), args: args.clone() };
            return if name == "Query" {
                Statement::Query { id, call, expr }
            } else {
                Statement::Mutation { id, call, expr }
            };
        }
    }
    if raw.id_kind == IdKind::StateVar {
        return Statement::State { id, init: expr };
    }
    Statement::Value { id, expr }
}

fn parse_statements(text: &str) -> Vec<Statement> {
    split(&tokenize(text)).iter().map(|raw| classify_statement(raw, parse_expression(&raw.tokens))).collect()
}

/// A `$name` at the very end of streamed text, which may still be growing.
struct PartialRef {
    name: String,
    /// Ids of the statements parsed from the pending text.
    stmts: HashSet<String>,
}

const DEFAULT_ROOT_STATEMENT_ID: &str = "root";

fn build_result(
    stmts: &StmtMap,
    was_incomplete: bool,
    stmt_count: usize,
    cat: &ParamMap,
    root_name: Option<&str>,
    partial_ref: Option<&PartialRef>,
) -> ParseResult {
    // Entry: `root`, else the first statement that calls the root component.
    let entry: Option<(&str, bool)> = if stmts.has(DEFAULT_ROOT_STATEMENT_ID) {
        Some((DEFAULT_ROOT_STATEMENT_ID, false))
    } else {
        stmts.iter().find_map(|stmt| match stmt {
            Statement::Value { id, expr: expr @ AstNode::Comp { name, .. } }
                if is_component_call(expr) && Some(name.as_str()) == root_name =>
            {
                Some((id.as_str(), true))
            }
            _ => None,
        })
    };
    let entry_id = entry.map(|(id, _)| id);

    let syms: HashMap<&str, &AstNode> = stmts.iter().map(|stmt| (stmt.id(), stmt.expr())).collect();
    let mut ctx = MaterializeCtx::new(&syms, Some(cat), was_incomplete);
    for stmt in stmts.iter() {
        if Some(stmt.id()) != entry_id && matches!(stmt, Statement::Value { .. }) {
            ctx.unreached_order.push(stmt.id().to_owned());
            ctx.unreached.insert(stmt.id().to_owned());
        }
    }
    ctx.sink.current_statement_id = entry_id.map(str::to_owned);

    let mut root: Option<ElementNode> = None;
    let mut root_expression: Option<AstNode> = None;
    if let Some(id) = entry_id {
        let mut materialized = materialize_value(syms[id], &mut ctx);
        if is_element_node(&materialized) {
            set_statement_id(&mut materialized, id);
            root = Some(match materialized {
                Value::Element(el) => *el,
                other => ElementNode::from_loose_object(&other),
            });
        } else if let Value::Ast(node) = materialized {
            let mut has_component = false;
            node.walk(&mut |current| has_component |= is_component_call(current));
            if has_component {
                root_expression = Some(*node);
            }
        }
    }

    let mut state_declarations = Object::new();
    let mut query_statements: Vec<QueryStatementInfo> = Vec::new();
    let mut mutation_statements: Vec<MutationStatementInfo> = Vec::new();
    for stmt in stmts.iter() {
        match stmt {
            Statement::State { id, init } => {
                let value = state_default(materialize_value(init, &mut ctx), &state_declarations);
                state_declarations.insert(id.clone(), value);
            }
            Statement::Query { id, call, .. } => {
                let mut args = ctx
                    .with_statement(id, |ctx| call.args.iter().map(|a| materialize_expr(a, ctx)).collect::<Vec<_>>())
                    .into_iter();
                let (tool_ast, args_ast, defaults_ast, refresh_ast) = (args.next(), args.next(), args.next(), args.next());
                // Aliases can hide state reads that the raw statement did not show.
                let deps = args_ast.as_ref().map(collect_state_refs).unwrap_or_default();
                let wait_for = collect_query_reads(&[tool_ast.as_ref(), args_ast.as_ref()]);
                query_statements.push(QueryStatementInfo {
                    statement_id: id.clone(),
                    tool_ast,
                    args_ast,
                    defaults_ast,
                    refresh_ast,
                    deps: (!deps.is_empty()).then_some(deps),
                    wait_for: (!wait_for.is_empty()).then_some(wait_for),
                    complete: true,
                });
            }
            Statement::Mutation { id, call, .. } => {
                let mut args = ctx
                    .with_statement(id, |ctx| call.args.iter().map(|a| materialize_expr(a, ctx)).collect::<Vec<_>>())
                    .into_iter();
                let (tool_ast, args_ast) = (args.next(), args.next());
                mutation_statements.push(MutationStatementInfo { statement_id: id.clone(), tool_ast, args_ast });
            }
            Statement::Value { .. } => {}
        }
    }

    for cycle in find_query_cycles(&query_statements) {
        let first = cycle[0].clone();
        ctx.with_statement(&first, |ctx| ctx.sink.push("Query", "", ValidationIssue::QueryCycle { cycle }));
    }

    // Any $var referenced but not declared gets a null default.
    for stmt in stmts.iter() {
        let nodes: Vec<&AstNode> = match stmt {
            Statement::State { init, .. } => vec![init],
            Statement::Value { expr, .. } => vec![expr],
            Statement::Query { call, .. } | Statement::Mutation { call, .. } => call.args.iter().collect(),
        };
        for node in nodes {
            for dep in collect_state_refs(node) {
                if partial_ref.is_some_and(|p| p.name == dep && p.stmts.contains(stmt.id())) {
                    continue;
                }
                if !state_declarations.contains_key(&dep) {
                    state_declarations.insert(dep, Value::Null);
                }
            }
        }
    }

    // Streaming consumers drop parser errors until the stream ends, so this reads as a
    // stream-end check.
    ctx.sink.current_statement_id = entry_id.map(str::to_owned);
    let component = root_name.unwrap_or("");
    let no_root = |reason| ValidationIssue::NoRoot { reason };
    match entry {
        None => ctx.sink.push(component, "", no_root(NoRootReason::Missing)),
        Some((id, fallback)) => {
            // Follow aliases to the entry's value; a component call that did not render
            // was dropped by validation and has its own error.
            let resolves_to_component = || {
                let mut seen: HashSet<&str> = HashSet::new();
                let mut node = syms.get(id).copied();
                while let Some(AstNode::Ref(n)) = node {
                    if !seen.insert(n.as_str()) {
                        break;
                    }
                    node = syms.get(n.as_str()).copied();
                }
                node.is_some_and(is_component_call)
            };
            if root.is_none() && root_expression.is_none() && !resolves_to_component() {
                ctx.sink.push(component, "", no_root(NoRootReason::NotComponent));
            } else if fallback {
                let reason = if root.is_some() { NoRootReason::Fallback } else { NoRootReason::Missing };
                ctx.sink.push(component, "", no_root(reason));
            }
        }
    }

    // With no entry nothing is reachable; `no-root` alone describes the problem.
    let orphaned = match entry {
        Some(_) => ctx.unreached_order.iter().filter(|id| ctx.unreached.contains(*id)).cloned().collect(),
        None => Vec::new(),
    };

    ParseResult {
        root,
        root_expression,
        meta: ParseMeta {
            incomplete: was_incomplete,
            unresolved: ctx.unres,
            orphaned,
            statement_count: stmt_count,
            errors: ctx.sink.errors,
        },
        state_declarations,
        query_statements,
        mutation_statements,
    }
}

// ───────────────────────── preprocessing ─────────────────────────

/// `^\s*\$?[A-Za-z_]\w*\s*=(?!=)`: text that starts a statement.
fn starts_statement(text: &str) -> bool {
    let rest = js::trim_start(text);
    let rest = rest.strip_prefix('$').unwrap_or(rest);
    let b = rest.as_bytes();
    if !b.first().is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') {
        return false;
    }
    let ident_end = b.iter().position(|c| !js::is_word_byte(*c)).unwrap_or(b.len());
    let after = js::trim_start(&rest[ident_end..]).as_bytes();
    after.first() == Some(&b'=') && after.get(1) != Some(&b'=')
}

/// A line that starts with ``` : its tag and the rest of the line.
fn fence_line(line: &str) -> Option<(&str, &str)> {
    let blank = |c: char| c == ' ' || c == '\t';
    let after = line.trim_start_matches(blank).strip_prefix("```")?;
    let after = after.strip_suffix('\r').unwrap_or(after);
    // The pattern's `.` matches no line terminator.
    if after.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return None;
    }
    let after = after.trim_start_matches(blank);
    let tag_end = after.find(|c: char| !(js::is_word(c) || matches!(c, '.' | '+' | '-'))).unwrap_or(after.len());
    let (tag, rest) = after.split_at(tag_end);
    Some((tag, rest.trim_start_matches(blank).trim_end_matches(blank)))
}

/// String and bracket state after a line of code.
#[derive(Default)]
struct ScanState {
    open: bool,
    depth: usize,
}

fn scan_code(line: &str, state: &mut ScanState) {
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if state.open {
            if c == '\\' {
                chars.next();
            } else if c == '"' {
                state.open = false;
            }
        } else if c == '"' {
            state.open = true;
        } else if matches!(c, '(' | '[' | '{') {
            state.depth += 1;
        } else if matches!(c, ')' | ']' | '}') && state.depth > 0 {
            state.depth -= 1;
        }
    }
}

/// Whether a block's first code line (after blank and comment lines) starts a statement.
fn starts_program(block: &str) -> bool {
    let mut rest = block;
    loop {
        let line = js::trim_start(rest);
        if !(line.starts_with("//") || line.starts_with('#')) {
            break;
        }
        match line.find('\n') {
            Some(nl) => rest = &line[nl + 1..],
            None => break,
        }
    }
    starts_statement(rest)
}

/// Extract the program from markdown code fences, or return the input when no fence
/// holds one.
pub fn strip_fences(input: &str) -> String {
    if !input.contains("```") {
        return input.to_owned();
    }
    let mut blocks: Vec<String> = Vec::new();
    let mut outside: Vec<&str> = Vec::new();
    let mut body: Option<Vec<String>> = None;
    let mut script = false;
    let mut scan = ScanState::default();
    for line in input.split('\n') {
        let fence = if scan.open { None } else { fence_line(line) };
        let Some((tag, rest)) = fence else {
            if script {
                continue;
            }
            // Code lines are scanned for strings: every line inside a fence, and outside
            // one a statement and its continuation lines, so a quote in prose is harmless.
            if scan.open || scan.depth > 0 || body.is_some() || starts_statement(line) {
                scan_code(line, &mut scan);
            }
            match body.as_mut() {
                Some(body) => body.push(line.to_owned()),
                None => outside.push(line),
            }
            continue;
        };
        scan.depth = 0;
        if let Some(lines) = body.take() {
            // Any fence line closes an open fence.
            if !script {
                blocks.push(lines.join("\n"));
            }
            script = false;
            continue;
        }
        if rest.contains("```") {
            continue; // a ``` pair on one line is inline code in prose
        }
        // Code may sit on the opener's line: ```openui root = ... or ```root = ...
        let code = if starts_statement(rest) {
            Some(rest.to_owned())
        } else if !tag.is_empty() && rest.starts_with('=') && !rest.starts_with("==") {
            Some(format!("{tag} {rest}"))
        } else {
            None
        };
        script = tag.eq_ignore_ascii_case("openui-js");
        body = Some(code.into_iter().collect());
    }
    if let Some(lines) = body {
        if !script {
            blocks.push(lines.join("\n")); // unterminated (streaming)
        }
    }
    if blocks.iter().any(|b| starts_program(b)) {
        return blocks.join("\n");
    }
    // No fence starts a program: use an unfenced one, if there is any.
    let unfenced = outside.iter().any(|l| starts_statement(l));
    if unfenced || blocks.iter().all(|b| js::trim(b).is_empty()) { outside.join("\n") } else { blocks.join("\n") }
}

/// Strip `//` and `#` line comments outside strings.
fn strip_comments(input: &str) -> String {
    let mut in_str: Option<u8> = None;
    let lines: Vec<&str> = input
        .split('\n')
        .map(|line| {
            let b = line.as_bytes();
            let mut i = 0;
            while i < b.len() {
                let c = b[i];
                if let Some(q) = in_str {
                    if c == b'\\' && i + 1 < b.len() {
                        i += 2;
                        continue;
                    }
                    if c == q {
                        in_str = None;
                    }
                } else if c == b'"' || c == b'\'' {
                    in_str = Some(c);
                } else if c == b'#' || (c == b'/' && b.get(i + 1) == Some(&b'/')) {
                    return js::trim_end(&line[..i]);
                }
                i += 1;
            }
            line
        })
        .collect();
    lines.join("\n")
}

/// Clean a model response: strip fences, comments and surrounding whitespace.
fn preprocess(input: &str) -> String {
    js::trim(&strip_comments(&strip_fences(js::trim(input)))).to_owned()
}

fn parse_with(input: &str, cat: &ParamMap, root_name: Option<&str>) -> ParseResult {
    let trimmed = preprocess(input);
    if trimmed.is_empty() {
        return empty_result(true);
    }
    let (text, was_incomplete) = auto_close(&trimmed);
    let parsed = parse_statements(&text);
    if parsed.is_empty() {
        return empty_result(was_incomplete);
    }
    let mut stmts = StmtMap::default();
    for stmt in parsed {
        stmts.set(stmt);
    }
    build_result(&stmts, was_incomplete, stmts.order.len(), cat, root_name, None)
}

// ───────────────────────── schema compilation ─────────────────────────

/// Replace `{$ref: "#/$defs/Name"}` to a data shape (an action or a named prop type) by
/// its body plus the keys beside the `$ref`. A type that refers to itself stays a
/// `$ref` inside its own body, so inlining ends.
fn inline_data_refs(node: &Value, defs: &HashMap<String, &Value>, inlining: &[&str], depth: usize) -> Value {
    if depth > js::MAX_DEPTH {
        return node.clone();
    }
    match node {
        Value::Object(obj) => {
            if let Some(Value::String(r)) = obj.get("$ref") {
                let Some(body) = defs.get(r).filter(|_| !inlining.contains(&r.as_str())) else {
                    return node.clone();
                };
                let mut path = inlining.to_vec();
                path.push(r);
                let mut merged = match inline_data_refs(body, defs, &path, depth + 1) {
                    Value::Object(body) => body,
                    Value::Array(items) => items.into_iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
                    _ => Object::new(),
                };
                for (k, v) in obj.iter().filter(|(k, _)| *k != "$ref") {
                    merged.insert(k, v.clone());
                }
                return Value::Object(merged);
            }
            Value::Object(obj.iter().map(|(k, v)| (k, inline_data_refs(v, defs, inlining, depth + 1))).collect())
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| inline_data_refs(v, defs, inlining, depth + 1)).collect())
        }
        other => other.clone(),
    }
}

fn compile_params(def: Option<&Value>, defs: &HashMap<String, &Value>) -> Vec<ParamDef> {
    let Some(def) = def.and_then(Value::as_object) else { return Vec::new() };
    let Some(Value::Object(properties)) = def.get("properties") else { return Vec::new() };
    let required = def.get("required");
    properties
        .iter()
        .map(|(key, property)| {
            let schema = if defs.is_empty() { property.clone() } else { inline_data_refs(property, defs, &[], 0) };
            ParamDef {
                name: key.to_owned(),
                required: match required {
                    Some(Value::Array(items)) => items.iter().any(|v| v.as_str() == Some(key)),
                    Some(Value::String(s)) => s.contains(key),
                    _ => false,
                },
                default_value: schema_default(Some(&schema)),
                schema: Some(schema),
            }
        })
        .collect()
}

/// `__schema0`, `__schema12`: the names zod gives untagged recursive types.
fn is_zod_hoisted(name: &str) -> bool {
    name.strip_prefix("__schema").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Compile a library JSON Schema document (`library.toJSONSchema()`) for parsing.
pub fn compile_schema(schema: &serde_json::Value) -> ParamMap {
    let schema = Value::from(schema);
    let empty = Object::new();
    let root = schema.as_object().unwrap_or(&empty);
    let section = |key: &str| root.get(key).and_then(Value::as_object).unwrap_or(&empty);
    // Top-level `properties` names the components; other `$defs` are data shapes.
    let components: Option<HashSet<String>> = match root.get("properties") {
        Some(Value::Object(props)) => Some(props.keys().map(str::to_owned).collect()),
        Some(Value::Array(items)) => Some((0..items.len()).map(|i| i.to_string()).collect()),
        Some(v) if v.truthy() => Some(HashSet::new()),
        _ => None,
    };
    let (all_defs, functions, actions) = (section("$defs"), section("functions"), section("actions"));
    let is_action_name = |name: &str| ACTION_DEF_NAMES.contains(&name) || actions.contains_key(name);

    let mut defs: HashMap<String, &Value> = HashMap::new();
    for (name, body) in all_defs.iter() {
        if is_zod_hoisted(name) {
            continue;
        }
        let is_data = match &components {
            Some(components) => !components.contains(name),
            None => is_action_name(name),
        };
        if is_data {
            defs.insert(format!("#/$defs/{name}"), body);
        }
    }

    let mut map = ParamMap::default();
    for (name, def) in all_defs.iter() {
        let skip = match &components {
            Some(components) => !components.contains(name),
            None => defs.contains_key(&format!("#/$defs/{name}")),
        };
        if !skip {
            map.insert(name.to_owned(), compile_params(Some(def), &defs));
        }
    }

    map.call_defs = builtin_calls().into_iter().collect();
    for (kind, calls) in [(CallKind::Function, functions), (CallKind::Action, actions)] {
        for (name, call) in calls.iter() {
            let params = compile_params(call.as_object().and_then(|c| c.get("params")), &defs);
            map.call_defs.insert(name.to_owned(), CallDef { kind, params, builtin: false, lazy: false });
        }
    }
    map
}

// ───────────────────────── public API ─────────────────────────

/// A parser for one component library.
#[derive(Debug, Clone)]
pub struct Parser {
    cat: ParamMap,
    root_name: Option<String>,
}

impl Parser {
    /// Create a parser from a library JSON Schema document and the name of the root
    /// component. Equivalent to the reference's `createParser(schema, root)`.
    pub fn new(schema: &serde_json::Value, root: Option<&str>) -> Self {
        Parser { cat: compile_schema(schema), root_name: root.map(str::to_owned) }
    }

    /// Parse a complete (or partial) program in one pass. Never fails: problems are
    /// reported in `meta`.
    pub fn parse(&self, text: &str) -> ParseResult {
        parse_with(text, &self.cat, self.root_name.as_deref())
    }

    /// A streaming parser for the same library.
    pub fn streaming(&self) -> StreamingParser {
        StreamingParser {
            cat: self.cat.clone(),
            root_name: self.root_name.clone(),
            buf: String::new(),
            cleaned: String::new(),
            completed_end: 0,
            completed: StmtMap::default(),
            completed_count: 0,
        }
    }

    /// The compiled library.
    pub fn param_map(&self) -> &ParamMap {
        &self.cat
    }
}

/// An incremental parser: feed chunks as they arrive, get the latest result each time.
/// Statements that are complete are parsed once and cached.
#[derive(Debug, Clone)]
pub struct StreamingParser {
    cat: ParamMap,
    root_name: Option<String>,
    /// Raw accumulated input.
    buf: String,
    /// `buf` with fences and comments stripped; statement boundaries are found in this.
    cleaned: String,
    /// How far into `cleaned` statements are already completed.
    completed_end: usize,
    completed: StmtMap,
    completed_count: usize,
}

impl StreamingParser {
    /// Create a streaming parser. Equivalent to `createStreamingParser(schema, root)`.
    pub fn new(schema: &serde_json::Value, root: Option<&str>) -> Self {
        Parser::new(schema, root).streaming()
    }

    /// Feed the next chunk. Pass `complete` once the stream has ended.
    pub fn push(&mut self, chunk: &str, complete: bool) -> ParseResult {
        self.buf.push_str(chunk);
        self.get_result(complete)
    }

    /// Set the full text so far. Only the new tail is processed; if the text was
    /// replaced rather than appended to, the parser starts over.
    pub fn set(&mut self, full_text: &str, complete: bool) -> ParseResult {
        if !full_text.starts_with(self.buf.as_str()) {
            self.reset();
        }
        let delta = &full_text[self.buf.len()..];
        self.buf.push_str(delta);
        self.get_result(complete)
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.cleaned.clear();
        self.completed_end = 0;
        self.completed.clear();
        self.completed_count = 0;
    }

    fn add_completed(&mut self, text: &str) {
        for stmt in parse_statements(js::trim(text)) {
            self.completed.set(stmt);
            self.completed_count += 1;
        }
    }

    /// Find statements completed since the last call; returns where the pending one starts.
    fn scan_new_completed(&mut self) -> usize {
        let cleaned = std::mem::take(&mut self.cleaned);
        let b = cleaned.as_bytes();
        let (mut depth, mut ternary_depth) = (0usize, 0usize);
        let mut in_str: Option<u8> = None;
        let mut esc = false;
        let mut stmt_start = self.completed_end;
        let mut i = self.completed_end;
        while i < b.len() {
            let c = b[i];
            i += 1;
            if esc {
                esc = false;
                continue;
            }
            if c == b'\\' && in_str.is_some() {
                esc = true;
                continue;
            }
            if let Some(q) = in_str {
                if c == q {
                    in_str = None;
                }
                continue;
            }
            match c {
                b'"' | b'\'' => in_str = Some(c),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b'?' if depth == 0 => ternary_depth += 1,
                b':' if depth == 0 && ternary_depth > 0 => ternary_depth -= 1,
                b'\n' if depth == 0 && ternary_depth == 0 => {
                    // A ternary may continue on the next line.
                    let next = b[i..].iter().find(|c| !matches!(c, b' ' | b'\t' | b'\r' | b'\n'));
                    if next == Some(&b'?') {
                        continue;
                    }
                    let text = cleaned[stmt_start..i - 1].to_owned();
                    self.add_completed(&text);
                    stmt_start = i;
                    self.completed_end = i;
                }
                _ => {}
            }
        }
        self.cleaned = cleaned;
        stmt_start
    }

    /// The latest result without consuming new data.
    pub fn get_result(&mut self, complete: bool) -> ParseResult {
        // If the completed prefix is no longer a prefix of the cleaned text (an opening
        // fence just appeared and shifted it), the cache is stale: start over.
        let next = preprocess(&self.buf);
        if !next.as_bytes().starts_with(&self.cleaned.as_bytes()[..self.completed_end.min(self.cleaned.len())]) {
            self.completed_end = 0;
            self.completed.clear();
            self.completed_count = 0;
        }
        self.cleaned = next;

        let pending_start = self.scan_new_completed();
        let pending_text = js::trim(self.cleaned.get(pending_start..).unwrap_or("")).to_owned();
        let (cat, root_name) = (&self.cat, self.root_name.as_deref());

        if pending_text.is_empty() {
            if self.completed_count == 0 {
                return empty_result(true);
            }
            return build_result(&self.completed, false, self.completed_count, cat, root_name, None);
        }

        let (closed, was_incomplete) = auto_close(&pending_text);
        let raw_stmts = split(&tokenize(&closed));
        if raw_stmts.is_empty() {
            if self.completed_count == 0 {
                return empty_result(was_incomplete);
            }
            return build_result(&self.completed, was_incomplete, self.completed_count, cat, root_name, None);
        }

        // New names render progressively; an existing name is replaced only once the
        // pending expression no longer needs automatic closing.
        let mut all = self.completed.clone();
        let mut pending_ids: HashSet<String> = HashSet::new();
        for raw in &raw_stmts {
            if self.completed.has(&raw.id) && was_incomplete {
                continue;
            }
            let stmt = classify_statement(raw, parse_expression(&raw.tokens));
            pending_ids.insert(raw.id.clone());
            all.set(stmt);
        }
        // A `$name` ending the raw text may still be growing (`$d` of `$dishes`): skip it
        // unless the stream is complete or the name already appears in full.
        let tail_name = (!complete).then(|| trailing_state_name(&self.buf)).flatten().filter(|tail| {
            pending_text.strip_suffix(tail.as_str()).is_some_and(|before| !contains_whole_name(before, tail))
        });
        let partial_ref = tail_name.map(|name| PartialRef { name, stmts: pending_ids });
        build_result(
            &all,
            was_incomplete,
            self.completed_count + raw_stmts.len(),
            cat,
            root_name,
            partial_ref.as_ref(),
        )
    }
}

/// `/\$\w+$/`: a `$name` at the very end of the text.
fn trailing_state_name(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let start = b.iter().rposition(|c| !js::is_word_byte(*c))?;
    (b[start] == b'$' && start + 1 < b.len()).then(|| text[start..].to_owned())
}

/// Whether `name` occurs in `text` not followed by a word character.
fn contains_whole_name(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| !text.as_bytes().get(at + name.len()).is_some_and(|c| js::is_word_byte(*c)))
}
