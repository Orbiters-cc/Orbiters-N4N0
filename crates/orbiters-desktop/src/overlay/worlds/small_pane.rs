//! The pane beside a capture standing small while no menu is up (batch 1201 B, Enzo: "When the 3D picture is in small mode with the
//! menu overlay closed: for world 3D: show a pane next to it to join the world or open back the menu; for 3D picture: show a 'share
//! to..' button. And for both, add a 'close' button to dismiss the 3D capture without needing a menu overlay opened").
//!
//! One column of buttons right of the view, as seen from the eyes, joined to it and moving with it (a hand holding it carries it):
//! - a world's capture (Orbiters' listing): **Join** (N4N0's menu opens on its world's Join page: its instances, Invite me, a new
//!   one; only with the member's own VRChat session in Orbiters, as Join everywhere), **Open menu** (N4N0's menu on its world's
//!   page), **Close**;
//! - a 3D picture of this computer: **Share to …** (N4N0's menu opens on History, then that picture's friends to choose: nothing
//!   goes before the person's own Share), **Close**;
//! - a friend's view shown here: **Close**.
//!
//! It replaces the X that stood over the view (request 32): Close is its first job, now in words. Nothing floating has a frame: its
//! buttons are pills on nothing, dark enough to read over a bright world. A laser on it takes that hand's trigger from VRChat while
//! it stays there (the panels' own rules, `orbit::block`), never otherwise; a press acts when let go on the same button.

use super::super::{Canvas, Presenter};
use super::stereo::{self, V3};
use super::super::orbit::panels::look as orbit_look;
use egui::{pos2, vec2, Align2, Color32, Painter, Rect};
use orbiters_i18n::{language, tr, Language};
use orbiters_openvr as vr;
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

/// What shows small, as far as its pane goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A capture of Orbiters' listing; `join`: the member's own VRChat session is in Orbiters (Join has instances to list).
    World { join: bool },
    /// A 3D picture of this computer.
    Picture,
    /// A friend's view (`controller/shared_view.rs`).
    Friend,
}

/// A button of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Act {
    Join,
    OpenMenu,
    Share,
    Close,
}

/// The buttons for `kind`, top to bottom.
pub fn acts(kind: Kind) -> Vec<Act> {
    match kind {
        Kind::World { join: true } => vec![Act::Join, Act::OpenMenu, Act::Close],
        Kind::World { join: false } => vec![Act::OpenMenu, Act::Close],
        Kind::Picture => vec![Act::Share, Act::Close],
        Kind::Friend => vec![Act::Close],
    }
}

/// The most buttons a pane has: its picture holds that many rows, those it does not use left empty (nothing there to point at).
pub const ROWS: usize = 3;
/// Its picture: a row a button, a gap between them.
pub const PX: [u32; 2] = [360, ROW_PX as u32 * ROWS as u32 + GAP_PX as u32 * (ROWS as u32 - 1)];
const ROW_PX: f32 = 84.0;
const GAP_PX: f32 = 14.0;
/// Its width in the play space: a button is 3.5 cm high there, its words a little over 1 cm, a laser's easy target from a metre.
pub const WIDTH_M: f32 = 0.15;
const PER_M: f32 = PX[0] as f32 / WIDTH_M;
/// Its height in the play space.
pub fn height_m() -> f32 {
    PX[1] as f32 / PER_M
}
/// How far right of the view's edge it stands, as seen from the eyes.
const GAP_M: f32 = 0.03;
/// How much of a capture's radius its content reaches up, mostly (as the hint has it): the pane's top stands about there.
const TOP_OF_RADIUS: f32 = 0.7;
/// A tool this close to it (its tip within this of its face, over it) is on it, laser or none.
const TOUCH_M: f32 = 0.03;

/// Level, to the right as seen from `eye`.
fn right_of(middle: V3, eye: V3) -> V3 {
    let towards = stereo::sub(eye, middle);
    let flat = (towards[0] * towards[0] + towards[2] * towards[2]).sqrt().max(1e-4);
    [towards[2] / flat, 0.0, -towards[0] / flat]
}

