//! Lamps in Edit in 3D (batch 1237): lights put into the capture itself. A lamp is a row of the layer list with its panel on the right and a
//! ring over the view where it is; the ring is dragged to move it across the view, with Shift up and down for farther and nearer. The
//! editor only holds them ([`orbiters_ui::photo::CaptureLights`]); the host lights the view ([`super::super::splats`]).

use super::{controls, layers, widgets as w, Editor, Selected};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, UiBuilder};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_reconstruct::camera::Camera;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::photo::capture_lights::{MAX_LAMPS, OWN_WITH_LAMPS};
use orbiters_ui::photo::{CaptureLamp, Edit};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Chip, IconButton};
use orbiters_ui::{feedback, icons};

/// What a lamp's colour is chosen from: warm to cold light, then colours.
const COLORS: [[u8; 3]; 12] = [
    [255, 147, 60],
    [255, 184, 120],
    [255, 226, 190],
    [255, 255, 255],
    [190, 214, 255],
    [110, 165, 255],
    [70, 96, 255],
    [156, 92, 255],
    [255, 84, 190],
    [255, 62, 72],
    [84, 230, 140],
    [60, 220, 230],
];
/// The colours of the lamps added one after another.
const NEXT: [usize; 8] = [1, 5, 8, 11, 0, 7, 10, 3];
/// How near and far a lamp is put, and how far one lights (metres).
const DISTANCES: (f32, f32) = (0.3, 60.0);
const REACHES: (f32, f32) = (1.0, 40.0);

/// Lamps can be put into the view, and how.
#[derive(Clone, Debug)]
pub struct LampsAt {
    /// How far ahead of the camera a new one goes.
    pub ahead: f32,
    /// The capture's surfaces were read: lamps light it.
    pub ready: bool,
    /// Why they could not be.
    pub error: Option<String>,
    /// The view does not show their light yet, and has not for a moment: the chosen lamp's ring says so.
    pub late: bool,
}

pub(super) fn color32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub(super) fn allowed(ed: &Editor) -> bool {
    ed.live.as_ref().is_some_and(|l| l.lamps.is_some())
}

/// Puts a lamp into the view, a little above what it looks at, and chooses it.
pub(super) fn add(ed: &mut Editor) {
    let Some((camera, ahead)) = ed.live.as_ref().and_then(|l| Some((l.camera?, l.lamps.as_ref()?.ahead))) else { return };
    if ed.doc.lights.lamps.len() >= MAX_LAMPS {
        return;
    }
    let (eye, f, right) = (camera.position(), camera.forward(), camera.r[0]);
    // Beside the ones already there, not in them.
    let n = ed.doc.lights.lamps.len() as f32;
    let spot = |k: f32| -> [f32; 3] {
        let side = if k as u32 % 2 == 1 { 0.16 * k.div_euclid(2.0) + 0.16 } else { -0.16 * (k / 2.0) } * ahead;
        std::array::from_fn(|i| eye[i] + f[i] * ahead + right[i] * side + if i == 1 { 0.16 * ahead } else { 0.0 })
    };
    let taken = |p: [f32; 3]| ed.doc.lights.lamps.iter().any(|l| distance(l.at, p) < 0.08 * ahead);
    let at = (0..=MAX_LAMPS).map(|k| spot(k as f32)).find(|p| !taken(*p)).unwrap_or_else(|| spot(0.0));
    let id = ed.doc.new_id();
    ed.doc.lights.add(CaptureLamp { id, at, color: COLORS[NEXT[n as usize % NEXT.len()]], ..Default::default() }, None);
    ed.selected = Selected::Lamp(id);
    ed.adding = false;
}

/// Removes the chosen lamp; the one beside it is chosen next.
pub(super) fn delete_selected(ed: &mut Editor) {
    let Selected::Lamp(id) = ed.selected else { return };
    ed.selected = ed.doc.lights.remove(id).map_or(Selected::Nothing, Selected::Lamp);
}

