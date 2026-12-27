pub use crate::encoding::{EncodeStats, EncoderConfig};
use anyhow::{ensure, Result};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use orbiters_core::video::CropRect;
use orbiters_i18n::tr;
use std::ffi::{c_char, CString};
use std::sync::OnceLock;

#[repr(C)]
struct Rect {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

impl Rect {
    fn checked(rect: CropRect, width: u32, height: u32) -> Result<Self> {
        ensure!(
            rect.width > 0 && rect.height > 0 && rect.x < width && rect.y < height && rect.width <= width - rect.x && rect.height <= height - rect.y,
            "{}",
            tr("Unsupported video size or frame rate.")
        );
        Ok(Self { left: rect.x, top: rect.y, width: rect.width, height: rect.height })
    }
}

unsafe extern "C" {
    fn orbit_video_available() -> bool;
    fn orbit_movie_open(path: *const c_char, width: u32, height: u32, fps: u32, bitrate: u32, sounds: u32, fragmented: bool) -> *mut AnyObject;
    fn orbit_movie_prepare(movie: &AnyObject, pixels: *const u8, stride: usize, bgra: bool, crop: Rect, dest: Rect) -> i32;
    fn orbit_movie_submit(movie: &AnyObject, pts: i64, duration: i64) -> i32;
    fn orbit_movie_audio(movie: &AnyObject, voice: bool, bytes: *const u8, length: usize, pts: i64) -> i32;
    fn orbit_movie_finish(movie: &AnyObject, end: i64) -> i32;
}

pub(crate) fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| autoreleasepool(|_| unsafe { orbit_video_available() }))
}

fn check(status: i32) -> Result<()> {
    ensure!(status == 0, "{} (AVFoundation: {status})", tr("Video recording stopped unexpectedly."));
    Ok(())
}

pub struct AvEncoder {
    handle: Retained<AnyObject>,
    config: EncoderConfig,
    voice: bool,
    video_frames: u64,
    audio_samples: u64,
    finished: bool,
    pub(crate) end: i64,
}

impl AvEncoder {
    pub fn open(config: EncoderConfig) -> Result<Self> {
        Self::with_voice(config, false)
    }

