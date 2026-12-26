//! Toasts: short messages that spring in at the bottom right, count down with a thin gradient bar, and leave
//! on their own (errors stay longer). Clicking one dismisses it. One said again while it shows gets no second card: its
//! time starts again, it pulses once and counts ("×3"). One with a button always has its own card, for its button is
//! about its own thing (two pictures deleted keep two Undos).

use crate::anim::{self, Spring};
use crate::theme::{self, Txt};
use crate::{icons, widgets};
use egui::{pos2, vec2, Context, CursorIcon, Id, Order, Rect, Sense};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Info,
    Success,
    Warning,
    Error,
}

impl Kind {
    fn icon(self) -> (&'static str, egui::Color32) {
        match self {
            Kind::Info => (icons::INFO, theme::CYAN),
            Kind::Success => (icons::CHECK_CIRCLE, theme::OK),
            Kind::Warning => (icons::WARNING, theme::WARN),
            Kind::Error => (icons::X_CIRCLE, theme::DANGER),
        }
    }

    fn lifetime(self) -> f64 {
        if self == Kind::Error {
            7.0
        } else {
            4.2
        }
    }
}

struct Toast {
    id: u64,
    kind: Kind,
    message: String,
    /// When it was said (the last time): its countdown starts there.
    born: f64,
    /// How often it was said since its card came up.
    times: u32,
    leaving: Option<f64>,
    action: Option<(String, std::sync::Arc<dyn Fn() + Send + Sync>)>,
}

impl Toast {
    fn life(&self) -> f64 {
        if self.action.is_some() { self.kind.lifetime().max(7.5) } else { self.kind.lifetime() }
    }

    /// Still up at `now`: neither leaving nor past its time (a window that was not drawn for a while has not noticed yet).
    fn stands(&self, now: f64) -> bool {
        self.leaving.is_none() && now - self.born < self.life()
    }
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
    next: u64,
}

const WIDTH: f32 = 380.0;
const LEAVE: f64 = 0.18;
/// How long a card pulses when it is said again.
const PULSE: f64 = 0.5;

/// Where [`post`] leaves its toasts for the window's [`Toasts`].
fn posted_id() -> Id {
    Id::unique("orbiters-toast-posted")
}

/// A toast asked for from wherever a context is (a page's menu that copied something): the window's [`Toasts`] shows it at
/// its next [`Toasts::show`].
pub fn post(ctx: &Context, kind: Kind, message: impl Into<String>) {
    let message = message.into();
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<(Kind, String)>>(posted_id()).push((kind, message)));
    ctx.request_repaint();
}

/// What [`post`] left and nobody showed yet (tests).
pub fn posted(ctx: &Context) -> Vec<(Kind, String)> {
    ctx.data(|d| d.get_temp::<Vec<(Kind, String)>>(posted_id())).unwrap_or_default()
}

impl Toasts {
    pub fn push(&mut self, ctx: &Context, kind: Kind, message: impl Into<String>) {
        self.push_inner(ctx, kind, message.into(), None);
    }

    /// Shows a toast with a button (e.g. "Open folder") that runs `on_click` and dismisses the toast when pressed.
    pub fn push_action(
        &mut self,
        ctx: &Context,
        kind: Kind,
        message: impl Into<String>,
        label: impl Into<String>,
        on_click: impl Fn() + Send + Sync + 'static,
    ) {
        self.push_inner(ctx, kind, message.into(), Some((label.into(), std::sync::Arc::new(on_click))));
    }