/// A copy of the chosen lamp a little beside it, chosen.
fn duplicate_selected(ed: &mut Editor) {
    let Selected::Lamp(id) = ed.selected else { return };
    let Some(mut copy) = ed.doc.lights.lamp(id).cloned() else { return };
    if ed.doc.lights.lamps.len() >= MAX_LAMPS {
        return;
    }
    let right = ed.live.as_ref().and_then(|l| l.camera).map_or([1.0, 0.0, 0.0], |c| c.r[0]);
    for i in 0..3 {
        copy.at[i] += right[i] * 0.3;
    }
    copy.id = ed.doc.new_id();
    let new = copy.id;
    ed.doc.lights.add(copy, Some(id));
    ed.selected = Selected::Lamp(new);
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

/// The tile that adds a lamp, across the top of the add list (`cell`).
pub(super) fn add_tile(ed: &mut Editor, ui: &mut Ui, cell: Rect) {
    let room = ed.doc.lights.lamps.len() < MAX_LAMPS;
    let id = ed.id.with("add-lamp");
    let resp = ui.interact(cell, id, if room { Sense::click() } else { Sense::hover() });
    let hover = anim::toggle(ui.ctx(), id.with("hover"), room && resp.hovered(), Spring::SNAPPY);
    let press = anim::toggle(ui.ctx(), id.with("press"), room && resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let c = Rect::from_center_size(cell.center(), cell.size() * (1.0 - 0.02 * press));
    let p = ui.painter();
    let color = if room { theme::WARN } else { theme::fg_4() };
    p.rect_filled(c, theme::radius(12.0), theme::mix(theme::white(0.04), theme::white(0.08), hover));
    let tile = Rect::from_center_size(pos2(c.left() + 22.0, c.center().y), vec2(28.0, 28.0));
    p.rect_filled(tile, theme::radius(9.0), theme::alpha(color, 0.16));
    widgets::icon(p, tile.center(), icons::LIGHTBULB, 15.0, color);
    let (x, max) = (tile.right() + 8.0, c.right() - tile.right() - 16.0);
    let sub = if room { tr("Lights the place itself") } else { tr("8 lamps are the most") };
    widgets::text_truncated(p, pos2(x, c.center().y - 8.0), Align2::LEFT_CENTER, &Txt::new(tr("Lamp"), 12.5).weight(weight::MEDIUM), max);
    widgets::text_truncated(p, pos2(x, c.center().y + 8.0), Align2::LEFT_CENTER, &Txt::new(sub, 11.0).color(theme::fg_3()), max);
    if room {
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("A light in the 3D capture: what is near it brightens, and what stands in its way casts a shadow."));
        if widgets::pressed(&resp) {
            add(ed);
        }
    }
}

/// The chip that adds one, where nothing is chosen.
pub(super) fn chip() -> Chip<'static> {
    Chip::new(tr("Lamp")).icon(icons::LIGHTBULB)
}

/// The lamps' rows, under the layers (they light what the layers go over).
pub(super) fn rows(ed: &mut Editor, ui: &mut Ui) {
    let lamps = ed.doc.lights.lamps.clone();
    for (n, l) in lamps.iter().enumerate() {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), layers::ROW_H), Sense::hover());
        let row = ed.id.with(("row-lamp", l.id));
        let selected = ed.selected == Selected::Lamp(l.id);
        let mut lu = ui.new_child(UiBuilder::new().max_rect(r).id_salt(row));
        let resp = layers::row_frame(&mut lu, row, r, selected, Sense::click());
        let bin_shown = selected || resp.hovered();
        let mut faded = lu.new_child(UiBuilder::new().max_rect(r).id_salt(row.with("text")));
        if !l.on {
            faded.multiply_opacity(0.45);
        }
        let title = if lamps.len() > 1 { tr!("Lamp {n}", n = n + 1) } else { tr("Lamp").to_string() };
        let sub = if l.on { tr!("{strength}, reaches {distance}", strength = w::percent(l.strength), distance = controls::distance_text(l.reach)) } else { tr_ctx("layer", "Hidden").to_string() };
        layers::row_text(&faded, r, r.left() + 36.0, icons::LIGHTBULB, color32(l.color), &title, &sub, if bin_shown { r.right() - 40.0 } else { r.right() - 10.0 });
        let mut on = l.on;
        layers::eye(&mut lu, row.with("eye"), pos2(r.left() + 20.0, r.center().y), &mut on);
        if let Some(lamp) = ed.doc.lights.lamp_mut(l.id) {
            lamp.on = on;
        }
        if bin_shown {
            let bin = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(28.0, 28.0));
            if widgets::pressed_fresh(&IconButton::new(icons::TRASH, mark("Remove this lamp")).size(28.0, 14.0).danger().id_salt(row.with("bin")).show_at(&mut lu, bin)) {
                ed.selected = Selected::Lamp(l.id);
                delete_selected(ed);
                return;
            }
        }
        if widgets::pressed(&resp.on_hover_cursor(CursorIcon::PointingHand)) {
            ed.selected = Selected::Lamp(l.id);
        }
    }
}

