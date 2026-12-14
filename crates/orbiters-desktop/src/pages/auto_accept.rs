//! "Auto-Accept requests" (batch 1215, owner: "be able to right click on a friend a chose to auto accept his invite request.
//! There will be a button "Auto-Accept requests" that will open a modal with: forever / for a certain amount of time; when I
//! have a certain status; when more than x players are present in the instance; when less than x players are present in the
//! instance; when a given list of players are present in the instance I'm in; when a given list of players are absent in the
//! instance I'm in").
//!
//! One dialog, opened from a friend's menu (that friend chosen), from the Automation tab's New (nobody yet) and its Edit (the
//! rule as kept). Its Save sends the rule to the tray service, which keeps and runs it (`controller/automations.rs`); every
//! condition switched on must hold, and the service never invites on what it cannot check.

use super::Cx;
use crate::controller::automations::Command;
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::launcher::{Friend, Status};
use orbiters_i18n::{tr, tr_n};
use orbiters_n4n0_core::automations::{self, Act, Condition, Person, Rule, SetBy, Trigger};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Chip, IconButton, SegOption, Variant};

/// How long a rule lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lasting {
    Forever,
    /// For this many minutes from Save.
    Minutes(u32),
    /// Until this moment (Unix seconds): an edited rule keeps its end.
    Until(i64),
}

/// The lengths offered, in minutes.
pub const LENGTHS: [u32; 8] = [30, 60, 120, 240, 480, 1440, 4320, 10080];

/// A length's name ("2 hours").
pub fn length_name(minutes: u32) -> String {
    match minutes {
        m if m % 1440 == 0 && m >= 10080 => tr_n("{count} week", "{count} weeks", u64::from(m / 10080)),
        m if m % 1440 == 0 => tr_n("{count} day", "{count} days", u64::from(m / 1440)),
        m if m % 60 == 0 => tr_n("{count} hour", "{count} hours", u64::from(m / 60)),
        m => tr_n("{count} minute", "{count} minutes", u64::from(m)),
    }
}

/// What the dialog holds while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    /// The dialog's serial (a new one opens a new dialog).
    pub serial: u64,
    /// What it grew out of.
    pub origin: Rect,
    /// The rule edited; 0: a new one.
    pub id: u64,
    pub from: Vec<Person>,
    pub lasting: Lasting,
    pub status_on: bool,
    pub statuses: Vec<Status>,
    pub more_on: bool,
    pub more: u32,
    pub fewer_on: bool,
    pub fewer: u32,
    pub with_on: bool,
    pub with: Vec<Person>,
    pub without_on: bool,
    pub without: Vec<Person>,
    /// The three search fields: who, with, without.
    pub search: [String; 3],
}

impl Editor {
    fn blank(serial: u64, origin: Rect) -> Self {
        Editor {
            serial,
            origin,
            id: 0,
            from: Vec::new(),
            lasting: Lasting::Forever,
            status_on: false,
            statuses: vec![Status::JoinMe],
            more_on: false,
            more: 1,
            fewer_on: false,
            fewer: 8,
            with_on: false,
            with: Vec::new(),
            without_on: false,
            without: Vec::new(),
            search: Default::default(),
        }
    }

    /// The dialog over `rule` as kept.
    pub fn of(rule: &Rule, serial: u64, origin: Rect) -> Self {
        let mut e = Editor::blank(serial, origin);
        e.id = rule.id;
        e.from = rule.people().to_vec();
        e.lasting = rule.until.map_or(Lasting::Forever, Lasting::Until);
        for c in &rule.conditions {
            match c {
                Condition::MyStatus { any_of } => (e.status_on, e.statuses) = (true, any_of.clone()),
                Condition::MoreThan { players } => (e.more_on, e.more) = (true, *players),
                Condition::FewerThan { players } => (e.fewer_on, e.fewer) = (true, *players),
                Condition::Present { people } => (e.with_on, e.with) = (true, people.clone()),
                Condition::Absent { people } => (e.without_on, e.without) = (true, people.clone()),
            }
        }
        e
    }

