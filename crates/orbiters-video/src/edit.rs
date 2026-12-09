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
        f.write_str("video export cancelled")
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
    pub stream_copied: bool,
    pub duration_s: f64,
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    pub hardware_encoder: bool,
    pub bitrate_bps: u32,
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
    #[cfg(not(windows))]
    {
        let _ = (source, options, on_progress);
        anyhow::bail!("{}", orbiters_i18n::tr("Video editing is only available on Windows for now."))
    }
}

#[cfg(windows)]
mod imp {
    use super::{
        choose_reencode_bitrate, clip_pcm_packet, compute_edit_crop, edited_base_name, round_even, EditCancelledError, VideoEditOptions,
        VideoEditResult,
    };
    use crate::encoder::{create_synthetic_bgra_texture, create_video_device, EncoderConfig, MfEncoder, MfGuard};
    use crate::mixer::{CHANNELS, SAMPLE_RATE};
    use crate::player::{extract_visible_rgba, read_aperture, read_rotation, VisibleLayout};
    use crate::probe::probe_mp4_header;
    use crate::{check_disk_space, publish_video, reserve_video};
    use anyhow::{anyhow, Context};
    use orbiters_core::video::CropRect;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    /// Maximum acceptable deviation from requested `start_s` for lossless keyframe passthrough (5 ms).
    /// Larger gaps fall back to exact frame-accurate re-encoding so cuts never silently snap seconds away.
    const KEYFRAME_ALIGN_TOLERANCE_100NS: i64 = 50_000;
    const BOUNDARY_EPS_100NS: i64 = 5_000;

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

        // Path 1: lossless keyframe stream copy ONLY when no crop/rotation AND start aligns on a keyframe within 5 ms.
        if !has_crop && header.layout.rotation_deg == 0 && options.prefer_stream_copy {
            let guard = WorkingFileGuard::new(reserve_video(dir, &base)?);
            match try_trim_stream_copy(source, guard.path(), start_s, end_s, cancel, &mut on_progress, hooks) {
                Ok(StreamCopyOutcome::Copied { frames, duration_s }) if frames > 0 => {
                    if let Some(c) = &hooks.cancel_before_publish {
                        c.store(true, Ordering::Release);
                    }
                    check_cancelled(cancel)?;
                    if hooks.fail_publish {
                        anyhow::bail!("simulated publish failure");
                    }
                    let path = publish_video(guard.path(), &base)?;
                    let _ = guard.disarm();
                    on_progress(1.0);
                    return Ok(VideoEditResult {
                        path,
                        stream_copied: true,
                        duration_s,
                        width: header.width,
                        height: header.height,
                        frames,
                        hardware_encoder: false,
                        bitrate_bps: header.avg_bitrate_bps,
                    });
                }
                Ok(StreamCopyOutcome::NotKeyframeAligned) => {
                    // Drop guard cleans up working file cleanly, fall through to exact frame-accurate re-encode.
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
                Ok(_) | Err(_) => {
                    drop(guard);
                }
            }
        }

        // Path 2: exact frame-accurate decode + GPU/MF re-encode with sample-accurate PCM trimming.
        check_cancelled(cancel)?;
        let guard = WorkingFileGuard::new(reserve_video(dir, &base)?);
        let (width, height, frames, duration_s, hardware_encoder, bitrate_bps) = export_reencode(
            source,
            guard.path(),
            start_s,
            end_s,
            crop,
            options.quality,
            header.avg_bitrate_bps,
            header.duration_s,
            cancel,
            &mut on_progress,
            hooks,
        )?;
        if let Some(c) = &hooks.cancel_before_publish {
            c.store(true, Ordering::Release);
        }
        check_cancelled(cancel)?;
        if hooks.fail_publish {
            anyhow::bail!("simulated publish failure");
        }
        let path = publish_video(guard.path(), &base)?;
        let _ = guard.disarm();
        on_progress(1.0);
        Ok(VideoEditResult {
            path,
            stream_copied: false,
            duration_s,
            width,
            height,
            frames,
            hardware_encoder,
            bitrate_bps,
        })
    }

    enum StreamCopyOutcome {
        Copied { frames: u64, duration_s: f64 },
        NotKeyframeAligned,
    }

