//! N4N0 as a VRChat launcher: the shared shapes between the data side (friends, invites, boops, launching) and the
//! Home page that draws them (REQUEST10). This file is the contract of the `core` and `ui` streams: the page reads a
//! [`LauncherState`] and sends [`Action`]s; [`sample`] is a set of made-up people to draw without any account.
//!
//! Times are Unix seconds (UTC). Picture fields are URLs as VRChat gives them (empty when there is none); the
//! controller turns them into cached textures. Nothing here talks to the network.
use serde::{Deserialize, Serialize};

pub use crate::vrchat_api::InstanceAccess;

/// Where the friends come from, which decides what is possible ([`Possible`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// Nothing to show yet: no VRChat sign-in and no VRCX / VRCNext data found.
    #[default]
    Nothing,
    /// The VRChat account signed in in N4N0 (Settings > VRChat account), kept live through VRChat's pipeline.
    SignedIn { user_id: String, name: String },
    /// A copy of VRCX's or VRCNext's own database: names, pictures, last seen, favourite groups, notes, and who is in game
    /// where with which status as their own event log last said it (stream V). `read_at`: the newest moment that app wrote
    /// what was read ("as of"). `following`: that app runs and keeps writing, so the copy follows VRChat as closely as its
    /// files do; else it is a copy of `read_at`, said so.
    Database {
        app: DatabaseApp,
        read_at: i64,
        #[serde(default)]
        following: bool,
        /// The VRChat account the copy is of (`usr_…`); empty when that app does not say.
        #[serde(default)]
        account: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DatabaseApp { Vrcx, Vrcx0, VrcNext, Vrcx0Nanashi }

/// What the page can offer right now. Everything that reaches VRChat needs [`Source::SignedIn`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Possible {
    /// Status, status text and location are live (pipeline) rather than a last-known copy.
    pub live_status: bool,
    pub invites: bool,
    pub request_invite: bool,
    pub boop: bool,
    /// VRChat is installed and can be started (or is running and can be sent somewhere).
    pub play: bool,
}

/// VRChat's own status, the coloured dot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// "join me", blue.
    JoinMe,
    /// "online" / "active", green.
    Active,
    /// "ask me", orange.
    AskMe,
    /// "busy" / "do not disturb", red.
    Busy,
    #[default]
    Offline,
}

/// Which section of the list a friend falls in, besides their favourite groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    /// In the game.
    InGame,
    /// Not in the game, but active on the website or the companion app.
    Website,
    #[default]
    Offline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    /// Windows (`standalonewindows`).
    Pc,
    /// Quest / Android (`android`).
    Android,
    Ios,
    /// The website or the companion app.
    Web,
    #[default]
    Unknown,
}

/// VRChat's trust rank, which colours the name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rank {
    #[default]
    Visitor,
    NewUser,
    User,
    KnownUser,
    TrustedUser,
}

/// A world instance someone is in or is invited to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// `wrld_…`.
    pub world_id: String,
    /// Empty until the world's name is known.
    pub world_name: String,
    /// World thumbnail, empty until known.
    pub world_picture: String,
    /// The full instance id after the `:` (`12345~friends(usr_…)~region(eu)`), exactly as VRChat gave it.
    pub instance_id: String,
    pub access: InstanceAccess,
    /// `us`, `use`, `eu`, `jp`; empty when not said.
    pub region: String,
}

/// Where a friend is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Whereabouts {
    World(Place),
    /// In the game, in a private (invite / hidden) instance.
    Private,
    /// Between two worlds.
    Traveling,
    /// On the website or the companion app.
    Website,
    #[default]
    Offline,
    /// The source does not say (a database copy).
    Unknown,
}

/// How a person's profile looks on their row and in the modal ("profile customizations").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// Picture behind the row and at the top of the modal; empty: none.
    pub banner: String,
    /// VRChat's banner colour (`bannerType` `color`), RGB; drawn when there is no banner picture.
    pub banner_colour: Option<[u8; 3]>,
    /// VRChat's nameplate decoration (an inventory item's picture, drawn behind the row); empty: none.
    pub nameplate: String,
    /// VRChat's icon frame (an inventory item's picture, drawn around the icon); empty: none.
    pub icon_frame: String,
    /// The small round picture: VRChat's chosen icon, else the profile picture override, else the avatar's picture.
    pub icon: String,
    pub rank: Rank,
    /// VRC+ supporter (VRChat shows a badge).
    pub supporter: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    /// `usr_…`.
    pub id: String,
    pub name: String,
    pub look: Look,
    pub status: Status,
    /// Their own status line ("Ask Me - orb orb orb"); may be empty.
    pub status_text: String,
    pub presence: Presence,
    pub whereabouts: Whereabouts,
    pub platform: Platform,
    /// Last time seen online, when known.
    pub last_seen: Option<i64>,
    /// The account's own private note about them.
    pub note: String,
    /// Ids of the favourite groups ([`FriendGroup::id`]) they are in.
    pub favourite_groups: Vec<String>,
    /// When a boop / an invite request to them is allowed again (our own per-person cool-down); `None`: now.
    pub boop_ready_at: Option<i64>,
    pub request_ready_at: Option<i64>,
    /// Only that they are a friend, and in which section, is known now: the account lists them and no page of the friends list gave
    /// them ([`crate::launcher_feed::listed_only`]). The rest is as they were known before, or empty; never where they are.
    #[serde(default)]
    pub only_listed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupKind {
    /// A favourite friend group ("friend playlist"), with its own name.
    Favourite,
    InGame,
    Website,
    Offline,
    /// The VRChat accounts of organisations and bots ([`crate::service_accounts`]), whatever their presence: last, under
    /// Offline, and in no other section (batch 1205).
    Service,
}

/// One section of the list, in the order to draw: the account's favourite groups first (in VRChat's order), then in
/// game, on the website, offline, and the service accounts last. A favourite friend appears in their favourite group and in their presence section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FriendGroup {
    /// VRChat's group name (`group_0`…) for favourites; `in-game` / `website` / `offline` / `service` for the others.
    pub id: String,
    /// Shown name ("noice bois"); empty for the presence sections (the page names them in its language).
    pub name: String,
    pub kind: GroupKind,
    /// Friend ids in the order to draw.
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Badge {
    pub id: String,
    pub name: String,
    pub description: String,
    pub picture: String,
}

