//! Dedicated desktop World view (batch 1219, Item 8): opened when clicking a friend's world
//! name in Social (or profile modal / instances tab) inside the desktop window or SteamVR's
//! dashboard Home tab.
//!
//! Designed natively for the desktop UI design system (squircle cards, single vertical scroll,
//! cards in as many columns as the window has room for, zero overlay embedding, zero forced polling): repaints only on
//! user input or when asynchronous data/pictures arrive.

use super::columns::{Columns, TEXT_MAX};
use super::{launcher, Cx, Go, Job};
use crate::backend::Ctl;
use crate::controller::travel::{Detour, Went};
use crate::controller::vrchat_data::{Request as DataRequest, Response as DataResponse, Scope, WorldError};
use crate::ipc::N4n0Command;
use crate::state::Snapshot;
use crate::worlds::{Info, Infos, Picture, Pictures};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Rect, Sense, Stroke, Ui, UiBuilder};
use orbiters_contracts::world_feedback as contract;
use orbiters_core::launcher::{Friend, Place};
use orbiters_core::vrchat_api::{CreateAccess, InstanceRegion, World as VrcWorld, WorldInstance, WorldInstances};
use orbiters_i18n::{fill, tr, tr_n};
use orbiters_n4n0_core::feedback::{CommentRow, FeedbackAsk, WorldFeedback};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};
use orbiters_ui::{icons, paint, toast};
use std::time::{SystemTime, UNIX_EPOCH};

/// The narrowest a card is when cards stand side by side: a cover, or the five buttons in two rows.
const CARD_MIN: f32 = 560.0;
const REGIONS: [InstanceRegion; 4] = [InstanceRegion::Eu, InstanceRegion::Us, InstanceRegion::Use, InstanceRegion::Jp];
const NEW_KINDS: [CreateAccess; 5] = [
    CreateAccess::Public,
    CreateAccess::FriendsPlus,
    CreateAccess::Friends,
    CreateAccess::InvitePlus,
    CreateAccess::Invite,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    Going,
    Creating,
    Inviting,
    CreatingInvite,
}

#[derive(Clone, Debug)]
struct GoneTo {
    instance: WorldInstance,
    how: Went,
    arrived: bool,
}

enum GoResult {
    Listed(Result<WorldInstances, String>),
    More(Result<WorldInstances, String>),
    Went(Result<(WorldInstance, Went), (String, bool)>),
}

/// Dedicated desktop World detail view state.
pub struct State {
    world_id: String,
    fallback_name: String,
    infos: Infos,
    pictures: Pictures,
    vrc_world: Option<VrcWorld>,
    vrc_world_job: Job<Option<VrcWorld>>,
    vrc_world_asked: bool,
    feedback_asked: bool,
    /// Optimistic local overlay of feedback until the service snapshot catches up.
    optimistic: Option<WorldFeedback>,
    /// Live joinable instances + travel state.
    instances_open: bool,
    instances_loading: bool,
    more_loading: bool,
    instances: Option<WorldInstances>,
    instances_error: Option<String>,
    instances_job: Job<GoResult>,
    go_job: Job<GoResult>,
    busy: Option<Busy>,
    gone: Option<GoneTo>,
    region: InstanceRegion,
    create_access: CreateAccess,
    /// Labels & comments UI state.
    labels_open: bool,
    reason_for: Option<String>,
    reason_draft: String,
    comment_open: bool,
    comment_draft: String,
    copied_name_at: Option<f64>,
    /// Screenshot / test fixture (never hits network).
    fixture: Option<Fixture>,
}

/// Deterministic fixture for screenshots and UI tests.
#[derive(Clone, Debug)]
pub struct Fixture {
    pub page: orbiters_core::maps::WorldPage,
    pub feedback: WorldFeedback,
    pub signed_in_orbiters: bool,
    pub signed_in_vrchat: bool,
    pub instances: Option<WorldInstances>,
    pub gone: Option<(WorldInstance, Went)>,
}

impl State {
    /// Opens the dedicated desktop World view for `world_id` / `name`.
    pub fn open(ctx: &egui::Context, snap: &Snapshot, ctl: &Ctl, world_id: &str, name: &str) -> Self {
        let mut s = Self {
            world_id: world_id.to_string(),
            fallback_name: name.to_string(),
            infos: Infos::new(ctx),
            pictures: Pictures::with_backend(ctx, Some(ctl.clone())),
            vrc_world: None,
            vrc_world_job: Job::default(),
            vrc_world_asked: false,
            feedback_asked: false,
            optimistic: None,
            instances_open: true,
            instances_loading: false,
            more_loading: false,
            instances: None,
            instances_error: None,
            instances_job: Job::default(),
            go_job: Job::default(),
            busy: None,
            gone: None,
            region: current_region(snap).unwrap_or(InstanceRegion::Eu),
            create_access: CreateAccess::FriendsPlus,
            labels_open: false,
            reason_for: None,
            reason_draft: String::new(),
            comment_open: false,
            comment_draft: String::new(),
            copied_name_at: None,
            fixture: None,
        };
        if contract::is_world_id(world_id) {
            ctl.n4n0(N4n0Command::Feedback { ask: FeedbackAsk::Show { world: world_key(world_id) }, stamp: None });
            s.feedback_asked = true;
            let scope = Scope::of(snap);
            if scope.signed_in() {
                s.load_instances(ctx, ctl, scope);
            }
        }
        s
    }

    /// Creates a deterministic fixture-backed desktop World view (for screenshots and tests).
    pub fn staged(ctx: &egui::Context, ctl: &Ctl, fixture: Fixture) -> Self {
        let world_id = fixture.page.world.world_id.clone();
        let name = fixture.page.world.name.clone();
        let gone = fixture.gone.as_ref().map(|(i, how)| GoneTo { instance: i.clone(), how: *how, arrived: false });
        Self {
            world_id,
            fallback_name: name,
            infos: Infos::new(ctx),
            pictures: Pictures::with_backend(ctx, Some(ctl.clone())),
            vrc_world: None,
            vrc_world_job: Job::default(),
            vrc_world_asked: true,
            feedback_asked: true,
            optimistic: Some(fixture.feedback.clone()),
            instances_open: true,
            instances_loading: false,
            more_loading: false,
            instances: fixture.instances.clone(),
            instances_error: None,
            instances_job: Job::default(),
            go_job: Job::default(),
            busy: None,
            gone,
            region: InstanceRegion::Eu,
            create_access: CreateAccess::FriendsPlus,
            labels_open: true,
            reason_for: None,
            reason_draft: String::new(),
            comment_open: true,
            comment_draft: String::new(),
            copied_name_at: None,
            fixture: Some(fixture),
        }
    }

