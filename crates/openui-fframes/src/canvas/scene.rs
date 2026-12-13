//! `CanvasScene`: one scene of a video, read from the script and drawn for a frame, with
//! the transition that brings it on screen. Its captions are drawn in `draw_captions`.
use super::captions::{CaptionLayer, CaptionLook, Captions, Cue, Word, estimated_cues};
use super::context::{Cx, Levels, loudness};
use super::layer::Layer;
use super::motion::Tween;
use super::paint::Paint;
use super::props::{element, items, num, string};
use super::sound::{Sound, audio_map, parse_sounds, voice_effects};
use super::svg::{at, el};
use super::text::TextStyle;
use super::{DEFAULT_FONT, Props, h, w};
use fframes::animation::Easing;
use fframes::usvgr::svgtree::NestedSvgDocument;
use fframes::{AudioMap, Effect, FFramesContext, Frame, Svgr};
use std::sync::atomic::{AtomicUsize, Ordering};

mod draw_captions;

// ---------- Scene ----------

#[derive(Debug, Clone, Copy, PartialEq)]
enum TransitionKind {
    Fade,
    FadeBlack,
    Slide(f32, f32),
    Push(f32, f32),
    Wipe(f32, f32),
    Iris,
    Zoom,
    Blur,
}

#[derive(Debug, Clone)]
struct Transition {
    kind: TransitionKind,
    tween: Tween,
}

static NEXT_SCENE: AtomicUsize = AtomicUsize::new(1);

#[derive(Debug)]
pub struct CanvasScene {
    id: usize,
    layers: Vec<Layer>,
    /// Seconds on screen, including the entrance transition.
    total: f32,
    transition: Option<Transition>,
    /// The next scene pushes this one out: (direction, seconds).
    pushed_out: Option<((f32, f32), Tween)>,
    /// The first scene of a video has nothing to overlap.
    first: bool,
    narration: Option<TextStyle>,
    /// The narration, a sentence at a time, with when each is spoken (scene seconds).
    cues: Vec<Cue>,
    captions: Captions,
    look: CaptionLook,
    /// The fframes caption component, for the modes it draws.
    track: Option<CaptionLayer>,
    /// The video's music file, so layers can react to it.
    music: Option<String>,
    sounds: Vec<Sound>,
}

impl<'de> serde::Deserialize<'de> for CanvasScene {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let props = Props::deserialize(deserializer)?;
        Ok(CanvasScene::parse(&props))
    }
}

