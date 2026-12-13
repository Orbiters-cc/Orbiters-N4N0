use anyhow::{anyhow, ensure, Result};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, Encode, Encoding, RefEncode};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL};
use orbiters_i18n::tr;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;

pub(super) type Object = Retained<AnyObject>;
pub(super) type Settings = NSDictionary<NSString, AnyObject>;
#[repr(C)]
pub(super) struct Buffer([u8; 0]);
unsafe impl RefEncode for Buffer {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
}
pub(super) type Pixel = *mut Buffer;
pub(super) const BGRA: u32 = u32::from_be_bytes(*b"BGRA");
pub(super) const RATE: i32 = 48_000;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Time {
    value: i64,
    scale: i32,
    flags: u32,
    epoch: i64,
}

unsafe impl Encode for Time {
    const ENCODING: Encoding = Encoding::Struct("?", &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING]);
}

impl Time {
    pub fn new(value: i64, scale: i32) -> Self {
        Self { value, scale, flags: 1, epoch: 0 }
    }

    pub fn at(seconds: f64) -> Self {
        Self::new((seconds * 1e9).round() as i64, 1_000_000_000)
    }

    pub fn seconds(self) -> f64 {
        if self.flags & 29 == 1 && self.scale > 0 {
            self.value as f64 / self.scale as f64
        } else {
            0.0
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Range {
    pub start: Time,
    pub duration: Time,
}

unsafe impl Encode for Range {
    const ENCODING: Encoding = Encoding::Struct("?", &[Time::ENCODING, Time::ENCODING]);
}

#[repr(C)]
pub(super) struct SampleRef([u8; 0]);

unsafe impl RefEncode for SampleRef {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("opaqueCMSampleBuffer", &[]));
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    pub static AVURLAssetPreferPreciseDurationAndTimingKey: &'static NSString;
    pub static AVMediaTypeVideo: &'static NSString;
    pub static AVMediaTypeAudio: &'static NSString;
    pub static AVFormatIDKey: &'static NSString;
    pub static AVNumberOfChannelsKey: &'static NSString;
    pub static AVSampleRateKey: &'static NSString;
    static AVLinearPCMBitDepthKey: &'static NSString;
    static AVLinearPCMIsFloatKey: &'static NSString;
    static AVLinearPCMIsBigEndianKey: &'static NSString;
    static AVLinearPCMIsNonInterleaved: &'static NSString;
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    pub fn CMVideoFormatDescriptionGetCleanAperture(description: *const AnyObject, top_left: bool) -> CGRect;
    fn CMSampleBufferGetPresentationTimeStamp(sample: *mut SampleRef) -> Time;
    fn CMSampleBufferGetDuration(sample: *mut SampleRef) -> Time;
    fn CMSampleBufferGetImageBuffer(sample: *mut SampleRef) -> Pixel;
    fn CMSampleBufferGetDataBuffer(sample: *mut SampleRef) -> *mut c_void;
    fn CMBlockBufferGetDataLength(block: *mut c_void) -> usize;
    fn CMBlockBufferCopyDataBytes(block: *mut c_void, offset: usize, length: usize, dest: *mut c_void) -> i32;
    pub fn CFRelease(value: *const c_void);
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    pub static kCVPixelBufferPixelFormatTypeKey: &'static NSString;
    fn CVPixelBufferLockBaseAddress(buffer: Pixel, flags: usize) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: Pixel, flags: usize) -> i32;
    fn CVPixelBufferGetBaseAddress(buffer: Pixel) -> *mut u8;
    fn CVPixelBufferGetBytesPerRow(buffer: Pixel) -> usize;
    fn CVPixelBufferGetWidth(buffer: Pixel) -> usize;
    fn CVPixelBufferGetHeight(buffer: Pixel) -> usize;
    fn CVPixelBufferGetPixelFormatType(buffer: Pixel) -> u32;
}

pub(super) fn invalid() -> anyhow::Error {
    anyhow!("{}", tr("This video has no playable frames."))
}

pub(super) fn failure(object: &AnyObject) -> anyhow::Error {
    let error: Option<Retained<NSError>> = unsafe { msg_send![object, error] };
    error.map_or_else(invalid, |error| anyhow!("{}", error.localizedDescription()))
}

pub(super) fn url(path: &Path) -> Result<Retained<NSURL>> {
    NSURL::from_file_path(path).ok_or_else(invalid)
}

pub(super) fn video_settings() -> Retained<Settings> {
    unsafe { Settings::from_slices(&[kCVPixelBufferPixelFormatTypeKey], &[&NSNumber::new_u32(BGRA)]) }
}

pub(super) fn audio_settings() -> Retained<Settings> {
    unsafe {
        Settings::from_slices(
            &[
                AVFormatIDKey,
                AVSampleRateKey,
                AVNumberOfChannelsKey,
                AVLinearPCMBitDepthKey,
                AVLinearPCMIsFloatKey,
                AVLinearPCMIsBigEndianKey,
                AVLinearPCMIsNonInterleaved,
            ],
            &[
                &NSNumber::new_u32(u32::from_be_bytes(*b"lpcm")),
                &NSNumber::new_i32(RATE),
                &NSNumber::new_i32(2),
                &NSNumber::new_i32(32),
                &NSNumber::new_bool(true),
                &NSNumber::new_bool(false),
                &NSNumber::new_bool(false),
            ],
        )
    }
}

pub(super) struct TrackReader {
    reader: Object,
    output: Object,
}

impl TrackReader {
    pub fn new(asset: &AnyObject, track: &AnyObject, settings: &Settings, range: Option<Range>) -> Result<Self> {
        unsafe {
            let reader: Option<Object> = msg_send![class!(AVAssetReader), assetReaderWithAsset: asset, error: std::ptr::null_mut::<*mut NSError>()];
            let reader = reader.ok_or_else(invalid)?;
            let output: Object = msg_send![class!(AVAssetReaderTrackOutput), assetReaderTrackOutputWithTrack: track, outputSettings: settings];
            let () = msg_send![&output, setAlwaysCopiesSampleData: false];
            let allowed: bool = msg_send![&reader, canAddOutput: &*output];
            ensure!(allowed, invalid());
            let () = msg_send![&reader, addOutput: &*output];
            if let Some(range) = range {
                let () = msg_send![&reader, setTimeRange: range];
            }
            let started: bool = msg_send![&reader, startReading];
            ensure!(started, failure(&reader));
            Ok(Self { reader, output })
        }
    }

