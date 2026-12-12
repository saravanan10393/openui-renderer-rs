//! The parser is total: no input may panic, overflow the stack or run away.

mod common;

use common::{Schemas, fixture};
use openui_lang::{
    NoHost, Object, PromptOptions, evaluate_program, generate_system_prompt, json_to_openui, merge_statements,
    parse_message,
};

/// A small deterministic generator (xorshift), so failures reproduce.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const FRAGMENTS: &[&str] = &[
    "(", ")", "[", "]", "{", "}", ",", ":", "=", "==", "!=", "?", ".", "+", "-", "*", "/", "%", "!", "&&", "||", "<", ">=",
    "\"", "'", "\\", "\n", "\r\n", " ", "\t", "$", "@", "#", "//", "```", "```openui\n", "root", "root = ", "Stack(", "Text(",
    "Query(", "Mutation(", "Action(", "@Each(", "@Run(", "@Set(", "@Count(", "$x", "null", "true", "1e309", "-0", ".5", "007",
    "\\u", "\\ud83d", "🐦", "é", "\u{2028}", "\u{a0}", "\u{feff}", "\0", "__proto__", "toString", "constructor", "x.y", "a[0]",
    "{k: \"Arr\"}", "{type: \"element\"}", "]]>openui:content", "]]>",
];

fn mutate(rng: &mut Rng, source: &str) -> String {
    let mut chars: Vec<char> = source.chars().collect();
    for _ in 0..1 + rng.below(6) {
        let at = rng.below(chars.len() + 1);
        match rng.below(6) {
            0 if !chars.is_empty() => {
                let end = (at + 1 + rng.below(8)).min(chars.len());
                chars.drain(at.min(end)..end);
            }
            1 if !chars.is_empty() => {
                let from = rng.below(chars.len());
                let end = (from + rng.below(20)).min(chars.len());
                let piece: Vec<char> = chars[from..end].to_vec();
                chars.splice(at..at, piece);
            }
            2 => chars.truncate(at),
            3 if chars.len() > 1 => {
                let other = rng.below(chars.len());
                let last = chars.len() - 1;
                chars.swap(at.min(last), other);
            }
            _ => {
                let piece: Vec<char> = FRAGMENTS[rng.below(FRAGMENTS.len())].chars().collect();
                chars.splice(at..at, piece);
            }
        }
    }
    chars.into_iter().collect()
}

/// Run everything the crate does with a program text.
fn exercise(schemas: &Schemas, name: &str, input: &str, rng: &mut Rng) {
    let schema = schemas.schema(name);
    let result = openui_lang::Parser::new(schema, schemas.root(name)).parse(input);
    serde_json::to_string(&result).expect("a parse result serialises");
    let evaluated = evaluate_program(&result, &Object::new(), &NoHost);
    serde_json::to_string(&evaluated.root).expect("an evaluated tree serialises");
    if let Some(root) = &result.root {
        json_to_openui(root, schema, Some(&result.state_declarations));
    }
    let _ = openui_lang::enrich_errors(&result.meta.errors, schema, &[]);

    let mut streaming = schemas.streaming(name);
    let mut rest = input;
    while !rest.is_empty() {
        let mut cut = (1 + rng.below(40)).min(rest.len());
        while !rest.is_char_boundary(cut) {
            cut += 1;
        }
        streaming.push(&rest[..cut], false);
        rest = &rest[cut..];
    }
    streaming.get_result(true);
    let mut half = input.len() / 2;
    while !input.is_char_boundary(half) {
        half -= 1;
    }
    streaming.set(&input[..half], true);

    merge_statements(input, input);
    parse_message(input, true);
    parse_message(input, false);
}

#[test]
fn mutated_programs_do_not_panic() {
    let schemas = Schemas::load();
    let fixture = fixture("parse.json");
    let cases = fixture["cases"].as_array().expect("cases");
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut runs = 0usize;
    for (i, case) in cases.iter().enumerate() {
        let (name, input) = (common::text(case, "schema"), common::text(case, "input"));
        // The long real scripts get fewer rounds each.
        let rounds = if input.len() > 1500 { 6 } else { 14 };
        for _ in 0..rounds {
            let other = common::text(&cases[rng.below(cases.len())], "input");
            let mutated = match rng.below(5) {
                0 => mutate(&mut rng, &format!("{input}\n{other}")),
                _ => mutate(&mut rng, input),
            };
            exercise(&schemas, name, &mutated, &mut rng);
            // The same text against another library.
            if i % 7 == 0 {
                exercise(&schemas, "hand", &mutated, &mut rng);
            }
            runs += 1;
        }
    }
    println!("fuzz: {runs} mutated programs, no panic");
}

#[test]
fn random_token_soup_does_not_panic() {
    let schemas = Schemas::load();
    let names = schemas.names();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let runs = 4000;
    for _ in 0..runs {
        let soup: String = (0..rng.below(60)).map(|_| FRAGMENTS[rng.below(FRAGMENTS.len())]).collect();
        let name = &names[rng.below(names.len())];
        exercise(&schemas, name, &soup, &mut rng);
    }
    println!("fuzz: {runs} token soups, no panic");
}

