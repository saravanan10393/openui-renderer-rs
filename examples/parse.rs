//! Parse a program from stdin against a library schema file: `parse <schema.json> [root]`.
use std::io::Read;

fn main() {
    let mut args = std::env::args().skip(1);
    let schema_path = args.next().expect("usage: parse <schema.json> [root] < program");
    let root = args.next();
    let schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(schema_path).expect("schema file")).expect("schema JSON");
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).expect("stdin");
    let result = openui_lang::Parser::new(&schema, root.as_deref()).parse(&text);
    println!("{}", serde_json::to_string_pretty(&result).expect("serialisable"));
}