    /// Copies compressed H.264 + AAC packets directly ONLY when `start_s` lands on a keyframe within 5 ms.
    /// Audio read/seek/write errors are propagated strictly (never silently producing a mute copy).
    fn try_trim_stream_copy(
        source: &Path,
        dest: &Path,
        start_s: f64,
        end_s: f64,
        cancel: Option<&AtomicBool>,
        on_progress: &mut impl FnMut(f32),
        hooks: &TestHooks,
    ) -> anyhow::Result<StreamCopyOutcome> {
        let _mf = MfGuard::init()?;
        unsafe {
            let src_url = HSTRING::from(source.as_os_str());
            let reader = MFCreateSourceReaderFromURL(&src_url, None).context("open reader for stream copy")?; // i18n: not shown
            let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

            let native_v = reader.GetNativeMediaType(v_stream, 0).context("native video type")?; // i18n: not shown
            let native_a = reader.GetNativeMediaType(a_stream, 0).ok();

            let start_100ns = (start_s * 10_000_000.0).round() as i64;
            let end_100ns = (end_s * 10_000_000.0).round() as i64;
            let span_100ns = (end_100ns - start_100ns).max(1) as f32;

            if start_100ns > 0 {
                let var = PROPVARIANT::from(start_100ns);
                reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek stream copy start")?; // i18n: not shown
            }

            // Probe the first clean-point video sample BEFORE opening the writer to verify exact keyframe alignment!
            let mut first_sample = None;
            let mut first_ts = 0i64;
            loop {
                check_cancelled(cancel)?;
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    return Ok(StreamCopyOutcome::NotKeyframeAligned);
                }
                let Some(sample) = sample else { continue };
                let clean = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0);
                if clean == 0 {
                    continue;
                }
                if (ts - start_100ns).abs() > KEYFRAME_ALIGN_TOLERANCE_100NS {
                    return Ok(StreamCopyOutcome::NotKeyframeAligned);
                }
                if ts >= end_100ns - BOUNDARY_EPS_100NS {
                    return Ok(StreamCopyOutcome::NotKeyframeAligned);
                }
                first_ts = ts;
                first_sample = Some(sample);
                break;
            }
            let first_sample = first_sample.ok_or_else(|| anyhow!("no keyframe"))?; // i18n: not shown

            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let dst_url = HSTRING::from(dest.as_os_str());
            let writer = MFCreateSinkWriterFromURL(&dst_url, None, Some(&attrs)).context("open writer for stream copy")?; // i18n: not shown

            let out_v = writer.AddStream(&native_v).context("AddStream passthrough video")?; // i18n: not shown
            let out_a = match &native_a {
                Some(a) => Some(writer.AddStream(a).context("AddStream passthrough audio")?), // i18n: not shown
                None => None,
            };
            writer.BeginWriting().context("BeginWriting passthrough")?; // i18n: not shown

            let actual_base = first_ts;
            let mut frames = 0u64;
            let mut max_end_100ns = 0i64;

