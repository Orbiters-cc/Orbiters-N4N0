//! The existing Worlds in 3D panel in a window or on Home in the dashboard.
//! Keep the originating page and its list position while the panel is open.
use super::{panel, Worlds};
use crate::{backend::Ctl, state::Snapshot};
use egui::{vec2, Event, Key, Rect, Sense, Ui};
use orbiters_n4n0_core::menu::KeyInput;

impl Worlds {
    pub(crate) fn for_window(ctx: &egui::Context, snap: &Snapshot, ctl: &Ctl, id: &str, name: &str) -> Box<Self> {
        let mut worlds = Box::new(Self::alone(ctx.clone()));
        worlds.panel.on_sheet = false; // The panel has its own Back in a window.
        worlds.set_shown(true);
        worlds.set_moves(!snap.settings.reduce_motion);
        worlds.open_panel(Default::default());
        worlds.update_alone(snap, ctl);
        worlds.open_world(id, name);
        worlds.keys(&[]);
        ctx.request_repaint();
        worlds
    }

    /// True while the page is up. Back from the linked detail returns directly to the friend.
    pub(crate) fn in_window(&mut self, ui: &mut Ui, snap: &Snapshot, ctl: &Ctl, top: f32) -> bool {
        self.update_alone(snap, ctl);
        let mut room = ui.max_rect().shrink(12.0);
        room.min.y += top;
        let size = vec2(panel::WIDTH, panel::HEIGHT);
        let scale = (room.width() / size.x).min(room.height() / size.y).max(0.01);
        let rect = Rect::from_center_size(room.center(), size * scale);
        let hit = ui.interact(rect, ui.id().with("friend-3d-world"), Sense::click_and_drag());
        let at = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p) && (hit.hovered() || hit.is_pointer_button_down_on()));
        self.hover_alone(at.map(|p| {
            let at = (p - rect.min) / scale;
            (at.x, at.y)
        }));
        let down = at.is_some() && ui.input(|i| i.pointer.primary_pressed());
        let back = ui.input(|i| i.key_pressed(Key::Escape)) || (down && self.panel.hover == Some(panel::Target::Back));
        if back {
            if self.panel.live.as_ref().is_some_and(|v| v.full) {
                self.panel.hover = Some(panel::Target::FullView);
                self.press_alone();
                self.release_alone();
            } else if !self.back_within() {
                self.set_shown(false);
                ui.ctx().request_repaint();
                return false;
            }
        } else if down {
            self.press_alone();
        }
        if ui.input(|i| i.pointer.primary_released()) {
            self.release_alone();
        }
        if at.is_some() {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0.0 {
                self.wheel_alone(delta / 40.0);
            }
            if self.points_at_something() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        if self.typing() && !back {
            let mut n = self.keys_seen.unwrap_or_default();
            let keys: Vec<_> = ui.input(|i| i.events.iter().filter_map(|event| {
                let key = match event {
                    Event::Text(s) | Event::Paste(s) => KeyInput::Text(s.clone()),
                    Event::Key { key, pressed: true, modifiers, .. } => match key {
                        Key::Backspace => KeyInput::Backspace,
                        Key::Delete => KeyInput::Delete,
                        Key::ArrowLeft => KeyInput::Left,
                        Key::ArrowRight => KeyInput::Right,
                        Key::Home => KeyInput::Home,
                        Key::End => KeyInput::End,
                        Key::Enter => KeyInput::Enter,
                        Key::A if modifiers.command => KeyInput::SelectAll,
                        _ => return None,
                    },
                    _ => return None,
                };
                n = n.wrapping_add(1);
                Some((n, key))
            }).collect());
            if !keys.is_empty() {
                self.keys(&keys);
            }
        }
        if !self.open {
            self.set_shown(false);
            return false;
        }
        let frame = self.prepare_paint(ui.ctx());
        let transform = egui::emath::TSTransform::new(rect.min.to_vec2(), scale);
        let mut page = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(egui::Pos2::ZERO, size)));
        page.set_clip_rect(page.max_rect());
        page.with_visual_transform(transform, |ui| frame.draw(ui.painter()));
        self.panel.adopt_metrics(&frame.panel);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(if self.live.is_some() { 16 } else { 80 }));
        true
    }
}
