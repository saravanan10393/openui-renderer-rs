//! Motion: easing, tweens, the properties an effect can target and the values they take.
use super::color::parse_color;
use super::props::{element, num};
use fframes::animation::{AnimationRuntime, Easing};
use fframes::usvgr::svgtree::AId;
use serde_json::Value;

pub(super) fn parse_easing(value: Option<&Value>) -> Easing {
    match value {
        Some(Value::String(name)) => match name.as_str() {
            "linear" => Easing::Linear,
            "easeIn" => Easing::EaseIn,
            "easeOut" => Easing::EaseOut,
            "spring" => Easing::Spring { mass: 1.0, stiffness: 120.0, damping: 14.0 },
            "bounce" => Easing::Spring { mass: 1.0, stiffness: 180.0, damping: 9.0 },
            _ => Easing::EaseInOut,
        },
        Some(node) => match element(node) {
            Some(("Spring", p)) => Easing::Spring {
                mass: num(p, "mass").unwrap_or(1.0).max(0.01),
                stiffness: num(p, "stiffness").unwrap_or(120.0).max(0.01),
                damping: num(p, "damping").unwrap_or(14.0).max(0.01),
            },
            Some(("Bezier", p)) => Easing::CubicBezier(
                num(p, "x1").unwrap_or(0.25),
                num(p, "y1").unwrap_or(0.1),
                num(p, "x2").unwrap_or(0.25),
                num(p, "y2").unwrap_or(1.0),
            ),
            _ => Easing::EaseInOut,
        },
        None => Easing::EaseInOut,
    }
}

/// A tween of `seconds` with fframes' animation runtime. Returns 0..1 (springs overshoot).
#[derive(Debug, Clone)]
pub(super) struct Tween {
    start: f32,
    pub(super) runtime: AnimationRuntime,
}

impl Tween {
    pub(super) fn new(start: f32, seconds: f32, easing: &Easing) -> Self {
        Self { start, runtime: AnimationRuntime::new(seconds.max(0.001), easing) }
    }

    pub(super) fn progress(&self, t: f32) -> f32 {
        let elapsed = t - self.start;
        if elapsed <= 0.0 {
            0.0
        } else if elapsed >= self.runtime.get_duration() {
            1.0
        } else {
            self.runtime.solve(&elapsed)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Target {
    Opacity,
    X,
    Y,
    Scale,
    ScaleX,
    ScaleY,
    Rotate,
    Blur,
    /// Text only: the share of characters shown, for typewriter reveals.
    Reveal,
    /// Any other name is an SVG attribute of the layer's own element (`r`, `x2`,
    /// `stroke-dashoffset`, `fill`, `font-size`, ...).
    Attr(AId),
}

pub(super) fn target(name: &str) -> Option<Target> {
    Some(match name {
        "opacity" => Target::Opacity,
        "x" => Target::X,
        "y" => Target::Y,
        "scale" => Target::Scale,
        "scaleX" => Target::ScaleX,
        "scaleY" => Target::ScaleY,
        "rotate" => Target::Rotate,
        "blur" => Target::Blur,
        "reveal" => Target::Reveal,
        other => Target::Attr(AId::from_str(other)?),
    })
}

#[derive(Debug, Clone)]
pub(super) enum Val {
    Num(f32),
    Color([f32; 4]),
    Text(String),
}

pub(super) fn val(value: Option<&Value>) -> Option<Val> {
    match value? {
        Value::Number(n) => Some(Val::Num(n.as_f64()? as f32)),
        Value::String(s) => Some(match (s.trim().parse::<f32>(), parse_color(s)) {
            (Ok(n), _) => Val::Num(n),
            (_, Some(color)) => Val::Color(color),
            _ => Val::Text(s.clone()),
        }),
        _ => None,
    }
}

pub(super) fn mix(from: &Val, to: &Val, p: f32) -> Val {
    match (from, to) {
        (Val::Num(a), Val::Num(b)) => Val::Num(a + (b - a) * p),
        (Val::Color(a), Val::Color(b)) => {
            let p = p.clamp(0.0, 1.0);
            Val::Color(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * p))
        }
        _ => if p < 0.5 { from.clone() } else { to.clone() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn targets_by_name() {
        assert_eq!(target("opacity"), Some(Target::Opacity));
        assert_eq!(target("scaleX"), Some(Target::ScaleX));
        assert_eq!(target("reveal"), Some(Target::Reveal));
        assert!(matches!(target("stroke-dashoffset"), Some(Target::Attr(_))));
        assert_eq!(target("no-such-attribute"), None);
    }

    #[test]
    fn values_are_numbers_colours_or_text() {
        assert!(matches!(val(Some(&json!(3))), Some(Val::Num(n)) if n == 3.0));
        assert!(matches!(val(Some(&json!(" 12.5 "))), Some(Val::Num(n)) if n == 12.5));
        assert!(matches!(val(Some(&json!("#fff"))), Some(Val::Color(c)) if c == [255.0, 255.0, 255.0, 1.0]));
        assert!(matches!(val(Some(&json!("round"))), Some(Val::Text(text)) if text == "round"));
        assert!(val(Some(&json!(true))).is_none());
        assert!(val(None).is_none());
    }

    #[test]
    fn mixing_values() {
        assert!(matches!(mix(&Val::Num(0.0), &Val::Num(10.0), 0.25), Val::Num(n) if n == 2.5));
        // Numbers may overshoot (springs); colours may not.
        assert!(matches!(mix(&Val::Num(0.0), &Val::Num(10.0), 1.5), Val::Num(n) if n == 15.0));
        let (black, white) = (Val::Color([0.0, 0.0, 0.0, 1.0]), Val::Color([255.0, 255.0, 255.0, 0.0]));
        assert!(matches!(mix(&black, &white, 0.5), Val::Color(c) if c == [127.5, 127.5, 127.5, 0.5]));
        assert!(matches!(mix(&black, &white, 1.5), Val::Color(c) if c == [255.0, 255.0, 255.0, 0.0]));
        // What cannot be mixed switches half way.
        let (butt, round) = (Val::Text("butt".into()), Val::Text("round".into()));
        assert!(matches!(mix(&butt, &round, 0.49), Val::Text(text) if text == "butt"));
        assert!(matches!(mix(&butt, &round, 0.5), Val::Text(text) if text == "round"));
    }

    #[test]
    fn a_tween_is_0_before_it_starts_and_1_after_it_ends() {
        let tween = Tween::new(1.0, 2.0, &Easing::Linear);
        assert_eq!(tween.progress(0.5), 0.0);
        assert_eq!(tween.progress(1.0), 0.0);
        assert_eq!(tween.progress(3.0), 1.0);
        assert_eq!(tween.progress(9.0), 1.0);
    }
}
