//! Create event (batch 1214, items 18-19): the website's Create event form (`/community?tab=events`) in the window, from a
//! group's page (that group chosen) and from Events. Its fields, defaults, checks and request are the website's
//! ([`orbiters_core::event_form`]); it is sent as the member on show, as on the website, and the server decides again.
//!
//! [`Access`] reads which communities the member may create events for (`/community-events/communities`): the button
//! shows only where the website's would be on (a Discord server and a VRChat group to send to; on a group's page, that
//! group among them). [`Creator`] is the form, a dialog grown out of the button: the essentials (name, when, where, the
//! program with its worlds, who can join, the descriptions), then "More options" (Auto Invites, the Discord announcement,
//! VRChat's instance and calendar). Save draft keeps it private on Orbiters; Publish asks first, saying what is posted
//! where, as the website does. What the website alone offers (a time or world vote, movies, covers, staff, prizes, the
//! gallery) is one press away once saved: the draft opens there, in its editor.

use super::{Cx, Job};
use crate::worlds::{Picture, Pictures};
use egui::{pos2, vec2, Align2, Color32, Id, Order, Rect, Sense, Ui};
use orbiters_core::account::{Api, Server};
use orbiters_core::event_form::{self as ef, Channels, Communities, Field, Form, Saved, Section, Worlds};
use orbiters_i18n::{mark, tr, tr_n};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Tone, Variant};
use orbiters_ui::{feedback, icons, popup};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use time::{Date, OffsetDateTime, Time};

/// The communities are read again after this long (seconds) while a page that offers the button shows.
const READ_AGAIN: f64 = 300.0;

/// Which communities the member on show may create events for, read once per member and environment.
#[derive(Default)]
pub struct Access {
    job: Job<(String, anyhow::Result<Communities>)>,
    value: Option<(String, Communities)>,
    asked: Option<(String, f64)>,
    /// Screenshots: these communities, nothing asked.
    staged: bool,
}

impl Access {
    /// Asks when the member changed or it was read long ago; takes what came.
    pub fn see(&mut self, ctx: &egui::Context, server: Server) {
        if let Some((key, result)) = self.job.take() {
            match result {
                Ok(c) => self.value = Some((key, c)),
                // Not read (signed out, offline, an older server): no button, asked again later.
                Err(_) => self.value = None,
            }
        }
        if self.staged {
            return;
        }
        let Some(member) = crate::member::reading(server) else {
            self.value = None;
            return;
        };
        let key = member.key();
        let now = ctx.input(|i| i.time);
        let fresh = self.asked.as_ref().is_some_and(|(k, at)| *k == key && now - at < READ_AGAIN);
        if self.value.as_ref().is_some_and(|(k, _)| *k != key) {
            self.value = None;
        }
        if fresh || self.job.running() {
            return;
        }
        self.asked = Some((key.clone(), now));
        self.job = Job::spawn(ctx, move || {
            let (api, token) = member.api();
            (key, api.event_communities(&token))
        });
    }

    /// The member's communities, once read (for the member on show).
    pub fn communities(&self) -> Option<&Communities> {
        self.value.as_ref().map(|(_, c)| c)
    }

    /// Whether the button shows: on Events, when the member can create any event; on a group's page (`group`), when that
    /// group is one they can create events for.
    pub fn offers(&self, group: Option<&str>) -> bool {
        self.communities().is_some_and(|c| match group {
            Some(g) => c.for_group(g).is_some(),
            None => c.can_create(),
        })
    }

    /// Screenshots: `communities` as read.
    pub fn stage(&mut self, communities: Communities) {
        self.staged = true;
        self.value = Some((String::new(), communities));
    }
}

/// Dialogs opened so far (each a new id: a new one never takes the last one's closing).
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// A time typed in a field: what was typed, and whether it reads as a time.
#[derive(Clone, Default)]
struct Typed {
    text: String,
    bad: bool,
}

/// What became of the form.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Saved as a draft (private on Orbiters).
    Draft(Saved),
    /// Published: Discord, the VRChat calendar and the group got it.
    Published(Saved),
}

/// The Create event form.
pub struct Creator {
    id: Id,
    origin: Rect,
    server: Server,
    communities: Communities,
    pub form: Form,
    initial: Form,
    request_id: String,
    touched: HashSet<Field>,
    attempted: bool,
    open: HashSet<Section>,
    custom_length: bool,
    times: HashMap<String, Typed>,
    minutes: String,
    /// The calendar open: for which time, under which rect, the month shown.
    calendar: Option<(String, Rect, i32, time::Month)>,
    /// World search per step (`main` or a step's id): what is typed, the results shown, their page.
    search: HashMap<String, String>,
    found: HashMap<String, (String, u32, Worlds)>,
    world_job: Job<(String, String, u32, anyhow::Result<Worlds>)>,
    world_error: HashMap<String, String>,
    /// Worlds seen, for their names and pictures once chosen.
    worlds: HashMap<String, ef::World>,
    pictures: Option<Pictures>,
    /// The live preview: which platform, how tall it was last drawn (it stays in view while the form scrolls), and
    /// on a narrow window whether it is shown instead of the form (the website's Details / Preview).
    platform: super::event_preview::Platform,
    preview_h: f32,
    previewing: bool,
    channels: Option<(String, Channels)>,
    channels_job: Job<(String, anyhow::Result<Channels>)>,
    channels_error: Option<String>,
    save_job: Job<(bool, anyhow::Result<Saved>, Option<anyhow::Error>)>,
    pub error: Option<String>,
    confirm: bool,
    discarding: bool,
    /// The body scrolls to the first problem shown (or to what the server said) at the next frame.
    jump: bool,
    pub outcome: Option<Outcome>,
    /// Screenshots: nothing is asked or sent.
    staged: bool,
}

impl Creator {
    /// The form for a new event, grown out of `origin`; `group` (a VRChat group's id) chosen.
    pub fn new(origin: Rect, server: Server, communities: Communities, group: Option<&str>) -> Self {
        let now = OffsetDateTime::now_utc();
        let form = Form::new(&communities, now, super::offset(), group);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let minutes = "15".to_string();
        Self {
            id: Id::unique(("event-create", serial)),
            origin,
            server,
            communities,
            initial: form.clone(),
            form,
            request_id: uuid::Uuid::new_v4().to_string(),
            touched: HashSet::new(),
            attempted: false,
            open: HashSet::new(),
            custom_length: false,
            times: HashMap::new(),
            minutes,
            calendar: None,
            search: HashMap::new(),
            found: HashMap::new(),
            world_job: Job::default(),
            world_error: HashMap::new(),
            worlds: HashMap::new(),
            pictures: None,
            platform: Default::default(),
            preview_h: 0.0,
            previewing: false,
            channels: None,
            channels_job: Job::default(),
            channels_error: None,
            save_job: Job::default(),
            error: None,
            confirm: false,
            discarding: false,
            jump: false,
            outcome: None,
            staged: false,
        }
    }

    /// Screenshots: nothing leaves; `worlds` as if found.
    pub fn stage(&mut self, worlds: Vec<ef::World>, channels: Option<Channels>) {
        self.staged = true;
        if let Some(c) = channels {
            self.channels = Some((self.form.str("discordCommunityId").to_string(), c));
        }
        for w in &worlds {
            self.worlds.insert(w.id.clone(), w.clone());
        }
        if !worlds.is_empty() {
            self.search.insert("main".into(), "club".into());
            self.found.insert("main".into(), ("club".into(), 0, Worlds { items: worlds, has_more: true }));
        }
    }

    /// Screenshots: as after Create was pressed with problems.
    pub fn stage_attempted(&mut self) {
        self.attempted = true;
    }

    /// Screenshots: a section of More options open.
    pub fn stage_open(&mut self, section: Section) {
        self.open.insert(section);
    }

    /// Screenshots: the live preview on VRChat's side.
    pub fn stage_vrchat_preview(&mut self) {
        self.platform = super::event_preview::Platform::Vrchat;
    }

    /// Screenshots: Publish pressed, its question asked.
    pub fn stage_confirm(&mut self) {
        self.confirm = true;
    }

    /// Screenshots: what the server answered.
    pub fn stage_outcome(&mut self, outcome: Option<Outcome>, error: Option<String>) {
        self.outcome = outcome;
        self.error = error;
    }

    fn busy(&self) -> bool {
        self.save_job.running()
    }

    fn dirty(&self) -> bool {
        self.outcome.is_none() && (self.form != self.initial)
    }

    fn community_name(&self, id: &str) -> Option<String> {
        self.communities.items.iter().find(|c| c.id == id).map(|c| c.name.clone())
    }

    fn api(&self) -> Option<(Api, String)> {
        if self.staged {
            return None;
        }
        crate::member::now(self.server).map(|m| m.api())
    }

    /// Draws the dialog; true once it closed back into its button.
    pub fn show(&mut self, ctx: &egui::Context, cx: &mut Cx) -> bool {
        self.poll(ctx);
        if self.pictures.is_none() {
            self.pictures = Some(Pictures::new(ctx));
        }
        let title = tr("Create event");
        let busy = self.busy();
        let mut acts: Vec<Act> = Vec::new();
        let response = Dialog::new(self.id, self.origin, title)
            .width(1120.0)
            .glyph(icons::CALENDAR_DOTS)
            .subtitle(tr("Private until you publish"))
            .footer(true)
            .busy(busy || self.dirty())
            .show(ctx, |ui, part| match part {
                Part::Body => self.body(ui, &mut acts),
                Part::Footer => self.footer(ui, &mut acts),
            });
        self.calendar_popover(ctx);
        for a in acts {
            self.act(ctx, cx, a);
        }
        // Closed with what was typed not saved: the website asks first (Discard your changes?); so does this.
        if response.closing && !response.closed && self.dirty() && !self.discarding && !busy {
            dialog::reopen(ctx, self.id);
            self.discarding = true;
        }
        response.closed
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some((key, query, page, result)) = self.world_job.take() {
            match result {
                Ok(w) => {
                    for item in &w.items {
                        self.worlds.insert(item.id.clone(), item.clone());
                    }
                    self.world_error.remove(&key);
                    self.found.insert(key, (query, page, w));
                }
                Err(e) => {
                    self.world_error.insert(key, said(&e, tr("Could not search worlds. Try again.")));
                }
            }
        }
        if let Some((community, result)) = self.channels_job.take() {
            match result {
                Ok(c) => {
                    self.channels = Some((community, c));
                    self.channels_error = None;
                }
                Err(e) => self.channels_error = Some(said(&e, tr("Could not load this server's channels."))),
            }
        }
        if let Some((publish, result, publish_error)) = self.save_job.take() {
            match (result, publish_error) {
                (Ok(saved), None) => {
                    self.error = None;
                    self.outcome = Some(if publish { Outcome::Published(saved) } else { Outcome::Draft(saved) });
                }
                (Ok(saved), Some(e)) => {
                    // Saved, not published: the draft is there, the publication is said as failed.
                    self.outcome = Some(Outcome::Draft(saved));
                    self.error = Some(said(&e, tr("Your draft was saved, but publication could not be confirmed. Retry to check its status.")));
                }
                (Err(e), _) => {
                    self.error = Some(said(&e, tr("Could not save this event.")));
                    self.jump = true;
                }
            }
            ctx.request_repaint();
        }
        // The channels of the Discord server chosen, once something needs them (as the website: the announcement or Auto Invites).
        let discord = self.form.str("discordCommunityId").to_string();
        let needed = self.form.announcement().is_some() || self.form.invites_on();
        if needed && !discord.is_empty() && self.channels.as_ref().is_none_or(|(c, _)| *c != discord) && !self.channels_job.running() && self.channels_error.is_none() {
            self.ask_channels(ctx, false);
        }
    }

