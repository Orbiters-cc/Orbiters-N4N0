//! Home: N4N0's menu as a page of the window. Its features (fast walk, YouTube, calls, a 3D picture, music, the light,
//! the avatar's saved states, tracking, suggest, previous instances, the QR code scanner) are cards like the rest of the
//! app's, and each opens a page of its own drawn the
//! same way; what N4N0 says fills the grid's last row. What they show and what a press does are the menu's
//! (`orbiters_n4n0_core::menu`, run by [`crate::menu_host`] in step with the tray service like the menu in VR); only the
//! drawing is the window's (the States page is [`super::states`]). Cards and choices act on the pointer's press, buttons
//! on its release with the press shown at once, and the menu shows a change before the service answers.

use super::{block, row_columns, section, section_up_to, Cx};
use crate::ipc::N4n0Command;
use crate::menu_host::MenuHost;
use crate::drop_link::DropWhy;
use crate::home_character::elsewhere::Line;
use crate::home_character::{Said, Waits};
use crate::state::StateAction;
use egui::epaint::RectShape;
use egui::{pos2, vec2, Align, Align2, Color32, CursorIcon, Id, Key, Layout, Painter, Pos2, Rect, Sense, Stroke, TextureId, Ui, UiBuilder, Vec2};
use orbiters_contracts::n4n0::{LIGHT_COLORS, LIGHT_LEVELS};
#[cfg(test)]
use orbiters_core::settings::Settings;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_n4n0_core::menu::layout::{self, Content, Icon, Tint, HOME_TILES, MORE_CARDS_QR};
use orbiters_n4n0_core::menu::strings::{self, Strings, Text};
use orbiters_n4n0_core::menu::{Call, Effect, Media, MediaCommand, Menu, Page, PhotoLength, PhotoMode, PlayingVolume, Target, Volume, TIMERS};
use orbiters_n4n0_core::youtube::Video;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Tone, Variant};
use std::time::Duration;


pub(crate) mod feedback;
pub mod arranged;
mod bar;
pub mod clothes;
mod own_menu;
mod shapes;
pub mod copies;
mod counted;
mod elsewhere_line;
pub mod figure;
pub mod own;
pub mod still_line;
mod tiles;
mod views;
mod vr_settings;
pub mod seen;
pub mod wearing;
mod youtube;
#[cfg(test)]
mod tests;

use tiles::*;
use views::*;
use youtube::*;

/// The page's width at most, as the Settings cards'.
const MAX_W: f32 = 980.0;
/// The narrowest a list's row gets beside another one (results, instances on a wide page), and the room between them.
const ROW_MIN_W: f32 = 560.0;
const ROW_GAP: f32 = 32.0;
/// Home's feature cards, the room between them, and their insets (the Settings cards').
const CARD_H: f32 = 128.0;
const GAP: f32 = 16.0;
const INSET: f32 = 24.0;
/// A result's thumbnail.
const THUMB: Vec2 = vec2(160.0, 90.0);
/// How long a result's button says its link was copied.
const COPIED_FOR: f64 = 2.0;
/// How often the music is looked at while Home or the music page shows (on a thread: [`super::Watch`]).
const MUSIC_EVERY: Duration = Duration::from_millis(500);

/// The music as a page shows it: what plays, the volume and the art's key, with where it is in its timeline only for
/// the music page (`positions`). Home's card names what plays and nothing more, so a song going on is no change there.
type Music = (Option<Media>, Option<Volume>, Option<String>);

fn music_shown(reading: &orbiters_n4n0::media::Reading, positions: bool) -> Music {
    let mut media = reading.media.clone();
    if let (Some(media), false) = (media.as_mut(), positions) {
        media.position = None;
    }
    (media, reading.volume, reading.art.as_ref().map(|art| art.key.clone()))
}

/// A text of N4N0's own menu in the language now (`orbiters-n4n0-core/menu-strings`): the words the menu in VR and on the avatar uses, so
/// the window and the menu say a timer, a flight, a colour of the light or a kind of tracker the same way.
fn menu_text(text: Text) -> &'static str {
    if text == Text::HomeStates {
        return tr("Avatar state");
    }
    if text == Text::HomeTracking {
        return tr(crate::vr_space::TITLE);
    }
    Strings::builtin(orbiters_i18n::language()).get(text)
}

/// The window's features, as All tools shows them: every tile of the avatar's Home, then previous instances and the QR
/// code scanner (More's, on the avatar's screen).
fn features() -> impl Iterator<Item = (Target, Icon, Text, Tint)> {
    HOME_TILES.into_iter().chain(MORE_CARDS_QR.into_iter().filter(|t| matches!(t.0, Target::Instances | Target::Qr))).filter(|t| available(t.0))
}

/// The features Home itself shows (REQUEST21 6: "remove all the tiles except: Call, Suggest, Tracking"; batch 1308 took the last, the VR
/// settings), in the owner's order. The others are one press away, under All tools, and each also where it belongs: fast walk in Settings'
/// Performance, the 3D picture in Photos & captures' capture bar, previous instances in Where.
const HOME_ONLY: [Target; 2] = [Target::Call, Target::Suggest];

fn home_tiles() -> impl Iterator<Item = (Target, Icon, Text, Tint)> {
    HOME_ONLY.into_iter().filter_map(|target| features().find(|t| t.0 == target))
}

/// Whether a feature can work here: fast walk moves SteamVR's play space, Tracking smooths SteamVR's devices through its
/// driver, and a 3D picture and the QR code scanner read VRChat's camera over Spout (on a Mac, once its engine gives it). Everything else goes over OSC or the web.
fn available(target: Target) -> bool {
    use orbiters_core::here::HERE;
    match target {
        Target::FastWalk => HERE.steam_vr,
        Target::Tracking => HERE.driver,
        Target::Photo | Target::Qr => orbiters_core::here::camera_frames(),
        _ => true,
    }
}

