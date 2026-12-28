//! My devices' state as the window and the service share it (stream F of 2026-11-30, protocol v2): where this app stands among
//! the member's devices as its own verified log says, the other devices, a pairing in progress on either side, a start over
//! waiting, and the presses of Settings, My devices. The service's side is `controller/devices.rs`.

use orbiters_i18n::{fill, tr};
use serde::{Deserialize, Serialize};

/// What the window shows of this app among the member's devices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// The account's actor that made this view: a press carries it, and one made on an older view is refused.
    pub generation: u64,
    /// This device's id and name.
    pub this_id: String,
    pub this_name: String,
    /// The member's other devices, from this device's verified log (names as they publish them).
    pub devices: Vec<Shown>,
    /// This device asking to join: its pairing.
    #[serde(default)]
    pub joining: Option<Joining>,
    /// Devices asking to join (this one a member): those not compared yet and those being compared here.
    #[serde(default)]
    pub requests: Vec<Request>,
    /// A start over waiting its 24 hours.
    #[serde(default)]
    pub reset: Option<ResetView>,
    /// A code was emailed for this operation: the field to type it shows.
    #[serde(default)]
    pub code_for: Option<CodeOp>,
    /// Changes made here and not sent yet.
    #[serde(default)]
    pub not_synced: usize,
    /// Too many pairings failed or were cancelled this hour: a pause.
    #[serde(default)]
    pub paused: bool,
    /// A press is being carried out.
    pub busy: bool,
    /// The direct link (experimental): this device can only call out. `None` while the link does not run.
    #[serde(default)]
    pub this_link: Option<crate::device_link_view::LinkLine>,
    /// Whether Orbiters offers My devices to the account signed in (asked whatever the switch says; `None`: not known). The
    /// card shows when it does, or while the switch is on (so it can always be turned off: F14).
    #[serde(default)]
    pub offered: Option<bool>,
    /// This computer could not keep the devices' file: changes are not kept until it can.
    #[serde(default)]
    pub unsaved: bool,
    /// Changes Orbiters refused, each with what it is and why: listed, never blocking the others (B8).
    #[serde(default)]
    pub parked: Vec<Parked>,
    /// Changes from the other devices that wait to be applied here (no room for more hides at VRChat, or the local list could
    /// not be saved: B3).
    #[serde(default)]
    pub held_back: usize,
    /// Pictures of the other devices (experimental, stream P): `None` while it does not run.
    #[serde(default)]
    pub pictures: Option<PicturesView>,
    #[serde(default)]
    pub projects: Option<orbiters_project_sync::Snapshot>,
    /// How many sharp pictures of the other computers' projects came (another number: look at those kept again).
    #[serde(default)]
    pub project_pictures: u64,
    #[serde(default)]
    pub reconstruction: Option<orbiters_device_reconstruct::Snapshot>,
    /// The avatar worn, as it comes from another computer for Home.
    #[serde(default)]
    pub avatar: Option<orbiters_avatar_link::Snapshot>,
    /// Devices asking to use this one's VRChat sign-in, waiting for the person (sync 1130 S).
    #[serde(default)]
    pub vrchat_asks: Vec<VrchatAsk>,
    /// This device's key's code, as the others show it (sync 1130 S).
    #[serde(default)]
    pub this_code: String,
    /// A change of what other devices may use could not be kept: none gets this device's VRChat sign-in until it is.
    #[serde(default)]
    pub vrchat_blocked: bool,
    /// What other devices may use could not be read: why, in plain words (nothing is given or taken meanwhile).
    #[serde(default)]
    pub vrchat_trouble: Option<String>,
    #[serde(default)]
    pub vrchat_borrowed: bool,
    /// What this device did at VRChat for the others, the newest first; those removed since too.
    #[serde(default)]
    pub vrchat_deeds: Vec<ThroughDeed>,
    /// Whether Orbiters still offers My devices is being asked again (a refusal not confirmed, a check that failed): nothing
    /// new is applied, and nothing is done outside this app, until it answers (B5).
    #[serde(default)]
    pub checking: bool,
}

