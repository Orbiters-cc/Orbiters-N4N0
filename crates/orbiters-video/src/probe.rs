//! MP4 probing and thumbnail extraction via Windows Media Foundation `IMFSourceReader`.
//! Used both for "Photos & captures" video thumbnails and for verifying recorded `.mp4` files in tests.

use crate::encoder::MfGuard;
use crate::player::{extract_visible_rgba, read_aperture, read_rotation, VisibleLayout};
use crate::Mp4Info;
use anyhow::{anyhow, Context};
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

/// Fast header-only metadata read from Media Foundation without decoding any video or audio samples.
#[derive(Clone, Debug)]
pub struct Mp4Header {
    /// Visible display width after aperture and rotation.
    pub width: u32,
    /// Visible display height after aperture and rotation.
    pub height: u32,
    pub layout: VisibleLayout,
    pub fps: f64,
    pub duration_s: f64,
    pub has_audio: bool,
    pub avg_bitrate_bps: u32,
    pub bytes: u64,
}

/// Unpacks `(hi, lo)` from a Media Foundation UINT64 attribute (frame size, frame rate).
fn unpack_u64(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, (v & 0xFFFF_FFFF) as u32)
}

/// Reads MP4 metadata directly from the container/stream headers via `IMFSourceReader` without decoding
/// any video or audio samples.
pub fn probe_mp4_header(path: &Path) -> anyhow::Result<Mp4Header> {
    let _mf = MfGuard::init()?;
    unsafe {
        let url = HSTRING::from(path.as_os_str());
        let reader = MFCreateSourceReaderFromURL(&url, None).with_context(|| format!("open {}", path.display()))?; // i18n: not shown
        let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let native_video = reader.GetNativeMediaType(v_stream, 0).context("no video stream")?; // i18n: not shown
        let (native_w, native_h) = unpack_u64(native_video.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
        let (fps_num, fps_den) = unpack_u64(native_video.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
        let fps = if fps_num > 0 && fps_den > 0 {
            (fps_num as f64 / fps_den as f64).clamp(1.0, 240.0)
        } else {
            30.0
        };
        let rotation_deg = read_rotation(&native_video);
        let (ox, oy, vw, vh) = read_aperture(&native_video, native_w.max(1), native_h.max(1))
            .unwrap_or((0, 0, native_w, native_h));
        let layout = VisibleLayout { offset_x: ox, offset_y: oy, width: vw, height: vh, rotation_deg };
        let (width, height) = layout.display_size();
        let has_audio = reader.GetNativeMediaType(a_stream, 0).is_ok();
        let header_dur_100ns = reader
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
            .unwrap_or(0);
        let duration_s = (header_dur_100ns as f64 / 10_000_000.0).max(0.0);
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let attr_bitrate = native_video.GetUINT32(&MF_MT_AVG_BITRATE).unwrap_or(0);
        let est_bitrate = if attr_bitrate > 0 {
            attr_bitrate
        } else if duration_s > 0.1 && bytes > 0 {
            ((bytes as f64 * 8.0 / duration_s).round() as u64).min(u32::MAX as u64) as u32
        } else {
            0
        };
        Ok(Mp4Header {
            width,
            height,
            layout,
            fps,
            duration_s,
            has_audio,
            avg_bitrate_bps: est_bitrate,
            bytes,
        })
    }
}

/// Reads an `.mp4` file through Media Foundation `IMFSourceReader`, decoding all frames to verify playability,
/// dimensions, duration, frame count, and audio track presence (works on both finalized and unfinalized fMP4!).
pub fn probe_mp4(path: &Path) -> anyhow::Result<Mp4Info> {
    let _mf = MfGuard::init()?;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let url = HSTRING::from(path.as_os_str());
        let reader = MFCreateSourceReaderFromURL(&url, Some(&attrs)).with_context(|| format!("open {}", path.display()))?; // i18n: not shown

        let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let native_video = reader.GetNativeMediaType(v_stream, 0).context("no video stream")?; // i18n: not shown
        let (width, height) = unpack_u64(native_video.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));

        // Request decoded RGB32 video so we prove every frame actually decodes.
        let dec_video = MFCreateMediaType()?;
        dec_video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        dec_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(v_stream, None, &dec_video).context("configure video decoder")?; // i18n: not shown

        let has_audio = reader.GetNativeMediaType(a_stream, 0).is_ok();
        if has_audio {
            let dec_audio = MFCreateMediaType()?;
            dec_audio.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            dec_audio.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            reader.SetCurrentMediaType(a_stream, None, &dec_audio)?;
        }

        let mut video_frames = 0u64;
        let mut max_video_end_100ns = 0i64;
        loop {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
            if let Some(s) = sample {
                let dur = s.GetSampleDuration().unwrap_or(0);
                max_video_end_100ns = max_video_end_100ns.max(ts + dur);
                video_frames += 1;
            }
        }

        let mut audio_packets = 0u64;
        let mut max_audio_end_100ns = 0i64;
        if has_audio {
            loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    break;
                }
                if let Some(s) = sample {
                    let dur = s.GetSampleDuration().unwrap_or(0);
                    max_audio_end_100ns = max_audio_end_100ns.max(ts + dur);
                    audio_packets += 1;
                }
            }
        }

        let header_dur_100ns = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|v| {
                let inner = &v.Anonymous.Anonymous;
                // VT_UI8 (21) or VT_I8 (20)
                if inner.vt.0 == 21 {
                    Some(inner.Anonymous.uhVal as i64)
                } else if inner.vt.0 == 20 {
                    Some(inner.Anonymous.hVal)
                } else {
                    None
                }
            })
            .unwrap_or(0);
        let duration_100ns = header_dur_100ns.max(max_video_end_100ns).max(max_audio_end_100ns);
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        Ok(Mp4Info {
            width,
            height,
            duration_s: duration_100ns as f64 / 10_000_000.0,
            video_frames,
            has_audio,
            audio_packets,
            bytes,
        })
    }
}

