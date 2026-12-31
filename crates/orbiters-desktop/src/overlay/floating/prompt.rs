//! "Talk with N4N0?" in the play space ([`crate::wake_offer`], N4N0-11): while the wake word heard during a call has it up,
//! a band before the eyes, a little below their line, where they looked when it came (it stays there: a laser can aim at
//! it, and it does not swim with the head), pressed as the strip is (either hand's laser on it, a pull of its trigger).
//! It shows for the offer's few seconds only, its line of time left shrinking, and goes by itself.

use super::space::{self, Quad};
use crate::overlay::{Canvas, Presenter, SharedCtx};
use crate::wake_offer::{paint_vr, VR_PX, VR_WIDTH_M};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};

/// How far before the eyes, and how far under their line, it comes.
const DISTANCE_M: f32 = 0.6;
const BELOW_M: f32 = 0.16;
/// Over the panel and its bar, under the lasers, as the watch.
const SORT_ORDER: u32 = 12;
/// Steps of its line of time left that are painted (about ten a second over six seconds).
const STEPS: f32 = 60.0;


pub struct Prompt {
    handle: vr::OverlayHandle,
    canvas: Option<Canvas>,
    presented: crate::overlay::presented::Presented,
    /// Its picture's size and its width in the play space, as its face takes ([`Face::size`]).
    px: [u32; 2],
    width_m: f32,
    /// The offer it shows, and where it was put for it.
    placed: Option<(u64, Matrix34)>,
    /// The offer pressed here: it goes at once, before the app's word that it was taken.
    pressed: Option<u64>,
    visible: bool,
    /// What its picture shows: which face, hovered, the language, the step of time left.
    drawn: Option<(Face, bool, orbiters_i18n::Language, u32)>,
    /// Or a face of the shared 3D view's ([`Self::paint_with`]): a digest of what it shows.
    drawn_with: Option<u64>,
    /// What SteamVR confirmed of the offer placed: the only ground on which it says it shows it.
    evidence: Evidence,
    /// Where the face it shows goes before the eyes ([`Face::spot`]).
    spot: (f32, f32, f32),
    /// It is put before the eyes again when they turned far from it: what lasts, and has the only way out.
    comes_back: bool,
    /// Its alpha as SteamVR has it (the world notice fades in and out at it, with no new picture).
    alpha: f32,
}

/// What SteamVR confirmed of the band for the offer placed (night4, verify2 SWEEP-7): put where it goes, made visible,
/// its picture taken. A refused call means it does not show that offer, and the window's countdown does not run on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Evidence {
    placed: bool,
    shown: bool,
    pictured: bool,
}

impl Evidence {
    fn confirms(&self) -> bool {
        self.placed && self.shown && self.pictured
    }
}

/// What the band asks: "Talk with N4N0?" (`crate::wake_offer`), or "Orbiters - N4N0 will minimize to save memory" with
/// Keep open and its seconds left (`crate::window_rest`). One band, one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Talk,
    KeepOpen { seconds: u64 },
    /// "No 3D picture of this world yet" with "Take a 3D picture" and its cross (`crate::world_notice`, REQUEST13, made
    /// discreet by Request20); whether it says the point a picture there earns, the part a laser is on.
    /// `tall`: with its avatar switch (batch 1129 D), a third row (painted with its notice, [`Prompt::paint_with`]).
    World { earns_one: bool, on: Option<crate::world_notice::Part>, tall: bool },
    /// The avatar gun's card (`crate::avatar_gun_ui`): its question (`ask`) straight ahead, its notices low and to the right;
    /// the first change's notice (`tall`) with its hint under it.
    Gun { ask: bool, tall: bool },
    /// A friend alert (`crate::friend_watch_ui`, batch 1130 K): the world notice's card and place.
    Watch,
    /// A 3D picture just taken, with its shares (`crate::overlay::offer_card`, batch 1201 B round 2): the world notice's place.
    Capture,
    /// A larger group photo announcement card (`crate::social_notice_ui`, batch 1211): bottom center.
    GroupPhoto,
    /// A "Want to play with you" card (`crate::social_notice_ui`, batch 1211): bottom center.
    WantToPlay,
    /// The question to link the VRChat account played here (`crate::vrchat_link_ui`); `tall` with a line under it.
    Link { tall: bool },
    /// VRChat being started (`crate::launching`), or why it was not (`failed`): straight ahead, or over our menu while that stands there. It comes back before
    /// who turns away from it ([`Prompt::place`]).
    Launching { failed: bool, over_menu: bool },
}

