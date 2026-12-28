//! The account's own note about someone, written in a small window over the page (batch 1260, owner: "Make it easy to add and edit a
//! note on a friend"): from the note on their row, their profile's card, and their menu. VRChat keeps the note, for the account
//! alone. It shows at once where notes show; when VRChat does not take it, the window is back with what was written and why.

use super::{launcher, Cx};
use egui::{pos2, vec2, Align2, Id, Key, Pos2, Rect, Ui, UiBuilder};
use orbiters_core::launcher::{Action, Notice, SentKind, NOTE_MAX};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};
use orbiters_ui::{anim, icons, popup};

/// The note being written.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    person: String,
    name: String,
    at: Pos2,
    opened: u64,
    /// What it says so far, and what it said.
    text: String,
    before: String,
    /// Why VRChat did not take it, when it is back for that.
    refused: Option<String>,
}

/// A note on its way to VRChat, until it is known that it stayed.
#[derive(Clone, Debug, PartialEq)]
struct Sent {
    note: Open,
    at: f64,
    /// What the service had last said before.
    said: Option<Notice>,
    /// The new note was on show already: the one before again means that it did not stay.
    shown: bool,
}

/// How long the answer about a note is waited for.
const ANSWER_FOR: f64 = 90.0;
const WIDTH: f32 = 360.0;
const FIELD_H: f32 = 132.0;

fn open_id() -> Id {
    Id::unique("friend-note")
}

fn sent_id() -> Id {
    Id::unique("friend-note-sent")
}

/// Opens the note about `person`, called `name`, that says `text` now, at `at`.
pub fn open(ctx: &egui::Context, person: &str, name: &str, text: &str, at: Pos2) {
    let o = Open { person: person.into(), name: name.into(), at, opened: ctx.cumulative_pass_nr(), text: text.trim().into(), before: text.trim().into(), refused: None };
    ctx.data_mut(|d| d.insert_temp(open_id(), Some(o)));
}

/// Screenshots: a note VRChat refused, back with what was written.
pub fn stand_in_refused(ctx: &egui::Context, person: &str, name: &str, text: &str, at: Pos2) {
    let refused = Some(tr("VRChat did not take the change. Try again in a moment.").to_string());
    put(ctx, Some(Open { person: person.into(), name: name.into(), at, opened: ctx.cumulative_pass_nr(), text: text.into(), before: String::new(), refused }));
}

/// Whether a note is being written.
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Option<Open>>(open_id())).flatten().is_some()
}

fn put(ctx: &egui::Context, open: Option<Open>) {
    ctx.data_mut(|d| d.insert_temp(open_id(), open));
}

/// Whether the note `sent` did not stay, by what the launcher says now: the words for it (none: it is gone without any).
fn came_back(sent: &mut Sent, notice: Option<&Notice>, note_now: Option<&str>) -> Option<Option<String>> {
    if let Some(Notice::Failed { to, action: SentKind::Note, text }) = notice.filter(|n| Some(*n) != sent.said.as_ref()) {
        if *to == sent.note.person {
            return Some(Some(text.clone()));
        }
    }
    let now = note_now?.trim();
    if now == sent.note.text.trim() {
        sent.shown = true;
        None
    } else {
        (sent.shown && now == sent.note.before).then_some(None)
    }
}

/// The note as the lists have it now.
fn note_now(state: &launcher::State, person: &str) -> Option<String> {
    state.data.friend(person).or_else(|| state.data.profile.as_ref().map(|p| &p.friend).filter(|f| f.id == person)).map(|f| f.note.clone())
}

