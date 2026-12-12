//! Text: its style, one drawn line, and the number formatter counters use.
use super::context::Cx;
use super::paint::Paint;
use super::props::{num, string};
use super::svg::{at, el, text_node};
use super::{DEFAULT_FONT, Node, Props, h, w};
use fframes::FontQuery;
use serde_json::Value;

/// What a Text does when it is too big for its box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Fit {
    Wrap,
    Shrink,
    Ellipsis,
}

#[derive(Debug, Clone)]
pub(super) struct TextStyle {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) size: f32,
    pub(super) paint: Paint,
    pub(super) anchor: &'static str,
    pub(super) family: String,
    pub(super) weight: u16,
    pub(super) italic: bool,
    pub(super) letter_spacing: Option<f32>,
}

impl TextStyle {
    pub(super) fn parse(p: &Props) -> TextStyle {
        TextStyle {
            x: num(p, "x").unwrap_or(w() / 2.0),
            y: num(p, "y").unwrap_or(h() / 2.0),
            size: num(p, "size").unwrap_or(64.0).clamp(4.0, 1000.0),
            paint: Paint::parse(p.get("fill")).unwrap_or_else(|| Paint::Color("#ffffff".into())),
            anchor: match p.get("align").and_then(Value::as_str) {
                Some("left") | Some("start") => "start",
                Some("right") | Some("end") => "end",
                _ => "middle",
            },
            family: string(p, "font").unwrap_or_else(|| DEFAULT_FONT.into()),
            weight: num(p, "weight").unwrap_or(600.0).clamp(100.0, 900.0) as u16,
            italic: p.get("italic").and_then(Value::as_bool).unwrap_or(false),
            letter_spacing: num(p, "letterSpacing"),
        }
    }

    pub(super) fn query(&self) -> FontQuery<'_> {
        FontQuery { family: &self.family, size: self.size as usize, weight: self.weight, ..Default::default() }
    }

    pub(super) fn line<'a>(&self, cx: &mut Cx<'_, 'a, '_>, fill: &str, y: f32, text: String) -> Node<'a> {
        let _ = cx;
        el(
            "text",
            vec![
                at("x", self.x.to_string()),
                at("y", y.to_string()),
                at("text-anchor", self.anchor),
                at("font-family", self.family.clone()),
                at("font-weight", self.weight as f32),
                at("font-size", self.size),
                at("fill", fill.to_owned()),
                self.italic.then(|| at("font-style", "italic")).flatten(),
                self.letter_spacing.and_then(|spacing| at("letter-spacing", spacing)),
            ],
            vec![text_node(text)],
        )
    }
}

/// `1234567.5` -> `1,234,567.5`
pub(super) fn grouped(value: f32, decimals: usize) -> String {
    let text = format!("{:.*}", decimals, value.abs());
    let (whole, fraction) = text.split_once('.').map_or((text.as_str(), None), |(w, f)| (w, Some(f)));
    let mut out = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    if value < 0.0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn grouped_separates_thousands() {
        assert_eq!(grouped(1234567.5, 1), "1,234,567.5");
        assert_eq!(grouped(1000.0, 0), "1,000");
        assert_eq!(grouped(999.0, 0), "999");
        assert_eq!(grouped(12.0, 0), "12");
        assert_eq!(grouped(100000.0, 0), "100,000");
    }

    #[test]
    fn grouped_keeps_decimals_and_sign() {
        assert_eq!(grouped(0.5, 2), "0.50");
        assert_eq!(grouped(1234.25, 2), "1,234.25");
        assert_eq!(grouped(-1234.0, 0), "-1,234");
        assert_eq!(grouped(-2500.5, 1), "-2,500.5");
    }
}
