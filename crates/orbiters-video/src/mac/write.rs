use super::{av::*, picture, Movie};
use crate::edit::{choose_reencode_bitrate, compute_edit_crop, edited_base_name, EditCancelledError, VideoEditOptions, VideoEditResult};
use anyhow::{anyhow, ensure, Result};
use block2::RcBlock;
use objc2::rc::autoreleasepool;
use objc2::{class, msg_send, Encoding, RefEncode};
use objc2_foundation::{NSError, NSNumber, NSString};
use orbiters_core::video::CropRect;
use orbiters_i18n::tr;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVFileTypeMPEG4: &'static NSString;
    static AVVideoCodecKey: &'static NSString;
    static AVVideoCodecTypeH264: &'static NSString;
    static AVVideoWidthKey: &'static NSString;
    static AVVideoHeightKey: &'static NSString;
    static AVVideoCompressionPropertiesKey: &'static NSString;
    static AVVideoAverageBitRateKey: &'static NSString;
    static AVVideoAllowFrameReorderingKey: &'static NSString;
    static AVVideoMaxKeyFrameIntervalKey: &'static NSString;
    static AVEncoderBitRateKey: &'static NSString;
}

#[repr(C)]
struct Pool([u8; 0]);
unsafe impl RefEncode for Pool {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CVPixelBufferPool", &[]));
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    static kCVPixelBufferWidthKey: &'static NSString;
    static kCVPixelBufferHeightKey: &'static NSString;
    fn CVPixelBufferPoolCreatePixelBuffer(allocator: *const c_void, pool: *mut Pool, pixel: *mut Pixel) -> i32;
}

struct Writer {
    writer: Object,
    video: Object,
    audio: Option<Object>,
    adaptor: Object,
}

impl Drop for Writer {
    fn drop(&mut self) {
        unsafe {
            let status: isize = msg_send![&self.writer, status];
            if status == 1 {
                let () = msg_send![&self.writer, cancelWriting];
            }
        }
    }
}

impl Writer {
    fn new(path: &Path, file_type: &NSString, width: u32, height: u32, bitrate: u32, key_interval: u32, audio: bool) -> Result<Self> {
        let url = url(path)?;
        unsafe {
            let writer: Option<Object> = msg_send![class!(AVAssetWriter), assetWriterWithURL: &*url, fileType: file_type, error: null_mut::<*mut NSError>()];
            let writer = writer.ok_or_else(invalid)?;
            let () = msg_send![&writer, setMovieTimeScale: 60_000i32];
            let add = |media: &NSString, settings: &Settings| -> Result<Object> {
                let supported: bool = msg_send![&writer, canApplyOutputSettings: settings, forMediaType: media];
                ensure!(supported, failure(&writer));
                let input: Object = msg_send![class!(AVAssetWriterInput), assetWriterInputWithMediaType: media, outputSettings: settings];
                let allowed: bool = msg_send![&writer, canAddInput: &*input];
                ensure!(allowed, failure(&writer));
                let () = msg_send![&writer, addInput: &*input];
                Ok(input)
            };
            let compression = Settings::from_slices(
                &[AVVideoAverageBitRateKey, AVVideoAllowFrameReorderingKey, AVVideoMaxKeyFrameIntervalKey],
                &[&NSNumber::new_u32(bitrate), &NSNumber::new_bool(false), &NSNumber::new_u32(key_interval)],
            );
            let width = NSNumber::new_u32(width);
            let height = NSNumber::new_u32(height);
            let settings = Settings::from_slices(
                &[AVVideoCodecKey, AVVideoWidthKey, AVVideoHeightKey, AVVideoCompressionPropertiesKey],
                &[AVVideoCodecTypeH264, &width, &height, &compression],
            );
            let video = add(AVMediaTypeVideo, &settings)?;
            let () = msg_send![&video, setMediaTimeScale: 60_000i32];
            let attributes = Settings::from_slices(
                &[kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelBufferHeightKey],
                &[&NSNumber::new_u32(BGRA), &width, &height],
            );
            let adaptor: Object = msg_send![class!(AVAssetWriterInputPixelBufferAdaptor), assetWriterInputPixelBufferAdaptorWithAssetWriterInput: &*video, sourcePixelBufferAttributes: &*attributes];
            let audio = if audio {
                let settings = Settings::from_slices(
                    &[AVFormatIDKey, AVSampleRateKey, AVNumberOfChannelsKey, AVEncoderBitRateKey],
                    &[&NSNumber::new_u32(u32::from_be_bytes(*b"aac ")), &NSNumber::new_i32(RATE), &NSNumber::new_i32(2), &NSNumber::new_i32(192_000)],
                );
                Some(add(AVMediaTypeAudio, &settings)?)
            } else {
                None
            };
            Ok(Self { writer, video, audio, adaptor })
        }
    }

    fn start(&self, time: Time) -> Result<()> {
        unsafe {
            let started: bool = msg_send![&self.writer, startWriting];
            ensure!(started, failure(&self.writer));
            let () = msg_send![&self.writer, startSessionAtSourceTime: time];
        }
        Ok(())
    }

