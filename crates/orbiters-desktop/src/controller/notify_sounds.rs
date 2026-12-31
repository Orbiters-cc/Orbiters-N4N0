//! Notification sounds (batch 1201 C round 8, Enzo: "add new sounds to improve the feedbacks for the user": request or
//! invite sent, a message received, a boop received, other notifications). Played by the service on Windows' default
//! output, so they are heard with the window closed and in VR too (Windows' default output follows the headset there:
//! `vr_audio`). The sounds are `orbiters_sound::sounds::{SENT, MESSAGE, BOOP, OTHER}`, rendered the first time one plays.
//!
//! What plays (see [`cue_of`]): a request or an invite the person sent (with or without a picture, from Social, the
//! overlay, the assistant or Invite me: they all go through the friends list's sends, `Controller::social_sent`) — never a
//! boop sent; a boop received; an invite, an invite request or a friend alert ("Notify when…") received; an Orbiters message
//! received (batch 1204, `controller::social_messages`, through [`pick`] as the rest). What stays silent:
//! anything else the person did, friend requests (the app does not see them), the app's own notices (they are the person's
//! own actions' results or status, not news), what came in before the app looked (older than [`FRESH`]: a catch-up after a
//! start), a friend's notification while that conversation is open in front of the person, everything received while
//! Windows' "Do not disturb" (focus) or presentation mode is on, or while the person's VRChat status is "Do not disturb".
//! Never two sounds closer than [`GAP`]; one sound for whatever arrived together.
//!
//! Each is shown on a card of the desktop as well ([`crate::desktop_notify`]), by the same rules but the gap: that is about what is heard, and
//! news that came a second after another's is news still. Never over a program that fills the screen ([`covered`]): it is heard then.

use crate::desktop_notify::{self, DesktopNotice, NotifyKind};
use orbiters_core::locks::Locked as _;
use orbiters_core::settings::SoundSettings;
use orbiters_core::social::{Kind, Way};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The notification sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cue {
    Sent,
    Message,
    Boop,
    Other,
    GroupPhoto,
    WantToPlay,
}

impl Cue {
    pub const ALL: [Cue; 6] = [Cue::Sent, Cue::Message, Cue::Boop, Cue::Other, Cue::GroupPhoto, Cue::WantToPlay];

    /// Its sound.
    pub fn sound(self) -> orbiters_sound::sounds::Notification {
        use orbiters_sound::sounds as s;
        match self {
            Cue::Sent => s::SENT,
            Cue::Message => s::MESSAGE,
            Cue::Boop => s::BOOP,
            Cue::Other => s::OTHER,
            Cue::GroupPhoto => s::GROUP_PHOTO,
            Cue::WantToPlay => s::WANT_TO_PLAY,
        }
    }

    /// Its own switch in the settings.
    pub fn enabled(self, settings: &SoundSettings) -> bool {
        match self {
            Cue::Sent => settings.sent,
            Cue::Message => settings.message,
            Cue::Boop => settings.boop,
            Cue::Other => settings.other,
            Cue::GroupPhoto => settings.group_photo,
            Cue::WantToPlay => settings.want_to_play,
        }
    }

    /// Which wins when several arrive together.
    fn rank(self) -> u8 {
        match self {
            Cue::GroupPhoto => 5,
            Cue::WantToPlay => 4,
            Cue::Message => 3,
            Cue::Boop => 2,
            Cue::Other => 1,
            Cue::Sent => 0,
        }
    }
}

/// Never two sounds closer than this.
pub const GAP: Duration = Duration::from_millis(1500);
/// What came in longer ago than this (seconds) is a catch-up, not news: silent.
pub const FRESH: i64 = 120;

/// The sound for a conversation entry, if it has one.
pub fn cue_of(kind: &Kind, way: Way) -> Option<Cue> {
    match (way, kind) {
        (Way::In, Kind::Boop { .. }) => Some(Cue::Boop),
        (Way::In, Kind::Message { .. }) => Some(Cue::Message),
        (Way::In, Kind::Invite { .. } | Kind::Request { .. } | Kind::Alert { .. }) => Some(Cue::Other),
        (Way::Out, Kind::Invite { .. } | Kind::Request { .. }) => Some(Cue::Sent),
        (Way::Out, _) => None,
    }
}