    fn ask_channels(&mut self, ctx: &egui::Context, fresh: bool) {
        let discord = self.form.str("discordCommunityId").to_string();
        let Some((api, token)) = self.api() else { return };
        self.channels_error = None;
        self.channels_job = Job::spawn(ctx, move || {
            let r = api.event_channels(&token, &discord, fresh);
            (discord, r)
        });
    }

    fn act(&mut self, ctx: &egui::Context, cx: &mut Cx, act: Act) {
        match act {
            Act::Search(key, page) => {
                let query = self.search.get(&key).cloned().unwrap_or_default().trim().to_string();
                let community = self.form.str("vrchatCommunityId").to_string();
                if query.chars().count() < 2 || community.is_empty() || self.world_job.running() {
                    return;
                }
                let Some((api, token)) = self.api() else { return };
                self.world_error.remove(&key);
                self.world_job = Job::spawn(ctx, move || {
                    let r = api.event_worlds(&token, &community, &query, page);
                    (key, query, page, r)
                });
            }
            Act::RefreshChannels => self.ask_channels(ctx, true),
            Act::Save(publish) => {
                if self.busy() {
                    return;
                }
                self.error = None;
                if !self.problems().is_empty() {
                    self.attempted = true;
                    self.jump = true;
                    self.previewing = false;
                    self.confirm = false;
                    for (f, _) in self.problems() {
                        if let Some(s) = f.section() {
                            self.open.insert(s);
                        }
                    }
                    return;
                }
                if publish && !self.confirm {
                    self.confirm = true;
                    return;
                }
                self.confirm = false;
                let request = self.form.request(&self.request_id);
                // Saved once already (a draft whose publication failed): publish that one again.
                let saved = match &self.outcome {
                    Some(Outcome::Draft(s)) => Some(s.clone()),
                    _ => None,
                };
                let Some((api, token)) = self.api() else {
                    self.error = Some(tr("Sign in to Orbiters to create events.").into());
                    return;
                };
                self.save_job = Job::spawn(ctx, move || {
                    let saved = match saved {
                        Some(s) => Ok(s),
                        None => api.create_event(&token, &request),
                    };
                    match saved {
                        Ok(s) if publish => match api.publish_event(&token, &s.id, s.revision) {
                            Ok(p) => (true, Ok(Saved { id: s.id.clone(), status: p.status, revision: p.revision }), None),
                            Err(e) => (true, Ok(s), Some(e)),
                        },
                        other => (false, other, None),
                    }
                });
            }
            Act::Back => self.confirm = false,
            Act::Website(id) => {
                let r = crate::controller::open_url(&website_editor(self.server, &id));
                cx.run(ctx, r);
            }
            Act::Close => {
                self.discarding = true;
                dialog::close(ctx, self.id);
            }
            Act::KeepEditing => self.discarding = false,
        }
    }

    fn problems(&self) -> Vec<(Field, &'static str)> {
        let mut out = self.form.problems(OffsetDateTime::now_utc());
        // A time typed that reads as none is the website's "Choose when it starts / ends".
        for (key, field, message) in [("start", Field::Start, ef::say::CHOOSE_START), ("end", Field::End, ef::say::CHOOSE_END)] {
            if self.times.get(key).is_some_and(|t| t.bad) {
                out.retain(|(f, _)| *f != field);
                out.push((field, message));
            }
        }
        out
    }