    pub fn next(&self) -> Result<Option<Sample>> {
        unsafe {
            let sample: *mut SampleRef = msg_send![&self.output, copyNextSampleBuffer];
            if let Some(pointer) = NonNull::new(sample) {
                return Ok(Some(Sample(pointer)));
            }
            let status: isize = msg_send![&self.reader, status];
            ensure!(status == 2, failure(&self.reader));
            Ok(None)
        }
    }
}

impl Drop for TrackReader {
    fn drop(&mut self) {
        unsafe {
            let () = msg_send![&self.reader, cancelReading];
        }
    }
}

pub(super) struct Sample(pub NonNull<SampleRef>);

impl Drop for Sample {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.0.as_ptr().cast());
        }
    }
}

impl Sample {
    pub fn pts(&self) -> Time {
        unsafe { CMSampleBufferGetPresentationTimeStamp(self.0.as_ptr()) }
    }

    pub fn duration(&self) -> f64 {
        unsafe { CMSampleBufferGetDuration(self.0.as_ptr()).seconds() }
    }

    pub fn image(&self) -> Result<Pixel> {
        let pixel = unsafe { CMSampleBufferGetImageBuffer(self.0.as_ptr()) };
        ensure!(!pixel.is_null(), invalid());
        Ok(pixel)
    }

    pub fn pcm(&self) -> Result<Vec<f32>> {
        unsafe {
            let block = CMSampleBufferGetDataBuffer(self.0.as_ptr());
            ensure!(!block.is_null(), invalid());
            let bytes = CMBlockBufferGetDataLength(block);
            ensure!(bytes > 0 && bytes % 8 == 0, invalid());
            let mut pcm = vec![0.0f32; bytes / 4];
            ensure!(CMBlockBufferCopyDataBytes(block, 0, bytes, pcm.as_mut_ptr().cast()) == 0, invalid());
            Ok(pcm)
        }
    }
}

#[repr(C)]
pub(super) struct Pixels {
    pub data: *mut u8,
    pub height: usize,
    pub width: usize,
    pub stride: usize,
}

pub(super) unsafe fn with_pixels<T>(pixel: Pixel, writing: bool, use_pixels: impl FnOnce(Pixels) -> Result<T>) -> Result<T> {
    struct Lock(Pixel, usize);
    impl Drop for Lock {
        fn drop(&mut self) {
            unsafe {
                CVPixelBufferUnlockBaseAddress(self.0, self.1);
            }
        }
    }
    let flags = usize::from(!writing);
    ensure!(CVPixelBufferGetPixelFormatType(pixel) == BGRA && CVPixelBufferLockBaseAddress(pixel, flags) == 0, invalid());
    let _lock = Lock(pixel, flags);
    let pixels = Pixels {
        data: CVPixelBufferGetBaseAddress(pixel),
        height: CVPixelBufferGetHeight(pixel),
        width: CVPixelBufferGetWidth(pixel),
        stride: CVPixelBufferGetBytesPerRow(pixel),
    };
    ensure!(!pixels.data.is_null() && pixels.stride >= pixels.width * 4, invalid());
    use_pixels(pixels)
}
