//! 3D scenes as a layer: a few lit objects, a camera that can orbit, a floor that catches
//! shadows or mirrors them. Drawn by fframes' 3D renderer (on the GPU where there is one)
//! into an image that sits in the layer stack like any picture.
mod model;
mod object;
mod particles;
mod repeat;
mod scene;

pub use scene::Scene3D;

use crate::canvas::{Layer, element, items, num, string};
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::OnceLock;

static MEDIA: OnceLock<PathBuf> = OnceLock::new();
static DRAFT: OnceLock<f32> = OnceLock::new();

/// A live preview is drawn smaller than the video; 3D and GPU layers, which are drawn
/// to pictures of their own, come down by the same share.
pub fn set_draft_scale(scale: f32) {
    let _ = DRAFT.set(scale.clamp(0.1, 1.0));
}

pub(crate) fn draft_scale() -> f32 {
    DRAFT.get().copied().unwrap_or(1.0)
}

/// Where models and panoramas are read from: the video's media folder. The renderer's
/// own media loader leaves these kinds of file out.
pub fn set_media_folder(folder: PathBuf) {
    let _ = MEDIA.set(folder);
}

/// A narration that is already recorded: what `narration.manifest` in the media folder holds
/// for these words. The file maps a scene's narration to its voice file, the voice's
/// length and the time of each sentence (`voice`, `voiceSeconds`, `voiceCues`: the props
/// a host may also set on the scene itself), so that a script and its media folder are
/// enough to play a film with its voice.
pub(crate) fn recorded_narration(text: &str) -> Option<&'static Map<String, Value>> {
    static RECORDED: OnceLock<Map<String, Value>> = OnceLock::new();
    let recorded = RECORDED.get_or_init(|| {
        let file = MEDIA.get().and_then(|folder| std::fs::read(folder.join("narration.manifest")).ok());
        file.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    });
    recorded.get(text)?.as_object()
}

fn media_file(name: &str) -> Option<Vec<u8>> {
    let name = std::path::Path::new(name).file_name()?;
    match std::fs::read(MEDIA.get()?.join(name)) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            eprintln!("3D file {} could not be read: {error}", name.to_string_lossy());
            None
        }
    }
}

/// What is painted on an object: a picture, a playing clip, or layers drawn for it.
#[derive(Debug)]
pub enum Surface {
    Image(String),
    Clip { file: String, from: f64, speed: f32, looping: bool },
    Layers(Vec<Layer>),
}

impl Surface {
    fn parse(value: &Value) -> Option<Surface> {
        let (name, p) = element(value)?;
        Some(match name {
            "Picture" | "Image" => Surface::Image(string(p, "file")?),
            "VideoClip" => Surface::Clip {
                file: string(p, "file")?,
                from: num(p, "from").unwrap_or(0.0).max(0.0) as f64,
                speed: num(p, "speed").unwrap_or(1.0).clamp(0.05, 20.0),
                looping: p.get("loop").and_then(Value::as_bool).unwrap_or(true),
            },
            "Group" => Surface::Layers(items(p, "layers").filter_map(Layer::parse).collect()),
            _ => Surface::Layers(vec![Layer::parse(value)?]),
        })
    }
}

/// A random number in 0..1 that is the same every time for the same `n` and `salt`.
fn random(n: u32, salt: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B).wrapping_add(0x27D4_EB2F);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

fn smooth(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// The swell something arrives with: slightly past full size and back.
fn pop(since: f32) -> f32 {
    let since = (since / 0.6).clamp(0.0, 1.0);
    1.0 + 2.7 * (since - 1.0).powi(3) + 1.7 * (since - 1.0).powi(2)
}

type Props = Map<String, Value>;

fn has(props: &Props, key: &str) -> bool {
    props.get(key).is_some_and(|value| !value.is_null())
}

fn triple(props: &Props, key: &str, default: [f32; 3]) -> [f32; 3] {
    let list: Vec<f32> = items(props, key).filter_map(|value| value.as_f64().map(|n| n as f32)).collect();
    match list[..] {
        [a] => [a, a, a],
        [a, b] => [a, b, default[2]],
        [a, b, c, ..] => [a, b, c],
        [] => num(props, key).map_or(default, |a| [a, a, a]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn props(value: Value) -> Props {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn triples_fill_in_what_is_left_out() {
        let default = [7.0, 8.0, 9.0];
        assert_eq!(triple(&props(json!({ "size": [1, 2, 3] })), "size", default), [1.0, 2.0, 3.0]);
        assert_eq!(triple(&props(json!({ "size": [1, 2, 3, 4] })), "size", default), [1.0, 2.0, 3.0]);
        assert_eq!(triple(&props(json!({ "size": [1, 2] })), "size", default), [1.0, 2.0, 9.0]);
        assert_eq!(triple(&props(json!({ "size": [4] })), "size", default), [4.0, 4.0, 4.0]);
        assert_eq!(triple(&props(json!({ "size": 5 })), "size", default), [5.0, 5.0, 5.0]);
        assert_eq!(triple(&props(json!({})), "size", default), default);
    }

    #[test]
    fn has_means_given_and_not_null() {
        let p = props(json!({ "a": 0, "b": null }));
        assert!(has(&p, "a"));
        assert!(!has(&p, "b"));
        assert!(!has(&p, "c"));
    }

    #[test]
    fn random_is_repeatable_and_in_range() {
        for n in 0..200 {
            let value = random(n, 3);
            assert!((0.0..1.0).contains(&value));
            assert_eq!(value, random(n, 3));
        }
        assert_ne!(random(1, 3), random(2, 3));
    }

    #[test]
    fn smooth_and_pop() {
        assert_eq!(smooth(-1.0), 0.0);
        assert_eq!(smooth(0.5), 0.5);
        assert_eq!(smooth(2.0), 1.0);
        // Nothing at first, full size from 0.6 s on, a little more on the way.
        assert!(pop(0.0).abs() < 1e-5);
        assert_eq!(pop(0.6), 1.0);
        assert_eq!(pop(5.0), 1.0);
        assert!(pop(0.4) > 1.0);
    }
}
