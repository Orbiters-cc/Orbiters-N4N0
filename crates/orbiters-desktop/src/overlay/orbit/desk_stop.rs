//! "Stop translating" on the desktop (batch 1213): while live translation reads VRChat's window and no menu is open (VRChat's
//! Quick Menu, wheel, main menu or camera panel, or any of ours), a small chip at the top centre of VRChat's window, the
//! headset's control's face ([`crate::overlay::floating::stop::paint_in`]). It is a corner card ([`super::desk_notice::Card`]):
//! a window of its own that never takes the focus and takes the mouse on its own pixels only, everything around it going to
//! the game. A click on it turns live translation off and it goes at once; with VRChat holding the pointer, Left Alt and 1
//! presses it (its key cap shows while Left Alt is held), unless a corner card in the bottom corner has the keys then.
//! Quiet: faint until the pointer is on it, at the top where VRChat's HUD has nothing (its hints are in the top corners).

#[cfg(windows)]
use super::desk_notice::Shown;
#[cfg(windows)]
use crate::backend::Ctl;
use egui::{pos2, vec2, Pos2, Rect, Vec2};

/// Its size in its units (the corner cards' zoom, [`place`]).
pub(crate) const SIZE: Vec2 = vec2(200.0, 44.0);
/// Its gap under the window's top edge, in its units.
const TOP: f32 = 10.0;

/// The one part it has.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    Stop,
}

/// It, while it shows: `session` counts the times translation came on, so that after a press it shows again the next time.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StopChip {
    pub session: u64,
}

/// Where it lies in a VRChat window of `client` pixels, and its zoom: at the top, in the middle, at the corner cards' zoom.
/// None when anything of `parts` lies there (nothing does with no menu open, but it never covers anything of ours).
pub(crate) fn place(client: Vec2, parts: &[Rect]) -> Option<(Rect, f32)> {
    let zoom = (client.y / 800.0).min(client.x / 1100.0).clamp(0.7, 2.0);
    let size = SIZE * zoom;
    let r = Rect::from_min_size(pos2((client.x - size.x) / 2.0, TOP * zoom), size);
    (Rect::from_min_size(Pos2::ZERO, client).contains_rect(r) && !parts.iter().any(|p| p.intersects(r.expand(4.0)))).then_some((r, zoom))
}

/// Whether it shows: translation reads VRChat's window, and no menu of VRChat's (`vrchat_menu`: its Quick Menu, wheel, main
/// menu or camera panel) or of ours (`ours`) is open.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn shown(reads_window: bool, vrchat_menu: bool, ours: bool) -> bool {
    reads_window && !vrchat_menu && !ours
}

#[cfg(windows)]
impl Shown for StopChip {
    type Part = Part;
    fn id(&self) -> u64 {
        self.session
    }
    fn up(&self, _now_ms: u64) -> bool {
        true
    }
    fn size(&self) -> Vec2 {
        SIZE
    }
    fn place(&self, client: Vec2, parts: &[Rect]) -> Option<(Rect, f32)> {
        place(client, parts)
    }
    fn part_at(&self, p: Pos2) -> Option<Part> {
        Rect::from_min_size(Pos2::ZERO, SIZE).shrink(2.0).contains(p).then_some(Part::Stop)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        0
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Part>, _now_ms: u64) {
        crate::overlay::floating::stop::paint_in(p, Rect::from_min_size(Pos2::ZERO, SIZE * zoom), hover.is_some());
    }
    fn press(&self, backend: &Ctl, _part: Part) {
        super::super::vr_log::line("desk: stop translating pressed: live translation off"); // i18n: not shown (a log's line)
        if let Some(patch) = crate::footprint_view::TurnOff::Translation.patch() {
            backend.patch_settings(patch);
        }
    }
    fn opacity(&self, _now_ms: u64) -> f32 {
        1.0
    }
    fn keyed(&self) -> Vec<(Part, Rect)> {
        vec![(Part::Stop, Rect::from_min_size(Pos2::ZERO, SIZE))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [(f32, f32); 7] = [(800.0, 600.0), (1024.0, 768.0), (1280.0, 720.0), (1600.0, 900.0), (1920.0, 1080.0), (2560.0, 1440.0), (3440.0, 1440.0)];

    /// In every shape of VRChat's window it lies whole at the top, centred, small (under a fifth of the window's width and a
    /// twentieth of its height), clear of VRChat's hints in the top corners and of the bottom corner cards.
    #[test]
    fn it_lies_at_the_top_centre_of_every_window() {
        for (w, h) in SIZES {
            let client = vec2(w, h);
            let (r, _) = place(client, &[]).unwrap();
            assert!((r.center().x - w / 2.0).abs() < 0.5, "{client:?}: centred");
            assert!(r.top() > 0.0 && r.top() < h * 0.03, "{client:?}: at the top: {r:?}");
            assert!(r.width() < w * 0.2 && r.height() < h * 0.06, "{client:?}: small: {r:?}");
            // VRChat's hints: its top corners, a quarter of the width each.
            assert!(r.left() > w * 0.25 && r.right() < w * 0.75, "{client:?}: clear of the top corners");
            #[cfg(windows)]
            assert!(!super::super::desk_notice::rect(client).0.intersects(r));
        }
        // Something of ours over it: it does not lie on it.
        let client = vec2(1920.0, 1080.0);
        let (r, _) = place(client, &[]).unwrap();
        assert!(place(client, &[r.shrink(10.0)]).is_none());
    }

    /// Only the chip takes the pointer: its own rectangle, nothing around it.
    #[cfg(windows)]
    #[test]
    fn it_is_pressed_on_itself_only() {
        let chip = StopChip { session: 1 };
        assert_eq!(chip.part_at(pos2(SIZE.x / 2.0, SIZE.y / 2.0)), Some(Part::Stop));
        assert_eq!(chip.part_at(pos2(SIZE.x + 1.0, SIZE.y / 2.0)), None);
        assert_eq!(chip.part_at(pos2(-1.0, 3.0)), None);
        assert_eq!(chip.keyed().len(), 1, "Left Alt and 1");
    }

    #[test]
    fn it_shows_only_while_translating_with_no_menu_open() {
        assert!(shown(true, false, false));
        assert!(!shown(false, false, false), "translation off");
        assert!(!shown(true, true, false), "a menu of VRChat's");
        assert!(!shown(true, false, true), "a menu of ours");
    }
}
