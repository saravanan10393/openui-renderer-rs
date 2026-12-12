//! System prompt generation: a library spec plus options to the text that teaches a
//! model the language. The output is byte-identical to the reference's
//! `generateSystemPrompt({ library, promptOptions })`.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::ast::assign_property;
use crate::value::{Object, Value, json_stringify};

/// A tool the model may use through `Query()` / `Mutation()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Tool {
    /// Just a name.
    Name(String),
    /// A name with its schemas, rendered as a signature.
    Spec(ToolSpec),
}

/// A tool description, shaped like an MCP tool.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// JSON Schema of the arguments object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_schema: Option<Json>,
    /// JSON Schema of the result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Json>,
}

/// Options for [`generate_system_prompt`]. Everything is optional.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PromptOptions {
    /// Replaces the opening paragraph.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preamble: Option<String>,
    /// Appended as a bullet list at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_rules: Option<Vec<String>>,
    /// Example programs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<String>>,
    /// Example programs that use tools; listed after `examples`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_examples: Option<Vec<String>>,
    /// Tools available to `Query()` and `Mutation()`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<Tool>>,
    /// Add the instructions for patch-style edits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_mode: Option<bool>,
    /// Add the instructions for answering with text and optional fenced code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_mode: Option<bool>,
    /// Teach `Query()`, `Mutation()` and `@Run`. Default: true if tools are given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<bool>,
    /// Teach `$variables`, `@Set` and `@Reset`. Default: the value of `tool_calls`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bindings: Option<bool>,
    /// List the built-in functions. Default: true if `tool_calls` or `bindings`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builtin_functions: Option<bool>,
}

const PREAMBLE: &str = "You are an AI assistant that responds using openui-lang, a declarative UI language. Your ENTIRE response must be valid openui-lang code — no markdown, no explanations, just openui-lang.";

const QUERY_SECTION: &str = include_str!("prompt_text/query.txt");
const MUTATION_SECTION: &str = include_str!("prompt_text/mutation.txt");
const INTERACTIVE_FILTERS_SECTION: &str = include_str!("prompt_text/interactive_filters.txt");
const EDIT_MODE_SECTION: &str = include_str!("prompt_text/edit_mode.txt");
const INLINE_MODE_SECTION: &str = include_str!("prompt_text/inline_mode.txt");
const TOOL_WORKFLOW_SECTION: &str = include_str!("prompt_text/tool_workflow.txt");

/// The built-in functions as the prompt lists them.
const BUILTIN_FUNCTION_LINES: [&str; 14] = [
    "@Count(array: any[]) → number — Returns array length",
    "@First(array: any[]) → any — Returns first element of array",
    "@Last(array: any[]) → any — Returns last element of array",
    "@Sum(numbers: number[]) → number — Sum of numeric array",
    "@Avg(numbers: number[]) → number — Average of numeric array",
    "@Min(numbers: number[]) → number — Minimum value in array",
    "@Max(numbers: number[]) → number — Maximum value in array",
    "@Sort(array: any[], field: string, direction?: \"asc\" | \"desc\") → any[] — Sort array by field. Direction: \"asc\" (default) or \"desc\"",
    "@Filter(array: any[], field: string, operator: \"==\" | \"!=\" | \">\" | \"<\" | \">=\" | \"<=\" | \"contains\", value: any) → any[] — Filter array by field value",
    "@Round(number: number | number[], decimals?: number) → number | number[] — Round to N decimal places (default 0)",
    "@Abs(number: number | number[]) → number | number[] — Absolute value",
    "@Floor(number: number | number[]) → number | number[] — Round down to nearest integer",
    "@Ceil(number: number | number[]) → number | number[] — Round up to nearest integer",
    "@Each(array: any[], varName: string, template: any) — Evaluate template for each element. varName is the loop variable — use it ONLY inside the template expression (inline). Do NOT create a separate statement for the template.",
];

/// The built-in action steps as the prompt lists them: name and line.
const BUILTIN_STEP_LINES: [(&str, &str); 5] = [
    ("Run", "@Run(ref: Query | Mutation) — Execute a Mutation or re-fetch a Query (ref must be a declared Query/Mutation)"),
    ("ToAssistant", "@ToAssistant(message: string, context?: any) — Send a message to the assistant (for conversational buttons like \"Tell me more\", \"Explain this\"). The optional context is any value (object, array, string, number) passed to the assistant as hidden data, e.g. @ToAssistant(\"Show details\", {orderId: 42})"),
    ("OpenUrl", "@OpenUrl(url: string) — Navigate to a URL"),
    ("Set", "@Set(variable: $variable, value: any) — Set a $variable to a specific value"),
    ("Reset", "@Reset(variable: $variable) — Reset $variables to their declared defaults; pass several to reset each (e.g. @Reset($title, $priority) restores $title=\"\" and $priority=\"medium\")"),
];