/// What the window shows of the other devices' pictures (Photos & captures, Settings' My devices). The list itself is a
/// file the service writes (`tiles_file`, read off the UI thread when `revision` moves); thumbnails land in `thumbs_dir`,
/// named by the picture's id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PicturesView {
    pub revision: u64,
    #[serde(default)]
    pub thumbs_revision: u64,
    pub tiles_file: String,
    /// The key the list is sealed under for this run (hex): never written down, given with the revision.
    #[serde(default)]
    pub tiles_key: String,
    pub thumbs_dir: String,
    /// Originals being fetched (or that failed, with why).
    #[serde(default)]
    pub fetching: Vec<Fetching>,
    /// The other devices, their names and how each is reached now.
    #[serde(default)]
    pub devices: Vec<PictureDevice>,
    #[serde(default)]
    pub mirror: MirrorView,
    /// More pictures than this device keeps of the others (the caps): some are left out.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetching {
    /// The picture's id (hex).
    pub id: String,
    pub done: u64,
    pub total: u64,
    pub failed: Option<FetchFail>,
    /// "Keep on this device" was asked (else: opened).
    #[serde(default)]
    pub keep: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FetchFail {
    /// "Direct connection not possible right now".
    NotDirect,
    Offline,
    NoSpace,
    Metered,
    /// No device has it any more.
    Gone,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureDevice {
    /// The device's id (hex of its key), as the tiles name their holders.
    pub key: String,
    pub name: String,
    pub reach: Reach,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reach {
    /// Reached on a direct path now: its pictures can come.
    Direct,
    /// Reached only through a relay: "direct connection not possible right now".
    NotDirect,
    #[default]
    Offline,
}

/// "Keep a copy of everything from my other devices here".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorView {
    pub on: bool,
    pub paused: bool,
    pub state: MirrorState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MirrorState {
    #[default]
    Idle,
    Copying { items: u32, of: u32, bytes: u64, of_bytes: u64 },
    /// Everything is here.
    Done { items: u32, bytes: u64 },
    /// What is missing waits for its device (offline, or not reachable directly): tried again every few minutes.
    Waiting { left: u32 },
    /// It does not fit: nothing started.
    NoRoom { needed: u64, free: u64 },
    /// The free space could not be known: nothing started.
    SizeUnknown,
    /// Waiting for a network that is not metered.
    Metered,
}

/// What the gallery asks of the other devices' pictures (ids in hex).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureAction {
    Seen(Vec<String>),
    Open(String),
    Keep(String),
    Cancel(String),
    Mirror(bool),
    Pause(bool),
}

/// A change not sent: its kind (`dismissed`, `invite`, `alert`, `device`, `link`, `dial`) and the server's reason.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parked {
    pub kind: String,
    pub why: String,
    /// What it is about, for the person: the friend of an alert, who sent an invite (empty when nothing to say).
    #[serde(default)]
    pub about: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Off in Settings.
    #[default]
    Off,
    /// Not offered here (this computer cannot keep the key safely, or Orbiters does not offer it to this member): nothing of My
    /// devices shows.
    Absent,
    /// Nobody signed in to Orbiters here.
    SignedOut,
    Connecting,
    /// The member has no devices yet: this one can be the first (with the emailed code).
    NoLog,
    /// The member has devices and this one is not among them: it asks to join from here, or starts over.
    Outside,
    Member,
    /// Removed by another device, or left: it keeps what it could read, and gets nothing newer.
    Removed,
    /// The history Orbiters shows does not match this device's: stopped, nothing lost here.
    Mismatch,
    /// The member's devices were reset by another device: stopped, nothing lost here.
    Replaced,
    /// Orbiters could not be reached, or refused: why, in plain words.
    Unavailable(String),
    /// Another copy of this computer (the same device key) writes too: this one writes nothing more; set it up again.
    Cloned,
}

/// Of what kind something done at VRChat for another device was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeedKind {
    Profile,
    Avatar,
    Favourites,
    Instance,
    Invite,
    InviteSelf,
    RequestInvite,
    AnswerInvite,
    Boop,
    /// The account's own note about someone.
    Note,
    Notification,
    JoinGroup,
    LeaveGroup,
    GroupPicture,
    RoleGiven,
    RoleTaken,
    NewRole,
    ChangeRole,
    DeleteRole,
    NewPost,
    DeletePost,
    /// One of the account's saved messages was written over, for the words of an invitation.
    SavedMessage,
    /// Of a later version.
    #[default]
    #[serde(other)]
    Other,
}

