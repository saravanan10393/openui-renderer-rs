//! Captions: the modes and look a video can ask for, and the cues (sentences and words
//! with their times) they are drawn from.
use super::props::{element, num, string};
use serde_json::Value;

/// How narration is shown on screen.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Captions {
    /// The sentence being spoken along the bottom over a soft band, words lighting up as
    /// they are said.
    #[default]
    Subtitle,
    /// A few large words at a time, each appearing as it is said.
    Kinetic,
    /// The sentence, with the word being said filling with colour from left to right.
    Karaoke,
    /// One word at a time.
    Word,
    /// The sentence builds up word by word.
    Reveal,
    /// The sentence with the word being said highlighted, outlined, with no band.
    Highlight,
    None,
}

impl Captions {
    pub fn parse(name: Option<&str>) -> Captions {
        match name {
            Some("kinetic") => Captions::Kinetic,
            Some("karaoke") => Captions::Karaoke,
            Some("word") => Captions::Word,
            Some("reveal") => Captions::Reveal,
            Some("highlight") => Captions::Highlight,
            Some("none") => Captions::None,
            _ => Captions::Subtitle,
        }
    }
}

/// How captions look, in every mode. What is left out keeps the mode's usual look.
#[derive(Debug, Clone, Default)]
pub struct CaptionLook {
    pub(super) font: Option<String>,
    pub(super) size: Option<f32>,
    pub(super) weight: Option<u16>,
    /// Words already said.
    pub(super) color: Option<String>,
    /// The word being said.
    pub(super) active: Option<String>,
    /// Words still to come.
    pub(super) upcoming: Option<String>,
    pub(super) outline: Option<String>,
    pub(super) outline_width: Option<f32>,
    /// A box behind the word being said.
    pub(super) background: Option<String>,
    pub(super) underline: Option<String>,
    /// Where the captions sit: 0 is the top of the frame, 1 the bottom.
    pub(super) y: Option<f32>,
    /// The soft dark band behind subtitles.
    pub(super) band: Option<bool>,
}

impl CaptionLook {
    pub fn parse(value: Option<&Value>) -> CaptionLook {
        let Some((_, p)) = value.and_then(element) else { return CaptionLook::default() };
        CaptionLook {
            font: string(p, "font"),
            size: num(p, "size").map(|size| size.clamp(16.0, 240.0)),
            weight: num(p, "weight").map(|weight| weight.clamp(100.0, 900.0) as u16),
            color: string(p, "color"),
            active: string(p, "activeColor"),
            upcoming: string(p, "upcomingColor"),
            outline: string(p, "outline"),
            outline_width: num(p, "outlineWidth"),
            background: string(p, "background"),
            underline: string(p, "underline"),
            y: num(p, "y").map(|y| y.clamp(0.05, 0.98)),
            band: p.get("band").and_then(Value::as_bool),
        }
    }
}

/// `fframes::captions::Captions` has no `Debug`, which `Scene` requires of everything it holds.
pub(super) struct CaptionLayer(pub(super) fframes::captions::Captions);

impl std::fmt::Debug for CaptionLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Captions")
    }
}

#[derive(Debug, Clone)]
pub(super) struct Word {
    pub(super) text: String,
    pub(super) start: f32,
    pub(super) end: f32,
}

#[derive(Debug)]
pub(super) struct Cue {
    pub(super) text: String,
    pub(super) start: f32,
    pub(super) end: f32,
    /// Every word with when it is said. Recorded narration gives real times; otherwise
    /// they are estimated from the length of each word.
    pub(super) words: Vec<Word>,
}

impl Cue {
    pub(super) fn new(text: String, start: f32, end: f32, words: Vec<Word>) -> Cue {
        let words = if words.is_empty() { estimated_words(&text, start, end) } else { words };
        Cue { text, start, end, words }
    }
}

/// A word takes time in proportion to its letters, plus a little for the pause after it.
fn estimated_words(text: &str, start: f32, end: f32) -> Vec<Word> {
    let weight = |word: &str| word.chars().count() as f32 + 1.5;
    let total: f32 = text.split_whitespace().map(weight).sum();
    let mut at = start;
    text.split_whitespace()
        .map(|word| {
            let seconds = weight(word) / total.max(1.0) * (end - start);
            at += seconds;
            Word { text: word.to_owned(), start: at - seconds, end: at }
        })
        .collect()
}