    pub fn world_id(&self) -> &str {
        &self.world_id
    }

    fn load_instances(&mut self, ctx: &egui::Context, ctl: &Ctl, scope: Scope) {
        if self.fixture.is_some() || !scope.signed_in() {
            return;
        }
        self.instances_loading = true;
        self.instances_error = None;
        let ctl = ctl.clone();
        let world = self.world_id.clone();
        // The first few at once (one lookup a second at VRChat's pace), the next ones behind them ([`Self::poll_jobs`]).
        self.instances_job = Job::spawn(ctx, move || match ctl.vrchat_data(scope, DataRequest::WorldInstancesFirst { world }) {
            Ok(DataResponse::WorldInstances(list)) => GoResult::Listed(Ok(list)),
            Ok(DataResponse::WorldError(e)) => GoResult::Listed(Err(e.words())),
            Ok(_) => GoResult::Listed(Err(tr("VRChat answered something unexpected.").to_string())),
            Err(e) => GoResult::Listed(Err(e)),
        });
    }

    fn load_more_instances(&mut self, ctx: &egui::Context, ctl: &Ctl, scope: Scope) {
        let Some(remaining) = self.instances.as_ref().map(|l| l.remaining.clone()).filter(|r| !r.is_empty()) else { return };
        if self.more_loading || self.instances_loading || self.fixture.is_some() {
            return;
        }
        self.more_loading = true;
        let ctl = ctl.clone();
        let world = self.world_id.clone();
        self.instances_job = Job::spawn(ctx, move || match ctl.vrchat_data(scope, DataRequest::WorldInstancesNext { world, instances: remaining }) {
            Ok(DataResponse::WorldInstances(list)) => GoResult::More(Ok(list)),
            Ok(DataResponse::WorldError(e)) => GoResult::More(Err(e.words())),
            Ok(_) => GoResult::More(Err(tr("VRChat answered something unexpected.").to_string())),
            Err(e) => GoResult::More(Err(e)),
        });
    }

    fn start_go(&mut self, ctx: &egui::Context, ctl: &Ctl, scope: Scope, target: GoTarget) {
        if self.busy.is_some() || self.fixture.is_some() {
            return;
        }
        self.instances_error = None;
        self.busy = Some(match &target {
            GoTarget::Listed(_) => Busy::Going,
            GoTarget::New(..) => Busy::Creating,
            GoTarget::Invite(_) => Busy::Inviting,
            GoTarget::NewInvite(..) => Busy::CreatingInvite,
        });
        let ctl = ctl.clone();
        let world = self.world_id.clone();
        self.go_job = Job::spawn(ctx, move || {
            let unexpected = || (tr("VRChat answered something unexpected.").to_string(), false);
            let ask = |req| match ctl.vrchat_data(scope.clone(), req) {
                Ok(DataResponse::WorldError(e)) => Err((e.words(), list_changed(&e))),
                Ok(ans) => Ok(ans),
                Err(e) => Err((e, false)),
            };
            let invite = |inst: WorldInstance| match ctl.vrchat_data(scope.clone(), DataRequest::InviteSelf { world: world.clone(), instance: inst.id.clone() }) {
                Ok(DataResponse::Invited) => Ok((inst, Went::Invited(Detour::Asked))),
                Ok(DataResponse::WorldError(e)) => Err((crate::invite_me::failure_words(&e), list_changed(&e))),
                Ok(_) => Err(unexpected()),
                Err(e) => Err((tr!("The invite could not be sent: {e}", e = e), false)),
            };
            let res = match target {
                GoTarget::Invite(inst) => invite(inst),
                GoTarget::NewInvite(access, region) => match ask(DataRequest::CreateInstance { world: world.clone(), access, region }) {
                    Ok(DataResponse::CreatedInstance(made)) => invite(made),
                    Ok(_) => Err(unexpected()),
                    Err((e, _)) => Err((tr!("The instance could not be made: {e}", e = e), false)),
                },
                GoTarget::Listed(inst) => match ask(DataRequest::GoThere { world: world.clone(), instance: inst.id.clone() }) {
                    Ok(DataResponse::Went(how)) => Ok((inst, how)),
                    Ok(_) => Err(unexpected()),
                    Err(e) => Err(e),
                },
                GoTarget::New(access, region) => match ask(DataRequest::CreateInstance { world: world.clone(), access, region }) {
                    Ok(DataResponse::CreatedInstance(made)) => match ask(DataRequest::GoThere { world: world.clone(), instance: made.id.clone() }) {
                        Ok(DataResponse::Went(how)) => Ok((made, how)),
                        Ok(_) => Err(unexpected()),
                        Err(e) => Err(e),
                    },
                    Ok(_) => Err(unexpected()),
                    Err((e, _)) => Err((tr!("The instance could not be made: {e}", e = e), false)),
                },
            };
            GoResult::Went(res)
        });
    }

    fn poll_jobs(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if let Some(world) = self.vrc_world_job.take() {
            self.vrc_world = world;
        }
        if let Some(res) = self.instances_job.take() {
            match res {
                GoResult::Listed(Ok(list)) => {
                    self.instances_loading = false;
                    let more = !list.remaining.is_empty();
                    self.instances = Some(list);
                    // The first rows show; the next ones are asked for at once, as one list was before.
                    if more {
                        self.load_more_instances(ctx, cx.ctl, Scope::of(cx.snap));
                    }
                }
                GoResult::Listed(Err(e)) => {
                    self.instances_loading = false;
                    self.instances_error = Some(e);
                }
                GoResult::More(Ok(more)) => {
                    self.more_loading = false;
                    if let Some(list) = self.instances.as_mut() {
                        list.items.extend(more.items);
                        list.unavailable += more.unavailable;
                        list.remaining = more.remaining;
                    }
                }
                GoResult::More(Err(e)) => {
                    self.more_loading = false;
                    self.instances_error = Some(e);
                }
                GoResult::Went(_) => {}
            }
        }
        if let Some(GoResult::Went(res)) = self.go_job.take() {
            self.busy = None;
            match res {
                Ok((instance, how)) => {
                    self.gone = Some(GoneTo { instance, how, arrived: false });
                    self.instances_error = None;
                }
                Err((e, changed)) => {
                    self.instances_error = Some(e);
                    if changed {
                        let scope = Scope::of(cx.snap);
                        self.load_instances(ctx, cx.ctl, scope);
                    }
                }
            }
        }
        // Track live arrival in the instance we just went to.
        if let Some(gone) = self.gone.as_mut().filter(|g| !g.arrived) {
            let now = &cx.snap.vrchat.world;
            if now.world_id.as_deref() == Some(gone.instance.world.as_str())
                && now.instance.as_deref().is_some_and(|i| same_instance(i, &gone.instance.id))
            {
                gone.arrived = true;
            }
        }
        // Clear optimistic feedback once live snapshot catches up (not in fixture mode).
        if self.fixture.is_none() {
            let key = world_key(&self.world_id);
            if let Some(live) = cx.snap.n4n0.feedback.world(&key).filter(|w| !w.loading) {
                if self.optimistic.as_ref().is_some_and(|o| o.liked == live.liked && o.comment_count == live.comment_count && o.labels == live.labels) {
                    self.optimistic = None;
                }
            }
        }
    }

