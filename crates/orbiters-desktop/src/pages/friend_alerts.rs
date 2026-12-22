//! "Notify when…" and the Notifications list (batch 1201 C round 3, Enzo: "do 'Notify when ..' and then let the user choose a
//! status type and / or for the status text to 'contains ..' a certain string. Then there should be an easy way to see all of
//! those pending notifs to disable them if the user changes his mind").
//!
//! Both are popovers over the window (never a scroll area inside the page's): the editor opens from a friend row's right-press
//! menu ([`super::friend_menu`]), the list from the bell at the top of the friends column, the same column on Home and on Social.
//! Every alert is one of N4N0's friend alerts (`controller/friend_watch.rs`): the assistant's "tell me when Kira goes blue"
//! and these are one list, told the same way (the system's notification, the headset's band).
//!
//! A friend's status text is their own words: it is compared with the owner's words in the service, never shown here.

use super::Cx;
use crate::controller::friend_watch::{self, Command};
use egui::{pos2, vec2, Align2, Id, Pos2, Rect, Sense, Ui};
use orbiters_core::launcher::Friend;
use orbiters_i18n::{tr, tr_ctx, tr_n};
use orbiters_n4n0_core::watches::{self, When};
use orbiters_ui::popup;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};
use orbiters_ui::icons;

/// What the editor holds while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    pub friend: String,
    pub name: String,
    /// The state chosen ([`When::Any`]: none).
    pub when: When,
    pub words: String,
    pub every: bool,
    /// Where it opens (the right press).
    pub at: Pos2,
    /// The frame it opened on: the press that opened it does not close it.
    pub opened: u64,
    /// The alert it edits (the Automation tab's Edit, batch 1215): put away when the edited one is kept.
    pub replace: Option<u64>,
}

/// The states the editor offers, in their order: none, then VRChat's own, then a joinable instance.
pub const STATES: [When; 8] = [When::Any, When::Online, When::JoinMe, When::Active, When::AskMe, When::Busy, When::Offline, When::InWorld];

/// A state's name in the editor's choice.
pub fn state_name(when: When) -> String {
    match when {
        When::Any => tr("Any state").into(),
        When::Online => tr("Comes online").into(),
        When::JoinMe => tr!("Blue ({status})", status = tr_ctx("vrchat status", "Join me")),
        When::Active => tr!("Green ({status})", status = tr_ctx("vrchat status", "Online")),
        When::AskMe => tr!("Orange ({status})", status = tr_ctx("vrchat status", "Ask me")),
        When::Busy => tr!("Red ({status})", status = tr_ctx("vrchat status", "Busy")),
        When::Offline => tr("Goes offline").into(),
        When::InWorld => tr("In a joinable instance").into(),
        When::Public => tr("In a public instance").into(),
        When::WithMe => tr("In your instance").into(),
    }
}

/// What Save sends, when the editor asks for something (a state, or words, or both).
pub fn command_of(editor: &Editor) -> Option<Command> {
    let contains = watches::cleaned_contains(&editor.words);
    (editor.when != When::Any || contains.is_some()).then(|| Command::Watch { friend: editor.friend.clone(), when: editor.when, contains, every: editor.every })
}

fn list_open(ctx: &egui::Context) -> Option<(Rect, u64)> {
    ctx.data(|d| d.get_temp::<Option<(Rect, u64)>>(list_id())).flatten()
}

fn close_list(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(list_id(), None::<(Rect, u64)>));
}

fn editor_id() -> Id {
    Id::unique("friend-alert-editor")
}

fn list_id() -> Id {
    Id::unique("friend-alerts-list")
}

fn automation_id() -> Id {
    Id::unique("friend-alerts-open-automation")
}

/// Whether the list's "All automations" was pressed (the window opens the Automation tab, which shows only once there is
/// one: b1216/shell [5]). Taken once.
pub fn take_open_automation(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(automation_id())).unwrap_or(false)
}

/// Opens the editor for `friend`, where the right press was.
pub fn open_editor(ctx: &egui::Context, friend: &Friend, at: Pos2) {
    let editor = Editor { friend: friend.id.clone(), name: friend.name.clone(), when: When::Online, words: String::new(), every: true, at, opened: ctx.cumulative_pass_nr(), replace: None };
    ctx.data_mut(|d| d.insert_temp(editor_id(), Some(editor)));
}

/// Opens the editor on an alert as kept (the Automation tab's Edit): Save keeps the edited one in its place.
pub fn open_edit(ctx: &egui::Context, watch: &watches::Watch, at: Pos2) {
    let opened = ctx.cumulative_pass_nr();
    let editor = Editor { friend: watch.friend.clone(), name: watch.name.clone(), when: watch.when, words: watch.contains.clone().unwrap_or_default(), every: watch.every, at, opened, replace: Some(watch.id) };
    ctx.data_mut(|d| d.insert_temp(editor_id(), Some(editor)));
}