    fn push_inner(&mut self, ctx: &Context, kind: Kind, message: String, action: Option<(String, std::sync::Arc<dyn Fn() + Send + Sync>)>) {
        let now = anim::time(ctx);
        ctx.request_repaint();
        if action.is_none() {
            if let Some(t) = self.items.iter_mut().find(|t| t.action.is_none() && t.kind == kind && t.message == message && t.stands(now)) {
                t.born = now;
                t.times = t.times.saturating_add(1);
                return;
            }
        }
        self.next += 1;
        self.items.push(Toast { id: self.next, kind, message, born: now, times: 1, leaving: None, action });
        // Keep the four said last, the others leave.
        let mut alive: Vec<&mut Toast> = self.items.iter_mut().filter(|t| t.leaving.is_none()).collect();
        alive.sort_by(|a, b| a.born.total_cmp(&b.born));
        let over = alive.len().saturating_sub(4);
        for t in alive.into_iter().take(over) {
            t.leaving = Some(now);
        }
    }

    /// Lets the toasts with one of these messages go now (they were about something that ended: an account that left).
    pub fn retract(&mut self, ctx: &Context, messages: &[String]) {
        let now = anim::time(ctx);
        for t in self.items.iter_mut().filter(|t| t.leaving.is_none() && messages.contains(&t.message)) {
            t.leaving = Some(now);
        }
        ctx.request_repaint();
    }