    fn send_feedback(&mut self, cx: &mut Cx, ask: FeedbackAsk) {
        let mut wf = self.current_feedback(cx.snap);
        match &ask {
            FeedbackAsk::Show { .. } => {}
            FeedbackAsk::Like { on, .. } => wf.set_like(*on),
            FeedbackAsk::Label { label, on, text, .. } => {
                wf.set_label(label, *on);
                if text.is_some() {
                    wf.justification = text.clone();
                }
            }
            FeedbackAsk::Comment { text, .. } => {
                wf.comments.insert(0, CommentRow { id: 0, by: tr("You").to_string(), text: text.clone(), at: unix_now(), mine: true });
                wf.comment_count += 1;
            }
            FeedbackAsk::Uncomment { comment, .. } => {
                if let Some(i) = wf.comments.iter().position(|c| c.id == *comment) {
                    wf.comments.remove(i);
                    wf.comment_count = wf.comment_count.saturating_sub(1);
                }
            }
        }
        self.optimistic = Some(wf);
        if self.fixture.is_none() {
            cx.ctl.n4n0(N4n0Command::Feedback { ask, stamp: None });
        }
    }

    fn current_feedback(&self, snap: &Snapshot) -> WorldFeedback {
        if let Some(o) = &self.optimistic {
            return o.clone();
        }
        let key = world_key(&self.world_id);
        snap.n4n0.feedback.world(&key).cloned().unwrap_or_else(|| WorldFeedback { world: key, loading: !self.feedback_asked, ..Default::default() })
    }

    /// Renders the dedicated desktop World view. Returns `true` while still open, `false` when the user clicked Back or pressed Escape.
    /// Friends who are in the world are shown with `launcher`'s list, and their profiles open over the page.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State) -> bool {
        let ctx = ui.ctx().clone();
        launcher.wire(&ctx, cx);
        self.poll_jobs(&ctx, cx);

        let typing = ui.memory(|m| m.focused().is_some());
        // (Escape is first of what is over the page: a friend's profile, a note, a menu.)
        let above = launcher::window_up(&ctx) || super::friend_note::is_open(&ctx) || super::boop_picker::is_open(&ctx) || orbiters_ui::popup::any_open(&ctx);
        if !typing && !above && ui.input(|i| i.key_pressed(Key::Escape)) {
            return false;
        }

        // Load metadata from Orbiters Map explorer (and VRChat API fallback if unlisted & signed in).
        let info = if let Some(f) = &self.fixture {
            Some(Info::Listed(std::sync::Arc::new(f.page.clone())))
        } else {
            self.infos.get(&self.world_id)
        };
        if self.fixture.is_none() && !self.vrc_world_asked && matches!(info, Some(Info::Unlisted | Info::Unknown)) {
            let scope = Scope::of(cx.snap);
            if scope.signed_in() {
                self.vrc_world_asked = true;
                let ctl = cx.ctl.clone();
                let world = self.world_id.clone();
                self.vrc_world_job = Job::spawn(&ctx, move || match ctl.vrchat_data(scope, DataRequest::WorldDetails { world }) {
                    Ok(DataResponse::WorldDetails(w)) => Some(w),
                    _ => None,
                });
            }
        }

        let (title, author, description, capacity, visits, favorites, previews, cover_url) = self.resolved_meta(info.as_ref());
        let cover = cover_url.as_ref().and_then(|url| {
            if self.fixture.is_some() {
                return None;
            }
            self.pictures.get(&ctx, &Picture::Remote { world_id: self.world_id.clone(), url: url.clone(), large: true })
        });

        let wf = self.current_feedback(cx.snap);
        let signed_in_orbiters = self.fixture.as_ref().map_or(cx.snap.account.state.username().is_some(), |f| f.signed_in_orbiters);
        let signed_in_vrchat = self.fixture.as_ref().map_or(Scope::of(cx.snap).signed_in(), |f| f.signed_in_vrchat);
        let now_s = orbiters_ui::anim::time(&ctx);
        let mut keep_open = true;
        let friends = launcher::world::friends_in(launcher, &self.world_id);

