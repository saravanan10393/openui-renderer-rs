//! Video clips: a stretch of a file and the frame of it that shows now.
use super::Props;
use super::context::Cx;
use super::props::{num, string};
use fframes::Clip;
use serde_json::Value;

/// A stretch of a video file and how it plays.
#[derive(Debug)]
pub(crate) struct ClipSpec {
    pub(super) file: String,
    from: f64,
    to: Option<f64>,
    speed: f32,
    looping: bool,
    reverse: bool,
}

impl ClipSpec {
    pub(super) fn parse(p: &Props) -> Option<ClipSpec> {
        Some(ClipSpec {
            file: string(p, "file")?,
            from: num(p, "from").unwrap_or(0.0).max(0.0) as f64,
            to: num(p, "to").map(|to| to as f64),
            speed: num(p, "speed").unwrap_or(1.0).clamp(0.05, 20.0),
            looping: p.get("loop").and_then(Value::as_bool).unwrap_or(false),
            reverse: p.get("reverse").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    /// The frame of the clip that shows now.
    pub(super) fn image<'a>(&'a self, cx: &Cx<'_, 'a, '_>) -> Option<fframes::media::ImageData<'a>> {
        let mut clip = match self.to {
            Some(to) if to > self.from => Clip::new(self.file.as_str(), self.from..to),
            _ => Clip::new(self.file.as_str(), self.from..),
        }
        .speed(self.speed);
        if self.looping {
            clip = clip.looping();
        }
        if self.reverse {
            clip = clip.reverse();
        }
        clip.image(cx.frame, cx.ctx)
    }
}
