//! Starting VRChat on this computer, and where what starts it is: Steam, or the launcher VRChat registers for its links.
//! A process of its own is started and left alone: nothing of VRChat is opened. What the command line holds is
//! `vrchat_launch`'s.

use crate::vrchat_launch::STEAM_APP;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Why VRChat did not start. Its words are English (a caller that shows one to a person has its own).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    /// VRChat's own launcher is not registered on this computer.
    NoLauncher,
    /// Neither Steam nor VRChat's launcher is there.
    NotInstalled,
    /// The program was there and did not start.
    Spawn(String),
    /// VRChat is started this way on Windows only.
    NotHere,
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::NoLauncher => f.write_str("VRChat's launcher was not found on this computer."), // i18n: not shown (a caller that shows it has its own words)
            StartError::NotInstalled => f.write_str("Neither Steam nor VRChat's launcher was found on this computer."), // i18n: not shown (a caller that shows it has its own words)
            StartError::Spawn(e) => write!(f, "VRChat did not start: {e}"), // i18n: not shown (a caller that shows it has its own words)
            StartError::NotHere => f.write_str("VRChat is started this way on Windows."), // i18n: not shown (a caller that shows it has its own words)
        }
    }
}

impl std::error::Error for StartError {}

/// The program in a registered command line: `"C:\…\launch.exe" "%1" %*`.
pub fn launcher_of(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command.split(' ').next()?,
    };
    (!program.is_empty()).then(|| PathBuf::from(program))
}

/// `args` as VRChat's own launcher takes them beside a running VRChat: the link first (as its registered command does), then
/// the options, in their order.
pub fn beside_args(args: &[String]) -> Vec<String> {
    let (links, options): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| a.starts_with("vrchat://"));
    links.into_iter().chain(options).cloned().collect()
}

/// `args` as Steam passes them on: a game's start (`-applaunch`, which unlike a `steam://` link asks nothing), then them.
pub fn steam_args(args: &[String]) -> Vec<String> {
    ["-applaunch", STEAM_APP].into_iter().map(str::to_string).chain(args.iter().cloned()).collect()
}

/// Starts another VRChat beside those running: through VRChat's own `launch.exe` with `--profile` (measured 2026-11-15:
/// it then starts a process of its own every time, in 1.3 to 3.2 s, and never hands the link to a running VRChat).
/// Not Steam's `-applaunch`, which starts a game once. Never `VRChat.exe` itself: Easy Anti-Cheat starts from the
/// launcher.
pub fn start_beside(args: &[String]) -> Result<(), StartError> {
    if !cfg!(windows) {
        return Err(StartError::NotHere);
    }
    let launcher = vrchat_launcher().ok_or(StartError::NoLauncher)?;
    spawn(Command::new(launcher).args(beside_args(args)))
}

/// Starts VRChat the way a person does, so that its anti-cheat starts as ever: through Steam, else through the launcher
/// VRChat registers for its links. Never `VRChat.exe` itself.
pub fn start(args: &[String]) -> Result<(), StartError> {
    if !cfg!(windows) {
        return Err(StartError::NotHere);
    }
    if let Some(steam) = steam_exe() {
        spawn(Command::new(steam).args(steam_args(args)))
    } else if let Some(launcher) = vrchat_launcher() {
        // As the registered link: the link first. (It took the last argument for the link, whatever it was: a start
        // without one began with its last option, `-screen-fullscreen 0` lost its value.)
        spawn(Command::new(launcher).args(beside_args(args)))
    } else {
        Err(StartError::NotInstalled)
    }
}

fn spawn(command: &mut Command) -> Result<(), StartError> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop).map_err(|e| StartError::Spawn(e.to_string()))
}

pub use imp::{steam_app_runs, steam_exe, vrchat_launcher};

#[cfg(not(windows))]
mod imp {
    use std::path::PathBuf;

    pub fn steam_exe() -> Option<PathBuf> {
        None
    }
    pub fn vrchat_launcher() -> Option<PathBuf> {
        None
    }
    pub fn steam_app_runs(_app: u32) -> bool {
        false
    }
}