#[test]
fn arbitrary_schemas_do_not_panic() {
    let schemas = [
        serde_json::json!(null),
        serde_json::json!(5),
        serde_json::json!("schema"),
        serde_json::json!([]),
        serde_json::json!({ "properties": 5, "$defs": [] }),
        serde_json::json!({ "properties": [1, 2], "$defs": { "0": null, "1": 5 } }),
        serde_json::json!({ "$defs": { "A": null, "B": 5, "C": { "properties": [] }, "D": { "properties": { "x": null }, "required": 5 } } }),
        serde_json::json!({ "properties": { "A": {} }, "$defs": { "A": { "properties": { "x": { "$ref": "#/$defs/A" }, "y": { "$ref": "#/$defs/Self" } } }, "Self": { "$ref": "#/$defs/Self" } } }),
        serde_json::json!({ "properties": { "A": {} }, "$defs": { "A": { "properties": { "x": { "$ref": "#/$defs/P" } } }, "P": { "items": { "$ref": "#/$defs/Q" } }, "Q": { "anyOf": [{ "$ref": "#/$defs/P" }, { "$ref": "#/$defs/Q" }] } } }),
        serde_json::json!({ "functions": { "F": null, "G": { "params": 5 } }, "actions": { "H": [], "__proto__": {} } }),
    ];
    for schema in &schemas {
        for root in [None, Some("A"), Some("")] {
            let parser = openui_lang::Parser::new(schema, root);
            for input in ["root = A(\"x\", 1)", "a = A(A(A()))\nroot = @F(1) + @G()", "root = Action([@H(1)])", ""] {
                let result = parser.parse(input);
                serde_json::to_string(&result).expect("serialises");
                evaluate_program(&result, &Object::new(), &NoHost);
            }
        }
        generate_system_prompt(schema, &PromptOptions::default());
        generate_system_prompt(&serde_json::json!({ "components": schema, "root": schema }), &PromptOptions::default());
    }
}

/// Run on a thread with a small stack, so that recursion without a depth limit fails
/// here rather than only on a platform with a smaller default.
fn on_small_stack(work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(work)
        .expect("thread")
        .join()
        .expect("no panic or stack overflow");
}

#[test]
fn deep_nesting_does_not_overflow_the_stack() {
    on_small_stack(|| {
        let schemas = Schemas::load();
        let mut rng = Rng(7);
        let n = 20_000;
        let nest = |open: &str, close: &str| format!("root = R({}1{})", open.repeat(n), close.repeat(n));
        let programs = [
            nest("[", "]"),
            nest("(", ")"),
            nest("{a: ", "}"),
            nest("Leaf(", ")"),
            nest("-", ""),
            nest("!", ""),
            nest("@Each([1], \"x\", ", ")"),
            nest("@Count(", ")"),
            nest("Action([", "])"),
            format!("root = R({}1)", "1 ? 2 : ".repeat(n)),
            format!("root = R({}1)", "1 + ".repeat(n)),
            format!("root = R(x{})", ".y".repeat(n)),
            format!("root = R(x{})", "[0]".repeat(n)),
            format!("root = R({})", "[".repeat(n)),
            format!("root = R({})", "{a:".repeat(n)),
            format!("{}\nroot = R(s0)", (0..n).map(|i| format!("s{i} = Leaf(s{})", i + 1)).collect::<Vec<_>>().join("\n")),
            format!("{}\nroot = R(s0)", (0..n).map(|i| format!("s{i} = s{} + 1", i + 1)).collect::<Vec<_>>().join("\n")),
            format!("{}\nroot = R(s0)", (0..n).map(|i| format!("s{i} = [s{}]", i + 1)).collect::<Vec<_>>().join("\n")),
            format!("{}\nroot = R(q0.x)", (0..2000).map(|i| format!("q{i} = Query(\"t\", {{a: q{}.x}})", i + 1)).collect::<Vec<_>>().join("\n")),
        ];
        for (i, program) in programs.iter().enumerate() {
            let started = std::time::Instant::now();
            let schema = schemas.schema("anyroot");
            let result = openui_lang::Parser::new(schema, Some("R")).parse(program);
            serde_json::to_string(&result).expect("serialises");
            evaluate_program(&result, &Object::new(), &NoHost);
            if let Some(root) = &result.root {
                json_to_openui(root, schema, Some(&result.state_declarations));
            }
            // Streamed in three pieces, cut anywhere.
            let mut streaming = schemas.streaming("anyroot");
            let (a, b) = (rng.below(program.len()), rng.below(program.len()));
            let (a, b) = (a.min(b), a.max(b));
            streaming.push(&program[..a], false);
            streaming.push(&program[a..b], false);
            streaming.push(&program[b..], true);
            merge_statements(program, program);
            println!("deep program {i}: {:?}", started.elapsed());
        }
    });
}

/// Each statement uses the next one twice, so the tree doubles at every link. The
/// expansion budget bounds it.
#[test]
fn doubling_references_stay_bounded() {
    on_small_stack(|| {
        let schemas = Schemas::load();
        let parser = openui_lang::Parser::new(schemas.schema("anyroot"), Some("R"));
        let chain = |link: &dyn Fn(usize) -> String, last: &str| {
            format!("{}\na60 = {last}\nroot = R(a0)", (0..60).map(link).collect::<Vec<_>>().join("\n"))
        };
        let programs = [
            chain(&|i| format!("a{i} = [a{n}, a{n}]", n = i + 1), "1"),
            chain(&|i| format!("a{i} = Leaf([a{n}, a{n}])", n = i + 1), "1"),
            chain(&|i| format!("a{i} = a{n} + a{n}", n = i + 1), "$x"),
            // An unresolved reference at the end defeats the per-statement cache.
            chain(&|i| format!("a{i} = [a{n}, a{n}]", n = i + 1), "missing"),
            chain(&|i| format!("a{i} = a{n} + a{n}", n = i + 1), "missing + $x"),
        ];
        for program in &programs {
            let started = std::time::Instant::now();
            let result = parser.parse(program);
            let size = serde_json::to_string(&result).expect("serialises").len();
            evaluate_program(&result, &Object::new(), &NoHost);
            assert!(size < 400_000_000, "output of {size} bytes");
            assert!(started.elapsed().as_secs() < 120, "took {:?}", started.elapsed());
        }
    });
}
