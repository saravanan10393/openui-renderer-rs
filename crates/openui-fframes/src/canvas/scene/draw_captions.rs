//! How a scene shows its narration: setting the caption mode up, and drawing subtitles,
//! kinetic words and the modes fframes' caption component draws.
use super::CanvasScene;
use crate::canvas::captions::{CaptionLayer, CaptionLook, Captions, Cue};
use crate::canvas::context::Cx;
use crate::canvas::paint::Paint;
use crate::canvas::svg::{at, el, text_node};
use crate::canvas::text::TextStyle;
use crate::canvas::{DEFAULT_FONT, Node, h, w};
use fframes::BreakLinesOpts;
use fframes::captions::{CaptionMode, CaptionRect, CaptionTrack};
use serde_json::Value;

impl CanvasScene {
    /// How the whole video shows its narration.
    pub fn set_captions(&mut self, captions: Captions, look: &CaptionLook) {
        self.captions = captions;
        self.look = look.clone();
        if let Some(style) = &mut self.narration {
            if let Some(font) = &look.font {
                style.family = font.clone();
            }
            if let Some(weight) = look.weight {
                style.weight = weight;
            }
            if let (Some(size), Captions::Subtitle) = (look.size, captions) {
                style.size = size;
            }
        }
        let mode = match captions {
            Captions::Karaoke => CaptionMode::Karaoke,
            Captions::Word => CaptionMode::Word,
            Captions::Reveal => CaptionMode::Reveal,
            Captions::Highlight => CaptionMode::Highlight,
            _ => return,
        };
        let cues: Vec<Value> = self
            .cues
            .iter()
            .filter(|cue| !cue.words.is_empty())
            .map(|cue| {
                // A cue is on screen until the next one starts, so it does not blink between sentences.
                // The caption track wants every word to have some length and none to overlap the next.
                let mut at = cue.words[0].start;
                let words: Vec<Value> = cue
                    .words
                    .iter()
                    .enumerate()
                    .map(|(i, word)| {
                        let start = word.start.max(at);
                        let limit = cue.words.get(i + 1).map_or(f32::MAX, |next| next.start.max(start + 0.02));
                        let end = word.end.clamp(start + 0.02, limit);
                        at = end;
                        serde_json::json!({ "text": word.text, "start": start, "end": end })
                    })
                    .collect();
                serde_json::json!({ "start": cue.words[0].start, "end": cue.end.max(cue.words[cue.words.len() - 1].end) + 0.35, "words": words })
            })
            .collect();
        let track = match CaptionTrack::parse(&serde_json::json!({ "cues": cues }).to_string()) {
            Ok(track) => track,
            Err(error) => {
                eprintln!("Captions fall back to subtitles: {error}");
                self.captions = Captions::Subtitle;
                return;
            }
        };
        let portrait = h() > w();
        let size = look.size.unwrap_or(if mode == CaptionMode::Word { 110.0 } else if portrait { 64.0 } else { 54.0 });
        let high = if portrait { h() * 0.2 } else { 200.0 };
        // `y` is where the block's middle sits.
        let top = match look.y {
            Some(y) => (h() * y - high / 2.0).clamp(0.0, h() - high),
            None if portrait => h() * 0.68,
            None => h() - 250.0,
        };
        let bounds = CaptionRect::new(f64::from(w() * 0.1), f64::from(top), f64::from(w() * 0.8), f64::from(high));
        let mut drawn = fframes::captions::Captions::new(track, bounds)
            .font(look.font.clone().unwrap_or_else(|| DEFAULT_FONT.into()), size as usize)
            .font_weight(look.weight.unwrap_or(700))
            .mode(mode)
            .active_fill(look.active.clone().unwrap_or_else(|| "#ffd84a".into()))
            .spoken_fill(look.color.clone().unwrap_or_else(|| "#ffffff".into()))
            .upcoming_fill(look.upcoming.clone().unwrap_or_else(|| "#c9ced6".into()))
            .outline(look.outline.clone().unwrap_or_else(|| "#000000".into()), f64::from(look.outline_width.unwrap_or(6.0)));
        if let Some(fill) = &look.background {
            drawn = drawn.active_background(fill.clone(), 10.0);
        }
        if let Some(fill) = &look.underline {
            drawn = drawn.underline(fill.clone(), 5.0);
        }
        self.track = Some(CaptionLayer(drawn));
    }