    /// The problem shown at `field`: once it was left, or once Create was pressed.
    fn shown_problem(&self, problems: &[(Field, &'static str)], field: &Field) -> Option<&'static str> {
        if !self.attempted && !self.touched.contains(field) {
            return None;
        }
        problems.iter().find(|(f, _)| f == field).map(|(_, m)| *m)
    }

    // ---------------------------------------------------------------------------------------------------------------
    // The body.

    fn body(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        if let Some(outcome) = self.outcome.clone() {
            self.result(ui, &outcome, acts);
            return;
        }
        if self.confirm {
            let names = (
                self.community_name(self.form.str("discordCommunityId")).unwrap_or_else(|| tr("your Discord server").into()),
                self.community_name(self.form.str("vrchatCommunityId")).unwrap_or_else(|| tr("your VRChat group").into()),
            );
            let words = orbiters_i18n::fill(tr(self.form.publish_words()), &[("discord", &names.0), ("vrchat", &names.1)]);
            self.question(ui, tr("Publish this event?"), &words);
            return;
        }
        if self.discarding && self.dirty() {
            self.question(ui, tr("Discard your changes?"), tr("Nothing has been saved."));
            return;
        }
        if let Some(e) = self.error.clone() {
            let top = ui.cursor().min.y;
            feedback::banner(ui, self.id.with("error"), Tone::Danger, &e, false);
            if std::mem::take(&mut self.jump) {
                ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.min_rect().bottom()), Some(egui::Align::TOP));
            }
        }
        let problems = self.problems();
        let enabled = !self.busy();
        ui.add_enabled_ui(enabled, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 12.0);
            self.title_field(ui, &problems);
            // As the website: the form, and beside it the live preview, which stays in view while the form scrolls. A
            // narrow window shows one or the other (Details / Preview).
            let total = ui.available_width();
            let wide = total >= 880.0;
            if !wide {
                let options = [widgets::SegOption::new(false, tr("Details")), widgets::SegOption::new(true, tr("Preview"))];
                widgets::segmented(ui, "event-create-view", &mut self.previewing, &options, true);
                if self.previewing && !self.jump {
                    self.preview(ui);
                } else {
                    self.form_column(ui, &problems, acts);
                }
                return;
            }
            let (aside, gap) = (400.0, 28.0);
            let top = ui.cursor().min;
            let mut left = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(top, vec2(total - aside - gap, f32::INFINITY))).layout(egui::Layout::top_down(egui::Align::Min)));
            left.spacing_mut().item_spacing = vec2(0.0, 12.0);
            self.form_column(&mut left, &problems, acts);
            let bottom = left.min_rect().bottom();
            let y = top.y.max(ui.clip_rect().top() + 8.0).min((bottom - self.preview_h).max(top.y));
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(top.x + total - aside, y), vec2(aside, f32::INFINITY))).layout(egui::Layout::top_down(egui::Align::Min)));
            self.preview(&mut right);
            self.preview_h = right.min_rect().height();
            ui.allocate_rect(Rect::from_min_max(top, pos2(top.x + total, bottom.max(top.y + self.preview_h))), Sense::hover());
        });
        self.jump = false;
    }

    /// The form under its name: the essentials in one panel, then More options (the website's `event-panel`).
    fn form_column(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)], acts: &mut Vec<Act>) {
        egui::Frame::new().fill(theme::surface_soft()).corner_radius(theme::radius(24.0)).inner_margin(20.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 12.0);
            ui.set_width(ui.available_width());
            self.when(ui, problems);
            self.where_field(ui, problems);
            self.program(ui, problems, acts);
            self.audience(ui);
            self.descriptions(ui, problems);
        });
        ui.add_space(4.0);
        heading(ui, tr("More options"));
        self.auto_invites(ui, acts);
        self.announcement(ui, problems, acts);
        self.vrchat(ui, problems);
        caption(ui, tr("Covers, staff, prizes, the event gallery, polls and movies are set on the website: once saved, the draft opens there in one press."));
    }

    /// The live preview of what members will see ([`super::event_preview`]).
    fn preview(&mut self, ui: &mut Ui) {
        let vrchat = self.form.str("vrchatCommunityId").to_string();
        let discord = self.form.str("discordCommunityId").to_string();
        let channels = self.channels.as_ref().filter(|(c, _)| *c == discord).map(|(_, c)| c);
        let look = super::event_preview::Look {
            form: &self.form,
            group: self.communities.items.iter().find(|c| c.id == vrchat),
            channels,
            worlds: &self.worlds,
            now: OffsetDateTime::now_utc(),
            offset: super::offset(),
        };
        super::event_preview::panel(ui, &mut self.platform, &look, &mut self.pictures);
    }

    /// A problem under its field; the first one shown is scrolled to after Publish or Save draft found problems.
    fn fix_line(&mut self, ui: &mut Ui, text: &str) {
        let top = ui.cursor().min.y;
        error_line(ui, text);
        if std::mem::take(&mut self.jump) {
            ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), (top - 120.0)..=ui.min_rect().bottom()), Some(egui::Align::Center));
        }
    }

    /// The event in a few lines and a question about it (publish it, or lose what was entered), alone in the body.
    fn question(&mut self, ui: &mut Ui, title: &str, text: &str) {
        ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
        ui.add_space(4.0);
        notice(ui, title, text);
        let name = self.form.str("title").trim().to_string();
        if !name.is_empty() {
            heading(ui, &name);
        }
        let mut lines = vec![super::events::when(Some(&self.form.start), Some(&self.form.end))];
        let wheres: Vec<String> = ["discordCommunityId", "vrchatCommunityId"].iter().filter_map(|k| self.community_name(self.form.str(k))).collect();
        if !wheres.is_empty() {
            lines.push(wheres.join(" · "));
        }
        if let Some(w) = self.worlds.get(self.form.str("worldId")) {
            lines.push(w.name.clone());
        }
        for l in lines {
            wrapped(ui, &l, 13.0, theme::fg_2());
        }
    }

    fn footer(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let busy = self.busy();
        if let Some(outcome) = &self.outcome {
            if Button::new(tr("Close")).variant(Variant::Primary).id_salt("event-create-done").show(ui).clicked() {
                acts.push(Act::Close);
            }
            if let Outcome::Draft(s) = outcome {
                if Button::new(tr("Publish event")).enabled(!busy).id_salt("event-create-publish-saved").show(ui).clicked() {
                    acts.push(Act::Save(true));
                }
                let _ = s;
            }
            return;
        }
        if self.discarding && self.dirty() {
            if Button::new(tr("Discard")).variant(Variant::Danger).id_salt("event-create-discard").show(ui).clicked() {
                acts.push(Act::Close);
            }
            if Button::new(tr("Keep editing")).id_salt("event-create-keep").show(ui).clicked() {
                acts.push(Act::KeepEditing);
            }
            return;
        }
        if self.confirm {
            if Button::new(tr("Publish")).variant(Variant::Primary).enabled(!busy).id_salt("event-create-confirm").show(ui).clicked() {
                acts.push(Act::Save(true));
            }
            if Button::new(tr("Back")).enabled(!busy).id_salt("event-create-back").show(ui).clicked() {
                acts.push(Act::Back);
            }
            return;
        }
        if Button::new(if busy { tr("Saving…") } else { tr("Publish event") }).variant(Variant::Primary).enabled(!busy).id_salt("event-create-publish").show(ui).clicked() {
            acts.push(Act::Save(true));
        }
        if Button::new(tr("Save draft")).enabled(!busy).id_salt("event-create-save").show(ui).clicked() {
            acts.push(Act::Save(false));
        }
        let issues = if self.attempted { self.problems().len() } else { 0 };
        let status = if issues > 0 {
            tr_n("{count} thing to fix", "{count} things to fix", issues as u64)
        } else if self.dirty() {
            format!("{} · {}", tr("Private until you publish"), tr("unsaved changes"))
        } else {
            tr("Private until you publish").to_string()
        };
        let color = if issues > 0 { theme::DANGER } else { theme::fg_3() };
        let w = ui.available_width();
        // The problems' count takes to the first of them, as on the website.
        let (r, response) = ui.allocate_exact_size(vec2(w, 36.0), if issues > 0 { Sense::click() } else { Sense::hover() });
        let txt = Txt::new(status, 12.5).color(color).weight(if issues > 0 { weight::SEMIBOLD } else { weight::REGULAR });
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &txt, w);
        if issues > 0 && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.jump = true;
            self.previewing = false;
            for (f, _) in self.problems() {
                if let Some(s) = f.section() {
                    self.open.insert(s);
                }
            }
        }
    }

    fn result(&mut self, ui: &mut Ui, outcome: &Outcome, acts: &mut Vec<Act>) {
        let (saved, title, text) = match outcome {
            Outcome::Draft(s) => (s, tr("Draft saved"), tr("It is private on Orbiters until you publish it. Publish it here, or open it on the website to add a cover, staff, prizes or a poll.")),
            Outcome::Published(s) => (s, tr("Event published"), tr("Discord, the VRChat calendar and the group get it now. It shows in Events and on the website.")),
        };
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        let p = ui.painter();
        p.circle_filled(pos2(r.left() + 22.0, r.center().y), 22.0, theme::alpha(theme::OK, 0.16));
        widgets::icon(p, pos2(r.left() + 22.0, r.center().y), icons::CHECK, 20.0, theme::OK);
        widgets::text(p, pos2(r.left() + 58.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(self.form.str("title"), 16.0).weight(weight::SEMIBOLD));
        widgets::text(p, pos2(r.left() + 58.0, r.center().y + 12.0), Align2::LEFT_CENTER, &Txt::new(title, 12.5).color(theme::OK));
        wrapped(ui, text, 13.0, theme::fg_2());
        wrapped(ui, &super::events::when(Some(&self.form.start), Some(&self.form.end)), 13.0, theme::fg_3());
        if let Some(e) = self.error.clone() {
            feedback::banner(ui, self.id.with("error"), Tone::Danger, &e, false);
        }
        if Button::new(tr("Open on Orbiters")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost).size(Size::Sm).id_salt("event-create-web").show(ui).clicked() {
            acts.push(Act::Website(saved.id.clone()));
        }
    }

    fn title_field(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)]) {
        let mut title = self.form.str("title").to_string();
        let w = ui.available_width();
        let resp = {
            let mut edit = egui::TextEdit::singleline(&mut title)
                .id(self.id.with("title"))
                .char_limit(ef::TITLE_MAX)
                .font(theme::font(22.0, weight::SEMIBOLD))
                .text_color(theme::fg())
                .hint_text(egui::RichText::new(tr("Name your event")).color(theme::fg_4()).font(theme::font(22.0, weight::SEMIBOLD)))
                .frame(egui::Frame::NONE)
                .desired_width(w);
            edit = edit.margin(egui::Margin::symmetric(2, 6));
            ui.add(edit)
        };
        let line = Rect::from_min_size(pos2(resp.rect.left(), resp.rect.bottom() + 1.0), vec2(w, 1.5));
        let bad = self.shown_problem(problems, &Field::Title);
        ui.painter().rect_filled(line, 0.0, if bad.is_some() { theme::DANGER } else if resp.has_focus() { theme::accent() } else { theme::ink_600() });
        if resp.lost_focus() {
            self.touched.insert(Field::Title);
        }
        if title != self.form.str("title") {
            self.form.set("title", json!(title));
        }
        let n = title.chars().count();
        if let Some(m) = bad {
            self.fix_line(ui, tr(m));
        } else if n > 48 {
            caption(ui, &format!("{n}/{}", ef::TITLE_MAX));
        }
    }

    fn when(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)]) {
        heading(ui, tr("When"));
        let w = ui.available_width();
        let length = self.form.length();
        let standard = ef::DURATIONS.contains(&length);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            mini_label_inline(ui, tr("Starts"));
            self.time_input(ui, "start");
            ui.add_space(12.0);
            mini_label_inline(ui, tr("Length"));
            let mut chosen: i64 = if self.custom_length || !standard { 0 } else { length };
            let labels: Vec<String> = ef::DURATIONS.iter().map(|m| orbiters_i18n::tr!("{count} h", count = m / 60)).collect();
            let mut options: Vec<widgets::SegOption<i64>> = ef::DURATIONS.iter().zip(&labels).map(|(m, l)| widgets::SegOption::new(*m, l.as_str())).collect();
            options.push(widgets::SegOption::new(0, tr("Custom")));
            if widgets::segmented(ui, self.id.with("length"), &mut chosen, &options, true) {
                if chosen == 0 {
                    self.custom_length = true;
                } else {
                    self.custom_length = false;
                    self.form.choose_length(chosen);
                    self.times.remove("end");
                }
            }
        });
        if let Some(m) = self.shown_problem(problems, &Field::Start) {
            self.fix_line(ui, tr(m));
        }
        if self.custom_length || !standard {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                mini_label_inline(ui, tr("Ends"));
                self.time_input(ui, "end");
            });
        }
        if let Some(m) = self.shown_problem(problems, &Field::End) {
            self.fix_line(ui, tr(m));
        }
        // As the website: the time zone, the length and when it ends, how far off the start is.
        let _ = w;
        let start = ef::parse(&self.form.start).map(|t| t.to_offset(super::offset()));
        let end = ef::parse(&self.form.end).map(|t| t.to_offset(super::offset()));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
            meta_chip(ui, Some(icons::GLOBE), &zone_label(start.map_or(super::offset(), |t| t.offset())), false);
            if let (Some(s), Some(e)) = (start, end) {
                let minutes = (e - s).whole_minutes();
                if minutes > 0 {
                    let time = if s.date() == e.date() { super::events::clock(e) } else { format!("{} {}", super::events::date_short(e, s), super::events::clock(e)) };
                    let txt = Txt::new(orbiters_i18n::tr!("{duration} · ends {time}", duration = duration_label(minutes), time = time), 12.0).color(theme::fg_3());
                    let size = widgets::text_size(ui, &txt);
                    let (r, _) = ui.allocate_exact_size(vec2(size.x, 26.0), Sense::hover());
                    widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &txt);
                }
            }
            if let Some(s) = start {
                meta_chip(ui, None, &relative_start(s, OffsetDateTime::now_utc()), true);
            }
        });
    }

    /// A date (a calendar opens from it) and a time typed as 20:00, for `key` (`start`, `end` or a step's id).
    fn time_input(&mut self, ui: &mut Ui, key: &str) {
        let iso = self.iso_of(key);
        let local = iso.as_deref().and_then(ef::parse).map(|t| t.to_offset(super::offset()));
        let date_label = local.map(|t| super::events::date_short(t, OffsetDateTime::now_utc().to_offset(super::offset()))).unwrap_or_else(|| tr("Choose a date").into());
        let b = Button::new(&date_label).icon(icons::CALENDAR_BLANK).size(Size::Sm).id_salt(("event-date", key));
        let resp = b.show(ui);
        if resp.clicked() {
            let t = local.unwrap_or_else(|| OffsetDateTime::now_utc().to_offset(super::offset()));
            self.calendar = match &self.calendar {
                Some((k, ..)) if k == key => None,
                _ => Some((key.to_string(), resp.rect, t.year(), t.month())),
            };
        }
        let shown = local.map(|t| format!("{:02}:{:02}", t.hour(), t.minute())).unwrap_or_default();
        let typed = self.times.entry(key.to_string()).or_insert_with(|| Typed { text: shown.clone(), bad: false });
        if !typed.bad && typed.text != shown && !ui.ctx().memory(|m| m.has_focus(ui.scope_id().with(("event-time", key)))) {
            typed.text = shown.clone();
        }
        let mut text = typed.text.clone();
        let field = widgets::text_field(ui, ("event-time", key), &mut text, "20:00", 84.0, false);
        if text != self.times[key].text {
            let parsed = parse_clock(&text);
            self.times.insert(key.to_string(), Typed { text: text.clone(), bad: parsed.is_none() && !text.trim().is_empty() || text.trim().is_empty() });
            if let (Some((h, m)), Some(t)) = (parsed, local) {
                if let Ok(time) = Time::from_hms(h, m, 0) {
                    self.set_time(key, t.replace_time(time));
                }
            }
        }
        if field.lost_focus() {
            if key == "start" {
                self.touched.insert(Field::Start);
            } else if key == "end" {
                self.touched.insert(Field::End);
            }
            if !self.times[key].bad {
                self.times.remove(key);
            }
        }
    }

    fn iso_of(&self, key: &str) -> Option<String> {
        match key {
            "start" => Some(self.form.start.clone()),
            "end" => Some(self.form.end.clone()),
            step => self.form.steps().iter().find(|s| s.get("id").and_then(Value::as_str) == Some(step)).and_then(|s| s.get("startsAt").and_then(Value::as_str).map(str::to_string)),
        }
    }

    fn set_time(&mut self, key: &str, t: OffsetDateTime) {
        let iso = ef::iso(t);
        match key {
            "start" => self.form.move_start(&iso),
            "end" => self.form.end = iso,
            step => self.form.set_step(step, "startsAt", json!(iso)),
        }
    }

    fn calendar_popover(&mut self, ctx: &egui::Context) {
        let Some((key, anchor, year, month)) = self.calendar.clone() else { return };
        let size = vec2(7.0 * 38.0 + 24.0, 6.0 * 34.0 + 84.0);
        let screen = ctx.content_rect();
        let mut at = pos2(anchor.left(), anchor.bottom() + 6.0);
        if at.y + size.y > screen.bottom() - 8.0 {
            at.y = anchor.top() - 6.0 - size.y;
        }
        at.x = at.x.min(screen.right() - size.x - 8.0);
        let rect = Rect::from_min_size(at, size);
        let chosen = self.iso_of(&key).as_deref().and_then(ef::parse).map(|t| t.to_offset(super::offset()));
        let mut pick: Option<Date> = None;
        let mut month_to = (year, month);
        let mut close = false;
        orbiters_ui::front::area(ctx, self.id.with("calendar"), Order::Tooltip, true).fixed_pos(rect.min).show(ctx, |ui| {
            let p = ui.painter();
            widgets::frame(p, rect, 18.0, theme::ink_800());
            let head = Rect::from_min_size(rect.min + vec2(12.0, 10.0), vec2(rect.width() - 24.0, 32.0));
            let title = orbiters_i18n::tr!("{month} {year}", month = tr(MONTHS_LONG[month as usize - 1]), year = year);
            widgets::text(p, head.center(), Align2::CENTER_CENTER, &Txt::new(title, 14.0).weight(weight::SEMIBOLD));
            if widgets::IconButton::new(icons::CARET_LEFT, mark("Previous month")).size(30.0, 15.0).id_salt("cal-prev").show_at(ui, Rect::from_min_size(head.min, vec2(30.0, 30.0))).clicked() {
                month_to = if month == time::Month::January { (year - 1, time::Month::December) } else { (year, month.previous()) };
            }
            if widgets::IconButton::new(icons::CARET_RIGHT, mark("Next month")).size(30.0, 15.0).id_salt("cal-next").show_at(ui, Rect::from_min_size(pos2(head.right() - 30.0, head.top()), vec2(30.0, 30.0))).clicked() {
                month_to = if month == time::Month::December { (year + 1, time::Month::January) } else { (year, month.next()) };
            }
            let grid = Rect::from_min_size(pos2(rect.left() + 12.0, head.bottom() + 8.0), vec2(7.0 * 38.0, 6.0 * 34.0 + 22.0));
            for (i, d) in WEEKDAYS.iter().enumerate() {
                widgets::text(ui.painter(), pos2(grid.left() + 19.0 + i as f32 * 38.0, grid.top() + 8.0), Align2::CENTER_CENTER, &Txt::new(tr(d), 11.0).color(theme::fg_3()));
            }
            let Ok(first) = Date::from_calendar_date(year, month, 1) else { return };
            let lead = first.weekday().number_days_from_monday() as i32;
            let days = month.length(year) as i32;
            let today = OffsetDateTime::now_utc().to_offset(super::offset()).date();
            for n in 0..days {
                let cell = lead + n;
                let (row, col) = (cell / 7, cell % 7);
                let c = pos2(grid.left() + 19.0 + col as f32 * 38.0, grid.top() + 22.0 + 17.0 + row as f32 * 34.0);
                let r = Rect::from_center_size(c, vec2(34.0, 30.0));
                let Ok(date) = Date::from_calendar_date(year, month, (n + 1) as u8) else { continue };
                let resp = ui.interact(r, self.id.with(("cal-day", date.to_julian_day())), Sense::click());
                let selected = chosen.is_some_and(|t| t.date() == date);
                let past = date < today;
                let p = ui.painter();
                if selected {
                    p.rect_filled(r, theme::radius(10.0), theme::accent());
                } else if resp.hovered() {
                    p.rect_filled(r, theme::radius(10.0), theme::ink_600());
                }
                let color = if selected { Color32::BLACK } else if past { theme::fg_4() } else if date == today { theme::accent() } else { theme::fg() };
                widgets::text(p, c, Align2::CENTER_CENTER, &Txt::new((n + 1).to_string(), 13.0).color(color).weight(if selected { weight::SEMIBOLD } else { weight::REGULAR }));
                if widgets::pressed(&resp) {
                    pick = Some(date);
                }
            }
            let clicked_outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p) && !anchor.contains(p)));
            if clicked_outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
        });
        if let Some(date) = pick {
            let base = chosen.unwrap_or_else(|| OffsetDateTime::now_utc().to_offset(super::offset()));
            self.set_time(&key, base.replace_date(date));
            self.times.remove(&key);
            close = true;
        }
        if close {
            self.calendar = None;
        } else if let Some(c) = self.calendar.as_mut() {
            c.2 = month_to.0;
            c.3 = month_to.1;
        }
    }

    fn where_field(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)]) {
        heading(ui, orbiters_i18n::tr_ctx("event place", "Where"));
        let w = ui.available_width();
        let half = (w - 12.0) / 2.0;
        let (row, _) = ui.allocate_exact_size(vec2(w, 58.0), Sense::hover());
        for (i, (provider, key, label, field)) in [("discord", "discordCommunityId", tr("Discord server"), Field::DiscordCommunity), ("vrchat", "vrchatCommunityId", tr("VRChat group"), Field::VrchatCommunity)].into_iter().enumerate() {
            let col = Rect::from_min_size(pos2(row.left() + i as f32 * (half + 12.0), row.top()), vec2(half, 58.0));
            widgets::text(ui.painter(), pos2(col.left() + 2.0, col.top() + 8.0), Align2::LEFT_CENTER, &Txt::new(label, 12.0).color(theme::fg_3()).weight(weight::MEDIUM));
            let items: Vec<(String, String)> = self.communities.of(provider).map(|c| (c.id.clone(), c.name.clone())).collect();
            let current = self.form.str(key).to_string();
            let selected = items.iter().position(|(id, _)| *id == current);
            let value = selected.map(|i| items[i].1.clone()).unwrap_or_else(|| tr("No matching community").into());
            let rows: Vec<popup::Item> = items.iter().map(|(_, name)| popup::Item::new(name).icon(if provider == "discord" { icons::DISCORD_LOGO } else { icons::USERS_THREE })).collect();
            if let Some(n) = popup::dropdown(ui, ("event-where", provider), Rect::from_min_size(pos2(col.left(), col.top() + 20.0), vec2(half, 36.0)), &value, &rows, selected, !self.busy()) {
                self.form.set(key, json!(items[n].0));
                if provider == "discord" {
                    self.channels_error = None;
                }
                if provider == "vrchat" {
                    self.found.clear();
                }
            }
            let _ = field;
        }
        for field in [Field::DiscordCommunity, Field::VrchatCommunity] {
            if let Some(m) = self.shown_problem(problems, &field) {
                self.fix_line(ui, tr(m));
            }
        }
    }

    fn program(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)], acts: &mut Vec<Act>) {
        let steps = self.form.steps();
        let stepped = !steps.is_empty();
        heading(ui, if stepped { tr("Steps") } else { tr("World") });
        if stepped {
            step_number(ui, 1);
            let mut first = self.form.data.get("firstStepTitle").and_then(Value::as_str).unwrap_or("").to_string();
            let hint = if self.form.str("title").trim().is_empty() { tr("Welcome & first game").to_string() } else { self.form.str("title").trim().to_string() };
            mini_label(ui, &orbiters_i18n::tr!("Step {number} name", number = 1));
            if widgets::text_field(ui, ("event-step-name", "main"), &mut first, &hint, ui.available_width(), false).changed() {
                let first: String = first.chars().take(ef::TITLE_MAX).collect();
                self.form.set_first_step_title(&first);
            }
            caption(ui, &orbiters_i18n::tr!("Starts with the event · {time}", time = super::events::when(Some(&self.form.start), None)));
        }
        self.world_picker(ui, "main", problems.iter().find(|(f, _)| *f == Field::World).filter(|_| self.attempted || self.touched.contains(&Field::World)).map(|(_, m)| *m), acts);
        let invites = self.form.invites_on();
        for (i, step) in steps.iter().enumerate() {
            let id = step.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            ui.add_space(6.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            step_number_at(ui, row, i + 2);
            let remove = Rect::from_min_size(pos2(row.right() - 30.0, row.top()), vec2(30.0, 30.0));
            let remove_label = orbiters_i18n::tr!("Remove step {number}", number = i + 2);
            if widgets::IconButton::new(icons::X, &remove_label).size(30.0, 14.0).id_salt(("event-step-remove", id.as_str())).show_at(ui, remove).clicked() {
                self.form.remove_step(&id);
                self.found.remove(&id);
                return;
            }
            mini_label(ui, &orbiters_i18n::tr!("Step {number} name", number = i + 2));
            let mut name = step.get("title").and_then(Value::as_str).unwrap_or("").to_string();
            if widgets::text_field(ui, ("event-step-name", id.as_str()), &mut name, tr("Game 2, chill…"), ui.available_width(), false).changed() {
                let name: String = name.chars().take(ef::TITLE_MAX).collect();
                self.form.set_step(&id, "title", json!(name));
            }
            if let Some(m) = self.shown_problem(problems, &Field::StepTitle(id.clone())) {
                self.fix_line(ui, tr(m));
            }
            let mut scheduled = step.get("startsAt").and_then(Value::as_str).is_some_and(|s| !s.is_empty());
            if switch_row(ui, ("event-step-scheduled", id.as_str()), tr("Schedule a start time"), None, &mut scheduled) {
                let value = if scheduled { json!(ef::add_minutes(&self.form.start, (i as i64 + 1) * 60)) } else { Value::Null };
                self.form.set_step(&id, "startsAt", value);
                self.times.remove(&id);
            }
            if scheduled {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                    mini_label_inline(ui, tr("Starts (optional)"));
                    self.time_input(ui, &id);
                });
            } else {
                caption(ui, tr("You decide when to start this step from My events. Its instance waits for your cue."));
            }
            if let Some(m) = self.shown_problem(problems, &Field::StepStart(id.clone())) {
                self.fix_line(ui, tr(m));
            }
            let world_problem = if self.attempted { problems.iter().find(|(f, _)| *f == Field::StepWorld(id.clone())).map(|(_, m)| *m) } else { None };
            self.world_picker(ui, &id, world_problem, acts);
            if invites {
                mini_label(ui, tr("Send this step's invites"));
                let mut mode = step.get("inviteMode").and_then(Value::as_str).unwrap_or("start").to_string();
                let options = [widgets::SegOption::new("start", tr("At its start")), widgets::SegOption::new("attendance", tr("Above attendance"))];
                let mut chosen: &str = if mode == "attendance" { "attendance" } else { "start" };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                    if widgets::segmented(ui, ("event-step-invites", id.as_str()), &mut chosen, &options, true) {
                        mode = chosen.to_string();
                        self.form.set_step(&id, "inviteMode", json!(mode));
                    }
                    if mode == "attendance" {
                        let threshold = step.get("threshold").and_then(Value::as_i64).unwrap_or(5);
                        if let Some(n) = number_field(ui, ("event-step-threshold", id.as_str()), tr("More than"), threshold, 0, 999) {
                            self.form.set_step(&id, "threshold", json!(n));
                        }
                    }
                });
            }
        }
        ui.add_space(4.0);
        let full = steps.len() >= ef::MORE_STEPS_MAX;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
            if Button::new(if full { tr("Up to five steps") } else { tr("Add a step") }).icon(icons::PLUS).size(Size::Sm).enabled(!full).id_salt("event-step-add").show(ui).clicked() {
                self.form.add_step(uuid::Uuid::new_v4().to_string());
            }
            let hint = if stepped { tr("Start any step during the meetup, even out of order.") } else { tr("Several games or worlds? Each step gets its own instance and invite button.") };
            ui.label(egui::RichText::new(hint).color(theme::fg_3()).font(theme::font(12.0, weight::REGULAR)));
        });
    }

    /// The world of a step (`main` is the event's): the one chosen, a search through the VRChat group's account with its
    /// results, and the world's id or link typed.
    fn world_picker(&mut self, ui: &mut Ui, key: &str, problem: Option<&'static str>, acts: &mut Vec<Act>) {
        let current = if key == "main" {
            self.form.str("worldId").to_string()
        } else {
            self.form.steps().iter().find(|s| s.get("id").and_then(Value::as_str) == Some(key)).and_then(|s| s.get("worldId").and_then(Value::as_str).map(str::to_string)).unwrap_or_default()
        };
        if let Some(world) = self.worlds.get(&current).cloned() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
            let thumb = Rect::from_min_size(r.min, vec2(88.0, 56.0));
            self.paint_world(ui, thumb, &world);
            let p = ui.painter();
            widgets::text_truncated(p, pos2(thumb.right() + 12.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(&world.name, 14.0).weight(weight::SEMIBOLD), r.width() - 110.0);
            widgets::text_truncated(p, pos2(thumb.right() + 12.0, r.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(&world.author_name, 12.0).color(theme::fg_3()), r.width() - 110.0);
        }
        let community = !self.form.str("vrchatCommunityId").is_empty();
        let searching = self.world_job.running();
        let mut query = self.search.get(key).cloned().unwrap_or_default();
        let mut search = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            let b = Button::new(tr("Search")).variant(Variant::Secondary).enabled(community && query.trim().chars().count() >= 2 && !searching);
            let bw = b.desired_width(ui);
            let field = widgets::search_field(ui, ("event-world-search", key), &mut query, tr("Search VRChat worlds"), (ui.available_width() - bw - 10.0).max(120.0));
            ui.add_space(2.0);
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                search = true;
            }
            if b.id_salt(("event-world-go", key)).show(ui).clicked() {
                search = true;
            }
        });
        self.search.insert(key.to_string(), query.chars().take(100).collect());
        if search {
            acts.push(Act::Search(key.to_string(), 0));
        }
        if let Some(e) = self.world_error.get(key) {
            error_line(ui, e);
        }
        if let Some((asked, page, worlds)) = self.found.get(key).cloned() {
            if worlds.items.is_empty() {
                caption(ui, &orbiters_i18n::tr!("No worlds found for “{query}”. Try another name or paste a world link.", query = asked));
            } else {
                let width = ui.available_width();
                let (cols, tile_w) = orbiters_ui::layout::columns(width, 150.0, 10.0);
                let tile_h = tile_w * 9.0 / 16.0 + 40.0;
                let rows = worlds.items.len().div_ceil(cols);
                let (area, _) = ui.allocate_exact_size(vec2(width, rows as f32 * (tile_h + 10.0) - 10.0), Sense::hover());
                for (n, world) in worlds.items.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(area.left() + (n % cols) as f32 * (tile_w + 10.0), area.top() + (n / cols) as f32 * (tile_h + 10.0)), vec2(tile_w, tile_h));
                    let resp = ui.interact(r, self.id.with(("world-tile", key, n)), Sense::click());
                    let chosen = world.id == current;
                    let thumb = Rect::from_min_size(r.min, vec2(tile_w, tile_w * 9.0 / 16.0));
                    if resp.hovered() || chosen {
                        ui.painter().rect_filled(r.expand(4.0), theme::radius(14.0), if chosen { theme::alpha(theme::accent(), 0.16) } else { theme::ink_700() });
                    }
                    self.paint_world(ui, thumb, world);
                    if chosen {
                        let c = pos2(thumb.right() - 14.0, thumb.top() + 14.0);
                        ui.painter().circle_filled(c, 11.0, theme::accent());
                        widgets::icon(ui.painter(), c, icons::CHECK, 13.0, Color32::BLACK);
                    }
                    let p = ui.painter();
                    widgets::text_truncated(p, pos2(r.left() + 2.0, thumb.bottom() + 12.0), Align2::LEFT_CENTER, &Txt::new(&world.name, 12.5).weight(weight::MEDIUM), tile_w - 4.0);
                    widgets::text_truncated(p, pos2(r.left() + 2.0, thumb.bottom() + 29.0), Align2::LEFT_CENTER, &Txt::new(&world.author_name, 11.5).color(theme::fg_3()), tile_w - 4.0);
                    if widgets::pressed(&resp) {
                        self.choose_world(key, &world.id);
                        self.touched.insert(Field::World);
                    }
                }
                if page > 0 || worlds.has_more {
                    ui.horizontal(|ui| {
                        if Button::new(tr("Previous")).variant(Variant::Ghost).size(Size::Sm).enabled(page > 0 && !searching).id_salt(("event-world-prev", key)).show(ui).clicked() {
                            self.search.insert(key.to_string(), asked.clone());
                            acts.push(Act::Search(key.to_string(), page - 1));
                        }
                        if Button::new(tr("Next results")).variant(Variant::Ghost).size(Size::Sm).enabled(worlds.has_more && !searching).id_salt(("event-world-next", key)).show(ui).clicked() {
                            self.search.insert(key.to_string(), asked.clone());
                            acts.push(Act::Search(key.to_string(), page + 1));
                        }
                    });
                }
            }
        }
        mini_label(ui, tr("World ID or link"));
        let mut typed = current.clone();
        let field = widgets::text_field(ui, ("event-world-id", key), &mut typed, tr("wrld_… or a vrchat.com world link"), ui.available_width(), true);
        if typed != current {
            let id = ef::world_from_typed(&typed);
            self.choose_world(key, &id);
        }
        if field.lost_focus() && key == "main" {
            self.touched.insert(Field::World);
        }
        if let Some(m) = problem {
            self.fix_line(ui, tr(m));
        }
    }

    fn choose_world(&mut self, key: &str, id: &str) {
        if key == "main" {
            self.form.set("worldId", json!(id));
        } else {
            self.form.set_step(key, "worldId", if id.is_empty() { Value::Null } else { json!(id) });
        }
    }

    fn paint_world(&mut self, ui: &Ui, rect: Rect, world: &ef::World) {
        let radius = theme::squircle(10.0);
        let tex = (!world.image_url.is_empty())
            .then(|| self.pictures.as_mut().and_then(|p| p.get(ui.ctx(), &Picture::Remote { world_id: world.id.clone(), url: world.image_url.clone(), large: false })))
            .flatten();
        match tex {
            Some(t) => orbiters_ui::paint::squircle_texture(ui.painter(), rect, [radius; 4], t.id(), super::launcher::cover_uv(t.size_vec2(), rect.size()), Color32::WHITE),
            None => {
                ui.painter().rect_filled(rect, theme::radius(10.0), theme::ink_700());
                widgets::icon(ui.painter(), rect.center(), icons::GLOBE, 20.0, theme::fg_3());
            }
        }
    }

    fn audience(&mut self, ui: &mut Ui) {
        heading(ui, tr("Who can join"));
        let adult = self.form.flag("adultOnly");
        let mut access: &str = match self.form.str("groupAccessType") {
            "plus" => "plus",
            "public" => "public",
            _ => "members",
        };
        let options = [widgets::SegOption::new("members", tr("Members")), widgets::SegOption::new("plus", tr("Group+")), widgets::SegOption::new("public", tr("Public"))];
        ui.add_enabled_ui(!adult, |ui| {
            if widgets::segmented(ui, self.id.with("access"), &mut access, &options, false) {
                self.form.set("groupAccessType", json!(access));
            }
        });
        if self.form.str("groupAccessType") == "members" && !adult {
            mini_label(ui, tr("Limit to group roles"));
            let roles = self.communities.items.iter().find(|c| c.id == self.form.str("vrchatCommunityId")).map(|c| c.roles.clone()).unwrap_or_default();
            let chosen: Vec<String> = self.form.data.get("roleIds").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            if roles.is_empty() {
                caption(ui, tr("All group members"));
            } else {
                let mut next = chosen.clone();
                chips(ui, self.id.with("roles"), roles.iter().map(|r| (r.id.clone(), r.name.clone())).collect(), &mut next, 20);
                if next != chosen {
                    self.form.set("roleIds", json!(next));
                }
                if chosen.is_empty() {
                    caption(ui, tr("All group members"));
                }
            }
        }
        // The website's option row: its own soft card.
        let mut on = adult;
        let changed = egui::Frame::new().fill(theme::alpha(theme::fg(), 0.05)).corner_radius(theme::radius(14.0)).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            switch_row(ui, self.id.with("adult"), tr("18+ event"), Some(tr("Every instance is restricted to the group's 18 Plus role. Set it up in Community → VRChat.")), &mut on)
        }).inner;
        if changed {
            self.form.set("adultOnly", json!(on));
        }
    }

    fn descriptions(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)]) {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        // As the website: the part's name, and on the right where the text is shown.
        let note = Txt::new(tr("Shown on Discord and VRChat"), 11.0).color(theme::fg_3());
        let note_w = widgets::text_size(ui, &note).x;
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y + 2.0), Align2::LEFT_CENTER, &eyebrow(tr("Short description")), r.width() - note_w - 12.0);
        widgets::text(ui.painter(), pos2(r.right(), r.center().y + 2.0), Align2::RIGHT_CENTER, &note);
        let mut short = self.form.str("description").to_string();
        let resp = multiline(ui, self.id.with("short"), &mut short, tr("One or two lines: what's happening and why people should come"), ef::SHORT_MAX, 2);
        if short != self.form.str("description") {
            self.form.set("description", json!(short));
        }
        if resp.lost_focus() {
            self.touched.insert(Field::Description);
        }
        if let Some(m) = self.shown_problem(problems, &Field::Description) {
            self.fix_line(ui, tr(m));
        } else {
            let n = short.chars().count();
            if n > 300 {
                let counter = format!("{n}/{}", ef::SHORT_MAX);
                caption(ui, &if n > 1000 { format!("{counter} · {}", tr("Discord shows the first 1000")) } else { counter });
            }
        }
        heading(ui, tr("Description"));
        let mut long = self.form.data.get("longDescription").and_then(Value::as_str).unwrap_or("").to_string();
        multiline(ui, self.id.with("long"), &mut long, tr("Rules, program, credits…"), ef::LONG_MAX, 5);
        if long != self.form.data.get("longDescription").and_then(Value::as_str).unwrap_or("") {
            self.form.set("longDescription", json!(long));
        }
        caption(ui, tr("Shown on the event page and the poll."));
    }

    fn auto_invites(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        section_card(ui, |ui| {
            let mut on = self.form.invites_on();
            if switch_row(ui, self.id.with("invites"), tr("Auto Invites"), Some(tr("Members opt in with Invite me. They need VRChat linked and must be friends with the community account.")), &mut on) {
                self.form.set_invites(on);
            }
            if !on {
                return;
            }
            let settings = self.form.invite_settings();
            let mode = settings.get("inviteMode").and_then(Value::as_str).unwrap_or("start").to_string();
            mini_label(ui, tr("Send invites"));
            let mut chosen: &str = if mode == "attendance" { "attendance" } else { "start" };
            let options = [widgets::SegOption::new("start", tr("At the start")), widgets::SegOption::new("attendance", tr("Above attendance"))];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                if widgets::segmented(ui, self.id.with("invite-mode"), &mut chosen, &options, true) {
                    self.form.set_invite("inviteMode", json!(chosen));
                }
                if chosen == "attendance" {
                    let threshold = settings.get("threshold").and_then(Value::as_i64).unwrap_or(5);
                    if let Some(n) = number_field(ui, self.id.with("invite-threshold"), tr("More than"), threshold, 0, 999) {
                        self.form.set_invite("threshold", json!(n));
                    }
                }
            });
            caption(ui, if chosen == "attendance" { tr("Attendance is checked every two minutes once the instance opens. No invites go out if it never passes the threshold.") } else { tr("Invites go out gradually once the instance exists.") });
            let channel = settings.get("channelId").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(picked) = self.channel_picker(ui, "invite-channel", tr("Invite messages"), &channel, true, acts) {
                self.form.set_invite("channelId", if picked.is_empty() { Value::Null } else { json!(picked) });
            }
            caption(ui, tr("One message per step with the world and an Invite me button."));
        });
    }

    /// A Discord channel of the server chosen (with "Don't post invite messages" first when `clearable`); the id picked.
    fn channel_picker(&mut self, ui: &mut Ui, salt: &str, label: &str, value: &str, clearable: bool, acts: &mut Vec<Act>) -> Option<String> {
        mini_label(ui, label);
        let channels = self.channels.as_ref().filter(|(c, _)| c == self.form.str("discordCommunityId")).map(|(_, c)| c.items.clone()).unwrap_or_default();
        let mut items: Vec<(String, String)> = Vec::new();
        if clearable {
            items.push((String::new(), tr("Don't post invite messages").into()));
        }
        items.extend(channels.iter().map(|c| (c.id.clone(), format!("#{}", c.name))));
        if !value.is_empty() && !items.iter().any(|(id, _)| id == value) {
            items.push((value.to_string(), value.to_string()));
        }
        let selected = items.iter().position(|(id, _)| id == value);
        let shown = selected.map(|i| items[i].1.clone()).unwrap_or_else(|| tr("Choose a channel").into());
        let rows: Vec<popup::Item> = items.iter().map(|(_, n)| popup::Item::new(n)).collect();
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
        let mut picked = None;
        let enabled = !self.form.str("discordCommunityId").is_empty() && !self.busy();
        if let Some(n) = popup::dropdown(ui, (salt, "channel"), Rect::from_min_size(r.min, vec2(w - 46.0, 36.0)), &shown, &rows, selected, enabled) {
            picked = Some(items[n].0.clone());
        }
        let refresh = Rect::from_min_size(pos2(r.right() - 36.0, r.top()), vec2(36.0, 36.0));
        if self.channels_job.running() {
            feedback::spinner(ui.painter(), refresh.center(), 7.5, 2.0, theme::fg_2());
        } else if widgets::IconButton::new(icons::ARROW_CLOCKWISE, mark("Refresh channels")).size(36.0, 16.0).backdrop(theme::control()).id_salt((salt, "refresh")).show_at(ui, refresh).clicked() {
            acts.push(Act::RefreshChannels);
        }
        if let Some(e) = self.channels_error.clone() {
            error_line(ui, &e);
        } else if self.channels.as_ref().is_some_and(|(c, ch)| c == self.form.str("discordCommunityId") && ch.items.is_empty()) {
            caption(ui, tr("No channels saved yet. Refresh; you and the bot need Send Messages, and the bot needs Embed Links."));
        }
        picked
    }

    fn announcement(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)], acts: &mut Vec<Act>) {
        let on = self.form.announcement().is_some();
        let summary = match self.form.announcement() {
            None => tr("Off").to_string(),
            Some(a) => {
                let id = a.get("channelId").and_then(Value::as_str).unwrap_or("");
                let name = self.channels.as_ref().and_then(|(_, c)| c.items.iter().find(|x| x.id == id).map(|x| x.name.clone()));
                match (id.is_empty(), name) {
                    (true, _) => tr("Choose a channel").to_string(),
                    (false, Some(n)) => format!("#{n}"),
                    (false, None) => format!("#{}", tr("channel")),
                }
            }
        };
        let invalid = self.attempted && problems.iter().any(|(f, _)| f.section() == Some(Section::Discord));
        let open = self.open.contains(&Section::Discord);
        let mut toggled = None;
        let pressed = section_head(ui, self.id.with("discord"), icons::DISCORD_LOGO, tr("Discord announcement"), &summary, open, invalid, Some((tr("Post a Discord announcement"), on, !self.form.str("discordCommunityId").is_empty(), &mut toggled)));
        if let Some(v) = toggled {
            self.form.toggle_announcement(v);
            if v {
                self.open.insert(Section::Discord);
            } else {
                self.open.remove(&Section::Discord);
            }
        } else if pressed {
            flip(&mut self.open, Section::Discord);
        }
        if !self.open.contains(&Section::Discord) || self.form.announcement().is_none() {
            return;
        }
        let a = self.form.announcement().cloned().unwrap_or_default();
        section_card(ui, |ui| {
            let channel = a.get("channelId").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(id) = self.channel_picker(ui, "announcement", tr("Announcement channel"), &channel, false, acts) {
                self.form.set_announcement("channelId", json!(id));
            }
            if let Some(m) = self.shown_problem(problems, &Field::AnnouncementChannel) {
                self.fix_line(ui, tr(m));
            }
            mini_label(ui, tr("Announcement message"));
            let mut message = a.get("message").and_then(Value::as_str).unwrap_or("").to_string();
            multiline(ui, self.id.with("announcement-message"), &mut message, tr("Tell your community what's happening…"), ef::ANNOUNCEMENT_MAX, 4);
            if message != a.get("message").and_then(Value::as_str).unwrap_or("") {
                self.form.set_announcement("message", json!(message));
            }
            caption(ui, &format!("{}/{}", message.chars().count(), ef::ANNOUNCEMENT_MAX));
            if let Some(m) = self.shown_problem(problems, &Field::AnnouncementMessage) {
                self.fix_line(ui, tr(m));
            }
            mini_label(ui, tr("Image"));
            let mut image: &str = if a.get("banner").and_then(Value::as_str) == Some("none") { "none" } else { "cover" };
            let options = [widgets::SegOption::new("cover", tr("Event cover")), widgets::SegOption::new("none", tr("No image"))];
            if widgets::segmented(ui, self.id.with("announcement-image"), &mut image, &options, true) {
                self.form.set_announcement("banner", json!(image));
            }
            mini_label(ui, tr("Mention roles"));
            let roles: Vec<(String, String)> = self.channels.as_ref().map(|(_, c)| c.roles.iter().map(|r| (r.id.clone(), format!("@{}", r.name))).collect()).unwrap_or_default();
            let chosen: Vec<String> = a.get("mentionRoleIds").and_then(Value::as_array).map(|x| x.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            if roles.is_empty() {
                caption(ui, tr("No role notifications"));
            } else {
                let mut next = chosen.clone();
                chips(ui, self.id.with("mentions"), roles, &mut next, 50);
                if next != chosen {
                    self.form.set_announcement("mentionRoleIds", json!(next));
                }
            }
            caption(ui, tr("Pinged once, on first publication. Roles that aren't mentionable need Mention Everyone for you and the bot."));
        });
    }

    fn vrchat(&mut self, ui: &mut Ui, problems: &[(Field, &'static str)]) {
        let timing = self.form.str("instanceTiming").to_string();
        let region = self.form.str("region").to_string();
        let region_label = region_name(&region);
        let opens = match timing.as_str() {
            "manual" => tr("Organizer creates instances").to_string(),
            "publish" => orbiters_i18n::tr!("{region} · {opens}", region = region_label, opens = tr("opens when published")),
            _ => orbiters_i18n::tr!("{region} · {opens}", region = region_label, opens = orbiters_i18n::tr!("opens {count} min early", count = self.form.data.get("openMinutesBefore").and_then(Value::as_i64).unwrap_or(15))),
        };
        let summary = format!("{opens} · {}{}", category_name(self.form.str("category")), if self.form.flag("notify") { format!(" · {}", tr("notifies members")) } else { String::new() });
        let invalid = self.attempted && problems.iter().any(|(f, _)| f.section() == Some(Section::Vrchat));
        if section_head(ui, self.id.with("vrchat"), icons::GLOBE, tr("VRChat instance & calendar"), &summary, self.open.contains(&Section::Vrchat), invalid, None) {
            flip(&mut self.open, Section::Vrchat);
        }
        if !self.open.contains(&Section::Vrchat) {
            return;
        }
        section_card(ui, |ui| {
            mini_label(ui, tr("Region"));
            let mut r: &str = ef::REGIONS.iter().copied().find(|x| *x == region).unwrap_or("eu");
            let options: Vec<widgets::SegOption<&str>> = ef::REGIONS.iter().map(|k| widgets::SegOption::new(*k, region_name(k))).collect();
            ui.add_enabled_ui(timing != "manual", |ui| {
                if widgets::segmented(ui, self.id.with("region"), &mut r, &options, true) {
                    self.form.set("region", json!(r));
                }
            });
            mini_label(ui, tr("Open the instance"));
            let mut t: &str = ef::TIMINGS.iter().copied().find(|x| *x == timing).unwrap_or("scheduled");
            let options = [widgets::SegOption::new("scheduled", tr("Before the start")), widgets::SegOption::new("publish", tr("When I publish")), widgets::SegOption::new("manual", tr("I'll create instances"))];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                if widgets::segmented(ui, self.id.with("timing"), &mut t, &options, true) {
                    self.form.set("instanceTiming", json!(t));
                }
                if t == "scheduled" {
                    mini_label_inline(ui, tr("Minutes before the start"));
                    let resp = widgets::text_field(ui, self.id.with("minutes"), &mut self.minutes, "15", 76.0, false);
                    if resp.changed() {
                        self.form.set_minutes(&self.minutes);
                    }
                }
            });
            if let Some(m) = self.shown_problem(problems, &Field::OpenMinutesBefore) {
                self.fix_line(ui, tr(m));
            }
            if t == "manual" {
                caption(ui, tr("Orbiters won't create or close instances. After each step starts, Auto Invites checks your group for one active instance in that world with matching access rules. If several match, invites wait."));
            }
            mini_label(ui, tr("Calendar category"));
            let current = self.form.str("category").to_string();
            let rows: Vec<popup::Item> = ef::CATEGORIES.iter().map(|c| popup::Item::new(category_name(c))).collect();
            let selected = ef::CATEGORIES.iter().position(|c| *c == current);
            let (r, _) = ui.allocate_exact_size(vec2(260.0_f32.min(ui.available_width()), 36.0), Sense::hover());
            if let Some(n) = popup::dropdown(ui, self.id.with("category"), r, category_name(&current), &rows, selected, !self.busy()) {
                self.form.set("category", json!(ef::CATEGORIES[n]));
            }
            let mut notify = self.form.flag("notify");
            if switch_row(ui, self.id.with("notify"), tr("Notify VRChat group members"), Some(tr("On first publication, for the calendar entry and announcement")), &mut notify) {
                self.form.set("notify", json!(notify));
            }
            caption(ui, if t == "manual" { tr("The calendar event and announcement publish right away. Create your group instance in VRChat when you are ready.") } else { tr("The calendar event and announcement publish right away; the instance's join link is added once it opens.") });
        });
    }
}

