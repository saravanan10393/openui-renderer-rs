//! `Scene3D`: the items, lights, camera and floor of a 3D layer, read from the script and
//! drawn for a frame.
use super::model::{Model3D, model};
use super::object::{Object3D, object};
use super::particles::{Particles3D, particles};
use super::repeat::{Layout, Repeat3D};
use super::{Props, Surface, draft_scale, media_file, triple};
use crate::canvas::{element, items, num, string};
use fframes::media::ImageData;
use fframes::three_d::{
    Background, Bloom, Camera, Environment, EnvironmentMap, Fog, Geometry, Light, Material, Node, Reflector, Renderer, Rgb, Scene, Texture, euler_deg, vec3,
};
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
enum Item {
    Object(Object3D),
    Model(Box<Model3D>),
    Particles(Particles3D),
    Repeat(Box<Repeat3D>),
}

fn item(value: &Value, surfaces: &mut Vec<Surface>) -> Option<Item> {
    let (name, p) = element(value)?;
    Some(match name {
        "Model3D" => Item::Model(Box::new(model(p)?)),
        "Particles3D" => Item::Particles(particles(p)),
        "Repeat3D" => Item::Repeat(Box::new(Repeat3D {
            object: object(p.get("object")?, surfaces)?,
            count: num(p, "count").unwrap_or(9.0).clamp(1.0, 5000.0) as u32,
            layout: match string(p, "layout").as_deref() {
                Some("grid") => Layout::Grid,
                Some("wall") => Layout::Wall,
                Some("stack") => Layout::Stack,
                Some("ring") => Layout::Ring,
                Some("scatter") => Layout::Scatter,
                _ => Layout::Line,
            },
            spacing: triple(p, "spacing", [1.5, 1.5, 1.5]),
            columns: num(p, "columns").unwrap_or(0.0).max(0.0) as u32,
            radius: num(p, "radius").unwrap_or(3.0),
            stagger: num(p, "stagger").unwrap_or(0.0).max(0.0),
            seed: num(p, "seed").unwrap_or(1.0) as u32,
        })),
        _ => Item::Object(object(value, surfaces)?),
    })
}

#[derive(Debug)]
struct Camera3D {
    distance: f32,
    /// Distance at the end of the scene, for a slow push in or pull back.
    distance_to: Option<f32>,
    azimuth: f32,
    elevation: f32,
    /// Degrees a second around the target.
    orbit: f32,
    fov: f32,
    target: [f32; 3],
    /// How much what is nearer or farther than the target blurs.
    blur: f32,
}

