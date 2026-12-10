//! MP4 probing and thumbnail extraction via Windows Media Foundation `IMFSourceReader`.
//! Used both for "Photos & captures" video thumbnails and for verifying recorded `.mp4` files in tests.

use crate::encoder::MfGuard;
use crate::Mp4Info;
use anyhow::{anyhow, Context};
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

/// Unpacks `(hi, lo)` from a Media Foundation UINT64 attribute (frame size, frame rate).
fn unpack_u64(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, (v & 0xFFFF_FFFF) as u32)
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

        let dec_video = MFCreateMediaType()?;
        dec_video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        dec_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(v_stream, None, &dec_video).context("SetCurrentMediaType RGB32")?; // i18n: not shown

        let cur = reader.GetCurrentMediaType(v_stream)?;
        let (w, h) = unpack_u64(cur.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let default_stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((w * 4) as i32);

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
            let (tw, th) = if max_width > 0 && w > max_width {
                let th = ((h as f64 * max_width as f64 / w as f64).round() as u32).max(1);
                (max_width, th)
            } else {
                (w, h)
            };
            let mut rgba = vec![0u8; (tw * th * 4) as usize];
            for y in 0..th as usize {
                let sy = ((y as f64 + 0.5) * h as f64 / th as f64).floor().clamp(0.0, (h - 1) as f64) as usize;
                let src_row = if bottom_up { h as usize - 1 - sy } else { sy };
                for x in 0..tw as usize {
                    let sx = ((x as f64 + 0.5) * w as f64 / tw as f64).floor().clamp(0.0, (w - 1) as f64) as usize;
                    let si = src_row * row_stride + sx * 4;
                    let di = (y * tw as usize + x) * 4;
                    if si + 2 < slice.len() {
                        rgba[di] = slice[si + 2];
                        rgba[di + 1] = slice[si + 1];
                        rgba[di + 2] = slice[si];
                        rgba[di + 3] = 255;
                    }
                }
            }
            buffer.Unlock()?;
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
