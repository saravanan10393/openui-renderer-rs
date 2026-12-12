//! Colours: reading the ones a script writes, and writing them back for SVG.

/// Colours that get animated or split into colour + opacity are read here; anything this
/// does not understand is passed to the SVG renderer as written.
pub(super) fn parse_color(text: &str) -> Option<[f32; 4]> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let digits: Vec<f32> = hex.chars().map(|c| c.to_digit(16).unwrap_or(0) as f32).collect();
        return match digits.len() {
            3 | 4 => Some([
                digits[0] * 17.0,
                digits[1] * 17.0,
                digits[2] * 17.0,
                digits.get(3).map_or(1.0, |a| a * 17.0 / 255.0),
            ]),
            6 | 8 => Some([
                digits[0] * 16.0 + digits[1],
                digits[2] * 16.0 + digits[3],
                digits[4] * 16.0 + digits[5],
                if digits.len() == 8 { (digits[6] * 16.0 + digits[7]) / 255.0 } else { 1.0 },
            ]),
            _ => None,
        };
    }
    if let Some(body) = text.strip_prefix("rgba(").or_else(|| text.strip_prefix("rgb(")) {
        let parts: Vec<f32> = body
            .trim_end_matches(')')
            .split([',', ' ', '/'])
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.trim().parse().ok())
            .collect();
        if parts.len() >= 3 {
            return Some([parts[0], parts[1], parts[2], parts.get(3).copied().unwrap_or(1.0)]);
        }
        return None;
    }
    match text.as_str() {
        "white" => Some([255.0, 255.0, 255.0, 1.0]),
        "black" => Some([0.0, 0.0, 0.0, 1.0]),
        "transparent" | "none" => Some([0.0, 0.0, 0.0, 0.0]),
        _ => None,
    }
}

pub(super) fn rgb(color: [f32; 4]) -> String {
    let channel = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", channel(color[0]), channel(color[1]), channel(color[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours() {
        assert_eq!(parse_color("#fff"), Some([255.0, 255.0, 255.0, 1.0]));
        assert_eq!(parse_color("#f00"), Some([255.0, 0.0, 0.0, 1.0]));
        assert_eq!(parse_color("#abc8"), Some([170.0, 187.0, 204.0, 8.0 * 17.0 / 255.0]));
        assert_eq!(parse_color("  #FF8000 "), Some([255.0, 128.0, 0.0, 1.0]));
        assert_eq!(parse_color("#00000080"), Some([0.0, 0.0, 0.0, 128.0 / 255.0]));
        // Five digits is no colour, nor is anything that is not a hex digit.
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#ggg"), None);
    }

    #[test]
    fn rgb_functions() {
        assert_eq!(parse_color("rgba(10, 20, 30, 0.5)"), Some([10.0, 20.0, 30.0, 0.5]));
        assert_eq!(parse_color("rgb(1 2 3 / 0.25)"), Some([1.0, 2.0, 3.0, 0.25]));
        assert_eq!(parse_color("RGB(1,2,3)"), Some([1.0, 2.0, 3.0, 1.0]));
        assert_eq!(parse_color("rgb(1,2)"), None);
    }

    #[test]
    fn named_colours() {
        assert_eq!(parse_color(" White "), Some([255.0, 255.0, 255.0, 1.0]));
        assert_eq!(parse_color("black"), Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(parse_color("transparent"), Some([0.0, 0.0, 0.0, 0.0]));
        assert_eq!(parse_color("none"), Some([0.0, 0.0, 0.0, 0.0]));
        // Other names are left for the SVG renderer.
        assert_eq!(parse_color("red"), None);
    }

    #[test]
    fn rgb_writes_hex_without_alpha() {
        assert_eq!(rgb([255.0, 128.0, 0.0, 0.3]), "#ff8000");
        assert_eq!(rgb([300.0, -5.0, 15.6, 1.0]), "#ff0010");
    }
}
