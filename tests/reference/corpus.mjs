// The conformance corpus: programs, grouped by the library schema they are parsed with.
import fs from "node:fs";
import path from "node:path";
import { SCRIPTS } from "./paths.mjs";

/** Hand-written JSON Schemas, for shapes zod does not produce. */
export const handSchemas = {
  hand: {
    root: "Page",
    schema: {
      properties: { Page: {}, Item: {}, Box: {} },
      $defs: {
        Page: {
          properties: {
            title: { type: "string" },
            items: { type: "array", items: { $ref: "#/$defs/Item" } },
            theme: { $ref: "#/$defs/Theme" },
            tree: { $ref: "#/$defs/Tree", description: "a tree" },
            box: { $ref: "#/$defs/Box" },
          },
          required: ["title", "items"],
        },
        Item: {
          properties: {
            name: { type: "string" },
            qty: { type: "integer", default: 1 },
            tags: { type: "array", items: { type: "string" }, default: [] },
            kind: { enum: ["a", "b", 3, null] },
            flag: { type: ["boolean", "null"] },
            c: { const: "fixed" },
          },
          required: ["name", "qty"],
        },
        Box: {
          properties: { b: { type: "number" }, 0: { type: "string" }, a: { anyOf: [{ type: "string" }, { type: "number" }] } },
          required: "b",
        },
        Theme: {
          type: "object",
          properties: { color: { type: "string" }, dark: { type: "boolean", default: false } },
          required: ["color"],
        },
        Tree: {
          type: "object",
          properties: { label: { type: "string" }, kids: { type: "array", items: { $ref: "#/$defs/Tree" } } },
          required: ["label"],
        },
        __schema0: { type: "string" },
      },
    },
  },
  noprops: {
    root: "A",
    schema: {
      $defs: {
        A: { properties: { x: { type: "string" }, act: { $ref: "#/$defs/ActionExpression" }, kids: { type: "array", items: { $ref: "#/$defs/B" } } }, required: ["x"] },
        B: { properties: { n: { type: "number", default: 7 } }, required: ["n"] },
        OpenUrl: { type: "object", properties: { type: { const: "open_url" }, url: { type: "string" } }, required: ["type", "url"] },
        ActionExpression: { anyOf: [{ $ref: "#/$defs/OpenUrl" }, { $ref: "#/$defs/Custom" }] },
        Custom: { type: "object", properties: { type: { const: "Custom" }, params: { type: "object" } } },
      },
      actions: { Custom: { description: "custom", params: { type: "object", properties: { id: { type: "number" } }, required: ["id"] } } },
      functions: { Twice: { description: "", params: { type: "object", properties: { n: { type: "number" } }, required: ["n"] }, returns: { type: "number" } } },
    },
  },
  empty: { root: undefined, schema: {} },
  rootless: {
    root: undefined,
    schema: { properties: { A: {} }, $defs: { A: { properties: { x: { type: "string" } } } } },
  },
};

