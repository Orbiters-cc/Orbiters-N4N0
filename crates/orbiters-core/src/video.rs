//! Quick video recording settings and framing guide geometry, shared by the encoder, the camera overlay, Settings and
//! Photos & captures.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Only VRChat camera senders can supply a recording. Use the same choice for its guide.
pub fn camera_sender<'a>(names: impl Iterator<Item = &'a str>, preferred: &str) -> Option<&'a str> {
    names.filter(|s| s.strip_prefix("VRCSender").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
        .min_by_key(|s| (*s != preferred, *s != "VRCSender1", *s))
}

/// A framing guide drawn over VRChat's camera viewfinder (and optionally used to crop recorded videos).
/// Choices follow DaVinci Resolve's Social Media and Broadcast & Film aspect-ratio guides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramingGuide {
    #[default]
    None,
    /// Social media: square 1:1.
    Ratio1x1,
    /// Social media: portrait 4:5 (Instagram feed).
    Ratio4x5,
    /// Social media: vertical 9:16 (Reels, TikTok, Shorts).
    Ratio9x16,
    /// Social media: landscape 1.91:1.
    Ratio191x1,
    /// Social media: standard widescreen 16:9.
    Ratio16x9,
    /// Broadcast and film: 1.33 (4:3 Academy).
    Film133,
    /// Broadcast and film: 1.66 (European widescreen).
    Film166,
    /// Broadcast and film: 1.77 (HD 16:9).
    Film177,
    /// Broadcast and film: 1.85 (US cinema flat).
    Film185,
    /// Broadcast and film: 2.35 (CinemaScope).
    Film235,
}

impl FramingGuide {
    /// Social media presets, in order.
    pub const SOCIAL: [Self; 5] = [Self::Ratio1x1, Self::Ratio4x5, Self::Ratio9x16, Self::Ratio191x1, Self::Ratio16x9];
    /// Broadcast and film presets, in order.
    pub const FILM: [Self; 5] = [Self::Film133, Self::Film166, Self::Film177, Self::Film185, Self::Film235];
    /// Every choice, None first.
    pub const ALL: [Self; 11] = [
        Self::None,
        Self::Ratio1x1,
        Self::Ratio4x5,
        Self::Ratio9x16,
        Self::Ratio191x1,
        Self::Ratio16x9,
        Self::Film133,
        Self::Film166,
        Self::Film177,
        Self::Film185,
        Self::Film235,
    ];

    /// Target width / height ratio, or `None` when no guide is active.
    pub const fn aspect(self) -> Option<f32> {
        match self {
            Self::None => None,
            Self::Ratio1x1 => Some(1.0),
            Self::Ratio4x5 => Some(4.0 / 5.0),
            Self::Ratio9x16 => Some(9.0 / 16.0),
            Self::Ratio191x1 => Some(1.91),
            Self::Ratio16x9 => Some(16.0 / 9.0),
            Self::Film133 => Some(1.33),
            Self::Film166 => Some(1.66),
            Self::Film177 => Some(1.77),
            Self::Film185 => Some(1.85),
            Self::Film235 => Some(2.35),
        }
    }

