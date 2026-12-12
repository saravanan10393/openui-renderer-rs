//! Effects (`fx`): the list a layer carries, how it is read, and the `State` it adds up
//! to at one moment.
use super::color::parse_color;
use super::context::{Levels, Source};
use super::layer::Layer;
use super::motion::{Target, Tween, Val, mix, parse_easing, target, val};
use super::props::{element, items, num, string};
use super::shader::{PictureEffect, ShaderLayer};
use super::{h, w};
use fframes::animation::Easing;
use fframes::usvgr::svgtree::AId;
use serde_json::Value;

// ---------- Effects ----------

#[derive(Debug)]
pub(super) struct Shadow {
    pub(super) dx: f32,
    pub(super) dy: f32,
    pub(super) blur: f32,
    pub(super) color: String,
}

#[derive(Debug)]
pub(super) enum Fx {
    Set(Target, Val),
    Animate { target: Target, from: Val, to: Val, tween: Tween, from_end: bool },
    Loop { target: Target, from: Val, to: Val, period: f32, smooth: bool },
    /// (time, value, tween from the previous key to this one)
    Keyframes { target: Target, keys: Vec<(f32, Val, Tween)> },
    KenBurns { from: f32, to: f32, pan_x: f32, pan_y: f32 },
    Origin(f32, f32),
    Shadow(Shadow),
    Blend(String),
    Grade { brightness: f32, contrast: f32, saturation: f32 },
    ClipTo(Box<Layer>),
    MaskTo(Box<Layer>),
    Show { from: f32, to: Option<f32> },
    Skew(f32, f32),
    /// Adds `amount` times how loud the sound is right now (0..1) to a property.
    Pulse { target: Target, amount: f32, source: Source },
    Effect(PictureEffect),
}