/// Something of VRChat's inventory worn on a profile (batch 1239): a frame around the icon, a nameplate, an effect over the
/// card. Each is a still picture and, for one that moves, an animated one, played after a short one that plays once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decoration {
    /// The still picture; empty: it only moves (its first frame then stands for it).
    pub still: String,
    /// The one that moves, over and over; empty: it never does.
    pub moving: String,
    /// The one played once before it, and how long it lasts; empty: none.
    pub intro: String,
    pub intro_ms: u32,
    /// A nameplate's colours, from its left to its right.
    pub colours: Option<[[u8; 3]; 2]>,
}

/// What a person wears on their profile; what VRChat does not name, or of a kind not known here, stays `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worn {
    pub icon_frame: Option<Decoration>,
    pub nameplate: Option<Decoration>,
    pub effect: Option<Decoration>,
}

/// A group on someone's profile, as VRChat shows it to the account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonGroup {
    pub id: String,
    pub name: String,
    pub short_code: String,
    pub discriminator: String,
    pub icon: String,
    pub banner: String,
    pub members: Option<u32>,
    /// `usr_…`; empty when VRChat did not say.
    pub owner: String,
    /// The one they represent (on their nameplate in the game).
    pub represented: bool,
    /// The account is in it too.
    pub shared: bool,
}

impl PersonGroup {
    /// Whether the account `me`, whose own group list this is of, may leave it: never one it owns, nor one whose owner is not known.
    pub fn leavable(&self, me: &str) -> bool {
        crate::vrchat_accounts::is_user_id(&self.owner) && self.owner != me
    }
}

/// The groups of the profile open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum PersonGroups {
    /// Not asked (no VRChat session here, or not yet).
    #[default]
    Unread,
    Reading,
    /// Every one VRChat shows; none: they are in none, or keep them to themselves.
    Shown(Vec<PersonGroup>),
    /// VRChat did not give them: why, in the page's language.
    Failed(String),
}

/// A group the account is leaving, and how far that is ([`Action::LeaveGroup`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaving {
    pub group: String,
    pub step: LeaveStep,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeaveStep {
    /// Behind others (they go one at a time, at VRChat's pace).
    Waiting,
    Sending,
    Left,
    /// Still in it: why, in the page's language.
    Refused(String),
}

impl LeaveStep {
    pub fn under_way(&self) -> bool {
        matches!(self, LeaveStep::Waiting | LeaveStep::Sending)
    }
}

/// Everything the profile modal shows. Fields the source does not give stay empty / `None`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub friend: Friend,
    pub pronouns: String,
    pub bio: String,
    pub links: Vec<String>,
    /// ISO 639-3 codes from VRChat's `language_` tags (`eng`, `jpn`).
    pub languages: Vec<String>,
    pub badges: Vec<Badge>,
    /// They are 18 or older, as VRChat checked and as they chose to show it.
    #[serde(default)]
    pub adult: bool,
    /// Large profile picture (override or avatar picture).
    pub picture: String,
    /// `YYYY-MM-DD`.
    pub date_joined: String,
    /// Since when they are friends with the account, when known.
    pub friends_since: Option<i64>,
    pub mutual_friends: Option<u32>,
    pub mutual_groups: Option<u32>,
    /// The details are still being read; the page shows `friend` meanwhile.
    pub loading: bool,
    /// They are not a friend of the account ([`Action::OpenPerson`]): where they are and their status are not theirs to see.
    #[serde(default)]
    pub stranger: bool,
    /// What only the window shows, read once it is open ([`Action::ProfileMore`]).
    #[serde(default)]
    pub worn: Worn,
    #[serde(default)]
    pub groups: PersonGroups,
}

impl Profile {
    /// A copy without the groups, of which there may be hundreds (a window makes one a frame).
    pub fn without_groups(&self) -> Self {
        Self {
            friend: self.friend.clone(),
            pronouns: self.pronouns.clone(),
            bio: self.bio.clone(),
            links: self.links.clone(),
            languages: self.languages.clone(),
            badges: self.badges.clone(),
            adult: self.adult,
            picture: self.picture.clone(),
            date_joined: self.date_joined.clone(),
            friends_since: self.friends_since,
            mutual_friends: self.mutual_friends,
            mutual_groups: self.mutual_groups,
            loading: self.loading,
            stranger: self.stranger,
            worn: self.worn.clone(),
            groups: PersonGroups::Unread,
        }
    }
}

/// A VRChat `group.announcement` notification (`NotificationV2` or v1 fallback).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupAnnouncement {
    pub id: String,
    pub group_id: String,
    pub group_name: String,
    pub group_icon: String,
    pub title: String,
    /// Announcement message; when [`Self::group_photo`] is true, the trailing `[Group photo]` marker is stripped.
    pub message: String,
    pub author_id: String,
    pub author_name: String,
    pub received_at: i64,
    #[serde(default)]
    pub group_photo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InviteKind {
    /// They invite the account to their instance: "accept and play".
    Invite,
    /// They ask the account for an invite.
    Request,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Invite {
    /// VRChat's notification id (`not_…`).
    pub id: String,
    pub kind: InviteKind,
    pub from_id: String,
    pub from_name: String,
    pub from_icon: String,
    /// The instance invited to ([`InviteKind::Invite`]); `None` for a request.
    pub place: Option<Place>,
    pub message: String,
    pub received_at: i64,
    /// The picture VRChat carried with it (a VRChat Plus photo invite, `details.imageUrl`): an address on VRChat's own
    /// servers ([`crate::launcher_feed::vrchat_picture`]), someone else's picture, shown small and never opened on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Boop {
    pub id: String,
    pub from_id: String,
    pub from_name: String,
    pub from_icon: String,
    /// VRChat's emoji id when the boop carried one, else `None` (a plain boop).
    pub emoji: Option<String>,
    pub received_at: i64,
}

/// An emoji a boop can carry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoopEmoji {
    /// What to send (VRChat's id).
    pub id: String,
    /// What to show: a picture URL, or empty when `glyph` is used.
    pub picture: String,
    /// A Unicode stand-in when there is no picture.
    pub glyph: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchMode {
    #[default]
    Vr,
    Desktop,
}

/// What the game is doing now, for the Play buttons.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Game {
    #[default]
    NotRunning,
    /// Started by us a moment ago and not yet in a world.
    Starting(LaunchMode),
    /// Running (whoever started it); a Play then sends it to the destination instead of starting a second one.
    Running(LaunchMode),
    /// VRChat was not found on this computer.
    NotInstalled,
    /// A Mac without what runs VRChat there ([`crate::obelisk`]).
    NoEngine,
}