    /// Short numeric label shown on the framing tile and picker cards (not language-dependent, except `None` which
    /// callers translate).
    pub const fn ratio_label(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Ratio1x1 => Some("1:1"),
            Self::Ratio4x5 => Some("4:5"),
            Self::Ratio9x16 => Some("9:16"),
            Self::Ratio191x1 => Some("1.91:1"),
            Self::Ratio16x9 => Some("16:9"),
            Self::Film133 => Some("1.33:1"),
            Self::Film166 => Some("1.66:1"),
            Self::Film177 => Some("1.77:1"),
            Self::Film185 => Some("1.85:1"),
            Self::Film235 => Some("2.35:1"),
        }
    }

    /// Whether a guide is active.
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Centred crop rectangle inside a source of real aspect ratio `source_aspect` (`width / height`), as normalised
    /// `[x0, y0, x1, y1]` in `0.0..=1.0`. Returns `[0.0, 0.0, 1.0, 1.0]` for [`FramingGuide::None`] or invalid input.
    pub fn normalized_crop(self, source_aspect: f32) -> [f32; 4] {
        let Some(target) = self.aspect() else {
            return [0.0, 0.0, 1.0, 1.0];
        };
        if !source_aspect.is_finite() || source_aspect <= 0.0 {
            return [0.0, 0.0, 1.0, 1.0];
        }
        if (target - source_aspect).abs() / source_aspect < 1e-4 {
            return [0.0, 0.0, 1.0, 1.0];
        }
        if target < source_aspect {
            let fx = (target / source_aspect).clamp(0.0, 1.0);
            let pad = (1.0 - fx) * 0.5;
            [pad, 0.0, 1.0 - pad, 1.0]
        } else {
            let fy = (source_aspect / target).clamp(0.0, 1.0);
            let pad = (1.0 - fy) * 0.5;
            [0.0, pad, 1.0, 1.0 - pad]
        }
    }

    /// Centred pixel crop rectangle `[x, y, width, height]` inside a `source_w x source_h` frame, with even width and
    /// height (at least 2) so H.264 / NV12 encoders accept it without padding.
    pub fn pixel_crop(self, source_w: u32, source_h: u32) -> CropRect {
        let sw = even_floor(source_w);
        let sh = even_floor(source_h);
        let Some(target) = self.aspect() else {
            return CropRect { x: 0, y: 0, width: sw, height: sh };
        };
        if sw < 2 || sh < 2 {
            return CropRect { x: 0, y: 0, width: sw.max(2), height: sh.max(2) };
        }
        let src_aspect = sw as f32 / sh as f32;
        let (cw, ch) = if target < src_aspect {
            let w = even_round((sh as f32 * target).round() as u32).clamp(2, sw);
            (w, sh)
        } else {
            let h = even_round((sw as f32 / target).round() as u32).clamp(2, sh);
            (sw, h)
        };
        // Even origin keeps chroma alignment clean for 4:2:0 / NV12 surfaces.
        let x = ((source_w.saturating_sub(cw)) / 2) & !1;
        let y = ((source_h.saturating_sub(ch)) / 2) & !1;
        CropRect { x, y, width: cw, height: ch }
    }
}

/// An integer pixel crop rectangle inside a source frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Output resolution cap for recorded videos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoResolution {
    Source,
    #[default]
    P1080,
    P720,
}

/// Maximum frame rate cap when [`VideoFps::Source`] records at the source's own delivery cadence.
pub const MAX_SOURCE_FPS: u32 = 120;

/// Target frame rate for recorded videos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFps {
    /// Follow the camera stream or window's delivered frame cadence (variable frame rate, capped at 120 fps).
    Source,
    Fps30,
    #[default]
    Fps60,
}

impl VideoFps {
    /// Nominal stream timebase rate (for Media Foundation container metadata; `Source` writes actual per-frame timestamps).
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Source => 60,
            Self::Fps30 => 30,
            Self::Fps60 => 60,
        }
    }

    pub const fn is_source(self) -> bool {
        matches!(self, Self::Source)
    }
}

/// Bitrate / quality preset for recorded videos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoQuality {
    Compact,
    #[default]
    Balanced,
    High,
}

/// User settings for quick video recording and camera framing guides.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    /// Folder where recorded `.mp4` videos are saved.
    pub dir: PathBuf,
    pub resolution: VideoResolution,
    pub fps: VideoFps,
    pub quality: VideoQuality,
    /// The microphone is recorded too, as a second sound track (on by default, batch 1246). Called `record_mic` before, when it was off by
    /// default: a settings file is written whole, so nearly every one says an off nobody chose, and that name is not read any more.
    pub microphone: bool,
    /// The person knows that it is: told before the first video that has their voice, or it was they who turned it. Kept beside the settings
    /// too ([`crate::settings::Settings::save_to`]).
    pub microphone_told: bool,
    /// Active framing guide drawn over VRChat's camera viewfinder.
    pub framing: FramingGuide,
    /// Crop recorded videos to the active framing guide (off by default: guide is preview-only).
    pub crop_to_guide: bool,
    /// First-person videos (what the player sees) keep N4N0's menus and panels in the picture (off by default: the game alone).
    pub first_person_menus: bool,
    /// A record button for first-person videos above the overlay's pages, beside its status pills (off by default).
    pub overlay_record_button: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            dir: crate::paths::default_videos_dir(),
            resolution: VideoResolution::default(),
            fps: VideoFps::default(),
            quality: VideoQuality::default(),
            microphone: true,
            microphone_told: false,
            framing: FramingGuide::None,
            crop_to_guide: false,
            first_person_menus: false,
            overlay_record_button: false,
        }
    }
}

