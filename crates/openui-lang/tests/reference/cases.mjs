// Inputs for the merge, message, prompt and streaming-reset fixtures.

const base = `root = Stack([header, list])
header = Text("Title")
list = Card([a, b])
a = Text("a")
b = Text("b")
$filter = "all"
data = Query("items", {f: $filter}, {rows: []})`;

export const mergeCases = [
  { existing: base, patch: `header = Text("New title")` },
  { existing: base, patch: `c = Text("c")\nlist = Card([a, b, c])` },
  { existing: base, patch: `list = Card([a])` },
  { existing: base, patch: `b = null` },
  { existing: base, patch: `root = null` },
  { existing: base, patch: `$filter = "open"\n$new = 1` },
  { existing: base, patch: `$filter = null` },
  { existing: base, patch: `orphan = Text("never referenced")` },
  { existing: base, patch: `root = Stack([header, list, Text(data.rows)])` },
  { existing: base, patch: `m = Mutation("save", {})\nheader = Button("Save", @Run(m))` },
  { existing: base, patch: `` },
  { existing: base, patch: `   \n  ` },
  { existing: base, patch: `not a statement` },
  { existing: ``, patch: `root = Stack([])\nx = Text("x")` },
  { existing: ``, patch: `` },
  { existing: `not code`, patch: `root = Stack([])` },
  { existing: base, patch: "```openui\nheader = Text(\"fenced patch\")\n```" },
  { existing: base, patch: "Here is the change:\n```\nheader = Text(\"prose and fence\")\n```\nDone." },
  { existing: "```openui\nroot = Stack([a])\na = Text(\"a\")\n```", patch: `a = Text("b")` },
  { existing: base, patch: `// comment\nheader = Text("after comment") // trailing` },
  { existing: `a = Text("no root")\nb = Text("b")`, patch: `c = Text("c")\na = null` },
  { existing: `main = Stack([a, b])\na = Text("a")\nb = Text("b")`, patch: `main = Stack([a])` },
  { existing: `main = Stack([a, b])\na = Text("a")\nb = Text("b")`, patch: `main = Stack([a])`, rootId: "main" },
  { existing: base, patch: `header = Text("x")`, rootId: "list" },
  { existing: base, patch: `header = Text("x")`, rootId: "nope" },
  { existing: `root = Stack([a])\na = Text("a")\na = Text("dup")`, patch: `b = Text("b")\nroot = Stack([a, b])` },
  { existing: base, patch: `header = Text("one")\nheader = Text("two")` },
  { existing: base, patch: `header = Text("multi",\n  "l",\n  700)` },
  { existing: `root = Stack([\n  a,\n  b\n])\na = Text("a")\nb = Text("b")`, patch: `b = Text("B")` },
  { existing: base, patch: `list = Card([a, b` },
  { existing: base, patch: `header = Text("unterminated` },
  { existing: base, patch: `a = b\nb = a` },
  { existing: base, patch: `root = Stack([x.y, z[0], w ? p : q])\nx = {y: 1}\nz = [1]\nw = true\np = Text("p")\nq = Text("q")` },
  { existing: `  root = Stack([a])  \n\n\n  a = Text("spaces")   `, patch: `  a = Text("trimmed")  ` },
  { existing: `root = Stack([a])\r\na = Text("crlf")\r\n`, patch: `a = Text("new")\r\n` },
  { existing: base, patch: `$filter = "x"\ndata = null` },
  { existing: `root = R($a)\n$a = 1\n$b = 2\nq = Query("t", {})\nm = Mutation("t", {})`, patch: `x = 1` },
  { existing: `root = Stack([@Each(rows, "r", Text(r.name))])\nrows = [{name: "a"}]\nr = Text("shadowed name")`, patch: `rows = []` },
  { existing: base, patch: `header = Text("emoji 🐦 \\" quote")` },
];