/// Setting VRChat up on a Mac ([`crate::obelisk`]), from the press of "Install & play VRChat" to the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EngineSetup {
    /// What runs VRChat on a Mac is coming, this much of it.
    Downloading { percent: u8 },
    /// It is checked (whose signature it carries) and put in place.
    Installing,
    /// The person signs in to Steam: this address, shown as a QR code, is read with the Steam app on their phone.
    SignIn { qr_url: String },
    /// Steam is asked what to download, or the files there are read.
    Checking,
    /// The engine downloads (`game` false) or VRChat does (`game` true), this much when it is known.
    Game { game: bool, percent: Option<u8> },
    Failed(String),
}

/// One of VRChat's local profiles (`--profile=N`, REQUEST15 7a): each keeps its own signed-in account, so several
/// VRChats run side by side only on different profiles.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    /// VRChat's `--profile` number (0: the default, a start without `--profile`).
    pub profile: u32,
    /// The account last seen signed in on it (its VRChat log said so), when known.
    pub account: Option<String>,
    /// A VRChat runs on it now, in this mode.
    pub running: Option<LaunchMode>,
    /// Started from here a moment ago and not yet seen running.
    pub starting: Option<LaunchMode>,
    /// The VRChat on it is the assistant's (the add-on's), not the person's.
    pub assistant: bool,
}

/// What a status can be set to from here: VRChat's four ("offline" is not one a person picks).
pub const SETTABLE_STATUSES: [Status; 4] = [Status::JoinMe, Status::Active, Status::AskMe, Status::Busy];
/// VRChat's limits on the account's own words (its website and VRCX hold the same): status text, bio.
pub const STATUS_TEXT_MAX: usize = 32;
pub const BIO_MAX: usize = 512;
/// And on the note it keeps for the account about someone (VRChat's own field stops there).
pub const NOTE_MAX: usize = 256;

/// The account's banner, as VRChat's profile has it (`bannerType`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum BannerChoice {
    /// A colour (`bannerColor`, RGB).
    #[default]
    Colour,
    /// The avatar's own picture.
    Avatar,
    /// A picture of the account's VRChat gallery (`bannerCustomUrl`).
    Custom,
}

/// A picture of the account's own (an icon or a gallery picture uploaded in VRChat).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnPicture {
    /// `file_…`.
    pub id: String,
    /// The file's latest version, as VRChat names it for `userIcon` / `bannerCustomUrl`.
    pub url: String,
}

/// Which list of the account's own pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureKind {
    /// VRChat's icons (`/files?tag=icon`): the profile picture.
    Icons,
    /// VRChat's gallery (`/files?tag=gallery`): the banner.
    Gallery,
}

/// What of the account's own profile is being changed (one at a time; REQUEST15 7b).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfilePart { Status, StatusText, Bio, Picture, Banner }

/// A change of the account's own profile, sent only on the person's own press.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ProfileEdit {
    Status(Status),
    StatusText(String),
    Bio(String),
    /// A picture of [`PictureKind::Icons`] by its URL; empty: the avatar's picture again.
    Picture(String),
    Banner { choice: BannerChoice, colour: Option<[u8; 3]>, custom: String },
}

impl ProfileEdit {
    pub fn part(&self) -> ProfilePart {
        match self {
            ProfileEdit::Status(_) => ProfilePart::Status,
            ProfileEdit::StatusText(_) => ProfilePart::StatusText,
            ProfileEdit::Bio(_) => ProfilePart::Bio,
            ProfileEdit::Picture(_) => ProfilePart::Picture,
            ProfileEdit::Banner { .. } => ProfilePart::Banner,
        }
    }
}

/// How the last change of a part went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Saving {
    Saving(ProfilePart),
    Saved(ProfilePart),
    /// Not changed at VRChat: why, in the page's language.
    Failed(ProfilePart, String),
}

/// The account's own profile as Home's card edits it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MyProfile {
    /// The account's recent status texts, newest first, as VRChat keeps them (`statusHistory`), when it said them.
    #[serde(default)]
    pub recent_texts: Vec<String>,
    /// Read from VRChat (`launcher_mine`): until then the card holds a placeholder (made by a list or a change) whose
    /// empty bio is not the account's, and no bio can be saved from it.
    #[serde(default)]
    pub loaded: bool,
    pub bio: String,
    pub banner: BannerChoice,
    pub banner_colour: Option<[u8; 3]>,
    /// The gallery picture of [`BannerChoice::Custom`].
    pub banner_custom: String,
    /// The chosen icon (`userIcon`); empty: the avatar's picture shows.
    pub icon: String,
    /// The avatar's own picture (what shows without an icon, and the Avatar banner).
    pub avatar_picture: String,
    /// VRC+: own icons and gallery pictures are VRC+'s.
    pub supporter: bool,
    /// The account's icons and gallery pictures, once asked for (`None`: not read yet).
    pub icons: Option<Vec<OwnPicture>>,
    pub gallery: Option<Vec<OwnPicture>>,
    /// Reading one of the lists now.
    pub listing: Option<PictureKind>,
    /// A list that could not be read, and why (said in its chooser, with its own Try again).
    #[serde(default)]
    pub list_failed: Option<(PictureKind, String)>,
    pub saving: Option<Saving>,
    /// Another change is allowed from then on (Unix seconds): VRChat refuses changes in quick succession.
    pub next_change_at: Option<i64>,
    /// How many changes were answered (saved or not) so far: the page knows when its own press is answered.
    pub answered: u64,
}

