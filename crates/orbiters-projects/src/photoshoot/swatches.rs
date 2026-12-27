//! Backend-independent card-picture store for the avatar thumbnail photoshoot studio.
//!
//! Responsibilities:
//! - Canonical swatch identity (`SwatchKey`) shared between the UI, the disk cache, and any render backend
//!   (Unity's `PhotoshootRemote` over `OPS1`, or a future standalone renderer).
//! - Local generation of static procedural swatches (all 9 built-in light spheres matching `PhotoshootIcons.CreateLightIcon`)
//!   and direct disk loading of static background images (from the project's Toolkit package or the user's library),
//!   so those tabs never wait on Unity.
//! - On-disk PNG caching for avatar-rendered pose icons and resized background thumbnails so reopening the studio
//!   shows card pictures immediately, with view-order prioritization and zero blocking on the UI thread.

use super::protocol::{
    BackgroundItemDto, CatalogPayload, LightItemDto, PoseItemDto, SwatchMetaPayload,
};
use super::worker::DecodedImage;
use image::imageops::FilterType;
use image::RgbaImage;
use ring::digest::{digest, SHA256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::UNIX_EPOCH;

/// Target pixel size for procedurally rendered light spheres (2× HiDPI for 58×58 tiles).
pub const LIGHT_ICON_SIZE: u32 = 116;
/// Target pixel size for cover-cropped background thumbnails (2× HiDPI for 84×58 tiles).
pub const BACKGROUND_THUMB_W: u32 = 168;
pub const BACKGROUND_THUMB_H: u32 = 116;

/// Which style tab / catalog group a swatch belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwatchKind {
    Pose,
    Light,
    Background,
}

impl SwatchKind {
    /// Parses a wire protocol `kind` string (accepting both `"background"` and legacy `"bg"`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pose" => Some(Self::Pose),
            "light" => Some(Self::Light),
            "background" | "bg" => Some(Self::Background),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pose => "pose",
            Self::Light => "light",
            Self::Background => "background",
        }
    }
}

/// Canonical, stable identity for one swatch card, independent of array indices and render backend.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SwatchKey {
    pub kind: SwatchKind,
    pub id: String,
}

impl SwatchKey {
    pub fn new(kind: SwatchKind, id: impl Into<String>) -> Self {
        Self { kind, id: id.into() }
    }

    /// Canonical key for a pose catalog item (matches `PhotoshootRemote.cs`).
    pub fn pose(item: &PoseItemDto) -> Self {
        let id = if item.asset_path.trim().is_empty() {
            "__default_pose".to_string()
        } else {
            normalize_path_key(&item.asset_path)
        };
        Self { kind: SwatchKind::Pose, id }
    }

    /// Canonical key for a light preset catalog item (matches `PhotoshootRemote.cs`).
    pub fn light(item: &LightItemDto, index: usize) -> Self {
        let id = if item.display_name.trim().is_empty() {
            format!("light_{index}")
        } else {
            item.display_name.trim().to_string()
        };
        Self { kind: SwatchKind::Light, id }
    }

    /// Canonical key for a background catalog item (matches `PhotoshootRemote.cs`).
    pub fn background(item: &BackgroundItemDto, index: usize) -> Self {
        let id = if !item.asset_path.trim().is_empty() {
            normalize_path_key(&item.asset_path)
        } else if !item.display_name.trim().is_empty() {
            item.display_name.trim().to_string()
        } else {
            format!("bg_{index}")
        };
        Self { kind: SwatchKind::Background, id }
    }

    /// Resolves an incoming wire `SwatchMetaPayload` (from Unity or another backend) into the canonical `SwatchKey`.
    ///
    /// Matches by normalized stable key first so inserting/removing custom items never misroutes swatches;
    /// falls back to `meta.index` when a sender uses legacy index keys (e.g. `"pose:0"`) or an empty key.
    pub fn resolve_meta(meta: &SwatchMetaPayload, catalog: Option<&CatalogPayload>) -> Option<Self> {
        let kind = SwatchKind::parse(&meta.kind).or_else(|| {
            let prefix = meta.key.split(':').next()?;
            SwatchKind::parse(prefix)
        })?;

        let raw_key = meta.key.trim();
        let norm_key = match kind {
            SwatchKind::Pose | SwatchKind::Background => normalize_path_key(raw_key),
            SwatchKind::Light => raw_key.to_string(),
        };

        if let Some(cat) = catalog {
            match kind {
                SwatchKind::Pose => {
                    if !norm_key.is_empty() {
                        if let Some(item) = cat.poses.iter().find(|p| {
                            let k = Self::pose(p);
                            keys_equal(kind, &k.id, &norm_key)
                        }) {
                            return Some(Self::pose(item));
                        }
                    }
                    if let Some(item) = cat.poses.get(meta.index) {
                        return Some(Self::pose(item));
                    }
                }
                SwatchKind::Light => {
                    if !norm_key.is_empty() {
                        if let Some((i, item)) = cat.lights.iter().enumerate().find(|(i, l)| {
                            let k = Self::light(l, *i);
                            keys_equal(kind, &k.id, &norm_key)
                        }) {
                            return Some(Self::light(item, i));
                        }
                    }
                    if let Some(item) = cat.lights.get(meta.index) {
                        return Some(Self::light(item, meta.index));
                    }
                }
                SwatchKind::Background => {
                    if !norm_key.is_empty() {
                        if let Some((i, item)) = cat.backgrounds.iter().enumerate().find(|(i, b)| {
                            let k = Self::background(b, *i);
                            keys_equal(kind, &k.id, &norm_key)
                        }) {
                            return Some(Self::background(item, i));
                        }
                    }
                    if let Some(item) = cat.backgrounds.get(meta.index) {
                        return Some(Self::background(item, meta.index));
                    }
                }
            }
        }

        if !norm_key.is_empty() {
            Some(Self { kind, id: norm_key })
        } else {
            Some(Self { kind, id: format!("{}_{}", kind.as_str(), meta.index) })
        }
    }
}