/// A slider whose steps are shares of its value (a distance): `value` between `range`.
fn log_slider(ui: &mut Ui, id_salt: impl egui::AsIdSalt, label: &str, value: &mut f32, range: (f32, f32), default: f32) -> bool {
    let mut v = value.max(1e-3).ln();
    let changed = w::slider(ui, id_salt, label, &mut v, range.0.ln()..=range.1.ln(), default.ln(), |v| controls::distance_text(v.exp()));
    if changed {
        *value = v.exp();
    }
    changed
}

/// The hue of a colour in degrees, -180 to 180 (red for a grey).
fn hue_of(c: [u8; 3]) -> f32 {
    let [r, g, b] = c.map(f32::from);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d < 1.0 {
        return 0.0;
    }
    let h = if max == r { (g - b) / d } else if max == g { 2.0 + (b - r) / d } else { 4.0 + (r - g) / d } * 60.0;
    if h > 180.0 { h - 360.0 } else { h }
}

/// The chosen lamp's panel.
pub(super) fn panel(ed: &mut Editor, ui: &mut Ui, id: u32) {
    let Some(color) = ed.doc.lights.lamp(id).map(|l| l.color) else {
        ed.selected = Selected::Nothing;
        return;
    };
    controls::header(ui, icons::LIGHTBULB, color32(color), tr("Lamp"), tr("Drag its ring over the view to move it. Hold Shift and drag up for farther, down for nearer."));
    let live = ed.live.as_ref();
    let camera = live.and_then(|l| l.camera);
    let state = live.and_then(|l| l.lamps.clone());
    if let Some(e) = state.as_ref().and_then(|s| s.error.as_ref()) {
        controls::paragraph(ui, &tr!("Lamps cannot light this capture: {error}", error = e));
        ui.add_space(8.0);
    } else if state.as_ref().is_some_and(|s| !s.ready) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        feedback::spinner(ui.painter(), pos2(r.left() + 8.0, r.center().y), 6.0, 2.0, theme::accent());
        widgets::text_truncated(ui.painter(), pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Reading the shapes in the capture…"), 12.0).color(theme::fg_3()), r.width() - 24.0);
        ui.add_space(6.0);
    }
    // First: with the capture's own light turned down, a lamp does twice as much.
    w::slider_look(ui, "lamps-own-light", tr("The capture's own light"), &mut ed.doc.lights.own, 0.0..=1.0, OWN_WITH_LAMPS, w::percent, w::Look::Brightness);
    ui.add_space(8.0);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let at = |i: f32| Rect::from_min_size(pos2(row.left() + i * 44.0, row.top()), vec2(36.0, 36.0));
    let button = |glyph, label| IconButton::new(glyph, label).size(36.0, 16.0).backdrop(theme::white(0.05)).id_salt(("lamp-act", label));
    if ed.doc.lights.lamps.len() < MAX_LAMPS && widgets::activated(&button(icons::COPY, mark("Duplicate")).show_at(ui, at(0.0))) {
        duplicate_selected(ed);
        return;
    }
    let bin = if ed.doc.lights.lamps.len() < MAX_LAMPS { 1.0 } else { 0.0 };
    if widgets::activated_fresh(&button(icons::TRASH, mark("Remove")).danger().show_at(ui, at(bin))) {
        delete_selected(ed);
        return;
    }
    let swatches = ed.id.with(("lamp-colors", id));
    let Some(l) = ed.doc.lights.lamp_mut(id) else { return };
    w::label(ui, tr("Colour"));
    if let Some(c) = w::swatches(ui, swatches, &COLORS, l.color) {
        l.color = c;
    }
    let mut hue = hue_of(l.color);
    if w::slider_look(ui, ("lamp-hue", id), tr("Hue"), &mut hue, -180.0..=180.0, 30.0, |v| format!("{v:+.0}°"), w::Look::Hue) {
        let c = w::hue(hue);
        l.color = [c.r(), c.g(), c.b()];
    }
    w::label(ui, tr("Lamp"));
    w::slider(ui, ("lamp-strength", id), tr("Strength"), &mut l.strength, 0.0..=1.0, 0.5, w::percent);
    log_slider(ui, ("lamp-reach", id), tr("Reach"), &mut l.reach, REACHES, 8.0);
    if let Some(eye) = camera.map(|c| c.position()) {
        let mut d = distance(l.at, eye);
        let from = d;
        if from > 1e-3 && log_slider(ui, ("lamp-distance", id), tr("Distance from you"), &mut d, DISTANCES, 3.0) {
            l.at = std::array::from_fn(|i| eye[i] + (l.at[i] - eye[i]) * d / from);
        }
    }
    w::switch(ui, ("lamp-shadows", id), tr("Casts shadows"), &mut l.shadows);
    if l.shadows {
        w::slider(ui, ("lamp-softness", id), tr("Softness"), &mut l.softness, 0.0..=1.0, 0.4, w::percent);
    }
    let off = |v: f32| if v > 0.0 { w::percent(v) } else { tr("Off").to_string() };
    w::slider(ui, ("lamp-flare", id), tr("Lens flare"), &mut l.flare, 0.0..=1.0, 0.0, off);
    ui.add_space(4.0);
    controls::paragraph(ui, if cfg!(target_os = "macos") {
        tr("The flare hides when something stands before the lamp. In exported files, it is a wider glow around it.")
    } else {
        tr("The flare hides when something stands before the lamp. In the headset and in exported files, it is a wider glow around it.")
    });
}

