//! The instances an event's VRChat group has open while the event runs (batch 1215): the event's window lists them with how
//! many people are in each, the world, its kind and region, and the friends inside, with Invite me while VRChat runs or
//! Select for launch while it does not (Home, that instance chosen in Where). The Events tab's "Join now" filter keeps the
//! events with one the person can enter at once.
//!
//! Why the window showed none before: nothing ever read them. An event of VRChat's calendar carries its group and its
//! times only; the group's open instances are a read of their own (`GET /groups/{id}/instances`), which only Orbiters'
//! community notices made.
//!
//! VRChat is asked through the service's one client and its pacing ([`Request::GroupInstances`]), one read at a time, each
//! group's answer kept ([`FRESH_WINDOW`] for an open window, [`FRESH_FILTER`] for the filter), and the filter's reads at
//! least [`FILTER_GAP`] apart: a hundred live events cost a hundred reads over several minutes, once, never a burst.
//! Invite me is the person's own invite to themselves ([`Request::InviteSelf`]), as on N4N0's cards and Go there.

use super::Cx;
use crate::controller::vrchat_data::{ListError, Request, Response, Scope};
use crate::worlds::{Picture, Pictures};
use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Ui};
use orbiters_core::event_sources::{Kind, Listed};
use orbiters_core::launcher::{Friend, Game, InstanceAccess, Place, Presence, Whereabouts};
use orbiters_core::locks::*;
use orbiters_core::vrchat_api::GroupInstance;
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{feedback, icons, paint};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// An open window reads its group again after this long (the people in each instance change).
pub const FRESH_WINDOW: Duration = Duration::from_secs(60);
/// The filter takes a group's answer for this long.
pub const FRESH_FILTER: Duration = Duration::from_secs(300);
/// The filter's reads are at least this far apart.
pub const FILTER_GAP: Duration = Duration::from_secs(4);
/// The window's reads, at least this far apart (pressed open and closed again).
const WINDOW_GAP: Duration = Duration::from_secs(1);

/// What VRChat last said of a group's instances.
#[derive(Clone, Debug)]
pub struct Read {
    pub at: Instant,
    pub result: Result<Vec<GroupInstance>, String>,
}