        let full = ui.max_rect();
        let from = orbiters_ui::blur::next_shape(ui);
        let mut outer = ui.new_child(UiBuilder::new().max_rect(full).id_salt(("desktop-world-detail", &self.world_id)));
        let scrolled = egui::ScrollArea::vertical()
            .id_salt(("desktop-world-detail-scroll", &self.world_id))
            .auto_shrink([false, false])
            .scroll_bar_rect(super::below_bar(&outer, cx))
            .show(&mut outer, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin { left: 32, right: 32, top: 0, bottom: 48 }).show(ui, |ui| {
                    ui.add_space(cx.top + 10.0);
                    // Top back bar.
                    ui.horizontal(|ui| {
                        if Button::new(tr("Back")).icon(icons::ARROW_LEFT).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                            keep_open = false;
                        }
                    });
                    ui.add_space(12.0);

                    // The cards side by side as the window has room for, one column when narrow (same single scroll).
                    let mut cols = Columns::new(ui, Id::unique(("desktop-world-cards", &self.world_id)), CARD_MIN, 3);
                    let mut place = |ui: &mut Ui, key: &str, draw: &mut dyn FnMut(&mut Ui, f32)| {
                        let slot = cols.next(Id::unique(key));
                        let mut part = cols.part(ui, &slot);
                        draw(&mut part, slot.width);
                        cols.drew(&slot, part.min_rect().height());
                    };

                    // Hero squircle card (thumbnail + metadata + actions).
                    place(ui, "hero", &mut |ui, w| {
                        card(ui, w, |ui| {
                            let inner_w = ui.available_width();
                            if inner_w >= 640.0 {
                                let thumb_w = (inner_w * 0.42).clamp(240.0, 440.0);
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    paint_cover(ui, vec2(thumb_w, thumb_w * 9.0 / 16.0), cover.as_ref(), previews);
                                    ui.add_space(20.0);
                                    let right_w = (inner_w - thumb_w - 20.0).max(200.0);
                                    ui.vertical(|ui| {
                                        ui.set_width(right_w);
                                        self.draw_hero_meta(ui, cx, &title, author.as_deref(), capacity, visits, favorites, &wf, signed_in_orbiters, now_s);
                                    });
                                });
                            } else {
                                paint_cover(ui, vec2(inner_w, inner_w * 9.0 / 16.0), cover.as_ref(), previews);
                                ui.add_space(16.0);
                                self.draw_hero_meta(ui, cx, &title, author.as_deref(), capacity, visits, favorites, &wf, signed_in_orbiters, now_s);
                            }
                        });
                    });

                    // The friends who are there now, and the ways to them.
                    if !friends.is_empty() {
                        place(ui, "friends", &mut |ui, w| {
                            if self.draw_friends_card(ui, cx, launcher, w, &friends) {
                                keep_open = false;
                            }
                        });
                    }

                    // Description card.
                    place(ui, "about", &mut |ui, w| {
                        card(ui, w, |ui| {
                            section_heading(ui, icons::INFO, tr("About this world"));
                            ui.add_space(8.0);
                            let body_text = match description.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                                Some(d) => d.to_string(),
                                None if info.is_none() || self.vrc_world_job.running() => tr("Loading world details…").to_string(),
                                None => tr("No description for this world.").to_string(),
                            };
                            let galley = ui.painter().layout_job(Txt::new(body_text, 13.5).line_height(20.0).color(theme::fg_2()).job(ui.available_width().min(TEXT_MAX)));
                            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                            ui.painter().galley(rect.min, galley, theme::fg_2());
                        });
                    });

                    // Instances & Create instance card (obeying AGENTS.md Rule 1 & Rule 2).
                    if self.instances_open {
                        place(ui, "instances", &mut |ui, w| self.draw_instances_card(ui, &ctx, cx, w, signed_in_vrchat, &friends));
                    }

                    // Labels & Comments card.
                    place(ui, "feedback", &mut |ui, w| self.draw_feedback_card(ui, cx, w, &wf, signed_in_orbiters));
                    cols.finish(ui);
                });
            })
            .state
            .offset()
            .y;
        super::under_top(ui, cx, "world-detail", from, full.top() + cx.top + 8.0, scrolled);
        launcher::person_over(ui, cx, launcher, full);

        keep_open
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_hero_meta(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        title: &str,
        author: Option<&str>,
        capacity: Option<u32>,
        visits: Option<u64>,
        favorites: Option<u64>,
        wf: &WorldFeedback,
        signed_in_orbiters: bool,
        now_s: f64,
    ) {
        let w = ui.available_width();
        // Title + Copy name button.
        ui.horizontal(|ui| {
            let mut job = Txt::new(title, 22.0).weight(weight::SEMIBOLD).line_height(28.0).color(theme::fg()).job((w - 80.0).max(120.0));
            job.wrap.max_rows = 2;
            let galley = ui.painter().layout_job(job);
            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(rect.min, galley, theme::fg());
            ui.add_space(6.0);
            let copied = self.copied_name_at.is_some_and(|at| now_s - at < 2.0);
            let icon = if copied { icons::CHECK } else { icons::COPY };
            let tip = if copied { tr("Copied") } else { tr("Copy world name") };
            if IconButton::new(icon, tip).show(ui).clicked() {
                ui.ctx().copy_text(title.to_string());
                self.copied_name_at = Some(now_s);
            }
            // Pinned in Where, on Home, from here too: a world never visited is in none of Where's cards (batch 1260).
            if orbiters_core::vrchat_log::is_world_id(&self.world_id) {
                let pinned = cx.snap.settings.home.world_pinned(&self.world_id);
                let (icon, tip) = if pinned { (icons::PUSH_PIN_SLASH, tr("Unpin from Where, on Home")) } else { (icons::PUSH_PIN, tr("Pin in Where, on Home")) };
                if IconButton::new(icon, tip).id_salt("world-pin").show(ui).clicked() {
                    launcher::destinations::pin_world(ui.ctx(), cx, &self.world_id, title, !pinned, true);
                }
            }
        });
        if let Some(by) = author.filter(|s| !s.trim().is_empty()) {
            ui.add_space(3.0);
            let line = tr!("by {author}", author = by);
            let galley = ui.painter().layout_job(Txt::new(line, 13.5).color(theme::fg_2()).job(w));
            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(rect.min, galley, theme::fg_2());
        }

        // Metadata chips (Capacity, Visits, Favorites).
        let mut chips: Vec<(&str, String)> = Vec::new();
        if let Some(cap) = capacity {
            chips.push((icons::USERS, tr!("Capacity {count}", count = cap)));
        }
        if let Some(v) = visits {
            chips.push((icons::EYE, fill(&tr_n("{total} visit", "{total} visits", v), &[("total", &compact_count(v))])));
        }
        if let Some(fav) = favorites {
            chips.push((icons::HEART, compact_count(fav)));
        }
        if !chips.is_empty() {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                for (glyph, label) in chips {
                    stat_pill(ui, glyph, &label);
                }
            });
        }

        ui.add_space(14.0);
        // Action buttons (wrap cleanly so 20-35% longer French labels never clip).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let join_label = if self.instances_open { tr("Instances") } else { tr("Join") };
            if Button::new(join_label).icon(icons::SIGN_IN).variant(Variant::Primary).size(Size::Sm).show(ui).clicked() {
                self.instances_open = true;
                let scope = Scope::of(cx.snap);
                if scope.signed_in() && self.instances.is_none() && !self.instances_loading {
                    let ctx = ui.ctx().clone();
                    self.load_instances(&ctx, cx.ctl, scope);
                }
            }
            if Button::new(tr("Web page")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                if let Some(url) = world_web_url(&self.world_id) {
                    let _ = crate::controller::open_url(&url);
                }
            }
            let like_label = if wf.likes > 0 { format!("{} ({})", tr("Like"), wf.likes) } else { tr("Like").to_string() };
            let like_variant = if wf.liked { Variant::Primary } else { Variant::Secondary };
            if Button::new(&like_label).icon(icons::HEART).variant(like_variant).size(Size::Sm).show(ui).clicked() {
                if signed_in_orbiters {
                    self.send_feedback(cx, FeedbackAsk::Like { world: world_key(&self.world_id), on: !wf.liked });
                } else {
                    cx.toasts.push(ui.ctx(), toast::Kind::Info, tr("Sign in to Orbiters to like, label or comment."));
                }
            }
            let comment_label = if wf.comment_count > 0 {
                format!("{} ({})", tr("Comment"), wf.comment_count)
            } else {
                tr("Comment").to_string()
            };
            if Button::new(&comment_label).icon(icons::CHAT_CIRCLE).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                self.comment_open = !self.comment_open;
            }
            let label_variant = if self.labels_open { Variant::Primary } else { Variant::Secondary };
            if Button::new(tr("Label it")).icon(icons::TAG).variant(label_variant).size(Size::Sm).show(ui).clicked() {
                self.labels_open = !self.labels_open;
            }
        });
    }

    fn draw_instances_card(&mut self, ui: &mut Ui, ctx: &egui::Context, cx: &mut Cx, width: f32, signed_in_vrchat: bool, friends: &[(Place, Vec<Friend>)]) {
        let scope = Scope::of(cx.snap);
        card(ui, width, |ui| {
            ui.horizontal(|ui| {
                section_heading(ui, icons::SIGN_IN, tr("Join or create an instance"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if signed_in_vrchat && !self.instances_loading {
                        if IconButton::new(icons::ARROW_CLOCKWISE, tr("Refresh")).show(ui).clicked() {
                            self.load_instances(ctx, cx.ctl, scope.clone());
                        }
                    }
                });
            });
            ui.add_space(10.0);

            // Travel / invite confirmation banner (Rule 2: includes "Send it again" for invites).
            if let Some(gone) = self.gone.clone() {
                let (head, detail) = went_words(&gone);
                banner_card(ui, gone.arrived, |ui| {
                    let g = ui.painter().layout_job(Txt::new(head, 14.0).weight(weight::SEMIBOLD).color(theme::fg()).job(ui.available_width()));
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, theme::fg());
                    ui.add_space(3.0);
                    let g = ui.painter().layout_job(Txt::new(&detail, 12.5).color(theme::fg_2()).job(ui.available_width()));
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, theme::fg_2());
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        if matches!(gone.how, Went::Invited(_)) && !gone.arrived {
                            if Button::new(tr("Send it again")).icon(icons::PAPER_PLANE_TILT).variant(Variant::Secondary).size(Size::Sm).enabled(self.busy.is_none()).show(ui).clicked() {
                                self.start_go(ctx, cx.ctl, scope.clone(), GoTarget::Invite(gone.instance.clone()));
                            }
                        } else if matches!(gone.how, Went::Direct) && !gone.arrived {
                            if Button::new(tr("Send an invite instead")).icon(icons::PAPER_PLANE_TILT).variant(Variant::Secondary).size(Size::Sm).enabled(self.busy.is_none()).show(ui).clicked() {
                                self.start_go(ctx, cx.ctl, scope.clone(), GoTarget::Invite(gone.instance.clone()));
                            }
                        }
                        if Button::new(tr("Done")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                            self.gone = None;
                        }
                    });
                });
                ui.add_space(10.0);
            }

            if let Some(err) = self.instances_error.as_deref() {
                let g = ui.painter().layout_job(Txt::new(err, 12.5).color(theme::DANGER).job(ui.available_width()));
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, theme::DANGER);
                ui.add_space(8.0);
            }

            if !signed_in_vrchat {
                let msg = tr("Sign in to VRChat in Settings to browse instances or create a private one.");
                let g = ui.painter().layout_job(Txt::new(msg, 13.0).color(theme::fg_2()).job(ui.available_width()));
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, theme::fg_2());
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    if Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Primary).size(Size::Sm).show(ui).clicked() {
                        cx.go = Some(Go::VrchatAccount);
                    }
                    // Rule 1: not signed in and VRChat not running: start VRChat in a Public instance, clearly said on the button.
                    if !cx.snap.vrchat.running && orbiters_core::vrchat_log::is_world_id(&self.world_id) {
                        if Button::new(tr("Start VRChat (Public instance)")).icon(icons::PLAY).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                            let link = format!("vrchat://launch?ref=orbiters.cc&id={}", self.world_id);
                            let _ = crate::overlay::worlds::finder::open_launch(&link);
                        }
                    }
                });
                return;
            }

            // Create a new instance bar.
            let create_title = Txt::new(orbiters_ui::retro::caps(tr("New instance")), 13.0).weight(weight::SEMIBOLD).color(theme::fg());
            let g = ui.painter().layout_job(create_title.job(ui.available_width()));
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, theme::fg());
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for reg in REGIONS {
                    if choice_pill(ui, region_name(reg), self.region == reg) {
                        self.region = reg;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for kind in NEW_KINDS {
                    if choice_pill(ui, create_access_name(kind), self.create_access == kind) {
                        self.create_access = kind;
                    }
                }
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let busy = self.busy.is_some();
                let join_word = if self.busy == Some(Busy::Creating) {
                    tr("Creating…")
                } else if cx.snap.vrchat.running && self.create_access != CreateAccess::Public {
                    // Rule 2: non-public instance while in game goes via self-invite.
                    tr("Create & invite me")
                } else {
                    tr("Create & join")
                };
                if Button::new(join_word).icon(icons::PLUS).variant(Variant::Primary).size(Size::Sm).enabled(!busy).show(ui).clicked() {
                    self.start_go(ctx, cx.ctl, scope.clone(), GoTarget::New(self.create_access, self.region));
                }
                if !(cx.snap.vrchat.running && self.create_access != CreateAccess::Public) {
                    let inv_word = if self.busy == Some(Busy::CreatingInvite) { tr("Sending…") } else { tr("Create & invite me") };
                    if Button::new(inv_word).icon(icons::PAPER_PLANE_TILT).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).show(ui).clicked() {
                        self.start_go(ctx, cx.ctl, scope.clone(), GoTarget::NewInvite(self.create_access, self.region));
                    }
                }
            });

            ui.add_space(14.0);
            widgets::separator(ui);
            ui.add_space(10.0);

            // Live instances list (part of the single page scroll — no nested ScrollArea).
            let open_title = Txt::new(orbiters_ui::retro::caps(tr("Open instances")), 13.0).weight(weight::SEMIBOLD).color(theme::fg());
            let g = ui.painter().layout_job(open_title.job(ui.available_width()));
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, theme::fg());
            ui.add_space(6.0);

            if self.instances_loading {
                let g = ui.painter().layout_job(Txt::new(tr("Loading instances…"), 13.0).color(theme::fg_3()).job(ui.available_width()));
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, theme::fg_3());
            } else if let Some(mut list) = self.instances.clone() {
                // (Those with friends in them are on their own card.)
                let all = list.items.len();
                list.items.retain(|i| !friends.iter().any(|(p, _)| same_instance(&p.instance_id, &i.id) || same_instance(&i.id, &p.instance_id)));
                if list.items.is_empty() && all > 0 {
                    let g = ui.painter().layout_job(Txt::new(tr("No other open instances right now."), 13.0).color(theme::fg_3()).job(ui.available_width()));
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, theme::fg_3());
                } else if list.items.is_empty() {
                    let g = ui.painter().layout_job(Txt::new(tr("No open instances right now. Create a new one above."), 13.0).color(theme::fg_3()).job(ui.available_width()));
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, theme::fg_3());
                } else {
                    let busy = self.busy.is_some();
                    for (idx, inst) in list.items.iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(6.0);
                        }
                        let row_w = ui.available_width();
                        let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 46.0), Sense::hover());
                        widgets::frame(ui.painter(), row_rect, 12.0, theme::white(0.035));
                        let mut ru = ui.new_child(UiBuilder::new().max_rect(row_rect.shrink2(vec2(12.0, 6.0))).id_salt(("world-inst", idx, &inst.id)));
                        ru.horizontal_centered(|ui| {
                            let label = crate::overlay::worlds::panel::go::instance_line(inst);
                            let g = ui.painter().layout_job(Txt::new(label, 13.0).color(theme::fg()).job((row_w - 220.0).max(120.0)));
                            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(r.min, g, theme::fg());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                                if Button::new(tr("Join")).icon(icons::SIGN_IN).variant(Variant::Primary).size(Size::Sm).enabled(!busy).id_salt(("inst-join", idx)).show(ui).clicked() {
                                    self.start_go(ctx, cx.ctl, scope.clone(), GoTarget::Listed(inst.clone()));
                                }
                                if Button::new(tr("Invite me")).icon(icons::PAPER_PLANE_TILT).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt(("inst-inv", idx)).show(ui).clicked() {
                                    self.start_go(ctx, cx.ctl, scope.clone(), GoTarget::Invite(inst.clone()));
                                }
                            });
                        });
                    }
                    if !list.remaining.is_empty() {
                        ui.add_space(8.0);
                        let more_label = if self.more_loading { tr("Loading…") } else { tr("Show more instances") };
                        if Button::new(more_label).variant(Variant::Ghost).size(Size::Sm).enabled(!self.more_loading).show(ui).clicked() {
                            self.load_more_instances(ctx, cx.ctl, scope.clone());
                        }
                    }
                }
            } else if Button::new(tr("Load instances")).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                self.load_instances(ctx, cx.ctl, scope);
            }
        });
    }

    /// The instances with friends in them (batch 1260), joined as from their profiles. Returns whether one was chosen in Where.
    fn draw_friends_card(&self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, width: f32, friends: &[(Place, Vec<Friend>)]) -> bool {
        let mut chosen = false;
        card(ui, width, |ui| {
            section_heading(ui, icons::USERS_THREE, tr("Friends in this world"));
            ui.add_space(10.0);
            for (i, (place, who)) in friends.iter().enumerate() {
                if i > 0 {
                    ui.add_space(8.0);
                }
                let listed = self.instances.as_ref().and_then(|l| l.items.iter().find(|x| same_instance(&x.id, &place.instance_id) || same_instance(&place.instance_id, &x.id)));
                chosen |= launcher::world::instance(ui, cx, launcher, place, who, listed.map(|x| x.occupants));
            }
        });
        chosen
    }

    fn draw_feedback_card(&mut self, ui: &mut Ui, cx: &mut Cx, width: f32, wf: &WorldFeedback, signed_in_orbiters: bool) {
        card(ui, width, |ui| {
            section_heading(ui, icons::TAG, tr("Labels and comments"));
            ui.add_space(10.0);

            // Labels (either active labels summary or full toggleable label picker).
            let active_labels: Vec<_> = wf.labels.iter().filter(|l| l.count > 0 || l.mine).collect();
            if self.labels_open {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for def in contract::labels() {
                        let existing = wf.label(&def.id);
                        let mine = existing.is_some_and(|l| l.mine);
                        let count = existing.map_or(0, |l| l.count);
                        let name = orbiters_n4n0_core::menu::strings::world_label(&def.id);
                        let text = if count > 0 { format!("{name} · {count}") } else { name.to_string() };
                        if choice_pill(ui, &text, mine) {
                            if !signed_in_orbiters {
                                cx.toasts.push(ui.ctx(), toast::Kind::Info, tr("Sign in to Orbiters to like, label or comment."));
                            } else if !mine && def.justify.is_some() {
                                self.reason_for = Some(def.id.clone());
                                self.reason_draft = wf.justification.clone().unwrap_or_default();
                            } else {
                                self.reason_for = None;
                                self.send_feedback(cx, FeedbackAsk::Label { world: world_key(&self.world_id), label: def.id.clone(), on: !mine, text: None });
                            }
                        }
                    }
                });
                if let Some(label_id) = self.reason_for.clone() {
                    if let Some(def) = contract::label(&label_id) {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.reason_draft)
                                    .desired_width((ui.available_width() - 120.0).max(160.0))
                                    .hint_text(tr("Why this label applies…")),
                            );
                            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                            if Button::new(tr("Save")).variant(Variant::Primary).size(Size::Sm).show(ui).clicked() || enter {
                                match contract::justification(def, &self.reason_draft) {
                                    Ok(text) => {
                                        self.send_feedback(cx, FeedbackAsk::Label { world: world_key(&self.world_id), label: label_id, on: true, text: Some(text) });
                                        self.reason_for = None;
                                        self.reason_draft.clear();
                                    }
                                    Err(refusal) => cx.toasts.push(ui.ctx(), toast::Kind::Warning, refusal.text()),
                                }
                            }
                        });
                    }
                }
            } else if !active_labels.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for l in active_labels {
                        let name = orbiters_n4n0_core::menu::strings::world_label(&l.id);
                        let text = format!("{name} · {}", l.count);
                        if choice_pill(ui, &text, l.mine) {
                            self.labels_open = true;
                        }
                    }
                });
            } else {
                let g = ui.painter().layout_job(Txt::new(tr("No labels yet. The ones people give this world show up here."), 12.5).color(theme::fg_3()).job(ui.available_width()));
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, theme::fg_3());
            }

            ui.add_space(12.0);
            widgets::separator(ui);
            ui.add_space(10.0);

            // Comment composer (when opened or when signed in).
            if !signed_in_orbiters {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    let g = ui.painter().layout_job(Txt::new(tr("Sign in to Orbiters to like, label or comment."), 12.5).color(theme::fg_3()).job((ui.available_width() - 120.0).max(160.0)));
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, theme::fg_3());
                    if Button::new(tr("Sign in")).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                        cx.ctl.sign_in();
                    }
                });
                ui.add_space(8.0);
            } else if self.comment_open || wf.comments.is_empty() {
                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 110.0).max(180.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.comment_draft)
                            .desired_width(input_w)
                            .hint_text(tr("Write a comment…")),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let can_post = !self.comment_draft.trim().is_empty();
                    if Button::new(tr("Post")).variant(Variant::Primary).size(Size::Sm).enabled(can_post).show(ui).clicked() || (enter && can_post) {
                        match contract::comment(&self.comment_draft) {
                            Ok(text) => {
                                self.send_feedback(cx, FeedbackAsk::Comment { world: world_key(&self.world_id), text });
                                self.comment_draft.clear();
                            }
                            Err(refusal) => cx.toasts.push(ui.ctx(), toast::Kind::Warning, refusal.text()),
                        }
                    }
                });
                ui.add_space(10.0);
            }

            if wf.comments.is_empty() {
                let g = ui.painter().layout_job(Txt::new(tr("No comments yet. What people write about this world shows up here."), 12.5).color(theme::fg_3()).job(ui.available_width()));
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, theme::fg_3());
            } else {
                let now_u = unix_now();
                for (i, comment) in wf.comments.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(8.0);
                    }
                    let cw = ui.available_width();
                    let back = ui.painter().add(egui::Shape::Noop);
                    let row = egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width((cw - 24.0).max(120.0));
                            ui.horizontal(|ui| {
                                let by = if comment.mine { tr("You") } else { comment.by.as_str() };
                                let when = crate::pages::ago(ui.ctx(), comment.at, now_u);
                                let head = format!("{by} · {when}");
                                let g = ui.painter().layout_job(Txt::new(head, 12.0).weight(weight::MEDIUM).color(theme::fg_3()).job((ui.available_width() - 80.0).max(100.0)));
                                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                                ui.painter().galley(r.min, g, theme::fg_3());
                                if comment.mine && comment.id != 0 {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if Button::new(tr("Delete")).variant(Variant::Ghost).size(Size::Sm).id_salt(("del-comment", comment.id)).show(ui).clicked() {
                                            self.send_feedback(cx, FeedbackAsk::Uncomment { world: world_key(&self.world_id), comment: comment.id });
                                        }
                                    });
                                }
                            });
                            ui.add_space(4.0);
                            let g = ui.painter().layout_job(Txt::new(&comment.text, 13.5).line_height(19.0).color(theme::fg()).job(ui.available_width().min(TEXT_MAX)));
                            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(r.min, g, theme::fg());
                        })
                        .response
                        .rect;
                    widgets::frame_at(ui.painter(), back, row, 12.0, theme::white(0.03));
                }
            }
        });
    }

    fn resolved_meta(&self, info: Option<&Info>) -> (String, Option<String>, Option<String>, Option<u32>, Option<u64>, Option<u64>, usize, Option<String>) {
        if let Some(Info::Listed(page)) = info {
            let w = &page.world;
            let title = if w.name.trim().is_empty() { self.fallback_name.clone() } else { w.name.clone() };
            let url = w.image_url.clone().or_else(|| w.thumbnail_url.clone());
            return (title, w.author_name.clone(), w.description.clone(), w.capacity, w.visits, w.favorites, page.previews, url);
        }
        if let Some(w) = &self.vrc_world {
            let title = if w.name.trim().is_empty() { self.fallback_name.clone() } else { w.name.clone() };
            let url = if !w.image_url.is_empty() { Some(w.image_url.clone()) } else if !w.thumbnail_image_url.is_empty() { Some(w.thumbnail_image_url.clone()) } else { None };
            return (title, (!w.author_name.is_empty()).then(|| w.author_name.clone()), (!w.description.is_empty()).then(|| w.description.clone()), w.capacity, w.visits, w.favorites, 0, url);
        }
        let title = if self.fallback_name.trim().is_empty() { self.world_id.clone() } else { self.fallback_name.clone() };
        (title, None, None, None, None, None, 0, None)
    }
}

