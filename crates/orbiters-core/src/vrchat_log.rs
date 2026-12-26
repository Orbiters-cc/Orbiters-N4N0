//! Follows VRChat's `output_log_*.txt` (the same source VRCX uses) for the current world and instance, who is in it,
//! the avatar the local player wears and the videos the world plays. Reading a local log needs no VRChat account
//! access.
//!
//! The log also holds text others write: what world scripts log (`Debug.Log`, over several lines too), and display
//! and avatar names inside VRChat's own lines. A line counts only in VRChat's own shape (`2026.10.18 20:23:20 Debug
//! -  ` then the message), with its marker at the very start of the message, and world and user ids that are ids.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogEvent {
    /// `[Behaviour] Joining wrld_…:instance`, with the line's time (Unix seconds)
    Joining { world_id: String, instance: String, at: Option<u64> },
    /// `[Behaviour] Entering Room: <name>`, which comes right before the join
    EnteringRoom { name: String },
    /// `[Behaviour] Joining or Creating Room: <name>`, which follows the join and completes it
    JoinedRoom { name: String },
    /// `[Behaviour] OnLeftRoom`, with the line's time (Unix seconds)
    LeftRoom { at: Option<u64> },
    /// `[Behaviour] OnDisconnected: <why>`, when the why is that the connection failed ([`lost`]), with the line's time.
    Dropped { at: Option<u64> },
    /// VRChat started placing players, before the local PlayerAPI necessarily exists.
    SpawningPlayers,
    /// `[Behaviour] Initialized PlayerAPI "<name>" is local`
    LocalPlayer { name: String },
    /// `[Behaviour] OnPlayerJoined <name> (usr_…)` (the local player too), with the line's time (Unix seconds)
    PlayerJoined { name: String, user_id: String, at: Option<u64> },
    /// `[Behaviour] OnPlayerLeft <name> (usr_…)`, with the line's time (Unix seconds)
    PlayerLeft { name: String, user_id: String, at: Option<u64> },
    /// `[Behaviour] Switching <name> to avatar <avatar>` (every player's avatar changes), with the line's time (Unix seconds)
    AvatarSwitched { player: String, avatar: String, at: Option<u64> },
    /// `Loading Avatar Data:<avtr_…>`: VRChat's local avatar parameter load, emitted only for the local wearer.
    LocalAvatar { avatar_id: String },
    /// `[Video Playback] Attempting to resolve URL '<url>'`, with the line's time (Unix seconds)
    Video { url: String, at: Option<u64> },
    /// A line the N4N0 world wrote for Orbiters - N4N0 (`[N4N0-Feedback] {…}`, contracts `Docs/world-feedback.md`), with
    /// the line's time (Unix seconds): `message` is the whole message, marker included. Any world can write one; what is
    /// done with it depends on the world the log joined.
    WorldLine { message: String, at: Option<u64> },
    /// One of VRChat's menu pages appearing or going (`VP MainMenuWorlds OnPageShown()`, `VP MainMenuWorlds OnPageHidden()`),
    /// with the line's time (Unix seconds). Only the page's name is kept: what may follow it (`?id=usr_…`) is not.
    MenuPage { page: String, shown: bool, at: Option<u64> },
    /// `[VRCVrIkController] [IK Debug Log] Immobile status changed to: <True|False>`, with the line's time (Unix seconds): in a headset VRChat
    /// holds the player still while its Main Menu is up, whatever its page, and while its camera flies ([`HeldStill`]).
    HeldStill { still: bool, at: Option<u64> },
    /// `[VRC_Camera]Toggle: Flying`, with the line's time (Unix seconds): VRChat's camera was set flying, or not any more.
    CameraFlying { at: Option<u64> },
    /// `[VRCTrackingManager] [IK Debug Log] Changed player height... tracking scale:<s> eye height:<h>`, written at each avatar
    /// load and height change: VRChat's world metres a room metre for the local player, in millionths (batch 1206: N4N0's world
    /// anchor reads the room with it; measured in the VR sandbox, a head move of 8 cm read 8.5 world cm with 1.063 said).
    TrackingScale { millionths: u32 },
    /// `[VRCTrackingManager] [IK Debug Log] Setting seated play mode: <True|False>`, with the line's time (Unix seconds): VRChat
    /// places the local player anew. Written at each arrival in an instance (right after `Sending … bytes of instance metadata`),
    /// alone at a Respawn (Enzo's log of 2026-12-08: `03:47:44`, the second VRChat got his click on its Quick Menu's Respawn,
    /// which closed that menu), and when a seat takes or lets go of the player. Not a Respawn by itself: counted over Enzo's 63 logs of
    /// 2026-12-08, 151 such lines (128 False, 23 True), 58 next to an arrival's metadata, 13 next to the players' initialisation (one True
    /// between "Waiting for players to initialize" and "Player initialization complete"), 80 next to neither; a seat may leave VRChat's
    /// Quick Menu up. What follows the menus takes it as a Respawn only with a click on that menu just before.
    Placed { at: Option<u64> },
    /// `[VRC Camera] Took screenshot to: <file>`: VRChat's camera took a picture, once for each, after its timer when it has one. The file's
    /// name is not kept. The only word VRChat gives that its shutter is over (batch 1233).
    PictureTaken,
    /// `[Behaviour] Microphone device changing to '<name>'`: the microphone VRChat listens to, said at its start and at each
    /// change (`None`: `System Default`, whatever the computer's default is).
    Microphone { name: Option<String> },
}

/// VRChat's Main Menu (the large one, opened from its Quick Menu, by a double press of the menu button or by a binding of its
/// own) as its log says: VRChat says nothing over OSC of its menus, but its log names each page of the Main Menu as it shows
/// and as it goes (`VP MainMenuSocial OnPageShown()`, measured on Enzo's logs of 2026-11-22 to 11-29). The Quick Menu's own
/// pages are not named there, so this says when the Quick Menu is NOT what shows, never that it is.
/// Not every page is named (Avatars is not): [`HeldStill`] tells of those.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainMenu {
    /// Its pages showing now: more than one while one slides in over another.
    pub pages: std::collections::BTreeSet<String>,
    /// When it last came up or went, as its line says (Unix seconds).
    pub at: Option<u64>,
    /// How many times it came up or went in this log: what follows it sees a change by this.
    pub changes: u64,
}

impl MainMenu {
    /// Whether VRChat's Main Menu is up, as its log last said.
    pub fn up(&self) -> bool {
        !self.pages.is_empty()
    }

    /// A page of it appeared or went.
    fn page(&mut self, page: &str, shown: bool, at: Option<u64>) {
        let was = self.up();
        if shown {
            self.pages.insert(page.to_string());
        } else {
            self.pages.remove(page);
        }
        if self.up() != was {
            self.at = at;
            self.changes += 1;
        }
    }

    /// The world was left: whatever showed went with it.
    fn gone(&mut self, at: Option<u64>) {
        if self.up() {
            self.pages.clear();
            self.at = at;
            self.changes += 1;
        }
    }
}

/// VRChat holding the player still in a headset, as its log says ([`LogEvent::HeldStill`]). It does for as long as its Main Menu is up, on every page of
/// it, and for as long as its camera flies: of 68 such lines in 17 of the owner's logs (2026-12-20 to 12-23) 42 came with a named page of the Main Menu,
/// 17 with the camera set flying in the same second, and 9 with neither, the ones that could be read being its Avatars page. A world can do it too. So it
/// is no proof of the Main Menu alone: what follows the menus takes it with a press that opens it (batch 1235).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldStill {
    /// Held now, by anything but its camera.
    pub still: bool,
    /// Held now by its camera, set flying in that second: whether its Main Menu is up too, the log does not say.
    pub flying: bool,
    /// When it last changed, as its line says (Unix seconds).
    pub at: Option<u64>,
    /// How many lines of it this log has.
    pub changes: u64,
    /// When its camera was last set flying, or not any more.
    camera: Option<u64>,
}

impl HeldStill {
    fn say(&mut self, still: bool, at: Option<u64>) {
        let camera = still && at.zip(self.camera).is_some_and(|(at, camera)| at.saturating_sub(camera) <= 1);
        (self.still, self.flying, self.at) = (still && !camera, camera, at);
        self.changes += 1;
    }

    /// The world was left: nobody is held in the next.
    fn gone(&mut self) {
        (self.still, self.flying) = (false, false);
    }
}

/// One time VRChat moved the local player by itself, as its log says: leaving a room or joining one ([`LogEvent::LeftRoom`],
/// [`LogEvent::Joining`]: Go Home, a join, a rejoin, a portal), where VRChat closes its menus for the load; or placing the player anew
/// ([`LogEvent::Placed`]: a spawn, a Respawn, a seat), which closes its Quick Menu at a Respawn and may not at a seat. VRChat says nothing of
/// its Quick Menu closing: what follows its menus judges each one (Enzo, 2026-12-08: "When I click the button respawn in the quick menu it
/// closes it but not the overlay menu").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerMove {
    /// Its place in this log's moves, from 1: a reader takes those after the last it took.
    pub n: u64,
    /// A room left or joined, not a seated play mode line.
    pub room: bool,
    /// When it happened, as its line says (Unix seconds); `None` when the line has none (then what follows takes it as now).
    pub at: Option<u64>,
}

/// VRChat's moves of the local player, in the log's order, each with its own time (batch 1208 re-check: two of a kind between two reads of
/// a reader kept only the later one's time, and rooms and seats were taken in a fixed order, not as they came).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerMoves {
    /// The latest ones, oldest first ([`PlayerMoves::KEPT`] at most).
    pub recent: Vec<PlayerMove>,
    /// How many there were in this log.
    pub count: u64,
}

impl PlayerMoves {
    /// The most kept: a reader reads them many times a second, and a line read as late as this is no longer about its menus.
    pub const KEPT: usize = 32;

    fn happened(&mut self, room: bool, at: Option<u64>) {
        self.count += 1;
        self.recent.push(PlayerMove { n: self.count, room, at });
        if self.recent.len() > Self::KEPT {
            self.recent.remove(0);
        }
    }

    /// Those after the `n`th, in order.
    pub fn after(&self, n: u64) -> impl Iterator<Item = &PlayerMove> {
        self.recent.iter().filter(move |m| m.n > n)
    }
}

/// What a line of VRChat's log says of a sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignIn {
    /// VRChat's own record of the account it signed in: its id and name, `None` where the record names nobody for certain.
    In(Option<(String, String)>),
    /// It asks for a sign-in: nobody is signed in.
    Asked,
    /// The words of a sign-in in a line that is no such record (a script's message, or a further line of one): it names nobody,
    /// and what was certain before it no longer is.
    Unproven,
}

/// What `line` says of a sign-in. Only a record in VRChat's own shape ([`message`]) names an account or a sign-in page.
pub fn sign_in(line: &[u8]) -> Option<SignIn> {
    const CHECKS: &[u8] = b"post login checks for ";
    const ASKED: [&[u8]; 2] = [b"No cached credentials found", b"AuthSelectionPage OnPageShown"];
    let find = memchr::memmem::find;
    let own = message(line);
    let said = own.unwrap_or(line);
    if let Some(at) = find(said, CHECKS) {
        if own.is_none() || !said.starts_with(b"[Authentication") {
            return Some(SignIn::Unproven);
        }
        let who = std::str::from_utf8(&said[at + CHECKS.len()..]).ok().and_then(|rest| {
            let (name, id) = rest.trim_end().rsplit_once(" (")?;
            let id = id.strip_suffix(')').filter(|id| id.starts_with("usr_"))?;
            Some((id.to_string(), name.to_string()))
        });
        return Some(SignIn::In(who));
    }
    ASKED.iter().any(|words| find(said, words).is_some()).then_some(if own.is_some() { SignIn::Asked } else { SignIn::Unproven })
}