/// What keeps notifications quiet now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quiet {
    /// Windows' "Do not disturb" (focus) or presentation mode.
    pub windows: bool,
    /// The person's VRChat status is "Do not disturb".
    pub vrchat_busy: bool,
}

/// Whether `cue` may play: its switches, the quiet rules (a sound for the person's own send plays anyway), what the person
/// is looking at (`looked_at`: the conversation it came in is in front of them), and the gap since the last sound.
pub fn allowed(cue: Cue, settings: &SoundSettings, quiet: Quiet, looked_at: bool, since_last: Option<Duration>) -> bool {
    if !settings.on || settings.volume <= 0.0 || !cue.enabled(settings) {
        return false;
    }
    if cue != Cue::Sent && (quiet.windows || quiet.vrchat_busy || looked_at) {
        return false;
    }
    since_last.is_none_or(|d| d >= GAP)
}

/// One-line trimmed snippet for a desktop notification card subtitle.
fn one_line(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

/// Builds the typed desktop notification card payload and click-route for a social conversation entry.
pub fn notice_of_social(person_id: &str, name: &str, kind: &Kind, way: Way) -> Option<(Cue, DesktopNotice)> {
    let cue = cue_of(kind, way)?;
    let who = if name.trim().is_empty() { tr(desktop_notify::STR_FRIEND) } else { name.trim() };
    let route = desktop_notify::social_user_route(person_id);
    let notice = match (way, kind) {
        (Way::In, Kind::Boop { .. }) => DesktopNotice::new(cue, NotifyKind::Boop, who, tr(desktop_notify::STR_BOOPED_YOU), route),
        (Way::In, Kind::Message { text }) => {
            let line = one_line(text);
            let sub = if line.is_empty() { tr(desktop_notify::STR_NEW_MESSAGE).to_string() } else { line };
            DesktopNotice::new(cue, NotifyKind::Message, who, sub, route)
        }
        (Way::In, Kind::Invite { world, message, .. }) => {
            let sub = if !world.trim().is_empty() {
                tr!("Invited you to {world}", world = world.trim())
            } else {
                let m = one_line(message);
                if m.is_empty() { tr(desktop_notify::STR_SENT_INVITE).to_string() } else { m }
            };
            DesktopNotice::new(cue, NotifyKind::Invite, who, sub, route)
        }
        (Way::In, Kind::Request { message, .. }) => {
            let m = one_line(message);
            let sub = if m.is_empty() {
                tr(desktop_notify::STR_REQUESTED_INVITE).to_string()
            } else {
                tr!("Requested an invite: {message}", message = m)
            };
            DesktopNotice::new(cue, NotifyKind::InviteRequest, who, sub, route)
        }
        (Way::In, Kind::Alert { text }) => {
            let m = one_line(text);
            let sub = if m.is_empty() { tr(desktop_notify::STR_FRIEND_ALERT).to_string() } else { m };
            DesktopNotice::new(cue, NotifyKind::FriendAlert, who, sub, route)
        }
        (Way::Out, Kind::Invite { .. }) => DesktopNotice::new(
            cue,
            NotifyKind::SentInvite,
            tr("Invite sent"),
            tr!("Sent to {name}", name = who),
            route,
        ),
        (Way::Out, Kind::Request { .. }) => DesktopNotice::new(
            cue,
            NotifyKind::SentRequest,
            tr(desktop_notify::STR_INVITE_REQUEST_SENT),
            tr!("Sent to {name}", name = who),
            route,
        ),
        (Way::Out, _) => return None,
    };
    Some((cue, notice.of(desktop_notify::Person::new(person_id, who))))
}

/// A program fills the screen, a game or a film: no card is laid over it. (What Windows itself holds its notifications back for.)
pub fn covered() -> bool {
    !cfg!(test) && cfg!(windows) && crate::away::full_screen()
}

/// How a piece of news reached the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub sound: bool,
    /// On a card of the desktop.
    pub card: bool,
}

/// Of what came in together (`(person, cue, at)`), the one sound for it at `now`: fresh ones only, the highest ranked, none
/// for a person the window shows (`looking`).
pub fn pick(arrived: &[(String, Cue, i64)], now: i64, looking: Option<&str>) -> Option<(String, Cue)> {
    pick_index(arrived, now, looking).map(|i| (arrived[i].0.clone(), arrived[i].1))
}

