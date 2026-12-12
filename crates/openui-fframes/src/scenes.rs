//! How each script component is drawn. One function per scene type; every value is derived
//! from the frame's time, so any frame can be rendered on its own.
use crate::script::*;
use crate::ui::*;
use fframes::{Duration, FFramesContext, Frame, Scene, Svgr};

/// Words per second a young child can follow when reading along.
const WORDS_PER_SECOND: f32 = 2.2;
/// Vertical centre of the stage, between the heading and the caption.
const STAGE_Y: f32 = 515.0;

impl SceneNode {
    fn narration(&self) -> &str {
        match self {
            SceneNode::Scene(_) => "",
            SceneNode::TitleScene(s) => &s.narration,
            SceneNode::ActorScene(s) => &s.narration,
            SceneNode::StepsScene(s) => &s.narration,
            SceneNode::CompareScene(s) => &s.narration,
            SceneNode::FactScene(s) => &s.narration,
            SceneNode::QuizScene(s) => &s.narration,
            SceneNode::RecapScene(s) => &s.narration,
        }
    }

    fn theme(&self) -> Theme {
        match self {
            SceneNode::Scene(_) => None,
            SceneNode::TitleScene(s) => s.theme,
            SceneNode::ActorScene(s) => s.theme,
            SceneNode::StepsScene(s) => s.theme,
            SceneNode::CompareScene(s) => s.theme,
            SceneNode::FactScene(s) => s.theme,
            SceneNode::QuizScene(s) => s.theme,
            SceneNode::RecapScene(s) => s.theme,
        }
        .unwrap_or_default()
    }

    fn list_len(&self) -> usize {
        match self {
            SceneNode::StepsScene(s) => s.steps.len(),
            SceneNode::QuizScene(s) => s.options.len(),
            SceneNode::RecapScene(s) => s.points.len(),
            _ => 0,
        }
    }

    /// Scene length comes from its narration, so the model never has to guess timings.
    pub fn seconds(&self) -> f32 {
        if let SceneNode::Scene(scene) = self {
            return scene.seconds();
        }
        let words = self.narration().split_whitespace().count() as f32;
        (words / WORDS_PER_SECOND + 2.0 + self.list_len() as f32 * 0.6).clamp(4.5, 16.0)
    }
}

impl Scene for SceneNode {
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(self.seconds())
    }

    fn name(&self) -> &'static str {
        match self {
            SceneNode::Scene(_) => "Scene",
            SceneNode::TitleScene(_) => "TitleScene",
            SceneNode::ActorScene(_) => "ActorScene",
            SceneNode::StepsScene(_) => "StepsScene",
            SceneNode::CompareScene(_) => "CompareScene",
            SceneNode::FactScene(_) => "FactScene",
            SceneNode::QuizScene(_) => "QuizScene",
            SceneNode::RecapScene(_) => "RecapScene",
        }
    }

    fn overlap(&self) -> fframes::Overlap {
        match self {
            SceneNode::Scene(scene) if scene.overlap() > 0.0 => fframes::Overlap::Previous(scene.overlap()),
            _ => fframes::Overlap::None,
        }
    }

    fn audio(&self) -> fframes::AudioMap<'_> {
        match self {
            SceneNode::Scene(scene) => scene.audio(),
            _ => fframes::AudioMap::none(),
        }
    }

    fn render_frame<'a>(&'a self, mut frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        if let SceneNode::Scene(scene) = self {
            return scene.render(frame, ctx);
        }
        let duration = self.seconds();
        let sky = background(self.theme(), &frame);
        let body = match self {
            SceneNode::Scene(_) => unreachable!("layered scenes are drawn above"),
            SceneNode::TitleScene(s) => title(s, &mut frame, ctx),
            SceneNode::ActorScene(s) => actor(s, &mut frame, ctx, duration),
            SceneNode::StepsScene(s) => steps(s, &mut frame, ctx, duration),
            SceneNode::CompareScene(s) => compare(s, &mut frame, ctx),
            SceneNode::FactScene(s) => fact(s, &mut frame, ctx),
            SceneNode::QuizScene(s) => quiz(s, &mut frame, ctx, duration),
            SceneNode::RecapScene(s) => recap(s, &mut frame, ctx, duration),
        };
        let words = caption(&mut frame, ctx, self.narration(), duration);
        fframes::svgr!(<g>{sky}{body}{words}</g>)
    }
}

