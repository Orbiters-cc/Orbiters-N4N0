//! The composer of a conversation (batch 1201 D round 3, Enzo: "This part is too ugly, make something that looks much more
//! modern and fleshed out"). One rounded bar, as a current messaging app has: how the message goes chosen INSIDE it (a
//! leading chip with its icon and a short word, its menu above it), a picture button and the pictures chosen as small
//! removable thumbnails, the field, the counter only near the limit, Send as a round icon button that is plainly on or off,
//! turning while VRChat answers. Under it a quiet line only when there is something to say: why it cannot go, what went
//! wrong, what VRChat does with the text while typing, else a short word on how messages travel (with "Tell them about N4N0"
//! beside it). Enter sends; the field is one line (VRChat's saved messages hold 64 characters), so there is no Shift+Enter.
//!
//! Of the three designs drawn first (a pill with a leading chip, a pill with three round way icons, a two-row card), the
//! pill with a chip was kept: the way reads as a word, the bar keeps one row like the chat beside it (`batch-1201\D.md`).
//!
//! Pictures (owner, round 3: "add a picture button to be able to join picture(s) to a message"): the composer holds paths
//! only. Nothing is read, made ready or sent until Send ([`crate::controller::invite_picture`]); a thumbnail taken away
//! sends nothing. [`Way::pictures`] is per way: VRChat's photo invite takes one, a boop and an Orbiters message none (batch
//! 1204: text only). The overlay's composer is to adopt [`show`] and these types as they are.
//!
//! Orbiters messages (batch 1204): when the friend runs Orbiters - N4N0 signed in to Orbiters too, [`Way::Message`] is the
//! chip's first way and the one a conversation opens on; the text goes through Orbiters, end to end encrypted, up to 1000
//! characters. Where they cannot get it, the way shows in the menu, off, with why in a few words.

use egui::{pos2, vec2, Align2, CursorIcon, FontId, Id, Key, Rect, Sense, Stroke, TextEdit, Ui, UiBuilder};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{anim, icons, popup, widgets};
use std::path::PathBuf;
use std::sync::Arc;

/// How a message to a friend goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// With an invite request (its message one of VRChat's saved ones).
    #[default]
    Request,
    /// An Orbiters message (batch 1204): text only, through Orbiters, to a friend who has N4N0 too.
    Message,
    /// With an invite into the instance the person is in.
    Invite,
    /// A boop: no text.
    Boop,
}

impl Way {
    pub fn icon(self) -> &'static str {
        match self {
            Way::Request => icons::ENVELOPE_SIMPLE,
            Way::Message => icons::CHAT_TEARDROP_TEXT,
            Way::Invite => icons::PAPER_PLANE_TILT,
            Way::Boop => icons::HAND_WAVING,
        }
    }

    /// Its word on the chip: short.
    pub fn short(self) -> &'static str {
        match self {
            Way::Request => orbiters_i18n::tr_ctx("request invite, short", "Request"),
            Way::Message => orbiters_i18n::tr_ctx("Orbiters message, short", "Message"),
            Way::Invite => tr("Invite"),
            Way::Boop => tr("Boop"),
        }
    }

    /// How many pictures a message that goes this way carries: VRChat's photo invite and photo invite request take one.
    pub fn pictures(self) -> usize {
        match self {
            Way::Request | Way::Invite => 1,
            Way::Boop | Way::Message => 0,
        }
    }
}

/// The ways offered, and whether each can go now (an invite needs an instance to invite into).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ways {
    pub invite: bool,
    /// Orbiters messages: `None` where Orbiters does not carry them (nothing of them shows), else whether this friend can
    /// get them now.
    pub orbiters: Option<bool>,
}

/// What the composer offers for pictures (`None` in [`Props::pictures`]: no picture button, as N4N0's).
#[derive(Clone, Default)]
pub struct Pictures {
    /// Why none can be added now (no VRChat Plus): said when the button is pressed, never after a Send.
    pub why_not: Option<String>,
    /// The thumbnails of the pictures chosen, in their order (`None` while one is read).
    pub thumbs: Vec<Option<egui::TextureHandle>>,
}