/// Index into `arrived` of the single winning notification at `now`, respecting freshness, `looking`, and cue rank.
pub fn pick_index(arrived: &[(String, Cue, i64)], now: i64, looking: Option<&str>) -> Option<usize> {
    arrived
        .iter()
        .enumerate()
        .filter(|(_, (_, _, at))| now - at <= FRESH)
        .filter(|(_, (person, ..))| looking != Some(person.as_str()))
        .max_by_key(|(_, (_, cue, at))| (cue.rank(), *at))
        .map(|(i, _)| i)
}

/// Whether Windows' notifications are held now: "Do not disturb" (focus, quiet hours) or presentation mode.
#[cfg(windows)]
pub fn windows_quiet() -> bool {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME};
    // SAFETY: a plain query.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_QUIET_TIME || s == QUNS_PRESENTATION_MODE)
}

#[cfg(not(windows))]
pub fn windows_quiet() -> bool {
    false
}

/// The conversation the window or the overlay shows now, and until when (it says so every two seconds while it does).
static LOOKING: Mutex<Option<(String, Instant)>> = Mutex::new(None);
/// When the last sound played.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// The person whose conversation is in front of the person now.
pub fn looking() -> Option<String> {
    LOOKING.locked().as_ref().filter(|(_, until)| Instant::now() < *until).map(|(p, _)| p.clone())
}

/// The player: Windows' default output, each sound rendered lazily the first time it plays.
struct Player {
    output: orbiters_sound::Output,
    rendered: [OnceLock<Arc<orbiters_sound::Sound>>; Cue::ALL.len()],
}

fn player() -> &'static Player {
    static PLAYER: OnceLock<Player> = OnceLock::new();
    PLAYER.get_or_init(|| Player {
        output: orbiters_sound::Output::new(),
        rendered: std::array::from_fn(|_| OnceLock::new()),
    })
}

/// A number in 0 … 1 for Variation's detune, different each play.
fn random() -> f64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let mut x = nanos as u64 ^ 0x9e37_79b9_7f4a_7c15;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    (x % 1_000_000) as f64 / 1_000_000.0
}

/// Plays `cue` at `volume` (0 … 1) on a thread of its own; never in a test.
pub fn play(cue: Cue, volume: f32) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new().name("notify-sound".into()).spawn(move || {
        let p = player();
        let index = Cue::ALL.iter().position(|c| *c == cue).unwrap_or(0);
        let base = p.rendered[index].get_or_init(|| Arc::new(cue.sound().render(orbiters_sound::RATE)));
        let sound = cue.sound().played(base, random()).louder(20.0 * (volume.clamp(0.01, 1.0) as f64).log10());
        p.output.play(&Arc::new(sound));
    });
}

/// What a notification plays: one of ours, or a sound of the person's own kept on this computer ([`crate::own_sounds`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Played {
    Cue(Cue),
    File(std::path::PathBuf),
}

impl Played {
    /// The one whose rules it goes by.
    pub fn cue(&self) -> Cue {
        match self {
            Played::Cue(cue) => *cue,
            Played::File(_) => Cue::Other,
        }
    }

    fn play(self, volume: f32) {
        match self {
            Played::Cue(cue) => play(cue, volume),
            Played::File(path) => play_file(path, volume),
        }
    }
}

/// The sound kept at `path`, on a thread of its own; never in a test.
fn play_file(path: std::path::PathBuf, volume: f32) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new().name("notify-sound".into()).spawn(move || match crate::own_sounds::read(&path) {
        Ok(sound) => player().output.play(&Arc::new(sound.louder(20.0 * (volume.clamp(0.01, 1.0) as f64).log10()))),
        Err(e) => orbiters_core::log_warn!("a sound of the person's own did not play: {e}", e = format!("{e:#}")), // i18n: not shown (the log)
    });
}

