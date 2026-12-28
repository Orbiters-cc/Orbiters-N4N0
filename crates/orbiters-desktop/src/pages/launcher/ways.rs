//! The ways to a friend where they are, as buttons: Join, Select into Home's Where, Request invite (batch 1260: one code for a
//! profile's "Where they are" and the friends on a world's page).

use super::row::{copy_reason, pill_width, reach_pill, reach_pill_why};
use super::states::{self, Reach};
use super::{destinations, previous, Cx, State};
use egui::{pos2, vec2, Rect, Ui};
use orbiters_core::launcher::{Action, Friend, Game, LaunchMode, Place, Whereabouts};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::icons;

const HEIGHT: f32 = 36.0;
const GAP: f32 = 8.0;

/// What can be done about a friend's place now, and how wide the buttons of it are.
pub(super) struct Ways {
    reach: Reach,
    select: Option<Place>,
    join: Option<Place>,
    label: &'static str,
    ask_w: f32,
    join_w: f32,
}

impl Ways {
    pub(super) fn of(ui: &Ui, state: &State, friend: &Friend, clock: f64) -> Self {
        let reach = states::request(&state.data, friend, state.requested.get(&friend.id).copied(), clock, state.now());
        // An instance that takes the account without asking: Select (into Where) in Request invite's place (REQUEST23).
        let select = matches!(reach, Reach::Ready | Reach::SignIn).then(|| previous::friend_selectable(state, friend)).flatten();
        let label = if select.is_some() { tr_ctx("choose an instance", "Select") } else { tr("Request invite") };
        let ask_w = match reach {
            // As wide as what it says: Select leaves the world's name its room beside Join.
            Reach::Ready | Reach::Waiting | Reach::SignIn => pill_width(ui, label),
            Reach::Sent => pill_width(ui, tr("Request invite")),
            Reach::Cooling(_) => 80.0,
            _ => 0.0,
        };
        // Join where the instance takes the account without asking (the rule Where and Select use, REQUEST23: public,
        // friends+, friends-only of a friend, a group's public one; a group's plus one no longer, its membership not known
        // here): the Play path with that instance (the running VRChat's own way when one runs). Private ones: ask.
        let me = state.places.desk.asker().account.as_deref().unwrap_or_default();
        let (idle, starts) = idle_starts(state);
        let join = match &friend.whereabouts {
            Whereabouts::World(place)
                // (Nor from a list last on show before its account is back.)
                if state.data.possible.play
                    && !state.held()
                    && !(starts && state.places.previous.signed_in_elsewhere)
                    // (nor into a private one where whose the VRChat started is could not be told)
                    && !(idle && state.places.previous.log.is_some() && !orbiters_core::vrchat_launch::is_public_instance(&place.instance_id))
                    && !matches!(state.data.game, Game::NotInstalled | Game::NoEngine)
                    && destinations::joinable_without_asking(&place.instance_id, me, &|id| state.has_friend(id)) =>
            {
                Some(place.clone())
            }
            _ => None,
        };
        let join_w = if join.is_some() { pill_width(ui, tr("Join")) } else { 0.0 };
        Self { reach, select, join, label, ask_w, join_w }
    }

    /// Whether one of the buttons does something now.
    pub(super) fn open(&self) -> bool {
        self.join.is_some() || self.select.is_some() || self.reach.pressable()
    }

    /// The room the buttons take, with the space before them.
    pub(super) fn width(&self) -> f32 {
        (if self.ask_w > 0.0 { self.ask_w + 10.0 } else { 0.0 }) + if self.join_w > 0.0 { self.join_w + GAP } else { 0.0 }
    }

    /// The buttons, ending at `right`, around `y`: Join alone in the accent where it stands, the other quiet beside it. Returns whether
    /// the friend's place was chosen in Where.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(self, ui: &mut Ui, cx: &mut Cx, state: &mut State, friend: &Friend, salts: [&str; 3], right: f32, y: f32, clock: f64) -> bool {
        let mut chosen = false;
        let quiet = self.join.is_some();
        if self.ask_w > 0.0 {
            let r = Rect::from_min_size(pos2(right - self.ask_w, y - HEIGHT * 0.5), vec2(self.ask_w, HEIGHT));
            if let Some(place) = &self.select {
                if reach_pill_why(ui, r, (salts[0], friend.id.as_str()), Reach::Ready, icons::CROSSHAIR, self.label, None, clock, (None, quiet)) {
                    previous::select_friend(state, cx, &friend.id, &friend.name, place);
                    chosen = true;
                }
            } else if reach_pill_why(ui, r, (salts[1], friend.id.as_str()), self.reach, icons::PAPER_PLANE_TILT, self.label, state.requested.get(&friend.id).copied(), clock, (Some(copy_reason(friend)), quiet)) {
                state.act(cx, clock, Action::RequestInvite { to: friend.id.clone() });
            }
        }
        if let Some(place) = self.join {
            let right = right - if self.ask_w > 0.0 { self.ask_w + GAP } else { 0.0 };
            let r = Rect::from_min_size(pos2(right - self.join_w, y - HEIGHT * 0.5), vec2(self.join_w, HEIGHT));
            if reach_pill(ui, r, (salts[2], friend.id.as_str()), Reach::Ready, icons::PLAY, tr("Join"), None, clock) {
                join(cx, state, place, clock, r);
            }
        }
        chosen
    }
}

/// Whether no VRChat runs, and whether going somewhere then starts one on the profile chosen. (Where one VRChat runs at a time, a
/// Mac, one that is not up yet starts on the profile chosen: not into another account's place, the rule Where has.)
fn idle_starts(state: &State) -> (bool, bool) {
    let idle = state.data.game == Game::NotRunning;
    (idle, !orbiters_core::vrchat_launch::SEVERAL_HERE && idle)
}

fn join(cx: &mut Cx, state: &mut State, place: Place, clock: f64, from: Rect) {
    let (idle, starts) = idle_starts(state);
    let action = if !idle {
        // Into the game that runs or starts: none is started for it if it is gone by then.
        Action::JoinRunning { mode: cx.snap.settings.launch.last_mode, destination: place }
    } else if !starts {
        Action::Play { mode: cx.snap.settings.launch.mode_again(), destination: Some(place) }
    } else {
        let profile = states::next_here(&states::profiles(&state.data, state.added_profile), state.chosen_profile);
        let mode = cx.snap.settings.launch.mode_again();
        Action::PlayAt { mode, profile, destination: place }
    };
    // (A list that went stale in this very frame sends nothing of it, whatever its action is.)
    // Nor does one last on show before its account is back: where its people are is not known now.
    if !state.stale() && !state.held() {
        // Into a VRChat in the headset on a Mac: by the guide, as Home's own Play in VR.
        if matches!(action, Action::PlayAt { mode: LaunchMode::Vr, .. }) && !orbiters_core::here::HERE.play_vr {
            return super::mac_vr::press(state, super::mac_vr::Go::Do(action), from);
        }
        state.act(cx, clock, action);
    }
}
