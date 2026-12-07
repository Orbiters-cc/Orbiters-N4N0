//! Evidence for the explicitly recorded sandbox turn. Write only the checked row's pixels.
use orbiters_openvr::mirror::EyePicture;
use std::path::{Path, PathBuf};

pub(super) fn directory() -> Option<PathBuf> {
    let root = std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").filter(|p| !p.is_empty())?;
    if !Path::new(&root).is_dir() {
        return None;
    }
    let sandbox = PathBuf::from(std::env::var_os("USERPROFILE")?).join(".orbiters-build/vr-sandbox").canonicalize().ok()?;
    let logs = PathBuf::from(std::env::var_os("ORBITERS_SANDBOX_LOGS")?).canonicalize().ok()?;
    if !logs.starts_with(sandbox) || !logs.join("translation-record.on").is_file() {
        return None;
    }
    let dir = logs.join("source-checks");
    std::fs::create_dir_all(&dir).ok()?;
    let dir = dir.canonicalize().ok()?;
    dir.starts_with(logs).then_some(dir)
}

pub(super) struct Record<'a> {
    pub dir: &'a Path,
    pub number: u64,
}

impl Record<'_> {
    pub fn note(&self, detail: std::fmt::Arguments<'_>) {
        super::note(&format!("source-check {}-{} {detail}", std::process::id(), self.number));
        // i18n: not shown
    }
    pub fn image(&self, row: u64, name: &str, w: u32, h: u32, rgba: &[u8]) {
        let path = self.dir.join(format!("{}-{}-{row}-{name}.png", std::process::id(), self.number));
        if let Err(e) = image::save_buffer(&path, rgba, w, h, image::ColorType::Rgba8) {
            self.note(format_args!("could not record {}: {e}", path.display()));
        }
    }
    pub fn patch(&self, row: u64, name: &str, p: &EyePicture, [x, y, w, h]: [u32; 4]) {
        let Some(x0) = x.checked_sub(p.from[0]) else { return };
        let Some(y0) = y.checked_sub(p.from[1]) else { return };
        if w == 0 || h == 0 || x0 + w > p.width || y0 + h > p.height {
            return;
        }
        let mut pixels = Vec::with_capacity((4 * w * h) as usize);
        for y in y0..y0 + h {
            let at = (4 * (y * p.width + x0)) as usize;
            pixels.extend_from_slice(&p.rgba[at..at + (4 * w) as usize]);
        }
        self.image(row, name, w, h, &pixels);
    }
}
