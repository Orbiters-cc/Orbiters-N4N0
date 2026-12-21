#[cfg(target_os = "macos")]
mod checks;

fn main() {
    #[cfg(target_os = "macos")]
    objc2::rc::autoreleasepool(|_| {
        checks::paused_seek_sound_rate_and_visibility();
        checks::progressive_and_hls_play_from_loopback();
    });
}
