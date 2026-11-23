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

/// A VRChat log's whole lines from byte `from`, at most `most` bytes of them, and how many bytes of the file they are.
/// The bytes, not the text's length: a byte that is not UTF-8 becomes three bytes of text, and the next read started
/// that much further, in the middle of a later line (C-6, CTL2-6). A line longer than `most` is passed over whole once it
/// has ended (before, an empty read advanced nothing and the same bytes were read again on every look, for good).
pub fn read_log_from(path: &Path, from: u64, most: u64) -> (String, u64) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return (String::new(), 0) };
    if file.seek(SeekFrom::Start(from)).is_err() {
        return (String::new(), 0);
    }
    let mut bytes = Vec::new();
    let _ = (&mut file).take(most).read_to_end(&mut bytes);
    if let Some(last) = bytes.iter().rposition(|b| *b == b'\n') {
        let end = last + 1;
        return (String::from_utf8_lossy(&bytes[..end]).into_owned(), end as u64);
    }
    if (bytes.len() as u64) < most {
        // The line is still being written: read again from here next time.
        return (String::new(), 0);
    }
    // One line longer than a read: its end is looked for, and the whole line passed over.
    let mut skipped = bytes.len() as u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) | Err(_) => return (String::new(), 0),
            Ok(n) => match buf[..n].iter().position(|b| *b == b'\n') {
                Some(i) => return (String::new(), skipped + i as u64 + 1),
                None => skipped += n as u64,
            },
        }
    }
}

/// A log's command line (`Launching with args: N` then N lines of `Arg: …`), once all of it is written.
pub fn complete_args(head: &str) -> Option<Vec<String>> {
    let mut lines = head.lines();
    let count: usize = lines.by_ref().find_map(|l| l.split_once("Launching with args: ").map(|(_, n)| n.trim().parse().ok()))??;
    let args: Vec<String> = lines.filter_map(|l| l.split_once(" Arg: ").map(|(_, a)| a.to_string())).take(count).collect();
    (args.len() == count).then_some(args)
}

/// Who a VRChat's log says is signed in: `Preforming post login checks for <name> (usr_…)` (sic, VRChat's spelling).
pub fn signed_in(text: &str) -> Option<(String, String)> {
    text.lines().rev().find_map(|l| {
        let rest = l.split_once("post login checks for ")?.1;
        let (name, id) = rest.rsplit_once(" (")?;
        let id = id.trim_end().strip_suffix(')')?;
        id.starts_with("usr_").then(|| (id.to_string(), name.to_string()))
    })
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

    #[test]
    fn the_log_says_who_signed_in_last() {
        let said = "x Preforming post login checks for A B (usr_1)\ny Preforming post login checks for blackorbit 552a (usr_f5ff7d6e-58a9-49e9-8c73-a142139d552a)\n";
        assert_eq!(signed_in(said), Some(("usr_f5ff7d6e-58a9-49e9-8c73-a142139d552a".into(), "blackorbit 552a".into())));
        assert_eq!(signed_in("nothing"), None);
    }

    /// C-6 / CTL2-6: the offset moves by the file's bytes (a byte that is not UTF-8 is one byte, not three of text), and a
    /// line longer than a read is passed over once it ended, the next one read.
    #[test]
    fn the_log_is_read_on_in_file_bytes_and_past_an_overlong_line() {
        let file = std::env::temp_dir().join(format!("orbiters-log-{}.txt", std::process::id()));
        let mut bytes = b"name \xE9t\xE9\nnext line\npartial".to_vec();
        std::fs::write(&file, &bytes).unwrap();
        let (text, consumed) = read_log_from(&file, 0, 1 << 20);
        assert_eq!(consumed, "name \u{e9}t\u{e9}\nnext line\n".len() as u64 - 2, "the bytes of the file, not of the text");
        assert!(text.ends_with("next line\n"));
        let (rest, more) = read_log_from(&file, consumed, 1 << 20);
        assert_eq!((rest.as_str(), more), ("", 0), "a line still being written waits");
        // A line longer than a read, then an ordinary one.
        bytes = vec![b'x'; 100];
        bytes.extend_from_slice(b"\nafter\n");
        std::fs::write(&file, &bytes).unwrap();
        let (skipped, past) = read_log_from(&file, 0, 16);
        assert_eq!((skipped.as_str(), past), ("", 101));
        assert_eq!(read_log_from(&file, past, 16), ("after\n".to_string(), 6));
        let _ = std::fs::remove_file(&file);
    }
}
