//! `openui-fframes openui <command> [--library <file>]`: OpenUI Lang for any component
//! library, done by the `openui-lang` crate. A host calls these instead of a JavaScript
//! parser. Without `--library` the library is the video library of `openui-fframes`; with
//! it, the file holds another library as `{ "spec": ..., "schema": ... }`: the spec and
//! JSON Schema that `openui-fframes library` prints for the video library, and that
//! OpenUI's `library.toSpec()` and `library.toJSONSchema()` give for a JavaScript one.
//!
//! - `prompt`: options as JSON on stdin, the system prompt on stdout.
//! - `parse`: `{source, state}` on stdin, the evaluated program on stdout.
//! - `stream`: one `{chunk, done}` per stdin line while the model writes; after each, one
//!   line on stdout with the program so far.
//! - `merge`: `{source, patch}` on stdin, the merged program on stdout.

use openui_lang::{Object, ParseResult, Parser, PromptOptions, Value, evaluate_program, generate_system_prompt, merge_statements};
use serde_json::{Value as Json, json};
use std::io::{BufRead, Read, Write};
use std::process::ExitCode;

fn stdin_json() -> Result<Json, String> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).map_err(|error| error.to_string())?;
    serde_json::from_str(if text.trim().is_empty() { "{}" } else { &text }).map_err(|error| format!("stdin is not JSON: {error}"))
}

/// The program evaluated with its `$variables`: `state` replaces the defaults of the
/// variables the program declares.
fn report(result: &ParseResult, state: &Json) -> Json {
    let mut values = Object::new();
    for (name, value) in state.as_object().into_iter().flatten() {
        if result.state_declarations.contains_key(name) && !value.is_null() {
            values.insert(name.clone(), Value::from(value));
        }
    }
    let evaluated = evaluate_program(result, &values, &openui_lang::NoHost);
    let mut problems: Vec<String> = result.meta.errors.iter().map(|error| error.message.clone()).collect();
    if !result.meta.unresolved.is_empty() {
        problems.push(format!("Undefined names: {}", result.meta.unresolved.join(", ")));
    }
    if result.root.is_none() {
        problems.push("The program has no usable root statement.".into());
    }
    problems.extend(evaluated.errors.iter().map(|error| error.message.clone()));

    let defaults = serde_json::to_value(&result.state_declarations).unwrap_or(Json::Null);
    let mut current = defaults.clone();
    for (name, value) in values.iter() {
        current[name] = value.to_json();
    }
    let root = serde_json::to_value(&evaluated.root).unwrap_or(Json::Null);
    let scenes = root["props"]["scenes"].as_array().map_or(0, |scenes| scenes.iter().filter(|scene| !scene.is_null()).count());
    json!({ "root": root, "problems": problems, "scenes": scenes, "defaults": defaults, "values": current, "incomplete": result.meta.incomplete })
}

/// The component library the commands work with: its prompt spec and its JSON Schema.
fn library(file: Option<&str>) -> Result<(Json, Json), String> {
    let Some(file) = file else {
        let library = openui_fframes::script::library();
        return Ok((library.to_spec(), library.to_json_schema()));
    };
    let text = std::fs::read_to_string(file).map_err(|error| format!("cannot read the library {file}: {error}"))?;
    let library: Json = serde_json::from_str(&text).map_err(|error| format!("the library {file} is not JSON: {error}"))?;
    match (library.get("spec"), library.get("schema")) {
        (Some(spec), Some(schema)) => Ok((spec.clone(), schema.clone())),
        _ => Err(format!("the library {file} needs a `spec` and a `schema`")),
    }
}

fn run(command: &str, library_file: Option<&str>) -> Result<(), String> {
    let (spec, schema) = library(library_file)?;
    let parser = Parser::new(&schema, spec["root"].as_str());
    match command {
        "prompt" => {
            let options: PromptOptions = serde_json::from_value(stdin_json()?).map_err(|error| error.to_string())?;
            print!("{}", generate_system_prompt(&spec, &options));
        }
        "parse" => {
            let input = stdin_json()?;
            println!("{}", report(&parser.parse(input["source"].as_str().unwrap_or("")), &input["state"]));
        }
        "merge" => {
            let input = stdin_json()?;
            print!("{}", merge_statements(input["source"].as_str().unwrap_or(""), input["patch"].as_str().unwrap_or("")));
        }
        "stream" => {
            let mut stream = parser.streaming();
            let mut out = std::io::stdout().lock();
            for line in std::io::stdin().lock().lines() {
                let line = line.map_err(|error| error.to_string())?;
                let input: Json = serde_json::from_str(&line).map_err(|error| format!("a stream line is not JSON: {error}"))?;
                let result = stream.push(input["chunk"].as_str().unwrap_or(""), input["done"].as_bool().unwrap_or(false));
                writeln!(out, "{}", report(&result, &input["state"])).map_err(|error| error.to_string())?;
                out.flush().map_err(|error| error.to_string())?;
            }
        }
        other => return Err(format!("unknown command `openui {other}`: use prompt, parse, stream or merge")),
    }
    Ok(())
}

pub fn main(command: &str, library_file: Option<&str>) -> ExitCode {
    match run(command, library_file) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