/// Where the world's point `at` shows on the canvas (a share of the cropped picture), and how deep it is.
fn seen(doc: &Edit, camera: &Camera, at: [f32; 3]) -> Option<([f32; 2], f32)> {
    let (x, y, z) = camera.project(at)?;
    let (g, full) = (&doc.geometry, (camera.width, camera.height));
    let s = [(x + 0.5) / full.0 as f32, (y + 0.5) / full.1 as f32];
    Some((g.picture_point(g.effective_crop(full.0, full.1), full.0 as f32 / full.1.max(1) as f32, s)?, z))
}

/// The world's point `z` deep under `q`, a share of the cropped picture: the way back of [`seen`].
fn under(doc: &Edit, camera: &Camera, q: [f32; 2], z: f32) -> [f32; 3] {
    let (g, full) = (&doc.geometry, (camera.width, camera.height));
    let s = g.source_point(g.effective_crop(full.0, full.1), full.0 as f32 / full.1.max(1) as f32, q[0], q[1]);
    camera.unproject(s[0] * full.0 as f32 - 0.5, s[1] * full.1 as f32 - 0.5, z)
}

/// How near its ring a press takes a lamp.
const GRAB: f32 = 18.0;

/// The lamp whose ring is under `s` on `frame` (the chosen one first, then the nearest to the eye), and where it shows.
pub(super) fn under_pointer(ed: &Editor, frame: Rect, s: Pos2) -> Option<(u32, [f32; 2])> {
    let live = ed.live.as_ref()?;
    live.lamps.as_ref()?;
    let camera = live.camera?;
    let chosen = |id: u32| ed.selected == Selected::Lamp(id);
    let near = ed.doc.lights.lamps.iter().filter_map(|l| seen(&ed.doc, &camera, l.at).map(|(q, z)| (l.id, q, z))).filter(|(_, q, _)| super::canvas::screen(frame, *q).distance(s) < GRAB);
    near.min_by(|a, b| chosen(b.0).cmp(&chosen(a.0)).then(a.2.total_cmp(&b.2))).map(|(id, q, _)| (id, q))
}

/// Moves the lamp `id` to `to` (a share of the picture) at the depth it has, and `farther` times that far from the eye.
pub(super) fn drag(ed: &mut Editor, id: u32, to: [f32; 2], farther: f32) {
    let Some(camera) = ed.live.as_ref().and_then(|l| l.camera) else { return };
    let Some(at) = ed.doc.lights.lamp(id).map(|l| l.at) else { return };
    let Some((_, z)) = seen(&ed.doc, &camera, at) else { return };
    let to = under(&ed.doc, &camera, to, (z * farther).clamp(DISTANCES.0, DISTANCES.1));
    if let Some(l) = ed.doc.lights.lamp_mut(id).filter(|_| to.iter().all(|v| v.is_finite())) {
        l.at = to;
    }
}

