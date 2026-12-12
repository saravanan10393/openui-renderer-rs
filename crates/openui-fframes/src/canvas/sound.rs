//! Sound: the tracks a script plays, their audio effects and ducking, and the audio map
//! fframes mixes.
use super::Props;
use super::props::{element, items, num, string};
use fframes::{AudioMap, AudioTimestamp, AudioTrack, Compressor, Ducking, Effect};
use serde_json::Value;

#[derive(Debug)]
pub struct Sound {
    pub(super) file: String,
    pub(super) start: f32,
    pub(super) volume: f32,
    pub(super) fade_in: f32,
    pub(super) fade_out: f32,
    pub(super) offset: f32,
    pub(super) duck: Option<Ducking>,
    pub(super) voice: bool,
    /// -1 left, 1 right.
    pub(super) pan: f32,
    /// Playback speed; pitch follows.
    pub(super) rate: f32,
    pub(super) effects: Vec<Effect>,
}

/// What narration gets unless the script says otherwise: rumble removed, peaks evened
/// out, and brought to the loudness speech is usually published at.
pub(super) fn voice_effects() -> Vec<Effect> {
    vec![
        Effect::Highpass { hz: 80.0, q: 0.707 },
        Effect::Compress(Compressor { threshold_db: -20.0, ratio: 3.0, makeup_db: 2.0, ..Default::default() }),
        Effect::NormalizeLufs { lufs: -16.0 },
    ]
}

/// `true` for the usual lowering under narration, or a `Duck` with its own depth and timing.
fn parse_duck(value: Option<&Value>) -> Option<Ducking> {
    match value? {
        Value::Bool(true) => Some(Ducking::default()),
        other => {
            let (name, p) = element(other)?;
            let usual = Ducking::default();
            (name == "Duck").then(|| Ducking {
                depth_db: -num(p, "depth").unwrap_or(-usual.depth_db).abs().min(60.0),
                attack: num(p, "attack").unwrap_or(usual.attack).max(0.0),
                hold: num(p, "hold").unwrap_or(usual.hold).max(0.0),
                release: num(p, "release").unwrap_or(usual.release).max(0.0),
                ..usual
            })
        }
    }
}

pub fn parse_effects(props: &Props, key: &str) -> Option<Vec<Effect>> {
    props.get(key)?.as_array()?;
    Some(
        items(props, key)
            .filter_map(|value| {
                let (name, p) = element(value)?;
                let n = |key: &str, default: f32| num(p, key).unwrap_or(default);
                Some(match name {
                    "Normalize" => Effect::NormalizeLufs { lufs: n("lufs", -16.0).clamp(-40.0, -6.0) },
                    "Highpass" => Effect::Highpass { hz: n("hz", 80.0).max(10.0), q: n("q", 0.707) },
                    "Lowpass" => Effect::Lowpass { hz: n("hz", 8000.0).max(10.0), q: n("q", 0.707) },
                    "LowShelf" => Effect::LowShelf { hz: n("hz", 200.0).max(10.0), db: n("db", 0.0).clamp(-24.0, 24.0) },
                    "HighShelf" => Effect::HighShelf { hz: n("hz", 6000.0).max(10.0), db: n("db", 0.0).clamp(-24.0, 24.0) },
                    "Peak" => Effect::Peak { hz: n("hz", 1000.0).max(10.0), db: n("db", 0.0).clamp(-24.0, 24.0), q: n("q", 1.0).max(0.1) },
                    "Compress" => Effect::Compress(Compressor {
                        threshold_db: n("threshold", -18.0),
                        ratio: n("ratio", 3.0).max(1.0),
                        attack: n("attack", 0.01).max(0.0005),
                        release: n("release", 0.15).max(0.005),
                        knee_db: n("knee", 6.0).max(0.0),
                        makeup_db: n("makeup", 0.0).clamp(-24.0, 24.0),
                    }),
                    "Width" => Effect::Width { width: n("width", 1.0).clamp(0.0, 3.0) },
                    _ => return None,
                })
            })
            .collect(),
    )
}

fn parse_sound(value: &Value) -> Option<Sound> {
    let (kind, p) = element(value)?;
    if kind == "Music" {
        // The host makes the track, as long as the video, and names its file.
        return Some(Sound {
            file: string(p, "file")?,
            start: 0.0,
            volume: num(p, "volume").unwrap_or(0.15).clamp(0.0, 1.0),
            fade_in: 0.0,
            fade_out: 0.0,
            offset: 0.0,
            duck: Some(parse_duck(p.get("duck")).unwrap_or_default()),
            voice: false,
            pan: 0.0,
            rate: 1.0,
            // The same loudness for every mood, so `volume` means the same thing.
            effects: parse_effects(p, "effects").unwrap_or_else(|| vec![Effect::NormalizeLufs { lufs: -16.0 }]),
        });
    }
    Some(Sound {
        file: string(p, "file")?,
        start: num(p, "start").unwrap_or(0.0).max(0.0),
        volume: num(p, "volume").unwrap_or(1.0).clamp(0.0, 4.0),
        fade_in: num(p, "fadeIn").unwrap_or(0.0).max(0.0),
        fade_out: num(p, "fadeOut").unwrap_or(0.0).max(0.0),
        offset: num(p, "offset").unwrap_or(0.0).max(0.0),
        duck: parse_duck(p.get("duck")),
        voice: false,
        pan: num(p, "pan").unwrap_or(0.0).clamp(-1.0, 1.0),
        rate: num(p, "rate").unwrap_or(1.0).clamp(0.25, 4.0),
        effects: parse_effects(p, "effects").unwrap_or_default(),
    })
}