impl Face {
    /// Its picture's size and width: the world notice has a row for its words and one for its action.
    pub fn size(self) -> ([u32; 2], f32) {
        match self {
            Face::Watch => (crate::world_notice::VR_PX, crate::world_notice::VR_WIDTH_M),
            Face::World { tall: false, .. } => (crate::world_notice::VR_TALL_PX, crate::world_notice::VR_WIDTH_M),
            Face::World { tall: true, .. } => (crate::world_notice::VR_TALLER_PX, crate::world_notice::VR_WIDTH_M),
            Face::Gun { tall: false, .. } => (crate::avatar_gun_ui::VR_PX, crate::avatar_gun_ui::VR_WIDTH_M),
            Face::Gun { tall: true, .. } => (crate::avatar_gun_ui::VR_TALL_PX, crate::avatar_gun_ui::VR_WIDTH_M),
            Face::Capture => (crate::overlay::offer_card::VR_PX, crate::overlay::offer_card::VR_WIDTH_M),
            Face::GroupPhoto => (crate::social_notice_ui::GROUP_VR_PX, crate::social_notice_ui::GROUP_VR_WIDTH_M),
            Face::WantToPlay => (crate::social_notice_ui::PLAY_VR_PX, crate::social_notice_ui::PLAY_VR_WIDTH_M),
            Face::Link { tall: false } => (crate::vrchat_link_ui::VR_PX, crate::vrchat_link_ui::VR_WIDTH_M),
            Face::Link { tall: true } => (crate::vrchat_link_ui::VR_TALL_PX, crate::vrchat_link_ui::VR_WIDTH_M),
            Face::Launching { failed: false, .. } => (crate::launching::VR_PX, crate::launching::VR_WIDTH_M),
            Face::Launching { failed: true, .. } => (crate::launching::VR_FAILED_PX, crate::launching::VR_WIDTH_M),
            _ => (VR_PX, VR_WIDTH_M),
        }
    }

    /// Where it goes before the eyes when it comes: how far ahead, how far under their line, how far right of where the
    /// head faces, in metres. The world notice low and to the right, out of the way (Request20), lower still since batch 1215 (it
    /// comes on arriving in a world, [`crate::world_notice::VR_ARRIVAL_SPOT`]); the cards that share its place a little higher;
    /// the rest straight ahead.
    pub fn spot(self) -> (f32, f32, f32) {
        match self {
            // The card of a 3D picture just taken too (batch 1235, Enzo: "make this popup appear lower on the view so it's less annoying").
            Face::World { .. } | Face::Capture => {
                let s = crate::world_notice::VR_ARRIVAL_SPOT;
                (s.distance, s.below, s.right)
            }
            Face::Gun { ask: false, .. } | Face::Watch => {
                let s = crate::world_notice::VR_SPOT;
                (s.distance, s.below, s.right)
            }
            Face::GroupPhoto => crate::social_notice_ui::GROUP_VR_SPOT,
            Face::WantToPlay => crate::social_notice_ui::PLAY_VR_SPOT,
            Face::Link { .. } => crate::vrchat_link_ui::VR_SPOT,
            Face::Launching { over_menu: false, .. } => crate::launching::VR_SPOT,
            Face::Launching { over_menu: true, .. } => crate::launching::VR_OVER_MENU,
            _ => (DISTANCE_M, BELOW_M, 0.0),
        }
    }
}

/// How far to a side a card that comes back is let go, and how far off: out of a headset's view, so that it is not seen to jump.
const BACK_AT_DEGREES: f32 = 60.0;
const BACK_AT_M: f32 = 3.0;