/// Draws the note being written (once a frame, whatever page shows), and brings back one VRChat did not take.
pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut launcher::State) {
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    let sent = ctx.data(|d| d.get_temp::<Option<Sent>>(sent_id())).flatten();
    if let Some(mut sent) = sent {
        let now = note_now(state, &sent.note.person);
        let back = came_back(&mut sent, state.data.notice.as_ref(), now.as_deref());
        let over = back.is_some() || clock - sent.at > ANSWER_FOR;
        if let Some(why) = back.filter(|_| !is_open(&ctx)) {
            let refused = why.unwrap_or_else(|| tr("VRChat did not take the change. Try again in a moment.").to_string());
            put(&ctx, Some(Open { opened: ctx.cumulative_pass_nr(), refused: Some(refused), ..sent.note.clone() }));
        }
        ctx.data_mut(|d| d.insert_temp(sent_id(), (!over).then_some(sent)));
    }
    let Some(mut o) = ctx.data(|d| d.get_temp::<Option<Open>>(open_id())).flatten() else { return };
    if !state.writes_notes() {
        put(&ctx, None);
        return;
    }
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - 32.0);
    let refused = o.refused.as_ref().map(|why| ui.painter().layout_job(Txt::new(why, 12.5).color(theme::REC).line_height(17.0).job(width - 40.0)));
    let refused_h = refused.as_ref().map_or(0.0, |g| g.size().y + 10.0);
    let height = 20.0 + 48.0 + FIELD_H + refused_h + 14.0 + 34.0 + 20.0;
    let min = pos2((o.at.x - 24.0).clamp(16.0, (screen.right() - width - 16.0).max(16.0)), (o.at.y + 8.0).clamp(16.0, (screen.bottom() - height - 16.0).max(16.0)));
    let rect = Rect::from_min_size(min, vec2(width, height));
    let (mut save, mut done) = (false, false);
    orbiters_ui::front::area(&ctx, open_id(), egui::Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        widgets::panel(ui.painter(), rect, 18.0);
        let inner = rect.shrink(20.0);
        let p = ui.painter().clone();
        widgets::text_truncated(&p, pos2(inner.left(), inner.top() + 9.0), Align2::LEFT_CENTER, &Txt::new(orbiters_i18n::tr!("Note about {name}", name = o.name), 16.0).weight(weight::SEMIBOLD), inner.width() - 40.0);
        widgets::text_truncated(&p, pos2(inner.left(), inner.top() + 31.0), Align2::LEFT_CENTER, &Txt::new(tr("Only you see it, in VRChat too."), 12.5).color(theme::fg_3()), inner.width() - 40.0);
        let close = Rect::from_center_size(pos2(inner.right() - 12.0, inner.top() + 10.0), vec2(30.0, 30.0));
        if widgets::activated(&IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(30.0, 14.0).id_salt("friend-note-close").show_at(ui, close)) {
            done = true;
        }
        let mut y = inner.top() + 48.0;
        let field = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), FIELD_H));
        let resp = editor(ui, field, &mut o.text);
        if ctx.cumulative_pass_nr() <= o.opened + 1 || ctx.memory(|m| m.focused().is_none()) {
            resp.request_focus();
        }
        y = field.bottom();
        if let Some(g) = &refused {
            p.galley(pos2(inner.left(), y + 10.0), g.clone(), theme::REC);
            y += refused_h;
        }
        y += 14.0;
        let changed = o.text.trim() != o.before || o.refused.is_some();
        let takes_away = o.text.trim().is_empty() && !o.before.is_empty();
        let button = Button::new(if takes_away { tr("Remove the note") } else { tr("Save") }).variant(Variant::Primary).size(Size::Sm).enabled(changed).id_salt("friend-note-save");
        let w = button.desired_width(ui);
        let at = Rect::from_min_size(pos2(inner.right() - w, y), vec2(w, 34.0));
        save |= widgets::activated(&button.show_at(ui, at)) && changed;
        let cancel = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("friend-note-cancel");
        let cw = cancel.desired_width(ui);
        done |= widgets::activated(&cancel.show_at(ui, Rect::from_min_size(pos2(at.left() - 8.0 - cw, y), vec2(cw, 34.0))));
        let left = NOTE_MAX - o.text.chars().count().min(NOTE_MAX);
        if left <= 60 {
            let ink = if left == 0 { theme::WARN } else { theme::fg_3() };
            widgets::text(&p, pos2(inner.left(), at.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_i18n::tr_n("{count} character left", "{count} characters left", left as u64), 12.0).color(ink));
        }
        save |= changed && ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
    });
    if save {
        let text = o.text.trim().to_string();
        let sent = Sent { note: Open { text: text.clone(), refused: None, ..o.clone() }, at: clock, said: state.data.notice.clone(), shown: false };
        ctx.data_mut(|d| d.insert_temp(sent_id(), Some(sent)));
        state.act(cx, clock, Action::SetNote { to: o.person.clone(), note: text });
        done = true;
    }
    let outside = ctx.cumulative_pass_nr() > o.opened + 1 && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)));
    // (A press beside it does not throw away what was written.)
    let unsaved = o.text.trim() != o.before || o.refused.is_some();
    if done || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) || (outside && !unsaved && !popup::any_open(&ctx)) {
        put(&ctx, None);
    } else {
        put(&ctx, Some(o));
    }
}

/// The note's field: several lines, as many characters as VRChat takes.
fn editor(ui: &mut Ui, rect: Rect, text: &mut String) -> egui::Response {
    let p = ui.painter().clone();
    p.rect_filled(rect, theme::radius(12.0), theme::ink_750());
    p.rect_stroke(rect, theme::radius(12.0), egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.8)), egui::StrokeKind::Outside);
    let inner = rect.shrink2(vec2(12.0, 10.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    let font = theme::font(13.5, weight::REGULAR);
    egui::ScrollArea::vertical()
        .id_salt("friend-note-scroll")
        .max_height(inner.height())
        .show(&mut child, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(Id::unique("friend-note-field"))
                    .frame(egui::Frame::NONE)
                    .char_limit(NOTE_MAX)
                    .font(font.clone())
                    .text_color(theme::fg())
                    .hint_text(egui::RichText::new(tr("Where you met, what to remember…")).color(theme::fg_4()).font(font))
                    .desired_width(inner.width())
                    .desired_rows(6),
            )
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(text: &str, before: &str, said: Option<Notice>) -> Sent {
        let note = Open { person: "usr_a".into(), name: "Nova".into(), at: Pos2::ZERO, opened: 0, text: text.into(), before: before.into(), refused: None };
        Sent { note, at: 0.0, said, shown: false }
    }

    /// A note VRChat refused comes back with its words; one that stays does not, nor for what was said of another one.
    #[test]
    fn only_a_note_that_did_not_stay_comes_back() {
        let failed = |to: &str, why: &str| Notice::Failed { to: to.into(), action: SentKind::Note, text: why.into() };
        let mut s = sent("new", "old", None);
        assert_eq!(came_back(&mut s, None, Some("old")), None, "not on show yet");
        assert_eq!(came_back(&mut s, None, Some("new")), None);
        assert_eq!(came_back(&mut s, Some(&failed("usr_b", "no")), Some("new")), None, "about someone else");
        assert_eq!(came_back(&mut s, Some(&Notice::Failed { to: "usr_a".into(), action: SentKind::Boop, text: "no".into() }), Some("new")), None, "a boop's");
        assert_eq!(came_back(&mut s, Some(&failed("usr_a", "Too many requests")), Some("old")), Some(Some("Too many requests".into())));
        // The same words as the time before: the old note is back all the same.
        let mut s = sent("new", "old", Some(failed("usr_a", "no")));
        assert_eq!(came_back(&mut s, Some(&failed("usr_a", "no")), Some("new")), None);
        assert_eq!(came_back(&mut s, Some(&failed("usr_a", "no")), Some("old")), Some(None));
    }
}