/// What the page sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Start VRChat (or, when it runs, go to `destination`).
    Play { mode: LaunchMode, destination: Option<Place> },
    /// Start a VRChat on this profile, beside any running on others; never a second one on the same profile.
    PlayOn { mode: LaunchMode, profile: u32 },
    /// [`Action::PlayOn`] right into `destination` (Home's Where, REQUEST20 2): the instance's link goes to VRChat as it
    /// starts on `profile`. Never sent to a VRChat already running on that profile.
    PlayAt { mode: LaunchMode, profile: u32, destination: Place },
    /// Change the account's own profile (status, its text, bio, picture, banner) at VRChat.
    EditProfile(ProfileEdit),
    /// Read the account's own icons or gallery pictures, to choose among.
    ListPictures(PictureKind),
    /// Read the account's own profile (bio, icon, banner) for Home's card.
    ReadMine,
    /// Read the account's own boop emojis (uploaded, inventory) for the boop choice (batch 1215): at most once an hour.
    AccountEmojis,
    /// Send the VRChat that runs or starts here to `destination`; none is ever started for it.
    JoinRunning { mode: LaunchMode, destination: Place },
    /// Accept an invite and play it in that mode (or send the running game there).
    AcceptInvite { invite: String, mode: LaunchMode },
    /// Accept an invite into the VRChat that runs or starts here; none is ever started for it.
    AcceptInviteRunning { invite: String, mode: LaunchMode },
    /// [`Action::AcceptInvite`] starting VRChat on `profile` (Home's Where, REQUEST20 2): the same one accept per invite,
    /// the same card going and coming back, the same hide at VRChat once there.
    AcceptInviteOn { invite: String, mode: LaunchMode, profile: u32 },
    /// Hide an invite / request / boop here (and mark it seen at VRChat when signed in).
    Dismiss { id: String },
    /// Home's "Dismiss all" over the boops received (batch 1203): each of these boops put away here, as its own cross would (nothing
    /// is sent to VRChat for a boop). Invite requests are not among them: theirs is hidden at VRChat, which no Undo takes back.
    DismissBoops { ids: Vec<String> },
    /// Its Undo, for a few seconds after: those boops back on the list, no longer put away.
    UndoDismiss { ids: Vec<String> },
    RequestInvite { to: String },
    /// Boop; `emoji` from [`LauncherState::boop_emojis`], `None` for a plain boop.
    Boop { to: String, emoji: Option<String> },
    /// Invites `to` into the instance the account is in now (Social, batch 1201 D), with `message` when there is one: one of
    /// VRChat's twelve saved invite messages carries it (written into one first when none says it, as VRChat lets each
    /// change once an hour).
    Invite { to: String, message: Option<String> },
    /// An invite request carrying `message`, in one of VRChat's saved request messages as for [`Action::Invite`].
    RequestInviteSaying { to: String, message: String },
    /// An invite (`invite`) or an invite request with a picture (VRChat Plus): the file at `picture`, on this computer, is
    /// read, made a PNG of at most VRChat's size without its metadata (the file itself untouched), and sent to VRChat with
    /// the request on this press only (Social, batch 1201 D round 3). `message` as for [`Action::Invite`].
    InviteWithPicture { to: String, invite: bool, message: Option<String>, picture: std::path::PathBuf },
    /// The account's own note about `to`, kept by VRChat for it alone; empty takes it away.
    SetNote { to: String, note: String },
    /// Try again to go to the place that was not delivered ([`Joining`]).
    JoinAgain,
    /// Give that place up.
    ForgetJoining,
    /// Take a profile that does not run off Home's choice: what is remembered of it here goes (VRChat's own sign-in on it stays).
    ForgetProfile { profile: u32 },
    /// On a Mac where the game is started by hand in another app: open that app.
    OpenEngine,
    /// On a Mac where VRChat is not set up: get what runs it, sign in to Steam, download VRChat, then play it on `profile`.
    InstallEngine { profile: u32 },
    /// The start Easy Anti-Cheat stopped ([`LauncherState::start_held`]): made again, as it was asked for.
    StartAgain,
    /// Put away: it is not made again by itself either.
    GiveUpStart,
    /// Open Easy Anti-Cheat's own installer, which repairs it (only ever on a press).
    RepairAntiCheat,
    /// On a Mac: move the engine's damaged start record `file` ([`StartTrouble`]) out of its records, kept aside.
    SetAsideRecord { file: String },
    /// On a Mac: the VRChat of Game session `session`, which Home showed as having lost its picture for good
    /// ([`LauncherState::picture_lost`]): quit that very session and start it again as it was started, through the one
    /// start (checked again first; nothing for a healthy game, nor for another session's).
    RestartLostGame { session: String },
    /// On a Mac: install what VRChat's engine is made of again ([`LauncherState::engine_trouble`]).
    RepairEngine,
    /// On a Mac: ask the engine what VR there has and lacks (`vr status`); the answer arrives in [`LauncherState::vr`].
    LookVr,
    /// On a Mac: put VR's parts on this Mac or on the headset, or take them off.
    VrJob(crate::mac_vr::VrJob),
    /// On a Mac: pair a headset with this Mac over Wi-Fi (macOS may ask about the network from here on), the digits it shows, and give that up.
    PairVr,
    PairVrCode(crate::mac_vr::PairCode),
    StopPairVr,
    /// On a Mac: a paired headset, by its id, is not let in any more.
    ForgetVr { id: String },
    /// On a Mac: give up a start in the headset whose game is not up yet.
    StopVrStart,
    /// Closes the VRChat Home started, to play in the headset instead.
    CloseForVr,
    /// Open the profile modal; the details arrive in [`LauncherState::profile`].
    OpenProfile { id: String },
    /// The same for someone who is no friend of the account (met in an instance, a group's member), by the name they were
    /// shown with.
    OpenPerson { id: String, name: String },
    /// The window of the profile open shows: read what only it shows, their groups and what they wear (batch 1239).
    ProfileMore { id: String },
    /// Leave `group` with the signed-in account (batch 1239): asked for one after the other, whatever closes meanwhile; how
    /// each goes is in [`LauncherState::leaving`]. Never one the account owns: read again right before it is sent.
    LeaveGroup { group: String },
    CloseProfile,
    /// Read everything again now (the pipeline keeps it live otherwise).
    Refresh,
    /// `action`, pressed on the list of the VRChat account `account` (the user id of [`Source::SignedIn`] on show at the
    /// press). Whatever reaches a person or VRChat (a boop, a request, an accepted invite, a hide, an invite to
    /// oneself) goes out only with that same account's session, checked again right before it is sent.
    As { account: String, action: Box<Action> },
}