pub(super) fn parse_fx(value: &Value, out: &mut Vec<Fx>) {
    let Some((name, p)) = element(value) else { return };
    let n = |key: &str, default: f32| num(p, key).unwrap_or(default);
    let prop = || string(p, "property").as_deref().and_then(target);
    match name {
        "Animate" => {
            if let (Some(target), Some(from), Some(to)) = (prop(), val(p.get("from")), val(p.get("to"))) {
                let tween = Tween::new(n("start", 0.0), n("seconds", 1.0), &parse_easing(p.get("easing")));
                out.push(Fx::Animate { target, from, to, tween, from_end: false });
            }
        }
        "Loop" => {
            if let (Some(target), Some(from), Some(to)) = (prop(), val(p.get("from")), val(p.get("to"))) {
                let smooth = p.get("easing").and_then(Value::as_str) != Some("linear");
                out.push(Fx::Loop { target, from, to, period: n("period", 2.0).max(0.05), smooth });
            }
        }
        "Keyframes" => {
            let Some(target) = prop() else { return };
            let mut keys: Vec<(f32, Val, Easing)> = items(p, "keys")
                .filter_map(|key| {
                    let (_, k) = element(key)?;
                    Some((num(k, "time")?, val(k.get("value"))?, parse_easing(k.get("easing"))))
                })
                .collect();
            keys.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut previous = keys.first().map_or(0.0, |key| key.0);
            let keys = keys
                .into_iter()
                .map(|(time, value, easing)| {
                    let tween = Tween::new(previous, time - previous, &easing);
                    previous = time;
                    (time, value, tween)
                })
                .collect::<Vec<_>>();
            if !keys.is_empty() {
                out.push(Fx::Keyframes { target, keys });
            }
        }
        "FadeIn" => out.push(Fx::Animate {
            target: Target::Opacity,
            from: Val::Num(0.0),
            to: Val::Num(1.0),
            tween: Tween::new(n("start", 0.0), n("seconds", 0.8), &Easing::EaseOut),
            from_end: false,
        }),
        "FadeOut" => out.push(Fx::Animate {
            target: Target::Opacity,
            from: Val::Num(1.0),
            to: Val::Num(0.0),
            tween: Tween::new(0.0, n("seconds", 0.8), &Easing::EaseIn),
            from_end: true,
        }),
        "SlideIn" => {
            let distance = n("distance", 120.0);
            let (target, offset) = match string(p, "direction").as_deref() {
                Some("right") => (Target::X, distance),
                Some("up") | Some("top") => (Target::Y, -distance),
                Some("down") | Some("bottom") => (Target::Y, distance),
                _ => (Target::X, -distance),
            };
            let tween = Tween::new(n("start", 0.0), n("seconds", 0.8), &Easing::EaseOut);
            out.push(Fx::Animate { target, from: Val::Num(offset), to: Val::Num(0.0), tween: tween.clone(), from_end: false });
            out.push(Fx::Animate { target: Target::Opacity, from: Val::Num(0.0), to: Val::Num(1.0), tween, from_end: false });
        }
        "KenBurns" => out.push(Fx::KenBurns {
            from: n("fromScale", 1.0),
            to: n("toScale", 1.12),
            pan_x: n("panX", 0.0),
            pan_y: n("panY", 0.0),
        }),
        "Opacity" => out.push(Fx::Set(Target::Opacity, Val::Num(n("value", 1.0)))),
        "Move" => {
            out.push(Fx::Set(Target::X, Val::Num(n("x", 0.0))));
            out.push(Fx::Set(Target::Y, Val::Num(n("y", 0.0))));
        }
        "Scale" => {
            let x = n("x", 1.0);
            out.push(Fx::Set(Target::ScaleX, Val::Num(x)));
            out.push(Fx::Set(Target::ScaleY, Val::Num(n("y", x))));
            if let (Some(ox), Some(oy)) = (num(p, "originX"), num(p, "originY")) {
                out.push(Fx::Origin(ox, oy));
            }
        }
        "Rotate" => {
            out.push(Fx::Set(Target::Rotate, Val::Num(n("degrees", 0.0))));
            if let (Some(ox), Some(oy)) = (num(p, "originX"), num(p, "originY")) {
                out.push(Fx::Origin(ox, oy));
            }
        }
        "Origin" => out.push(Fx::Origin(n("x", w() / 2.0), n("y", h() / 2.0))),
        "Blur" => out.push(Fx::Set(Target::Blur, Val::Num(n("radius", 8.0)))),
        "Shadow" => out.push(Fx::Shadow(Shadow {
            dx: n("dx", 0.0),
            dy: n("dy", 8.0),
            blur: n("blur", 16.0),
            color: string(p, "color").unwrap_or_else(|| "rgba(0,0,0,0.45)".into()),
        })),
        "Blend" => {
            if let Some(mode) = string(p, "mode").filter(|mode| mode.chars().all(|c| c.is_ascii_lowercase() || c == '-')) {
                out.push(Fx::Blend(mode));
            }
        }
        "Grade" => out.push(Fx::Grade {
            brightness: n("brightness", 1.0),
            contrast: n("contrast", 1.0),
            saturation: n("saturation", 1.0),
        }),
        "ClipTo" => {
            if let Some(shape) = p.get("shape").and_then(Layer::parse) {
                out.push(Fx::ClipTo(Box::new(shape)));
            }
        }
        "MaskTo" => {
            if let Some(layer) = p.get("layer").and_then(Layer::parse) {
                out.push(Fx::MaskTo(Box::new(layer)));
            }
        }
        "Show" => out.push(Fx::Show { from: n("from", 0.0), to: num(p, "to") }),
        "Skew" => out.push(Fx::Skew(n("x", 0.0), n("y", 0.0))),
        "Pulse" => {
            if let Some(target) = prop() {
                out.push(Fx::Pulse { target, amount: n("amount", 0.1), source: Source::parse(string(p, "source").as_deref()) });
            }
        }
        "Ripple" | "HeatHaze" | "Fog" | "LightRays" | "Glitch" => {
            let Some(shader) = crate::effects::shader(name) else { return };
            let color = |default: &str| string(p, "color").as_deref().and_then(parse_color).or(parse_color(default)).unwrap_or([255.0, 255.0, 255.0, 1.0]);
            let (params, color) = match name {
                "Ripple" => ([n("strength", 1.0), n("speed", 1.0), n("scale", 1.0), 0.0], color("#ffffff")),
                "HeatHaze" => ([n("strength", 1.0), n("speed", 1.0), 0.0, 0.0], color("#ffffff")),
                "Fog" => ([n("density", 0.6), n("speed", 1.0), 0.0, 0.0], color("#dfe7ee")),
                "LightRays" => ([n("strength", 0.6), n("x", 0.5), n("y", 0.0), 0.0], color("#fff2cc")),
                _ => ([n("strength", 1.0), n("rate", 1.0), 0.0, 0.0], color("#ffffff")),
            };
            out.push(Fx::Effect(PictureEffect { shader: ShaderLayer(shader), params, color }));
        }
        "Attr" => {
            if let (Some(target), Some(value)) = (string(p, "name").as_deref().and_then(target), val(p.get("value"))) {
                out.push(Fx::Set(target, value));
            }
        }
        _ => {}
    }
}