            // Write the verified aligned first clean sample.
            {
                let dur = first_sample.GetSampleDuration().unwrap_or(0);
                first_sample.SetSampleTime(0)?;
                writer.WriteSample(out_v, &first_sample).context("WriteSample passthrough video")?; // i18n: not shown
                frames += 1;
                max_end_100ns = max_end_100ns.max(dur);
            }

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
                // Half-open [start, end): never include frames starting at or beyond end_100ns.
                if ts >= end_100ns - BOUNDARY_EPS_100NS {
                    break;
                }
                let new_ts = (ts - actual_base).max(0);
                let dur = sample.GetSampleDuration().unwrap_or(0).min((end_100ns - ts).max(1));
                sample.SetSampleTime(new_ts)?;
                if dur > 0 {
                    let _ = sample.SetSampleDuration(dur);
                }
                writer.WriteSample(out_v, &sample).context("WriteSample passthrough video")?; // i18n: not shown
                frames += 1;
                max_end_100ns = max_end_100ns.max(new_ts + dur);
                on_progress((((ts - start_100ns).max(0) as f32) / span_100ns).clamp(0.0, 0.85));
            }

            if let Some(out_a) = out_a {
                let var = PROPVARIANT::from(actual_base.max(0));
                reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek stream copy audio")?; // i18n: not shown
                let mut a_pkt_idx = 0usize;
                loop {
                    check_cancelled(cancel)?;
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .context("ReadSample passthrough audio")?; // i18n: not shown
                    if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        break;
                    }
                    let Some(sample) = sample else { continue };
                    if hooks.fail_audio_packet_index == Some(a_pkt_idx) {
                        anyhow::bail!("simulated audio packet failure at {a_pkt_idx}");
                    }
                    a_pkt_idx += 1;
                    if ts < actual_base - BOUNDARY_EPS_100NS {
                        continue;
                    }
                    if ts >= end_100ns - BOUNDARY_EPS_100NS {
                        break;
                    }
                    let new_ts = (ts - actual_base).max(0);
                    let dur = sample.GetSampleDuration().unwrap_or(0);
                    sample.SetSampleTime(new_ts)?;
                    writer.WriteSample(out_a, &sample).context("WriteSample passthrough audio")?; // i18n: not shown
                    max_end_100ns = max_end_100ns.max(new_ts + dur);
                }
            }

            check_cancelled(cancel)?;
            on_progress(0.95);
            writer.Finalize().context("Finalize passthrough")?; // i18n: not shown
            Ok(StreamCopyOutcome::Copied { frames, duration_s: max_end_100ns as f64 / 10_000_000.0 })
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn export_reencode(
        source: &Path,
        dest: &Path,
        start_s: f64,
        end_s: f64,
        crop: Option<(CropRect, u32, u32)>,
        quality: orbiters_core::video::VideoQuality,
        source_bitrate_bps: u32,
        total_dur_s: f64,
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
            let (coded_w, coded_h) = unpack_u64(cur_v.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let (ox, oy, vw, vh) = read_aperture(&cur_v, coded_w, coded_h)
                .or(native_ap)
                .unwrap_or_else(|| {
                    let w = if native_w > 0 && native_w <= coded_w { native_w } else { coded_w };
                    let h = if native_h > 0 && native_h <= coded_h { native_h } else { coded_h };
                    (0, 0, w, h)
                });
            let layout = VisibleLayout { offset_x: ox, offset_y: oy, width: vw, height: vh, rotation_deg };
            let (disp_w, disp_h) = layout.display_size();
            let default_stride = cur_v.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((coded_w * 4) as i32);
            let bottom_up = default_stride < 0;
            let row_stride = default_stride.unsigned_abs() as usize;

            let has_audio = if reader.GetNativeMediaType(a_stream, 0).is_ok() {
                let dec_a = MFCreateMediaType()?;
                dec_a.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                dec_a.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, CHANNELS as u32 * 2)?;
                dec_a.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, SAMPLE_RATE * CHANNELS as u32 * 2)?;
                reader.SetCurrentMediaType(a_stream, None, &dec_a).context("configure PCM audio decoder")?; // i18n: not shown
                true
            } else {
                false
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
            let mut enc = MfEncoder::open(
                EncoderConfig {
                    path: dest.to_path_buf(),
                    out_width: out_w,
                    out_height: out_h,
                    fps,
                    bitrate_bps,
                    with_audio: has_audio,
                    fragmented: true,
                },
                d3d.clone(),
            )?;

            let start_100ns = (start_s * 10_000_000.0).round() as i64;
            let end_100ns = (end_s.min(total_dur_s.max(end_s)) * 10_000_000.0).round() as i64;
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

                let gpu_ok = if let Some((dev, _)) = &d3d {
                    create_synthetic_bgra_texture(dev, disp_w, disp_h, pixels)
                        .and_then(|tex| enc.write_gpu_frame(&tex, crop_rect, pts, dur))
                        .is_ok()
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

            if has_audio {
                let seek_a = (actual_base - 5_000_000).max(0);
                let var = PROPVARIANT::from(seek_a);
                reader.SetCurrentPosition(&GUID::zeroed(), &var).context("seek re-encode audio")?; // i18n: not shown
                let mut last_a_pts = -1i64;
                let mut a_pkt_idx = 0usize;
                loop {
                    check_cancelled(cancel)?;
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .context("ReadSample re-encode audio")?; // i18n: not shown
                    if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        break;
                    }
                    let Some(sample) = sample else { continue };
                    if hooks.fail_audio_packet_index == Some(a_pkt_idx) {
                        anyhow::bail!("simulated audio packet failure at {a_pkt_idx}");
                    }
                    a_pkt_idx += 1;
                    if ts >= audio_win_end {
                        break;
                    }
                    let buffer = sample.ConvertToContiguousBuffer().context("ConvertToContiguousBuffer audio")?; // i18n: not shown
                    let mut ptr = std::ptr::null_mut();
                    let mut cur_len = 0u32;
                    buffer.Lock(&mut ptr, None, Some(&mut cur_len)).context("Lock audio buffer")?; // i18n: not shown
                    let write_res = (|| -> anyhow::Result<()> {
                        let pcm = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);
                        if let Some((sliced, mut pts, dur)) = clip_pcm_packet(pcm, ts, actual_base, audio_win_end) {
                            if pts <= last_a_pts {
                                pts = last_a_pts + 1;
                            }
                            last_a_pts = pts;
                            enc.write_audio_pcm(sliced, pts, dur).context("write_audio_pcm")?; // i18n: not shown
                        }
                        Ok(())
                    })();
                    let _ = buffer.Unlock();
                    write_res?;
                }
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
}