#[derive(Default)]
struct Cache {
    /// The VRChat account the answers are of: another's empties it.
    account: Option<String>,
    reads: HashMap<String, Read>,
    asking: Option<String>,
    last: Option<Instant>,
    /// VRChat asked to wait until then.
    hold: Option<Instant>,
    /// Screenshots: staged answers, nothing asked.
    staged: bool,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

fn account_of(cx: &Cx) -> Option<String> {
    cx.snap.vrchat_login.user.as_ref().map(|u| u.id.clone())
}

/// Asks VRChat for `group`'s instances unless an answer younger than `fresh` is kept, one is on its way, or the budget says
/// wait (`window`: an open window's, which waits only [`WINDOW_GAP`]). Whether it asked.
pub fn ask(ctx: &egui::Context, cx: &Cx, group: &str, fresh: Duration, window: bool) -> bool {
    let account = account_of(cx);
    let now = Instant::now();
    let mut c = CACHE.locked();
    if c.staged {
        return false;
    }
    if c.account != account {
        let staged = c.staged;
        *c = Cache { account: account.clone(), staged, ..Default::default() };
    }
    if account.is_none() || !orbiters_core::groups::is_group_id(group) {
        return false;
    }
    if c.reads.get(group).is_some_and(|r| now.duration_since(r.at) < fresh) || c.asking.is_some() {
        return false;
    }
    if c.hold.is_some_and(|h| now < h) {
        ctx.request_repaint_after(c.hold.map_or(Duration::ZERO, |h| h - now));
        return false;
    }
    let gap = if window { WINDOW_GAP } else { FILTER_GAP };
    if let Some(last) = c.last.filter(|l| now.duration_since(*l) < gap) {
        ctx.request_repaint_after(gap - now.duration_since(last));
        return false;
    }
    c.asking = Some(group.to_string());
    c.last = Some(now);
    drop(c);
    let (ctl, scope, group, ctx) = (cx.ctl.clone(), Scope::of(cx.snap), group.to_string(), ctx.clone());
    let spawned = std::thread::Builder::new().name("event-instances".into()).spawn(move || {
        let answer = ctl.vrchat_data(scope, Request::GroupInstances { group: group.clone() });
        let mut hold = None;
        let result = match answer {
            Ok(Response::GroupInstances(list)) => Ok(list),
            Ok(Response::ListError(e)) => {
                if let ListError::RateLimited { seconds } = e {
                    hold = Some(Instant::now() + Duration::from_secs(seconds));
                }
                Err(list_error_words(&e))
            }
            Ok(_) => Err(tr("VRChat answered something unexpected.").to_string()),
            Err(e) => Err(e),
        };
        let mut c = CACHE.locked();
        if c.account == account {
            c.reads.insert(group.clone(), Read { at: Instant::now(), result });
            c.hold = hold.or(c.hold);
        }
        if c.asking.as_deref() == Some(group.as_str()) {
            c.asking = None;
        }
        drop(c);
        ctx.request_repaint();
    });
    if spawned.is_err() {
        CACHE.locked().asking = None;
    }
    true
}

/// What is kept of `group`.
pub fn read(group: &str) -> Option<Read> {
    CACHE.locked().reads.get(group).cloned()
}

/// Whether `group` is being asked now.
pub fn asking(group: &str) -> bool {
    CACHE.locked().asking.as_deref() == Some(group)
}

/// Screenshots: these answers, and nothing asked of VRChat from then on.
pub fn stage(reads: Vec<(String, Result<Vec<GroupInstance>, String>)>) {
    let mut c = CACHE.locked();
    c.staged = true;
    c.asking = None;
    for (group, result) in reads {
        c.reads.insert(group, Read { at: Instant::now(), result });
    }
}

fn list_error_words(e: &ListError) -> String {
    match e {
        ListError::SignInRequired => tr("Sign in to VRChat on Home to see this group's live instances.").into(),
        ListError::RateLimited { seconds } => orbiters_i18n::tr!("VRChat asks to wait {seconds} s: asked again then.", seconds = seconds),
        ListError::Failed(words) => words.clone(),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Who can go in.

/// Whether an instance of a group takes the person in by its link alone (VRChat's rules for group instances): a group's
/// public one, anyone; Group+, its members and the friends of someone inside; members-only, its members.
pub fn joinable(access: InstanceAccess, member: bool, friends_inside: usize) -> bool {
    match access {
        InstanceAccess::Public | InstanceAccess::GroupPublic | InstanceAccess::FriendsPlus => true,
        InstanceAccess::GroupPlus => member || friends_inside > 0,
        InstanceAccess::Group => member,
        _ => false,
    }
}

/// The person's friends in game in that instance.
pub fn friends_inside<'a>(friends: &'a [Friend], i: &GroupInstance) -> Vec<&'a Friend> {
    friends
        .iter()
        .filter(|f| f.presence != Presence::Offline && matches!(&f.whereabouts, Whereabouts::World(pl) if pl.world_id == i.world_id && pl.instance_id == i.instance_id))
        .collect()
}

/// An instance's kind and region as VRChat's location says them.
pub fn place_of(i: &GroupInstance) -> Option<Place> {
    orbiters_core::launcher_feed::place(&i.location, &i.world_name).map(|mut p| {
        p.world_picture = i.world_picture.clone();
        p
    })
}

/// Whether one of `instances` takes the person in at once.
pub fn any_joinable(instances: &[GroupInstance], member: bool, friends: &[Friend]) -> bool {
    instances.iter().any(|i| place_of(i).is_some_and(|p| joinable(p.access, member, friends_inside(friends, i).len())))
}

/// The event's VRChat group, when it names one.
pub fn group_of(l: &Listed) -> Option<&str> {
    l.group_id.as_deref().or_else(|| l.card.community.as_ref().and_then(|h| h.id.as_deref())).filter(|g| orbiters_core::groups::is_group_id(g))
}

/// What the "Join now" filter keeps of a list, and how far it got.
pub struct Filtered<'a> {
    pub shown: Vec<&'a Listed>,
    /// Live events with a group: those it looks at.
    pub total: usize,
    /// Of them, those whose group VRChat answered for.
    pub known: usize,
}