impl DeedKind {
    /// Whether it changed a group, or left it: said when it happens, not only in the list.
    pub fn of_a_group(self) -> bool {
        use DeedKind::*;
        matches!(self, LeaveGroup | GroupPicture | RoleGiven | RoleTaken | NewRole | ChangeRole | DeleteRole | NewPost | DeletePost)
    }
}

/// Something one device pressed that this one did at VRChat for it (batch 1239). A name that is not known is VRChat's id of it,
/// or empty where there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThroughDeed {
    /// Unix seconds.
    pub at: u64,
    /// The device's name then, which it gives itself; its key's code, which it cannot choose; and its id.
    pub device: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub id: String,
    /// Which action this is the line of ([`orbiters_core::vrchat_api::through::desk::Room::did`]).
    #[serde(default)]
    pub line: String,
    pub kind: DeedKind,
    #[serde(default)]
    pub person: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub role: String,
    /// The role's new name, where it was given one.
    #[serde(default)]
    pub now: String,
    /// The role manages or moderates the group.
    #[serde(default)]
    pub manages: bool,
    /// VRChat answered; otherwise it may not have been done.
    pub sure: bool,
    /// Its answer is still awaited.
    #[serde(default)]
    pub under_way: bool,
}

impl ThroughDeed {
    /// The device it was done for, with its code: a name alone may be another one's.
    pub fn by(&self) -> String {
        match (self.device.is_empty() || self.device == self.code, self.code.is_empty()) {
            (_, true) => self.device.clone(),
            (true, _) => self.code.clone(),
            _ => format!("{} ({})", self.device, self.code),
        }
    }

    /// What was done, as the person reads it.
    pub fn what(&self) -> String {
        let what = self.said();
        if self.manages { format!("{what} · {}", tr("a role that manages the group")) } else { what }
    }

    fn said(&self) -> String {
        use DeedKind::*;
        let with = |text: &str| fill(text, &[("person", &self.person), ("group", &self.group), ("role", &self.role), ("now", &self.now)]);
        let (person, group, role) = (!self.person.is_empty(), !self.group.is_empty(), !self.role.is_empty());
        match self.kind {
            Profile => tr("Changed your VRChat profile or status through this computer").into(),
            Avatar => tr("Changed your avatar through this computer").into(),
            Favourites => tr("Changed your VRChat favorites through this computer").into(),
            Instance => tr("Created an instance through this computer").into(),
            Invite if person => with(&tr("Invited {person}")),
            RequestInvite if person => with(&tr("Asked {person} for an invite")),
            Boop if person => with(&tr("Booped {person}")),
            Note if person => with(&tr("Wrote your note about {person}")),
            Note => tr("Wrote one of your notes about people").into(),
            Invite | RequestInvite | Boop | AnswerInvite => tr("Sent an invite, a request or a boop through this computer").into(),
            InviteSelf => tr("Invited you to an instance").into(),
            Notification => tr("Hid a VRChat notification through this computer").into(),
            SavedMessage => tr("Wrote over one of your saved VRChat messages for an invitation").into(),
            JoinGroup if group => with(&tr("Joined the group {group}")),
            JoinGroup => tr("Joined a VRChat group").into(),
            LeaveGroup if group => with(&tr("Left the group {group}")),
            GroupPicture if group => with(&tr("Changed the pictures of the group {group}")),
            RoleGiven if person && group && role => with(&tr("Gave {person} the role {role} in {group}")),
            RoleTaken if person && group && role => with(&tr("Took the role {role} from {person} in {group}")),
            NewRole if group && role => with(&tr("Created the role {role} in {group}")),
            ChangeRole if group && role && !self.now.is_empty() => with(&tr("Changed the role {role} in {group}, now called {now}")),
            ChangeRole if group && role => with(&tr("Changed the role {role} in {group}")),
            DeleteRole if group && role => with(&tr("Deleted the role {role} in {group}")),
            NewPost if group => with(&tr("Posted in the group {group}")),
            DeletePost if group => with(&tr("Deleted a post in the group {group}")),
            LeaveGroup | GroupPicture | RoleGiven | RoleTaken | NewRole | ChangeRole | DeleteRole | NewPost | DeletePost => tr("Changed something in a VRChat group through this computer").into(),
            Other => tr("Changed something on VRChat through this computer").into(),
        }
    }
}