#[cfg(windows)]
mod imp {
    use std::path::PathBuf;
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};

    /// A text value of the registry.
    fn registry(root: HKEY, key: &str, value: Option<&str>) -> Option<String> {
        let mut buffer = [0u16; 1024];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        let value = value.map(HSTRING::from).unwrap_or_default();
        // SAFETY: the buffer and its size are passed; the names live for the call.
        let status = unsafe { RegGetValueW(root, &HSTRING::from(key), &value, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) };
        status.is_ok().then(|| String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]))
    }

    /// Where Steam is, as Steam writes it.
    pub fn steam_exe() -> Option<PathBuf> {
        registry(HKEY_CURRENT_USER, r"Software\Valve\Steam", Some("SteamExe")).map(PathBuf::from).filter(|p| p.is_file()) // i18n: not shown (a registry value name)
    }

    /// Whether Steam says its application `app` runs (it writes so for everything it started).
    pub fn steam_app_runs(app: u32) -> bool {
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let key = HSTRING::from(format!(r"Software\Valve\Steam\Apps\{app}"));
        // SAFETY: one DWORD and its size are passed; the names live for the call.
        let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &HSTRING::from("Running"), RRF_RT_REG_DWORD, None, Some(std::ptr::addr_of_mut!(value).cast()), Some(&mut size)) }; // i18n: not shown (a registry value name)
        status.is_ok() && value != 0
    }

    /// VRChat's own launcher, from the `vrchat://` link it registers.
    pub fn vrchat_launcher() -> Option<PathBuf> {
        let command = registry(HKEY_CLASSES_ROOT, r"VRChat\shell\open\command", None)?;
        super::launcher_of(&command).filter(|p| p.is_file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registered_launcher_is_read_from_its_command_line() {
        assert_eq!(
            launcher_of(r#""C:\Program Files (x86)\Steam\steamapps\common\VRChat\launch.exe" "%1" %*"#).unwrap(),
            PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\VRChat\launch.exe")
        );
        assert_eq!(launcher_of(r"C:\VRChat\launch.exe %1").unwrap(), PathBuf::from(r"C:\VRChat\launch.exe"));
        assert_eq!(launcher_of(""), None);
    }

    const W: &str = "wrld_00000000-0000-4000-8000-0000000000aa";

    /// Every kind of instance Home's Where, an invite or Go there hands over, each made of every character VRChat's ids have.
    fn every_kind() -> Vec<String> {
        [
            "77505~region(eu)",
            "53787~hidden(usr_00000000-0000-4000-8000-000000000001)~region(eu)",
            "48213~hidden(usr_00000000-0000-4000-8000-000000000001)~region(eu)~nonce(0a1b2c3d-0000-4000-8000-000000000000)",
            "1~friends(usr_00000000-0000-4000-8000-000000000001)~region(us)~nonce(x.y_z-1)",
            "19621~private(usr_00000000-0000-4000-8000-000000000001)~canRequestInvite~region(use)~nonce(0a1b2c3d-0000-4000-8000-000000000000)",
            "8~group(grp_00000000-0000-4000-8000-000000000001)~groupAccessType(plus)~canRequestInvite~region(jp)~ageGate",
            "MyRoom~private(usr_00000000-0000-4000-8000-000000000001)",
        ]
        .map(String::from)
        .to_vec()
    }

    /// The start of every kind of place, as Home makes it, put in the order each starter takes: Steam keeps it whole; VRChat's
    /// launcher has the link first and every other argument after it in its order, with or without a link (it took the last
    /// argument for the link: a start without one began with `0`, the value of `-screen-fullscreen`).
    #[test]
    fn each_starter_gets_every_argument_in_its_order() {
        use crate::vrchat_launch::{arguments_on, LaunchMode, LaunchSettings};
        let off = LaunchSettings { performance: false, ..Default::default() };
        let window = || ["-screen-width", "1280", "-screen-height", "720", "-screen-fullscreen", "0"].map(String::from).to_vec();
        for instance in every_kind() {
            let args = arguments_on(LaunchMode::Desktop, &off, window(), 2, Some((W, &instance)));
            let link = format!("vrchat://launch?ref=orbiters.cc&id={W}:{instance}");
            assert_eq!(args.last(), Some(&link), "{instance}");
            assert_eq!(steam_args(&args)[..2], ["-applaunch".to_string(), "438100".into()]);
            assert_eq!(steam_args(&args)[2..], args[..]);
            let mut expected = vec![link];
            expected.extend(args[..args.len() - 1].iter().cloned());
            assert_eq!(beside_args(&args), expected, "{instance}");
        }
        let plain = arguments_on(LaunchMode::Desktop, &off, window(), 2, None);
        assert_eq!(beside_args(&plain), plain, "nothing moves without a link");
        assert_eq!(plain.last().map(String::as_str), Some("--profile=2"));
    }
}