/// Who a VRChat's log says is signed in, taken in line by line ([`sign_in`]): the one reading of it there is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    /// The account last named, its id and its name: a label while `sure` is not set.
    pub who: Option<(String, String)>,
    /// `who` is the last thing the log said of a sign-in, in VRChat's own record of one.
    pub sure: bool,
    /// It asked for a sign-in, and nobody signed in since.
    pub signed_out: bool,
}

impl Account {
    /// Takes in a new part of the log (whole lines).
    pub fn read(&mut self, text: &str) {
        for line in text.lines() {
            match sign_in(line.as_bytes()) {
                Some(SignIn::In(who)) => {
                    self.sure = who.is_some();
                    self.who = who.or(self.who.take());
                    self.signed_out = false;
                }
                Some(SignIn::Asked) => (self.sure, self.signed_out) = (false, true),
                Some(SignIn::Unproven) => self.sure = false,
                None => {}
            }
        }
    }
}

/// Where one VRChat is, and what became of the places handed to it, as its own log says, taken in line by line. VRChat
/// takes a launch link through its link pipe only while it is in a room: one that comes while it still enters its first world
/// (the home world it starts in when no place came with the start) is logged as ignored and nothing else happens (2026-12-02,
/// Enzo's start into a world chosen in Home's Where landed home: `VRCNP: received instance '…' while not in a room, ignoring`,
/// 3 s after "Joining", 9 s before "Finished entering world."). Counters, so that what came after a moment is told from
/// what came before it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Travels {
    /// Some of the log was read: until then nothing here says anything.
    pub read: bool,
    /// How many joins the log names ("Joining wrld_…:…").
    pub joins: u32,
    /// The last one's world and instance, `wrld_…:…`.
    pub at: Option<String>,
    /// Its world's name ("Entering Room" comes right before the join).
    pub name: Option<String>,
    /// The local player is in the room of the last join: VRChat takes a link now.
    pub entered: bool,
    /// How many links VRChat ignored for not being in a room, and the last one's place.
    pub ignored: u32,
    pub ignored_at: Option<String>,
    /// How many instances VRChat could not make or open, and the last one's place and VRChat's words.
    pub refused: u32,
    pub refused_at: Option<(String, String)>,
    /// How many times VRChat opened a world's page in its main menu (`VP MainMenuWorlds OnPageAddedToStack()`): what a running VRChat
    /// does with a link it does not travel to by itself (measured 2026-12-03); the person then presses its Join.
    #[serde(default)]
    pub world_pages: u32,
}

impl Travels {
    /// Takes in a new part of the log (whole lines).
    pub fn read(&mut self, text: &str) {
        self.read = true;
        for line in text.lines() {
            let Some(message) = message(line.as_bytes()) else { continue };
            if ![&b"[Behaviour] "[..], b"VRCNP: received instance '", b"Failed creating world instance ", b"VP MainMenuWorlds OnPageAddedToStack"].iter().any(|p| message.starts_with(p)) {
                continue;
            }
            let message = String::from_utf8_lossy(message);
            self.take(message.trim_end());
        }
    }

    fn take(&mut self, message: &str) {
        if let Some(rest) = message.strip_prefix("[Behaviour] ") {
            if let Some(name) = rest.strip_prefix("Entering Room: ") {
                self.name = Some(name.trim().to_string()).filter(|n| !n.is_empty());
            } else if let Some(target) = rest.strip_prefix("Joining wrld_") {
                let place = format!("wrld_{}", target.split_whitespace().next().unwrap_or_default());
                if place.split_once(':').is_some_and(|(world, instance)| is_world_id(world) && is_instance(instance)) {
                    self.joins += 1;
                    self.at = Some(place);
                    self.entered = false;
                }
            } else if rest == "Finished entering world." || (rest.starts_with("Initialized PlayerAPI \"") && rest.ends_with("\" is local")) { // i18n: not shown (VRChat's own log line, matched)
                self.entered = self.at.is_some();
            } else if rest == "OnLeftRoom" {
                self.entered = false;
            }
        } else if let Some(rest) = message.strip_prefix("VRCNP: received instance '") {
            if let Some((place, _)) = rest.split_once("' while not in a room") {
                self.ignored += 1;
                self.ignored_at = Some(place.to_string());
            }
        } else if message.starts_with("VP MainMenuWorlds OnPageAddedToStack") {
            self.world_pages += 1;
        } else if let Some(rest) = message.strip_prefix("Failed creating world instance ") {
            if let Some((place, words)) = rest.split_once(": ") {
                self.refused += 1;
                let words: String = words.trim().chars().filter(|c| !c.is_control()).take(160).collect();
                self.refused_at = Some((place.to_string(), words));
            }
        }
    }
}

/// A video a video player of the world played.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoSeen {
    pub url: String,
    /// When it started (Unix seconds, from the log line).
    #[serde(default)]
    pub at: Option<u64>,
}

/// What the log says about where the player is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldState {
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub instance: Option<String>,
    pub in_world: bool,
    /// The log file being followed.
    pub log_file: Option<PathBuf>,
    /// The local player's display name.
    #[serde(default)]
    pub local_player: Option<String>,
    /// Who is in the instance (the local player too): display names by user id (by `name:<display name>` when the
    /// log gives no id).
    #[serde(default)]
    pub players: BTreeMap<String, String>,
    /// The name of the avatar the local player wears, as the log last named it.
    #[serde(default)]
    pub avatar_name: Option<String>,
    /// The id (`avtr_…`, `local:…` for a Build & Test avatar) of the avatar the local player wears, from `Loading Avatar Data:`.
    #[serde(default)]
    pub local_avatar_id: Option<String>,
    /// The avatar each person in the instance wears, as the log last named it, by display name (the local player too).
    #[serde(default)]
    pub avatars: BTreeMap<String, String>,
    /// The last video a video player of the world played in this instance.
    #[serde(default)]
    pub last_video: Option<VideoSeen>,
    /// The local player arrived in the instance of the last join (VRChat said who is local after it): until then the
    /// instance is only being joined (loading, spawning).
    #[serde(default)]
    pub arrived: bool,
    /// VRChat has started spawning players in this join. Its local-player message can follow seconds later.
    #[serde(default)]
    pub spawn_started: bool,
    /// VRChat's Main Menu, as the log last said ([`MainMenu`]).
    #[serde(default)]
    pub main_menu: MainMenu,
    /// Whether VRChat holds the player still, which it does while its Main Menu is up ([`HeldStill`]).
    #[serde(default)]
    pub held_still: HeldStill,
    /// VRChat moved the local player by itself ([`PlayerMove`]): a room left or joined (its menus closed for the load), or the player placed
    /// anew (its seated play mode line: a Respawn, a spawn or a seat; its Quick Menu closed at a Respawn).
    #[serde(default)]
    pub moves: PlayerMoves,
    /// How many pictures VRChat's camera took in this log ([`LogEvent::PictureTaken`]): what follows it sees one by this changing.
    #[serde(default)]
    pub pictures_taken: u64,
    /// The microphone VRChat listens to, by its name; none while it follows the computer's default, or has not said
    /// ([`LogEvent::Microphone`]).
    #[serde(default)]
    pub microphone: Option<String>,
    /// When VRChat last lost its connection in this log (Unix seconds, [`LogEvent::Dropped`]).
    #[serde(default)]
    pub dropped_at: Option<u64>,
}

impl WorldState {
    pub fn apply(&mut self, e: &LogEvent) {
        match e {
            LogEvent::Joining { world_id, instance, at } => {
                // A join with no room left before it (the first one, a log begun late): the load closes VRChat's menus all the same.
                self.moves.happened(true, *at);
                if self.world_id.as_deref() != Some(world_id.as_str()) {
                    self.world_name = None;
                }
                self.world_id = Some(world_id.clone());
                self.instance = Some(instance.clone());
                self.in_world = true;
                self.arrived = false;
                self.spawn_started = false;
                // Everyone in the new instance, the local player included, joins again.
                self.players.clear();
                self.avatars.clear();
                self.last_video = None;
            }
            LogEvent::EnteringRoom { name } | LogEvent::JoinedRoom { name } => {
                self.world_name = Some(name.clone());
                self.in_world = true;
            }
            LogEvent::LeftRoom { at } => {
                self.in_world = false;
                self.arrived = false;
                self.spawn_started = false;
                self.players.clear();
                self.avatars.clear();
                // VRChat closes its menus for the load (its pages' "hidden" come just before, not always all of them).
                self.main_menu.gone(None);
                self.held_still.gone();
                self.moves.happened(true, *at);
            }
            LogEvent::Dropped { at } => self.dropped_at = *at,
            LogEvent::SpawningPlayers => self.spawn_started = true,
            LogEvent::Placed { at } => self.moves.happened(false, *at),
            LogEvent::PictureTaken => self.pictures_taken += 1,
            LogEvent::HeldStill { still, at } => self.held_still.say(*still, *at),
            LogEvent::CameraFlying { at } => self.held_still.camera = *at,
            LogEvent::Microphone { name } => self.microphone = name.clone(),
            LogEvent::LocalPlayer { name } => {
                self.local_player = Some(name.clone());
                // Said for each instance joined: the local player is in this one now.
                self.arrived = self.in_world && self.instance.is_some();
            }
            LogEvent::PlayerJoined { name, user_id, .. } => {
                self.players.insert(player_key(name, user_id), name.clone());
            }
            LogEvent::PlayerLeft { name, user_id, .. } => {
                self.players.remove(&player_key(name, user_id));
                self.avatars.remove(name);
            }
            LogEvent::AvatarSwitched { player, avatar, .. } => {
                let (player, avatar) = self.who_switched(player, avatar);
                if self.local_player.as_deref() == Some(player.as_str()) {
                    self.avatar_name = Some(avatar.clone());
                }
                self.avatars.insert(player, avatar);
            }
            LogEvent::LocalAvatar { avatar_id } => {
                self.local_avatar_id = Some(avatar_id.clone());
            }
            LogEvent::Video { url, at } => self.last_video = Some(VideoSeen { url: url.clone(), at: *at }),
            LogEvent::WorldLine { .. } | LogEvent::TrackingScale { .. } => {}
            LogEvent::MenuPage { page, shown, at } => {
                if page.starts_with("MainMenu") {
                    self.main_menu.page(page, *shown, *at);
                }
            }
        }
    }

    /// Who switched to which avatar in `Switching <player> to avatar <avatar>`, which the parse cut at the first
    /// " to avatar ": a name can hold those words too ("Me to avatar X", next to the local "Me"). The longest name of
    /// someone here that the line starts with is who it is; with none, the parse's cut stands.
    fn who_switched(&self, player: &str, avatar: &str) -> (String, String) {
        const TO: &str = " to avatar "; // i18n: not shown (the words of VRChat's log line)
        let line = format!("{player}{TO}{avatar}");
        let known = self.players.values().chain(self.local_player.iter());
        let named = known.filter(|name| line.len() > name.len() + TO.len() && line.starts_with(name.as_str()) && line[name.len()..].starts_with(TO));
        match named.max_by_key(|name| name.len()) {
            Some(name) => (name.clone(), line[name.len() + TO.len()..].to_string()),
            None => (player.to_string(), avatar.to_string()),
        }
    }

    /// The avatars the other people wear, by avatar name, with how many wear each: who wears them stays out.
    pub fn other_avatars(&self) -> BTreeMap<String, usize> {
        let local = self.local_player.as_deref();
        let mut out = BTreeMap::new();
        for (player, avatar) in &self.avatars {
            if Some(player.as_str()) != local {
                *out.entry(avatar.clone()).or_insert(0) += 1;
            }
        }
        out
    }

