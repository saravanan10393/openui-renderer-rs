# openui-renderer-rs

OpenUI Lang in Rust, with a native video renderer.

A model writes an interface in [OpenUI Lang](https://www.openui.com/docs/openui-lang/syntax);
this repository reads it and draws it without a browser. The core is generic: it takes
any component library and gives back an element tree. What draws the tree is a separate
crate. The one here draws video with [fframes](https://fframes.studio): scenes, type,
diagrams, 3D, shaders, sound and captions, rendered to MP4 or played live.

## Try it

On a Mac with [Rust](https://rustup.rs) and ffmpeg (`brew install ffmpeg`):

```sh
git clone https://github.com/saravanan10393/openui-renderer-rs
cd openui-renderer-rs
cargo build --release      # a few minutes the first time

# Streaming: a film drawn in a window while its script arrives, with sound
./target/release/openui-fframes watch --replay examples/streaming-demo.openui --media examples/streaming-demo.media --cps 1000

# The same script rendered to a file
./target/release/openui-fframes render --script examples/streaming-demo.openui --media examples/streaming-demo.media -o film.mp4
```

The first command opens a window. Each scene builds up as its statements arrive, plays
once with its narration and music the moment it is complete, and the whole film loops at
the end. Close the window or press Ctrl-C to stop. More under
[Watch it stream](#watch-it-stream).

## What is here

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
./target/release/openui-fframes watch --replay examples/streaming-demo.openui --media examples/streaming-demo.media --cps 1000   # a film, fed at a fast model's pace
your-model | ./target/release/openui-fframes watch [--media <dir>] [--scale 0.5]         # OpenUI Lang on stdin, as it arrives
```

A window opens and shows the film as it is written. The scene being written stands at
rest and gains a layer with every statement (the title bar counts statements and scenes).
The moment it is written to its end it plays once, from its first frame to its last, while
the next one is already arriving; so the scenes play one after another, in the film's
order, each as soon as it exists. When the text has ended and the last scene has played,
the whole film plays from the start, in a loop.

With `--media` what plays is heard: each scene's narration and music, mixed in the
background before its turn, then the whole film's sound. Music is a sound file the script
names with `Audio`; a recorded narration is found through `narration.manifest` in the
media folder, which maps a scene's words to its voice file and timings.

`--cps` is the replay's pace in characters a second: 300 by default, 1000 for a fast
model, at which this film's scenes follow each other almost without a pause. The example
is a 38-second film about this renderer, 219 statements long, written by a model one scene
after another and rendered here; the same `--script` and `--media` after `render` write it
as an MP4.

A line that cannot be drawn leaves the last good picture on screen. `--dump <dir>` writes
the picture after each change as a numbered PNG instead of opening a window.

## Licence

MIT. Built with the `libav-agree-gpl` feature of fframes (for H.264), the binary links GPL
code and is distributed under the GPL.
