//! A made-up room seen through VRChat's desktop view (batch 1206), for measuring how translations follow their text: a box
//! with textured walls and flat panels at several distances, some with lines of text, drawn for any turn and place of the
//! view. Where each line truly is in a frame is known exactly ([`Room::line_box`]), which a recording of the game cannot give.

use crate::follow::Gray;
use crate::geometry::{add, cross, dot, normalized, scale, sub, V3};
use crate::view_track::{Lens, Pose};

/// A flat panel: its middle, its right and up axes (unit), its size in metres and its picture (stretched over it).
#[derive(Clone, Debug)]
pub struct Panel {
    pub centre: V3,
    pub right: V3,
    pub up: V3,
    pub size: [f32; 2],
    pub texture: Gray,
    /// Lines of text on it: their box in its picture, pixels (x, y, width, height).
    pub lines: Vec<[f32; 4]>,
}

/// How a frame is taken: its size, the view's field from top to bottom, its turn and its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub size: [u32; 2],
    pub fov_v_deg: f32,
    pub pose: Pose,
    pub eye: V3,
}

/// The room.
#[derive(Clone, Debug)]
pub struct Room {
    pub panels: Vec<Panel>,
    /// Half the box's side, metres.
    pub half: f32,
    seed: u32,
}

fn hash(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263) ^ (z as u32).wrapping_mul(2246822519) ^ seed.wrapping_mul(3266489917);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth noise over a plane, `z` telling planes apart: 0 to 1.
fn noise(u: f32, v: f32, z: i32, seed: u32) -> f32 {
    let (x0, y0) = (u.floor(), v.floor());
    let (fx, fy) = (u - x0, v - y0);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (x, y) = (x0 as i32, y0 as i32);
    let a = hash(x, y, z, seed) + (hash(x + 1, y, z, seed) - hash(x, y, z, seed)) * sx;
    let b = hash(x, y + 1, z, seed) + (hash(x + 1, y + 1, z, seed) - hash(x, y + 1, z, seed)) * sx;
    a + (b - a) * sy
}

impl Gray {
    /// A bilinear sample at `(x, y)`, clamped to the picture.
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let x = x.clamp(0.0, self.w as f32 - 1.001);
        let y = y.clamp(0.0, self.h as f32 - 1.001);
        let (x0, y0) = (x.floor() as u32, y.floor() as u32);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let top = self.at(x0, y0) as f32 * (1.0 - fx) + self.at(x1, y0) as f32 * fx;
        let bottom = self.at(x0, y1) as f32 * (1.0 - fx) + self.at(x1, y1) as f32 * fx;
        top * (1.0 - fy) + bottom * fy
    }
}

/// A panel's picture: a dark plate with lighter blotches, and short bars like letters in rows (its "lines").
pub fn plate(w: u32, h: u32, rows: u32, seed: u32) -> (Gray, Vec<[f32; 4]>) {
    let mut px = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let n = noise(x as f32 / 23.0, y as f32 / 23.0, 7, seed) * 0.6 + noise(x as f32 / 6.0, y as f32 / 6.0, 8, seed) * 0.4;
            px[(y * w + x) as usize] = (30.0 + 40.0 * n) as u8;
        }
    }
    let mut lines = Vec::new();
    let mut s = seed.wrapping_mul(2654435761).wrapping_add(99);
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let row_h = h / (rows + 1);
    for r in 0..rows {
        let y0 = row_h / 2 + r * row_h + row_h / 4;
        let tall = (row_h / 3).max(6);
        let x0 = w / 10 + next() % (w / 8);
        let width = w / 3 + next() % (w / 3);
        let mut x = x0;
        while x < x0 + width {
            // A letter: a few bars in a box `tall` high.
            let lw = tall / 2 + next() % (tall / 2);
            for _ in 0..3 {
                let (bx, vertical) = (x + next() % lw.max(1), next() % 2 == 0);
                let len = if vertical { tall } else { lw };
                let by = y0 + if vertical { 0 } else { next() % tall };
                for k in 0..len {
                    for t in 0..2 {
                        let (px_, py_) = if vertical { (bx + t, by + k) } else { (bx + k, by + t) };
                        if px_ < w && py_ < h {
                            px[(py_ * w + px_) as usize] = 220;
                        }
                    }
                }
            }
            x += lw + 2 + next() % 3;
        }
        lines.push([x0 as f32, y0 as f32, (x - x0) as f32, tall as f32 + 1.0]);
    }
    (Gray { w, h, px }, lines)
}