/// Where the pane hangs for a view whose middle is `middle`, reaching `radius`, seen from `eye`: right of it, its top at the
/// view's top, facing the eyes.
pub fn place(middle: V3, radius: f32, eye: V3) -> vr::Matrix34 {
    let across = stereo::scale(right_of(middle, eye), radius + GAP_M + WIDTH_M / 2.0);
    let up = (radius * TOP_OF_RADIUS - height_m() / 2.0).max(0.0);
    super::small_hint::facing(stereo::add(stereo::add(middle, across), [0.0, up, 0.0]), eye)
}

/// Where a tool at `tip` pointing along `along` is on the pane at `place`, from its picture's top left (0 to 1): its ray across its
/// face, or the tool itself held against it.
pub fn at(place: &vr::Matrix34, tip: V3, along: V3) -> Option<[f32; 2]> {
    let middle = stereo::position(place);
    let (x, y, normal) = (stereo::axis(place, 0), stereo::axis(place, 1), stereo::axis(place, 2));
    let (half_w, half_h) = (WIDTH_M / 2.0, height_m() / 2.0);
    let uv = |p: V3| {
        let d = stereo::sub(p, middle);
        let (u, v) = (stereo::dot(d, x), stereo::dot(d, y));
        (u.abs() <= half_w && v.abs() <= half_h).then(|| [(u + half_w) / WIDTH_M, (half_h - v) / height_m()])
    };
    // Held against it.
    if stereo::dot(stereo::sub(tip, middle), normal).abs() <= TOUCH_M {
        if let Some(on) = uv(tip) {
            return Some(on);
        }
    }
    let facing = stereo::dot(along, normal);
    if facing.abs() < 1e-3 {
        return None;
    }
    let distance = stereo::dot(stereo::sub(middle, tip), normal) / facing;
    if distance <= 0.0 {
        return None;
    }
    uv(stereo::add(tip, stereo::scale(along, distance)))
}

/// The row of a button at `uv` (from the picture's top left) among `count`: none in the gaps, under the last, or off it.
pub fn row_at(uv: [f32; 2], count: usize) -> Option<usize> {
    if !(0.0..=1.0).contains(&uv[0]) {
        return None;
    }
    let y = uv[1] * PX[1] as f32;
    let row = (y / (ROW_PX + GAP_PX)).floor();
    if row < 0.0 || row as usize >= count.min(ROWS) {
        return None;
    }
    (y - row * (ROW_PX + GAP_PX) <= ROW_PX).then_some(row as usize)
}

fn row_rect(row: usize) -> Rect {
    Rect::from_min_size(pos2(0.0, row as f32 * (ROW_PX + GAP_PX)), vec2(PX[0] as f32, ROW_PX))
}

/// A button's words.
pub fn words(act: Act) -> &'static str {
    match act {
        Act::Join => tr("Join"),
        Act::OpenMenu => tr("Open menu"),
        Act::Share => tr(super::super::orbit::panels::share_sheet::SHARE_TO),
        Act::Close => tr("Close"),
    }
}

/// The offsets of the dark edge round its words, as the hint's (Enzo: no frame, readable on a bright world as on a dark one).
const EDGE: [egui::Vec2; 8] = [vec2(-2.0, 0.0), vec2(2.0, 0.0), vec2(0.0, -2.0), vec2(0.0, 2.0), vec2(-1.5, -1.5), vec2(1.5, -1.5), vec2(-1.5, 1.5), vec2(1.5, 1.5)];