impl CanvasScene {
    fn parse(p: &Props) -> CanvasScene {
        let transition = p.get("transition").and_then(element).and_then(|(_, t)| {
            let kind = match string(t, "kind").as_deref()? {
                "fade" => TransitionKind::Fade,
                "fade-black" => TransitionKind::FadeBlack,
                "slide-left" => TransitionKind::Slide(1.0, 0.0),
                "slide-right" => TransitionKind::Slide(-1.0, 0.0),
                "slide-up" => TransitionKind::Slide(0.0, 1.0),
                "slide-down" => TransitionKind::Slide(0.0, -1.0),
                "push-left" => TransitionKind::Push(1.0, 0.0),
                "push-right" => TransitionKind::Push(-1.0, 0.0),
                "push-up" => TransitionKind::Push(0.0, 1.0),
                "push-down" => TransitionKind::Push(0.0, -1.0),
                "wipe-left" => TransitionKind::Wipe(-1.0, 0.0),
                "wipe-right" => TransitionKind::Wipe(1.0, 0.0),
                "wipe-up" => TransitionKind::Wipe(0.0, -1.0),
                "wipe-down" => TransitionKind::Wipe(0.0, 1.0),
                "iris" => TransitionKind::Iris,
                "zoom" => TransitionKind::Zoom,
                "blur" => TransitionKind::Blur,
                _ => return None,
            };
            let seconds = num(t, "seconds").unwrap_or(0.8).clamp(0.1, 4.0);
            Some((kind, seconds))
        });
        let narration_text = string(p, "narration").unwrap_or_default();
        let mut sounds = parse_sounds(p, "audio");
        let entrance = transition.map_or(0.0, |(_, seconds)| seconds);
        // The host adds `voice` (a spoken narration file) and how long it runs; without a
        // host, a recording of these words in the media folder is used.
        let spoken_by = if p.contains_key("voice") { Some(p) } else { crate::three::recorded_narration(&narration_text) };
        let voice_seconds = spoken_by.and_then(|voice| num(voice, "voiceSeconds"));
        if let Some(file) = spoken_by.and_then(|voice| string(voice, "voice")) {
            sounds.push(Sound { file, start: entrance * 0.6, volume: 1.0, fade_in: 0.0, fade_out: 0.0, offset: 0.0, duck: None, voice: true, pan: 0.0, rate: 1.0, effects: voice_effects() });
        }
        let voice_start = entrance * 0.6;
        let mut cues: Vec<Cue> = spoken_by
            .into_iter()
            .flat_map(|voice| items(voice, "voiceCues"))
            .filter_map(|cue| {
                let cue = cue.as_object()?;
                let words = items(cue, "words")
                    .filter_map(|word| {
                        let word = word.as_object()?;
                        Some(Word { text: string(word, "text")?, start: num(word, "start")? + voice_start, end: num(word, "end")? + voice_start })
                    })
                    .collect();
                Some(Cue::new(string(cue, "text")?, num(cue, "start")? + voice_start, num(cue, "end")? + voice_start, words))
            })
            .collect();
        if cues.is_empty() || voice_seconds.is_none() {
            cues = estimated_cues(&narration_text, voice_start + 0.3);
        }
        // A scene never ends before its narration does, whatever duration the script gives.
        let spoken = cues.last().map_or(0.0, |cue| cue.end + 0.9);
        // A duration of 0 means "not given": arguments are positional, so a script that sets a
        // transition has to write something here.
        let total = num(p, "duration")
            .filter(|seconds| *seconds > 0.0)
            .unwrap_or(if cues.is_empty() { 5.0 } else { 0.0 })
            .max(spoken)
            .clamp(0.5, 120.0);
        let transition = transition.map(|(kind, seconds)| Transition {
            kind,
            tween: Tween::new(0.0, seconds.min(total * 0.5), &Easing::EaseInOut),
        });
        let caption = TextStyle {
            x: w() / 2.0,
            y: 0.0,
            size: 44.0,
            paint: Paint::Color("#ffffff".into()),
            anchor: "middle",
            family: DEFAULT_FONT.into(),
            weight: 600,
            italic: false,
            letter_spacing: None,
        };
        CanvasScene {
            id: NEXT_SCENE.fetch_add(1, Ordering::Relaxed),
            layers: items(p, "layers").filter_map(Layer::parse).collect(),
            total,
            transition,
            pushed_out: None,
            first: false,
            narration: (!cues.is_empty()).then_some(caption),
            cues,
            captions: Captions::default(),
            look: CaptionLook::default(),
            track: None,
            music: None,
            sounds,
        }
    }

    /// Scenes are read one by one; this tells each what its neighbours need from it.
    pub fn link(&mut self, first: bool, next: Option<&CanvasScene>) {
        self.first = first;
        self.pushed_out = next.and_then(|next| match next.transition.as_ref()? {
            Transition { kind: TransitionKind::Push(dx, dy), tween } => Some(((*dx, *dy), tween.clone())),
            _ => None,
        });
    }

    /// The video's music, if the host made any: layers can pulse with it.
    pub fn set_music(&mut self, file: Option<String>) {
        self.music = file;
    }

    /// Replaces the effects narration gets by default.
    pub fn set_voice_effects(&mut self, effects: &[Effect]) {
        for sound in self.sounds.iter_mut().filter(|sound| sound.voice) {
            sound.effects = effects.to_vec();
        }
    }

    /// Seconds this scene overlaps the one before it.
    pub fn overlap(&self) -> f32 {
        match (&self.transition, self.first) {
            (Some(transition), false) => transition.tween.runtime.get_duration(),
            _ => 0.0,
        }
    }

    /// Seconds this scene adds to the video's length.
    pub fn seconds(&self) -> f32 {
        self.total - self.overlap()
    }

