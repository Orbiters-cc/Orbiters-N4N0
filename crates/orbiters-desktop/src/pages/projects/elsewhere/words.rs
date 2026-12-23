//! What the page says of a project of another computer in each of its states, and what the person can do then: one
//! table, read by the cards (a mark) and by the panels (a sentence and at most two actions). Every state that waits for
//! the person, and every error, has a way on: an action, the switch, or a sentence that says what to do and that it goes
//! on by itself.

use egui::Color32;
use orbiters_i18n::{mark, tr};
use orbiters_project_sync::{Exclusions, Key, Project as Row, Reason, State};
use orbiters_ui::{format, icons, theme};
use std::path::PathBuf;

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
    KeepBoth,
    BringBack,
    TakeTheirs,
    KeepMine,
    Approve(orbiters_pictures::Id),
    /// Turns following on.
    GoOn,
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
            Self::KeepBoth => C::KeepBoth(key),
            Self::BringBack => C::BringBack(key),
            Self::TakeTheirs => C::TakeCurrent(key),
            Self::KeepMine => C::PublishRestored(key),
            Self::Approve(revision) => C::Approve(key, *revision),
            Self::GoOn => C::Follow(key, true),
            Self::Show(_) | Self::Folder(_) => return None,
        })
    }
}

/// What is around a row that its state does not tell.
pub(super) struct Around<'a> {
    pub device: &'a str,
    /// The project is on this computer.
    pub here: bool,
    /// This folder is the other computer's version, put beside the person's.
    pub sibling: bool,
    pub playing: bool,
    /// Unity has it open on this computer.
    pub unity: bool,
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
    pub acts: Vec<(&'static str, &'static str, Act)>,
    /// The switch goes with it (a question has its own answers instead).
    pub switch: bool,
}

const TRY_AGAIN: (&str, &str, Act) = (mark("Try again"), icons::ARROW_CLOCKWISE, Act::Get);

fn file_name(path: &std::path::Path) -> String {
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
    let calm = |glyph, title: String, words: String| Said { tone: Tone::Calm, glyph, title, words, item: None, bar: None, acts: vec![], switch: true };
    let waits = |mut said: Said| {
        if !a.here {
            said.acts = vec![(mark("Stop getting it"), icons::X, Act::Stop)];
        }
        said
    };
    let away = || calm(icons::HOURGLASS_MEDIUM, tr!("Waiting for {device}", device = device), tr!("It goes on by itself once {device} is on and connected.", device = device));
    let game = || calm(icons::HOURGLASS_MEDIUM, tr("Waits while VRChat runs").into(), tr("It goes on by itself once VRChat is closed.").into());
    let held = || if a.playing { Some(game()) } else if !row.online || a.paused { Some(away()) } else { None };
    match &row.state {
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
                String::new()
            };
            calm(icons::CHECK_CIRCLE, title, words)
        }
        State::Following => calm(icons::DESKTOP, on(device, row.online), String::new()),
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
        State::Stopped if a.here => calm(
            icons::PAUSE,
            tr!("Not kept the same as on {device}", device = device),
            tr!("Each computer keeps its own changes. If turning this on changes nothing, turn it on on {device} too.", device = device),
        ),
        State::Stopped => Said {
            acts: vec![(mark("Go on"), icons::PLAY, Act::Get)],
            ..calm(icons::PAUSE, tr("Stopped").into(), tr("What already came is kept, and it goes on from there.").into())
        },
        State::Conflict => conflict(row, a),
        State::RestoreChoice => Said {
            tone: Tone::Asks,
            glyph: icons::WARNING,
            title: tr("Which one is current?").into(),
            words: tr("Orbiters' own data here was put back from an older copy, so it can't tell. Nothing changes until you choose.").into(),
            acts: vec![(mark("Use the other computer's"), icons::DOWNLOAD_SIMPLE, Act::TakeTheirs), (mark("Keep this one"), icons::CHECK_CIRCLE, Act::KeepMine)],
            switch: false,
            ..calm("", String::new(), String::new())
        },
        State::Confirm { revision, removed, replaced, files } => Said {
            tone: Tone::Asks,
            glyph: icons::WARNING,
            title: tr!("A big change from {device}", device = device),
            words: tr!(
                "Files it would remove: {removed}. Files it would replace: {replaced}. Files here now: {files}. Those files are kept for a while, so you can bring them back.",
                removed = removed,
                replaced = replaced,
                files = files
            ),
            acts: vec![(mark("Make the change"), icons::CHECK_CIRCLE, Act::Approve(*revision)), (mark("Not now"), icons::PAUSE, Act::Stop)],
            switch: false,
            ..calm("", String::new(), String::new())
        },
        State::Error(reason) => error(*reason, row, a, &held),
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