/// Its picture: a pill a button, its icon and words; the one pointed at in the accent, pressed a little smaller.
pub fn paint(p: &Painter, acts: &[Act], hover: Option<usize>, pressed: Option<usize>) {
    for (row, act) in acts.iter().take(ROWS).enumerate() {
        let rect = row_rect(row);
        let rect = if pressed == Some(row) { rect.shrink(4.0) } else { rect.shrink(1.0) };
        let lit = hover == Some(row);
        let fill = if lit { orbit_look::accent() } else { theme::alpha(theme::ink_900(), 0.9) };
        let ink = if lit { orbit_look::on_accent() } else { Color32::WHITE };
        p.rect_filled(rect, rect.height() / 2.0, fill);
        if !lit {
            p.rect_stroke(rect, rect.height() / 2.0, egui::Stroke::new(2.0, theme::white(0.22)), egui::StrokeKind::Inside);
        }
        let glyph = match act {
            Act::Join => icons::SIGN_IN,
            Act::OpenMenu => icons::SQUARES_FOUR,
            Act::Share => icons::USERS,
            Act::Close => icons::X,
        };
        let font = theme::font(30.0, weight::BOLD);
        let room = rect.width() - 96.0;
        let text = super::super::orbit::panels::fit(p, words(*act), &font, room);
        let wide = p.layout_no_wrap(text.clone(), font.clone(), ink).size().x;
        let left = rect.center().x - (wide + 44.0) / 2.0;
        widgets::icon(p, pos2(left + 15.0, rect.center().y), glyph, 30.0, ink);
        if !lit {
            for by in EDGE {
                p.text(pos2(left + 44.0, rect.center().y) + by, Align2::LEFT_CENTER, &text, font.clone(), theme::alpha(Color32::BLACK, 0.5));
            }
        }
        p.text(pos2(left + 44.0, rect.center().y), Align2::LEFT_CENTER, text, font, ink);
    }
}

/// Its overlay.
pub struct SmallPane {
    handle: vr::OverlayHandle,
    canvas: Canvas,
    presented: crate::overlay::presented::Presented,
    /// What its picture shows: its buttons, the one pointed at, the one pressed, the language.
    drawn: Option<(Vec<Act>, Option<usize>, Option<usize>, Language)>,
    shown: bool,
}

impl SmallPane {
    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        let handle = crate::overlay::slots::create(overlay, &format!("{key}.small-pane"), "Buttons beside a small 3D view").map_err(|c| crate::overlay::slots::failed("the small view's pane: SteamVR overlay error", c))?; // i18n: not shown (the overlay's name in SteamVR)
        let _ = overlay.set_width_in_meters(handle, WIDTH_M);
        let _ = overlay.set_flag(handle, vr::overlay_flag::IS_PREMULTIPLIED, true);
        // Over the capture, and under N4N0's menu and the panels, as the hint and the chips.
        let _ = overlay.set_sort_order(handle, 3);
        Ok(Self { handle, canvas: Canvas::new(PX[0], PX[1]), presented: Default::default(), drawn: None, shown: false })
    }

    /// For `vr-test.log`.
    pub fn report(&self) -> String {
        format!("pane {:?}", self.drawn.as_ref().filter(|_| self.shown).map(|d| (&d.0, d.1))) // i18n: not shown (a log's line)
    }

    /// A press decided from its place, taken only while SteamVR shows its current picture.
    pub(super) fn press(&self, pressed: bool) -> bool {
        self.presented.press(pressed)
    }

    /// Shows `acts` at `place`, `hover` the row pointed at and `pressed` the one a trigger is down on; or nothing.
    pub(super) fn update(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, at: Option<(vr::Matrix34, &[Act], Option<usize>, Option<usize>)>) {
        self.presented.hand_over(None, std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, self.canvas.pixels(), PX[0], PX[1], r));
        let Some((place, acts, hover, pressed)) = at else {
            if std::mem::take(&mut self.shown) {
                let _ = overlay.hide(self.handle);
            }
            return;
        };
        let look = (acts.to_vec(), hover, pressed, language());
        if self.drawn.as_ref() != Some(&look) {
            if self.drawn.as_ref().is_none_or(|d| d.0 != look.0 || d.3 != look.3) {
                self.canvas.invalidate();
            }
            for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
                self.canvas.paint(0.0, |p| paint(p, acts, hover, pressed));
            }
            let damage = self.canvas.damage();
            self.presented.hand_over(damage, std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, self.canvas.pixels(), PX[0], PX[1], r));
            self.drawn = Some(look);
        }
        let _ = overlay.set_transform_absolute(self.handle, &place);
        if !self.shown {
            let _ = overlay.show(self.handle);
            self.shown = true;
        }
    }

    pub fn destroy(&self, overlay: &vr::Overlay) {
        let _ = overlay.destroy(self.handle);
    }
}

