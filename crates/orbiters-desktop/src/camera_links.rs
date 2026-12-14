//! The camera's Links button (batch 1215): on a press, one picture of VRChat's camera ([`crate::qr::one_picture`], the QR code
//! scanner's sender), its text read by live translation's reader ([`orbiters_translate::pipeline::Engine`], PP-OCR; its models
//! downloaded the first time, as Translation does), and the links in it ([`orbiters_n4n0_core::links`]). Nothing runs before
//! the press or stays after it: the reader is loaded for the one picture and dropped with it.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How long the camera has to send its picture.
pub const PICTURE_WAIT: Duration = Duration::from_secs(4);

/// What a read found: the lines of text read (top to bottom), for the links in them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub lines: Vec<String>,
}

/// The part read a second time at its own scale: the picture's middle, where the camera is aimed (small letters on a far sign
/// are too small for the reader at the whole picture's scale).
pub fn middle(width: u32, height: u32) -> [u32; 4] {
    [width / 4, height / 4, width / 2, height / 2]
}

/// The lines of a read in reading order: top to bottom by their middles, a line's parts left to right.
pub fn in_reading_order(mut lines: Vec<([f32; 2], String)>) -> Vec<String> {
    lines.sort_by(|a, b| {
        let (ay, by) = (a.0[1], b.0[1]);
        if (ay - by).abs() < 8.0 { a.0[0].total_cmp(&b.0[0]) } else { ay.total_cmp(&by) }
    });
    lines.into_iter().map(|(_, text)| text).collect()
}

/// Reads VRChat's camera once (`wanted`: Settings' Spout sender; empty: VRChat's): the reader downloaded first if it is not
/// here yet (`progress`: bytes done of all), stopped by `stop`.
pub fn read(wanted: &str, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Read, String> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use orbiters_i18n::tr;
        let (width, height, rgba) = crate::qr::one_picture(wanted, PICTURE_WAIT)?;
        if !orbiters_translate::models::missing().is_empty() {
            progress(0, orbiters_translate::models::missing_bytes());
            orbiters_translate::models::install(stop, progress).map_err(|e| tr!("The text reader could not be downloaded: {error}", error = e))?;
        }
        let mut engine = orbiters_translate::pipeline::Engine::load(2).map_err(|e| tr!("The text reader could not start: {error}", error = e))?;
        let picture = orbiters_translate::pipeline::rgba(width, height, &rgba);
        let (read, _) = engine.read_masked(picture, [0, 0], [0, 0, width, height], Some(middle(width, height)), &[]).map_err(|e| tr!("The text could not be read: {error}", error = e))?;
        Ok(Read { lines: in_reading_order(read.complete.into_iter().map(|l| (l.boxed.centre(), l.text)).collect()) })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (wanted, stop, progress);
        Err(orbiters_i18n::tr("Reading VRChat's camera needs Spout, on Windows").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_read_top_to_bottom_and_a_row_left_to_right() {
        let lines = vec![([400.0, 300.0], "c".to_string()), ([90.0, 103.0], "b".to_string()), ([10.0, 100.0], "a".to_string()), ([50.0, 500.0], "d".to_string())];
        assert_eq!(in_reading_order(lines), ["a", "b", "c", "d"]);
        assert_eq!(middle(1920, 1080), [480, 270, 960, 540]);
    }
}
