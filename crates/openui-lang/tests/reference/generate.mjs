// Generates the conformance fixtures in ../fixtures from the reference implementation
// (@openuidev/lang-core). Run: OPENUI_TELEMETRY_DISABLED=1 node generate.mjs
import fs from "node:fs";
import path from "node:path";
import { FIXTURES, REF } from "./paths.mjs";
import { corpus, deepCases, exprQueryResults, exprState, handSchemas, knownDifferences, wholeCases } from "./corpus.mjs";
import { functionImpls, libraries, reactiveProps } from "./libraries.mjs";
import { mergeCases, messageBuildCases, messageParseCases, promptLibraries, promptOptions, setCases } from "./cases.mjs";

if (process.env.OPENUI_TELEMETRY_DISABLED !== "1") throw new Error("set OPENUI_TELEMETRY_DISABLED=1");
const ref = await import(REF);
const here = path.dirname(new URL(import.meta.url).pathname);
const real = JSON.parse(fs.readFileSync(path.join(here, "why-videos-library.json"), "utf8"));

const plain = (value) => (value === undefined ? null : JSON.parse(JSON.stringify(value)));

/** Rust strings cannot hold a lone surrogate, so fixtures must not contain one. */
function wellFormed(value) {
  const check = (v) => {
    if (typeof v === "string") {
      if (!v.isWellFormed()) throw new Error(`lone surrogate in a fixture value: ${JSON.stringify(v)}`);
    } else if (Array.isArray(v)) v.forEach(check);
    else if (v && typeof v === "object") Object.entries(v).forEach(([k, x]) => (check(k), check(x)));
  };
  check(value);
  return value;
}

/** FNV-1a (32 bit) of the UTF-8 JSON text, plus its length. */
function hash(value) {
  const bytes = Buffer.from(JSON.stringify(wellFormed(plain(value))), "utf8");
  let h = 0x811c9dc5;
  for (const b of bytes) h = Math.imul(h ^ b, 0x01000193) >>> 0;
  return `${h.toString(16)}:${bytes.length}`;
}

function write(name, data, indent = 1) {
  const file = path.join(FIXTURES, name);
  fs.writeFileSync(file, JSON.stringify(data, null, indent) + "\n");
  console.log(`${name}: ${(fs.statSync(file).size / 1024).toFixed(0)} KB`);
}

// ── schemas ──
const schemas = {};
for (const [name, library] of Object.entries(libraries)) {
  schemas[name] = { schema: library.toJSONSchema(), root: library.root ?? null, reactive: reactiveProps(library) };
}
schemas.video = { schema: real.schema, root: real.spec.root, reactive: [] };
for (const [name, { schema, root }] of Object.entries(handSchemas)) schemas[name] = { schema, root: root ?? null, reactive: [] };
const parserFor = (name) => ref.createParser(schemas[name].schema, schemas[name].root ?? undefined);
const streamingFor = (name) => ref.createStreamingParser(schemas[name].schema, schemas[name].root ?? undefined);

const cases = [...corpus(), ...deepCases(), ...wholeCases()];
const streamed = cases.filter((c) => c.streaming !== false);

// ── parse ──
write("parse.json", {
  schemas,
  cases: cases.map(({ name, schema, input }) => ({ name, schema, input, result: wellFormed(plain(parserFor(schema).parse(input))) })),
});

// ── streaming: every prefix, by hash ──
function chunkSizes(seed, total) {
  const sizes = [];
  let state = seed >>> 0;
  for (let left = total; left > 0; ) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    const size = Math.min(left, 1 + (state % 23));
    sizes.push(size);
    left -= size;
  }
  return sizes;
}
const seenPreamble = new Set();
write("streaming.json", {
  cases: streamed.map(({ name, schema, input, expression }, index) => {
    const points = Array.from(input);
    // Expression cases share a preamble; its prefixes are recorded once.
    let from = 0;
    if (expression !== undefined) {
      const preamble = input.length - `root = R(${expression})`.length;
      if (seenPreamble.has(schema)) from = Array.from(input.slice(0, preamble)).length;
      seenPreamble.add(schema);
    }
    const parser = parserFor(schema);
    const pushed = streamingFor(schema);
    const parse = [];
    const push = [];
    let prefix = "";
    for (const [i, point] of points.entries()) {
      prefix += point;
      const result = pushed.push(point);
      if (i < from) continue;
      parse.push(hash(parser.parse(prefix)));
      push.push(hash(result));
    }
    const complete = wellFormed(plain(pushed.getResult(true)));
    // The same text again in uneven chunks through set().
    const sizes = chunkSizes(index + 1, points.length);
    const chunked = streamingFor(schema);
    const set = [];
    let at = 0;
    for (const size of sizes) {
      at += size;
      set.push(hash(chunked.set(points.slice(0, at).join(""))));
    }
    return { name, schema, input, from, parse, push, complete, sizes, set, setComplete: hash(chunked.set(input, true)) };
  }),
  set: setCases.map(({ schema, steps }) => {
    const parser = streamingFor(schema);
    return {
      schema,
      steps: steps.map(([op, text, complete]) => ({
        op,
        text,
        complete: !!complete,
        result: plain(op === "push" ? parser.push(text, complete) : op === "set" ? parser.set(text, complete) : parser.getResult(complete)),
      })),
    };
  }),
}, 0);