/// The outcome of the last action, shown briefly by the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Notice {
    Sent { to: String, action: SentKind },
    /// Already done too recently for this person; allowed again at that time.
    CoolingDown { to: String, until: i64 },
    /// A text in the page's language, ready to show.
    Error(String),
    /// A boop or an invite request to `to` that did not go (or may not have): the page takes back its "Sent" and shows
    /// `text`, in the page's language.
    Failed { to: String, action: SentKind, text: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SentKind { Boop, RequestInvite, Launch, Join, Invite, Note }

/// Whom what VRChat said of an account was verified for: the Orbiters identity's epoch, the member (a digest of the
/// environment and their id: never anything else) and the VRChat account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VerifiedFor {
    pub epoch: u64,
    pub member: String,
    #[serde(default)]
    pub user: Option<String>,
}

/// What the Home page reads.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LauncherState {
    pub source: Source,
    /// Whom a signed-in account's list was verified for; none for this computer's own copy (verify3-r21 B6).
    #[serde(default)]
    pub verified_for: Option<VerifiedFor>,
    pub possible: Possible,
    /// The account itself (top of the list), when known.
    pub me: Option<Friend>,
    /// Every friend, by no particular order; [`FriendGroup::members`] give the order.
    pub friends: Vec<Friend>,
    /// Friends the account lists of whom nobody here knows more, not even a name: on no page, and never seen before. In no list, no
    /// count and no section; but friends ([`LauncherState::is_friend`]), so whoever acts on someone being a friend no more reads
    /// [`LauncherState::everyone`]. The first page or message that names one puts them among the others.
    #[serde(default)]
    pub unnamed: Vec<Friend>,
    pub groups: Vec<FriendGroup>,
    /// Newest first.
    pub invites: Vec<Invite>,
    /// Newest first.
    pub boops: Vec<Boop>,
    /// Recent VRChat group announcement notifications, newest first.
    #[serde(default)]
    pub group_announcements: Vec<GroupAnnouncement>,
    pub boop_emojis: Vec<BoopEmoji>,
    pub profile: Option<Profile>,
    /// The groups the account is leaving, and those just left or refused, until its profile is opened again.
    #[serde(default)]
    pub leaving: Vec<Leaving>,
    pub game: Game,
    pub notice: Option<Notice>,
    /// Reading the friends for the first time.
    pub loading: bool,
    /// The list is the one last on show, kept on this computer ([`crate::vrchat_store`]), and VRChat has not said anything
    /// since: when it was last live. `None` once read.
    #[serde(default)]
    pub kept: Option<i64>,
    /// The account is signed in on another of the member's computers, and this one shows it without sending anything from it
    /// (batch 1239): what reaches a person says so before it is pressed.
    #[serde(default)]
    pub elsewhere: bool,
    /// Whether that computer does what is pressed here is being asked: until it said so, nothing is sent ([`Self::elsewhere`]).
    #[serde(default)]
    pub checking: bool,
    /// A signed-in account's list that is not following VRChat now, why, and since when (batch 1129 B: a list two days old
    /// showed as live with a small grey date). `None` while it follows VRChat.
    #[serde(default)]
    pub behind: Option<Behind>,
    /// VRChat's profiles on this computer: the ones running, starting or used before, by number.
    #[serde(default)]
    pub profiles: Vec<GameProfile>,
    /// VRChats running here whose profile is not known yet (neither their log nor their command line said it): Play
    /// waits for them, and Home says so.
    #[serde(default)]
    pub unresolved: u32,
    /// The signed-in account's own profile, for Home's card (`None` until read, and with no sign-in).
    #[serde(default)]
    pub mine: Option<MyProfile>,
    /// On a Mac: how getting Obelisk goes, from the press of its button until VRChat is in it.
    #[serde(default)]
    pub engine_setup: Option<EngineSetup>,
    /// On a Mac: the VRChat Home started still runs and its graphics went for good (the engine's graphics server
    /// dropped that very session, and no frame came since): Home offers to start it again. Never for a game that is only
    /// covered, behind the lock screen or slow.
    /// That VRChat's Game session: what the restart is of.
    #[serde(default)]
    pub picture_lost: Option<String>,
    /// On a Mac: the files of the engine no game starts on, and what ends it.
    #[serde(default)]
    pub engine_trouble: Option<EngineTrouble>,
    /// On a Mac: a record of the engine's that cannot be read, which Home names (and, once it is known to be history,
    /// offers to set aside).
    #[serde(default)]
    pub start_trouble: Option<StartTrouble>,
    /// On Windows: a start that waits for Easy Anti-Cheat, or that it stopped.
    #[serde(default)]
    pub start_held: Option<StartHeld>,
    /// This computer uses several VRChat profiles ([`crate::vrchat_launch::several`]): a private place goes to a VRChat in two
    /// steps ([`crate::vrchat_launch::way`]).
    #[serde(default)]
    pub several_profiles: bool,
    /// The place VRChat was started for without it, until it is delivered; or why it was not.
    #[serde(default)]
    pub joining: Option<Joining>,
    /// How many people the instances friends are in have (`wrld_…:…`), of those VRChat said lately
    /// ([`crate::vrchat_api::people_in`]).
    #[serde(default)]
    pub people: std::collections::BTreeMap<String, u32>,
    /// VRChat ran and its log could not be read: whose a VRChat is cannot be told here.
    #[serde(default)]
    pub log_trouble: Option<LogTrouble>,
    /// On a Mac: the process of the engine's launcher of the person's own VRChat, while it runs: whose window the panels around VRChat's menus lie over. Never one the
    /// VRChat bridge started (that one is the agent's, and it clicks there).
    #[serde(default)]
    pub desktop_game: Option<u32>,
    /// On a Mac: the engine there gives VRChat's stream camera ([`crate::here::camera_frames`]).
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub home_features: Option<crate::obelisk::HostFeatures>,
    /// On a Mac: VRChat in a headset.
    #[serde(default)]
    pub vr: crate::mac_vr::MacVr,
    /// The start of VRChat asked for last here, from the press itself (before the program is started: that takes a second or
    /// more), and why it failed when it did: what the launching show goes by.
    #[serde(default)]
    pub last_start: Option<LastStart>,
}

