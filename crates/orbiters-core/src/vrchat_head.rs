//! What a VRChat's own log says of its start and of who runs it: its command line (`--profile`, `--osc`), the account signed
//! in, its OSCQuery service. Read from the log's text alone: no process is opened. With several VRChats on one computer,
//! this is how each is known by its own evidence.

use std::path::Path;

/// Where a VRChat beside another (a profile of its own) takes OSC: profile N gets `9000 + 10 N` in and the next port out,
/// away from VRChat's own 9000/9001 and from what OSC apps usually take (9002 to 9005).
pub const PORT_BASE: u16 = 9000;

/// VRChat's own OSC input port, which a VRChat started without `--osc` takes.
pub const VRCHAT_OSC_IN: u16 = 9000;

/// The OSC ports, in and out, of a VRChat started beside another on `profile`; profile 0 has VRChat's own.
pub fn ports_of(profile: u32) -> Option<(u16, u16)> {
    if profile == 0 {
        return None;
    }
    let into = PORT_BASE.checked_add(u16::try_from(profile).ok()?.checked_mul(10)?)?;
    Some((into, into.checked_add(1)?))
}

/// The `--osc` argument of a VRChat taking input at `osc_in` and sending to `osc_out`.
pub fn osc_arg(osc_in: u16, osc_out: u16) -> String {
    format!("--osc={osc_in}:127.0.0.1:{osc_out}")
}

pub fn read_head(path: &Path, most: usize) -> String {
    use std::io::Read;
    let mut bytes = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(most as u64).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A log's command line (`Launching with args: N` then N lines of `Arg: …`), once all of it is written.
pub fn complete_args(head: &str) -> Option<Vec<String>> {
    let mut lines = head.lines();
    let count: usize = lines.by_ref().find_map(|l| l.split_once("Launching with args: ").map(|(_, n)| n.trim().parse().ok()))??;
    let args: Vec<String> = lines.filter_map(|l| l.split_once(" Arg: ").map(|(_, a)| a.to_string())).take(count).collect();
    (args.len() == count).then_some(args)
}

/// Whether a VRChat log is of a VRChat that has quit: its last lines say so (`VRCApplication: HandleApplicationQuit`).
/// Windows dates a log at its process's end, so a log written to a minute ago can be of a VRChat that is gone.
pub fn log_says_quit(tail: &str) -> bool {
    tail.contains("HandleApplicationQuit")
}

/// The end of a file, at most `most` bytes.
pub fn read_tail(path: &Path, most: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return String::new() };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(len.saturating_sub(most)));
    let mut bytes = Vec::new();
    let _ = file.take(most).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The OSCQuery port a VRChat's log says it advertises.
pub fn query_port(text: &str) -> Option<u16> {
    text.lines().find_map(|l| l.split_once("of type OSCQuery on ").and_then(|(_, p)| p.trim().parse().ok()))
}

/// Whether a VRChat's command line (its log's `Arg:` lines) is a start beside others on `profile` with that profile's own
/// OSC ports `osc` ([`ports_of`]): marks no person's start has. Never one of the default profile or without these ports.
pub fn started_for(args: &[String], profile: u32, osc: (u16, u16)) -> bool {
    profile != 0 && ports_of(profile) == Some(osc) && args.iter().any(|a| *a == format!("--profile={profile}")) && args.iter().any(|a| *a == osc_arg(osc.0, osc.1))
}

/// The log VRChat began after `since` whose own argument list holds `link`: this start's, and no other VRChat's.
pub fn log_of_launch(dir: &std::path::Path, since: std::time::SystemTime, link: &str) -> Option<(std::path::PathBuf, Vec<String>)> {
    let mut logs: Vec<(std::time::SystemTime, std::path::PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("output_log_"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(modified, _)| *modified + std::time::Duration::from_secs(2) >= since)
        .collect();
    logs.sort();
    logs.into_iter().rev().find_map(|(_, path)| {
        let args = complete_args(&read_head(&path, 256 * 1024))?;
        args.iter().any(|a| a == link).then_some((path, args))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vrchat_beside_another_has_ports_of_its_own() {
        assert_eq!(ports_of(1), Some((9010, 9011)));
        assert_eq!(ports_of(2), Some((9020, 9021)));
        assert_eq!(ports_of(0), None, "the default profile has VRChat's own");
        assert_eq!(ports_of(7000), None);
        assert_eq!(osc_arg(9010, 9011), "--osc=9010:127.0.0.1:9011");
    }

    #[test]
    fn the_log_s_head_says_the_command_line_once_it_is_whole() {
        let head = [
            "2026.11.15 01:00:29 Debug      -  Launching with args: 3",
            r"2026.11.15 01:00:29 Debug      -  Arg: C:\VRChat\VRChat.exe",
            "2026.11.15 01:00:29 Debug      -  Arg: --profile=1",
            "2026.11.15 01:00:29 Debug      -  Arg: --osc=9010:127.0.0.1:9011",
            "2026.11.15 01:00:31 Debug      -  Advertising Service VRChat-Client-0D0E0D of type OSCQuery on 60102",
        ]
        .join("\n");
        let args = complete_args(&head).unwrap();
        assert_eq!(args[2], osc_arg(9010, 9011));
        assert_eq!(complete_args(&head[..120]), None, "not all written yet");
        assert_eq!(query_port(&head), Some(60102));
        assert!(started_for(&args, 1, (9010, 9011)));
        assert!(!started_for(&args, 2, (9020, 9021)), "another profile's");
        // A person's start of the default profile, whatever else it names, is never one beside others.
        let person = vec!["VRChat.exe".to_string(), "--profile=0".to_string(), osc_arg(9010, 9011)];
        assert!(!started_for(&person, 0, (9010, 9011)));
        assert!(!started_for(&["VRChat.exe".to_string(), "--profile=1".to_string()], 1, (9010, 9011)), "without its ports");
    }
}