enum GoTarget {
    Listed(WorldInstance),
    New(CreateAccess, InstanceRegion),
    Invite(WorldInstance),
    NewInvite(CreateAccess, InstanceRegion),
}

fn world_key(world_id: &str) -> String {
    world_id.to_ascii_lowercase()
}

fn world_web_url(world_id: &str) -> Option<String> {
    orbiters_core::vrchat_log::is_world_id(world_id).then(|| format!("https://vrchat.com/home/world/{world_id}"))
}

fn current_region(snap: &Snapshot) -> Option<InstanceRegion> {
    let inst = snap.vrchat.world.instance.as_deref()?;
    let reg = inst.split("~region(").nth(1)?.split(')').next()?;
    crate::overlay::worlds::panel::go::region_of(reg)
}

fn region_name(r: InstanceRegion) -> &'static str {
    crate::overlay::worlds::panel::go::region_name(r)
}

fn create_access_name(a: CreateAccess) -> &'static str {
    match a {
        CreateAccess::Public => tr("Public"),
        CreateAccess::FriendsPlus => tr("Friends+"),
        CreateAccess::Friends => tr("Friends"),
        CreateAccess::InvitePlus => tr("Invite+"),
        CreateAccess::Invite => orbiters_i18n::tr_ctx("instance", "Invite"),
    }
}

