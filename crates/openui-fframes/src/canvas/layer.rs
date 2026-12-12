//! Layers: the kinds a script can stack in a scene and how each is read. Drawing is in
//! `draw`.
use super::clip::ClipSpec;
use super::color::parse_color;
use super::context::Source;
use super::fx::{Fx, parse_fx};
use super::motion::Tween;
use super::paint::{Paint, Stroke};
use super::props::{element, items, num, string};
use super::shader::{ShaderInput, ShaderLayer, Uniform, parse_uniform};
use super::svg::{at, parse_markup};
use super::text::{Fit, TextStyle};
use super::{Node, Props, h, w};
use fframes::Shader;
use fframes::animation::Easing;
use fframes::usvgr::svgtree::Attribute;
use serde_json::Value;

mod draw;

// ---------- Layers ----------

#[derive(Debug, Clone, Copy)]
struct Rect4 {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect4 {
    fn full() -> Rect4 {
        Rect4 { x: 0.0, y: 0.0, w: w(), h: h() }
    }

    fn parse(value: Option<&Value>) -> Rect4 {
        match value.and_then(element) {
            Some((_, p)) => Rect4 {
                x: num(p, "x").unwrap_or(0.0),
                y: num(p, "y").unwrap_or(0.0),
                w: num(p, "width").unwrap_or(w()),
                h: num(p, "height").unwrap_or(h()),
            },
            None => Rect4::full(),
        }
    }

    fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    fn attrs<'a>(&self) -> Vec<Option<Attribute<'a>>> {
        vec![at("x", self.x), at("y", self.y), at("width", self.w), at("height", self.h)]
    }
}

fn fit_attr(props: &Props) -> &'static str {
    match props.get("fit").and_then(Value::as_str) {
        Some("contain") => "xMidYMid meet",
        Some("fill") => "none",
        _ => "xMidYMid slice",
    }
}

