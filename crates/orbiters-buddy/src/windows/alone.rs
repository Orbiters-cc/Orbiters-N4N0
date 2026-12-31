//! When it leaves the person's windows and icons alone whatever it was told: somebody may be in a call, record or show the screen, or
//! nobody is there to see it. What Windows does not tell counts as yes.
use super::desk::{Call, Desk, Full, may, present, tops, wide};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};

/// Programs that record, stream or show the screen: while one of them is there at all, so may that be.
const SHOWS: &[&str] = &[
    "obs64", "obs32", "streamlabs obs", "streamlabs desktop", "xsplit.core", "xsplit.broadcaster", "xsplit.xspltcam", "twitchstudio", "vmix64", "vmix", "wirecast", "prismlivestudio", "tiktok live studio",
    "cpthost", "bandicam", "bdcam", "camtasiastudio", "camrecorder", "camtasia", "action", "fraps", "screenrec", "loom", "teamviewer_desktop", "quickassist", "msra",
];
/// Programs with which one talks or shows the screen: something of theirs that stays over everything is a call, or what says that the
/// screen is shown. (A browser's picture in picture is one of those too: a film is watched, that is no better moment.)
const TALKS: &[&str] = &["discord", "discordptb", "discordcanary", "zoom", "ms-teams", "teams", "msteams", "slack", "skype", "webex", "webexmta", "atmgr", "telegram", "whatsapp", "signal", "chrome", "msedge", "firefox", "opera", "opera_gx", "brave", "vivaldi", "arc", "librewolf", "zen"];

/// A program by its file's name, small and without its ending.
fn plain(name: &str) -> String {
    let n = name.to_lowercase();
    n.strip_suffix(".exe").map_or(n.clone(), str::to_string)
}
/// Whether the screen may be shown or recorded, or somebody talks: `all` programs that run, and those with a window `over` all others.
fn shows(all: &[String], over: &[String]) -> bool {
    all.iter().any(|n| SHOWS.contains(&plain(n).as_str())) || over.iter().any(|n| TALKS.contains(&plain(n).as_str()))
}

/// Every program that runs, with its number.
fn programs() -> Option<Vec<(u32, String)>> {
    if !may(Call::Program) {
        return None;
    }
    let mut all = vec![];
    // SAFETY: a list Windows makes for whoever asks; nothing is opened.
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if s == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(s, &mut e);
        while more != 0 {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            all.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            more = Process32NextW(s, &mut e);
        }
        CloseHandle(s);
    }
    (!all.is_empty()).then_some(all)
}

const STORE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\";

/// From `start` to `stop` (0: until now) something had it: still, if that began since Windows did. (A program that fell over leaves no
/// end.)
fn has_it(start: u64, stop: u64, booted: u64) -> bool {
    start != 0 && stop == 0 && start >= booted
}
/// Whether a program has the microphone or the camera now, as Windows' own privacy page knows it; none where that is not to be read.
fn listens() -> Option<bool> {
    let booted = unsafe {
        let mut now = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        GetSystemTimeAsFileTime(&mut now);
        (u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime)).saturating_sub(GetTickCount64() * 10_000)
    };
    let mut any = false;
    for (what, needed) in [("microphone", true), ("webcam", false)] {
        let base = format!("{STORE}{what}");
        // (Those of the Store have a key each, all others are under one of them.)
        let (own, others) = (keys(&base), keys(&format!("{base}\\NonPackaged")));
        if needed && own.is_none() {
            return None;
        }
        let of = own.into_iter().flatten().map(|k| format!("{base}\\{k}")).chain(others.into_iter().flatten().map(|k| format!("{base}\\NonPackaged\\{k}")));
        for k in of {
            let time = |name: &str| {
                let (mut v, mut len) = (0u64, 8u32);
                let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(&k).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_QWORD, null_mut(), (&raw mut v).cast(), &mut len) };
                if ok == 0 { v } else { 0 }
            };
            any |= has_it(time("LastUsedTimeStart"), time("LastUsedTimeStop"), booted);
        }
    }
    Some(any)
}
fn keys(of: &str) -> Option<Vec<String>> {
    let mut all = vec![];
    // SAFETY: read only, and closed again.
    unsafe {
        let mut k = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide(of).as_ptr(), 0, KEY_READ, &mut k) != 0 {
            return None;
        }
        for n in 0.. {
            let (mut name, mut len) = ([0u16; 256], 256u32);
            if RegEnumKeyExW(k, n, name.as_mut_ptr(), &mut len, null(), null_mut(), null_mut(), null_mut()) != 0 {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        RegCloseKey(k);
    }
    Some(all)
}

/// Whether anything of the person's may be put elsewhere now.
pub fn lets(desk: &Desk) -> bool {
    if let Some(said) = desk.lets {
        return said;
    }
    if desk.full() != Full::No || !(desk.there || present()) || unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 || listens() != Some(false) {
        return false;
    }
    let Some(all) = programs() else { return false };
    let over: Vec<String> = tops().iter().filter_map(|id| all.iter().find(|a| a.0 == *id)).map(|a| a.1.clone()).collect();
    !shows(&all.into_iter().map(|a| a.1).collect::<Vec<_>>(), &over)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn a_call_or_a_shown_screen_is_known_by_its_programs() {
        let usual = names(&["explorer.exe", "Discord.exe", "chrome.exe", "Zoom.exe", "svchost.exe"]);
        assert!(!shows(&usual, &names(&["explorer.exe", "orbiters-desktop.exe"])));
        assert!(shows(&names(&["explorer.exe", "OBS64.exe"]), &[]));
        assert!(shows(&names(&["CptHost.exe"]), &[]));
        assert!(shows(&usual, &names(&["Chrome.exe"])), "what says that a tab shows the screen, or picture in picture");
        assert!(shows(&usual, &names(&["Discord.exe"])));
    }
    #[test]
    fn a_microphone_is_in_use_until_it_is_let_go_of() {
        assert!(has_it(500, 0, 100));
        assert!(!has_it(500, 700, 100));
        assert!(!has_it(0, 0, 100), "never used");
        assert!(!has_it(50, 0, 100), "a program fell over before Windows began again");
    }
    /// Where nothing may be asked (as in these tests), nothing is moved.
    #[test]
    fn what_cannot_be_told_counts_as_a_call() {
        assert!(programs().is_none());
        assert!(!lets(&Desk::default()));
    }
}
