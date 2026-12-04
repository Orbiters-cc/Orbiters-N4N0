//! The add-on as a program of its own: started from files that are held as they were verified, with two pipes of its own and nothing
//! else of the app's, and ended by the app.

use super::store::Held;
use orbiters_addon::package::documents::Mac;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// A program that was started: what it says, what it is told, and its end.
pub struct Running {
    pub from: Box<dyn Read + Send>,
    pub out: Box<dyn Write + Send>,
    pub program: Box<dyn Ends>,
}

pub trait Ends: Send {
    /// Whether it ended by itself.
    fn ended(&mut self) -> bool;
    fn end(&mut self);
}

/// What starts the add-on.
pub trait Starts: Send + Sync {
    fn start(&self, held: &Held) -> std::io::Result<Running>;
}

/// The verified program.
pub struct Verified;

impl Starts for Verified {
    fn start(&self, held: &Held) -> std::io::Result<Running> {
        start(&held.program, &held.folder)
    }
}

impl Ends for Child {
    fn ended(&mut self) -> bool {
        !matches!(self.try_wait(), Ok(None))
    }

    fn end(&mut self) {
        let _ = self.kill();
        let _ = self.wait();
    }
}

/// The variable that gives a sandboxed service's folder to its add-on.
pub const SANDBOX_ROOT: &str = "ORBITERS_SANDBOX_ROOT";

/// Starts `program`, its folder its own. Its standard input and output are the two pipes: made for it, inherited by it alone, named
/// nowhere, and closed here but for this end.
pub fn start(program: &Path, folder: &Path) -> std::io::Result<Running> {
    // (`Stdio::piped` is a pipe with a name on Windows.)
    let (its_in, out) = std::io::pipe()?;
    let (from, its_out) = std::io::pipe()?;
    let mut command = Command::new(program);
    command.current_dir(folder).stdin(its_in).stdout(its_out).stderr(Stdio::null());
    // A sandboxed service's add-on keeps its own files in the sandbox too (its journal, its maps): `ORBITERS_SANDBOX_ROOT`, the
    // folder whose `config`, `local`, `cache` and `documents` are this app's (`link_smoke::sandbox`).
    if let Some(root) = crate::children::sandboxed_service() {
        command.env(SANDBOX_ROOT, root);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn()?;
    // Its ends are its own from here: gone with it.
    drop(command);
    if !is(&child, program) {
        child.end();
        return Err(std::io::ErrorKind::Other.into());
    }
    Ok(Running { from: Box::new(from), out: Box::new(out), program: Box::new(child) })
}

/// Whether the process that came of it is the very file.
#[cfg(windows)]
fn is(child: &Child, program: &Path) -> bool {
    use std::os::windows::ffi::OsStringExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    let mut name = [0u16; 2048];
    let mut length = name.len() as u32;
    // SAFETY: the process handle is the child's, alive; the buffer and its length are ours.
    let named = unsafe { QueryFullProcessImageNameW(HANDLE(child.as_raw_handle() as _), PROCESS_NAME_WIN32, windows::core::PWSTR(name.as_mut_ptr()), &mut length) };
    let image = std::path::PathBuf::from(std::ffi::OsString::from_wide(&name[..length as usize]));
    let same = orbiters_projects::owned::id_of(&image).ok().zip(orbiters_projects::owned::id_of(program).ok());
    named.is_ok() && same.is_some_and(|(a, b)| a == b)
}

#[cfg(not(windows))]
fn is(_child: &Child, program: &Path) -> bool {
    program.is_file()
}

/// Whether macOS says the bundle is the one that was signed: its signature whole, strictly, with everything in it, by that team, meeting
/// its requirement, and notarized. Elsewhere nothing is asked.
#[cfg(target_os = "macos")]
pub fn signed(folder: &Path, mac: Option<&Mac>) -> bool {
    let Some(mac) = mac else { return false };
    let requirement = format!("={} and identifier \"{}\" and certificate leaf[subject.OU] = \"{}\" and notarized", mac.designated_requirement, mac.bundle_id, mac.team_id); // i18n: not shown (codesign reads it)
    let checked = Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict", "--verbose=1"]).arg(format!("-R{requirement}")).arg(folder.join(&mac.bundle)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    checked.is_ok_and(|status| status.success())
}

#[cfg(not(target_os = "macos"))]
pub fn signed(_folder: &Path, mac: Option<&Mac>) -> bool {
    mac.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of the system's, started as the add-on is: what it is told reaches it, what it says comes back, and the end of either is
    /// the end of both.
    #[test]
    fn a_program_has_its_two_pipes_and_ends_with_them() {
        let dir = std::env::temp_dir().join(format!("orbiters-addon-run-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = if cfg!(windows) { Path::new(&std::env::var("SystemRoot").unwrap()).join("System32").join("cmd.exe") } else { "/bin/sh".into() };
        let Running { mut from, mut out, program: mut ends } = start(&program, &dir).unwrap();
        assert!(!ends.ended());
        out.write_all(b"echo it is here\n").unwrap();
        // Its own end of what it says is held by nobody else: it ends with it.
        drop(out);
        let mut said = String::new();
        from.read_to_string(&mut said).unwrap();
        assert!(said.contains("it is here"), "{said}");
        let begun = std::time::Instant::now();
        while !ends.ended() {
            assert!(begun.elapsed() < std::time::Duration::from_secs(10), "it ends with what it is told");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // One that does not is made to.
        let mut other = start(&program, &dir).unwrap();
        assert!(!other.program.ended());
        other.program.end();
        assert!(other.program.ended());
        assert!(start(&dir.join("none.exe"), &dir).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