const ui = [
  `root = Stack([title, card])\ntitle = Text("Hello", "l")\ncard = Card([Text("Inside")], "A card")`,
  `title = Text("Hello")\nroot = Stack([title])`,
  `root = Stack([Card([Text("a"), Text("b", "s", 700)], "T", "red"), Text("c")], "row", "l")`,
  `root = Stack([Nope("x"), Text("ok")])`,
  `root = Stack([Text()])`,
  `root = Stack([Text("a", "s", 1, 2, 3)])`,
  `root = Stack([Text(5)])`,
  `root = Stack([Text("a", "huge")])`,
  `root = Stack([Text("a", null, null)])`,
  `root = Stack([Text(null)])`,
  `root = Stack([Text("a", "s", "bold")])`,
  `root = Stack([Card([Text("x")], "t", Grad("red", "blue"))])`,
  `root = Stack([Card([Text("x")], "t", 5)])`,
  `root = Stack([Card([Text("x")], "t", Text("no"))])`,
  `root = Stack([Card([Grad("a", "b")])])`,
  `root = Stack([a])\na = Card([a])`,
  `root = Stack([a])\na = b\nb = a`,
  `root = Stack([a, b, missing])\na = Text("a")`,
  `root = Stack([a])\na = Text("a")\nb = Text("orphan")\nc = Text("orphan too")`,
  `main = Stack([Text("fallback")])`,
  `a = Text("no root here")\nb = Card([a])`,
  `root = "just a string"`,
  `root = [Text("a")]`,
  `root = 5`,
  `root = other\nother = Stack([Text("via alias")])`,
  `root = other\nother = "text"`,
  `root = Text("wrong root type")`,
  `root = Stack([a])\na = Text("first")\na = Text("second")`,
  `root = Stack([])\nroot = Stack([Text("redefined")])`,
  `$name = "Ada"\nroot = Stack([Input("name", $name, "Your name"), Text("Hi " + $name)])`,
  `root = Stack([Input("name", $undeclared), Text($other)])`,
  `$filter = "all"\ndata = Query("list_items", {filter: $filter}, {rows: []}, 30)\nroot = Stack([Table([Col("Name", data.rows.name), Col("Qty", data.rows.qty)], "Items")])`,
  `$title = ""\ncreate = Mutation("create_item", {title: $title})\ndata = Query("list_items", {}, {rows: []})\nroot = Stack([Input("title", $title), Button("Add", Action([@Run(create), @Run(data), @Reset($title)]))])`,
  `$n = 1\nroot = Stack([Button("Inc", @Set($n, $n + 1)), Button("Open", @OpenUrl("https://example.com")), Button("Ask", @ToAssistant("Tell me more", {n: $n}))])`,
  `data = Query("sales", {}, {rows: []})\nroot = Stack([Text("Total: " + @Sum(data.rows.amount)), Text("Count: " + @Count(data.rows)), Text(@Round(@Avg(data.rows.amount), 1) + " avg")])`,
  `data = Query("users", {}, {rows: []})\nroot = Stack(@Each(data.rows, "u", Card([Text(u.name), Text(u.email, "s")], u.id)))`,
  `$dark = false\nroot = $dark ? Stack([Text("dark")]) : Stack([Text("light")])`,
  `$dark = false\nroot = $dark ? "a" : "b"`,
  `// a comment\nroot = Stack([t]) // trailing\n# hash comment\nt = Text("x # not a comment // nor this")`,
  "Here is the UI:\n\n```openui\nroot = Stack([t])\nt = Text(\"fenced\")\n```\n\nHope that helps!",
  "```\nroot = Stack([Text(\"bare fence\")])\n```",
  "```openui root = Stack([Text(\"on the opener line\")])\n```",
  "```root = Stack([Text(\"tag is the id\")])\n```",
  "```openui\nroot = Stack([a])\n```\ntext\n```openui\na = Text(\"second block\")\n```",
  "```openui-js\nconsole.log(1)\n```\n```openui\nroot = Stack([Text(\"after script\")])\n```",
  "Use `Text(\"x\")` like ```this``` inline.\nroot = Stack([Text(\"unfenced\")])",
  "```openui\nroot = Stack([Text(\"unterminated fence\")])",
  "```json\n{\"a\": 1}\n```\nroot = Stack([Text(\"program outside a data fence\")])",
  "~~~\nroot = Stack([])\n~~~",
  `root = Stack([Text("unterminated`,
  `root = Stack([Text("a"), Card([Text("b")`,
  `root = Stack([Text("a"), `,
  `root = Stack(`,
  `root = `,
  `root`,
  `root = Stack([Text("esc \\" quote \\\\ slash \\n newline \\t tab \\u00e9")])`,
  `root = Stack([Text('single "quoted" string'), Text('it\\'s')])`,
  `root = Stack([Text("héllo wörld 日本語 🐦   nbsp")])`,
  `root = Stack([Text("a", "s", -5), Text("b", "m", 1.5), Text("c", "l", 1e3), Text("d", "s", 2.5e-3), Text("e", "s", 0)])`,
  `root = Stack([Text("a", "s", .5)])`,
  `root = Stack([Text("a", "s", 1.)])`,
  `root = Stack([Text(text: "named"), Text("b", size: "s")])`,
  `root = Stack([Query("tool", {})])`,
  `root = Stack([Text(@toString(1))])`,
  `root = Stack([Text(@Nope(1))])`,
  `root = Stack([Text(@Percent(1, 4)), Text(@Percent(3)), Text(@Percent()), Text(@Percent("x")), Text(@Percent(1, 2, 3))])`,
  `root = Stack([Button("Copy", @Copy("text")), Button("Rich", @Copy("text", "rich")), Button("Bad", @Copy("text", "nope")), Button("T", @Track("e", {a: 1}))])`,
  `root = Stack([Button("Share", null, "ghost", @Copy("x")), Button("Url", null, null, @OpenUrl("u")), Button("No", null, null, @ToAssistant("x"))])`,
  `root = Stack([Button("Many", Action([@OpenUrl("a"), @ToAssistant("b"), @Copy("c")])), Button("Empty", Action([])), Button("Bare", Action(@OpenUrl("a")))])`,
  `root = Stack([Button("Bad", "not an action"), Button("Bad2", 5), Button("Bad3", [1]), Button("Legacy", {type: "open_url", url: "x"})])`,
  `a = Query("t", {x: b.y})\nb = Query("t", {x: a.y})\nroot = Stack([Text(a.z)])`,
  `a = Query("t", {x: a.y})\nroot = Stack([Text(a.z)])`,
  `a = Query("t", {x: b.y})\nb = Query("t", {x: c.y})\nc = Query("t", {x: a.y})\nd = Query("t", {x: c.y})\nroot = Stack([Text(d.z)])`,
  `$q = Query("t", {})\nroot = Stack([Text($q.name)])`,
  `$n = 1 + 2\n$m = $n * 2\n$l = @Count([1, 2, 3])\n$f = @Percent(1)\n$o = {a: $n, b: [$m, "x"]}\n$t = Text("x")\nroot = Stack([Text("" + $n + $m + $l)])`,
  `$a = $b\n$b = 2\nroot = Stack([Text($a)])`,
  `root = Stack([Tag("t", {id: 1, note: "n"}, {a: 1, b: 2}, 3, ["s", "m"], {any: [1, "x", null]}, true)])`,
  `root = Stack([Tag("t", {id: "x"}, {a: "no"}, 3.5, ["s", "xl"], null, "yes")])`,
  `root = Stack([Tag("t", {note: "missing id"}, [1, 2], "3", "s")])`,
  `root = Stack([Tag("t", {id: 1, extra: true})])`,
  `root = Stack([Chart(["a", "b"], [Series("s", [1, 2]), Series("t", [3, "x"])], {kind: "percent", digits: 1}, "bar")])`,
  `root = Stack([Chart(["a"], [Series("s", [1])], {kind: "other"}, "line")])`,
  `root = Stack([Chart("a", Series("s", [1]))])`,
  `root = Stack([Table([Col("h", [1, "two", null, true])], null), Table([Col("h", [])], "cap"), Table([Col("h", [])])])`,
  `root = Stack([Select("s", [SelectItem("a", "A"), SelectItem("b", "B")], $choice)])\n$choice = "a"`,
  `root = Stack([Select("s", [Text("wrong"), "str", 5])])`,
  `root = Stack([Input("n", "literal value"), Input("m", 5)])`,
  `root = Stack([Text("a")], "diagonal", "xl")`,
  `root = Stack([Text("a")], null, null)`,
  `root = Stack(Text("not an array"))`,
  `root = Stack("string children")`,
  `root = Stack([[Text("nested array")]])`,
  `root = Stack([null, Text("after null"), null])`,
  `root = Stack([1, "two", true, Text("mixed")])`,
  `root = Stack([\n  Text("multi"),\n  Text("line"),\n])`,
  `root = Stack([\n\n  a,\n\n  b\n\n])\n\n\na = Text("a")\n\n\nb = Text("b")\n`,
  `root = Stack([a]); a = Text("semi")`,
  `root = Stack([a]) a = Text("same line")`,
  `root = Stack([Text("a")])\r\nb = Text("crlf")\r\n`,
  `\troot\t=\tStack([Text("tabs")])\t`,
  `root=Stack([Text("tight")])`,
  `  root   =   Stack( [ Text( "loose" ) ] )  `,
  `ROOT = Stack([Text("case")])`,
  `root = stack([text("lowercase")])`,
  `root = Stack([Text("a") Text("b")])`,
  `root = Stack([Text("a"),, Text("b")])`,
  `root = Stack([Text("a",)])`,
  `root = Stack([Text("a")]]])`,
  `root = Stack([Text("a")])))`,
  `root = Stack([)`,
  `root = Stack({children: [Text("a")]})`,
  `root == Stack([])`,
  `= Stack([])`,
  `5 = Stack([])`,
  `root = = Stack([])`,
  `root = Stack([]) = 5`,
  `root = Stack([Text("a" + "b" + 1), Text("n: " + 2 * 3), Text(1 + 2)])`,
  `root = Stack([Text(true ? "yes" : "no"), Text(1 > 2 ? "a" : "b"), Text(!false && "x")])`,
  `$t = true\nroot = Stack([$t ? Text("on") : Text("off"), $t && Text("and"), $t || Text("or")])`,
  `$t = true\nroot = Stack($t ? [Text("a")] : [])`,
  `$i = 0\nitems = ["a", "b"]\nroot = Stack([Text(items[$i]), Text(items[0]), Text(items[5]), Text(items.length)])`,
  `cfg = {title: "T", sizes: ["s", "m"], nested: {deep: "value"}}\nroot = Stack([Text(cfg.title, cfg.sizes[1]), Text(cfg.nested.deep), Text(cfg.missing)])`,
  `list = [Text("a"), Text("b")]\nroot = Stack(list)`,
  `list = [a, b]\na = Text("a")\nb = Text("b")\nroot = Stack(list)\nother = Stack(list)`,
  `shared = Text("shared")\nroot = Stack([shared, Card([shared]), shared])`,
  `root = Stack([Card([Card([Text("x")])])])`,
  `root = Stack([c1])\nc1 = Card([t1, t2], "one")\nt1 = Text("deep 1")\nt2 = Text(label)\nlabel = "from a ref"`,
  `size = "l"\nweight = 700\nroot = Stack([Text("styled", size, weight)])`,
  `root = Stack([Text("x")])\n$unused = 5\nq = Query("never_used", {})\nm = Mutation("never_used", {})`,
  `q = Query()\nm = Mutation()\nroot = Stack([Text(q.x)])`,
  `q = Query("t", {a: 1}, {rows: [1]}, 10, "extra")\nm = Mutation("t", {a: 1}, "extra")\nroot = Stack([Text(q.rows)])`,
  `q = Query(toolName, args)\ntoolName = "dynamic"\nargs = {id: $id}\nroot = Stack([Text(q.x)])`,
  `q1 = Query("a", {}, {v: 1})\nq2 = Query("b", {id: q1.v, f: $f})\nroot = Stack([Text(q2.name)])`,
  `m = Mutation("save", {v: $v})\nroot = Stack([Button("Save", @Run(m)), Text(m.status), Text(m.error)])`,
  `root = Stack([Button("r", @Run(nothing)), Button("s", @Set(notstate, 1)), Button("t", @Reset(1, $a)), Button("u", @Run())])`,
  `root = Stack([Button("x", Run(q)), Button("y", OpenUrl("u")), Button("z", Set($a, 1))])\nq = Query("t", {})`,
  `root = Stack([Text(Count([1, 2])), Text(@Count([1, 2])), Text(Sum([1]))])`,
  `root = Stack(@Each(["a", "b"], "x", Text(x)))`,
  `root = Stack(@Each(["a", "b"], "x", tpl))\ntpl = Text(x)`,
  `root = Stack(@Each([[1, 2], [3]], "row", Card(@Each(row, "n", Text("" + n)))))`,
  `root = Stack(@Each(5, "x", Text(x)))`,
  `root = Stack(@Each(["a"], x, Text(x)))`,
  `root = Stack(@Each(["a"]))`,
  `root = Stack(@Filter([Text("a")], "typeName", "==", "Text"))`,
  `root = Stack(@Sort([{n: 2}, {n: 1}], "n"))`,
  `root = Stack([Text(@Round(3.14159, 2)), Text(@Abs(-5)), Text(@Floor(2.7)), Text(@Ceil(2.1)), Text(@Min([3, 1, 2])), Text(@Max([3, 1, 2])), Text(@First(["a", "b"])), Text(@Last(["a", "b"]))])`,
  `root = Stack([Text(@Count()), Text(@Count(1, 2)), Text(@Sum("x")), Text(@Sort([1], "f", "sideways")), Text(@Filter([1], "f", "~", 1))])`,
  `root = Stack([Text($a.b.c), Text($a[0]), Text($a ? "t" : "f"), Text(-$a), Text(!$a)])`,
  `a.b = Text("dotted id")\nroot = Stack([])`,
  `root = Stack([])\n$ = 5\n$1 = 6\n$_x = 7\n_y = Text("underscore")`,
  `root = Stack([Text("🐦"), Text("\u{1F600}" + "x")])\nnaïve = Text("non-ascii id")`,
  `root = Stack([Text("line one\\nline two"), Text("tab\\there"), Text("bad escape \\q \\x41 \\u12")])`,
  `root = Stack([Text("has\nreal newline")])`,
  `root = Stack([Text("")])\nempty = ""`,
  `root = Stack([Text("a")])\n\n// trailing comment only`,
  `// only a comment`,
  ``,
  `   \n\t\n  `,
  `just some prose with no statements at all.`,
  `Sure! Here you go:\nroot = Stack([Text("prose first")])\nLet me know if you need changes.`,
  `root = Stack([Text("a")])\nThis sentence = is not code, but looks like a statement`,
  `root = Stack([Text(1 +)])`,
  `root = Stack([Text(* 2)])`,
  `root = Stack([Text(a ? b)])`,
  `root = Stack([Text(a ? : c)])`,
  `root = Stack([Text((1 + 2) * 3), Text(((("deep"))))])`,
  `root = Stack([Text(1 + 2 * 3 - 4 / 2 % 3), Text(1 < 2 == true), Text(1 == 1 && 2 != 3 || false)])`,
  `root = Stack([Text(a.b.c.d), Text(a[0][1].x), Text(a.b[c.d].e)])\na = {b: {c: {d: "deep"}}}\nc = {d: "c"}`,
  `root = Stack([Text($x = 5)])`,
  `root = Stack([Text(@Set($x, 5))])`,
  `root = Stack([Text("a"), @OpenUrl("x")])`,
  `root = Stack([Action([@OpenUrl("x")])])`,
  `act = Action([@OpenUrl("x"), @Set($a, 1)])\nroot = Stack([Button("a", act), Button("b", act)])`,
  `act = @OpenUrl("x")\nroot = Stack([Button("a", act)])`,
  `root = Stack([Button("a", $t ? @OpenUrl("x") : @ToAssistant("y"))])`,
  `root = Stack([Button("a", Action([@Run(m), $t ? @OpenUrl("x") : null]))])\nm = Mutation("t", {})`,
  `root = Stack([Text("x")], "row"\nother = Text("y")`,
  `root = Stack([Text("x" "y")])`,
  `root = Stack([Text("a")]) // done\n\n\n`,
  `root = Stack([\n  $show\n    ? Text("shown")\n    : Text("hidden")\n])\n$show = true`,
  `root = $a\n  ? Stack([Text("a")])\n  : $b\n  ? Stack([Text("b")])\n  : Stack([Text("c")])`,
  `root = Stack([Text("a")])\n  .length`,
  `root = Stack([t])\nt = Text("x")\nt = null`,
  `root = null`,
  `root = Stack(null)`,
  `root = Stack()`,
  `root = Stack([], "row", "s", "extra", 5)`,
  `root = Card([Text("card as root")])`,
  `first = Stack([Text("first stack")])\nsecond = Stack([Text("second stack")])`,
  `x = 5\nmain = Stack([Text("x")])\nroot2 = Stack([])`,
  `root = Stack([Text({a: 1}), Text([1, 2]), Text(true), Text(null)])`,
  `root = Stack([Card([Text("a")], 5), Card([Text("a")], true), Card("x")])`,
  `root = Stack([Text("a", "s", "700")])`,
  `root = Stack([Text("x", $size, $weight)])\n$size = "l"\n$weight = 300`,
  `root = Stack([Text("x", q.size, @Count(q.items))])\nq = Query("t", {}, {size: "m", items: []})`,
  `$v = "x"\nroot = Stack([Input("a", $v), Input("b", $v + "!"), Input("c", $w.field), Select("d", [], $v)])`,
];