    /// The rule Save sends at `now` (Unix seconds); the service numbers a new one and says who made it.
    pub fn rule(&self, now: i64) -> Rule {
        let mut conditions = Vec::new();
        if self.status_on {
            conditions.push(Condition::MyStatus { any_of: automations::STATUSES.iter().copied().filter(|s| self.statuses.contains(s)).collect() });
        }
        if self.more_on {
            conditions.push(Condition::MoreThan { players: self.more });
        }
        if self.fewer_on {
            conditions.push(Condition::FewerThan { players: self.fewer });
        }
        if self.with_on {
            conditions.push(Condition::Present { people: self.with.clone() });
        }
        if self.without_on {
            conditions.push(Condition::Absent { people: self.without.clone() });
        }
        let until = match self.lasting {
            Lasting::Forever => None,
            Lasting::Minutes(m) => Some(now + i64::from(m) * 60),
            Lasting::Until(at) => Some(at),
        };
        Rule {
            id: self.id,
            account: String::new(),
            trigger: Trigger::InviteRequest { from: self.from.clone() },
            conditions,
            act: Act::InviteToMyInstance,
            until,
            by: SetBy::Me,
            made_at: now,
            paused: false,
            last_acted: None,
            acted: 0,
        }
    }
}

fn editor_id() -> Id {
    Id::unique("auto-accept-editor")
}

fn put(ctx: &egui::Context, e: Option<Editor>) {
    ctx.data_mut(|d| d.insert_temp(editor_id(), e));
}

fn get(ctx: &egui::Context) -> Option<Editor> {
    ctx.data(|d| d.get_temp::<Option<Editor>>(editor_id())).flatten()
}

fn serial(ctx: &egui::Context) -> u64 {
    let id = Id::unique("auto-accept-serial");
    let n = ctx.data(|d| d.get_temp::<u64>(id)).unwrap_or(0) + 1;
    ctx.data_mut(|d| d.insert_temp(id, n));
    n
}

/// Opens the dialog for `friend` (a friend's menu), growing out of `origin`.
pub fn open_for(ctx: &egui::Context, friend: &Friend, origin: Rect) {
    let mut e = Editor::blank(serial(ctx), origin);
    e.from = vec![Person::new(&friend.id, &friend.name)];
    put(ctx, Some(e));
}

/// Opens it with nobody chosen yet (the Automation tab's New).
pub fn open_new(ctx: &egui::Context, origin: Rect) {
    let e = Editor::blank(serial(ctx), origin);
    put(ctx, Some(e));
}

/// Opens it on `rule` (the Automation tab's Edit).
pub fn open_edit(ctx: &egui::Context, rule: &Rule, origin: Rect) {
    let e = Editor::of(rule, serial(ctx), origin);
    put(ctx, Some(e));
}

/// Changes the open dialog's choices (screenshots).
pub fn stage(ctx: &egui::Context, f: impl FnOnce(&mut Editor)) {
    if let Some(mut e) = get(ctx) {
        f(&mut e);
        put(ctx, Some(e));
    }
}

/// The people a list can name: the friends, then whoever else is in the instance now (by the game's log), the account
/// itself never.
fn candidates(cx: &Cx) -> Vec<Person> {
    let me = cx.snap.launcher.me.as_ref().map(|m| m.id.clone()).unwrap_or_default();
    let mut out: Vec<Person> = cx.snap.launcher.friends.iter().filter(|f| automations::is_user_id(&f.id)).map(|f| Person::new(&f.id, &f.name)).collect();
    for (id, name) in &cx.snap.vrchat.world.players {
        if automations::is_user_id(id) && *id != me && !out.iter().any(|p| p.id == *id) {
            out.push(Person::new(id, name));
        }
    }
    out
}

/// A paragraph of wrapped text, `width` wide.
pub(super) fn para(ui: &mut Ui, text: &str, size: f32, color: egui::Color32) {
    let width = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, size).color(color).line_height(size + 6.0).job(width));
    let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

pub(super) fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(14.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(text, 13.5).weight(weight::SEMIBOLD));
    ui.add_space(6.0);
}

/// A switch with its words: the condition it turns on.
fn switch_row(ui: &mut Ui, salt: &str, on: &mut bool, label: &str) {
    let width = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
    let mut t = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.left(), r.center().y - 14.0), vec2(52.0, 28.0))));
    widgets::toggle(&mut t, ("auto-accept-on", salt), on);
    let color = if *on { theme::fg() } else { theme::fg_2() };
    widgets::text_truncated(ui.painter(), pos2(r.left() + 62.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(label, 13.5).color(color), width - 62.0);
}