/// What a press asks of the menu, done once the page is drawn.
enum Act {
    Press(Target),
    /// The search field's new text.
    Query(String),
    /// Calls the friend at this place in the list.
    Call(usize),
    /// The speakers' volume, in percent.
    Volume(u8),
    /// What plays, to this second (its timeline dragged or clicked).
    Seek(u32),
    /// What the States page asks of the service (`Some`: another avatar's states than the worn one's).
    States(StateAction, Option<String>),
    /// A kind of device's smoothing, in milliseconds (its slider).
    Smoothing(usize, u16),
    /// Back to Home itself.
    Home,
    /// Settings, VRChat account (Previous instances' Connect VRChat, REQUEST20 4).
    VrchatAccount,
    /// All tools opened, or closed back to Home (REQUEST21 6).
    Tools(bool),
    /// Drop pressed where the avatar worn is known not to drop cards: Unity projects, where Add N4N0 puts it on (batch 1129 D).
    AddN4n0,
    /// Drop pressed while VRChat has not said which avatar is worn: said so.
    DropWaits,
    /// Play on hand player pressed on this result.
    PlayOnHandPlayer(usize),
    /// Play on hand player for the video the music's page shows: its id and title.
    PlayVideo(String, String),
    /// The hand player closed.
    ClosePlayer,
    /// What the hand player's line offers about where its video is seen (batch 1292).
    PlayerStep(crate::hand_player::place::Step),
    /// Public Avatars opened (batch 1201 E).
    Avatars,
    /// The map of Home's panels opened (batch 1314).
    Arrange,
}

use crate::home_ways::ForTheMenus;

#[derive(Default)]
pub struct State {
    /// Made with the window's context on the first visit (thumbnails become its textures), opened on Home.
    host: Option<MenuHost>,
    /// The page shown (YouTube's search and results are one), since when, and how many were opened: a feature's page
    /// enters like a page of its own.
    shown: Option<Page>,
    since: f64,
    opened: u64,
    /// The search field takes the keyboard when YouTube opens.
    focus: bool,
    /// The result whose link was copied last, and when.
    copied: Option<(String, f64)>,
    /// The States page's own state (what was asked and not yet seen, a name being typed).
    states: super::states::StatesPage,
    /// VRChat on the network, shown here until one is connected.
    network: super::network::State,
    /// All tools shows (every feature of N4N0's menu) instead of Home's three (REQUEST21 6); a feature opened from it
    /// comes back to it.
    all_tools: bool,
    /// What going back to Home asked of the menu's host from outside a frame (the sidebar's Home: the QR code scanner
    /// stops), done at the next one.
    pending: Vec<Effect>,
    /// The music, looked at on a thread while a page shows it (`true`: with where it is in its timeline): the page is
    /// drawn again only when what it shows of the music changed.
    music: super::Watch<bool, Music>,
    /// The VRChat launcher on Home itself: the friends list, Play, invites, profiles (REQUEST10).
    launcher: super::launcher::State,
    /// The groups the account runs, at Home's bottom, and a group's page in Home's place (REQUEST22).
    groups: super::groups::State,
    /// Whose Home this is for N4N0 (MENU-13): the window's (`None`), or SteamVR's dashboard tab's ([`State::in_dashboard`]).
    holder: Option<orbiters_n4n0::MenuHolder>,
    /// Public Avatars in Home's place while open (batch 1201 E); its lists kept while the app runs.
    avatars: Option<Box<super::public_avatars::State>>,
    avatars_open: bool,
    /// The hand player playing in the window (YouTube's page), with what it shows.
    player: Option<Box<(crate::hand_player::Session, crate::hand_player::view::View)>>,
    /// What the hand player said of itself to N4N0 (the avatar's screen and the people around follow it).
    said: crate::hand_player::said::Said,
    /// What is told to the Orbiters team, kept while the app runs, and its page asked for from elsewhere.
    feedback: feedback::State,
    feedback_asked: bool,
    /// The avatars worn lately, above Where (batch 1252).
    wearing: wearing::State,
    /// The avatar worn, standing beside the content (the window's Home alone), where it stands, and how far the content has
    /// moved aside for it.
    character: crate::home_character::Host,
    standing: Option<(figure::Place, f32)>,
    /// The avatar's picture in its place, while the avatar cannot stand there, and why.
    card: Option<(egui::TextureHandle, Said)>,
    /// Where the person takes off what it wears, draws for it and chooses who it holds.
    clothes: clothes::State,
    /// Why it stands still, under its feet (batch 1292).
    still: still_line::State,
    /// Home's panels being arranged, and how high each was as it was drawn last (batch 1314).
    arranging: Option<Box<arranged::Arranging>>,
    heights: std::collections::HashMap<&'static str, f32>,
}

impl State {
    /// Home as SteamVR's dashboard tab shows it (`crate::overlay::tab`): the same page, its scanner and friends asked for as the
    /// tab's own.
    pub fn in_dashboard() -> Self {
        Self { holder: Some(orbiters_n4n0::MenuHolder::Dashboard), ..Self::default() }
    }

    /// The feature's page shown on Home, if one is (the usage statistics name it).
    pub fn shown(&self) -> Option<Page> {
        self.shown.filter(|p| *p != Page::Home)
    }

    /// Something on Home is in use (`crate::window_rest`): a profile's window open, the music page, which plays,
    /// pauses and sets the volume of what plays, or something being written to the Orbiters team.
    pub fn holds(&self) -> bool {
        self.launcher.holds() || self.arranging.is_some() || self.shown() == Some(Page::Music) || (matches!(self.shown(), Some(Page::Suggest | Page::Type)) && self.feedback.holds())
    }

    /// A sheet or dialog of Home's is up over it (a profile, Previous instances, an edit of one's own card): it owns the
    /// keyboard and the pointer (N4N0's chat stands aside, verify-r21 major 7).
    pub fn modal_up(&self) -> bool {
        self.launcher.holds() || self.groups.holds() || self.wearing.picking()
    }

    /// Back to Home itself (the sidebar's Home pressed on a feature's page, or on All tools).
    pub fn back_home(&mut self) {
        self.groups.close();
        self.arranging = None;
        self.all_tools = false;
        self.avatars_open = false;
        if let Some(avatars) = self.avatars.as_mut() {
            avatars.release_pictures();
        }
        self.music.stop();
        if let Some(host) = self.host.as_mut() {
            self.pending.extend(go_home(host));
        }
    }

    /// What was pressed on Home that the menus around VRChat have a page of their own for: taken from it, and Home stays Home. Asked between
    /// two frames, so nothing of Home's own page of it shows.
    pub fn take_for_the_menus(&mut self) -> Option<ForTheMenus> {
        let asked = if std::mem::take(&mut self.all_tools) {
            ForTheMenus::AllTools
        } else if self.host.as_ref().is_some_and(|host| host.menu.page == Page::Tracking) {
            ForTheMenus::VrSettings
        } else {
            return None;
        };
        self.back_home();
        Some(asked)
    }

