//! The drawing context `Cx` a layer gets for one frame, and what it knows about the
//! sound playing now (levels, spectrum).
use super::Node;
use fframes::{AudioData, FFramesContext, Frame, SampleSize, VisualizeFrameInput};

/// Which sound a layer reacts to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Source {
    Voice,
    Music,
    /// Whichever is louder.
    Any,
}

impl Source {
    pub(super) fn parse(name: Option<&str>) -> Source {
        match name {
            Some("voice") => Source::Voice,
            Some("music") => Source::Music,
            _ => Source::Any,
        }
    }
}

/// How loud the scene's sounds are at the frame being drawn, 0..1.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Levels {
    pub(super) voice: f32,
    pub(super) music: f32,
}

impl Levels {
    pub(super) fn of(self, source: Source) -> f32 {
        match source {
            Source::Voice => self.voice,
            Source::Music => self.music,
            Source::Any => self.voice.max(self.music),
        }
    }
}

/// What a layer needs while one frame is being drawn.
pub struct Cx<'c, 'a, 'm> {
    pub(super) frame: &'c mut Frame,
    pub(super) ctx: &'c FFramesContext<'a, 'm>,
    /// Seconds since the scene came on screen.
    pub(super) t: f32,
    /// How long the scene is on screen.
    pub(super) total: f32,
    pub(super) defs: Vec<Node<'a>>,
    pub(super) scene: usize,
    pub(super) ids: usize,
    pub(super) levels: Levels,
    /// The voice and the music with the frame of each that is playing now.
    pub(super) voice: Option<(&'m AudioData<'m>, usize)>,
    pub(super) music: Option<(&'m AudioData<'m>, usize)>,
    /// 0 while the scene's transition draws it apart from what is beneath, then up to 1.
    pub(super) arrival: f32,
}

impl Cx<'_, '_, '_> {
    /// Ids are unique across scenes, because two scenes share a frame during a transition.
    pub(super) fn id(&mut self) -> String {
        self.ids += 1;
        format!("s{}n{}", self.scene, self.ids)
    }

    /// `bars` heights, 0..1, from the frequencies of the sound playing now: low notes first.
    pub(super) fn spectrum(&self, source: Source, bars: usize) -> Vec<f32> {
        let playing = match source {
            Source::Voice => self.voice,
            Source::Music => self.music,
            Source::Any => self.music.or(self.voice),
        };
        let Some((audio, frame)) = playing else { return vec![0.0; bars] };
        let input = VisualizeFrameInput { audio, sample_size: SampleSize::S1024, smooth_level: 0, window: None };
        // Three frames averaged, so the bars do not flicker.
        let mut bins = vec![0.0f32; 512];
        for at in frame.saturating_sub(1)..=frame + 1 {
            for (bin, value) in bins.iter_mut().zip(fframes::get_visualization(at, self.frame.fps, &input)) {
                *bin += value / 3.0;
            }
        }
        // Most of what is heard sits in the lowest fifth of the bins; spread it over the
        // bars on a curve so the low end is not all in the first bar.
        let top = 110.0f32;
        (0..bars)
            .map(|i| {
                let from = (top * (i as f32 / bars as f32).powf(1.6)) as usize + 1;
                let to = ((top * ((i + 1) as f32 / bars as f32).powf(1.6)) as usize + 2).max(from + 1);
                let peak = bins[from..to.min(bins.len())].iter().fold(0.0f32, |a, b| a.max(*b));
                (1.0 - (-peak * 0.15 * (1.0 + i as f32 / bars as f32 * 3.0)).exp()).clamp(0.0, 1.0)
            })
            .collect()
    }
}

/// How loud a sound is around one of its frames, 0..1: quiet speech is near 0.3, a peak near 1.
pub(super) fn loudness(playing: Option<(&AudioData<'_>, usize)>, fps: usize) -> f32 {
    let Some((audio, frame)) = playing else { return 0.0 };
    // Three frames, so a layer that follows the sound moves smoothly.
    let mut sum = 0.0;
    let mut count = 0;
    for at in frame.saturating_sub(1)..=frame + 1 {
        let samples = audio.get_frame_data(1024, at, fps as i64);
        sum += samples.iter().map(|sample| sample * sample).sum::<f32>();
        count += samples.len();
    }
    if count == 0 {
        return 0.0;
    }
    1.0 - (-(sum / count as f32).sqrt() * 9.0).exp()
}
