# openui-fframes

An OpenUI component library for video, drawn with [fframes](https://github.com/dmtrkovalenko/fframes).

A model writes an OpenUI Lang program out of these components. The program parses to an
element tree (with `openui-lang`), and `OpenUiVideo` implements `fframes::Video` from that
tree, so fframes can preview it or render it to a file.

```rust
let library = openui_fframes::script::library();   // an openui_lang::Library, root "Video"
let video = openui_fframes::OpenUiVideo::from_json(&element_tree_json)?;
fframes::cli::new(&video, render_options).run();
```

The canvas is 1920x1080 at 30 fps.

## Components

`Video(title, scenes, style?, audio?)` is the root. A `Scene` is a stack of layers, and
each layer takes a list of effects (`fx`).

| Group | Components | fframes feature used |
|---|---|---|
| Structure | `Video`, `Scene`, `Group`, `Transition` | `Scene`, `Overlap`, `Duration` |
| Pictures and footage | `Picture` (generated from a prompt by the host), `Image`, `VideoClip` | run-time media, `Clip` |
| Drawing | `Rect`, `Circle`, `Ellipse`, `Line`, `Path`, `Text`, `Counter` | SVG nodes built at run time, text measuring and line breaking |
| Paint | colour strings, `LinearGradient`, `RadialGradient`, `Stroke` | gradients |
| Motion | `Animate`, `Loop`, `Keyframes` + `Key`, `FadeIn`, `FadeOut`, `SlideIn`, `KenBurns`, `Spring`, `Bezier` | `AnimationRuntime`, `Easing` |
| Look | `Opacity`, `Move`, `Scale`, `Rotate`, `Blur`, `Shadow`, `Grade`, `Blend`, `ClipTo`, `MaskTo`, `Show`, `Attr` | filters, clip paths, masks, blend modes |
| Sound | `Audio`, a scene's `narration` voice | `AudioMap`, `AudioTrack` (volume, fades, offset, ducking) |
| Escape hatches | `Svg` (raw SVG markup), `Shader` (Shadertoy-style GLSL) | the SVG renderer, `Shader` |
| Cartoon explainer scenes | `TitleScene`, `ActorScene`, `StepsScene`, `CompareScene`, `FactScene`, `QuizScene`, `RecapScene` | `svgr!` |

`Animate` takes `opacity`, `x`, `y`, `scale`, `scaleX`, `scaleY`, `rotate`, `blur`,
`reveal` (text), or the name of any SVG attribute of the layer's element.

Transitions: `fade`, `fade-black`, `slide-*`, `push-*`, `wipe-*`, `iris`, `zoom`, `blur`.

## What the host provides

- **Media.** `Picture`, `Image`, `VideoClip` and `Audio` name files that must be in the
  `MediaProvider` given to fframes. A `Picture` arrives with a `prompt`; the host generates
  the image and adds a `file` prop with its name before rendering. A scene's spoken
  narration works the same way through `voice` and `voiceSeconds`.
- **Fonts.** `Text` names font families; load them through the media provider or turn on
  `load_system_fonts`.

## Not covered

These fframes features have no component yet: Lottie, 3D, audio visualisation, subtitle
files with word timings, per-track audio effects (EQ, compression, rate), and video sizes
other than 1920x1080.

## Layout

| File | Contents |
|---|---|
| `src/script.rs` | the library definition and the explainer scenes' types |
| `src/canvas.rs` | scenes, layers, effects, transitions and sound |
| `src/scenes.rs`, `src/ui.rs` | the cartoon explainer scenes |
| `src/lib.rs` | `OpenUiVideo`, the `fframes::Video` implementation |