fn label<'a>(text: &'a str, x: f32, baseline: f32, size: usize, fill: &'a str) -> Svgr<'a> {
    fframes::svgr!(<text
        x={x}
        y={baseline}
        text-anchor="middle"
        font-family={FONT}
        font-weight={WEIGHT}
        font-size={size}
        fill={fill}
    >{text}</text>)
}

// ---------- Title ----------

fn title<'a>(s: &'a TitleScene, frame: &mut Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
    let t = frame.seconds();
    let (size, width) = fit(frame, ctx, &s.title, 108, 1500.0);
    let w = width + 150.0;
    let bob = (t * 3.3).sin() * 16.0;
    let tilt = (t * 2.1).sin() * 6.0;
    let picture = emoji(
        &s.emoji,
        320.0,
        format!("translate(960 {}) rotate({tilt}) scale({})", 350.0 + bob, pop(frame, 0.15)),
    );
    fframes::svgr!(<g>
        {picture}
        <g transform={scaled(960.0, 660.0, pop(frame, 0.5))}>
            {card(960.0 - w / 2.0, 570.0, w, 180.0, "#ffffff")}
            {label(&s.title, 960.0, 660.0 + size as f32 * 0.35, size, INK)}
        </g>
    </g>)
}

// ---------- Actor with force arrows ----------

/// (dx, dy, rotation, scale x, scale y) of the actor at time `t`.
fn motion(kind: Motion, t: f32, duration: f32) -> (f32, f32, f32, f32, f32) {
    match kind {
        Motion::Float => (0.0, (t * 2.0).sin() * 20.0, 0.0, 1.0, 1.0),
        Motion::Fly => ((t * 1.6).sin() * 60.0, (t * 3.2).sin() * 24.0, (t * 1.6).sin() * 6.0, 1.0, 1.0),
        Motion::Flap => (0.0, (t * 9.0).sin() * 20.0, 0.0, 1.0, 1.0 + (t * 9.0).sin() * 0.14),
        Motion::Bounce => (0.0, -(t * 4.0).sin().abs() * 100.0, 0.0, 1.0, 1.0),
        Motion::Spin => (0.0, 0.0, t * 150.0, 1.0, 1.0),
        Motion::Grow => {
            let s = 0.35 + 0.9 * (t / (duration * 0.7)).clamp(0.0, 1.0);
            (0.0, 0.0, 0.0, s, s)
        }
        Motion::Shake => ((t * 28.0).sin() * 13.0, 0.0, (t * 28.0).sin() * 3.0, 1.0, 1.0),
        Motion::Fall => {
            let cycle = (t % 2.5) / 2.5;
            (0.0, -160.0 + cycle * cycle * 260.0, 0.0, 1.0, 1.0)
        }
        Motion::Pulse => {
            let s = 1.0 + (t * 5.0).sin() * 0.1;
            (0.0, 0.0, 0.0, s, s)
        }
    }
}

fn force_arrow<'a>(arrow: &'a Arrow, index: usize, frame: &mut Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
    let (dx, dy, angle, color) = match arrow.direction {
        Direction::Up => (0.0, -235.0, 0.0, "#16a34a"),
        Direction::Down => (0.0, 235.0, 180.0, "#dc2626"),
        Direction::Left => (-400.0, 0.0, 270.0, "#ea580c"),
        Direction::Right => (400.0, 0.0, 90.0, "#2563eb"),
    };
    let (cx, cy) = (960.0 + dx, STAGE_Y + dy);
    let nudge = (frame.seconds() * 5.0).sin() * 10.0;
    let w = text_w(frame, ctx, &arrow.label, 40) + 56.0;
    // Vertical arrows sit on the centre line, so their label hangs to the side.
    let (lx, ly) = if dx == 0.0 { (cx + 78.0 + w / 2.0, cy) } else { (cx, cy + 108.0) };
    fframes::svgr!(<g transform={scaled(cx, cy, pop(frame, 0.8 + index as f32 * 0.6))}>
        <path
            d="M0 -65 L52 -3 H19 V65 H-19 V-3 H-52 Z"
            fill={color}
            stroke="#ffffff"
            stroke-width="6"
            stroke-linejoin="round"
            transform={format!("translate({cx} {cy}) rotate({angle}) translate(0 {})", -nudge)}
        />
        <rect x={lx - w / 2.0} y={ly - 34.0} width={w} height="68" rx="34" fill={color} />
        {label(&arrow.label, lx, ly + 14.0, 40, "#ffffff")}
    </g>)
}