    pub fn show(&mut self, ctx: &Context) {
        if let Some(posted) = ctx.data_mut(|d| d.remove_temp::<Vec<(Kind, String)>>(posted_id())) {
            for (kind, message) in posted {
                self.push(ctx, kind, message);
            }
        }
        let now = anim::time(ctx);
        for t in &mut self.items {
            if t.leaving.is_none() && !t.stands(now) {
                t.leaving = Some(now);
            }
        }
        self.items.retain(|t| t.leaving.is_none_or(|l| now - l < LEAVE));
        if self.items.is_empty() {
            return;
        }
        let screen = ctx.content_rect();
        let mut dismissed = Vec::new();
        let mut fired: Vec<std::sync::Arc<dyn Fn() + Send + Sync>> = Vec::new();
        crate::front::area(ctx, Id::unique("orbiters-toasts"), Order::Foreground, false).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
            let mut bottom = screen.bottom() - 20.0;
            for t in self.items.iter().rev() {
                let (glyph, color) = t.kind.icon();
                let text = Txt::new(orbiters_i18n::tr(&t.message), 13.0).color(theme::fg()).line_height(20.0);
                let room = WIDTH - 16.0 - 17.0 - 12.0 - 16.0;
                let mut galley = ui.painter().layout_job(text.job(room));
                // Said more than once: how often, at the end of the first line. The words make room only where they reach it.
                let count = (t.times > 1).then(|| Txt::new(format!("×{}", t.times), 12.0).weight(theme::weight::SEMIBOLD).color(theme::fg_3()));
                if let Some(count) = &count {
                    let left = room - 10.0 - widgets::text_size(ui, count).x;
                    if galley.size().x > left {
                        galley = ui.painter().layout_job(text.job(left));
                    }
                }
                let action_h = if t.action.is_some() { 34.0 } else { 0.0 };
                let h = galley.size().y + 28.0 + action_h;
                let id = Id::unique(("orbiters-toast", t.id));
                // Layout: each toast springs to its slot, new ones slide in from the right.
                let y = anim::spring_from(ctx, id.with("y"), [bottom - h], [bottom - h], Spring::SOFT)[0];
                let enter = anim::spring_from(ctx, id.with("enter"), [0.0], [1.0], Spring::BOUNCY)[0];
                let leave = t.leaving.map(|l| ((now - l) / LEAVE).clamp(0.0, 1.0) as f32).unwrap_or(0.0);
                if let Some(l) = t.leaving {
                    anim::since(ctx, l, LEAVE);
                }
                let alpha = (enter.clamp(0.0, 1.0) * (1.0 - leave)).clamp(0.0, 1.0);
                let dx = 60.0 * (1.0 - enter) + 40.0 * leave;
                // Said again: one soft swell and a glow of its colour, up and gone.
                let pulse = if t.times > 1 && t.leaving.is_none() {
                    let k = (anim::since(ctx, t.born, PULSE) / PULSE).clamp(0.0, 1.0) as f32;
                    (std::f32::consts::PI * anim::ease::out_cubic(k)).sin().max(0.0)
                } else {
                    0.0
                };
                let scale = 0.92 + 0.08 * enter.min(1.0) - 0.1 * leave + 0.018 * pulse;
                let base = Rect::from_min_size(pos2(screen.right() - 20.0 - WIDTH, y), vec2(WIDTH, h));
                let rect = Rect::from_center_size(base.center() + vec2(dx, 0.0), base.size() * scale);

                // Toast body interaction first (underneath), then the action button on top so the button wins egui hit-testing.
                let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let mut action_clicked = false;
                let action_rect = t.action.as_ref().map(|(label, _)| {
                    let lbl = Txt::new(orbiters_i18n::tr(label), 12.0).weight(theme::weight::SEMIBOLD).color(theme::on_accent());
                    let w = (widgets::text_size(ui, &lbl).x + 24.0).clamp(96.0, WIDTH - 64.0);
                    Rect::from_min_size(pos2(rect.left() + 16.0 + 17.0 + 12.0, rect.bottom() - 36.0), vec2(w, 24.0))
                });
                let mut action_hovered = false;
                if let (Some(btn_rect), Some((_, cb))) = (action_rect, &t.action) {
                    let btn = ui.interact(btn_rect, id.with("act"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    action_hovered = btn.hovered();
                    if btn.clicked() {
                        action_clicked = true;
                        fired.push(cb.clone());
                        dismissed.push(t.id);
                    }
                }
                if resp.clicked() && !action_clicked {
                    dismissed.push(t.id);
                }
                let mut p = ui.painter().clone();
                p.multiply_opacity(alpha);
                widgets::panel(&p, rect, 16.0);
                if pulse > 0.0 {
                    p.rect(rect, theme::radius(16.0), color.gamma_multiply(0.07 * pulse), egui::Stroke::new(1.5, color.gamma_multiply(0.55 * pulse)), egui::StrokeKind::Inside);
                }
                widgets::icon(&p, pos2(rect.left() + 16.0 + 8.5, rect.top() + 14.0 + 10.0), glyph, 17.0, color);
                p.galley(pos2(rect.left() + 16.0 + 17.0 + 12.0, rect.top() + 14.0), galley, theme::fg());
                if let Some(count) = &count {
                    widgets::text(&p, pos2(rect.right() - 16.0, rect.top() + 14.0 + 10.0), egui::Align2::RIGHT_CENTER, count);
                }
                if let (Some(btn_rect), Some((label, _))) = (action_rect, &t.action) {
                    let fill = if action_hovered { theme::mix(theme::accent(), egui::Color32::WHITE, 0.14) } else { theme::accent() };
                    p.rect_filled(btn_rect, theme::radius(12.0), fill);
                    let lbl = Txt::new(orbiters_i18n::tr(label), 12.0).weight(theme::weight::SEMIBOLD).color(theme::on_accent());
                    widgets::text(&p, btn_rect.center(), egui::Align2::CENTER_CENTER, &lbl);
                }
                // Countdown bar: a 2-point line shrinking over seconds needs no more than 30 frames a second.
                let life = t.life();
                let k = 1.0 - (anim::since_every(ctx, t.born, life, 30.0) / life).clamp(0.0, 1.0) as f32;
                if k > 0.0 {
                    // Inside the rounded corners, shrinking towards the left.
                    let track = Rect::from_min_max(pos2(rect.left() + 14.0, rect.bottom() - 3.0), pos2(rect.right() - 14.0, rect.bottom() - 1.0));
                    let bar = Rect::from_min_size(track.min, vec2(track.width() * k, track.height()));
                    p.rect_filled(bar, theme::radius(1.0), theme::white(0.35));
                }
                bottom = y - 10.0;
            }
        });
        for cb in fired {
            cb();
        }
        if !dismissed.is_empty() {
            for t in &mut self.items {
                if dismissed.contains(&t.id) && t.leaving.is_none() {
                    t.leaving = Some(now);
                }
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn run_toast_frame(ctx: &Context, toasts: &mut Toasts, time: f64, events: Vec<Event>) -> (Option<Rect>, Option<Rect>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut body = None;
        let mut action = None;
        let mut out = ctx.run_ui(input, |ui| {
            toasts.show(ui.ctx());
            let id = Id::unique(("orbiters-toast", 1u64));
            body = ui.ctx().read_response(id).map(|r| r.rect);
            action = ui.ctx().read_response(id.with("act")).map(|r| r.rect);
        });
        out.textures_delta.clear();
        (body, action)
    }

    fn stage() -> (Context, Toasts) {
        let ctx = Context::default();
        crate::install(&ctx);
        anim::set_live(&ctx, false);
        (ctx, Toasts::default())
    }

    /// The cards that stand: their words and how often each was said.
    fn standing(toasts: &Toasts) -> Vec<(&str, u32)> {
        toasts.items.iter().filter(|t| t.leaving.is_none()).map(|t| (t.message.as_str(), t.times)).collect()
    }

    #[test]
    fn the_same_toast_said_again_keeps_one_card_and_starts_its_time_again() {
        let (ctx, mut toasts) = stage();
        toasts.push(&ctx, Kind::Info, "Link copied");
        run_toast_frame(&ctx, &mut toasts, 0.5, vec![]);
        run_toast_frame(&ctx, &mut toasts, 3.0, vec![]);
        toasts.push(&ctx, Kind::Info, "Link copied");
        // One posted from a page is the same one too.
        post(&ctx, Kind::Info, "Link copied");
        let (card, _) = run_toast_frame(&ctx, &mut toasts, 3.1, vec![]);
        assert!(card.is_some(), "the first card is the one that shows");
        assert_eq!(standing(&toasts), [("Link copied", 3)]);
        // Past the end of the first time it was said, before the end of the last.
        run_toast_frame(&ctx, &mut toasts, 6.5, vec![]);
        assert_eq!(standing(&toasts), [("Link copied", 3)], "its time started again");
        run_toast_frame(&ctx, &mut toasts, 7.5, vec![]);
        assert!(standing(&toasts).is_empty(), "and ends once");
        // Other words, or the same as an error, are another toast.
        let (ctx, mut toasts) = stage();
        toasts.push(&ctx, Kind::Info, "Link copied");
        toasts.push(&ctx, Kind::Info, "Name copied");
        toasts.push(&ctx, Kind::Error, "Link copied");
        assert_eq!(standing(&toasts), [("Link copied", 1), ("Name copied", 1), ("Link copied", 1)]);
    }

    #[test]
    fn toasts_with_a_button_each_keep_their_card_and_their_button() {
        let (ctx, mut toasts) = stage();
        let undone = Arc::new(std::sync::Mutex::new(Vec::new()));
        for picture in [1, 2] {
            let undone = undone.clone();
            toasts.push_action(&ctx, Kind::Success, "Picture deleted", "Undo", move || undone.lock().unwrap().push(picture));
        }
        // The same words without a button have no button to lose, nor to lend.
        toasts.push(&ctx, Kind::Success, "Picture deleted");
        assert_eq!(standing(&toasts), [("Picture deleted", 1); 3]);
        run_toast_frame(&ctx, &mut toasts, 0.5, vec![]);
        for t in &toasts.items {
            if let Some((_, undo)) = &t.action {
                undo();
            }
        }
        assert_eq!(*undone.lock().unwrap(), [1, 2], "each button is about its own picture");
    }

    #[test]
    fn a_toast_said_after_it_went_is_a_new_card() {
        let (ctx, mut toasts) = stage();
        toasts.push(&ctx, Kind::Info, "Link copied");
        run_toast_frame(&ctx, &mut toasts, 0.5, vec![]);
        // On its way out.
        toasts.retract(&ctx, &["Link copied".to_string()]);
        toasts.push(&ctx, Kind::Info, "Link copied");
        assert_eq!(standing(&toasts), [("Link copied", 1)]);
        assert_eq!(toasts.items.last().map(|t| t.id), Some(2));
        // Gone.
        run_toast_frame(&ctx, &mut toasts, 10.0, vec![]);
        run_toast_frame(&ctx, &mut toasts, 11.0, vec![]);
        assert!(toasts.items.is_empty());
        toasts.push(&ctx, Kind::Info, "Link copied");
        assert_eq!(standing(&toasts), [("Link copied", 1)]);
        assert_eq!(toasts.items.last().map(|t| t.id), Some(3));
    }

    #[test]
    fn the_four_said_last_stay() {
        let (ctx, mut toasts) = stage();
        for (i, words) in ["one", "two", "three", "four"].into_iter().enumerate() {
            toasts.push(&ctx, Kind::Info, words);
            run_toast_frame(&ctx, &mut toasts, 0.2 * (i + 1) as f64, vec![]);
        }
        toasts.push(&ctx, Kind::Info, "one");
        toasts.push(&ctx, Kind::Info, "five");
        assert_eq!(standing(&toasts), [("one", 2), ("three", 1), ("four", 1), ("five", 1)]);
    }

    #[test]
    fn clicking_toast_action_button_fires_callback_and_body_click_only_dismisses() {
        let ctx = Context::default();
        crate::install(&ctx);
        anim::set_live(&ctx, false);

        // Clicking the "Open folder" action pill fires the callback.
        let calls = Arc::new(AtomicUsize::new(0));
        let mut toasts = Toasts::default();
        let c = calls.clone();
        toasts.push_action(&ctx, Kind::Success, "Video saved (12 s).", "Open folder", move || {
            c.fetch_add(1, Ordering::SeqCst);
        });
        let (_, action_rect) = run_toast_frame(&ctx, &mut toasts, 0.5, vec![]);
        let btn_center = action_rect.expect("action button rect registered").center();
        run_toast_frame(&ctx, &mut toasts, 0.55, vec![Event::PointerMoved(btn_center)]);
        run_toast_frame(
            &ctx,
            &mut toasts,
            0.56,
            vec![Event::PointerButton { pos: btn_center, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }],
        );
        run_toast_frame(
            &ctx,
            &mut toasts,
            0.57,
            vec![Event::PointerButton { pos: btn_center, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }],
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1, "clicking the action button must invoke its callback");
        assert!(toasts.items.iter().all(|t| t.leaving.is_some()), "clicking the action button dismisses the toast");

        // Clicking the toast body outside the action button dismisses without invoking the callback.
        let ctx2 = Context::default();
        crate::install(&ctx2);
        anim::set_live(&ctx2, false);
        let calls2 = Arc::new(AtomicUsize::new(0));
        let mut toasts2 = Toasts::default();
        let c2 = calls2.clone();
        toasts2.push_action(&ctx2, Kind::Success, "Video saved (12 s).", "Open folder", move || {
            c2.fetch_add(1, Ordering::SeqCst);
        });
        let (body_rect, _) = run_toast_frame(&ctx2, &mut toasts2, 0.5, vec![]);
        let body = body_rect.expect("toast body rect registered");
        let top_right = pos2(body.right() - 12.0, body.top() + 12.0);
        run_toast_frame(&ctx2, &mut toasts2, 0.55, vec![Event::PointerMoved(top_right)]);
        run_toast_frame(
            &ctx2,
            &mut toasts2,
            0.56,
            vec![Event::PointerButton { pos: top_right, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }],
        );
        run_toast_frame(
            &ctx2,
            &mut toasts2,
            0.57,
            vec![Event::PointerButton { pos: top_right, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }],
        );
        assert_eq!(calls2.load(Ordering::SeqCst), 0, "clicking the toast body must not invoke the action callback");
        assert!(toasts2.items.iter().all(|t| t.leaving.is_some()), "clicking the toast body dismisses it");
    }
}
