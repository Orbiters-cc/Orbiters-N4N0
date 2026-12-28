mod av;
mod remux;
pub(crate) mod stream;
pub(crate) mod write;

use self::av::*;
use crate::player::{MediaBackend, RawAudioPacket, RawVideoFrame, StreamInfo, VisibleLayout};
use crate::Mp4Info;
use anyhow::{ensure, Result};
use objc2::rc::autoreleasepool;
use objc2::{class, msg_send};
use objc2_core_foundation::CGAffineTransform;
use objc2_foundation::{NSNumber, NSString};
use orbiters_core::video::CropRect;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Mp4Header {
    pub width: u32,
    pub height: u32,
    pub layout: VisibleLayout,
    pub fps: f64,
    pub duration_s: f64,
    pub has_audio: bool,
    pub avg_bitrate_bps: u32,
    pub bytes: u64,
}

struct Movie {
    asset: Object,
    video: Object,
    audio: Option<Object>,
    header: Mp4Header,
}

impl Movie {
    fn open(path: &Path) -> Result<Self> {
        let bytes = std::fs::metadata(path)?.len();
        ensure!(bytes > 0, invalid());
        let url = url(path)?;
        unsafe {
            let options = Settings::from_slices(&[AVURLAssetPreferPreciseDurationAndTimingKey], &[&NSNumber::new_bool(true)]);
            let asset: Object = msg_send![class!(AVURLAsset), URLAssetWithURL: &*url, options: &*options];
            let track = |media: &NSString| -> Option<Object> {
                let tracks: Object = msg_send![&asset, tracksWithMediaType: media];
                msg_send![&tracks, firstObject]
            };
            let video = track(AVMediaTypeVideo).ok_or_else(invalid)?;
            let audio = track(AVMediaTypeAudio);
            let descriptions: Object = msg_send![&video, formatDescriptions];
            let format: Option<Object> = msg_send![&descriptions, firstObject];
            let aperture = CMVideoFormatDescriptionGetCleanAperture(&*format.ok_or_else(invalid)?, true);
            let transform: CGAffineTransform = msg_send![&video, preferredTransform];
            let rotation = (transform.b.atan2(transform.a).to_degrees() / 90.0).round() as i32;
            let layout = VisibleLayout {
                offset_x: aperture.origin.x.round() as u32,
                offset_y: aperture.origin.y.round() as u32,
                width: aperture.size.width.round() as u32,
                height: aperture.size.height.round() as u32,
                rotation_deg: rotation.rem_euclid(4) as u32 * 90,
            };
            let (width, height) = layout.display_size();
            ensure!(width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 8192 * 8192, invalid());
            let duration: Time = msg_send![&asset, duration];
            let duration_s = duration.seconds().max(0.0);
            let nominal: f32 = msg_send![&video, nominalFrameRate];
            let fps = if nominal > 0.0 { f64::from(nominal).clamp(1.0, 240.0) } else { 30.0 };
            let bitrate: f32 = msg_send![&video, estimatedDataRate];
            let avg_bitrate_bps = if bitrate > 0.0 {
                bitrate as u32
            } else if duration_s > 0.1 {
                (bytes as f64 * 8.0 / duration_s).round() as u32
            } else {
                0
            };
            let header = Mp4Header { width, height, layout, fps, duration_s, has_audio: audio.is_some(), avg_bitrate_bps, bytes };
            Ok(Self { asset, video, audio, header })
        }
    }

    fn frame_time(&self, seconds: f64, delta: i32) -> Option<Time> {
        unsafe {
            let cursor: Option<Object> = msg_send![&self.video, makeSampleCursorWithPresentationTimeStamp: Time::at(seconds + 0.0000001)];
            let cursor = cursor?;
            if delta != 0 {
                let _: i64 = msg_send![&cursor, stepInPresentationOrderByCount: i64::from(delta)];
            }
            Some(msg_send![&cursor, presentationTimeStamp])
        }
    }

    fn video_reader(&self, start: Time) -> Result<TrackReader> {
        let range = (start.seconds() > 0.0).then(|| Range { start, duration: Time::at(self.header.duration_s - start.seconds()) });
        TrackReader::new(&self.asset, &self.video, &video_settings(), range)
    }

    fn audio_reader(&self, start: f64, end: f64) -> Result<Option<TrackReader>> {
        let range = (end > start).then(|| Range { start: Time::at(start), duration: Time::at(end - start) });
        self.audio.as_ref().map(|track| TrackReader::new(&self.asset, track, &audio_settings(), range)).transpose()
    }
}

