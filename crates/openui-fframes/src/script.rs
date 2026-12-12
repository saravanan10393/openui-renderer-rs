//! The component library: what a video script may contain.
//!
//! This file is the single source of truth. `library_json()` describes the components to
//! OpenUI (signatures for the model prompt, JSON Schema for the parser), and the serde
//! structs below read the parsed script back in. Keep the two in the same order: OpenUI
//! Lang arguments are positional.
use serde::Deserialize;


pub const THEMES: &[&str] = &["sky", "forest", "ocean", "space", "sunset", "candy"];
pub const MOTIONS: &[&str] =
    &["float", "fly", "flap", "bounce", "spin", "grow", "shake", "fall", "pulse"];
pub const DIRECTIONS: &[&str] = &["up", "down", "left", "right"];
const SCENES: &[&str] = &[
    "Scene",
    "TitleScene",
    "ActorScene",
    "StepsScene",
    "CompareScene",
    "FactScene",
    "QuizScene",
    "RecapScene",
];

// ---------- Parsed script ----------

/// The element tree OpenUI's parser produces for `root = Video(...)`.
#[derive(Debug, Deserialize)]
pub struct Root {
    pub props: Script,
}

#[derive(Debug, Deserialize)]
pub struct Script {
    pub title: String,
    /// The parser drops a scene with invalid props to `null` rather than failing the script.
    #[serde(default)]
    pub scenes: Vec<Option<SceneNode>>,
    /// Background music and other sound that runs under the whole video.
    #[serde(default)]
    pub audio: Option<Vec<serde_json::Value>>,
    /// "landscape" (default), "portrait" or "square".
    #[serde(default)]
    pub format: Option<String>,
    /// "subtitle" (default), "kinetic" or "none".
    #[serde(default)]
    pub captions: Option<String>,
    #[serde(default, rename = "voiceEffects")]
    pub voice_effects: Option<Vec<serde_json::Value>>,
    #[serde(default, rename = "captionStyle")]
    pub caption_style: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "typeName", content = "props")]
pub enum SceneNode {
    /// The general scene: a stack of layers, see `canvas.rs`.
    Scene(crate::canvas::CanvasScene),
    TitleScene(TitleScene),
    ActorScene(ActorScene),
    StepsScene(StepsScene),
    CompareScene(CompareScene),
    FactScene(FactScene),
    QuizScene(QuizScene),
    RecapScene(RecapScene),
}

/// A nested component (`Arrow(...)` inside a scene) arrives as an element node.
#[derive(Debug, Deserialize)]
pub struct Child<T> {
    pub props: T,
}

#[derive(Debug, Deserialize, Clone, Copy, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Sky,
    Forest,
    Ocean,
    Space,
    Sunset,
    Candy,
}

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    Float,
    Fly,
    Flap,
    Bounce,
    Spin,
    Grow,
    Shake,
    Fall,
    Pulse,
}

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Deserialize)]
pub struct TitleScene {
    pub title: String,
    pub emoji: String,
    pub narration: String,
    #[serde(default)]
    pub theme: Option<Theme>,
}

#[derive(Debug, Deserialize)]
pub struct Arrow {
    pub direction: Direction,
    pub label: String,
}

#[derive(Debug, Deserialize)]
pub struct ActorScene {
    pub heading: String,
    pub actor: String,
    pub motion: Motion,
    pub narration: String,
    #[serde(default)]
    pub arrows: Option<Vec<Child<Arrow>>>,
    #[serde(default)]
    pub theme: Option<Theme>,
}

