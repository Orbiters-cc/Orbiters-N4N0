use std::path::PathBuf;

/// Encoder configuration.
#[derive(Clone, Debug)]
pub struct EncoderConfig {
    pub path: PathBuf,
    pub out_width: u32,
    pub out_height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub with_audio: bool,
    pub fragmented: bool,
}

/// Summary returned when an encoder finishes cleanly.
#[derive(Clone, Debug)]
pub struct EncodeStats {
    pub path: PathBuf,
    pub video_frames: u64,
    pub audio_samples: u64,
    pub out_width: u32,
    pub out_height: u32,
    pub hardware_encoder: bool,
    pub fragmented: bool,
    /// Some fragments could not be given their start time (the file is kept as Media Foundation wrote it): a jump to a point
    /// in them may land off (REC-12).
    pub seek_degraded: bool,
}