    /// The instance as Orbiters knows it for N4N0's link cards (contracts `Docs/n4n0.md`, Link card): the lowercase hex
    /// SHA-256 of `<world id>:<instance>`, as VRChat's log writes them on joining. `None` outside a world: everyone in the
    /// same instance computes the same, and Orbiters never learns the world.
    pub fn instance_hash(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        let world = self.world_id.as_deref().filter(|_| self.in_world)?;
        let instance = self.instance.as_deref().filter(|i| !i.is_empty())?;
        let digest = Sha256::digest(format!("{world}:{instance}").as_bytes());
        Some(digest.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// People in the instance other than the local player.
    pub fn others(&self) -> usize {
        let local = self.local_player.as_deref();
        self.players.values().filter(|n| Some(n.as_str()) != local).count()
    }
}

fn player_key(name: &str, user_id: &str) -> String {
    if user_id.is_empty() {
        format!("name:{name}")
    } else {
        user_id.to_string()
    }
}

/// `prefix` and a lowercase UUID, as VRChat writes its ids (`wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b`).
pub fn is_vrchat_id(id: &str, prefix: &str) -> bool {
    let Some(uuid) = id.strip_prefix(prefix) else { return false };
    let b = uuid.as_bytes();
    b.len() == 36 && b.iter().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_digit() || (b'a'..=b'f').contains(c) })
}

/// A VRChat world id (`wrld_` and a UUID): what may go into a path of Orbiters' API or a session's manifest.
pub fn is_world_id(id: &str) -> bool {
    is_vrchat_id(id, "wrld_")
}

/// An instance as VRChat names it after the world (`77505~group(grp_…)~groupAccessType(public)~region(eu)`).
pub(crate) fn is_instance(instance: &str) -> bool {
    instance.len() <= 512 && instance.bytes().all(|c| c.is_ascii_alphanumeric() || b"~()_-.,:".contains(&c))
}

/// `<name> (usr_…)` → name and id; a name alone (or with something else in brackets) has an empty id.
fn name_and_id(rest: &str) -> (String, String) {
    let rest = rest.trim();
    if let Some(i) = rest.rfind(" (usr_") {
        if let Some(id) = rest[i + 2..].strip_suffix(')').filter(|id| is_vrchat_id(id, "usr_")) {
            return (rest[..i].to_string(), id.to_string());
        }
    }
    (rest.to_string(), String::new())
}

/// Where the message starts in a line of VRChat's own shape, `2026.10.18 20:23:20 Debug      -  <message>` (the level
/// padded with spaces); `None` for anything else, such as the further lines of a script's message.
fn message_start(line: &[u8]) -> Option<usize> {
    const DIGITS: [usize; 14] = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
    let shaped = line.len() > 24
        && line[4] == b'.'
        && line[7] == b'.'
        && line[10] == b' '
        && line[13] == b':'
        && line[16] == b':'
        && line[19] == b' '
        && DIGITS.iter().all(|&i| line[i].is_ascii_digit());
    if !shaped {
        return None;
    }
    let level = 20 + line[20..].iter().take_while(|c| c.is_ascii_alphabetic()).count();
    if level == 20 {
        return None;
    }
    let dash = level + line[level..].iter().take_while(|&&c| c == b' ').count();
    (line.get(dash..dash + 3) == Some(b"-  ")).then_some(dash + 3)
}

const BEHAVIOUR: &[u8] = b"[Behaviour] ";
const VIDEO: &[u8] = b"[Video Playback] Attempting to resolve URL '";
const WORLD_LINE: &[u8] = orbiters_contracts::world_feedback::MARKER.as_bytes();

const MENU_PAGE: &[u8] = b"VP ";
const TRACKING_SCALE: &[u8] = b"[VRCTrackingManager] [IK Debug Log] Changed player height";
const PLACED: &[u8] = b"[VRCTrackingManager] [IK Debug Log] Setting seated play mode: ";
/// [`LogEvent::CameraFlying`], the whole line.
const FLYING: &[u8] = b"[VRC_Camera]Toggle: Flying"; // i18n: not shown (the words of VRChat's log line)
const HELD_STILL: &[u8] = b"[VRCVrIkController] [IK Debug Log] Immobile status changed to: ";
/// [`LogEvent::PictureTaken`]; a file follows.
const PICTURE_TAKEN: &[u8] = b"[VRC Camera] Took screenshot to: "; // i18n: not shown (the words of VRChat's log line)
/// [`LogEvent::TrackingScale`] from its line's message.
fn tracking_scale(message: &[u8]) -> Option<LogEvent> {
    let text = std::str::from_utf8(message).ok()?;
    const KEY: &str = "tracking scale:"; // i18n: not shown (the words of VRChat's log line)
    let rest = &text[text.find(KEY)? + KEY.len()..];
    let number: f64 = rest.split_whitespace().next()?.parse().ok()?;
    (number.is_finite() && (0.01..100.0).contains(&number)).then(|| LogEvent::TrackingScale { millionths: (number * 1e6).round() as u32 })
}

/// `VP <page> OnPageShown()` and its kin ([`LogEvent::MenuPage`]): a page shows from `OnPageAboutToShow()` (it slides in from then) and
/// is gone at `OnPageHidden()`. VRChat writes them at its level `Warning`, which a log at its default level keeps.
fn menu_page(message: &[u8], line: &[u8]) -> Option<LogEvent> {
    let rest = message.strip_prefix(MENU_PAGE)?;
    let space = rest.iter().position(|&c| c == b' ')?;
    let (page, step) = (&rest[..space], rest[space + 1..].trim_ascii_end());
    let shown = match step {
        b"OnPageAboutToShow()" | b"OnPageShown()" => true,
        b"OnPageHidden()" => false,
        _ => return None,
    };
    let named = !page.is_empty() && page.len() <= 64 && page.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_');
    let stamp = std::str::from_utf8(line.get(..19)?).ok()?;
    named.then(|| LogEvent::MenuPage { page: String::from_utf8_lossy(page).into_owned(), shown, at: crate::visited::log_time(stamp) })
}

/// The file VRChat's log says its camera just wrote, from that line ([`LogEvent::PictureTaken`] keeps no name). A world's scripts can write to the
/// same log: what it names is only ever a hint, to be checked on the disk.
pub fn picture_file(line: &[u8]) -> Option<&str> {
    let file = std::str::from_utf8(message(line)?.strip_prefix(PICTURE_TAKEN)?).ok()?.trim();
    (!file.is_empty()).then_some(file)
}

/// The message of a line in VRChat's own shape ([`message_start`]).
pub(crate) fn message(line: &[u8]) -> Option<&[u8]> {
    message_start(line).map(|start| &line[start..])
}

/// Parses one log line.
pub fn parse_line(line: &str) -> Option<LogEvent> {
    parse_bytes(line.as_bytes())
}

/// Parses one log line read as bytes. Most lines are none of VRChat's markers: they are let go after a look at their
/// first bytes, before any text is made of them.
pub(crate) fn parse_bytes(line: &[u8]) -> Option<LogEvent> {
    let start = message_start(line)?;
    let message = &line[start..];
    if message.starts_with(MENU_PAGE) {
        return menu_page(message, line);
    }
    if message.starts_with(TRACKING_SCALE) {
        return tracking_scale(message);
    }
    if message.starts_with(PICTURE_TAKEN) {
        return Some(LogEvent::PictureTaken);
    }
    if message.trim_ascii_end() == FLYING {
        let stamp = std::str::from_utf8(line.get(..19)?).ok()?;
        return Some(LogEvent::CameraFlying { at: crate::visited::log_time(stamp) });
    }
    if let Some(still) = message.strip_prefix(HELD_STILL) {
        let still = match still.trim_ascii_end() {
            b"True" => true,
            b"False" => false,
            _ => return None,
        };
        let stamp = std::str::from_utf8(line.get(..19)?).ok()?;
        return Some(LogEvent::HeldStill { still, at: crate::visited::log_time(stamp) });
    }
    if let Some(mode) = message.strip_prefix(PLACED) {
        let said = matches!(mode.trim_ascii_end(), b"True" | b"False");
        let stamp = std::str::from_utf8(line.get(..19)?).ok()?;
        return said.then(|| LogEvent::Placed { at: crate::visited::log_time(stamp) });
    }
    if let Some(id) = message.strip_prefix(b"Loading Avatar Data:") {
        let id = std::str::from_utf8(id.trim_ascii_end()).ok()?.trim();
        let uploaded = id.starts_with("avtr_") && id.len() > 5 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        // A Build & Test avatar is worn like any other (`local:sdk_<its name>`, spaces and all): passed over, the avatar worn
        // before it would stand for the one worn now (batch 1233).
        let local = id.strip_prefix("local:").is_some_and(|name| !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control));
        return (uploaded || local).then(|| LogEvent::LocalAvatar { avatar_id: id.to_string() });
    }
    if !message.starts_with(BEHAVIOUR) && !message.starts_with(VIDEO) && !message.starts_with(WORLD_LINE) {
        return None;
    }
    // The part before the message is ASCII: the offsets stay where they were.
    let line = String::from_utf8_lossy(line);
    parse_message(line[start..].trim_end(), &line[..19])
}

/// Whether VRChat was disconnected by a connection that failed, in the words of its network library (Photon Realtime's `DisconnectCause`).
/// `DisconnectByClientLogic` is every change of world, `DisconnectByServerLogic` and `DisconnectByDisconnectMessage` someone's or the server's decision.
fn lost(why: &str) -> bool {
    matches!(why, "ClientTimeout" | "ServerTimeout" | "Exception" | "SendException" | "ReceiveException" | "ExceptionOnConnect" | "DnsExceptionOnConnect" | "DisconnectByServerReasonUnknown") // i18n: not shown (VRChat's log)
}

/// A message's event; `stamp` is its line's time (`2026.10.18 20:23:20`).
fn parse_message(message: &str, stamp: &str) -> Option<LogEvent> {
    if message.starts_with(orbiters_contracts::world_feedback::MARKER) {
        let fits = message.len() <= orbiters_contracts::world_feedback::MAX_LINE;
        return fits.then(|| LogEvent::WorldLine { message: message.to_string(), at: crate::visited::log_time(stamp) });
    }
    if let Some(url) = message.strip_prefix("[Video Playback] Attempting to resolve URL '") {
        let url = url.strip_suffix('\'')?;
        return (!url.is_empty()).then(|| LogEvent::Video { url: url.to_string(), at: crate::visited::log_time(stamp) });
    }
    let rest = message.strip_prefix("[Behaviour] ")?;
    if let Some(name) = rest.strip_prefix("Joining or Creating Room: ") {
        let name = name.trim();
        return (!name.is_empty()).then(|| LogEvent::JoinedRoom { name: name.to_string() });
    }
    if let Some(target) = rest.strip_prefix("Joining ") {
        let token = target.split_whitespace().next()?;
        let (world, instance) = token.split_once(':').unwrap_or((token, ""));
        return (is_world_id(world) && is_instance(instance)).then(|| LogEvent::Joining {
            world_id: world.to_string(),
            instance: instance.to_string(),
            at: crate::visited::log_time(stamp),
        });
    }
    if let Some(name) = rest.strip_prefix("Entering Room: ") {
        let name = name.trim();
        return (!name.is_empty()).then(|| LogEvent::EnteringRoom { name: name.to_string() });
    }
    if matches!(rest, "Spawning players" | "Finished spawning players.") { // i18n: not shown (literal VRChat log messages)
        return Some(LogEvent::SpawningPlayers);
    }
    if rest == "OnLeftRoom" {
        return Some(LogEvent::LeftRoom { at: crate::visited::log_time(stamp) });
    }
    if let Some(why) = rest.strip_prefix("OnDisconnected: ") {
        return lost(why.trim()).then(|| LogEvent::Dropped { at: crate::visited::log_time(stamp) });
    }
    if let Some(who) = rest.strip_prefix("OnPlayerJoined ") {
        let (name, user_id) = name_and_id(who);
        return (!name.is_empty()).then(|| LogEvent::PlayerJoined { name, user_id, at: crate::visited::log_time(stamp) });
    }
    if let Some(who) = rest.strip_prefix("OnPlayerLeft ") {
        let (name, user_id) = name_and_id(who);
        return (!name.is_empty()).then(|| LogEvent::PlayerLeft { name, user_id, at: crate::visited::log_time(stamp) });
    }
    if let Some(name) = rest.strip_prefix("Microphone device changing to '") {
        let name = name.strip_suffix('\'')?;
        return Some(LogEvent::Microphone { name: (!name.is_empty() && name != "System Default").then(|| name.to_string()) }); // i18n: not shown (the words of VRChat's log line)
    }
    if let Some(who) = rest.strip_prefix("Initialized PlayerAPI \"") {
        return who.strip_suffix("\" is local").map(|name| LogEvent::LocalPlayer { name: name.to_string() });
    }
    if let Some(switch) = rest.strip_prefix("Switching ") {
        let (player, avatar) = switch.split_once(" to avatar ")?;
        return Some(LogEvent::AvatarSwitched { player: player.to_string(), avatar: avatar.to_string(), at: crate::visited::log_time(stamp) });
    }
    None
}

