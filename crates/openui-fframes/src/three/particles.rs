//! Particles: many small lights and how they move.
use super::{Props, random, triple};
use crate::canvas::{num, string};
use fframes::three_d::{Blending, Node, Particle, Rgb, vec3};

#[derive(Debug, Clone, Copy)]
enum Motion {
    Drift,
    Rise,
    Fall,
    Orbit,
    Burst,
}

/// Many small lights: dust, stars, sparks, snow.
#[derive(Debug)]
pub(super) struct Particles3D {
    count: u32,
    color: Rgb,
    size: f32,
    position: [f32; 3],
    spread: [f32; 3],
    motion: Motion,
    speed: f32,
    start: f32,
    opacity: f32,
    seed: u32,
}

pub(super) fn particles(p: &Props) -> Particles3D {
    Particles3D {
        count: num(p, "count").unwrap_or(400.0).clamp(1.0, 20_000.0) as u32,
        color: Rgb::from(string(p, "color").unwrap_or_else(|| "#ffffff".into()).as_str()),
        size: num(p, "size").unwrap_or(0.03).max(0.001),
        position: triple(p, "position", [0.0, 1.0, 0.0]),
        spread: triple(p, "spread", [6.0, 3.0, 6.0]),
        motion: match string(p, "motion").as_deref() {
            Some("rise") => Motion::Rise,
            Some("fall") => Motion::Fall,
            Some("orbit") => Motion::Orbit,
            Some("burst") => Motion::Burst,
            _ => Motion::Drift,
        },
        speed: num(p, "speed").unwrap_or(1.0),
        start: num(p, "start").unwrap_or(0.0),
        opacity: num(p, "opacity").unwrap_or(1.0).clamp(0.0, 1.0),
        seed: num(p, "seed").unwrap_or(1.0) as u32,
    }
}

/// The phase of a full turn, as first written: the exact `TAU` would move every particle.
#[allow(clippy::approx_constant)]
const TURN: f32 = 6.283;

impl Particles3D {
    pub(super) fn node(&self, t: f32) -> Option<Node> {
        let since = t - self.start;
        if since < 0.0 {
            return None;
        }
        let [sx, sy, sz] = self.spread;
        let items = (0..self.count)
            .map(|i| {
                let r = |salt: u32| random(i, self.seed.wrapping_mul(31).wrapping_add(salt));
                // Where it rests, inside a box of the size of the spread around the centre.
                let (mut x, mut y, mut z) = ((r(1) - 0.5) * sx, (r(2) - 0.5) * sy, (r(3) - 0.5) * sz);
                let pace = self.speed * (0.5 + r(4));
                let mut opacity = self.opacity * (0.55 + 0.45 * (t * (1.0 + 2.0 * r(5)) + r(6) * TURN).sin());
                match self.motion {
                    Motion::Drift => {
                        x += 0.25 * (t * 0.4 * pace + r(7) * TURN).sin();
                        y += 0.2 * (t * 0.3 * pace + r(8) * TURN).sin();
                        z += 0.25 * (t * 0.35 * pace + r(9) * TURN).cos();
                    }
                    Motion::Rise | Motion::Fall => {
                        let way = if matches!(self.motion, Motion::Rise) { 1.0 } else { -1.0 };
                        y = (y + sy / 2.0 + way * since * 0.5 * pace).rem_euclid(sy.max(0.001)) - sy / 2.0;
                        x += 0.15 * (t * pace + r(7) * TURN).sin();
                        // Fades in and out at the ends of its path, so nothing pops.
                        opacity *= (1.0 - (y / (sy / 2.0).max(0.001)).abs()).clamp(0.0, 0.25) * 4.0;
                    }
                    Motion::Orbit => {
                        let (radius, angle) = (x.hypot(z).max(0.05), z.atan2(x) + since * 0.5 * pace / x.hypot(z).max(0.3));
                        (x, z) = (radius * angle.cos(), radius * angle.sin());
                    }
                    Motion::Burst => {
                        let out = 1.0 - (1.0 - (since * 0.6 * pace).clamp(0.0, 1.0)).powi(3);
                        (x, y, z) = (x * out, y * out - 0.4 * since * since * out, z * out);
                        opacity *= (1.6 - since * 0.5 * pace).clamp(0.0, 1.0);
                    }
                }
                let mut particle = Particle::new(vec3(x, y, z), self.size * (0.5 + r(10)), self.color);
                particle.opacity = opacity.clamp(0.0, 1.0);
                particle
            })
            .collect();
        let [x, y, z] = self.position;
        Some(Node::particles(items, Blending::Additive).at(x, y, z))
    }
}
