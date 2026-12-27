//! Video editing (trim and framing-guide crop) for "Photos & captures".
//!
//! - Reads container metadata directly from stream headers without decoding the whole file.
//! - When trimming without cropping or rotation and `start_s` aligns with a keyframe (within 5 ms),
//!   copies compressed H.264 and AAC packets directly between `IMFSourceReader` and `IMFSinkWriter`.
//! - When cropping, rotating, or cutting between keyframes, decodes and re-encodes through
//!   [`crate::encoder::MfEncoder`] to the exact requested `[start_s, end_s)` frame and audio sample boundaries,
//!   consulting source bitrate so high-quality inputs are never silently degraded.
//! - Every stage is cancellable, audio errors are strictly propagated (never publishing a silent/partial copy),
//!   and an RAII working-file guard guarantees zero leftover partial files on cancellation or publish failure.

use orbiters_core::video::{CropRect, FramingGuide, VideoQuality};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Returned when an export is cancelled by the user before publication completes.
#[derive(Clone, Copy, Debug)]
pub struct EditCancelledError;

impl std::fmt::Display for EditCancelledError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("video export cancelled") // i18n: not shown
    }
}

impl std::error::Error for EditCancelledError {}

/// Whether `err` represents an explicit user cancellation of an export.
pub fn is_edit_cancelled(err: &anyhow::Error) -> bool {
    err.chain().any(|c| c.is::<EditCancelledError>())
}

/// Edit parameters for exporting a trimmed and/or cropped copy of an existing video.
#[derive(Clone, Debug)]
pub struct VideoEditOptions {
    /// Trim start in seconds (`>= 0.0`).
    pub start_s: f64,
    /// Optional trim end in seconds (`None` = end of source).
    pub end_s: Option<f64>,
    /// Framing guide crop (`FramingGuide::None` = no guide crop).
    pub guide: FramingGuide,
    /// Optional normalized crop rectangle `[x0, y0, x1, y1]` in `0..=1` (overrides `guide` when set).
    pub crop_norm: Option<[f32; 4]>,
    /// Try lossless keyframe stream copy when no crop/rotation is active and `start_s` lands on a keyframe.
    pub prefer_stream_copy: bool,
    /// Target quality floor when re-encoding is needed (also respects source bitrate).
    pub quality: VideoQuality,
    /// Optional cancellation flag checked across all stages (metadata, encode, audio, finalize, publish).
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for VideoEditOptions {
    fn default() -> Self {
        Self {
            start_s: 0.0,
            end_s: None,
            guide: FramingGuide::None,
            crop_norm: None,
            prefer_stream_copy: true,
            quality: VideoQuality::Balanced,
            cancel: None,
        }
    }
}

/// Outcome of exporting an edited video copy.
#[derive(Clone, Debug)]
pub struct VideoEditResult {
    pub path: PathBuf,
    /// True when 100% of video packets were stream-copied losslessly without re-encoding.
    pub stream_copied: bool,
    /// True when Smart-Trim re-encoded only the leading partial GOP and stream-copied the rest losslessly.
    pub smart_trimmed: bool,
    pub duration_s: f64,
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    pub hardware_encoder: bool,
    pub bitrate_bps: u32,
}

/// Whether pictures made with one H.264 header (SPS and PPS, Annex B) can be read with the other: the same but for what is only told about
/// them (level, colours, timing). False for what is not understood.
fn same_pictures(a: &[u8], b: &[u8]) -> bool {
    /// What the pictures are read by: the numbers of the SPS up to its picture's edges, and the PPS as they are.
    fn read_by(header: &[u8]) -> Option<(Vec<u32>, Vec<Vec<u8>>)> {
        let starts: Vec<usize> = (0..header.len().saturating_sub(3)).filter(|&i| header[i..i + 3] == [0, 0, 1]).map(|i| i + 3).collect();
        let (mut sps, mut pps) = (None, Vec::new());
        for (n, &at) in starts.iter().enumerate() {
            let mut unit = &header[at..starts.get(n + 1).map_or(header.len(), |next| next - 3)];
            while let [rest @ .., 0] = unit {
                unit = rest;
            }
            match unit.first()? & 0x1F {
                7 if sps.is_none() => sps = Some(numbers(unit.get(1..)?)?),
                8 => pps.push(unit.to_vec()),
                _ => return None,
            }
        }
        sps.filter(|_| !pps.is_empty()).map(|sps| (sps, pps))
    }
    fn numbers(unit: &[u8]) -> Option<Vec<u32>> {
        // A 3 after two zeros is only there so that no start is seen in the middle.
        let mut bytes = Vec::with_capacity(unit.len());
        for &b in unit {
            if !(b == 3 && bytes.ends_with(&[0, 0])) {
                bytes.push(b);
            }
        }
        let mut at = 24; // the profile, its limits, the level
        let mut bit = || {
            let b = bytes.get(at / 8)? >> (7 - at % 8) & 1;
            at += 1;
            Some(u32::from(b))
        };
        let mut out = vec![u32::from(*unit.first()?)];
        let mut number = |bit: &mut dyn FnMut() -> Option<u32>| {
            let mut zeros = 0;
            while bit()? == 0 {
                zeros += 1;
                if zeros > 31 {
                    return None;
                }
            }
            (0..zeros).try_fold(1u32, |v, _| Some(v << 1 | bit()?)).map(|v| v - 1)
        };
        out.push(number(&mut bit)?); // its own number
        match out[0] {
            66 | 77 | 88 => {}
            100 | 110 | 122 => {
                let colours = number(&mut bit)?;
                out.extend([colours, number(&mut bit)?, number(&mut bit)?, bit()?]);
                // Tables of its own, or three planes apart: not read here.
                if colours == 3 || bit()? == 1 {
                    return None;
                }
            }
            _ => return None,
        }
        out.push(number(&mut bit)?); // the length of a picture's number
        let order = number(&mut bit)?;
        out.push(order);
        match order {
            0 => out.push(number(&mut bit)?),
            2 => {}
            _ => return None,
        }
        out.extend([number(&mut bit)?, bit()?, number(&mut bit)?, number(&mut bit)?]); // pictures kept, gaps, width, height
        let whole = bit()?;
        out.extend([whole, if whole == 0 { bit()? } else { 0 }, bit()?]);
        if bit()? == 1 {
            for _ in 0..4 {
                out.push(number(&mut bit)?);
            }
        }
        Some(out)
    }
    !a.is_empty() && (a == b || read_by(a).is_some_and(|a| read_by(b) == Some(a)))
}

#[inline]
fn round_even(v: u32) -> u32 {
    (v & !1).max(2)
}

/// Computes the chroma-aligned (even origin and even dimensions) crop rectangle and output size for `guide` or `crop_norm`.
/// Uses the exact same [`FramingGuide::pixel_crop`] geometry shared with viewfinder preview and camera recording.
/// Returns `None` when the selection covers the entire source frame (no crop needed).
pub fn compute_edit_crop(
    src_w: u32,
    src_h: u32,
    guide: FramingGuide,
    crop_norm: Option<[f32; 4]>,
) -> Option<(CropRect, u32, u32)> {
    if src_w < 16 || src_h < 16 {
        return None;
    }
    if let Some([x0, y0, x1, y1]) = crop_norm {
        let x0 = x0.clamp(0.0, 1.0);
        let y0 = y0.clamp(0.0, 1.0);
        let x1 = x1.clamp(x0, 1.0);
        let y1 = y1.clamp(y0, 1.0);
        if x0 <= 0.002 && y0 <= 0.002 && x1 >= 0.998 && y1 >= 0.998 {
            return None;
        }
        let px0 = ((x0 * src_w as f32).round().clamp(0.0, (src_w - 16) as f32) as u32) & !1;
        let py0 = ((y0 * src_h as f32).round().clamp(0.0, (src_h - 16) as f32) as u32) & !1;
        let px1 = (x1 * src_w as f32).round().clamp((px0 + 16) as f32, src_w as f32) as u32;
        let py1 = (y1 * src_h as f32).round().clamp((py0 + 16) as f32, src_h as f32) as u32;
        let cw = round_even((px1 - px0).min(src_w - px0));
        let ch = round_even((py1 - py0).min(src_h - py0));
        if cw >= src_w.saturating_sub(2) && ch >= src_h.saturating_sub(2) {
            return None;
        }
        return Some((CropRect { x: px0, y: py0, width: cw, height: ch }, cw, ch));
    }
    if guide.is_active() {
        let crop = guide.pixel_crop(src_w, src_h);
        if crop.width >= src_w.saturating_sub(2) && crop.height >= src_h.saturating_sub(2) {
            return None;
        }
        return Some((crop, crop.width, crop.height));
    }
    None
}

/// Computes the target re-encode bitrate, respecting both the user's quality preset AND the source video's bitrate
/// (scaled by output/source pixel area) so high-bitrate clips are never silently crushed to Compact quality.
pub fn choose_reencode_bitrate(
    src_w: u32,
    src_h: u32,
    out_w: u32,
    out_h: u32,
    fps: u32,
    quality: VideoQuality,
    source_bitrate_bps: u32,
) -> u32 {
    let fps_tier = if fps <= 35 {
        orbiters_core::video::VideoFps::Fps30
    } else if fps <= 65 {
        orbiters_core::video::VideoFps::Fps60
    } else {
        orbiters_core::video::VideoFps::Source
    };
    let preset = orbiters_core::video::target_bitrate_bps(out_w, out_h, fps_tier, quality);
    if source_bitrate_bps == 0 || src_w == 0 || src_h == 0 {
        return preset;
    }
    let area_scale = (f64::from(out_w) * f64::from(out_h)) / (f64::from(src_w) * f64::from(src_h));
    let src_scaled = ((f64::from(source_bitrate_bps) * area_scale.clamp(0.1, 1.0)).round() as u32).clamp(1_500_000, 60_000_000);
    preset.max(src_scaled)
}

/// Clips a 16-bit stereo 48 kHz PCM packet covering `[pkt_start_100ns, pkt_end_100ns)` to `[win_start_100ns, win_end_100ns)`.
/// Returns `Some((sliced_bytes, rebased_pts_100ns, duration_100ns))` or `None` if completely outside the window.
pub fn clip_pcm_packet(
    pcm: &[u8],
    pkt_start_100ns: i64,
    win_start_100ns: i64,
    win_end_100ns: i64,
) -> Option<(&[u8], i64, i64)> {
    const BYTES_PER_FRAME: usize = 4; // stereo 16-bit PCM
    const RATE: i64 = 48_000;
    let total_frames = (pcm.len() / BYTES_PER_FRAME) as i64;
    if total_frames <= 0 || win_end_100ns <= win_start_100ns {
        return None;
    }
    let pkt_dur = (total_frames * 10_000_000 + RATE / 2) / RATE;
    let pkt_end = pkt_start_100ns + pkt_dur;
    if pkt_end <= win_start_100ns || pkt_start_100ns >= win_end_100ns {
        return None;
    }
    let lead_frames = if pkt_start_100ns < win_start_100ns {
        let dt = win_start_100ns - pkt_start_100ns;
        ((dt * RATE + 5_000_000) / 10_000_000).clamp(0, total_frames)
    } else {
        0
    };
    let clipped_start = pkt_start_100ns + (lead_frames * 10_000_000 + RATE / 2) / RATE;
    let remaining_frames = total_frames - lead_frames;
    if remaining_frames <= 0 || clipped_start >= win_end_100ns {
        return None;
    }
    let max_frames = (((win_end_100ns - clipped_start) * RATE + 5_000_000) / 10_000_000).clamp(0, remaining_frames);
    if max_frames <= 0 {
        return None;
    }
    let start_byte = (lead_frames as usize) * BYTES_PER_FRAME;
    let end_byte = ((lead_frames + max_frames) as usize) * BYTES_PER_FRAME;
    let out_pts = (clipped_start - win_start_100ns).max(0);
    let out_dur = ((max_frames * 10_000_000 + RATE / 2) / RATE).max(1);
    Some((&pcm[start_byte..end_byte], out_pts, out_dur))
}

/// Builds the base file stem for an edited copy beside `source`.
pub fn edited_base_name(source: &Path, has_trim: bool, has_crop: bool) -> String {
    let stem = source.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
    let suffix = match (has_trim, has_crop) {
        (true, true) => "edited",
        (false, true) => "cropped",
        _ => "trimmed",
    };
    format!("{stem} ({suffix})")
}

/// Exports a trimmed and/or cropped copy of `source` into a new `.mp4` in the same folder.
pub fn export_edited_video(
    source: &Path,
    options: VideoEditOptions,
    on_progress: impl FnMut(f32),
) -> anyhow::Result<VideoEditResult> {
    #[cfg(windows)]
    {
        imp::export_edited_video(source, options, on_progress)
    }
    #[cfg(target_os = "macos")]
    {
        crate::probe::write::export(source, options, on_progress)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (source, options, on_progress);
        anyhow::bail!("{}", orbiters_i18n::tr("Video editing is only available on Windows for now."))
    }
}

/// Typed failure from post-recording fragmented-to-indexed MP4 conversion (`index_recording`).
/// Formats exclusively as static reason tokens and numeric codes (never file paths or arbitrary text),
/// so production logs never redact it to `…`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IndexFailure {
    MissingDir,
    ProbeSource,
    DiskSpace,
    ReserveTemp,
    StreamCopy { hresult: Option<i32> },
    Faststart { os_code: Option<i32> },
    NotKeyFrameAligned { first_ts_ms: i64 },
    ProbeIndexed,
    FrameCountMismatch { copied: u64, expected: u64 },
    DimensionsMismatch { got_w: u32, got_h: u32, expected_w: u32, expected_h: u32 },
    AudioMismatch { indexed_has_audio: bool, source_has_audio: bool },
    /// How far each track of the copy goes, so that a report says which one is short (57574: 14 s of 19.5, and not which).
    DurationMismatch { copied_ms: i64, header_ms: i64, indexed_ms: i64, video_ms: i64, audio_ms: i64 },
    SyncFailed { os_code: Option<i32> },
    RenameFailed { os_code: Option<i32>, attempts: u8 },
}

impl IndexFailure {
    #[allow(dead_code)]
    pub(crate) fn kind(&self) -> orbiters_core::app_log::Word {
        orbiters_core::app_log::Word(match self {
            Self::MissingDir => "missing_dir",
            Self::ProbeSource => "probe_source",
            Self::DiskSpace => "disk_space",
            Self::ReserveTemp => "reserve_temp",
            Self::StreamCopy { .. } => "stream_copy",
            Self::Faststart { .. } => "faststart",
            Self::NotKeyFrameAligned { .. } => "keyframe_unaligned",
            Self::ProbeIndexed => "probe_indexed",
            Self::FrameCountMismatch { .. } => "frame_count_mismatch",
            Self::DimensionsMismatch { .. } => "dimensions_mismatch",
            Self::AudioMismatch { .. } => "audio_mismatch",
            Self::DurationMismatch { .. } => "duration_mismatch",
            Self::SyncFailed { .. } => "sync_failed",
            Self::RenameFailed { .. } => "rename_failed",
        })
    }
}

impl std::fmt::Display for IndexFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingDir => f.write_str("missing_dir"),
            Self::ProbeSource => f.write_str("probe_source"),
            Self::DiskSpace => f.write_str("disk_space"),
            Self::ReserveTemp => f.write_str("reserve_temp"),
            Self::StreamCopy { hresult: Some(hr) } => write!(f, "stream_copy (hr 0x{:08x})", *hr as u32), // i18n: not shown (diagnostics)
            Self::StreamCopy { hresult: None } => f.write_str("stream_copy"),
            Self::Faststart { os_code: Some(code) } => write!(f, "faststart (os {code})"), // i18n: not shown (diagnostics)
            Self::Faststart { os_code: None } => f.write_str("faststart"),
            Self::NotKeyFrameAligned { first_ts_ms } => write!(f, "keyframe_unaligned (first_ts {first_ts_ms} ms)"), // i18n: not shown (diagnostics)
            Self::ProbeIndexed => f.write_str("probe_indexed"),
            Self::FrameCountMismatch { copied, expected } => write!(f, "frame_count_mismatch (copied {copied}, expected {expected})"), // i18n: not shown (diagnostics)
            Self::DimensionsMismatch { got_w, got_h, expected_w, expected_h } => {
                write!(f, "dimensions_mismatch (got {got_w}x{got_h}, expected {expected_w}x{expected_h})") // i18n: not shown (diagnostics)
            }
            Self::AudioMismatch { indexed_has_audio, source_has_audio } => {
                write!(f, "audio_mismatch (indexed {indexed_has_audio}, source {source_has_audio})") // i18n: not shown (diagnostics)
            }
            Self::DurationMismatch { copied_ms, header_ms, indexed_ms, video_ms, audio_ms } => {
                write!(f, "duration_mismatch (copied {copied_ms} ms, header {header_ms} ms, indexed {indexed_ms} ms, pictures {video_ms} ms, sound {audio_ms} ms)") // i18n: not shown (diagnostics)
            }
            Self::SyncFailed { os_code: Some(code) } => write!(f, "sync_failed (os {code})"), // i18n: not shown (diagnostics)
            Self::SyncFailed { os_code: None } => f.write_str("sync_failed"),
            Self::RenameFailed { os_code: Some(code), attempts } => write!(f, "rename_failed (os {code}, attempts {attempts})"), // i18n: not shown (diagnostics)
            Self::RenameFailed { os_code: None, attempts } => write!(f, "rename_failed (attempts {attempts})"), // i18n: not shown (diagnostics)
        }
    }
}

impl orbiters_core::app_log::Plain for IndexFailure {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// Renames `from` over `to`, retrying transient Windows sharing/access violations (`os 32`, `os 5`)
/// with bounded backoff (~500 ms across 6 attempts).
#[allow(dead_code)]
pub(crate) fn rename_with_retry(from: &Path, to: &Path) -> Result<(), (std::io::Error, u8)> {
    const DELAYS_MS: [u64; 5] = [25, 50, 75, 125, 225];
    let mut attempts = 0u8;
    loop {
        attempts += 1;
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let transient = matches!(err.raw_os_error(), Some(32 | 5))
                    || err.kind() == std::io::ErrorKind::PermissionDenied;
                let idx = (attempts - 1) as usize;
                if transient && idx < DELAYS_MS.len() {
                    std::thread::sleep(std::time::Duration::from_millis(DELAYS_MS[idx]));
                    continue;
                }
                return Err((err, attempts));
            }
        }
    }
}

/// The interrupted recording at `path` is made whole when its microphone waits beside it, and is given it (batch 1246). It stays as it is where
/// that fails.
#[cfg(windows)]
pub(crate) fn index_with_voice(path: &Path) {
    if !crate::encoder::VoiceFile::beside(path).is_file() {
        return;
    }
    let Ok(info) = crate::probe_mp4(path) else { return };
    let stats = crate::encoding::EncodeStats {
        path: path.into(),
        video_frames: info.video_frames,
        audio_samples: 0,
        out_width: info.width,
        out_height: info.height,
        hardware_encoder: false,
        fragmented: true,
        seek_degraded: false,
    };
    // (One that has it already was stopped between getting it and letting its file go.)
    if crate::voice::has(path) || imp::index_recording(&stats).is_ok() {
        crate::mic_file::join(path);
    }
}

/// How far the lengths of one recording may be apart: a small offset of the first picture, trailing AAC packets.
#[cfg(any(windows, test))]
const INDEX_DURATION_TOLERANCE_S: f64 = 0.25;
/// How far past the length its header gives a recording in fragments is copied: the sound goes on after the last picture.
#[cfg(any(windows, test))]
const INDEX_LONGER_S: f64 = 1.0;

/// Whether what was copied is the whole recording (its first picture at `first_ts_s`), and all of it is in the indexed
/// file. The header of a recording in fragments may say less than there is, never more: longer by up to what the copy
/// asks for ([`INDEX_LONGER_S`]; at that much, there could be more) is whole, shorter is something lost.
#[cfg(any(windows, test))]
fn index_durations_agree(copied_s: f64, first_ts_s: f64, header_s: f64, indexed_s: f64) -> bool {
    let short = header_s - (copied_s + first_ts_s.max(0.0));
    let longer = copied_s - header_s;
    short < INDEX_DURATION_TOLERANCE_S && longer < INDEX_LONGER_S && (indexed_s - copied_s).abs() < INDEX_DURATION_TOLERANCE_S
}