/// Logs are read in blocks of this size, each let go once its lines are read.
const BLOCK: usize = 1 << 20;
/// A line longer than this (a script dumping data) is passed over rather than kept whole.
const MAX_LINE: usize = 1 << 20;

/// Reads the whole lines of a file that grows, on from where it was: every byte once, whatever the line it belongs to. A line
/// still being written is kept and completed by a later read; one longer than [`MAX_LINE`] is passed over to its end, however
/// many reads that takes, and what follows it is read as the line it is (never its tail as a line of its own).
#[derive(Clone, Debug, Default)]
pub struct Lines {
    /// Where the next byte to read is.
    read: u64,
    /// Where what was taken in ends: after the last whole line, or in the line being passed over.
    taken: u64,
    /// The line begun.
    begun: Vec<u8>,
    /// In a line too long, passed over to its end.
    skipping: bool,
    /// Whether `read` is known to be at a line's start, or in which of a line it is.
    placed: bool,
}

impl Lines {
    /// A reader on from byte `at`, where an earlier one's [`Lines::taken`] was: in the middle of a line, that line is passed over.
    pub fn at(at: u64) -> Self {
        Self { read: at, taken: at, ..Self::default() }
    }

    /// Where what was taken in ends: the place to go on from with another reader, or after a restart.
    pub fn taken(&self) -> u64 {
        self.taken
    }

    /// How far it read: the line still being written, or passed over, counts.
    pub fn position(&self) -> u64 {
        self.read
    }

    /// Whether what follows is the rest of a line too long to keep: what it says is not known.
    pub fn skipping(&self) -> bool {
        self.skipping
    }

    /// Reads on up to byte `end`, a block at a time, about `budget` bytes at most: `f` gets each line without its end. Whether
    /// it got to `end` (or the end of the file). It reads at its own place: the file's is left alone where it can be.
    pub fn read(&mut self, file: &File, end: u64, budget: u64, mut f: impl FnMut(&[u8])) -> std::io::Result<bool> {
        if self.read >= end {
            return Ok(true);
        }
        if !self.placed && self.read > 0 {
            let mut before = [0u8];
            self.skipping = read_at(file, self.read - 1, &mut before)? == 1 && before[0] != b'\n';
        }
        self.placed = true;
        let from = self.read;
        let mut block = vec![0u8; BLOCK.min((end - from) as usize)];
        while self.read < end && self.read - from < budget {
            let want = ((end - self.read) as usize).min(block.len());
            let n = match read_at(file, self.read, &mut block[..want]) {
                Ok(0) => return Ok(true),
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            let data = &block[..n];
            let mut start = 0;
            while let Some(i) = memchr::memchr(b'\n', &data[start..]) {
                let line_end = start + i;
                if self.skipping {
                    self.skipping = false;
                } else if self.begun.is_empty() {
                    f(trim_cr(&data[start..line_end]));
                } else {
                    self.begun.extend_from_slice(&data[start..line_end]);
                    f(trim_cr(&self.begun));
                    self.begun.clear();
                }
                start = line_end + 1;
                self.taken = self.read + start as u64;
            }
            self.read += n as u64;
            if !self.skipping {
                self.begun.extend_from_slice(&data[start..]);
                if self.begun.len() > MAX_LINE {
                    self.begun = Vec::new();
                    self.skipping = true;
                }
            }
            if self.skipping {
                self.taken = self.read;
            }
        }
        Ok(self.read >= end)
    }
}

fn trim_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Where the last line of `file` (`len` bytes) that joins a world starts, looked for from the end a block at a time:
/// what the log says about the world being played follows it. `None` when no line does.
fn last_join(file: &mut File, len: u64) -> Option<u64> {
    const MARKER: &[u8] = b"[Behaviour] Joining wrld_";
    // Each block reads on into the next by this much: a line cut between two is whole in one of them.
    const OVERLAP: u64 = 4096;
    let finder = memchr::memmem::FinderRev::new(MARKER);
    let mut buf = vec![0u8; (BLOCK as u64 + OVERLAP).min(len) as usize];
    let mut end = len;
    while end > 0 {
        let start = end.saturating_sub(BLOCK as u64);
        let stop = (end + OVERLAP).min(len);
        let n = (stop - start) as usize;
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut buf[..n]).ok()?;
        let block = &buf[..n];
        for at in finder.rfind_iter(block) {
            // Its line must begin in this block (or the file); one that begins before is in the block before.
            let line_start = match memchr::memrchr(b'\n', &block[..at]) {
                Some(i) => i + 1,
                None if start == 0 => 0,
                None => continue,
            };
            let line_end = memchr::memchr(b'\n', &block[at..]).map_or(n, |i| at + i);
            if matches!(parse_bytes(trim_cr(&block[line_start..line_end])), Some(LogEvent::Joining { .. })) {
                return Some(start + line_start as u64);
            }
        }
        end = start;
    }
    None
}

/// Logs [`present_at`] looks in, newest first among those begun before the moment: a VRChat the bridge ran beside the
/// person's has a log of its own, begun later, in another world.
const PRESENT_LOGS: usize = 3;
/// Bytes of one log [`present_at`] reads at most (logs of days of play with debug lines are hundreds of megabytes).
const PRESENT_READ: u64 = 512 << 20;

/// Who VRChat's own logs in `dir` say was in the instance at `at` (Unix seconds), when the local player was in world
/// `world_id` then (and in `instance`, when it is known): each one's user id (none where the log gave a name alone) and
/// display name, the local player too. None when no log of this computer covers that moment in that world. What a picture
/// does not record itself (VRChat's XMP names only who took it), its moment in the log does: who had joined and not left.
pub fn present_at(dir: &Path, world_id: &str, instance: Option<&str>, at: u64) -> Option<Vec<(Option<String>, String)>> {
    present_in(std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()), world_id, instance, at)
}

/// Who was present according to these files alone.
pub(crate) fn present_in(files: impl IntoIterator<Item = PathBuf>, world_id: &str, instance: Option<&str>, at: u64) -> Option<Vec<(Option<String>, String)>> {
    let mut logs: Vec<(u64, PathBuf)> = files.into_iter()
        .filter_map(|path| {
            let started = crate::visited::log_started(path.file_name()?.to_str()?)?;
            (started <= at).then_some((started, path))
        })
        .collect();
    logs.sort_by(|a, b| b.0.cmp(&a.0));
    let bare = |i: &str| i.strip_prefix(world_id).and_then(|i| i.strip_prefix(':')).unwrap_or(i).to_string();
    let instance = instance.map(bare);
    logs.into_iter().take(PRESENT_LOGS).find_map(|(_, path)| {
        let state = state_at(&path, at)?;
        let here = state.in_world
            && state.world_id.as_deref() == Some(world_id)
            && instance.as_ref().is_none_or(|i| state.instance.as_deref().map(bare).as_ref() == Some(i));
        here.then(|| state.players.iter().map(|(key, name)| (is_vrchat_id(key, "usr_").then(|| key.clone()), name.clone())).collect())
    })
}

/// What the log at `path` says of where the player was at `at`: its lines read in order up to the first one after it.
fn state_at(path: &Path, at: u64) -> Option<WorldState> {
    let file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len().min(PRESENT_READ);
    let mut state = WorldState::default();
    let mut lines = Lines::default();
    let mut past = false;
    while !past {
        let before = lines.position();
        let done = lines
            .read(&file, len, BLOCK as u64 * 8, |line| {
                if past || !message(line).is_some_and(|m| m.starts_with(BEHAVIOUR)) {
                    return;
                }
                // VRChat's own shape begins with its time (`2026.10.18 20:23:20`).
                if std::str::from_utf8(&line[..19]).ok().and_then(crate::visited::log_time).is_some_and(|t| t > at) {
                    past = true;
                    return;
                }
                if let Some(e) = parse_bytes(line) {
                    state.apply(&e);
                }
            })
            .ok()?;
        if done || lines.position() == before {
            break;
        }
    }
    Some(state)
}

/// The log of the VRChat run that began last: `output_log_<date>_<time>.txt` names sort by when the run began. Not the
/// log written to last: a second VRChat, or an old log something touched, would be followed then.
pub fn newest_log(dir: &Path) -> Option<PathBuf> {
    newest_log_where(dir, |_| true)
}

/// [`newest_log`] among the logs `keep` says yes to: the logs of the VRChats the add-on runs beside the person's are not
/// the person's VRChat, and the app must not follow them.
pub fn newest_log_where(dir: &Path, keep: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let dated = |name: &str| {
        let b = name.as_bytes();
        name.len() == "output_log_2026-10-20_00-00-00.txt".len()
            && b[11..30].iter().enumerate().all(|(i, c)| if matches!(i, 4 | 7 | 10 | 13 | 16) { !c.is_ascii_digit() } else { c.is_ascii_digit() })
    };
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            (name.starts_with("output_log_") && name.ends_with(".txt")).then(|| ((dated(&name), name), e.path()))
        })
        .filter(|(_, path)| keep(path))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, path)| path)
}

/// Which logs a [`LogWatcher`] leaves out when it picks the newest.
pub type SkipLog = std::sync::Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// What one poll reads at most: the rest waits for the next (the watcher thread has other things to do).
const PER_POLL: u64 = 32 << 20;

/// Incremental follower: call [`LogWatcher::poll`] periodically.
pub struct LogWatcher {
    dir: Option<PathBuf>,
    file: Option<PathBuf>,
    /// How far it was read.
    lines: Lines,
    /// Everything in the log was read: the state is VRChat's as it is now.
    caught_up: bool,
    /// The last poll's events happened while it followed (not read back from before it began on this log).
    live: bool,
    /// What the last poll read: the log's file name and the bytes from, to.
    last_read: Option<(String, u64, u64)>,
    /// Follows this one log only (a VRChat the add-on started beside the person's: its own log, whatever is newer).
    only: Option<PathBuf>,
    /// Logs never followed (the add-on's side sessions'), when it picks the newest.
    skip: Option<SkipLog>,
    /// Following one log only: the file it is (device, inode) as first opened. Another file at its path, or none that
    /// opens, and the follower is lost for good: what it said is no longer that log's.
    held: Option<(u64, u64)>,
    lost: bool,
    pub state: WorldState,
}

