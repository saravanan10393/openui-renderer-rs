//! Models read from `.glb` files in the media folder.
use super::{Props, media_file, pop, triple};
use crate::canvas::{num, string};
use fframes::three_d::{Model, Scene, Vec3, euler_deg, vec3};

/// A model from a `.glb` file, sized to fit and centred on its position.
pub(super) struct Model3D {
    model: Model,
    position: [f32; 3],
    rotation: [f32; 3],
    spin: [f32; 3],
    float: f32,
    /// Metres along its longest side.
    size: f32,
    start: f32,
    /// Index of the animation it plays, in a loop.
    animation: Option<usize>,
    speed: f32,
}

impl std::fmt::Debug for Model3D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Model3D")
    }
}

pub(super) fn model(p: &Props) -> Option<Model3D> {
    let file = string(p, "file")?;
    let made = match Model::from_gltf(&media_file(&file)?) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("Model3D {file} left out: {error}");
            return None;
        }
    };
    let animation = match string(p, "animation").as_deref() {
        Some("none") => None,
        Some(name) => made.animations.iter().position(|clip| clip.name == name).or((!made.animations.is_empty()).then_some(0)),
        None => (!made.animations.is_empty()).then_some(0),
    };
    Some(Model3D {
        model: made,
        position: triple(p, "position", [0.0, 1.0, 0.0]),
        rotation: triple(p, "rotation", [0.0, 0.0, 0.0]),
        spin: triple(p, "spin", [0.0, 0.0, 0.0]),
        float: num(p, "float").unwrap_or(0.0),
        size: num(p, "size").unwrap_or(2.0).max(0.01),
        start: num(p, "start").unwrap_or(0.0),
        animation,
        speed: num(p, "speed").unwrap_or(1.0),
    })
}

impl Model3D {
    pub(super) fn add(&self, scene: &mut Scene, t: f32) {
        if self.start > 0.0 && t <= self.start {
            return;
        }
        let instance = self.model.add_to(scene, None);
        if let Some(clip) = self.animation.and_then(|index| self.model.animations.get(index)) {
            let length = clip.duration.max(0.001);
            instance.play(scene, clip, (t * self.speed).rem_euclid(length));
        }
        let bounds = self.model.bounds();
        let extent = bounds.max - bounds.min;
        let scale = self.size / extent.x.max(extent.y).max(extent.z).max(1e-6) * if self.start > 0.0 { pop(t - self.start) } else { 1.0 };
        let [rx, ry, rz] = [0, 1, 2].map(|axis| self.rotation[axis] + self.spin[axis] * t);
        let rotation = euler_deg(rx, ry, rz);
        let [x, y, z] = self.position;
        let centre = (bounds.min + bounds.max) * 0.5;
        let root = &mut scene[instance.root];
        root.rotation = rotation;
        root.scale = Vec3::splat(scale);
        root.position = vec3(x, y + self.float * (t * 1.6 + x).sin(), z) - rotation * (centre * scale);
    }
}