/// Where the lamp `id` shows now.
pub(super) fn shows_at(ed: &Editor, id: u32) -> Option<[f32; 2]> {
    let camera = ed.live.as_ref()?.camera?;
    seen(&ed.doc, &camera, ed.doc.lights.lamp(id)?.at).map(|(q, _)| q)
}

impl Editor {
    /// Draws the lamps' rings over the view of `camera` in `frame`: hollow, so that the lamp itself shows in them; the chosen one says how
    /// far it is.
    pub fn draw_lamps(&self, p: &egui::Painter, frame: Rect, camera: &Camera) {
        let late = self.live.as_ref().and_then(|l| l.lamps.as_ref()).is_some_and(|l| l.late);
        let coming = anim::toggle(p.ctx(), self.id.with("lamp-coming"), late, Spring::SOFT).clamp(0.0, 1.0);
        for l in &self.doc.lights.lamps {
            let Some((q, _)) = seen(&self.doc, camera, l.at) else { continue };
            let at = super::canvas::screen(frame, q);
            if !frame.expand(12.0).contains(at) {
                continue;
            }
            let chosen = self.selected == Selected::Lamp(l.id);
            let r = if chosen { 15.0 } else { 11.0 };
            let line = if chosen { theme::accent() } else { theme::alpha(Color32::WHITE, if l.on { 0.85 } else { 0.4 }) };
            p.circle_stroke(at, r, Stroke::new(4.0, theme::black(0.35)));
            // Its light is on its way: the ring runs round until it is there.
            let running = if chosen && l.on { coming } else { 0.0 };
            p.circle_stroke(at, r, Stroke::new(if chosen { 2.2 } else { 1.6 }, theme::alpha(line, 1.0 - 0.7 * running)));
            if running > 0.01 {
                feedback::spinner(p, at, r, 2.2, theme::alpha(theme::accent(), running));
            }
            if chosen {
                super::canvas::pill(p, pos2(at.x + r + 8.0, at.y), &controls::distance_text(distance(l.at, camera.position())));
            }
        }
    }

    /// The capture's lamps as they were before anything here changed them: no step to undo.
    pub fn start_lights(&mut self, lights: &orbiters_ui::photo::CaptureLights) {
        for doc in [&mut self.doc, &mut self.history.committed, &mut self.history.seen] {
            doc.set_lights(lights.clone());
        }
    }

    /// Nothing is being changed: the last change is done, and can be undone.
    pub fn settled(&self) -> bool {
        self.history.committed == self.doc
    }

    /// Says over the canvas what went wrong outside of it.
    pub fn fail(&mut self, error: String) {
        self.error = Some(error);
    }