impl Camera3D {
    fn parse(value: Option<&Value>) -> Camera3D {
        let empty = Props::new();
        let p = value.and_then(element).map_or(&empty, |(_, p)| p);
        Camera3D {
            distance: num(p, "distance").unwrap_or(6.0).max(0.2),
            distance_to: num(p, "distanceTo"),
            azimuth: num(p, "azimuth").unwrap_or(25.0),
            elevation: num(p, "elevation").unwrap_or(15.0).clamp(-89.0, 89.0),
            orbit: num(p, "orbit").unwrap_or(0.0),
            fov: num(p, "fov").unwrap_or(35.0).clamp(5.0, 120.0),
            target: triple(p, "target", [0.0, 0.5, 0.0]),
            blur: num(p, "blur").unwrap_or(0.0).max(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Floor {
    None,
    /// Invisible but for the shadows that fall on it: the layers behind show through.
    Shadow,
    Mirror,
}

struct Drawer(Renderer);

impl std::fmt::Debug for Drawer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Renderer")
    }
}

#[derive(Debug)]
pub struct Scene3D {
    objects: Vec<Item>,
    surfaces: Vec<Surface>,
    /// Textures of pictures, which stay the same from frame to frame.
    kept: Mutex<Vec<Option<Arc<Texture>>>>,
    environment: Option<(Arc<EnvironmentMap>, f32)>,
    /// How many moments of the frame are drawn and mixed, for the blur of fast motion.
    motion_blur: usize,
    lights: Vec<(Light, [f32; 3])>,
    camera: Camera3D,
    floor: Floor,
    floor_color: String,
    background: Option<String>,
    fog: Option<(String, f32)>,
    drawer: Drawer,
}

impl Scene3D {
    /// `width` and `height` are the layer's size in pixels.
    pub fn parse(p: &Props, width: f32, height: f32) -> Scene3D {
        let lights = items(p, "lights")
            .filter_map(|value| {
                let (_, p) = element(value)?;
                let color = string(p, "color").unwrap_or_else(|| "#ffffff".into());
                let position = triple(p, "position", [3.0, 6.0, 4.0]);
                let from = vec3(position[0], position[1], position[2]);
                let light = match string(p, "kind").as_deref() {
                    Some("point") => Light::point(color.as_str(), num(p, "intensity").unwrap_or(20.0), num(p, "reach").unwrap_or(30.0)),
                    Some("ambient") => Light::ambient(color.as_str(), num(p, "intensity").unwrap_or(0.4)),
                    _ => Light::sun(color.as_str(), num(p, "intensity").unwrap_or(3.0), from),
                };
                Some((light, position))
            })
            .collect::<Vec<_>>();
        let (width, height) = (width * draft_scale(), height * draft_scale());
        let mut renderer = Renderer::new((width.round() as u32).clamp(16, 3840), (height.round() as u32).clamp(16, 3840)).gpu();
        if let Some(strength) = num(p, "bloom").filter(|strength| *strength > 0.0) {
            renderer = renderer.bloom(Bloom { strength, ..Default::default() });
        }
        if let Some(exposure) = num(p, "exposure") {
            renderer = renderer.exposure(exposure);
        }
        let mut surfaces = vec![];
        let mut objects: Vec<Item> = items(p, "objects").filter_map(|value| item(value, &mut surfaces)).collect();
        for item in &mut objects {
            // A grid or a wall with no column count is as square as it can be.
            if let Item::Repeat(repeat) = item {
                if repeat.columns == 0 {
                    repeat.columns = match repeat.layout {
                        Layout::Grid | Layout::Wall => (repeat.count as f32).sqrt().ceil() as u32,
                        _ => repeat.count,
                    };
                }
            }
        }
        let environment = string(p, "environment").filter(|name| name != "studio").and_then(|file| {
            match EnvironmentMap::decode(&media_file(&file)?) {
                Ok(map) => Some((Arc::new(map), num(p, "environmentIntensity").unwrap_or(1.0))),
                Err(error) => {
                    eprintln!("Scene3D environment {file} left out: {error}");
                    None
                }
            }
        });
        Scene3D {
            kept: Mutex::new(vec![None; surfaces.len()]),
            surfaces,
            environment,
            motion_blur: num(p, "motionBlur").unwrap_or(0.0).clamp(0.0, 16.0) as usize,
            objects,
            lights,
            camera: Camera3D::parse(p.get("camera")),
            floor: match string(p, "floor").as_deref() {
                Some("none") => Floor::None,
                Some("mirror") => Floor::Mirror,
                _ => Floor::Shadow,
            },
            floor_color: string(p, "floorColor").unwrap_or_else(|| "#101418".into()),
            background: string(p, "background"),
            fog: string(p, "fog").map(|color| (color, num(p, "fogDensity").unwrap_or(0.06))),
            drawer: Drawer(renderer),
        }
    }

    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }

    /// The texture of a surface that does not change, made once.
    pub fn keep(&self, index: usize, make: impl FnOnce() -> Option<Arc<Texture>>) -> Option<Arc<Texture>> {
        let mut kept = self.kept.lock().ok()?;
        let slot = kept.get_mut(index)?;
        if slot.is_none() {
            *slot = make();
        }
        slot.clone()
    }

    /// The scene `t` seconds in, of `total`. `textures` has one entry for each surface.
    pub fn draw(&self, t: f32, total: f32, fps: f32, textures: &[Option<Arc<Texture>>]) -> ImageData<'static> {
        if self.motion_blur > 1 {
            // The shutter is open for half of the frame.
            return self.drawer.0.render_motion_blur(self.motion_blur, |offset| self.build(t + offset / fps.max(1.0) * 0.5, total, textures));
        }
        let (scene, camera) = self.build(t, total, textures);
        self.drawer.0.render(&scene, &camera)
    }