    /// Key identifying which Home sub-view is currently active (Home, a menu feature page, Public Avatars,
    /// Groups, or All tools), so the cache lifecycle can immediately prune unused blur bands when switching back.
    pub fn subpage_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(self.shown, self.avatars_open, std::mem::discriminant(&self.groups.open), self.all_tools, self.arranging.is_some()), &mut h);
        std::hash::Hasher::finish(&h)
    }

    /// Home itself shows, not a page opened from it: as the last frame left it.
    fn itself(&self) -> bool {
        self.holder.is_none() && self.arranging.is_none() && !self.avatars_open && !self.all_tools && !self.groups.page_open() && self.shown.is_none_or(|p| p == Page::Home)
    }

    /// The avatar worn standing on Home, drawn before the side menu and the page so that both lie over it: read when it is one of
    /// this computer's projects', placed between them. `window`: the whole of it, `page`: beside the side menu, before it slides in.
    pub fn stand(&mut self, ui: &mut Ui, snap: &crate::state::Snapshot, ctl: &crate::backend::Ctl, window: Rect, page: Rect, visit: u64) {
        let before = self.standing.take();
        if !self.itself() {
            figure::open(ui.ctx(), false);
            self.clothes.leave(&mut self.character);
            self.character.no_door(ctl);
            return;
        }
        let ctx = ui.ctx().clone();
        let room = match arranged::friends(snap).filter(|_| self.launcher.shown()) {
            Some(orbiters_core::board::Size::Left) => figure::place_after_friends(page).0,
            at => figure::place(page, at == Some(orbiters_core::board::Size::Right)),
        };
        // (While a game runs and it is shown all the same, the switch for that stands under its buttons.)
        let forced = snap.settings.home.force_show;
        let waits = self.character.waits(snap);
        let says = waits.is_some();
        // (What it waits for, or that it could not go, may take two lines: they end above the window's edge.)
        let two = !self.character.is_out() && (matches!(waits, Some(Waits::Headset | Waits::Full)) || snap.buddy.fell && !snap.settings.home.on_desktop);
        let room = match self.character.may_be_forced(snap) {
            // (On its way out and the computer is busy: it stands here meanwhile, with why under its buttons too.)
            true if !self.character.is_out() && (!forced || says) => room.map(|at| at.over_switch().raised(figure::WHY_ROW)),
            true => room.map(figure::Place::over_switch),
            false if forced && self.character.plays() && says => room.map(|at| at.over_switch().raised(figure::WHY_ROW)),
            false if forced && self.character.plays() => room.map(figure::Place::over_switch),
            false if two => room.map(|at| at.raised(figure::SECOND_LINE)),
            false => room,
        };
        // (And why it stands still, where it does: right under its feet.)
        let there = self.character.ready() && !self.character.stands_still() && !self.character.is_out();
        let room = room.map(|at| at.raised(self.still.follow(ui, snap, at.lane, page.left(), there)));
        self.character.press(self.wearing.pressed());
        let away = self.character.goes_out(&ctx, snap, ctl, room.map(|r| r.lane));
        let mut instead = None;
        match room {
            // (Out on the desktop: nothing of it is made here.)
            // (Called home, it is read again meanwhile.)
            _ if away => {
                if self.character.comes_home() && room.is_some() {
                    self.character.follow(&ctx, snap, |id| ctl.patch_settings(serde_json::json!({ "home": { "animation": id } })));
                }
            }
            // (Drawn before it is asked whether it is there: what a worker made of it is taken as it is drawn.)
            Some(at) => {
                self.character.follow(&ctx, snap, |id| ctl.patch_settings(serde_json::json!({ "home": { "animation": id } })));
                // (One that cannot stand here has its picture there: the one before it is not it.)
                instead = self.character.stands_for_another().then(|| self.wearing.picture_worn(snap, ctl, &ctx)).flatten();
                if instead.is_none() {
                    self.character.show(ui, window, at.lane, &figure::ground(snap));
                }
                self.character.look_ahead(&ctx, snap, self.wearing.points_at(orbiters_ui::anim::time(&ctx)));
            }
            None => self.character.no_room(),
        }
        for command in self.character.asks() {
            ctl.devices(crate::devices::Command { generation: snap.devices.generation, action: crate::devices::Action::Avatar(command) });
        }
        // Where it cannot stand (yet), its picture does, with what it waits for.
        let said = self.character.said();
        // (One that could not be brought keeps its place: Home's columns stay where they are while it is asked for again.)
        let card = match said {
            Said::Reading | Said::Resting | Said::Elsewhere(Line::Coming | Line::Not) if room.is_some() && !self.character.ready() => self.wearing.picture_worn(snap, ctl, &ctx).map(|t| (t, said)),
            _ => None,
        };
        let card = instead.map(|t| (t, Said::Nothing)).or(card);
        // (The one that stood there last has its place from the first picture on, while it is read.)
        let worn = self.wearing.shown_worn(snap);
        let awaited = self.character.preparing() && worn.is_some_and(seen::stood);
        // (Kept for the next time once it is worn, not when it is pressed.)
        self.keep_stood(worn.filter(|w| crate::parts::public_avatars::worn_now(snap) == Some(*w)), room.is_some());
        let place = room.filter(|_| self.character.ready() || card.is_some() || awaited || away || self.character.is_back());
        self.card = card;
        let moved = figure::moved(&ctx, visit, place.is_some());
        self.standing = place.or(before.map(|b| b.0)).filter(|_| moved > 0.004).map(|at| (at, moved));
        if place.is_none() || away {
            figure::open(&ctx, false);
            self.clothes.leave(&mut self.character);
        }
    }

    /// Whether the avatar worn stands there is known for the next time.
    fn keep_stood(&self, worn: Option<&str>, room: bool) {
        let (Some(worn), true) = (worn, room) else { return };
        let stands = self.character.ready();
        let not = !stands && matches!(self.character.said(), Said::Nowhere | Said::Unreadable);
        if (stands && !seen::stood(worn)) || (not && seen::stood(worn)) {
            seen::change(|s| s.stood = stands.then(|| worn.to_string()));
        }
    }

    /// The character's host (the screenshot review stands one in).
    pub fn character_mut(&mut self) -> &mut crate::home_character::Host {
        &mut self.character
    }

    /// What it wears here, and what of its animation is theirs (the screenshot review opens it).
    pub fn clothes_mut(&mut self) -> (&mut clothes::State, &mut crate::home_character::Host) {
        (&mut self.clothes, &mut self.character)
    }

    /// Wearing (the screenshot review stages it).
    pub fn wearing_mut(&mut self) -> &mut wearing::State {
        &mut self.wearing
    }

    /// Whether a closed Public Avatars state is still resident and can be dropped after the unseen dwell.
    pub fn has_closed_avatars(&self) -> bool {
        !self.avatars_open && self.avatars.is_some()
    }

    /// Drops a closed Public Avatars state (catalog + picture loader + decoded textures) once unseen.
    pub fn drop_closed_avatars(&mut self) -> bool {
        if !self.avatars_open {
            self.avatars.take().is_some()
        } else {
            false
        }
    }

    /// Whether Home (or its embedded friends list, groups, Public Avatars, or VR start icons) holds decoded textures
    /// safe to release while unseen.
    pub fn has_unseen_cache(&self, include_friends: bool) -> bool {
        (include_friends && self.launcher.has_unseen_cache())
            || self.groups.has_unseen_cache()
            || self.has_closed_avatars()
            || self.wearing.has_unseen_cache()
            || self.character.awake()
            || super::launcher::vr_start::has_textures()
    }

    /// Releases decoded textures held by Home's sub-caches (skipping friends while Social shares the column unless
    /// `include_friends` is true). `seen`: Home shows beside a game, so an avatar wanted there all the same stays.
    pub fn let_go_of_unseen_cache(&mut self, include_friends: bool, seen: bool) -> bool {
        let mut shed = false;
        if include_friends {
            shed |= self.launcher.release_pictures();
        }
        shed |= self.groups.release_pictures();
        shed |= self.drop_closed_avatars();
        shed |= self.wearing.release_pictures();
        if !(seen && self.character.plays() && self.character.ready()) {
            shed |= self.character.unseen();
        }
        shed |= super::launcher::vr_start::clear_textures();
        shed
    }

    /// Where's destination, chosen on a card of N4N0's chat (batch 1129 I): a new instance of the world (`new`), or this
    /// instance; taken at Home's next frame by the previous instances' path, Home itself in view. Nothing starts.
    pub fn choose_place(&mut self, world_id: String, instance: String, name: String, new: bool) {
        self.back_home();
        self.launcher.choose_from_n4n0(super::launcher::previous::Visit { world_id, instance, name, at: 0 }, new);
    }

    /// Where's destination, chosen in an event's window (Select for launch, batch 1215): that instance of the event's group,
    /// taken at Home's next frame as a friend's is (asked of VRChat whether it is still open), Home itself in view. Nothing
    /// starts: Play is the person's.
    pub fn choose_event_place(&mut self, world_id: String, instance: String, name: String, event: String, picture: Option<String>) {
        self.back_home();
        self.launcher.choose_from_event(super::launcher::previous::Visit { world_id, instance, name, at: 0 }, event, picture);
    }

    /// What the hand player plays, said to N4N0 every frame of the window whatever page shows (on an avatar whose N4N0 has
    /// the hand player: its screen opens, the people around follow). The window keeps drawing about once a second while
    /// it plays, so a pause or a seek is said within that even with no page showing the player.
    pub fn report_player(&mut self, ctx: &egui::Context, snap: &crate::state::Snapshot, ctl: &crate::backend::Ctl) {
        if let Some((session, _)) = self.player.as_deref_mut() {
            session.poll();
            session.report_viewing(ctl, true);
            #[cfg(target_os = "macos")]
            if crate::hand_player::MAC_TRACKED_PICTURE {
                self.said.window(session.window_session);
                session.to_panel(snap.launcher.desktop_game.filter(|_| snap.n4n0.player && snap.settings.osc.remote.typed.is_none()));
            }
            #[cfg(windows)]
            {
                let game = crate::hand_player::desktop_game(snap);
                if game.is_some() {
                    self.said.window(session.window_session);
                }
                session.to_panel(game);
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if !snap.n4n0.player || (cfg!(target_os = "macos") && !crate::hand_player::MAC_TRACKED_PICTURE) {
            // After a change of avatar the new kit needs its own Play even
            // if the window kept showing the same video throughout.
            #[cfg(target_os = "macos")]
            if crate::hand_player::MAC_TRACKED_PICTURE {
                self.said = Default::default();
            }
            return;
        }
        let playing = self.player.as_deref();
        #[cfg(target_os = "macos")]
        let playing = playing.filter(|(s, _)| snap.launcher.desktop_game.is_some() && snap.settings.osc.remote.typed.is_none()
            && !s.state().ended && !matches!(s.phase(), crate::hand_player::Phase::Failed(_)));
        let orders = match playing {
            Some((session, _)) => self.said.orders(&session.video_id, &session.title, &session.state(), std::time::Instant::now()),
            None => self.said.close().into_iter().collect(),
        };
        for order in orders {
            ctl.n4n0(N4n0Command::Player { order });
        }
    }

    /// Plays a YouTube video on the hand player (asked from the menus around VRChat, batch 1214): Home shows it at its top,
    /// as YouTube's and the music's pages do, until it is closed.
    pub fn play_on_hand_player(&mut self, ctx: &egui::Context, video_id: &str, title: &str) {
        if !crate::hand_player::SUPPORTED || !crate::hand_player::resolve::is_video_id(video_id) {
            return;
        }
        self.back_home();
        let repaint = { let ctx = ctx.clone(); std::sync::Arc::new(move || ctx.request_repaint()) as std::sync::Arc<dyn Fn() + Send + Sync> };
        let volume = self.player.as_ref().map_or(crate::hand_player::volume_of_slider(0.7), |p| p.0.volume());
        self.player = Some(Box::new((crate::hand_player::Session::start(video_id, title, 0.0, volume, repaint), Default::default())));
    }

    /// The hand player as it is while it looks for its video, asking nobody: for the screenshots.
    pub fn show_a_player(&mut self, video_id: &str, title: &str) {
        self.player.get_or_insert_with(|| Box::new((crate::hand_player::Session::still_looking(video_id, title), Default::default())));
    }

    /// Home itself, its Groups section in view (N4N0's assistant: "open my groups"; REQUEST22 1).
    pub fn open_groups(&mut self) {
        self.back_home();
        self.groups.reveal();
    }

    /// A group's page in Home's place, whoever's group it is (batch 1239: pressed in someone's profile).
    pub fn open_group(&mut self, card: orbiters_core::groups::GroupCard, member: bool) {
        self.back_home();
        self.groups.open_group(card, member);
    }

    /// The page that tells the Orbiters team, on this kind (Settings' buttons).
    pub fn open_feedback(&mut self, kind: orbiters_core::feedback::Kind) {
        self.back_home();
        self.feedback.preset(kind);
        self.feedback_asked = true;
    }

    /// The conversation about something sent to the Orbiters team (its notification).
    pub fn open_feedback_talk(&mut self, item: u64) {
        self.back_home();
        self.feedback.want(item);
        self.feedback_asked = true;
    }

    /// What is written there (the screenshot review stages it, tests).
    pub fn feedback_mut(&mut self) -> &mut feedback::State {
        &mut self.feedback
    }

    /// All tools shows, every feature of N4N0's menu (screenshots, tests).
    pub fn open_all_tools(&mut self) {
        self.all_tools = true;
    }

    /// The map of Home's panels shows in its place ("Arrange", the screenshot review).
    pub fn open_arranging(&mut self, snap: &crate::state::Snapshot) -> &mut arranged::Arranging {
        let aside = self.standing.map_or(0.0, |(at, moved)| at.aside * moved);
        self.arranging.insert(Box::new(arranged::Arranging::new(snap, aside)))
    }

    /// Public Avatars shows in Home's place (Home's button, the screenshot review).
    pub fn open_public_avatars(&mut self) -> &mut super::public_avatars::State {
        self.avatars_open = true;
        self.avatars.get_or_insert_with(Default::default)
    }

    /// The window leaves Home for another page (the sidebar): the QR code scanner its page holds stops, the friends its
    /// Share to … holds are forgotten, now (MENU-13: nothing reads the camera for a page nobody sees); shown again, its
    /// page takes them up again.
    pub fn left(&mut self, backend: &crate::backend::Ctl) {
        // A group's write not sent yet is over with its view (B-F).
        self.groups.end_flow();
        if let Some(avatars) = self.avatars.as_mut() {
            avatars.release_pictures();
        }
        self.clothes.leave(&mut self.character);
        self.music.stop();
        self.launcher.left();
        if let Some(host) = self.host.as_mut() {
            host.let_go(backend);
            self.pending.extend(host.menu.take_up());
        }
    }

    /// The menu Home runs, once shown (the screenshot review opens its pages).
    pub fn menu_host(&mut self) -> Option<&mut MenuHost> {
        self.host.as_mut()
    }

    /// The launcher on Home (the controller hands it what it knows; the screenshot review stages it).
    pub fn launcher_mut(&mut self) -> &mut super::launcher::State {
        &mut self.launcher
    }

    /// The Groups section and a group's page (the screenshot review stages them).
    pub fn groups_mut(&mut self) -> &mut super::groups::State {
        &mut self.groups
    }

    /// The States page (the screenshot review opens an avatar's states).
    pub fn states_mut(&mut self) -> &mut super::states::StatesPage {
        &mut self.states
    }
}

/// YouTube's search and its results are one page here.
fn shown_page(page: Page) -> Page {
    match page {
        Page::Results => Page::Search,
        page => page,
    }
}

/// Back to Home (results go back to the search, the search to Home), with what leaving a page asks for (the QR code
/// scanner stops).
fn go_home(host: &mut MenuHost) -> Vec<Effect> {
    let mut effects = Vec::new();
    for _ in 0..2 {
        if host.menu.page != Page::Home {
            effects.extend(host.press(Target::Back));
        }
    }
    effects
}

/// What Home shows on its first frame, read before it (`App::prepare`).
pub fn prepare(ui: &Ui, cx: &mut Cx, state: &mut State) {
    let State { host, launcher, holder, .. } = state;
    wired(ui.ctx(), cx, host, launcher, *holder);
    super::launcher::destinations::prepare(ui.ctx(), cx, launcher);
}

/// The launcher and the menu's host, following what the service says.
fn wired<'h>(ctx: &egui::Context, cx: &Cx, host: &'h mut Option<MenuHost>, launcher: &mut super::launcher::State, holder: Option<orbiters_n4n0::MenuHolder>) -> &'h mut MenuHost {
    // Home's list opens profiles (Social's picks conversations).
    launcher.picking = false;
    launcher.selected = None;
    launcher.wire(ctx, cx);
    let host = host.get_or_insert_with(|| {
        // What it fetches (YouTube's answers, thumbnails) asks for a frame when it arrives.
        let mut host = MenuHost::waking(ctx.clone()).holding(holder.unwrap_or(orbiters_n4n0::MenuHolder::Window));
        host.open(cx.snap);
        host
    });
    host.follow(cx.snap);
    host
}