fn went_words(gone: &GoneTo) -> (&'static str, String) {
    let g = crate::overlay::worlds::panel::go::GoneTo { instance: gone.instance.clone(), how: gone.how, arrived: gone.arrived };
    crate::overlay::worlds::panel::go::went_words(&g)
}

fn list_changed(e: &WorldError) -> bool {
    matches!(e, WorldError::NotListed | WorldError::Full | WorldError::Closed | WorldError::NotJoinable)
}

fn same_instance(logged: &str, named: &str) -> bool {
    logged == named || logged.strip_prefix(named).is_some_and(|rest| rest.starts_with("~nonce("))
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn card(ui: &mut Ui, width: f32, body: impl FnOnce(&mut Ui)) {
    let back = ui.painter().add(egui::Shape::Noop);
    let rect = egui::Frame::NONE
        .inner_margin(egui::Margin::same(20))
        .show(ui, |ui| {
            ui.set_width((width - 40.0).max(200.0));
            body(ui);
        })
        .response
        .rect;
    widgets::frame_at(ui.painter(), back, rect, theme::CARD_RADIUS, theme::surface());
}

fn banner_card(ui: &mut Ui, ok: bool, body: impl FnOnce(&mut Ui)) {
    let accent = if ok { theme::OK } else { theme::accent() };
    let back = ui.painter().add(egui::Shape::Noop);
    let rect = egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 28.0).max(160.0));
            body(ui);
        })
        .response
        .rect;
    widgets::frame_at(ui.painter(), back, rect, 14.0, theme::alpha(accent, 0.12));
    paint::stroke_squircle(ui.painter(), rect.shrink(0.5), theme::squircle(14.0), Stroke::new(1.0, theme::alpha(accent, 0.45)));
}