const plain = [
  `root = List([Note("a"), Note("b", "warn")], "Notes")`,
  `list = List([Note("fallback has no root name")])`,
  `root = Note("any component can be root here")`,
  `root = List([n1, n2])\nn1 = Note("one", "info")\nn2 = Note("two", "loud")`,
  `a = Note("a")\nb = Note("b")`,
  `root = List([Note()])`,
  `root = "string"`,
  `x = 1`,
];

const actions = [
  `root = Bar([Link("a", @OpenUrl("https://a")), Link("b", @ToAssistant("hi")), Link("c", @Go("/home"))])`,
  `root = Bar([Link("a", null, @OpenUrl("u")), Link("b", null, @ToAssistant("m")), Link("c", null, @Go("/x"))])`,
  `root = Bar([Link("a", null, null, @Go("/ok")), Link("b", null, null, @OpenUrl("no")), Link("c", null, null, Action([@Go("/x")]))])`,
  `root = Bar([Link("a", Action([@Go("/a"), @Go("/b")]), Action([@OpenUrl("u"), @ToAssistant("m")]))])`,
  `root = Bar([Link("a", @Go()), Link("b", @Go(5)), Link("c", @Go("/x", "extra")), Link("d", @Nope())])`,
  `root = Bar([Link("a", @Set($x, 1)), Link("b", @Run(q))], "custom-id")\nq = Query("t", {})`,
  `root = Bar([], 5)`,
  `root = Bar([Link("a", {type: "open_url", url: "legacy"}), Link("b", {type: "continue_conversation"}), Link("c", {type: "custom", params: {a: 1}}), Link("d", {nope: 1})])`,
];