/// What a press asks, done after drawing.
enum Act {
    Search(String, u32),
    RefreshChannels,
    /// Save, and publish (true) once confirmed.
    Save(bool),
    Back,
    Website(String),
    Close,
    KeepEditing,
}

/// The draft's editor on the website (`/community/events?event=<id>` opens it), in the app's language.
pub fn website_editor(server: Server, id: &str) -> String {
    let prefix = match orbiters_i18n::language() {
        orbiters_i18n::Language::En => "",
        orbiters_i18n::Language::Ja => "ja/",
        orbiters_i18n::Language::Fr => "fr/",
        orbiters_i18n::Language::Es => "es/",
        orbiters_i18n::Language::PtBr => "pt-br/",
    };
    format!("{}{prefix}community/events?event={id}", server.website())
}

/// What the server said, or `fallback` when it said nothing a person can read.
fn said(e: &anyhow::Error, fallback: &str) -> String {
    match orbiters_core::community::Refused::of(e) {
        Some(r) if !r.message.trim().is_empty() => r.message.clone(),
        _ => fallback.to_string(),
    }
}

/// Reads 20:00, 8:05 or 2000 as hours and minutes.
pub fn parse_clock(s: &str) -> Option<(u8, u8)> {
    let s = s.trim();
    let (h, m) = match s.split_once([':', 'h', 'H', '.']) {
        Some((h, m)) => (h.trim(), if m.trim().is_empty() { "0" } else { m.trim() }),
        None if s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()) => (&s[..2], &s[2..]),
        None if (1..=2).contains(&s.len()) => (s, "0"),
        None => return None,
    };
    let (h, m): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

