# Coverage of OpenUI Lang

What works, where, and what shows it. Two columns because the repository has two layers:

- **Core** (`crates/openui-lang`): the language itself, for any component library. It is a
  port of `@openuidev/lang-core` 1.3.0 and its output is compared with the reference's by
  `crates/openui-lang/tests/conformance.rs` and `tests/library.rs` (counts are in the
  [crate README](../crates/openui-lang/README.md#conformance)).
- **Video backend** (`crates/openui-fframes` with the `openui-fframes` binary in `cli/`):
  one component library, 86 video components, drawn with fframes. A program is parsed and
  evaluated by the core, then the element tree is drawn.

"Works" in the core column means compared with the reference implementation by the named
test. In the backend column it means the feature reaches the drawn frame or the command's
output; where that was checked by hand and not by an automated test, the row says so.

## Language features

| Feature | Core (`openui-lang`) | Video backend (`openui-fframes`) |
| --- | --- | --- |
| Statements, one `name = Expression` per line; `root` entry | Works. `parse_matches_reference` (740 programs). | Works. `root = Video(...)` is the only root: `json_from_openui` in `crates/openui-fframes/src/lib.rs` parses with `Video` as the root component. Every script in `examples/` is one. |
| References between statements, used before they are defined (hoisting) | Works. Same test; unresolved names become `null` and are listed in `meta.unresolved`. | Works. Checked by hand: a scene that names layers defined further down draws them; `openui parse` reports `Undefined names: ...` for a name that is never defined. |
| Positional arguments mapped to named props | Works. `parse_matches_reference`; `src/materialize.rs`. | Works. `src/script.rs` keeps each component's description and the code that reads it in the same order for this reason. |
| Strings, numbers, booleans, `null`, arrays, objects | Works. `parse_matches_reference`, `serialisation_matches_reference`. | Works for what the 86 components take: strings, numbers, booleans, arrays of numbers and of components. No video component has an object-typed prop; objects work inside expressions (`{a: 1}.a`, checked by hand). |
| `#` comments, single-quoted strings, markdown fences stripped | Works. `parse_matches_reference`. | Works, the same parser. Not checked separately. |
| `$variables` with defaults | Works. `evaluation_matches_reference` (1,205 comparisons, also with overridden state). | Partly. Rendering a `.openui` file uses the declared defaults only (`json_from_openui`). `openui-fframes openui parse` and `stream` take a `state` object that replaces defaults and return the tree evaluated with it (`cli/src/lang.rs`; checked by hand), and that tree can be rendered as a `.json` script. Nothing changes a variable while a video plays. |
| Reactive `$binding` props (two-way) | Works as far as a parser goes: reactive props are reported (`reactive_props_are_reported` in `tests/library.rs`) and `ProgramHost::is_reactive` keeps them as bindings when evaluating. The reactive store itself (`createStore`) is not ported. | Not applicable. A video has no inputs; no video component declares a reactive prop. |
| Expressions and operators: arithmetic, comparison, `&&` `\|\|` `!`, ternary, member and index access, `.length`, string concatenation | Works. `evaluation_matches_reference`. Known differences from JavaScript (object identity in `==`, lone surrogates, non-ASCII sort order) are listed in the crate README and by the ignored test `known_differences_from_reference`. | Works. Expressions are evaluated before drawing. Checked by hand: `"Hello " + $name`, a ternary that picks between two layers, `items[1]`, `items.length`. |
| `@Builtin` functions: `@Count @First @Last @Sum @Avg @Min @Max @Sort @Filter @Round @Abs @Floor @Ceil @Each` | Works. `evaluation_matches_reference`; the list is `BUILTIN_FUNCTIONS` in `src/builtins.rs`. | Works. Checked by hand: `@Count`, `@Sum`, `@Round`, and `@Each` producing the layers of a `Group`. The others go through the same evaluator and were not each checked in a frame. |
| Library-defined `@Functions` | Works. `Function` in `src/library.rs`, run through `ProgramHost::functions`; `library_output_matches_reference`, `evaluation_matches_reference`. | Not applicable. The video library defines none. |
| `Query(...)` | Partly. Parsed into `ParseResult::query_statements` with dependencies and the `query-cycle` check (`parse_matches_reference`); evaluated with results the host supplies through `ProgramHost::query_result` (`evaluation_matches_reference`). No tool is run: the query manager and MCP client are not ported. | Partly. The backend runs no tools and passes `NoHost`, so a query reads as its declared defaults (its third argument). Checked by hand: `@Sum(@Each(data.rows, "r", r.v))` over a query's defaults draws the sum. |
| `Mutation(...)` | Partly. Parsed into `mutation_statements`; reads as `{status: "idle"}` unless the host supplies a result. No tool is run. | Not applicable. Nothing in a video triggers a mutation. |
| Actions: `Action([...])`, `@Run @Set @Reset @ToAssistant @OpenUrl` | Works as data. Action plans are parsed and evaluated to the reference's step lists (`evaluation_matches_reference`; `BUILTIN_STEPS` in `src/builtins.rs`), custom actions through `Action` in `src/library.rs`. Running the steps is the host's job. | Not applicable. No video component has an action prop, and a rendered video cannot be clicked. |
| Streaming and partial programs | Works. Every prefix of every program parses like the reference (`every_prefix_parses_like_reference`, 59,366), the streaming parser fed one code point at a time and in uneven chunks (`streaming_push_matches_reference`, `streaming_set_matches_reference`), and scripted sessions (`streaming_sessions_match_reference`). | Partly. `openui-fframes openui stream` returns the program so far after every chunk, with `incomplete` and the problems (`cli/src/lang.rs`; checked by hand). A program cut off in the middle still renders: complete layers are drawn, an unfinished one is left out (checked by hand with `frame` on a truncated file). Drawing frames continuously while a model writes is the CLI's work: see the README. |
| Edit mode: merging a patch into a program | Works. `merge_matches_reference` (39). | Works through `openui-fframes openui merge`, which prints the merged source to render (checked by hand). |
| Error reporting and validation | Works. Errors with codes and paths in `meta.errors` (`parse_matches_reference`), `enrich_errors` (`enriched_errors_match_reference`), runtime errors from evaluation. Parsing never fails; `tests/robustness.rs` checks nothing panics on mutated input, token soup, malformed schemas and deep nesting. | Partly. `openui parse` and `openui stream` list the problems as text. The render commands do not: a component with invalid props is dropped (to `null`) and the rest is drawn, without a message, and `frame --json` showed no diagnostic for it (checked by hand). `frame` and `inspect` report drawing problems (missing media and fonts, clipped text), which are fframes' own checks. |
| Prompt generation | Works, byte for byte (`prompts_match_reference_byte_for_byte`, 352), with the options `preamble`, `additionalRules`, `examples`, `toolExamples`, `tools`, `editMode`, `inlineMode`, `toolCalls`, `bindings`, `builtinFunctions`. The reference's `cloud: true` prompt is not ported. | Works. `openui-fframes openui prompt` prints the system prompt for the video library, or for any library given with `--library`. |
| Library spec and JSON Schema export | Works. `Library::to_spec`, `Library::to_json_schema` for five libraries (`library_output_matches_reference`). Zod shapes without a `PropType` (tuples, refinements, recursive types) cannot be described in Rust; a schema made elsewhere can still be parsed with. | Works. `openui-fframes library` prints `{ "spec", "schema" }` for the 86 components. |
| Tree back to source (`jsonToOpenUI`) | Works. `serialisation_matches_reference` (1,398). | Not used. |
| Message protocol (`parseMessage`, `buildMessage`) | Works. `message_protocol_matches_reference` (95). | Not used. |
| Form validation rules, telemetry, `validateChatLibrary` | Not ported (renderer runtime; see the feature matrix in the crate README). | Not applicable. |

## Components

The core has no components of its own: it takes any library. Its tests use libraries with
ordinary interface components (`Stack`, `Card`, `Text`, `Button`, `Input`, `Select`,
`Table`, `Chart`, `Tag`, with actions and reactive inputs; see `ui()` in
`crates/openui-lang/tests/library.rs` and `tests/reference/libraries.mjs`), so programs
written for such libraries parse, stream and evaluate.

The video backend draws these 86 components (`crates/openui-fframes/src/script.rs`; run
`openui-fframes library` for the signatures):

| Group | Components | Drawn in |
| --- | --- | --- |
| Root (1) | `Video` | `src/lib.rs` |
| Scenes (12) | `Scene`, `Transition`; ready-made explainer scenes `TitleScene`, `ActorScene` with `Arrow`, `StepsScene` with `Step`, `CompareScene` with `Side`, `FactScene`, `QuizScene`, `RecapScene` | `src/canvas/scene.rs`, `src/scenes.rs` |
| Pictures and media (5) | `Picture`, `Image`, `VideoClip`, `Lottie`, `Box` | `src/canvas/layer.rs`, `layer/draw.rs`, `clip.rs` |
| Shapes and text (9) | `Rect`, `Circle`, `Ellipse`, `Line`, `Path`, `Text`, `Counter`, `Group`, `Svg` | `src/canvas/layer.rs`, `layer/draw.rs`, `text.rs`, `svg.rs` |
| Paint (3) | `LinearGradient`, `RadialGradient`, `Stroke` | `src/canvas/paint.rs` |
| Shaders and glass (6) | `Shader`, `Uniform`, `GpuShader`, `Glass`, `Lens`, `Spectrum` | `src/canvas/shader.rs`, `src/gpu.rs`, `src/effects.rs` |
| 3D (9) | `Scene3D`, `Object3D`, `Model3D`, `Particles3D`, `Repeat3D`, `Move3D`, `Material3D`, `Camera3D`, `Light3D` | `src/three/` |
| Effects (29) | `Animate`, `Loop`, `Keyframes` with `Key`, `FadeIn`, `FadeOut`, `SlideIn`, `KenBurns`, `Opacity`, `Move`, `Scale`, `Rotate`, `Blur`, `Shadow`, `Blend`, `Grade`, `ClipTo`, `MaskTo`, `Show`, `Attr`, `Skew`, `Pulse`, picture effects `Ripple`, `HeatHaze`, `Fog`, `LightRays`, `Glitch`, easings `Spring`, `Bezier` | `src/canvas/fx.rs`, `motion.rs` |
| Captions (1) | `CaptionStyle` (the caption modes are an option of `Video`) | `src/canvas/captions.rs`, `scene/draw_captions.rs` |
| Sound (11) | `Music`, `Audio`, `Duck`, audio effects `Normalize`, `Highpass`, `Lowpass`, `LowShelf`, `HighShelf`, `Peak`, `Compress`, `Width` | `src/canvas/sound.rs` |

What the video library does not have: the components of an ordinary chat interface. There
is no `Card`, `Stack`, `List`, `Button`, `Table` or form input, and nothing is laid out
automatically: every layer is placed with coordinates on the canvas (1920x1080, 1080x1920
or 1080x1080). A program written for OpenUI's standard interface library parses with the
core, given that library's schema, but this backend has nothing to draw it with.

## How the backend rows were checked

The automated tests of `openui-fframes` cover its own readers (effects, captions, colours,
sound, text formatting: 34 unit tests) and compare no frames. The "checked by hand"
entries above come from running the binary on small programs:

```sh
echo '{"source": "...", "state": {"$n": 9}}' | openui-fframes openui parse
openui-fframes frame 2s -o out --script probe.openui
```

with a program that used `$variables`, string concatenation, a ternary, `@Count`, `@Sum`,
`@Round`, `@Each`, index and member access, a `Query` with defaults, an undefined name and
a component with a wrong argument type, and reading the returned tree, the listed
problems and the frame.