/// What a layer's effects add up to at one moment.
pub(super) struct State<'s> {
    pub(super) visible: bool,
    pub(super) opacity: f32,
    x: f32,
    y: f32,
    scale_x: f32,
    scale_y: f32,
    rotate: f32,
    pub(super) blur: f32,
    pub(super) reveal: f32,
    origin: Option<(f32, f32)>,
    pub(super) attrs: Vec<(AId, Val)>,
    pub(super) shadow: Option<&'s Shadow>,
    pub(super) blend: Option<&'s str>,
    pub(super) grade: Option<(f32, f32, f32)>,
    pub(super) clip: Option<&'s Layer>,
    pub(super) mask: Option<&'s Layer>,
    skew: (f32, f32),
    pub(super) effect: Option<&'s PictureEffect>,
}

impl<'s> State<'s> {
    pub(super) fn at(fx: &'s [Fx], t: f32, total: f32, levels: Levels) -> Self {
        let mut state = State {
            visible: true,
            opacity: 1.0,
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate: 0.0,
            blur: 0.0,
            reveal: 1.0,
            origin: None,
            attrs: vec![],
            shadow: None,
            blend: None,
            grade: None,
            clip: None,
            mask: None,
            skew: (0.0, 0.0),
            effect: None,
        };
        for effect in fx {
            match effect {
                Fx::Set(target, value) => state.apply(*target, value.clone()),
                Fx::Animate { target, from, to, tween, from_end } => {
                    let time = if *from_end { t - (total - tween.runtime.get_duration()) } else { t };
                    state.apply(*target, mix(from, to, tween.progress(time)));
                }
                Fx::Loop { target, from, to, period, smooth } => {
                    let phase = (t / period).rem_euclid(1.0);
                    let p = if *smooth {
                        0.5 - 0.5 * (phase * std::f32::consts::TAU).cos()
                    } else {
                        1.0 - (2.0 * phase - 1.0).abs()
                    };
                    state.apply(*target, mix(from, to, p));
                }
                Fx::Keyframes { target, keys } => {
                    let next = keys.iter().position(|key| key.0 > t);
                    let value = match next {
                        Some(0) => keys[0].1.clone(),
                        Some(i) => mix(&keys[i - 1].1, &keys[i].1, keys[i].2.progress(t)),
                        None => keys[keys.len() - 1].1.clone(),
                    };
                    state.apply(*target, value);
                }
                Fx::KenBurns { from, to, pan_x, pan_y } => {
                    let p = (t / total.max(0.001)).clamp(0.0, 1.0);
                    let scale = from + (to - from) * p;
                    state.scale_x *= scale;
                    state.scale_y *= scale;
                    state.x += pan_x * (p - 0.5);
                    state.y += pan_y * (p - 0.5);
                }
                Fx::Origin(x, y) => state.origin = Some((*x, *y)),
                Fx::Shadow(shadow) => state.shadow = Some(shadow),
                Fx::Blend(mode) => state.blend = Some(mode),
                Fx::Grade { brightness, contrast, saturation } => state.grade = Some((*brightness, *contrast, *saturation)),
                Fx::ClipTo(shape) => state.clip = Some(shape),
                Fx::MaskTo(layer) => state.mask = Some(layer),
                Fx::Skew(x, y) => state.skew = (*x, *y),
                Fx::Pulse { target, amount, source } => {
                    let level = levels.of(*source);
                    // Scale and opacity multiply, so they pulse around 1.
                    let value = if matches!(target, Target::Scale | Target::ScaleX | Target::ScaleY | Target::Opacity) { 1.0 + amount * level } else { amount * level };
                    state.apply(*target, Val::Num(value));
                }
                Fx::Effect(effect) => state.effect = Some(effect),
                Fx::Show { from, to } => {
                    if t < *from || to.is_some_and(|to| t >= to) {
                        state.visible = false;
                    }
                }
            }
        }
        state
    }

    /// Opacity and scale multiply, so a fade in and a fade out on one layer both hold.
    /// Position, rotation and blur add up.
    fn apply(&mut self, target: Target, value: Val) {
        let number = match &value {
            Val::Num(n) => *n,
            _ => 0.0,
        };
        match target {
            Target::Opacity => self.opacity *= number.clamp(0.0, 1.0),
            Target::X => self.x += number,
            Target::Y => self.y += number,
            Target::Scale => {
                self.scale_x *= number;
                self.scale_y *= number;
            }
            Target::ScaleX => self.scale_x *= number,
            Target::ScaleY => self.scale_y *= number,
            Target::Rotate => self.rotate += number,
            Target::Blur => self.blur += number.max(0.0),
            Target::Reveal => self.reveal = self.reveal.min(number.clamp(0.0, 1.0)),
            Target::Attr(id) => {
                self.attrs.retain(|(existing, _)| *existing != id);
                self.attrs.push((id, value));
            }
        }
    }

