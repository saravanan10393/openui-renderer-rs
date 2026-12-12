//! Differential tests against the reference implementation (`@openuidev/lang-core`).
//!
//! The fixtures in `tests/fixtures` hold the reference's output for every input; they
//! are written by `tests/reference/generate.mjs`. Each test compares this crate's
//! output with it, as the exact JSON text `JSON.stringify` produces.

mod common;

use std::collections::HashMap;

use common::{Schemas, Tally, canonical, canonical_of, fixture, hash_of, text};
use openui_lang::eval::RuntimeFunction;
use openui_lang::js;
use openui_lang::{
    BuildMessageInput, Object, ProgramHost, PromptOptions, Value, build_message, enrich_errors, evaluate_program,
    generate_system_prompt, json_to_openui, merge_statements, merge_statements_with_root, parse_message,
};
use serde_json::Value as Json;

fn cases(fixture: &Json) -> &Vec<Json> {
    fixture["cases"].as_array().expect("cases")
}

#[test]
fn parse_matches_reference() {
    let schemas = Schemas::load();
    let parsers = schemas.parsers();
    let fixture = fixture("parse.json");
    let mut tally = Tally::new("parse");
    for case in cases(&fixture) {
        let result = parsers[text(case, "schema")].parse(text(case, "input"));
        tally.check(text(case, "name"), &canonical(&case["result"]), &canonical_of(&result));
    }
    tally.finish();
}

/// Every prefix of every program (cut between code points) through `parse`.
#[test]
fn every_prefix_parses_like_reference() {
    let schemas = Schemas::load();
    let parsers = schemas.parsers();
    let fixture = fixture("streaming.json");
    let mut tally = Tally::new("parse of every prefix");
    for case in cases(&fixture) {
        let (name, input) = (text(case, "name"), text(case, "input"));
        let parser = &parsers[text(case, "schema")];
        let from = case["from"].as_u64().unwrap_or(0) as usize;
        let expected = case["parse"].as_array().expect("parse hashes");
        let ends: Vec<usize> = input.char_indices().map(|(at, c)| at + c.len_utf8()).skip(from).collect();
        assert_eq!(ends.len(), expected.len(), "{name}: prefix count");
        for (end, expected) in ends.into_iter().zip(expected) {
            let actual = hash_of(&parser.parse(&input[..end]));
            tally.check_with(|| format!("{name} prefix {:?}", &input[..end]), expected.as_str().unwrap_or(""), &actual);
        }
    }
    tally.finish();
}

/// Every program pushed into the streaming parser one code point at a time.
#[test]
fn streaming_push_matches_reference() {
    let schemas = Schemas::load();
    let fixture = fixture("streaming.json");
    let mut tally = Tally::new("streaming push, one code point at a time");
    let mut complete = Tally::new("streaming result at end of stream");
    for case in cases(&fixture) {
        let (name, input) = (text(case, "name"), text(case, "input"));
        let from = case["from"].as_u64().unwrap_or(0) as usize;
        let expected = case["push"].as_array().expect("push hashes");
        let mut parser = schemas.streaming(text(case, "schema"));
        let mut buf = [0u8; 4];
        for (i, c) in input.chars().enumerate() {
            let result = parser.push(c.encode_utf8(&mut buf), false);
            if i < from {
                continue;
            }
            let end = input.char_indices().nth(i).map_or(input.len(), |(at, c)| at + c.len_utf8());
            tally.check_with(
                || format!("{name} after {:?}", &input[..end]),
                expected[i - from].as_str().unwrap_or(""),
                &hash_of(&result),
            );
        }
        complete.check(name, &canonical(&case["complete"]), &canonical_of(&parser.get_result(true)));
    }
    tally.finish();
    complete.finish();
}

/// Every program fed through `set` in uneven chunks.
#[test]
fn streaming_set_matches_reference() {
    let schemas = Schemas::load();
    let fixture = fixture("streaming.json");
    let mut tally = Tally::new("streaming set, uneven chunks");
    for case in cases(&fixture) {
        let (name, input) = (text(case, "name"), text(case, "input"));
        let ends: Vec<usize> = input.char_indices().map(|(at, c)| at + c.len_utf8()).collect();
        let mut parser = schemas.streaming(text(case, "schema"));
        let mut points = 0usize;
        let sizes = case["sizes"].as_array().expect("sizes");
        for (size, expected) in sizes.iter().zip(case["set"].as_array().expect("set hashes")) {
            points += size.as_u64().unwrap_or(0) as usize;
            let prefix = &input[..ends[points - 1]];
            let actual = hash_of(&parser.set(prefix, false));
            tally.check_with(|| format!("{name} set {prefix:?}"), expected.as_str().unwrap_or(""), &actual);
        }
        tally.check(name, text(case, "setComplete"), &hash_of(&parser.set(input, true)));
    }
    tally.finish();
}

