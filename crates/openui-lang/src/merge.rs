//! Edit/merge: apply a patch (a partial program) to an existing program.

use std::collections::{HashMap, HashSet};

use crate::ast::AstNode;
use crate::expressions::parse_expression;
use crate::js;
use crate::lexer::tokenize;
use crate::parser::strip_fences;
use crate::statements::split;

struct ParsedStatement<'a> {
    id: String,
    ast: AstNode,
    raw: &'a str,
}

/// Split with the parser's own splitter and keep each statement's source text.
fn parse_statements(input: &str) -> Vec<ParsedStatement<'_>> {
    split(&tokenize(input))
        .into_iter()
        .map(|stmt| ParsedStatement {
            ast: parse_expression(&stmt.tokens),
            raw: js::trim_end(input.get(stmt.start..stmt.end).unwrap_or("")),
            id: stmt.id,
        })
        .collect()
}

fn collect_refs(node: &AstNode) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    node.walk(&mut |current| {
        if let AstNode::Ref(n) | AstNode::RuntimeRef { n, .. } = current {
            if !out.contains(&n.as_str()) {
                out.push(n);
            }
        }
    });
    out
}

/// Merge `patch` into `existing`, using `root` as the entry statement.
///
/// Patch statements replace existing ones by name or are appended; `name = null`
/// deletes a statement. If the merged program has a root statement, statements it does
/// not reach are dropped, except `$state` declarations.
pub fn merge_statements(existing: &str, patch: &str) -> String {
    merge_statements_with_root(existing, patch, "root")
}

/// [`merge_statements`] with a root statement name other than `root`.
pub fn merge_statements_with_root(existing: &str, patch: &str, root_id: &str) -> String {
    let existing_stmts = parse_statements(existing);
    let stripped = strip_fences(patch);
    let patch_stmts = parse_statements(&stripped);

    if existing_stmts.is_empty() {
        return patch_stmts.iter().map(|s| s.raw).collect::<Vec<_>>().join("\n");
    }
    if patch_stmts.is_empty() {
        return existing.to_owned();
    }

    let mut merged: HashMap<&str, (&str, &AstNode)> = HashMap::new();
    let mut order: Vec<&str> = Vec::new();
    for stmt in &existing_stmts {
        if merged.insert(&stmt.id, (stmt.raw, &stmt.ast)).is_none() {
            order.push(&stmt.id);
        }
    }
    for stmt in &patch_stmts {
        if stmt.ast == AstNode::Null {
            merged.remove(stmt.id.as_str());
            order.retain(|id| *id != stmt.id);
            continue;
        }
        if merged.insert(&stmt.id, (stmt.raw, &stmt.ast)).is_none() {
            order.push(&stmt.id);
        }
    }

    // Garbage-collect what the root no longer reaches. Without a root, keep everything.
    if merged.contains_key(root_id) {
        let mut reachable: HashSet<&str> = HashSet::from([root_id]);
        let mut queue: Vec<&str> = vec![root_id];
        while let Some(id) = queue.pop() {
            let Some((_, ast)) = merged.get(id) else { continue };
            for name in collect_refs(ast) {
                if let Some((key, _)) = merged.get_key_value(name) {
                    if reachable.insert(key) {
                        queue.push(key);
                    }
                }
            }
        }
        order.retain(|id| reachable.contains(id) || id.starts_with('$'));
    }

    order.iter().filter_map(|id| merged.get(id).map(|(raw, _)| *raw)).collect::<Vec<_>>().join("\n")
}