fn section_heading(ui: &mut Ui, glyph: &str, title: &str) {
    ui.horizontal(|ui| {
        let (icon_r, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
        widgets::icon(ui.painter(), icon_r.center(), glyph, 16.0, theme::accent());
        ui.add_space(6.0);
        let g = ui.painter().layout_job(Txt::new(orbiters_ui::retro::caps(title), 15.0).weight(weight::SEMIBOLD).color(theme::fg()).job(ui.available_width()));
        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(r.min, g, theme::fg());
    });
}

fn paint_cover(ui: &mut Ui, size: egui::Vec2, tex: Option<&egui::TextureHandle>, previews: usize) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    match tex {
        Some(t) => {
            paint::squircle_texture(p, rect, [theme::squircle(14.0); 4], t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            paint::fill_squircle(p, rect, theme::squircle(14.0), theme::surface_soft());
            widgets::icon(p, rect.center(), icons::GLOBE, 36.0, theme::fg_4());
        }
    }
    if previews > 0 {
        let badge_text = tr("3D capture");
        let txt = Txt::new(badge_text, 11.5).weight(weight::SEMIBOLD).color(theme::ink_950());
        let tw = widgets::text_size(ui, &txt).x;
        let badge = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(tw + 28.0, 24.0));
        p.rect_filled(badge, theme::radius(12.0), theme::OK);
        widgets::icon(p, pos2(badge.left() + 13.0, badge.center().y), icons::CUBE, 13.0, theme::ink_950());
        widgets::text(p, pos2(badge.left() + 22.0, badge.center().y), Align2::LEFT_CENTER, &txt);
    }
}

