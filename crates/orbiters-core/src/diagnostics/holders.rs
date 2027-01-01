//! Who holds the computer's memory when little of it is left to give, for the log and the report of a run that ends there (batch 1328: a
//! computer's 196 GB were given, and nothing in six reports said whether by the app). The app's own programs by their role, VRChat's as ever, and
//! of all others how many there are and what they hold together: no name of another program.
use crate::app_log::Plain;
use serde::{Deserialize, Serialize};
use std::fmt;

/// What little is: a tenth of the most Windows can give, and this at the least (MB).
const LITTLE_MB: u64 = 2048;
/// The app's programs said one by one; the rest of them together.
const ONE_BY_ONE: usize = 6;

/// All of it in MB a program holds for itself, in memory or the page file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Holders {
    /// The app's, by their role, the largest first.
    ours: Vec<(String, u64)>,
    vrchat: u64,
    others: u32,
    others_mb: u64,
    /// Given, and no program's own: Windows itself, its drivers, memory programs share.
    nobodys: u64,
}

fn is_little(left: u64, limit: u64) -> bool {
    left < (limit / 10).max(LITTLE_MB)
}

impl Holders {
    /// Of `programs` (number, file name, MB of its own), where `roles` are those of the app and this process is the service.
    fn among<'a>(programs: impl Iterator<Item = (u32, &'a str, u64)>, roles: &[(u32, &'static str)], given: u64) -> Self {
        let (mut out, mut all) = (Self::default(), 0);
        for (pid, name, mb) in programs {
            all += mb;
            let role = match roles.iter().find(|(p, _)| *p == pid) {
                _ if pid == std::process::id() => Some("the service"), // i18n: not shown (a report)
                Some((_, role)) => Some(*role),
                // One somebody else started: a setup, a second start, a copy elsewhere.
                None => name.get(..9).is_some_and(|n| n.eq_ignore_ascii_case("orbiters-")).then_some("another of the app's"), // i18n: not shown (a report)
            };
            if let Some(role) = role {
                out.ours.push((role.into(), mb));
            } else if name.eq_ignore_ascii_case("VRChat.exe") {
                out.vrchat += mb;
            } else {
                out.others += 1;
                out.others_mb += mb;
            }
        }
        out.ours.sort_by_key(|(_, mb)| std::cmp::Reverse(*mb));
        out.nobodys = given.saturating_sub(all);
        out
    }
}

impl fmt::Display for Holders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "held by the app's {} programs {} MB (", self.ours.len(), self.ours.iter().map(|(_, mb)| mb).sum::<u64>())?; // i18n: not shown (a report)
        for (i, (role, mb)) in self.ours.iter().take(ONE_BY_ONE).enumerate() {
            write!(f, "{}{role} {mb}", if i == 0 { "" } else { ", " })?;
        }
        if let Some(more @ [_, ..]) = self.ours.get(ONE_BY_ONE..) {
            write!(f, ", {} more {}", more.len(), more.iter().map(|(_, mb)| mb).sum::<u64>())?; // i18n: not shown (a report)
        }
        write!(f, "), VRChat {} MB, {} other programs {} MB, no program's own {} MB", self.vrchat, self.others, self.others_mb, self.nobodys) // i18n: not shown (a report)
    }
}