    /// `voice`: with a second sound track, written by [`AvEncoder::write_voice_pcm`].
    pub(crate) fn with_voice(mut config: EncoderConfig, voice: bool) -> Result<Self> {
        let voice = voice && config.with_audio;
        config.out_width &= !1;
        config.out_height &= !1;
        ensure!(
            (2..=8192).contains(&config.out_width)
                && (2..=8192).contains(&config.out_height)
                && u64::from(config.out_width) * u64::from(config.out_height) <= 7680 * 4320
                && (1..=120).contains(&config.fps)
                && config.bitrate_bps > 0,
            "{}",
            tr("Unsupported video size or frame rate.")
        );
        if let Some(parent) = config.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if config.path.try_exists()? {
            return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into());
        }
        let path = CString::new(config.path.as_os_str().as_encoded_bytes())?;
        let handle = autoreleasepool(|_| unsafe {
            Retained::from_raw(orbit_movie_open(
                path.as_ptr(),
                config.out_width,
                config.out_height,
                config.fps,
                config.bitrate_bps,
                u32::from(config.with_audio) + u32::from(voice),
                config.fragmented,
            ))
        })
        .ok_or_else(|| anyhow::anyhow!("{} ({})", tr("Video recording stopped unexpectedly."), config.path.display()))?;
        Ok(Self { handle, config, voice, video_frames: 0, audio_samples: 0, end: 0, finished: false })
    }

    pub fn hardware_encoder(&self) -> bool {
        true
    }
    pub fn fragmented(&self) -> bool {
        self.config.fragmented
    }
    pub fn video_frames(&self) -> u64 {
        self.video_frames
    }

    fn canvas(&self) -> CropRect {
        CropRect { x: 0, y: 0, width: self.config.out_width, height: self.config.out_height }
    }

    pub fn write_black_frame(&mut self, pts_100ns: i64, duration_100ns: i64) -> Result<()> {
        let rect = || Rect::checked(self.canvas(), self.config.out_width, self.config.out_height);
        autoreleasepool(|_| unsafe { check(orbit_movie_prepare(&self.handle, std::ptr::null(), 0, true, rect()?, rect()?)) })?;
        self.submit(pts_100ns, duration_100ns)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn write_rgba_frame(
        &mut self,
        pixels: &[u8],
        src_w: u32,
        src_h: u32,
        stride: usize,
        bgra: bool,
        crop: CropRect,
        pts_100ns: i64,
        duration_100ns: i64,
    ) -> Result<()> {
        self.write_rgba_frame_letterboxed(pixels, src_w, src_h, stride, bgra, crop, self.canvas(), pts_100ns, duration_100ns)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn write_rgba_frame_letterboxed(
        &mut self,
        pixels: &[u8],
        src_w: u32,
        src_h: u32,
        stride: usize,
        bgra: bool,
        crop: CropRect,
        dest: CropRect,
        pts_100ns: i64,
        duration_100ns: i64,
    ) -> Result<()> {
        self.prepare(pixels, src_w, src_h, stride, bgra, crop, dest)?;
        self.submit(pts_100ns, duration_100ns)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(&mut self, pixels: &[u8], src_w: u32, src_h: u32, stride: usize, bgra: bool, crop: CropRect, dest: CropRect) -> Result<()> {
        let row = src_w as usize * 4;
        ensure!(
            stride >= row
                && stride.checked_mul(src_h.saturating_sub(1) as usize).and_then(|offset| offset.checked_add(row)).is_some_and(|size| size <= pixels.len()),
            "{}",
            tr("Unsupported video size or frame rate.")
        );
        let crop = Rect::checked(crop, src_w, src_h)?;
        let dest = Rect::checked(dest, self.config.out_width, self.config.out_height)?;
        autoreleasepool(|_| unsafe { check(orbit_movie_prepare(&self.handle, pixels.as_ptr(), stride, bgra, crop, dest)) })
    }

    pub(crate) fn submit(&mut self, pts: i64, duration: i64) -> Result<()> {
        ensure!(pts >= 0 && duration > 0 && pts.checked_add(duration).is_some(), "{}", tr("Unsupported video size or frame rate."));
        autoreleasepool(|_| unsafe { check(orbit_movie_submit(&self.handle, pts, duration)) })?;
        self.video_frames += 1;
        self.end = pts + duration;
        Ok(())
    }

    pub fn write_audio_pcm(&mut self, pcm_bytes: &[u8], pts_100ns: i64, _duration_100ns: i64) -> Result<()> {
        if !self.config.with_audio || pcm_bytes.is_empty() {
            return Ok(());
        }
        ensure!(pcm_bytes.len() % 4 == 0 && pts_100ns >= 0, "{}", tr("Video recording stopped unexpectedly."));
        autoreleasepool(|_| unsafe { check(orbit_movie_audio(&self.handle, false, pcm_bytes.as_ptr(), pcm_bytes.len(), pts_100ns)) })?;
        self.audio_samples += (pcm_bytes.len() / 4) as u64;
        Ok(())
    }

    pub(crate) fn write_voice_pcm(&mut self, pcm_bytes: &[u8], pts_100ns: i64) -> Result<()> {
        if !self.voice || pcm_bytes.is_empty() {
            return Ok(());
        }
        ensure!(pcm_bytes.len() % 4 == 0 && pts_100ns >= 0, "{}", tr("Video recording stopped unexpectedly."));
        autoreleasepool(|_| unsafe { check(orbit_movie_audio(&self.handle, true, pcm_bytes.as_ptr(), pcm_bytes.len(), pts_100ns)) })
    }

    pub fn finalize(mut self) -> Result<EncodeStats> {
        self.finished = true;
        autoreleasepool(|_| unsafe { check(orbit_movie_finish(&self.handle, self.end)) })?;
        Ok(EncodeStats {
            path: self.config.path.clone(),
            video_frames: self.video_frames,
            audio_samples: self.audio_samples,
            out_width: self.config.out_width,
            out_height: self.config.out_height,
            hardware_encoder: true,
            fragmented: self.config.fragmented,
            seek_degraded: false,
        })
    }
}

impl Drop for AvEncoder {
    fn drop(&mut self) {
        if !self.finished && self.video_frames > 0 {
            autoreleasepool(|_| unsafe { orbit_movie_finish(&self.handle, self.end) });
        }
    }
}
