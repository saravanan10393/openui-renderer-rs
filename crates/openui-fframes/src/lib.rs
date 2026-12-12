//! OpenUI components drawn with fframes.
//!
//! `script::library()` is the component library, described with `openui-lang`. A program
//! written with it parses to an element tree, [`OpenUiVideo`] reads that tree, and
//! implements `fframes::Video` by drawing each scene as SVG for every frame.
//!
//! - `canvas`: the general language (scenes made of layers with effects).
//! - `scenes`, `ui`: ready-made explainer scenes.
use fframes::{AudioMap, Color, Duration, FFramesContext, Frame, Scene, Scenes, Svgr, Video};

pub mod canvas;
mod effects;
mod gpu;
mod three;
pub use three::{set_draft_scale, set_media_folder};
pub mod scenes;
pub mod script;
pub mod ui;

/// The canvas a video is drawn on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    /// 1920x1080
    Landscape,
    /// 1080x1920
    Portrait,
    /// 1080x1080
    Square,
}

impl Format {
    /// The format a script asks for (the `format` of its `Video`); landscape if it names none.
    pub fn of(json: &str) -> Format {
        #[derive(serde::Deserialize)]
        struct Root {
            props: Props,
        }
        #[derive(serde::Deserialize)]
        struct Props {
            format: Option<String>,
        }
        match serde_json::from_str::<Root>(json).ok().and_then(|root| root.props.format).as_deref() {
            Some("portrait") => Format::Portrait,
            Some("square") => Format::Square,
            _ => Format::Landscape,
        }
    }

    pub fn size(self) -> (usize, usize) {
        match self {
            Format::Landscape => (1920, 1080),
            Format::Portrait => (1080, 1920),
            Format::Square => (1080, 1080),
        }
    }
}

/// A video W pixels wide and H high. fframes fixes a video's size at compile time, so
/// each [`Format`] is its own type: pick it with [`Format::of`] before building the video.
pub struct OpenUiVideo<const W: usize = 1920, const H: usize = 1080> {
    pub script: script::Script,
    sounds: Vec<canvas::Sound>,
}

/// The element tree, as JSON, of a program in OpenUI Lang source: parsed and evaluated by
/// the `openui-lang` crate with the program's own `$variable` defaults. Pictures a
/// `Picture` asks for are the host's job (see the README).
pub fn json_from_openui(source: &str) -> Result<String, String> {
    let library = script::library();
    let parsed = openui_lang::Parser::new(&library.to_json_schema(), Some("Video")).parse(source);
    let evaluated = openui_lang::evaluate_program(&parsed, &Default::default(), &openui_lang::NoHost);
    let root = evaluated.root.ok_or("the program has no usable `root = Video(...)` statement")?;
    serde_json::to_string(&root).map_err(|error| error.to_string())
}

impl<const W: usize, const H: usize> OpenUiVideo<W, H> {
    /// `json` is the element tree OpenUI's parser produced for the script's `root`.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        canvas::set_size(W, H);
        let mut root: script::Root = serde_json::from_str(json)?;
        // Layered scenes need to know their neighbours for transitions.
        let captions = canvas::Captions::parse(root.props.captions.as_deref());
        let look = canvas::CaptionLook::parse(root.props.caption_style.as_ref());
        let mut props = serde_json::Map::new();
        props.insert("voiceEffects".into(), root.props.voice_effects.take().map(serde_json::Value::Array).unwrap_or_default());
        let voice_effects = canvas::parse_effects(&props, "voiceEffects");
        // The host names the file of the music it made; layers can react to it.
        let music = root.props.audio.iter().flatten().find_map(|sound| {
            (sound["typeName"] == "Music").then(|| sound["props"]["file"].as_str().map(str::to_owned)).flatten()
        });
        let scenes = &mut root.props.scenes;
        scenes.retain(Option::is_some);
        for i in 0..scenes.len() {
            let (head, tail) = scenes.split_at_mut(i + 1);
            let next = match tail.first() {
                Some(Some(script::SceneNode::Scene(next))) => Some(&*next),
                _ => None,
            };
            if let Some(script::SceneNode::Scene(scene)) = &mut head[i] {
                scene.link(i == 0, next);
                scene.set_captions(captions, &look);
                scene.set_music(music.clone());
                if let Some(effects) = &voice_effects {
                    scene.set_voice_effects(effects);
                }
            }
        }
        let mut props = serde_json::Map::new();
        props.insert("audio".into(), root.props.audio.take().map(serde_json::Value::Array).unwrap_or_default());
        Ok(Self { sounds: canvas::parse_sounds(&props, "audio"), script: root.props })
    }
}

impl<const W: usize, const H: usize> std::fmt::Debug for OpenUiVideo<W, H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenUiVideo").field("title", &self.script.title).finish()
    }
}

impl<const W: usize, const H: usize> Video for OpenUiVideo<W, H> {
    const FPS: usize = 30;
    const WIDTH: usize = W;
    const HEIGHT: usize = H;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        // The sum of the scene durations, each derived from its narration.
        Duration::Auto
    }

    fn audio(&self) -> AudioMap<'_> {
        canvas::audio_map(&self.sounds)
    }

    fn define_scenes(&self) -> Scenes<'_> {
        Scenes::from(self.script.scenes.iter().flatten().map(|scene| scene as &dyn Scene).collect::<Vec<_>>())
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        fframes::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width={W} height={H} viewBox={format!("0 0 {W} {H}")}>
                {ctx.render_scenes(&frame)}
            </svg>
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Format;

    #[test]
    fn format_of_a_script() {
        assert_eq!(Format::of(r#"{"props":{"format":"portrait"}}"#), Format::Portrait);
        assert_eq!(Format::of(r#"{"props":{"format":"square"}}"#), Format::Square);
        assert_eq!(Format::of(r#"{"props":{"format":"landscape"}}"#), Format::Landscape);
        // No format, one it does not know, or no JSON at all: landscape.
        assert_eq!(Format::of(r#"{"props":{}}"#), Format::Landscape);
        assert_eq!(Format::of(r#"{"props":{"format":"cinema"}}"#), Format::Landscape);
        assert_eq!(Format::of("not json"), Format::Landscape);
    }

    #[test]
    fn format_sizes() {
        assert_eq!(Format::Landscape.size(), (1920, 1080));
        assert_eq!(Format::Portrait.size(), (1080, 1920));
        assert_eq!(Format::Square.size(), (1080, 1080));
    }
}
