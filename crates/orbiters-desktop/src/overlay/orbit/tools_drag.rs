//! "Grab to drag" (batch 1235, row 32): the camera's tools taken by a hand and put where the person wants them. A trigger or a grip held on the
//! button carries all of them with that hand, its turn too; let go, they stay there against VRChat's camera (or the hand they float above),
//! for the avatar worn.
//!
//! Where VRChat's panel is believed to be is not touched: the drag is an offset of the tools from it. When the panel turns out to be elsewhere
//! than believed (VRChat's own word of it, the eye's picture), the tools the person had already put right must not leave again: an offset made
//! before the panel's place was known takes that first correction in ([`ToolsDrag::corrected`]).

use super::camera_reckon::{then, undone, Fits};
use crate::camera_fits::ToolsAside;
use orbiters_core::settings::CameraToolsOn;
use orbiters_openvr::Matrix34;

/// The tools never go further than this from where they would stand (metres): their button stays in reach.
pub const MOST_M: f32 = 0.6;
/// Nearer than this to where they would stand, and turned less than [`ASIDE_RAD`], they are laid as if never dragged (springs, clear of the picture).
pub const ASIDE_M: f32 = 0.01;
pub const ASIDE_RAD: f32 = 0.035;

/// A hand holding the tools.
#[derive(Clone, Copy, Debug)]
struct Grab {
    on: CameraToolsOn,
    hand: usize,
    by_grip: bool,
    /// The tools' plane in the hand's frame.
    in_hand: Matrix34,
}

/// Where the person put the camera's tools, over the camera and above each hand, and the hand that holds them now.
#[derive(Debug, Default)]
pub struct ToolsDrag {
    avatar: Option<String>,
    places: [Option<ToolsAside>; 3],
    grab: Option<Grab>,
    /// Where VRChat's panel is was measured or said at this opening, not only guessed.
    known: bool,
    /// Lining the tools up by hand: laid without their offset meanwhile.
    pub asleep: bool,
}

fn index(on: CameraToolsOn) -> usize {
    match on {
        CameraToolsOn::Camera => 0,
        CameraToolsOn::LeftHand => 1,
        CameraToolsOn::RightHand => 2,
    }
}

/// The name a place is kept under.
fn key(on: CameraToolsOn) -> &'static str {
    ["camera", "left", "right"][index(on)]
}

const PLACES: [CameraToolsOn; 3] = [CameraToolsOn::Camera, CameraToolsOn::LeftHand, CameraToolsOn::RightHand];

fn far(m: &Matrix34) -> f32 {
    (0..3).map(|i| m.m[i][3].powi(2)).sum::<f32>().sqrt()
}