/// Opens the Notifications list, under `anchor` (the bell).
pub fn open_list(ctx: &egui::Context, anchor: Rect) {
    // The frame read before the memory is locked for writing: the context cannot be read while it is (a read inside it deadlocks).
    let opened = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(list_id(), Some((anchor, opened))));
}

/// Pending items at the top of the friends column, including active alerts.
pub fn bell(ui: &mut Ui, cx: &Cx, rect: Rect) {
    let count = friend_watch::pending(cx.snap);
    let button = IconButton::new(icons::CLOCK, orbiters_i18n::mark("Pending items")).size(rect.width(), 15.0).id_salt("friend-alerts-bell");
    let pressed = widgets::activated(&button.show_at(ui, rect));
    if count > 0 {
        widgets::count_badge_colored(ui.painter(), pos2(rect.right() - 4.0, rect.top() + 5.0), count, theme::fg_2(), theme::ink_800());
    }
    if pressed {
        if list_open(ui.ctx()).is_some() {
            close_list(ui.ctx());
        } else {
            open_list(ui.ctx(), rect);
        }
    }
}

/// The small bell on a friend's row that has alerts (`rect`: their picture).
pub fn row_mark(p: &egui::Painter, picture: Rect, fill: egui::Color32) {
    let at = pos2(picture.right() - 2.0, picture.top() + 3.0);
    p.circle_filled(at, 8.5, fill);
    p.circle_filled(at, 7.0, theme::ink_800());
    widgets::icon(p, at, icons::BELL, 10.5, theme::accent());
}

/// Draws the editor and the list while they are open (once a frame, from the friends column).
pub fn show(ui: &mut Ui, cx: &Cx, launcher: &mut super::launcher::State) {
    editor(ui, cx);
    list(ui, cx, launcher);
}

/// Whether a press this frame fell outside `rect`, a frame after `opened`.
fn pressed_outside(ctx: &egui::Context, rect: Rect, opened: u64) -> bool {
    ctx.cumulative_pass_nr() > opened + 1 && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)))
}

fn editor(ui: &mut Ui, cx: &Cx) {
    let ctx = ui.ctx().clone();
    let Some(mut e) = ctx.data(|d| d.get_temp::<Option<Editor>>(editor_id())).flatten() else { return };
    let screen = ctx.content_rect();
    let size = vec2(380.0_f32.min(screen.width() - 32.0), 330.0);
    let min = pos2((e.at.x - size.x + 20.0).clamp(16.0, screen.right() - size.x - 16.0), (e.at.y + 8.0).clamp(16.0, screen.bottom() - size.y - 16.0));
    let rect = Rect::from_min_size(min, size);
    let mut close = false;
    let mut save = None;
    orbiters_ui::front::area(&ctx, editor_id(), egui::Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        widgets::panel(ui.painter(), rect, 18.0);
        let inner = rect.shrink(20.0);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        let ui = &mut child;
        let p = ui.painter().clone();
        widgets::text_truncated(&p, pos2(inner.left(), inner.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(tr!("Notify when {name}…", name = e.name), 16.0).weight(weight::SEMIBOLD), inner.width());
        // The state, then the words, then once or every time.
        let label = |y: f32, text: &str| widgets::text(&p, pos2(inner.left(), y), Align2::LEFT_CENTER, &Txt::caps(text));
        label(inner.top() + 44.0, tr("Status"));
        let names: Vec<String> = STATES.iter().map(|w| state_name(*w)).collect();
        let items: Vec<popup::Item<'_>> = names.iter().map(|n| popup::Item::new(n)).collect();
        let chosen = STATES.iter().position(|w| *w == e.when).unwrap_or(0);
        let drop = Rect::from_min_size(pos2(inner.left(), inner.top() + 58.0), vec2(inner.width(), 36.0));
        if let Some(i) = popup::dropdown(ui, "friend-alert-state", drop, &names[chosen], &items, Some(chosen), true) {
            e.when = STATES[i];
        }
        label(inner.top() + 114.0, tr("Status text contains"));
        let mut field = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(inner.left(), inner.top() + 128.0), vec2(inner.width(), 36.0))));
        widgets::text_field(&mut field, "friend-alert-words", &mut e.words, tr("Any words, or leave empty"), inner.width(), false);
        if e.words.chars().count() > watches::CONTAINS_MOST {
            e.words = e.words.chars().take(watches::CONTAINS_MOST).collect();
        }
        let both = tr("With a status chosen too, both must be true.");
        widgets::text(&p, pos2(inner.left(), inner.top() + 180.0), Align2::LEFT_CENTER, &Txt::new(both, 12.0).color(theme::fg_3()));
        let every_row = Rect::from_min_size(pos2(inner.left(), inner.top() + 200.0), vec2(inner.width(), 36.0));
        widgets::text(&p, pos2(every_row.left(), every_row.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Every time (else only once)"), 13.5));
        let mut toggle = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(every_row.right() - 52.0, every_row.top()), every_row.max)));
        widgets::toggle(&mut toggle, "friend-alert-every", &mut e.every);
        // Save only when it asks for something.
        let ready = command_of(&e);
        let row = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 36.0), vec2(inner.width(), 36.0));
        let save_button = Button::new(tr("Save")).icon(icons::BELL).variant(Variant::Primary).size(Size::Sm).enabled(ready.is_some()).hint(tr("Choose a status or type words first")).id_salt("friend-alert-save");
        let w = save_button.desired_width(ui);
        if save_button.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 32.0))).clicked() {
            save = ready;
        }
        let cancel = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("friend-alert-cancel");
        let cw = cancel.desired_width(ui);
        if cancel.show_at(ui, Rect::from_min_size(pos2(row.right() - w - 8.0 - cw, row.top()), vec2(cw, 32.0))).clicked() {
            close = true;
        }
    });
    let dropdown_open = popup::any_open(&ctx);
    if save.is_some() || close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || (!dropdown_open && pressed_outside(&ctx, rect, e.opened)) {
        if let Some(command) = save {
            // The edited alert goes first: the new one may take its number.
            if let Some(id) = e.replace {
                cx.ctl.friend_watch(Command::Remove { id });
            }
            cx.ctl.friend_watch(command);
        }
        ctx.data_mut(|d| d.insert_temp(editor_id(), None::<Editor>));
    } else {
        ctx.data_mut(|d| d.insert_temp(editor_id(), Some(e)));
    }
}

