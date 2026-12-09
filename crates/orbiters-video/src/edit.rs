//! Video editing (trim and framing-guide crop) for "Photos & captures".
//!
//! - When only trimming (no crop) and `prefer_stream_copy` is enabled, copies the native compressed H.264 and AAC
//!   streams between keyframes directly from `IMFSourceReader` into `IMFSinkWriter` with zero re-encoding.
//! - When cropping to a framing guide / custom rectangle (or if stream copy fails), decodes via `IMFSourceReader`
//!   and re-encodes through [`crate::encoder::MfEncoder`] (D3D11 GPU crop/scale + hardware H.264 + AAC, BT.709
//!   limited-range).
//! - Always writes to a new non-colliding `.mp4` file beside the original (published atomically after finalization);
//!   the source video is never overwritten.

use orbiters_core::video::{CropRect, FramingGuide, VideoQuality};
use std::path::{Path, PathBuf};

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
    /// Try lossless keyframe stream copy when no crop is active.
    pub prefer_stream_copy: bool,
    /// Target quality when re-encoding is needed.
    pub quality: VideoQuality,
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
}

#[inline]
fn round_even(v: u32) -> u32 {
    (v & !1).max(2)
}

/// Computes the crop rectangle and even output dimensions for `guide` or `crop_norm`.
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
        let px0 = (x0 * src_w as f32).round().clamp(0.0, (src_w - 16) as f32) as u32;
        let py0 = (y0 * src_h as f32).round().clamp(0.0, (src_h - 16) as f32) as u32;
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
        let cw = round_even(crop.width.min(src_w));
        let ch = round_even(crop.height.min(src_h));
        if cw >= src_w.saturating_sub(2) && ch >= src_h.saturating_sub(2) {
            return None;
        }
        let x = ((src_w.saturating_sub(cw)) / 2).min(src_w.saturating_sub(cw));
        let y = ((src_h.saturating_sub(ch)) / 2).min(src_h.saturating_sub(ch));
        return Some((CropRect { x, y, width: cw, height: ch }, cw, ch));
    }
    None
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
    use super::{compute_edit_crop, edited_base_name, round_even, VideoEditOptions, VideoEditResult};
    use crate::encoder::{create_synthetic_bgra_texture, create_video_device, EncoderConfig, MfEncoder, MfGuard};
    use crate::mixer::{CHANNELS, SAMPLE_RATE};
    use crate::{check_disk_space, publish_video, reserve_video};
    use anyhow::{anyhow, Context};
    use orbiters_core::video::{target_bitrate_bps, CropRect, VideoFps};
    use std::path::Path;
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    fn unpack_u64(v: u64) -> (u32, u32) {
        ((v >> 32) as u32, (v & 0xFFFF_FFFF) as u32)
    }

    fn reader_duration_s(reader: &IMFSourceReader) -> f64 {
        unsafe {
            reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                .ok()
                .and_then(|v| {
                    let inner = &v.Anonymous.Anonymous;
                    if inner.vt.0 == 21 {
                        Some(inner.Anonymous.uhVal as i64)
                    } else if inner.vt.0 == 20 {
                        Some(inner.Anonymous.hVal)
                    } else {
                        None
                    }
                })
                .unwrap_or(0) as f64
                / 10_000_000.0
        }
    }

    pub fn export_edited_video(
        source: &Path,
        options: VideoEditOptions,
        mut on_progress: impl FnMut(f32),
    ) -> anyhow::Result<VideoEditResult> {
        let dir = source.parent().ok_or_else(|| anyhow!("source video has no parent folder"))?; // i18n: not shown
        check_disk_space(dir)?;

        let info = crate::probe_mp4(source)?;
        let start_s = options.start_s.clamp(0.0, info.duration_s.max(0.0));
        let end_s = options.end_s.unwrap_or(info.duration_s).clamp(0.0, info.duration_s.max(start_s));
        anyhow::ensure!(
            end_s > start_s + 0.04,
            "{}",
            orbiters_i18n::tr("Choose a trim range longer than a single frame.")
        );

        let crop = compute_edit_crop(info.width, info.height, options.guide, options.crop_norm);
        let has_trim = start_s > 0.02 || end_s + 0.02 < info.duration_s;
        let has_crop = crop.is_some();
        let base = edited_base_name(source, has_trim, has_crop);

        // Path 1: lossless keyframe stream copy when trimming without cropping.
        if !has_crop && options.prefer_stream_copy {
            let working = reserve_video(dir, &base)?;
            match try_trim_stream_copy(source, &working, start_s, end_s, &mut on_progress) {
                Ok((frames, duration_s)) if frames > 0 => {
                    let path = publish_video(&working, &base)?;
                    on_progress(1.0);
                    return Ok(VideoEditResult {
                        path,
                        stream_copied: true,
                        duration_s,
                        width: info.width,
                        height: info.height,
                        frames,
                        hardware_encoder: false,
                    });
                }
                _ => {
                    let _ = std::fs::remove_file(&working);
                }
            }
        }

        // Path 2: decode + GPU/MF re-encode (required for cropping or exact trim fallback).
        let working = reserve_video(dir, &base)?;
        let res = export_reencode(source, &working, start_s, end_s, crop, options.quality, &mut on_progress);
        match res {
            Ok((width, height, frames, duration_s, hardware_encoder)) => {
                let path = publish_video(&working, &base)?;
                on_progress(1.0);
                Ok(VideoEditResult {
                    path,
                    stream_copied: false,
                    duration_s,
                    width,
                    height,
                    frames,
                    hardware_encoder,
                })
            }
            Err(e) => {
                let _ = std::fs::remove_file(&working);
                Err(e)
            }
        }
    }

    /// Copies compressed H.264 + AAC samples directly between keyframes without re-encoding.
    fn try_trim_stream_copy(
        source: &Path,
        dest: &Path,
        start_s: f64,
        end_s: f64,
        on_progress: &mut impl FnMut(f32),
    ) -> anyhow::Result<(u64, f64)> {
        let _mf = MfGuard::init()?;
        unsafe {
            let src_url = HSTRING::from(source.as_os_str());
            let reader = MFCreateSourceReaderFromURL(&src_url, None).context("open reader for stream copy")?; // i18n: not shown
            let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

            let native_v = reader.GetNativeMediaType(v_stream, 0).context("native video type")?; // i18n: not shown
            let native_a = reader.GetNativeMediaType(a_stream, 0).ok();

            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let dst_url = HSTRING::from(dest.as_os_str());
            let writer = MFCreateSinkWriterFromURL(&dst_url, None, Some(&attrs)).context("open writer for stream copy")?; // i18n: not shown

            // Adding only the native compressed media type (with no SetInputMediaType) instructs
            // IMFSinkWriter to mux packets directly with zero decode/encode.
            let out_v = writer.AddStream(&native_v).context("AddStream passthrough video")?; // i18n: not shown
            let out_a = match &native_a {
                Some(a) => writer.AddStream(a).ok(),
                None => None,
            };
            writer.BeginWriting().context("BeginWriting passthrough")?; // i18n: not shown

            let start_100ns = (start_s * 10_000_000.0).round() as i64;
            let end_100ns = (end_s * 10_000_000.0).round() as i64;
            let span_100ns = (end_100ns - start_100ns).max(1) as f32;

            if start_100ns > 0 {
                let var = PROPVARIANT::from(start_100ns);
                let _ = reader.SetCurrentPosition(&GUID::zeroed(), &var);
            }

            let mut base_ts: Option<i64> = None;
            let mut frames = 0u64;
            let mut max_end_100ns = 0i64;
            loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                if base_ts.is_none() {
                    let clean = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0);
                    if clean == 0 {
                        continue;
                    }
                    base_ts = Some(ts);
                }
                let base = base_ts.unwrap();
                if ts > end_100ns && frames > 0 {
                    break;
                }
                let new_ts = (ts - base).max(0);
                let dur = sample.GetSampleDuration().unwrap_or(0);
                sample.SetSampleTime(new_ts)?;
                writer.WriteSample(out_v, &sample).context("WriteSample passthrough video")?; // i18n: not shown
                frames += 1;
                max_end_100ns = max_end_100ns.max(new_ts + dur);
                on_progress((((ts - start_100ns).max(0) as f32) / span_100ns).clamp(0.0, 0.85));
            }

            let actual_base = base_ts.ok_or_else(|| anyhow!("no keyframe in trim range"))?; // i18n: not shown

            if let Some(out_a) = out_a {
                let var = PROPVARIANT::from(actual_base.max(0));
                if reader.SetCurrentPosition(&GUID::zeroed(), &var).is_ok() {
                    loop {
                        let mut flags = 0u32;
                        let mut ts = 0i64;
                        let mut sample = None;
                        if reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).is_err() {
                            break;
                        }
                        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                            break;
                        }
                        let Some(sample) = sample else { continue };
                        if ts < actual_base {
                            continue;
                        }
                        if ts > end_100ns {
                            break;
                        }
                        let new_ts = (ts - actual_base).max(0);
                        let dur = sample.GetSampleDuration().unwrap_or(0);
                        sample.SetSampleTime(new_ts)?;
                        let _ = writer.WriteSample(out_a, &sample);
                        max_end_100ns = max_end_100ns.max(new_ts + dur);
                    }
                }
            }

            on_progress(0.95);
            writer.Finalize().context("Finalize passthrough")?; // i18n: not shown
            Ok((frames, max_end_100ns as f64 / 10_000_000.0))
        }
    }

    fn export_reencode(
        source: &Path,
        dest: &Path,
        start_s: f64,
        end_s: f64,
        crop: Option<(CropRect, u32, u32)>,
        quality: orbiters_core::video::VideoQuality,
        on_progress: &mut impl FnMut(f32),
    ) -> anyhow::Result<(u32, u32, u64, f64, bool)> {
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

            let dec_v = MFCreateMediaType()?;
            dec_v.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            dec_v.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(v_stream, None, &dec_v).context("configure RGB32 decode")?; // i18n: not shown

            let cur_v = reader.GetCurrentMediaType(v_stream)?;
            let (coded_w, coded_h) = unpack_u64(cur_v.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let src_w = if native_w > 0 && native_w <= coded_w { native_w } else { coded_w };
            let src_h = if native_h > 0 && native_h <= coded_h { native_h } else { coded_h };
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
                reader.SetCurrentMediaType(a_stream, None, &dec_a).is_ok()
            } else {
                false
            };

            let (crop_rect, out_w, out_h) = match crop {
                Some(c) => c,
                None => {
                    let ew = round_even(src_w);
                    let eh = round_even(src_h);
                    (CropRect { x: 0, y: 0, width: ew, height: eh }, ew, eh)
                }
            };

            let fps_tier = if fps <= 35 {
                VideoFps::Fps30
            } else if fps <= 65 {
                VideoFps::Fps60
            } else {
                VideoFps::Source
            };
            let bitrate_bps = target_bitrate_bps(out_w, out_h, fps_tier, quality);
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

            let total_dur_s = reader_duration_s(&reader).max(end_s);
            let start_100ns = (start_s * 10_000_000.0).round() as i64;
            let end_100ns = (end_s.min(total_dur_s) * 10_000_000.0).round() as i64;
            let span_100ns = (end_100ns - start_100ns).max(1) as f32;
            let default_dur = 10_000_000i64 / fps.max(1) as i64;

            if start_100ns > 0 {
                let var = PROPVARIANT::from((start_100ns - 5_000_000).max(0));
                let _ = reader.SetCurrentPosition(&GUID::zeroed(), &var);
            }

            let mut first_ts: Option<i64> = None;
            let mut last_pts = -1i64;
            let mut max_end_100ns = 0i64;
            let mut top_down_buf = Vec::<u8>::new();
            let row_bytes = (src_w as usize) * 4;

            loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                if ts + default_dur / 2 < start_100ns {
                    continue;
                }
                if ts > end_100ns && first_ts.is_some() {
                    break;
                }
                let base = *first_ts.get_or_insert(ts);
                let mut pts = (ts - base).max(0);
                if pts <= last_pts {
                    pts = last_pts + 1;
                }
                last_pts = pts;
                let dur = sample.GetSampleDuration().unwrap_or(default_dur).max(1);

                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut ptr = std::ptr::null_mut();
                let mut cur_len = 0u32;
                buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
                let slice = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);

                let (pixels, stride) = if bottom_up || row_stride != row_bytes || coded_h != src_h {
                    top_down_buf.resize(row_bytes * src_h as usize, 0);
                    let ch = coded_h.max(src_h) as usize;
                    for y in 0..src_h as usize {
                        let sy = if bottom_up { ch - 1 - y } else { y };
                        let src_off = sy * row_stride;
                        let dst_off = y * row_bytes;
                        if src_off + row_bytes <= slice.len() {
                            top_down_buf[dst_off..dst_off + row_bytes].copy_from_slice(&slice[src_off..src_off + row_bytes]);
                        }
                    }
                    (top_down_buf.as_slice(), row_bytes)
                } else {
                    (slice, row_stride)
                };

                let gpu_ok = if let Some((dev, _)) = &d3d {
                    create_synthetic_bgra_texture(dev, src_w, src_h, pixels)
                        .and_then(|tex| enc.write_gpu_frame(&tex, crop_rect, pts, dur))
                        .is_ok()
                } else {
                    false
                };
                if !gpu_ok {
                    enc.write_rgba_frame(pixels, src_w, src_h, stride, true, crop_rect, pts, dur)?;
                }
                buffer.Unlock()?;

                max_end_100ns = max_end_100ns.max(pts + dur);
                on_progress((((ts - start_100ns).max(0) as f32) / span_100ns).clamp(0.0, 0.85));
            }

            let actual_base = first_ts.ok_or_else(|| anyhow!("{}", orbiters_i18n::tr("No video frames found in the selected range.")))?;

            if has_audio {
                let var = PROPVARIANT::from((actual_base - 2_000_000).max(0));
                if reader.SetCurrentPosition(&GUID::zeroed(), &var).is_ok() {
                    let mut last_a_pts = -1i64;
                    loop {
                        let mut flags = 0u32;
                        let mut ts = 0i64;
                        let mut sample = None;
                        if reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).is_err() {
                            break;
                        }
                        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                            break;
                        }
                        let Some(sample) = sample else { continue };
                        let dur = sample.GetSampleDuration().unwrap_or(0);
                        if ts + dur < actual_base {
                            continue;
                        }
                        if ts > end_100ns {
                            break;
                        }
                        let mut pts = (ts - actual_base).max(0);
                        if pts <= last_a_pts {
                            pts = last_a_pts + 1;
                        }
                        last_a_pts = pts;
                        if let Ok(buffer) = sample.ConvertToContiguousBuffer() {
                            let mut ptr = std::ptr::null_mut();
                            let mut cur_len = 0u32;
                            if buffer.Lock(&mut ptr, None, Some(&mut cur_len)).is_ok() {
                                let pcm = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);
                                let _ = enc.write_audio_pcm(pcm, pts, dur.max(1));
                                let _ = buffer.Unlock();
                            }
                        }
                    }
                }
            }

            on_progress(0.95);
            let stats = enc.finalize()?;
            Ok((out_w, out_h, stats.video_frames, max_end_100ns as f64 / 10_000_000.0, stats.hardware_encoder))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_edit_crop_returns_none_for_full_frame_and_even_dims_for_guides() {
        assert!(compute_edit_crop(1920, 1080, FramingGuide::None, None).is_none());
        assert!(compute_edit_crop(1920, 1080, FramingGuide::Ratio16x9, None).is_none());
        assert!(compute_edit_crop(1920, 1080, FramingGuide::None, Some([0.0, 0.0, 1.0, 1.0])).is_none());

        let (crop, ow, oh) = compute_edit_crop(1920, 1080, FramingGuide::Ratio9x16, None).unwrap();
        assert_eq!((crop.width, crop.height), (ow, oh));
        assert!(oh > ow && ow % 2 == 0 && oh % 2 == 0, "{ow}x{oh}");
        assert_eq!(oh, 1080);

        let (crop_sq, sw, sh) = compute_edit_crop(1920, 1080, FramingGuide::Ratio1x1, None).unwrap();
        assert_eq!((sw, sh), (1080, 1080));
        assert_eq!(crop_sq.x, 420);
    }

    #[test]
    fn edited_base_name_picks_natural_suffix() {
        let p = Path::new("2026-12-09 Cozy Cabin.mp4");
        assert_eq!(edited_base_name(p, true, false), "2026-12-09 Cozy Cabin (trimmed)");
        assert_eq!(edited_base_name(p, false, true), "2026-12-09 Cozy Cabin (cropped)");
        assert_eq!(edited_base_name(p, true, true), "2026-12-09 Cozy Cabin (edited)");
    }
}