const hand = [
  `root = Page("Title", [Item("a"), Item("b", 2, ["x"], "a", true, "fixed")])`,
  `root = Page("Title", [Item("a", 1.5), Item("b", "2"), Item("c", null)])`,
  `root = Page("Title", [Item("a", 1, "tags"), Item("b", 1, [1, 2]), Item("c", 1, null)])`,
  `root = Page("Title", [Item("a", 1, [], "z"), Item("b", 1, [], 3), Item("c", 1, [], null), Item("d", 1, [], "b")])`,
  `root = Page("Title", [Item("a", 1, [], "a", null), Item("b", 1, [], "a", "yes"), Item("c", 1, [], "a", false, "other")])`,
  `root = Page("Title", [], {color: "red"})`,
  `root = Page("Title", [], {color: "red", dark: true})`,
  `root = Page("Title", [], {dark: true})`,
  `root = Page("Title", [], "red")`,
  `root = Page("Title", [], null, {label: "root", kids: [{label: "a"}, {label: "b", kids: [{label: "c"}]}]})`,
  `root = Page("Title", [], null, {label: "root", kids: [{nolabel: 1}, "str"]})`,
  `root = Page("Title", [], null, null, Box("zero", 1, "a"))`,
  `root = Page("Title", [], null, null, Box("zero"))`,
  `root = Page("Title", [], null, null, Box(0, "one", true))`,
  `root = Page("Title")`,
  `root = Page()`,
  `root = Page("T", [Box("0", 1)])`,
  `page = Page("fallback", [])`,
  `root = Page("T", [Item($n, $q)])\n$n = "name"\n$q = 3`,
  `root = Page(q.title, q.items)\nq = Query("page", {}, {title: "", items: []})`,
];

