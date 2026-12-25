//! What the page says of a project of another computer in each of its states, and what the person can do then: one
//! table, read by the cards (a mark) and by the panels (a sentence and at most two actions). Every state that waits for
//! the person, and every error, has a way on: an action, the switch, or a sentence that says what to do and that it goes
//! on by itself.

use egui::Color32;
use orbiters_i18n::{mark, tr};
use orbiters_project_sync::{Counts, Exclusions, Key, Project as Row, Reason, State};
use orbiters_ui::{format, icons, theme};
use std::path::{Path, PathBuf};

/// How much a state asks of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Tone {
    /// As it should be, or waiting by itself.
    Calm,
    /// On its way.
    Working,
    /// Something went wrong.
    Wrong,
    /// The person decides.
    Asks,
}
impl Tone {
    pub fn color(self) -> Color32 {
        match self {
            Self::Calm => theme::fg_3(),
            Self::Working => theme::accent(),
            Self::Wrong => theme::DANGER,
            Self::Asks => theme::WARN,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Act {
    /// Starts it, goes on after it stopped, or tries again after an error.
    Get,
    Stop,
    /// Of two versions, this computer's everywhere, or the other computer's here too.
    UseLocal,
    UseRemote,
    KeepBoth,
    BringBack,
    TakeTheirs,
    KeepMine,
    Approve(orbiters_pictures::Id),
    /// Puts a question off: nothing is sent, and nothing changes until it is answered.
    Later,
    /// Lasting news was read.
    Dismiss,
    /// Turns following on.
    GoOn,
    /// The files of a change that never ends, in a folder the person can see.
    Rescue,
    /// This folder, whose files are the same, becomes the other computer's project.
    Reconnect(PathBuf),
    /// Another project of this computer, in its panel.
    Show(PathBuf),
    /// A folder, in the file manager.
    Folder(PathBuf),
}
impl Act {
    pub fn command(&self, key: Key) -> Option<orbiters_project_sync::Command> {
        use orbiters_project_sync::Command as C;
        Some(match self {
            Self::Get => C::Get(key),
            Self::Stop => C::Stop(key),
            Self::UseLocal => C::UseLocal(key),
            Self::UseRemote => C::UseRemote(key),
            Self::KeepBoth => C::KeepBoth(key),
            Self::BringBack => C::BringBack(key),
            Self::TakeTheirs => C::TakeCurrent(key),
            Self::KeepMine => C::PublishRestored(key),
            Self::Approve(revision) => C::Approve(key, *revision),
            Self::GoOn => C::Follow(key, true),
            Self::Rescue => C::Rescue(key),
            Self::Reconnect(path) => C::Reconnect(key, path.clone()),
            Self::Dismiss => C::Dismiss(key),
            Self::Later | Self::Show(_) | Self::Folder(_) => return None,
        })
    }
}

/// Something the person can do, and what it does when the button cannot say it all.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choice {
    pub label: String,
    pub glyph: &'static str,
    pub act: Act,
    pub why: String,
    /// The rows it is sent for, when it is not only the one it stands under.
    pub keys: Vec<Key>,
}

fn choice(label: &str, glyph: &'static str, act: Act) -> Choice {
    explained(tr(label).to_string(), glyph, act, String::new())
}

fn explained(label: String, glyph: &'static str, act: Act, why: String) -> Choice {
    Choice { label, glyph, act, why, keys: vec![] }
}

/// What is around a row that its state does not tell.
pub(super) struct Around<'a> {
    pub device: &'a str,
    /// The project is on this computer.
    pub here: bool,
    /// This folder of this computer has the same files, and is not known as the same project.
    pub twin: Option<&'a Path>,
    /// This folder is the other computer's version, put beside the person's.
    pub sibling: bool,
    pub playing: bool,
    /// Unity has it open on this computer.
    pub unity: bool,
    /// How the rows name this computer.
    pub this: &'a str,
    /// The person put this row's question off.
    pub later: bool,
    /// The service cannot work on projects now (VRChat runs, or the other computers are not verified yet).
    pub paused: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Said {
    pub tone: Tone,
    pub glyph: &'static str,
    pub title: String,
    pub words: String,
    /// The file or package it is about, as the other computer names it.
    pub item: Option<String>,
    pub bar: Option<f32>,
    pub acts: Vec<Choice>,
    /// One more fact about the project, quietly.
    pub note: Option<String>,
    /// The switch goes with it (a question has its own answers instead).
    pub switch: bool,
}

fn try_again() -> Choice {
    choice(mark("Try again"), icons::ARROW_CLOCKWISE, Act::Get)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn percent(bytes: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (bytes as f64 / total as f64).clamp(0.0, 1.0) as f32
}

/// What `row` says.
pub(super) fn said(row: &Row, a: &Around) -> Said {
    let device = a.device;
    let calm = |glyph, title: String, words: String| Said { tone: Tone::Calm, glyph, title, words, item: None, bar: None, acts: vec![], note: None, switch: true };
    let stop = || choice(mark("Stop getting it"), icons::X, Act::Stop);
    let waits = |mut said: Said| {
        if !a.here {
            said.acts = vec![stop()];
        }
        said
    };
    let away = || calm(icons::HOURGLASS_MEDIUM, tr!("Waiting for {device}", device = device), tr!("It goes on by itself once {device} is on and connected.", device = device));
    let game = || calm(icons::HOURGLASS_MEDIUM, tr("Waits while VRChat runs").into(), tr("It goes on by itself once VRChat is closed.").into());
    let held = || if a.playing { Some(game()) } else if !row.online || a.paused { Some(away()) } else { None };
    match &row.state {
        // Its files are the same as those of a project of that computer, without anything between the two yet.
        State::Available | State::Waiting if a.twin.is_some() => Said {
            acts: if row.state == State::Available { a.twin.map(|path| choice(mark("Keep the two the same"), icons::CHECK_CIRCLE, Act::Reconnect(path.to_path_buf()))).into_iter().collect() } else { vec![choice(mark("Stop"), icons::X, Act::Stop)] },
            switch: false,
            ..if row.state == State::Available {
                calm(icons::DESKTOP, tr!("Also on {device}", device = device), tr("Its files are exactly the same there.").into())
            } else {
                held().unwrap_or_else(|| calm(icons::HOURGLASS_MEDIUM, tr("Getting ready…").into(), String::new()))
            }
        },
        State::Available if a.here => calm(icons::DESKTOP, tr!("Also on {device}", device = device), tr("Turn this on to keep the two the same.").into()),
        State::Available => calm(icons::DESKTOP, on(device, row.online), String::new()),
        State::Following if a.here => {
            let title = tr!("Same as on {device}", device = device);
            let words = if a.playing {
                tr("Changes go across once VRChat is closed.").to_string()
            } else if a.unity {
                tr("Changes go across once Unity is closed.").to_string()
            } else if !row.online || a.paused {
                tr!("{device} is offline. Changes go across once it's back.", device = device)
            } else {
                // Always a line under the title: what is under it stays in place when an update begins or ends.
                tr("What you change on one goes to the other.").to_string()
            };
            calm(icons::CHECK_CIRCLE, title, words)
        }
        State::Following => calm(icons::DESKTOP, on(device, row.online), String::new()),
        // Another pair of the same project, or the other computer, has a question open.
        State::Waiting if row.restore_on.is_some() => {
            if row.restore_on.as_deref() == Some(a.this) {
                calm(icons::HOURGLASS_MEDIUM, tr("Waits for your answer").into(), tr("It goes on by itself once you have chosen here.").into())
            } else {
                elsewhere(device, tr!("Orbiters' own data there was put back from an older copy. Choose on {device} which version is current. It goes on by itself then.", device = device))
            }
        }
        State::Waiting if a.here && row.waiting_for.is_some() => held().unwrap_or_else(|| calm(icons::HOURGLASS_MEDIUM, tr!("Waiting for {device}", device = device), tr("The version you chose comes from there. It goes on by itself.").into())),
        State::Waiting if a.here => held().unwrap_or_else(|| calm(icons::HOURGLASS_MEDIUM, tr!("Waiting for {device}", device = device), tr("It goes on by itself.").into())),
        State::Waiting => waits(held().unwrap_or_else(|| calm(icons::HOURGLASS_MEDIUM, tr("Getting ready…").into(), String::new()))),
        State::Copying { bytes, total } => {
            let part = percent(*bytes, *total);
            let percent = (part * 100.0).floor() as u32;
            Said {
                tone: Tone::Working,
                glyph: icons::DOWNLOAD_SIMPLE,
                title: if a.here { tr!("Updating from {device}… {percent}%", device = device, percent = percent) } else { tr!("Getting it from {device}… {percent}%", device = device, percent = percent) },
                words: tr!("{done} of {total}", done = format::bytes(*bytes as f64), total = format::bytes(*total as f64)),
                bar: Some(part),
                ..waits(calm("", String::new(), String::new()))
            }
        }
        State::Restoring => Said { tone: Tone::Working, ..calm(icons::DOWNLOAD_SIMPLE, tr("Checking its packages…").into(), String::new()) },
        State::BringingBack { bytes, total } => {
            let part = percent(*bytes, *total);
            Said {
                tone: Tone::Working,
                title: if *total == 0 { tr("Getting ready…").into() } else { tr!("Bringing the earlier version back… {percent}%", percent = (part * 100.0).floor() as u32) },
                words: if *total == 0 { tr("It comes beside this one, as a project of its own.").into() } else { tr!("{done} of {total}", done = format::bytes(*bytes as f64), total = format::bytes(*total as f64)) },
                bar: Some(part),
                ..calm(icons::CLOCK_COUNTER_CLOCKWISE, String::new(), String::new())
            }
        }
        // Turned off on the other computer: only that one turns it on again.
        State::Stopped if a.here && !row.paused_by.is_empty() && !row.paused_by.iter().any(|d| d == a.this) => Said {
            switch: false,
            ..calm(icons::PAUSE, tr!("Turned off on {device}", device = device), tr("Each computer keeps its own changes. To keep the two the same again, turn it on there.").into())
        },
        State::Stopped if a.here => {
            let both = row.paused_by.iter().any(|d| *d == row.key.device);
            let words = if both { tr!("Each computer keeps its own changes. It is turned off on {device} too: both have to be turned on.", device = device) } else { tr("Each computer keeps its own changes.").to_string() };
            calm(icons::PAUSE, tr!("Not kept the same as on {device}", device = device), words)
        }
        State::Stopped if !row.paused_by.is_empty() && !row.paused_by.iter().any(|d| d == a.this) => {
            let (words, act) = if row.requested { (tr("It starts by itself once it is turned on there."), stop()) } else { (tr("If it doesn't start, turn it on there too."), choice(mark("Get it here"), icons::DOWNLOAD_SIMPLE, Act::Get)) };
            Said { acts: vec![act], ..calm(icons::PAUSE, tr!("Turned off on {device}", device = device), words.into()) }
        }
        State::Stopped => Said {
            acts: vec![choice(mark("Go on"), icons::PLAY, Act::Get)],
            ..calm(icons::PAUSE, tr("Stopped").into(), tr("What already came is kept, and it goes on from there.").into())
        },
        State::Conflict => conflict(&[(row, device)], a),
        State::RestoreChoice => restored(&[(row, device)], a),
        State::Confirm { revision, removed, replaced, files, assets, settings, packages } => {
            // What the person made first, the packages apart.
            let own = Counts { removed: assets.removed + settings.removed, replaced: assets.replaced + settings.replaced, files: assets.files + settings.files };
            let mut lines: Vec<String> = [
                counted(|removed, replaced, files| tr!("Assets and settings: {removed} removed, {replaced} replaced, out of {files} files.", removed = removed, replaced = replaced, files = files), own),
                counted(|removed, replaced, files| tr!("Packages: {removed} removed, {replaced} replaced, out of {files} files.", removed = removed, replaced = replaced, files = files), *packages),
            ]
            .into_iter()
            .flatten()
            .collect();
            if lines.is_empty() {
                let all = Counts { removed: *removed, replaced: *replaced, files: *files };
                lines.extend(counted(|removed, replaced, files| tr!("In all: {removed} removed, {replaced} replaced, out of {files} files.", removed = removed, replaced = replaced, files = files), all));
            }
            let make = choice(mark("Make the change"), icons::CHECK_CIRCLE, Act::Approve(*revision));
            if a.later {
                lines.push(tr("Nothing changes here until you say yes.").into());
                return Said { acts: vec![make], ..calm(icons::HOURGLASS_MEDIUM, tr!("A big change from {device} waits", device = device), lines.join("\n")) };
            }
            lines.push(tr("This counts what came in the last day. The old files are kept for seven days, so you can bring them back.").into());
            asks(tr!("A big change from {device}", device = device), lines.join("\n"), vec![make, choice(mark("Not now"), icons::CLOCK, Act::Later)])
        }
        State::Error(reason) => {
            let mut said = error(*reason, row, a, &held);
            said.item = item(row, a);
            // Still trying, for a project that is not here: it can be given up.
            if row.requested && (!a.here || a.twin.is_some()) && said.acts.len() < 2 && !said.acts.iter().any(|c| c.act == Act::Stop) {
                said.acts.push(stop());
            }
            said.switch &= a.twin.is_none();
            said
        }
    }
}

/// Where a project is that is not here.
pub(super) fn on(device: &str, online: bool) -> String {
    if online {
        tr!("On {device}", device = device)
    } else {
        tr!("On {device} — offline", device = device)
    }
}

/// A question that is open on the other computer: it is answered there.
fn elsewhere(device: &str, words: String) -> Said {
    Said { switch: true, ..asks(tr!("{device} waits for your answer", device = device), words, vec![]) }
}

/// How much of `what` a change takes away, when it takes anything.
fn counted(what: impl Fn(&str, &str, &str) -> String, c: Counts) -> Option<String> {
    let n = |n: u32| format::integer(f64::from(n));
    (c.removed > 0 || c.replaced > 0).then(|| what(&n(c.removed), &n(c.replaced), &n(c.files)))
}

fn asks(title: String, words: String, acts: Vec<Choice>) -> Said {
    Said { tone: Tone::Asks, glyph: icons::WARNING, title, words, item: None, bar: None, acts, note: None, switch: false }
}

/// A project changed on this computer and on others: each version is a folder here. One decision for all the computers;
/// `rows` are those that differ, each with its computer's name.
pub(super) fn conflict(rows: &[(&Row, &str)], a: &Around) -> Said {
    let keys = |rows: &[&(&Row, &str)]| rows.iter().map(|(r, _)| r.key.clone()).collect::<Vec<_>>();
    let all: Vec<&(&Row, &str)> = rows.iter().collect();
    let (first, device) = rows[0];
    let name = |path: &Option<PathBuf>| path.as_deref().map(file_name).unwrap_or_default();
    let yours = name(&first.destination);
    // Several computers may have the same other version: one folder here, one choice.
    let mut versions: Vec<(&Option<PathBuf>, Vec<&(&Row, &str)>)> = Vec::new();
    for row in rows {
        match versions.iter_mut().find(|(path, _)| *path == &row.0.conflict) {
            Some((_, same)) => same.push(row),
            None => versions.push((&row.0.conflict, vec![row])),
        }
    }
    let package = first.conflict_reason == Some(Reason::PackageConflict);
    let words = if a.sibling {
        tr!("This one is how it is on {device}. Yours is “{name}”. Choose once, for all your computers.", device = device, name = yours)
    } else if versions.len() == 1 {
        let devices = names(&versions[0].1);
        if package {
            tr!("Here this package comes from outside the project, so yours was left alone. “{name}” is how it is on {device}. Choose once, for all your computers.", device = devices, name = name(&first.conflict))
        } else {
            tr!("This one is yours. “{name}” is how it is on {device}. Choose once, for all your computers.", device = devices, name = name(&first.conflict))
        }
    } else {
        let list = versions.iter().map(|(path, rows)| format!("{} — {}", names(rows), name(path))).collect::<Vec<_>>().join(", ");
        tr!("This one is yours. The others are: {list}. Choose once, for all your computers.", list = list)
    };
    let local = Choice {
        keys: vec![first.key.clone()],
        ..if a.sibling {
            explained(tr!("Go on with “{name}”", name = yours), icons::DESKTOP, Act::UseLocal, tr("It goes to your other computers. This one stays here, as a project of its own.").into())
        } else {
            explained(tr("Go on with this one").into(), icons::DESKTOP, Act::UseLocal, tr("It goes to your other computers. The other version stays here, as a project of its own.").into())
        }
    };
    let mut acts = vec![local];
    for (path, rows) in &versions {
        let devices = names(rows);
        let label = if a.sibling { tr("Go on with this one").to_string() } else { tr!("Go on with the one from {device}", device = devices) };
        let why = if package {
            tr!("“{name}” is the one kept the same from then on. Yours stays here, as a project of its own.", name = name(path))
        } else {
            tr!("“{name}” becomes like it. What that replaces is kept, so you can bring it back.", name = yours)
        };
        acts.push(Choice { keys: vec![rows[0].0.key.clone()], ..explained(label, icons::DOWNLOAD_SIMPLE, Act::UseRemote, why) });
    }
    acts.push(Choice { keys: keys(&all), ..explained(tr("Keep both").into(), icons::COPY, Act::KeepBoth, tr("Two separate projects from now on, no longer kept the same.").into()) });
    // To look at the other one before choosing.
    let other = if a.sibling { &first.destination } else { &first.conflict };
    if let Some(path) = other {
        acts.push(choice(mark("Show the other one"), icons::ARROW_SQUARE_OUT, Act::Show(path.clone())));
    }
    let title = if package { tr!("A package was changed on {device}", device = device) } else if rows.len() > 1 && versions.len() > 1 { tr("Changed on several computers").into() } else { tr("Changed on both computers").into() };
    Said { item: first.item.clone().filter(|_| package), ..asks(title, words, acts) }
}

/// This computer's own data was put back from an older copy, so it cannot tell which version is newer.
pub(super) fn restored(rows: &[(&Row, &str)], _: &Around) -> Said {
    let mut acts: Vec<Choice> = rows
        .iter()
        .map(|(row, device)| Choice {
            keys: vec![row.key.clone()],
            ..explained(tr!("Use the one from {device}", device = device), icons::DOWNLOAD_SIMPLE, Act::TakeTheirs, tr("What it replaces here is kept, so you can bring it back.").into())
        })
        .collect();
    acts.push(Choice { keys: vec![rows[0].0.key.clone()], ..explained(tr("Keep this one").into(), icons::DESKTOP, Act::KeepMine, tr("It goes to your other computers.").into()) });
    asks(tr("Which one is current?").into(), tr("Orbiters' own data here was put back from an older copy, so it can't tell. Nothing changes until you choose.").into(), acts)
}

fn names(rows: &[&(&Row, &str)]) -> String {
    rows.iter().map(|(_, device)| *device).collect::<Vec<_>>().join(", ")
}

/// The file or the package an error is about, and the computer it is on.
fn item(row: &Row, a: &Around) -> Option<String> {
    let item = row.item.as_ref()?;
    let place = match &row.error_device {
        Some(d) if d == a.this => tr("On this computer").to_string(),
        Some(_) => tr!("On {device}", device = a.device),
        None => return Some(item.clone()),
    };
    Some(format!("{place} · {item}"))
}

fn error(reason: Reason, row: &Row, a: &Around, held: &dyn Fn() -> Option<Said>) -> Said {
    let device = a.device;
    let said = |tone, glyph, title: String, words: String, acts| Said { tone, glyph, title, words, item: item(row, a), bar: None, acts, note: None, switch: true };
    let wrong = |title: String, words: String| said(Tone::Wrong, icons::WARNING_CIRCLE, title, words, vec![try_again()]);
    let waits = |title: String, words: String| said(Tone::Calm, icons::HOURGLASS_MEDIUM, title, words, vec![]);
    let folder = || row.destination.clone().map(|path| choice(mark("Open the folder"), icons::FOLDER_OPEN, Act::Folder(path)));
    match reason {
        Reason::Missing if a.here => said(
            Tone::Calm,
            icons::PAUSE,
            tr!("No longer kept the same as on {device}", device = device),
            tr!("It was removed there or from your list here. This one stays as it is.", device = device),
            vec![],
        ),
        Reason::Missing => said(
            Tone::Calm,
            icons::DESKTOP,
            tr("No longer on this computer").into(),
            tr!("{device} still has it.", device = device),
            vec![choice(mark("Get it again"), icons::DOWNLOAD_SIMPLE, Act::Get)],
        ),
        Reason::UnityOpen if a.unity || row.error_device.as_deref() == Some(a.this) => waits(tr("Waits while Unity has it open").into(), tr("It goes on by itself once you close Unity.").into()),
        Reason::UnityOpen => waits(tr!("Unity has it open on {device}", device = device), tr("It goes on by itself once Unity is closed there.").into()),
        Reason::Changed => waits(tr("Its files are still changing").into(), tr("It goes on by itself once they settle.").into()),
        Reason::Busy => waits(tr("Another app is using a file").into(), tr("Orbiters tries again by itself. Closing that app helps.").into()),
        Reason::Offline | Reason::Paused => held().unwrap_or_else(|| waits(tr!("Waiting for {device}", device = device), tr!("It goes on by itself once {device} is on and connected.", device = device))),
        Reason::Update => said(
            Tone::Wrong,
            icons::WARNING_CIRCLE,
            tr("The two have different versions of Orbiters").into(),
            tr!("Update Orbiters - N4N0 here and on {device}. It goes on by itself then.", device = device),
            vec![],
        ),
        Reason::Name => wrong(tr("A file's name can't go across").into(), tr("Rename it on the computer that has it: Windows and macOS don't both take this name.").into()),
        Reason::Collision => wrong(tr("Two files have the same name").into(), tr("Rename one of them on the computer that has them: on Windows they would be one file.").into()),
        Reason::Link => wrong(tr("It has a link to another folder").into(), tr("Put the real folder in its place on the computer that has it.").into()),
        Reason::Package => wrong(tr("A package is incomplete").into(), tr("Install it again in the project on the computer that has it.").into()),
        Reason::Registration => {
            let mut said = wrong(tr("It's here, but not in your list yet").into(), tr("Its folder is complete. Trying again adds it.").into());
            said.acts.extend(folder());
            said
        }
        Reason::Restore => {
            let mut said = wrong(tr("Some of its packages are missing").into(), tr("The project is here. Check your connection and the package repos, then try again.").into());
            said.acts.extend(folder());
            said
        }
        Reason::SizeUnknown => waits(tr("Its size isn't known yet").into(), tr!("{device} is still counting its files.", device = device)),
        Reason::SpaceUnknown => wrong(tr("The free space here can't be read").into(), tr("Check that the disk is connected.").into()),
        Reason::NoSpace => wrong(tr("Not enough space on this computer").into(), tr("Free some space, then try again.").into()),
        Reason::TooLarge => wrong(tr("Too large to go across").into(), tr("Move what isn't needed out of it on the computer that has it.").into()),
        Reason::Invalid => wrong(tr("It didn't arrive whole").into(), tr("Nothing here was changed.").into()),
        Reason::Disk => wrong(tr("The disk refused a file").into(), tr("Check that it is connected, not full and not read-only.").into()),
        Reason::Recovery => said(
            Tone::Wrong,
            icons::WARNING_CIRCLE,
            tr("A change stopped halfway").into(),
            tr("It ends by itself once Unity is closed and the disk is connected. If it never does, its files can go in a folder you can see: some may be missing, and it is no longer kept the same.").into(),
            vec![choice(mark("Put the files in a folder"), icons::FOLDER_OPEN, Act::Rescue)],
        ),
        Reason::UnsupportedVolume => wrong(
            tr("This disk can't keep it the same").into(),
            if orbiters_core::here::LINUX { tr("Move the project to a disk of the ext4, Btrfs, XFS or F2FS format, then try again.") } else { tr("Move the project to a disk of the APFS format on a Mac, or NTFS on Windows, then try again.") }.into(),
        ),
        Reason::BackupFull => wrong(tr("Too many replaced files are kept").into(), tr("Each is kept for seven days, then makes room by itself. Those left aside when you chose between two versions stay.").into()),
        // The question is on the other computer: "Go on" only undoes a stop made here.
        Reason::PackageConflict if row.paused_by.iter().any(|d| d == a.this) => Said {
            acts: vec![choice(mark("Go on"), icons::PLAY, Act::GoOn)],
            switch: false,
            ..elsewhere(device, tr!("A package was changed in one of the two, and {device} has both versions side by side. Choose there what to keep. “Go on” waits for that, then keeps the two the same again.", device = device))
        },
        Reason::PackageConflict => elsewhere(device, tr!("A package was changed in one of the two, and {device} has both versions side by side. Choose there what to keep. It goes on by itself then.", device = device)),
        Reason::SavedBeside => waits(tr("Something was saved during a change").into(), tr("It goes on by itself.").into()),
    }
}

/// News that stays under a state until it is read.
pub(super) struct Kept {
    pub words: String,
    pub acts: Vec<Choice>,
    /// It can be put away.
    pub closes: bool,
}

/// A decision that did not take effect: the other computer's files or its place among the person's changed before it was done.
pub(super) fn ended(device: &str) -> Kept {
    Kept { words: tr!("Your last choice was not carried out: something changed on {device} first. If there is still a question here, answer it again.", device = device), acts: vec![], closes: true }
}

/// What was kept of this project's files, under what a panel says of its state: a save made during a change, an earlier version.
pub(super) fn kept(row: &Row) -> Option<Kept> {
    let bring = |label| choice(label, icons::CLOCK_COUNTER_CLOCKWISE, Act::BringBack);
    if row.recovery_error == Some(Reason::SavedBeside) {
        let mut acts: Vec<Choice> = row.destination.as_deref().and_then(Path::parent).map(|p| choice(mark("Open the folder"), icons::FOLDER_OPEN, Act::Folder(p.to_path_buf()))).into_iter().collect();
        if row.can_bring_back {
            acts.push(bring(mark("Bring back the earlier version")));
        }
        return Some(Kept { words: tr("What you saved during a change is in a folder beside this one, with “saved” in its name.").into(), acts, closes: true });
    }
    if let Some(path) = &row.recovered {
        let name = file_name(path);
        let (words, show) = if row.retained_files_only {
            (tr!("The files that were kept are in “{name}”. Some may be missing.", name = name), choice(mark("Open the folder"), icons::FOLDER_OPEN, Act::Folder(path.clone())))
        } else {
            (tr!("Brought back as “{name}”, beside this one.", name = name), choice(mark("Show it"), icons::ARROW_SQUARE_OUT, Act::Show(path.clone())))
        };
        let mut acts = vec![show];
        if row.can_bring_back {
            acts.push(bring(mark("Bring back an older one")));
        }
        return Some(Kept { words, acts, closes: true });
    }
    if !row.can_bring_back {
        return None;
    }
    let words = match row.recovery_error {
        Some(Reason::NoSpace) => tr("Not enough space to bring the earlier version back."),
        Some(Reason::UnityOpen) => tr("Close Unity to bring the earlier version back."),
        Some(_) => tr("The earlier version could not be brought back this time."),
        None => tr("The version from before the last change is kept."),
    };
    Some(Kept { words: words.into(), acts: vec![bring(mark("Bring it back"))], closes: row.recovery_error.is_some() })
}

/// Why a project cannot be got here now, when it cannot. The service looks again before it starts.
pub(super) fn refused(row: &Row, paused: bool) -> Option<String> {
    if row.bytes.is_none() {
        return Some(tr("Its size isn't known yet, so it can't start.").into());
    }
    // Nothing is read while VRChat runs: it starts, or says why not, afterwards.
    let Some(free) = row.free_bytes else {
        return (!paused).then(|| tr("The free space here can't be read").into());
    };
    let Some(needed) = row.required_bytes else {
        return (!paused).then(|| tr("Its size isn't known yet, so it can't start.").into());
    };
    (free < needed).then(|| tr!("Not enough space on this computer: {needed} needed, {free} free.", needed = format::bytes(needed as f64), free = format::bytes(free as f64)))
}

/// What stays on the other computer, in one line: only what the project has.
pub(super) fn stays(excluded: &Exclusions, device: &str) -> String {
    let parts: Vec<&str> = [
        (excluded.git, tr("Git history")),
        (excluded.user_settings, tr("window layout")),
        (excluded.logs, tr("logs")),
        (excluded.node_modules, "node_modules"),
    ]
    .into_iter()
    .filter_map(|(is, label)| is.then_some(label))
    .collect();
    let library = tr("Unity makes its Library folder again the first time you open it.");
    if parts.is_empty() {
        return library.to_string();
    }
    format!("{} {library}", tr!("Stays on {device}: {list}.", device = device, list = parts.join(", ")))
}