fn list(ui: &mut Ui, cx: &Cx, launcher: &mut super::launcher::State) {
    let ctx = ui.ctx().clone();
    let Some((anchor, opened)) = list_open(&ctx) else { return };
    let snap = cx.snap;
    let watches = &snap.friend_watch.watches;
    let screen = ctx.content_rect();
    let width = 440.0_f32.min(screen.width() - 32.0);
    let rows = watches.len().max(1) as f32;
    let height = (132.0 + rows * 64.0).min(screen.height() - anchor.bottom() - 24.0).max(188.0);
    let base = Rect::from_min_size(pos2((anchor.right() - width).max(16.0), anchor.bottom() + 8.0), vec2(width, height));
    let pop = popup::popover(&ctx, list_id(), anchor, base, true);
    let mut done = false;
    orbiters_ui::front::area(&ctx, list_id(), egui::Order::Foreground, true).fixed_pos(pop.rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(pop.rect.size());
        ui.multiply_opacity(pop.opacity);
        widgets::panel(ui.painter(), pop.rect, 18.0);
        let inner = pop.rect.shrink(18.0);
        let p = ui.painter().clone();
        let on = friend_watch::pending(snap);
        widgets::text(&p, pos2(inner.left(), inner.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(tr("Notifications"), 16.0).weight(weight::SEMIBOLD));
        let sub = if watches.is_empty() { tr("None yet: right-click a friend, Notify when…").to_string() } else { tr_n("{count} on", "{count} on", on as u64) };
        widgets::text_truncated(&p, pos2(inner.left(), inner.top() + 32.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), inner.width() - 40.0);
        let close = Rect::from_center_size(pos2(inner.right() - 14.0, inner.top() + 14.0), vec2(30.0, 30.0));
        if widgets::activated(&IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(30.0, 14.0).id_salt("friend-alerts-close").show_at(ui, close)) {
            done = true;
        }
        // The one list: it scrolls in this popover, which is over the page, never inside its scroll.
        let area = Rect::from_min_max(pos2(inner.left(), inner.top() + 54.0), pos2(inner.right(), inner.bottom() - 34.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::ScrollArea::vertical().id_salt("friend-alerts-rows").max_height(area.height()).show(&mut child, |ui| {
            for w in watches {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
                let name = snap.launcher.friends.iter().find(|f| f.id == w.friend).map_or(w.name.as_str(), |f| f.name.as_str());
                let ink = if w.on { theme::fg() } else { theme::fg_3() };
                let p = ui.painter();
                let pic = Rect::from_min_size(pos2(row.left() + 1.0, row.center().y - 19.0), vec2(38.0, 38.0));
                if ui.is_rect_visible(row) {
                    super::launcher::people_picture(p, pic, launcher, &[(w.friend.as_str(), name)], icons::BELL, w.on);
                }
                let (x, room) = (pic.right() + 12.0, row.width() - 110.0 - 51.0);
                widgets::text_truncated(p, pos2(x, row.top() + 16.0), Align2::LEFT_CENTER, &Txt::new(name, 14.0).weight(weight::MEDIUM).color(ink), room);
                let line = format!("{} · {}", w.waits(), if w.every { tr("Every time") } else { tr("Once") });
                widgets::text_truncated(p, pos2(x, row.top() + 36.0), Align2::LEFT_CENTER, &Txt::new(line, 12.0).color(theme::fg_3()), room);
                let delete = Rect::from_center_size(pos2(row.right() - 18.0, row.center().y), vec2(32.0, 32.0));
                if widgets::activated(&IconButton::new(icons::TRASH, orbiters_i18n::mark("Delete")).size(32.0, 15.0).id_salt(("friend-alert-delete", w.id)).show_at(ui, delete)) {
                    cx.ctl.friend_watch(Command::Remove { id: w.id });
                }
                let mut switch = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(row.right() - 96.0, row.center().y - 14.0), vec2(52.0, 28.0))));
                let mut is_on = w.on;
                if widgets::toggle(&mut switch, ("friend-alert-on", w.id), &mut is_on) {
                    cx.ctl.friend_watch(Command::Switch { id: w.id, on: is_on });
                }
                widgets::separator(ui);
            }
        });
        let how = match crate::system_notice::reach() {
            // A Mac has no headset of ours (Mac round 2).
            crate::system_notice::Reach::Yes if cfg!(target_os = "macos") => tr("Told by a notification of this computer."),
            crate::system_notice::Reach::Yes => tr("Told by a notification of this computer, and in the headset."),
            _ => tr("Told in this window."),
        };
        // Every automation (auto-accept rules too) and where new ones are made: the Automation tab (b1216/shell [5]).
        let all = Button::new(tr("All automations")).icon(icons::MAGIC_WAND).variant(Variant::Ghost).size(Size::Sm).id_salt("friend-alerts-automation");
        let aw = all.desired_width(ui);
        let at = Rect::from_min_size(pos2(inner.right() - aw, inner.bottom() - 8.0 - 16.0), vec2(aw, 32.0));
        if widgets::activated(&all.show_at(ui, at)) {
            ctx.data_mut(|d| d.insert_temp(automation_id(), true));
            done = true;
        }
        widgets::text_truncated(&p, pos2(inner.left(), inner.bottom() - 8.0), Align2::LEFT_CENTER, &Txt::new(how, 12.0).color(theme::fg_3()), at.left() - inner.left() - 12.0);
    });
    if done || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || (!popup::any_open(&ctx) && pressed_outside(&ctx, pop.rect, opened) && !anchor.contains(ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default())) {
        close_list(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opening the list and the editor never reads the context inside its own lock (the first press on the bell froze the window
    /// before: a read of the frame inside `data_mut`); both open, read back, and close.
    #[test]
    fn the_list_and_the_editor_open_without_a_deadlock() {
        let ctx = &egui::Context::default();
        open_list(ctx, Rect::from_min_size(Pos2::ZERO, vec2(32.0, 32.0)));
        assert!(list_open(ctx).is_some());
        close_list(ctx);
        assert!(list_open(ctx).is_none());
        open_editor(ctx, &Friend { id: "usr_pebble".into(), name: "Pebble".into(), ..Default::default() }, Pos2::ZERO);
        assert!(ctx.data(|d| d.get_temp::<Option<Editor>>(editor_id())).flatten().is_some_and(|e| e.friend == "usr_pebble"));
    }

    /// The editor sends a state, words, or both, once or every time; it asks for something, or Save stays off.
    #[test]
    fn the_editor_asks_for_a_state_or_words() {
        let base = Editor { friend: "usr_pebble".into(), name: "Pebble".into(), when: When::JoinMe, words: String::new(), every: true, at: Pos2::ZERO, opened: 0, replace: None };
        assert_eq!(command_of(&base), Some(Command::Watch { friend: "usr_pebble".into(), when: When::JoinMe, contains: None, every: true }));
        let words = Editor { when: When::Any, words: "  late  gaming ".into(), every: false, ..base.clone() };
        assert_eq!(command_of(&words), Some(Command::Watch { friend: "usr_pebble".into(), when: When::Any, contains: Some("late gaming".into()), every: false }));
        assert_eq!(command_of(&Editor { when: When::Any, words: "   ".into(), ..base.clone() }), None, "nothing asked: Save stays off");
        // Every state offered has its own name in every language.
        for language in orbiters_i18n::Language::TRANSLATED {
            for when in STATES {
                assert_ne!(orbiters_i18n::in_language(language, || state_name(when)), state_name(when), "{language:?} {when:?}");
            }
        }
        assert!(STATES.contains(&When::InWorld), "a joinable instance is offered");
    }
}