const noprops = [
  `root = A("x", @OpenUrl("u"), [B(1), B()])`,
  `root = A("x", @Custom(1))`,
  `root = A("x", @Custom())`,
  `root = A("x", Action([@Custom(1), @OpenUrl("u")]))`,
  `root = A(@Twice(2))`,
  `root = A("x", null, [OpenUrl("as component"), Custom(1), ActionExpression()])`,
  `a = A("fallback")`,
];

const empty = [
  `root = Anything("x")`,
  `root = "x"`,
  `a = 1\nb = [a, a]`,
  `$s = {k: 1}\nq = Query("t", {a: $s})`,
];

const rootless = [`root = A("x")`, `a = A("x")`, `root = B()`, `root = A(1, 2)`];

/** Expressions evaluated as `root = R(<expr>)` after `exprPreamble`. */
export const exprPreamble = `$n = 5
$s = "hi"
$z = 0
$nul = null
$arr = [3, 1, 2]
$obj = {a: 1, b: {c: [1, 2, 3]}, "key with space": "v"}
$rows = [{name: "b", score: 2, tag: "x"}, {name: "a", score: 10, tag: "y"}, {name: "c", score: null}, {name: "B", score: "7"}]
q = Query("t", {}, {rows: [{n: 1, s: "one"}, {n: 2, s: "two"}], total: 2})
m = Mutation("t", {})
plain = {x: 1, list: ["a", "b"]}
`;