#[link(name = "Accelerate", kind = "framework")]
extern "C" {
    fn vImagePermuteChannels_ARGB8888(source: &Pixels, dest: &Pixels, map: *const u8, flags: u32) -> isize;
    fn vImageRotate90_ARGB8888(source: &Pixels, dest: &Pixels, turn: u8, background: *const u8, flags: u32) -> isize;
    fn vImageScale_ARGB8888(source: &Pixels, dest: &Pixels, temp: *mut u8, flags: u32) -> isize;
}

fn picture(sample: &Sample, layout: VisibleLayout, crop: CropRect, destination: &Pixels, rgba: bool) -> Result<()> {
    let (left, top, width, height) = match layout.rotation_deg {
        90 => (crop.y, layout.height - crop.x - crop.width, crop.height, crop.width),
        180 => (layout.width - crop.x - crop.width, layout.height - crop.y - crop.height, crop.width, crop.height),
        270 => (layout.width - crop.y - crop.height, crop.x, crop.height, crop.width),
        _ => (crop.x, crop.y, crop.width, crop.height),
    };
    unsafe {
        with_pixels(sample.image()?, false, |source| {
            let left = left as usize + layout.offset_x as usize;
            let top = top as usize + layout.offset_y as usize;
            ensure!(left + width as usize <= source.width && top + height as usize <= source.height, invalid());
            let region =
                Pixels { data: source.data.add(top * source.stride + left * 4), width: width as usize, height: height as usize, stride: source.stride };
            let mut scaled;
            let source = if destination.width != crop.width as usize {
                scaled = vec![0u8; destination.width * destination.height * 4];
                let (width, height) =
                    if layout.rotation_deg % 180 == 0 { (destination.width, destination.height) } else { (destination.height, destination.width) };
                let reduced = Pixels { data: scaled.as_mut_ptr(), width, height, stride: width * 4 };
                ensure!(vImageScale_ARGB8888(&region, &reduced, std::ptr::null_mut(), 0) == 0, invalid());
                reduced
            } else {
                region
            };
            if layout.rotation_deg != 0 {
                let turn = 4 - (layout.rotation_deg / 90) as u8;
                ensure!(vImageRotate90_ARGB8888(&source, destination, turn, [0; 4].as_ptr(), 0) == 0, invalid());
            }
            if rgba {
                let input = if layout.rotation_deg == 0 { &source } else { destination };
                ensure!(vImagePermuteChannels_ARGB8888(input, destination, [2, 1, 0, 3].as_ptr(), 0) == 0, invalid());
            } else if layout.rotation_deg == 0 {
                ensure!(destination.width == source.width && destination.height == source.height, invalid());
                for row in 0..source.height {
                    std::ptr::copy_nonoverlapping(source.data.add(row * source.stride), destination.data.add(row * destination.stride), source.width * 4);
                }
            }
            Ok(())
        })
    }
}

fn rgba(sample: &Sample, header: &Mp4Header, max_width: u32) -> Result<(u32, u32, Vec<u8>)> {
    let width = if max_width == 0 { header.width } else { max_width.min(header.width) };
    let height = ((header.height as f64 * width as f64 / header.width as f64).round() as u32).max(1);
    let mut bytes = vec![0; (width * height * 4) as usize];
    let pixels = Pixels { data: bytes.as_mut_ptr(), width: width as usize, height: height as usize, stride: width as usize * 4 };
    let full = CropRect { x: 0, y: 0, width: header.width, height: header.height };
    picture(sample, header.layout, full, &pixels, true)?;
    Ok((width, height, bytes))
}

pub fn probe_mp4_header(path: &Path) -> Result<Mp4Header> {
    autoreleasepool(|_| Ok(Movie::open(path)?.header))
}

pub fn probe_mp4(path: &Path) -> Result<Mp4Info> {
    autoreleasepool(|_| {
        let movie = Movie::open(path)?;
        let header = &movie.header;
        let mut info = Mp4Info {
            width: header.layout.width,
            height: header.layout.height,
            duration_s: header.duration_s,
            video_frames: 0,
            audio_packets: 0,
            has_audio: header.has_audio,
            bytes: header.bytes,
        };
        let video = movie.video_reader(Time::at(0.0))?;
        while let Some(sample) = autoreleasepool(|_| video.next())? {
            sample.image()?;
            info.duration_s = info.duration_s.max(sample.pts().seconds() + sample.duration());
            info.video_frames += 1;
        }
        ensure!(info.video_frames > 0, invalid());
        if let Some(audio) = movie.audio_reader(0.0, header.duration_s)? {
            while let Some(sample) = autoreleasepool(|_| audio.next())? {
                info.duration_s = info.duration_s.max(sample.pts().seconds() + sample.duration());
                info.audio_packets += 1;
            }
        }
        Ok(info)
    })
}

