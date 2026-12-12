//! One 3D object: its shape, its material, and where it is at each moment.
use super::{Surface, has, pop, smooth, triple};
use crate::canvas::{element, items, num, string};
use fframes::three_d::{Geometry, Material, Texture};
use serde_json::Value;
use std::sync::Arc;

/// Fonts 3D text can be cut from, first one found.
const FONTS: &[&str] = &[
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "/System/Library/Fonts/Supplemental/Impact.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
    "C:\\Windows\\Fonts\\arialbd.ttf",
];

#[derive(Debug)]
pub(super) struct Object3D {
    pub(super) geometry: Arc<Geometry>,
    pub(super) material: Material,
    position: [f32; 3],
    rotation: [f32; 3],
    /// Degrees a second around each axis.
    spin: [f32; 3],
    /// Metres it bobs up and down.
    float: f32,
    pub(super) scale: f32,
    /// When it pops in, in seconds since the scene began.
    pub(super) start: f32,
    /// Index into the scene's surfaces of what is painted on it.
    surface: Option<usize>,
    /// Where it is at later moments, in order of time.
    moves: Vec<Move>,
}

/// A keyframe: where an object is `at` seconds into the scene. What it leaves out stays
/// as it was.
#[derive(Debug)]
struct Move {
    at: f32,
    position: Option<[f32; 3]>,
    rotation: Option<[f32; 3]>,
    scale: Option<f32>,
}

impl Object3D {
    /// Position, rotation in degrees and scale `t` seconds in.
    pub(super) fn pose(&self, t: f32) -> ([f32; 3], [f32; 3], f32) {
        let (mut position, mut rotation, mut scale, mut since) = (self.position, self.rotation, self.scale, 0.0);
        for step in &self.moves {
            let p = if step.at > since { smooth((t - since) / (step.at - since)) } else { f32::from(t >= step.at) };
            let mix = |from: [f32; 3], to: Option<[f32; 3]>| to.map_or(from, |to| [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * p));
            (position, rotation) = (mix(position, step.position), mix(rotation, step.rotation));
            scale = step.scale.map_or(scale, |to| scale + (to - scale) * p);
            if t < step.at {
                break;
            }
            since = step.at;
        }
        let bob = self.float * (t * 1.6 + self.position[0]).sin();
        (
            [position[0], position[1] + bob, position[2]],
            [0, 1, 2].map(|axis| rotation[axis] + self.spin[axis] * t),
            scale * if self.start > 0.0 { pop(t - self.start) } else { 1.0 },
        )
    }

    pub(super) fn material(&self, textures: &[Option<Arc<Texture>>]) -> Material {
        match self.surface.and_then(|index| textures.get(index).cloned().flatten()) {
            Some(texture) => self.material.clone().map(texture),
            None => self.material.clone(),
        }
    }
}

fn material(value: Option<&Value>) -> Material {
    let Some((_, p)) = value.and_then(element) else { return Material::standard("#d4d8e0").roughness(0.4) };
    let color = string(p, "color").unwrap_or_else(|| "#d4d8e0".into());
    let n = |key: &str| num(p, key);
    let mut made = match string(p, "kind").as_deref() {
        Some("metal") => Material::metal(color.as_str(), n("roughness").unwrap_or(0.25)),
        Some("glow") => Material::glow(color.as_str(), n("emissive").unwrap_or(3.0)),
        Some("unlit") => Material::unlit(color.as_str()),
        Some("glass") => Material::standard(color.as_str()).roughness(0.05).clearcoat(1.0).opacity(n("opacity").unwrap_or(0.35)).transparent(),
        _ => Material::standard(color.as_str()).roughness(n("roughness").unwrap_or(0.45)),
    };
    if let Some(metalness) = n("metalness") {
        made = made.metalness(metalness.clamp(0.0, 1.0));
    }
    if let (Some(roughness), false) = (n("roughness"), string(p, "kind").as_deref() == Some("metal")) {
        made = made.roughness(roughness.clamp(0.02, 1.0));
    }
    if let (Some(emissive), false) = (n("emissive"), string(p, "kind").as_deref() == Some("glow")) {
        made = made.emissive(color.as_str(), emissive.max(0.0));
    }
    if let (Some(opacity), false) = (n("opacity"), string(p, "kind").as_deref() == Some("glass")) {
        made = made.opacity(opacity.clamp(0.0, 1.0)).transparent();
    }
    if let Some(clearcoat) = n("clearcoat") {
        made = made.clearcoat(clearcoat.clamp(0.0, 1.0));
    }
    made
}

pub(super) fn object(value: &Value, surfaces: &mut Vec<Surface>) -> Option<Object3D> {
    let (_, p) = element(value)?;
    let surface = p.get("material").and_then(element).and_then(|(_, material)| material.get("texture")).and_then(Surface::parse).map(|surface| {
        surfaces.push(surface);
        surfaces.len() - 1
    });
    let mut moves: Vec<Move> = items(p, "moves")
        .filter_map(|value| {
            let (_, p) = element(value)?;
            Some(Move {
                at: num(p, "at")?.max(0.0),
                position: has(p, "position").then(|| triple(p, "position", [0.0; 3])),
                rotation: has(p, "rotation").then(|| triple(p, "rotation", [0.0; 3])),
                scale: num(p, "scale"),
            })
        })
        .collect();
    moves.sort_by(|a, b| a.at.total_cmp(&b.at));
    let [a, b, c] = triple(p, "size", [1.0, 1.0, 1.0]);
    let geometry = match string(p, "shape")?.as_str() {
        "box" => Geometry::rounded_box(a, b, c, a.min(b).min(c) * 0.06, 4),
        "sphere" => Geometry::sphere(a * 0.5, 64, 40),
        "cylinder" => Geometry::cylinder(a * 0.5, a * 0.5, b, 64),
        "cone" => Geometry::cone(a * 0.5, b, 64),
        "capsule" => Geometry::capsule(a * 0.5, b, 12, 48),
        "torus" => Geometry::torus(a * 0.5, (b * 0.5).min(a * 0.24), 32, 96),
        "ring" => Geometry::ring(b.min(a * 0.9) * 0.5, a * 0.5, 96),
        "plane" => Geometry::plane(a, b),
        "gem" => Geometry::icosahedron(a * 0.5, 0).flat(),
        "text" => {
            let font = FONTS.iter().find_map(|path| std::fs::read(path).ok())?;
            let words = string(p, "text")?;
            let made = Geometry::text(&font, &words, a, b.min(a) * 0.35, a * 0.02).ok()?;
            // Text starts at its left edge on the baseline; centre it on its position.
            let bounds = made.bounds();
            made.translate(-(bounds.min.x + bounds.max.x) / 2.0, -(bounds.min.y + bounds.max.y) / 2.0, 0.0)
        }
        _ => return None,
    };
    Some(Object3D {
        geometry: Arc::new(geometry),
        material: material(p.get("material")),
        position: triple(p, "position", [0.0, 0.5, 0.0]),
        rotation: triple(p, "rotation", [0.0, 0.0, 0.0]),
        spin: triple(p, "spin", [0.0, 0.0, 0.0]),
        float: num(p, "float").unwrap_or(0.0),
        scale: num(p, "scale").unwrap_or(1.0),
        start: num(p, "start").unwrap_or(0.0),
        surface,
        moves,
    })
}