/// Rounds `v` down to an even number (at least 2).
pub const fn even_floor(v: u32) -> u32 {
    let e = v & !1;
    if e < 2 { 2 } else { e }
}

/// Rounds `v` to the nearest even number (at least 2).
pub const fn even_round(v: u32) -> u32 {
    let e = (v + 1) & !1;
    if e < 2 { 2 } else { e }
}

/// Computes the source crop rectangle and final even output dimensions `(crop, out_w, out_h)` for a recording.
/// Never upscales past the cropped source; preserves orientation (portrait guides like `9:16` use portrait bounds so a
/// 4K 9:16 crop becomes 1080x1920 at 1080p, and a 1080p 9:16 crop stays a crisp 608x1080).
pub fn output_dimensions(source_w: u32, source_h: u32, resolution: VideoResolution, guide: FramingGuide, crop_to_guide: bool) -> (CropRect, u32, u32) {
    let crop = if crop_to_guide && guide.is_active() {
        guide.pixel_crop(source_w, source_h)
    } else {
        CropRect { x: 0, y: 0, width: even_floor(source_w), height: even_floor(source_h) }
    };
    let (cw, ch) = (crop.width, crop.height);
    let (max_long, max_short) = match resolution {
        VideoResolution::Source => return (crop, cw, ch),
        VideoResolution::P1080 => (1920u32, 1080u32),
        VideoResolution::P720 => (1280u32, 720u32),
    };
    let (max_w, max_h) = if cw >= ch { (max_long, max_short) } else { (max_short, max_long) };
    if cw <= max_w && ch <= max_h {
        return (crop, cw, ch);
    }
    let aspect = if crop_to_guide { guide.aspect().map(f64::from) } else { None }.unwrap_or(cw as f64 / ch as f64);
    let (out_w, out_h) = if (max_w as f64 / max_h as f64) <= aspect {
        let w = even_floor(max_w);
        let h = even_round((w as f64 / aspect).round() as u32).clamp(2, max_h);
        (w, h)
    } else {
        let h = even_floor(max_h);
        let w = even_round((h as f64 * aspect).round() as u32).clamp(2, max_w);
        (w, h)
    };
    (crop, out_w, out_h)
}