/// N4N0's microphone opened (`open`) or closed (batch 1228 N3): a short tick, higher when it opens, whatever started it, so
/// the person hears that N4N0 listens with their eyes elsewhere. The sounds' own switch and volume (Settings › Sounds), and no
/// other rule: like a send, it answers the person's own act. Never in a test.
pub fn play_microphone(open: bool, settings: &SoundSettings) {
    if cfg!(test) || !settings.on || settings.volume <= 0.0 {
        return;
    }
    static RENDERED: [OnceLock<Arc<orbiters_sound::Sound>>; 2] = [OnceLock::new(), OnceLock::new()];
    let volume = settings.volume;
    let _ = std::thread::Builder::new().name("microphone-sound".into()).spawn(move || {
        let n = if open { orbiters_sound::sounds::LISTEN_OPEN } else { orbiters_sound::sounds::LISTEN_CLOSE };
        let base = RENDERED[open as usize].get_or_init(|| Arc::new(n.render(orbiters_sound::RATE)));
        let sound = n.played(base, 0.5).louder(20.0 * (volume.clamp(0.01, 1.0) as f64).log10());
        player().output.play(&Arc::new(sound));
    });
}

/// Whether the microphone's sound plays for N4N0 going from listening `was` to `now`: once at each change.
pub fn microphone_change(was: bool, now: bool) -> Option<bool> {
    (was != now).then_some(now)
}

impl super::Controller {
    /// The window or the overlay shows `person`'s conversation (or none): their notifications are already in front of the
    /// person for the next five seconds.
    pub fn social_looking(&self, person: Option<String>) {
        *LOOKING.locked() = person.map(|p| (p, Instant::now() + Duration::from_secs(5)));
    }

    /// `cue` happened (about `person`, when it came from someone): played and shown as a bottom-right desktop
    /// notification card if the rules let it (see the module).
    pub(super) fn notify_sound_with(&self, cue: Cue, person: Option<&str>, notice: DesktopNotice) -> Told {
        self.notify_played(Played::Cue(cue), cue, person, notice)
    }

    /// The same, with a sound of the person's own in `cue`'s place.
    pub(super) fn notify_played(&self, sound: Played, cue: Cue, person: Option<&str>, notice: DesktopNotice) -> Told {
        let (settings, may) = self.notify_may(cue, person);
        let heard = {
            let mut last = LAST.locked();
            let heard = may && last.is_none_or(|t| t.elapsed() >= GAP);
            if heard {
                *last = Some(Instant::now());
            }
            heard
        };
        if heard {
            sound.play(settings.volume);
        }
        // (A Mac keeps every notification in its list: there one goes with a sound, as ever.)
        let card = if cfg!(windows) { may && !covered() } else { heard };
        if card {
            desktop_notify::push(notice);
        }
        Told { sound: heard, card }
    }

    /// Whether `cue` about `person` may be told now, whatever was heard a moment ago, and the sounds' settings.
    fn notify_may(&self, cue: Cue, person: Option<&str>) -> (SoundSettings, bool) {
        let snap = self.view();
        let settings = snap.settings.sounds.clone();
        let quiet = Quiet {
            windows: cue != Cue::Sent && windows_quiet(),
            vrchat_busy: snap.launcher.me.as_ref().is_some_and(|me| me.status == orbiters_core::launcher::Status::Busy),
        };
        drop(snap);
        let looked_at = person.is_some() && looking().as_deref() == person;
        let may = allowed(cue, &settings, quiet, looked_at, None);
        (settings, may)
    }

    /// What came in together (`(person, cue, at, what)`), told: one sound for all of it, and on Windows a card for each that is fresh and not in
    /// front of the person.
    pub(super) fn notify_arrived(&self, arrived: &[(String, Cue, i64, Kind)], now: i64, name: impl Fn(&str) -> String) {
        let keys: Vec<(String, Cue, i64)> = arrived.iter().map(|(p, c, at, _)| (p.clone(), *c, *at)).collect();
        let looking = looking();
        let Some(first) = pick_index(&keys, now, looking.as_deref()) else { return };
        let notice = |i: usize| notice_of_social(&arrived[i].0, &name(&arrived[i].0), &arrived[i].3, Way::In).map(|(_, n)| n);
        if let Some(notice) = notice(first) {
            self.notify_sound_with(arrived[first].1, Some(&arrived[first].0), notice);
        }
        if !cfg!(windows) {
            return;
        }
        for (i, (person, cue, at, _)) in arrived.iter().enumerate() {
            if i == first || now - at > FRESH || !self.notify_may(*cue, Some(person)).1 || covered() {
                continue;
            }
            if let Some(notice) = notice(i) {
                desktop_notify::push(notice);
            }
        }
    }