    /// The sentence being spoken, as a subtitle over a soft dark band. Words light up as
    /// the voice reaches them: a sentence's start and end are exact, and inside it each
    /// word's moment is estimated from its length.
    pub(super) fn caption<'a>(&'a self, cx: &mut Cx<'_, 'a, '_>) -> Vec<Node<'a>> {
        let Some(style) = &self.narration else { return vec![] };
        let Some(cue) = self.cues.iter().rev().find(|cue| cue.start - 0.25 <= cx.t).or(self.cues.first()) else { return vec![] };
        if cx.t > cue.end + 1.2 && self.cues.last().is_some_and(|last| std::ptr::eq(last, cue)) {
            return vec![];
        }
        match self.captions {
            Captions::Subtitle => {}
            Captions::Kinetic => return self.kinetic(cue, style, cx.t),
            Captions::None => return vec![],
            // Drawn by fframes' caption component, in `render`.
            Captions::Karaoke | Captions::Word | Captions::Reveal | Captions::Highlight => return vec![],
        }
        let opts = BreakLinesOpts::<usize, usize> { font: style.query(), width: 1500, ..Default::default() };
        let lines: Vec<Vec<String>> = match cx.frame.text_break_lines_structure(cx.ctx, &cue.text, opts) {
            Some(structure) if !structure.lines.is_empty() => structure.lines.into_iter().map(|line| line.words).collect(),
            _ => vec![cue.text.split_whitespace().map(str::to_owned).collect()],
        };
        // Words said so far, by their own times.
        let said = cue.words.iter().filter(|word| word.start <= cx.t).count();

        let line_height = style.size * 1.3;
        let last = self.look.y.map_or(h() - 70.0, |y| h() * y);
        let first = last - line_height * (lines.len() as f32 - 1.0);
        let said_fill = self.look.color.clone().unwrap_or_else(|| "#ffffff".into());
        let coming_fill = self.look.upcoming.clone();
        let band = first - 150.0;
        let shade = Paint::Linear { colors: vec!["rgba(0,0,0,0)".into(), "rgba(0,0,0,0.72)".into()], angle: 90.0 }.reference(cx);
        let shadow = cx.id();
        cx.defs.push(el(
            "filter",
            vec![at("id", shadow.clone()), at("x", "-10%"), at("y", "-30%"), at("width", "120%"), at("height", "160%")],
            vec![el("feDropShadow", vec![at("dx", 0.0), at("dy", 2.0), at("stdDeviation", 5.0), at("flood-color", "#000000"), at("flood-opacity", 0.8)], vec![])],
        ));
        let mut passed = 0;
        let mut rows = vec![];
        for (i, words) in lines.into_iter().enumerate() {
            let mut spoken = vec![];
            let mut coming = vec![];
            for word in words {
                if passed < said { spoken.push(word) } else { coming.push(word) }
                passed += 1;
            }
            let mut spans = vec![];
            if !spoken.is_empty() {
                let gap = if coming.is_empty() { "" } else { " " };
                spans.push(el("tspan", vec![at("fill", said_fill.clone())], vec![text_node(format!("{}{gap}", spoken.join(" ")))]));
            }
            if !coming.is_empty() {
                let attrs = match &coming_fill {
                    Some(fill) => vec![at("fill", fill.clone())],
                    None => vec![at("fill", said_fill.clone()), at("fill-opacity", 0.5)],
                };
                spans.push(el("tspan", attrs, vec![text_node(coming.join(" "))]));
            }
            rows.push(el(
                "text",
                vec![
                    at("x", (w() / 2.0).to_string()),
                    at("y", (first + line_height * i as f32).to_string()),
                    at("text-anchor", "middle"),
                    at("font-family", style.family.clone()),
                    at("font-weight", style.weight as f32),
                    at("font-size", style.size),
                    at("xml:space", "preserve"),
                ],
                spans,
            ));
        }
        let appear = ((cx.t - (cue.start - 0.25)) / 0.25).clamp(0.0, 1.0);
        vec![el(
            "g",
            vec![at("opacity", appear)],
            vec![
                el("rect", vec![at("x", 0.0), at("y", band), at("width", w()), at("height", h() - band), at("fill", shade), at("opacity", if self.look.band == Some(false) || self.look.y.is_some() { 0.0 } else { 1.0 })], vec![]),
                el("g", vec![at("filter", format!("url(#{shadow})"))], rows),
            ],
        )]
    }