/// A start of VRChat somebody asked for ([`LauncherState::last_start`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastStart {
    /// When it was asked for (Unix milliseconds): which one it is, too.
    pub at_ms: i64,
    pub mode: LaunchMode,
    /// The VRChat profile it is on.
    #[serde(default)]
    pub profile: u32,
    /// Why it failed, in the words of its notice (without "VRChat could not be started:"); empty when it was given up.
    #[serde(default)]
    pub failed: Option<String>,
}

/// Why a signed-in account's list is not following VRChat ([`LauncherState::behind`]), and since when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Behind {
    /// When the list was last known to be VRChat's own (Unix seconds); `None` when it never was in this run nor before.
    pub since: Option<i64>,
    pub why: BehindWhy,
}

/// What keeps a list from following VRChat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BehindWhy {
    /// The VRChat sign-in is being connected (Orbiters asked, the saved session read back): a passing state, said quietly.
    Connecting,
    /// N4N0 uses the VRChat sign-in only once Orbiters said this Orbiters account may, and Orbiters cannot be reached.
    Orbiters,
    /// VRChat did not answer the last read of the list: VRChat's words (or the network's), in the page's language.
    Vrchat(String),
    /// Nobody is signed in to VRChat here, and the computer it is used through (its name) cannot be reached: what is known
    /// stays, and goes on by itself. Said quietly.
    Away(String),
    /// VRChat's live updates (its pipeline) dropped and are being connected again: the list is read in full meanwhile.
    Live,
}

impl Behind {
    /// Whether the page says it plainly (a reason and a way out), rather than quietly as a moment of connecting.
    pub fn loud(&self) -> bool {
        !matches!(self.why, BehindWhy::Connecting | BehindWhy::Away(_))
    }
}

/// A private place on its way to a VRChat that was started without it ([`LauncherState::joining`]): its world's name alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joining {
    /// The world's name; empty when it is not known.
    pub world: String,
    pub step: JoinStep,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinStep {
    /// VRChat is starting.
    #[default]
    Starting,
    /// VRChat is up: until its log says who is signed in.
    SigningIn,
    /// VRChat is entering its first world: it takes no place before it is in one.
    Entering,
    /// Handed to VRChat: until its log shows it there.
    Arriving,
    /// Handed to a VRChat that runs: it opened the world's page and waits for the person's Join (owner's rule 2, measured
    /// 2026-12-03 for private instances).
    PressJoin,
    /// An invite to oneself was sent to the game that runs: until the person accepts it in VRChat (owner's decision, 2026-12-03).
    AcceptInvite,
    /// It was not delivered. The place is kept: [`Action::JoinAgain`].
    Failed(JoinFailure),
}

/// Why a place was not delivered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinFailure {
    /// VRChat is signed in with another account.
    OtherAccount,
    /// VRChat did not say in time who is signed in.
    NoProof,
    /// VRChat's log cannot be read.
    Log(LogTrouble),
    /// VRChat did not come up, or closed before it could be.
    Gone,
    /// Another start came in its place, or VRChat came up on another profile.
    Elsewhere,
    /// It did not go, in the person's words.
    NotSent(String),
    /// VRChat went to another world instead (its name, else its id), its log giving no reason.
    WentElsewhere(String),
    /// VRChat ignored it twice, being in no world at those moments.
    Ignored,
    /// VRChat could not open the instance, in its own words.
    Refused(String),
    /// VRChat's log did not show it there in time.
    NotArrived,
    /// The invite to oneself was not accepted in time: Send it again.
    InviteNotAccepted,
}

impl JoinFailure {
    /// Whose the VRChat is could not be told: the way left is the account's own invite to itself, which is nobody else's.
    pub fn unproven(&self) -> bool {
        matches!(self, JoinFailure::NoProof | JoinFailure::Log(_))
    }
}

/// Why VRChat's log cannot be read ([`LauncherState::log_trouble`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogTrouble {
    /// VRChat's folder is not there.
    NoFolder,
    /// It may not be read: this folder or file.
    Denied(String),
    /// VRChat runs and writes none.
    NotWritten,
}

/// The engine's files no VRChat starts on, on a Mac ([`LauncherState::engine_trouble`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineTrouble {
    /// The files, by their path in the engine; none when they are not known.
    pub paths: Vec<String>,
    /// What ends it.
    pub action: crate::obelisk::EngineAction,
    /// It is being installed again now: how far, when that is known.
    #[serde(default)]
    pub repairing: bool,
    #[serde(default)]
    pub percent: Option<u8>,
}

/// A start of VRChat that Easy Anti-Cheat holds or stopped ([`LauncherState::start_held`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartHeld {
    /// Why the start failed; none for one that waits before it is made (the last VRChat is still being closed).
    pub why: Option<crate::anticheat::Failure>,
    /// When it is likely made by itself (Unix seconds); none where the person has to do something first.
    pub starts_at: Option<i64>,
}

/// A record of VRChat's engine on a Mac that cannot be read ([`LauncherState::start_trouble`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartTrouble {
    /// The file, whole (or its folder, when that cannot be listed).
    pub file: String,
    /// The folder of the records cannot be listed: only its permissions can mend it.
    pub folder: bool,
    /// Play is held by it now.
    pub blocks: bool,
    /// How long until it may be set aside (it may still be a start that just ended); `None` once it may be, or never can.
    pub set_aside_in: Option<u64>,
}

