//! The studio's live preview: a stretch of the video played to stdout in real time.
use fframes::Previewer;

/// A stretch of the video played in real time to stdout, for the studio: each frame is a
/// header of two big-endian u32 (the frame's number in the video, the length of the
/// picture) and then a JPEG.
pub(crate) struct Live {
    pub(crate) script: std::path::PathBuf,
    pub(crate) media: Option<std::path::PathBuf>,
    from: f64,
    to: Option<f64>,
    pub(crate) scale: f64,
    quality: u8,
    /// Stop at the end instead of starting again.
    once: bool,
}

impl Live {
    pub(crate) fn parse(mut args: impl Iterator<Item = String>) -> Option<Live> {
        let mut live = Live { script: Default::default(), media: None, from: 0.0, to: None, scale: 0.5, quality: 72, once: false };
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--once" => live.once = true,
                "--script" => live.script = args.next()?.into(),
                "--media" => live.media = Some(args.next()?.into()),
                "--from" => live.from = args.next()?.parse().ok()?,
                "--to" => live.to = Some(args.next()?.parse().ok()?),
                "--scale" => live.scale = args.next()?.parse().ok()?,
                "--quality" => live.quality = args.next()?.parse().ok()?,
                _ => return None,
            }
        }
        (!live.script.as_os_str().is_empty()).then_some(live)
    }

    /// Plays by the clock: a frame that cannot be drawn in time is left out, so a heavy
    /// scene plays at a lower rate but at the right speed.
    pub(crate) fn play<'a, 'media: 'a, V: fframes::Video>(&self, previewer: &mut Previewer<'a, 'media, V>, renderer: &mut dyn fframes::FrameRenderer) -> Result<(), String> {
        use std::io::Write;
        let fps = V::FPS as f64;
        let total = previewer.timeline_report().duration_frames;
        let first = ((self.from.max(0.0) * fps) as usize).min(total.saturating_sub(1));
        let last = self.to.map_or(total, |to| ((to * fps).ceil() as usize).min(total)).max(first + 1);
        let count = last - first;
        let mut out = std::io::stdout().lock();
        let mut picture = Vec::new();
        let started = std::time::Instant::now();
        loop {
            let due = (started.elapsed().as_secs_f64() * fps) as usize;
            if self.once && due >= count {
                return Ok(());
            }
            let number = first + due % count;
            let frame = previewer.render(number, renderer).map_err(|error| format!("{error:?}"))?;
            picture.clear();
            jpeg_encoder::Encoder::new(&mut picture, self.quality.clamp(10, 100))
                .encode(&frame.pixels, frame.width as u16, frame.height as u16, jpeg_encoder::ColorType::Rgba)
                .map_err(|error| error.to_string())?;
            let sent = out
                .write_all(&(number as u32).to_be_bytes())
                .and_then(|()| out.write_all(&(picture.len() as u32).to_be_bytes()))
                .and_then(|()| out.write_all(&picture))
                .and_then(|()| out.flush());
            // The studio closed the stream: nothing is watching any more.
            if sent.is_err() {
                return Ok(());
            }
            let next = std::time::Duration::from_secs_f64((due + 1) as f64 / fps);
            if let Some(wait) = next.checked_sub(started.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }
}