#[cfg(unix)]
fn file_identity(meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn file_identity(_meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

impl LogWatcher {
    /// The one log followed is gone for this follower: its state is forgotten, and it reads nothing more.
    fn lose(&mut self) {
        self.lost = true;
        self.caught_up = false;
        self.state = WorldState::default();
    }

    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, file: None, lines: Lines::default(), caught_up: false, live: false, last_read: None, only: None, skip: None, held: None, lost: false, state: WorldState::default() }
    }

    /// A follower of one log file only, from its start.
    pub fn of_file(path: PathBuf) -> Self {
        let dir = path.parent().map(Path::to_path_buf);
        Self { only: Some(path), file: Some(PathBuf::new()), ..Self::new(dir) }
    }

    /// Leaves out the logs `skip` says yes to when it picks the newest one.
    pub fn set_skip(&mut self, skip: SkipLog) {
        self.skip = Some(skip);
    }

    /// Whether everything the log holds was read: until then the state may be an hour old (a world left long ago).
    pub fn caught_up(&self) -> bool {
        self.caught_up && !self.lost
    }

    /// A follower of one log whose file could no longer be opened, or was replaced at its path: nothing it says counts.
    pub fn lost(&self) -> bool {
        self.lost
    }

    /// The file a follower of one log holds (device, inode), once it opened it.
    pub fn held(&self) -> Option<(u64, u64)> {
        self.held
    }

    /// Whether the last poll's events happen now: a join read back from the time before following began (when Orbiters
    /// started while VRChat ran) is not one.
    pub fn live(&self) -> bool {
        self.live
    }

    /// The log the last poll read (its file name) and the bytes whose events it gave, from and to (what is read of a line
    /// still being written is not among them).
    pub fn last_read(&self) -> Option<(&str, u64, u64)> {
        self.last_read.as_ref().map(|(name, from, to)| (name.as_str(), *from, *to))
    }

    /// Poll the file selected by Home. A rotated file starts a new cursor, with the same
    /// catch-up semantics as an ordinary poll. Never look for another file in the directory.
    #[cfg(target_os = "macos")]
    pub fn poll_file(&mut self, path: &Path) -> Vec<LogEvent> {
        if self.only.as_deref() != Some(path) {
            self.held = None;
            self.lost = false;
            self.only = Some(path.to_path_buf());
            self.dir = path.parent().map(Path::to_owned);
        }
        self.poll()
    }

    /// Reads what was appended since the last call; returns the new events (state is updated too). A log first seen
    /// is read from its last join on: what came before is a world left already.
    pub fn poll(&mut self) -> Vec<LogEvent> {
        let mut events = Vec::new();
        let was_caught_up = self.caught_up;
        self.last_read = None;
        self.live = false;
        let Some(dir) = self.dir.clone().or_else(crate::paths::vrchat_log_dir) else { return events };
        let newest = match (&self.only, &self.skip) {
            (Some(only), _) => Some(only.clone()),
            (None, Some(skip)) => newest_log_where(&dir, |p| !skip(p)),
            (None, None) => newest_log(&dir),
        };
        let Some(newest) = newest else { return events };
        if self.lost {
            return events;
        }
        let Ok(mut f) = File::open(&newest) else {
            // Not readable now: what was read is no longer known to be the log as it is.
            self.caught_up = false;
            // Where a file's identity can be held (not on Windows, whose VRChat may hold its log a moment), a held log
            // that does not open is lost.
            if self.only.is_some() && cfg!(unix) {
                self.lose();
            }
            return events;
        };
        let Ok(meta) = f.metadata() else {
            self.caught_up = false;
            return events;
        };
        if self.only.is_some() {
            let identity = file_identity(&meta);
            match self.held {
                None => self.held = identity,
                Some(held) if Some(held) != identity => {
                    self.lose();
                    return events;
                }
                Some(_) => {}
            }
        }
        let len = meta.len();
        let mut live = was_caught_up;
        if self.file.as_ref() != Some(&newest) {
            // A new VRChat run, the previous world forgotten. One that began while another log was followed happens
            // now, read whole; one already under way when Orbiters started is read from its last join.
            live = self.file.is_some();
            self.lines = Lines::at(if live { 0 } else { last_join(&mut f, len).unwrap_or(0) });
            self.file = Some(newest.clone());
            self.state = WorldState { log_file: Some(newest.clone()), ..Default::default() };
            self.caught_up = false;
        } else if len < self.lines.position() {
            // Truncated: what it said is gone. Following one log, that log is lost; else read again from its start.
            if self.held.is_some() {
                self.lose();
                return events;
            }
            self.lines = Lines::default();
            self.state = WorldState { log_file: Some(newest.clone()), ..Default::default() };
        }
        let from = self.lines.taken();
        let state = &mut self.state;
        let all = self.lines.read(&f, len, PER_POLL, |line| {
            if let Some(e) = parse_bytes(line) {
                state.apply(&e);
                events.push(e);
            }
        });
        self.caught_up = all.unwrap_or(false);
        self.live = live;
        let name = newest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.last_read = Some((name, from, self.lines.taken()));
        events
    }
}

