//! Toasts: short messages that spring in at the bottom right, count down with a thin gradient bar, and leave
//! on their own (errors stay longer). Clicking one dismisses it.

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
    born: f64,
    leaving: Option<f64>,
    action: Option<(String, std::sync::Arc<dyn Fn() + Send + Sync>)>,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
    next: u64,
}

const WIDTH: f32 = 380.0;
const LEAVE: f64 = 0.18;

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
        self.next += 1;
        self.items.push(Toast { id: self.next, kind, message, born: anim::time(ctx), leaving: None, action });
        // Keep the four newest, the others leave.
        let alive = self.items.iter().filter(|t| t.leaving.is_none()).count();
        if alive > 4 {
            let now = anim::time(ctx);
            for t in self.items.iter_mut().filter(|t| t.leaving.is_none()).take(alive - 4) {
                t.leaving = Some(now);
            }
        }
        ctx.request_repaint();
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
            let life = if t.action.is_some() { t.kind.lifetime().max(7.5) } else { t.kind.lifetime() };
            if t.leaving.is_none() && now - t.born >= life {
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
                let galley = ui.painter().layout_job(text.job(WIDTH - 16.0 - 17.0 - 12.0 - 16.0));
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
                let scale = 0.92 + 0.08 * enter.min(1.0) - 0.1 * leave;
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
                widgets::icon(&p, pos2(rect.left() + 16.0 + 8.5, rect.top() + 14.0 + 10.0), glyph, 17.0, color);
                p.galley(pos2(rect.left() + 16.0 + 17.0 + 12.0, rect.top() + 14.0), galley, theme::fg());
                if let (Some(btn_rect), Some((label, _))) = (action_rect, &t.action) {
                    let fill = if action_hovered { theme::mix(theme::accent(), egui::Color32::WHITE, 0.14) } else { theme::accent() };
                    p.rect_filled(btn_rect, theme::radius(12.0), fill);
                    let lbl = Txt::new(orbiters_i18n::tr(label), 12.0).weight(theme::weight::SEMIBOLD).color(theme::on_accent());
                    widgets::text(&p, btn_rect.center(), egui::Align2::CENTER_CENTER, &lbl);
                }
                // Countdown bar: a 2-point line shrinking over seconds needs no more than 30 frames a second.
                let life = if t.action.is_some() { t.kind.lifetime().max(7.5) } else { t.kind.lifetime() };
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
