//! Renders the notification sounds (batch 1201 C round 8) to WAV files, to listen to them and to compare them with Sound
//! Lab's own renders: `cargo run -p orbiters-sound --example notification_sounds -- <folder>`. The app computes the same
//! samples at start (`orbiters_sound::sounds`); these files are not shipped.

use orbiters_sound::sounds::{BOOP, GROUP_PHOTO, MESSAGE, OTHER, SENT, WANT_TO_PLAY};
use std::io::Write;

fn wav(path: &std::path::Path, sound: &orbiters_sound::Sound) -> std::io::Result<()> {
    let data: Vec<u8> = sound.frames.iter().flat_map(|f| f.iter()).flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()).collect();
    let mut f = std::fs::File::create(path)?;
    let rate = sound.rate;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data.len() as u32).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&(data.len() as u32).to_le_bytes())?;
    f.write_all(&data)
}

fn main() -> std::io::Result<()> {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "notification-sounds".into()));
    std::fs::create_dir_all(&out)?;
    for (name, n) in [
        ("sent-glide", SENT),
        ("message-clasp", MESSAGE),
        ("boop-wink", BOOP),
        ("other-notch-tuned", OTHER),
        ("group-photo-confetti", GROUP_PHOTO),
        ("want-to-play-stardust", WANT_TO_PLAY),
    ] {
        let s = n.render(48_000);
        let peak = s.frames.iter().flat_map(|f| f.iter()).fold(0f32, |m, v| m.max(v.abs()));
        let path = out.join(format!("{name}.wav"));
        wav(&path, &s)?;
        // The raw samples too (f32, interleaved), for an exact comparison.
        let raw: Vec<u8> = s.frames.iter().flat_map(|f| f.iter()).flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(out.join(format!("{name}.f32")), raw)?;
        let fingerprint = s.frames.iter().flat_map(|f| f.iter()).flat_map(|v| v.to_bits().to_le_bytes()).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        println!("{name}: {:.4} s, peak {:.3} ({:.1} dBFS), fingerprint {fingerprint}, {}", s.seconds(), peak, 20.0 * (peak as f64).log10(), path.display());
    }
    Ok(())
}