export const expressions = [
  `1 + 2`, `1 - 2`, `2 * 3`, `7 / 2`, `7 % 3`, `-7 % 3`, `1 / 0`, `5 % 0`, `0 / 0`, `-5`, `--5`, `- -5`, `!true`, `!!1`, `!0`, `!""`, `!"a"`, `!null`,
  `"a" + "b"`, `"a" + 1`, `1 + "a"`, `"a" + null`, `"a" + true`, `1 + null`, `1 + true`, `null + null`, `"a" + [1, 2]`, `"a" + {x: 1}`, `[1] + [2]`,
  `"5" * "2"`, `"5" - 2`, `"abc" * 2`, `"" * 2`, `" 12 " * 1`, `"0x10" * 1`, `"1e2" * 1`, `true * 2`, `null * 2`, `[] * 2`, `[5] * 2`, `{} * 2`,
  `1 == 1`, `1 == "1"`, `0 == ""`, `0 == false`, `null == 0`, `null == null`, `null == false`, `"a" == "a"`, `1 != 2`, `"1" != 1`, `true == 1`, `true == "1"`, `[1] == 1`, `"" == null`,
  `1 < 2`, `2 <= 2`, `3 > 2`, `2 >= 3`, `"a" < "b"`, `"10" < "9"`, `"10" < 9`, `null < 1`, `"a" < 1`, `[2] > 1`,
  `true && "x"`, `false && "x"`, `0 || "fallback"`, `"" || null`, `null || 0`, `"a" && "b" && "c"`, `null && boom`, `1 || boom`,
  `true ? 1 : 2`, `0 ? 1 : 2`, `"" ? 1 : 2`, `"x" ? 1 : 2`, `null ? 1 : 2`, `[] ? 1 : 2`, `{} ? 1 : 2`, `$n > 3 ? "big" : "small"`, `$z ? "t" : $nul ? "u" : "v"`,
  `1 + 2 * 3`, `(1 + 2) * 3`, `2 * 3 + 4 * 5`, `10 - 2 - 3`, `100 / 10 / 2`, `2 + 3 > 4 && 1 < 2`, `1 + 1 == 2`, `!1 == 0`, `-2 * -3`, `1 - -1`,
  `0.1 + 0.2`, `1e21 + 1`, `1e-7 * 1`, `123456789 * 987654321`, `9007199254740993 + 0`, `1 / 3`, `2.50`, `100 * 1.1`, `1e300 * 1e300`, `-1e300 * 1e300`, `0 * -1`, `5e-324 / 2`,
  `$n`, `$s`, `$z`, `$nul`, `$arr`, `$obj`, `$missing`, `$n + 1`, `$s + "!"`, `$n + $s`, `$arr[0]`, `$arr[$z]`, `$arr[5]`, `$arr[-1]`, `$arr["1"]`, `$arr[1.5]`, `$arr.length`, `$s.length`, `$s[0]`, `$n.length`, `$nul.x`, `$nul[0]`, `$missing.a.b`,
  `$obj.a`, `$obj.b.c`, `$obj.b.c[1]`, `$obj.b.c.length`, `$obj["a"]`, `$obj["key with space"]`, `$obj.nope`, `$obj.nope.deeper`, `$obj[$s]`, `$obj.length`,
  `$rows.name`, `$rows.score`, `$rows.missing`, `$rows[0].name`, `$rows.name[1]`, `$rows.name.length`, `$rows.length`,
  `q`, `q.rows`, `q.rows.n`, `q.total`, `q.rows[0].s`, `q.nope`, `m`, `m.status`, `plain`, `plain.x`, `plain.list[1]`, `plain.list.length`, `nothing`, `nothing.x`,
  `@Count($arr)`, `@Count([])`, `@Count("abc")`, `@Count(null)`, `@Count($obj)`, `@Count(5)`,
  `@First($arr)`, `@Last($arr)`, `@First([])`, `@Last([])`, `@First("abc")`, `@First(null)`,
  `@Sum($arr)`, `@Sum([])`, `@Sum(["1", "2", "x"])`, `@Sum([1, null, true])`, `@Sum($rows.score)`, `@Sum(5)`, `@Sum([0.1, 0.2])`,
  `@Avg($arr)`, `@Avg([])`, `@Avg($rows.score)`, `@Avg(["2", 4])`, `@Avg(null)`,
  `@Min($arr)`, `@Max($arr)`, `@Min([])`, `@Max([])`, `@Min(["3", 1])`, `@Max(["a", 1])`, `@Min($rows.score)`, `@Max(null)`,
  `@Sort($arr)`, `@Sort($arr, null, "desc")`, `@Sort($rows, "name")`, `@Sort($rows, "name", "desc")`, `@Sort($rows, "score")`, `@Sort($rows, "score", "desc")`, `@Sort($rows, "missing")`, `@Sort(["b", "a", "C", "A", "10", "9"])`, `@Sort([3, "2", 1, null, "x"])`, `@Sort(null)`, `@Sort("cba")`, `@Sort([true, false])`, `@Sort($rows, "tag")`,
  `@Filter($rows, "score", ">", 1)`, `@Filter($rows, "score", "<", 5)`, `@Filter($rows, "score", ">=", 2)`, `@Filter($rows, "score", "<=", 2)`, `@Filter($rows, "name", "==", "a")`, `@Filter($rows, "name", "!=", "a")`, `@Filter($rows, "score", "==", "2")`, `@Filter($rows, "name", "contains", "b")`, `@Filter($rows, "score", "contains", 1)`, `@Filter($rows, "tag", "==", null)`, `@Filter($rows, "nope", "==", null)`, `@Filter($arr, null, ">", 1)`, `@Filter(null, "a", "==", 1)`, `@Filter($rows, "score", "bogus", 1)`, `@Filter(["apple", "banana"], "length", ">", 5)`, `@Filter([["a", "b"], ["c"]], "contains", "==", 1)`, `@Filter([{t: ["x", "y"]}, {t: ["z"]}, {t: "xyz"}], "t", "contains", "x")`,
  `@Round(2.5)`, `@Round(-2.5)`, `@Round(3.14159, 2)`, `@Round(1.005, 2)`, `@Round(1234.5, -2)`, `@Round("2.6")`, `@Round(null)`, `@Round([1.4, 1.5, "x"])`, `@Round(2.5, "1")`, `@Round(1e21)`, `@Round(0.5)`, `@Round(-0.4)`, `@Round(1.45, 1)`, `@Round(2.675, 2)`, `@Round(5, 400)`, `@Round(1.23456789, 20)`,
  `@Abs(-3)`, `@Abs("-3")`, `@Abs([-1, 2, "x"])`, `@Abs(null)`, `@Floor(-2.5)`, `@Floor([1.9, -1.1])`, `@Ceil(-2.5)`, `@Ceil("2.1")`, `@Ceil([0.1])`, `@Floor("x")`,
  `@Each($arr, "x", x * 2)`, `@Each($rows, "r", r.name + ":" + r.score)`, `@Each($arr, "x", {v: x, d: x * 2})`, `@Each($arr, "x", [x, x])`, `@Each([], "x", x)`, `@Each(null, "x", x)`, `@Each($arr, "x", $n + x)`, `@Each($arr, "x", @Each($arr, "y", x * y))`, `@Each($arr, "x", @Each($arr, "x", x))`, `@Each($arr, "x", y)`, `@Each($arr, "n", $n)`, `@Each($rows, "r", r.score > 1 ? r.name : null)`, `@Each(q.rows, "row", Leaf(row.s))`, `@Each($arr, "x", x == 1 ? "one" : "other")`, `@Each($obj, "x", x)`, `@Each("ab", "c", c)`, `@Each([[1, 2], [3]], "p", @Sum(p))`, `@Each($arr, "i", $arr[i - 1])`,
  `@Count(@Filter($rows, "score", ">", 1))`, `@Round(@Avg($rows.score), 1)`, `@Sum(@Each($arr, "x", x * x))`, `@First(@Sort($rows, "score", "desc")).name`, `@Sort($rows, "name")[0].name`, `@Filter($rows, "score", ">", 1).name`, `@Count($arr) > 2 ? "many" : "few"`,
  `@Percent(1, 4)`, `@Percent(1)`, `@Percent()`, `@Percent("x")`, `@Percent($n, $nul)`, `@Fail()`, `@Wrong()`, `@Label("ada")`, `@Label("ada", true)`, `@Label(5)`, `@Nope(1)`,
  `[1, "two", true, null, [3], {k: 4}]`, `{a: 1, b: "two", c: [3], d: {e: null}}`, `{"quoted key": 1, 'single': 2, 5: "num", a: 1, 1: "one"}`, `[$n, $s, $n + 1]`, `{v: $n, w: {x: $s}}`, `[[[[1]]]]`, `{a: {b: {c: {d: 1}}}}`, `[]`, `{}`, `[,]`, `{a: }`, `{a: 1,}`, `{a: 1 b: 2}`, `{a: 1, a: 2}`, `{__proto__: 1, toString: 2, constructor: 3}`,
  `Leaf("inline component")`, `[Leaf("a"), Leaf($s)]`, `{el: Leaf("in object")}`, `$n > 1 ? Leaf("yes") : Leaf("no")`, `$z && Leaf("never")`, `Leaf($n > 1 ? "a" : "b")`, `Leaf(@Each($arr, "x", Leaf(x)))`, `Leaf(Leaf(Leaf($s)))`,
  `@OpenUrl("u")`, `@ToAssistant("m")`, `@ToAssistant("m", {a: $n})`, `@Set($n, 6)`, `@Set($n, $n + 1)`, `@Reset($n)`, `@Reset($n, $s)`, `@Run(q)`, `@Run(m)`, `Action([@Run(m), @Set($n, 1), @OpenUrl("u" + $n)])`, `Action([])`, `Action([null, @OpenUrl("x"), 5])`, `Action(@OpenUrl("x"))`, `$n > 1 ? @OpenUrl("a") : @OpenUrl("b")`, `[@OpenUrl("a"), @OpenUrl("b")]`, `@OpenUrl()`, `@OpenUrl(5)`, `@OpenUrl($nul)`, `@Set(5, 1)`, `@Set($n)`, `@Run(nothing)`, `@Run($n)`, `@Run("q")`, `@Reset()`, `@ToAssistant()`, `@ToAssistant(5)`,
  `"str".length`, `"🐦".length`, `[1, 2, 3].length`, `{length: 5}.length`, `(1 + 2).length`, `"abc"[1]`, `"abc"[5]`, `[10, 20][1]`, `{a: 1}["a"]`, `{a: 1}.a`, `[{a: 1}, {a: 2}].a`, `[[1, 2], [3]].length`, `[{a: {b: 1}}, {a: {b: 2}}].a.b`, `[{a: [1, 2]}, {a: [3]}].a.length`, `[1, null, {a: 2}].a`,
  `"multi\\nline"`, `"tab\\t"`, `"quote\\""`, `'single'`, `"unicode \\u00e9"`, `""`, `"🐦🐦"`, `"a" + "b" + "c" + 1 + 2`, `1 + 2 + "a" + 1 + 2`,
  `1e3`, `1E3`, `1e+3`, `1e-3`, `1.5e2`, `0.5`, `.5`, `5.`, `007`, `1_000`, `0x10`, `1e`, `1.2.3`, `1e400`, `123456789012345678901234567890`, `0.1`, `-0`, `0.000001`, `0.0000001`, `1e21`, `1.7976931348623157e308`,
  `true`, `false`, `null`, `undefined`, `NaN`, `Infinity`, `True`, `nil`,
  `$n == 5 && $s == "hi"`, `$n = 6`, `$n == 5 ? $s : $z`, `$obj.a == 1`, `$nul == null`, `$missing == null`, `$arr.length == 3`,
  // objects posing as AST or element nodes, and inherited property names
  `{k: "Str", v: "x"}`, `{k: "Nope"}`, `{k: 1}`, `{k: "Null"}`, `{k: "Ref", n: "plain"}`, `{k: "StateRef", n: "$n"}`,
  `{type: "element", typeName: "Leaf", props: {text: "x"}, partial: false}`, `{type: "element"}`, `{type: "element", typeName: "Leaf", props: {text: $n}, partial: false}`, `{type: "element", typeName: "Leaf", props: {}, partial: false, extra: 1}`, `{partial: false, props: {}, typeName: "Leaf", type: "element"}`,
  `$obj.constructor`, `$obj.toString`, `$s.toString`, `$arr.map`, `$obj.hasOwnProperty`, `$n.toFixed`, `$obj["constructor"]`, `$arr.constructor`, `$arr["length"]`, `$s["length"]`, `plain.list.concat`,
  `@Sort(["b", "B", "a", "A"])`, `@Sort(["a1", "a10", "a2", "A1", "_a", "-a", "a b", "ab", "a-b", "a_b", ""])`, `@Sort(["!", "#", "$", "%", "&", "(", ")", "*", "+", ",", "-", ".", "/", ":", ";", "<", "=", ">", "?", "@", "[", "]", "^", "_", "{", "|", "}", "~", "0", "9", "a", "Z", " ", "'", "\"", "\\", "\u0060"])`,
  `plain == plain`, `[1] == [1]`, `{k: "Comp", name: "Leaf", args: []}`, `$obj.__proto__`, `plain["__proto__"]`, `@Filter([$obj, 1], "a", "==", 1)`, `@Filter($rows, "name", "==", $rows[0].name)`, `@Each($rows, "r", r == $rows[0])`, `{a: $obj} == {a: $obj}`,
  `$obj == "[object Object]"`, `$arr == "3,1,2"`, `[1,2] == "1,2"`, `[] == ""`, `[] == 0`, `[0] == false`, `{} == "[object Object]"`, `Leaf("a") == Leaf("a")`, `"a" < "B"`, `"abc" > "abd"`, `"é" > "z"`,
  `1 & 2`, `1 | 2`, `1 && 2`, `1 || 2`, `1 === 1`, `1 !== 2`, `1 <> 2`, `1 ** 2`, `1 ?? 2`, `a => b`, `1 +`, `(1`, `1)`, `@`, `@(1)`, `$`, `$.x`, `.x`, `x.`, `x..y`, `x[`, `x[]`, `x.5`, `x.y()`, `f(1)(2)`, `f()`, `@f`, `(1, 2)`, `1 2`,
];