impl Room {
    /// A box room 4 m to a side with panels round the view: some near (1.5 m), some far (3.5 m), each with lines of text.
    pub fn panels(seed: u32) -> Self {
        let mut panels = Vec::new();
        let places: [(f32, f32, f32, [f32; 2]); 7] = [
            (0.0, 0.1, 2.4, [1.2, 0.8]),
            (0.7, -0.2, 3.2, [1.4, 0.9]),
            (-0.8, 0.25, 1.6, [0.7, 0.45]),
            (1.6, 0.0, 2.8, [1.1, 0.7]),
            (-1.7, -0.1, 3.4, [1.3, 0.8]),
            (2.8, 0.15, 2.2, [1.0, 0.6]),
            (-2.7, 0.0, 2.0, [0.9, 0.6]),
        ];
        for (i, (yaw, height, distance, size)) in places.iter().enumerate() {
            // Facing the middle, `distance` away towards `yaw` (radians, positive to the left as the view turns).
            let towards = [-yaw.sin(), 0.0, -yaw.cos()];
            let centre = add(scale(towards, *distance), [0.0, *height, 0.0]);
            let normal = scale(towards, -1.0);
            let up = [0.0, 1.0, 0.0];
            let right = normalized(cross(up, normal));
            let (texture, lines) = plate((size[0] * 220.0) as u32, (size[1] * 220.0) as u32, 3 + (i as u32 % 3), seed + i as u32 * 31);
            panels.push(Panel { centre, right, up, size: *size, texture, lines });
        }
        Self { panels, half: 4.0, seed }
    }

    /// What the view sees along direction `d` from `eye`: the nearest panel's picture, else the box's walls.
    pub fn look(&self, eye: V3, d: V3) -> f32 {
        let mut best = f32::MAX;
        let mut value = 0.0;
        for p in &self.panels {
            let normal = cross(p.right, p.up);
            let den = dot(d, normal);
            if den.abs() < 1e-6 {
                continue;
            }
            let t = dot(sub(p.centre, eye), normal) / den;
            if t <= 0.0 || t >= best {
                continue;
            }
            let hit = sub(add(eye, scale(d, t)), p.centre);
            let (u, v) = (dot(hit, p.right) / p.size[0] + 0.5, 0.5 - dot(hit, p.up) / p.size[1]);
            if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                best = t;
                value = p.texture.sample(u * p.texture.w as f32 - 0.5, v * p.texture.h as f32 - 0.5);
            }
        }
        if best < f32::MAX {
            return value;
        }
        // The walls: the box face the ray leaves through.
        let mut t_wall = f32::MAX;
        let mut face = 0;
        for k in 0..3 {
            if d[k].abs() > 1e-6 {
                let t = ((if d[k] > 0.0 { self.half } else { -self.half }) - eye[k]) / d[k];
                if t > 0.0 && t < t_wall {
                    t_wall = t;
                    face = k * 2 + usize::from(d[k] > 0.0);
                }
            }
        }
        let hit = add(eye, scale(d, t_wall));
        let (a, b) = match face / 2 {
            0 => (hit[1], hit[2]),
            1 => (hit[0], hit[2]),
            _ => (hit[0], hit[1]),
        };
        let n = noise(a * 3.0, b * 3.0, face as i32, self.seed) * 0.5 + noise(a * 11.0, b * 11.0, face as i32 + 10, self.seed) * 0.3 + noise(a * 37.0, b * 37.0, face as i32 + 20, self.seed) * 0.2;
        20.0 + 90.0 * n
    }

    /// A frame of the room as `shot` takes it.
    pub fn render(&self, shot: &Shot) -> Gray {
        let lens = Lens::new(shot.size, shot.fov_v_deg);
        let rows = shot.pose.rows();
        let (w, h) = (shot.size[0], shot.size[1]);
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let d = lens.direction(&rows, [x as f32 + 0.5, y as f32 + 0.5]);
                px.push(self.look(shot.eye, d).round().clamp(0.0, 255.0) as u8);
            }
        }
        Gray { w, h, px }
    }

    /// Where a point of the room shows in `shot`'s frame, pixels; `None` behind.
    pub fn project(&self, shot: &Shot, p: V3) -> Option<[f32; 2]> {
        let lens = Lens::new(shot.size, shot.fov_v_deg);
        let d = normalized(sub(p, shot.eye));
        lens.project(&shot.pose.rows(), d).map(|q| [q[0], q[1]])
    }

    /// A point of panel `panel`'s picture (pixels) in the room.
    pub fn point(&self, panel: usize, at: [f32; 2]) -> V3 {
        let p = &self.panels[panel];
        let (u, v) = (at[0] / p.texture.w as f32 - 0.5, 0.5 - at[1] / p.texture.h as f32);
        add(p.centre, add(scale(p.right, u * p.size[0]), scale(p.up, v * p.size[1])))
    }

    /// Where line `line` of panel `panel` shows in `shot`'s frame: the box round its corners, pixels (x0, y0, x1, y1); `None`
    /// behind the view.
    pub fn line_box(&self, shot: &Shot, panel: usize, line: usize) -> Option<[f32; 4]> {
        let l = self.panels[panel].lines[line];
        let corners = [[l[0], l[1]], [l[0] + l[2], l[1]], [l[0], l[1] + l[3]], [l[0] + l[2], l[1] + l[3]]];
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for c in corners {
            let q = self.project(shot, self.point(panel, c))?;
            b = [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])];
        }
        Some(b)
    }

    /// Where the middle of line `line` of panel `panel` shows in `shot`'s frame, pixels; `None` behind the view.
    pub fn line_centre(&self, shot: &Shot, panel: usize, line: usize) -> Option<[f32; 2]> {
        let l = self.panels[panel].lines[line];
        self.project(shot, self.point(panel, [l[0] + l[2] / 2.0, l[1] + l[3] / 2.0]))
    }
}