    fn ready(input: &Object) -> bool {
        unsafe { msg_send![input, isReadyForMoreMediaData] }
    }

    fn append(&self, pixel: Pixel, time: Time) -> Result<()> {
        let success: bool = unsafe { msg_send![&self.adaptor, appendPixelBuffer: pixel, withPresentationTime: time] };
        ensure!(success, failure(&self.writer));
        Ok(())
    }

    fn draw(&self, time: Time, draw: impl FnOnce(Pixels) -> Result<()>) -> Result<()> {
        struct OwnedPixel(Pixel);
        impl Drop for OwnedPixel {
            fn drop(&mut self) {
                unsafe {
                    CFRelease(self.0.cast());
                }
            }
        }
        unsafe {
            let pool: *mut Pool = msg_send![&self.adaptor, pixelBufferPool];
            let mut raw = null_mut();
            ensure!(!pool.is_null() && CVPixelBufferPoolCreatePixelBuffer(null(), pool, &mut raw) == 0, failure(&self.writer));
            let pixel = OwnedPixel(raw);
            with_pixels(pixel.0, true, draw)?;
            self.append(pixel.0, time)
        }
    }

    fn sound(&self, input: &Object, sample: &Sample) -> Result<()> {
        let success: bool = unsafe { msg_send![input, appendSampleBuffer: sample.0.as_ptr()] };
        ensure!(success, failure(&self.writer));
        Ok(())
    }

    fn finish(&self, end: Time, check: impl Fn() -> Result<()>) -> Result<()> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let completion = RcBlock::new(move || {
            let _ = sender.send(());
        });
        unsafe {
            let () = msg_send![&self.writer, endSessionAtSourceTime: end];
            let () = msg_send![&self.writer, finishWritingWithCompletionHandler: &*completion];
            let started = Instant::now();
            while receiver.recv_timeout(Duration::from_millis(50)).is_err() {
                check()?;
                ensure!(started.elapsed() < Duration::from_secs(60), failure(&self.writer));
            }
            let status: isize = msg_send![&self.writer, status];
            ensure!(status == 2, failure(&self.writer));
        }
        Ok(())
    }
}

