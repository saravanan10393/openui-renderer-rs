//! Paints (colours and gradients) and strokes.
use super::color::{parse_color, rgb};
use super::context::Cx;
use super::props::{element, items, num, string};
use super::svg::{at, el};
use serde_json::Value;

// ---------- Paint ----------

#[derive(Debug, Clone)]
pub(super) enum Paint {
    Color(String),
    Linear { colors: Vec<String>, angle: f32 },
    Radial { colors: Vec<String>, cx: f32, cy: f32, r: f32 },
}

impl Paint {
    pub(super) fn parse(value: Option<&Value>) -> Option<Paint> {
        let value = value?;
        if let Some(color) = value.as_str() {
            return Some(Paint::Color(color.to_owned()));
        }
        let (name, p) = element(value)?;
        let colors: Vec<String> = items(p, "colors").filter_map(Value::as_str).map(str::to_owned).collect();
        if colors.is_empty() {
            return None;
        }
        match name {
            "LinearGradient" => Some(Paint::Linear { colors, angle: num(p, "angle").unwrap_or(90.0) }),
            "RadialGradient" => Some(Paint::Radial {
                colors,
                cx: num(p, "cx").unwrap_or(0.5),
                cy: num(p, "cy").unwrap_or(0.5),
                r: num(p, "r").unwrap_or(0.5),
            }),
            _ => None,
        }
    }

    /// The attribute value for `fill` or `stroke`; gradients are added to `<defs>`.
    pub(super) fn reference<'a>(&self, cx: &mut Cx<'_, 'a, '_>) -> String {
        let (tag, colors, attrs) = match self {
            Paint::Color(color) => return color.clone(),
            Paint::Linear { colors, angle } => {
                let (sin, cos) = angle.to_radians().sin_cos();
                let attrs = vec![
                    at("x1", 0.5 - cos / 2.0),
                    at("y1", 0.5 - sin / 2.0),
                    at("x2", 0.5 + cos / 2.0),
                    at("y2", 0.5 + sin / 2.0),
                ];
                ("linearGradient", colors, attrs)
            }
            Paint::Radial { colors, cx, cy, r } => ("radialGradient", colors, vec![at("cx", *cx), at("cy", *cy), at("r", *r)]),
        };
        let id = cx.id();
        let last = (colors.len() - 1).max(1) as f32;
        let stops = colors
            .iter()
            .enumerate()
            .map(|(i, color)| {
                let mut stop = vec![at("offset", i as f32 / last)];
                match parse_color(color) {
                    Some(parsed) => {
                        stop.push(at("stop-color", rgb(parsed)));
                        stop.push(at("stop-opacity", parsed[3].clamp(0.0, 1.0)));
                    }
                    None => stop.push(at("stop-color", color.clone())),
                }
                el("stop", stop, vec![])
            })
            .collect();
        let mut all = vec![at("id", id.clone())];
        all.extend(attrs);
        cx.defs.push(el(tag, all, stops));
        format!("url(#{id})")
    }
}

#[derive(Debug)]
pub(super) struct Stroke {
    pub(super) paint: Paint,
    pub(super) width: f32,
    pub(super) dash: Option<String>,
    pub(super) cap: Option<String>,
}

impl Stroke {
    pub(super) fn parse(value: Option<&Value>) -> Option<Stroke> {
        let value = value?;
        if let Some(color) = value.as_str() {
            return Some(Stroke { paint: Paint::Color(color.to_owned()), width: 4.0, dash: None, cap: None });
        }
        let (_, p) = element(value)?;
        let dash: Vec<String> = items(p, "dash").filter_map(Value::as_f64).map(|v| v.to_string()).collect();
        Some(Stroke {
            paint: Paint::parse(p.get("color"))?,
            width: num(p, "width").unwrap_or(4.0),
            dash: (!dash.is_empty()).then(|| dash.join(" ")),
            cap: string(p, "cap").filter(|cap| matches!(cap.as_str(), "butt" | "round" | "square")),
        })
    }
}