/** State overrides for a second evaluation of every expression. */
export const exprState = { $n: 1, $s: "", $z: 7, $arr: [], $obj: { a: "one" }, $rows: [{ name: "only", score: 0 }], $extra: true };
export const exprQueryResults = { q: { rows: [{ n: 10, s: "ten" }], total: 1 }, m: { status: "success", data: { id: 9 } } };

function realScripts() {
  const dir = SCRIPTS;
  if (!dir || !fs.existsSync(dir)) return [];
  return fs
    .readdirSync(dir)
    .filter((f) => f.endsWith(".openui"))
    .sort()
    .map((f) => ({ name: `video/${f}`, schema: "video", input: fs.readFileSync(path.join(dir, f), "utf8") }));
}

const video = [
  `root = Video("Short", [TitleScene("Short", "🐦", "A short one.", "sky")])`,
  `root = Video("Bad", [TitleScene("Short"), Nope(), "string"])`,
  `intro = TitleScene("No root", "🐦", "n", "sky")`,
  `root = Video()`,
];

function named(schema, list) {
  return list.map((input, i) => ({ name: `${schema}/${String(i + 1).padStart(3, "0")}`, schema, input }));
}

export function corpus() {
  return [
    ...named("ui", ui),
    ...named("plain", plain),
    ...named("actions", actions),
    ...named("hand", hand),
    ...named("noprops", noprops),
    ...named("empty", empty),
    ...named("rootless", rootless),
    ...named("video", video),
    ...realScripts(),
    ...expressions.map((e, i) => ({
      name: `expr/${String(i + 1).padStart(3, "0")}`,
      schema: "expr",
      input: `${exprPreamble}root = R(${e})`,
      expression: e,
    })),
  ];
}

