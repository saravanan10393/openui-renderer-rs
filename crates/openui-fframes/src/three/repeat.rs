//! Copies of one object laid out together.
use super::object::Object3D;
use super::{pop, random};
use fframes::three_d::{Instances, Mat4, Node, Quat, Texture, Vec3, euler_deg, vec3};
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub(super) enum Layout {
    Line,
    Grid,
    Wall,
    Stack,
    Ring,
    Scatter,
}

/// Copies of one object, drawn together: a crowd, a pile, a ring of pillars.
#[derive(Debug)]
pub(super) struct Repeat3D {
    pub(super) object: Object3D,
    pub(super) count: u32,
    pub(super) layout: Layout,
    pub(super) spacing: [f32; 3],
    pub(super) columns: u32,
    pub(super) radius: f32,
    /// Seconds between one copy arriving and the next.
    pub(super) stagger: f32,
    pub(super) seed: u32,
}

impl Repeat3D {
    pub(super) fn node(&self, t: f32, textures: &[Option<Arc<Texture>>]) -> Option<Node> {
        let [dx, dy, dz] = self.spacing;
        let columns = self.columns.max(1);
        let rows = self.count.div_ceil(columns);
        let transforms: Vec<Mat4> = (0..self.count)
            .filter_map(|i| {
                let since = t - self.object.start - self.stagger * i as f32;
                let size = if self.stagger > 0.0 || self.object.start > 0.0 {
                    if since <= 0.0 {
                        return None;
                    }
                    pop(since)
                } else {
                    1.0
                };
                let (column, row) = ((i % columns) as f32, (i / columns) as f32);
                let across = column - (columns.min(self.count) as f32 - 1.0) / 2.0;
                let place = match self.layout {
                    Layout::Line => vec3((i as f32 - (self.count as f32 - 1.0) / 2.0) * dx, 0.0, 0.0),
                    Layout::Grid => vec3(across * dx, 0.0, (row - (rows as f32 - 1.0) / 2.0) * dz),
                    Layout::Wall => vec3(across * dx, row * dy, 0.0),
                    Layout::Stack => vec3(0.0, i as f32 * dy, 0.0),
                    Layout::Ring => {
                        let angle = i as f32 / self.count as f32 * std::f32::consts::TAU;
                        vec3(self.radius * angle.cos(), 0.0, self.radius * angle.sin())
                    }
                    Layout::Scatter => {
                        let (angle, far) = (random(i, self.seed) * std::f32::consts::TAU, random(i, self.seed + 7).sqrt() * self.radius);
                        vec3(far * angle.cos(), 0.0, far * angle.sin())
                    }
                };
                let turn = match self.layout {
                    // Each copy in a ring faces outward.
                    Layout::Ring => Quat::from_rotation_y(-(i as f32) / self.count as f32 * std::f32::consts::TAU),
                    Layout::Scatter => Quat::from_rotation_y(random(i, self.seed + 13) * std::f32::consts::TAU),
                    _ => Quat::IDENTITY,
                };
                Some(Mat4::from_scale_rotation_translation(Vec3::splat(size), turn, place))
            })
            .collect();
        if transforms.is_empty() {
            return None;
        }
        // The object's own arrival is spent on the copies; the group only moves and turns.
        let (position, rotation, _) = self.object.pose(t);
        let mut node = Node::instanced(self.object.geometry.clone(), self.object.material(textures), Instances::new(transforms))
            .at(position[0], position[1], position[2])
            .scaled(self.object.scale);
        node.rotation = euler_deg(rotation[0], rotation[1], rotation[2]);
        Some(node)
    }
}
