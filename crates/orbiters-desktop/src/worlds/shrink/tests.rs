use super::super::{decode_image_bounded, downscale_premultiplied};
use super::*;
use orbiters_core::bundle;
use std::io::Write as _;

/// What a screenshot's thumbnail was made by before: the whole picture, then the box filter over it.
fn whole_shot(bytes: &[u8], width: u32) -> Option<Small> {
    let (w, h, rgba) = decode_png(bytes).or_else(|| decode_image_bounded(bytes))?;
    Some(bundle::downscale(&rgba, w, h, width))
}

fn whole_layer(bytes: &[u8], width: u32) -> Option<Small> {
    let (w, h, rgba) = decode_png(bytes)?;
    Some(downscale_premultiplied(&rgba, w, h, width))
}

/// Pixels that differ from one another, of `n` bytes each.
fn noise(w: u32, h: u32, n: usize) -> Vec<u8> {
    let mut x = 0x9e37_79b9_u32;
    (0..w as usize * h as usize * n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 11) as u8
        })
        .collect()
}

fn png_of(w: u32, h: u32, color: png::ColorType, depth: png::BitDepth, data: &[u8], frames: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(color);
    e.set_depth(depth);
    if color == png::ColorType::Indexed {
        e.set_palette((0..=255u8).flat_map(|i| [i, 255 - i, i / 2]).collect::<Vec<u8>>());
        e.set_trns((0..=255u8).rev().collect::<Vec<u8>>());
    }
    if frames > 1 {
        e.set_animated(frames, 0).unwrap();
    }
    e.add_text_chunk("Description".into(), "a made-up picture".into()).unwrap();
    let mut w = e.write_header().unwrap();
    for _ in 0..frames {
        w.write_image_data(data).unwrap();
    }
    w.finish().unwrap();
    out
}

/// An interlaced RGB picture (the png crate writes none).
fn interlaced(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    for (x0, y0, dx, dy) in [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)] {
        if x0 >= w {
            continue;
        }
        for y in (y0..h).step_by(dy) {
            raw.push(0);
            for x in (x0..w).step_by(dx) {
                let i = (y * w + x) as usize * 3;
                raw.extend_from_slice(&rgb[i..i + 3]);
            }
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&raw).unwrap();
    let mut head = [w.to_be_bytes(), h.to_be_bytes()].concat();
    head.extend([8, 2, 0, 0, 1]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", head), (b"IDAT", z.finish().unwrap()), (b"IEND", Vec::new())] {
        out.extend((data.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(&data);
        out.extend_from_slice(kind);
        out.extend(data);
        out.extend(crc.sum().to_be_bytes());
    }
    out
}

struct Folder(std::path::PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("orbiters-shrink-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, bytes: &[u8]) -> std::path::PathBuf {
        let path = self.0.join("picture");
        std::fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_small_picture_is_byte_for_byte_that_of_the_whole_one() {
    use png::{BitDepth::*, ColorType::*};
    let folder = Folder::new("same");
    // Wider than the tile by a whole step and not, as wide, narrower, lower than one step, one pixel.
    for (w, h) in [(120, 90), (121, 95), (40, 33), (17, 9), (200, 2), (1, 1), (1, 70)] {
        for (color, depth, n) in [(Rgb, Eight, 3), (Rgba, Eight, 4), (Grayscale, Eight, 1), (GrayscaleAlpha, Eight, 2), (Indexed, Eight, 1), (Rgb, Sixteen, 6), (Rgba, Sixteen, 8)] {
            let bytes = png_of(w, h, color, depth, &noise(w, h, n), 1);
            let path = folder.file(&bytes);
            for width in [40, 1] {
                let what = format!("{w}x{h} {color:?} {depth:?} at {width}");
                assert_eq!(png_rows(&path, width, false), whole_shot(&bytes, width), "{what}");
                assert_eq!(png_rows(&path, width, true), whole_layer(&bytes, width), "{what}, its layer");
                assert_eq!(shot(&path, width), whole_shot(&bytes, width), "{what}");
                assert_eq!(layer(&path, width), whole_layer(&bytes, width), "{what}, its layer");
            }
        }
    }
}

#[test]
fn what_has_no_rows_to_read_is_made_small_as_before() {
    let folder = Folder::new("whole");
    let (w, h) = (121, 95);
    let rgb = noise(w, h, 3);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode(&rgb, w, h, image::ExtendedColorType::Rgb8).unwrap();
    let mut gray = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut gray).encode(&noise(w, h, 1), w, h, image::ExtendedColorType::L8).unwrap();
    let adam = interlaced(w, h, &rgb);
    assert_eq!(whole_shot(&adam, 40), Some(shrunk(w, h, rgb.as_chunks::<3>().0, 40, false)), "the interlaced picture is one");
    let animated = png_of(w, h, png::ColorType::Rgb, png::BitDepth::Eight, &rgb, 2);
    for (what, bytes) in [("jpeg", jpeg), ("gray jpeg", gray), ("interlaced", adam), ("animated", animated), ("no picture", b"words".to_vec()), ("empty", Vec::new())] {
        let path = folder.file(&bytes);
        assert_eq!(png_rows(&path, 40, false), None, "{what}");
        assert_eq!(shot(&path, 40), whole_shot(&bytes, 40), "{what}");
        assert_eq!(layer(&path, 40), whole_layer(&bytes, 40), "{what}, its layer");
    }
    assert_eq!(shot(&folder.0.join("gone"), 40), None);
}

/// A picture still being written, or cut short by a full disk, at every length: shown when it was before, and the same.
#[test]
fn a_picture_cut_short_gives_what_it_gave() {
    let folder = Folder::new("cut");
    let (w, h) = (48, 37);
    let bytes = png_of(w, h, png::ColorType::Rgb, png::BitDepth::Eight, &noise(w, h, 3), 1);
    for len in (0..bytes.len()).filter(|n| n % 61 == 0 || *n + 40 > bytes.len()) {
        let path = folder.file(&bytes[..len]);
        assert_eq!(shot(&path, 20), whole_shot(&bytes[..len], 20), "{len} of {}", bytes.len());
        assert_eq!(layer(&path, 20), whole_layer(&bytes[..len], 20), "{len} of {}", bytes.len());
    }
    // One byte of its pixels wrong.
    let mut wrong = bytes.clone();
    wrong[bytes.len() / 2] ^= 0x40;
    assert_eq!(shot(&folder.file(&wrong), 20), whole_shot(&wrong, 20));
}

#[test]
fn whole_pictures_wait_for_room_in_the_order_they_asked() {
    let room = Room::new(100);
    let (one, two) = (room.take(60), room.take(40));
    let order = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        // Larger than all of it, then small ones that would fit before it: they wait behind it.
        for (n, bytes) in [(0, 500), (1, 10), (2, 10)] {
            let (room, order) = (&room, &order);
            s.spawn(move || {
                let _part = room.take(bytes);
                order.locked().push(n);
            });
            while room.state.locked().asked < n + 3 {
                std::thread::yield_now();
            }
        }
        drop(one);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(order.locked().is_empty(), "the large one needs all of it");
        drop(two);
    });
    let order = order.into_inner().unwrap();
    assert_eq!(order[0], 0);
    assert_eq!(order.len(), 3);
    assert_eq!(room.state.locked().bytes, 0);
}