// ── evaluation ──
function evaluateRaw({ schema, input }, state, queryResults) {
  const { schema: json } = schemas[schema];
  const result = parserFor(schema).parse(input);
  const errors = [];
  const getState = (name) => (state && Object.hasOwn(state, name) ? state[name] : result.stateDeclarations[name]);
  const resolveRef = (name) => {
    const mutation = result.mutationStatements.find((m) => m.statementId === name);
    if (mutation) return queryResults?.[name] ?? { status: "idle" };
    const query = result.queryStatements.find((q) => q.statementId === name);
    if (!query) return undefined;
    if (queryResults && Object.hasOwn(queryResults, name)) return queryResults[name];
    if (!query.defaultsAST) return null;
    try {
      return ref.evaluate(query.defaultsAST, { getState, resolveRef: () => null });
    } catch {
      return null;
    }
  };
  const ctx = { getState, resolveRef };
  if (json.functions) {
    ctx.functions = Object.fromEntries(Object.entries(json.functions).map(([name, spec]) => [name, { ...spec, fn: functionImpls[name] }]));
  }
  if (json.actions) ctx.actions = json.actions;
  const library = libraries[schema] ?? { components: {} };
  const root = ref.evaluateRoot(result, { ctx, library, store: null, errors });
  return { root, errors };
}
function evaluateCase(c, state, queryResults) {
  try {
    return wellFormed(plain(evaluateRaw(c, state, queryResults)));
  } catch (e) {
    return { threw: String(e?.message ?? e) };
  }
}
const evalCases = [];
for (const c of cases) {
  evalCases.push({ name: c.name, schema: c.schema, input: c.input, state: null, queryResults: null, output: evaluateCase(c, null, null) });
  if (c.expression !== undefined) {
    evalCases.push({
      name: `${c.name}/state`,
      schema: c.schema,
      input: c.input,
      state: exprState,
      queryResults: exprQueryResults,
      output: evaluateCase(c, exprState, exprQueryResults),
    });
  }
}
write("eval.json", { cases: evalCases });

// ── serialisation and enriched errors ──
const serialized = [];
const enriched = [];
for (const { name, schema, input } of cases) {
  const json = schemas[schema].schema;
  const result = parserFor(schema).parse(input);
  if (result.root) {
    const library = { toJSONSchema: () => json };
    const attempt = (options) => {
      try {
        return { text: wellFormed(ref.jsonToOpenUI(result.root, library, options)) };
      } catch (e) {
        return { threw: String(e?.message ?? e) };
      }
    };
    serialized.push({ name, schema, input, bare: attempt(undefined), withState: attempt({ stateDeclarations: result.stateDeclarations }) });
  }
  if (result.meta.errors.length) {
    const names = Object.keys(json.properties ?? {});
    enriched.push({ name, schema, input, names, errors: wellFormed(plain(ref.enrichErrors(result.meta.errors, json, names))) });
  }
}
write("serialize.json", { cases: serialized });
write("enrich.json", { cases: enriched });

// ── prompts ──
const specs = { ...Object.fromEntries(Object.entries(libraries).map(([n, l]) => [n, plain(l.toSpec())])), video: real.spec, ...promptLibraries };
const prompts = [];
for (const { libraries: names, options } of promptOptions) {
  for (const name of names ?? Object.keys(specs)) {
    for (const promptOptions of options) {
      prompts.push({ library: name, options: promptOptions, prompt: ref.generateSystemPrompt({ library: specs[name], promptOptions }) });
    }
  }
}
write("prompt.json", { libraries: specs, cases: prompts });

// ── library output ──
write(
  "library.json",
  Object.fromEntries(Object.entries(libraries).map(([name, l]) => [name, { spec: plain(l.toSpec()), schema: plain(l.toJSONSchema()) }])),
);

// ── merge ──
write("merge.json", {
  cases: mergeCases.map(({ existing, patch, rootId }) => ({
    existing,
    patch,
    rootId: rootId ?? null,
    merged: rootId === undefined ? ref.mergeStatements(existing, patch) : ref.mergeStatements(existing, patch, rootId),
  })),
});

// ── message protocol ──
write("message.json", {
  parse: messageParseCases.flatMap((raw) => [false, true].map((streaming) => ({ raw, streaming, parsed: plain(ref.parseMessage(raw, { streaming })) }))),
  build: messageBuildCases.map((input) => ({ input, built: ref.buildMessage(input) })),
});

// ── known differences: the reference's output as text, lone surrogates and all ──
write("known_differences.json", {
  cases: knownDifferences.map((c, i) => {
    const text = (produce) => {
      try {
        return JSON.stringify(produce());
      } catch (e) {
        return `threw: ${e?.message ?? e}`;
      }
    };
    return {
      name: `known/${String(i + 1).padStart(2, "0")} (${c.reason})`,
      reason: c.reason,
      schema: c.schema,
      input: c.input,
      parse: text(() => parserFor(c.schema).parse(c.input)),
      queryResults: c.queryResults ?? null,
      evaluate: text(() => JSON.parse(JSON.stringify(evaluateRaw(c, null, c.queryResults ?? null)))),
    };
  }),
});

console.log(`${cases.length} programs (${streamed.length} streamed), ${prompts.length} prompts, ${knownDifferences.length} known differences`);
