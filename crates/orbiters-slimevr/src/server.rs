//! Finding, starting and ending the server.

use crate::{
    child::{Kept, TIME_TO_END},
    folder, link,
    wire::Stream,
    Event, Link,
};
use std::ffi::OsString;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Where every SlimeVR server listens for its window, whoever started it. It cannot be moved.
const WINDOW_PORT: u16 = 21110;
const SOCKET: &str = "SlimeVRRpc";

#[derive(Clone, Debug)]
pub struct Setup {
    /// `bin/java`, or `java.exe`: version 25.
    pub java: PathBuf,
    pub jar: PathBuf,
    /// Its own, for its settings, its logs and its socket: never the folder of a SlimeVR the person installed.
    pub folder: PathBuf,
    /// Where Wi-Fi trackers call: they know no other than [`Setup::PORT`].
    pub port: u16,
    /// Also looks for SlimeVR's USB receivers.
    pub receivers: bool,
}

impl Setup {
    pub const PORT: u16 = 6969;

    /// A socket's path has about a hundred bytes at most: a long user name may need the other place.
    fn socket_folder(&self) -> PathBuf {
        if self.folder.join(SOCKET).as_os_str().len() < 100 {
            self.folder.clone()
        } else {
            std::env::temp_dir().join("n4n0-slimevr")
        }
    }

    fn socket(&self) -> PathBuf {
        self.socket_folder().join(SOCKET)
    }
}

#[derive(Debug)]
pub enum NoStart {
    /// Another SlimeVR runs on this computer. It is the person's: nothing was started, changed or asked of it.
    AlreadyOpen,
    /// The program ended by itself, with what it said last.
    Ended {
        code: Option<i32>,
        said: String,
    },
    /// It runs, and did not answer in twenty seconds. It was ended.
    Silent,
    Io(std::io::Error),
}

impl From<std::io::Error> for NoStart {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Whether some SlimeVR server runs on this computer (ours too, while it does).
pub fn open_already() -> bool {
    TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, WINDOW_PORT)), Duration::from_millis(300)).is_ok()
}

/// The running server. It ends with this value, and with this program however that ends. [`Server::stop`] is the way that loses nothing.
pub struct Server {
    kept: Kept,
    /// Until it is spoken to.
    socket: Option<PathBuf>,
    changed: Changed,
}

/// When something was last asked of the server that it writes down.
pub(crate) type Changed = Arc<Mutex<Option<Instant>>>;

impl Server {
    /// Starts it and waits until it answers: one to three seconds on a Mac. Not for a thread that draws.
    pub fn start(setup: &Setup) -> Result<Self, NoStart> {
        let socket = setup.socket();
        // Ours from before, whose N4N0 was ended a moment ago: it is on its way out.
        let until = Instant::now() + Duration::from_secs(10);
        while Stream::connect(&socket).is_ok() {
            if Instant::now() > until {
                return Err(NoStart::AlreadyOpen);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if open_already() {
            return Err(NoStart::AlreadyOpen);
        }
        folder::prepare(setup)?;
        private(&setup.socket_folder())?;

        let said = setup.folder.join("said.txt");
        let errors = std::fs::File::create(&said)?;
        let mut kept = Kept::start(&setup.java, &arguments(setup), TIME_TO_END, |command| {
            let home = setup.folder.join("home");
            command.current_dir(&setup.folder).env("HOME", &home).env("AppData", &home).env("SLIMEVR_SOCKET_DIR", setup.socket_folder());
            // The person's own settings for Java or SlimeVR are for their programs.
            for name in ["JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS", "CLASSPATH", "SLIMEVR_DEBUG_CONTEXT"] {
                command.env_remove(name);
            }
            command.stdout(std::process::Stdio::null()).stderr(errors);
        })?;
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if Stream::connect(&socket).is_ok() {
                return Ok(Self { kept, socket: Some(socket), changed: Changed::default() });
            }
            if let Some(status) = kept.ended() {
                let text = std::fs::read(&said).unwrap_or_default();
                let said = String::from_utf8_lossy(&text[text.len().saturating_sub(600)..]).trim().to_string();
                return Err(NoStart::Ended { code: status.code(), said });
            }
            if Instant::now() > until {
                kept.end();
                return Err(NoStart::Silent);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    /// Speaks to it as the headset's driver. `clock` gives the steady time bodies are stamped with. `tell` is called on a thread of the
    /// link's, some 300 times a second while the person moves: it must be quick, and may write into the engine's block right there.
    ///
    /// Once for each server: it does not take the same headset and hands well a second time. When a link ends, start another server.
    pub fn connect(&mut self, clock: impl Fn() -> i64 + Send + 'static, tell: impl FnMut(Event) + Send + 'static) -> std::io::Result<Link> {
        let socket = self.socket.take().ok_or(std::io::ErrorKind::AlreadyExists)?;
        link::connect(Stream::connect(socket)?, self.changed.clone(), clock, tell)
    }

    /// False once it ended by itself: start another.
    pub fn runs(&mut self) -> bool {
        self.kept.ended().is_none()
    }

    /// Ends it and waits until it is gone and its ports are free: up to four seconds. It writes a change down up to two seconds later and
    /// forgets it when it is ended before, so the last change gets that time.
    pub fn stop(self) {
        const WRITTEN: Duration = Duration::from_millis(2300);
        let changed = *self.changed.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(left) = changed.and_then(|at| WRITTEN.checked_sub(at.elapsed())) {
            std::thread::sleep(left);
        }
        self.kept.end();
    }
}

fn arguments(setup: &Setup) -> Vec<OsString> {
    let mut temporary = OsString::from("-Djava.io.tmpdir=");
    temporary.push(setup.folder.join("tmp"));
    // The light way to run it: half the memory and a third less work than Java's own choice, and starting is no slower.
    let light = ["-XX:TieredStopAtLevel=1", "-Xmx160m", "-XX:+UseSerialGC"];
    let quiet = ["-Djava.awt.headless=true", "--enable-native-access=ALL-UNNAMED"];
    light.into_iter().chain(quiet).map(OsString::from).chain([temporary, "-jar".into(), setup.jar.clone().into_os_string()]).collect()
}

/// The folder, which nobody else on this computer may look into: whoever reaches the socket moves the person's body.
pub(crate) fn private(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    std::fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}
