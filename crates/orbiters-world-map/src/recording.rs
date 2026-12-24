//! The map of a recording, under way or saved: its depth frames as they come, and all of them at once.

use crate::{DepthFrame, Map, V};
use orbiters_contracts::depth::{self, DepthLayout};
use orbiters_contracts::frame_record::{record_flags, FrameRecord, RECORD_SIZE};
use orbiters_contracts::manifest::{depth_file, DEPTH_DIR, FRAMES_FILE};
use orbiters_contracts::strip::flags;
use std::path::{Path, PathBuf};

/// Reads the depth frames of a recording under way: each one's record reaches `frames.bin` once its file is written
/// (orbiters_core::bundle flushes it then).
pub struct LiveDepth {
    dir: PathBuf,
    read: u64,
    layout: Option<DepthLayout>,
    /// Colour frames so far, and when the first and the last came, seconds.
    colour: (usize, f32, f32),
}

impl LiveDepth {
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), read: 0, layout: None, colour: (0, 0.0, 0.0) }
    }

    /// Colour frames a second, once there are enough to say: what a sweep's time is worth in views.
    pub fn colour_rate(&self) -> Option<f32> {
        let (n, first, last) = self.colour;
        (n >= 10 && last - first > 0.3).then(|| (n - 1) as f32 / (last - first))
    }

    /// Every depth frame that has come since the last call: its record, its layout and its grid of codes.
    pub fn each(&mut self, mut take: impl FnMut(&FrameRecord, &DepthLayout, &[u16])) {
        use std::io::{Read as _, Seek as _, SeekFrom};
        let Ok(mut file) = std::fs::File::open(self.dir.join(FRAMES_FILE)) else { return };
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(self.read)).is_err() || file.read_to_end(&mut bytes).is_err() {
            return;
        }
        let whole = bytes.len() - bytes.len() % RECORD_SIZE;
        self.read += whole as u64;
        for chunk in bytes[..whole].chunks_exact(RECORD_SIZE) {
            let Ok(record) = FrameRecord::from_bytes(chunk) else { continue };
            if record.has(record_flags::STRIP_OK) && flags::kind(record.strip_flags) == flags::KIND_COLOUR && flags::face(record.strip_flags) == 0 {
                let t = record.capture_time_ns as f32 / 1e9;
                self.colour = (self.colour.0 + 1, if self.colour.0 == 0 { t } else { self.colour.1 }, t);
            }
            if !record.has(record_flags::STRIP_OK) || !record.has(record_flags::DEPTH) || record.depth_index < 0 {
                continue;
            }
            // Named as orbiters_core::bundle::depth_file does.
            let path = self.dir.join(DEPTH_DIR).join(format!("{:06}.d16", record.depth_index)); // i18n: not shown
            let Ok(data) = std::fs::read(path) else { continue };
            let Ok(file) = depth_file::read_for_frame(&data, record.width, record.height) else { continue };
            if self.layout.as_ref().is_none_or(|l| (l.width, l.height) != (record.width, record.height)) {
                self.layout = DepthLayout::new(record.width, record.height);
            }
            let Some(layout) = &self.layout else { continue };
            take(&record, layout, &file.codes);
        }
    }
}

/// A recorded depth frame as the map takes it.
pub fn depth_frame(record: &FrameRecord, layout: &DepthLayout, codes: &[u16]) -> Option<DepthFrame> {
    let (gw, gh) = layout.grid_size();
    if codes.len() != (gw * gh) as usize {
        return None;
    }
    let m = &record.camera_to_world;
    if m.iter().chain(&record.projection).any(|v| !v.is_finite()) {
        return None;
    }
    let axes = [[m[0], m[4], m[8]], [m[1], m[5], m[9]], [m[2], m[6], m[10]]];
    let (w, h) = (layout.width as f32, layout.height as f32);
    let samples = (0..gh).flat_map(|gy| (0..gw).map(move |gx| (gx, gy))).filter_map(|(gx, gy)| {
        let code = codes[(gy * gw + gx) as usize];
        (code != depth::UNKNOWN).then(|| {
            let (x, y) = layout.grid_pixel(gx, gy);
            ([(x as f32 + 0.5) / w, (y as f32 + 0.5) / h], depth::dequantize(code).unwrap_or(f32::INFINITY))
        })
    });
    Some(DepthFrame::new(axes, [m[3], m[7], m[11]], record.projection, samples))
}

/// The map of a recording's folder, around `middle` (its first camera place without one), with what of it has come so far. `None`: it
/// has no depth frame.
pub fn map_of(dir: &Path, middle: Option<V>) -> Option<Map> {
    let mut map: Option<Map> = None;
    LiveDepth::new(dir).each(|record, layout, codes| {
        if let Some(frame) = depth_frame(record, layout, codes) {
            map.get_or_insert_with(|| Map::new(middle.unwrap_or(frame.eye))).add(&frame);
        }
    });
    map
}