fn turned(m: &Matrix34) -> f32 {
    ((m.m[0][0] + m.m[1][1] + m.m[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0).acos()
}

/// Within [`MOST_M`].
fn limited(mut by: Matrix34) -> Matrix34 {
    let far = far(&by);
    if far > MOST_M {
        for row in &mut by.m {
            row[3] *= MOST_M / far;
        }
    }
    by
}

impl ToolsDrag {
    /// VRChat's camera opened with `avatar` worn: the tools where the person last put them for it. With no avatar said, where they are now stays
    /// for as long as the app runs.
    pub fn opened(&mut self, avatar: Option<&str>, fits: &Fits) {
        self.known = false;
        self.grab = None;
        if let Some(id) = avatar {
            self.places = PLACES.map(|on| fits.tools_aside(id, key(on)));
        } else if self.avatar.is_some() {
            self.places = Default::default();
        }
        self.avatar = avatar.map(str::to_owned);
    }

    /// The hand holding the tools, and whether by its grip.
    pub fn grabbed(&self) -> Option<(usize, bool)> {
        self.grab.map(|g| (g.hand, g.by_grip))
    }

    /// `hand`, at `pose`, takes the tools where they are (`tools`: their plane now).
    pub fn begin(&mut self, on: CameraToolsOn, hand: usize, by_grip: bool, pose: &Matrix34, tools: &Matrix34) {
        self.grab = Some(Grab { on, hand, by_grip, in_hand: then(&undone(pose), tools) });
    }

    /// The tools go with the hand that holds them; `base` is where they would stand undragged. A hand out of tracking keeps them where they are.
    /// Let go when they now float elsewhere than where they were taken.
    pub fn follow(&mut self, on: CameraToolsOn, base: &Matrix34, hands: [Option<Matrix34>; 2]) {
        let Some(grab) = self.grab else { return };
        if grab.on != on {
            self.grab = None;
            return;
        }
        let Some(hand) = hands[grab.hand] else { return };
        let by = limited(then(&undone(base), &then(&hand, &grab.in_hand)));
        self.places[index(on)] = Some(ToolsAside { at: by.m, settled: self.known || on != CameraToolsOn::Camera });
    }

    /// The hand let go. What moved, in metres and radians, where something did.
    pub fn end(&mut self) -> Option<(f32, f32)> {
        let grab = self.grab.take()?;
        let place = self.places[index(grab.on)].as_mut()?;
        place.settled = self.known || grab.on != CameraToolsOn::Camera;
        let by = Matrix34 { m: place.at };
        Some((far(&by), turned(&by)))
    }

    fn by(&self, on: CameraToolsOn) -> Option<Matrix34> {
        self.places[index(on)].filter(|_| !self.asleep).map(|p| Matrix34 { m: p.at })
    }

    /// The tools' plane, from where they would stand (`base`).
    pub fn placed(&self, on: CameraToolsOn, base: &Matrix34) -> Matrix34 {
        self.by(on).map_or(*base, |by| then(base, &by))
    }

    /// Where VRChat's picture most likely is, from where it is believed to be: dragged there by the person while nothing had measured it.
    pub fn picture(&self, base: &Matrix34) -> Matrix34 {
        match self.places[0] {
            Some(p) if !p.settled => self.placed(CameraToolsOn::Camera, base),
            _ => *base,
        }
    }

    /// Whether the tools stand apart from VRChat's panel by the person's choice: then nothing pushes them off its picture.
    pub fn aside(&self, on: CameraToolsOn) -> bool {
        self.grab.is_some_and(|g| g.on == on)
            || self.places[index(on)].is_some_and(|p| {
                let by = Matrix34 { m: p.at };
                !self.asleep && p.settled && (far(&by) > ASIDE_M || turned(&by) > ASIDE_RAD)
            })
    }

    /// VRChat's panel was found `by` from where it was believed (in the believed panel's frame). True when the tools stay where they are, which
    /// their person had put them before: the offset now has it, and needs keeping.
    pub fn corrected(&mut self, by: &Matrix34) -> bool {
        self.known = true;
        let Some(place) = self.places[0].as_mut().filter(|p| !p.settled) else { return false };
        *place = ToolsAside { at: limited(then(&undone(by), &Matrix34 { m: place.at })).m, settled: true };
        true
    }

    /// VRChat's panel is where it is believed to be. True when an offset is thereby settled, and needs keeping.
    pub fn confirmed(&mut self) -> bool {
        self.corrected(&Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] })
    }

    /// Back where they stand undragged (Reposition, or a lining up kept or forgotten). Whether they had been dragged.
    pub fn forget(&mut self, on: CameraToolsOn) -> bool {
        self.grab = self.grab.filter(|g| g.on != on);
        self.places[index(on)].take().is_some()
    }

    /// The avatar worn and what to keep of it, for the file.
    pub fn keep(&self, fits: &mut Fits) -> bool {
        let Some(id) = self.avatar.as_deref() else { return false };
        for on in PLACES {
            fits.keep_tools_aside(id, key(on), self.places[index(on)]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, z: f32) -> Matrix34 {
        Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]] }
    }

    fn rolled(m: Matrix34, a: f32) -> Matrix34 {
        let (s, c) = a.sin_cos();
        then(&m, &Matrix34 { m: [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] })
    }

    fn apart(a: &Matrix34, b: &Matrix34) -> (f32, f32) {
        let by = then(&undone(a), b);
        (far(&by), turned(&by))
    }

    const ON: CameraToolsOn = CameraToolsOn::Camera;

    /// Dragged from `base` by a hand that goes from `from` to `to`.
    fn dragged(drag: &mut ToolsDrag, base: &Matrix34, from: Matrix34, to: Matrix34) -> Matrix34 {
        drag.begin(ON, 1, false, &from, &drag.placed(ON, base));
        drag.follow(ON, base, [None, Some(to)]);
        let place = drag.placed(ON, base);
        drag.end();
        place
    }

    /// The tools go with the hand, its turn too, and stay on VRChat's camera from there as it is carried.
    #[test]
    fn the_tools_go_with_the_hand_and_then_with_the_camera() {
        let mut drag = ToolsDrag::default();
        let base = rolled(at(0.2, 1.3, -0.5), 0.3);
        let (from, to) = (at(0.4, 1.2, -0.3), rolled(at(0.35, 1.32, -0.28), 0.2));
        let rigid = then(&to, &then(&undone(&from), &base));
        let place = dragged(&mut drag, &base, from, to);
        let (m, rad) = apart(&place, &rigid);
        assert!(m < 1e-4 && rad < 2e-3, "{m} m, {rad} rad from where the hand put them");
        // VRChat's camera carried elsewhere: the tools keep their place against it.
        let carried = rolled(at(-0.4, 1.0, 0.3), -0.7);
        let (m, rad) = apart(&drag.placed(ON, &carried), &then(&carried, &then(&undone(&base), &rigid)));
        assert!(m < 1e-4 && rad < 2e-3, "{m} m, {rad} rad off after the camera was carried");
    }

    /// Put right by hand while VRChat's panel was believed 14 cm off; then VRChat says where it is: the tools do not leave, and the next
    /// correction (the panel really moved) carries them along.
    #[test]
    fn a_first_correction_does_not_undo_what_the_person_did() {
        let mut drag = ToolsDrag::default();
        let believed = at(0.0, 1.2, -0.5);
        let real = at(0.0, 1.34, -0.5);
        let put = dragged(&mut drag, &believed, at(0.1, 1.1, -0.4), at(0.1, 1.24, -0.4));
        assert!(apart(&put, &real).0 < 1e-4);
        assert_eq!(drag.picture(&believed).m, put.m, "until it is measured, VRChat's picture is taken to be where they put the tools");
        assert!(!drag.aside(ON), "the tools are on the picture, not apart from it");
        assert!(drag.corrected(&then(&undone(&believed), &real)));
        assert!(apart(&drag.placed(ON, &real), &put).0 < 1e-4, "the tools left the place they were put");
        assert!(!drag.corrected(&at(0.05, 0.0, 0.0)), "a settled offset takes no further correction in");
        assert!(apart(&drag.placed(ON, &real), &put).0 < 1e-4);
    }

    /// With VRChat's panel known, the tools put aside stay aside, whatever it does.
    #[test]
    fn an_offset_from_a_known_panel_is_kept_as_it_is() {
        let mut drag = ToolsDrag::default();
        assert!(!drag.confirmed());
        let base = at(0.0, 1.2, -0.5);
        dragged(&mut drag, &base, at(0.0, 1.0, 0.0), at(0.0, 1.1, 0.0));
        assert!(drag.aside(ON));
        assert_eq!(drag.picture(&base).m, base.m);
        let moved = at(0.3, 1.0, -0.2);
        assert!(!drag.corrected(&then(&undone(&base), &moved)));
        assert!(apart(&drag.placed(ON, &moved), &at(0.3, 1.1, -0.2)).0 < 1e-4);
    }

    /// A hand flung away does not take the tools out of reach.
    #[test]
    fn the_tools_stay_within_reach() {
        let mut drag = ToolsDrag::default();
        let base = at(0.0, 1.2, -0.5);
        let place = dragged(&mut drag, &base, at(0.0, 1.0, 0.0), at(3.0, 1.0, 0.0));
        assert!((apart(&base, &place).0 - MOST_M).abs() < 1e-3);
    }

    /// Kept for the avatar and for where the tools float, read back at its next opening, in no other avatar's; forgotten when asked.
    #[test]
    fn kept_for_its_avatar_and_hand() {
        let mut fits = Fits::default();
        let mut drag = ToolsDrag::default();
        let base = at(0.0, 1.2, -0.5);
        drag.opened(Some("one"), &fits);
        let put = dragged(&mut drag, &base, at(0.0, 1.0, 0.0), at(0.1, 1.1, 0.0));
        assert!(drag.keep(&mut fits));
        let fits = Fits::parse(&serde_json::to_string(&fits).unwrap());
        let mut next = ToolsDrag::default();
        next.opened(Some("one"), &fits);
        assert!(apart(&next.placed(ON, &base), &put).0 < 1e-4);
        assert_eq!(next.placed(CameraToolsOn::LeftHand, &base).m, base.m);
        next.opened(Some("two"), &fits);
        assert_eq!(next.placed(ON, &base).m, base.m);
        next.opened(Some("one"), &fits);
        assert!(next.forget(ON));
        let mut fits = fits;
        next.keep(&mut fits);
        assert_eq!(fits.tools_aside("one", "camera"), None);
    }
}