    pub(super) fn transform(&self, origin: (f32, f32)) -> Option<String> {
        let moved = self.x != 0.0 || self.y != 0.0;
        let skewed = self.skew != (0.0, 0.0);
        let turned = self.rotate != 0.0 || self.scale_x != 1.0 || self.scale_y != 1.0 || skewed;
        if !moved && !turned {
            return None;
        }
        let (ox, oy) = self.origin.unwrap_or(origin);
        Some(if turned {
            format!(
                "translate({} {}) rotate({}) skewX({}) skewY({}) scale({} {}) translate({} {})",
                self.x + ox, self.y + oy, self.rotate, self.skew.0, self.skew.1, self.scale_x, self.scale_y, -ox, -oy
            )
        } else {
            format!("translate({} {})", self.x, self.y)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fx(list: Value) -> Vec<Fx> {
        let mut out = vec![];
        for effect in list.as_array().into_iter().flatten() {
            parse_fx(effect, &mut out);
        }
        out
    }

    fn state(fx: &[Fx], t: f32) -> State<'_> {
        State::at(fx, t, 10.0, Levels::default())
    }

    #[test]
    fn no_effects_leave_a_layer_as_it_is() {
        let none = fx(json!([]));
        let state = state(&none, 1.0);
        assert!(state.visible);
        assert_eq!(state.opacity, 1.0);
        assert_eq!(state.transform((100.0, 50.0)), None);
    }

    #[test]
    fn opacity_multiplies_and_position_adds_up() {
        let list = fx(json!([
            { "typeName": "Opacity", "props": { "value": 0.5 } },
            { "typeName": "Opacity", "props": { "value": 0.5 } },
            { "typeName": "Move", "props": { "x": 10, "y": 20 } },
            { "typeName": "Move", "props": { "x": 5 } },
        ]));
        let state = state(&list, 0.0);
        assert_eq!(state.opacity, 0.25);
        // Only moved: no need for an origin.
        assert_eq!(state.transform((100.0, 50.0)).as_deref(), Some("translate(15 20)"));
    }

    #[test]
    fn turning_happens_around_the_origin() {
        let list = fx(json!([{ "typeName": "Rotate", "props": { "degrees": 90 } }]));
        assert_eq!(state(&list, 0.0).transform((100.0, 50.0)).as_deref(), Some("translate(100 50) rotate(90) skewX(0) skewY(0) scale(1 1) translate(-100 -50)"));
        // An origin of its own wins over the layer's.
        let list = fx(json!([{ "typeName": "Scale", "props": { "x": 2, "originX": 0, "originY": 0 } }]));
        assert_eq!(state(&list, 0.0).transform((100.0, 50.0)).as_deref(), Some("translate(0 0) rotate(0) skewX(0) skewY(0) scale(2 2) translate(-0 -0)"));
    }

    #[test]
    fn show_hides_a_layer_outside_its_time() {
        let list = fx(json!([{ "typeName": "Show", "props": { "from": 1, "to": 2 } }]));
        assert!(!state(&list, 0.5).visible);
        assert!(state(&list, 1.0).visible);
        assert!(state(&list, 1.9).visible);
        assert!(!state(&list, 2.0).visible);
    }

    #[test]
    fn a_linear_loop_goes_there_and_back() {
        let list = fx(json!([{ "typeName": "Loop", "props": { "property": "x", "from": 0, "to": 10, "period": 2, "easing": "linear" } }]));
        assert_eq!(state(&list, 0.0).transform((0.0, 0.0)), None);
        assert_eq!(state(&list, 0.5).transform((0.0, 0.0)).as_deref(), Some("translate(5 0)"));
        assert_eq!(state(&list, 1.0).transform((0.0, 0.0)).as_deref(), Some("translate(10 0)"));
        assert_eq!(state(&list, 1.5).transform((0.0, 0.0)).as_deref(), Some("translate(5 0)"));
    }

    #[test]
    fn unknown_effects_and_properties_are_skipped() {
        assert!(fx(json!([{ "typeName": "Sparkle", "props": {} }, { "typeName": "Pulse", "props": { "amount": 1 } }, { "typeName": "Blend", "props": { "mode": "Screen;" } }])).is_empty());
    }
}