pub(crate) fn export(source: &Path, options: VideoEditOptions, mut callback: impl FnMut(f32)) -> Result<VideoEditResult> {
    let mut high = 0f32;
    let mut progress = |value: f32| {
        high = high.max(value);
        callback(high);
    };
    let check = || {
        ensure!(!options.cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Acquire)), EditCancelledError);
        Ok(())
    };
    check()?;
    let dir = source.parent().ok_or_else(|| anyhow!("{}", tr("Could not find the video's folder.")))?;
    crate::check_disk_space(dir)?;
    let mut movie = autoreleasepool(|_| Movie::open(source))?;
    if movie.header.duration_s <= 0.0 {
        movie.header.duration_s = crate::probe_mp4(source)?.duration_s;
    }
    check()?;
    let header = &movie.header;
    let start = options.start_s.clamp(0.0, header.duration_s);
    let end = options.end_s.unwrap_or(header.duration_s).clamp(0.0, header.duration_s);
    ensure!(end > start + 0.02, "{}", tr("Choose a trim range longer than a single frame."));
    let crop = compute_edit_crop(header.width, header.height, options.guide, options.crop_norm);
    let trimmed = start > 0.0 || end < header.duration_s;
    let base = edited_base_name(source, trimmed, crop.is_some());
    // AVAssetExportPresetPassthrough can hide discarded footage behind an
    // edit list. Encode only the selected samples whenever either end is cut.
    let copy = options.prefer_stream_copy && !trimmed && crop.is_none() && header.layout.rotation_deg == 0;
    let crop = crop.map(|value| value.0).unwrap_or(CropRect { x: 0, y: 0, width: header.width & !1, height: header.height & !1 });
    let (width, height) = (crop.width, crop.height);
    let fps = header.fps.round() as u32;
    let bitrate_bps = choose_reencode_bitrate(header.width, header.height, width, height, fps, options.quality, header.avg_bitrate_bps);
    let video = autoreleasepool(|_| movie.video_reader(movie.frame_time(start, 0).unwrap_or(Time::at(0.0))))?;
    let first = loop {
        check()?;
        let sample = autoreleasepool(|_| video.next())?.ok_or_else(invalid)?;
        if sample.pts().seconds() >= start {
            break sample;
        }
    };
    let actual = first.pts();
    ensure!(actual.seconds() < end, "{}", tr("No video frames found in the selected range."));
    let temp = tempfile::Builder::new().prefix(".orbiters-recording-").tempdir_in(dir)?;
    let partial = temp.path().join(".orbiters-recording-copy.mp4");
    if copy {
        let copied = temp.path().join("passthrough.mp4");
        let result = autoreleasepool(|_| -> Result<VideoEditResult> {
            let tracks = super::remux::copy(&movie, &copied, check, &mut progress)?;
            // The input itself may be an older edit. If its exported track
            // still carries hidden footage, decode the visible range instead.
            ensure!(tracks.video_mdhd_duration_s <= tracks.video_tkhd_duration_s, invalid());
            let saved = Movie::open(&copied)?;
            let info = &saved.header;
            ensure!((info.duration_s - header.duration_s).abs() < 0.001, invalid());
            let position = |time| -> Result<i64> {
                unsafe {
                    let cursor: Option<Object> = msg_send![&movie.video, makeSampleCursorWithPresentationTimeStamp: time];
                    let cursor = cursor.ok_or_else(invalid)?;
                    let steps: i64 = msg_send![&cursor, stepInPresentationOrderByCount: -i64::from(i32::MAX)];
                    Ok(-steps)
                }
            };
            let frames = position(Time::at(end - 0.0005))? - position(actual)? + 1;
            ensure!(frames > 0, invalid());
            progress(0.99);
            Ok(VideoEditResult {
                path: copied.clone(),
                stream_copied: true,
                smart_trimmed: false,
                duration_s: info.duration_s,
                width: info.width,
                height: info.height,
                frames: frames as u64,
                hardware_encoder: false,
                bitrate_bps: info.avg_bitrate_bps,
            })
        });
        check()?;
        if let Ok(result) = result {
            crate::voice::carry(source, &result.path, start, end);
            return publish(result, dir, &base, check, progress);
        }
        // A non-MP4 codec, unsupported container or inaccurate time range
        // still gets the existing sample-accurate encode.
        let _ = std::fs::remove_file(copied);
    }
    let audio = autoreleasepool(|_| movie.audio_reader(actual.seconds(), end))?;
    let writer = autoreleasepool(|_| Writer::new(&partial, unsafe { AVFileTypeMPEG4 }, width, height, bitrate_bps, 2 * fps, audio.is_some()))?;
    unsafe {
        let () = msg_send![&writer.writer, setShouldOptimizeForNetworkUse: true];
    }
    writer.start(actual)?;
    let mut frames = 0;
    let mut next = Some(first);
    let mut sound = audio.as_ref().map(|reader| autoreleasepool(|_| reader.next())).transpose()?.flatten();
    ensure!(audio.is_none() || sound.is_some(), invalid());
    let mut last = Instant::now();
    while next.is_some() || sound.is_some() {
        check()?;
        let video_ready = next.is_some() && Writer::ready(&writer.video);
        let audio_ready = sound.is_some() && writer.audio.as_ref().is_some_and(Writer::ready);
        if audio_ready && (!video_ready || sound.as_ref().unwrap().pts().seconds() < next.as_ref().unwrap().pts().seconds()) {
            let input = writer.audio.as_ref().unwrap();
            sound = autoreleasepool(|_| {
                writer.sound(input, sound.as_ref().unwrap())?;
                audio.as_ref().unwrap().next()
            })?;
            if sound.is_none() {
                unsafe {
                    let () = msg_send![input, markAsFinished];
                }
            }
        } else if video_ready {
            let sample = next.take().unwrap();
            let pts = sample.pts();
            next = autoreleasepool(|_| {
                let layout = header.layout;
                if layout.rotation_deg == 0 && layout.offset_x == 0 && layout.offset_y == 0 && (width, height) == (header.width, header.height) {
                    writer.append(sample.image()?, pts)?;
                } else {
                    writer.draw(pts, |pixels| picture(&sample, layout, crop, &pixels, false))?;
                }
                video.next()
            })?
            .filter(|sample| sample.pts().seconds() < end);
            frames += 1;
            if next.is_none() {
                unsafe {
                    let () = msg_send![&writer.video, markAsFinished];
                }
            }
            progress(((pts.seconds() - actual.seconds()) / (end - actual.seconds())) as f32);
        } else {
            let status: isize = unsafe { msg_send![&writer.writer, status] };
            ensure!(status == 1 && last.elapsed() < Duration::from_secs(30), failure(&writer.writer));
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        last = Instant::now();
    }
    check()?;
    writer.finish(Time::at(end), check)?;
    drop(writer);
    crate::voice::carry(source, &partial, actual.seconds(), end);
    let result = VideoEditResult {
        path: partial,
        stream_copied: false,
        smart_trimmed: false,
        duration_s: end - actual.seconds(),
        width,
        height,
        frames,
        hardware_encoder: false,
        bitrate_bps,
    };
    publish(result, dir, &base, check, progress)
}

fn publish(mut result: VideoEditResult, dir: &Path, base: &str, check: impl Fn() -> Result<()>, mut progress: impl FnMut(f32)) -> Result<VideoEditResult> {
    for number in 1u64.. {
        check()?;
        let name = if number == 1 { format!("{base}.mp4") } else { format!("{base} ({number}).mp4") };
        let path = dir.join(name);
        match orbiters_core::keystore::files::rename_new(&result.path, &path) {
            Ok(()) => {
                progress(1.0);
                result.path = path;
                return Ok(result);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    unreachable!()
}