/// A trigger's press on the pane, acted on when let go (as the share chip's): `down` the hand and row a pull began on; `on` each hand's
/// row now; `triggers` each hand's trigger, `were` last turn's. Returns the row to act on now. A row gone under the held trigger (the
/// pane changed, the laser moved off) does nothing.
pub fn release(down: &mut Option<(usize, usize)>, on: [Option<usize>; 2], triggers: [bool; 2], were: [bool; 2]) -> Option<usize> {
    match *down {
        None => {
            *down = (0..2).find_map(|h| (triggers[h] && !were[h]).then_some(on[h]).flatten().map(|row| (h, row)));
            None
        }
        Some((h, row)) if !triggers[h] => {
            *down = None;
            (on[h] == Some(row)).then_some(row)
        }
        Some(_) => None,
    }
}

/// For the offline review: `small-pane-<what>.png`, each kind at rest and with a button pointed at.
pub fn shots(out: &std::path::Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let cases: [(&str, Kind, Option<usize>); 6] = [
        ("world", Kind::World { join: true }, None),
        ("world-join-pointed", Kind::World { join: true }, Some(0)),
        ("world-signed-out", Kind::World { join: false }, None),
        ("picture", Kind::Picture, None),
        ("picture-share-pointed", Kind::Picture, Some(0)),
        ("friend-close-pointed", Kind::Friend, Some(0)),
    ];
    for (name, kind, hover) in cases {
        let mut canvas = Canvas::new(PX[0], PX[1]);
        for _ in 0..2 {
            canvas.paint(0.0, |p| paint(p, &acts(kind), hover, None));
        }
        // As it shows over a dark world and over a bright one (its pixels are premultiplied).
        for (world, ground) in [("dark", [38u8, 44, 52]), ("bright", [214u8, 206, 190])] {
            let over: Vec<u8> = canvas
                .pixels()
                .chunks_exact(4)
                .flat_map(|px| {
                    let a = px[3] as f32 / 255.0;
                    let mix = |i: usize| (px[i] as f32 + ground[i] as f32 * (1.0 - a)).round().min(255.0) as u8;
                    [mix(0), mix(1), mix(2), 255]
                })
                .collect();
            super::shots::write_png(&out.join(format!("small-pane-{name}-{world}.png")), PX[0], PX[1], &over)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1201 B: a world's capture gets Join (with a VRChat session), Open menu and Close; a 3D picture Share to … and Close;
    /// a friend's view Close alone. Close always last, where the eye finds it.
    #[test]
    fn each_kind_has_its_buttons_and_close_last() {
        assert_eq!(acts(Kind::World { join: true }), [Act::Join, Act::OpenMenu, Act::Close]);
        assert_eq!(acts(Kind::World { join: false }), [Act::OpenMenu, Act::Close]);
        assert_eq!(acts(Kind::Picture), [Act::Share, Act::Close]);
        assert_eq!(acts(Kind::Friend), [Act::Close]);
        for kind in [Kind::World { join: true }, Kind::World { join: false }, Kind::Picture, Kind::Friend] {
            assert!(acts(kind).len() <= ROWS && acts(kind).last() == Some(&Act::Close));
        }
    }

    /// It stands right of the view as seen from the eyes, clear of it, facing them; a laser across a row is on that row, one past
    /// it or in a gap on nothing (what is behind gets nothing taken from it); a row it does not have is nothing.
    #[test]
    fn it_stands_beside_the_view_and_a_laser_finds_its_rows() {
        let middle = [0.0, 1.0, -1.0];
        let eye = [0.0, 1.6, 0.0];
        let radius = 0.2;
        let place = place(middle, radius, eye);
        let at_m = stereo::position(&place);
        // Right of the view (towards +x seen from the eye looking at -z), clear of its round.
        assert!(at_m[0] - WIDTH_M / 2.0 >= radius + 0.01, "{at_m:?}");
        // Facing the eye.
        let to_eye = stereo::sub(eye, at_m);
        assert!(stereo::dot(stereo::axis(&place, 2), to_eye) > 0.0);
        // A laser from the eye at each row's middle.
        let row_middle = |row: usize| {
            let v = (row as f32 * (ROW_PX + GAP_PX) + ROW_PX / 2.0) / PX[1] as f32;
            stereo::add(stereo::add(at_m, stereo::scale(stereo::axis(&place, 1), height_m() / 2.0 - v * height_m())), stereo::scale(stereo::axis(&place, 0), 0.01))
        };
        for row in 0..ROWS {
            let target = row_middle(row);
            let along = stereo::scale(stereo::sub(target, eye), 1.0 / stereo::length(stereo::sub(target, eye)));
            let uv = at(&place, eye, along).expect("on it");
            assert_eq!(row_at(uv, 3), Some(row), "{uv:?}");
            assert_eq!(row_at(uv, row), None, "a row it does not have");
        }
        // Off its side, or pointing away: nothing.
        let off = stereo::add(at_m, stereo::scale(stereo::axis(&place, 0), WIDTH_M));
        assert!(at(&place, eye, stereo::scale(stereo::sub(off, eye), 1.0 / stereo::length(stereo::sub(off, eye)))).is_none());
        assert!(at(&place, eye, [0.0, 0.0, 1.0]).is_none());
        // In a gap between two rows: nothing.
        let gap = (ROW_PX + GAP_PX / 2.0) / PX[1] as f32;
        assert_eq!(row_at([0.5, gap], 3), None);
    }

    /// A press acts when let go on the same row, with the hand that pulled; moved off or onto another row first, nothing; a trigger
    /// already held when it came is not a press.
    #[test]
    fn a_press_acts_when_let_go_on_the_same_row() {
        let mut down = None;
        assert_eq!(release(&mut down, [Some(1), None], [true, false], [false, false]), None);
        assert_eq!(down, Some((0, 1)));
        assert_eq!(release(&mut down, [Some(1), None], [true, false], [true, false]), None, "still held");
        assert_eq!(release(&mut down, [Some(1), None], [false, false], [true, false]), Some(1), "let go on it");
        assert_eq!(down, None);
        // Moved to another row before letting go.
        let _ = release(&mut down, [Some(0), None], [true, false], [false, false]);
        assert_eq!(release(&mut down, [Some(1), None], [false, false], [true, false]), None);
        // Held before it came on the pane: nothing begins.
        assert_eq!(release(&mut down, [Some(0), None], [true, false], [true, false]), None);
        assert_eq!(down, None);
        // The other hand's pull on it.
        let _ = release(&mut down, [None, Some(0)], [false, true], [false, false]);
        assert_eq!(release(&mut down, [None, Some(0)], [false, false], [false, true]), Some(0));
    }

    #[test]
    fn its_words_are_in_every_language_and_fit() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                for act in [Act::Join, Act::OpenMenu, Act::Share, Act::Close] {
                    assert_ne!(words(act), "", "{language:?}");
                }
                let mut canvas = Canvas::new(PX[0], PX[1]);
                for kind in [Kind::World { join: true }, Kind::Picture] {
                    for _ in 0..2 {
                        canvas.paint(0.0, |p| paint(p, &acts(kind), Some(0), None));
                    }
                }
                assert!(canvas.pixels().iter().any(|&b| b != 0));
            });
        }
    }
}