/// The events under way (`live`) whose group has an instance that takes the person in at once (a member of the groups of
/// "My groups"), as `known` says each group's instances; soonest first, as given.
pub fn filter<'a>(events: &[&'a Listed], live: impl Fn(&Listed) -> bool, friends: &[Friend], known: impl Fn(&str) -> Option<Result<Vec<GroupInstance>, String>>) -> Filtered<'a> {
    let mut out = Filtered { shown: Vec::new(), total: 0, known: 0 };
    for l in events {
        let Some(group) = group_of(l).filter(|_| live(l)) else { continue };
        out.total += 1;
        let Some(answer) = known(group) else { continue };
        out.known += 1;
        if answer.is_ok_and(|list| any_joinable(&list, l.has(Kind::MyGroups), friends)) {
            out.shown.push(*l);
        }
    }
    out
}

/// Why an instance does not take the person in, for its greyed buttons.
fn why_not(access: InstanceAccess) -> &'static str {
    match access {
        InstanceAccess::Group => tr("Only the group's members can join this one."),
        _ => tr("Only the group's members, and friends of people inside, can join this one."),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The window's section.

/// A row's invite on its way, or what came of it.
#[derive(Default)]
pub struct Presses {
    going: Option<(String, std::sync::mpsc::Receiver<(String, Result<String, String>, bool)>)>,
    /// What each instance's invite came to, and whether pressing again is safe (nothing went for certain).
    said: HashMap<String, (Result<String, String>, bool)>,
}

impl Presses {
    fn poll(&mut self) {
        let Some((instance, rx)) = &self.going else { return };
        match rx.try_recv() {
            Ok((instance, said, safe)) => {
                self.said.insert(instance, (said, safe));
                self.going = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let lost = tr("Orbiters - N4N0 lost the answer: it may have been sent. Look at your VRChat notifications before pressing again.").to_string();
                self.said.insert(instance.clone(), (Err(lost), false));
                self.going = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// The person's invite to themselves into `world:instance`, as N4N0's cards send it.
    fn invite(&mut self, cx: &Cx, world: &str, instance: &str) {
        if self.going.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.going = Some((instance.to_string(), rx));
        self.said.remove(instance);
        let (ctl, scope, world, instance) = (cx.ctl.clone(), Scope::of(cx.snap), world.to_string(), instance.to_string());
        // An invite on its way is work: the window does not close to the tray before it is sent (SWEEP-18).
        let working = crate::pages::Working::begin();
        let _ = std::thread::Builder::new().name("event-invite-me".into()).spawn(move || {
            let _working = working;
            let mut safe = true;
            let said = match ctl.vrchat_data(scope, Request::InviteSelf { world, instance: instance.clone() }) {
                Ok(Response::Invited | Response::Went(crate::controller::travel::Went::Invited(_))) => Ok(tr("Invite sent: look at your VRChat notifications").to_string()),
                Ok(Response::WorldError(e)) => {
                    safe = crate::invite_me::not_sent(&e);
                    Err(crate::invite_me::failure_words(&e))
                }
                Ok(_) => {
                    safe = false;
                    Err(tr("VRChat answered something unexpected.").to_string())
                }
                Err(e) => {
                    safe = false;
                    Err(e)
                }
            };
            let _ = tx.send((instance, said, safe));
        });
    }

    /// Screenshots: Invite me pressed on `instance`, its answer `said` (none: still on its way).
    pub fn stage(&mut self, instance: &str, said: Option<Result<String, String>>) {
        match said {
            Some(said) => drop(self.said.insert(instance.to_string(), (said, true))),
            None => {
                let (tx, rx) = std::sync::mpsc::channel();
                std::mem::forget(tx);
                self.going = Some((instance.to_string(), rx));
            }
        }
    }
}

/// What the person pressed in the section.
pub enum Act {
    /// Home, with that instance chosen in Where.
    Select { world_id: String, instance: String, name: String, picture: Option<String> },
    Retry,
}

const ROW_H: f32 = 72.0;
const ROWS_MAX: usize = 8;

/// The group's live instances under the event's words: a heading, then each instance with its picture, world, kind, region,
/// people and friends inside, and its button. `member`: the person is in the group.
#[allow(clippy::too_many_arguments)]
pub fn section(ui: &mut Ui, id: Id, cx: &Cx, pictures: &mut Pictures, presses: &mut Presses, group: &str, member: bool, width: f32) -> Option<Act> {
    let ctx = ui.ctx().clone();
    presses.poll();
    let signed_in = account_of(cx).is_some();
    if signed_in {
        ask(&ctx, cx, group, FRESH_WINDOW, true);
        // Read again while it shows: who is in each changes.
        ctx.request_repaint_after(FRESH_WINDOW);
    }
    let kept = read(group);
    let busy = asking(group);
    let list = kept.as_ref().and_then(|r| r.result.as_ref().ok()).cloned().unwrap_or_default();
    let mut act = None;
    // The heading: "Live instances", how many.
    let (r, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let p = ui.painter().clone();
    let title = Txt::new(orbiters_ui::retro::caps(tr("Live instances")), 16.0).weight(weight::SEMIBOLD).tracking(-0.01);
    let tw = widgets::text_size(ui, &title).x;
    widgets::text(&p, pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &title);
    if !list.is_empty() {
        let n = orbiters_i18n::tr_n("{count} instance", "{count} instances", list.len() as u64);
        widgets::text(&p, pos2(r.left() + tw + 10.0, r.center().y + 1.0), Align2::LEFT_CENTER, &Txt::new(n, 12.5).color(theme::fg_3()));
    }
    if busy && kept.is_some() {
        // (The spinner moves on the shared clock: no frames of its own, DPG-2.)
        feedback::spinner(&p, pos2(r.right() - 8.0, r.center().y), 6.0, 1.5, theme::fg_3());
    }
    ui.add_space(8.0);
    let line = |ui: &mut Ui, words: &str| {
        let g = ui.painter().layout_job(Txt::new(words, 13.5).color(theme::fg_3()).job(width));
        let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y.max(20.0)), Sense::hover());
        ui.painter().galley(r.min, g, theme::fg_3());
    };
    if !signed_in {
        line(ui, tr("Sign in to VRChat on Home to see this group's live instances."));
        return None;
    }
    match kept.as_ref().map(|r| &r.result) {
        None => {
            // On its way: the outline of a row.
            let (r, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
            feedback::shimmer(ui.painter(), r, 16.0);
            return None;
        }
        Some(Err(words)) => {
            line(ui, words);
            ui.add_space(6.0);
            let b = Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt(id.with("retry"));
            let bw = b.desired_width(ui);
            let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
            if widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 32.0)))) {
                act = Some(Act::Retry);
            }
            return act;
        }
        Some(Ok(_)) if list.is_empty() => {
            line(ui, tr("No instance of this group is open right now."));
            return None;
        }
        Some(Ok(_)) => {}
    }
    let running = matches!(cx.snap.launcher.game, Game::Running(_) | Game::Starting(_));
    let friends = &cx.snap.launcher.friends;
    let scope = Scope::of(cx.snap);
    let going = presses.going.is_some();
    for (n, inst) in list.iter().take(ROWS_MAX).enumerate() {
        let Some(place) = place_of(inst) else { continue };
        let inside = friends_inside(friends, inst);
        let open = joinable(place.access, member, inside.len());
        let (row, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(row, theme::radius(16.0), theme::white(0.04));
        // The world's picture.
        let pic = Rect::from_min_size(pos2(row.left() + 10.0, row.top() + 10.0), vec2(92.0, ROW_H - 20.0));
        let tex = (!inst.world_picture.is_empty()).then(|| Picture::World { scope: scope.clone(), world_id: inst.world_id.clone(), url: inst.world_picture.clone() }).and_then(|pc| pictures.get(&ctx, &pc));
        let round = orbiters_ui::looks::inner_radius(16.0, 10.0, 10.0);
        match &tex {
            Some(t) => paint::squircle_texture(&p, pic, [theme::squircle(round); 4], t.id(), super::launcher::cover_uv(t.size_vec2(), pic.size()), Color32::WHITE),
            None => {
                p.rect_filled(pic, theme::radius(round), theme::white(0.06));
                widgets::icon(&p, pic.center(), icons::GLOBE, 18.0, theme::fg_4());
            }
        }
        let x = pic.right() + 14.0;
        // The button(s) at the right, placed first: the words take the room left.
        let mut right = row.right() - 12.0;
        let said = presses.said.get(&inst.instance_id).cloned();
        let pressed = presses.going.as_ref().is_some_and(|(i, _)| *i == inst.instance_id);
        let bid = id.with(("live", n));
        if pressed {
            let words = crate::invite_me::sending_words(false);
            let w = crate::invite_me::busy_width(ui, words, 12.5, 34.0);
            crate::invite_me::busy(&p, Rect::from_min_size(pos2(right - w, row.center().y - 17.0), vec2(w, 34.0)), words, 12.5);
            right -= w + 10.0;
            ctx.request_repaint();
        } else {
            let (label, glyph, variant) = if running { (tr("Invite me"), icons::PAPER_PLANE_TILT, Variant::Secondary) } else { (tr("Select for launch"), icons::PLAY, Variant::Secondary) };
            let again_hidden = matches!(&said, Some((Ok(_), _)) | Some((Err(_), false)));
            if !(running && again_hidden) {
                let b = Button::new(if running && said.is_some() { tr("Try again") } else { label })
                    .icon(if running && said.is_some() { icons::ARROW_CLOCKWISE } else { glyph })
                    .variant(variant)
                    .size(Size::Sm)
                    .enabled(open && !(running && going))
                    .id_salt(bid);
                let b = if open { b } else { b.hint(why_not(place.access)) };
                let w = b.desired_width(ui);
                let at = Rect::from_min_size(pos2(right - w, row.center().y - 16.0), vec2(w, 32.0));
                right = at.left() - 10.0;
                if widgets::activated_fresh(&b.show_at(ui, at)) {
                    if running {
                        presses.invite(cx, &inst.world_id, &inst.instance_id);
                    } else {
                        act = Some(Act::Select {
                            world_id: inst.world_id.clone(),
                            instance: inst.instance_id.clone(),
                            name: inst.world_name.clone(),
                            picture: (!inst.world_picture.is_empty()).then(|| inst.world_picture.clone()),
                        });
                    }
                }
            }
        }
        // What came of the invite, at the right where the button was (before Try again when it may be pressed again); the
        // row's facts keep their line.
        if let Some((said, _)) = said.filter(|_| running && !pressed) {
            let (ok, words) = match said {
                Ok(w) => (true, w),
                Err(e) => (false, e),
            };
            let w = (right - x - 180.0).clamp(120.0, 300.0);
            let shown = crate::invite_me::said(&p, Rect::from_min_max(pos2(right - w, row.top() + 6.0), pos2(right, row.bottom() - 6.0)), ok, &words, 12.0);
            ui.interact(shown, bid.with("said"), Sense::hover()).on_hover_text(words);
            right = shown.left() - 11.0 - 16.0;
        }
        let room = (right - x).max(40.0);
        let name = if inst.world_name.trim().is_empty() { tr("A world").to_string() } else { inst.world_name.clone() };
        widgets::text_truncated(&p, pos2(x, row.top() + 22.0), Align2::LEFT_CENTER, &Txt::new(&name, 14.5).weight(weight::SEMIBOLD), room);
        let y = row.top() + 46.0;
        // Kind · region, the people, the friends inside.
        let mut cx_ = x;
        widgets::icon(&p, pos2(cx_ + 6.0, y), super::launcher::access_icon(place.access), 13.0, theme::fg_2());
        cx_ += 18.0;
        let kind = super::launcher::access_name(place.access);
        let kind = if place.region.is_empty() { kind.to_string() } else { format!("{kind} · {}", super::launcher::region_tag(&place.region)) };
        let kt = Txt::new(&kind, 12.5).weight(weight::MEDIUM).color(theme::fg_2());
        let kw = widgets::text_size(ui, &kt).x.min(room - 18.0);
        widgets::text_truncated(&p, pos2(cx_, y), Align2::LEFT_CENTER, &kt, kw);
        cx_ += kw + 14.0;
        if cx_ + 40.0 < x + room {
            widgets::icon(&p, pos2(cx_ + 6.0, y), icons::USERS, 12.5, theme::fg_3());
            let people = orbiters_i18n::tr_n("{count} person", "{count} people", inst.member_count as u64);
            let pt = Txt::new(&people, 12.5).color(theme::fg_3());
            let pw = widgets::text_size(ui, &pt).x;
            widgets::text_truncated(&p, pos2(cx_ + 18.0, y), Align2::LEFT_CENTER, &pt, (x + room - cx_ - 18.0).max(0.0));
            cx_ += 18.0 + pw + 14.0;
        }
        if let Some(first) = inside.first().filter(|_| cx_ + 40.0 < x + room) {
            let words = if inside.len() == 1 { orbiters_i18n::tr!("With {name}", name = first.name) } else { orbiters_i18n::tr!("With {name} and {count} more", name = first.name, count = inside.len() - 1) };
            widgets::text_truncated(&p, pos2(cx_, y), Align2::LEFT_CENTER, &Txt::new(&words, 12.5).weight(weight::MEDIUM).color(theme::accent()), x + room - cx_);
        }
        ui.add_space(8.0);
    }
    if list.len() > ROWS_MAX {
        line(ui, &orbiters_i18n::tr!("And {count} more on VRChat.", count = list.len() - ROWS_MAX));
    }
    act
}

/// Forgets what was kept of `group` so the next frame asks again (Try again).
pub fn forget(group: &str) {
    let mut c = CACHE.locked();
    if !c.staged {
        c.reads.remove(group);
        c.hold = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(location: &str, people: u32) -> GroupInstance {
        let (w, i) = location.split_once(':').unwrap();
        GroupInstance { location: location.into(), world_id: w.into(), world_name: "Made-up world".into(), world_picture: String::new(), instance_id: i.into(), member_count: people }
    }

    const W: &str = "wrld_00000000-0000-4000-8000-000000000001";
    const G: &str = "grp_00000000-0000-4000-8000-000000000001";

    fn friend_in(location: &str) -> Friend {
        Friend {
            id: "usr_00000000-0000-4000-8000-0000000000f1".into(),
            name: "Kira".into(),
            presence: Presence::InGame,
            whereabouts: orbiters_core::launcher_feed::whereabouts(location),
            ..Default::default()
        }
    }

    #[test]
    fn group_instances_take_who_vrchat_lets_in() {
        // Public: anyone; Group+: members, or a friend inside; members-only: members.
        assert!(joinable(InstanceAccess::GroupPublic, false, 0));
        assert!(!joinable(InstanceAccess::GroupPlus, false, 0) && joinable(InstanceAccess::GroupPlus, false, 1) && joinable(InstanceAccess::GroupPlus, true, 0));
        assert!(!joinable(InstanceAccess::Group, false, 3) && joinable(InstanceAccess::Group, true, 0));
        assert!(!joinable(InstanceAccess::Invite, true, 1));
    }

    #[test]
    fn a_friend_inside_opens_a_group_plus_instance() {
        let plus = instance(&format!("{W}:12345~group({G})~groupAccessType(plus)~region(eu)"), 4);
        let public = instance(&format!("{W}:777~group({G})~groupAccessType(public)~region(us)"), 2);
        let members = instance(&format!("{W}:888~group({G})~groupAccessType(members)~region(jp)"), 9);
        assert_eq!(place_of(&plus).map(|p| (p.access, p.region)), Some((InstanceAccess::GroupPlus, "eu".to_string())));
        assert_eq!(place_of(&public).map(|p| p.access), Some(InstanceAccess::GroupPublic));
        assert_eq!(place_of(&members).map(|p| p.access), Some(InstanceAccess::Group));
        let nobody: Vec<Friend> = vec![];
        let kira = vec![friend_in(&plus.location)];
        assert!(!any_joinable(&[plus.clone(), members.clone()], false, &nobody), "not a member, nobody inside");
        assert!(any_joinable(&[plus.clone(), members.clone()], false, &kira), "Kira is in the Group+ one");
        assert!(any_joinable(&[members.clone()], true, &nobody), "a member");
        assert!(any_joinable(&[public], false, &nobody), "a group's public one");
        let elsewhere = vec![friend_in(&format!("{W}:99999~region(eu)"))];
        let mut gone = friend_in(&plus.location);
        gone.presence = Presence::Offline;
        assert!(friends_inside(&[gone], &plus).is_empty(), "offline: its last place does not count");
        assert!(friends_inside(&elsewhere, &plus).is_empty(), "a friend in another instance of the world");
    }

    #[test]
    fn the_join_now_filter_keeps_live_events_with_an_instance_open_to_the_person() {
        use orbiters_core::community::{Card, Host};
        use orbiters_core::event_sources::Source;
        let g2 = "grp_00000000-0000-4000-8000-000000000002";
        let g3 = "grp_00000000-0000-4000-8000-000000000003";
        let event = |id: &str, group: Option<&str>, kind: Kind| Listed {
            card: Card { id: id.into(), community: Some(Host { id: group.map(str::to_string), name: "Made-up".into(), ..Default::default() }), ..Default::default() },
            group_id: group.map(str::to_string),
            sources: vec![Source { kind, ..Default::default() }],
            ..Default::default()
        };
        let mine = event("mine", Some(G), Kind::MyGroups);
        let public = event("public", Some(g2), Kind::Featured);
        let members = event("members", Some(g3), Kind::Featured);
        let later = event("later", Some(g2), Kind::Featured);
        let nogroup = event("nogroup", None, Kind::VrcSearch);
        let all = [&mine, &public, &members, &later, &nogroup];
        let members_only = |g: &str| instance(&format!("{W}:1~group({g})~groupAccessType(members)~region(eu)"), 3);
        let known = |g: &str| -> Option<Result<Vec<GroupInstance>, String>> {
            match g {
                x if x == G => Some(Ok(vec![members_only(G)])),
                x if x == g2 => Some(Ok(vec![instance(&format!("{W}:2~group({g2})~groupAccessType(public)~region(us)"), 2)])),
                _ => None,
            }
        };
        let f = filter(&all, |l| l.card.id != "later", &[], known);
        assert_eq!(f.shown.iter().map(|l| l.card.id.as_str()).collect::<Vec<_>>(), ["mine", "public"], "a member's members-only one, anyone's public one");
        assert_eq!((f.known, f.total), (2, 3), "the third live group not answered yet; no group, not live: not looked at");
        // Answered: members-only and not a member.
        let f = filter(&all, |l| l.card.id != "later", &[], |g| if g == g3 { Some(Ok(vec![members_only(g3)])) } else { known(g) });
        assert_eq!((f.shown.len(), f.known, f.total), (2, 3, 3));
        // A failed read counts as answered, and shows nothing.
        let f = filter(&[&public], |_| true, &[], |_| Some(Err("no".into())));
        assert_eq!((f.shown.len(), f.known), (0, 1));
    }
}
