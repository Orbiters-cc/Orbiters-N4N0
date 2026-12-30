//! A picture of the person's own on the phone's screen, for `eyes-on-phone`: one plane as large as the screen, which shines as a screen
//! does. It is kept as any model of theirs is ([`crate::kept`]).
use crate::thing::{Material, Mesh, Picture};
use glam::{Vec3, vec2, vec3, vec4};
use std::sync::Arc;

/// The phone's, in hip heights; its screen looks to -z.
pub const ACROSS: f32 = 0.0792;
pub const TALL: f32 = 0.160;
/// How many pixels are kept of it: more than are ever seen.
pub const PIXELS: (u32, u32) = (396, 800);

#[derive(Debug)]
pub struct Screen {
    pub mesh: Arc<Mesh>,
    /// Another number for another picture.
    pub key: u64,
}

/// The screen with that on it: four bytes a pixel, [`PIXELS`] of them. None where they are not that many.
pub fn with(rgba: Vec<u8>) -> Option<Arc<Mesh>> {
    let picture = Picture::new(PIXELS.0, PIXELS.1, rgba)?;
    let corner = |x: f32, y: f32| vec3((x - 0.5) * ACROSS, (0.5 - y) * TALL, 0.0);
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    Some(
        Mesh {
            positions: corners.map(|(x, y)| corner(x, y)).to_vec(),
            normals: vec![-Vec3::Z; 4],
            uvs: corners.map(|(x, y)| vec2(x, y)).to_vec(),
            indices: vec![0, 1, 2, 0, 2, 3],
            materials: vec![Material { picture: Some(picture), color: vec4(0.12, 0.12, 0.12, 1.0), glow: Vec3::splat(0.55), rough: 0.35, ..Material::default() }],
            ..Mesh::default()
        }
        .new(),
    )
}

impl Screen {
    /// None where there is no picture on it.
    pub fn new(mesh: &Mesh) -> Option<Self> {
        let (pixels, _, _) = mesh.materials.first()?.picture.as_ref()?.levels.first()?;
        let key = crate::extras::mark_of(pixels.iter().step_by(61).map(|p| f32::from(*p)));
        Some(Self { mesh: Arc::new(mesh.clone()), key })
    }
}