fn watch_music(page: Page, all_tools: bool) -> bool {
    page == Page::Music || (page == Page::Home && (!cfg!(target_os = "macos") || all_tools))
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    // A group's page (or the banner studio) takes Home's place (REQUEST22).
    if state.groups.page_open() {
        state.music.stop();
        super::groups::show_page(ui, cx, &mut state.groups);
        // A member pressed: their window, over the group's page (one going away as the page opened is drawn to its end).
        let person = state.groups.person.take();
        if person.is_some() || state.launcher.holds() {
            let ctx = ui.ctx().clone();
            state.launcher.wire(&ctx, cx);
            if let Some((id, name, from)) = person {
                state.launcher.open_person(&ctx, cx, &id, &name, from);
            }
            let page = ui.max_rect();
            super::launcher::over_page(ui, cx, &mut state.launcher, page);
        }
        return;
    }
    // So does Public Avatars (batch 1201 E).
    if state.avatars_open {
        state.music.stop();
        let avatars = state.avatars.get_or_insert_with(Default::default);
        if let Some(super::public_avatars::Out::Home) = super::public_avatars::show(ui, cx, avatars) {
            state.avatars_open = false;
            avatars.release_pictures();
        }
        return;
    }
    let ctx = ui.ctx().clone();
    let snap = cx.snap;
    // And the map of its panels, over Home itself alone.
    if state.arranging.is_some() && (state.all_tools || state.shown().is_some()) {
        state.arranging = None;
    }
    if let Some(arranging) = state.arranging.as_mut() {
        state.music.stop();
        state.launcher.wire(&ctx, cx);
        if arranging.show(ui, cx, &mut state.launcher, &mut state.wearing, &mut state.groups) {
            state.arranging = None;
            ctx.request_repaint();
        }
        return;
    }
    let State { host, shown, since, opened, focus, copied, states, pending, network, all_tools, music: music_watch, launcher, groups, holder, avatars: _, avatars_open, player, said: _, feedback, feedback_asked, wearing, character, standing, card, clothes, still, arranging, heights } = state;
    // The avatar worn stands beside Home itself alone.
    let standing = standing.filter(|_| holder.is_none());
    let host = wired(&ctx, cx, host, launcher, *holder);
    // On Mac, read only while the music card (under All tools) or the music page shows.
    // The watch keeps the readings coming between frames, and asks for one when what the page shows of them changed.
    if watch_music(host.menu.page, *all_tools) {
        host.follow_media();
        let positions = host.menu.page == Page::Music;
        music_watch.keep(&ctx, &positions, MUSIC_EVERY, || {
            let media = crate::media::watcher().clone();
            move || {
                media.want();
                music_shown(&media.reading().1, positions)
            }
        });
    } else {
        #[cfg(target_os = "macos")]
        music_watch.stop();
    }
    let mut effects = host.poll();
    effects.append(pending);
    if std::mem::take(feedback_asked) {
        effects.extend(host.press(Target::Suggest));
    }

    // A page opened enters as a page of its own: its blocks count from then (All tools too).
    let page = shown_page(host.menu.page);
    let now = anim::time(&ctx);
    let tools_shown = page == Page::Home && *all_tools;
    if *shown != Some(page) || ctx.data(|d| d.get_temp::<bool>(Id::unique("home-all-tools-was"))) != Some(tools_shown) {
        ctx.data_mut(|d| d.insert_temp(Id::unique("home-all-tools-was"), tools_shown));
        *shown = Some(page);
        // The first page Home shows enters when the visit did (long before, on the visit the window opened on: it shows
        // as it is); the ones opened from it enter as they are opened.
        *since = if *opened == 0 { cx.entered.min(now) } else { now };
        *opened += 1;
        *focus = page == Page::Search;
        // States opens on the avatars' cards.
        if page == Page::States {
            states.show_cards();
        }
    }
    let (visit, entered) = (cx.visit, cx.entered);
    cx.visit = (visit << 20) | *opened;
    cx.entered = entered.max(*since);

    let mut acts = Vec::new();
    // The 3D picture as Photos & captures' capture element allows it.
    let take_blocked = if !snap.vrchat.running {
        Some(tr("Start VRChat first: its camera takes the picture"))
    } else {
        None
    };
    let menu = &host.menu;
    let picture = |key: &str| host.picture(key, false);
    let copied_id = copied.as_ref().filter(|(_, at)| now - at < COPIED_FOR).map(|(id, _)| id.as_str());
    let from = orbiters_ui::blur::next_shape(ui);
    // Home itself has the launcher on its right: the friends list (or its rail on a narrow window).
    let full = ui.max_rect();
    let standing = standing.filter(|_| page == Page::Home && !*all_tools);
    // (Where somebody who arranged Home put them: beside it, among its panels, or nowhere.)
    let on_home = page == Page::Home && launcher.shown();
    let friends = arranged::friends(snap).filter(|_| on_home);
    let friends_left = friends == Some(orbiters_core::board::Size::Left);
    let side = friends.filter(|at| at.at_side()).map(|_| match standing {
        Some((at, _)) if at.rail => super::launcher::Side::Rail,
        _ => super::launcher::side(full.width()),
    });
    if on_home && friends.is_none() {
        launcher.without_list();
    }
    let aside = standing.map_or(0.0, |(at, moved)| (at.aside * moved).round());
    let (content, right_margin) = match side {
        Some(s) => {
            let (content, column) = arranged::beside(full, cx.top, s, friends_left);
            (content, Some(column))
        }
        None => (full, None),
    };
    let mut left = ui.new_child(UiBuilder::new().max_rect(content).id_salt("home-content"));
    let margin_right = if right_margin.is_some() && !friends_left { 20 } else { 32 };
    let margin_left = if friends_left && standing.is_none() { 20 } else { 32 };
    // A friend's instance just chosen with Select (REQUEST23): Home's top, where Where shows it chosen.
    // At once on a page that just came, a short scroll where Home was already in front.
    // (A conversation with the Orbiters team starts at its own top, and the list it was opened from stays where it was.)
    let talk = (page == Page::Suggest).then(|| feedback.talk()).flatten();
    let mut scroll = egui::ScrollArea::vertical().id_salt(("home", page, talk));
    let mut to_top = false;
    if page == Page::Home && launcher.places.take_to_home() && *all_tools {
        *all_tools = false;
        ctx.request_repaint();
    } else if launcher.places.take_reveal() {
        if now - entered < 0.35 {
            scroll = scroll.vertical_scroll_offset(0.0);
        } else {
            to_top = true;
        }
    }
    let scrolled = scroll.auto_shrink([false, false]).scroll_bar_rect(super::below_bar(&left, cx)).show(&mut left, |ui| {
        if to_top {
            let top = Rect::from_min_size(ui.cursor().min, vec2(1.0, 1.0));
            ui.scroll_to_rect_animation(top, Some(egui::Align::TOP), egui::style::ScrollAnimation::duration(0.35));
        }
        // Beside the character: the wheel still scrolls the page over it.
        let mut beside = ui.available_rect_before_wrap();
        beside.min.x += aside;
        ui.scope_builder(UiBuilder::new().max_rect(beside).id_salt("home-beside"), |ui| egui::Frame::NONE.inner_margin(egui::Margin { left: margin_left, right: margin_right, top: 8 + cx.top as i8, bottom: 40 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 20.0);
            // The hand player, playing, stays at the top of Home and of the music's page (YouTube's own page has it above its
            // results).
            if let Some(player) = player.as_deref_mut().filter(|_| (page == Page::Home && !*all_tools) || page == Page::Music) {
                hand_player_section(ui, cx, player, &mut acts);
            }
            match page {
                // The window never shows a dropped card itself (the avatar's screen does), nor the simple Home's More (its
                // Home has every feature).
                // World feedback is given from the world's window (Visited worlds) and the menus, not from this Home; the
                // screen mirror shows only on the avatar's screen.
                Page::Home | Page::Card | Page::More | Page::Feedback | Page::FeedbackLabels | Page::Comments | Page::Mirror => {
                    if *all_tools {
                        tools(ui, cx, menu, copied_id, &mut acts)
                    } else {
                        let said = if card.is_some() { Said::Nothing } else { character.said() };
                        if snap.settings.home.panels.is_empty() {
                            home(ui, cx, menu, copied_id, network, launcher, wearing, said, &mut acts);
                            super::groups::home_section(ui, cx, groups);
                        } else {
                            let panels = orbiters_core::board::of(&arranged::pieces(), &snap.settings.home.panels);
                            if panels.iter().any(|p| p.id == "groups" && p.hidden) {
                                groups.hidden_on_home();
                            }
                            arranged::home(ui, cx, &panels, &mut arranged::Parts { menu, copied: copied_id, network, launcher, wearing, groups, said, heights, acts: &mut acts });
                        }
                    }
                }
                Page::Instances | Page::AddFriend => instances(ui, cx, menu, snap.vrchat_login.user.is_some(), &mut acts),
                Page::Search | Page::Results => youtube(ui, cx, menu, &picture, focus, copied_id, player.as_deref_mut(), &mut acts),
                Page::Call => call(ui, cx, menu, &mut acts),
                Page::Photo => photo(ui, cx, menu, take_blocked, &mut acts),
                Page::Music => music(ui, cx, menu, &picture, copied_id, &mut acts),
                Page::Light => light(ui, cx, menu, &mut acts),
                Page::Tracking => vr_settings::page(ui, cx, menu, &mut acts),
                Page::Suggest | Page::Type => feedback::page(ui, cx, feedback, &mut acts),
                Page::Qr => qr(ui, cx, menu, &mut acts),
                // The window shares captures in Photos & captures: its 3D picture page has no History.
                Page::History | Page::ShareTo | Page::Explicit => photo(ui, cx, menu, take_blocked, &mut acts),
                Page::States | Page::NewState => {
                    let mut out = Vec::new();
                    super::states::show(ui, cx, states, &mut out);
                    acts.extend(out.into_iter().map(|o| match o {
                        super::states::Out::Home => Act::Home,
                        super::states::Out::Action(action, avatar) => Act::States(action, avatar),
                    }));
                }
            }
        }));
    }).state.clamped_offset().y;
    // Escape goes back to Home (to All tools from a feature opened there), unless the page took it for itself (a
    // rename it cancels): asked after the page.
    if page != Page::Home && ui.input(|i| i.key_pressed(Key::Escape)) {
        acts.insert(0, Act::Home);
    } else if page == Page::Home && *all_tools && !launcher.holds() && ui.input(|i| i.key_pressed(Key::Escape)) {
        acts.insert(0, Act::Tools(false));
    }
    // A feature's page says where its way back goes.
    ctx.data_mut(|d| d.insert_temp(Id::unique("home-back-to-tools"), *all_tools));
    // Down to where the content starts (its top margin).
    super::under_top(ui, cx, "home", from, ui.max_rect().top() + cx.top + 8.0, scrolled);
    if let (Some(column), Some(side)) = (right_margin, side) {
        let (mut cu, column) = super::launcher::steady_column(ui, cx.visit, column);
        super::launcher::side_panel(&mut cu, cx, launcher, column, side);
    }
    if on_home {
        super::launcher::over_page(ui, cx, launcher, full);
    }
    // Under the avatar's feet, over whatever of the page passes there; its gallery over all of it.
    if let Some((at, moved)) = standing {
        character.over(ui);
        let under = card.as_ref().map(|(picture, _)| figure::portrait(ui, at.lane, picture, moved));
        if character.is_out() {
            // (Beside VRChat on this display it is on the taskbar; in the headset nobody would see it.)
            let rests = crate::controller::buddy::rests(cx.snap) && (cx.snap.vrchat.running || !cx.snap.steamvr.running);
            // (And not out yet, it says that.)
            let (words, more) = if let Some(why) = character.waits(cx.snap) { (figure::waiting(cx.snap, why), "") } else if rests { (figure::resting(cx.snap), "") } else { (figure::AWAY, tr(figure::BESIDE_A_GAME)) };
            figure::away(ui, at.lane, wearing.name_worn(cx.snap), tr(words), more, moved);
        }
        if card.is_some() || character.stands_still() {
            let coming = match card.as_ref().map(|c| c.1) {
                Some(Said::Elsewhere(line)) => elsewhere_line::words(cx.snap, line),
                _ => None,
            };
            let again = card.as_ref().is_some_and(|c| c.1 == Said::Elsewhere(Line::Not)).then(|| elsewhere_line::again("home-elsewhere-again"));
            let why = match card.as_ref().map(|c| c.1) {
                // (It was only just put on: nothing is known of it yet.)
                Some(Said::Nothing) => "",
                Some(Said::Reading) => tr(wearing::PREPARING),
                _ if cx.snap.steamvr.avatar_worn => tr(figure::WORN),
                _ => tr(figure::RESTS),
            };
            let (pressed, end) = figure::waits(ui, at.lane, under, coming.as_deref().unwrap_or(why), again, moved);
            if pressed {
                elsewhere_line::ask_again(cx);
            }
            if character.plays() {
                figure::force(ui, cx, at.lane, end + 8.0, moved);
            }
            figure::open(&ctx, false);
            clothes.leave(character);
        } else {
            counted::stands(cx.snap, character.playing(&cx.snap.settings.home));
            still.show(ui, cx, at.lane, moved);
            let under = crate::home_character::view::Lane { floor: at.lane.floor + still.lift(), ..at.lane };
            let buttons = figure::controls(ui, cx, character, clothes, under, moved);
            // (Sent out and still here: why. And what went wrong.)
            let said = match character.waits(cx.snap).filter(|_| !character.is_out()) {
                Some(why) => Some(figure::waiting(cx.snap, why)),
                None if cx.snap.buddy.fell && !cx.snap.settings.home.on_desktop => Some(if cx.snap.buddy.stayed { figure::STAYED } else { figure::FELL }),
                None => None,
            };
            let forced = character.may_be_forced(cx.snap) || character.plays() && !character.is_out();
            let end = match said {
                Some(words) => figure::waits(ui, at.lane, Some(buttons.bottom - 4.0), tr(words), None, moved).1,
                None => buttons.bottom,
            };
            if forced {
                figure::force(ui, cx, at.lane, end + 6.0, moved);
            }
            figure::gallery(ui, cx, character, full, at.lane, buttons.change);
            clothes::panel(ui, cx, character, clothes, full, at.lane, buttons.own, buttons.clothes);
        }
    }
    wearing.pick(&ctx, character);
    cx.visit = visit;
    cx.entered = entered;

    for act in acts {
        match act {
            // Call while calls are not open to this account: a plain word of why, and nothing opens.
            Act::Press(Target::Call) if host.menu.calls_soon => {
                cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, tr(CALLS_SOON_TOLD));
            }
            Act::Press(target) => {
                if let Target::Copy(i) = target {
                    if let Some(video) = host.menu.page_results().get(i as usize) {
                        *copied = Some((video.id.clone(), now));
                    }
                }
                // The YouTube video playing, as a result.
                if let (Target::CopyPlaying, Some(video)) = (target, host.menu.media.as_ref().and_then(|m| m.video.clone())) {
                    *copied = Some((video, now));
                }
                effects.extend(host.press(target));
            }
            Act::Query(text) => {
                // Typing after a search: back to the suggestions.
                if host.menu.page == Page::Results {
                    effects.extend(host.press(Target::Back));
                }
                effects.extend(host.menu.set_query(&text));
            }
            Act::Call(i) => effects.extend(host.menu.call_contact(i)),
            // The playing app's own volume (the computer's where apps have none), shown at once.
            Act::Volume(percent) => effects.extend(host.menu.set_playing_volume(percent)),
            // Shown where it goes at once; the computer follows.
            Act::Seek(at) => {
                if let Some(media) = host.menu.media.as_mut() {
                    media.position = Some(at);
                }
                effects.push(Effect::Media(MediaCommand::Seek(at)));
            }
            Act::States(action, avatar) => cx.ctl.n4n0(N4n0Command::States { action, avatar }),
            Act::Smoothing(kind, ms) => effects.extend(host.menu.set_smoothing_ms(kind, ms)),
            Act::Home => effects.extend(go_home(host)),
            Act::Tools(open) => *all_tools = open,
            Act::VrchatAccount => cx.go = Some(super::Go::VrchatAccount),
            Act::AddN4n0 => cx.go = Some(super::Go::Projects),
            Act::DropWaits => cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, DropWhy::NoAvatarYet.says()),
            Act::PlayOnHandPlayer(i) => {
                if let Some(video) = host.menu.page_results().get(i) {
                    if crate::hand_player::place::in_headset(cx.snap) {
                        cx.ctl.n4n0(N4n0Command::Player { order: orbiters_n4n0::hand::PlayerOrder::Play { window_session: None, video: video.id.clone(), title: video.title.clone() } });
                        cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, tr(crate::hand_player::place::OPENING));
                    } else {
                        let repaint = { let ctx = ctx.clone(); std::sync::Arc::new(move || ctx.request_repaint()) as std::sync::Arc<dyn Fn() + Send + Sync> };
                        let volume = player.as_ref().map_or(crate::hand_player::volume_of_slider(0.7), |p| p.0.volume());
                        *player = Some(Box::new((crate::hand_player::Session::start(&video.id, &video.title, 0.0, volume, repaint), Default::default())));
                    }
                }
            }
            Act::PlayVideo(id, title) => {
                if crate::hand_player::place::in_headset(cx.snap) {
                    cx.ctl.n4n0(N4n0Command::Player { order: orbiters_n4n0::hand::PlayerOrder::Play { window_session: None, video: id, title } });
                    cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, tr(crate::hand_player::place::OPENING));
                } else {
                    let repaint = { let ctx = ctx.clone(); std::sync::Arc::new(move || ctx.request_repaint()) as std::sync::Arc<dyn Fn() + Send + Sync> };
                    let volume = player.as_ref().map_or(crate::hand_player::volume_of_slider(0.7), |p| p.0.volume());
                    *player = Some(Box::new((crate::hand_player::Session::start(&id, &title, 0.0, volume, repaint), Default::default())));
                }
            }
            Act::ClosePlayer => *player = None,
            Act::PlayerStep(step) => {
                use crate::hand_player::place::{self, Step};
                match step {
                    Step::Projects => cx.go = Some(super::Go::Projects),
                    Step::Osc => cx.go = Some(super::Go::Settings("capture.osc")),
                    Step::SignIn => cx.go = Some(super::Go::Settings("account.orbiters")),
                    Step::CopyLink => {
                        if let Some((session, _)) = player.as_deref() {
                            ctx.copy_text(place::link(&session.video_id));
                            cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, tr("Copied"));
                        }
                    }
                    Step::WorldVideo | Step::OwnVideo => {
                        let mine = step == Step::OwnVideo;
                        cx.ctl.n4n0(N4n0Command::Player { order: orbiters_n4n0::hand::PlayerOrder::Mode { mine } });
                        // The world's player has the word now: two sounds at once help nobody.
                        if let Some((session, _)) = player.as_deref_mut().filter(|_| !mine) {
                            session.pause();
                        }
                    }
                }
            }
            Act::Avatars => *avatars_open = true,
            Act::Arrange => *arranging = Some(Box::new(arranged::Arranging::new(snap, aside))),
        }
    }
    // It stays open here (nothing closes it): a close goes back to Home. A dropped card is on the avatar's screen: the
    // results stay here.
    if host.effects(effects, snap, cx.ctl) {
        host.open(snap);
    }
    host.dropped = false;

    // What arrives on its own asks for its frame itself: YouTube's answers and thumbnails (the menu's host), the music
    // (its watch), what the service says (its news). Only what the clock alone brings is asked for here: what the
    // host waits for (suggestions once typing paused, a thumbnail tried again), a call's clock, a copied link's note
    // ending. The page used to draw itself two to ten times a second to look.
    if let Some(wait) = host.next_wake(std::time::Instant::now()) {
        ctx.request_repaint_after(wait.max(Duration::from_millis(1)));
    }
    let menu = &host.menu;
    if matches!(menu.call, Some(Call::Connected { .. })) {
        // Its seconds count on Home's card and on its page.
        ctx.request_repaint_after(if matches!(menu.page, Page::Home | Page::Music) { Duration::from_millis(500) } else { Duration::from_secs(1) });
    }
    if let Some((_, at)) = copied {
        let left = COPIED_FOR - (now - *at);
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
    }
}

