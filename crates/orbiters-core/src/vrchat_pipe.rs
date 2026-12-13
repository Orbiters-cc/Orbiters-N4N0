//! VRChat's link pipe: what its `launch.exe` hands a `vrchat://` link to when a VRChat runs. Only the first VRChat started on a
//! computer serves it, so the process serving it is asked before anything is written.

const PIPE: &str = r"\\.\pipe\VRChatURLLaunchPipe";

/// Connects: the connection, and the process serving it when Windows says.
pub fn connect() -> std::io::Result<(Pipe, Option<u32>)> {
    let file = std::fs::OpenOptions::new().read(true).write(true).open(PIPE)?;
    let server = pipe_server(&file);
    Ok((Pipe(file), server))
}

/// A connection to VRChat's link pipe.
pub struct Pipe(std::fs::File);

impl Pipe {
    /// Hands VRChat a `vrchat://` link, as its own `launch.exe` does for a running game.
    pub fn send(self, link: &str) -> std::io::Result<()> {
        use std::io::{Read, Write};
        let mut file = self.0;
        file.write_all(link.as_bytes())?;
        file.flush()?;
        // As launch.exe: VRChat may answer; the connection stays open a moment for it to read, then goes.
        if let Ok(mut reader) = file.try_clone() {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new().name("vrchat-link-pipe".into()).spawn(move || {
                let mut answer = [0u8; 64];
                let _ = reader.read(&mut answer);
                let _ = tx.send(());
            });
            let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
        }
        Ok(())
    }
}

#[cfg(windows)]
fn pipe_server(file: &std::fs::File) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetNamedPipeServerProcessId(pipe: *mut core::ffi::c_void, pid: *mut u32) -> i32;
    }
    let mut pid = 0u32;
    // SAFETY: the handle is the open file's for the call; Windows writes one u32.
    let ok = unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid) };
    (ok != 0 && pid != 0).then_some(pid)
}

#[cfg(not(windows))]
fn pipe_server(_: &std::fs::File) -> Option<u32> {
    None
}