/// Decodes the first video frame of `path` to RGBA, downscaled to at most `max_width` wide.
pub fn extract_thumbnail(path: &Path, max_width: u32) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    let _mf = MfGuard::init()?;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let url = HSTRING::from(path.as_os_str());
        let reader = MFCreateSourceReaderFromURL(&url, Some(&attrs)).with_context(|| format!("open {}", path.display()))?; // i18n: not shown
        let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let native_video = reader.GetNativeMediaType(v_stream, 0).context("no video stream")?; // i18n: not shown
        let (native_w, native_h) = unpack_u64(native_video.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
        let rotation_deg = read_rotation(&native_video);
        let native_ap = read_aperture(&native_video, native_w.max(1), native_h.max(1));

        let dec_video = MFCreateMediaType()?;
        dec_video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        dec_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(v_stream, None, &dec_video).context("SetCurrentMediaType RGB32")?; // i18n: not shown

        let cur = reader.GetCurrentMediaType(v_stream)?;
        let (coded_w, coded_h) = unpack_u64(cur.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let (ox, oy, vw, vh) = read_aperture(&cur, coded_w, coded_h)
            .or(native_ap)
            .unwrap_or_else(|| {
                let w = if native_w > 0 && native_w <= coded_w { native_w } else { coded_w };
                let h = if native_h > 0 && native_h <= coded_h { native_h } else { coded_h };
                (0, 0, w, h)
            });
        let layout = VisibleLayout { offset_x: ox, offset_y: oy, width: vw, height: vh, rotation_deg };
        let default_stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((coded_w * 4) as i32);

        for _ in 0..16 {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut cur_len = 0u32;
            buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
            let slice = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);
            let bottom_up = default_stride < 0;
            let row_stride = default_stride.unsigned_abs() as usize;
            let (w, h, full_rgba) = extract_visible_rgba(slice, coded_h, row_stride, bottom_up, layout);
            buffer.Unlock()?;
            let (tw, th) = if max_width > 0 && w > max_width {
                let th = ((h as f64 * max_width as f64 / w as f64).round() as u32).max(1);
                (max_width, th)
            } else {
                return Ok((w, h, full_rgba));
            };
            let mut rgba = vec![0u8; (tw * th * 4) as usize];
            for y in 0..th as usize {
                let sy = ((y as f64 + 0.5) * h as f64 / th as f64).floor().clamp(0.0, (h - 1) as f64) as usize;
                for x in 0..tw as usize {
                    let sx = ((x as f64 + 0.5) * w as f64 / tw as f64).floor().clamp(0.0, (w - 1) as f64) as usize;
                    let si = (sy * w as usize + sx) * 4;
                    let di = (y * tw as usize + x) * 4;
                    rgba[di..di + 4].copy_from_slice(&full_rgba[si..si + 4]);
                }
            }
            return Ok((tw, th, rgba));
        }
        Err(anyhow!("no video frame decoded")) // i18n: not shown
    }
}