/// A number with − and +, from `low` to `high`.
fn stepper(ui: &mut Ui, salt: &str, value: &mut u32, low: u32, high: u32, unit: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let left = r.left() + 62.0;
    let minus = Rect::from_min_size(pos2(left, r.top() + 2.0), vec2(32.0, 32.0));
    if widgets::activated(&IconButton::new(icons::MINUS, tr("Fewer")).size(32.0, 14.0).backdrop(theme::control()).id_salt(("auto-accept-minus", salt)).show_at(ui, minus)) && *value > low {
        *value -= 1;
    }
    let n = Txt::new(value.to_string(), 15.0).weight(weight::SEMIBOLD);
    widgets::text(ui.painter(), pos2(minus.right() + 24.0, r.center().y), Align2::CENTER_CENTER, &n);
    let plus = Rect::from_min_size(pos2(minus.right() + 48.0, r.top() + 2.0), vec2(32.0, 32.0));
    if widgets::activated(&IconButton::new(icons::PLUS, tr("More")).size(32.0, 14.0).backdrop(theme::control()).id_salt(("auto-accept-plus", salt)).show_at(ui, plus)) && *value < high {
        *value += 1;
    }
    widgets::text_truncated(ui.painter(), pos2(plus.right() + 12.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(unit, 13.0).color(theme::fg_3()), r.right() - plus.right() - 12.0);
}

/// The people of a list as chips (each with its ×), and a field that finds more among `all`. Whether it changed.
pub(super) fn people(ui: &mut Ui, salt: &str, list: &mut Vec<Person>, search: &mut String, all: &[Person], hint: &str, indent: f32) -> bool {
    let mut changed = false;
    let width = ui.available_width() - indent;
    if !list.is_empty() {
        let chips: Vec<Chip<'_>> = list.iter().map(|p| Chip::new(&p.name).person(None).removable(true).id_salt((salt, p.id.as_str()))).collect();
        let widths: Vec<f32> = chips.iter().map(|c| c.width(ui)).collect();
        let (offsets, h) = widgets::flow(&widths, width, 32.0, 6.0);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let mut removed = None;
        for (i, chip) in chips.into_iter().enumerate() {
            let r = Rect::from_min_size(area.min + vec2(indent, 0.0) + offsets[i], vec2(widths[i].min(width), 32.0));
            if chip.show_at(ui, r).removed {
                removed = Some(i);
            }
        }
        if let Some(i) = removed {
            list.remove(i);
            changed = true;
        }
        ui.add_space(8.0);
    }
    let (fr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let mut field = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(fr.left() + indent, fr.top()), vec2(width, 36.0))));
    widgets::search_field(&mut field, ("auto-accept-search", salt), search, hint, width);
    let q = search.trim().to_lowercase();
    if !q.is_empty() && list.len() < automations::PEOPLE_MOST {
        let found: Vec<&Person> = all.iter().filter(|p| !list.iter().any(|l| l.id == p.id) && p.name.to_lowercase().contains(&q)).take(5).collect();
        if found.is_empty() {
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            widgets::text(ui.painter(), pos2(r.left() + indent + 4.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Nobody by that name among your friends or here"), 12.5).color(theme::fg_3()));
        }
        for p in found {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
            let row = Rect::from_min_max(pos2(r.left() + indent, r.top()), r.max);
            if resp.hovered() {
                ui.painter().rect_filled(row, theme::radius(10.0), theme::white(0.05));
            }
            widgets::icon(ui.painter(), pos2(row.left() + 16.0, row.center().y), icons::PLUS, 13.0, theme::accent());
            widgets::text_truncated(ui.painter(), pos2(row.left() + 34.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(&p.name, 13.5), row.width() - 40.0);
            if widgets::activated(&resp.on_hover_cursor(egui::CursorIcon::PointingHand)) {
                list.push(p.clone());
                search.clear();
                changed = true;
            }
        }
    }
    changed
}

/// Draws the dialog while it is open (once a frame, over whatever page shows).
pub fn show(ui: &mut Ui, cx: &mut Cx) {
    let ctx = ui.ctx().clone();
    let Some(mut e) = get(&ctx) else { return };
    let id = Id::unique(("auto-accept-dialog", e.serial));
    let now = crate::controller::unix_ms() as i64 / 1000;
    let all = candidates(cx);
    let mut save = false;
    let mut cancel = false;
    let rule = e.rule(now);
    let ready = rule.valid();
    let signed_in = matches!(cx.snap.launcher.source, orbiters_core::launcher::Source::SignedIn { .. });
    let subtitle = if e.id == 0 { tr("Invites them into your instance when they ask") } else { tr("Edit this automation") };
    let response = Dialog::new(id, e.origin, tr("Auto-Accept requests")).glyph(icons::MAGIC_WAND).subtitle(subtitle).width(560.0).footer(true).show(&ctx, |ui, part| match part {
        Part::Body => {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            heading(ui, tr("From"));
            people(ui, "from", &mut e.from, &mut e.search[0], &all, tr("Add a friend"), 0.0);
            heading(ui, tr("For how long"));
            let mut timed = e.lasting != Lasting::Forever;
            let options = [SegOption::new(false, tr("Forever")), SegOption::new(true, tr("For a time"))];
            if widgets::segmented(ui, "auto-accept-lasting", &mut timed, &options, true) {
                e.lasting = if timed { Lasting::Minutes(60) } else { Lasting::Forever };
            }
            if timed {
                ui.add_space(8.0);
                let mut names: Vec<String> = LENGTHS.iter().map(|m| length_name(*m)).collect();
                let mut values: Vec<Lasting> = LENGTHS.iter().map(|m| Lasting::Minutes(*m)).collect();
                if let Lasting::Until(at) = e.lasting {
                    names.insert(0, tr!("Until {time}", time = crate::words::local_time_unix(at.max(0) as u64)));
                    values.insert(0, Lasting::Until(at));
                }
                let chosen = values.iter().position(|v| *v == e.lasting).unwrap_or(0);
                let items: Vec<orbiters_ui::popup::Item<'_>> = names.iter().map(|n| orbiters_ui::popup::Item::new(n)).collect();
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(280.0), 36.0), Sense::hover());
                if let Some(i) = orbiters_ui::popup::dropdown(ui, "auto-accept-length", r, &names[chosen], &items, Some(chosen), true) {
                    e.lasting = values[i];
                }
            }
            heading(ui, tr("Only when"));
            para(ui, tr("Every condition switched on must be true. When one cannot be checked, nobody is invited."), 12.5, theme::fg_3());
            ui.add_space(6.0);
            switch_row(ui, "status", &mut e.status_on, tr("My status is"));
            if e.status_on {
                let chips: Vec<(Status, Chip<'_>)> = automations::STATUSES
                    .iter()
                    .map(|s| (*s, Chip::new(automations::status_name(*s)).icon(icons::CIRCLE).tone(crate::shared_marks::status_color(*s)).selected(e.statuses.contains(s)).id_salt(("auto-accept-status", *s as u8))))
                    .collect();
                let widths: Vec<f32> = chips.iter().map(|(_, c)| c.width(ui)).collect();
                let (offsets, h) = widgets::flow(&widths, ui.available_width() - 62.0, 32.0, 6.0);
                let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h + 8.0), Sense::hover());
                for (i, (status, chip)) in chips.into_iter().enumerate() {
                    let r = Rect::from_min_size(area.min + vec2(62.0, 4.0) + offsets[i], vec2(widths[i], 32.0));
                    if chip.show_at(ui, r).pressed {
                        if let Some(at) = e.statuses.iter().position(|x| *x == status) {
                            e.statuses.remove(at);
                        } else {
                            e.statuses.push(status);
                        }
                    }
                }
            }
            switch_row(ui, "more", &mut e.more_on, tr("More players than"));
            if e.more_on {
                stepper(ui, "more", &mut e.more, 0, automations::PLAYERS_MOST - 1, tr("in my instance, me included"));
            }
            switch_row(ui, "fewer", &mut e.fewer_on, tr("Fewer players than"));
            if e.fewer_on {
                stepper(ui, "fewer", &mut e.fewer, 1, automations::PLAYERS_MOST + 1, tr("in my instance, me included"));
            }
            switch_row(ui, "with", &mut e.with_on, tr("These players are in my instance"));
            if e.with_on {
                people(ui, "with", &mut e.with, &mut e.search[1], &all, tr("Add someone"), 62.0);
                ui.add_space(4.0);
            }
            switch_row(ui, "without", &mut e.without_on, tr("These players are not in my instance"));
            if e.without_on {
                people(ui, "without", &mut e.without, &mut e.search[2], &all, tr("Add someone"), 62.0);
                ui.add_space(4.0);
            }
            ui.add_space(14.0);
            if !signed_in {
                para(ui, tr("Sign in to VRChat in Settings first: automations answer with your VRChat account."), 12.5, theme::WARN);
            } else if let Err(why) = ready {
                para(ui, why, 12.5, theme::fg_3());
            } else {
                para(ui, tr("Runs in the background, also with this window closed. What it does shows in the Automation tab."), 12.5, theme::fg_3());
            }
            ui.add_space(6.0);
        }
        Part::Footer => {
            let ok = ready.is_ok() && signed_in;
            let b = Button::new(if e.id == 0 { tr("Turn on") } else { tr("Save") }).icon(icons::CHECK).variant(Variant::Primary).enabled(ok).id_salt("auto-accept-save").show(ui);
            if widgets::activated_fresh(&b) && ok {
                save = true;
            }
            ui.add_space(8.0);
            if Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("auto-accept-cancel").show(ui).clicked() {
                cancel = true;
            }
        }
    });
    if save {
        cx.ctl.automations(Command::Save { rule });
        dialog::close(&ctx, id);
    } else if cancel {
        dialog::close(&ctx, id);
    }
    if response.closed {
        put(&ctx, None);
    } else {
        put(&ctx, Some(e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";
    const MOSS: &str = "usr_00000000-0000-4000-8000-0000000000b2";

    /// Each switch adds its condition; the lengths end where chosen; an edited rule opens as kept and saves the same.
    #[test]
    fn the_dialog_makes_the_rule_it_shows() {
        let mut e = Editor::blank(1, Rect::NOTHING);
        e.from = vec![Person::new(KIRA, "Kira")];
        let plain = e.rule(1_000);
        assert!(plain.conditions.is_empty() && plain.until.is_none() && plain.valid().is_ok(), "forever, no condition");
        e.lasting = Lasting::Minutes(120);
        e.status_on = true;
        e.statuses = vec![Status::AskMe, Status::JoinMe];
        (e.more_on, e.more, e.fewer_on, e.fewer) = (true, 2, true, 9);
        (e.with_on, e.with) = (true, vec![Person::new(MOSS, "Moss")]);
        let r = e.rule(1_000);
        assert_eq!(r.until, Some(1_000 + 7_200));
        assert_eq!(r.conditions[0], Condition::MyStatus { any_of: vec![Status::JoinMe, Status::AskMe] }, "in VRChat's order");
        assert_eq!(r.conditions.len(), 4);
        assert!(r.valid().is_ok());
        let kept = Rule { id: 7, until: Some(9_999), ..r.clone() };
        let again = Editor::of(&kept, 2, Rect::NOTHING);
        assert_eq!(again.lasting, Lasting::Until(9_999));
        let saved = again.rule(5_000);
        assert_eq!((saved.id, saved.until, saved.conditions.clone()), (7, Some(9_999), kept.conditions.clone()));
        // Switched on with nobody in it: not ready.
        e.without_on = true;
        assert!(e.rule(1_000).valid().is_err());
    }

    #[test]
    fn every_length_has_a_name_in_every_language() {
        for m in LENGTHS {
            for language in orbiters_i18n::Language::TRANSLATED {
                // French writes "30 minutes" as English does: the hours, days and weeks are what tell.
                if m < 60 && language == orbiters_i18n::Language::Fr {
                    continue;
                }
                assert_ne!(orbiters_i18n::in_language(language, || length_name(m)), length_name(m), "{language:?} {m}");
            }
        }
        assert_eq!(length_name(4320), "3 days");
        assert_eq!(length_name(10080), "1 week");
    }
}