/// Target H.264 average bitrate (bits/s) for `out_w x out_h` at `fps` and `quality`.
pub fn target_bitrate_bps(out_w: u32, out_h: u32, fps: VideoFps, quality: VideoQuality) -> u32 {
    let base_1080p = match (quality, fps) {
        (VideoQuality::Compact, VideoFps::Fps30) => 4_000_000.0,
        (VideoQuality::Compact, VideoFps::Fps60) => 6_000_000.0,
        (VideoQuality::Compact, VideoFps::Source) => 8_000_000.0,
        (VideoQuality::Balanced, VideoFps::Fps30) => 8_000_000.0,
        (VideoQuality::Balanced, VideoFps::Fps60) => 12_000_000.0,
        (VideoQuality::Balanced, VideoFps::Source) => 16_000_000.0,
        (VideoQuality::High, VideoFps::Fps30) => 14_000_000.0,
        (VideoQuality::High, VideoFps::Fps60) => 20_000_000.0,
        (VideoQuality::High, VideoFps::Source) => 26_000_000.0,
    };
    let area_ratio = (out_w as f64 * out_h as f64) / (1920.0 * 1080.0);
    let scaled = base_1080p * area_ratio.max(0.05).powf(0.85);
    (scaled.round() as u32).clamp(1_500_000, 60_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_crop_is_centred_and_matches_every_guide_aspect() {
        for src_aspect in [16.0 / 9.0, 4.0 / 3.0, 21.0 / 9.0, 1.0, 9.0 / 16.0] {
            assert_eq!(FramingGuide::None.normalized_crop(src_aspect), [0.0, 0.0, 1.0, 1.0]);
            for guide in FramingGuide::SOCIAL.into_iter().chain(FramingGuide::FILM) {
                let [x0, y0, x1, y1] = guide.normalized_crop(src_aspect);
                assert!(x0 >= 0.0 && y0 >= 0.0 && x1 <= 1.0 && y1 <= 1.0, "{guide:?} @ {src_aspect}");
                assert!(x1 > x0 && y1 > y0, "{guide:?} @ {src_aspect}");
                // Centred horizontally and vertically.
                assert!(((x0 + x1) - 1.0).abs() < 1e-5, "{guide:?} not centred X");
                assert!(((y0 + y1) - 1.0).abs() < 1e-5, "{guide:?} not centred Y");
                // Actual crop aspect ratio in source space equals the guide's ratio.
                let cropped_aspect = ((x1 - x0) * src_aspect) / (y1 - y0);
                let target = guide.aspect().unwrap();
                assert!((cropped_aspect - target).abs() < 1e-3, "{guide:?} @ {src_aspect}: got {cropped_aspect}, want {target}");
                // At least one axis fills 100% of the source.
                assert!((x1 - x0 - 1.0).abs() < 1e-5 || (y1 - y0 - 1.0).abs() < 1e-5, "{guide:?} not tight");
            }
        }
    }

    #[test]
    fn pixel_crop_and_output_dimensions_are_always_even_and_in_bounds() {
        for (sw, sh) in [(1920, 1080), (2560, 1440), (3840, 2160), (1280, 720), (1440, 1080), (1921, 1081)] {
            for guide in FramingGuide::ALL {
                let crop = guide.pixel_crop(sw, sh);
                assert_eq!(crop.width % 2, 0, "{guide:?} {sw}x{sh}");
                assert_eq!(crop.height % 2, 0, "{guide:?} {sw}x{sh}");
                assert_eq!(crop.x % 2, 0);
                assert_eq!(crop.y % 2, 0);
                assert!(crop.x + crop.width <= sw && crop.y + crop.height <= sh, "{guide:?} {sw}x{sh}: {crop:?}");
                if let Some(target) = guide.aspect() {
                    let got = crop.width as f32 / crop.height as f32;
                    assert!((got - target).abs() < 0.02, "{guide:?} {sw}x{sh}: {crop:?} ratio {got} != {target}");
                }
                for res in [VideoResolution::Source, VideoResolution::P1080, VideoResolution::P720] {
                    for crop_on in [false, true] {
                        let (_, ow, oh) = output_dimensions(sw, sh, res, guide, crop_on);
                        assert_eq!(ow % 2, 0);
                        assert_eq!(oh % 2, 0);
                        assert!(ow >= 2 && oh >= 2);
                    }
                }
            }
        }
        // Specific social media vertical checks:
        let (crop, ow, oh) = output_dimensions(1920, 1080, VideoResolution::P1080, FramingGuide::Ratio9x16, true);
        assert_eq!((crop.width, crop.height, ow, oh), (608, 1080, 608, 1080));
        let (_, ow4k, oh4k) = output_dimensions(3840, 2160, VideoResolution::P1080, FramingGuide::Ratio9x16, true);
        assert_eq!((ow4k, oh4k), (1080, 1920));
        let (_, ow720, oh720) = output_dimensions(3840, 2160, VideoResolution::P720, FramingGuide::Ratio9x16, true);
        assert_eq!((ow720, oh720), (720, 1280));
        // When crop_to_guide is false, full 16:9 frame is recorded even if a guide is shown.
        let (crop_off, ow_off, oh_off) = output_dimensions(1920, 1080, VideoResolution::P1080, FramingGuide::Ratio9x16, false);
        assert_eq!((crop_off.x, crop_off.y, crop_off.width, crop_off.height, ow_off, oh_off), (0, 0, 1920, 1080, 1920, 1080));
    }

    #[test]
    fn video_settings_round_trip_and_bitrate_scales() {
        let s = VideoSettings::default();
        // On once for everybody, whatever an older version wrote; an off said since then stays.
        assert!(serde_json::from_str::<VideoSettings>(r#"{"record_mic":false}"#).unwrap().microphone);
        assert!(!serde_json::from_str::<VideoSettings>(r#"{"record_mic":true,"microphone":false}"#).unwrap().microphone);
        assert!(!s.crop_to_guide);
        assert_eq!(s.framing, FramingGuide::None);
        assert_eq!(s.resolution, VideoResolution::P1080);
        assert_eq!(s.fps, VideoFps::Fps60);
        assert_eq!(s.quality, VideoQuality::Balanced);
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<VideoSettings>(&json).unwrap(), s);

        let b_low = target_bitrate_bps(1280, 720, VideoFps::Fps30, VideoQuality::Compact);
        let b_mid = target_bitrate_bps(1920, 1080, VideoFps::Fps60, VideoQuality::Balanced);
        let b_high = target_bitrate_bps(1920, 1080, VideoFps::Fps60, VideoQuality::High);
        assert!(b_low < b_mid && b_mid < b_high, "{b_low} < {b_mid} < {b_high}");
    }
}
