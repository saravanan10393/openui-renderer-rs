//! Shared drawing helpers. Everything is laid out on a 1920x1080 grid.
use crate::script::Theme;
use fframes::{
    AnimateRuntimeInput, BreakLinesOpts, FFramesContext, FontQuery, Frame, Svgr,
    animation::{AnimationRuntime, Easing},
};
use std::sync::LazyLock;

/// System fonts: `main.rs` turns on `load_system_fonts`. Put font files in `media/` and
/// change these names to make the video render the same on another machine.
pub const FONT: &str = "Arial Rounded MT Bold";
pub const EMOJI: &str = "Apple Color Emoji";
pub const WEIGHT: u16 = 700;
pub const INK: &str = "#1e293b";
pub const MUTED: &str = "#475569";

/// A bouncy entrance; the spring settles well before the 2 s upper bound.
static POP: LazyLock<AnimationRuntime> = LazyLock::new(|| {
    AnimationRuntime::new(2.0, &Easing::Spring { mass: 0.6, stiffness: 170.0, damping: 11.0 })
});

/// 0 to 1 with a little overshoot, starting `at` seconds into the scene.
pub fn pop(frame: &Frame, at: f32) -> f32 {
    let value: f32 = frame.animate_runtime(AnimateRuntimeInput {
        on_second: at,
        from: 0.0,
        to: 1.0,
        animation_runtime: &POP,
    });
    // A zero scale is a degenerate transform; keep it just above.
    value.max(0.001)
}

/// Scale around a point instead of the SVG origin.
pub fn scaled(cx: f32, cy: f32, s: f32) -> String {
    format!("translate({cx} {cy}) scale({s}) translate({} {})", -cx, -cy)
}

pub fn font(size: usize) -> FontQuery<'static> {
    FontQuery { family: FONT, size, weight: WEIGHT, ..Default::default() }
}

/// Measured with the real font; falls back to an estimate if the font is missing.
pub fn text_w<'a>(frame: &mut Frame, ctx: &FFramesContext<'a, '_>, text: &'a str, size: usize) -> f32 {
    frame
        .text_width(ctx, font(size), text)
        .map(|w| w as f32)
        .unwrap_or(text.chars().count() as f32 * size as f32 * 0.56)
}

/// Largest size up to `preferred` at which `text` fits `max_width`. Returns (size, width).
pub fn fit<'a>(
    frame: &mut Frame,
    ctx: &FFramesContext<'a, '_>,
    text: &'a str,
    preferred: usize,
    max_width: f32,
) -> (usize, f32) {
    let mut size = preferred;
    loop {
        let width = text_w(frame, ctx, text, size);
        if width <= max_width || size <= 30 {
            return (size, width);
        }
        size -= 4;
    }
}

/// Break `text` into lines of words that fit `width`.
pub fn wrap<'a>(
    frame: &mut Frame,
    ctx: &FFramesContext<'a, '_>,
    text: &str,
    size: usize,
    width: usize,
) -> Vec<Vec<String>> {
    let opts = BreakLinesOpts::<usize, usize> { font: font(size), width, ..Default::default() };
    match frame.text_break_lines_structure(ctx, text, opts) {
        Some(structure) if !structure.lines.is_empty() => {
            structure.lines.into_iter().map(|line| line.words).collect()
        }
        _ => {
            // No font metrics: wrap by character count instead.
            let per_line = (width as f32 / (size as f32 * 0.56)).max(8.0) as usize;
            let mut lines: Vec<Vec<String>> = vec![vec![]];
            let mut used = 0;
            for word in text.split_whitespace() {
                if used + word.len() > per_line && used > 0 {
                    lines.push(vec![]);
                    used = 0;
                }
                used += word.len() + 1;
                lines.last_mut().unwrap().push(word.to_owned());
            }
            lines
        }
    }
}

/// Centred, wrapped text. `first_baseline` is the y of the first line. Returns the drawing
/// and the number of lines.
pub fn paragraph<'a>(
    frame: &mut Frame,
    ctx: &FFramesContext<'a, '_>,
    text: &str,
    cx: f32,
    first_baseline: f32,
    size: usize,
    width: usize,
    fill: &'a str,
) -> (Svgr<'a>, usize) {
    let lines = wrap(frame, ctx, text, size, width);
    let count = lines.len();
    let line_height = size as f32 * 1.22;
    let rows: Vec<Svgr> = lines
        .into_iter()
        .enumerate()
        .map(|(i, words)| {
            fframes::svgr!(<text
                x={cx}
                y={first_baseline + line_height * i as f32}
                text-anchor="middle"
                font-family={FONT}
                font-weight={WEIGHT}
                font-size={size}
                fill={fill}
            >{words.join(" ")}</text>)
        })
        .collect();
    (fframes::svgr!(<g>{rows}</g>), count)
}

fn theme_colors(theme: Theme) -> (&'static str, &'static str, &'static str) {
    match theme {
        Theme::Sky => ("bg-sky", "#38bdf8", "#e0f2fe"),
        Theme::Forest => ("bg-forest", "#4ade80", "#dcfce7"),
        Theme::Ocean => ("bg-ocean", "#1d4ed8", "#38bdf8"),
        Theme::Space => ("bg-space", "#1e1b4b", "#6d28d9"),
        Theme::Sunset => ("bg-sunset", "#fb923c", "#f9a8d4"),
        Theme::Candy => ("bg-candy", "#f472b6", "#c4b5fd"),
    }
}

