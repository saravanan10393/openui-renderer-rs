# openui-lang

OpenUI Lang in Rust: a port of the reference implementation, the npm package
`@openuidev/lang-core` (version 1.3.0), without any rendering code.

OpenUI Lang is a small declarative language a model writes instead of JSON to describe a
UI: one `name = Component(args...)` statement per line, positional arguments, references
between statements, `$variables`, `Query`/`Mutation` statements and `@Builtin` calls.
This crate does the framework-independent part:

- describe a component library and produce its prompt spec and JSON Schema;
- generate the system prompt that teaches a model the language and the library;
- parse what the model writes, in one pass or while it streams, into an element tree
  with validation errors;
- evaluate the dynamic parts of that tree (expressions, built-ins, actions) to concrete
  values;
- merge a patch into a program, turn a tree back into source text, and read and write
  the message protocol.

What you do with the resulting element tree (render it, turn it into video frames) is up
to you.

The output is checked against the reference for every one of these: see
[Conformance](#conformance).

Dependencies: `serde` and `serde_json` (with `preserve_order`, because key order is part
of the output, and `float_roundtrip`, because numbers in JSON text must parse to the same
`f64` as in JavaScript). No `unsafe`.

## Usage

```rust
use openui_lang::{
    Component, Library, NoHost, Object, Parser, PromptOptions, Prop, PropType, evaluate_program,
    generate_system_prompt,
};

// 1. Define the library. Props are positional, in this order.
let library = Library::new(
    "Stack",
    vec![
        Component::new(
            "Stack",
            "A column of children",
            vec![Prop::required("children", PropType::array(PropType::component("Text")))],
        ),
        Component::new(
            "Text",
            "A line of text",
            vec![
                Prop::required("text", PropType::String),
                Prop::optional("size", PropType::enumeration(&["s", "m", "l"])),
            ],
        ),
    ],
);

// 2. Generate the system prompt for the model.
let prompt = generate_system_prompt(&library.to_spec(), &PromptOptions::default());
assert!(prompt.contains(r#"Text(text: string, size?: "s" | "m" | "l")"#));

// 3. Parse what the model wrote. Parsing never fails; problems are listed in `meta`.
let parser = Parser::new(&library.to_json_schema(), Some("Stack"));
let result = parser.parse(
    r#"$name = "Ada"
root = Stack([greeting])
greeting = Text("Hello " + $name, "l")"#,
);
assert!(result.meta.errors.is_empty());
assert!(result.root.is_some());

// 4. Evaluate the expressions. `Object::new()` means "use the declared $variable defaults".
let evaluated = evaluate_program(&result, &Object::new(), &NoHost);
let root = serde_json::to_value(&evaluated.root).unwrap();
assert_eq!(root["props"]["children"][0]["props"]["text"], "Hello Ada");
```

`serde_json::to_value(&result)` gives exactly the JSON the reference's
`JSON.stringify(parser.parse(text))` gives: same keys, same key order, `undefined` fields
left out.

### Streaming

```rust
use openui_lang::StreamingParser;

let schema = serde_json::json!({
    "properties": { "Note": {} },
    "$defs": { "Note": { "properties": { "text": { "type": "string" } }, "required": ["text"] } }
});
let mut parser = StreamingParser::new(&schema, Some("Note"));
let partial = parser.push("root = Note(\"Hel", false);
assert!(partial.meta.incomplete);
assert_eq!(partial.root.unwrap().props.get("text").unwrap().as_str(), Some("Hel"));

let done = parser.push("lo\")", true);
assert!(!done.meta.incomplete);
```

`push(chunk, complete)` appends, `set(full_text, complete)` takes the whole text so far
(and starts over if it was replaced rather than extended), `get_result(complete)` gives
the latest result. Pass `complete = true` once the stream has ended.

### Queries, mutations and library functions

This crate runs no tools and makes no network requests. `Query(...)` and `Mutation(...)`
statements are parsed into `ParseResult::query_statements` and `mutation_statements`
(tool name, arguments, defaults and refresh interval as AST, plus the `$variables` and
queries they depend on). To evaluate a program that reads their results, implement
`ProgramHost`:

```rust
use openui_lang::{Object, ProgramHost, Value};

struct Host {
    results: Object,
}

impl ProgramHost for Host {
    fn query_result(&self, statement_id: &str) -> Option<Value> {
        self.results.get(statement_id).cloned()
    }
}
```

Without a result a query reads as its declared defaults (its third argument), as it does
in the reference before the first fetch returns, and a mutation as `{status: "idle"}`.
`ProgramHost::functions` supplies implementations of the library's own `@Functions`,
`actions` its custom actions, and `is_reactive` says which props are `$binding` props.
`evaluate`, `evaluate_element_props` and `evaluate_root` in the `eval` module are the
lower-level entry points with the reference's signatures.

### Command line

`cargo run -p openui-lang --example parse -- schema.json Root < program.openui` prints
the parse result as JSON.

## Modules

The layout mirrors the reference's source files.

| Module | Reference file | Contents |
| --- | --- | --- |
| `lexer` | `parser/lexer.ts` | `tokenize` |
| `statements` | `parser/statements.ts` | `auto_close`, `split` |
| `expressions` | `parser/expressions.ts` | `parse_expression` (Pratt parser) |
| `ast` | `parser/ast.ts` | `AstNode`, `Statement`, node walking |
| `builtins` | `parser/builtins.ts` | the built-in functions and action steps |
| `validation` | `parser/validation.ts` | error types and messages, `ParamMap`, schema checks |
| `materialize` | `parser/materialize.ts` | references, positional args to named props |
| `parser` | `parser/parser.ts` | `Parser`, `StreamingParser`, `ParseResult`, fences and comments |
| `eval` | `runtime/evaluator.ts`, `evaluate-tree.ts`, `evaluate-prop.ts` | the evaluator and `ProgramHost` |
| `merge` | `parser/merge.ts` | `merge_statements` |
| `serialize` | `parser/serialize.ts` | `json_to_openui`, `serialize_ast_node` |
| `prompt` | `parser/prompt.ts` | `generate_system_prompt` |
| `library` | `library.ts`, `signature.ts`, `functions.ts` | `Library` and its parts |
| `enrich_errors` | `parser/enrich-errors.ts` | `enrich_errors` |
| `message` | `message.ts` | `parse_message`, `build_message` |
| `value` | (JavaScript values) | `Value`, `Object`, `ElementNode` |
| `js` | (JavaScript semantics) | number printing and parsing, trimming, rounding, string order |

## Feature matrix

"Tested" means compared with the reference's output by the conformance tests.

| Reference (`@openuidev/lang-core`) | Here | Status |
| --- | --- | --- |
| `createParser(schema, root).parse` | `Parser::new(schema, root).parse` | Ported, tested |
| `createStreamingParser` (`push`, `set`, `getResult`) | `StreamingParser` (`push`, `set`, `get_result`) | Ported, tested |
| `tokenize`, `split`, `autoClose`, `parseExpression` | `lexer::tokenize`, `statements::split`, `statements::auto_close`, `expressions::parse_expression` | Ported, tested through the parser |
| `generateSystemPrompt({ library, promptOptions })`, `generatePrompt` | `generate_system_prompt(spec, options)` | Ported, tested byte for byte |
| `generateSystemPrompt({ cloud: true, ... })` | none | Not ported |
| `createLibrary`, `defineComponent`, `defineFunction`, `defineAction`, `tagSchemaId`, `action()`, `steps.X.ref`, `markReactive` | `Library`, `Component`, `Function`, `Action`, `PropType::{Named, Action, ActionRef}`, `Prop::reactive` | Ported for the types listed below, tested |
| `library.toSpec()`, `library.toJSONSchema()`, `buildSignature` | `Library::to_spec`, `Library::to_json_schema`, `Component::signature` | Ported, tested |
| `mergeStatements(existing, patch, rootId)` | `merge_statements`, `merge_statements_with_root` | Ported, tested |
| `jsonToOpenUI`, `serializeASTNode` | `json_to_openui`, `serialize_ast_node` | Ported, tested |
| `evaluate`, `evaluateElementProps`, `evaluateRoot`, built-in functions, action steps | `eval::{evaluate, evaluate_element_props, evaluate_root}`, `evaluate_program` | Ported, tested |
| `isReactiveAssign`, `walkAST`, `isElementNode` | `eval::reactive_assign_target`, `AstNode::walk`, `ast::is_element_node` | Ported |
| `enrichErrors` | `enrich_errors` | Ported, tested |
| `parseMessage`, `buildMessage` | `parse_message`, `build_message` | Ported, tested |
| Query manager, MCP client, tool execution (`createQueryManager`, `extractToolResult`, ...) | `ProgramHost` trait | Not ported: you supply the results |
| `createStore`, reactive store, `resolveStateField` | `state` argument of `evaluate_program` | Not ported |
| `dataSources(result)` | none | Not ported |
| Form validation rules (`validate`, `parseRules`, `builtInValidators`, ...) | none | Not ported (renderer runtime) |
| `validateChatLibrary`, `extendDefinition` | none | Not ported |
| Telemetry, install hooks | none | Not ported |

`PropType` covers these zod shapes: string, number, integer, boolean, enum, string
literal, any, array, object, record, union, component reference, union of components,
`action()`, a named action reference and a named (tagged) type; a `Prop` can be optional,
nullable, reactive and have a default. Other zod shapes (tuples, number and boolean
literals, refinements, lazy and recursive types) have no `PropType`. `Parser` itself takes
any JSON Schema document, so a schema produced elsewhere works whatever it contains.

The reference checks a library when it is created (it throws for a root that is not a
component, for example). `Library::new` does no such checks.

## Conformance

`tests/reference/generate.mjs` runs the reference implementation over a corpus and writes
its output to `tests/fixtures/*.json`. The Rust tests read those files, so `cargo test`
needs no Node. Outputs are compared as the exact text `JSON.stringify` produces.

| Test (`tests/conformance.rs`, `tests/library.rs`) | Comparisons |
| --- | --- |
| `parse` of every program | 740 |
| `parse` of every prefix of every program (cut between code points) | 59,366 |
| streaming parser, one code point per `push` | 59,366 |
| streaming parser at end of stream | 738 |
| streaming parser, uneven chunks through `set` | 20,351 |
| scripted streaming sessions (replaced text, late fences, growing `$names`) | 77 |
| evaluation (declared defaults; expressions also with overridden state and query results) | 1,205 |
| `json_to_openui`, with and without state declarations | 1,398 |
| `enrich_errors` | 95 |
| `generate_system_prompt`, byte for byte | 352 |
| `Library::to_spec` and `to_json_schema` for five libraries | 10 |
| `merge_statements` | 39 |
| `parse_message` and `build_message` | 95 |

The 740 programs are parsed with ten library schemas: five defined with zod through the
reference's `createLibrary` (`tests/reference/libraries.mjs`), the why-videos library
(`tests/reference/why-videos-library.json`, the output of `why-videos library`), and
hand-written JSON Schemas for shapes zod does not produce. They include real video
scripts written by a model with the why-videos library. Every-prefix comparisons are by a hash of the JSON text to keep the
fixtures small; the full result is compared for whole programs.

`tests/robustness.rs` (run it with `cargo test --release`: the deep-nesting case needs
optimized stack frames to fit its 1 MB stack) checks that nothing panics: about 14,000 mutated programs and token
soups through every entry point, malformed schemas, nesting 20,000 levels deep on a 1 MB
stack, and reference chains that double in size at every link.

### Regenerating the fixtures

```sh
cd tests/reference
npm install
OPENUI_TELEMETRY_DISABLED=1 node generate.mjs
```

`npm install` there fetches the reference (`@openuidev/lang-core` 1.3.0) and `zod`; set
`OPENUI_REFERENCE_DIR` to another `node_modules` directory to use a different copy. It
needs Node 20 or later. The fixtures in this repository also hold the text of real video
scripts written with the why-videos library: to add your own programs to the corpus, set
`OPENUI_SCRIPTS_DIR` to a folder of `.openui` files (without it, a regenerated corpus has
only the built-in cases, and the counts above go down). To refresh the why-videos library,
write the output of `why-videos library` (from
[why-studio](https://github.com/saravanan10393/why-studio)) to
`tests/reference/why-videos-library.json` first.

The library schema and spec depend on the zod version (4.6.7 here): another version may
order `$defs` or write unions differently, and `tests/library.rs` would show it.

## Known differences

`known_differences_from_reference` in `tests/conformance.rs` compares the inputs below
like any other input and **fails**, listing them. It is kept failing on purpose: it shows
the differences exactly, and it would show one that went away. Every other test passes.
Because of it, run the whole suite with `cargo test -p openui-lang --no-fail-fast`.

Checked by that test:

- **Lone surrogates.** A string escape for half of a surrogate pair (`"\ud83d"`) is a
  lone surrogate in JavaScript. A Rust `String` cannot hold one; it is read as U+FFFD.
  This also happens while streaming, at the moment a `😀` pair has only half
  arrived. A complete pair is read correctly.
- **Object identity.** `==` on two objects or arrays is identity in JavaScript, so
  `$rows == $rows` is true there. Values here are owned trees with no identity: `==`
  between two objects or arrays is always false and `!=` always true. Comparing with a
  string or number works as in JavaScript.
- **String order beyond ASCII.** `@Sort` orders strings with `localeCompare` (ICU
  collation). `js::locale_compare` gives the same order for ASCII strings, punctuation
  and case included; other characters are ordered by code point after ASCII.
- **Object literals that pose as AST nodes.** The reference recognises nodes by shape, so
  an object literal such as `{k: "Str", v: "x"}` is taken for one. Well-formed ones behave
  the same here. A malformed one, such as `{k: "Arr"}` with no elements, makes the
  reference's evaluator throw a `TypeError` that is reported as a runtime error; here it
  stays a plain object and no error is reported.
- **Objects that shadow `toString`.** JavaScript cannot convert `{toString: 1}` to a
  string and throws; here it converts to `[object Object]`.

Not checked by a test against the reference, because the reference has no output to
compare with:

- **Nesting limit.** Expressions nested deeper than 200 levels are replaced by `null`,
  and reference chains are followed 256 statements deep. The reference recurses until the
  JavaScript engine throws `RangeError`, which makes `parse` itself throw. Deeper nesting
  than a few dozen levels cannot be put in a fixture either, because `serde_json` reads
  at most 128 levels.
- **Expansion limit.** A statement used twice appears twice in the tree. Chains where
  each statement uses the next one twice double at every link; the reference shares the
  objects (and never finishes if an unresolved reference defeats its cache). Here one
  parse may expand about four million nodes, and references past that are `null`.
- **`OpenUIError` key order.** The reference builds these objects in several places with
  different key orders. `OpenUIError` serialises runtime errors and parser errors in the
  orders the reference uses for them; the orders of query and mutation errors, which this
  crate never produces, are not reproduced.
- **JSON in the message protocol.** The `context` section is parsed with `serde_json`,
  which rejects numbers too large for an `f64` (JavaScript reads `Infinity`) and nesting
  deeper than 128 levels (the text is then kept as a string).
- **Malformed schemas.** A schema whose `$defs` holds `null` makes the reference's
  `createParser` throw; here such entries are components without parameters.

## Differences between the documentation and the reference

The reference source is the ground truth for this port. Where the public documentation
(<https://openui.com/docs/openui-lang>) says something else, the crate follows the
source:

- The documentation describes "OpenUI Lang 1.0"; the package is 1.3.0 and has features
  the documentation does not mention: `#` comments, single-quoted strings, exponent
  notation, `.length`, index access, `$x = Query(...)` being a query, state defaults
  evaluated at parse time, the `query-cycle` error, and the `rootId` argument of
  `mergeStatements`.
- A program with no `root` statement is not empty: the first statement that calls the
  root component becomes the entry, with a `no-root` warning. Empty input reports no
  errors at all.
- `parse-failed` is listed as a parser error code, but the parser never emits it.
- Unresolved references become `null` (and are listed in `meta.unresolved`); they are not
  kept as placeholders.
- Markdown fences are always stripped, whatever their tag; several fenced blocks are
  joined; `openui-js` blocks are skipped; code on the opening fence's line is kept.
- Division and modulo by zero give 0. `==` is JavaScript's loose equality. `.5` and `1.`
  are not numbers. A single `&` or `|` is accepted as `&&` or `||`.
- When merging, statements the root no longer reaches are dropped only if a `root`
  statement exists; `$variables` are always kept; `name = null` deletes a statement; only
  the patch has its fences stripped.