/**
 * Inputs where the port is known to differ from the reference. They are compared like
 * every other input, in their own test, and are expected to fail there.
 */
export const knownDifferences = [
  // A string escape for half of a surrogate pair. A Rust string cannot hold it; the port reads U+FFFD.
  { reason: "lone surrogate", schema: "ui", input: `root = Stack([Text("half a pair \\ud83d")])` },
  // `==` on two objects or arrays is identity in JavaScript. The port's values are owned
  // trees with no identity, so it answers false (and `!=` true).
  { reason: "object identity", schema: "expr", input: exprPreamble + "root = R($arr == $arr)" },
  { reason: "object identity", schema: "expr", input: exprPreamble + "root = R($obj == $obj)" },
  { reason: "object identity", schema: "expr", input: exprPreamble + "root = R($arr != $arr)" },
  { reason: "object identity", schema: "expr", input: exprPreamble + "root = R($obj.b == $obj.b)" },
  { reason: "object identity", schema: "expr", input: exprPreamble + "root = R(@First($rows) == $rows[0])" },
  { reason: "object identity", schema: "expr", input: exprPreamble + "root = R(q == q)", queryResults: exprQueryResults },
  // @Sort compares strings with localeCompare (ICU). The port matches it for ASCII only.
  { reason: "locale-aware string order", schema: "expr", input: exprPreamble + `root = R(@Sort(["é", "e", "z", "ä", "a", "Z", "ß", "ñ", "E", "É"]))` },
  // An object literal with a `k` the reference takes for an AST node, but malformed: the
  // reference fails inside the evaluator with a TypeError.
  { reason: "object posing as a malformed AST node", schema: "expr", input: exprPreamble + `root = R({k: "Arr"})` },
  // An object whose own `toString` is not a function cannot be converted to a string in JavaScript.
  { reason: "object that shadows toString", schema: "expr", input: exprPreamble + `root = R({toString: 1} + "")` },
];

/** Whole programs that are parsed and evaluated but not streamed prefix by prefix. */
export function wholeCases() {
  return [
    // Cutting between the two escapes leaves a lone surrogate: see knownDifferences.
    { name: "whole/001", schema: "ui", input: `root = Stack([Text("escaped pair \\ud83d\\ude00")])`, streaming: false },
    { name: "whole/002", schema: "ui", input: `root = Stack([Text("cut mid-pair \\ud83d\\ude`, streaming: false },
  ];
}

/** Programs with moderately deep nesting (kept under serde_json's depth limit). */
export function deepCases() {
  const nest = (open, close, n, core) => open.repeat(n) + core + close.repeat(n);
  return named("deep", [
    `root = R(${nest("[", "]", 25, "1")})`,
    `root = R(${nest("(", ")", 40, "1 + 1")})`,
    `root = R(${nest("{a: ", "}", 20, "1")})`,
    `root = R(${nest("Leaf(", ")", 12, '"x"')})`,
    `root = R(${nest("-", "", 30, "1")})`,
    `root = R(${nest("!", "", 30, "1")})`,
    `root = R(${"1 ? 2 : ".repeat(25)}3)`,
    `root = R(${"a.".repeat(30)}b)`,
    `root = R(x${"[0]".repeat(30)})`,
    `root = R(${Array.from({ length: 60 }, (_, i) => i).join(" + ")})`,
    `root = R(${nest("@Each([1], \"x\", ", ")", 8, "x")})`,
    Array.from({ length: 40 }, (_, i) => `s${i} = Leaf(s${i + 1})`).join("\n") + `\ns40 = "end"\nroot = R(s0)`,
    Array.from({ length: 20 }, (_, i) => `a${i} = [a${i + 1}, a${i + 1}]`).slice(0, 6).join("\n") + `\na6 = 1\nroot = R(a0)`,
  ]).map((c) => ({ ...c, schema: "anyroot" }));
}