export const messageParseCases = [
  "",
  "plain text only",
  "line one\nline two\n",
  "]]>openui:content\nroot = Stack([])",
  "]]>openui:content?library=ui&version=2\nroot = Stack([])\n]]>openui:end",
  "]]>openui:content\nroot = Stack([])\n]]>openui:context\n{\"a\": 1}\n]]>openui:end\n",
  "]]>openui:content\nbody\n]]>openui:context\nnot json\n]]>openui:end",
  "preface text\n]]>openui:content\nbody",
  "preface only\n]]>openui:context\n{\"x\":[1,2]}",
  "]]>openui:content\nfirst attempt]]>openui:content\nsecond attempt\n]]>openui:end",
  "]]>openui:content\nfirst\n]]>openui:end\n]]>openui:content?retry=1\nsecond",
  "]]>openui:context\n{\"early\":true}\n]]>openui:content\nbody",
  "]]>openui:content\r\nbody line\r\n]]>openui:end\r\n",
  "]]>openui:content?a=1&b&=c&d=x%20y+z&e=%E2%9C%93&f=%zz&g=%E2%28&1=one&0=zero&__proto__=p&a=2\nbody",
  "]]>openui:content?\nbody",
  "]]>openui:unknown\nstuff\n]]>openui:content\nbody",
  "]]>openui:Content\nnot a marker (uppercase)",
  "]]>openui:content extra\nnot a marker",
  " ]]>openui:content\nindented is not a marker",
  "]]>openui:content\nbody\n]]>openui:end\ntrailing text",
  "]]>openui:content\nbody\n]]>openui:end\n\n",
  "]]>openui:content\nbody\n]]>openui:en",
  "]]>openui:content\nbody\n]]>openui:",
  "]]>openui:content\nbody\n]]>",
  "]]>openui:content\nbody\n]]",
  "]]>openui:content\nbody text]]>openui:con",
  "]]>openui:content\nbody text]]>openui:content",
  "]]>openui:content\nbody text]]>other",
  "streaming text\n]]>ope",
  "streaming text\n]",
  "streaming text\r\n]]>",
  "]",
  "]]>openui:content\nbody\n]]>openui:context\n{\"partial\": tr",
  "]]>openui:content\nbody\n]]>openui:context\n\"just a string\"\n",
  "]]>openui:content\nbody\n]]>openui:context\n42",
  "]]>openui:content\nbody\n]]>openui:context\n{\"b\":1,\"a\":{\"2\":0,\"1\":0},\"n\":1.50,\"big\":1e21}",
  "]]>openui:content\nbody\n]]>openui:context\n\n]]>openui:end",
  "]]>openui:end\n]]>openui:content\nbody",
  "]]>openui:end",
  "text ]]> with a marker-like sequence\nmore",
  "]]>openui:content?x=é&%F0%9F%90%A6=bird\n🐦 body",
];

export const messageBuildCases = [
  { content: "root = Stack([])" },
  { content: "body", end: true },
  { content: "body", context: { a: 1, b: [1, 2] }, end: true },
  { content: "body", context: "raw context text" },
  { content: "body", context: null },
  { content: "body", context: 0 },
  { content: "body", context: false },
  { content: "body", context: [] },
  { content: "body", attributes: {} },
  { content: "body", attributes: { library: "ui", version: "2" } },
  { content: "body", attributes: { "a b": "c d", "x&y": "1=2", "é": "✓ 🐦", "!'()~*": "-_.", 1: "one", 0: "zero", "%": "+" }, end: true },
  { content: "", attributes: { empty: "" }, context: { nested: { deep: [null, true, 1.5, "s"] } }, end: false },
  { content: "multi\nline\ncontent\n", context: { n: 1e21, m: 0.000001, k: -0 } },
];