#[derive(Clone, Copy)]
struct Flags {
    tool_calls: bool,
    bindings: bool,
    supports_expressions: bool,
    uses_action_expression: bool,
}

/// JavaScript truthiness of an optional JSON value.
fn truthy(v: Option<&Json>) -> bool {
    match v {
        None | Some(Json::Null) => false,
        Some(Json::Bool(b)) => *b,
        Some(Json::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        Some(Json::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// JavaScript `String(value)` of a JSON value.
fn text(v: &Json) -> String {
    Value::from(v).to_js_string()
}

fn json_schema_type_str(schema: &Json) -> String {
    match schema.get("type").and_then(Json::as_str) {
        Some("string") => match schema.get("enum") {
            Some(Json::Array(values)) => values.iter().map(|v| format!("\"{}\"", text(v))).collect::<Vec<_>>().join(" | "),
            _ => "string".into(),
        },
        Some("number" | "integer") => "number".into(),
        Some("boolean") => "boolean".into(),
        Some("array") => match schema.get("items") {
            items if truthy(items) => format!("{}[]", json_schema_type_str(items.unwrap_or(&Json::Null))),
            _ => "any[]".into(),
        },
        Some("object") => match schema.get("properties").and_then(Json::as_object) {
            Some(props) if !props.is_empty() => format!("{{{}}}", schema_fields(props, schema.get("required"))),
            _ => "object".into(),
        },
        _ => "any".into(),
    }
}

/// `name: type, other?: type` for an object schema's properties.
fn schema_fields(props: &serde_json::Map<String, Json>, required: Option<&Json>) -> String {
    let required: Vec<&str> =
        required.and_then(Json::as_array).map(|r| r.iter().filter_map(Json::as_str).collect()).unwrap_or_default();
    js_ordered(props)
        .into_iter()
        .map(|(k, v)| format!("{k}{}: {}", if required.contains(&k) { "" } else { "?" }, json_schema_type_str(v)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A JSON object's entries in JavaScript key order (integer-like keys first).
fn js_ordered(map: &serde_json::Map<String, Json>) -> Vec<(&str, &Json)> {
    let ordered: crate::value::JsMap<&Json> = map.iter().map(|(k, v)| (k.as_str(), v)).collect();
    let keys: Vec<String> = ordered.keys().map(str::to_owned).collect();
    keys.iter().filter_map(|k| map.get_key_value(k).map(|(k, v)| (k.as_str(), v))).collect()
}

/// A minimal value of the shape an output schema describes.
fn default_for_schema(schema: &Json) -> Value {
    match schema.get("type").and_then(Json::as_str) {
        Some("string") => Value::String(String::new()),
        Some("number" | "integer") => Value::Number(0.0),
        Some("boolean") => Value::Bool(false),
        Some("array") => Value::Array(Vec::new()),
        Some("object") => {
            let mut out = Object::new();
            if let Some(props) = schema.get("properties").and_then(Json::as_object) {
                for (k, v) in js_ordered(props) {
                    assign_property(&mut out, k, default_for_schema(v));
                }
            }
            Value::Object(out)
        }
        _ => Value::Null,
    }
}

fn syntax_rules(root_name: &str, flags: Flags) -> String {
    let mut lines: Vec<String> = vec![
        "## Syntax Rules".into(),
        String::new(),
        "1. Each statement is on its own line: `identifier = Expression`".into(),
        format!("2. `root` is the entry point — every program must define `root = {root_name}(...)`"),
        "3. Expressions are: strings (\"...\"), numbers, booleans (true/false), null, arrays ([...]), objects ({...}), or component calls TypeName(arg1, arg2, ...)".into(),
        "4. Use references for readability: define `name = ...` on one line, then use `name` later".into(),
        "5. EVERY variable (except root) MUST be referenced by at least one other variable. Unreferenced variables are silently dropped and will NOT render. Always include defined variables in their parent's children/items array.".into(),
        "6. Arguments are POSITIONAL (order matters, not names). Write `SomeComp([children], \"row\", \"l\")` NOT `SomeComp([children], direction: \"row\", gap: \"l\")` — colon syntax is NOT supported and silently breaks".into(),
        "7. Optional arguments can be omitted from the end".into(),
    ];
    let mut numbered: Vec<&str> = Vec::new();
    if flags.bindings {
        numbered.push("Declare mutable state with `$varName = defaultValue`. Components marked with `$binding` can read/write these. Undeclared $variables are auto-created with null default.");
    }
    if flags.supports_expressions {
        numbered.extend([
            "String concatenation: `\"text\" + $var + \"more\"`",
            "Dot member access: `query.field` reads a field; on arrays it extracts that field from every element",
            "Index access: `arr[0]`, `data[index]`",
            "Arithmetic operators: +, -, *, /, % (work on numbers; + is string concat when either side is a string)",
            "Comparison: ==, !=, >, <, >=, <=",
            "Logical: &&, ||, ! (prefix)",
            "Ternary: `condition ? valueIfTrue : valueIfFalse`",
            "Parentheses for grouping: `(a + b) * c`",
        ]);
    }
    for (i, rule) in numbered.iter().enumerate() {
        lines.push(format!("{}. {rule}", i + 8));
    }
    lines.push("- Strings use double quotes with backslash escaping".into());
    lines.join("\n")
}

fn function_line(spec: &Json) -> String {
    let signature = spec.get("signature").map(text).unwrap_or_else(|| "undefined".into());
    match spec.get("description") {
        description if truthy(description) => {
            format!("@{signature} — {}", text(description.unwrap_or(&Json::Null)))
        }
        _ => format!("@{signature}"),
    }
}

fn builtin_functions_section(custom: &[String], tool_calls: bool) -> String {
    let lines: Vec<&str> = BUILTIN_FUNCTION_LINES.iter().copied().chain(custom.iter().map(String::as_str)).collect();
    format!(
        "## Built-in Functions

Data functions prefixed with `@` to distinguish from components. These are the ONLY functions available — do NOT invent new ones.
Use @-prefixed built-in functions (@Count, @Sum, @Avg, @Min, @Max, @Round) on {}. Do NOT hardcode computed values.

{}

Builtins compose — output of one is input to the next:
`@Count(@Filter(data.rows, \"field\", \"==\", \"val\"))` for KPIs/chart values, `@Round(@Avg(data.rows.score), 1)`, `@Each(data.rows, \"item\", Comp(item.field))` for per-item rendering.
Array pluck: `data.rows.field` extracts a field from every row → use with @Sum, @Avg, charts, tables.

IMPORTANT @Each rule: The loop variable (e.g. \"item\") is ONLY available inside the @Each template expression. Always inline the template — do NOT extract it to a separate statement.
CORRECT: `list = @Each(rows, \"t\", Comp(t.name))`
WRONG: `item = Comp(t.name)` then `list = @Each(rows, \"t\", item)`, because t is undefined in item.",
        if tool_calls { "Query results" } else { "data" },
        lines.join("\n"),
    )
}

const ACTION_HEADER: &str = "## Action — Button Behavior";

/// The built-in steps the prompt lists: `@Run` needs tool calls, `@Set` and `@Reset`
/// need bindings.
fn builtin_steps(flags: Flags) -> Vec<(&'static str, &'static str)> {
    BUILTIN_STEP_LINES
        .iter()
        .copied()
        .filter(|(name, _)| match *name {
            "Run" => flags.tool_calls,
            "Set" | "Reset" => flags.bindings,
            _ => true,
        })
        .collect()
}

fn action_section(flags: Flags, custom: &[String]) -> String {
    let steps: Vec<String> =
        builtin_steps(flags).into_iter().map(|(_, line)| format!("- {line}")).chain(custom.iter().cloned()).collect();

    let mut examples: Vec<&str> = Vec::new();
    if flags.tool_calls {
        examples.push(
            "Example — mutation + refresh + reset (PREFERRED pattern):
```
$binding = \"default\"
result = Mutation(\"tool_name\", {field: $binding})
data = Query(\"tool_name\", {}, {rows: []})
onSubmit = Action([@Run(result), @Run(data), @Reset($binding)])
```",
        );
    }
    examples.push(
        "Example — simple nav:
```
viewBtn = Button(\"View\", @OpenUrl(\"https://example.com\"))
```",
    );

    let mut rules = vec![
        "- An action can be assigned to a variable or inlined: Button(\"Go\", onSubmit) and Button(\"Go\", Action([...])) both work",
    ];
    if flags.tool_calls {
        rules.push("- If a @Run(mutation) step fails, remaining steps are skipped (halt on failure)");
        rules.push("- @Run(queryRef) re-fetches the query (fire-and-forget, cannot fail)");
    }

    format!(
        "{ACTION_HEADER}

An action wires a button click to operations. Pass one @-prefixed step bare, e.g. Button(\"Ask\", @ToAssistant(\"Tell me more\")). Put several steps in Action([...]), e.g. Button(\"Read\", Action([@OpenUrl(\"https://example.com\"), @ToAssistant(\"Summarize this page\")])). Steps execute in order.
Buttons without an action automatically send their label to the assistant (equivalent to @ToAssistant(label)).

Available steps:
{}

{}

{}",
        steps.join("\n"),
        examples.join("\n\n"),
        rules.join("\n"),
    )
}

fn streaming_rules(root_name: &str, flags: Flags) -> String {
    let mut steps = vec![format!("1. `root = {root_name}(...)` — UI shell appears immediately")];
    if flags.supports_expressions {
        steps.push("2. $variable declarations — state ready for bindings".into());
        if flags.tool_calls {
            steps.push("3. Query statements — defaults resolve immediately so components render with data".into());
        }
        let n = steps.len();
        steps.push(format!("{}. Component definitions — fill in with data already available", n + 1));
        steps.push(format!("{}. Data values — leaf content last", n + 2));
    } else {
        steps.push("2. Component definitions — fill in as they stream".into());
        steps.push("3. Data values — leaf content last".into());
    }
    format!(
        "## Hoisting & Streaming (CRITICAL)

openui-lang supports hoisting: a reference can be used BEFORE it is defined. The parser resolves all references after the full input is parsed.

During streaming, the output is re-parsed on every chunk. Undefined references are temporarily unresolved and appear once their definitions stream in. This creates a progressive top-down reveal — structure first, then data fills in.

**Recommended statement order for optimal streaming:**
{}

Always write the root = {root_name}(...) statement first so the UI shell appears immediately, even before child data has streamed in.",
        steps.join("\n"),
    )
}

fn important_rules(root_name: &str, flags: Flags) -> String {
    let mut verify = vec![
        format!("1. root = {root_name}(...) is the FIRST line (for optimal streaming)."),
        "2. Every referenced name is defined. Every defined name (other than root) is reachable from root.".into(),
    ];
    if flags.tool_calls {
        verify.push("3. Every Query result is referenced by at least one component.".into());
    }
    if flags.bindings {
        verify.push(format!(
            "{}. Every $binding appears in at least one component or expression.",
            if flags.tool_calls { "4" } else { "3" }
        ));
    }
    if flags.tool_calls && flags.bindings {
        verify.push("5. Every visible filter $binding appears in at least one Query args object.".into());
    }
    format!(
        "## Important Rules
- Choose components that best represent the content (tables for comparisons, charts for trends, forms for input, etc.)

## Final Verification
Before finishing, walk your output and verify:
{}",
        verify.join("\n"),
    )
}

fn render_tool_signature(tool: &ToolSpec) -> String {
    let mut args = String::new();
    if let Some(input) = tool.input_schema.as_ref().filter(|s| truthy(Some(s))) {
        if let Some(props) = input.get("properties").and_then(Json::as_object).filter(|p| !p.is_empty()) {
            args = schema_fields(props, input.get("required"));
        }
    }
    let returns = match tool.output_schema.as_ref().filter(|s| truthy(Some(s))) {
        Some(output) => format!(" → {}", json_schema_type_str(output)),
        None => String::new(),
    };
    let mut line = format!("- {}({args}){returns}", tool.name);
    if let Some(description) = tool.description.as_ref().filter(|d| !d.is_empty()) {
        line.push_str(&format!("\n  {description}"));
    }
    line
}

fn render_tools_section(tools: &[Tool]) -> String {
    let mut lines: Vec<String> = vec![
        "## Available Tools".into(),
        String::new(),
        "Use these with Query() for read operations or Mutation() for write operations. The LLM decides which is appropriate based on the tool's purpose.".into(),
        String::new(),
    ];
    let specs: Vec<&ToolSpec> = tools.iter().filter_map(|t| if let Tool::Spec(s) = t { Some(s) } else { None }).collect();
    for tool in tools {
        if let Tool::Name(name) = tool {
            lines.push(format!("- {name}"));
        }
    }
    for spec in &specs {
        lines.push(render_tool_signature(spec));
    }
    let with_output: Vec<(&str, &Json)> = specs
        .iter()
        .filter_map(|t| t.output_schema.as_ref().filter(|s| truthy(Some(s))).map(|s| (t.name.as_str(), s)))
        .collect();
    if !with_output.is_empty() {
        lines.push(String::new());
        lines.push("### Default values for Query results".into());
        lines.push(String::new());
        lines.push("Use these shapes as minimal Query defaults:".into());
        for (name, schema) in with_output {
            lines.push(format!("- {name}: `{}`", json_stringify(&default_for_schema(schema))));
        }
    }
    lines.push(String::new());
    lines.push("CRITICAL: Use ONLY the tools listed above in Query() and Mutation() calls. Do NOT invent or guess tool names. If the user asks for functionality that doesn't match any available tool, use realistic mock data instead of fabricating a tool call.".into());
    lines.join("\n")
}

/// `/[:|] @[A-Z]/`: a restricted action slot, e.g. `share?: @CopyToClipboard | @OpenUrl`.
fn has_restricted_slot(signature: &str) -> bool {
    let b = signature.as_bytes();
    b.windows(4).any(|w| (w[0] == b':' || w[0] == b'|') && w[1] == b' ' && w[2] == b'@' && w[3].is_ascii_uppercase())
}

fn signature_of(comp: &Json) -> Option<&str> {
    comp.get("signature").and_then(Json::as_str)
}

fn format_signature(comp: &Json) -> String {
    let signature = comp.get("signature").map(text).unwrap_or_else(|| "undefined".into());
    match comp.get("description") {
        description if truthy(description) => format!("{signature} — {}", text(description.unwrap_or(&Json::Null))),
        _ => signature,
    }
}

fn component_signatures(spec: &Json, components: &[(&str, &Json)], flags: Flags) -> String {
    let mut lines: Vec<String> = vec![
        "## Component Signatures".into(),
        String::new(),
        "Arguments marked with ? are optional. Sub-components can be inline or referenced; prefer references for better streaming.".into(),
    ];
    if flags.uses_action_expression {
        let custom: Vec<&str> =
            spec.get("actions").and_then(Json::as_object).map(|a| js_ordered(a).into_iter().map(|(k, _)| k).collect()).unwrap_or_default();
        let all_steps: Vec<String> =
            builtin_steps(flags).into_iter().map(|(name, _)| name).chain(custom).map(|name| format!("@{name}")).collect();
        lines.push(format!(
            "Props typed `ActionExpression` accept one @step, or Action([@steps...]) for several. See the Action section for available steps ({}).",
            all_steps.join(", ")
        ));
        if components.iter().any(|(_, c)| has_restricted_slot(signature_of(c).unwrap_or(""))) {
            lines.push("Props typed like `@OpenUrl | @ToAssistant` accept only the steps listed.".into());
        }
    }
    let uses_bindings =
        flags.bindings || components.iter().any(|(_, c)| signature_of(c).is_some_and(|s| s.contains("$binding")));
    if uses_bindings {
        lines.push("Props marked `$binding<type>` accept a `$variable` reference for two-way binding.".into());
    }

    let groups = spec.get("componentGroups").and_then(Json::as_array).filter(|g| !g.is_empty());
    match groups {
        Some(groups) => {
            let mut grouped: Vec<&str> = Vec::new();
            for group in groups {
                lines.push(String::new());
                lines.push(format!("### {}", group.get("name").map(text).unwrap_or_else(|| "undefined".into())));
                for name in group.get("components").and_then(Json::as_array).into_iter().flatten() {
                    let Some(name) = name.as_str() else { continue };
                    if grouped.contains(&name) {
                        continue;
                    }
                    let Some((_, comp)) = components.iter().find(|(n, c)| *n == name && truthy(Some(c))) else { continue };
                    grouped.push(name);
                    lines.push(format_signature(comp));
                }
                for note in group.get("notes").and_then(Json::as_array).into_iter().flatten() {
                    lines.push(text(note));
                }
            }
            let ungrouped: Vec<&(&str, &Json)> = components.iter().filter(|(n, _)| !grouped.contains(n)).collect();
            if !ungrouped.is_empty() {
                lines.push(String::new());
                lines.push("### Other".into());
                for (_, comp) in ungrouped {
                    lines.push(format_signature(comp));
                }
            }
        }
        None => {
            lines.push(String::new());
            for (_, comp) in components {
                lines.push(format_signature(comp));
            }
        }
    }
    lines.join("\n")
}

/// Render the system prompt for a library.
///
/// `library` is a library spec as [`Library::to_spec`](crate::Library::to_spec) (or the
/// reference's `library.toSpec()`) produces it: `root`, `components`, and optionally
/// `componentGroups`, `functions` and `actions`. This is the reference's
/// `generateSystemPrompt({ library, promptOptions })`; its `cloud: true` mode is not
/// ported.
pub fn generate_system_prompt(library: &Json, options: &PromptOptions) -> String {
    let root_name = library.get("root").and_then(Json::as_str).unwrap_or("Root");
    let tools = options.tools.as_deref().unwrap_or(&[]);
    let tool_calls = options.tool_calls.unwrap_or(!tools.is_empty());
    let bindings = options.bindings.unwrap_or(tool_calls);
    let supports_expressions = tool_calls || bindings;

    let components: Vec<(&str, &Json)> =
        library.get("components").and_then(Json::as_object).map(js_ordered).unwrap_or_default();
    let uses_action_expression = components
        .iter()
        .any(|(_, c)| signature_of(c).is_some_and(|s| s.contains("ActionExpression") || has_restricted_slot(s)));
    let flags = Flags { tool_calls, bindings, supports_expressions, uses_action_expression };
    let call_specs = |key: &str| -> Vec<&Json> {
        library.get(key).and_then(Json::as_object).map(|m| js_ordered(m).into_iter().map(|(_, v)| v).collect()).unwrap_or_default()
    };

    let mut parts: Vec<String> = vec![
        options.preamble.clone().unwrap_or_else(|| PREAMBLE.to_owned()),
        String::new(),
        syntax_rules(root_name, flags),
        String::new(),
        component_signatures(library, &components, flags),
    ];
    let section = |parts: &mut Vec<String>, text: String| {
        parts.push(String::new());
        parts.push(text);
    };

    // Library functions get the section alone when the built-ins are not listed.
    let custom_functions: Vec<String> = call_specs("functions").into_iter().map(function_line).collect();
    if options.builtin_functions.unwrap_or(supports_expressions) {
        section(&mut parts, builtin_functions_section(&custom_functions, tool_calls));
    } else if !custom_functions.is_empty() {
        section(&mut parts, format!("## Built-in Functions\n\n{}", custom_functions.join("\n")));
    }

    if tool_calls {
        section(&mut parts, QUERY_SECTION.to_owned());
        section(&mut parts, MUTATION_SECTION.to_owned());
    }

    // Library actions get the section alone when no component takes an ActionExpression.
    let custom_actions: Vec<String> =
        call_specs("actions").into_iter().map(|a| format!("- {}", function_line(a))).collect();
    if uses_action_expression {
        section(&mut parts, action_section(flags, &custom_actions));
    } else if !custom_actions.is_empty() {
        section(
            &mut parts,
            format!(
                "{ACTION_HEADER}\n\nPass one step, or Action([...]) with several steps, as a button's action.\n\nAvailable steps:\n{}",
                custom_actions.join("\n")
            ),
        );
    }

    if tool_calls && bindings {
        section(&mut parts, INTERACTIVE_FILTERS_SECTION.to_owned());
    }
    if tool_calls {
        section(&mut parts, TOOL_WORKFLOW_SECTION.to_owned());
    }
    if !tools.is_empty() {
        section(&mut parts, render_tools_section(tools));
    }
    section(&mut parts, streaming_rules(root_name, flags));

    let examples: Vec<&String> =
        options.examples.iter().flatten().chain(options.tool_examples.iter().flatten()).collect();
    if !examples.is_empty() {
        parts.push(String::new());
        parts.push("## Examples".into());
        parts.push(String::new());
        for example in examples {
            parts.push(example.clone());
            parts.push(String::new());
        }
    }

    if options.edit_mode == Some(true) {
        section(&mut parts, EDIT_MODE_SECTION.to_owned());
    }
    if options.inline_mode == Some(true) {
        section(&mut parts, INLINE_MODE_SECTION.to_owned());
    }

    parts.push(important_rules(root_name, flags));

    if let Some(rules) = options.additional_rules.as_ref().filter(|r| !r.is_empty()) {
        parts.push(String::new());
        for rule in rules {
            parts.push(format!("- {rule}"));
        }
    }

    parts.join("\n")
}