    pub fn audio(&self) -> AudioMap<'_> {
        audio_map(&self.sounds)
    }

    pub fn render<'a>(&'a self, mut frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        // The frame of each sound that is playing now, and how loud it is.
        let fps = frame.fps.max(1) as f32;
        let voice = self.sounds.iter().find(|sound| sound.voice).and_then(|sound| {
            let audio = ctx.get_audio(&sound.file)?;
            (t >= sound.start).then_some((audio, ((t - sound.start) * fps) as usize))
        });
        let music = self.music.as_ref().and_then(|file| Some((ctx.get_audio(file)?, frame.global_index)));
        let levels = Levels { voice: loudness(voice, frame.fps), music: loudness(music, frame.fps) };
        // While a scene fades, blurs or zooms in it is drawn apart from what is under it, and
        // a glass panel would read the outgoing scene: glass comes in once the scene has arrived.
        let arrival = match &self.transition {
            Some(transition) if matches!(transition.kind, TransitionKind::Fade | TransitionKind::FadeBlack | TransitionKind::Zoom | TransitionKind::Blur) => {
                let p = ((t - transition.tween.runtime.get_duration()) / 0.4).clamp(0.0, 1.0);
                p * p * (3.0 - 2.0 * p)
            }
            _ => 1.0,
        };
        let mut cx = Cx { frame: &mut frame, ctx, t, total: self.total, defs: vec![], scene: self.id, ids: 0, levels, voice, music, arrival };
        // An opaque base, so a scene fading in covers the one underneath it.
        let mut content = vec![el("rect", vec![at("width", w()), at("height", h()), at("fill", "#000000")], vec![])];
        for layer in &self.layers {
            content.push(layer.render(&mut cx));
        }
        content.extend(self.caption(&mut cx));
        content.extend(self.track_caption(&mut cx));

        let mut attrs = vec![];
        let mut before = vec![];
        let mut offset = (0.0, 0.0);
        if let Some(transition) = self.transition.as_ref().filter(|transition| t < transition.tween.runtime.get_duration()) {
            let p = transition.tween.progress(t).clamp(0.0, 1.0);
            match transition.kind {
                TransitionKind::Fade => attrs.push(at("opacity", p)),
                TransitionKind::FadeBlack => {
                    before.push(el("rect", vec![at("width", w()), at("height", h()), at("fill", "#000000"), at("opacity", (p * 2.0).min(1.0))], vec![]));
                    attrs.push(at("opacity", (p * 2.0 - 1.0).max(0.0)));
                }
                TransitionKind::Slide(dx, dy) | TransitionKind::Push(dx, dy) => offset = (dx * w() * (1.0 - p), dy * h() * (1.0 - p)),
                TransitionKind::Wipe(dx, dy) => {
                    let id = cx.id();
                    let (wide, high) = (if dx != 0.0 { w() * p } else { w() }, if dy != 0.0 { h() * p } else { h() });
                    let (x, y) = (if dx < 0.0 { w() - wide } else { 0.0 }, if dy < 0.0 { h() - high } else { 0.0 });
                    cx.defs.push(el("clipPath", vec![at("id", id.clone())], vec![el("rect", vec![at("x", x), at("y", y), at("width", wide), at("height", high)], vec![])]));
                    attrs.push(at("clip-path", format!("url(#{id})")));
                }
                TransitionKind::Iris => {
                    let id = cx.id();
                    let radius = (w() * w() + h() * h()).sqrt() / 2.0 * p;
                    cx.defs.push(el("clipPath", vec![at("id", id.clone())], vec![el("circle", vec![at("cx", w() / 2.0), at("cy", h() / 2.0), at("r", radius)], vec![])]));
                    attrs.push(at("clip-path", format!("url(#{id})")));
                }
                TransitionKind::Zoom => {
                    let scale = 1.25 - 0.25 * p;
                    attrs.push(at("opacity", p));
                    attrs.push(at("transform", format!("translate({} {}) scale({scale}) translate({} {})", w() / 2.0, h() / 2.0, -w() / 2.0, -h() / 2.0)));
                }
                TransitionKind::Blur => {
                    let id = cx.id();
                    cx.defs.push(el(
                        "filter",
                        vec![at("id", id.clone()), at("x", "-5%"), at("y", "-5%"), at("width", "110%"), at("height", "110%")],
                        vec![el("feGaussianBlur", vec![at("stdDeviation", 40.0 * (1.0 - p))], vec![])],
                    ));
                    attrs.push(at("opacity", p));
                    attrs.push(at("filter", format!("url(#{id})")));
                }
            }
        }
        if let Some(((dx, dy), tween)) = &self.pushed_out {
            let p = tween.progress(t - (self.total - tween.runtime.get_duration())).clamp(0.0, 1.0);
            offset = (offset.0 - dx * w() * p, offset.1 - dy * h() * p);
        }
        if offset != (0.0, 0.0) {
            attrs.push(at("transform", format!("translate({} {})", offset.0, offset.1)));
        }
        let defs = std::mem::take(&mut cx.defs);
        let mut nodes = vec![el("defs", vec![], defs)];
        nodes.extend(before);
        nodes.push(el("g", attrs, content));
        Svgr { svg_tree: NestedSvgDocument::from_nodes(nodes) }
    }
}
