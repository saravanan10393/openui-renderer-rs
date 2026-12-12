//! The general video language: a `Scene` is a stack of layers (pictures, video clips,
//! shapes, text, raw SVG, shaders), and every layer carries a list of effects (`fx`) that
//! place, style and animate it.
//!
//! The script is read once into the types below. Every frame, a scene is turned into an
//! SVG tree with fframes' runtime node types, so element and attribute names can come from
//! the script instead of being fixed at compile time as `svgr!` needs.
mod captions;
mod clip;
mod color;
mod context;
mod fx;
mod layer;
mod motion;
mod paint;
mod props;
mod scene;
mod shader;
mod sound;
mod svg;
mod text;

pub use captions::{CaptionLook, Captions};
pub use context::Cx;
pub use layer::Layer;
pub(crate) use props::{element, items, num, string};
pub use scene::CanvasScene;
pub use sound::{Sound, audio_map, parse_effects, parse_sounds};

use fframes::usvgr::svgtree::NestedNodeData;
use serde_json::{Map, Value};

/// The canvas size in pixels. A render process draws one video, so its size is set once,
/// before the script is read (positions that are left out default to the centre).
static SIZE: std::sync::OnceLock<(f32, f32)> = std::sync::OnceLock::new();

/// Sets the canvas size. Only the first call counts.
pub fn set_size(width: usize, height: usize) {
    let _ = SIZE.set((width as f32, height as f32));
}

fn w() -> f32 {
    SIZE.get().map_or(1920.0, |size| size.0)
}

fn h() -> f32 {
    SIZE.get().map_or(1080.0, |size| size.1)
}
const DEFAULT_FONT: &str = "Helvetica Neue";

type Node<'a> = Option<NestedNodeData<'a>>;
type Props = Map<String, Value>;