const tools = [
  "plain_tool",
  { name: "list_items", description: "List items", inputSchema: { type: "object", properties: { filter: { type: "string" }, limit: { type: "integer" }, tags: { type: "array", items: { type: "string" } } }, required: ["filter"] }, outputSchema: { type: "object", properties: { rows: { type: "array", items: { type: "object", properties: { id: { type: "number" }, name: { type: "string" } } } }, total: { type: "number" }, ok: { type: "boolean" }, meta: { type: "object" }, any: {} } } },
  { name: "create_item", description: "", inputSchema: { type: "object", properties: {} }, outputSchema: { type: "string", enum: ["ok", "failed"] }, annotations: { destructiveHint: true } },
  { name: "no_schemas" },
  { name: "odd", inputSchema: { type: "object", properties: { 2: { type: "boolean" }, b: { type: "array" }, 1: { type: "null" }, mode: { type: "string", enum: ["a", "b"] }, obj: { type: "object", properties: { x: { type: "number" } }, required: ["x"] } }, required: ["2", "mode"] }, outputSchema: { type: "array", items: { type: "integer" } } },
  { name: "scalar_out", inputSchema: { type: "object" }, outputSchema: { type: "integer" } },
];

const flags = [undefined, true, false];
const flagCombos = [];
for (const toolCalls of flags) {
  for (const bindings of flags) {
    for (const builtinFunctions of flags) {
      const o = {};
      if (toolCalls !== undefined) o.toolCalls = toolCalls;
      if (bindings !== undefined) o.bindings = bindings;
      if (builtinFunctions !== undefined) o.builtinFunctions = builtinFunctions;
      flagCombos.push(o);
    }
  }
}

/** Library specs written by hand, for shapes `createLibrary` does not produce. */
export const promptLibraries = {
  bare: { components: { Thing: { signature: "Thing(a: string)" }, Other: { signature: "Other()", description: "" } } },
  slots: {
    root: "Panel",
    components: {
      Panel: { signature: "Panel(children: Item[], share?: @Copy | @OpenUrl)", description: "A panel" },
      Item: { signature: "Item(label: string, value?: $binding<string>)", description: "An item" },
    },
    actions: { Copy: { signature: "Copy(text: string)", description: "Copy text" }, Quiet: { signature: "Quiet()" } },
    functions: { Fmt: { signature: "Fmt(n: number) → string", description: "Format a number" }, Raw: { signature: "Raw()" } },
  },
  loose: {
    root: "Box",
    components: { Box: { signature: "Box(children: Leaf[])", description: "A box" }, Leaf: { signature: "Leaf(text: string)", description: "A leaf" }, 10: { signature: "Ten()" }, 2: { signature: "Two()" } },
    actions: { Ping: { signature: "Ping(id: number)", description: "Ping the host" } },
    functions: { Twice: { signature: "Twice(n: number) → number", description: "" } },
    componentGroups: [
      { name: "First", components: ["Leaf", "Leaf", "Ghost"], notes: ["- A note.", "- Another note."] },
      { name: "Second", components: ["Leaf", "Box"] },
      { name: "Empty", components: [] },
    ],
  },
  nogroups: { root: "A", components: { A: { signature: "A(act?: ActionExpression)", description: "Takes an action" } }, componentGroups: [] },
};

export const promptOptions = [
  { libraries: ["ui", "actions", "plain", "slots", "loose", "bare"], options: flagCombos },
  {
    options: [
      { editMode: true },
      { inlineMode: true },
      { editMode: true, inlineMode: true, toolCalls: true },
      { editMode: false, inlineMode: false },
      { tools },
      { tools: ["a", "b"] },
      { tools: [] },
      { tools, toolCalls: false },
      { tools, bindings: false, builtinFunctions: false },
      { tools: [tools[3]] },
      { preamble: "You are a custom assistant.\nAnswer in openui-lang." },
      { preamble: "" },
      { additionalRules: ["Keep it short.", "Use at most three cards."] },
      { additionalRules: [] },
      { examples: ["root = Stack([Text(\"example\")])", "root = Stack([])\n// second"] },
      { toolExamples: ["data = Query(\"t\", {})\nroot = Stack([Text(data.x)])"] },
      { examples: ["general"], toolExamples: ["tool one", "tool two"], tools: ["t"] },
      { examples: [] },
      {
        preamble: "P",
        additionalRules: ["R1"],
        examples: ["E1"],
        toolExamples: ["T1"],
        tools,
        editMode: true,
        inlineMode: true,
        toolCalls: true,
        bindings: true,
        builtinFunctions: true,
      },
    ],
  },
];