/// Another device of the member.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub id: String,
    pub name: String,
    pub platform: String,
    /// How the direct link (experimental) reaches it, once known; `None` while the link does not run.
    #[serde(default)]
    pub link: Option<crate::device_link_view::LinkLine>,
    /// It may use this device's VRChat sign-in without asking ("Always", sync 1130 S).
    #[serde(default)]
    pub vrchat_always: bool,
    /// It uses VRChat through this device now (batch 1239): read here, with this one's sign-in, for its pages.
    #[serde(default)]
    pub vrchat_through: bool,
    /// It may use nothing of this device's VRChat: the person stopped it here, or removed it once.
    #[serde(default)]
    pub vrchat_refused: bool,
    /// The last VRChat sign-in between it and this device that was not taken.
    #[serde(default)]
    pub hand_over: Option<HandOver>,
    #[serde(default)]
    pub history: Option<orbiters_records::HistoryState>,
    /// The code of its key (sync 1130 S): shown beside its name, and on that device as its own.
    #[serde(default)]
    pub code: String,
    /// Another of the member's devices has a name that looks the same.
    #[serde(default)]
    pub look_alike: bool,
    /// Another of the member's devices shows the same code (round 3 S03).
    #[serde(default)]
    pub conflict: bool,
}

/// A VRChat sign-in that went from one of the member's devices to another and was not taken there (batch 1239).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandOver {
    /// This device is the one that could not take it (else: the device of the row).
    pub here: bool,
    pub why: NotTaken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotTaken {
    /// VRChat does not accept that sign-in on this computer.
    Refused,
    /// VRChat asks for a second step there.
    SecondStep,
    /// Something passing: it is tried again by itself.
    Passing,
}

/// This device's own pairing, as the new device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joining {
    pub sid: String,
    /// The device that compares with this one, once one does.
    pub approver: Option<String>,
    /// The code, once both values are known: the other device shows the same.
    pub code: Option<String>,
    /// Same code was pressed here.
    pub confirmed: bool,
    /// The pairing stopped (a value changed, cancelled, expired): start again.
    pub broken: bool,
}

/// A device asking to join, as a member sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub sid: String,
    pub id: String,
    pub name: String,
    pub platform: String,
    /// The code, once compared: the new device shows the same.
    pub code: Option<String>,
    /// Comparing started here, its answer not in yet.
    pub comparing: bool,
    /// Add was pressed here: written as soon as the new device confirmed too.
    pub added: bool,
}

/// A start over waiting: which device asked (its claimed name, its id's start), when it takes effect, and whether it is this one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetView {
    pub name: String,
    pub short_id: String,
    /// Unix ms.
    pub effective_at: u64,
    pub own: bool,
    /// The request's genesis (base64url): the answer names the request it was shown (F11).
    #[serde(default)]
    pub genesis: String,
}

/// What an emailed code confirms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodeOp {
    /// This device as the member's first.
    Genesis,
    /// Start over from this device.
    Reset,
}

/// A press in Settings, My devices, made on the view of `generation`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub generation: u64,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Email the code for this operation.
    RequestCode(CodeOp),
    /// The code typed: the first device, or a start over.
    EnterCode(CodeOp, String),
    /// Ask to join from this device (a new pairing; an earlier one stops).
    Join,
    /// A member starts comparing with a device asking to join (its pairing's id).
    Compare(String),
    /// The new device's person: the code shown for this pairing is the same (F11: the pairing and the code shown).
    SameCode { sid: String, code: String },
    /// The member's person: add the device of this pairing, whose code was shown (once it confirmed too).
    Add { sid: String, code: String },
    /// Stop a pairing (either side).
    Cancel(String),
    /// Remove another device (a new key for the others).
    Remove(String),
    /// Leave the member's devices from this one.
    Leave,
    /// The waiting start over shown (its genesis): "It was me" (true) or "This was not me" (false).
    AnswerReset { accept: bool, genesis: String },
    /// Out of a stopped or removed state: this device starts again here with a new key; what it kept for this account goes.
    Forget,
    Rename(String),
    Retry,
    /// The other devices' pictures (stream P): never changes the account, never refused for an older view.
    Pictures(PictureAction),
    Projects(orbiters_project_sync::Command),
    /// The projects page's: the sharp pictures of what it shows now, by name (`orbiters_project_sync::pictures`). No press either.
    ProjectPictures(Vec<[u8; 32]>),
    /// Home's, about the avatar worn: no press either.
    Avatar(orbiters_avatar_link::Command),
    Reconstruct(orbiters_device_reconstruct::Command),
    /// The person's answer to the question shown (sync 1130 S): its id (one device's one request, for one VRChat account), and
    /// the answer. A press made on an older question answers nothing.
    /// It names the question's id AND the code and account the question showed: a press made on anything else answers nothing.
    VrchatAnswer { question: String, code: String, account: String, consent: Consent },
    /// A device may use nothing of this one's VRChat any more, sign-in or pages, until [`Action::VrchatAllow`].
    VrchatStop(String),
    VrchatAllow(String),
    /// That device's VRChat sign-in is to be tried here again now (it was refused here: batch 1239).
    VrchatTryAgain(String),
    /// The store of what other devices may use could not be read: start it again (every grant gone; this device takes no
    /// session from the others until the person signs in here).
    VrchatReset,
}

