//! AVFoundation can copy a precise presentation range (including between sync
//! samples) and flatten a fragmented recording without decoding the movie.
use super::{av::*, Movie};
use anyhow::{ensure, Result};
use block2::RcBlock;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use std::path::Path;
use std::time::{Duration, Instant};

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVAssetExportPresetPassthrough: &'static NSString;
    static AVFileTypeMPEG4: &'static NSString;
}

pub(super) fn copy(movie: &Movie, path: &Path, range: Option<Range>, check: impl Fn() -> Result<()>, mut progress: impl FnMut(f32)) -> Result<()> {
    let output = url(path)?;
    let (sender, receiver) = std::sync::mpsc::channel();
    let completion = RcBlock::new(move || {
        let _ = sender.send(());
    });
    unsafe {
        let session: Option<Object> =
            msg_send![class!(AVAssetExportSession), exportSessionWithAsset: &*movie.asset, presetName: AVAssetExportPresetPassthrough];
        let session = session.ok_or_else(invalid)?;
        let () = msg_send![&session, setOutputURL: &*output];
        let () = msg_send![&session, setOutputFileType: AVFileTypeMPEG4];
        let () = msg_send![&session, setShouldOptimizeForNetworkUse: true];
        if let Some(range) = range {
            let () = msg_send![&session, setTimeRange: range];
        }
        let () = msg_send![&session, exportAsynchronouslyWithCompletionHandler: &*completion];
        let mut last = (0.0, Instant::now());
        while receiver.recv_timeout(Duration::from_millis(50)).is_err() {
            let done: f32 = msg_send![&session, progress];
            if done > last.0 {
                last = (done, Instant::now());
                progress(done.min(0.99));
            }
            if let Err(e) = check() {
                let () = msg_send![&session, cancelExport];
                return Err(e);
            }
            if last.1.elapsed() > Duration::from_secs(120) {
                let () = msg_send![&session, cancelExport];
                return Err(failure(&session));
            }
        }
        let status: isize = msg_send![&session, status];
        ensure!(status == 3, failure(&session)); // AVAssetExportSessionStatusCompleted
    }
    check()?;
    let mp4 = crate::mp4_edit::inspect_compliance(path)?;
    ensure!(mp4.is_progressive_faststart() && (!movie.header.has_audio || mp4.has_audio_mp4a), invalid());
    Ok(())
}