fn normalize_path_key(s: &str) -> String {
    s.trim().replace('\\', "/")
}

fn keys_equal(kind: SwatchKind, a: &str, b: &str) -> bool {
    match kind {
        SwatchKind::Light => a.eq_ignore_ascii_case(b),
        SwatchKind::Pose | SwatchKind::Background => {
            if cfg!(windows) || cfg!(target_os = "macos") {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        }
    }
}

/// Stable short hash identifying one avatar inside one Unity project for pose-icon disk caching.
pub fn avatar_cache_id(project: &Path, blueprint_id: &str, scene: &str, path: &str, name: &str) -> String {
    let input = format!(
        "{}\0{}\0{}\0{}\0{}",
        normalize_path_key(&project.to_string_lossy()).to_ascii_lowercase(),
        blueprint_id.trim(),
        normalize_path_key(scene).to_ascii_lowercase(),
        path.trim(),
        name.trim()
    );
    short_sha256(input.as_bytes())
}

fn short_sha256(data: &[u8]) -> String {
    let d = digest(&SHA256, data);
    let mut out = String::with_capacity(24);
    for b in &d.as_ref()[..12] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Default on-disk swatch cache directory under N4N0's app data folder.
pub fn default_cache_dir() -> PathBuf {
    crate::data_dir().join("Photoshoot").join("SwatchCache")
}

// ---- Local static light sphere renderer (exact match to PhotoshootIcons.CreateLightIcon) -------

struct LightPresetSpec {
    name: &'static str,
    ambient: [f32; 3],
    key_color: [f32; 3],
    key_intensity: f32,
    key_rotation: [f32; 3],
    fill_color: [f32; 3],
    fill_intensity: f32,
    fill_position: [f32; 3],
    rim_color: [f32; 3],
    rim_intensity: f32,
    rim_rotation: [f32; 3],
    rim2_color: [f32; 3],
    rim2_intensity: f32,
    rim2_rotation: [f32; 3],
}

/// All 9 built-in light presets from `Orbiters.Toolkit` `PhotoshootService.CreateLightPresets()`.
const BUILTIN_LIGHTS: [LightPresetSpec; 9] = [
    LightPresetSpec {
        name: "Studio Soft", // i18n: not shown (protocol light preset key)
        ambient: [0.34, 0.34, 0.36],
        key_color: [1.0, 1.0, 1.0],
        key_intensity: 1.15,
        key_rotation: [42.0, -34.0, 0.0],
        fill_color: [0.78, 0.86, 1.0],
        fill_intensity: 0.55,
        fill_position: [-1.9, 1.35, 2.2],
        rim_color: [0.82, 0.92, 1.0],
        rim_intensity: 0.55,
        rim_rotation: [145.0, 28.0, 0.0],
        rim2_color: [0.0, 0.0, 0.0],
        rim2_intensity: 0.0,
        rim2_rotation: [0.0, 0.0, 0.0],
    },
    LightPresetSpec {
        name: "Product Bright", // i18n: not shown (protocol light preset key)
        ambient: [0.45, 0.45, 0.45],
        key_color: [1.0, 1.0, 1.0],
        key_intensity: 1.35,
        key_rotation: [38.0, -12.0, 0.0],
        fill_color: [1.0, 1.0, 1.0],
        fill_intensity: 0.75,
        fill_position: [-1.6, 1.1, 2.0],
        rim_color: [0.76, 0.84, 1.0],
        rim_intensity: 0.35,
        rim_rotation: [150.0, 42.0, 0.0],
        rim2_color: [0.0, 0.0, 0.0],
        rim2_intensity: 0.0,
        rim2_rotation: [0.0, 0.0, 0.0],
    },
    LightPresetSpec {
        name: "Dramatic Rim", // i18n: not shown (protocol light preset key)
        ambient: [0.18, 0.18, 0.20],
        key_color: [1.0, 0.92, 0.82],
        key_intensity: 0.95,
        key_rotation: [48.0, -48.0, 0.0],
        fill_color: [0.58, 0.66, 1.0],
        fill_intensity: 0.25,
        fill_position: [-2.2, 1.0, 2.4],
        rim_color: [0.62, 0.86, 1.0],
        rim_intensity: 1.15,
        rim_rotation: [140.0, 34.0, 0.0],
        rim2_color: [0.0, 0.0, 0.0],
        rim2_intensity: 0.0,
        rim2_rotation: [0.0, 0.0, 0.0],
    },
    LightPresetSpec {
        name: "Warm Sunset", // i18n: not shown (protocol light preset key)
        ambient: [0.30, 0.24, 0.22],
        key_color: [1.0, 0.70, 0.46],
        key_intensity: 1.2,
        key_rotation: [34.0, -62.0, 0.0],
        fill_color: [0.62, 0.74, 1.0],
        fill_intensity: 0.35,
        fill_position: [-1.9, 1.25, 2.2],
        rim_color: [1.0, 0.82, 0.58],
        rim_intensity: 0.8,
        rim_rotation: [136.0, 48.0, 0.0],
        rim2_color: [0.0, 0.0, 0.0],
        rim2_intensity: 0.0,
        rim2_rotation: [0.0, 0.0, 0.0],
    },
    LightPresetSpec {
        name: "Cool Outdoor", // i18n: not shown (protocol light preset key)
        ambient: [0.30, 0.34, 0.40],
        key_color: [0.86, 0.94, 1.0],
        key_intensity: 1.05,
        key_rotation: [52.0, -26.0, 0.0],
        fill_color: [0.72, 0.82, 1.0],
        fill_intensity: 0.5,
        fill_position: [-1.7, 1.2, 2.3],
        rim_color: [0.78, 0.94, 1.0],
        rim_intensity: 0.65,
        rim_rotation: [150.0, 24.0, 0.0],
        rim2_color: [0.0, 0.0, 0.0],
        rim2_intensity: 0.0,
        rim2_rotation: [0.0, 0.0, 0.0],
    },
    LightPresetSpec {
        name: "High Key", // i18n: not shown (protocol light preset key)
        ambient: [0.62, 0.62, 0.64],
        key_color: [1.0, 1.0, 1.0],
        key_intensity: 1.1,
        key_rotation: [30.0, -8.0, 0.0],
        fill_color: [1.0, 1.0, 1.0],
        fill_intensity: 0.9,
        fill_position: [-1.4, 1.2, 2.0],
        rim_color: [1.0, 1.0, 1.0],
        rim_intensity: 0.45,
        rim_rotation: [150.0, 30.0, 0.0],
        rim2_color: [0.0, 0.0, 0.0],
        rim2_intensity: 0.0,
        rim2_rotation: [0.0, 0.0, 0.0],
    },
    LightPresetSpec {
        name: "Low Key", // i18n: not shown (protocol light preset key)
        ambient: [0.07, 0.07, 0.08],
        key_color: [1.0, 0.95, 0.88],
        key_intensity: 1.25,
        key_rotation: [28.0, -78.0, 0.0],
        fill_color: [0.6, 0.65, 0.8],
        fill_intensity: 0.06,
        fill_position: [-2.2, 1.0, 2.4],
        rim_color: [0.85, 0.9, 1.0],
        rim_intensity: 0.35,
        rim_rotation: [150.0, 60.0, 0.0],
        rim2_color: [0.0, 0.0, 0.0],
        rim2_intensity: 0.0,
        rim2_rotation: [0.0, 0.0, 0.0],
    },
    LightPresetSpec {
        name: "Cinematic Rim", // i18n: not shown (protocol light preset key)
        ambient: [0.04, 0.045, 0.06],
        key_color: [1.0, 0.93, 0.85],
        key_intensity: 0.85,
        key_rotation: [26.0, -80.0, 0.0],
        fill_color: [0.4, 0.5, 0.8],
        fill_intensity: 0.03,
        fill_position: [-2.0, 1.2, 2.4],
        rim_color: [0.35, 0.85, 1.0],
        rim_intensity: 0.55,
        rim_rotation: [165.0, 55.0, 0.0],
        rim2_color: [1.0, 0.6, 0.3],
        rim2_intensity: 0.45,
        rim2_rotation: [165.0, -55.0, 0.0],
    },
    LightPresetSpec {
        name: "Neon Night", // i18n: not shown (protocol light preset key)
        ambient: [0.07, 0.05, 0.12],
        key_color: [0.85, 0.5, 1.0],
        key_intensity: 0.7,
        key_rotation: [30.0, -70.0, 0.0],
        fill_color: [0.4, 0.3, 0.9],
        fill_intensity: 0.08,
        fill_position: [-2.0, 1.2, 2.4],
        rim_color: [0.2, 0.9, 1.0],
        rim_intensity: 0.6,
        rim_rotation: [160.0, 55.0, 0.0],
        rim2_color: [1.0, 0.3, 0.7],
        rim2_intensity: 0.5,
        rim2_rotation: [160.0, -55.0, 0.0],
    },
];

/// Unity's `Quaternion.Euler(rx, ry, rz) * Vector3.forward` (left-handed Y-X-Z intrinsic order).
fn euler_forward(rot_deg: [f32; 3]) -> [f32; 3] {
    let rx = rot_deg[0].to_radians();
    let ry = rot_deg[1].to_radians();
    let (sx, cx) = rx.sin_cos();
    let (sy, cy) = ry.sin_cos();
    normalize3([cx * sy, -sx, cx * cy])
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Unity's `Mathf.SmoothStep(from, to, t)`: Hermite interpolation between `from` and `to` for `t in [0, 1]`.
fn unity_smooth_step(from: f32, to: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let h = t * t * (3.0 - 2.0 * t);
    from + (to - from) * h
}

/// Renders one of the 9 built-in My Avatar / Toolkit light preset spheres locally without needing Unity.
/// Matches `PhotoshootIcons.CreateLightIcon` (`Editor/Photoshoot/PhotoshootIcons.cs`).
pub fn render_light_icon(display_name: &str, size: u32) -> Option<DecodedImage> {
    let spec = BUILTIN_LIGHTS
        .iter()
        .find(|l| l.name.eq_ignore_ascii_case(display_name.trim()))?;
    Some(render_light_spec(spec, size))
}

/// Whether `display_name` is one of the 9 static built-in light presets rendered locally by N4N0.
pub fn is_builtin_light(display_name: &str) -> bool {
    BUILTIN_LIGHTS
        .iter()
        .any(|l| l.name.eq_ignore_ascii_case(display_name.trim()))
}

fn render_light_spec(opt: &LightPresetSpec, size: u32) -> DecodedImage {
    let size = size.max(8);
    let key_dir = euler_forward(opt.key_rotation);
    let rim_dir = euler_forward(opt.rim_rotation);
    let rim2_dir = euler_forward(opt.rim2_rotation);
    let fill_sq = opt.fill_position[0] * opt.fill_position[0]
        + opt.fill_position[1] * opt.fill_position[1]
        + opt.fill_position[2] * opt.fill_position[2];
    let fill_dir = if fill_sq > 0.001 {
        normalize3(opt.fill_position)
    } else {
        normalize3([-0.5, 0.4, 1.0])
    };

    let neg_key = [-key_dir[0], -key_dir[1], -key_dir[2]];
    let neg_rim = [-rim_dir[0], -rim_dir[1], -rim_dir[2]];
    let neg_rim2 = [-rim2_dir[0], -rim2_dir[1], -rim2_dir[2]];

    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let aa_px = 2.0 / size as f32;

    for py in 0..size {
        // Top-down image row 0 corresponds to Unity Texture2D top (v = +1).
        let v = 1.0 - ((py as f32 + 0.5) / size as f32) * 2.0;
        for px in 0..size {
            let u = ((px as f32 + 0.5) / size as f32) * 2.0 - 1.0;
            let r2 = u * u + v * v;
            let r = r2.sqrt();
            if r >= 1.0 + aa_px {
                continue;
            }
            let r_clamped = r.min(1.0);
            let z = (1.0 - r_clamped * r_clamped).max(0.0).sqrt();
            let normal = normalize3([u / r.max(1.0), v / r.max(1.0), z]);

            let key = dot3(normal, neg_key).max(0.0) * opt.key_intensity;
            let fill = dot3(normal, fill_dir).max(0.0) * opt.fill_intensity;
            let rim = dot3(normal, neg_rim).max(0.0).powf(2.5) * opt.rim_intensity;
            let rim2 = if opt.rim2_intensity > 0.0 {
                dot3(normal, neg_rim2).max(0.0).powf(2.5) * opt.rim2_intensity
            } else {
                0.0
            };

            let edge = unity_smooth_step(0.72, 1.0, r_clamped);
            let shade = 1.0 - edge * 0.45;
            let mut rgb = [0.0_f32; 3];
            for c in 0..3 {
                let raw = opt.ambient[c] * 0.72
                    + opt.key_color[c] * key
                    + opt.fill_color[c] * fill
                    + opt.rim_color[c] * rim
                    + opt.rim2_color[c] * rim2;
                rgb[c] = (raw * shade).clamp(0.0, 1.0);
            }
            let mut alpha = unity_smooth_step(1.0, 0.88, r_clamped);
            // Smooth 1-pixel anti-aliasing on the silhouette rim.
            if r > 1.0 - aa_px {
                let cov = ((1.0 + aa_px - r) / (2.0 * aa_px)).clamp(0.0, 1.0);
                alpha *= cov;
            }

            let idx = ((py * size + px) * 4) as usize;
            rgba[idx] = (rgb[0] * 255.0).round() as u8;
            rgba[idx + 1] = (rgb[1] * 255.0).round() as u8;
            rgba[idx + 2] = (rgb[2] * 255.0).round() as u8;
            rgba[idx + 3] = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }

    DecodedImage { width: size, height: size, rgba }
}

// ---- Local static background image loading & cover-cropping -------------------------------------

/// Resolves a background `asset_path` (either a project-relative Unity path such as
/// `Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/forest.png` or an absolute user library path)
/// to a readable file on disk.
pub fn resolve_background_file(project_path: &Path, asset_path: &str) -> Option<PathBuf> {
    let trimmed = asset_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    let candidate = if p.is_absolute() {
        p.to_path_buf()
    } else {
        project_path.join(trimmed)
    };
    candidate.is_file().then_some(candidate)
}

/// Loads a background image directly from disk and cover-crops it to `(target_w, target_h)`.
pub fn load_background_thumb(file: &Path, target_w: u32, target_h: u32) -> Option<DecodedImage> {
    let bytes = std::fs::read(file).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let rgba_img = dyn_img.to_rgba8();
    let cropped = cover_crop_resize(&rgba_img, target_w, target_h);
    Some(DecodedImage {
        width: cropped.width(),
        height: cropped.height(),
        rgba: cropped.into_raw(),
    })
}

fn cover_crop_resize(img: &RgbaImage, target_w: u32, target_h: u32) -> RgbaImage {
    let (sw, sh) = img.dimensions();
    if sw == 0 || sh == 0 || target_w == 0 || target_h == 0 {
        return img.clone();
    }
    let src_aspect = sw as f32 / sh as f32;
    let dst_aspect = target_w as f32 / target_h as f32;
    let (cx, cy, cw, ch) = if src_aspect > dst_aspect {
        let cw = ((sh as f32 * dst_aspect).round() as u32).clamp(1, sw);
        ((sw - cw) / 2, 0, cw, sh)
    } else {
        let ch = ((sw as f32 / dst_aspect).round() as u32).clamp(1, sh);
        (0, (sh - ch) / 2, sw, ch)
    };
    let sub = image::imageops::crop_imm(img, cx, cy, cw, ch).to_image();
    image::imageops::resize(&sub, target_w, target_h, FilterType::Triangle)
}

// ---- On-disk swatch cache (all writes go through crate::disk) -----------------------------------

/// Persistent PNG cache for photoshoot card pictures (poses per avatar, resized backgrounds by file stamp).
#[derive(Clone, Debug)]
pub struct SwatchDiskCache {
    root: PathBuf,
}

impl SwatchDiskCache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn pose_path(&self, avatar_id: &str, key: &SwatchKey) -> PathBuf {
        let hash = short_sha256(key.id.to_ascii_lowercase().as_bytes());
        self.root.join("poses").join(avatar_id).join(format!("{hash}.png"))
    }

    pub fn background_path(&self, file: &Path, len: u64, mtime_nanos: u128) -> PathBuf {
        let stamp = format!(
            "{}\0{}\0{}",
            normalize_path_key(&file.to_string_lossy()).to_ascii_lowercase(),
            len,
            mtime_nanos
        );
        let hash = short_sha256(stamp.as_bytes());
        self.root.join("backgrounds").join(format!("{hash}.png"))
    }

    fn catalog_path(&self, avatar_id: &str) -> PathBuf {
        self.root.join("poses").join(avatar_id).join("catalog.json")
    }

    /// The card part of the catalog `avatar_id` had last (its poses, lights and backgrounds), when one was kept.
    pub fn read_catalog(&self, avatar_id: &str) -> Option<CatalogPayload> {
        serde_json::from_slice(&std::fs::read(self.catalog_path(avatar_id)).ok()?).ok()
    }

    /// Keeps the card part of `catalog` for the next opening (only when it changed).
    pub fn keep_catalog(&self, avatar_id: &str, catalog: &CatalogPayload) {
        let cards = CatalogPayload {
            poses: catalog.poses.clone(),
            lights: catalog.lights.clone(),
            backgrounds: catalog.backgrounds.clone(),
            ..Default::default()
        };
        let Ok(bytes) = serde_json::to_vec(&cards) else { return };
        let path = self.catalog_path(avatar_id);
        if std::fs::read(&path).ok().as_deref() != Some(&bytes[..]) {
            if let Some(parent) = path.parent() {
                let _ = crate::disk::create_dir_all(parent);
            }
            let _ = crate::disk::write(&path, bytes);
        }
    }

    /// The list of pose keys kept for `avatar_id` (one a line), beside their pictures.
    fn pose_keys_path(&self, avatar_id: &str) -> PathBuf {
        self.root.join("poses").join(avatar_id).join("keys.txt")
    }

    /// Notes that the picture of pose `key` is kept for `avatar_id`, so the renderer need not send it again.
    pub fn remember_pose(&self, avatar_id: &str, key: &SwatchKey) {
        let file = self.pose_keys_path(avatar_id);
        let mut keys: Vec<String> = std::fs::read_to_string(&file).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default();
        if keys.iter().any(|k| k.eq_ignore_ascii_case(&key.id)) {
            return;
        }
        keys.push(key.id.clone());
        let _ = crate::disk::write(&file, keys.join("\n"));
    }

    /// The poses whose pictures are kept for `avatar_id` and still current: the picture is there, made after `avatar_since`
    /// (when the avatar shown was last changed: its build's time), and the pose's file in `project` (when it is one there)
    /// did not change after it was kept. Sent with OpenAvatar: these are not rendered again.
    pub fn kept_poses(&self, project: &Path, avatar_id: &str, avatar_since: std::time::SystemTime) -> Vec<String> {
        let Ok(text) = std::fs::read_to_string(self.pose_keys_path(avatar_id)) else { return Vec::new() };
        text.lines()
            .filter(|k| !k.trim().is_empty())
            .filter(|k| {
                let key = SwatchKey::new(SwatchKind::Pose, *k);
                let Ok(kept) = std::fs::metadata(self.pose_path(avatar_id, &key)).and_then(|m| m.modified()) else { return false };
                if kept <= avatar_since {
                    return false;
                }
                match std::fs::metadata(project.join(k)).and_then(|m| m.modified()) {
                    Ok(changed) => changed <= kept,
                    Err(_) => true,
                }
            })
            .map(str::to_string)
            .collect()
    }

    pub fn read_png(&self, path: &Path) -> Option<DecodedImage> {
        let bytes = std::fs::read(path).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let (width, height) = img.dimensions();
        Some(DecodedImage { width, height, rgba: img.into_raw() })
    }

    pub fn write_png(&self, path: &Path, image: &DecodedImage) -> anyhow::Result<()> {
        let Some(rgba) = RgbaImage::from_raw(image.width, image.height, image.rgba.clone()) else {
            return Ok(());
        };
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(rgba).write_to(&mut buf, image::ImageFormat::Png)?;
        if let Some(parent) = path.parent() {
            crate::disk::create_dir_all(parent)?;
        }
        crate::disk::write(path, buf.into_inner())?;
        Ok(())
    }
}

fn file_stamp(file: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(file).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

// ---- Async view-ordered SwatchLoader (backend-independent) --------------------------------------

enum LoaderMsg {
    SetCatalog { catalog: CatalogPayload, active: SwatchKind },
    Prioritize { active: SwatchKind, visible: Vec<SwatchKey> },
    CachePose { key: SwatchKey, image: DecodedImage },
    Stop,
}

#[derive(Clone)]
enum LocalTask {
    Light { key: SwatchKey, display_name: String },
    Background { key: SwatchKey, asset_path: String },
    CachedPose { key: SwatchKey },
}

impl LocalTask {
    fn key(&self) -> &SwatchKey {
        match self {
            Self::Light { key, .. } | Self::Background { key, .. } | Self::CachedPose { key } => key,
        }
    }
}

/// Asynchronous, backend-independent swatch loader and disk cache writer.
///
/// The studio feeds it the `CatalogPayload`, tells it which tab / cards are currently in view,
/// and passes any backend-rendered swatch frames through `ingest_backend_swatch`.
pub struct SwatchLoader {
    tx: Sender<LoaderMsg>,
    rx: Receiver<(SwatchKey, DecodedImage)>,
    delivered_local: HashSet<SwatchKey>,
    handle: Option<JoinHandle<()>>,
}

impl SwatchLoader {
    pub fn start(
        cache_dir: PathBuf,
        project_path: PathBuf,
        avatar_id: String,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (tx, msg_rx) = mpsc::channel();
        let (out_tx, rx) = mpsc::channel();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(repaint);
        let handle = std::thread::Builder::new()
            .name("photoshoot-swatches".into())
            .spawn(move || {
                run_loader(SwatchDiskCache::new(cache_dir), project_path, avatar_id, msg_rx, out_tx, repaint);
            })
            .ok();
        Self { tx, rx, delivered_local: HashSet::new(), handle }
    }

    /// Announces the current catalog and active tab so local static icons, disk-cached poses,
    /// and local background images load immediately in view order.
    pub fn set_catalog(&self, catalog: CatalogPayload, active: SwatchKind) {
        let _ = self.tx.send(LoaderMsg::SetCatalog { catalog, active });
    }

    /// Reorders pending local work so visible cards in `active` load first.
    pub fn prioritize(&self, active: SwatchKind, visible: Vec<SwatchKey>) {
        let _ = self.tx.send(LoaderMsg::Prioritize { active, visible });
    }

    /// Single backend-independent entry point for a swatch delivered by Unity or another renderer.
    /// Returns `Some((canonical_key, image))` when the UI should upload the texture.
    pub fn ingest_backend_swatch(
        &mut self,
        meta: &SwatchMetaPayload,
        image: DecodedImage,
        catalog: Option<&CatalogPayload>,
    ) -> Option<(SwatchKey, DecodedImage)> {
        let key = SwatchKey::resolve_meta(meta, catalog)?;
        // Static built-in lights and already-loaded local backgrounds stay on their sharp local 2× images.
        if key.kind == SwatchKind::Light && is_builtin_light(&key.id) && self.delivered_local.contains(&key) {
            return None;
        }
        if key.kind == SwatchKind::Background && self.delivered_local.contains(&key) {
            return None;
        }
        if key.kind == SwatchKind::Pose {
            let _ = self.tx.send(LoaderMsg::CachePose { key: key.clone(), image: image.clone() });
        }
        Some((key, image))
    }

    /// Drains ready locally-generated / disk-cached swatches without blocking.
    pub fn drain(&mut self) -> Vec<(SwatchKey, DecodedImage)> {
        let mut out = Vec::new();
        while let Ok((key, img)) = self.rx.try_recv() {
            if key.kind != SwatchKind::Pose {
                self.delivered_local.insert(key.clone());
            }
            out.push((key, img));
        }
        out
    }

    /// Stops the background loader thread cleanly (useful in tests).
    pub fn stop_and_wait(mut self) {
        let _ = self.tx.send(LoaderMsg::Stop);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for SwatchLoader {
    fn drop(&mut self) {
        let _ = self.tx.send(LoaderMsg::Stop);
    }
}

fn run_loader(
    cache: SwatchDiskCache,
    project_path: PathBuf,
    avatar_id: String,
    rx: Receiver<LoaderMsg>,
    out: Sender<(SwatchKey, DecodedImage)>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let mut pending: VecDeque<LocalTask> = VecDeque::new();
    let mut done: HashSet<SwatchKey> = HashSet::new();
    let mut pending_keys: HashSet<SwatchKey> = HashSet::new();
    let mut active_tab = SwatchKind::Pose;
    let mut visible_order: HashMap<SwatchKey, usize> = HashMap::new();
    // The catalog this avatar had last time: its kept pictures are read before the renderer sends its own catalog, so they
    // are in with the first picture.
    if let Some(saved) = cache.read_catalog(&avatar_id) {
        enqueue_catalog(&saved, &done, &mut pending_keys, &mut pending);
        sort_pending(&mut pending, active_tab, &visible_order);
    }

    loop {
        // When idle, block until new work arrives; when busy, drain control messages first.
        let msg = if pending.is_empty() {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            }
        } else {
            rx.try_recv().ok()
        };

        if let Some(first) = msg {
            let mut batch = vec![first];
            while let Ok(more) = rx.try_recv() {
                batch.push(more);
            }
            for m in batch {
                match m {
                    LoaderMsg::Stop => return,
                    LoaderMsg::CachePose { key, image } => {
                        let path = cache.pose_path(&avatar_id, &key);
                        if cache.write_png(&path, &image).is_ok() {
                            cache.remember_pose(&avatar_id, &key);
                        }
                        done.insert(key);
                    }
                    LoaderMsg::SetCatalog { catalog, active } => {
                        cache.keep_catalog(&avatar_id, &catalog);
                        active_tab = active;
                        enqueue_catalog(&catalog, &done, &mut pending_keys, &mut pending);
                        sort_pending(&mut pending, active_tab, &visible_order);
                    }
                    LoaderMsg::Prioritize { active, visible } => {
                        active_tab = active;
                        visible_order.clear();
                        for (idx, k) in visible.into_iter().enumerate() {
                            visible_order.insert(k, idx);
                        }
                        sort_pending(&mut pending, active_tab, &visible_order);
                    }
                }
            }
        }

        let Some(task) = pending.pop_front() else { continue };
        let key = task.key().clone();
        pending_keys.remove(&key);
        if done.contains(&key) {
            continue;
        }

        let decoded = match task {
            LocalTask::Light { display_name, .. } => render_light_icon(&display_name, LIGHT_ICON_SIZE),
            LocalTask::Background { asset_path, .. } => {
                resolve_background_file(&project_path, &asset_path).and_then(|file| {
                    let stamp = file_stamp(&file);
                    if let Some((len, mtime)) = stamp {
                        let cp = cache.background_path(&file, len, mtime);
                        if let Some(hit) = cache.read_png(&cp) {
                            return Some(hit);
                        }
                        let loaded = load_background_thumb(&file, BACKGROUND_THUMB_W, BACKGROUND_THUMB_H)?;
                        let _ = cache.write_png(&cp, &loaded);
                        Some(loaded)
                    } else {
                        load_background_thumb(&file, BACKGROUND_THUMB_W, BACKGROUND_THUMB_H)
                    }
                })
            }
            LocalTask::CachedPose { .. } => {
                let cp = cache.pose_path(&avatar_id, &key);
                cache.read_png(&cp)
            }
        };

        if let Some(img) = decoded {
            done.insert(key.clone());
            if out.send((key, img)).is_ok() {
                (repaint)();
            }
        }
    }
}

fn enqueue_catalog(
    catalog: &CatalogPayload,
    done: &HashSet<SwatchKey>,
    pending_keys: &mut HashSet<SwatchKey>,
    pending: &mut VecDeque<LocalTask>,
) {
    for pose in &catalog.poses {
        let key = SwatchKey::pose(pose);
        if !done.contains(&key) && pending_keys.insert(key.clone()) {
            pending.push_back(LocalTask::CachedPose { key });
        }
    }
    for (i, light) in catalog.lights.iter().enumerate() {
        let key = SwatchKey::light(light, i);
        if !done.contains(&key) && pending_keys.insert(key.clone()) {
            pending.push_back(LocalTask::Light { key, display_name: light.display_name.clone() });
        }
    }
    for (i, bg) in catalog.backgrounds.iter().enumerate() {
        if bg.solid_color {
            continue;
        }
        let key = SwatchKey::background(bg, i);
        if !done.contains(&key) && pending_keys.insert(key.clone()) {
            pending.push_back(LocalTask::Background { key, asset_path: bg.asset_path.clone() });
        }
    }
}

fn sort_pending(
    pending: &mut VecDeque<LocalTask>,
    active: SwatchKind,
    visible: &HashMap<SwatchKey, usize>,
) {
    let mut vec: Vec<(usize, LocalTask)> = pending.drain(..).enumerate().collect();
    vec.sort_by_key(|(orig, task)| {
        let k = task.key();
        let in_active = if k.kind == active { 0usize } else { 1 };
        let vis_rank = visible.get(k).copied().unwrap_or(usize::MAX);
        (in_active, vis_rank, *orig)
    });
    pending.extend(vec.into_iter().map(|(_, t)| t));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn sample_catalog() -> CatalogPayload {
        CatalogPayload {
            avatar_name: "Astrorex".into(),
            blueprint_id: "avtr_123".into(),
            has_animator: true,
            poses: vec![
                PoseItemDto { display_name: "Default Pose".into(), asset_path: String::new(), custom: false },
                PoseItemDto {
                    display_name: "Bow".into(),
                    asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/bow_pose.anim".into(),
                    custom: false,
                },
                PoseItemDto {
                    display_name: "Custom".into(),
                    asset_path: r"C:\Users\Test\AppData\Local\Orbiters\Photoshoot\Poses\my.json".into(),
                    custom: true,
                },
            ],
            lights: vec![
                LightItemDto { display_name: "Studio Soft".into() },
                LightItemDto { display_name: "Neon Night".into() },
            ],
            backgrounds: vec![
                BackgroundItemDto { display_name: "Color".into(), asset_path: String::new(), solid_color: true, custom: false },
                BackgroundItemDto {
                    display_name: "Forest".into(),
                    asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/forest.png".into(),
                    solid_color: false,
                    custom: false,
                },
            ],
            ..Default::default()
        }
    }

    /// Regression test for the blank-cards root cause:
    /// Unity's `PhotoshootRemote.cs` sends `kind: "pose" | "light" | "background"` with
    /// `key: "__default_pose" | assetPath | displayName`, whereas the old UI looked up `"pose:{i}"`, `"light:{i}"`, `"bg:{i}"`.
    #[test]
    fn unity_wire_swatch_metadata_resolves_to_exact_catalog_keys() {
        let cat = sample_catalog();

        let default_pose = SwatchMetaPayload { kind: "pose".into(), index: 0, key: "__default_pose".into() };
        assert_eq!(SwatchKey::resolve_meta(&default_pose, Some(&cat)), Some(SwatchKey::pose(&cat.poses[0])));

        let bow_pose = SwatchMetaPayload {
            kind: "pose".into(),
            index: 1,
            key: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/bow_pose.anim".into(),
        };
        assert_eq!(SwatchKey::resolve_meta(&bow_pose, Some(&cat)), Some(SwatchKey::pose(&cat.poses[1])));

        // Windows backslashes normalize to the same canonical key.
        let custom_pose = SwatchMetaPayload {
            kind: "pose".into(),
            index: 2,
            key: "C:/Users/Test/AppData/Local/Orbiters/Photoshoot/Poses/my.json".into(),
        };
        assert_eq!(SwatchKey::resolve_meta(&custom_pose, Some(&cat)), Some(SwatchKey::pose(&cat.poses[2])));

        let light = SwatchMetaPayload { kind: "light".into(), index: 1, key: "Neon Night".into() };
        assert_eq!(SwatchKey::resolve_meta(&light, Some(&cat)), Some(SwatchKey::light(&cat.lights[1], 1)));

        let bg = SwatchMetaPayload {
            kind: "background".into(),
            index: 1,
            key: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/forest.png".into(),
        };
        assert_eq!(SwatchKey::resolve_meta(&bg, Some(&cat)), Some(SwatchKey::background(&cat.backgrounds[1], 1)));

        // Legacy index-based mock keys ("pose:0", "bg:1") still resolve cleanly via index fallback.
        let legacy = SwatchMetaPayload { kind: "pose".into(), index: 1, key: "pose:1".into() };
        assert_eq!(SwatchKey::resolve_meta(&legacy, Some(&cat)), Some(SwatchKey::pose(&cat.poses[1])));
        let legacy_bg = SwatchMetaPayload { kind: "bg".into(), index: 1, key: "bg:1".into() };
        assert_eq!(SwatchKey::resolve_meta(&legacy_bg, Some(&cat)), Some(SwatchKey::background(&cat.backgrounds[1], 1)));
    }

    #[test]
    fn all_nine_builtin_light_spheres_render_with_transparent_corners_and_distinct_colors() {
        let mut center_pixels = Vec::new();
        for spec in &BUILTIN_LIGHTS {
            let img = render_light_icon(spec.name, 64).expect(spec.name);
            assert_eq!((img.width, img.height), (64, 64));
            // Top-left corner is outside the unit sphere -> transparent.
            assert_eq!(img.rgba[3], 0, "{} corner must be transparent", spec.name);
            // Center pixel is opaque inside the sphere.
            let mid = ((32 * 64 + 32) * 4) as usize;
            assert!(img.rgba[mid + 3] > 240, "{} center must be opaque", spec.name);
            center_pixels.push((spec.name, [img.rgba[mid], img.rgba[mid + 1], img.rgba[mid + 2]]));
        }
        // High Key must be much brighter than Low Key, and Neon Night must have more blue than Warm Sunset.
        let high = center_pixels.iter().find(|(n, _)| *n == "High Key").unwrap().1;
        let low = center_pixels.iter().find(|(n, _)| *n == "Low Key").unwrap().1;
        assert!(high[0] > low[0] + 60, "High Key ({high:?}) should be brighter than Low Key ({low:?})");
        let warm = center_pixels.iter().find(|(n, _)| *n == "Warm Sunset").unwrap().1;
        let cool = center_pixels.iter().find(|(n, _)| *n == "Cool Outdoor").unwrap().1;
        assert!(warm[0] > warm[2], "Warm Sunset should be warm: {warm:?}");
        assert!(cool[2] >= cool[0], "Cool Outdoor should be cool: {cool:?}");
    }

    #[test]
    fn kept_pose_pictures_are_named_at_the_next_opening_and_shown_before_the_catalog() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("AvatarProj");
        let pose_file = project.join("Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/bow_pose.anim");
        std::fs::create_dir_all(pose_file.parent().unwrap()).unwrap();
        std::fs::write(&pose_file, "pose").unwrap();
        let cache_dir = tmp.path().join("cache");
        let avatar_id = avatar_cache_id(&project, "avtr_123", "Assets/Main.unity", "Astrorex", "Astrorex");
        let cat = sample_catalog();
        let bow_key = SwatchKey::pose(&cat.poses[1]);

        // First opening: the renderer sends the pose picture, which is kept with the catalog's cards.
        let mut first = SwatchLoader::start(cache_dir.clone(), project.clone(), avatar_id.clone(), || {});
        first.set_catalog(cat.clone(), SwatchKind::Pose);
        let meta = SwatchMetaPayload { kind: "pose".into(), index: 1, key: bow_key.id.clone() };
        first.ingest_backend_swatch(&meta, DecodedImage { width: 4, height: 4, rgba: vec![200; 64] }, Some(&cat)).unwrap();
        first.stop_and_wait();
        let cache = SwatchDiskCache::new(cache_dir.clone());
        let before = std::time::UNIX_EPOCH;
        assert_eq!(cache.kept_poses(&project, &avatar_id, before), vec![bow_key.id.clone()], "named so the renderer leaves it out");
        // The avatar built again after the picture was made: it is pictured again (a new outfit shows on the cards).
        std::thread::sleep(Duration::from_millis(30));
        assert!(cache.kept_poses(&project, &avatar_id, std::time::SystemTime::now()).is_empty(), "a newer build is pictured again");

        // Next opening: the kept picture comes before any catalog is sent (in with the first picture).
        let mut second = SwatchLoader::start(cache_dir.clone(), project.clone(), avatar_id.clone(), || {});
        let start = Instant::now();
        let mut got = None;
        while start.elapsed() < Duration::from_secs(4) && got.is_none() {
            got = second.drain().into_iter().find(|(k, _)| *k == bow_key);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(got.is_some(), "the kept pose picture is read without waiting for the catalog");
        second.stop_and_wait();

        // The pose file changed after its picture was kept: it is asked for again.
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(&pose_file, "pose, changed").unwrap();
        assert!(cache.kept_poses(&project, &avatar_id, before).is_empty(), "a changed pose is rendered again");
    }

    #[test]
    fn local_backgrounds_load_from_project_and_pose_swatches_persist_across_reopen() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("AvatarProj");
        let bg_dir = project.join("Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds");
        std::fs::create_dir_all(&bg_dir).unwrap();
        let bg_file = bg_dir.join("forest.png");
        let bg_img = RgbaImage::from_pixel(320, 180, image::Rgba([24, 140, 88, 255]));
        bg_img.save(&bg_file).unwrap();

        let cache_dir = tmp.path().join("cache");
        let avatar_id = avatar_cache_id(&project, "avtr_123", "Assets/Main.unity", "Astrorex", "Astrorex");
        let cat = sample_catalog();

        // First opening: lights and local backgrounds appear with zero Unity messages.
        let mut loader1 = SwatchLoader::start(cache_dir.clone(), project.clone(), avatar_id.clone(), || {});
        loader1.set_catalog(cat.clone(), SwatchKind::Background);

        let mut got = HashMap::new();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) && got.len() < 3 {
            for (k, img) in loader1.drain() {
                got.insert(k, img);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(got.contains_key(&SwatchKey::light(&cat.lights[0], 0)), "Studio Soft generated locally");
        assert!(got.contains_key(&SwatchKey::light(&cat.lights[1], 1)), "Neon Night generated locally");
        let bg_key = SwatchKey::background(&cat.backgrounds[1], 1);
        let bg_decoded = got.get(&bg_key).expect("forest.png loaded from disk");
        assert_eq!((bg_decoded.width, bg_decoded.height), (BACKGROUND_THUMB_W, BACKGROUND_THUMB_H));
        assert_eq!(&bg_decoded.rgba[..4], &[24, 140, 88, 255]);

        // Backend streams a pose swatch -> ingested and saved to disk cache.
        let pose_meta = SwatchMetaPayload {
            kind: "pose".into(),
            index: 1,
            key: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/bow_pose.anim".into(),
        };
        let pose_img = DecodedImage { width: 4, height: 4, rgba: vec![255; 4 * 4 * 4] };
        let ingested = loader1.ingest_backend_swatch(&pose_meta, pose_img, Some(&cat));
        let bow_key = SwatchKey::pose(&cat.poses[1]);
        assert_eq!(ingested.as_ref().map(|(k, _)| k), Some(&bow_key));

        // Built-in light sent by backend after local render is ignored (no redundant upload).
        let light_meta = SwatchMetaPayload { kind: "light".into(), index: 0, key: "Studio Soft".into() };
        let dummy = DecodedImage { width: 4, height: 4, rgba: vec![0; 64] };
        assert!(loader1.ingest_backend_swatch(&light_meta, dummy, Some(&cat)).is_none());

        loader1.stop_and_wait();

        // Second opening: the pose swatch loads straight from disk cache with zero backend messages!
        let mut loader2 = SwatchLoader::start(cache_dir, project, avatar_id, || {});
        loader2.set_catalog(cat.clone(), SwatchKind::Pose);

        let mut got2 = HashMap::new();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) && !got2.contains_key(&bow_key) {
            for (k, img) in loader2.drain() {
                got2.insert(k, img);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let cached = got2.get(&bow_key).expect("pose swatch loaded immediately from disk cache");
        assert_eq!((cached.width, cached.height), (4, 4));
        assert_eq!(&cached.rgba[..4], &[255, 255, 255, 255]);
        loader2.stop_and_wait();
    }
}