/// (Roles are the source's own words, the rest is numbers.)
impl Plain for Holders {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// The app's programs that run, by their number and role.
type Programs = fn() -> Vec<(u32, &'static str)>;
static PROGRAMS: std::sync::OnceLock<Programs> = std::sync::OnceLock::new();

/// Says how the app's programs are told from all others.
pub fn programs_are(programs: Programs) {
    let _ = PROGRAMS.set(programs);
}

/// What was last said of in the log: how much was left then (MB).
#[derive(Default)]
struct Said(Option<u64>);

impl Said {
    /// Whether `left` is worth a line: little is left for the first time, or half of what it was at the last one.
    fn says(&mut self, left: u64, little: bool) -> bool {
        let says = little && self.0.is_none_or(|last| left <= last / 2 && left < last);
        if says || !little {
            self.0 = little.then_some(left);
        }
        says
    }
}

/// Who holds it, where `left` of `limit` MB is little; the log says it as well.
#[cfg(windows)]
pub(crate) fn where_little_is_left(left: u64, limit: u64) -> Option<Holders> {
    use crate::locks::*;
    static SAID: std::sync::Mutex<Said> = std::sync::Mutex::new(Said(None));
    let little = is_little(left, limit);
    let says = SAID.locked().says(left, little);
    if !little {
        return None;
    }
    let roles = PROGRAMS.get().map(|programs| programs()).unwrap_or_default();
    let all = crate::win_process::all();
    if all.is_empty() {
        return None;
    }
    let holders = Holders::among(all.iter().map(|p| (p.pid, p.name.as_str(), p.private >> 20)), &roles, limit.saturating_sub(left));
    if says {
        crate::log_info!("memory: the computer has {left} MB of {limit} MB left to give, {holders}", left = left, limit = limit, holders = holders); // i18n: not shown (the log)
    }
    Some(holders)
}

#[cfg(not(windows))]
pub(crate) fn where_little_is_left(_left: u64, _limit: u64) -> Option<Holders> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_programs_are_said_one_by_one_and_all_others_together() {
        let me = std::process::id();
        let programs = [(me, "orbiters-desktop.exe", 28), (me + 1, "orbiters-desktop.exe", 520), (me + 2, "helper.exe", 40), (me + 3, "Orbiters-setup.exe", 9), (me + 4, "VRChat.exe", 9000), (me + 5, "A Persons Game.exe", 150_000), (me + 6, "secret.exe", 6000), (me + 7, "", 3)];
        let holders = Holders::among(programs.into_iter(), &[(me + 1, "window"), (me + 2, "stills")], 170_000);
        let said = holders.to_string();
        assert_eq!(said, "held by the app's 4 programs 597 MB (window 520, stills 40, the service 28, another of the app's 9), VRChat 9000 MB, 3 other programs 156003 MB, no program's own 4400 MB");
        let kept: Holders = serde_json::from_slice(&serde_json::to_vec(&holders).unwrap()).unwrap();
        assert_eq!(kept, holders, "the mark keeps it");
        assert!(!format!("{kept:?}").contains("Persons") && !format!("{kept:?}").contains("secret"));
        let many = Holders::among((1..=9).map(|i| (me + i, "orbiters-worker.exe", 10)), &[], 0).to_string();
        assert!(many.contains("the app's 9 programs 90 MB") && many.contains(", 3 more 30), VRChat 0 MB"), "{many}");
    }

    #[test]
    fn little_is_a_tenth_and_is_said_again_at_half() {
        assert!(is_little(78, 196_250) && is_little(19_000, 196_250) && !is_little(20_000, 196_250));
        assert!(is_little(2_000, 9_000) && !is_little(2_048, 9_000));
        let mut said = Said::default();
        let lines = [(9_000, false), (1_900, true), (1_800, true), (950, true), (900, true), (0, true), (0, true), (5_000, false), (1_999, true)];
        assert_eq!(lines.map(|(left, little)| said.says(left, little)), [false, true, false, true, false, true, false, false, true]);
    }

    /// This computer's own list: this process is the service of it, and no name is in what is said.
    #[cfg(windows)]
    #[test]
    fn this_computers_programs_are_counted() {
        let holders = where_little_is_left(0, 1).expect("a list of the programs");
        assert!(holders.others > 10 && holders.ours.iter().any(|(role, mb)| role == "the service" && *mb > 0), "{holders}");
        assert!(!holders.to_string().to_ascii_lowercase().contains(".exe"), "{holders}");
        assert_eq!(where_little_is_left(50_000, 60_000), None);
    }
}