    fn build(&self, t: f32, total: f32, textures: &[Option<Arc<Texture>>]) -> (Scene, Camera) {
        let t = t.max(0.0);
        let mut scene = Scene::new().environment(match &self.environment {
            Some((map, intensity)) => Environment::map(map.clone(), *intensity),
            None => Environment::studio(),
        });
        match self.background.as_deref() {
            Some("environment") => scene = scene.background(Background::Environment { blur: 0.0 }),
            Some(color) => scene = scene.background(Background::Color(Rgb::from(color))),
            None => {}
        }
        match (&self.fog, self.floor) {
            (Some((color, density)), _) => scene = scene.fog(Fog::Exp2 { color: Rgb::from(color.as_str()), density: *density }),
            // A mirror floor would end in a hard edge at the horizon; let it fade into the dark instead.
            (None, Floor::Mirror) if self.environment.is_none() => {
                let color = self.background.as_deref().filter(|color| *color != "environment").unwrap_or(self.floor_color.as_str());
                scene = scene.fog(Fog::Exp2 { color: Rgb::from(color), density: 0.075 });
            }
            _ => {}
        }
        match self.floor {
            Floor::None => {}
            Floor::Shadow => {
                scene.add(Node::mesh(Geometry::floor(60.0, 60.0), Material::shadow_catcher(0.55)));
            }
            Floor::Mirror => {
                scene = scene.reflector(Reflector::floor());
                scene.add(Node::mesh(Geometry::floor(60.0, 60.0), Material::standard(self.floor_color.as_str()).roughness(0.15).reflection(0.6)));
            }
        }
        if self.lights.is_empty() {
            scene.add(Node::light(Light::sun("#ffffff", 3.0, vec3(3.0, 6.0, 4.0))));
        }
        for (light, [x, y, z]) in &self.lights {
            scene.add(Node::light(light.clone()).at(*x, *y, *z));
        }
        for item in &self.objects {
            match item {
                Item::Object(object) => {
                    if object.start > 0.0 && t <= object.start {
                        continue;
                    }
                    let ([x, y, z], [rx, ry, rz], scale) = object.pose(t);
                    let mut node = Node::mesh(object.geometry.clone(), object.material(textures)).at(x, y, z).scaled(scale);
                    node.rotation = euler_deg(rx, ry, rz);
                    scene.add(node);
                }
                Item::Model(model) => model.add(&mut scene, t),
                Item::Particles(particles) => {
                    if let Some(node) = particles.node(t) {
                        scene.add(node);
                    }
                }
                Item::Repeat(repeat) => {
                    if let Some(node) = repeat.node(t, textures) {
                        scene.add(node);
                    }
                }
            }
        }
        let look = &self.camera;
        let progress = if total > 0.0 { (t / total).clamp(0.0, 1.0) } else { 0.0 };
        let eased = progress * progress * (3.0 - 2.0 * progress);
        let distance = look.distance_to.map_or(look.distance, |to| look.distance + (to - look.distance) * eased);
        let target = vec3(look.target[0], look.target[1], look.target[2]);
        let mut camera = Camera::perspective(look.fov).orbit(target, distance, look.azimuth + look.orbit * t, look.elevation);
        if look.blur > 0.0 {
            camera = camera.focus_on(target, look.blur);
        }
        (scene, camera)
    }
}