/// Deterministic pseudo-random number in 0..1: frames must not depend on real randomness.
fn noise(i: usize, k: usize) -> f32 {
    let x = ((i * 127 + k * 311) as f32 * 12.9898).sin() * 43758.547;
    x - x.floor()
}

/// Gradient sky with soft bubbles drifting across.
pub fn background<'a>(theme: Theme, frame: &Frame) -> Svgr<'a> {
    let (id, from, to) = theme_colors(theme);
    let t = frame.seconds();
    let bubbles: Vec<Svgr> = (0..9)
        .map(|i| {
            let r = 50.0 + noise(i, 1) * 90.0;
            let speed = 18.0 + noise(i, 2) * 40.0;
            let x = (noise(i, 3) * 2200.0 + t * speed) % 2200.0 - 140.0;
            let y = noise(i, 4) * 900.0 + (t * 0.8 + i as f32).sin() * 18.0;
            fframes::svgr!(<circle cx={x} cy={y} r={r} fill="#ffffff" opacity="0.16" />)
        })
        .collect();
    fframes::svgr!(<g>
        <defs>
            <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color={from} />
                <stop offset="1" stop-color={to} />
            </linearGradient>
        </defs>
        <rect width="1920" height="1080" fill={format!("url(#{id})")} />
        {bubbles}
    </g>)
}

/// White rounded card with a flat drop shadow.
pub fn card<'a>(x: f32, y: f32, w: f32, h: f32, fill: &'a str) -> Svgr<'a> {
    fframes::svgr!(<g>
        <rect x={x} y={y + 12.0} width={w} height={h} rx="44" fill="#000000" opacity="0.13" />
        <rect x={x} y={y} width={w} height={h} rx="44" fill={fill} />
    </g>)
}

/// Scene title in a pill at the top.
pub fn heading<'a>(frame: &mut Frame, ctx: &FFramesContext<'a, '_>, text: &'a str) -> Svgr<'a> {
    let (size, width) = fit(frame, ctx, text, 66, 1560.0);
    let w = width + 110.0;
    let s = pop(frame, 0.05);
    fframes::svgr!(<g transform={scaled(960.0, 104.0, s)}>
        <rect x={960.0 - w / 2.0} y="60" width={w} height="104" rx="52" fill="#000000" opacity="0.13" />
        <rect x={960.0 - w / 2.0} y="50" width={w} height="104" rx="52" fill="#ffffff" />
        <text
            x="960"
            y={102.0 + size as f32 * 0.35}
            text-anchor="middle"
            font-family={FONT}
            font-weight={WEIGHT}
            font-size={size}
            fill={INK}
        >{text}</text>
    </g>)
}

/// One emoji centred on the origin of `transform`.
pub fn emoji<'a>(glyph: &'a str, size: f32, transform: String) -> Svgr<'a> {
    fframes::svgr!(<g transform={transform}>
        <text x="0" y={size * 0.36} text-anchor="middle" font-family={EMOJI} font-size={size}>{glyph}</text>
    </g>)
}

/// Read-along caption: words light up in step with the scene's length.
pub fn caption<'a>(
    frame: &mut Frame,
    ctx: &FFramesContext<'a, '_>,
    text: &str,
    duration: f32,
) -> Svgr<'a> {
    // Long narration shrinks to stay within two lines, so the caption never grows into the stage.
    let mut size = 50;
    let mut lines = wrap(frame, ctx, text, size, 1600);
    while lines.len() > 2 && size > 34 {
        size -= 4;
        lines = wrap(frame, ctx, text, size, 1600);
    }
    let line_height = size as f32 * 1.32;
    let total: usize = lines.iter().map(|line| line.len()).sum();
    let progress = ((frame.seconds() - 0.4) / (duration - 1.6).max(0.5)).clamp(0.0, 1.0);
    let spoken = (progress * total as f32).ceil() as usize;

    let h = lines.len() as f32 * line_height + 44.0;
    let y = 1080.0 - 36.0 - h;
    let mut index = 0;
    let rows: Vec<Svgr> = lines
        .iter()
        .enumerate()
        .map(|(i, words)| {
            let spans: Vec<Svgr> = words
                .iter()
                .map(|word| {
                    let fill = if index < spoken { INK } else { "#b6c2d1" };
                    index += 1;
                    fframes::svgr!(<tspan fill={fill}>{format!("{word} ")}</tspan>)
                })
                .collect();
            fframes::svgr!(<text
                x="960"
                y={y + 22.0 + size as f32 * 0.96 + line_height * i as f32}
                text-anchor="middle"
                font-family={FONT}
                font-weight={WEIGHT}
                font-size={size}
            >{spans}</text>)
        })
        .collect();
    fframes::svgr!(<g>
        <rect x="100" y={y + 10.0} width="1720" height={h} rx="40" fill="#000000" opacity="0.13" />
        <rect x="100" y={y} width="1720" height={h} rx="40" fill="#ffffff" opacity="0.96" />
        {rows}
    </g>)
}
