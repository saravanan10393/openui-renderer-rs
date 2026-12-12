// Component libraries defined with the reference implementation (zod). The Rust tests
// define the same libraries with the crate's own API and compare the outputs.
import { REF, ZOD } from "./paths.mjs";

const { createLibrary, defineComponent, defineFunction, defineAction, tagSchemaId, action, steps, markReactive } =
  await import(REF);
const { z } = await import(ZOD);

const component = (name, description, props) => defineComponent({ name, description, component: null, props: z.object(props) });
const reactive = (schema) => {
  markReactive(schema);
  return schema;
};

// ── ui: a dashboard-style library that uses most schema features ──
const Text = component("Text", "A line of text", {
  text: z.string(),
  size: z.enum(["s", "m", "l"]).optional(),
  weight: z.number().default(400),
});
const Grad = component("Grad", "", { from: z.string(), to: z.string() });
const Copy = defineAction({
  name: "Copy",
  description: "Copy text to the clipboard",
  params: z.object({ text: z.string(), format: z.enum(["plain", "rich"]).default("plain") }),
});
const Track = defineAction({ name: "Track", description: "", params: z.object({ event: z.string(), data: z.any().optional() }) });
const Button = component("Button", "A button", {
  label: z.string(),
  action: action().optional(),
  variant: z.enum(["primary", "ghost"]).optional(),
  share: z.union([Copy.ref, steps.OpenUrl.ref]).optional(),
});
const Input = component("Input", "A text field", {
  name: z.string(),
  value: reactive(z.string().optional()),
  placeholder: z.string().optional(),
});
const SelectItem = component("SelectItem", "", { value: z.string(), label: z.string() });
const Select = component("Select", "A dropdown", {
  name: z.string(),
  items: z.array(SelectItem.ref),
  value: reactive(z.string().optional()),
});
const Col = component("Col", "A table column", { header: z.string(), values: z.array(z.any()) });
const Table = component("Table", "A table", { columns: z.array(Col.ref), caption: z.string().nullable() });
const Series = component("Series", "", { name: z.string(), values: z.array(z.number()) });
const Format = z.object({ kind: z.enum(["number", "percent"]), digits: z.number().optional() });
tagSchemaId(Format, "Format");
const Chart = component("Chart", "A chart", {
  labels: z.array(z.string()),
  series: z.array(Series.ref),
  format: Format.optional(),
  kind: z.literal("bar").optional(),
});
const Tag = component("Tag", "A tag with data", {
  label: z.string(),
  meta: z.object({ id: z.number(), note: z.string().optional() }).optional(),
  scores: z.record(z.string(), z.number()).optional(),
  count: z.number().int().optional(),
  sizes: z.array(z.enum(["s", "m"])).optional(),
  extra: z.any().optional(),
  on: z.boolean().optional(),
});
const Card = component("Card", "A card", {
  children: z.array(z.union([Text.ref, Button.ref, Input.ref, Select.ref, Table.ref, Chart.ref, Tag.ref])),
  title: z.string().optional(),
  fill: z.union([z.string(), Grad.ref]).optional(),
});
const Stack = component("Stack", "Lays children out in a row or column", {
  children: z.array(z.union([Card.ref, Text.ref, Button.ref, Input.ref, Select.ref, Table.ref, Chart.ref, Tag.ref])),
  direction: z.enum(["row", "column"]).optional(),
  gap: z.enum(["s", "m", "l"]).default("m"),
});

export const functionImpls = {
  Percent: ({ part, total }) => `${Math.round((part / total) * 100)}%`,
  Fail: () => {
    throw new Error("boom");
  },
  Wrong: () => 42,
  Label: ({ name, upper }) => (upper ? String(name).toUpperCase() : String(name)),
  Twice: ({ n }) => n * 2,
};
const Percent = defineFunction({
  name: "Percent",
  description: "A share as a percentage",
  params: z.object({ part: z.number(), total: z.number().default(100) }),
  returns: z.string(),
  fn: functionImpls.Percent,
});
const Fail = defineFunction({ name: "Fail", description: "", params: z.object({}), returns: z.string(), fn: functionImpls.Fail });
const Wrong = defineFunction({ name: "Wrong", description: "Returns the wrong type", params: z.object({}), returns: z.string(), fn: functionImpls.Wrong });
const Label = defineFunction({
  name: "Label",
  description: "A label",
  params: z.object({ name: z.string(), upper: z.boolean().optional() }),
  fn: functionImpls.Label,
});

const ui = createLibrary({
  components: [Stack, Card, Text, Grad, Button, Input, SelectItem, Select, Col, Table, Series, Chart, Tag],
  root: "Stack",
  functions: [Percent, Fail, Wrong, Label],
  actions: [Copy, Track],
  componentGroups: [
    { name: "Layout", components: ["Stack", "Card"], notes: ["- Stack is the root."] },
    { name: "Content", components: ["Text", "Tag", "Missing", "Table", "Col"] },
  ],
});

// ── plain: no root, no groups, no functions ──
const Note = component("Note", "A note", { body: z.string(), tone: z.enum(["info", "warn"]).optional() });
const List = component("List", "A list of notes", { items: z.array(Note.ref), title: z.string().optional() });
const plain = createLibrary({ components: [List, Note] });

// ── anyroot: one component that takes anything, for expression tests ──
const R = component("R", "Anything", { v: z.any().optional(), w: z.any().optional() });
const Leaf = component("Leaf", "", { text: z.any().optional() });
const anyroot = createLibrary({ components: [R, Leaf], root: "R" });

// ── actions: every action shape ──
const Go = defineAction({ name: "Go", description: "Navigate inside the app", params: z.object({ to: z.string() }) });
const Link = component("Link", "A link", {
  label: z.string(),
  any: action().optional(),
  only: z.union([steps.OpenUrl.ref, steps.ToAssistant.ref]).optional(),
  go: Go.ref.optional(),
});
const Bar = component("Bar", "A bar of links", { links: z.array(Link.ref), id: z.string().default("bar") });
const actions = createLibrary({ components: [Bar, Link], root: "Bar", actions: [Go], id: "actions-lib" });

// ── expr: anyroot plus the library functions, for evaluation tests ──
const expr = createLibrary({ components: [R, Leaf], root: "R", functions: [Percent, Fail, Wrong, Label] });

export const libraries = { ui, plain, anyroot, actions, expr };

const { isReactiveSchema } = await import(REF);
/** `[component, prop]` pairs of a library's reactive props. */
export function reactiveProps(library) {
  const out = [];
  for (const [name, def] of Object.entries(library.components)) {
    for (const [prop, schema] of Object.entries(def.props?.shape ?? {})) {
      if (isReactiveSchema(schema)) out.push([name, prop]);
    }
  }
  return out;
}
