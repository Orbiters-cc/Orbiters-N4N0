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

#[cfg(windows)]
pub(crate) use imp::index_recording;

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
    use crate::{check_disk_space, publish_video, reserve_export};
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
            let guard = WorkingFileGuard::new(reserve_export(dir, &base)?);
            let source_end_100ns = (header.duration_s * 10_000_000.0).round() as i64;
            match try_trim_stream_copy(source, guard.path(), start_s, end_s, source_end_100ns, cancel, &mut on_progress, hooks) {
                Ok(StreamCopyOutcome::Copied { frames, duration_s }) if frames > 0 => {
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
                Ok(StreamCopyOutcome::NotAligned) => {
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
        let guard = WorkingFileGuard::new(reserve_export(dir, &base)?);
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
            anyhow::bail!("simulated publish failure"); // i18n: not shown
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

    /// Record recoverable fragments until Stop, then build an ordinary MP4 from
    /// the compressed packets. A failed copy can never replace the recording.
    pub(crate) fn index_recording(stats: &crate::encoding::EncodeStats) -> anyhow::Result<()> {
        let path = &stats.path;
        let dir = path.parent().context("missing recording directory")?; // i18n: not shown
        let header = probe_mp4_header(path)?;
        crate::check_disk_space_at(dir, header.bytes.saturating_add(crate::MIN_LIVE_FREE_BYTES))?;
        let guard = WorkingFileGuard::new(reserve_export(dir, "index")?);
        // No trim. Include the last whole AAC packet even when the advertised
        // duration ends at the video boundary.
        let end = header.duration_s + 1.0;
        let copied = try_trim_stream_copy(path, guard.path(), 0.0, end, (end * 1e7) as i64, None, &mut |_| {}, &TestHooks::default())?;
        let StreamCopyOutcome::Copied { frames, duration_s } = copied else {
            anyhow::bail!("recording does not begin on a key frame"); // i18n: not shown
        };
        let indexed = probe_mp4_header(guard.path())?;
        anyhow::ensure!(
            frames == stats.video_frames && indexed.width == stats.out_width && indexed.height == stats.out_height
                && indexed.has_audio == header.has_audio && (duration_s - header.duration_s).abs() < 0.05
                && (indexed.duration_s - duration_s).abs() < 0.05,
            "incomplete recording index" // i18n: not shown
        );
        std::fs::File::options().write(true).open(guard.path())?.sync_all()?;
        std::fs::rename(guard.path(), path)?;
        let _ = guard.disarm();
        Ok(())
    }

    enum StreamCopyOutcome {
        Copied { frames: u64, duration_s: f64 },
        /// The start is not on a keyframe, or a sound packet crosses the start or the end: only the exact path keeps the
        /// copy to the chosen span.
        NotAligned,
    }

    /// Copies compressed H.264 + AAC packets directly ONLY when `start_s` lands on a keyframe within 5 ms and no sound
    /// packet crosses either edge (a packet is whole: copying one that crosses the end would keep sound past it, REC-11).
    /// Audio read/seek/write errors are propagated strictly (never silently producing a mute copy).
    #[allow(clippy::too_many_arguments)]
    fn try_trim_stream_copy(
        source: &Path,
        dest: &Path,
        start_s: f64,
        end_s: f64,
        source_end_100ns: i64,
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
            let (first_ts, first_sample) = loop {
                check_cancelled(cancel)?;
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    return Ok(StreamCopyOutcome::NotAligned);
                }
                let Some(sample) = sample else { continue };
                let clean = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0);
                if clean == 0 {
                    continue;
                }
                if (ts - start_100ns).abs() > KEYFRAME_ALIGN_TOLERANCE_100NS {
                    return Ok(StreamCopyOutcome::NotAligned);
                }
                if ts >= end_100ns - BOUNDARY_EPS_100NS {
                    return Ok(StreamCopyOutcome::NotAligned);
                }
                break (ts, sample);
            };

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

            // Write the verified aligned first clean sample, its duration capped at the end like every later one.
            {
                let dur = first_sample.GetSampleDuration().unwrap_or(0).min((end_100ns - first_ts).max(1));
                first_sample.SetSampleTime(0)?;
                if dur > 0 {
                    let _ = first_sample.SetSampleDuration(dur);
                }
                writer.WriteSample(out_v, &first_sample).context("WriteSample passthrough video")?; // i18n: not shown
                frames += 1;
                max_end_100ns = max_end_100ns.max(dur);
            }

            // The MP4 sink throttles a stream that gets too far ahead of its peer. Writing all
            // the video first can block WriteSample indefinitely on a real recording with sound.
            // Both selected streams start at the same seek. Keep reading the one furthest behind,
            // then drain the longer one. No second seek or unbounded packet buffer is needed.
            let mut audio = out_a;
            let mut a_pkt_idx = 0usize;
            let mut audio_end = 0;
            let mut video_end = max_end_100ns;
            let mut video_done = false;
            while !video_done || audio.is_some() {
                check_cancelled(cancel)?;
                if let Some(out_a) = audio.filter(|_| video_done || audio_end <= video_end) {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .context("ReadSample passthrough audio")?; // i18n: not shown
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
                    if ts < actual_base - BOUNDARY_EPS_100NS {
                        if ts + dur > actual_base + BOUNDARY_EPS_100NS {
                            return Ok(StreamCopyOutcome::NotAligned);
                        }
                        continue;
                    }
                    if ts >= end_100ns - BOUNDARY_EPS_100NS {
                        audio = None;
                        continue;
                    }
                    // The source's own last packet may run a little past its stated length: only a cut end counts.
                    if ts + dur > end_100ns + BOUNDARY_EPS_100NS && end_100ns < source_end_100ns - BOUNDARY_EPS_100NS {
                        return Ok(StreamCopyOutcome::NotAligned);
                    }
                    let new_ts = (ts - actual_base).max(0);
                    sample.SetSampleTime(new_ts)?;
                    writer.WriteSample(out_a, &sample).context("WriteSample passthrough audio")?; // i18n: not shown
                    audio_end = new_ts + dur;
                    max_end_100ns = max_end_100ns.max(audio_end);
                    continue;
                }
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    video_done = true;
                    continue;
                }
                let Some(sample) = sample else { continue };
                // Half-open [start, end): never include frames starting at or beyond end_100ns.
                if ts >= end_100ns - BOUNDARY_EPS_100NS {
                    video_done = true;
                    continue;
                }
                let new_ts = (ts - actual_base).max(0);
                let dur = sample.GetSampleDuration().unwrap_or(0).min((end_100ns - ts).max(1));
                sample.SetSampleTime(new_ts)?;
                if dur > 0 {
                    let _ = sample.SetSampleDuration(dur);
                }
                writer.WriteSample(out_v, &sample).context("WriteSample passthrough video")?; // i18n: not shown
                frames += 1;
                video_end = new_ts + dur;
                max_end_100ns = max_end_100ns.max(video_end);
                on_progress((((ts - start_100ns).max(0) as f32) / span_100ns).clamp(0.0, 0.85));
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
                        anyhow::bail!("simulated audio packet failure at {a_pkt_idx}"); // i18n: not shown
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
            let write_audio_until = |enc: &mut MfEncoder, until: i64, chunk: &mut usize| {
                while *chunk < chunks && (*chunk as i64) * 200_000 <= until {
                    let a = *chunk * 960;
                    let b = (a + 960).min(total);
                    let bytes: Vec<u8> = pcm[a * 2..b * 2].iter().flat_map(|v| v.to_le_bytes()).collect();
                    enc.write_audio_pcm(&bytes, (*chunk as i64) * 200_000, ((b - a) as i64 * 10_000_000) / 48_000).unwrap();
                    *chunk += 1;
                }
            };
            for (i, &t) in pts.iter().enumerate() {
                let dur = pts.get(i + 1).map_or(last_dur, |n| n - t);
                enc.write_rgba_frame(&frame_pixels(w, h, i as u32), w, h, (w * 4) as usize, true, crop, t, dur).unwrap();
                write_audio_until(&mut enc, t, &mut chunk);
            }
            write_audio_until(&mut enc, i64::MAX, &mut chunk);
            enc.finalize().unwrap();
            Clip { path: path.to_path_buf(), pts, end, bursts }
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

        /// A width that is not a multiple of 16 (the decoder pads its rows, and says so only once decoding has begun):
        /// a re-encoded copy (a trim inside a group of frames) is the same picture, not slanted, and starts on its frame.
        #[test]
        fn a_copy_of_a_width_not_a_multiple_of_16_is_not_slanted() {
            let dir = std::env::temp_dir().join(format!("orbiters-edit-642-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let (w, h) = (642u32, 362u32);
            let clip = make_clip(&dir.join("odd.mp4"), w, h, 30, (0..60).map(|i| i * 333_333).collect(), 333_333, vec![]);
            let r = export(&clip.path, clip.pts[13], clip.pts[40], FramingGuide::None, true);
            assert!(!r.stream_copied, "a trim inside a group of frames is re-encoded");
            let (ow, oh, rgba) = shown_first(&r.path);
            assert_eq!((ow, oh), (w, h));
            assert_eq!(read_tag(ow, oh, &rgba), 13, "first frame");
            // Below the bars green follows the row only: the same across a whole row.
            for y in (h * 6 / 10 + 4..h - 4).step_by(7) {
                let g: Vec<i32> = (4..w - 4).map(|x| rgba[((y * ow + x) * 4 + 1) as usize] as i32).collect();
                let spread = g.iter().max().unwrap() - g.iter().min().unwrap();
                assert!(spread <= 12, "row {y} is slanted: green spans {spread}");
            }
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
            for (w, h) in [(1280u32, 720u32), (642, 362)] {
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
                    // Compared with the source as the same decoder shows it (encoding shifts colours a little, so
                    // absolute values say nothing about position): the red pattern of a row finds the horizontal
                    // offset, the green pattern of a column the vertical one, each searched within 20 pixels of the
                    // guide (the patterns repeat every 42). Both must be the guide's, to the pixel.
                    let (sw, _, s) = &source;
                    let red = |buf: &[u8], stride: u32, x: u32, y: u32| buf[((y * stride + x) * 4) as usize] as i64;
                    let green = |buf: &[u8], stride: u32, x: u32, y: u32| buf[((y * stride + x) * 4 + 1) as usize] as i64;
                    let ramp_top = h * 6 / 10 + 2;
                    let src_y = (h * 8 / 10).clamp(want.y.max(ramp_top), want.y + want.height - 3);
                    let out_y = src_y - want.y;
                    let best_x = (want.x.saturating_sub(20)..=(want.x + 20).min(w - want.width))
                        .min_by_key(|&dx| (0..want.width).map(|x| (red(s, *sw, dx + x, src_y) - red(rgba, *ow, x, out_y)).abs()).sum::<i64>())
                        .unwrap();
                    if best_x != want.x {
                        wrong.push(format!("{guide:?} on {w}x{h}: column {best_x}, guide {}", want.x));
                    }
                    let rows: Vec<u32> = (want.y.max(ramp_top)..want.y + want.height - 2).collect();
                    let col = want.width / 2;
                    let best_y = (want.y.saturating_sub(20)..=(want.y + 20).min(h - want.height))
                        .filter(|&dy| rows.iter().all(|&y| y - want.y + dy >= ramp_top))
                        .min_by_key(|&dy| rows.iter().map(|&y| (green(s, *sw, want.x + col, y - want.y + dy) - green(rgba, *ow, col, y - want.y)).abs()).sum::<i64>())
                        .unwrap();
                    if best_y != want.y {
                        wrong.push(format!("{guide:?} on {w}x{h}: row {best_y}, guide {}", want.y));
                    }
                }
            }
            eprintln!("crop offsets: {wrong:#?}");
            assert!(wrong.is_empty(), "crops away from their guide: {wrong:#?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