/// Cues for narration that has no recorded voice: sentences at a reading pace.
pub(super) fn estimated_cues(text: &str, start: f32) -> Vec<Cue> {
    let mut cues = vec![];
    let mut at = start;
    let mut sentence = String::new();
    let mut push = |sentence: &mut String, at: &mut f32| {
        let text = sentence.trim().to_owned();
        sentence.clear();
        if !text.is_empty() {
            let seconds = text.split_whitespace().count() as f32 / 2.6 + 0.3;
            cues.push(Cue::new(text, *at, *at + seconds, vec![]));
            *at += seconds;
        }
    };
    for c in text.chars() {
        sentence.push(c);
        if matches!(c, '.' | '!' | '?' | '…') {
            push(&mut sentence, &mut at);
        }
    }
    push(&mut sentence, &mut at);
    cues
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn caption_modes_by_name() {
        assert_eq!(Captions::parse(Some("kinetic")), Captions::Kinetic);
        assert_eq!(Captions::parse(Some("karaoke")), Captions::Karaoke);
        assert_eq!(Captions::parse(Some("word")), Captions::Word);
        assert_eq!(Captions::parse(Some("reveal")), Captions::Reveal);
        assert_eq!(Captions::parse(Some("highlight")), Captions::Highlight);
        assert_eq!(Captions::parse(Some("none")), Captions::None);
        assert_eq!(Captions::parse(Some("subtitle")), Captions::Subtitle);
        // Anything else, or nothing, is the default.
        assert_eq!(Captions::parse(Some("Kinetic")), Captions::Subtitle);
        assert_eq!(Captions::parse(None), Captions::Subtitle);
        assert_eq!(Captions::default(), Captions::Subtitle);
    }

    #[test]
    fn caption_look_clamps_what_it_reads() {
        let style = json!({ "typeName": "CaptionStyle", "props": { "font": "Inter", "size": 500, "weight": 50, "y": 2, "band": false, "activeColor": "#ff0000" } });
        let look = CaptionLook::parse(Some(&style));
        assert_eq!(look.font.as_deref(), Some("Inter"));
        assert_eq!(look.size, Some(240.0));
        assert_eq!(look.weight, Some(100));
        assert_eq!(look.y, Some(0.98));
        assert_eq!(look.band, Some(false));
        assert_eq!(look.active.as_deref(), Some("#ff0000"));
        assert_eq!(look.color, None);

        let nothing = CaptionLook::parse(None);
        assert!(nothing.font.is_none() && nothing.size.is_none() && nothing.weight.is_none() && nothing.y.is_none() && nothing.band.is_none());
    }

    #[test]
    fn words_share_a_cue_by_their_length() {
        // "hi" weighs 2 + 1.5 and "there" 5 + 1.5, so they take 0.35 and 0.65 of the two seconds.
        let words = estimated_words("hi there", 0.0, 2.0);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "hi");
        assert!(close(words[0].start, 0.0) && close(words[0].end, 0.7));
        assert_eq!(words[1].text, "there");
        assert!(close(words[1].start, 0.7) && close(words[1].end, 2.0));
        assert!(estimated_words("   ", 0.0, 2.0).is_empty());
    }

    #[test]
    fn a_cue_without_words_gets_estimated_ones() {
        let cue = Cue::new("one two three".into(), 1.0, 4.0, vec![]);
        assert_eq!(cue.words.len(), 3);
        assert!(close(cue.words[0].start, 1.0) && close(cue.words[2].end, 4.0));

        let given = vec![Word { text: "one".into(), start: 1.5, end: 2.0 }];
        let cue = Cue::new("one two three".into(), 1.0, 4.0, given);
        assert_eq!(cue.words.len(), 1);
        assert_eq!(cue.words[0].start, 1.5);
    }

    #[test]
    fn narration_is_cut_into_sentences_at_a_reading_pace() {
        let cues = estimated_cues("Hello there. How are you? Fine", 1.0);
        assert_eq!(cues.iter().map(|cue| cue.text.as_str()).collect::<Vec<_>>(), ["Hello there.", "How are you?", "Fine"]);
        // 2.6 words a second and 0.3 s more, one sentence straight after the other.
        assert!(close(cues[0].start, 1.0) && close(cues[0].end, 1.0 + 2.0 / 2.6 + 0.3));
        assert!(close(cues[1].start, cues[0].end) && close(cues[1].end, cues[0].end + 3.0 / 2.6 + 0.3));
        assert!(close(cues[2].start, cues[1].end) && close(cues[2].end, cues[1].end + 1.0 / 2.6 + 0.3));
        assert_eq!(cues[1].words.len(), 3);
        assert!(estimated_cues("  ", 0.0).is_empty());
    }
}
