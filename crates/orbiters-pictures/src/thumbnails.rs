use crate::{holder::Thumbnailer, Kind};
use std::path::Path;

/// The thumbnails this computer makes for its other devices: a JPEG of at most 560 × 1120 of the photo, video frame or 3D
/// capture's own picture; decoded with limits (a picture over 16 384 a side or 512 MB of pixels is not decoded).
pub struct AppThumbs;

impl Thumbnailer for AppThumbs {
    fn thumbnail(&self, path: &Path, kind: Kind) -> Option<Vec<u8>> {
        let image = match kind {
            Kind::Video => {
                let (w, h, rgba) = orbiters_video::extract_thumbnail(path, 560).ok()?;
                let full = image::RgbaImage::from_raw(w, h, rgba)?;
                image::DynamicImage::ImageRgba8(full).thumbnail(560, 1120).to_rgb8()
            }
            Kind::Picture => {
                let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(16_384);
                limits.max_image_height = Some(16_384);
                limits.max_alloc = Some(512 << 20);
                reader.limits(limits);
                reader.decode().ok()?.thumbnail(560, 1120).to_rgb8()
            }
            Kind::Capture => {
                let (w, h, rgba) = orbiters_core::bundle::read_thumbnail(path)?;
                let full = image::RgbaImage::from_raw(w, h, rgba)?;
                image::DynamicImage::ImageRgba8(full).thumbnail(560, 1120).to_rgb8()
            }
        };
        let mut out = std::io::Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&image).ok()?;
        Some(out.into_inner())
    }
}