/// The person's answer to "Let <device> use your VRChat sign-in?" (sync 1130 S).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Consent {
    Always,
    ThisTime,
    No,
}

/// A device asking to use this one's VRChat sign-in, waiting for the person (sync 1130 S).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrchatAsk {
    /// The question's id: what the answer names.
    pub question: String,
    /// The asking device's id.
    pub id: String,
    /// Its name (its own text, cleaned), platform and the code of its key (shown on that device too).
    pub name: String,
    pub platform: String,
    pub code: String,
    /// Another of the member's devices has a name that looks the same.
    pub look_alike: bool,
    /// The VRChat account it would get (its display name).
    pub account: String,
    /// Another of the member's devices shows the same code: it cannot be approved (round 3 S03).
    #[serde(default)]
    pub conflict: bool,
    /// The session is VRCX's: Sign out everywhere does not end it.
    #[serde(default)]
    pub borrowed: bool,
}

/// This computer's kind, as the API names it.
pub fn platform() -> &'static str {
    if cfg!(windows) {
        "windows" // i18n: not shown (an API value)
    } else if cfg!(target_os = "macos") {
        "macos" // i18n: not shown (an API value)
    } else {
        "linux" // i18n: not shown (an API value)
    }
}

/// The name this device goes by: the one chosen, else the computer's.
pub fn name_of(chosen: &str) -> String {
    let chosen = chosen.trim();
    if !chosen.is_empty() {
        return chosen.chars().take(64).collect();
    }
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).ok().or_else(computer_name).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| tr("This computer").to_string()).chars().take(64).collect() // i18n: not shown (variable names)
}

/// A Mac's own name for itself (System Settings › General › Sharing, "Computer name"): a Mac has no `COMPUTERNAME`, and a
/// program started from Finder no `HOSTNAME`, so every Mac was "This computer" (Mac pass 2026-12-02). Asked once.
#[cfg(target_os = "macos")]
fn computer_name() -> Option<String> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let out = std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
        let name = String::from_utf8(out.stdout).ok()?.trim().to_string();
        (out.status.success() && !name.is_empty()).then_some(name)
    })
    .clone()
}

#[cfg(not(target_os = "macos"))]
fn computer_name() -> Option<String> {
    None
}

/// A platform as people say it.
pub fn platform_name(platform: &str) -> String {
    match platform {
        "windows" => "Windows".into(), // i18n: not shown (a product's name)
        "macos" => "macOS".into(), // i18n: not shown (a product's name)
        "linux" => "Linux".into(), // i18n: not shown (a product's name)
        "ios" => "iPhone".into(), // i18n: not shown (a product's name)
        "android" => "Android".into(), // i18n: not shown (a product's name)
        _ => tr("Browser").to_string(),
    }
}

/// "482913" as "482 913".
pub fn spaced(code: &str) -> String {
    format!("{} {}", code.get(..3).unwrap_or(""), code.get(3..).unwrap_or(""))
}

#[cfg(test)]
mod name_tests {
    /// Mac pass (2026-12-02): a chosen name wins; with none, a Mac goes by its own computer name, never "This computer" (a Mac
    /// has no `COMPUTERNAME`, and the app started from Finder no `HOSTNAME`).
    #[test]
    fn a_device_goes_by_its_chosen_name_else_the_computer_s() {
        assert_eq!(super::name_of("  Studio  "), "Studio");
        #[cfg(target_os = "macos")]
        assert!(super::computer_name().is_some_and(|n| !n.trim().is_empty()), "a Mac always has a computer name");
    }
}