const MONTHS_LONG: [&str; 12] = [mark("January"), mark("February"), mark("March"), mark("April"), mark("May"), mark("June"), mark("July"), mark("August"), mark("September"), mark("October"), mark("November"), mark("December")];
const WEEKDAYS: [&str; 7] = [mark("Mon"), mark("Tue"), mark("Wed"), mark("Thu"), mark("Fri"), mark("Sat"), mark("Sun")];

fn region_name(key: &str) -> &'static str {
    match key {
        "us" => tr("US West"),
        "use" => tr("US East"),
        "jp" => tr("Japan"),
        _ => tr("Europe"),
    }
}

/// VRChat's calendar categories, as the website names them.
pub fn category_name(key: &str) -> &'static str {
    match key {
        "arts" => tr("Arts"),
        "avatars" => tr("Avatars"),
        "dance" => tr("Dance"),
        "education" => tr("Education"),
        "exploration" => tr("Exploration"),
        "film_media" => tr("Film & media"),
        "gaming" => tr("Gaming"),
        "music" => tr("Music"),
        "other" => tr("Other"),
        "performance" => tr("Performance"),
        "roleplaying" => tr("Roleplay"),
        "wellness" => tr("Wellness"),
        _ => tr("Hangout"),
    }
}

/// The website's `event-meta-chip`: 26 high, round, grey; `accent` in the accent colour.
fn meta_chip(ui: &mut Ui, glyph: Option<&str>, text: &str, accent: bool) {
    let txt = Txt::new(text, 12.0).weight(if accent { weight::SEMIBOLD } else { weight::REGULAR }).color(if accent { theme::accent() } else { theme::alpha(theme::fg(), 0.85) });
    let tw = widgets::text_size(ui, &txt).x;
    let gw = if glyph.is_some() { 14.0 + 6.0 } else { 0.0 };
    let (r, _) = ui.allocate_exact_size(vec2(10.0 + gw + tw + 10.0, 26.0), Sense::hover());
    let fill = if accent { theme::alpha(theme::accent(), 0.14) } else { theme::alpha(theme::fg(), 0.08) };
    ui.painter().rect_filled(r, egui::CornerRadius::same(13), fill);
    if let Some(g) = glyph {
        widgets::icon(ui.painter(), pos2(r.left() + 10.0 + 7.0, r.center().y), g, 14.0, theme::fg_2());
    }
    widgets::text(ui.painter(), pos2(r.left() + 10.0 + gw, r.center().y), Align2::LEFT_CENTER, &txt);
}