pub fn parse_sounds(props: &Props, key: &str) -> Vec<Sound> {
    items(props, key).filter_map(parse_sound).collect()
}

pub fn audio_map(sounds: &[Sound]) -> AudioMap<'_> {
    if sounds.is_empty() {
        return AudioMap::none();
    }
    AudioMap::from(
        sounds
            .iter()
            .map(|sound| {
                let mut track = AudioTrack::new(&sound.file, AudioTimestamp::Second(sound.start)..AudioTimestamp::Eof).volume(sound.volume);
                if sound.fade_in > 0.0 {
                    track = track.fade_in(sound.fade_in);
                }
                if sound.fade_out > 0.0 {
                    track = track.fade_out(sound.fade_out);
                }
                if sound.offset > 0.0 {
                    track = track.offset(sound.offset);
                }
                if sound.voice {
                    track = track.voice();
                }
                if let Some(ducking) = sound.duck {
                    track = track.duck(ducking);
                }
                if sound.pan != 0.0 {
                    track = track.pan(sound.pan);
                }
                if sound.rate != 1.0 {
                    track = track.rate(sound.rate);
                }
                for effect in &sound.effects {
                    track = track.effect(*effect);
                }
                track
            })
            .collect::<Vec<_>>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn props(value: Value) -> Props {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn effects_are_read_only_from_a_list() {
        assert!(parse_effects(&props(json!({})), "effects").is_none());
        assert!(parse_effects(&props(json!({ "effects": "loud" })), "effects").is_none());
        assert!(parse_effects(&props(json!({ "effects": [] })), "effects").is_some_and(|effects| effects.is_empty()));
    }

    #[test]
    fn effects_keep_their_order_and_stay_in_range() {
        let p = props(json!({ "effects": [
            { "typeName": "Highpass", "props": { "hz": 5 } },
            { "typeName": "Reverb", "props": {} },
            { "typeName": "Normalize", "props": { "lufs": -2 } },
            { "typeName": "Width", "props": {} },
        ] }));
        let effects = parse_effects(&p, "effects").unwrap_or_default();
        // `Reverb` is not an effect this reads, so it is left out.
        assert_eq!(effects.len(), 3);
        assert!(matches!(effects[0], Effect::Highpass { hz, q } if hz == 10.0 && q == 0.707));
        assert!(matches!(effects[1], Effect::NormalizeLufs { lufs } if lufs == -6.0));
        assert!(matches!(effects[2], Effect::Width { width } if width == 1.0));
    }

    #[test]
    fn ducking() {
        let usual = Ducking::default();
        assert!(parse_duck(None).is_none());
        assert!(parse_duck(Some(&json!(false))).is_none());
        assert!(parse_duck(Some(&json!(true))).is_some_and(|duck| duck.depth_db == usual.depth_db));
        // Depth is how far down, whichever sign it is written with, and no more than 60 dB.
        let duck = |depth: f32| parse_duck(Some(&json!({ "typeName": "Duck", "props": { "depth": depth, "hold": -1 } })));
        assert!(duck(12.0).is_some_and(|duck| duck.depth_db == -12.0 && duck.hold == 0.0 && duck.attack == usual.attack));
        assert!(duck(-12.0).is_some_and(|duck| duck.depth_db == -12.0));
        assert!(duck(90.0).is_some_and(|duck| duck.depth_db == -60.0));
        assert!(parse_duck(Some(&json!({ "typeName": "Other", "props": {} }))).is_none());
    }

    #[test]
    fn sounds_and_music() {
        let p = props(json!({ "audio": [
            { "typeName": "Music", "props": { "file": "music.mp3" } },
            { "typeName": "Sound", "props": { "file": "whoosh.mp3", "volume": 9, "pan": -3, "rate": 0.1, "start": -1 } },
            { "typeName": "Sound", "props": { "volume": 1 } },
        ] }));
        let sounds = parse_sounds(&p, "audio");
        // The sound with no file is left out.
        assert_eq!(sounds.len(), 2);
        let music = &sounds[0];
        assert_eq!((music.file.as_str(), music.volume, music.voice), ("music.mp3", 0.15, false));
        assert!(music.duck.is_some());
        assert!(matches!(music.effects[..], [Effect::NormalizeLufs { lufs }] if lufs == -16.0));
        let sound = &sounds[1];
        assert_eq!((sound.volume, sound.pan, sound.rate, sound.start), (4.0, -1.0, 0.25, 0.0));
        assert!(sound.duck.is_none() && sound.effects.is_empty());
        assert!(parse_sounds(&p, "missing").is_empty());
    }
}
