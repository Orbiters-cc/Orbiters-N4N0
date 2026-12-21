//! Orbiters' tiles are this app's own tiles (batch 1230, "server"): the server makes a photo's tile and an event's cover
//! at a smaller size with a port of the `image` crate's `thumbnail` (server `backend/src/services/pictureTiles.js`) and
//! sends it losslessly, so what is shown from it is the very picture this app makes from the whole file. These tests
//! hold the two sides to the same pixels: the server's test (`backend/test/pictureTiles.test.js`) asserts the same
//! hashes of the same inputs.

use sha2::{Digest, Sha256};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/server-tiles/");

/// The server test's noise: bytes of an LCG seeded by the size.
fn noise(width: u32, height: u32, channels: u32) -> Vec<u8> {
    let mut s: u32 = width.wrapping_mul(31).wrapping_add(height.wrapping_mul(7)).wrapping_add(channels);
    (0..width * height * channels)
        .map(|_| {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((s >> 16) & 0xff) as u8
        })
        .collect()
}

fn hash(image: &image::RgbaImage) -> String {
    Sha256::digest(image.as_raw()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The pixels as shown: a fully see-through pixel is transparent black (egui's `Color32::from_rgba_unmultiplied`),
/// whatever colour it carries (lossless WebP keeps none for them).
fn shown(mut image: image::RgbaImage) -> image::RgbaImage {
    for p in image.pixels_mut() {
        if p.0[3] == 0 {
            p.0 = [0; 4];
        }
    }
    image
}

/// What the window's texture is made of ([`egui::ColorImage::from_rgba_unmultiplied`], as `decode_fresh`).
fn texture(image: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw())
}

/// The app's tile of a picture: as `worlds::decode_fresh` makes a photo's (`thumbnail` into 560 x 1120, as RGBA).
fn app_tile(picture: &image::DynamicImage, width: u32, height: u32) -> image::RgbaImage {
    picture.thumbnail(width, height).to_rgba8()
}

#[test]
fn the_server_s_scaling_is_the_app_s_own_size_by_size() {
    // Picture, channels, box, the size the server fits it to, and the hash its test asserts.
    let cases: [(u32, u32, u32, u32, u32, u32, u32, &str); 10] = [
        (1000, 600, 3, 560, 1120, 560, 336, "8192d6251d6ff29b03e25c2c1a051376ff8e47a6a37d6e930fd106d30b84a8f3"),
        (2560, 1440, 3, 560, 1120, 560, 315, "6c30a17103caa419e51edb47c41ae4cb35d1f2110f37653fa5ae42d56574cccf"),
        (1440, 2560, 4, 560, 1120, 560, 996, "46b81d3a60066df1b224825ae27074224d0eea1a370794129771276f2c312832"),
        (1001, 333, 3, 560, 1120, 560, 186, "1f92b8aa3e71aa5b1eaf92a7f18bb0688f134cda194a765a637e260d1b5bf897"),
        (577, 1999, 3, 560, 1120, 323, 1120, "7fd73f3eb0fb4047b5e4a6de42e296b674861f23e04bb2ae097ef6b545f25051"),
        (1200, 675, 3, 600, 100_000, 600, 338, "35c07b09208f7dd2fbf6117a704bda4cc2bfb111ad4476b3094118b1c1c78c2b"),
        (1200, 600, 3, 300, 100_000, 300, 150, "d86903ad60c245ebd03bd680ba1152b3a9b8638c38c6c97dcc1ad7f128719f22"),
        (4000, 30, 3, 560, 1120, 560, 4, "4a21fec3c22fd91222ee0eb3c8f766f2c4eb5501656195f9821edfd10ebec2e5"),
        (561, 100, 4, 560, 1120, 560, 100, "9676e6dbf04ab73b2ff2ba99ece2412ad445d9280283da2cc1c08d1f2850a580"),
        (1919, 1081, 4, 560, 1120, 560, 315, "2a0964fd68ae6e33aa919a679cbc41dfebf69e8b0e990c72a66af19095881c26"),
    ];
    for (w, h, channels, bw, bh, tw, th, expected) in cases {
        let pixels = noise(w, h, channels);
        let picture = if channels == 3 {
            image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, pixels).unwrap())
        } else {
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, pixels).unwrap())
        };
        let tile = app_tile(&picture, bw, bh);
        assert_eq!((tile.width(), tile.height()), (tw, th), "{w}x{h} into {bw}x{bh}");
        assert_eq!(hash(&tile), expected, "{w}x{h}x{channels} into {bw}x{bh}");
    }
}

#[test]
fn a_photo_s_tile_from_the_server_is_the_tile_made_here() {
    // The photos as the server stores them (lossy WebP, one with see-through pixels): this app decodes them to the pixels
    // the server decodes them to, and its tile of them, as shown, hashes as the server's lossless tile does.
    for (name, expected) in [
        ("photo.webp", "5b70a8937daa2468e8918e9fc51ea791f57186878739f51d9dcfe9c6c2f59967"),
        ("see-through.webp", "90fb8a94d3db181328ae4321535b21a57d81a58deda0c9adb872ef05d174f531"),
    ] {
        let photo = image::load_from_memory(&std::fs::read(format!("{FIXTURES}{name}")).unwrap()).unwrap();
        assert_eq!(hash(&shown(app_tile(&photo, 560, 1120))), expected, "{name}");
    }
    // Tiles the server made (280 x 560 box, lossless WebP) become here the very texture this app makes of the photo:
    // taking this app's tile of a tile changes nothing.
    for (name, tile, expected) in [
        ("photo.webp", "photo-tile-280.webp", Some("10dca451d0e9adf74ef3a14169b71de6fc5366f25f3545a6099c22a575964a58")),
        ("see-through.webp", "see-through-tile-280.webp", None),
    ] {
        let photo = image::load_from_memory(&std::fs::read(format!("{FIXTURES}{name}")).unwrap()).unwrap();
        let served = image::load_from_memory(&std::fs::read(format!("{FIXTURES}{tile}")).unwrap()).unwrap();
        let made_here = app_tile(&photo, 280, 560);
        assert_eq!(texture(&app_tile(&served, 280, 560)), texture(&made_here), "{tile}");
        assert_eq!(shown(served.to_rgba8()), shown(made_here.clone()), "{tile}");
        if let Some(expected) = expected {
            assert_eq!(hash(&made_here), expected);
        }
    }
}