pub fn extract_thumbnail(path: &Path, max_width: u32) -> Result<(u32, u32, Vec<u8>)> {
    autoreleasepool(|_| {
        let movie = Movie::open(path)?;
        let frame = |at| {
            autoreleasepool(|_| {
                let sample = movie.video_reader(Time::at(at))?.next()?.ok_or_else(invalid)?;
                rgba(&sample, &movie.header, max_width)
            })
        };
        let first = frame(0.0)?;
        let visible = |pixels: &[u8]| {
            let step = (pixels.len() / 4 / 2048).max(1);
            pixels.chunks_exact(4).step_by(step).filter(|p| p[..3].iter().any(|&v| v > 18)).take(8).count() >= 8
        };
        if !visible(&first.2) {
            let duration = movie.header.duration_s;
            for at in [0.35, 1.25, 3.0, 6.0, duration * 0.6] {
                if at > 0.0 && at < duration {
                    if let Ok(next) = frame(at) {
                        if visible(&next.2) {
                            return Ok(next);
                        }
                    }
                }
            }
        }
        Ok(first)
    })
}

pub fn frames_along(path: &Path, count: usize, max_width: u32, mut each: impl FnMut(usize, (u32, u32, Vec<u8>)) -> bool) -> Result<()> {
    let movie = autoreleasepool(|_| Movie::open(path))?;
    for i in 0..count {
        let at = movie.header.duration_s * (i as f64 + 0.5) / count as f64;
        let picture = autoreleasepool(|_| {
            let start = movie.frame_time(at, 0).unwrap_or(Time::at(0.0));
            let sample = movie.video_reader(start)?.next()?.ok_or_else(invalid)?;
            rgba(&sample, &movie.header, max_width)
        })?;
        if !each(i, picture) {
            break;
        }
    }
    Ok(())
}

pub(crate) fn index_recording(source: &Path, dest: &Path) -> Result<()> {
    autoreleasepool(|_| {
        let movie = Movie::open(source)?;
        remux::copy(&movie, dest, || Ok(()), |_| {})?;
        let saved = Movie::open(dest)?;
        ensure!(saved.header.duration_s > 0.0 && saved.header.duration_s + 0.25 >= movie.header.duration_s, invalid());
        saved.video_reader(Time::at(0.0))?.next()?.ok_or_else(invalid)?.image()?;
        Ok(())
    })
}

pub(crate) struct Reader {
    movie: Movie,
    video: TrackReader,
    audio: Option<TrackReader>,
    audio_start: f64,
}

impl Reader {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        autoreleasepool(|_| {
            let movie = Movie::open(path)?;
            let video = movie.video_reader(Time::at(0.0))?;
            Ok(Self { movie, video, audio: None, audio_start: 0.0 })
        })
    }
}

impl MediaBackend for Reader {
    fn info(&self) -> StreamInfo {
        let header = &self.movie.header;
        StreamInfo { width: header.width, height: header.height, fps: header.fps, duration_s: header.duration_s, has_audio: header.has_audio, notice: None }
    }

    fn read_video(&mut self) -> Result<Option<RawVideoFrame>> {
        autoreleasepool(|_| {
            let Some(sample) = self.video.next()? else { return Ok(None) };
            let (width, height, rgba) = rgba(&sample, &self.movie.header, 0)?;
            Ok(Some(RawVideoFrame { pts_s: sample.pts().seconds(), duration_s: sample.duration(), width, height, rgba }))
        })
    }

    fn read_audio(&mut self) -> Result<Option<RawAudioPacket>> {
        autoreleasepool(|_| {
            if self.audio.is_none() {
                self.audio = self.movie.audio_reader(self.audio_start, self.movie.header.duration_s)?;
            }
            let Some(reader) = &self.audio else { return Ok(None) };
            let Some(sample) = reader.next()? else { return Ok(None) };
            let samples = sample.pcm()?;
            Ok(Some(RawAudioPacket { pts_s: sample.pts().seconds(), duration_s: samples.len() as f64 / (2 * RATE) as f64, samples }))
        })
    }

    fn seek(&mut self, seconds: f64) -> Result<()> {
        autoreleasepool(|_| {
            let start = self.movie.frame_time(seconds, 0).unwrap_or(Time::at(0.0));
            self.video = self.movie.video_reader(start)?;
            self.reset_audio(start.seconds());
            Ok(())
        })
    }

    fn previous_time(&self, seconds: f64, delta: i32) -> Option<f64> {
        autoreleasepool(|_| self.movie.frame_time(seconds, delta).map(Time::seconds))
    }

    fn reset_audio(&mut self, seconds: f64) -> bool {
        self.audio = None;
        self.audio_start = seconds;
        true
    }
}