/// This computer's time zone as the website names it: "Europe / Paris · GMT+1" (its offset alone when unknown).
fn zone_label(offset: time::UtcOffset) -> String {
    let (h, m) = (offset.whole_hours(), offset.minutes_past_hour().abs());
    let gmt = match (h, m) {
        (0, 0) => "GMT".to_string(),
        (h, 0) => format!("GMT{}{}", if offset.is_negative() { "-" } else { "+" }, h.abs()),
        (h, m) => format!("GMT{}{}:{m:02}", if offset.is_negative() { "-" } else { "+" }, h.abs()),
    };
    match iana_time_zone::get_timezone() {
        Ok(name) if !name.is_empty() => format!("{} · {gmt}", name.replace('_', " ").replace('/', " / ")),
        _ => gmt,
    }
}

/// A length as the website writes it: "2 h", "1 h 30 min", "1 d 2 h".
fn duration_label(minutes: i64) -> String {
    let (d, h, m) = (minutes / 1440, minutes % 1440 / 60, minutes % 60);
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(orbiters_i18n::tr!("{count} d", count = d));
    }
    if h > 0 {
        parts.push(orbiters_i18n::tr!("{count} h", count = h));
    }
    if m > 0 {
        parts.push(orbiters_i18n::tr!("{count} min", count = m));
    }
    parts.join(" ")
}

