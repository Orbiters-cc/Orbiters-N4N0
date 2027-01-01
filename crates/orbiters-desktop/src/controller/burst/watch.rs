//! Who is there, asked while a picture of people is taken: `orbiters-reconstruct --watch-faces` reads the recording's keyframes as
//! they are written and says where the faces are, a line a frame (its own process: the app itself carries no detector).

use super::around::Look;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// The reader of one picture's frames: it ends with this.
pub(super) struct Watch {
    child: std::process::Child,
    /// The frame the recording started on comes first.
    looks: Receiver<Look>,
    begun: Instant,
    /// Frames read so far, and faces in them.
    pub frames: usize,
    pub faces: usize,
}

/// How long the picture waits for its first frame to be read, from the recording's start: the people in it are waiting too. It is read
/// while the camera settles and makes its opening turn, so nobody waits for the first second and a half of this.
const FIRST_FRAME: Duration = Duration::from_millis(1700);

impl Watch {
    /// `None` when the worker does not start: the picture goes around whom depth and the avatar's hips tell of.
    pub fn start(session: &Path) -> Option<Self> {
        let mut command = std::process::Command::new(crate::worker::sibling_exe("orbiters-reconstruct"));
        // It leaves when its standard input closes.
        command.arg("--watch-faces").arg(session).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(crate::children::CONSOLE_WORKER);
        }
        let mut child = crate::children::start_within(&mut command, "face finder", crate::children::Tie::Job, FIRST_FRAME / 4).ok()?; // i18n: not shown (a process's role, in the log)
        let out = child.stdout.take()?;
        let (tell, looks) = channel();
        std::thread::Builder::new()
            .name("face-finder".into())
            .spawn(move || {
                for line in crate::worker::records(out, "face finder") { // i18n: not shown (the log)
                    if serde_json::from_str(&line).is_ok_and(|look| tell.send(look).is_err()) {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Self { child, looks, begun: Instant::now(), frames: 0, faces: 0 })
    }

    /// The frame the recording started on, once read.
    pub fn first(&mut self) -> Option<Look> {
        let look = self.looks.recv_timeout(FIRST_FRAME.saturating_sub(self.begun.elapsed())).ok()?;
        Some(self.count(look))
    }

    /// The frames read since the last call.
    pub fn since(&mut self) -> Vec<Look> {
        let looks: Vec<Look> = self.looks.try_iter().collect();
        looks.into_iter().map(|look| self.count(look)).collect()
    }

    fn count(&mut self, look: Look) -> Look {
        self.frames += 1;
        self.faces += look.boxes.len();
        look
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