impl Prompt {
    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        let handle = crate::overlay::slots::create(overlay, &format!("{key}.wakeoffer"), "Orbiters talk with N4N0").map_err(|c| crate::overlay::slots::failed("talk with N4N0: SteamVR overlay error", c))?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_width_in_meters(handle, VR_WIDTH_M);
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, SORT_ORDER);
        Ok(Self { handle, canvas: None, presented: Default::default(), px: VR_PX, width_m: VR_WIDTH_M, placed: None, pressed: None, visible: false, drawn: None, drawn_with: None, evidence: Evidence::default(), spot: Face::Talk.spot(), comes_back: false, alpha: 1.0 })
    }

    pub(in crate::overlay) fn evict(&mut self, presenter: &mut Presenter) {
        if self.canvas.take().is_some() || self.drawn.is_some() || self.drawn_with.is_some() {
            presenter.forget(self.handle);
            self.drawn = None;
            self.drawn_with = None;
            self.presented = Default::default();
        }
    }

    pub(in crate::overlay) fn evict_if_hidden(&mut self, presenter: &mut Presenter) {
        if !self.visible && self.canvas.is_some() {
            self.evict(presenter);
        }
    }

    /// At the size `face` takes (before [`Prompt::place`]): another size is a new picture, placed again.
    pub fn fit(&mut self, overlay: &vr::Overlay, face: Face) {
        let (px, width_m) = face.size();
        self.comes_back = matches!(face, Face::Launching { .. });
        if face.spot() != self.spot {
            self.spot = face.spot();
            self.placed = None;
        }
        if px != self.px || width_m != self.width_m {
            if let Some(canvas) = self.canvas.as_mut() {
                canvas.resize(px[0], px[1], 1.0);
            }
            self.px = px;
            self.width_m = width_m;
            let _ = overlay.set_width_in_meters(self.handle, width_m);
            self.placed = None;
            self.drawn = None;
            self.drawn_with = None;
        }
    }

    fn height_m(&self) -> f32 {
        self.width_m * self.px[1] as f32 / self.px[0] as f32
    }

    pub fn destroy(&self, overlay: &vr::Overlay) {
        let _ = overlay.destroy(self.handle);
    }

    /// Where it is this turn: for `offer` (none hides it), before the eyes at `head` when the offer came. Returns it as a target.
    /// `offer`: the id of what it asks (ids of both kinds kept apart by the caller).
    pub fn place(&mut self, overlay: &vr::Overlay, offer: Option<u64>, head: Option<&Matrix34>) -> Option<Quad> {
        let Some(id) = offer.filter(|id| self.pressed != Some(*id)) else {
            self.placed = None;
            self.evidence = Evidence::default();
            if self.visible {
                let _ = overlay.hide(self.handle);
                self.visible = false;
            }
            return None;
        };
        let turned = |at: &Matrix34| self.comes_back && head.is_some_and(|h| space::left_behind(at, h, BACK_AT_DEGREES, BACK_AT_M));
        if self.placed.is_none_or(|(placed, at)| placed != id || turned(&at)) {
            // A new offer: where the eyes look now (a word heard again moves it there again), whole at once.
            let (distance, below, right) = self.spot;
            let at = space::before_eyes_aside(head?, distance, below, right);
            if self.alpha != 1.0 && overlay.set_alpha(self.handle, 1.0).is_ok() {
                self.alpha = 1.0;
            }
            self.evidence = Evidence { placed: overlay.set_transform_absolute(self.handle, &at).is_ok(), ..Evidence::default() };
            self.placed = Some((id, at));
            self.drawn = None;
            self.drawn_with = None;
        } else if !self.evidence.placed {
            // Refused before: asked again each turn.
            let (_, at) = self.placed?;
            self.evidence.placed = overlay.set_transform_absolute(self.handle, &at).is_ok();
        }
        let (_, at) = self.placed?;
        if !self.visible {
            if overlay.set_alpha(self.handle, 1.0).is_ok() {
                self.alpha = 1.0;
            }
            // Refused: not visible, tried again next turn.
            self.visible = overlay.show(self.handle).is_ok();
            self.evidence.shown = self.visible;
        }
        Some(Quad { transform: at, width: self.width_m, height: self.height_m() })
    }

    /// Whether it shows the offer `id` now: only when SteamVR took its place, its visibility and its picture.
    pub fn showing(&self, id: u64) -> bool {
        self.visible && self.placed.is_some_and(|(placed, _)| placed == id) && self.evidence.confirms()
    }

    /// The band's picture that shows is of what it offers now (it may be pointed at and pressed).
    pub fn current(&self) -> bool {
        self.presented.current()
    }

    /// How much of it shows (the world notice's fade, [`crate::world_notice::opacity`]): SteamVR's alpha, said only when it
    /// changed by a step that shows (no new picture for it).
    pub fn fade(&mut self, overlay: &vr::Overlay, alpha: f32) {
        let alpha = (alpha.clamp(0.0, 1.0) * 64.0).round() / 64.0;
        if self.visible && alpha != self.alpha && overlay.set_alpha(self.handle, alpha).is_ok() {
            self.alpha = alpha;
        }
    }

    /// Pressed: it goes now.
    pub fn pressed(&mut self, overlay: &vr::Overlay, id: u64) {
        self.pressed = Some(id);
        self.place(overlay, None, None);
    }

    /// Its picture, painted when what it shows changed: lit under a laser (`hover`), `left` of its time.
    pub(in crate::overlay) fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, face: Face, hover: bool, left: f32) {
        if !self.visible {
            return;
        }
        let look = (face, hover, orbiters_i18n::language(), (left.clamp(0.0, 1.0) * STEPS).ceil() as u32);
        if self.drawn == Some(look) {
            return;
        }
        let first = self.drawn.is_none();
        self.drawn_with = None;
        let px = self.px;
        let ctx = shared.get_or_insert_with(SharedCtx::new).clone();
        let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, px[0], px[1], 1.0));
        for _ in 0..if first { 2 } else { 1 } {
            canvas.paint(0.0, |p| match face {
                Face::Talk => paint_vr(p, hover, left),
                Face::KeepOpen { seconds } => crate::window_rest::paint_band(p, hover, left, seconds),
                Face::World { earns_one, on, .. } => crate::world_notice::paint_vr(p, earns_one, on),
                // Painted with their cards ([`Prompt::paint_with`]).
                Face::Gun { .. } | Face::Watch | Face::Capture | Face::GroupPhoto | Face::WantToPlay | Face::Link { .. } | Face::Launching { .. } => {}
            });
        }
        let changed = if first { Some([0, 0, px[0], px[1]]) } else { canvas.damage() };
        if let Some(changed) = changed {
            if !self.presented.hand_over(Some(changed), std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), px[0], px[1], r)) {
                // Refused: the band does not show this picture; painted whole again next turn.
                self.evidence.pictured = false;
                self.drawn = None;
                return;
            }
        }
        // Its first picture taken (a later one only changes it), the band shows its offer.
        self.evidence.pictured |= first;
        self.drawn = Some(look);
    }

    /// A face of the shared 3D view's (`crate::shared_view_ui`), painted by `draw` when `look` (a digest of what it shows:
    /// its words, the pill under a laser, the language, the step of time left) changed.
    pub(in crate::overlay) fn paint_with(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, look: u64, draw: impl Fn(&egui::Painter)) {
        if !self.visible || self.drawn_with == Some(look) {
            return;
        }
        let first = self.drawn_with.is_none();
        self.drawn = None;
        let px = self.px;
        let ctx = shared.get_or_insert_with(SharedCtx::new).clone();
        let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, px[0], px[1], 1.0));
        for _ in 0..if first { 2 } else { 1 } {
            canvas.paint(0.0, |p| draw(p));
        }
        // At the band's size now (the caller fits it to "Talk with N4N0?"'s first: [`Self::fit`]).
        let changed = if first { Some([0, 0, px[0], px[1]]) } else { canvas.damage() };
        if let Some(changed) = changed {
            // Refused: this face is not shown; painted whole again next turn (as the offers' own picture). It is never
            // the countdown's evidence: that is only the countdown's own picture.
            if !self.presented.hand_over(Some(changed), std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), px[0], px[1], r)) {
                self.drawn_with = None;
                return;
            }
        }
        self.drawn_with = Some(look);
    }
}