fn actor<'a>(s: &'a ActorScene, frame: &mut Frame, ctx: &FFramesContext<'a, '_>, duration: f32) -> Svgr<'a> {
    let (dx, dy, rotation, sx, sy) = motion(s.motion, frame.seconds(), duration);
    let p = pop(frame, 0.2);
    let picture = emoji(
        &s.actor,
        270.0,
        format!(
            "translate({} {}) rotate({rotation}) scale({} {})",
            960.0 + dx,
            STAGE_Y + dy,
            p * sx,
            p * sy
        ),
    );
    let arrows: Vec<Svgr> = s
        .arrows
        .iter()
        .flatten()
        .take(4)
        .enumerate()
        .map(|(i, arrow)| force_arrow(&arrow.props, i, frame, ctx))
        .collect();
    fframes::svgr!(<g>{heading(frame, ctx, &s.heading)}{picture}{arrows}</g>)
}

// ---------- Steps ----------

fn steps<'a>(s: &'a StepsScene, frame: &mut Frame, ctx: &FFramesContext<'a, '_>, duration: f32) -> Svgr<'a> {
    let count = s.steps.len().clamp(1, 4);
    let (w, h, gap) = (390.0, 480.0, 40.0);
    let total = count as f32 * w + (count as f32 - 1.0) * gap;
    let stagger = ((duration - 2.4) / count as f32).max(0.4);
    let cards: Vec<Svgr> = s
        .steps
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, step)| {
            let x = 960.0 - total / 2.0 + i as f32 * (w + gap);
            let y = 265.0;
            let cx = x + w / 2.0;
            let (text, _) = paragraph(frame, ctx, &step.props.text, cx, y + 330.0, 42, 340, INK);
            let picture = emoji(&step.props.emoji, 170.0, format!("translate({cx} {})", y + 165.0));
            fframes::svgr!(<g transform={scaled(cx, y + h / 2.0, pop(frame, 0.4 + i as f32 * stagger))}>
                {card(x, y, w, h, "#ffffff")}
                {picture}
                {text}
                <circle cx={x + 18.0} cy={y + 14.0} r="44" fill="#f59e0b" />
                {label(["1", "2", "3", "4"][i], x + 18.0, y + 32.0, 52, "#ffffff")}
            </g>)
        })
        .collect();
    fframes::svgr!(<g>{heading(frame, ctx, &s.heading)}{cards}</g>)
}

// ---------- Compare ----------

fn side<'a>(s: &'a Side, x: f32, from: f32, at: f32, frame: &mut Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
    let (y, w, h) = (245.0, 640.0, 530.0);
    let cx = x + w / 2.0;
    let p = pop(frame, at);
    let bob = (frame.seconds() * 3.0 + from).sin() * 10.0;
    let (size, _) = fit(frame, ctx, &s.label, 64, w - 80.0);
    let (note, _) = paragraph(frame, ctx, &s.note, cx, y + 400.0, 40, 540, MUTED);
    let picture = emoji(&s.emoji, 210.0, format!("translate({cx} {})", y + 160.0 + bob));
    fframes::svgr!(<g transform={format!("translate({} 0)", (1.0 - p) * from * 800.0)} opacity={p.min(1.0)}>
        {card(x, y, w, h, "#ffffff")}
        {picture}
        {label(&s.label, cx, y + 330.0, size, INK)}
        {note}
    </g>)
}

fn compare<'a>(s: &'a CompareScene, frame: &mut Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
    fframes::svgr!(<g>
        {heading(frame, ctx, &s.heading)}
        {side(&s.left.props, 290.0, -1.0, 0.3, frame, ctx)}
        {side(&s.right.props, 990.0, 1.0, 1.1, frame, ctx)}
    </g>)
}