/// How far off the start is, as the website says it (`relativeEventTime`): "Starting now", "in 40 minutes",
/// "in 7 hours", "tomorrow", "in 3 days", "in 2 weeks", "in 3 months"; a start already passed says how long ago.
pub fn relative_start(start: OffsetDateTime, now: OffsetDateTime) -> String {
    let diff = (start - now).whole_seconds();
    if diff.abs() < 60 {
        return tr("Starting now").to_string();
    }
    if diff < 0 {
        return orbiters_ui::format::relative_time(start.unix_timestamp().max(0) as u64, now.unix_timestamp().max(0) as u64);
    }
    let n = |v: i64| v.max(1) as u64;
    let local = |t: OffsetDateTime| t.to_offset(super::offset()).date();
    let days = (local(start) - local(now)).whole_days();
    if diff < 3600 {
        let c = n((diff as f64 / 60.0).round() as i64);
        return tr_n("in {count} minute", "in {count} minutes", c);
    }
    if diff < 12 * 3600 || days == 0 {
        let c = n((diff as f64 / 3600.0).round() as i64);
        return tr_n("in {count} hour", "in {count} hours", c);
    }
    if days == 1 {
        return tr("tomorrow").to_string();
    }
    if days < 7 {
        return tr_n("in {count} day", "in {count} days", days as u64);
    }
    if days < 60 {
        let c = n((days as f64 / 7.0).round() as i64);
        return tr_n("in {count} week", "in {count} weeks", c);
    }
    let c = n((days as f64 / 30.0).round() as i64);
    tr_n("in {count} month", "in {count} months", c)
}