/// Where the person asked to take a picture from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The app's own pictures (VRChat's pictures, those kept in Photos & captures).
    Gallery,
    /// A file, with the system's dialog.
    File,
}

/// What the composer shows, made by the conversation.
#[derive(Clone, Default)]
pub struct Props {
    pub salt: String,
    /// The field's placeholder.
    pub placeholder: String,
    /// The ways a message goes (a friend's conversation); none: one way (N4N0's), the bar's mark instead of a chip.
    pub ways: Option<Ways>,
    /// The most characters.
    pub most: Option<usize>,
    /// Nothing can be written or sent, and why.
    pub blocked: Option<String>,
    /// A send is under way.
    pub busy: bool,
    /// The last send: done (its word) or failed (why), for a moment.
    pub done: Option<String>,
    pub failed: Option<String>,
    /// While typing: what happens to the text.
    pub explain: Option<String>,
    /// At rest: how messages travel, and a small action beside it.
    pub idle: Option<String>,
    pub aside: Option<String>,
    pub pictures: Option<Pictures>,
}

/// What the person did this frame.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// Send: the way and the text (the pictures are those still in the composer's list, which the page takes with it).
    pub send: Option<(Way, String)>,
    pub aside: bool,
    /// A picture source was chosen in the picture button's menu.
    pub pick: Option<Source>,
    /// A picture was pasted (Ctrl+V) while the field had the keyboard.
    pub pasted: Option<Arc<egui::ColorImage>>,
    /// The pictures taken away (their paths): nothing of them is sent.
    pub removed: Vec<PathBuf>,
}

const BAR: f32 = 48.0;
const LINE: f32 = 22.0;
const THUMB: f32 = 32.0;
/// How long a hint said on a press stays.
const HINT_FOR: f64 = 4.0;

/// The room the composer takes at the foot of its conversation.
pub fn height() -> f32 {
    BAR + 8.0 + LINE
}

fn font(size: f32) -> FontId {
    theme::font(size, weight::REGULAR)
}

fn bar_id(salt: &str) -> Id {
    Id::unique(("composer", salt))
}

/// Gives the keyboard to the field of the composer of `salt` (the top bar's field had it as Social opened).
pub fn focus(ctx: &egui::Context, salt: &str) {
    ctx.memory_mut(|m| m.request_focus(bar_id(salt).with("field")));
}

/// Says `words` under the composer of `salt` for a moment, in the warning's colour (a picture dropped that cannot go, a
/// press on the picture button without VRChat Plus).
pub fn hint(ctx: &egui::Context, salt: &str, words: impl Into<String>) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(bar_id(salt).with("hint"), (words.into(), now)));
}

/// Maps a composer [`Way`] to the shared [`crate::controller::invite_picture::SendKind`].
pub fn send_kind(way: Way) -> crate::controller::invite_picture::SendKind {
    use crate::controller::invite_picture::SendKind;
    match way {
        Way::Request => SendKind::Request,
        Way::Invite => SendKind::Invite,
        Way::Message => SendKind::OrbitersMessage,
        Way::Boop => SendKind::Boop,
    }
}

/// Whether `chosen` can take another picture going `way` with `pictures` offered; why not, in words, when it cannot.
pub fn can_add(pictures: Option<&Pictures>, way: Way, chosen: usize) -> Result<(), String> {
    let Some(pictures) = pictures else { return Err(String::new()) };
    let vrchat_plus = pictures.why_not.is_none();
    if let Err(denied) = crate::controller::invite_picture::can_attach_picture(send_kind(way), vrchat_plus, false) {
        return Err(pictures.why_not.clone().filter(|_| denied == crate::controller::invite_picture::Denied::NeedsVrchatPlus).unwrap_or_else(|| crate::controller::invite_picture::denied_text(denied).into()));
    }
    match way.pictures() {
        1 if chosen >= 1 => Err(tr("VRChat takes one picture with an invite: take this one away to choose another.").into()),
        most if chosen >= most => Err(tr("No more pictures fit in this message.").into()),
        _ => Ok(()),
    }
}