    /// Adds a lamp and chooses it, as its tile does (screenshots); None while the view is not there.
    pub fn stage_lamp(&mut self) -> Option<&mut CaptureLamp> {
        let before = self.doc.lights.lamps.len();
        add(self);
        self.doc.lights.lamps.last_mut().filter(|_| before < MAX_LAMPS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_ui::photo::{CaptureLights, Crop, Geometry};

    fn editor() -> Editor {
        let mut ed = Editor::live("A place", (1600, 1000), Edit::default());
        let live = ed.live_mut().unwrap();
        live.camera = Some(Camera::look([1.0, 1.6, -2.0], [0.3, -0.1, 1.0], [0.0, 1.0, 0.0], 1.0, 1600, 1000));
        live.lamps = Some(LampsAt { ahead: 2.0, ready: true, error: None, late: false });
        ed
    }

    /// An edit without lamps is saved as before they were there, one of before opens, and one with lamps comes back whole.
    #[test]
    fn an_edit_is_saved_with_its_lamps() {
        assert!(!serde_json::to_string(&Edit::default()).unwrap().contains("lights"));
        assert_eq!(serde_json::from_str::<Edit>("{}").unwrap(), Edit::default());
        let mut edit = Edit::default();
        edit.set_lights(CaptureLights { own: 0.4, lamps: vec![CaptureLamp { id: 7, ..Default::default() }] });
        let back: Edit = serde_json::from_str(&serde_json::to_string(&edit).unwrap()).unwrap();
        assert_eq!(back, edit);
    }

    /// A lamp goes into the view, is chosen and turns the capture's own light down in one step to undo; taken out again all is as before.
    #[test]
    fn a_lamp_goes_into_the_view_and_undo_takes_it_out() {
        let mut ed = editor();
        add(&mut ed);
        let id = ed.doc.lights.lamps[0].id;
        assert_eq!((ed.selected, ed.doc.lights.own), (Selected::Lamp(id), OWN_WITH_LAMPS));
        let q = shows_at(&ed, id).expect("in view");
        assert!(q.iter().all(|v| (0.2..0.8).contains(v)), "{q:?}");
        assert!(!ed.settled());
        ed.history.settle(&ed.doc, false, 0.0);
        assert!(ed.settled());
        ed.history.undo(&mut ed.doc);
        assert!(ed.doc.lights.is_none(), "one step for both");
        ed.history.redo(&mut ed.doc);
        for _ in 0..20 {
            add(&mut ed);
        }
        assert_eq!(ed.doc.lights.lamps.len(), MAX_LAMPS);
        for (i, a) in ed.doc.lights.lamps.iter().enumerate() {
            assert!(ed.doc.lights.lamps[..i].iter().all(|b| b.id != a.id && distance(a.at, b.at) > 0.1), "{i}: on another");
        }
        duplicate_selected(&mut ed);
        assert_eq!(ed.doc.lights.lamps.len(), MAX_LAMPS);
        for _ in 0..MAX_LAMPS {
            delete_selected(&mut ed);
        }
        assert!(ed.doc.lights.is_none() && ed.selected == Selected::Nothing);
        // No view to put it in: nothing.
        let mut plain = Editor::live("A download", (1600, 1000), Edit::default());
        add(&mut plain);
        assert!(plain.doc.lights.is_none());
    }

    /// A drag puts a lamp where the pointer is, through any crop, turn and tilt, and Shift moves it along the look only.
    #[test]
    fn a_drag_keeps_the_lamp_under_the_pointer() {
        let geometry = Geometry { turns: 1, flip_h: true, straighten: 6.0, vertical: 8.0, crop: Crop { x: 0.1, y: 0.2, w: 0.7, h: 0.6 }, ..Default::default() };
        for g in [Geometry::default(), geometry] {
            let mut ed = editor();
            ed.doc.geometry = g;
            add(&mut ed);
            let id = ed.doc.lights.lamps[0].id;
            let depth = |ed: &Editor| seen(&ed.doc, &ed.live.as_ref().unwrap().camera.unwrap(), ed.doc.lights.lamps[0].at).unwrap().1;
            let z = depth(&ed);
            drag(&mut ed, id, [0.35, 0.6], 1.0);
            let q = shows_at(&ed, id).unwrap();
            assert!((q[0] - 0.35).abs() < 1e-3 && (q[1] - 0.6).abs() < 1e-3, "{q:?}");
            assert!((depth(&ed) - z).abs() < 1e-3);
            drag(&mut ed, id, [0.35, 0.6], 1.5);
            let far = shows_at(&ed, id).unwrap();
            assert!((far[0] - q[0]).abs() < 1e-3 && (far[1] - q[1]).abs() < 1e-3 && (depth(&ed) - 1.5 * z).abs() < 1e-2);
            let frame = Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 500.0));
            let s = super::super::canvas::screen(frame, far);
            assert_eq!(under_pointer(&ed, frame, s + vec2(6.0, 4.0)).map(|u| u.0), Some(id));
            assert_eq!(under_pointer(&ed, frame, s + vec2(40.0, 0.0)), None);
        }
    }

    #[test]
    fn a_hue_reads_back_as_it_was_chosen() {
        for h in [-170.0f32, -90.0, -20.0, 0.0, 45.0, 119.0, 175.0] {
            let c = w::hue(h);
            assert!((hue_of([c.r(), c.g(), c.b()]) - h).abs() < 1.0, "{h}");
        }
        assert_eq!(hue_of([200, 200, 200]), 0.0);
    }
}