impl LauncherState {
    /// Shown without sending anything from it: what reaches a person is not offered ([`Self::elsewhere`]).
    pub fn only_shows(&mut self, checking: bool) {
        (self.possible.invites, self.possible.request_invite, self.possible.boop) = (false, false, false);
        (self.elsewhere, self.checking) = (true, checking);
    }

    /// What is said where something is not sent from here ([`Self::elsewhere`]).
    pub fn elsewhere_why(&self) -> &'static str {
        if self.checking {
            orbiters_i18n::tr("Checking the other computer…")
        } else {
            orbiters_i18n::tr("This can only be done on the computer that is signed in to VRChat.")
        }
    }
    pub fn friend(&self, id: &str) -> Option<&Friend> {
        self.friends.iter().find(|friend| friend.id == id)
    }
    /// Every friend of the account's, those nobody here can name too ([`Self::unnamed`]): who is a friend, not who is shown.
    pub fn everyone(&self) -> impl Iterator<Item = &Friend> {
        self.friends.iter().chain(&self.unnamed)
    }
    /// The friend `id`, be it one nobody here can name.
    pub fn member(&self, id: &str) -> Option<&Friend> {
        self.everyone().find(|friend| friend.id == id)
    }
    pub fn is_friend(&self, id: &str) -> bool {
        self.member(id).is_some()
    }
    /// Those without a name leave the list for [`Self::unnamed`].
    pub fn set_unnamed_apart(&mut self) {
        let (named, unnamed) = std::mem::take(&mut self.friends).into_iter().partition(|f| !f.name.is_empty());
        (self.friends, self.unnamed) = (named, unnamed);
    }

    /// The friends by section exactly as Home lists them (batch 1201 A: the assistant said "only offline friends" while Home
    /// showed some in the game): the sections' own members ([`GroupKind::InGame`], [`GroupKind::Website`],
    /// [`GroupKind::Offline`], [`GroupKind::Service`]) in their order, each friend once; a friend no section holds (a list
    /// whose sections were not made) goes by their presence, a service account among the service accounts. Whoever tells the owner who is online reads this, never a count of their own.
    pub fn sections(&self) -> Sections<'_> {
        let mut out = Sections::default();
        let by_id: std::collections::HashMap<&str, &Friend> = self.friends.iter().map(|f| (f.id.as_str(), f)).collect();
        let mut seen = std::collections::HashSet::new();
        for group in &self.groups {
            let into = match group.kind {
                GroupKind::InGame => &mut out.in_game,
                GroupKind::Website => &mut out.website,
                GroupKind::Offline => &mut out.offline,
                GroupKind::Service => &mut out.service,
                GroupKind::Favourite => continue,
            };
            for id in &group.members {
                if let Some(f) = by_id.get(id.as_str()) {
                    if seen.insert(f.id.as_str()) {
                        into.push(f);
                    }
                }
            }
        }
        for f in &self.friends {
            if seen.insert(f.id.as_str()) {
                if crate::service_accounts::is_service(&f.id) {
                    out.service.push(f);
                    continue;
                }
                match f.presence {
                    Presence::InGame => out.in_game.push(f),
                    Presence::Website => out.website.push(f),
                    Presence::Offline => out.offline.push(f),
                }
            }
        }
        out
    }

    /// How many are in the game and on the website by [`LauncherState::sections`]' rule, without gathering them (Home's
    /// header asks every frame).
    pub fn online_counts(&self) -> (usize, usize) {
        let made = self.groups.iter().any(|g| matches!(g.kind, GroupKind::InGame | GroupKind::Website | GroupKind::Offline | GroupKind::Service));
        if !made {
            let n = |p: Presence| self.friends.iter().filter(|f| f.presence == p && !crate::service_accounts::is_service(&f.id)).count();
            return (n(Presence::InGame), n(Presence::Website));
        }
        let n = |k: GroupKind| self.groups.iter().filter(|g| g.kind == k).map(|g| g.members.len()).sum();
        (n(GroupKind::InGame), n(GroupKind::Website))
    }
}

/// [`LauncherState::sections`]: who is in the game, on the website, offline, as Home's list has them, and the service
/// accounts (never online, whatever VRChat says of them).
#[derive(Clone, Debug, Default)]
pub struct Sections<'a> {
    pub in_game: Vec<&'a Friend>,
    pub website: Vec<&'a Friend>,
    pub offline: Vec<&'a Friend>,
    pub service: Vec<&'a Friend>,
}