/// The two versions of a project changed on both computers, each with its folder here.
fn conflict(row: &Row, a: &Around) -> Said {
    let other = if a.sibling { &row.destination } else { &row.conflict };
    let name = other.as_deref().map(file_name).unwrap_or_default();
    let package = row.conflict_reason == Some(Reason::PackageConflict);
    let words = match (a.sibling, package) {
        (true, _) => tr!("This one is how it is on {device}. Yours is “{name}”.", device = a.device, name = name),
        (false, false) => tr!("This one is yours. “{name}” is how it is on {device}.", device = a.device, name = name),
        (false, true) => tr!("Here this package comes from outside the project, so it was left alone. “{name}” is how it is on {device}.", device = a.device, name = name),
    };
    let mut acts = vec![(mark("Keep both"), icons::COPY, Act::KeepBoth)];
    if let Some(path) = other {
        acts.push((mark("Show the other one"), icons::ARROW_SQUARE_OUT, Act::Show(path.clone())));
    }
    Said {
        tone: Tone::Asks,
        glyph: icons::WARNING,
        title: if package { tr!("A package was changed on {device}", device = a.device) } else { tr("Changed on both computers").into() },
        words,
        item: row.item.clone().filter(|_| package),
        bar: None,
        acts,
        switch: false,
    }
}

fn error(reason: Reason, row: &Row, a: &Around, held: &dyn Fn() -> Option<Said>) -> Said {
    let device = a.device;
    let said = |tone, glyph, title: String, words: String, acts| Said { tone, glyph, title, words, item: row.item.clone(), bar: None, acts, switch: true };
    let wrong = |title: String, words: String| said(Tone::Wrong, icons::WARNING_CIRCLE, title, words, vec![TRY_AGAIN]);
    let waits = |title: String, words: String| said(Tone::Calm, icons::HOURGLASS_MEDIUM, title, words, vec![]);
    let folder = || row.destination.clone().map(|path| (mark("Open the folder"), icons::FOLDER_OPEN, Act::Folder(path)));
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
            vec![(mark("Get it again"), icons::DOWNLOAD_SIMPLE, Act::Get)],
        ),
        Reason::UnityOpen if a.unity => waits(tr("Waits while Unity has it open").into(), tr("It goes on by itself once you close Unity.").into()),
        Reason::UnityOpen => waits(tr("Waits while Unity has it open").into(), tr!("It goes on by itself once Unity is closed, here and on {device}.", device = device)),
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
        Reason::Recovery => {
            let mut said = wrong(tr("A change stopped halfway").into(), tr("Close Unity, leave its folders where they are and try again: nothing is lost.").into());
            said.acts.extend(folder());
            said
        }
        Reason::BackupFull => wrong(tr("Too many replaced files are kept").into(), tr("Orbiters keeps them about a week in case you want them back. Try again in a few days.").into()),
        Reason::PackageConflict => said(
            Tone::Asks,
            icons::WARNING,
            tr("A package was changed in one of the two").into(),
            tr!("{device} put the two versions side by side. Choose there what to keep; this one stays as it is until you go on.", device = device),
            vec![(mark("Go on"), icons::PLAY, Act::GoOn)],
        ),
        Reason::SavedBeside => {
            let mut said = said(
                Tone::Asks,
                icons::WARNING,
                tr("Something was saved during a change").into(),
                tr("It is kept beside the original, with “saved” in its name. Look at it, then go on.").into(),
                vec![(mark("Go on"), icons::PLAY, Act::GoOn)],
            );
            said.acts.extend(folder());
            said
        }
    }
}

/// The files kept from before the last changes: what the panel says of them under a calm state.
pub(super) fn kept(row: &Row) -> Option<(String, Vec<(&'static str, &'static str, Act)>)> {
    if let Some(path) = &row.recovered {
        let name = file_name(path);
        let words = if row.retained_files_only {
            tr!("Only the replaced files could be brought back. They are in “{name}”.", name = name)
        } else {
            tr!("Brought back as “{name}”, beside this one.", name = name)
        };
        let mut acts = vec![if row.retained_files_only { (mark("Open the folder"), icons::FOLDER_OPEN, Act::Folder(path.clone())) } else { (mark("Show it"), icons::ARROW_SQUARE_OUT, Act::Show(path.clone())) }];
        if row.can_bring_back {
            acts.push((mark("Bring back an older one"), icons::CLOCK_COUNTER_CLOCKWISE, Act::BringBack));
        }
        return Some((words, acts));
    }
    if !row.can_bring_back {
        return None;
    }
    let bring = vec![(mark("Bring it back"), icons::CLOCK_COUNTER_CLOCKWISE, Act::BringBack)];
    Some(match row.recovery_error {
        Some(Reason::NoSpace) => (tr("Not enough space to bring the earlier version back.").into(), bring),
        Some(Reason::UnityOpen) => (tr("Close Unity to bring the earlier version back.").into(), bring),
        Some(_) => (tr("The earlier version could not be brought back this time.").into(), bring),
        None => (tr("The version from before the last change is kept for a while.").into(), bring),
    })
}

/// Why a project cannot be got here now, when it cannot. `room`: the free space where it would go, once read.
pub(super) fn refused(row: &Row, room: Option<Option<u64>>) -> Option<String> {
    let Some(bytes) = row.bytes else {
        return Some(tr("Its size isn't known yet, so it can't start.").into());
    };
    match room {
        // Being read: a moment.
        None => Some(tr("Looking at the space on this computer…").into()),
        Some(None) => Some(tr("The free space here can't be read").into()),
        Some(Some(free)) => {
            let needed = bytes.saturating_add(orbiters_projects::size::RESERVE);
            (free < needed).then(|| tr!("Not enough space on this computer: {needed} needed, {free} free.", needed = format::bytes(needed as f64), free = format::bytes(free as f64)))
        }
    }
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