fn stat_pill(ui: &mut Ui, glyph: &str, label: &str) {
    let txt = Txt::new(label, 12.0).weight(weight::MEDIUM).color(theme::fg_2());
    let tw = widgets::text_size(ui, &txt).x;
    let (rect, _) = ui.allocate_exact_size(vec2(tw + 32.0, 26.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, theme::radius(13.0), theme::white(0.06));
    widgets::icon(p, pos2(rect.left() + 13.0, rect.center().y), glyph, 13.0, theme::fg_3());
    widgets::text(p, pos2(rect.left() + 24.0, rect.center().y), Align2::LEFT_CENTER, &txt);
}

fn choice_pill(ui: &mut Ui, label: &str, active: bool) -> bool {
    let txt = Txt::new(label, 12.5).weight(weight::MEDIUM).color(if active { theme::ink_950() } else { theme::fg_2() });
    let tw = widgets::text_size(ui, &txt).x;
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + 24.0, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let fill = if active {
        theme::accent()
    } else if resp.hovered() {
        theme::white(0.11)
    } else {
        theme::white(0.05)
    };
    p.rect_filled(rect, theme::radius(14.0), fill);
    if !active {
        p.rect_stroke(rect, theme::radius(14.0), Stroke::new(1.0, theme::white(0.10)), egui::StrokeKind::Inside);
    }
    widgets::text(p, rect.center(), Align2::CENTER_CENTER, &txt);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_world_detail_renders_fixture_and_closes_on_escape() {
        let ctx = egui::Context::default();
        let ctl: Ctl = std::sync::Arc::new(crate::screenshot::Still);
        let snap = Snapshot::new(Default::default());
        let mut toasts = toast::Toasts::default();
        let mut state = State::staged(
            &ctx,
            &ctl,
            Fixture {
                page: orbiters_core::maps::WorldPage {
                    world: orbiters_core::maps::World {
                        world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
                        name: "PokoPoko Farm".into(),
                        author_name: Some("Satania".into()),
                        description: Some("A relaxing farm world.".into()),
                        capacity: Some(32),
                        visits: Some(125_000),
                        favorites: Some(8_400),
                        ..Default::default()
                    },
                    previews: 2,
                    ..Default::default()
                },
                feedback: WorldFeedback {
                    world: "wrld_00000000-0000-4000-8000-000000000001".into(),
                    likes: 42,
                    liked: false,
                    comment_count: 1,
                    comments: vec![CommentRow { id: 1, by: "Kana".into(), text: "Great sunset view.".into(), at: 1_790_000_000, mine: false }],
                    ..Default::default()
                },
                signed_in_orbiters: true,
                signed_in_vrchat: true,
                instances: Some(WorldInstances { items: Vec::new(), unavailable: 0, remaining: Vec::new() }),
                gone: None,
            },
        );
        let mut launcher = launcher::State::default();
        let mut open = true;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            open = state.show(ui, &mut cx, &mut launcher);
        });
        out.textures_delta.clear();
        assert!(open, "stays open until Back or Escape");
        let esc = egui::RawInput {
            events: vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(esc, |ui| {
            let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            open = state.show(ui, &mut cx, &mut launcher);
        });
        out.textures_delta.clear();
        assert!(!open, "Escape closes back to originating page");
    }
}