/// Made-up people for drawing the page with no account (and for pictures in release notes). Nobody real.
pub fn sample() -> LauncherState {
    const NOW: i64 = 1_795_000_000;
    let place = |world: &str, name: &str, instance: &str, access, region: &str| Place {
        world_id: world.into(),
        world_name: name.into(),
        world_picture: String::new(),
        instance_id: instance.into(),
        access,
        region: region.into(),
    };
    let friend = |n: u32, name: &str, status, text: &str, presence, whereabouts, platform, rank, groups: &[&str]| Friend {
        id: format!("usr_00000000-0000-4000-8000-{n:012}"),
        name: name.into(),
        look: Look { rank, supporter: n.is_multiple_of(3), banner_colour: (!n.is_multiple_of(2)).then_some([40, 60 + n as u8 * 20, 160]), ..Look::default() },
        status,
        status_text: text.into(),
        presence,
        whereabouts,
        platform,
        last_seen: Some(NOW - i64::from(n) * 3_600),
        note: if n == 2 { "Met at the sample meetup".into() } else { String::new() },
        favourite_groups: groups.iter().map(|g| (*g).into()).collect(),
        boop_ready_at: if n == 4 { Some(NOW + 40) } else { None },
        request_ready_at: None,
        only_listed: false,
    };
    use Platform as P;
    use Presence as Pr;
    use Rank as R;
    use Status as S;
    let lounge = place("wrld_00000000-0000-4000-8000-000000000001", "Sample Lounge", "12345~region(eu)", InstanceAccess::Public, "eu");
    let cafe = place(
        "wrld_00000000-0000-4000-8000-000000000002",
        "Quiet Café",
        "777~friends(usr_00000000-0000-4000-8000-000000000003)~region(jp)",
        InstanceAccess::Friends,
        "jp",
    );
    let friends = vec![
        friend(1, "Nova Sample", S::JoinMe, "come hang", Pr::InGame, Whereabouts::World(lounge.clone()), P::Pc, R::TrustedUser, &["group_0"]),
        friend(2, "Pixel Fox", S::AskMe, "Ask me", Pr::InGame, Whereabouts::Private, P::Android, R::KnownUser, &["group_0", "group_1"]),
        friend(3, "Mochi Byte", S::Active, "", Pr::InGame, Whereabouts::World(cafe.clone()), P::Pc, R::TrustedUser, &["group_1"]),
        friend(4, "Orbit Tester", S::Busy, "working in Unity", Pr::InGame, Whereabouts::Traveling, P::Pc, R::User, &[]),
        friend(5, "Lumen", S::Active, "on my phone", Pr::Website, Whereabouts::Website, P::Web, R::NewUser, &[]),
        friend(6, "Quiet Kite", S::Offline, "zzz", Pr::Offline, Whereabouts::Offline, P::Unknown, R::KnownUser, &["group_1"]),
        friend(7, "Sample Seven", S::Offline, "", Pr::Offline, Whereabouts::Offline, P::Unknown, R::Visitor, &[]),
    ];
    let in_section = |presence: Presence| friends.iter().filter(|f| f.presence == presence).map(|f| f.id.clone()).collect();
    let in_group = |group: &str| {
        friends.iter().filter(|f| f.favourite_groups.iter().any(|g| g == group)).map(|f| f.id.clone()).collect()
    };
    let groups = vec![
        FriendGroup { id: "group_0".into(), name: "best people".into(), kind: GroupKind::Favourite, members: in_group("group_0") },
        FriendGroup { id: "group_1".into(), name: "café crew".into(), kind: GroupKind::Favourite, members: in_group("group_1") },
        FriendGroup { id: "in-game".into(), name: String::new(), kind: GroupKind::InGame, members: in_section(Pr::InGame) },
        FriendGroup { id: "website".into(), name: String::new(), kind: GroupKind::Website, members: in_section(Pr::Website) },
        FriendGroup { id: "offline".into(), name: String::new(), kind: GroupKind::Offline, members: in_section(Pr::Offline) },
    ];
    let me = friend(0, "Sample Me", S::AskMe, "Ask me - sample", Pr::InGame, Whereabouts::Private, P::Pc, R::TrustedUser, &[]);
    let invites = vec![
        Invite {
            id: "not_00000000-0000-4000-8000-000000000001".into(),
            kind: InviteKind::Invite,
            from_id: friends[2].id.clone(),
            from_name: friends[2].name.clone(),
            from_icon: String::new(),
            place: Some(cafe),
            message: "come to the café!".into(),
            received_at: NOW - 30,
            photo: None,
        },
        Invite {
            id: "not_00000000-0000-4000-8000-000000000002".into(),
            kind: InviteKind::Request,
            from_id: friends[1].id.clone(),
            from_name: friends[1].name.clone(),
            from_icon: String::new(),
            place: None,
            message: String::new(),
            received_at: NOW - 300,
            photo: None,
        },
    ];
    let boops = vec![Boop {
        id: "not_00000000-0000-4000-8000-000000000003".into(),
        from_id: friends[0].id.clone(),
        from_name: friends[0].name.clone(),
        from_icon: String::new(),
        emoji: None,
        received_at: NOW - 12,
    }];
    let boop_emojis = ["👋", "💖", "😺", "🎉"]
        .iter()
        .enumerate()
        .map(|(i, glyph)| BoopEmoji { id: format!("sample_{i}"), picture: String::new(), glyph: (*glyph).into() })
        .collect();
    let profile = Profile {
        friend: friends[0].clone(),
        pronouns: "they/them".into(),
        bio: "Made-up person for drawing the page.\nLikes quiet worlds.".into(),
        links: vec!["https://example.com/nova".into()],
        languages: vec!["eng".into(), "fra".into()],
        badges: vec![Badge { id: "bdg_sample".into(), name: "Sample badge".into(), description: "A made-up badge".into(), picture: String::new() }],
        adult: false,
        picture: String::new(),
        date_joined: "2021-04-01".into(),
        friends_since: Some(NOW - 400 * 86_400),
        mutual_friends: Some(12),
        mutual_groups: Some(2),
        loading: false,
        ..Profile::default()
    };
    LauncherState {
        verified_for: None,
        source: Source::SignedIn { user_id: me.id.clone(), name: me.name.clone() },
        possible: Possible { live_status: true, invites: true, request_invite: true, boop: true, play: true },
        me: Some(me),
        friends,
        unnamed: Vec::new(),
        groups,
        invites,
        boops,
        group_announcements: Vec::new(),
        boop_emojis,
        profile: Some(profile),
        game: Game::NotRunning,
        notice: None,
        loading: false,
        kept: None,
        elsewhere: false,
        checking: false,
        behind: None,
        unresolved: 0,
        profiles: vec![
            GameProfile { profile: 0, account: Some("Sample Me".into()), ..GameProfile::default() },
            GameProfile { profile: 1, account: Some("Sample Alt".into()), ..GameProfile::default() },
        ],
        engine_setup: None,
        picture_lost: None,
        engine_trouble: None,
        start_trouble: None,
        start_held: None,
        several_profiles: true,
        joining: None,
        people: Default::default(),
        desktop_game: None,
        camera: false,
        home_features: None,
        vr: Default::default(),
        last_start: None,
        log_trouble: None,
        mine: Some(MyProfile {
            loaded: true,
            bio: "Made-up account for drawing the page.
Builds quiet worlds.".into(),
            banner: BannerChoice::Colour,
            banner_colour: Some([60, 90, 200]),
            supporter: true,
            ..MyProfile::default()
        }),
        leaving: Vec::new(),
    }
}