#[derive(Debug, Deserialize)]
pub struct Step {
    pub emoji: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct StepsScene {
    pub heading: String,
    pub steps: Vec<Child<Step>>,
    pub narration: String,
    #[serde(default)]
    pub theme: Option<Theme>,
}

#[derive(Debug, Deserialize)]
pub struct Side {
    pub emoji: String,
    pub label: String,
    pub note: String,
}

#[derive(Debug, Deserialize)]
pub struct CompareScene {
    pub heading: String,
    pub left: Child<Side>,
    pub right: Child<Side>,
    pub narration: String,
    #[serde(default)]
    pub theme: Option<Theme>,
}

#[derive(Debug, Deserialize)]
pub struct FactScene {
    pub emoji: String,
    pub fact: String,
    pub narration: String,
    #[serde(default)]
    pub theme: Option<Theme>,
}

#[derive(Debug, Deserialize)]
pub struct QuizScene {
    pub question: String,
    pub options: Vec<String>,
    #[serde(rename = "answerIndex")]
    pub answer_index: f64,
    pub narration: String,
    #[serde(default)]
    pub theme: Option<Theme>,
}

#[derive(Debug, Deserialize)]
pub struct RecapScene {
    pub heading: String,
    pub points: Vec<String>,
    pub narration: String,
    #[serde(default)]
    pub theme: Option<Theme>,
}

// ---------- Library description for OpenUI ----------

use openui_lang::{Component, Library, Prop, PropType as Ty};

fn req(name: &'static str, ty: Ty) -> Prop {
    Prop::required(name, ty)
}

fn opt(name: &'static str, ty: Ty) -> Prop {
    Prop::optional(name, ty)
}

fn list(ty: Ty) -> Ty {
    Ty::array(ty)
}

fn c(name: &'static str, description: &'static str, props: Vec<Prop>) -> Component {
    Component::new(name, description, props)
}

fn components() -> Vec<Component> {
    let theme = || opt("theme", Ty::enumeration(THEMES));
    let mut all = vec![
        c("Video", "The whole video: scenes that play one after another at 30 fps. style is one sentence describing the look of every Picture (medium, lighting, palette, lens) so the pictures match each other. audio plays under the whole video: usually one Music. format sets the canvas: landscape is 1920x1080 (the default), portrait is 1080x1920 for phones, square is 1080x1080; every x, y and size in the program is in that canvas's pixels. captions is how narration is shown, every word timed to the voice: subtitle (the sentence along the bottom over a soft band, the default), kinetic (a few large words at a time, popping in as they are spoken; good for portrait and energetic videos), karaoke (the sentence, each word filling with colour as it is sung through), word (one big word at a time), reveal (the sentence builds up word by word), highlight (the sentence with the current word highlighted) or none. voiceEffects replaces the processing narration gets by default (a highpass, a compressor and loudness normalisation); leave it out unless asked.", vec![
                req("title", Ty::String),
                req("scenes", list(Ty::any_of(SCENES))),
                opt("style", Ty::String),
                opt("audio", list(Ty::any_of(&["Music", "Audio"]))),
                opt("format", Ty::enumeration(&["landscape", "portrait", "square"])),
                opt("captions", Ty::enumeration(&["subtitle", "kinetic", "karaoke", "word", "reveal", "highlight", "none"])),
                opt("voiceEffects", list(Ty::any_of(AUDIO_EFFECTS))),
                opt("captionStyle", Ty::component("CaptionStyle")),
            ],
        ),
        c("TitleScene", "Opening scene. Asks the big question with one large emoji.", vec![req("title", Ty::String), req("emoji", Ty::String), req("narration", Ty::String), theme()],
        ),
        c("ActorScene", "The workhorse scene: one big emoji doing something, with 0-4 arrows (at most one per direction) showing pushes, pulls, or directions. Use it to show HOW something works. heading is 2-5 words.", vec![
                req("heading", Ty::String),
                req("actor", Ty::String),
                req("motion", Ty::enumeration(MOTIONS)),
                req("narration", Ty::String),
                opt("arrows", list(Ty::component("Arrow"))),
                theme(),
            ],
        ),
        c("Arrow", "A labelled arrow next to the actor: a push, pull, or direction of movement. label is two or three simple words.", vec![req("direction", Ty::enumeration(DIRECTIONS)), req("label", Ty::String)],
        ),
        c("StepsScene", "Things that happen in order: 2 to 4 numbered steps that appear one at a time.", vec![req("heading", Ty::String), req("steps", list(Ty::component("Step"))), req("narration", Ty::String), theme()],
        ),
        c("Step", "One step in a StepsScene: one emoji and up to 6 simple words.", vec![req("emoji", Ty::String), req("text", Ty::String)],
        ),
        c("CompareScene", "Two things side by side: how they are alike or different. Great for analogies.", vec![
                req("heading", Ty::String),
                req("left", Ty::component("Side")),
                req("right", Ty::component("Side")),
                req("narration", Ty::String),
                theme(),
            ],
        ),
        c("Side", "One side of a CompareScene: one emoji, a 1-3 word label, and a note of up to 8 simple words.", vec![req("emoji", Ty::String), req("label", Ty::String), req("note", Ty::String)],
        ),
        c("FactScene", "A surprising 'Did you know?' fact (up to 12 simple words) with one emoji.", vec![req("emoji", Ty::String), req("fact", Ty::String), req("narration", Ty::String), theme()],
        ),
        c("QuizScene", "A quick question with 2 or 3 very short choices. answerIndex is the zero-based index of the right one, which lights up after a pause.", vec![
                req("question", Ty::String),
                req("options", list(Ty::String)),
                req("answerIndex", Ty::Number),
                req("narration", Ty::String),
                theme(),
            ],
        ),
        c("RecapScene", "Closing scene: 2 to 4 things we learned (up to 8 words each), appearing one by one.", vec![req("heading", Ty::String), req("points", list(Ty::String)), req("narration", Ty::String), theme()],
        ),
    ];
    // The general scene and its layers come right after Video in the prompt.
    let at = all.iter().position(|c| c.name == "Video").map_or(0, |i| i + 1);
    all.splice(at..at, canvas_components());
    all
}

const LAYERS: &[&str] = &[
    "Picture", "Image", "VideoClip", "Rect", "Circle", "Ellipse", "Line", "Path", "Text", "Counter", "Group", "Svg", "Shader", "Spectrum", "Lottie", "Scene3D", "GpuShader", "Glass", "Lens",
];
const AUDIO_EFFECTS: &[&str] = &["Normalize", "Highpass", "Lowpass", "LowShelf", "HighShelf", "Peak", "Compress", "Width"];
const SOURCES: &[&str] = &["voice", "music", "any"];
const FX: &[&str] = &[
    "Animate", "Loop", "Keyframes", "FadeIn", "FadeOut", "SlideIn", "KenBurns", "Opacity", "Move", "Scale", "Rotate",
    "Blur", "Shadow", "Blend", "Grade", "ClipTo", "MaskTo", "Show", "Attr", "Skew", "Pulse", "Ripple", "HeatHaze", "Fog", "LightRays", "Glitch",
];
const TRANSITIONS: &[&str] = &[
    "fade", "fade-black", "slide-left", "slide-right", "slide-up", "slide-down", "push-left", "push-right", "push-up",
    "push-down", "wipe-left", "wipe-right", "wipe-up", "wipe-down", "iris", "zoom", "blur",
];
const EASINGS: &[&str] = &["linear", "easeIn", "easeOut", "easeInOut", "spring", "bounce"];
const FITS: &[&str] = &["cover", "contain", "fill"];
const ALIGNS: &[&str] = &["left", "center", "right"];
const BLENDS: &[&str] = &[
    "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light",
    "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity",
];

/// The general video language drawn by `canvas.rs`.
fn canvas_components() -> Vec<Component> {
    let fx = || opt("fx", list(Ty::any_of(FX)));
    let paint = |name: &'static str| opt(name, Ty::Union(vec![Ty::String, Ty::component("LinearGradient"), Ty::component("RadialGradient")]));
    let stroke = || opt("stroke", Ty::Union(vec![Ty::String, Ty::component("Stroke")]));
    let value = || Ty::Union(vec![Ty::Number, Ty::String]);
    let easing = || opt("easing", Ty::Union(vec![Ty::enumeration(EASINGS), Ty::component("Spring"), Ty::component("Bezier")]));
    let n = |name: &'static str| req(name, Ty::Number);
    let on = |name: &'static str| opt(name, Ty::Number);
    vec![
        c("Scene", "A stack of layers drawn in order, the first at the back, on a black 1920x1080 canvas (x right, y down, pixels). duration is the seconds on screen; left out, it comes from the narration. transition is how this scene enters over the previous one. narration is one or two sentences, shown as a subtitle along the bottom 200 pixels and spoken aloud when a voice is available.", vec![
            req("layers", list(Ty::any_of(LAYERS))),
            on("duration"),
            opt("transition", Ty::component("Transition")),
            opt("narration", Ty::String),
            opt("audio", list(Ty::component("Audio"))),
        ]),
        c("Transition", "How a scene enters. seconds defaults to 0.8 and is part of the scene's duration.", vec![req("kind", Ty::enumeration(TRANSITIONS)), on("seconds")]),
        c("Picture", "A picture generated from a text prompt: describe the subject, setting, light and camera in one or two sentences, as for a photograph; never ask for text in the picture. Fills the canvas unless box is given.", vec![
            req("prompt", Ty::String), fx(), opt("box", Ty::component("Box")), opt("fit", Ty::enumeration(FITS)),
        ]),
        c("Image", "A PNG or JPG from the assets folder, by file name.", vec![req("file", Ty::String), fx(), opt("box", Ty::component("Box")), opt("fit", Ty::enumeration(FITS))]),
        c("VideoClip", "A video file from the assets folder. from and to pick the seconds of the source to play; speed 0.5 is slow motion, 2 double speed; loop starts it again at the end; reverse plays it backwards. The picture effects (Ripple, HeatHaze, Fog, LightRays, Glitch) work on it as on a Picture, and it can be the image of a Shader or the texture of a Material3D.", vec![
            req("file", Ty::String), fx(), opt("box", Ty::component("Box")), opt("fit", Ty::enumeration(FITS)), on("from"), on("to"), on("speed"), opt("loop", Ty::Boolean), opt("reverse", Ty::Boolean),
        ]),
        c("Glass", "A frosted glass panel: it blurs and tints whatever layers are already drawn beneath it, with a lit rim that bends the view like thick glass. Put text or figures on top of it to make them readable over a busy picture. blur is in pixels (default 24), radius rounds the corners (default 32), tint is a CSS colour whose alpha is how strong it is (default rgba(255,255,255,0.12); a dark glass is rgba(10,14,24,0.45)), refraction is how much the rim bends (default 0.3). It can fade, move and scale, but give it no Blur, Shadow, Grade, MaskTo or ClipTo, and do not put it in a Group that has them or an Opacity: it would have nothing beneath it to read.", vec![
            n("x"), n("y"), n("width"), n("height"), fx(), on("blur"), on("radius"), opt("tint", Ty::String), on("refraction"),
        ]),
        c("Lens", "A round magnifying lens over whatever layers are already drawn beneath it: the middle is enlarged zoom times (default 1.8), squeezed toward a rim of the given colour. Move it across a picture or a diagram to draw the eye to a detail. The same limits as Glass apply.", vec![
            n("cx"), n("cy"), n("r"), fx(), on("zoom"), opt("color", Ty::String), on("rim"),
        ]),
        c("Box", "A rectangle on the canvas.", vec![n("x"), n("y"), n("width"), n("height")]),
        c("Rect", "A rectangle. fill is a CSS colour (#rrggbb, rgba(...)) or a gradient.", vec![n("x"), n("y"), n("width"), n("height"), paint("fill"), fx(), on("radius"), stroke()]),
        c("Circle", "A circle.", vec![n("cx"), n("cy"), n("r"), paint("fill"), fx(), stroke()]),
        c("Ellipse", "An ellipse.", vec![n("cx"), n("cy"), n("rx"), n("ry"), paint("fill"), fx(), stroke()]),
        c("Line", "A straight line. Animate x2 and y2 to draw it on.", vec![n("x1"), n("y1"), n("x2"), n("y2"), stroke(), fx()]),
        c("Path", "Any shape as SVG path data (the d attribute).", vec![req("d", Ty::String), paint("fill"), fx(), stroke()]),
        c("Text", "Text. x is the anchor set by align (default center) and y the baseline of the first line. With maxWidth the text wraps. Add maxHeight and the size comes down (by up to two thirds) until the wrapped lines fit that height: use both for any text that comes from a variable or might be long, so it can never spill out of its place. fit shrink keeps it on one line by bringing the size down; fit ellipsis keeps the size and cuts the line short with …. font is any Google Fonts family or a font installed on the computer; weight is 100 to 900. Animate \"reveal\" from 0 to 1 for a typewriter.", vec![
            req("text", Ty::String), n("x"), n("y"), on("size"), paint("fill"), fx(), opt("align", Ty::enumeration(ALIGNS)), on("maxWidth"),
            opt("font", Ty::String), on("weight"), on("letterSpacing"), on("lineHeight"), opt("italic", Ty::Boolean), on("maxHeight"), opt("fit", Ty::enumeration(&["wrap", "shrink", "ellipsis"])),
        ]),
        c("Counter", "A number that counts from one value to another, with thousands separators.", vec![
            n("from"), n("to"), n("x"), n("y"), on("size"), paint("fill"), fx(), on("start"), on("seconds"), on("decimals"),
            opt("prefix", Ty::String), opt("suffix", Ty::String), opt("align", Ty::enumeration(ALIGNS)), opt("font", Ty::String), on("weight"),
        ]),
        c("Group", "Several layers treated as one: its fx apply to all of them together.", vec![req("layers", list(Ty::any_of(LAYERS))), fx()]),
        c("Svg", "Raw SVG markup for anything the other layers cannot do: filters, patterns, masks, textPath, defs and use. No <style>, class or script; give ids a unique prefix.", vec![req("markup", Ty::String), fx()]),
        c("Shader", "A procedural animated picture from a fragment shader. By default code is Shadertoy-style GLSL: void mainImage(out vec4 fragColor, in vec2 fragCoord), with iTime and iResolution declared for you; no texture(), no while loops. uniforms passes your own values: declare each in the code (uniform float name; uniform float4 tint;). image gives the shader a picture to read: declare `uniform shader iChannel0; uniform float2 iChannelSize;` and sample it with iChannel0.eval(vec2(uv.x, 1.0 - uv.y) * iChannelSize) where uv is fragCoord / iResolution.xy (fragCoord's y points up, the picture's down). Declare `uniform float iVoice;` or `uniform float iMusic;` to get how loud the narration or music is right now, 0 to 1. image may also be a VideoClip: the shader then reads the frame that is playing. language sksl means code is Skia's SkSL with half4 main(float2 coord) and uniforms you declare yourself (uniform float3 iResolution; uniform float iTime;). Only in sksl, and only without image, declare `uniform shader uBackdrop;` to read what is already drawn beneath the layer, with uBackdrop.eval(coord): return it shifted, blurred or recoloured for refraction, a heat shimmer over part of the frame, a ripple spreading across everything below, or a custom transition (the limits of Glass apply).", vec![
            req("code", Ty::String), fx(), opt("box", Ty::component("Box")), opt("uniforms", list(Ty::component("Uniform"))), opt("image", Ty::any_of(&["Picture", "Image", "VideoClip"])),
            opt("language", Ty::enumeration(&["shadertoy", "sksl"])),
        ]),
        c("Uniform", "A value for a Shader, by the name the code declares: a number (float), a list of 2 to 4 numbers (float2, float3, float4) or a colour (float4, 0 to 1). type int passes a whole number for `uniform int name;`, for counts and switches.", vec![
            req("name", Ty::String), req("value", Ty::Union(vec![Ty::Number, Ty::String, list(Ty::Number)])), opt("type", Ty::enumeration(&["float", "int"])),
        ]),
        c("CaptionStyle", "How the captions look, in any captions mode; what is left out keeps the mode's usual look. color is for words already said, activeColor for the word being said, upcomingColor for words to come. outline is the colour around the letters. background puts a box of that colour behind the word being said and underline a line under it (karaoke, word, reveal and highlight modes). y moves the captions: 0 is the top of the frame, 1 the bottom. band false removes the dark band behind subtitles.", vec![
            opt("font", Ty::String), on("size"), on("weight"), opt("color", Ty::String), opt("activeColor", Ty::String), opt("upcomingColor", Ty::String),
            opt("outline", Ty::String), on("outlineWidth"), opt("background", Ty::String), opt("underline", Ty::String), on("y"), opt("band", Ty::Boolean),
        ]),
        c("Duck", "How a sound lowers itself while the narration speaks, in place of duck true: depth in dB (default 12), attack seconds to go down before the voice, hold seconds to stay down after it, release seconds to come back.", vec![
            on("depth"), on("attack"), on("hold"), on("release"),
        ]),
        c("Lottie", "A Lottie vector animation. file is one of the built-in animations — confetti (a burst thrown up from the bottom centre, for a celebration or a reveal), check (a white tick landing in a green circle, for an answer or a success), rings (white rings spreading out, to mark a spot or a signal) — or a .json Lottie file the user says is in the assets folder. box places and sizes it (it keeps its shape, centred); without box it keeps the size of the file. start is when it begins in the scene, speed 2 plays twice as fast, loop true starts it again at the end (otherwise the last frame stays).", vec![
            req("file", Ty::String), fx(), opt("box", Ty::component("Box")), on("start"), on("speed"), opt("loop", Ty::Boolean),
        ]),
        c("Scene3D", "Real 3D: lit objects with soft shadows, seen by a camera that can orbit. Drawn over the layers below it (its background is transparent unless background is a colour), so put it over a gradient, a Shader or a blurred Picture. Units are metres; y is up; the floor is at y 0; the camera looks at its target. floor is shadow (invisible, shows only the shadows: the default), mirror (a dark polished floor that reflects the objects, coloured by floorColor) or none. bloom (0.5 to 1.2) makes glow materials and bright highlights shine. fog is a colour that swallows distant objects, with fogDensity (default 0.06). A studio lights the scene; lights adds to it. Keep it to 12 objects or fewer (a Repeat3D or a Particles3D counts as one). objects may also hold Model3D, Particles3D and Repeat3D. motionBlur (4 to 8) smears whatever moves fast, like a film camera: use it with quick spins and camera moves, it costs that many times the drawing. environment is the name of a panorama in the assets folder (.hdr, .jpg or .png, twice as wide as tall) that lights and is reflected by the objects in place of the studio, with environmentIntensity; background environment then shows the panorama behind them.", vec![
            req("objects", list(Ty::any_of(&["Object3D", "Model3D", "Particles3D", "Repeat3D"]))), opt("camera", Ty::component("Camera3D")), fx(), opt("box", Ty::component("Box")),
            opt("lights", list(Ty::component("Light3D"))), opt("floor", Ty::enumeration(&["shadow", "mirror", "none"])), on("bloom"),
            opt("background", Ty::String), opt("fog", Ty::String), on("fogDensity"), opt("floorColor", Ty::String), on("exposure"),
            on("motionBlur"), opt("environment", Ty::String), on("environmentIntensity"),
        ]),
        c("Model3D", "A 3D model from a .glb file the user says is in the assets folder, with its own materials and textures. It is scaled so its longest side is size metres (default 2) and centred on position (default [0, 1, 0]). If the file has animations the first one plays in a loop; animation names another, or none; speed is how fast it plays. rotation, spin, float and start work as on an Object3D.", vec![
            req("file", Ty::String), opt("position", list(Ty::Number)), on("size"), opt("rotation", list(Ty::Number)), opt("spin", list(Ty::Number)), on("float"), on("start"),
            opt("animation", Ty::String), on("speed"),
        ]),
        c("Particles3D", "Hundreds of small glowing points in a Scene3D: dust in a beam, stars, sparks, snow, bubbles. They fill a box of spread [x, y, z] metres centred on position. motion: drift (hang and wander: dust, stars), rise (float up and come round again: embers, bubbles), fall (snow, ash), orbit (circle the centre, the inner ones faster: a galaxy, a planet's ring, electrons) or burst (fly out from the centre once, from start: an explosion, a reveal). size is the radius in metres (0.02 to 0.06); count up to a few thousand. They add light, so they show on dark scenes and shine with bloom.", vec![
            on("count"), opt("color", Ty::String), on("size"), opt("spread", list(Ty::Number)), opt("position", list(Ty::Number)),
            opt("motion", Ty::enumeration(&["drift", "rise", "fall", "orbit", "burst"])), on("speed"), on("start"), on("opacity"), on("seed"),
        ]),
        c("Repeat3D", "Many copies of one Object3D, drawn as one: a crowd, a pile of coins, a wall of boxes, pillars in a ring. layout: line (along x), grid (on the floor, x by z), wall (standing, x by y), stack (upward), ring (a circle of radius metres, each copy turned outward) or scatter (strewn at random inside radius). spacing is the distance between copies [x, y, z]; columns is how many across in a grid or wall. stagger is the seconds between one copy arriving and the next, so the copies count themselves in: the way to show an amount. The object's position and rotation place the whole arrangement, its spin turns it.", vec![
            req("object", Ty::component("Object3D")), n("count"), opt("layout", Ty::enumeration(&["line", "grid", "wall", "stack", "ring", "scatter"])), opt("spacing", list(Ty::Number)),
            on("columns"), on("radius"), on("stagger"), on("seed"),
        ]),
        c("Move3D", "Where an Object3D is at a later moment: at seconds into the scene it has reached this position, rotation (degrees) and scale, easing there from where it was. Leave out what does not change. Several in a row make a path.", vec![
            n("at"), opt("position", list(Ty::Number)), opt("rotation", list(Ty::Number)), on("scale"),
        ]),
        c("Object3D", "One object in a Scene3D. shape: box, sphere, cylinder, cone, capsule, torus, ring, plane, gem (a faceted crystal) or text (extruded letters; give text). size is in metres: [width, height, depth] for a box, [diameter] for a sphere or gem, [diameter, height] for a cylinder, cone or capsule, [diameter, thickness] for a torus, [outer diameter, inner diameter] for a ring, [width, height] for a plane, [letter height, depth] for text. position is its centre [x, y, z] (default [0, 0.5, 0]); a 1 m object resting on the floor has y 0.5. rotation is degrees around [x, y, z]; spin is degrees a second around each axis; float is how many metres it bobs up and down. start is the second it pops in. moves takes it along a path: a list of Move3D, each saying where it is at a later second.", vec![
            req("shape", Ty::enumeration(&["box", "sphere", "cylinder", "cone", "capsule", "torus", "ring", "plane", "gem", "text"])),
            opt("material", Ty::component("Material3D")), opt("position", list(Ty::Number)), opt("size", list(Ty::Number)), opt("rotation", list(Ty::Number)),
            opt("spin", list(Ty::Number)), on("float"), opt("text", Ty::String), on("start"), on("scale"), opt("moves", list(Ty::component("Move3D"))),
        ]),
        c("Material3D", "What a 3D object is made of. kind: standard (matte to glossy by roughness 0..1), metal (a mirror of its surroundings, so in a dark scene it reads dark with bright edges; roughness 0.1 polished, 0.5 brushed; for a coloured metal that keeps its colour, such as gold or copper, use standard with metalness 0.7, roughness 0.3 and clearcoat 1), glow (emits light of its colour; emissive is how bright, default 3; shines with bloom), glass (see-through and shiny) or unlit (flat colour, no shading). clearcoat 1 adds a lacquer shine; opacity below 1 makes it see-through. texture wraps a picture round the object, multiplied by color (so use #ffffff to show it as it is): a Picture (for a sphere ask for a seamless equirectangular map, twice as wide as tall, of the surface with no lighting or shadow, such as the Earth's continents and oceans or the Moon's craters), an Image, a VideoClip (a screen that plays) or any drawn layer or Group, which is laid out on a canvas of the video's size and then wrapped: text, a chart or an interface on a plane or box makes a card, a sign or a screen.", vec![
            req("color", Ty::String), opt("kind", Ty::enumeration(&["standard", "metal", "glow", "glass", "unlit"])), on("roughness"), on("metalness"), on("emissive"), on("opacity"), on("clearcoat"),
            opt("texture", Ty::any_of(&["Picture", "Image", "VideoClip", "Group", "Text", "Rect", "Svg", "Shader", "Counter"])),
        ]),
        c("Camera3D", "Where a Scene3D is seen from: distance metres from target (default 6, target [0, 0.5, 0]), azimuth degrees around it (0 is the front, 90 the right side), elevation degrees above the horizon (default 15). orbit is degrees a second it circles the target: 6 to 15 is a slow showcase move. distanceTo is the distance at the end of the scene, for a push in or pull back. fov is the lens (default 35; 20 flattens, 60 exaggerates depth). blur (0.5 to 3) throws what is nearer or farther than the target out of focus.", vec![
            on("distance"), on("azimuth"), on("elevation"), on("orbit"), on("distanceTo"), on("fov"), opt("target", list(Ty::Number)), on("blur"),
        ]),
        c("Light3D", "A light in a Scene3D, on top of the studio lighting. kind sun (parallel light with soft shadows, coming from position; intensity about 3), point (a lamp at position; intensity about 20, reach in metres) or ambient (even fill; intensity about 0.4). A coloured point light near an object gives it a rim of colour.", vec![
            req("kind", Ty::enumeration(&["sun", "point", "ambient"])), opt("color", Ty::String), on("intensity"), opt("position", list(Ty::Number)), on("reach"),
        ]),
        c("GpuShader", "A layer painted by your own WGSL fragment shader on the GPU, for looks SkSL cannot reach or heavy loops. code defines exactly one entry: fn shade(uv: vec2f) -> vec4f, where uv is 0..1 from the top left and the result is straight (not premultiplied) RGBA; alpha below 1 lets the layers underneath show. Already declared for you: u.resolution (pixels), u.time (seconds into the scene), u.voice and u.music (loudness now, 0..1), and u.p0 to u.p3 (vec4f) holding the up to 16 numbers of params. You may add helper functions. WGSL is strict: write 1.0 not 1, declare with let or var, vec2f/vec3f/vec4f types, no swizzle assignment, loops with constant bounds.", vec![
            req("code", Ty::String), fx(), opt("box", Ty::component("Box")), opt("params", list(Ty::Number)),
        ]),
        c("Spectrum", "Bars that dance with the sound, low notes on the left: a graphic equaliser. source is voice, music or any (the default). mirror grows the bars from the middle instead of the bottom. gap is the share of each bar's slot left empty.", vec![
            n("x"), n("y"), n("width"), n("height"), on("bars"), paint("fill"), fx(), opt("source", Ty::enumeration(SOURCES)), opt("mirror", Ty::Boolean), on("gap"), on("radius"),
        ]),
        c("LinearGradient", "A fill that blends colours along a line. angle 0 runs left to right, 90 (the default) top to bottom.", vec![req("colors", list(Ty::String)), on("angle")]),
        c("RadialGradient", "A fill that blends colours from a centre outwards. cx, cy and r are fractions of the shape's size (default 0.5).", vec![req("colors", list(Ty::String)), on("cx"), on("cy"), on("r")]),
        c("Stroke", "An outline. dash is a list of dash and gap lengths.", vec![
            req("color", Ty::Union(vec![Ty::String, Ty::component("LinearGradient"), Ty::component("RadialGradient")])),
            on("width"), opt("dash", list(Ty::Number)), opt("cap", Ty::enumeration(&["butt", "round", "square"])),
        ]),
        c("Animate", "Changes one property over time. property is opacity, x, y (offsets in pixels), scale, scaleX, scaleY, rotate (degrees), blur, reveal, or any SVG attribute of the layer's element (r, x2, width, fill, stroke, stroke-width, stroke-dashoffset, font-size, letter-spacing). start and seconds are in seconds since the scene began (default 0 and 1). Opacity and scale multiply across effects; offsets, rotation and blur add up.", vec![
            req("property", Ty::String), req("from", value()), req("to", value()), on("start"), on("seconds"), easing(),
        ]),
        c("Loop", "Swings a property back and forth between two values for as long as the scene lasts. period is the seconds of one full swing.", vec![
            req("property", Ty::String), req("from", value()), req("to", value()), on("period"), opt("easing", Ty::enumeration(&["sine", "linear"])),
        ]),
        c("Keyframes", "A property that passes through several values at given times.", vec![req("property", Ty::String), req("keys", list(Ty::component("Key")))]),
        c("Key", "One keyframe: the value at a time in seconds. easing shapes the move into this key.", vec![n("time"), req("value", value()), easing()]),
        c("FadeIn", "Fades the layer in (defaults: start 0, 0.8 seconds).", vec![on("start"), on("seconds")]),
        c("FadeOut", "Fades the layer out over the last seconds of the scene (default 0.8).", vec![on("seconds")]),
        c("SlideIn", "The layer slides in from a side while fading in. distance is in pixels (default 120).", vec![
            req("direction", Ty::enumeration(DIRECTIONS)), on("start"), on("seconds"), on("distance"),
        ]),
        c("KenBurns", "A slow camera move across the whole scene: zooms from fromScale to toScale (defaults 1 and 1.12) and drifts panX, panY pixels. Use it on every full-screen Picture, and keep both scales at 1 or more so no edge shows.", vec![
            on("fromScale"), on("toScale"), on("panX"), on("panY"),
        ]),
        c("Opacity", "A fixed opacity from 0 to 1.", vec![n("value")]),
        c("Move", "A fixed offset in pixels.", vec![n("x"), n("y")]),
        c("Scale", "A fixed scale about the layer's centre, or about originX, originY.", vec![n("x"), on("y"), on("originX"), on("originY")]),
        c("Rotate", "A fixed rotation in degrees about the layer's centre, or about originX, originY.", vec![n("degrees"), on("originX"), on("originY")]),
        c("Blur", "A Gaussian blur; radius in pixels.", vec![n("radius")]),
        c("Shadow", "A drop shadow (defaults: 0, 8, blur 16, rgba(0,0,0,0.45)).", vec![on("dx"), on("dy"), on("blur"), opt("color", Ty::String)]),
        c("Blend", "How the layer mixes with what is under it.", vec![req("mode", Ty::enumeration(BLENDS))]),
        c("Grade", "Colour grading; 1 leaves a value unchanged. saturation 0 is black and white.", vec![on("brightness"), on("contrast"), on("saturation")]),
        c("ClipTo", "Shows the layer only inside a shape (Rect, Circle, Ellipse or Path). Animate the shape for a reveal.", vec![
            req("shape", Ty::any_of(&["Rect", "Circle", "Ellipse", "Path"])),
        ]),
        c("MaskTo", "Shows the layer through another layer's brightness: white shows, black hides. A gradient-filled Rect gives a soft edge.", vec![
            req("layer", Ty::any_of(LAYERS)),
        ]),
        c("Show", "The layer exists only between two times, in seconds since the scene began.", vec![n("from"), on("to")]),
        c("Skew", "Slants the layer, in degrees.", vec![n("x"), on("y")]),
        c("Pulse", "Makes the layer react to sound: adds amount times the loudness right now (0 to 1) to a property. On scale and opacity it pulses around the normal value, so Pulse(\"scale\", 0.08) swells a layer up to 8% with the voice. source is voice, music or any (the default).", vec![
            req("property", Ty::String), n("amount"), opt("source", Ty::enumeration(SOURCES)),
        ]),
        c("Ripple", "For a Picture or Image: the picture moves like water. Use on seas, lakes, rivers, rain. One picture effect per layer; the picture covers its box.", vec![on("strength"), on("speed"), on("scale")]),
        c("HeatHaze", "For a Picture or Image: fine shimmer rising through the picture, as over a desert, a fire or hot ground.", vec![on("strength"), on("speed")]),
        c("Fog", "For a Picture or Image: mist drifting across, thicker toward the bottom. density is 0 to 1 (default 0.6).", vec![on("density"), on("speed"), opt("color", Ty::String)]),
        c("LightRays", "For a Picture or Image: soft beams of light fanning out from a point; x and y are the source as fractions of the picture (default 0.5, 0: top centre). Put the source where the sun or lamp is.", vec![on("strength"), on("x"), on("y"), opt("color", Ty::String)]),
        c("Glitch", "For a Picture or Image: bursts of digital interference. For technology subjects, sparingly.", vec![on("strength"), on("rate")]),
        c("Attr", "Sets any SVG attribute of the layer's element.", vec![req("name", Ty::String), req("value", value())]),
        c("Spring", "A spring easing (defaults: mass 1, stiffness 120, damping 14).", vec![on("mass"), on("stiffness"), on("damping")]),
        c("Bezier", "A cubic-bezier easing.", vec![n("x1"), n("y1"), n("x2"), n("y2")]),
        c("Music", "Background music made for this video: an instrumental bed in the given mood that lasts the whole video, fades out at the end and lowers itself while the narration speaks. volume is 0 to 1 and defaults to 0.15, which sits well under a voice; 0.3 is loud.", vec![
            req("mood", Ty::enumeration(&["calm", "wonder", "upbeat", "dramatic"])), on("volume"), opt("effects", list(Ty::any_of(AUDIO_EFFECTS))), opt("duck", Ty::component("Duck")),
        ]),
        c("Audio", "A sound file from the assets folder (mp3, wav, m4a). start is when it begins, offset skips into the file, and duck lowers it while narration speaks.", vec![
            req("file", Ty::String), on("volume"), on("start"), on("fadeIn"), on("fadeOut"), on("offset"), opt("duck", Ty::Union(vec![Ty::Boolean, Ty::component("Duck")])),
            opt("effects", list(Ty::any_of(AUDIO_EFFECTS))), on("pan"), on("rate"),
        ]),
        c("Normalize", "Audio effect: brings the sound to a loudness in LUFS (default -16, the level of published speech).", vec![on("lufs")]),
        c("Highpass", "Audio effect: removes everything below hz (default 80): rumble, hum.", vec![on("hz")]),
        c("Lowpass", "Audio effect: removes everything above hz: makes a sound distant or muffled.", vec![on("hz")]),
        c("LowShelf", "Audio effect: raises or lowers the bass below hz by db.", vec![n("hz"), n("db")]),
        c("HighShelf", "Audio effect: raises or lowers the treble above hz by db.", vec![n("hz"), n("db")]),
        c("Peak", "Audio effect: raises or lowers a band around hz by db; q sets how narrow (default 1).", vec![n("hz"), n("db"), on("q")]),
        c("Compress", "Audio effect: evens out loud and quiet parts. threshold in dB (default -18), ratio (default 3), attack and release in seconds, knee and makeup in dB.", vec![
            on("threshold"), on("ratio"), on("attack"), on("release"), on("knee"), on("makeup"),
        ]),
        c("Width", "Audio effect: stereo width; 0 is mono, 1 unchanged, above 1 wider.", vec![n("width")]),
    ]
}

/// The video component library: `Video` is the root.
pub fn library() -> Library {
    Library::new("Video", components())
}
