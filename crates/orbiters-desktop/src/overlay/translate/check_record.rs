//! Evidence for the explicitly recorded sandbox turn. Write only the checked row's pixels.
use orbiters_openvr::mirror::EyePicture;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Weak;
use std::time::Instant;

const MAX_FILES: usize = 512;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The recording owns the only long-lived strong reference. A pending OCR result cannot extend it.
pub(super) fn active(window: &Weak<Instant>) -> bool {
    window.upgrade().is_some_and(|until| Instant::now() < *until)
}

fn make_room(dir: &Path, incoming: u64, max_files: usize, max_bytes: u64) -> io::Result<()> {
    if incoming > max_bytes || max_files == 0 {
        return Err(io::Error::other("patch exceeds the recording budget")); // i18n: not shown (recording diagnostics)
    }
    let mut files = Vec::new();
    let mut total = incoming;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().extension().is_none_or(|ext| ext != "png") || !entry.file_type()?.is_file() {
            continue;
        }
        let m = entry.metadata()?;
        total = total.saturating_add(m.len());
        files.push((m.modified()?, entry.path(), m.len()));
    }
    files.sort_unstable();
    let mut count = files.len();
    for (_, path, size) in files {
        if count < max_files && total <= max_bytes {
            break;
        }
        std::fs::remove_file(path)?;
        total -= size;
        count -= 1;
    }
    Ok(())
}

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
    pub window: Weak<Instant>,
    pub number: u64,
}

impl Record<'_> {
    fn writable(&self) -> bool {
        active(&self.window) && self.dir.parent().is_some_and(|p| p.join(crate::translate_words::RECORD_FLAG).is_file())
    }
    pub fn note(&self, detail: std::fmt::Arguments<'_>) {
        super::note(&format!("source-check {}-{} {detail}", std::process::id(), self.number)); // i18n: not shown (recording diagnostics)
    }
    pub fn image(&self, row: u64, name: &str, w: u32, h: u32, rgba: &[u8]) {
        if !self.writable() {
            return;
        }
        let write = || -> anyhow::Result<()> {
            use image::ImageEncoder as _;
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png).write_image(rgba, w, h, image::ExtendedColorType::Rgba8)?;
            // Different recording processes sharing the directory must reserve from the same quota.
            let lock = std::fs::File::options().create(true).truncate(false).read(true).write(true).open(self.dir.join("source-checks.limit.lock"))?;
            lock.try_lock()?;
            if !self.writable() {
                return Ok(());
            }
            make_room(self.dir, png.len() as u64, MAX_FILES, MAX_BYTES)?;
            if !self.writable() {
                return Ok(());
            }
            let path = self.dir.join(format!("{}-{}-{row}-{name}.png", std::process::id(), self.number));
            let mut file = std::fs::File::create_new(&path)?;
            let result = file.write_all(&png);
            drop(file);
            if result.is_err() || !self.writable() {
                std::fs::remove_file(path)?;
            }
            result?;
            Ok(())
        };
        if let Err(e) = write() {
            self.note(format_args!("could not record eye patch: {e}")); // i18n: not shown (recording diagnostics)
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_ended_or_expired_recording_cannot_write() {
        let window = std::sync::Arc::new(Instant::now() + super::super::RECORD_FOR);
        let token = std::sync::Arc::downgrade(&window);
        assert!(active(&token));
        drop(window);
        assert!(!active(&token));
        assert!(!active(&std::sync::Arc::downgrade(&std::sync::Arc::new(Instant::now()))));
    }

    #[test]
    fn the_oldest_pngs_make_room_for_both_limits() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        for (i, n) in [5, 4, 3].into_iter().enumerate() {
            let path = dir.join(format!("{i}.png"));
            std::fs::write(&path, vec![0u8; n]).unwrap();
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(10 + i as u64))
                .unwrap();
        }
        make_room(&dir, 3, 3, 10).unwrap();
        assert!(!dir.join("0.png").exists());
        assert!(dir.join("1.png").exists());
        make_room(&dir, 4, 2, 8).unwrap();
        assert!(!dir.join("1.png").exists());
        assert!(dir.join("2.png").exists());
        assert!(make_room(&dir, 9, 2, 8).is_err());
        std::fs::remove_file(dir.join("2.png")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