/// Scripted sessions: replaced text, fences arriving late, growing `$names`.
#[test]
fn streaming_sessions_match_reference() {
    let schemas = Schemas::load();
    let fixture = fixture("streaming.json");
    let mut tally = Tally::new("streaming sessions");
    for (i, session) in fixture["set"].as_array().expect("sessions").iter().enumerate() {
        let mut parser = schemas.streaming(text(session, "schema"));
        for (j, step) in session["steps"].as_array().expect("steps").iter().enumerate() {
            let (chunk, complete) = (text(step, "text"), step["complete"].as_bool().unwrap_or(false));
            let result = match text(step, "op") {
                "push" => parser.push(chunk, complete),
                "set" => parser.set(chunk, complete),
                _ => parser.get_result(complete),
            };
            tally.check(&format!("session {i} step {j}"), &canonical(&step["result"]), &canonical_of(&result));
        }
    }
    tally.finish();
}

fn number(args: &Object, key: &str) -> f64 {
    args.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

/// The Rust twins of `functionImpls` in `tests/reference/libraries.mjs`.
fn function_impl(name: &str) -> Box<dyn Fn(&Object) -> Result<Value, String>> {
    match name {
        "Percent" => Box::new(|args| {
            let share = js::math_round(number(args, "part") / number(args, "total") * 100.0);
            Ok(Value::string(format!("{}%", js::number_to_string(share))))
        }),
        "Fail" => Box::new(|_| Err("boom".to_owned())),
        "Wrong" => Box::new(|_| Ok(Value::Number(42.0))),
        "Label" => Box::new(|args| {
            let name = args.get("name").map(Value::to_js_string).unwrap_or_else(|| "undefined".into());
            Ok(Value::string(if args.get("upper").is_some_and(Value::truthy) { name.to_uppercase() } else { name }))
        }),
        "Twice" => Box::new(|args| Ok(Value::Number(number(args, "n") * 2.0))),
        other => panic!("no implementation for function {other}"),
    }
}

struct Host {
    reactive: Vec<(String, String)>,
    functions: Option<HashMap<String, RuntimeFunction>>,
    actions: Option<Object>,
    results: Option<Object>,
}

impl ProgramHost for Host {
    fn query_result(&self, id: &str) -> Option<Value> {
        self.results.as_ref()?.get(id).cloned()
    }

    fn mutation_result(&self, id: &str) -> Option<Value> {
        self.results.as_ref()?.get(id).cloned()
    }

    fn is_reactive(&self, component: &str, prop: &str) -> bool {
        self.reactive.iter().any(|(c, p)| c == component && p == prop)
    }

    fn functions(&self) -> Option<&HashMap<String, RuntimeFunction>> {
        self.functions.as_ref()
    }

    fn actions(&self) -> Option<&Object> {
        self.actions.as_ref()
    }
}

fn object(json: &Json) -> Option<Object> {
    Value::from(json).as_object().cloned()
}

fn host(schemas: &Schemas, name: &str, results: &Json) -> Host {
    let schema = schemas.schema(name);
    let functions = schema.get("functions").and_then(Json::as_object).map(|functions| {
        functions
            .iter()
            .map(|(name, spec)| {
                let function = RuntimeFunction {
                    params: Value::from(&spec["params"]),
                    returns: spec.get("returns").map(Value::from),
                    func: function_impl(name),
                };
                (name.clone(), function)
            })
            .collect()
    });
    Host { reactive: schemas.reactive(name), functions, actions: schema.get("actions").and_then(object), results: object(results) }
}

#[test]
fn evaluation_matches_reference() {
    let schemas = Schemas::load();
    let parsers = schemas.parsers();
    let fixture = fixture("eval.json");
    let mut tally = Tally::new("evaluate");
    for case in cases(&fixture) {
        let schema = text(case, "schema");
        let result = parsers[schema].parse(text(case, "input"));
        let state = object(&case["state"]).unwrap_or_default();
        let evaluated = evaluate_program(&result, &state, &host(&schemas, schema, &case["queryResults"]));
        let actual = serde_json::json!({ "root": evaluated.root, "errors": evaluated.errors });
        tally.check(text(case, "name"), &canonical(&case["output"]), &canonical(&actual));
    }
    tally.finish();
}

#[test]
fn serialisation_matches_reference() {
    let schemas = Schemas::load();
    let parsers = schemas.parsers();
    let fixture = fixture("serialize.json");
    let mut tally = Tally::new("json_to_openui");
    for case in cases(&fixture) {
        let (name, schema) = (text(case, "name"), text(case, "schema"));
        let result = parsers[schema].parse(text(case, "input"));
        let root = result.root.as_ref().unwrap_or_else(|| panic!("{name}: the reference has a root, this parse has none"));
        let bare = json_to_openui(root, schemas.schema(schema), None);
        let with_state = json_to_openui(root, schemas.schema(schema), Some(&result.state_declarations));
        tally.check(&format!("{name} (bare)"), &canonical(&case["bare"]), &canonical(&serde_json::json!({ "text": bare })));
        tally.check(
            &format!("{name} (with state)"),
            &canonical(&case["withState"]),
            &canonical(&serde_json::json!({ "text": with_state })),
        );
    }
    tally.finish();
}

#[test]
fn enriched_errors_match_reference() {
    let schemas = Schemas::load();
    let parsers = schemas.parsers();
    let fixture = fixture("enrich.json");
    let mut tally = Tally::new("enrich_errors");
    for case in cases(&fixture) {
        let schema = text(case, "schema");
        let result = parsers[schema].parse(text(case, "input"));
        let names: Vec<&str> = case["names"].as_array().expect("names").iter().filter_map(Json::as_str).collect();
        let enriched = enrich_errors(&result.meta.errors, schemas.schema(schema), &names);
        tally.check(text(case, "name"), &canonical(&case["errors"]), &canonical_of(&enriched));
    }
    tally.finish();
}

#[test]
fn prompts_match_reference_byte_for_byte() {
    let fixture = fixture("prompt.json");
    let mut tally = Tally::new("generate_system_prompt");
    for case in cases(&fixture) {
        let library = &fixture["libraries"][text(case, "library")];
        let options: PromptOptions = serde_json::from_value(case["options"].clone()).expect("prompt options");
        let name = format!("{} {}", text(case, "library"), case["options"]);
        tally.check(&name, text(case, "prompt"), &generate_system_prompt(library, &options));
    }
    tally.finish();
}

#[test]
fn merge_matches_reference() {
    let fixture = fixture("merge.json");
    let mut tally = Tally::new("merge_statements");
    for (i, case) in cases(&fixture).iter().enumerate() {
        let (existing, patch) = (text(case, "existing"), text(case, "patch"));
        let merged = match case["rootId"].as_str() {
            Some(root) => merge_statements_with_root(existing, patch, root),
            None => merge_statements(existing, patch),
        };
        tally.check(&format!("merge {i}: {patch:?}"), text(case, "merged"), &merged);
    }
    tally.finish();
}

#[test]
fn message_protocol_matches_reference() {
    let fixture = fixture("message.json");
    let mut tally = Tally::new("parse_message");
    for case in fixture["parse"].as_array().expect("parse cases") {
        let (raw, streaming) = (text(case, "raw"), case["streaming"].as_bool().unwrap_or(false));
        let parsed = parse_message(raw, streaming);
        tally.check(&format!("{raw:?} streaming={streaming}"), &canonical(&case["parsed"]), &canonical_of(&parsed));
    }
    tally.finish();

    let mut tally = Tally::new("build_message");
    for case in fixture["build"].as_array().expect("build cases") {
        let input = &case["input"];
        let attributes: Vec<(&str, &str)> = input
            .get("attributes")
            .and_then(Json::as_object)
            .map(|a| a.iter().map(|(k, v)| (k.as_str(), v.as_str().unwrap_or(""))).collect())
            .unwrap_or_default();
        let built = build_message(&BuildMessageInput {
            content: text(input, "content"),
            context: input.get("context"),
            attributes: &attributes,
            end: input["end"].as_bool().unwrap_or(false),
        });
        tally.check(&input.to_string(), text(case, "built"), &built);
    }
    tally.finish();
}

/// Inputs where this crate is known to differ from the reference (see the README).
/// They are compared exactly like every other input, so this test is expected to fail:
/// it lists each known difference and would show one that stopped being a difference.
#[test]
#[ignore = "fails on purpose: lists the documented differences from the reference (run with --ignored)"]
fn known_differences_from_reference() {
    let schemas = Schemas::load();
    let parsers = schemas.parsers();
    let fixture = fixture("known_differences.json");
    let mut tally = Tally::new("known differences");
    for case in cases(&fixture) {
        let (name, schema) = (text(case, "name"), text(case, "schema"));
        let result = parsers[schema].parse(text(case, "input"));
        tally.check(&format!("{name} parse"), text(case, "parse"), &canonical_of(&result));
        let evaluated = evaluate_program(&result, &Object::new(), &host(&schemas, schema, &case["queryResults"]));
        let actual = serde_json::json!({ "root": evaluated.root, "errors": evaluated.errors });
        tally.check(&format!("{name} evaluate"), text(case, "evaluate"), &canonical(&actual));
    }
    tally.finish();
}