    /// `cue` alone, by the same rules, with nothing shown (a flow that only plays a sound).
    pub(super) fn notify_sound_alone(&self, cue: Cue) {
        self.notify_alone(Played::Cue(cue));
    }

    /// The same of a sound of the person's own.
    pub(super) fn notify_file_alone(&self, path: std::path::PathBuf) {
        self.notify_alone(Played::File(path));
    }

    fn notify_alone(&self, sound: Played) {
        let cue = sound.cue();
        let snap = self.view();
        let settings = snap.settings.sounds.clone();
        let quiet = Quiet { windows: windows_quiet(), vrchat_busy: snap.launcher.me.as_ref().is_some_and(|me| me.status == orbiters_core::launcher::Status::Busy) };
        let mut last = LAST.locked();
        if allowed(cue, &settings, quiet, false, last.map(|t| t.elapsed())) {
            *last = Some(Instant::now());
            sound.play(settings.volume);
        }
    }

    /// Fallback helper when only `(cue, person)` is supplied: still emits a typed desktop notification card.
    #[allow(dead_code)]
    pub(super) fn notify_sound(&self, cue: Cue, person: Option<&str>) {
        let mut notice = desktop_notify::preview_notice(cue);
        if let Some(p) = person {
            notice.route = desktop_notify::social_user_route(p);
        }
        let _ = self.notify_sound_with(cue, person, notice);
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> SoundSettings {
        SoundSettings::default()
    }

    /// The event → sound mapping: what the person receives, what they send (never a boop), nothing else.
    #[test]
    fn each_event_has_its_sound() {
        let invite = Kind::Invite { world: "w".into(), location: "wrld_x:1".into(), message: String::new(), photo: None };
        let request = Kind::Request { message: String::new(), photo: Some("p".into()) };
        let boop = Kind::Boop { emoji: None };
        let alert = Kind::Alert { text: "is online".into() };
        assert_eq!(cue_of(&boop, Way::In), Some(Cue::Boop));
        assert_eq!(cue_of(&invite, Way::In), Some(Cue::Other));
        assert_eq!(cue_of(&request, Way::In), Some(Cue::Other));
        assert_eq!(cue_of(&alert, Way::In), Some(Cue::Other));
        assert_eq!(cue_of(&invite, Way::Out), Some(Cue::Sent));
        assert_eq!(cue_of(&request, Way::Out), Some(Cue::Sent), "with a picture too");
        assert_eq!(cue_of(&boop, Way::Out), None, "a boop sent makes no sound");
        assert_eq!(cue_of(&alert, Way::Out), None);
    }

    /// The switches: all off with the master, each on its own, nothing at zero volume.
    #[test]
    fn the_switches_are_respected() {
        let quiet = Quiet::default();
        for cue in Cue::ALL {
            assert!(allowed(cue, &on(), quiet, false, None), "{cue:?}");
            assert!(!allowed(cue, &SoundSettings { on: false, ..on() }, quiet, false, None), "{cue:?}");
            assert!(!allowed(cue, &SoundSettings { volume: 0.0, ..on() }, quiet, false, None), "{cue:?}");
        }
        let no_boop = SoundSettings { boop: false, ..on() };
        assert!(!allowed(Cue::Boop, &no_boop, quiet, false, None) && allowed(Cue::Other, &no_boop, quiet, false, None));
    }

    /// Never two sounds within the gap; after it, again.
    #[test]
    fn two_sounds_keep_their_distance() {
        let quiet = Quiet::default();
        assert!(!allowed(Cue::Other, &on(), quiet, false, Some(Duration::from_millis(400))));
        assert!(allowed(Cue::Other, &on(), quiet, false, Some(GAP)));
    }

    /// Do not disturb (Windows' or the VRChat status) and what is in front of the person keep what was received silent; the
    /// person's own send still answers.
    #[test]
    fn do_not_disturb_keeps_received_things_quiet() {
        for quiet in [Quiet { windows: true, vrchat_busy: false }, Quiet { windows: false, vrchat_busy: true }] {
            assert!(!allowed(Cue::Boop, &on(), quiet, false, None));
            assert!(!allowed(Cue::Other, &on(), quiet, false, None));
            assert!(!allowed(Cue::Message, &on(), quiet, false, None));
            assert!(allowed(Cue::Sent, &on(), quiet, false, None));
        }
        assert!(!allowed(Cue::Boop, &on(), Quiet::default(), true, None), "already looked at");
    }

    /// Of what came in together: one sound, the most personal kind, never a catch-up nor the conversation shown.
    #[test]
    fn one_sound_for_what_came_together() {
        let now = 10_000;
        let arrived = vec![("a".to_string(), Cue::Other, now - 5), ("b".to_string(), Cue::Boop, now - 3), ("c".to_string(), Cue::Other, now - 1)];
        assert_eq!(pick(&arrived, now, None), Some(("b".to_string(), Cue::Boop)));
        assert_eq!(pick(&arrived, now, Some("b")), Some(("c".to_string(), Cue::Other)));
        let old = vec![("a".to_string(), Cue::Boop, now - FRESH - 1)];
        assert_eq!(pick(&old, now, None), None, "a catch-up after a start is silent");
        assert_eq!(pick(&[], now, None), None);
    }

    /// The looked-at conversation lasts five seconds after the last word from the window.
    #[test]
    fn what_is_looked_at_expires() {
        *LOOKING.lock().unwrap() = Some(("usr_a".into(), Instant::now() + Duration::from_secs(5)));
        assert_eq!(looking().as_deref(), Some("usr_a"));
        *LOOKING.lock().unwrap() = Some(("usr_a".into(), Instant::now() - Duration::from_millis(1)));
        assert_eq!(looking(), None);
    }

    /// Batch 1222 item 3: every social sound trigger builds a typed desktop notification card payload + target route.
    #[test]
    fn every_sound_trigger_emits_typed_card_payload_and_route() {
        let cases = [
            (Kind::Boop { emoji: None }, Way::In, Cue::Boop, NotifyKind::Boop, "social-user:usr_kite"),
            (Kind::Message { text: "Hop in!\nSecond line".into() }, Way::In, Cue::Message, NotifyKind::Message, "social-user:usr_kite"),
            (
                Kind::Invite { world: "Starlight Rooftop".into(), location: "wrld_1:1".into(), message: String::new(), photo: None },
                Way::In,
                Cue::Other,
                NotifyKind::Invite,
                "social-user:usr_kite",
            ),
            (
                Kind::Request { message: "Can I join?".into(), photo: None },
                Way::In,
                Cue::Other,
                NotifyKind::InviteRequest,
                "social-user:usr_kite",
            ),
            (Kind::Alert { text: "Came online".into() }, Way::In, Cue::Other, NotifyKind::FriendAlert, "social-user:usr_kite"),
            (
                Kind::Invite { world: "Club".into(), location: "wrld_2:1".into(), message: String::new(), photo: None },
                Way::Out,
                Cue::Sent,
                NotifyKind::SentInvite,
                "social-user:usr_kite",
            ),
            (Kind::Request { message: String::new(), photo: None }, Way::Out, Cue::Sent, NotifyKind::SentRequest, "social-user:usr_kite"),
        ];
        for (kind, way, want_cue, want_kind, want_route) in cases {
            let (cue, notice) = notice_of_social("usr_kite", "Kite", &kind, way).expect("notice");
            assert_eq!(cue, want_cue);
            assert_eq!(notice.kind, want_kind);
            assert_eq!(notice.route, want_route);
            assert!(!notice.title.is_empty());
            assert!(!notice.subtitle.is_empty());
            assert!(!notice.subtitle.contains('\n'), "subtitle must be single-line");
        }
        // Preview cards cover all 6 Cues with non-empty titles, subtitles, and valid settings routes.
        for cue in Cue::ALL {
            let preview = desktop_notify::preview_notice(cue);
            assert_eq!(preview.cue, cue);
            assert!(!preview.title.is_empty());
            assert!(!preview.subtitle.is_empty());
            assert!(preview.route.starts_with("settings:voice.sounds-"));
        }
    }
}