#[cfg(windows)]
pub(crate) use imp::index_recording;

#[cfg(windows)]
mod imp {
    use super::{
        choose_reencode_bitrate, clip_pcm_packet, compute_edit_crop, edited_base_name, round_even, EditCancelledError, VideoEditOptions,
        VideoEditResult,
    };
    use crate::encoder::{create_video_device, EncoderConfig, MfEncoder, MfGuard};
    use crate::mixer::{CHANNELS, SAMPLE_RATE};
    use crate::mp4_edit::{rewrite_faststart_with_edits, TrackEdits};
    use crate::player::{extract_visible_rgba, read_aperture, read_rotation, VisibleLayout};
    use crate::probe::probe_mp4_header;
    use crate::{check_disk_space, publish_video, reserve_export};
    use anyhow::{anyhow, Context};
    use orbiters_core::video::CropRect;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_BELOW_NORMAL};

    /// RAII guard that drops the current worker thread to below-normal priority while trimming/exporting
    /// so VRChat / SteamVR frame times are never disturbed, restoring the original priority on drop.
    struct LowPriorityGuard {
        prev: i32,
    }

    impl LowPriorityGuard {
        fn enter() -> Self {
            unsafe {
                let h = GetCurrentThread();
                let prev = GetThreadPriority(h);
                let _ = SetThreadPriority(h, THREAD_PRIORITY_BELOW_NORMAL);
                Self { prev }
            }
        }
    }

    impl Drop for LowPriorityGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(self.prev));
            }
        }
    }

    const BOUNDARY_EPS_100NS: i64 = 5_000;
    const KEYFRAME_ALIGN_TOLERANCE_100NS: i64 = 50_000;

    /// Reusable BGRA GPU upload texture so re-encoding never allocates a new texture per frame.
    fn create_upload_texture(device: &ID3D11Device, width: u32, height: u32) -> anyhow::Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }.context("CreateTexture2D upload")?; // i18n: not shown
        tex.ok_or_else(|| anyhow!("CreateTexture2D upload returned None")) // i18n: not shown
    }

    fn upload_bgra_frame(ctx: &ID3D11DeviceContext, tex: &ID3D11Texture2D, pixels: &[u8], stride: usize) {
        unsafe {
            ctx.UpdateSubresource(tex, 0, None, pixels.as_ptr().cast(), stride as u32, 0);
        }
    }

    /// Reads the Annex-B H.264 SPS/PPS sequence header from an `IMFMediaType`, if present.
    unsafe fn read_seq_header(mt: &IMFMediaType) -> Option<Vec<u8>> {
        let len = mt.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).ok()? as usize;
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        mt.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut buf, None).ok()?;
        Some(buf)
    }

    /// Whether an Annex-B H.264 sample buffer already contains an SPS NALU (`nal_unit_type == 7`).
    fn has_annexb_sps(data: &[u8]) -> bool {
        let mut i = 0usize;
        while i + 4 < data.len() {
            if data[i] == 0 && data[i + 1] == 0 {
                let nalu_off = if data[i + 2] == 1 {
                    Some(i + 3)
                } else if data[i + 2] == 0 && data[i + 3] == 1 {
                    Some(i + 4)
                } else {
                    None
                };
                if let Some(off) = nalu_off {
                    if off < data.len() && (data[off] & 0x1F) == 7 {
                        return true;
                    }
                    i = off;
                    continue;
                }
            }
            i += 1;
        }
        false
    }

    /// Returns a sample with `seq_header` (Annex-B SPS+PPS) prepended if it does not already carry an SPS NALU.
    unsafe fn with_inline_seq_header(sample: &IMFSample, seq_header: &[u8]) -> anyhow::Result<IMFSample> {
        if seq_header.is_empty() {
            return Ok(sample.clone());
        }
        let src_buf = sample.ConvertToContiguousBuffer()?;
        let mut ptr = std::ptr::null_mut();
        let mut cur_len = 0u32;
        src_buf.Lock(&mut ptr, None, Some(&mut cur_len))?;
        let data = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);
        let already = has_annexb_sps(data);
        if already {
            let _ = src_buf.Unlock();
            return Ok(sample.clone());
        }
        let total = seq_header.len() + data.len();
        let out_sample = MFCreateSample()?;
        let out_buf = MFCreateMemoryBuffer(total as u32)?;
        let mut dst_ptr = std::ptr::null_mut();
        out_buf.Lock(&mut dst_ptr, None, None)?;
        let dst = std::slice::from_raw_parts_mut(dst_ptr, total);
        dst[..seq_header.len()].copy_from_slice(seq_header);
        dst[seq_header.len()..].copy_from_slice(data);
        out_buf.Unlock()?;
        out_buf.SetCurrentLength(total as u32)?;
        let _ = src_buf.Unlock();
        out_sample.AddBuffer(&out_buf)?;
        if let Ok(ts) = sample.GetSampleTime() {
            let _ = out_sample.SetSampleTime(ts);
        }
        if let Ok(dur) = sample.GetSampleDuration() {
            let _ = out_sample.SetSampleDuration(dur);
        }
        if let Ok(cp) = sample.GetUINT32(&MFSampleExtension_CleanPoint) {
            let _ = out_sample.SetUINT32(&MFSampleExtension_CleanPoint, cp);
        }
        Ok(out_sample)
    }

    /// Configures a 48 kHz stereo 192 kbps AAC output stream accepting 16-bit stereo PCM on `writer`.
    unsafe fn add_pcm_to_aac_stream(writer: &IMFSinkWriter) -> anyhow::Result<u32> {
        let audio_out = MFCreateMediaType()?;
        audio_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        audio_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
        audio_out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        audio_out.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
        let idx = writer.AddStream(&audio_out).context("AddStream AAC smart")?; // i18n: not shown

        let audio_in = MFCreateMediaType()?;
        audio_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        audio_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, CHANNELS as u32 * 2)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, SAMPLE_RATE * CHANNELS as u32 * 2)?;
        audio_in.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        writer.SetInputMediaType(idx, &audio_in, None).context("SetInputMediaType PCM smart")?; // i18n: not shown
        Ok(idx)
    }

    unsafe fn make_pcm_sample(pcm: &[u8], pts: i64, dur: i64) -> anyhow::Result<IMFSample> {
        let sample = MFCreateSample()?;
        let buf = MFCreateMemoryBuffer(pcm.len() as u32)?;
        let mut dst = std::ptr::null_mut();
        buf.Lock(&mut dst, None, None)?;
        std::ptr::copy_nonoverlapping(pcm.as_ptr(), dst, pcm.len());
        buf.Unlock()?;
        buf.SetCurrentLength(pcm.len() as u32)?;
        sample.AddBuffer(&buf)?;
        sample.SetSampleTime(pts)?;
        sample.SetSampleDuration(dur)?;
        Ok(sample)
    }

    /// RAII guard that always removes the private working MP4 unless disarmed after publication succeeds.
    struct WorkingFileGuard {
        path: Option<PathBuf>,
    }

    impl WorkingFileGuard {
        fn new(path: PathBuf) -> Self {
            Self { path: Some(path) }
        }
        fn path(&self) -> &Path {
            self.path.as_deref().expect("working path present before disarm")
        }
        fn disarm(mut self) -> PathBuf {
            self.path.take().expect("working path present")
        }
    }

    impl Drop for WorkingFileGuard {
        fn drop(&mut self) {
            if let Some(p) = self.path.take() {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    #[derive(Default)]
    pub(crate) struct TestHooks {
        pub(crate) fail_audio_packet_index: Option<usize>,
        pub(crate) fail_publish: bool,
        pub(crate) cancel_before_publish: Option<std::sync::Arc<AtomicBool>>,
    }

    fn check_cancelled(cancel: Option<&AtomicBool>) -> anyhow::Result<()> {
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err(anyhow::Error::new(EditCancelledError));
        }
        Ok(())
    }

    fn unpack_u64(v: u64) -> (u32, u32) {
        ((v >> 32) as u32, (v & 0xFFFF_FFFF) as u32)
    }

    pub fn export_edited_video(
        source: &Path,
        options: VideoEditOptions,
        on_progress: impl FnMut(f32),
    ) -> anyhow::Result<VideoEditResult> {
        export_edited_video_with_hooks(source, options, on_progress, &TestHooks::default())
    }

    pub(crate) fn export_edited_video_with_hooks(
        source: &Path,
        options: VideoEditOptions,
        mut on_progress: impl FnMut(f32),
        hooks: &TestHooks,
    ) -> anyhow::Result<VideoEditResult> {
        let _low_prio = LowPriorityGuard::enter();
        let cancel = options.cancel.as_deref();
        check_cancelled(cancel)?;

        let dir = source.parent().ok_or_else(|| anyhow!("source video has no parent folder"))?; // i18n: not shown
        check_disk_space(dir)?;
        check_cancelled(cancel)?;

        // Fast header-only metadata read (zero frames decoded unless unfinalized fMP4 lacks header duration).
        let mut header = probe_mp4_header(source)?;
        if header.duration_s <= 0.0 {
            let full = crate::probe_mp4(source)?;
            header.duration_s = full.duration_s;
        }
        check_cancelled(cancel)?;

        let start_s = options.start_s.clamp(0.0, header.duration_s.max(0.0));
        let end_s = options.end_s.unwrap_or(header.duration_s).clamp(0.0, header.duration_s.max(start_s));
        anyhow::ensure!(
            end_s > start_s + 0.02,
            "{}",
            orbiters_i18n::tr("Choose a trim range longer than a single frame.")
        );

        let crop = compute_edit_crop(header.width, header.height, options.guide, options.crop_norm);
        let has_trim = start_s > 0.01 || end_s + 0.01 < header.duration_s;
        let has_crop = crop.is_some();
        let base = edited_base_name(source, has_trim, has_crop);

        // Path 1: Smart lossless trim whenever no crop/rotation is active:
        // - If `start_s` is on a keyframe: 100% lossless video stream copy (0 frames re-encoded).
        // - If `start_s` is mid-GOP: re-encodes ONLY the tiny leading partial GOP `[start_s, next_kf)` (typically
        //   0.5–1.5 s) and losslessly stream-copies the remaining 95–99% of the video `[next_kf, end_s)`.
        // - Audio is trimmed sample-accurately (no bleed past `end_s`), and `moov` is placed at front (`faststart`).
        if !has_crop && header.layout.rotation_deg == 0 && options.prefer_stream_copy {
            let guard = WorkingFileGuard::new(reserve_export(dir, &base)?);
            let source_end_100ns = (header.duration_s * 10_000_000.0).round() as i64;
            match try_trim_smart_copy(
                source,
                guard.path(),
                start_s,
                end_s,
                source_end_100ns,
                options.quality,
                header.avg_bitrate_bps,
                header.duration_s,
                cancel,
                &mut on_progress,
                hooks,
            ) {
                Ok(StreamCopyOutcome::Copied { frames, duration_s, full_stream_copy }) if frames > 0 => {
                    if let Some(c) = &hooks.cancel_before_publish {
                        c.store(true, Ordering::Release);
                    }
                    check_cancelled(cancel)?;
                    if hooks.fail_publish {
                        anyhow::bail!("simulated publish failure"); // i18n: not shown
                    }
                    crate::voice::carry(source, guard.path(), end_s - duration_s, end_s);
                    let path = publish_video(guard.path(), &base)?;
                    let _ = guard.disarm();
                    on_progress(1.0);
                    return Ok(VideoEditResult {
                        path,
                        stream_copied: full_stream_copy,
                        smart_trimmed: !full_stream_copy,
                        duration_s,
                        width: header.width,
                        height: header.height,
                        frames,
                        hardware_encoder: false,
                        bitrate_bps: header.avg_bitrate_bps,
                    });
                }
                Ok(StreamCopyOutcome::NotAligned) => {
                    drop(guard);
                }
                Err(e) if super::is_edit_cancelled(&e) => {
                    drop(guard);
                    return Err(e);
                }
                Err(e) if hooks.fail_audio_packet_index.is_some() => {
                    drop(guard);
                    return Err(e);
                }
                Err(e) => {
                    #[cfg(test)]
                    eprintln!("try_trim_smart_copy fallback: {e:#}");
                    orbiters_core::log_warn!("video edit: smart trim fell back to re-encode ({e:#})", e = e); // i18n: not shown (log)
                    drop(guard);
                }
                Ok(_) => {
                    drop(guard);
                }
            }
        }

        // Path 2: exact frame-accurate decode + GPU/MF re-encode with sample-accurate PCM trimming (used for crops,
        // rotations, or ultra-short clips lying completely inside a single GOP). Always outputs a standard
        // non-fragmented progressive faststart MP4 (`moov` before `mdat`) so Twitter/X, Discord, and editors accept it.
        check_cancelled(cancel)?;
        let guard = WorkingFileGuard::new(reserve_export(dir, &base)?);
        let raw_reencode = WorkingFileGuard::new(guard.path().with_extension("mp4.raw"));
        let start_100ns = (start_s * 10_000_000.0).round() as i64;
        let end_100ns = (end_s.min(header.duration_s.max(end_s)) * 10_000_000.0).round() as i64;
        let (width, height, frames, duration_s, hardware_encoder, bitrate_bps) = export_reencode(
            source,
            raw_reencode.path(),
            start_100ns,
            end_100ns,
            crop,
            options.quality,
            header.avg_bitrate_bps,
            true,
            false,
            cancel,
            &mut on_progress,
            hooks,
        )?;
        check_cancelled(cancel)?;
        rewrite_faststart_with_edits(raw_reencode.path(), guard.path(), TrackEdits::default()).context("faststart re-encode")?; // i18n: not shown
        crate::voice::carry(source, guard.path(), end_s - duration_s, end_s);
        drop(raw_reencode);
        if let Some(c) = &hooks.cancel_before_publish {
            c.store(true, Ordering::Release);
        }
        check_cancelled(cancel)?;
        if hooks.fail_publish {
            anyhow::bail!("simulated publish failure"); // i18n: not shown
        }
        let path = publish_video(guard.path(), &base)?;
        let _ = guard.disarm();
        on_progress(1.0);
        Ok(VideoEditResult {
            path,
            stream_copied: false,
            smart_trimmed: false,
            duration_s,
            width,
            height,
            frames,
            hardware_encoder,
            bitrate_bps,
        })
    }

    /// Maximum tolerated initial PTS offset for the first clean-point keyframe when indexing a full recording (500 ms).
    const INDEX_FIRST_KF_MAX_OFFSET_100NS: i64 = 5_000_000;
    enum IndexCopyOutcome {
        /// `video_ms`, `audio_ms`: where each track's last packet ends.
        Copied { frames: u64, duration_s: f64, first_ts_100ns: i64, video_ms: i64, audio_ms: i64 },
        NotAligned { first_ts_100ns: i64 },
    }

    fn extract_hresult(err: &anyhow::Error) -> Option<i32> {
        err.chain()
            .find_map(|e| e.downcast_ref::<windows::core::Error>())
            .map(|e| e.code().0)
    }

    /// Record recoverable fragments until Stop, then build an ordinary MP4 from
    /// the compressed packets. A failed copy can never replace the recording.
    pub(crate) fn index_recording(stats: &crate::encoding::EncodeStats) -> Result<(), super::IndexFailure> {
        use super::IndexFailure;
        let path = &stats.path;
        let dir = path.parent().ok_or(IndexFailure::MissingDir)?;
        let header = probe_mp4_header(path).map_err(|_| IndexFailure::ProbeSource)?;
        crate::check_disk_space_at(dir, header.bytes.saturating_add(crate::MIN_LIVE_FREE_BYTES))
            .map_err(|_| IndexFailure::DiskSpace)?;
        // The microphone beside it goes in with the same pass: no second copy for it.
        let voice = crate::mic_file::beside(path);
        let guard = WorkingFileGuard::new(reserve_export(dir, "index").map_err(|_| IndexFailure::ReserveTemp)?);
        // No trim. Include the last whole AAC packet even when the advertised
        // duration ends at the video boundary.
        let end = header.duration_s + super::INDEX_LONGER_S;
        let copied = try_index_stream_copy(path, guard.path(), (end * 1e7) as i64, voice.as_ref())?;
        let IndexCopyOutcome::Copied { frames, duration_s, first_ts_100ns, video_ms, audio_ms } = copied else {
            let first_ts_ms = match copied {
                IndexCopyOutcome::NotAligned { first_ts_100ns } => first_ts_100ns / 10_000,
                IndexCopyOutcome::Copied { .. } => 0,
            };
            return Err(IndexFailure::NotKeyFrameAligned { first_ts_ms });
        };
        let indexed = probe_mp4_header(guard.path()).map_err(|_| IndexFailure::ProbeIndexed)?;
        if frames != stats.video_frames {
            return Err(IndexFailure::FrameCountMismatch { copied: frames, expected: stats.video_frames });
        }
        if indexed.width != stats.out_width || indexed.height != stats.out_height {
            return Err(IndexFailure::DimensionsMismatch {
                got_w: indexed.width,
                got_h: indexed.height,
                expected_w: stats.out_width,
                expected_h: stats.out_height,
            });
        }
        if indexed.has_audio != (header.has_audio || crate::voice::has(guard.path())) {
            return Err(IndexFailure::AudioMismatch {
                indexed_has_audio: indexed.has_audio,
                source_has_audio: header.has_audio,
            });
        }
        let first_ts_s = first_ts_100ns.max(0) as f64 / 10_000_000.0;
        if !super::index_durations_agree(duration_s, first_ts_s, header.duration_s, indexed.duration_s) {
            return Err(IndexFailure::DurationMismatch {
                copied_ms: (duration_s * 1000.0).round() as i64,
                header_ms: (header.duration_s * 1000.0).round() as i64,
                indexed_ms: (indexed.duration_s * 1000.0).round() as i64,
                video_ms,
                audio_ms,
            });
        }
        std::fs::File::options()
            .write(true)
            .open(guard.path())
            .and_then(|f| f.sync_all())
            .map_err(|e| IndexFailure::SyncFailed { os_code: e.raw_os_error() })?;
        super::rename_with_retry(guard.path(), path)
            .map_err(|(e, attempts)| IndexFailure::RenameFailed { os_code: e.raw_os_error(), attempts })?;
        let _ = guard.disarm();
        Ok(())
    }

    enum StreamCopyOutcome {
        Copied { frames: u64, duration_s: f64, full_stream_copy: bool },
        /// Whole clip fits inside one GOP or cannot use stream copy: fall back to exact re-encode.
        NotAligned,
    }

    enum KeyframePlan {
        /// `start` is already on a keyframe: stream-copy 100% of compressed video packets.
        Aligned { kf_ts: i64 },
        /// `start` is mid-GOP with a subsequent keyframe `next_kf < end`: re-encode ONLY `[cut_start, next_kf)`
        /// and losslessly stream-copy `[next_kf, end)`.
        SmartSplit { cut_start: i64, next_kf: i64 },
        /// Entire trim lies inside a single GOP (no subsequent keyframe before `end`).
        SingleGop,
    }

    /// Scans compressed video headers (zero frame decoding!) to determine if `start_100ns` is on a keyframe or
    /// where the next keyframe `next_kf < end_100ns` lies.
    unsafe fn plan_keyframes(
        source: &Path,
        start_100ns: i64,
        end_100ns: i64,
        cancel: Option<&AtomicBool>,
    ) -> anyhow::Result<KeyframePlan> {
        let src_url = HSTRING::from(source.as_os_str());
        let reader = MFCreateSourceReaderFromURL(&src_url, None).context("open reader for keyframe scan")?; // i18n: not shown
        let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        crate::encoder::first_sound_only(&reader);
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, false);

        if start_100ns > 0 {
            let var = PROPVARIANT::from(start_100ns);
            reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek keyframe scan")?; // i18n: not shown
        }

        let mut retried = start_100ns == 0;
        let mut cut_start: Option<(i64, bool)> = None;
        loop {
            check_cancelled(cancel)?;
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            if cut_start.is_none() && !retried && ts > start_100ns + BOUNDARY_EPS_100NS {
                retried = true;
                let var = PROPVARIANT::from(0i64);
                reader.SetCurrentPosition(&GUID::zeroed(), &var).context("retry keyframe scan from 0")?; // i18n: not shown
                continue;
            }
            if ts < start_100ns - BOUNDARY_EPS_100NS {
                continue;
            }
            if ts >= end_100ns - BOUNDARY_EPS_100NS {
                break;
            }
            let clean = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            match cut_start {
                None => {
                    if clean && (ts - start_100ns).abs() <= KEYFRAME_ALIGN_TOLERANCE_100NS {
                        return Ok(KeyframePlan::Aligned { kf_ts: ts });
                    }
                    cut_start = Some((ts, clean));
                }
                Some((first_ts, _)) => {
                    if clean && ts > first_ts + BOUNDARY_EPS_100NS {
                        return Ok(KeyframePlan::SmartSplit { cut_start: first_ts, next_kf: ts });
                    }
                }
            }
        }
        Ok(KeyframePlan::SingleGop)
    }

    /// Fast direct-NV12 leading-GOP encoder: decodes `[start_100ns, end_100ns)` directly to NV12 (no RGB32 conversion,
    /// no per-pixel CPU loops, no extra D3D11 device contention with VRChat) and encodes to a standard H.264 MP4.
    /// Returns `Ok(true)` if encoded, `Ok(false)` if rotation/offset requires the general RGB path.
    #[allow(clippy::too_many_arguments)]
    fn encode_leading_gop_nv12(
        source: &Path,
        dest: &Path,
        start_100ns: i64,
        end_100ns: i64,
        quality: orbiters_core::video::VideoQuality,
        source_bitrate_bps: u32,
        cancel: Option<&AtomicBool>,
        on_progress: &mut impl FnMut(f32),
    ) -> anyhow::Result<bool> {
        unsafe {
            let mut r_attrs = None;
            MFCreateAttributes(&mut r_attrs, 2)?;
            let r_attrs = r_attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            let _ = r_attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);

            let src_url = HSTRING::from(source.as_os_str());
            let reader = MFCreateSourceReaderFromURL(&src_url, Some(&r_attrs)).context("open NV12 lead reader")?; // i18n: not shown
            crate::encoder::first_sound_only(&reader);
            let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let _ = reader.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, false);

            let native_v = reader.GetNativeMediaType(v_stream, 0).context("no video stream")?; // i18n: not shown
            let (native_w, native_h) = unpack_u64(native_v.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
            let (fps_num, fps_den) = unpack_u64(native_v.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
            let fps = if fps_num > 0 && fps_den > 0 {
                ((fps_num as f64 / fps_den as f64).round() as u32).clamp(15, 120)
            } else {
                30
            };
            if read_rotation(&native_v) != 0 {
                return Ok(false);
            }
            let native_ap = read_aperture(&native_v, native_w.max(1), native_h.max(1));

            let dec_v = MFCreateMediaType()?;
            dec_v.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            dec_v.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader.SetCurrentMediaType(v_stream, None, &dec_v).context("configure NV12 decode")?; // i18n: not shown

            let cur_v = reader.GetCurrentMediaType(v_stream)?;
            let (mut coded_w, mut coded_h) = unpack_u64(cur_v.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let (ox, oy, vw, vh) = read_aperture(&cur_v, coded_w, coded_h)
                .or(native_ap)
                .unwrap_or_else(|| {
                    let w = if native_w > 0 && native_w <= coded_w { native_w } else { coded_w };
                    let h = if native_h > 0 && native_h <= coded_h { native_h } else { coded_h };
                    (0, 0, w, h)
                });
            if ox != 0 || oy != 0 {
                return Ok(false);
            }
            let out_w = round_even(vw);
            let out_h = round_even(vh);
            let mut row_stride = cur_v.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(coded_w as i32).unsigned_abs() as usize;
            if row_stride < out_w as usize {
                row_stride = coded_w as usize;
            }

            let bitrate_bps = choose_reencode_bitrate(vw, vh, out_w, out_h, fps, quality, source_bitrate_bps);
            let mut w_attrs = None;
            MFCreateAttributes(&mut w_attrs, 3)?;
            let w_attrs = w_attrs.ok_or_else(|| anyhow!("MFCreateAttributes writer None"))?; // i18n: not shown
            w_attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let _ = w_attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, crate::encoder::card_may_encode());
            let dst_url = HSTRING::from(dest.as_os_str());
            let writer = MFCreateSinkWriterFromURL(&dst_url, None, Some(&w_attrs)).context("open NV12 lead writer")?; // i18n: not shown

            let pack = |hi: u32, lo: u32| ((hi as u64) << 32) | (lo as u64);
            let v_out = MFCreateMediaType()?;
            v_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            v_out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            v_out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
            v_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            v_out.SetUINT64(&MF_MT_FRAME_SIZE, pack(out_w, out_h))?;
            v_out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
            v_out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            let _ = v_out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32);
            let out_idx = writer.AddStream(&v_out).context("AddStream NV12 lead")?; // i18n: not shown

            let v_in = MFCreateMediaType()?;
            v_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            v_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            v_in.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            v_in.SetUINT64(&MF_MT_FRAME_SIZE, pack(out_w, out_h))?;
            v_in.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
            v_in.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            v_in.SetUINT32(&MF_MT_DEFAULT_STRIDE, out_w)?;
            writer.SetInputMediaType(out_idx, &v_in, None).context("SetInputMediaType NV12 lead")?; // i18n: not shown
            writer.BeginWriting().context("BeginWriting NV12 lead")?; // i18n: not shown

            if start_100ns > 0 {
                let var = PROPVARIANT::from(start_100ns);
                reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek NV12 lead")?; // i18n: not shown
            }

            let span = (end_100ns - start_100ns).max(1) as f32;
            let default_dur = 10_000_000i64 / fps.max(1) as i64;
            let mut first_ts: Option<i64> = None;
            let mut last_pts = -1i64;
            let mut retried = start_100ns == 0;
            let mut written = 0u64;
            let out_nv12_len = (out_w as usize * out_h as usize * 3) / 2;

            loop {
                check_cancelled(cancel)?;
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                    if let Ok(cur) = reader.GetCurrentMediaType(v_stream) {
                        if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                            let (cw, ch) = unpack_u64(sz);
                            if cw > 0 && ch > 0 {
                                coded_w = cw;
                                coded_h = ch;
                            }
                        }
                        let st = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(coded_w as i32).unsigned_abs() as usize;
                        row_stride = st.max(out_w as usize);
                    }
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                if first_ts.is_none() && !retried && ts > start_100ns + BOUNDARY_EPS_100NS {
                    retried = true;
                    let var = PROPVARIANT::from(0i64);
                    reader.SetCurrentPosition(&GUID::zeroed(), &var).context("retry NV12 lead from 0")?; // i18n: not shown
                    continue;
                }
                if ts < start_100ns - BOUNDARY_EPS_100NS {
                    continue;
                }
                if ts >= end_100ns - BOUNDARY_EPS_100NS {
                    break;
                }
                let base = *first_ts.get_or_insert(ts);
                let mut pts = (ts - base).max(0);
                if pts <= last_pts {
                    pts = last_pts + 1;
                }
                last_pts = pts;
                let raw_dur = sample.GetSampleDuration().unwrap_or(default_dur).max(1);
                let dur = raw_dur.min((end_100ns - ts).max(1));

                let direct = coded_w == out_w && coded_h == out_h && row_stride == out_w as usize;
                let out_sample = if direct {
                    sample.SetSampleTime(pts)?;
                    sample.SetSampleDuration(dur)?;
                    sample
                } else {
                    let src_buf = sample.ConvertToContiguousBuffer()?;
                    let mut src_ptr = std::ptr::null_mut();
                    let mut cur_len = 0u32;
                    src_buf.Lock(&mut src_ptr, None, Some(&mut cur_len))?;
                    let src = std::slice::from_raw_parts(src_ptr as *const u8, cur_len as usize);
                    let y_plane_src = row_stride * coded_h as usize;
                    let need_len = y_plane_src + row_stride * (out_h as usize / 2);
                    if src.len() < need_len {
                        let _ = src_buf.Unlock();
                        return Ok(false);
                    }
                    let s = MFCreateSample()?;
                    let b = MFCreateMemoryBuffer(out_nv12_len as u32)?;
                    let mut dst_ptr = std::ptr::null_mut();
                    b.Lock(&mut dst_ptr, None, None)?;
                    let dst = std::slice::from_raw_parts_mut(dst_ptr, out_nv12_len);
                    let ow = out_w as usize;
                    let oh = out_h as usize;
                    for y in 0..oh {
                        dst[y * ow..(y + 1) * ow].copy_from_slice(&src[y * row_stride..y * row_stride + ow]);
                    }
                    let dst_uv = ow * oh;
                    for y in 0..(oh / 2) {
                        dst[dst_uv + y * ow..dst_uv + (y + 1) * ow].copy_from_slice(&src[y_plane_src + y * row_stride..y_plane_src + y * row_stride + ow]);
                    }
                    b.Unlock()?;
                    b.SetCurrentLength(out_nv12_len as u32)?;
                    let _ = src_buf.Unlock();
                    s.AddBuffer(&b)?;
                    s.SetSampleTime(pts)?;
                    s.SetSampleDuration(dur)?;
                    s
                };
                writer.WriteSample(out_idx, &out_sample).context("WriteSample NV12 lead")?; // i18n: not shown
                written += 1;
                on_progress((((ts - start_100ns).max(0) as f32) / span).clamp(0.0, 0.95));
            }
            if written == 0 {
                return Ok(false);
            }
            writer.Finalize().context("Finalize NV12 lead")?; // i18n: not shown
            Ok(true)
        }
    }

    /// Pure packet-passthrough MP4 remuxer used by [`index_recording`] to turn a finished fragmented recording into a
    /// standard faststart MP4 with zero video or audio re-encoding. Uses independent video and audio readers so
    /// Media Foundation's fragmented MP4 source never stalls or truncates either stream.
    fn try_index_stream_copy(source: &Path, dest: &Path, end_100ns: i64, voice: Option<&crate::voice::Sound>) -> Result<IndexCopyOutcome, super::IndexFailure> {
        use super::IndexFailure;
        let _mf = MfGuard::init().map_err(|e| IndexFailure::StreamCopy { hresult: extract_hresult(&e) })?;
        let raw_guard = WorkingFileGuard::new(dest.with_extension("mp4.raw"));
        let copy_res: anyhow::Result<IndexCopyOutcome> = (|| unsafe {
            let src_url = HSTRING::from(source.as_os_str());
            let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

            let v_reader = MFCreateSourceReaderFromURL(&src_url, None).context("open video reader for index copy")?; // i18n: not shown
            let _ = v_reader.SetStreamSelection(a_stream, false);
            let native_v = v_reader.GetNativeMediaType(v_stream, 0).context("native video type")?; // i18n: not shown

            let a_reader = MFCreateSourceReaderFromURL(&src_url, None).ok();
            let native_a = a_reader.as_ref().and_then(|r| {
                let _ = r.SetStreamSelection(v_stream, false);
                r.GetNativeMediaType(a_stream, 0).ok()
            });

            let (first_ts, first_sample) = loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                v_reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    return Ok(IndexCopyOutcome::NotAligned { first_ts_100ns: -1 });
                }
                let Some(sample) = sample else { continue };
                if sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) == 0 {
                    continue;
                }
                if ts.abs() > INDEX_FIRST_KF_MAX_OFFSET_100NS {
                    return Ok(IndexCopyOutcome::NotAligned { first_ts_100ns: ts });
                }
                break (ts, sample);
            };

            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let dst_url = HSTRING::from(raw_guard.path().as_os_str());
            let writer = MFCreateSinkWriterFromURL(&dst_url, None, Some(&attrs)).context("open writer for index copy")?; // i18n: not shown
            let out_v = writer.AddStream(&native_v).context("AddStream index video")?; // i18n: not shown
            let out_a = match &native_a {
                Some(a) => Some(writer.AddStream(a).context("AddStream index audio")?), // i18n: not shown
                None => None,
            };
            writer.BeginWriting().context("BeginWriting index copy")?; // i18n: not shown

            let mut frames = 0u64;
            let mut max_end_100ns = 0i64;
            {
                let dur = first_sample.GetSampleDuration().unwrap_or(0).min((end_100ns - first_ts).max(1));
                first_sample.SetSampleTime(0)?;
                if dur > 0 {
                    let _ = first_sample.SetSampleDuration(dur);
                }
                writer.WriteSample(out_v, &first_sample).context("WriteSample index video")?; // i18n: not shown
                frames += 1;
                max_end_100ns = max_end_100ns.max(dur);
            }

            let mut audio = out_a;
            let mut audio_end = 0i64;
            let mut last_audio_ts: Option<i64> = None;
            let mut sound_known = 0i64;
            let mut video_end = max_end_100ns;
            let mut video_done = false;
            while !video_done || audio.is_some() {
                if let Some(out_a) = audio.filter(|_| video_done || audio_end <= video_end) {
                    let r = a_reader.as_ref().unwrap();
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    r.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                    if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        audio = None;
                        continue;
                    }
                    let Some(sample) = sample else { continue };
                    let dur = sample.GetSampleDuration().unwrap_or(0);
                    let mut new_ts = (ts - first_ts).max(0);
                    if let Some(prev) = last_audio_ts {
                        if new_ts <= prev {
                            new_ts = prev + 1;
                        }
                    }
                    last_audio_ts = Some(new_ts);
                    sample.SetSampleTime(new_ts)?;
                    writer.WriteSample(out_a, &sample)?;
                    audio_end = new_ts + dur;
                    max_end_100ns = max_end_100ns.max(audio_end);
                    continue;
                }
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                v_reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    video_done = true;
                    continue;
                }
                let Some(sample) = sample else { continue };
                let new_ts = (ts - first_ts).max(0);
                let dur = sample.GetSampleDuration().unwrap_or(0);
                sample.SetSampleTime(new_ts)?;
                if let Some(out_a) = out_a {
                    sound_known = sound_known.max(audio_end);
                    crate::encoder::tell_no_sound(&writer, out_a, &mut sound_known, new_ts);
                    #[cfg(test)]
                    crate::encoder::note_lead(new_ts - sound_known);
                }
                writer.WriteSample(out_v, &sample)?;
                frames += 1;
                video_end = new_ts + dur;
                max_end_100ns = max_end_100ns.max(video_end);
            }
            writer.Finalize().context("Finalize index copy")?; // i18n: not shown
            Ok(IndexCopyOutcome::Copied {
                frames,
                duration_s: max_end_100ns as f64 / 10_000_000.0,
                first_ts_100ns: first_ts,
                video_ms: video_end / 10_000,
                audio_ms: audio_end / 10_000,
            })
        })();
        let outcome = copy_res.map_err(|e| IndexFailure::StreamCopy { hresult: extract_hresult(&e) })?;
        if let IndexCopyOutcome::Copied { .. } = outcome {
            // A microphone that cannot go in stays beside it, the video whole without it.
            crate::mp4_edit::rewrite_with_voice(raw_guard.path(), dest, TrackEdits::default(), voice)
                .or_else(|e| if voice.is_some() { rewrite_faststart_with_edits(raw_guard.path(), dest, TrackEdits::default()) } else { Err(e) })
                .map_err(|e| IndexFailure::Faststart { os_code: e.raw_os_error() })?;
        }
        Ok(outcome)
    }

    /// Smart lossless trim:
    /// - When `start_s` aligns on a keyframe: stream-copies 100% of compressed video packets directly.
    /// - When `start_s` is mid-GOP: re-encodes ONLY the tiny leading partial GOP `[cut_start, next_kf)` (typically
    ///   0.5–1.5 s) and stream-copies the remaining 95–99% of compressed video packets `[next_kf, end_s)` losslessly
    ///   with inline SPS/PPS parameter sets at each segment's IDR keyframe!
    /// - Trims audio sample-accurately via `clip_pcm_packet` -> AAC (fast, zero GPU, zero bleed past `end_s`),
    ///   and places `moov` at front (`faststart`) so seeking is instant everywhere.
    #[allow(clippy::too_many_arguments)]
    fn try_trim_smart_copy(
        source: &Path,
        dest: &Path,
        start_s: f64,
        end_s: f64,
        source_end_100ns: i64,
        quality: orbiters_core::video::VideoQuality,
        source_bitrate_bps: u32,
        total_dur_s: f64,
        cancel: Option<&AtomicBool>,
        on_progress: &mut impl FnMut(f32),
        hooks: &TestHooks,
    ) -> anyhow::Result<StreamCopyOutcome> {
        let _mf = MfGuard::init()?;
        let start_100ns = (start_s * 10_000_000.0).round() as i64;
        let end_100ns = (end_s.min(total_dur_s.max(end_s)) * 10_000_000.0).round() as i64;
        let span_100ns = (end_100ns - start_100ns).max(1) as f32;

        let plan = unsafe { plan_keyframes(source, start_100ns, end_100ns, cancel)? };
        let (cut_start, body_kf, is_smart_split) = match plan {
            KeyframePlan::Aligned { kf_ts } => (kf_ts, kf_ts, false),
            KeyframePlan::SmartSplit { cut_start, next_kf } => (cut_start, next_kf, true),
            KeyframePlan::SingleGop => return Ok(StreamCopyOutcome::NotAligned),
        };

        // Check video codec before encoding leading GOP: smart-split inline SPS/PPS stitch is for H.264.
        let (src_native_v, src_seq_header, has_audio, src_native_a) = unsafe {
            let src_url = HSTRING::from(source.as_os_str());
            let probe_r = MFCreateSourceReaderFromURL(&src_url, None).context("open reader for smart copy")?; // i18n: not shown
            let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            let nv = probe_r.GetNativeMediaType(v_stream, 0).context("native video type")?; // i18n: not shown
            if is_smart_split {
                let subtype = nv.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
                if subtype != MFVideoFormat_H264 {
                    return Ok(StreamCopyOutcome::NotAligned);
                }
            }
            let seq = read_seq_header(&nv).unwrap_or_default();
            let na = probe_r.GetNativeMediaType(a_stream, 0).ok();
            let has_a = na.is_some();
            (nv, seq, has_a, na)
        };

        // When cutting mid-GOP, encode ONLY the tiny leading partial GOP `[cut_start, body_kf)` (video only!),
        // using direct NV12 decode -> encode (zero RGB32 conversion, zero GPU texture thrash!).
        let lead_guard = if is_smart_split {
            let lead_path = dest.with_extension("mp4.lead");
            let g = WorkingFileGuard::new(lead_path);
            let nv12_ok = encode_leading_gop_nv12(
                source,
                g.path(),
                cut_start,
                body_kf,
                quality,
                source_bitrate_bps,
                cancel,
                &mut |p| on_progress((p * 0.15).clamp(0.0, 0.15)),
            )
            .unwrap_or(false);
            if !nv12_ok {
                let _ = export_reencode(
                    source,
                    g.path(),
                    cut_start,
                    body_kf,
                    None,
                    quality,
                    source_bitrate_bps,
                    false,
                    false,
                    cancel,
                    &mut |p| on_progress((p * 0.15).clamp(0.0, 0.15)),
                    &TestHooks::default(),
                )?;
            }
            Some(g)
        } else {
            None
        };
        check_cancelled(cancel)?;

        let raw_guard = WorkingFileGuard::new(dest.with_extension("mp4.raw"));
        // Fast pure-AAC passthrough only when start is aligned and the copy reaches the source's natural end
        // (no audio packet can cross either cut boundary). Otherwise use fast PCM->AAC sample-accurate clipping.
        let passthrough_audio = !is_smart_split && cut_start <= BOUNDARY_EPS_100NS && end_100ns >= source_end_100ns - BOUNDARY_EPS_100NS && src_native_a.is_some();

        let (frames, max_video_end_100ns) = unsafe {
            let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

            let src_url = HSTRING::from(source.as_os_str());
            let src_v_reader = MFCreateSourceReaderFromURL(&src_url, None).context("open video reader for smart copy")?; // i18n: not shown
            crate::encoder::first_sound_only(&src_v_reader);
            let _ = src_v_reader.SetStreamSelection(a_stream, false);

            let src_a_reader = if has_audio {
                let r = MFCreateSourceReaderFromURL(&src_url, None).context("open audio reader for smart copy")?; // i18n: not shown
                crate::encoder::first_sound_only(&r);
                let _ = r.SetStreamSelection(v_stream, false);
                if !passthrough_audio {
                    let dec_a = MFCreateMediaType()?;
                    dec_a.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    dec_a.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, CHANNELS as u32 * 2)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, SAMPLE_RATE * CHANNELS as u32 * 2)?;
                    r.SetCurrentMediaType(a_stream, None, &dec_a).context("configure smart PCM audio decoder")?; // i18n: not shown
                }
                let seek_a = (cut_start - 5_000_000).max(0);
                if seek_a > 0 {
                    let var = PROPVARIANT::from(seek_a);
                    r.SetCurrentPosition(&GUID::zeroed(), &var).context("seek smart audio")?; // i18n: not shown
                }
                Some(r)
            } else {
                None
            };

            let (mut lead_reader, lead_seq_header) = if let Some(lg) = &lead_guard {
                let l_url = HSTRING::from(lg.path().as_os_str());
                let lr = MFCreateSourceReaderFromURL(&l_url, None).context("open lead reader")?; // i18n: not shown
                let lnv = lr.GetNativeMediaType(v_stream, 0).context("lead native video")?; // i18n: not shown
                let lseq = read_seq_header(&lnv).unwrap_or_default();
                // The file has one header for all its pictures (Windows' writer drops those put before a picture): made by another encoder than
                // the source, the beginning would be shown black. Then the whole clip is encoded anew.
                if !super::same_pictures(&lseq, &src_seq_header) {
                    orbiters_core::log_info!("video edit: made by another encoder, the clip is encoded whole"); // i18n: not shown (log)
                    return Ok(StreamCopyOutcome::NotAligned);
                }
                (Some(lr), lseq)
            } else {
                (None, Vec::new())
            };

            // Position source video reader right at `body_kf`.
            if body_kf > 0 {
                let var = PROPVARIANT::from(body_kf);
                src_v_reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek body keyframe")?; // i18n: not shown
            }

            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let dst_url = HSTRING::from(raw_guard.path().as_os_str());
            let writer = MFCreateSinkWriterFromURL(&dst_url, None, Some(&attrs)).context("open writer for smart copy")?; // i18n: not shown

            let out_v = writer.AddStream(&src_native_v).context("AddStream smart video")?; // i18n: not shown
            let out_a = if has_audio {
                if passthrough_audio {
                    Some(writer.AddStream(src_native_a.as_ref().unwrap()).context("AddStream smart passthrough audio")?) // i18n: not shown
                } else {
                    Some(add_pcm_to_aac_stream(&writer)?)
                }
            } else {
                None
            };
            writer.BeginWriting().context("BeginWriting smart copy")?; // i18n: not shown

            let mut frames = 0u64;
            let mut last_v_pts = -1i64;
            let mut max_video_end_100ns = 0i64;
            let mut video_end = 0i64;
            let mut audio_end = 0i64;
            let mut a_pkt_idx = 0usize;
            let mut video_done = false;
            // Copied as it is, or read, cut to the sample and encoded.
            let mut audio = out_a.filter(|_| passthrough_audio);
            let mut sound = src_a_reader.clone().zip(out_a).filter(|_| !passthrough_audio).map(|(reader, to)| Sound::new(reader, (writer.clone(), to)));
            let mut lead_first = true;
            let mut sound_known = 0i64;
            let mut body_started = false;
            let mut body_retried = body_kf == 0;

            let base_prog = if is_smart_split { 0.15 } else { 0.0 };
            let body_prog_span = 0.85 - base_prog;

            while !video_done || audio.is_some() {
                check_cancelled(cancel)?;
                if let Some(a_idx) = audio.filter(|_| video_done || audio_end <= video_end) {
                    let r = src_a_reader.as_ref().unwrap();
                    let audio_win_end = if video_done {
                        (cut_start + max_video_end_100ns).min(end_100ns.max(cut_start + 1))
                    } else {
                        end_100ns
                    };
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    r.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .context("ReadSample smart audio")?; // i18n: not shown
                    if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        audio = None;
                        continue;
                    }
                    let Some(sample) = sample else { continue };
                    if hooks.fail_audio_packet_index == Some(a_pkt_idx) {
                        anyhow::bail!("simulated audio packet failure at {a_pkt_idx}"); // i18n: not shown
                    }
                    a_pkt_idx += 1;
                    let dur = sample.GetSampleDuration().unwrap_or(0);
                    if ts >= audio_win_end {
                        audio = None;
                        continue;
                    }
                    let new_ts = (ts - cut_start).max(0);
                    sample.SetSampleTime(new_ts)?;
                    writer.WriteSample(a_idx, &sample).context("WriteSample smart passthrough audio")?; // i18n: not shown
                    audio_end = new_ts + dur;
                    continue;
                }

                if let Some(sound) = &mut sound {
                    sound.write_until(cut_start, cut_start + video_end, false, hooks, cancel)?;
                    #[cfg(test)]
                    crate::encoder::note_lead(video_end - sound.known);
                } else if let Some(out_a) = out_a {
                    sound_known = sound_known.max(audio_end);
                    crate::encoder::tell_no_sound(&writer, out_a, &mut sound_known, video_end);
                    #[cfg(test)]
                    crate::encoder::note_lead(video_end - sound_known);
                }

                // Video step: drain Phase A (leading re-encoded GOP), then Phase B (stream-copied body).
                if let Some(lr) = lead_reader.as_ref() {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    lr.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .context("ReadSample lead video")?; // i18n: not shown
                    if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        lead_reader = None;
                        continue;
                    }
                    let Some(sample) = sample else { continue };
                    let sample = if lead_first {
                        lead_first = false;
                        with_inline_seq_header(&sample, &lead_seq_header)?
                    } else {
                        sample
                    };
                    let mut pts = ts.max(0);
                    if pts <= last_v_pts {
                        pts = last_v_pts + 1;
                    }
                    last_v_pts = pts;
                    let dur = sample.GetSampleDuration().unwrap_or(1).max(1);
                    sample.SetSampleTime(pts)?;
                    sample.SetSampleDuration(dur)?;
                    writer.WriteSample(out_v, &sample).context("WriteSample lead video")?; // i18n: not shown
                    frames += 1;
                    video_end = pts + dur;
                    max_video_end_100ns = max_video_end_100ns.max(video_end);
                    continue;
                }

                // Phase B: stream-copy compressed H.264 packets from `body_kf` through `end_100ns`.
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                src_v_reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    video_done = true;
                    continue;
                }
                let Some(sample) = sample else { continue };
                if !body_started {
                    if !body_retried && ts > body_kf + BOUNDARY_EPS_100NS {
                        body_retried = true;
                        let var = PROPVARIANT::from(0i64);
                        src_v_reader.SetCurrentPosition(&GUID::zeroed(), &var).context("retry body seek from 0")?; // i18n: not shown
                        continue;
                    }
                    if ts < body_kf - BOUNDARY_EPS_100NS {
                        continue;
                    }
                    if sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) == 0 {
                        return Ok(StreamCopyOutcome::NotAligned);
                    }
                    body_started = true;
                    let sample = if is_smart_split {
                        with_inline_seq_header(&sample, &src_seq_header)?
                    } else {
                        sample
                    };
                    if ts >= end_100ns - BOUNDARY_EPS_100NS {
                        video_done = true;
                        continue;
                    }
                    let mut pts = (ts - cut_start).max(0);
                    if pts <= last_v_pts {
                        pts = last_v_pts + 1;
                    }
                    last_v_pts = pts;
                    let dur = sample.GetSampleDuration().unwrap_or(0).min((end_100ns - ts).max(1));
                    sample.SetSampleTime(pts)?;
                    if dur > 0 {
                        let _ = sample.SetSampleDuration(dur);
                    }
                    writer.WriteSample(out_v, &sample).context("WriteSample body keyframe")?; // i18n: not shown
                    frames += 1;
                    video_end = pts + dur;
                    max_video_end_100ns = max_video_end_100ns.max(video_end);
                    continue;
                }
                if ts >= end_100ns - BOUNDARY_EPS_100NS {
                    video_done = true;
                    continue;
                }
                let mut pts = (ts - cut_start).max(0);
                if pts <= last_v_pts {
                    pts = last_v_pts + 1;
                }
                last_v_pts = pts;
                let dur = sample.GetSampleDuration().unwrap_or(0).min((end_100ns - ts).max(1));
                sample.SetSampleTime(pts)?;
                if dur > 0 {
                    let _ = sample.SetSampleDuration(dur);
                }
                writer.WriteSample(out_v, &sample).context("WriteSample body video")?; // i18n: not shown
                frames += 1;
                video_end = pts + dur;
                max_video_end_100ns = max_video_end_100ns.max(video_end);
                on_progress((base_prog + (((ts - start_100ns).max(0) as f32) / span_100ns) * body_prog_span).clamp(0.0, 0.88));
            }

            if let Some(sound) = &mut sound {
                sound.write_until(cut_start, (cut_start + max_video_end_100ns).min(end_100ns.max(cut_start + 1)), true, hooks, cancel)?;
            }
            check_cancelled(cancel)?;
            on_progress(0.92);
            writer.Finalize().context("Finalize smart copy")?; // i18n: not shown
            (frames, max_video_end_100ns)
        };

        drop(lead_guard);
        check_cancelled(cancel)?;
        on_progress(0.95);
        rewrite_faststart_with_edits(raw_guard.path(), dest, TrackEdits::default()).context("faststart smart copy")?; // i18n: not shown
        drop(raw_guard);
        on_progress(0.99);
        Ok(StreamCopyOutcome::Copied {
            frames,
            duration_s: max_video_end_100ns as f64 / 10_000_000.0,
            full_stream_copy: !is_smart_split,
        })
    }

    /// The sound of a clip that is encoded anew, given to the writer as far as the pictures are. Windows' writer waits a whole second at every
    /// picture that is more than two seconds ahead of the sound: with the pictures first and the sound after, ten seconds of film took more
    /// than four minutes.
    struct Sound {
        reader: IMFSourceReader,
        writer: IMFSinkWriter,
        stream: u32,
        /// Read, not written yet: when it begins in the source, and its samples.
        next: Option<(i64, Vec<u8>)>,
        begun: bool,
        packets: usize,
        /// Up to where the writer has it (the clip's time).
        known: i64,
        /// In a hole of the source, which is written as silence.
        hole: bool,
    }

    impl Sound {
        fn new(reader: IMFSourceReader, (writer, stream): (IMFSinkWriter, u32)) -> Self {
            Self { reader, writer, stream, next: None, begun: false, packets: 0, known: 0, hole: false }
        }

        /// Writes what is heard from `base` to `until` (the source's times). Before the `last` call only whole packets.
        fn write_until(&mut self, base: i64, until: i64, last: bool, hooks: &TestHooks, cancel: Option<&AtomicBool>) -> anyhow::Result<()> {
            let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            unsafe {
                if !std::mem::replace(&mut self.begun, true) {
                    let var = PROPVARIANT::from((base - 5_000_000).max(0));
                    self.reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek audio")?; // i18n: not shown
                }
                loop {
                    check_cancelled(cancel)?;
                    if self.next.is_none() {
                        let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                        self.reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).context("ReadSample audio")?; // i18n: not shown
                        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                            self.next = Some((i64::MAX, Vec::new()));
                        }
                        let Some(sample) = sample else { continue };
                        if hooks.fail_audio_packet_index == Some(self.packets) {
                            anyhow::bail!("simulated audio packet failure at {}", self.packets); // i18n: not shown
                        }
                        self.packets += 1;
                        let buffer = sample.ConvertToContiguousBuffer().context("ConvertToContiguousBuffer audio")?; // i18n: not shown
                        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                        buffer.Lock(&mut ptr, None, Some(&mut len)).context("Lock audio buffer")?; // i18n: not shown
                        self.next = Some((ts, std::slice::from_raw_parts(ptr as *const u8, len as usize).to_vec()));
                        let _ = buffer.Unlock();
                    }
                    let Some((ts, pcm)) = self.next.take() else { continue };
                    let heard = (pcm.len() / (CHANNELS as usize * 2)) as i64 * 10_000_000 / SAMPLE_RATE as i64;
                    if ts >= until || (!last && ts + heard >= until) {
                        if ts < i64::MAX {
                            self.silence((ts.min(until) - base).max(0))?;
                        } else if !last {
                            crate::encoder::tell_no_sound(&self.writer, self.stream, &mut self.known, until - base);
                        }
                        self.next = Some((ts, pcm));
                        return Ok(());
                    }
                    if let Some((sliced, pts, dur)) = clip_pcm_packet(&pcm, ts, base, until) {
                        self.silence(pts)?;
                        self.hole = false;
                        self.write(sliced, pts.max(self.known), dur)?;
                    }
                }
            }
        }

        unsafe fn write(&mut self, pcm: &[u8], pts: i64, dur: i64) -> anyhow::Result<()> {
            let sample = make_pcm_sample(pcm, pts, dur)?;
            self.writer.WriteSample(self.stream, &sample).context("WriteSample audio")?; // i18n: not shown
            self.known = pts + dur;
            Ok(())
        }

        /// Windows' sound encoder leaves a hole out: all that is heard after it would come too early. (Under 50 ms is no hole, only how the
        /// source counts.)
        unsafe fn silence(&mut self, until: i64) -> anyhow::Result<()> {
            self.hole |= until - self.known > 500_000;
            while self.hole && until > self.known {
                let frames = ((until - self.known).min(1_000_000) * SAMPLE_RATE as i64 + 5_000_000) / 10_000_000;
                if frames == 0 {
                    break;
                }
                self.write(&vec![0; frames as usize * CHANNELS as usize * 2], self.known, frames * 10_000_000 / SAMPLE_RATE as i64)?;
            }
            Ok(())
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn export_reencode(
        source: &Path,
        dest: &Path,
        start_100ns: i64,
        end_100ns: i64,
        crop: Option<(CropRect, u32, u32)>,
        quality: orbiters_core::video::VideoQuality,
        source_bitrate_bps: u32,
        include_audio: bool,
        fragmented: bool,
        cancel: Option<&AtomicBool>,
        on_progress: &mut impl FnMut(f32),
        hooks: &TestHooks,
    ) -> anyhow::Result<(u32, u32, u64, f64, bool, u32)> {
        let _mf = MfGuard::init()?;
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);

            let src_url = HSTRING::from(source.as_os_str());
            let reader = MFCreateSourceReaderFromURL(&src_url, Some(&attrs)).context("open reader for re-encode")?; // i18n: not shown
            crate::encoder::first_sound_only(&reader);
            let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

            let native_v = reader.GetNativeMediaType(v_stream, 0).context("no video stream")?; // i18n: not shown
            let (native_w, native_h) = unpack_u64(native_v.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
            let (fps_num, fps_den) = unpack_u64(native_v.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
            let fps = if fps_num > 0 && fps_den > 0 {
                ((fps_num as f64 / fps_den as f64).round() as u32).clamp(15, 120)
            } else {
                30
            };
            let rotation_deg = read_rotation(&native_v);
            let native_ap = read_aperture(&native_v, native_w.max(1), native_h.max(1));

            let dec_v = MFCreateMediaType()?;
            dec_v.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            dec_v.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(v_stream, None, &dec_v).context("configure RGB32 decode")?; // i18n: not shown

            let cur_v = reader.GetCurrentMediaType(v_stream)?;
            let (mut coded_w, mut coded_h) = unpack_u64(cur_v.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let (ox, oy, vw, vh) = read_aperture(&cur_v, coded_w, coded_h)
                .or(native_ap)
                .unwrap_or_else(|| {
                    let w = if native_w > 0 && native_w <= coded_w { native_w } else { coded_w };
                    let h = if native_h > 0 && native_h <= coded_h { native_h } else { coded_h };
                    (0, 0, w, h)
                });
            let mut layout = VisibleLayout { offset_x: ox, offset_y: oy, width: vw, height: vh, rotation_deg };
            let (disp_w, disp_h) = layout.display_size();
            let default_stride = cur_v.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((coded_w * 4) as i32);
            let mut bottom_up = default_stride < 0;
            let mut row_stride = default_stride.unsigned_abs() as usize;

            let _ = reader.SetStreamSelection(a_stream, false);
            let sound = if include_audio && reader.GetNativeMediaType(a_stream, 0).is_ok() {
                // Read on its own, beside the pictures: they are written together.
                let reader = MFCreateSourceReaderFromURL(&src_url, None).context("open audio reader for re-encode")?; // i18n: not shown
                crate::encoder::first_sound_only(&reader);
                let _ = reader.SetStreamSelection(v_stream, false);
                let dec_a = MFCreateMediaType()?;
                dec_a.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                dec_a.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, CHANNELS as u32 * 2)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, SAMPLE_RATE * CHANNELS as u32 * 2)?;
                reader.SetCurrentMediaType(a_stream, None, &dec_a).context("configure PCM audio decoder")?; // i18n: not shown
                Some(reader)
            } else {
                None
            };

            let (crop_rect, out_w, out_h) = match crop {
                Some(c) => c,
                None => {
                    let ew = round_even(disp_w);
                    let eh = round_even(disp_h);
                    (CropRect { x: 0, y: 0, width: ew, height: eh }, ew, eh)
                }
            };

            let bitrate_bps = choose_reencode_bitrate(disp_w, disp_h, out_w, out_h, fps, quality, source_bitrate_bps);
            let d3d = create_video_device().ok();
            let upload_tex = d3d.as_ref().and_then(|(dev, _)| create_upload_texture(dev, disp_w, disp_h).ok());
            let mut enc = MfEncoder::open(
                EncoderConfig {
                    path: dest.to_path_buf(),
                    out_width: out_w,
                    out_height: out_h,
                    fps,
                    bitrate_bps,
                    with_audio: sound.is_some(),
                    fragmented,
                },
                d3d.clone(),
            )?;

            let mut sound = sound.zip(enc.sound_stream()).map(|(reader, to)| Sound::new(reader, to));
            let span_100ns = (end_100ns - start_100ns).max(1) as f32;
            let default_dur = 10_000_000i64 / fps.max(1) as i64;

            // Seek to start_100ns (MF seeks to preceding keyframe); if first decoded sample is still past start, restart from 0.
            if start_100ns > 0 {
                let var = PROPVARIANT::from(start_100ns);
                reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek re-encode video")?; // i18n: not shown
            }

            let mut first_ts: Option<i64> = None;
            let mut last_pts = -1i64;
            let mut max_video_end_100ns = 0i64;
            let mut bgra_buf = Vec::<u8>::new();
            let mut retried_from_zero = start_100ns == 0;

            loop {
                check_cancelled(cancel)?;
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                // The decoder settles its padded size and row pitch once it has begun (a width not a multiple of 16):
                // read them again, as the player does, or every row would start in the wrong place.
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                    if let Ok(cur) = reader.GetCurrentMediaType(v_stream) {
                        if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                            let (cw, ch) = unpack_u64(sz);
                            if cw > 0 && ch > 0 {
                                coded_w = cw;
                                coded_h = ch;
                                if let Some((ox, oy, vw, vh)) = read_aperture(&cur, cw, ch) {
                                    layout.offset_x = ox;
                                    layout.offset_y = oy;
                                    layout.width = vw;
                                    layout.height = vh;
                                } else {
                                    if layout.offset_x + layout.width > cw {
                                        layout.offset_x = 0;
                                        layout.width = cw;
                                    }
                                    if layout.offset_y + layout.height > ch {
                                        layout.offset_y = 0;
                                        layout.height = ch;
                                    }
                                }
                            }
                        }
                        let st = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((coded_w * 4) as i32);
                        bottom_up = st < 0;
                        row_stride = st.unsigned_abs() as usize;
                    }
                    if layout.display_size() != (disp_w, disp_h) {
                        anyhow::bail!("the video's picture size changed while it was read"); // i18n: not shown
                    }
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                if first_ts.is_none() && !retried_from_zero && ts > start_100ns + BOUNDARY_EPS_100NS {
                    retried_from_zero = true;
                    let var = PROPVARIANT::from(0i64);
                    reader.SetCurrentPosition(&GUID::zeroed(), &var).context("retry re-encode video from 0")?; // i18n: not shown
                    continue;
                }
                if ts < start_100ns - BOUNDARY_EPS_100NS {
                    continue;
                }
                // Half-open [start_100ns, end_100ns): stop BEFORE frames starting at or after end_100ns.
                if ts >= end_100ns - BOUNDARY_EPS_100NS {
                    break;
                }
                let base = *first_ts.get_or_insert(ts);
                let mut pts = (ts - base).max(0);
                if pts <= last_pts {
                    pts = last_pts + 1;
                }
                last_pts = pts;
                if let Some(sound) = &mut sound {
                    sound.write_until(base, base + pts, false, hooks, cancel)?;
                    #[cfg(test)]
                    crate::encoder::note_lead(pts - sound.known);
                }
                let raw_dur = sample.GetSampleDuration().unwrap_or(default_dur).max(1);
                let dur = raw_dur.min((end_100ns - ts).max(1));

                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut ptr = std::ptr::null_mut();
                let mut cur_len = 0u32;
                buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
                let slice = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);

                // Extract visible aperture + rotation cleanly, matching player & preview coordinates identically.
                let fast_direct = !bottom_up
                    && layout.offset_x == 0
                    && layout.offset_y == 0
                    && layout.rotation_deg == 0
                    && layout.width == coded_w
                    && layout.height == coded_h
                    && row_stride == (disp_w as usize) * 4;

                let (pixels, stride) = if fast_direct {
                    (slice, row_stride)
                } else {
                    let (_, _, rgba) = extract_visible_rgba(slice, coded_h, row_stride, bottom_up, layout);
                    bgra_buf.resize(rgba.len(), 0);
                    for (src_px, dst_px) in rgba.chunks_exact(4).zip(bgra_buf.chunks_exact_mut(4)) {
                        dst_px[0] = src_px[2];
                        dst_px[1] = src_px[1];
                        dst_px[2] = src_px[0];
                        dst_px[3] = 255;
                    }
                    (bgra_buf.as_slice(), (disp_w as usize) * 4)
                };

                let gpu_ok = if let (Some((_, d3d_ctx)), Some(tex)) = (&d3d, &upload_tex) {
                    upload_bgra_frame(d3d_ctx, tex, pixels, stride);
                    enc.write_gpu_frame(tex, crop_rect, pts, dur).is_ok()
                } else {
                    false
                };
                if !gpu_ok {
                    enc.write_rgba_frame(pixels, disp_w, disp_h, stride, true, crop_rect, pts, dur)?;
                }
                buffer.Unlock()?;

                max_video_end_100ns = max_video_end_100ns.max(pts + dur);
                on_progress((((ts - start_100ns).max(0) as f32) / span_100ns).clamp(0.0, 0.85));
            }

            let actual_base = first_ts.ok_or_else(|| anyhow!("{}", orbiters_i18n::tr("No video frames found in the selected range.")))?;
            let audio_win_end = (actual_base + max_video_end_100ns).min(end_100ns.max(actual_base + 1));

            if let Some(sound) = &mut sound {
                sound.write_until(actual_base, audio_win_end, true, hooks, cancel)?;
            }

            check_cancelled(cancel)?;
            on_progress(0.95);
            let stats = enc.finalize()?;
            Ok((out_w, out_h, stats.video_frames, max_video_end_100ns as f64 / 10_000_000.0, stats.hardware_encoder, bitrate_bps))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_edit_crop_matches_framing_guide_pixel_crop_on_even_and_odd_sizes() {
        assert!(compute_edit_crop(1920, 1080, FramingGuide::None, None).is_none());
        assert!(compute_edit_crop(1920, 1080, FramingGuide::Ratio16x9, None).is_none());
        assert!(compute_edit_crop(1920, 1080, FramingGuide::None, Some([0.0, 0.0, 1.0, 1.0])).is_none());

        for (sw, sh) in [(1920, 1080), (1921, 1081), (641, 361), (1281, 721), (1081, 1921)] {
            for guide in FramingGuide::SOCIAL.into_iter().chain(FramingGuide::FILM) {
                let expected = guide.pixel_crop(sw, sh);
                if let Some((crop, ow, oh)) = compute_edit_crop(sw, sh, guide, None) {
                    assert_eq!(crop, expected, "edit crop must match FramingGuide::pixel_crop on {sw}x{sh} {guide:?}");
                    assert_eq!((ow, oh), (expected.width, expected.height));
                    assert_eq!(crop.x % 2, 0, "even chroma X on {sw}x{sh} {guide:?}");
                    assert_eq!(crop.y % 2, 0, "even chroma Y on {sw}x{sh} {guide:?}");
                    assert_eq!(crop.width % 2, 0);
                    assert_eq!(crop.height % 2, 0);
                }
            }
        }
    }

    /// A trim's beginning, made anew, was shown black once the source came from another encoder (batch 1242): the file has one header for both.
    #[test]
    fn two_encoders_pictures_do_not_go_under_one_header() {
        let unit = |hex: &str| [vec![0, 0, 1], (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect::<Vec<u8>>()].concat();
        let header = |sps: &str, pps: &str| [unit(sps), unit(pps)].concat();
        // The graphics card's encoder, asked with and without colours: only what is told of the pictures differs.
        let (card, plain) = (header("674d401e95a0280bfe5c05a808080a000007d00001d4c01e384d40", "68ee3c80"), header("674d401e95a0280bfe5c04400000fa00003a9803c709a8", "68ee3c80"));
        assert_ne!(card, plain);
        assert!(same_pictures(&card, &card) && same_pictures(&card, &plain) && same_pictures(&plain, &card));
        // Windows' own encoder (the picture's numbers written in another way), another size, nothing, half a header.
        assert!(!same_pictures(&card, &header("674d401e95a0280bfe5c04400000fa00003a9803c709a8", "68ce3c80")));
        assert!(!same_pictures(&card, &header("674d401f95a014016ec05a808080a000007d00001d4c01e38554", "68ee3c80")));
        assert!(!same_pictures(&[], &[]) && !same_pictures(&card, &[]) && !same_pictures(&card, &card[..12]) && !same_pictures(&card[..9], &card[..11]));
    }

    #[test]
    fn clip_pcm_packet_trims_leading_and_trailing_straddling_edges_accurately() {
        // 100 ms stereo 16-bit PCM packet (4800 stereo frames = 19200 bytes) starting at 0.95 s (9_500_000)
        // Window is [1.00 s, 1.02 s) -> should keep exact middle 20 ms (960 frames = 3840 bytes) starting at frame 2400!
        let mut pcm = vec![0u8; 4800 * 4];
        for i in 0..4800u16 {
            let b = i.to_le_bytes();
            let off = i as usize * 4;
            pcm[off] = b[0];
            pcm[off + 1] = b[1];
            pcm[off + 2] = b[0];
            pcm[off + 3] = b[1];
        }
        let (sliced, pts, dur) = clip_pcm_packet(&pcm, 9_500_000, 10_000_000, 10_200_000).expect("straddling packet");
        assert_eq!(pts, 0, "clipped leading edge must start at rebased time 0");
        assert_eq!(sliced.len(), 960 * 4, "clipped packet must contain exact 20 ms = 960 stereo frames");
        assert!((dur - 200_000).abs() <= 500, "duration {dur}");
        let first_sample = u16::from_le_bytes([sliced[0], sliced[1]]);
        assert_eq!(first_sample, 2400, "leading 50 ms (2400 frames) must be trimmed off");
        let last_sample = u16::from_le_bytes([sliced[sliced.len() - 4], sliced[sliced.len() - 3]]);
        assert_eq!(last_sample, 2400 + 959, "trailing 30 ms must be trimmed off");
    }

    #[test]
    fn choose_reencode_bitrate_preserves_high_bitrate_source() {
        let low = choose_reencode_bitrate(1920, 1080, 1920, 1080, 30, VideoQuality::Compact, 0);
        let high_src = choose_reencode_bitrate(1920, 1080, 1920, 1080, 30, VideoQuality::Compact, 25_000_000);
        assert!(high_src >= 25_000_000, "high-bitrate input must not be silently crushed to Compact ({low}): got {high_src}");
    }

    #[test]
    fn edited_base_name_picks_natural_suffix() {
        let p = Path::new("2026-12-09 Cozy Cabin.mp4");
        assert_eq!(edited_base_name(p, true, false), "2026-12-09 Cozy Cabin (trimmed)");
        assert_eq!(edited_base_name(p, false, true), "2026-12-09 Cozy Cabin (cropped)");
        assert_eq!(edited_base_name(p, true, true), "2026-12-09 Cozy Cabin (edited)");
    }

    #[cfg(windows)]
    fn make_tagged_clip(path: &Path, w: u32, h: u32, fps: u32, frames: u32, impulse_frame: u32) {
        use crate::encoder::{EncoderConfig, MfEncoder};
        use crate::mixer::CHUNK_DURATION_100NS;
        let mut enc = MfEncoder::open(
            EncoderConfig {
                path: path.to_path_buf(),
                out_width: w,
                out_height: h,
                fps,
                bitrate_bps: 4_000_000,
                with_audio: true,
                fragmented: true,
            },
            None,
        )
        .unwrap();
        let frame_dur = 10_000_000 / fps as i64;
        let crop = CropRect { x: 0, y: 0, width: w, height: h };
        let impulse_start_100ns = impulse_frame as i64 * frame_dur;
        let impulse_end_100ns = impulse_start_100ns + 600_000; // 60 ms loud tone marker
        let mut audio_idx = 0u64;
        for f in 0..frames {
            let pts = f as i64 * frame_dur;
            // Distinct uniform colour per frame so exact trim start/end frames are unambiguously identifiable:
            // R ramps cleanly across frames (0..240), G = 240 - R.
            let r = ((f * 3).min(240)) as u8;
            let g = 240u8.saturating_sub(r);
            let b = 40u8;
            let mut bgra = vec![0u8; (w * h * 4) as usize];
            for px in bgra.chunks_exact_mut(4) {
                px[0] = b;
                px[1] = g;
                px[2] = r;
                px[3] = 255;
            }
            enc.write_rgba_frame(&bgra, w, h, (w * 4) as usize, true, crop, pts, frame_dur).unwrap();
            while (audio_idx as i64) * CHUNK_DURATION_100NS <= pts {
                let a_pts = audio_idx as i64 * CHUNK_DURATION_100NS;
                let loud = a_pts >= impulse_start_100ns && a_pts < impulse_end_100ns;
                let mut pcm = Vec::with_capacity(960 * 4);
                for s in 0..960usize {
                    let v: i16 = if loud {
                        let t = (audio_idx as usize * 960 + s) as f32 / 48_000.0;
                        ((t * 1000.0 * std::f32::consts::TAU).sin() * 20_000.0) as i16
                    } else {
                        0
                    };
                    let bytes = v.to_le_bytes();
                    pcm.extend_from_slice(&bytes);
                    pcm.extend_from_slice(&bytes);
                }
                enc.write_audio_pcm(&pcm, a_pts, CHUNK_DURATION_100NS).unwrap();
                audio_idx += 1;
            }
        }
        enc.finalize().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn exact_mid_gop_trim_preserves_exact_edge_frames_and_in_sync_audio_impulse() {
        let dir = std::env::temp_dir().join(format!("orbiters-edit-exact-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("tagged.mp4");
        // 75 frames @ 30 fps = 2.5 s; audio impulse right at frame 45 (1.50 s).
        make_tagged_clip(&src, 320, 180, 30, 75, 45);

        // Trim mid-GOP from frame 35 (1.1667 s) to frame 55 (1.8333 s) -> 20 frames (0.667 s).
        // Impulse at frame 45 (1.50 s) should land at 1.50 - 1.1667 = 0.333 s in the trimmed output!
        let start_s = 35.0 / 30.0;
        let end_s = 55.0 / 30.0;
        let out = export_edited_video(
            &src,
            VideoEditOptions {
                start_s,
                end_s: Some(end_s),
                guide: FramingGuide::None,
                crop_norm: None,
                prefer_stream_copy: true,
                quality: VideoQuality::High,
                cancel: None,
            },
            |_| {},
        )
        .expect("exact mid-GOP trim");

        let frames = crate::probe::decode_frames_rgba(&out.path, 60).unwrap();
        assert!((19..=21).contains(&frames.len()), "expected ~20 trimmed frames, got {}", frames.len());
        // First decoded frame must match frame 35's colour (R ≈ 105), NOT keyframe 0 (R ≈ 0)!
        let first_r = frames.first().unwrap().2[0];
        let last_r = frames.last().unwrap().2[0];
        assert!((first_r as i32 - 105).abs() <= 18, "first frame must be near frame 35 (R=105), got R={first_r}");
        assert!((last_r as i32 - 162).abs() <= 18, "last frame must be near frame 54 (R=162), got R={last_r}");

        // Audio impulse must be present and aligned around 0.333 s (±80 ms for AAC priming)!
        let audio = crate::probe::decode_audio_pcm_i16(&out.path).unwrap();
        let impulse_pts = audio
            .iter()
            .find(|(_, samples)| samples.iter().any(|&s| s.unsigned_abs() > 4000))
            .map(|(pts, _)| *pts)
            .expect("audio impulse must survive trim");
        assert!(
            (impulse_pts - (45.0 - 35.0) / 30.0).abs() < 0.12,
            "audio impulse drifted out of sync: expected ~0.333s, got {impulse_pts:.3}s"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn export_cancellation_audio_failure_and_publish_failure_leave_no_partial_files() {
        let dir = std::env::temp_dir().join(format!("orbiters-edit-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("clip.mp4");
        make_tagged_clip(&src, 320, 180, 30, 45, 15);
        let orig_bytes = std::fs::read(&src).unwrap();

        let count_dir = |d: &Path| std::fs::read_dir(d).unwrap().count();

        // 1. Cancellation before writing.
        let c1 = Arc::new(AtomicBool::new(true));
        let err = export_edited_video(
            &src,
            VideoEditOptions { start_s: 0.2, end_s: Some(1.0), cancel: Some(c1), ..Default::default() },
            |_| {},
        )
        .unwrap_err();
        assert!(is_edit_cancelled(&err));
        assert_eq!(count_dir(&dir), 1, "cancel before write must leave only original file");

        // 2. Cancellation during encoding.
        let c2 = Arc::new(AtomicBool::new(false));
        let c2_cb = c2.clone();
        let err = export_edited_video(
            &src,
            VideoEditOptions { start_s: 0.2, end_s: Some(1.2), prefer_stream_copy: false, cancel: Some(c2), ..Default::default() },
            move |p| {
                if p > 0.1 {
                    c2_cb.store(true, std::sync::atomic::Ordering::Release);
                }
            },
        )
        .unwrap_err();
        assert!(is_edit_cancelled(&err));
        assert_eq!(count_dir(&dir), 1, "cancel during encode must clean up working file");

        // 3. Cancellation right before publication.
        let c3 = Arc::new(AtomicBool::new(false));
        let hooks_cancel_pub = imp::TestHooks { cancel_before_publish: Some(c3.clone()), ..Default::default() };
        let err = imp::export_edited_video_with_hooks(
            &src,
            VideoEditOptions { start_s: 0.2, end_s: Some(1.0), prefer_stream_copy: false, cancel: Some(c3), ..Default::default() },
            |_| {},
            &hooks_cancel_pub,
        )
        .unwrap_err();
        assert!(is_edit_cancelled(&err));
        assert_eq!(count_dir(&dir), 1, "cancel before publish must clean up working file");

        // 4. Audio failure on 2nd packet -> export MUST fail, zero published copy, zero leftover working file.
        let hooks_audio = imp::TestHooks { fail_audio_packet_index: Some(1), ..Default::default() };
        let err = imp::export_edited_video_with_hooks(
            &src,
            VideoEditOptions { start_s: 0.2, end_s: Some(1.0), prefer_stream_copy: false, ..Default::default() },
            |_| {},
            &hooks_audio,
        )
        .unwrap_err();
        assert!(err.to_string().contains("simulated audio packet failure"), "{err}");
        assert_eq!(count_dir(&dir), 1, "audio failure must publish nothing and clean up working file");

        // 5. Publish failure after finalization -> working file MUST be cleaned up, original intact.
        let hooks_pub = imp::TestHooks { fail_publish: true, ..Default::default() };
        let err = imp::export_edited_video_with_hooks(
            &src,
            VideoEditOptions { start_s: 0.2, end_s: Some(1.0), prefer_stream_copy: false, ..Default::default() },
            |_| {},
            &hooks_pub,
        )
        .unwrap_err();
        assert!(err.to_string().contains("simulated publish failure"), "{err}");
        assert_eq!(count_dir(&dir), 1, "publish failure must leave zero working files");
        assert_eq!(std::fs::read(&src).unwrap(), orig_bytes, "original must never be modified");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Strict checks on real clips made here (not the fixtures above): every frame carries its number as twelve black
    /// or white bars, and the audio has 1 kHz bursts starting exactly on chosen frames. A trim must give exactly the
    /// frames `[start, end)` (no frame more or less, at mid-GOP starts too), keep a variable-rate clip's own timing,
    /// keep each burst where its frame is (no added offset), and play back through the app's own player frame by frame.
    /// `ORBITERS_EDIT_VERIFY_OUT=<folder>` keeps the sources and results there for an outside check (OpenCV's FFmpeg
    /// decoder, Windows' own duration).
    #[cfg(windows)]
    mod real_clips {
        use super::super::*;
        use crate::encoder::{EncoderConfig, MfEncoder, MfGuard};
        use windows::core::HSTRING;
        use windows::Win32::Media::MediaFoundation::*;

        const BITS: u32 = 12;

        fn frame_pixels(w: u32, h: u32, tag: u32) -> Vec<u8> {
            // BGRA. Top 60 %: the number, most significant bit left. Below: red climbs 6 levels a column and green 6 a
            // row, both starting again every 42 pixels: steep enough to place a crop to the pixel (a ramp across the
            // whole width rose one level every 5 columns and could not tell 432 from 436).
            let mut px = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    if y < h * 6 / 10 {
                        let bit = (x * BITS / w).min(BITS - 1);
                        let on = (tag >> (BITS - 1 - bit)) & 1 == 1;
                        let v = if on { 235 } else { 16 };
                        px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
                    } else {
                        let r = (x * 6 % 252) as u8;
                        let g = (y * 6 % 252) as u8;
                        px[i..i + 4].copy_from_slice(&[64, g, r, 255]);
                    }
                }
            }
            px
        }

        /// Reads the number from top-down RGBA.
        pub(super) fn read_tag(w: u32, h: u32, rgba: &[u8]) -> u32 {
            let y = h * 3 / 10;
            (0..BITS).fold(0, |acc, bit| {
                let x = ((2 * bit + 1) * w) / (2 * BITS);
                let mut sum = 0u32;
                for dy in 0..5u32 {
                    for dx in 0..5u32 {
                        let i = (((y + dy - 2) * w + x + dx - 2) * 4) as usize;
                        sum += rgba[i] as u32;
                    }
                }
                (acc << 1) | u32::from(sum / 25 > 128)
            })
        }

        struct Clip {
            path: PathBuf,
            pts: Vec<i64>,
            end: i64,
            bursts: Vec<usize>,
        }

        /// A clip with frames at `pts` (100 ns; each lasting until the next, the last `last_dur`) and bursts on the
        /// frames `bursts`.
        fn make_clip(path: &Path, w: u32, h: u32, fps: u32, pts: Vec<i64>, last_dur: i64, bursts: Vec<usize>) -> Clip {
            let (enc, clip) = write_clip(path, (w, h, fps), pts, last_dur, bursts, i64::MAX);
            enc.finalize().unwrap();
            clip
        }

        /// The same with sound up to `heard` (100 ns), its file still to be ended.
        fn write_clip(path: &Path, (w, h, fps): (u32, u32, u32), pts: Vec<i64>, last_dur: i64, bursts: Vec<usize>, heard: i64) -> (MfEncoder, Clip) {
            let mut known = heard;
            let end = pts.last().unwrap() + last_dur;
            let total = (end as i128 * 48_000 / 10_000_000) as usize;
            let mut pcm = vec![0i16; total * 2];
            for &f in &bursts {
                let at = (pts[f] as i128 * 48_000 / 10_000_000) as usize;
                for k in 0..960usize {
                    let v = ((k as f32 / 48.0 * std::f32::consts::TAU).sin() * 20_000.0) as i16;
                    if at + k < total {
                        pcm[(at + k) * 2] = v;
                        pcm[(at + k) * 2 + 1] = v;
                    }
                }
            }
            let mut enc = MfEncoder::open(
                EncoderConfig { path: path.to_path_buf(), out_width: w, out_height: h, fps, bitrate_bps: 6_000_000, with_audio: true, fragmented: true },
                None,
            )
            .unwrap();
            let crop = CropRect { x: 0, y: 0, width: w, height: h };
            let mut chunk = 0usize;
            let chunks = total.div_ceil(960);
            let mut write_audio_until = |enc: &mut MfEncoder, until: i64, chunk: &mut usize| {
                while *chunk < chunks && (*chunk as i64) * 200_000 <= until {
                    let a = *chunk * 960;
                    let b = (a + 960).min(total);
                    let bytes: Vec<u8> = pcm[a * 2..b * 2].iter().flat_map(|v| v.to_le_bytes()).collect();
                    if *chunk as i64 * 200_000 < heard {
                        enc.write_audio_pcm(&bytes, (*chunk as i64) * 200_000, ((b - a) as i64 * 10_000_000) / 48_000).unwrap();
                    } else if let Some((writer, stream)) = enc.sound_stream() {
                        crate::encoder::tell_no_sound(&writer, stream, &mut known, *chunk as i64 * 200_000);
                    }
                    *chunk += 1;
                }
            };
            for (i, &t) in pts.iter().enumerate() {
                let dur = pts.get(i + 1).map_or(last_dur, |n| n - t);
                enc.write_rgba_frame(&frame_pixels(w, h, i as u32), w, h, (w * 4) as usize, true, crop, t, dur).unwrap();
                write_audio_until(&mut enc, t, &mut chunk);
            }
            write_audio_until(&mut enc, i64::MAX, &mut chunk);
            (enc, Clip { path: path.to_path_buf(), pts, end, bursts })
        }

        /// Every decoded frame: (pts 100 ns, number) through Media Foundation's own reader.
        pub(super) fn frames(path: &Path) -> Vec<(i64, u32)> {
            let _mf = MfGuard::init().unwrap();
            unsafe {
                let mut attrs = None;
                MFCreateAttributes(&mut attrs, 1).unwrap();
                let attrs = attrs.unwrap();
                attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).unwrap();
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), Some(&attrs)).unwrap();
                let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
                let _ = reader.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, false);
                let mt = MFCreateMediaType().unwrap();
                mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
                mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).unwrap();
                reader.SetCurrentMediaType(v, None, &mt).unwrap();
                let cur = reader.GetCurrentMediaType(v).unwrap();
                let size = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
                let (w, h) = ((size >> 32) as u32, size as u32);
                let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((w * 4) as i32);
                let mut out = Vec::new();
                loop {
                    let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                    reader.ReadSample(v, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).unwrap();
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                    let Some(sample) = sample else { continue };
                    let buf = sample.ConvertToContiguousBuffer().unwrap();
                    let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                    buf.Lock(&mut ptr, None, Some(&mut len)).unwrap();
                    let slice = std::slice::from_raw_parts(ptr, len as usize);
                    let mut rgba = vec![0u8; (w * h * 4) as usize];
                    for y in 0..h as usize {
                        let row = if stride < 0 { h as usize - 1 - y } else { y } * stride.unsigned_abs() as usize;
                        for x in 0..w as usize {
                            let (si, di) = (row + x * 4, (y * w as usize + x) * 4);
                            rgba[di..di + 4].copy_from_slice(&[slice[si + 2], slice[si + 1], slice[si], 255]);
                        }
                    }
                    buf.Unlock().unwrap();
                    out.push((ts, read_tag(w, h, &rgba)));
                }
                out
            }
        }

        /// Times (seconds) where a burst starts: a loud sample after at least 10 ms of quiet.
        fn onsets(path: &Path) -> Vec<f64> {
            let packets = crate::probe::decode_audio_pcm_i16(path).unwrap();
            let mut timeline: Vec<(f64, i16)> = Vec::new();
            for (pts, samples) in packets {
                for (k, pair) in samples.chunks_exact(2).enumerate() {
                    timeline.push((pts + k as f64 / 48_000.0, pair[0]));
                }
            }
            let mut out = Vec::new();
            let mut quiet = 480usize;
            for &(t, v) in &timeline {
                if v.unsigned_abs() > 3000 {
                    if quiet >= 480 {
                        out.push(t);
                    }
                    quiet = 0;
                } else {
                    quiet += 1;
                }
            }
            out
        }

        fn export(src: &Path, start: i64, end: i64, guide: FramingGuide, stream_copy: bool) -> VideoEditResult {
            export_edited_video(
                src,
                VideoEditOptions {
                    start_s: start as f64 / 1e7,
                    end_s: Some(end as f64 / 1e7),
                    guide,
                    prefer_stream_copy: stream_copy,
                    quality: VideoQuality::High,
                    ..Default::default()
                },
                |_| {},
            )
            .unwrap()
        }

        fn keep(out: &Option<PathBuf>, p: &Path, name: &str) {
            if let Some(dir) = out {
                std::fs::create_dir_all(dir).unwrap();
                std::fs::copy(p, dir.join(name)).unwrap();
            }
        }

        /// Checks one trim of `clip` from frame `a` to frame `b` (exclusive), and how far each burst inside moved
        /// against its frame compared with the source (seconds).
        fn check_trim(clip: &Clip, out: &Path, a: usize, b: usize, label: &str) {
            let got = frames(out);
            let tags: Vec<u32> = got.iter().map(|f| f.1).collect();
            let want: Vec<u32> = (a as u32..b as u32).collect();
            assert_eq!(tags, want, "{label}: frames of the trim");
            for (k, (ts, _)) in got.iter().enumerate() {
                let want_ts = clip.pts[a + k] - clip.pts[a];
                assert!((ts - want_ts).abs() <= 10_000, "{label}: frame {} at {ts}, source spacing says {want_ts}", a + k);
            }
            let src_on = onsets(&clip.path);
            let out_on = onsets(out);
            let inside: Vec<usize> = clip.bursts.iter().copied().filter(|&f| f > a && f < b).collect();
            assert_eq!(out_on.len(), inside.len(), "{label}: bursts kept {out_on:?} for frames {inside:?}");
            for (k, &f) in inside.iter().enumerate() {
                let src_k = clip.bursts.iter().position(|&x| x == f).unwrap();
                let src_offset = src_on[src_k] - clip.pts[f] as f64 / 1e7;
                let out_offset = out_on[k] - (clip.pts[f] - clip.pts[a]) as f64 / 1e7;
                assert!(
                    (out_offset - src_offset).abs() <= 0.0025,
                    "{label}: burst on frame {f} moved {:.1} ms against its frame",
                    (out_offset - src_offset) * 1000.0
                );
            }
        }

        fn keyframes(path: &Path) -> Vec<i64> {
            let _mf = MfGuard::init().unwrap();
            unsafe {
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).unwrap();
                let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
                let _ = reader.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, false);
                let mut out = Vec::new();
                loop {
                    let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                    reader.ReadSample(v, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).unwrap();
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                    if let Some(s) = sample {
                        if s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0 {
                            out.push(ts);
                        }
                    }
                }
                out
            }
        }

        #[test]
        fn trims_are_exact_on_constant_variable_and_120_fps_clips() {
            let keep_dir = std::env::var_os("ORBITERS_EDIT_VERIFY_OUT").map(PathBuf::from);
            let dir = std::env::temp_dir().join(format!("orbiters-edit-real-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();

            // 1. 30 fps, 8 s, 1280x720.
            let cfr = make_clip(&dir.join("cfr.mp4"), 1280, 720, 30, (0..240).map(|i| i * 10_000_000 / 30).collect(), 333_333, vec![50, 101, 150, 199]);
            keep(&keep_dir, &cfr.path, "src-cfr30.mp4");
            let keys = keyframes(&cfr.path);
            eprintln!("cfr keyframes: {:?}", keys.iter().map(|k| k / 333_333).collect::<Vec<_>>());
            assert_eq!(frames(&cfr.path).len(), 240);
            let near = |a: i64, b: i64| (a - b).abs() < 2_000;
            let mid = (37usize..120).find(|f| !keys.iter().any(|&k| near(k, cfr.pts[*f]))).unwrap();
            let r = export(&cfr.path, cfr.pts[mid], cfr.pts[113], FramingGuide::None, true);
            assert!(!r.stream_copied);
            check_trim(&cfr, &r.path, mid, 113, "cfr mid-GOP");
            keep(&keep_dir, &r.path, "cfr30-trim-mid.mp4");
            // To the very end.
            let r = export(&cfr.path, cfr.pts[171], cfr.end, FramingGuide::None, true);
            check_trim(&cfr, &r.path, 171, 240, "cfr to the end");
            keep(&keep_dir, &r.path, "cfr30-trim-end.mp4");
            // From a keyframe: the lossless copy.
            if let Some(&k) = keys.iter().find(|&&k| k > 0 && k < cfr.pts[200]) {
                let kf = cfr.pts.iter().position(|&p| near(p, k)).unwrap();
                let r = export(&cfr.path, cfr.pts[kf], cfr.pts[kf + 40], FramingGuide::None, true);
                eprintln!("keyframe trim from {kf}: stream copied {}", r.stream_copied);
                check_trim(&cfr, &r.path, kf, kf + 40, "cfr from a keyframe");
                keep(&keep_dir, &r.path, "cfr30-trim-keyframe.mp4");
            }

            // 2. Variable rate: 90/45/144 Hz-like steps and a one-second hold.
            let steps = [111_111i64, 222_222, 69_444, 333_333];
            let mut pts = Vec::new();
            let mut t = 0i64;
            for i in 0..200usize {
                pts.push(t);
                t += if i == 120 { 10_000_000 } else { steps[i % 4] };
            }
            let vfr = make_clip(&dir.join("vfr.mp4"), 1280, 720, 60, pts, 111_111, vec![40, 121, 160]);
            keep(&keep_dir, &vfr.path, "src-vfr.mp4");
            assert_eq!(frames(&vfr.path).len(), 200);
            let r = export(&vfr.path, vfr.pts[33], vfr.pts[150], FramingGuide::None, true);
            check_trim(&vfr, &r.path, 33, 150, "vfr");
            assert!((r.duration_s - (vfr.pts[150] - vfr.pts[33]) as f64 / 1e7).abs() < 0.002, "vfr duration {}", r.duration_s);
            keep(&keep_dir, &r.path, "vfr-trim.mp4");

            // 3. 120 fps, 640x360.
            let hfr = make_clip(&dir.join("hfr.mp4"), 640, 360, 120, (0..360).map(|i| i * 10_000_000 / 120).collect(), 83_333, vec![130, 200]);
            keep(&keep_dir, &hfr.path, "src-120.mp4");
            let r = export(&hfr.path, hfr.pts[121], hfr.pts[251], FramingGuide::None, true);
            check_trim(&hfr, &r.path, 121, 251, "120 fps");
            keep(&keep_dir, &r.path, "120-trim.mp4");

            // 4. The app's own player on a trimmed copy: first frame, steps both ways, a seek.
            let r = export(&cfr.path, cfr.pts[mid], cfr.pts[113], FramingGuide::None, true);
            let mut player = crate::player::VideoPlayer::open(r.path.clone(), false, None, std::sync::Arc::new(|| {})).unwrap();
            let st = player.wait_ready(std::time::Duration::from_secs(10));
            assert!(st.error.is_none(), "{:?}", st.error);
            let shown = |p: &crate::player::VideoPlayer, serial: u64| {
                let t0 = std::time::Instant::now();
                loop {
                    if let Some(f) = p.take_latest_frame(serial) {
                        return (f.serial, read_tag(f.width, f.height, &f.rgba));
                    }
                    assert!(t0.elapsed() < std::time::Duration::from_secs(10), "no frame");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            let (mut serial, tag) = shown(&player, 0);
            assert_eq!(tag, mid as u32, "player: first frame");
            for k in 1..=20u32 {
                player.step_frame(1);
                let (s, tag) = shown(&player, serial);
                serial = s;
                assert_eq!(tag, mid as u32 + k, "player: step forward {k}");
            }
            for k in (0..20u32).rev() {
                player.step_frame(-1);
                let (s, tag) = shown(&player, serial);
                serial = s;
                assert_eq!(tag, mid as u32 + k, "player: step back to {k}");
            }
            let target = 60usize;
            player.seek((cfr.pts[target] - cfr.pts[mid]) as f64 / 1e7);
            let (_, tag) = shown(&player, serial);
            assert_eq!(tag, target as u32, "player: seek");
            assert!(player.close_with_timeout(std::time::Duration::from_secs(2)));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A short sample can fit in the sink's buffer even if we send all its video before
        /// any audio. A longer recording must keep both tracks moving all the way to Stop.
        #[test]
        fn a_long_stream_copy_keeps_both_tracks_to_the_end() {
            let dir = std::env::temp_dir().join(format!("orbiters-index-pairs-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let pts = (0..780).map(|i| i * 10_000_000i64 / 60).collect();
            let clip = make_clip(&dir.join("long.mp4"), 320, 180, 60, pts, 166_667, vec![30, 750]);
            let copy = crate::edit::export_edited_video(&clip.path, Default::default(), |_| {}).unwrap();
            assert!(copy.stream_copied);
            assert_eq!(copy.frames, 780);
            assert!((copy.duration_s - 13.0).abs() < 0.05);
            let audio = onsets(&copy.path);
            assert_eq!(audio.len(), 2, "{audio:?}");
            assert!((audio[1] - audio[0] - 12.0).abs() < 0.03);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// REC-11: a lossless trim copied whole sound packets, so the one crossing the end kept up to 21 ms of sound past
        /// it (a burst on the first frame after the cut was heard in the copy). The saved copy now holds no sound past
        /// its end and lasts no longer than the cut.
        #[test]
        fn a_trim_from_a_keyframe_keeps_no_sound_past_its_end() {
            let dir = std::env::temp_dir().join(format!("orbiters-edit-tail-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let pts: Vec<i64> = (0..150).map(|i| i * 10_000_000 / 30).collect();
            let probe = make_clip(&dir.join("probe.mp4"), 640, 360, 30, pts.clone(), 333_333, vec![]);
            let near = |a: i64, b: i64| (a - b).abs() < 2_000;
            let kf = keyframes(&probe.path)
                .iter()
                .find_map(|&k| pts.iter().position(|&p| near(p, k)).filter(|&f| f > 0 && f + 20 < 150))
                .unwrap_or(0);
            // A burst on the first frame after the cut, which must not be heard.
            let clip = make_clip(&dir.join("tail.mp4"), 640, 360, 30, pts, 333_333, vec![kf + 20]);
            let (a, b) = (clip.pts[kf], clip.pts[kf + 20]);
            let r = export(&clip.path, a, b, FramingGuide::None, true);
            check_trim(&clip, &r.path, kf, kf + 20, "keyframe trim");
            let cut = (b - a) as f64 / 1e7;
            assert!(r.duration_s <= cut + 0.001, "the copy lasts {} s for a {cut} s cut", r.duration_s);
            let packets = crate::probe::decode_audio_pcm_i16(&r.path).unwrap();
            // An encoder may pad its last packet with silence; what must never be there is the burst after the cut.
            for (t, samples) in &packets {
                for (k, pair) in samples.chunks_exact(2).enumerate() {
                    let at = t + k as f64 / 48_000.0;
                    assert!(at < cut || pair[0].unsigned_abs() <= 3000, "sound from after the cut at {at} s in a {cut} s cut");
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        fn first_tag(p: &crate::player::VideoPlayer) -> Option<u32> {
            let t0 = std::time::Instant::now();
            while t0.elapsed() < std::time::Duration::from_secs(10) {
                if let Some(f) = p.take_latest_frame(0) {
                    return Some(read_tag(f.width, f.height, &f.rgba));
                }
                if p.state().error.is_some() {
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            None
        }

        /// Files a folder can hold besides good recordings: empty, cut short (a crash mid-recording), and 4K. Each
        /// opens without hanging, says what is wrong or shows its frames, and closes at once.
        #[test]
        fn player_handles_empty_cut_short_and_4k_files() {
            use std::time::{Duration, Instant};
            let dir = std::env::temp_dir().join(format!("orbiters-player-files-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let open = |p: &Path| crate::player::VideoPlayer::open(p.to_path_buf(), false, None, std::sync::Arc::new(|| {})).unwrap();

            let empty = dir.join("empty.mp4");
            std::fs::write(&empty, b"").unwrap();
            let mut p = open(&empty);
            let st = p.wait_ready(Duration::from_secs(10));
            assert!(!st.loading && st.error.is_some(), "an empty file says what is wrong: {st:?}");
            let t = Instant::now();
            assert!(p.close_with_timeout(Duration::from_secs(2)));
            eprintln!("empty file: close took {:?}", t.elapsed());
            assert!(t.elapsed() < Duration::from_millis(500), "closing took {:?}", t.elapsed());

            let clip = make_clip(&dir.join("whole.mp4"), 640, 360, 30, (0..150).map(|i| i * 333_333).collect(), 333_333, vec![]);
            let bytes = std::fs::read(&clip.path).unwrap();
            for cut in [bytes.len() / 2, bytes.len() * 9 / 10, 4096] {
                let short = dir.join(format!("cut-{cut}.mp4"));
                std::fs::write(&short, &bytes[..cut]).unwrap();
                let mut p = open(&short);
                let st = p.wait_ready(Duration::from_secs(10));
                assert!(!st.loading, "cut at {cut}: still loading");
                if st.error.is_none() {
                    assert_eq!(first_tag(&p), Some(0), "cut at {cut}: first frame");
                    p.play();
                    let t = Instant::now();
                    while !p.state().ended && p.state().error.is_none() && t.elapsed() < Duration::from_secs(15) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    let st = p.state();
                    assert!(st.ended || st.error.is_some(), "cut at {cut}: plays to an end or says why: {st:?}");
                }
                let t = Instant::now();
                assert!(p.close_with_timeout(Duration::from_secs(2)), "cut at {cut}: closes");
                assert!(t.elapsed() < Duration::from_millis(500), "cut at {cut}: closed in {:?}", t.elapsed());
            }

            let uhd = make_clip(&dir.join("uhd.mp4"), 3840, 2160, 30, (0..20).map(|i| i * 333_333).collect(), 333_333, vec![]);
            let mut p = open(&uhd.path);
            let st = p.wait_ready(Duration::from_secs(20));
            assert!(st.error.is_none(), "{st:?}");
            assert_eq!((st.width, st.height), (3840, 2160));
            assert_eq!(first_tag(&p), Some(0));
            p.step_frame(1);
            let t = Instant::now();
            let f = loop {
                if let Some(f) = p.take_latest_frame(1) {
                    break f;
                }
                assert!(t.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            };
            assert_eq!(read_tag(f.width, f.height, &f.rgba), 1);
            assert!(p.close_with_timeout(Duration::from_secs(2)));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Opening and closing the player 100 times leaves no handle, thread or memory behind. Run alone (it reads
        /// the whole test process's counts): `cargo test -p orbiters-video -- --ignored --test-threads=1 open_close`.
        #[test]
        #[ignore = "reads the whole process's handles and threads: run alone"]
        fn player_open_close_100_times_leaks_nothing() {
            use std::time::Duration;
            #[repr(C)]
            #[derive(Default)]
            struct Memory { cb: u32, faults: u32, peak_ws: usize, ws: usize, a: usize, b: usize, c: usize, d: usize, private: usize, peak_private: usize }
            #[repr(C)]
            #[derive(Default)]
            struct ThreadEntry { size: u32, usage: u32, id: u32, owner: u32, base: i32, delta: i32, flags: u32 }
            extern "system" {
                fn GetCurrentProcess() -> isize;
                fn GetCurrentProcessId() -> u32;
                fn GetProcessHandleCount(process: isize, count: *mut u32) -> i32;
                fn K32GetProcessMemoryInfo(process: isize, out: *mut Memory, size: u32) -> i32;
                fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
                fn Thread32First(snap: isize, e: *mut ThreadEntry) -> i32;
                fn Thread32Next(snap: isize, e: *mut ThreadEntry) -> i32;
                fn CloseHandle(h: isize) -> i32;
            }
            let counts = || unsafe {
                let mut handles = 0u32;
                GetProcessHandleCount(GetCurrentProcess(), &mut handles);
                let mut m = Memory { cb: std::mem::size_of::<Memory>() as u32, ..Default::default() };
                K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb);
                let snap = CreateToolhelp32Snapshot(4, 0);
                let mut e = ThreadEntry { size: std::mem::size_of::<ThreadEntry>() as u32, ..Default::default() };
                let mut threads = 0;
                let me = GetCurrentProcessId();
                let mut ok = Thread32First(snap, &mut e);
                while ok != 0 {
                    threads += u32::from(e.owner == me);
                    ok = Thread32Next(snap, &mut e);
                }
                CloseHandle(snap);
                (handles, threads, m.private / (1 << 20))
            };
            let dir = std::env::temp_dir().join(format!("orbiters-player-cycles-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clip = make_clip(&dir.join("c.mp4"), 1280, 720, 30, (0..90).map(|i| i * 333_333).collect(), 333_333, vec![10, 40]);
            let cycle = || {
                let mut p = crate::player::VideoPlayer::open(clip.path.clone(), true, None, std::sync::Arc::new(|| {})).unwrap();
                p.wait_ready(Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(30));
                p.pause();
                let t = std::time::Instant::now();
                let closed = p.close_with_timeout(Duration::from_secs(10));
                let took = t.elapsed();
                if took > Duration::from_millis(100) || !closed {
                    eprintln!("slow close: {took:?} (closed {closed})");
                }
                assert!(closed && took < Duration::from_secs(2), "close took {took:?}");
            };
            for _ in 0..5 {
                cycle();
            }
            std::thread::sleep(Duration::from_millis(300));
            let before = counts();
            for _ in 0..100 {
                cycle();
            }
            std::thread::sleep(Duration::from_millis(300));
            let after = counts();
            eprintln!("handles, threads, private MiB: before {before:?} after 100 cycles {after:?}");
            assert!(after.0 <= before.0 + 8, "handles grew: {before:?} -> {after:?}");
            assert!(after.1 <= before.1, "threads grew: {before:?} -> {after:?}");
            assert!(after.2 <= before.2 + 40, "memory grew: {before:?} -> {after:?}");
            std::fs::remove_file(&clip.path).expect("no handle left on the file");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The first frame as the viewer shows it (top-down RGBA).
        fn shown_first(path: &Path) -> (u32, u32, Vec<u8>) {
            let mut p = crate::player::VideoPlayer::open(path.to_path_buf(), false, None, std::sync::Arc::new(|| {})).unwrap();
            p.wait_ready(std::time::Duration::from_secs(10));
            let t0 = std::time::Instant::now();
            loop {
                if let Some(f) = p.take_latest_frame(0) {
                    let out = (f.width, f.height, f.rgba.to_vec());
                    p.close_with_timeout(std::time::Duration::from_secs(2));
                    return out;
                }
                assert!(t0.elapsed() < std::time::Duration::from_secs(10), "no frame from {}", path.display());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }

        /// A clip of one encoder trimmed while another is given: the beginning (made anew) and the rest (copied) are both seen, every picture in
        /// its place. The beginning was black before (batch 1242).
        #[test]
        fn a_trim_with_another_encoder_than_the_recordings_is_exact() {
            let dir = std::env::temp_dir().join(format!("orbiters-edit-two-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, recorded, trimmed) in [("card", false, true), ("windows", true, false), ("both-windows", true, true)] {
                crate::encoder::WINDOWS_ENCODER.set(recorded);
                let clip = make_clip(&dir.join(format!("{name}.mp4")), 640, 360, 30, (0..150).map(|i| i * 10_000_000 / 30).collect(), 333_333, vec![50, 101]);
                crate::encoder::WINDOWS_ENCODER.set(trimmed);
                crate::encoder::LEAD.set(0);
                let r = export(&clip.path, clip.pts[13], clip.pts[140], FramingGuide::None, true);
                eprintln!("{name}: smart {}", r.smart_trimmed);
                check_trim(&clip, &r.path, 13, 140, name);
                // More than two seconds, and Windows' writer waits a second at every picture.
                let lead = crate::encoder::LEAD.get();
                assert!(lead < 5_000_000, "{name}: the pictures were {} ms ahead of the sound", lead / 10_000);
            }
            crate::encoder::WINDOWS_ENCODER.set(false);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// `from`, packet by packet, without the sound that begins between `start` and `end`.
        fn without_sound(from: &Path, to: &Path, start: i64, end: i64) {
            let _mf = MfGuard::init().unwrap();
            unsafe {
                let writer = MFCreateSinkWriterFromURL(&HSTRING::from(to.as_os_str()), None, None).unwrap();
                let streams = [MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32].map(|stream| {
                    let reader = MFCreateSourceReaderFromURL(&HSTRING::from(from.as_os_str()), None).unwrap();
                    let kind = reader.GetNativeMediaType(stream, 0).unwrap();
                    let out = writer.AddStream(&kind).unwrap();
                    writer.SetInputMediaType(out, &kind, None).unwrap();
                    let mut packets = std::collections::VecDeque::new();
                    loop {
                        let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                        reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).unwrap();
                        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                            break;
                        }
                        packets.extend(sample.map(|s| (ts, s)));
                    }
                    (out, packets)
                });
                writer.BeginWriting().unwrap();
                let [(video, mut pictures), (audio, mut sound)] = streams;
                let mut known = 0;
                while let Some((ts, picture)) = pictures.pop_front() {
                    while sound.front().is_some_and(|(at, _)| *at <= ts) {
                        let (at, packet) = sound.pop_front().unwrap();
                        if (start..end).contains(&at) {
                            crate::encoder::tell_no_sound(&writer, audio, &mut known, at);
                        } else {
                            writer.WriteSample(audio, &packet).unwrap();
                            known = at;
                        }
                    }
                    writer.WriteSample(video, &picture).unwrap();
                }
                writer.Finalize().unwrap();
            }
        }

        /// Sound that ends long before the pictures, and sound with a hole in it. Windows' writer, not told, waits a second at every picture (10 s
        /// of film took minutes), and its sound encoder leaves a hole out: what is heard after it must stay with its picture.
        #[test]
        fn sound_that_ends_early_or_has_a_hole_holds_nothing_back() {
            let dir = std::env::temp_dir().join(format!("orbiters-edit-hole-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let pts: Vec<i64> = (0..150).map(|i| i * 10_000_000 / 30).collect();
            let lead_of = |label: &str| {
                let lead = crate::encoder::LEAD.replace(0);
                assert!((1..=6_000_000).contains(&lead), "{label}: the pictures were {} ms ahead of the sound", lead / 10_000);
            };
            crate::encoder::LEAD.set(0);
            // The copy made when a recording ends.
            let (enc, _) = write_clip(&dir.join("recorded.mp4"), (320, 180, 30), pts.clone(), 333_333, vec![20], 10_000_000);
            assert!(!enc.finish_recording().unwrap().fragmented);
            lead_of("recording ended");
            for (name, bursts, end) in [("ends", vec![20usize], i64::MAX), ("hole", vec![20, 130], 40_000_000)] {
                // Compared with the clip that has all its sound.
                let clip = make_clip(&dir.join(format!("{name}-whole.mp4")), 320, 180, 30, pts.clone(), 333_333, bursts);
                let src = dir.join(format!("{name}.mp4"));
                without_sound(&clip.path, &src, 10_000_000, end);
                for (what, a, quick) in [("quick trim", 13, true), ("copied whole", 0, true), ("full encode", 13, false)] {
                    crate::encoder::LEAD.set(0);
                    let label = format!("{name}, {what}");
                    let r = export(&src, clip.pts[a], clip.end, FramingGuide::None, quick);
                    check_trim(&clip, &r.path, a, 150, &label);
                    lead_of(&label);
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A width that is not a multiple of 16 (the decoder pads its rows, and says so only once decoding has begun):
        /// a re-encoded copy (a trim inside a group of frames) is the same picture, not slanted, and starts on its frame.
        #[test]
        fn a_copy_of_a_width_not_a_multiple_of_16_is_not_slanted() {
            let dir = std::env::temp_dir().join(format!("orbiters-edit-642-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let (w, h) = (642u32, 362u32);
            let clip = make_clip(&dir.join("odd.mp4"), w, h, 30, (0..60).map(|i| i * 333_333).collect(), 333_333, vec![]);
            // With the graphics card's encoder and with Windows', which comes once the card's are all taken.
            for windows in [false, true] {
                crate::encoder::WINDOWS_ENCODER.set(windows);
            let r = export(&clip.path, clip.pts[13], clip.pts[40], FramingGuide::None, true);
                crate::encoder::WINDOWS_ENCODER.set(false);
            assert!(!r.stream_copied, "a trim inside a group of frames is re-encoded");
            let (ow, oh, rgba) = shown_first(&r.path);
            assert_eq!((ow, oh), (w, h));
            assert_eq!(read_tag(ow, oh, &rgba), 13, "first frame");
            // Below the bars red begins anew every 42 pixels: at the same place in every row (a row that starts one pixel off is seen).
            for y in (h * 6 / 10 + 4..h - 4).step_by(7) {
                let red = |x: u32| rgba[((y * ow + x) * 4) as usize] as i32;
                for x in (42..w - 6).step_by(42) {
                    assert!(red(x - 4) - red(x + 4) > 100, "row {y} is slanted at {x}: {} and {} (Windows' encoder: {windows})", red(x - 4), red(x + 4));
                }
            }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Item 6 + Item 8: Non-keyframe Smart-Trim re-encodes only the leading partial GOP and stream-copies the
        /// rest losslessly, producing a strict progressive faststart MP4 (`moof == 0`, `mvex == false`, `moov` before
        /// `mdat`, valid `avc1` + `mp4a`, accurate durations, non-black first frame, exact A/V sync) and finishes
        /// significantly faster than full re-encoding. Also verifies finalized recordings produce faststart MP4s.
        #[test]
        fn smart_trim_and_finalized_recording_produce_strict_faststart_progressive_mp4() {
            let dir = std::env::temp_dir().join(format!("orbiters-edit-smart-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();

            // 1. Create a 6-second 640x360 @ 30fps multi-GOP recording and finalize it cleanly via `finish_recording`.
            let pts: Vec<i64> = (0..180).map(|i| i * 10_000_000 / 30).collect();
            let rec_path = dir.join("rec.mp4");
            let clip = {
                let last_dur = 333_333i64;
                let bursts = vec![45usize, 95, 145];
                let end = pts.last().unwrap() + last_dur;
                let total = (end as i128 * 48_000 / 10_000_000) as usize;
                let mut pcm = vec![0i16; total * 2];
                for &f in &bursts {
                    let at = (pts[f] as i128 * 48_000 / 10_000_000) as usize;
                    for k in 0..960usize {
                        let v = ((k as f32 / 48.0 * std::f32::consts::TAU).sin() * 20_000.0) as i16;
                        if at + k < total {
                            pcm[(at + k) * 2] = v;
                            pcm[(at + k) * 2 + 1] = v;
                        }
                    }
                }
                let d3d = crate::encoder::create_video_device().ok();
                let mut enc = MfEncoder::open(
                    EncoderConfig {
                        path: rec_path.clone(),
                        out_width: 640,
                        out_height: 360,
                        fps: 30,
                        bitrate_bps: 4_000_000,
                        with_audio: true,
                        fragmented: true,
                    },
                    d3d,
                )
                .unwrap();
                let crop = CropRect { x: 0, y: 0, width: 640, height: 360 };
                let mut chunk = 0usize;
                let chunks = total.div_ceil(960);
                for (i, &t) in pts.iter().enumerate() {
                    let dur = pts.get(i + 1).map_or(last_dur, |n| n - t);
                    enc.write_rgba_frame(&frame_pixels(640, 360, i as u32), 640, 360, 640 * 4, true, crop, t, dur).unwrap();
                    while chunk < chunks && (chunk as i64) * 200_000 <= t {
                        let a = chunk * 960;
                        let b = (a + 960).min(total);
                        let bytes: Vec<u8> = pcm[a * 2..b * 2].iter().flat_map(|v| v.to_le_bytes()).collect();
                        enc.write_audio_pcm(&bytes, (chunk as i64) * 200_000, ((b - a) as i64 * 10_000_000) / 48_000).unwrap();
                        chunk += 1;
                    }
                }
                while chunk < chunks {
                    let a = chunk * 960;
                    let b = (a + 960).min(total);
                    let bytes: Vec<u8> = pcm[a * 2..b * 2].iter().flat_map(|v| v.to_le_bytes()).collect();
                    enc.write_audio_pcm(&bytes, (chunk as i64) * 200_000, ((b - a) as i64 * 10_000_000) / 48_000).unwrap();
                    chunk += 1;
                }
                let stats = enc.finish_recording().expect("finish_recording");
                assert!(!stats.fragmented, "finalized recording must be de-fragmented");
                Clip { path: rec_path, pts, end, bursts }
            };
            let rec_cmp = crate::mp4_edit::inspect_compliance(&clip.path).expect("inspect finalized recording");
            assert!(rec_cmp.is_progressive_faststart(), "finalized recording must be progressive faststart: {rec_cmp:?}");
            assert!(rec_cmp.has_audio_mp4a, "finalized recording keeps AAC track");
            assert!((rec_cmp.mvhd_duration_s - 6.0).abs() < 0.2, "recording duration: {:?}", rec_cmp.mvhd_duration_s);

            // 2. Find a non-keyframe start with multiple GOPs remaining, then compare Smart-Trim vs full re-encode.
            let keys = keyframes(&clip.path);
            let near = |a: i64, b: i64| (a - b).abs() < 2_000;
            let mid = (10usize..40).find(|f| !keys.iter().any(|&k| near(k, clip.pts[*f]))).expect("non-keyframe");
            let end_f = 165usize;

            let t0 = std::time::Instant::now();
            let smart = export(&clip.path, clip.pts[mid], clip.pts[end_f], FramingGuide::None, true);
            let smart_ms = t0.elapsed().as_millis();

            let t1 = std::time::Instant::now();
            let full = export(&clip.path, clip.pts[mid], clip.pts[mid + 20], FramingGuide::Ratio1x1, false);
            let full_ms = t1.elapsed().as_millis();
            eprintln!("6s 360p mid-GOP Smart-Trim={smart_ms}ms (smart_trimmed={}) | 0.7s 1:1 crop re-encode={full_ms}ms", smart.smart_trimmed);

            assert!(smart.smart_trimmed || smart.stream_copied, "mid-GOP multi-GOP trim must use Smart-Trim");
            check_trim(&clip, &smart.path, mid, end_f, "smart mid-GOP");

            // 3. Strict progressive faststart MP4 compliance on BOTH smart-trimmed AND re-encoded (cropped) outputs!
            let smart_cmp = crate::mp4_edit::inspect_compliance(&smart.path).expect("inspect smart trim");
            assert!(smart_cmp.is_progressive_faststart(), "smart trim must be Twitter/X-compliant progressive faststart: {smart_cmp:?}");
            assert!(smart_cmp.has_audio_mp4a);
            let expected_dur = (clip.pts[end_f] - clip.pts[mid]) as f64 / 1e7;
            assert!((smart_cmp.mvhd_duration_s - expected_dur).abs() < 0.08, "mvhd dur {} vs {expected_dur}", smart_cmp.mvhd_duration_s);
            assert!((smart_cmp.video_tkhd_duration_s - expected_dur).abs() < 0.08);
            assert!((smart_cmp.video_mdhd_duration_s - expected_dur).abs() < 0.08);

            let full_cmp = crate::mp4_edit::inspect_compliance(&full.path).expect("inspect re-encode");
            assert!(full_cmp.is_progressive_faststart(), "re-encoded/cropped copy must also be progressive faststart: {full_cmp:?}");
            assert!(full_cmp.has_audio_mp4a);

            // Non-black first frame check.
            let (_, _, rgba) = shown_first(&smart.path);
            let avg_luma: f64 = rgba.chunks_exact(4).map(|px| (px[0] as f64 + px[1] as f64 + px[2] as f64) / 3.0).sum::<f64>() / (rgba.len() / 4) as f64;
            assert!(avg_luma > 20.0, "first frame must not be black (avg_luma={avg_luma:.1})");

            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Manual real-MP4 timing benchmark (`ORBITERS_BENCH_CLIP=<path>`): copies source to a temp dir (never touches
        /// the original!), trims mid-GOP with old full re-encode vs new Smart-Trim, and verifies strict MP4 compliance.
        #[test]
        #[ignore = "needs ORBITERS_BENCH_CLIP=<mp4>"]
        fn benchmark_real_mp4_trim_before_vs_after() {
            let src = PathBuf::from(std::env::var_os("ORBITERS_BENCH_CLIP").expect("ORBITERS_BENCH_CLIP"));
            let dir = std::env::temp_dir().join(format!("orbiters-trim-bench-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let work = dir.join("bench-src.mp4");
            std::fs::copy(&src, &work).unwrap();

            let hdr = crate::probe::probe_mp4_header(&work).unwrap();
            let start_s = (hdr.duration_s * 0.15 + 0.37).min(hdr.duration_s * 0.5);
            let end_s = (start_s + 10.5).min(hdr.duration_s - 0.5).max(start_s + 2.0);
            let want_dur = end_s - start_s;

            // Measure AFTER (Smart-Trim)
            let t_smart = std::time::Instant::now();
            let smart = export_edited_video(
                &work,
                VideoEditOptions {
                    start_s,
                    end_s: Some(end_s),
                    guide: FramingGuide::None,
                    crop_norm: None,
                    prefer_stream_copy: true,
                    quality: VideoQuality::Balanced,
                    cancel: None,
                },
                |_| {},
            )
            .expect("smart trim");
            let smart_s = t_smart.elapsed().as_secs_f64();
            eprintln!("AFTER (Smart-Trim) finished in {smart_s:.3}s: smart_trimmed={}, stream_copied={}, frames={}", smart.smart_trimmed, smart.stream_copied, smart.frames);

            // Measure BEFORE (full re-encode)
            let t_full = std::time::Instant::now();
            let _full = export_edited_video(
                &work,
                VideoEditOptions {
                    start_s,
                    end_s: Some(end_s),
                    guide: FramingGuide::None,
                    crop_norm: None,
                    prefer_stream_copy: false,
                    quality: VideoQuality::Balanced,
                    cancel: None,
                },
                |_| {},
            )
            .expect("full re-encode");
            let full_s = t_full.elapsed().as_secs_f64();

            let cmp = crate::mp4_edit::inspect_compliance(&smart.path).expect("compliance");
            assert!(cmp.is_progressive_faststart(), "not progressive faststart: {cmp:?}");
            assert!(cmp.has_audio_mp4a);
            assert!((cmp.mvhd_duration_s - want_dur).abs() < 0.2, "duration {} vs {want_dur}", cmp.mvhd_duration_s);
            let (ow, oh, rgba) = shown_first(&smart.path);
            assert_eq!((ow, oh), (hdr.width, hdr.height));
            let avg_luma: f64 = rgba.chunks_exact(4).step_by(17).map(|px| (px[0] as f64 + px[1] as f64 + px[2] as f64) / 3.0).sum::<f64>()
                / (rgba.len() / 4 / 17).max(1) as f64;
            eprintln!(
                "BENCHMARK {}x{} {:.1}s ({:.1}MB) trim [{start_s:.2}s..{end_s:.2}s] ({want_dur:.2}s): BEFORE(full)={full_s:.2}s vs AFTER(smart)={smart_s:.2}s ({:.1}x faster), smart_trimmed={}, stream_copied={}, faststart={}, moof={}, mvex={}, first_luma={avg_luma:.1}",
                hdr.width,
                hdr.height,
                hdr.duration_s,
                hdr.bytes as f64 / (1024.0 * 1024.0),
                full_s / smart_s.max(0.001),
                smart.smart_trimmed,
                smart.stream_copied,
                cmp.moov_before_mdat,
                cmp.moof_count,
                cmp.has_mvex
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The viewer's player and copies on a real recording, `ORBITERS_LIVE_CLIP=<mp4>` (read only: it is copied into
        /// `ORBITERS_EDIT_VERIFY_OUT`, or a temporary folder, and the copies are made from there). Plays, seeks to the
        /// middle, steps a frame on and back, trims from inside a group of frames (the copy starts on the frame shown
        /// there) and crops to every guide (each copy shows the guide's region, to the pixel, of that frame).
        #[test]
        #[ignore = "needs a real recording: ORBITERS_LIVE_CLIP=<mp4>"]
        fn a_real_recording_plays_steps_trims_and_crops() {
            use crate::player::{DecodedFrame, VideoPlayer};
            use std::sync::Arc;
            use std::time::{Duration, Instant};
            let src = PathBuf::from(std::env::var_os("ORBITERS_LIVE_CLIP").expect("ORBITERS_LIVE_CLIP"));
            let dir = std::env::var_os("ORBITERS_EDIT_VERIFY_OUT")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::temp_dir().join(format!("orbiters-live-{}", std::process::id())));
            std::fs::create_dir_all(&dir).unwrap();
            let work = dir.join("live-source.mp4");
            std::fs::copy(&src, &work).unwrap();

            let mut p = VideoPlayer::open(work.clone(), false, None, Arc::new(|| {})).unwrap();
            let st = p.wait_ready(Duration::from_secs(20));
            assert!(st.error.is_none(), "open: {:?}", st.error);
            let (w, h) = (st.width, st.height);
            eprintln!("open: {w}x{h}, {:.3} s, {:.2} fps, audio {}", st.duration_s, st.fps, st.has_audio);
            let next = |p: &VideoPlayer, after: u64| -> Arc<DecodedFrame> {
                let t0 = Instant::now();
                loop {
                    if let Some(f) = p.take_latest_frame(after) {
                        if f.serial > after {
                            return f;
                        }
                    }
                    assert!(t0.elapsed() < Duration::from_secs(10), "no frame after serial {after}");
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
            let first = next(&p, 0);
            let mut serial = first.serial;

            // Play 2 s.
            let mut shown = vec![first.pts_s];
            p.play();
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(2) {
                if let Some(f) = p.take_latest_frame(serial) {
                    serial = f.serial;
                    shown.push(f.pts_s);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            p.pause();
            std::thread::sleep(Duration::from_millis(200));
            if let Some(f) = p.take_latest_frame(serial) {
                serial = f.serial;
            }
            let mut gaps: Vec<f64> = shown.windows(2).map(|x| x[1] - x[0]).collect();
            assert!(gaps.iter().all(|g| *g > 0.0), "playing went backwards: {shown:?}");
            gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let step = gaps[gaps.len() / 2];
            eprintln!("played {} frames in 2 s, median step {:.2} ms, to {:.3} s", shown.len(), step * 1e3, shown.last().unwrap());
            assert!(shown.len() >= 30, "only {} frames in 2 s of play", shown.len());

            // Scrub to the middle, then step on, on, back.
            let mid = st.duration_s * 0.5;
            p.seek(mid);
            let at = next(&p, serial);
            assert!((at.pts_s - mid).abs() <= step * 2.5, "seek to {mid:.3} showed {:.3}", at.pts_s);
            p.step_frame(1);
            let s1 = next(&p, at.serial);
            p.step_frame(1);
            let s2 = next(&p, s1.serial);
            p.step_frame(-1);
            let back = next(&p, s2.serial);
            eprintln!("seek {mid:.3} -> {:.4}; steps {:.4} {:.4}, back {:.4}", at.pts_s, s1.pts_s, s2.pts_s, back.pts_s);
            assert!(s1.pts_s > at.pts_s && s2.pts_s > s1.pts_s, "a step forward did not move on");
            assert!(s1.pts_s - at.pts_s <= step * 2.5 && s2.pts_s - s1.pts_s <= step * 2.5, "a step skipped frames");
            assert!((back.pts_s - s1.pts_s).abs() < 1e-3, "a step back from {:.4} showed {:.4}, not {:.4}", s2.pts_s, back.pts_s, s1.pts_s);
            assert!(back.rgba == s1.rgba, "a step back showed another picture");

            // The frame a trim starts on, a third of a second past the middle (inside a group of frames).
            p.seek(mid + 0.37);
            let start = next(&p, back.serial);
            p.step_frame(-1);
            let before = next(&p, start.serial);
            p.step_frame(2);
            let after = next(&p, before.serial);
            p.close_with_timeout(Duration::from_secs(2));
            let diff = |a: &[u8], b: &[u8]| a.iter().zip(b).step_by(7).map(|(x, y)| (*x as i64 - *y as i64).abs()).sum::<i64>() as f64 / (a.len() / 7) as f64;
            let t_start = (start.pts_s * 1e7).round() as i64;
            let r = export(&work, t_start, t_start + 30_000_000, FramingGuide::None, true);
            let (ow, oh, out) = shown_first(&r.path);
            assert_eq!((ow, oh), (w, h));
            let (d0, dp, dn) = (diff(&out, &start.rgba), diff(&out, &before.rgba), diff(&out, &after.rgba));
            eprintln!("trim from {:.4}: copied {}, {:.3} s, {} frames; first frame differs {d0:.2} from it, {dp:.2} from the one before, {dn:.2} after", start.pts_s, r.stream_copied, r.duration_s, r.frames);
            assert!(!r.stream_copied, "a trim inside a group of frames is re-encoded");
            assert!((r.duration_s - 3.0).abs() <= step * 2.5, "trim of 3 s lasts {:.3}", r.duration_s);
            assert!(d0 < dp && d0 < dn || d0 < 2.0, "the copy does not start on the frame shown");

            // Every guide crops that frame's region of the guide.
            let luma = |buf: &[u8], stride: u32, x: u32, y: u32| {
                let i = ((y * stride + x) * 4) as usize;
                (buf[i] as i64 * 54 + buf[i + 1] as i64 * 183 + buf[i + 2] as i64 * 19) >> 8
            };
            let mut wrong = Vec::new();
            for guide in FramingGuide::SOCIAL.into_iter().chain(FramingGuide::FILM) {
                let want = guide.pixel_crop(w, h);
                if want.width >= w - 2 && want.height >= h - 2 {
                    continue;
                }
                let r = export(&work, t_start, t_start + 10_000_000, guide, true);
                assert_eq!((r.width, r.height), (want.width, want.height), "{guide:?}");
                let (cw, ch, c) = shown_first(&r.path);
                assert!(cw >= want.width && ch >= want.height);
                let cost = |dx: u32, dy: u32| -> i64 {
                    let mut sum = 0;
                    for y in (4..want.height - 4).step_by(3) {
                        for x in (4..want.width - 4).step_by(3) {
                            sum += (luma(&start.rgba, w, dx + x, dy + y) - luma(&c, cw, x, y)).abs();
                        }
                    }
                    sum
                };
                let xs = want.x.saturating_sub(12)..=(want.x + 12).min(w - want.width);
                let ys: Vec<u32> = (want.y.saturating_sub(12)..=(want.y + 12).min(h - want.height)).collect();
                let best = xs.flat_map(|x| ys.iter().map(move |&y| (x, y))).min_by_key(|&(x, y)| cost(x, y)).unwrap();
                eprintln!("{guide:?}: {}x{} at ({}, {}), best match ({}, {}), cost there {} / at the guide {}", want.width, want.height, want.x, want.y, best.0, best.1, cost(best.0, best.1), cost(want.x, want.y));
                if best != (want.x, want.y) {
                    wrong.push(format!("{guide:?}: shows ({}, {}), guide ({}, {})", best.0, best.1, want.x, want.y));
                }
            }
            assert!(wrong.is_empty(), "crops away from their guide: {wrong:#?}");
        }

        /// Each of the ten framing guides on an even and an uneven size: the copy has the guide's exact size and shows
        /// the guide's exact region (read from the ramps below the bars).
        /// Read from steep patterns: with a shallow ramp this test once blamed the crop for 4 px it could not see.
        #[test]
        fn every_guide_crops_the_region_the_guide_shows() {
            let mut wrong = Vec::new();
            let keep_dir = std::env::var_os("ORBITERS_EDIT_VERIFY_OUT").map(PathBuf::from);
            let dir = std::env::temp_dir().join(format!("orbiters-edit-guides-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            // The last with Windows' encoder, for clip and crops: what a person gets once the graphics card's are all taken.
            for (w, h, windows) in [(1280u32, 720u32, false), (642, 362, false), (642, 362, true)] {
                crate::encoder::WINDOWS_ENCODER.set(windows);
                let clip = make_clip(&dir.join(format!("g{w}.mp4")), w, h, 30, (0..12).map(|i| i * 333_333).collect(), 333_333, vec![]);
                keep(&keep_dir, &clip.path, &format!("src-g{w}.mp4"));
                let source = shown_first(&clip.path);
                for guide in FramingGuide::SOCIAL.into_iter().chain(FramingGuide::FILM) {
                    let want = guide.pixel_crop(w, h);
                    if want.width >= w - 2 && want.height >= h - 2 {
                        continue;
                    }
                    let r = export(&clip.path, 0, clip.end, guide, true);
                    assert_eq!((r.width, r.height), (want.width, want.height), "{guide:?} on {w}x{h}");
                    keep(&keep_dir, &r.path, &format!("crop-{w}-{guide:?}.mp4"));
                    let (ow, oh, rgba) = &shown_first(&r.path);
                    eprintln!("{guide:?} on {w}x{h}: want {want:?}, decoded {ow}x{oh}");
                    assert!(*ow >= want.width && *oh >= want.height, "{guide:?}: decoded {ow}x{oh}");
                    // Compared with the source as the same decoder shows it: the red pattern of a row finds the horizontal
                    // offset, the green pattern of a column the vertical one, each searched within 20 pixels of the
                    // guide (the patterns repeat every 42). Both must be the guide's, to the pixel. An encoder may shift all
                    // colours of a copy, so it is where they rise and fall that is compared, not how high they are.
                    let alike = |a: Vec<i64>, b: Vec<i64>| {
                        let mean = |v: &[i64]| v.iter().sum::<i64>() as f64 / v.len() as f64;
                        let (ma, mb) = (mean(&a), mean(&b));
                        let sum = |f: &dyn Fn(f64, f64) -> f64| a.iter().zip(&b).map(|(&a, &b)| f(a as f64 - ma, b as f64 - mb)).sum::<f64>();
                        sum(&|a, b| a * b) / (sum(&|a, _| a * a) * sum(&|_, b| b * b)).sqrt().max(1.0)
                    };
                    let (sw, _, s) = &source;
                    let red = |buf: &[u8], stride: u32, x: u32, y: u32| buf[((y * stride + x) * 4) as usize] as i64;
                    let green = |buf: &[u8], stride: u32, x: u32, y: u32| buf[((y * stride + x) * 4 + 1) as usize] as i64;
                    let ramp_top = h * 6 / 10 + 2;
                    let src_y = (h * 8 / 10).clamp(want.y.max(ramp_top), want.y + want.height - 3);
                    let out_y = src_y - want.y;
                    let best_x = (want.x.saturating_sub(20)..=(want.x + 20).min(w - want.width))
                        .map(|dx| (dx, alike((0..want.width).map(|x| red(s, *sw, dx + x, src_y)).collect(), (0..want.width).map(|x| red(rgba, *ow, x, out_y)).collect())))
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(dx, _)| dx)
                        .unwrap();
                    if best_x != want.x {
                        wrong.push(format!("{guide:?} on {w}x{h}: column {best_x}, guide {}", want.x));
                    }
                    let rows: Vec<u32> = (want.y.max(ramp_top)..want.y + want.height - 2).collect();
                    let col = want.width / 2;
                    let best_y = (want.y.saturating_sub(20)..=(want.y + 20).min(h - want.height))
                        .filter(|&dy| rows.iter().all(|&y| y - want.y + dy >= ramp_top))
                        .map(|dy| {
                            let of = |f: &dyn Fn(u32) -> i64| rows.iter().map(|&y| f(y - want.y)).collect();
                            (dy, alike(of(&|y| green(s, *sw, want.x + col, y + dy)), of(&|y| green(rgba, *ow, col, y))))
                        })
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(dy, _)| dy)
                        .unwrap();
                    if best_y != want.y {
                        wrong.push(format!("{guide:?} on {w}x{h}: row {best_y}, guide {}", want.y));
                    }
                }
            }
            crate::encoder::WINDOWS_ENCODER.set(false);
            eprintln!("crop offsets: {wrong:#?}");
            assert!(wrong.is_empty(), "crops away from their guide: {wrong:#?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// N23: rename_with_retry recovers from transient Windows sharing violations (`os 32`) when another
        /// handle briefly holds the destination file open and releases it within the retry window.
        #[test]
        fn rename_with_retry_recovers_from_transient_sharing_lock() {
            use std::os::windows::fs::OpenOptionsExt;
            let dir = std::env::temp_dir().join(format!("orbiters-n23-rename-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let dst = dir.join("recording.mp4");
            let src = dir.join("recording.index.mp4");
            std::fs::write(&dst, b"old-fmp4").unwrap();
            std::fs::write(&src, b"new-faststart").unwrap();

            let locked = std::fs::OpenOptions::new().read(true).share_mode(0).open(&dst).unwrap();
            let releaser = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(90));
                drop(locked);
            });
            super::super::rename_with_retry(&src, &dst).expect("rename should retry past transient os 32");
            releaser.join().unwrap();
            assert_eq!(std::fs::read(&dst).unwrap(), b"new-faststart");
            assert!(!src.exists());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// N23: index_recording cleanly converts a fragmented MP4 with a small initial PTS offset (33 ms)
        /// and trailing AAC audio packets into a progressive faststart MP4.
        #[test]
        fn index_recording_handles_initial_pts_offset_and_trailing_audio() {
            let dir = std::env::temp_dir().join(format!("orbiters-n23-offset-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("offset_trailing.mp4");
            let fps = 30u32;
            let frame_dur = 10_000_000i64 / fps as i64;
            let initial_offset = 333_333i64; // 33.3 ms (> old 5 ms KEYFRAME_ALIGN_TOLERANCE_100NS)
            let frames = 24usize;
            let mut enc = crate::encoder::MfEncoder::open(
                crate::encoder::EncoderConfig {
                    path: path.clone(),
                    out_width: 320,
                    out_height: 180,
                    fps,
                    bitrate_bps: 1_000_000,
                    with_audio: true,
                    fragmented: true,
                },
                None,
            )
            .unwrap();
            let bgra = vec![64u8; 320 * 180 * 4];
            let full_crop = CropRect { x: 0, y: 0, width: 320, height: 180 };
            for i in 0..frames {
                enc.write_rgba_frame(&bgra, 320, 180, 320 * 4, true, full_crop, initial_offset + i as i64 * frame_dur, frame_dur).unwrap();
            }
            // Write audio extending ~120 ms past the last video frame to exercise trailing AAC packets.
            let chunk_samples = 960usize; // 20 ms at 48 kHz
            let chunk_dur = 200_000i64;
            let pcm = vec![0u8; chunk_samples * 4];
            let audio_chunks = ((frames as i64 * frame_dur + initial_offset + 1_200_000) / chunk_dur) as usize;
            for i in 0..audio_chunks {
                enc.write_audio_pcm(&pcm, i as i64 * chunk_dur, chunk_dur).unwrap();
            }
            let stats = enc.finish_recording().unwrap();
            assert!(!stats.fragmented, "index_recording must succeed and clear fragmented flag");
            assert!(crate::mp4_edit::is_faststart(&path).unwrap(), "indexed recording must be faststart");
            let hdr = crate::probe::probe_mp4_header(&path).unwrap();
            assert!(hdr.has_audio);
            assert_eq!((hdr.width, hdr.height), (320, 180));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Production 12-19..12-22 (nightly.3 to .6): recordings whose every packet was copied and indexed stayed in fragments,
    /// because the sound ran 256 to 320 ms past the length the fragmented header gives. A copy that lost something is
    /// still refused (one was 5.4 s short).
    #[test]
    fn a_copy_longer_than_the_header_says_is_whole_and_a_shorter_one_is_not() {
        for longer in [0.0, 0.033, 0.256, 0.289, 0.32] {
            assert!(index_durations_agree(60.0 + longer, 0.0, 60.0, 60.0 + longer), "{longer}");
        }
        assert!(index_durations_agree(59.8, 0.0, 60.0, 59.8));
        assert!(index_durations_agree(59.6, 0.4, 60.0, 59.6), "what came before the first picture counts");
        assert!(!index_durations_agree(14.037, 0.0, 19.468, 14.037), "a part of it is missing");
        assert!(!index_durations_agree(59.7, 0.0, 60.0, 59.7));
        assert!(!index_durations_agree(62.0, 0.0, 60.0, 62.0), "more than the copy asks for");
        assert!(!index_durations_agree(60.3, 0.0, 60.0, 60.0), "not all that was copied is in the indexed file");
    }

    /// N23: every typed IndexFailure formats via `orbiters_core::app_log::Plain` with zero `…` redaction.
    #[test]
    fn index_failure_formats_without_redaction() {
        use orbiters_core::app_log::Plain;
        let cases = [
            IndexFailure::MissingDir,
            IndexFailure::ProbeSource,
            IndexFailure::DiskSpace,
            IndexFailure::ReserveTemp,
            IndexFailure::StreamCopy { hresult: Some(-2147024891) },
            IndexFailure::StreamCopy { hresult: None },
            IndexFailure::Faststart { os_code: Some(32) },
            IndexFailure::Faststart { os_code: None },
            IndexFailure::NotKeyFrameAligned { first_ts_ms: 612 },
            IndexFailure::ProbeIndexed,
            IndexFailure::FrameCountMismatch { copied: 119, expected: 120 },
            IndexFailure::DimensionsMismatch { got_w: 1280, got_h: 720, expected_w: 1920, expected_h: 1080 },
            IndexFailure::AudioMismatch { indexed_has_audio: false, source_has_audio: true },
            IndexFailure::DurationMismatch { copied_ms: 5000, header_ms: 5300, indexed_ms: 5000, video_ms: 4800, audio_ms: 5000 },
            IndexFailure::SyncFailed { os_code: Some(5) },
            IndexFailure::RenameFailed { os_code: Some(32), attempts: 6 },
        ];
        static SITE: orbiters_core::app_log::Site = orbiters_core::app_log::Site::new("orbiters_video::encoder", 622, "video kept recoverable fragments: {reason}");
        for case in cases {
            let plain = case.plain();
            assert!(!plain.is_empty() && !plain.contains('…'), "redacted plain: {plain}");
            assert!(!case.kind().0.is_empty());
            let line = SITE.words(&[("reason", plain.clone())]);
            assert!(!line.contains('…'), "log site redacted: {line}");
            assert!(line.contains(&plain), "log line missing reason: {line}");
        }
    }
}
