# openui-renderer-rs

OpenUI Lang in Rust, with a native video renderer.

A model writes an interface in [OpenUI Lang](https://www.openui.com/docs/openui-lang/syntax);
this repository reads it and draws it without a browser. The core is generic: it takes
any component library and gives back an element tree. What draws the tree is a separate
crate. The one here draws video with [fframes](https://fframes.studio): scenes, type,
diagrams, 3D, shaders, sound and captions, rendered to MP4 or played live.

```
crates/openui-lang       The core. Component libraries, the system prompt, one-pass and
                         streaming parsers, evaluation of $variables and expressions,
                         statement merge. No drawing and no fframes. Checked against
                         @openuidev/lang-core 1.3.0 (see its README).
crates/openui-fframes    A backend: 86 video components and how each is drawn with fframes.
cli/                     The `openui-fframes` binary: render, frames, timeline, live
                         preview, and OpenUI Lang for any host (prompt, parse, stream, merge).
examples/                Scripts to try.
```

Which parts of OpenUI Lang work, in the core and in the video backend: [docs/coverage.md](docs/coverage.md).

## Use the core with your own components

`openui-lang` depends only on `serde` and `serde_json`. Describe a library, get the prompt,
parse what the model writes, and walk the tree yourself:

```rust
let library = Library::new("Stack", vec![/* your components */]);
let prompt = generate_system_prompt(&library.to_spec(), &PromptOptions::default());
let parser = Parser::new(&library.to_json_schema(), Some("Stack"));
let mut stream = parser.streaming();
let so_far = stream.push(chunk, false);      // while the model writes
```

From another language, the command line does the same over stdin and stdout, for a library
given as a file (`{ "spec": ..., "schema": ... }`, what OpenUI's `library.toSpec()` and
`library.toJSONSchema()` produce):

```sh
echo '{"source": "root = Card(\"Hello\")"}' | openui-fframes openui parse --library my-library.json
```

A renderer for another stack (React, a terminal, a game engine) is a second consumer of
the same element tree: `{ "type": "element", "typeName": ..., "props": ... }`.

## Render a video

Needs macOS (the renderer uses Metal), Rust and ffmpeg.

```sh
cargo build --release
./target/release/openui-fframes render --script examples/layers-test.openui --media examples/assets -o film.mp4
./target/release/openui-fframes frame 2s -o frames --script examples/layers-test.openui --media examples/assets
./target/release/openui-fframes library        # the video components, for a model's prompt
cargo test --release
```

Pictures named by a `Picture` component are made by the host from its prompt;
[Why Studio](https://github.com/saravanan10393/why-studio) is one such host, and writes
the scripts with a model.

## Watch it stream

The video is drawn while its script is still being written, with no browser and no Node:

```sh
./target/release/openui-fframes watch --replay examples/streaming-demo.openui --cps 300   # a file, fed at a model's pace
your-model | ./target/release/openui-fframes watch [--media <dir>] [--scale 0.5]         # OpenUI Lang on stdin, as it arrives
```

A window opens and plays the newest scene in a loop while the text arrives: a scene appears
when its statement is complete and gains a layer with every statement after it (the title
bar counts statements and scenes); when the text ends the whole film plays from the start.
A line that cannot be drawn leaves the last good picture on screen. `--dump <dir>` writes
the picture after each change as a numbered PNG instead of opening a window.

## Licence

MIT. Built with the `libav-agree-gpl` feature of fframes (for H.264), the binary links GPL
code and is distributed under the GPL.