/// Decodes up to `max_frames` video frames as native-resolution RGBA for pixel verification in tests.
#[cfg(test)]
pub fn decode_frames_rgba(path: &Path, max_frames: usize) -> anyhow::Result<Vec<(u32, u32, Vec<u8>)>> {
    let _mf = MfGuard::init()?;
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let url = HSTRING::from(path.as_os_str());
        let reader = MFCreateSourceReaderFromURL(&url, Some(&attrs)).with_context(|| format!("open {}", path.display()))?; // i18n: not shown
        let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

        let dec_video = MFCreateMediaType()?;
        dec_video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        dec_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(v_stream, None, &dec_video).context("SetCurrentMediaType RGB32")?; // i18n: not shown

        let cur = reader.GetCurrentMediaType(v_stream)?;
        let (w, h) = unpack_u64(cur.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let default_stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((w * 4) as i32);
        let bottom_up = default_stride < 0;
        let row_stride = default_stride.unsigned_abs() as usize;

        let mut frames = Vec::new();
        while frames.len() < max_frames {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            reader.ReadSample(v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut cur_len = 0u32;
            buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
            let slice = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for y in 0..h as usize {
                let src_row = if bottom_up { h as usize - 1 - y } else { y };
                for x in 0..w as usize {
                    let si = src_row * row_stride + x * 4;
                    let di = (y * w as usize + x) * 4;
                    if si + 2 < slice.len() {
                        rgba[di] = slice[si + 2];
                        rgba[di + 1] = slice[si + 1];
                        rgba[di + 2] = slice[si];
                        rgba[di + 3] = 255;
                    }
                }
            }
            buffer.Unlock()?;
            frames.push((w, h, rgba));
        }
        Ok(frames)
    }
}

/// Decodes stereo 48 kHz 16-bit PCM audio samples along with `(pts_s, samples)` for exact A/V sync assertions in tests.
#[cfg(test)]
pub fn decode_audio_pcm_i16(path: &Path) -> anyhow::Result<Vec<(f64, Vec<i16>)>> {
    let _mf = MfGuard::init()?;
    unsafe {
        let url = HSTRING::from(path.as_os_str());
        let reader = MFCreateSourceReaderFromURL(&url, None).with_context(|| format!("open {}", path.display()))?; // i18n: not shown
        let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let dec_a = MFCreateMediaType()?;
        dec_a.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        dec_a.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        dec_a.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        dec_a.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
        dec_a.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        dec_a.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        dec_a.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 48_000 * 4)?;
        reader.SetCurrentMediaType(a_stream, None, &dec_a)?;
        let mut out = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            reader.ReadSample(a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut cur_len = 0u32;
            buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
            let count = (cur_len as usize) / 2;
            let slice = std::slice::from_raw_parts(ptr as *const i16, count);
            out.push((ts as f64 / 10_000_000.0, slice.to_vec()));
            buffer.Unlock()?;
        }
        Ok(out)
    }
}