fn flip(set: &mut HashSet<Section>, s: Section) {
    if !set.remove(&s) {
        set.insert(s);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The form's pieces.

/// A part of the form, named as the website names it: its `ui-eyebrow` (10 px, bold, tracked, upper case).
fn heading(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y + 2.0), Align2::LEFT_CENTER, &eyebrow(text), r.width());
}

fn eyebrow(text: &str) -> Txt {
    let japanese = text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c));
    let t = Txt::new(if japanese { text.to_string() } else { text.to_uppercase() }, 10.0).weight(700.0).color(theme::fg_3());
    if japanese { t } else { t.tracking(0.15) }
}

fn mini_label(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    widgets::text_truncated(ui.painter(), pos2(r.left() + 2.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(text, 12.0).color(theme::fg_3()).weight(weight::MEDIUM), r.width());
}

/// A label before the controls of its row, centred on them.
fn mini_label_inline(ui: &mut Ui, text: &str) {
    let txt = Txt::new(text, 12.0).color(theme::fg_3()).weight(weight::MEDIUM);
    let size = widgets::text_size(ui, &txt);
    let (r, _) = ui.allocate_exact_size(vec2(size.x, 36.0), Sense::hover());
    widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &txt);
}

fn wrapped(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, size).color(color).line_height(size + 6.0).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

fn caption(ui: &mut Ui, text: &str) {
    wrapped(ui, text, 12.0, theme::fg_3());
}

fn error_line(ui: &mut Ui, text: &str) {
    wrapped(ui, text, 12.5, theme::DANGER);
}

fn notice(ui: &mut Ui, title: &str, text: &str) {
    let w = ui.available_width();
    let top = ui.cursor().min;
    let bg = ui.painter().add(egui::Shape::Noop);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(top + vec2(16.0, 14.0), vec2(w - 32.0, 1000.0))).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing = vec2(0.0, 6.0);
    heading(&mut child, title);
    wrapped(&mut child, text, 13.0, theme::fg_2());
    let h = child.min_rect().height() + 28.0;
    let rect = Rect::from_min_size(top, vec2(w, h));
    ui.painter().set(bg, egui::Shape::rect_filled(rect, theme::radius(16.0), theme::alpha(theme::WARN, 0.10)));
    ui.allocate_exact_size(vec2(w, h), Sense::hover());
}

fn step_number(ui: &mut Ui, n: usize) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    step_number_at(ui, row, n);
}

fn step_number_at(ui: &Ui, row: Rect, n: usize) {
    let c = pos2(row.left() + 15.0, row.center().y);
    ui.painter().circle_filled(c, 14.0, theme::alpha(theme::accent(), 0.14));
    widgets::text(ui.painter(), c, Align2::CENTER_CENTER, &Txt::new(n.to_string(), 13.0).weight(weight::SEMIBOLD).color(theme::accent()));
}

/// A filled card holding a section's rows.
fn section_card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    let top = ui.cursor().min;
    let bg = ui.painter().add(egui::Shape::Noop);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(top + vec2(16.0, 14.0), vec2(w - 32.0, 100_000.0))).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing = vec2(0.0, 10.0);
    body(&mut child);
    let h = child.min_rect().height() + 28.0;
    let rect = Rect::from_min_size(top, vec2(w, h));
    ui.painter().set(bg, egui::Shape::rect_filled(rect, theme::radius(16.0), theme::alpha(theme::fg(), 0.04)));
    ui.allocate_exact_size(vec2(w, h), Sense::hover());
}

/// A folding section's head: its icon, title and one-line summary, a caret, and a switch when it has one (its label, on,
/// enabled, and where its new value goes). True when the head was pressed (to open or close it).
#[allow(clippy::type_complexity)]
fn section_head(ui: &mut Ui, id: Id, glyph: &str, title: &str, summary: &str, open: bool, invalid: bool, switch: Option<(&str, bool, bool, &mut Option<bool>)>) -> bool {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 58.0), Sense::hover());
    let resp = ui.interact(r, id.with("head"), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, theme::radius(16.0), theme::alpha(theme::fg(), if resp.hovered() { 0.07 } else { 0.04 }));
    if invalid {
        p.rect_stroke(r, theme::radius(16.0), egui::Stroke::new(1.0, theme::alpha(theme::DANGER, 0.7)), egui::StrokeKind::Inside);
    }
    let tile = Rect::from_center_size(pos2(r.left() + 30.0, r.center().y), vec2(32.0, 32.0));
    p.rect_filled(tile, theme::radius(10.0), theme::alpha(theme::accent(), 0.12));
    widgets::icon(p, tile.center(), glyph, 16.0, theme::accent());
    let right = if switch.is_some() { 120.0 } else { 44.0 };
    widgets::text_truncated(p, pos2(tile.right() + 12.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(title, 14.0).weight(weight::SEMIBOLD), w - 90.0 - right);
    widgets::text_truncated(p, pos2(tile.right() + 12.0, r.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(summary, 12.0).color(if invalid { theme::DANGER } else { theme::fg_3() }), w - 90.0 - right);
    let caret = pos2(r.right() - 22.0, r.center().y);
    widgets::icon(p, caret, if open { icons::CARET_UP } else { icons::CARET_DOWN }, 14.0, theme::fg_3());
    let mut toggled_now = false;
    if let Some((label, on, enabled, out)) = switch {
        let at = Rect::from_min_size(pos2(r.right() - 100.0, r.center().y - 14.0), vec2(48.0, 28.0));
        let mut su = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(id.with("switch")));
        let mut v = on;
        su.add_enabled_ui(enabled, |su| {
            if widgets::toggle(su, id.with("toggle"), &mut v) {
                *out = Some(v);
                toggled_now = true;
            }
        });
        let _ = label;
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    !toggled_now && widgets::pressed(&ui.interact(r, id.with("head"), Sense::click()))
}

/// A label (and its caption under it) with a switch at the end of the row; true when switched.
fn switch_row(ui: &mut Ui, id_salt: impl egui::AsIdSalt + Copy, label: &str, caption_text: Option<&str>, on: &mut bool) -> bool {
    let w = ui.available_width();
    let text_w = w - 64.0;
    let label_g = ui.painter().layout_job(Txt::new(label, 13.5).weight(weight::MEDIUM).job(text_w));
    let cap_g = caption_text.map(|c| ui.painter().layout_job(Txt::new(c, 12.0).color(theme::fg_3()).line_height(18.0).job(text_w)));
    let h = (label_g.size().y + cap_g.as_ref().map_or(0.0, |g| g.size().y + 2.0)).max(30.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().galley(r.min, label_g.clone(), theme::fg());
    if let Some(g) = cap_g {
        ui.painter().galley(pos2(r.left(), r.top() + label_g.size().y + 2.0), g, theme::fg_3());
    }
    let at = Rect::from_min_size(pos2(r.right() - 48.0, r.top()), vec2(48.0, 28.0));
    let mut su = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(("switch-row", ui.scope_id().with(id_salt))));
    widgets::toggle(&mut su, id_salt, on)
}

/// A whole number typed in a small field labelled `label`, kept within `min..=max`; the new value when it changed.
fn number_field(ui: &mut Ui, id_salt: impl egui::AsIdSalt + Copy, label: &str, value: i64, min: i64, max: i64) -> Option<i64> {
    mini_label_inline(ui, label);
    let key = ui.scope_id().with(("number", id_salt));
    let mut text = ui.ctx().data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| value.to_string());
    let resp = widgets::text_field(ui, id_salt, &mut text, "", 64.0, false);
    if !resp.has_focus() && text.trim().parse::<i64>().ok() != Some(value) {
        text = value.to_string();
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, text.clone()));
    let parsed = text.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| (v.round() as i64).clamp(min, max));
    parsed.filter(|n| *n != value && resp.changed())
}

/// Chips to choose several of `items` (id, name), at most `max`.
fn chips(ui: &mut Ui, id: Id, items: Vec<(String, String)>, chosen: &mut Vec<String>, max: usize) {
    let built: Vec<widgets::Chip> = items.iter().map(|(i, n)| widgets::Chip::new(n).selected(chosen.contains(i)).id_salt((id, i.as_str()))).collect();
    let widths: Vec<f32> = built.iter().map(|c| c.width(ui)).collect();
    let (spots, h) = widgets::flow(&widths, ui.available_width(), 32.0, 8.0);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    for ((chip, at), (item, w)) in built.into_iter().zip(spots).zip(items.iter().zip(widths)) {
        let r = Rect::from_min_size(area.min + at, vec2(w, 32.0));
        if chip.show_at(ui, r).pressed {
            if let Some(i) = chosen.iter().position(|c| *c == item.0) {
                chosen.remove(i);
            } else if chosen.len() < max {
                chosen.push(item.0.clone());
            }
        }
    }
}

/// A field of several lines that grows with its text (no scroll of its own: the dialog's body is the one scroll).
fn multiline(ui: &mut Ui, id: Id, text: &mut String, hint: &str, max: usize, rows: usize) -> egui::Response {
    let font = theme::font(13.5, weight::REGULAR);
    egui::Frame::NONE
        .fill(theme::ink_750())
        .corner_radius(theme::radius(12.0))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .char_limit(max)
                    .font(font.clone())
                    .text_color(theme::fg())
                    .hint_text(egui::RichText::new(hint).color(theme::fg_4()).font(font))
                    .desired_width(ui.available_width())
                    .desired_rows(rows),
            )
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_people_type_it() {
        assert_eq!(parse_clock("20:00"), Some((20, 0)));
        assert_eq!(parse_clock("8:05"), Some((8, 5)));
        assert_eq!(parse_clock("2030"), Some((20, 30)));
        assert_eq!(parse_clock("21h"), Some((21, 0)));
        assert_eq!(parse_clock("21h30"), Some((21, 30)));
        assert_eq!(parse_clock("9"), Some((9, 0)));
        assert_eq!(parse_clock("24:00"), None);
        assert_eq!(parse_clock("12:60"), None);
        assert_eq!(parse_clock("noon"), None);
        assert_eq!(parse_clock(""), None);
    }

    #[test]
    fn the_website_editor_opens_the_draft_in_the_app_s_language() {
        let url = orbiters_i18n::in_language(orbiters_i18n::Language::Fr, || website_editor(Server::Production, "11111111-1111-4111-8111-111111111111"));
        assert_eq!(url, "https://orbiters.cc/fr/community/events?event=11111111-1111-4111-8111-111111111111");
        let url = orbiters_i18n::in_language(orbiters_i18n::Language::En, || website_editor(Server::Production, "e"));
        assert_eq!(url, "https://orbiters.cc/community/events?event=e");
    }
}
