//! Shaders: the wrapper layers hold, the uniforms and picture a script passes, and the
//! picture effects that redraw a layer.
use super::clip::ClipSpec;
use super::color::parse_color;
use super::context::Cx;
use super::props::{element, string};
use fframes::{Shader, ShaderUniforms};
use serde_json::Value;

/// `fframes::Shader` has no `Debug`, which `Scene` requires of everything it holds.
pub(super) struct ShaderLayer(pub(super) Shader);

impl std::fmt::Debug for ShaderLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shader({})", self.0.id())
    }
}

/// A value a script passes to its shader by name.
#[derive(Debug)]
pub(super) enum Uniform {
    Float(f32),
    Float2(f32, f32),
    Float3(f32, f32, f32),
    Float4(f32, f32, f32, f32),
    Int(i32),
}

pub(super) fn parse_uniform(value: &Value) -> Option<(String, Uniform)> {
    let (_, p) = element(value)?;
    let name = string(p, "name")?;
    let uniform = match p.get("value")? {
        Value::Number(n) if string(p, "type").as_deref() == Some("int") => Uniform::Int(n.as_f64()?.round() as i32),
        Value::Number(n) => Uniform::Float(n.as_f64()? as f32),
        Value::String(text) => {
            let c = parse_color(text)?;
            Uniform::Float4(c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, c[3])
        }
        Value::Array(list) => {
            let n: Vec<f32> = list.iter().filter_map(|item| item.as_f64().map(|n| n as f32)).collect();
            match n[..] {
                [a] => Uniform::Float(a),
                [a, b] => Uniform::Float2(a, b),
                [a, b, c] => Uniform::Float3(a, b, c),
                [a, b, c, d] => Uniform::Float4(a, b, c, d),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some((name, uniform))
}

/// The picture a Shader reads.
#[derive(Debug)]
pub(super) enum ShaderInput {
    Image(String),
    Clip(ClipSpec),
}

/// A shader from `effects` that redraws a picture, with its settings.
#[derive(Debug)]
pub(super) struct PictureEffect {
    pub(super) shader: ShaderLayer,
    pub(super) params: [f32; 4],
    pub(super) color: [f32; 4],
}

impl PictureEffect {
    /// `picture` redrawn by the effect, at the size of the layer it is on.
    pub(super) fn draw(&self, cx: &Cx<'_, '_, '_>, picture: &fframes::media::ImageData<'_>) -> fframes::media::ImageData<'static> {
        let [a, b, c, d] = self.params;
        let [red, green, blue, alpha] = self.color;
        let uniforms = ShaderUniforms::new()
            .float2("uImageSize", picture.metadata.width as f32, picture.metadata.height as f32)
            .float4("uParams", a, b, c, d)
            .float4("uColor", red / 255.0, green / 255.0, blue / 255.0, alpha)
            .image("iChannel0", picture);
        self.shader.0.draw(cx.frame, uniforms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn uniform(props: Value) -> Option<(String, Uniform)> {
        parse_uniform(&json!({ "typeName": "Uniform", "props": props }))
    }

    #[test]
    fn uniforms_by_the_shape_of_their_value() {
        assert!(matches!(uniform(json!({ "name": "uSpeed", "value": 2.5 })), Some((name, Uniform::Float(v))) if name == "uSpeed" && v == 2.5));
        assert!(matches!(uniform(json!({ "name": "uCount", "value": 2.6, "type": "int" })), Some((_, Uniform::Int(3)))));
        assert!(matches!(uniform(json!({ "name": "u", "value": [1] })), Some((_, Uniform::Float(v))) if v == 1.0));
        assert!(matches!(uniform(json!({ "name": "u", "value": [1, 2] })), Some((_, Uniform::Float2(a, b))) if (a, b) == (1.0, 2.0)));
        assert!(matches!(uniform(json!({ "name": "u", "value": [1, 2, 3] })), Some((_, Uniform::Float3(a, b, c))) if (a, b, c) == (1.0, 2.0, 3.0)));
        assert!(matches!(uniform(json!({ "name": "u", "value": [1, 2, 3, 4] })), Some((_, Uniform::Float4(a, b, c, d))) if (a, b, c, d) == (1.0, 2.0, 3.0, 4.0)));
    }

    #[test]
    fn a_colour_uniform_is_four_floats_from_0_to_1() {
        assert!(matches!(uniform(json!({ "name": "uTint", "value": "#ff0000" })), Some((_, Uniform::Float4(r, g, b, a))) if (r, g, b, a) == (1.0, 0.0, 0.0, 1.0)));
        assert!(matches!(uniform(json!({ "name": "uTint", "value": "rgba(255, 255, 0, 0.5)" })), Some((_, Uniform::Float4(r, g, b, a))) if (r, g, b, a) == (1.0, 1.0, 0.0, 0.5)));
    }

    #[test]
    fn uniforms_that_cannot_be_read_are_left_out() {
        assert!(uniform(json!({ "value": 1 })).is_none());
        assert!(uniform(json!({ "name": "u" })).is_none());
        assert!(uniform(json!({ "name": "u", "value": "red" })).is_none());
        assert!(uniform(json!({ "name": "u", "value": [] })).is_none());
        assert!(uniform(json!({ "name": "u", "value": [1, 2, 3, 4, 5] })).is_none());
        assert!(uniform(json!({ "name": "u", "value": true })).is_none());
        // Not an element node at all.
        assert!(parse_uniform(&json!({ "name": "u", "value": 1 })).is_none());
    }
}