    /// The modes fframes' caption component draws: karaoke, word, reveal, highlight.
    pub(super) fn track_caption<'a>(&'a self, cx: &mut Cx<'_, 'a, '_>) -> Vec<Node<'a>> {
        let Some(track) = &self.track else { return vec![] };
        track.0.render_at(f64::from(cx.t), cx.frame, cx.ctx).svg_tree.nodes
    }

    /// A few large words at a time, low on the screen. A word appears when the voice
    /// reaches it and is highlighted while it is the newest.
    fn kinetic<'a>(&'a self, cue: &Cue, style: &TextStyle, t: f32) -> Vec<Node<'a>> {
        if t < cue.start || t > cue.end + 0.5 {
            return vec![];
        }
        let words: Vec<&str> = cue.words.iter().map(|word| word.text.as_str()).collect();

        // Groups of words that fit on one line.
        let portrait = h() > w();
        let size = self.look.size.unwrap_or(if portrait { 92.0 } else { 88.0 });
        let fits = (w() * 0.84 / (size * 0.56)) as usize;
        let mut groups: Vec<(usize, usize)> = vec![]; // word ranges
        let (mut from, mut letters) = (0, 0);
        for (i, word) in words.iter().enumerate() {
            let length = word.chars().count() + 1;
            if i > from && (letters + length > fits || i - from == 4) {
                groups.push((from, i));
                (from, letters) = (i, 0);
            }
            letters += length;
        }
        groups.push((from, words.len()));

        // The group that holds the word being said.
        let newest = cue.words.iter().rposition(|word| word.start <= t).unwrap_or(0);
        let Some(&(from, to)) = groups.iter().find(|(from, to)| (*from..*to).contains(&newest)) else { return vec![] };

        let spans = (from..to)
            .map(|i| {
                let gap = if i + 1 < to { " " } else { "" };
                let mut attrs = match i.cmp(&newest) {
                    std::cmp::Ordering::Less => vec![at("fill", self.look.color.clone().unwrap_or_else(|| "#ffffff".into()))],
                    std::cmp::Ordering::Equal => vec![at("fill", self.look.active.clone().unwrap_or_else(|| "#ffd84a".into()))],
                    std::cmp::Ordering::Greater => vec![at("fill-opacity", 0.0), at("stroke-opacity", 0.0)],
                };
                attrs.push(at("xml:space", "preserve"));
                el("tspan", attrs, vec![text_node(format!("{}{gap}", words[i]))])
            })
            .collect();
        // Each group lands with a small pop.
        let since = t - cue.words[from].start;
        let pop = 0.9 + 0.1 * (since / 0.14).clamp(0.0, 1.0);
        let (x, y) = (w() / 2.0, h() * self.look.y.unwrap_or(if portrait { 0.74 } else { 0.84 }));
        vec![el(
            "text",
            vec![
                at("transform", format!("translate({x} {y}) scale({pop})")),
                at("text-anchor", "middle"),
                at("font-family", style.family.clone()),
                at("font-weight", f32::from(self.look.weight.unwrap_or(800))),
                at("font-size", size),
                at("stroke", self.look.outline.clone().unwrap_or_else(|| "#000000".into())),
                at("stroke-width", self.look.outline_width.unwrap_or(12.0)),
                at("stroke-linejoin", "round"),
                at("paint-order", "stroke"),
            ],
            spans,
        )]
    }
}