/// A digest of what a face shows, for [`Prompt::paint_with`].
pub use crate::social_notice_ui::look_of;

/// A digest of what a group photo announcement shows ([`crate::social_notice_ui`]) besides its part under the pointer and the language.
pub fn group_look(card: &crate::parts::social_notice::GroupPhotoCard) -> u64 {
    look_of((card.id, &card.group_name, &card.title, &card.message, &card.author_name, crate::social_notice_ui::art_version(&card.group_icon), format!("{:?}", card.action)))
}

/// A digest of what a friend's "want to play" card shows ([`crate::social_notice_ui`]) besides its part under the pointer and the language.
pub fn play_look(card: &crate::parts::social_notice::WantToPlayCard) -> u64 {
    look_of((card.id, &card.from_name, &card.subtitle, card.can_invite, crate::social_notice_ui::art_version(&card.from_icon), format!("{:?}", card.action)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A head at `at` facing `yaw` degrees from -Z (level).
    fn head(yaw: f32, at: space::V3) -> Matrix34 {
        let (s, c) = yaw.to_radians().sin_cos();
        space::from_axes([c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c], at)
    }

    /// Request20: the world notice comes low and to the right of where the head faces, whatever way it faces, facing the eyes;
    /// batch 1215 (Enzo: "put the 3D picture pop up lower when entering a world"): about 16° right and 32° down, its near edge
    /// under where the eyes rest on arriving (25° and more down, where at 19° it sat in what they looked at), its far corner
    /// still well inside a headset's view (under 40°), not on the floor (under 0.45 m below the eyes), within a laser's reach.
    /// The cards that share its old place keep it; every other face still comes straight ahead.
    /// The card of a start stands straight ahead where one reads, a little under the eyes, and still: a glance aside leaves it, turning away or walking off
    /// has it come back, and right after it came it stays.
    #[test]
    fn the_card_of_a_start_stands_before_the_person_and_comes_back() {
        let (distance, below, right) = Face::Launching { failed: false, over_menu: false }.spot();
        assert!((1.4..=1.6).contains(&distance) && right == 0.0);
        assert!((3.0..=12.0).contains(&(below / distance).atan().to_degrees()));
        let first = head(20.0, [0.3, 1.6, 0.0]);
        let at = space::before_eyes_aside(&first, distance, below, right);
        let gone = |h: &Matrix34| space::left_behind(&at, h, BACK_AT_DEGREES, BACK_AT_M);
        for (yaw, left) in [(20.0, false), (65.0, false), (-25.0, false), (100.0, true), (-60.0, true), (200.0, true)] {
            assert_eq!(gone(&head(yaw, [0.3, 1.6, 0.0])), left, "{yaw}");
        }
        // Four metres back from it, still facing it.
        let back = first.m.map(|row| row[2]);
        assert!(gone(&head(20.0, [0.3 + 4.0 * back[0], 1.6, 4.0 * back[2]])), "walked off");
        // Looking up at the pictures, past the top: the head's heading turns round, the card does not.
        let up = Matrix34 { m: [[-1.0, 0.0, 0.0, 0.3], [0.0, -0.17, -0.985, 1.6], [0.0, -0.985, 0.17, 0.0]] };
        assert!(!gone(&up));
        let turned = head(200.0, [0.3, 1.6, 0.0]);
        assert!(!space::left_behind(&space::before_eyes_aside(&turned, distance, below, right), &turned, BACK_AT_DEGREES, BACK_AT_M));
    }

    #[test]
    fn the_world_notice_comes_low_and_right_of_the_gaze() {
        for face in [Face::World { earns_one: false, on: None, tall: false }, Face::Capture] {
        let (distance, below, right) = face.spot();
        let (px, width) = face.size();
        let height = width * px[1] as f32 / px[0] as f32;
        for (yaw, at) in [(0.0, [0.0, 1.6, 0.0]), (40.0, [1.0, 1.2, -2.0]), (135.0, [-0.5, 1.7, 0.4]), (-90.0, [0.0, 0.9, 0.0])] {
            let h = head(yaw, at);
            let placed = space::before_eyes_aside(&h, distance, below, right);
            let d = space::sub(space::position(&placed), space::position(&h));
            let (x, y, ahead) = (space::dot(d, space::axis(&h, 0)), space::dot(d, space::axis(&h, 1)), -space::dot(d, space::axis(&h, 2)));
            assert!((ahead - distance).abs() < 1e-4 && (x - right).abs() < 1e-4 && (y + below).abs() < 1e-4, "yaw {yaw}: {x} {y} {ahead}");
            let (across, down) = ((x / ahead).atan().to_degrees(), (-y / ahead).atan().to_degrees());
            assert!((12.0..=20.0).contains(&across) && (28.0..=35.0).contains(&down), "yaw {yaw}: {across}° right, {down}° down");
            let near_y = ((-y - height / 2.0) / ahead).atan().to_degrees();
            assert!(near_y >= 25.0, "yaw {yaw}: its top edge at {near_y}° down, in what is looked at");
            let (far_x, far_y) = (((x + width / 2.0) / ahead).atan().to_degrees(), ((-y + height / 2.0) / ahead).atan().to_degrees());
            assert!(far_x < 30.0 && far_y < 40.0, "yaw {yaw}: its far corner at {far_x}°, {far_y}°");
            assert!(-y + height / 2.0 < 0.45 && space::length(d) < 0.8, "yaw {yaw}: before the chest, in reach");
            let to_eyes = space::unit(space::scale(d, -1.0)).unwrap();
            assert!(space::dot(space::axis(&placed, 2), to_eyes) > 0.99, "yaw {yaw}: it faces the eyes");
        }
        }
        let shared = crate::world_notice::VR_SPOT;
        assert_eq!(Face::Watch.spot(), (shared.distance, shared.below, shared.right), "a friend alert keeps its place");
        assert_eq!(Face::Talk.spot(), (DISTANCE_M, BELOW_M, 0.0), "the other faces: straight ahead, as before");
        assert_eq!(Face::KeepOpen { seconds: 3 }.spot(), (DISTANCE_M, BELOW_M, 0.0));
    }
}
