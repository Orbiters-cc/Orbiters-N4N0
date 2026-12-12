//! Writes the app's icons from its artwork (`assets/app-icon.svg`, drawn by `orbiters_ui::n4n0_logo::icon`) into a folder:
//! `cargo run -p orbiters-ui --example n4n0_icon -- crates/orbiters-desktop/assets` writes `32x32.png` (the tray),
//! `128x128@2x.png` (the window, the setup and notifications: 256 pixels), `icon.ico` (the executables, the setup and their
//! shortcuts: every size Windows asks for, 16 to 256, each a PNG) and `AppIcon.icns` (the Mac application, 16 to 1024).
//! On a Mac also `menu-bar.png` (the mark alone, black on clear, which macOS colours for the menu bar: 22 points at two
//! pixels each, the mark two points in). Change the SVG, then run this again.

use std::path::PathBuf;

/// The sizes of the ICO: what Windows asks for at 100 to 250 % (small icons 16 to 40, large 32 to 64, Explorer up to 256).
const ICO_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
/// The ICNS entries: their type and side in pixels.
const ICNS: [(&[u8; 4], u32); 10] = [
    (b"icp4", 16),
    (b"icp5", 32),
    (b"icp6", 64),
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
    (b"ic10", 1024),
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic13", 256),
];

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from(std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("usage: n4n0_icon <folder>"))?);
    std::fs::create_dir_all(&dir)?;
    let png = |size: u32| -> anyhow::Result<Vec<u8>> { Ok(orbiters_ui::n4n0_logo::icon(size).encode_png()?) };
    std::fs::write(dir.join("32x32.png"), png(32)?)?;
    std::fs::write(dir.join("128x128@2x.png"), png(256)?)?;
    // An ICO of PNG images: its header, a directory entry per size, then the images.
    let images = ICO_SIZES.iter().map(|&s| png(s)).collect::<anyhow::Result<Vec<_>>>()?;
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(ICO_SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * ICO_SIZES.len() as u32;
    for (&size, image) in ICO_SIZES.iter().zip(&images) {
        // 256 is written as 0.
        let side = if size >= 256 { 0 } else { size as u8 };
        ico.extend_from_slice(&[side, side, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(image.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += image.len() as u32;
    }
    for image in &images {
        ico.extend_from_slice(image);
    }
    std::fs::write(dir.join("icon.ico"), ico)?;
    // An ICNS of PNG images: "icns" and the file's length, then each entry's type, length (its 8 bytes included) and PNG.
    let mut entries = Vec::new();
    for (kind, size) in ICNS {
        let image = png(size)?;
        entries.extend_from_slice(kind);
        entries.extend_from_slice(&(image.len() as u32 + 8).to_be_bytes());
        entries.extend_from_slice(&image);
    }
    let mut icns = b"icns".to_vec();
    icns.extend_from_slice(&(entries.len() as u32 + 8).to_be_bytes());
    icns.extend_from_slice(&entries);
    std::fs::write(dir.join("AppIcon.icns"), icns)?;
    println!("wrote 32x32.png, 128x128@2x.png, icon.ico and AppIcon.icns in {}", dir.display());
    #[cfg(target_os = "macos")]
    mac(&dir)?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn mac(dir: &std::path::Path) -> anyhow::Result<()> {
    let side = 44u32;
    let width = side - 8;
    let size = orbiters_ui::n4n0_logo::size_for_width(width as f32);
    let (w, h) = (size.x.round() as usize, size.y.round() as usize);
    let mark = orbiters_ui::n4n0_logo::rasterize(w as u32, h as u32, egui::Color32::BLACK);
    let mut rgba = vec![0u8; (side * side * 4) as usize];
    let (x0, y0) = ((side as usize - w) / 2, (side as usize - h) / 2);
    for y in 0..h {
        for x in 0..w {
            let at = ((y + y0) * side as usize + x + x0) * 4;
            rgba[at + 3] = mark.pixels[y * w + x].a();
        }
    }
    let file = std::fs::File::create(dir.join("menu-bar.png"))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), side, side);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&rgba)?;
    println!("wrote menu-bar.png in {}", dir.display());
    Ok(())
}
