//! A small window a button grows into, where the person is (batch 1260: the title bar's Explorer points, "Sign in"), as the title
//! bar's cleaning window does: it opens out of the button and closes back into it, on a press elsewhere, on Escape or once its work
//! is done. It is as tall as what it holds; only a window too short for it makes it scroll, and it is then the one thing that does.

use egui::{pos2, vec2, Id, Layout, Rect, Ui, UiBuilder};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::widgets;

const RADIUS: f32 = 20.0;
const PAD: f32 = 20.0;
const GAP: f32 = 8.0;
const EDGE: f32 = 12.0;

pub struct Grown {
    id: Id,
    /// The button it grew out of.
    anchor: Rect,
    width: f32,
    open: bool,
    /// What it holds, as tall as it was drawn last.
    height: f32,
    /// Above its button (there was no room under it), chosen once.
    above: Option<bool>,
    /// The press that opened it is not one beside it.
    born: bool,
}

/// Where a window `size` stands for a button at `anchor` in `room`: under it (over it with `above`), along the side of it nearest
/// the middle, always whole in the room.
fn place(anchor: Rect, size: egui::Vec2, room: Rect, above: bool) -> Rect {
    let x = if anchor.center().x > room.center().x { anchor.right() - size.x } else { anchor.left() };
    let y = if above { anchor.top() - GAP - size.y } else { anchor.bottom() + GAP };
    let x = x.min(room.right() - size.x).max(room.left());
    let y = y.min(room.bottom() - size.y).max(room.top());
    Rect::from_min_size(pos2(x, y), size)
}

/// Whether a window `tall` goes over its button: only when it does not fit under it and there is more room above.
fn goes_above(anchor: Rect, tall: f32, room: Rect) -> bool {
    let (under, over) = (room.bottom() - anchor.bottom() - GAP, anchor.top() - GAP - room.top());
    tall > under && over > under
}

impl Grown {
    /// Out of `anchor`, `width` wide and about `tall` at first.
    pub fn new(id: Id, anchor: Rect, width: f32, tall: f32) -> Self {
        Self { id, anchor, width, open: true, height: tall - 2.0 * PAD, above: None, born: true }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Its button moved (the title bar's, as the window is made narrower).
    pub fn at(&mut self, anchor: Rect) {
        self.anchor = anchor;
    }

    /// Draws it with `body` in it. With `keeps`, a press elsewhere leaves it open (something runs in it). False once it has gone
    /// back into its button.
    pub fn show(&mut self, ctx: &egui::Context, keeps: bool, body: impl FnOnce(&mut Ui)) -> bool {
        let screen = ctx.content_rect();
        let room = Rect::from_min_max(pos2(screen.left() + EDGE, screen.top() + super::TITLE_H + 4.0), screen.max - vec2(EDGE, EDGE));
        let width = self.width.min(room.width());
        let tall = |inner: f32| (inner + 2.0 * PAD).min(room.height());
        let above = *self.above.get_or_insert_with(|| goes_above(self.anchor, tall(self.height), room));
        let height = tall(anim::spring_from(ctx, self.id.with("height"), [self.height], [self.height], Spring::SNAPPY)[0].max(0.0));
        let base = place(self.anchor, vec2(width, height), room, above);
        let pop = orbiters_ui::popup::popover(ctx, self.id, self.anchor, base, self.open);
        if !self.open && pop.gone {
            return false;
        }
        let scrolls = self.height + 2.0 * PAD > room.height() + 0.5;
        let mut measured = self.height;
        orbiters_ui::front::area(ctx, self.id, egui::Order::Foreground, self.open).fixed_pos(pop.rect.min).fade_in(false).interactable(self.open).show(ctx, |ui| {
            ui.set_min_size(pop.rect.size());
            ui.multiply_opacity(pop.opacity);
            widgets::panel(ui.painter(), pop.rect, RADIUS);
            let inner = Rect::from_min_size(pop.rect.min + vec2(PAD, PAD), vec2(width - 2.0 * PAD, height - 2.0 * PAD));
            let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(egui::Align::Min)).id_salt("grown"));
            child.set_clip_rect(ui.clip_rect().intersect(pop.rect));
            child.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if scrolls {
                let out = egui::ScrollArea::vertical().id_salt("grown-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    body(ui);
                });
                measured = out.content_size.y;
            } else {
                body(&mut child);
                measured = child.min_rect().bottom() - inner.top();
            }
        });
        if (measured - self.height).abs() > 0.5 {
            self.height = measured;
            ctx.request_repaint();
        }
        let beside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !pop.rect.contains(p)));
        let escape = !orbiters_ui::popup::any_open(ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if self.open && (escape || beside && !keeps && !self.born) {
            self.open = false;
            anim::wake(ctx);
        }
        self.born = false;
        true
    }
}

/// Where the control just pressed is: what the pointer went down or was let go on, or what has the keys when a key pressed it. The
/// pointer's own place when neither is known.
pub fn pressed_at(ctx: &egui::Context) -> Rect {
    let pointer = ctx.input(|i| (i.pointer.any_pressed() || i.pointer.any_released()).then(|| i.pointer.interact_pos()).flatten());
    let clickable = |id: Id| ctx.read_response(id).filter(|r| r.sense.senses_click() && r.rect.is_positive()).map(|r| r.rect);
    let found = match pointer {
        Some(_) => {
            let under: Vec<Id> = ctx.interaction_snapshot(|s| s.clicked.into_iter().chain(s.contains_pointer.iter().copied()).collect());
            under.into_iter().filter_map(clickable).min_by(|a, b| a.area().total_cmp(&b.area()))
        }
        None => ctx.memory(|m| m.focused()).and_then(clickable),
    };
    let at = pointer.unwrap_or_else(|| ctx.content_rect().center());
    found.unwrap_or_else(|| Rect::from_center_size(at, vec2(40.0, 28.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Under its button and along it, whole in the window wherever the button is; over it only when there is no room under.
    #[test]
    fn it_stands_by_its_button_and_whole_in_the_window() {
        let room = Rect::from_min_max(pos2(12.0, 48.0), pos2(1268.0, 788.0));
        let size = vec2(440.0, 560.0);
        let column = Rect::from_min_size(pos2(1190.0, 130.0), vec2(70.0, 28.0));
        let r = place(column, size, room, goes_above(column, size.y, room));
        assert_eq!((r.right(), r.top()), (column.right(), column.bottom() + GAP), "under it, its right side along it");
        let left = Rect::from_min_size(pos2(300.0, 60.0), vec2(120.0, 28.0));
        assert_eq!(place(left, size, room, false).left(), left.left());
        let foot = Rect::from_min_size(pos2(700.0, 740.0), vec2(120.0, 28.0));
        assert!(goes_above(foot, size.y, room));
        for anchor in [column, left, foot, Rect::from_min_size(pos2(1262.0, 400.0), vec2(6.0, 6.0))] {
            let r = place(anchor, size, room, goes_above(anchor, size.y, room));
            assert!(room.contains_rect(r), "{anchor:?}: {r:?}");
        }
    }
}
