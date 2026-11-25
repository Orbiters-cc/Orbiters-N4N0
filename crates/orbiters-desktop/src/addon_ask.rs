//! What an agent asks the person, in front of them: a card of the window's toasts (bottom right, the same panel), up for a
//! minute while it waits. The question itself stays in Settings (pages/experimental/integrated.rs) for as long as it lasts.

use crate::addon::shown::{Command, Consent, Request};
use crate::backend::Ctl;
use egui::{pos2, vec2, Align2, Context, Id, Order, Rect, Sense};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

/// How long a question is up in front (Unix seconds).
const UP_FOR_S: u64 = 60;
const WIDTH: f32 = 380.0;
const MARGIN: f32 = 20.0;

/// The question up now: the oldest that waits, for its first minute.
pub fn up(consent: &Consent, now_s: u64) -> Option<&Request> {
    consent.requests.iter().find(|r| now_s < r.at + UP_FOR_S)
}

/// The files a question is about that its card has room for: with more, it is answered where all of them are seen.
const ITEMS: usize = 4;

/// Whether the card shows everything `request` is about, and so may be answered in it.
fn whole(request: &Request) -> bool {
    request.items.len() <= ITEMS
}

/// The window's card, `lift` above its corner; how high it is (nothing up: 0), and whether they want to see all of it.
pub fn window(ctx: &Context, ctl: &Ctl, consent: &Consent, lift: f32) -> (f32, bool) {
    let Some(request) = up(consent, orbiters_core::visited::now()) else { return (0.0, false) };
    let mut look = false;
    let screen = ctx.content_rect();
    let id = Id::unique(("orbiters-addon-ask", request.id));
    let enter = anim::spring_from(ctx, id.with("enter"), [0.0], [1.0], Spring::BOUNCY)[0];
    let mut height = 0.0;
    orbiters_ui::front::area(ctx, id, Order::Foreground, false).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        let words = ui.painter().layout_job(Txt::new(request.about.as_str(), 13.5).line_height(19.0).job(WIDTH - 32.0 - 34.0));
        let items: Vec<_> = request.items.iter().filter(|_| whole(request)).map(|i| ui.painter().layout_job(Txt::new(crate::pages::experimental::item_line(i), 11.5).color(theme::fg_2()).line_height(16.0).job(WIDTH - 32.0 - 34.0))).collect();
        let below = if items.is_empty() { 0.0 } else { items.iter().map(|g| g.size().y).sum::<f32>() + 6.0 };
        height = words.size().y + below + 96.0;
        let base = Rect::from_min_size(pos2(screen.right() - MARGIN - WIDTH, screen.bottom() - MARGIN - lift - height), vec2(WIDTH, height));
        let rect = Rect::from_center_size(base.center() + vec2(60.0 * (1.0 - enter), 0.0), base.size() * (0.92 + 0.08 * enter.min(1.0)));
        let mut p = ui.painter().clone();
        p.multiply_opacity(enter.clamp(0.0, 1.0));
        // The card itself takes the clicks around its buttons (nothing under it is pressed through it).
        ui.interact(rect, id.with("card"), Sense::click());
        widgets::panel(&p, rect, 16.0);
        widgets::icon(&p, pos2(rect.left() + 28.0, rect.top() + 25.0), icons::FLASK, 18.0, theme::accent());
        widgets::text_truncated(&p, pos2(rect.left() + 48.0, rect.top() + 25.0), Align2::LEFT_CENTER, &Txt::new(tr("An agent asks you"), 15.5).weight(weight::SEMIBOLD), WIDTH - 64.0);
        let mut item_y = rect.top() + 44.0 + words.size().y + 6.0;
        p.galley(pos2(rect.left() + 48.0, rect.top() + 44.0), words, theme::fg());
        for item in items {
            let h = item.size().y;
            p.galley(pos2(rect.left() + 48.0, item_y), item, theme::fg_2());
            item_y += h;
        }
        // More than it has room for: said yes to only where they all are.
        let seen = if whole(request) { tr("Allow once").to_string() } else { tr!("See all {count}", count = request.items.len()) };
        let allow = Button::new(&seen).variant(Variant::Primary).size(Size::Sm).id_salt(("ask-allow", request.id));
        let refuse = Button::new(tr("Refuse")).variant(Variant::Secondary).size(Size::Sm).id_salt(("ask-refuse", request.id));
        let (aw, rw) = (allow.desired_width(ui), refuse.desired_width(ui));
        let y = rect.bottom() - 14.0 - 32.0;
        let at = Rect::from_min_size(pos2(rect.right() - 16.0 - aw, y), vec2(aw, 32.0));
        if allow.show_at(ui, at).clicked() {
            if whole(request) {
                ctl.bridge_command(Command::Answer { request: request.id, allow: true });
            } else {
                look = true;
            }
        }
        if refuse.show_at(ui, Rect::from_min_size(pos2(at.left() - 8.0 - rw, y), vec2(rw, 32.0))).clicked() {
            ctl.bridge_command(Command::Answer { request: request.id, allow: false });
        }
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
    (height + 12.0, look)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon::shown::Class;

    #[test]
    fn a_question_is_in_front_for_a_minute_and_the_oldest_first() {
        let request = |id, at| Request { id, class: Class::Publish, about: "x".into(), items: Vec::new(), at };
        let consent = Consent { requests: vec![request(1, 1000), request(2, 1030)], ..Default::default() };
        assert_eq!(up(&consent, 1010).map(|r| r.id), Some(1));
        assert_eq!(up(&consent, 1065).map(|r| r.id), Some(2));
        assert_eq!(up(&consent, 1095), None);
        assert_eq!(up(&Consent::default(), 0), None);
        // Everything it is about is in the card, or it is not answered there.
        let of = |n: usize| Request { items: vec![Default::default(); n], ..request(1, 1000) };
        assert!(whole(&of(0)) && whole(&of(ITEMS)) && !whole(&of(ITEMS + 1)));
    }
}