// ---------- Fun fact ----------

fn fact<'a>(s: &'a FactScene, frame: &mut Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
    let t = frame.seconds();
    let lines = wrap(frame, ctx, &s.fact, 68, 800).len() as f32;
    let h = lines * 83.0 + 90.0;
    let y = STAGE_Y - h / 2.0;
    let (text, _) = paragraph(frame, ctx, &s.fact, 1230.0, y + 108.0, 68, 800, INK);
    let picture = emoji(
        &s.emoji,
        300.0,
        format!("translate(470 {STAGE_Y}) rotate({}) scale({})", (t * 2.5).sin() * 8.0, pop(frame, 0.15)),
    );
    fframes::svgr!(<g>
        {heading(frame, ctx, "Did you know?")}
        {picture}
        <g transform={scaled(1230.0, STAGE_Y, pop(frame, 0.7))}>
            {card(780.0, y, 900.0, h, "#ffffff")}
            {text}
        </g>
    </g>)
}

// ---------- Quiz ----------

fn quiz<'a>(s: &'a QuizScene, frame: &mut Frame, ctx: &FFramesContext<'a, '_>, duration: f32) -> Svgr<'a> {
    let count = s.options.len().clamp(1, 3);
    let (w, h, gap) = (480.0, 170.0, 50.0);
    let total = count as f32 * w + (count as f32 - 1.0) * gap;
    let reveal_at = duration * 0.6;
    let revealed = frame.seconds() >= reveal_at;
    let win = pop(frame, reveal_at);
    let answer = s.answer_index.round() as usize;
    let options: Vec<Svgr> = s
        .options
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, option)| {
            let x = 960.0 - total / 2.0 + i as f32 * (w + gap);
            let (cx, cy) = (x + w / 2.0, STAGE_Y);
            let correct = revealed && i == answer;
            let (size, _) = fit(frame, ctx, option, 60, w - 70.0);
            let scale = pop(frame, 0.4 + i as f32 * 0.3) * if correct { 1.0 + win * 0.14 } else { 1.0 };
            let (fill, ink) = if correct { ("#22c55e", "#ffffff") } else { ("#ffffff", INK) };
            fframes::svgr!(<g transform={scaled(cx, cy, scale)} opacity={if revealed && !correct { 0.45 } else { 1.0 }}>
                {card(x, cy - h / 2.0, w, h, fill)}
                {label(option, cx, cy + size as f32 * 0.35, size, ink)}
            </g>)
        })
        .collect();
    fframes::svgr!(<g>{heading(frame, ctx, &s.question)}{options}</g>)
}

// ---------- Recap ----------

fn recap<'a>(s: &'a RecapScene, frame: &mut Frame, ctx: &FFramesContext<'a, '_>, duration: f32) -> Svgr<'a> {
    let count = s.points.len().clamp(1, 4);
    let row = 100.0;
    let h = count as f32 * row + 70.0;
    let y = STAGE_Y - h / 2.0 + 10.0;
    let stagger = ((duration - 2.4) / count as f32).max(0.4);
    let rows: Vec<Svgr> = s
        .points
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, point)| {
            let baseline = y + 35.0 + row * i as f32 + 68.0;
            let p = pop(frame, 0.5 + i as f32 * stagger);
            let (size, _) = fit(frame, ctx, point, 54, 1080.0);
            fframes::svgr!(<g transform={format!("translate({} 0)", (1.0 - p) * -90.0)} opacity={p.min(1.0)}>
                <path
                    d="M0 -30 L8 -10 L30 -9 L13 5 L19 27 L0 14 L-19 27 L-13 5 L-30 -9 L-8 -10 Z"
                    fill="#f59e0b"
                    transform={format!("translate(410 {})", baseline - 18.0)}
                />
                <text x="470" y={baseline} font-family={FONT} font-weight={WEIGHT} font-size={size} fill={INK}>{point.as_str()}</text>
            </g>)
        })
        .collect();
    fframes::svgr!(<g>
        {heading(frame, ctx, &s.heading)}
        {card(340.0, y, 1240.0, h, "#ffffff")}
        {rows}
    </g>)
}