/// Reads into `into` from byte `at` of `file`, wherever its own position is (Windows moves it all the same).
fn read_at(file: &File, at: u64, into: &mut [u8]) -> std::io::Result<usize> {
    #[cfg(test)]
    tests::READ.with(|read| read.set(read.get() + into.len() as u64));
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_at(file, into, at);
    #[cfg(windows)]
    std::os::windows::fs::FileExt::seek_read(file, into, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1206: VRChat's tracking scale, as the owner's log of 2026-12-05 and the sandbox's say it.
    #[test]
    fn spawning_in_the_same_poll_as_join_closes_the_loading_window_before_player_api() {
        let join = "2026.10.19 03:30:07 Log        -  [Behaviour] Joining wrld_00000000-0000-0000-0000-000000000001:123";
        let spawn = "2026.10.19 03:30:15 Log        -  [Behaviour] Spawning players";
        let mut world = WorldState::default();
        for line in [join, spawn] { world.apply(&parse_line(line).unwrap()); }
        assert!(world.in_world && world.spawn_started && !world.arrived);
        world.apply(&LogEvent::LeftRoom { at: None });
        assert!(!world.spawn_started && !world.in_world);
        world.apply(&parse_line(join).unwrap());
        assert!(!world.spawn_started && world.in_world);
    }

    #[test]
    fn vrchat_s_tracking_scale_is_read() {
        let line = "2026.10.19 19:02:12 Debug      -  [VRCTrackingManager] [IK Debug Log] Changed player height... tracking scale:1.063266 eye height:1.624643";
        assert_eq!(parse_line(line), Some(LogEvent::TrackingScale { millionths: 1_063_266 }));
        assert_eq!(parse_line("2026.10.19 19:02:12 Debug      -  [VRCTrackingManager] [IK Debug Log] Changed player height... tracking scale:nope"), None);
        // Said by a world script, not VRChat: not at the message's start.
        assert_eq!(parse_line("2026.10.19 19:02:12 Debug      -  [Udon] [VRCTrackingManager] [IK Debug Log] Changed player height... tracking scale:3"), None);
    }

    const WORLD_A: &str = "wrld_5a3b0008-1a2b-4c3d-8e4f-0a1b2c3d0008";
    const WORLD_B: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
    const ME: &str = "usr_8784f94a-27ed-4a3b-9c1d-112233445566";
    const FRIEND: &str = "usr_a1c3e5f7-2b4d-4f6a-8c0e-1a2b3c4d5e6f";

    /// A line as VRChat writes it, at 20:23:20.
    fn line(message: &str) -> String {
        format!("2026.10.18 20:23:20 Debug      -  {message}")
    }

    /// 2026-12-02's start into a world chosen in Home's Where, as VRChat logged it (ids made up): it went home, the link came
    /// while it entered the home world and was ignored. Then a link once it was in (taken), and an instance it could not make.
    #[test]
    fn travels_say_where_vrchat_is_and_what_became_of_a_link() {
        let home = format!("{WORLD_A}:15641~private({ME})~canRequestInvite~region(eu)");
        let asked = format!("{WORLD_B}:32128~hidden({ME})~region(eu)");
        let mut t = Travels::default();
        assert!(!t.read);
        let start = [
            line("[Behaviour] Going to Home Location: wrld_5a3b0008-1a2b-4c3d-8e4f-0a1b2c3d0008"),
            line(&format!("[Behaviour] Destination set: {home}")),
            line("[Behaviour] Entering Room: Sample Home"),
            line(&format!("[Behaviour] Joining {home}")),
            line("[Behaviour] Joining or Creating Room: Sample Home"),
            line("[Behaviour] Successfully joined room"),
            format!("2026.10.18 20:23:23 Debug      -  VRCNP: Received URL 'vrchat://launch?ref=orbiters.cc&id={asked}'"),
            format!("2026.10.18 20:23:23 Warning    -  VRCNP: received instance '{asked}' while not in a room, ignoring"),
        ]
        .join("\n");
        t.read(&start);
        assert_eq!((t.read, t.joins, t.at.as_deref(), t.name.as_deref(), t.entered), (true, 1, Some(home.as_str()), Some("Sample Home"), false));
        assert_eq!((t.ignored, t.ignored_at.as_deref()), (1, Some(asked.as_str())));
        t.read(&[line("[Behaviour] Finished entering world."), line("[Behaviour] Initialized PlayerAPI \"Sample Name\" is local")].join("\n"));
        assert!(t.entered, "in a room: a link is taken now");
        t.read(&[line("[Behaviour] OnLeftRoom"), line("[Behaviour] Entering Room: Sample Garden"), line(&format!("[Behaviour] Joining {asked}"))].join("\n"));
        assert_eq!((t.joins, t.at.as_deref(), t.name.as_deref(), t.entered), (2, Some(asked.as_str()), Some("Sample Garden"), false));
        let bad = format!("{WORLD_B}:7~private({ME})~region(eu)~nonce(x)");
        t.read(&format!("2026.10.18 20:24:00 Error      -  Failed creating world instance {bad}: Bad response data.\r\n"));
        assert_eq!((t.refused, t.refused_at.clone()), (1, Some((bad, "Bad response data.".to_string()))));
        // A running VRChat that does not travel on a link opens the world's page instead (sandbox, 2026-12-03).
        t.read("2026.10.18 20:24:00 Warning    -  VP MainMenuWorlds OnPageAddedToStack()
2026.10.18 20:24:00 Warning    -  VP MainMenuWorlds AboutToNavigate() MainMenuWorlds
");
        assert_eq!(t.world_pages, 1);
        // Nothing else moves them: not a friend's join, not a line of another shape, not an id outside VRChat's grammar.
        let before = t.clone();
        t.read(&[line(&format!("[Behaviour] OnPlayerJoined Sample Friend ({FRIEND})")), "VRCNP: received instance 'x' while not in a room".into(), line("[Behaviour] Joining wrld_../../x:1")].join("\n"));
        assert_eq!(t, before);
    }

    fn event(message: &str) -> LogEvent {
        parse_line(&line(message)).unwrap_or_else(|| panic!("no event in {message}"))
    }

    /// The N4N0 world's lines (contracts `Docs/world-feedback.md`, Log lines): at the start of a message of VRChat's own
    /// shape only, whole, with their time.
    #[test]
    fn world_lines_are_read_at_the_start_of_a_message_only() {
        let message = r#"[N4N0-Feedback] {"v":1,"t":"hello","session":"5f3a9c01","seq":1}"#;
        match event(message) {
            LogEvent::WorldLine { message: read, at } => {
                assert_eq!(read, message);
                assert!(at.is_some());
            }
            other => panic!("{other:?}"),
        }
        assert!(!matches!(parse_line(&line(&format!("[Behaviour] OnPlayerJoined {message}"))), Some(LogEvent::WorldLine { .. })), "a display name");
        assert_eq!(parse_line(&format!("   {message}")), None, "a further line of a script's message");
        let long = format!("[N4N0-Feedback] {}", "x".repeat(orbiters_contracts::world_feedback::MAX_LINE));
        assert_eq!(parse_line(&line(&long)), None);
    }

    /// VRChat's Main Menu as its log tells it, in the order a log had them (the day and the ids made up): opened from
    /// the Quick Menu on Social, a tab to Worlds, a user's page over it, closed; opened again and gone with a world change.
    #[test]
    fn the_main_menu_is_up_from_its_first_page_shown_to_its_last_hidden() {
        let recorded = [
            "2026.10.19 01:38:13 Debug      -  [VRCTrackingManager] [IK Debug Log] Setting controller (ignoreTrackers: False) visibility: True",
            "2026.10.19 01:38:13 Warning    -  VP MainMenuSocial OnPageAddedToStack()",
            "2026.10.19 01:38:13 Warning    -  VP MainMenuSocial AboutToNavigate() MainMenuSocial",
            "2026.10.19 01:38:13 Warning    -  VP MainMenuSocial Start()",
            "2026.10.19 01:38:13 Warning    -  VP MainMenuSocial OnPageAboutToShow()",
            "2026.10.19 01:38:13 Warning    -  VP MainMenuSocial OnPageShown()",
            "2026.10.19 02:03:35 Warning    -  VP MainMenuSocial OnPageAboutToHide()",
            "2026.10.19 02:03:35 Warning    -  VP MainMenuWorlds AboutToNavigate() MainMenuWorlds",
            "2026.10.19 02:03:35 Warning    -  VP MainMenuWorlds OnPageAboutToShow()",
            "2026.10.19 02:03:35 Warning    -  VP MainMenuSocial OnPageHidden()",
            "2026.10.19 02:03:35 Warning    -  VP MainMenuWorlds OnPageShown()",
            "2026.10.19 02:03:48 Warning    -  VP MainMenuUserDetails AboutToNavigate() MainMenuUserDetails?id=usr_8784f94a-27ed-4a3b-9c1d-112233445566",
            "2026.10.19 02:03:48 Warning    -  VP MainMenuUserDetails OnPageAboutToShow()",
            "2026.10.19 02:03:48 Warning    -  VP MainMenuWorlds OnPageHidden()",
            "2026.10.19 02:03:58 Warning    -  VP MainMenuWorlds OnPageAboutToShow()",
            "2026.10.19 02:03:58 Warning    -  VP MainMenuUserDetails OnPageHidden()",
            "2026.10.19 02:03:58 Warning    -  VP MainMenuWorlds OnPageShown()",
            "2026.10.19 02:04:10 Warning    -  VP QuickMenuSelectedUserVN OnPageShown()",
            "2026.10.19 02:04:41 Warning    -  VP MainMenuWorlds OnWillCloseAllChildPages()",
            "2026.10.19 02:04:41 Warning    -  VP MainMenuWorlds OnPageAboutToHide()",
            "2026.10.19 02:04:41 Warning    -  VP MainMenuWorlds OnPageHidden()",
            "2026.10.19 02:04:41 Warning    -  VP MainMenuWorlds OnPageHidden()",
            "2026.10.19 02:04:41 Warning    -  VP MainMenuWorlds Finish()",
        ];
        let mut world = WorldState::default();
        let mut seen = Vec::new();
        for l in recorded {
            if let Some(e) = parse_line(l) {
                if let LogEvent::MenuPage { page, .. } = &e {
                    assert!(!page.contains("usr_") && !page.contains('?'), "only the page's name: {page}");
                }
                world.apply(&e);
            }
            seen.push(world.main_menu.up());
        }
        // Up from its first page about to show, through the tabs and the page over them, to its last page hidden.
        assert_eq!(seen.iter().position(|up| *up), Some(4));
        assert!(seen[4..seen.len() - 3].iter().all(|up| *up), "{seen:?}");
        assert!(!world.main_menu.up());
        assert_eq!(world.main_menu.changes, 2, "up once, down once: a tab or a page over it is no change");
        assert_eq!(world.main_menu.at, crate::visited::log_time("2026.10.19 02:04:41"));
        // A Quick Menu page is no Main Menu.
        assert!(matches!(parse_line(recorded[17]), Some(LogEvent::MenuPage { shown: true, .. })));
        // Up again, and a world change takes it away whatever its pages said.
        world.apply(&parse_line("2026.10.19 02:05:00 Warning    -  VP MainMenuLiveNowV2 OnPageShown()").unwrap());
        assert!(world.main_menu.up());
        world.apply(&LogEvent::LeftRoom { at: None });
        assert!(!world.main_menu.up());
        assert_eq!(world.main_menu.changes, 4);
        // Not VRChat's shape, or another step: nothing.
        assert_eq!(parse_line("VP MainMenuWorlds OnPageShown()"), None);
        assert_eq!(parse_line(&line("VP MainMenuWorlds Start()")), None);
        assert_eq!(parse_line(&line("VP Main Menu OnPageShown()")), None);
    }

    /// VRChat holding the player still (batch 1235): said for its Main Menu, on a page its log does not name, and for its camera set flying, which is told
    /// apart by its own line in the same second. The lines are as logs have them, on a made-up day.
    #[test]
    fn the_player_held_still_is_told_and_not_when_the_camera_flies() {
        const HELD: &str = "Debug      -  [VRCVrIkController] [IK Debug Log] Immobile status changed to:";
        const FLIES: &str = "Debug      -  [VRC_Camera]Toggle: Flying";
        let mut world = WorldState::default();
        let mut say = |l: &str| {
            world.apply(&parse_line(&format!("2026.10.19 {l}")).expect(l));
            (world.held_still.still, world.held_still.flying, world.held_still.changes)
        };
        assert_eq!(say(&format!("12:49:12 {HELD} True")), (true, false, 1));
        assert_eq!(say(&format!("12:49:40 {HELD} False")), (false, false, 2));
        say(&format!("20:10:55 {FLIES}"));
        assert_eq!(say(&format!("20:10:56 {HELD} True")), (false, true, 3), "its camera");
        say(&format!("20:25:26 {FLIES}"));
        assert_eq!(say(&format!("20:25:26 {HELD} False")), (false, false, 4));
        assert_eq!(say(&format!("20:25:40 {HELD} True")), (true, false, 5), "long after the camera");
        world.apply(&LogEvent::LeftRoom { at: None });
        assert!(!world.held_still.still && !world.main_menu.up());
        assert_eq!(parse_line(&line("[VRCVrIkController] [IK Debug Log] Immobile status changed to: maybe")), None);
        assert_eq!(parse_line("[VRCVrIkController] [IK Debug Log] Immobile status changed to: True"), None, "not VRChat's shape");
        assert_eq!(parse_line(&line("[VRC_Camera]Toggle: FlyingX")), None);
    }

    /// The microphone VRChat listens to is what N4N0 listens to (batch 1235): by its name when one was chosen in VRChat, none
    /// while it follows the computer's default. It stays from a world to the next.
    #[test]
    fn vrchat_s_microphone_is_read() {
        let mut world = WorldState::default();
        let said = |name: &str| parse_line(&line(&format!("[Behaviour] Microphone device changing to '{name}'"))).unwrap();
        world.apply(&said("Headset (It's Mine)"));
        assert_eq!(world.microphone.as_deref(), Some("Headset (It's Mine)"));
        world.apply(&LogEvent::LeftRoom { at: None });
        assert!(world.microphone.is_some());
        world.apply(&said("System Default"));
        assert_eq!(world.microphone, None);
        assert_eq!(parse_line(&line("[Behaviour] Microphone device changing to nothing")), None);
    }

    /// Each picture VRChat's camera takes is one more (batch 1233: its shutter is over); the file's name is not kept, and what a world writes
    /// with the same words in the middle of its own is none.
    #[test]
    fn a_picture_vrchat_s_camera_took_is_counted() {
        let mut world = WorldState::default();
        for n in 1..=2 {
            let taken = parse_line(&line("[VRC Camera] Took screenshot to: D:\\Pictures\\VRChat\\2026-10\\VRChat_2026-10-19_20-30-32.123_3840x2160.png")).unwrap();
            assert_eq!(taken, LogEvent::PictureTaken);
            world.apply(&taken);
            assert_eq!(world.pictures_taken, n);
        }
        assert_eq!(parse_line(&line("[World] [VRC Camera] Took screenshot to: x")), None);
        assert_eq!(picture_file(line("[VRC Camera] Took screenshot to: D:\\P\\VRChat_a.png\r").as_bytes()), Some("D:\\P\\VRChat_a.png"));
        assert_eq!(picture_file(line("[World] [VRC Camera] Took screenshot to: x").as_bytes()), None);
        assert_eq!(picture_file(line("[VRC Camera] Took screenshot to: ").as_bytes()), None);
    }

    /// Enzo, 2026-12-08: "When I click the button respawn in the quick menu it closes it but not the overlay menu." VRChat names no
    /// Quick Menu closing; what it writes when it places the player anew (his log: alone, in the second of his click on Respawn) and
    /// when the room is left (Go Home, a join, a portal) counts as VRChat moving the player, with the line's time.
    #[test]
    fn a_respawn_or_a_room_left_is_vrchat_moving_the_player() {
        let respawn = "2026.10.19 03:47:44 Debug      -  [VRCTrackingManager] [IK Debug Log] Setting seated play mode: False";
        let mut world = WorldState::default();
        assert_eq!(world.moves.count, 0);
        let placed = parse_line(respawn).unwrap();
        assert_eq!(placed, LogEvent::Placed { at: crate::visited::log_time("2026.10.19 03:47:44") });
        world.apply(&placed);
        let respawned = crate::visited::log_time("2026.10.19 03:47:44");
        assert_eq!(world.moves.recent, vec![PlayerMove { n: 1, room: false, at: respawned }]);
        // A seat takes the player: the same line, True; told from rooms left, as it says less (a seat may leave the Quick Menu up).
        world.apply(&parse_line(&line("[VRCTrackingManager] [IK Debug Log] Setting seated play mode: True")).unwrap());
        assert_eq!(world.moves.recent.iter().map(|m| (m.n, m.room)).collect::<Vec<_>>(), vec![(1, false), (2, false)]);
        // Leaving the room (Go Home, a join, a rejoin), with its line's time, and the join that follows: each a room change.
        let left = parse_line("2026.10.19 03:50:02 Log        -  [Behaviour] OnLeftRoom").unwrap();
        assert_eq!(left, LogEvent::LeftRoom { at: crate::visited::log_time("2026.10.19 03:50:02") });
        world.apply(&left);
        world.apply(&parse_line(&format!("2026.10.19 03:50:03 Debug      -  [Behaviour] Joining {WORLD_A}:1")).unwrap());
        // Each with its own time, in the log's order: two of a kind read together are two (batch 1208 re-check, c).
        let rooms: Vec<_> = world.moves.after(2).map(|m| (m.n, m.room, m.at)).collect();
        assert_eq!(rooms, vec![(3, true, crate::visited::log_time("2026.10.19 03:50:02")), (4, true, crate::visited::log_time("2026.10.19 03:50:03"))]);
        assert_eq!(world.moves.after(4).count(), 0);
        // Only the latest are kept, with their places.
        for _ in 0..PlayerMoves::KEPT {
            world.apply(&left);
        }
        assert_eq!(world.moves.recent.len(), PlayerMoves::KEPT);
        assert_eq!((world.moves.count, world.moves.recent[0].n), (4 + PlayerMoves::KEPT as u64, 5));
        // The tracking lines around it, another word, or a script's line: nothing.
        assert_eq!(parse_line(&line("[VRCTrackingManager] [IK Debug Log] Setting controller (ignoreTrackers: True) visibility: True")), None);
        assert_eq!(parse_line(&line("[VRCTrackingManager] [IK Debug Log] Setting seated play mode: maybe")), None);
        assert_eq!(parse_line("[VRCTrackingManager] [IK Debug Log] Setting seated play mode: False"), None);
    }

    #[test]
    fn the_instance_is_known_by_its_hash_only_while_in_it() {
        let mut world = WorldState::default();
        assert_eq!(world.instance_hash(), None);
        let line = "2026.10.25 10:00:00 Debug      -  [Behaviour] Joining wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b:77505~group(grp_1d2e3f40-1a2b-4c3d-9e8f-0a1b2c3d4e5f)~groupAccessType(public)~region(eu)";
        world.apply(&parse_line(line).expect("a join"));
        assert_eq!(world.instance_hash().as_deref(), Some("952c84c07b16eedff77c95ffef47dd8a24a378c20469b78964b4bad467770fbf"));
        world.apply(&LogEvent::LeftRoom { at: None });
        assert_eq!(world.instance_hash(), None, "left: no instance");
    }

    #[test]
    fn parses_lines() {
        let joining = format!("2026.10.18 20:23:20 Debug      -  [Behaviour] Joining {WORLD_A}:77505~group(grp_9)~groupAccessType(public)~region(eu)");
        match parse_line(&joining) {
            Some(LogEvent::Joining { world_id, instance, at }) => {
                assert_eq!((world_id.as_str(), instance.as_str()), (WORLD_A, "77505~group(grp_9)~groupAccessType(public)~region(eu)"));
                assert!(at.is_some());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse_line("2026.10.18 20:23:20 Debug      -  [Behaviour] Entering Room: Beach Volleyball"),
            Some(LogEvent::EnteringRoom { name: "Beach Volleyball".into() })
        );
        assert_eq!(event("[Behaviour] Joining or Creating Room: Beach Volleyball"), LogEvent::JoinedRoom { name: "Beach Volleyball".into() });
        assert_eq!(parse_line("2026.10.18 20:59:59 Log        -  [Behaviour] OnLeftRoom\r"), Some(LogEvent::LeftRoom { at: crate::visited::log_time("2026.10.18 20:59:59") }));
        assert_eq!(parse_line("2026.10.18 20:23:18 Warning    -  Path already exists, skipping: /usercamera/Pose"), None);
    }

    #[test]
    fn only_vrchats_own_lines_count() {
        let join = format!("[Behaviour] Joining {WORLD_B}:1");
        // A world script's message holding the marker, a further line of a message, no time, a name holding it.
        assert_eq!(parse_line(&line(&format!("[MyWorldScript] {join}"))), None);
        assert_eq!(parse_line(&join), None);
        assert_eq!(parse_line(&format!("  {join}")), None);
        assert_eq!(parse_line(&format!("2026.10.18 20:23:20 -  {join}")), None, "no level");
        assert!(matches!(parse_line(&line(&format!("[Behaviour] OnPlayerJoined x {join} (usr_x)"))), Some(LogEvent::PlayerJoined { .. })));
        // Ids that are not VRChat's.
        assert_eq!(parse_line(&line("[Behaviour] Joining wrld_5a3b0008-1a2b:1")), None);
        assert_eq!(parse_line(&line("[Behaviour] Joining wrld_../../x:1")), None);
        assert_eq!(parse_line(&line(&format!("[Behaviour] Joining {}:1", WORLD_A.to_uppercase().replace("WRLD", "wrld")))), None);
        assert_eq!(parse_line(&line(&format!("[Behaviour] Joining {WORLD_A}:1\"/../x"))), None, "an instance with a quote");
        assert_eq!(
            event("[Behaviour] OnPlayerJoined Some One (usr_8784f94a-27ed)"),
            LogEvent::PlayerJoined { name: "Some One (usr_8784f94a-27ed)".into(), user_id: String::new(), at: crate::visited::log_time("2026.10.18 20:23:20") },
            "a short id is part of the name"
        );
    }

    #[test]
    fn parses_people_avatars_and_videos() {
        assert_eq!(
            parse_line(&format!("2026.10.18 20:23:34 Debug      -  [Behaviour] OnPlayerJoined Some One (2) ({ME})")),
            Some(LogEvent::PlayerJoined { name: "Some One (2)".into(), user_id: ME.into(), at: crate::visited::log_time("2026.10.18 20:23:34") })
        );
        assert_eq!(
            parse_line("2026.10.18 20:34:02 Debug      -  [Behaviour] OnPlayerLeft Old Name"),
            Some(LogEvent::PlayerLeft { name: "Old Name".into(), user_id: String::new(), at: crate::visited::log_time("2026.10.18 20:34:02") })
        );
        assert_eq!(parse_line(&line("[Behaviour] OnPlayerLeftRoom")), None);
        assert_eq!(
            parse_line("2026.10.18 20:23:34 Debug      -  [Behaviour] Initialized PlayerAPI \"Me Myself\" is local"),
            Some(LogEvent::LocalPlayer { name: "Me Myself".into() })
        );
        assert_eq!(parse_line("2026.10.18 20:23:34 Debug      -  [Behaviour] Initialized PlayerAPI \"You\" is remote"), None);
        assert_eq!(
            parse_line("2026.10.18 20:23:33 Debug      -  [Behaviour] Switching Me Myself to avatar Orbit v4"),
            Some(LogEvent::AvatarSwitched { player: "Me Myself".into(), avatar: "Orbit v4".into(), at: crate::visited::log_time("2026.10.18 20:23:33") })
        );
        let video = parse_line("2026.10.18 21:33:13 Debug      -  [Video Playback] Attempting to resolve URL 'https://www.youtube.com/watch?v=36YnV9STBqc'");
        match video {
            Some(LogEvent::Video { url, at }) => {
                assert_eq!(url, "https://www.youtube.com/watch?v=36YnV9STBqc");
                assert!(at.is_some());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn knows_who_is_there_and_what_i_wear() {
        let mut s = WorldState::default();
        for message in [
            format!("[Behaviour] Joining {WORLD_A}:1"),
            "[Behaviour] Initialized PlayerAPI \"Me\" is local".into(),
            format!("[Behaviour] OnPlayerJoined Me ({ME})"),
            format!("[Behaviour] OnPlayerJoined Friend ({FRIEND})"),
            "[Behaviour] Switching Friend to avatar Fox".into(),
            "[Behaviour] Switching Me to avatar Orbit".into(),
            "[Video Playback] Attempting to resolve URL 'https://youtu.be/x'".into(),
        ] {
            s.apply(&event(&message));
        }
        assert_eq!(s.players.len(), 2);
        assert_eq!(s.others(), 1);
        assert_eq!(s.avatar_name.as_deref(), Some("Orbit"));
        assert_eq!(s.last_video.as_ref().map(|v| v.url.as_str()), Some("https://youtu.be/x"));
        assert_eq!(s.other_avatars(), [("Fox".to_string(), 1)].into(), "names of avatars only, mine left out");
        s.apply(&event(&format!("[Behaviour] OnPlayerLeft Friend ({FRIEND})")));
        assert_eq!(s.others(), 0);
        assert!(s.other_avatars().is_empty());
        s.apply(&event(&format!("[Behaviour] Joining {WORLD_B}:2")));
        assert!(s.players.is_empty() && s.last_video.is_none(), "a new instance starts empty");
        assert_eq!(s.avatar_name.as_deref(), Some("Orbit"), "the avatar stays");
    }

    #[test]
    fn a_name_that_holds_to_avatar_is_not_mine() {
        let mut s = WorldState::default();
        s.apply(&event("[Behaviour] Initialized PlayerAPI \"Me\" is local"));
        s.apply(&event(&format!("[Behaviour] OnPlayerJoined Me ({ME})")));
        s.apply(&event(&format!("[Behaviour] OnPlayerJoined Me to avatar X ({FRIEND})")));
        s.apply(&event("[Behaviour] Switching Me to avatar Orbit"));
        // The other person, whose name starts like the line about me would.
        s.apply(&event("[Behaviour] Switching Me to avatar X to avatar Fox"));
        assert_eq!(s.avatar_name.as_deref(), Some("Orbit"));
        assert_eq!(s.avatars.get("Me to avatar X").map(String::as_str), Some("Fox"));
        // An avatar whose name holds the words, worn by me.
        s.apply(&event("[Behaviour] Switching Me to avatar Fly to avatar heaven"));
        assert_eq!(s.avatar_name.as_deref(), Some("Fly to avatar heaven"));
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn follows_a_growing_log() {
        let dir = temp_dir("growing");
        let path = dir.join("output_log_2026-10-20_00-00-00.txt");
        let joining = line(&format!("[Behaviour] Joining {WORLD_A}:1"));
        std::fs::write(&path, format!("x\n{joining}\n\n{}\r\npartial", line("[Behaviour] Joining or Creating Room: A"))).unwrap();
        let mut w = LogWatcher::new(Some(dir.clone()));
        assert_eq!(w.poll().len(), 2);
        assert_eq!(w.state.world_name.as_deref(), Some("A"));
        assert!(w.caught_up() && !w.live(), "read back from before following began");
        assert_eq!(w.last_read().map(|(name, from, _)| (name.to_string(), from)), Some(("output_log_2026-10-20_00-00-00.txt".into(), 2)));
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f, " line\n{}", line("[Behaviour] OnLeftRoom")).unwrap();
        drop(f);
        assert!(matches!(w.poll()[..], [LogEvent::LeftRoom { .. }]));
        assert!(!w.state.in_world && w.live());
        // A VRChat started while this one was followed: its log is read whole, as it happens.
        std::fs::write(dir.join("output_log_2026-10-20_09-00-00.txt"), format!("{}\n", line(&format!("[Behaviour] Joining {WORLD_B}:7")))).unwrap();
        let events = w.poll();
        assert!(matches!(events.as_slice(), [LogEvent::Joining { world_id, .. }] if world_id == WORLD_B), "{events:?}");
        assert!(w.live() && w.state.world_id.as_deref() == Some(WORLD_B));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_long_log_is_read_from_its_last_join() {
        let dir = temp_dir("long");
        let mut text = String::new();
        text.push_str(&format!("{}\n{}\n", line(&format!("[Behaviour] Joining {WORLD_A}:1")), line("[Behaviour] Joining or Creating Room: Old")));
        // Megabytes of a world's chatter, a fake join among it, then the last real join and what followed it.
        let chatter = format!("{}\n", line(&format!("[Script] tick [Behaviour] Joining {WORLD_A}:9")));
        while text.len() < 3 * BLOCK {
            text.push_str(&chatter);
        }
        let last = text.len() as u64;
        text.push_str(&format!("{}\n", line(&format!("[Behaviour] Joining {WORLD_B}:2"))));
        text.push_str(&format!("{}\n", line("[Behaviour] Joining or Creating Room: New")));
        text.push_str(&format!("{}\n", line(&format!("[Behaviour] OnPlayerJoined Friend ({FRIEND})"))));
        let path = dir.join("output_log_2026-10-20_00-00-00.txt");
        std::fs::write(&path, &text).unwrap();
        assert_eq!(last_join(&mut File::open(&path).unwrap(), text.len() as u64), Some(last));
        let mut w = LogWatcher::new(Some(dir.clone()));
        let events = w.poll();
        assert_eq!(events.len(), 3, "only what follows the last join: {events:?}");
        assert_eq!((w.state.world_id.as_deref(), w.state.world_name.as_deref(), w.state.players.len()), (Some(WORLD_B), Some("New"), 1));
        assert!(w.caught_up());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn lines_are_read_in_blocks_and_long_ones_passed_over() {
        let dir = temp_dir("blocks");
        let path = dir.join("log.txt");
        let left = line("[Behaviour] OnLeftRoom");
        // A line longer than any kept, holding what would be a line if it were cut at a block's end.
        let huge = format!("{}{}", "z".repeat(MAX_LINE + BLOCK - 3), line("[Behaviour] OnLeftRoom"));
        std::fs::write(&path, format!("{left}\r\n{huge}\n{left}\npartial")).unwrap();
        let len = std::fs::metadata(&path).unwrap().len();
        let mut lines = Vec::new();
        let file = File::open(&path).unwrap();
        let mut reader = Lines::default();
        let all = reader.read(&file, len, u64::MAX, |l| lines.push(parse_bytes(l))).unwrap();
        let to = reader.taken();
        assert_eq!(lines.iter().filter(|e| matches!(e, Some(LogEvent::LeftRoom { .. }))).count(), 2, "the first and the last, not the long one");
        assert_eq!((to, all), (len - "partial".len() as u64, true));
        // A budget stops at a line's end, and the next read goes on from there.
        let mut reader = Lines::default();
        let all = reader.read(&file, len, 1, |_| {}).unwrap();
        assert_eq!((reader.taken(), all), (left.len() as u64 + 2, false));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_run_that_began_last_is_followed() {
        let dir = temp_dir("newest");
        std::fs::write(dir.join("output_log_2026-10-20_10-00-00.txt"), "").unwrap();
        std::fs::write(dir.join("output_log_2026-10-19_23-00-00.txt"), "").unwrap();
        // Written to last, but older.
        std::fs::write(dir.join("output_log_2026-10-19_23-00-00.txt"), "touched").unwrap();
        std::fs::write(dir.join("output_log_notes.txt"), "").unwrap();
        assert_eq!(newest_log(&dir).unwrap().file_name().unwrap(), "output_log_2026-10-20_10-00-00.txt");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_side_sessions_log_is_followed_by_its_session_and_skipped_by_the_app() {
        let dir = temp_dir("sides");
        let person = dir.join("output_log_2026-11-15_01-00-00.txt");
        let side = dir.join("output_log_2026-11-15_01-08-16.txt");
        std::fs::write(&person, format!("{}\n", line(&format!("[Behaviour] Joining {WORLD_A}:1~private(usr_a)~region(eu)")))).unwrap();
        std::fs::write(&side, format!("{}\n", line(&format!("[Behaviour] Joining {WORLD_B}:2~private(usr_b)~region(eu)")))).unwrap();
        // The app: newer is the side session's, which it must not follow.
        let mut app = LogWatcher::new(Some(dir.clone()));
        let side_path = side.clone();
        app.set_skip(std::sync::Arc::new(move |p: &Path| p == side_path));
        app.poll();
        assert_eq!(app.state.log_file.as_deref(), Some(person.as_path()));
        assert_eq!(app.state.world_id.as_deref(), Some(WORLD_A));
        // The session: its own log only, from its start, whatever is newer.
        std::fs::write(dir.join("output_log_2026-11-15_02-00-00.txt"), "").unwrap();
        let mut own = LogWatcher::of_file(side.clone());
        own.poll();
        assert_eq!(own.state.log_file.as_deref(), Some(side.as_path()));
        assert_eq!(own.state.world_id.as_deref(), Some(WORLD_B));
        std::fs::remove_dir_all(dir).ok();
    }

    /// Who is signed in is the last thing the log says of it, for certain or not at all: a later line that names nobody takes
    /// the earlier account with it, and a script's line names none. COR-1: nor does a line that is no record of VRChat's,
    /// whatever it says (a further line of a script's message).
    #[test]
    fn who_is_signed_in_is_the_last_thing_the_log_says_of_it() {
        let login = |who: &str| line(&format!("[Authentication - x] Preforming post login checks for {who}"));
        let (a, b) = (Some(("usr_a".to_string(), "Sample A".to_string())), Some(("usr_b".to_string(), "Sample (B)".to_string())));
        let read = |lines: &[String]| {
            let mut account = Account::default();
            account.read(&lines.join("\r\n"));
            (account.who, account.sure, account.signed_out)
        };
        let (of_a, of_b) = (login("Sample A (usr_a)"), login("Sample (B) (usr_b)"));
        assert_eq!(read(&["nothing".into()]), (None, false, false));
        assert_eq!(read(std::slice::from_ref(&of_a)), (a.clone(), true, false));
        assert_eq!(read(&[of_a.clone(), of_b.clone()]), (b, true, false));
        assert_eq!(read(&[of_a.clone(), login("Sample B (not an id)")]), (a.clone(), false, false), "names nobody: not known, a label is left");
        assert_eq!(read(&[of_a.clone(), login("Sample B")]), (a.clone(), false, false));
        assert_eq!(read(&[of_a.clone(), line("VP AuthSelectionPage OnPageShown()")]), (a.clone(), false, true));
        assert_eq!(read(&[line("[Authentication - x] No cached credentials found"), of_a.clone()]), (a.clone(), true, false));
        assert_eq!(read(&[line("[Authentication - x] No cached credentials found"), line("[World] post login checks for Sample A (usr_a)")]), (None, false, true));
        for fake in [
            line("[World] post login checks for Sample (B) (usr_b)"),
            line("post login checks for Sample (B) (usr_b)"),
            "Preforming post login checks for Sample (B) (usr_b)".into(),
            "[Authentication - x] Preforming post login checks for Sample (B) (usr_b)".into(),
            format!("   {of_b}"),
            "AuthSelectionPage OnPageShown".into(),
        ] {
            assert_eq!(read(std::slice::from_ref(&fake)), (None, false, false), "{fake}");
            assert_eq!(read(&[of_a.clone(), fake.clone()]), (a.clone(), false, false), "{fake}");
            assert_eq!(read(&[fake.clone(), of_a.clone()]), (a.clone(), true, false), "{fake}");
        }
    }

    thread_local! {
        /// The bytes read from logs by this test.
        pub(super) static READ: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    fn read_by(work: impl FnOnce()) -> u64 {
        let before = READ.with(|read| read.get());
        work();
        READ.with(|read| read.get()) - before
    }

    /// COR-2: an unfinished line is read once, however long and however often the log is looked at; while it grows, what is
    /// read is what was added; what follows its end is found, its tail never taken for a line.
    #[test]
    fn an_unfinished_line_is_read_once() {
        use std::io::Write;
        for long in [100, MAX_LINE / 2, 3 * MAX_LINE + 7] {
            let dir = temp_dir(&format!("unfinished-{long}"));
            let path = dir.join("output_log_2026-10-20_00-00-00.txt");
            let left = line("[Behaviour] OnLeftRoom");
            std::fs::write(&path, format!("{}\n{}", line(&format!("[Behaviour] Joining {WORLD_A}:1")), "z".repeat(long))).unwrap();
            let mut w = LogWatcher::new(Some(dir.clone()));
            assert_eq!(w.poll().len(), 1);
            assert!(w.caught_up());
            let idle = read_by(|| (0..10).for_each(|_| assert!(w.poll().is_empty())));
            assert_eq!(idle, 0, "nothing new was written ({long})");
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            let grown = read_by(|| {
                for _ in 0..10 {
                    f.write_all(&[b'z'; 1000]).unwrap();
                    assert!(w.poll().is_empty());
                }
            });
            assert_eq!(grown, 10_000, "what was added ({long})");
            let (_, _, to) = w.last_read().unwrap();
            // A reader that goes on from there (a history's) reads no part of it as a line.
            f.write_all(left.as_bytes()).unwrap();
            f.write_all(format!("\r\n{left}\n").as_bytes()).unwrap();
            assert!(matches!(w.poll()[..], [LogEvent::LeftRoom { .. }]), "the line after it, alone ({long})");
            let mut on = Lines::at(to);
            let mut events = Vec::new();
            let file = File::open(&path).unwrap();
            assert!(on.read(&file, file.metadata().unwrap().len(), u64::MAX, |l| events.extend(parse_bytes(l))).unwrap());
            assert_eq!(events.iter().filter(|e| matches!(e, LogEvent::LeftRoom { .. })).count(), 1, "{long}");
            assert_eq!(on.taken(), file.metadata().unwrap().len());
            std::fs::remove_dir_all(dir).ok();
        }
    }

    /// B1: the instance is only being joined from its `Joining` line (loading, then spawning) until VRChat says who is
    /// local in it: both intervals are no arrival, and a new join takes the arrival back.
    #[test]
    fn the_local_player_arrives_only_after_the_last_join() {
        let mut state = WorldState::default();
        let join = |instance: &str| parse_bytes(line(&format!("[Behaviour] Joining {WORLD_A}:{instance}")).as_bytes()).unwrap();
        state.apply(&join("1~private(usr_a)~region(eu)"));
        assert!(state.in_world && !state.arrived, "joining: loading");
        state.apply(&LogEvent::JoinedRoom { name: "A".into() });
        assert!(!state.arrived, "the room joined: spawning, not arrived");
        state.apply(&LogEvent::LocalPlayer { name: "Me".into() });
        assert!(state.arrived);
        state.apply(&join("2~private(usr_a)~region(eu)"));
        assert!(!state.arrived, "the next world: not arrived there");
        state.apply(&LogEvent::LeftRoom { at: None });
        state.apply(&LogEvent::LocalPlayer { name: "Me".into() });
        assert!(!state.arrived, "out of any instance");
    }

    /// B1: a follower of one log holds the file it opened first; replaced at its path, cut shorter or unreadable, it is
    /// lost for good and says nothing more (never the last private place it read).
    #[cfg(unix)]
    #[test]
    fn a_held_log_replaced_cut_or_unreadable_is_lost_for_good() {
        let dir = temp_dir("held");
        let log = dir.join("output_log_2026-11-23_01-06-20.txt");
        let joined = format!("{}\n{}\n", line(&format!("[Behaviour] Joining {WORLD_A}:1~private({ME})~region(eu)")), line("[Behaviour] Initialized PlayerAPI \"Me\" is local"));
        for change in ["replaced", "cut", "unreadable"] {
            std::fs::write(&log, &joined).unwrap();
            let mut own = LogWatcher::of_file(log.clone());
            own.poll();
            assert!(own.caught_up() && own.state.arrived && own.held().is_some(), "{change}");
            match change {
                "replaced" => {
                    let other = dir.join("other.txt");
                    std::fs::write(&other, &joined).unwrap();
                    std::fs::rename(&other, &log).unwrap();
                }
                "cut" => std::fs::write(&log, "x\n").unwrap(),
                _ => {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o000)).unwrap();
                }
            }
            own.poll();
            assert!(own.lost() && !own.caught_up() && own.state.instance.is_none(), "{change}: {:?}", own.state);
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
            std::fs::write(&log, &joined).unwrap();
            own.poll();
            assert!(own.lost() && !own.caught_up(), "{change}: never again");
            std::fs::remove_file(&log).ok();
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn local_avatar_data_line_tracks_worn_avatar_id() {
        let mut world = WorldState::default();
        let line = "2026.10.19 13:15:50 Debug      -  Loading Avatar Data:avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf";
        let ev = parse_line(line).expect("parses Loading Avatar Data");
        assert_eq!(ev, LogEvent::LocalAvatar { avatar_id: "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf".into() });
        world.apply(&ev);
        assert_eq!(world.local_avatar_id.as_deref(), Some("avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf"));
        // Rejects malformed / non-avatar lines.
        assert!(parse_line("2026.10.19 13:15:50 Debug      -  Loading Avatar Data:not_an_avatar").is_none());
        assert!(parse_line("2026.10.19 13:15:50 Debug      -  Loading Avatar Data:avtr_bad space").is_none());
        assert!(parse_line("2026.10.19 13:15:50 Debug      -  Loading Avatar Data:local:").is_none());
        // A Build & Test avatar put on after it is the one worn, whatever its name holds (batch 1233).
        for id in ["local:sdk_PlayerB1217", "local:sdk_M3 edge marks", "local:sdk_\u{30ad}\u{30c4}\u{30cd}"] {
            world.apply(&parse_line(&format!("2026.10.19 02:23:23 Debug      -  Loading Avatar Data:{id}")).expect("a local avatar"));
            assert_eq!(world.local_avatar_id.as_deref(), Some(id));
        }
        // Saving the last avatar's data is no change of avatar.
        assert!(parse_line("2026.10.19 02:23:21 Debug      -  Saving Avatar Data:avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf").is_none());
    }

    #[test]
    fn a_connection_that_failed_is_told_from_a_change_of_world() {
        let line = |why: &str| format!("2026.10.19 03:50:02 Debug      -  [Behaviour] OnDisconnected: {why}");
        let mut world = WorldState::default();
        for by_itself in ["DisconnectByClientLogic", "DisconnectByDisconnectMessage", "DisconnectByServerLogic", ""] {
            assert_eq!(parse_line(&line(by_itself)), None, "{by_itself}");
        }
        world.apply(&parse_line(&line("ClientTimeout")).unwrap());
        assert_eq!(world.dropped_at, crate::visited::log_time("2026.10.19 03:50:02"));
        assert!(world.dropped_at.is_some());
    }
}