const fenced = "Here you go:\n```openui\nroot = Stack([a])\na = Text(\"one\")\n```\n";

/** Streaming parser sessions: `[op, text, complete]` steps. */
export const setCases = [
  { schema: "ui", steps: [["set", "root = Stack([a])\n"], ["set", "root = Stack([a])\na = Text(\"x\")"], ["set", "root = Stack([a])\na = Text(\"x\")", true]] },
  { schema: "ui", steps: [["set", "root = Stack([a])\na = Text(\"old\")\n"], ["set", "root = Stack([b])\nb = Text(\"replaced\")\n"], ["get", "", true]] },
  { schema: "ui", steps: [["push", "root = Stack([a])\n"], ["push", "a = Text(\"x\")\n"], ["set", "a = Text(\"only\")\n"], ["set", ""], ["get", ""]] },
  { schema: "ui", steps: [["get", ""], ["get", "", true], ["push", ""], ["push", "", true]] },
  { schema: "ui", steps: [["push", "root = Stack([Text($n"], ["push", "ame)])"], ["push", "\n$name = \"x\"", true]] },
  { schema: "ui", steps: [["push", "root = Stack([Text($na"], ["get", "", true], ["push", "me), Text($na)])"], ["get", "", true]] },
  { schema: "ui", steps: [["push", "$a = 1\nroot = Stack([Text($a), Text($a"], ["push", "b)])"]] },
  { schema: "ui", steps: [["push", "root = Stack([a])\na = Text(\"first\")\n"], ["push", "a = Text(\"sec"], ["push", "ond\")"], ["push", "\n"]] },
  { schema: "ui", steps: [["push", "root = Stack([a, b])\na = Text(\"a\")\n"], ["push", "a = Card([Text(\"in"], ["push", "side\")])\nb = Te"], ["push", "xt(\"b\")"], ["get", "", true]] },
  { schema: "ui", steps: [["push", "root = Stack([a])"], ["push", "\n"], ["push", "```openui\n"], ["push", "a = Text(\"x\")\n```"]] },
  { schema: "ui", steps: fenced.split(/(?<=\n)/).map((line) => ["push", line]) },
  { schema: "ui", steps: [["push", "root = $t\n"], ["push", "  ? Stack([Text(\"a\")])\n"], ["push", "  : Stack([Text(\"b\")])\n"], ["push", "$t = true\n"]] },
  { schema: "ui", steps: [["push", "root = Stack([\n"], ["push", "  Text(\"a\"),\n"], ["push", "  Text(\"b\")\n"], ["push", "])\n"], ["push", "x = Text(\"orphan\")\n"]] },
  { schema: "ui", steps: [["push", "root = Stack([Text(\"a // not\n"], ["push", "a comment\")]) // real\n"], ["push", "# hash\n"], ["push", "t = 1"]] },
  { schema: "ui", steps: [["push", "root = Stack([Text('it\\'s"], ["push", " here')])\n"], ["push", "a = \"x\\"], ["push", "\"y\"\n"]] },
  { schema: "ui", steps: [["push", "root = Stack([])\n"], ["push", "root = Stack([Text(\"again\")])\n"], ["push", "root = "], ["push", "5\n"]] },
  { schema: "ui", steps: [["set", "main = Stack([])\n"], ["set", "main = Stack([])\nroot = Stack([Text(\"now a root\")])\n"], ["set", "x", true]] },
  { schema: "expr", steps: [["push", "q = Query(\"t\", {a: $f"], ["push", "ilter}, {rows: []})\nroot = R(q.rows"], ["push", ")"], ["get", "", true]] },
  { schema: "empty", steps: [["push", "a = 1\n"], ["push", "b = a +"], ["push", " 2\n"]] },
  { schema: "video", steps: [["push", "root = Video(\"T\", [intro"], ["push", "])\nintro = TitleScene(\"T\", \"🐦\""], ["push", ", \"n\", \"sky\")"], ["get", "", true]] },
];