#[derive(Debug)]
enum Kind {
    Image { file: String, area: Rect4, fit: &'static str },
    VideoClip { clip: ClipSpec, area: Rect4, fit: &'static str },
    /// A panel that redraws what is beneath it: frosted glass or a lens.
    Backdrop { shader: ShaderLayer, area: Rect4, params: [f32; 3], tint: [f32; 4] },
    Shader { shader: ShaderLayer, area: Rect4, uniforms: Vec<(String, Uniform)>, image: Option<ShaderInput> },
    Rect { area: Rect4, radius: f32 },
    Circle { cx: f32, cy: f32, r: f32 },
    Ellipse { cx: f32, cy: f32, rx: f32, ry: f32 },
    Line { x1: f32, y1: f32, x2: f32, y2: f32 },
    Path { d: String },
    Text { text: String, style: TextStyle, max_width: Option<f32>, line_height: f32, max_height: Option<f32>, fit: Fit, fitted: std::sync::OnceLock<f32> },
    Counter { from: f32, to: f32, tween: Tween, decimals: usize, prefix: String, suffix: String, style: TextStyle },
    Group { layers: Vec<Layer> },
    Svg { nodes: Vec<Node<'static>> },
    /// A Lottie animation from the assets folder.
    Lottie { file: String, area: Option<Rect4>, start: f32, speed: f32, repeat: bool },
    /// Lit 3D objects seen by a camera.
    Scene3D { scene: Box<crate::three::Scene3D>, area: Rect4 },
    /// A WGSL fragment shader run on the GPU.
    Gpu { shader: crate::gpu::GpuShader, area: Rect4 },
    /// Bars that follow the sound's frequencies, low notes first.
    Spectrum { area: Rect4, bars: usize, gap: f32, radius: f32, source: Source, mirror: bool },
}

#[derive(Debug)]
pub struct Layer {
    kind: Kind,
    fill: Option<Paint>,
    stroke: Option<Stroke>,
    fx: Vec<Fx>,
}

impl Layer {
    pub fn parse(value: &Value) -> Option<Layer> {
        let (name, p) = element(value)?;
        let n = |key: &str, default: f32| num(p, key).unwrap_or(default);
        let kind = match name {
            // The host replaces a Picture's prompt with the generated file's name.
            "Picture" | "Image" => Kind::Image {
                file: string(p, "file").unwrap_or_default(),
                area: Rect4::parse(p.get("box")),
                fit: fit_attr(p),
            },
            "VideoClip" => Kind::VideoClip { clip: ClipSpec::parse(p)?, area: Rect4::parse(p.get("box")), fit: fit_attr(p) },
            "Glass" => Kind::Backdrop {
                shader: ShaderLayer(crate::effects::backdrop("glass")),
                area: Rect4 { x: n("x", w() * 0.25), y: n("y", h() * 0.25), w: n("width", w() * 0.5), h: n("height", h() * 0.5) },
                params: [n("blur", 24.0).clamp(0.0, 120.0), n("radius", 32.0).max(0.0), n("refraction", 0.3).clamp(0.0, 2.0)],
                tint: string(p, "tint").as_deref().and_then(parse_color).map_or([1.0, 1.0, 1.0, 0.12], |[r, g, b, a]| [r / 255.0, g / 255.0, b / 255.0, a]),
            },
            "Lens" => {
                let r = n("r", 200.0).max(4.0);
                Kind::Backdrop {
                    shader: ShaderLayer(crate::effects::backdrop("lens")),
                    area: Rect4 { x: n("cx", w() / 2.0) - r, y: n("cy", h() / 2.0) - r, w: r * 2.0, h: r * 2.0 },
                    params: [n("zoom", 1.8).clamp(0.2, 8.0), n("rim", 10.0).max(0.0), 0.0],
                    tint: string(p, "color").as_deref().and_then(parse_color).map_or([1.0, 1.0, 1.0, 0.9], |[r, g, b, a]| [r / 255.0, g / 255.0, b / 255.0, a]),
                }
            }
            "Shader" => Kind::Shader {
                shader: ShaderLayer(match string(p, "language").as_deref() {
                    Some("sksl") => Shader::sksl(string(p, "code")?),
                    _ => Shader::shadertoy(string(p, "code")?),
                }),
                area: Rect4::parse(p.get("box")),
                uniforms: items(p, "uniforms").filter_map(parse_uniform).collect(),
                // A Picture, Image or VideoClip the shader reads as `iChannel0`.
                image: p.get("image").and_then(element).and_then(|(name, image)| match name {
                    "VideoClip" => Some(ShaderInput::Clip(ClipSpec::parse(image)?)),
                    _ => Some(ShaderInput::Image(string(image, "file")?)),
                }),
            },
            "Lottie" => Kind::Lottie {
                file: string(p, "file")?,
                area: p.get("box").filter(|value| !value.is_null()).map(|value| Rect4::parse(Some(value))),
                start: n("start", 0.0),
                speed: n("speed", 1.0).max(0.01),
                repeat: p.get("loop").and_then(Value::as_bool).unwrap_or(false),
            },
            "Scene3D" => {
                let area = Rect4::parse(p.get("box"));
                Kind::Scene3D { scene: Box::new(crate::three::Scene3D::parse(p, area.w, area.h)), area }
            }
            "GpuShader" => Kind::Gpu {
                shader: crate::gpu::GpuShader::new(string(p, "code")?, &items(p, "params").filter_map(|value| value.as_f64().map(|n| n as f32)).collect::<Vec<_>>()),
                area: Rect4::parse(p.get("box")),
            },
            "Spectrum" => Kind::Spectrum {
                area: Rect4 { x: n("x", w() * 0.2), y: n("y", h() * 0.6), w: n("width", w() * 0.6), h: n("height", h() * 0.2) },
                bars: n("bars", 32.0).clamp(4.0, 128.0) as usize,
                gap: n("gap", 0.35).clamp(0.0, 0.9),
                radius: n("radius", 4.0),
                source: Source::parse(string(p, "source").as_deref()),
                mirror: p.get("mirror").and_then(Value::as_bool).unwrap_or(false),
            },
            "Rect" => Kind::Rect {
                area: Rect4 { x: n("x", 0.0), y: n("y", 0.0), w: n("width", w()), h: n("height", h()) },
                radius: n("radius", 0.0),
            },
            "Circle" => Kind::Circle { cx: n("cx", w() / 2.0), cy: n("cy", h() / 2.0), r: n("r", 100.0) },
            "Ellipse" => Kind::Ellipse { cx: n("cx", w() / 2.0), cy: n("cy", h() / 2.0), rx: n("rx", 200.0), ry: n("ry", 100.0) },
            "Line" => Kind::Line { x1: n("x1", 0.0), y1: n("y1", 0.0), x2: n("x2", w()), y2: n("y2", h()) },
            "Path" => Kind::Path { d: string(p, "d")? },
            "Text" => Kind::Text {
                text: string(p, "text")?,
                style: TextStyle::parse(p),
                max_width: num(p, "maxWidth").filter(|w| *w > 0.0),
                line_height: n("lineHeight", 1.2),
                max_height: num(p, "maxHeight").filter(|h| *h > 0.0),
                fit: match string(p, "fit").as_deref() {
                    Some("shrink") => Fit::Shrink,
                    Some("ellipsis") => Fit::Ellipsis,
                    // A height to stay inside means the text may get smaller.
                    _ if num(p, "maxHeight").is_some_and(|h| h > 0.0) => Fit::Shrink,
                    _ => Fit::Wrap,
                },
                fitted: std::sync::OnceLock::new(),
            },
            "Counter" => Kind::Counter {
                from: n("from", 0.0),
                to: n("to", 100.0),
                tween: Tween::new(n("start", 0.0), n("seconds", 2.0), &Easing::EaseOut),
                decimals: n("decimals", 0.0).clamp(0.0, 6.0) as usize,
                prefix: string(p, "prefix").unwrap_or_default(),
                suffix: string(p, "suffix").unwrap_or_default(),
                style: TextStyle::parse(p),
            },
            "Group" => Kind::Group { layers: items(p, "layers").filter_map(Layer::parse).collect() },
            "Svg" => Kind::Svg { nodes: parse_markup(&string(p, "markup")?) },
            _ => return None,
        };
        let mut fx = vec![];
        for effect in items(p, "fx") {
            parse_fx(effect, &mut fx);
        }
        let stroke = Stroke::parse(p.get("stroke"));
        let fill = match &kind {
            Kind::Text { .. } | Kind::Counter { .. } => None,
            _ => Paint::parse(p.get("fill")),
        };
        Some(Layer { kind, fill, stroke, fx })
    }

    fn origin(&self) -> (f32, f32) {
        match &self.kind {
            Kind::Image { area, .. } | Kind::VideoClip { area, .. } | Kind::Shader { area, .. } | Kind::Backdrop { area, .. } | Kind::Rect { area, .. } | Kind::Spectrum { area, .. } | Kind::Scene3D { area, .. } | Kind::Gpu { area, .. } => area.center(),
            Kind::Lottie { area: Some(area), .. } => area.center(),
            Kind::Lottie { .. } => (w() / 2.0, h() / 2.0),
            Kind::Circle { cx, cy, .. } | Kind::Ellipse { cx, cy, .. } => (*cx, *cy),
            Kind::Line { x1, y1, x2, y2 } => ((x1 + x2) / 2.0, (y1 + y2) / 2.0),
            Kind::Text { style, .. } | Kind::Counter { style, .. } => (style.x, style.y - style.size * 0.35),
            Kind::Path { .. } | Kind::Group { .. } | Kind::Svg { .. } => (w() / 2.0, h() / 2.0),
        }
    }
}