/// The composer in `rect` (its width, [`height`] tall, from its top). `chosen`: the pictures waiting to go with the
/// message (the page keeps them, by conversation).
pub fn show(ui: &mut Ui, rect: Rect, props: &Props, draft: &mut String, way: &mut Way, chosen: &mut Vec<PathBuf>) -> Outcome {
    let mut out = Outcome::default();
    let ctx = ui.ctx().clone();
    let id = bar_id(&props.salt);
    let now = ctx.input(|i| i.time);
    if let Some(most) = props.most {
        if draft.chars().count() > most {
            *draft = draft.chars().take(most).collect();
        }
    }
    let blocked = props.blocked.is_some();
    let boop = props.ways.is_some() && *way == Way::Boop;
    let invite_off = props.ways.is_some_and(|w| !w.invite) && *way == Way::Invite;
    // The pictures that go with this way (a boop carries none: they wait, unseen, until another way is chosen).
    let carried = if props.pictures.is_some() { chosen.len().min(way.pictures()) } else { 0 };
    let can = !blocked && !props.busy && !invite_off && (boop || !draft.trim().is_empty() || carried > 0);
    let field_id = id.with("field");
    let focused = ctx.memory(|m| m.has_focus(field_id));

    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), BAR));
    let mut p = ui.painter().clone();
    if blocked {
        p.multiply_opacity(0.55);
    }
    // A file carried over the window: the bar says it takes it.
    let dropping = props.pictures.is_some() && !blocked && ctx.input(|i| !i.raw.hovered_files.is_empty());
    let lit = anim::toggle(&ctx, id.with("lit"), (focused || dropping) && !blocked, anim::Spring::SNAPPY);
    let radius = BAR / 2.0;
    p.rect_filled(bar, theme::radius(radius), theme::mix(theme::ink_800(), theme::ink_750(), lit));
    if lit > 0.01 {
        p.rect_stroke(bar, theme::radius(radius), Stroke::new(1.5, theme::alpha(theme::accent(), 0.55 * lit)), egui::StrokeKind::Inside);
    }

    let send_d = 36.0;
    let lead = Rect::from_min_size(pos2(bar.left() + 8.0, bar.center().y - 16.0), vec2(0.0, 32.0));
    let send = Rect::from_center_size(pos2(bar.right() - 6.0 - send_d / 2.0, bar.center().y), vec2(send_d, send_d));
    let counter_at = pos2(send.left() - 10.0, bar.center().y);

    // The leading part: the way's chip, or N4N0's mark.
    let mut lead_right = match props.ways {
        None => {
            let c = pos2(lead.left() + 16.0, lead.center().y);
            crate::chat_bar::panel::n4n0_face(&p, c, 11.0);
            c.x + 18.0
        }
        Some(ways) => {
            // The chip: icon, short word, caret; its menu opens above (the composer is at the foot).
            let label = Txt::new(way.short(), 13.0).weight(weight::SEMIBOLD);
            let w = widgets::text_size(ui, &label).x + 52.0;
            let chip = Rect::from_min_size(lead.min, vec2(w, 32.0));
            let resp = ui.interact(chip, id.with("chip"), if blocked { Sense::hover() } else { Sense::click() }).on_hover_cursor(CursorIcon::PointingHand);
            let hover = anim::toggle(&ctx, id.with("chip-hover"), resp.hovered() || popup::is_open(&ctx, id.with("menu")), anim::Spring::SNAPPY);
            p.rect_filled(chip, theme::radius(16.0), theme::mix(theme::white(0.06), theme::white(0.11), hover));
            widgets::icon(&p, pos2(chip.left() + 16.0, chip.center().y), way.icon(), 14.0, theme::accent());
            widgets::text(&p, pos2(chip.left() + 29.0, chip.center().y), Align2::LEFT_CENTER, &label);
            widgets::icon(&p, pos2(chip.right() - 13.0, chip.center().y), icons::CARET_UP, 11.0, theme::fg_3());
            let mut offered = Vec::new();
            match ways.orbiters {
                Some(true) => offered.push((Way::Message, popup::Item::new(tr("Orbiters message")).icon(Way::Message.icon()).detail(tr("Text, end-to-end encrypted")))),
                Some(false) => offered.push((Way::Message, popup::Item::new(tr("Orbiters message")).icon(Way::Message.icon()).detail(tr("They need N4N0 signed in to Orbiters")).disabled())),
                None => {}
            }
            offered.push((Way::Request, popup::Item::new(tr("Invite request")).icon(Way::Request.icon()).detail(tr("Ask them to invite you, with your message"))));
            offered.push((
                Way::Invite,
                if ways.invite {
                    popup::Item::new(tr("Invite to my instance")).icon(Way::Invite.icon()).detail(tr("Invite them where you are, with your message"))
                } else {
                    popup::Item::new(tr("Invite to my instance")).icon(Way::Invite.icon()).detail(tr("Join an instance first")).disabled()
                },
            ));
            offered.push((Way::Boop, popup::Item::new(tr("Boop")).icon(Way::Boop.icon()).detail(tr("No text, just a boop"))));
            let (order, items): (Vec<Way>, Vec<popup::Item<'_>>) = offered.into_iter().unzip();
            let selected = order.iter().position(|w| w == way);
            let width = popup::list_width(ui, &items).max(240.0);
            if let Some(i) = popup::list_from(&ctx, id.with("menu"), chip, resp.clicked() && !blocked, &items, selected, width) {
                *way = order[i];
            }
            chip.right() + 6.0
        }
    };

    // The picture button and the pictures chosen (not for a boop, nor an Orbiters message).
    if let (Some(pictures), true) = (&props.pictures, way.pictures() > 0) {
        let r = Rect::from_min_size(pos2(lead_right, bar.center().y - 16.0), vec2(32.0, 32.0));
        let resp = ui.interact(r, id.with("picture"), if blocked { Sense::hover() } else { Sense::click() }).on_hover_cursor(CursorIcon::PointingHand);
        let allowed = can_add(Some(pictures), *way, chosen.len());
        let open = popup::is_open(&ctx, id.with("picture-menu"));
        let hover = anim::toggle(&ctx, id.with("picture-hover"), resp.hovered() || open, anim::Spring::SNAPPY);
        p.circle_filled(r.center(), 16.0 * (0.92 + 0.08 * hover), theme::white(0.11 * hover));
        let tint = if allowed.is_ok() { theme::mix(theme::fg_2(), theme::fg(), hover) } else { theme::fg_4() };
        widgets::icon(&p, r.center(), icons::IMAGE, 17.0, tint);
        let resp = resp.on_hover_text(match &allowed {
            Ok(()) => tr("Add a picture (or paste or drop one here)").to_string(),
            Err(why) => why.clone(),
        });
        let pressed = resp.clicked() && !blocked;
        if pressed {
            if let Err(why) = &allowed {
                hint(&ctx, &props.salt, why.clone());
            }
        }
        let items = [
            popup::Item::new(tr("Your VRChat pictures")).icon(icons::IMAGES).detail(tr("From Photos & captures")),
            popup::Item::new(tr("Choose a file…")).icon(icons::FOLDER_OPEN).detail(tr("PNG, JPEG or WebP")),
        ];
        let width = popup::list_width(ui, &items).max(220.0);
        match popup::list_from(&ctx, id.with("picture-menu"), r, pressed && allowed.is_ok(), &items, None, width) {
            Some(0) => out.pick = Some(Source::Gallery),
            Some(_) => out.pick = Some(Source::File),
            None => {}
        }
        lead_right = r.right() + 6.0;
        // The pictures chosen: a thumbnail each, its cross takes it away.
        let mut gone = None;
        for (i, path) in chosen.iter().enumerate().take(carried) {
            let t = Rect::from_min_size(pos2(lead_right, bar.center().y - THUMB / 2.0), vec2(THUMB, THUMB));
            match pictures.thumbs.get(i).cloned().flatten() {
                Some(tex) => orbiters_ui::feedback::cover(&p, t, [12.0; 4], &tex, 1.0, 1.0),
                None => {
                    p.rect_filled(t, theme::radius(12.0), theme::white(0.08));
                    widgets::icon(&p, t.center(), icons::IMAGE, 14.0, theme::fg_3());
                }
            }
            let x = Rect::from_center_size(pos2(t.right() - 1.0, t.top() + 1.0), vec2(16.0, 16.0));
            let xr = ui.interact(x.expand(2.0), id.with(("picture-remove", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Take this picture away"));
            p.circle_filled(x.center(), 8.0, if xr.hovered() { theme::fg() } else { theme::ink_600() });
            widgets::icon(&p, x.center(), icons::X, 9.0, if xr.hovered() { theme::ink_900() } else { theme::fg() });
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            ui.interact(t, id.with(("picture-thumb", i)), Sense::hover()).on_hover_text(name);
            if xr.clicked() && !props.busy {
                gone = Some(i);
            }
            lead_right = t.right() + 8.0;
        }
        if let Some(i) = gone {
            out.removed.push(chosen.remove(i));
        }
    }

    // The counter, only near the limit.
    let mut right = send.left() - 8.0;
    if let (Some(most), false) = (props.most, boop) {
        let n = draft.chars().count();
        if n * 4 >= most * 3 {
            let txt = Txt::new(format!("{n}/{most}"), 11.5).mono().color(if n >= most { theme::WARN } else { theme::fg_3() });
            let w = widgets::text_size(ui, &txt).x;
            widgets::text(&p, counter_at, Align2::RIGHT_CENTER, &txt);
            right = counter_at.x - w - 10.0;
        }
    }

    // The field (a boop has none: what it does, in its place).
    let field = Rect::from_min_max(pos2(lead_right, bar.top() + 6.0), pos2(right.max(lead_right + 40.0), bar.bottom() - 6.0));
    if boop {
        widgets::text_truncated(&p, pos2(field.left() + 2.0, field.center().y), Align2::LEFT_CENTER, &Txt::new(props.placeholder.clone(), 14.0).color(theme::fg_3()), field.width());
    } else {
        let mut fu = ui.new_child(UiBuilder::new().max_rect(field).id_salt((props.salt.as_str(), "field")));
        fu.add_enabled_ui(!blocked, |ui| {
            let hint = egui::RichText::new(props.placeholder.clone()).color(theme::fg_4()).font(font(14.0));
            let edit = TextEdit::singleline(draft).id(field_id).frame(egui::Frame::NONE).hint_text(hint).font(font(14.0)).text_color(theme::fg()).margin(vec2(2.0, 0.0)).align(Align2::LEFT_CENTER).desired_width(field.width());
            let resp = ui.add_sized(field.size(), edit);
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter && can {
                out.send = Some((*way, draft.trim().to_string()));
            }
        });
        // A picture pasted while the field has the keyboard (egui hands it over when the clipboard holds no text).
        if focused && props.pictures.is_some() {
            out.pasted = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::PasteImage(image) = e { Some(image.clone()) } else { None }));
        }
    }

    // Send: plainly on or off, turning while it goes.
    let resp = ui.interact(send, id.with("send"), if can { Sense::click() } else { Sense::hover() });
    let hover = anim::toggle(&ctx, id.with("send-hover"), can && resp.hovered(), anim::Spring::SNAPPY);
    let fill = if can { theme::mix(theme::accent(), theme::white(1.0), 0.12 * hover) } else { theme::white(0.07) };
    p.circle_filled(send.center(), send_d / 2.0 * (1.0 + 0.04 * hover), fill);
    if props.busy {
        let t = anim::time(&ctx) as f32;
        let a0 = t * 6.0;
        let pts: Vec<egui::Pos2> = (0..=16).map(|k| a0 + k as f32 * 0.28).map(|a| send.center() + vec2(a.cos(), a.sin()) * 9.0).collect();
        p.add(egui::Shape::line(pts, Stroke::new(2.2, theme::fg_2())));
        ctx.request_repaint();
    } else {
        let glyph = if boop { Way::Boop.icon() } else { icons::PAPER_PLANE_TILT };
        widgets::icon(&p, send.center(), glyph, 16.0, if can { theme::on_accent() } else { theme::fg_4() });
    }
    let label = if boop { tr("Boop") } else { tr("Send") };
    let resp = resp.on_hover_text(label);
    if can {
        resp.clone().on_hover_cursor(CursorIcon::PointingHand);
    }
    if resp.clicked() && can {
        out.send = Some((*way, if boop { String::new() } else { draft.trim().to_string() }));
    }
    if out.send.is_some() && !boop {
        draft.clear();
    }

    // The quiet line under the bar, only when there is something to say.
    let line_y = bar.bottom() + 8.0 + LINE / 2.0;
    let said = ctx.data(|d| d.get_temp::<(String, f64)>(id.with("hint"))).filter(|(_, at)| now - at < HINT_FOR);
    if said.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
    let (words, color, glyph) = if let Some(f) = &props.failed {
        (Some(f.clone()), theme::WARN, Some(icons::WARNING))
    } else if let Some(b) = &props.blocked {
        (Some(b.clone()), theme::WARN, Some(icons::INFO))
    } else if let Some((h, _)) = said {
        (Some(h), theme::WARN, Some(icons::INFO))
    } else if let Some(d) = &props.done {
        (Some(d.clone()), theme::OK, Some(icons::CHECK))
    } else if invite_off {
        (Some(tr("You're in no instance VRChat can invite to now: join one, then invite.").to_string()), theme::WARN, Some(icons::INFO))
    } else if dropping {
        (Some(tr("Drop the picture to send it with your message.").to_string()), theme::fg_2(), Some(icons::IMAGE))
    } else if carried > 0 && !boop {
        (Some(tr("The picture goes with it, made smaller and without its details (place, camera).").to_string()), theme::fg_3(), Some(icons::IMAGE))
    } else if focused || !draft.is_empty() || boop {
        (props.explain.clone(), theme::fg_3(), None)
    } else {
        (props.idle.clone(), theme::fg_4(), None)
    };
    let mut x = bar.left() + 16.0;
    if let Some(g) = glyph {
        widgets::icon(ui.painter(), pos2(x + 6.0, line_y), g, 12.0, color);
        x += 18.0;
    }
    let mut room = bar.right() - x - 8.0;
    if let (Some(aside), true) = (&props.aside, !focused && draft.is_empty() && carried == 0 && props.failed.is_none() && props.blocked.is_none()) {
        let txt = Txt::new(aside.clone(), 12.0).weight(weight::MEDIUM).color(theme::accent());
        let w = widgets::text_size(ui, &txt).x;
        let r = Rect::from_min_size(pos2(bar.right() - 16.0 - w, line_y - 9.0), vec2(w, 18.0));
        let resp = ui.interact(r, id.with("aside"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let txt = if resp.hovered() { txt.color(theme::fg()) } else { txt };
        widgets::text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &txt);
        out.aside = resp.clicked();
        room = r.left() - x - 16.0;
    }
    if let Some(words) = words {
        let txt = Txt::new(words.clone(), 12.0).color(color);
        let whole = widgets::text_size(ui, &txt).x <= room;
        widgets::text_truncated(ui.painter(), pos2(x, line_y), Align2::LEFT_CENTER, &txt, room);
        // Cut short (a long reason from VRChat): all of it on pointing.
        if !whole {
            ui.interact(Rect::from_min_size(pos2(x, line_y - 9.0), vec2(room, 18.0)), id.with("line"), Sense::hover()).on_hover_text(words);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_composer_fits_its_room() {
        assert!(height() >= BAR + LINE);
    }

    #[test]
    fn a_way_says_what_it_is_in_a_word() {
        for w in [Way::Request, Way::Message, Way::Invite, Way::Boop] {
            assert!(!w.short().is_empty() && w.short().chars().count() <= 14, "{w:?}");
        }
    }

    #[test]
    fn a_picture_is_offered_only_where_it_can_go_and_says_why_not() {
        let open = Pictures::default();
        assert_eq!(can_add(Some(&open), Way::Request, 0), Ok(()));
        assert_eq!(can_add(Some(&open), Way::Invite, 0), Ok(()));
        assert!(can_add(Some(&open), Way::Request, 1).is_err(), "VRChat takes one per invite");
        assert!(can_add(Some(&open), Way::Boop, 0).is_err(), "a boop carries none");
        assert!(can_add(Some(&open), Way::Message, 0).is_err(), "an Orbiters message carries text only (batch 1204)");
        assert!(can_add(None, Way::Request, 0).is_err(), "no button where pictures are not offered");
        let no_plus = Pictures { why_not: Some("needs VRChat Plus".into()), ..Default::default() };
        assert_eq!(can_add(Some(&no_plus), Way::Request, 0), Err("needs VRChat Plus".into()), "said before anything is chosen");
    }
}
