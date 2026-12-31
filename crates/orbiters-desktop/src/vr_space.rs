//! VR settings (batch 1233): what the space calibration and the space drag say of themselves, what can be asked of them, and
//! their words and pictures. The window's page and the headset's sheet both draw from here, each in its own layout.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use orbiters_core::settings::{SpacePress, VrSpaceSettings};
use orbiters_i18n::tr;
use orbiters_ui::icons;
use serde::{Deserialize, Serialize};

pub mod buttons;
pub mod shaking;

/// The tile, the page and the sheet's name.
pub const TITLE: &str = orbiters_i18n::mark("VR settings");

/// The avatar worn before VRChat runs (overlay/worn), on by default (batch 1311).
pub const AVATAR_IN_VR: &str = orbiters_i18n::mark("Your avatar in SteamVR");
pub const AVATAR_IN_VR_ABOUT: &str = orbiters_i18n::mark("Wear the avatar you have selected as soon as you put the headset on, until VRChat takes over. It leaves the desktop window meanwhile. If its Unity project is on none of your computers, a plain figure stands in for it.");
/// Its mouth, shown with that one on (batch 1291).
pub const AVATAR_SPEAKS: &str = orbiters_i18n::mark("Mouth moves as you speak");
pub const AVATAR_SPEAKS_ABOUT: &str = orbiters_i18n::mark("Your avatar's mouth follows your voice in the mirror. Your microphone is open only while the mirror is. Nothing is recorded or sent.");
/// The same switch in Privacy, with all that the avatar in SteamVR listens to and looks at.
pub const MICROPHONE: &str = orbiters_i18n::mark("Your microphone moves your avatar's mouth");
pub const MICROPHONE_ABOUT: &str = orbiters_i18n::mark("In SteamVR, until VRChat takes over, and only while a mirror shows your avatar. If your microphone stays silent, N4N0 tries your others. The avatar also takes the colour of its light from a few rows of SteamVR's picture. All of it stays in memory: nothing is recorded or sent.");

/// Where lining the trackers up with the headset is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Calibration {
    /// Not offered here.
    #[default]
    Absent,
    SteamVrOff,
    /// Every device comes from the headset's own tracking: nothing to line up.
    OneSystem,
    /// No device of another tracking system is on.
    NoTracker,
    /// Another calibrator's driver runs: two would add up.
    OtherCalibrator,
    /// Measured beside another calibrator, whose own part is not known yet.
    Settling,
    /// Another calibrator corrects the trackers all the time: one made here would be corrected away.
    OtherMoves,
    /// N4N0's line-up is on while another calibrator runs; `kept`: as the newer of the two, also after a restart.
    Trying { within_mm: u16, kept: bool },
    /// SteamVR runs without the part of N4N0 that does it: loaded at SteamVR's next start.
    Restart,
    Ready,
    /// Started: the two devices held together are not told apart from the others yet.
    Looking,
    Measuring { done: f32, within_mm: Option<u16>, advice: Advice },
    /// Each tracker shaken in the hand with a controller.
    Shaking(shaking::Shaking),
    /// The two held did not stay together, or never moved enough.
    Failed,
    Lined { within_mm: u16 },
    /// Kept lined up by a tracker fixed to the headset.
    Following(Follow),
}

/// What would make the measure better now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Advice {
    #[default]
    GoOn,
    TurnMore,
    Slower,
    Tighter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Follow {
    /// The tracker on the headset is not told apart from the others yet.
    Looking,
    /// No tracker is on the headset.
    NoneFixed,
    Steady { within_mm: u16 },
    /// It slid on the headset: measured again.
    Slipped,
}

/// Space Calibrator, or a fork of it, in SteamVR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Other {
    #[default]
    None,
    On,
    /// Turned off from here: it can be turned on again.
    Off,
    /// On again, from SteamVR's next start.
    Waits,
    /// It could not be turned off.
    Refused,
}

impl Other {
    /// It has the trackers.
    pub fn on(self) -> bool {
        matches!(self, Other::On | Other::Refused)
    }
}

/// Why hands that pull do not move the space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stuck {
    /// SteamVR does not show the space it was given.
    Refused,
    /// As far from where it was as it goes.
    Far,
}

impl Stuck {
    /// What is the matter, and what to do.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Stuck::Refused => (tr("SteamVR isn't letting your space move"), tr("Run Room Setup in SteamVR, then try again.")),
            Stuck::Far => (tr("Your space can't go any further"), tr("Put it back in VR settings, then start again.")),
        }
    }
}

/// What became of asking for N4N0's bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Buttons {
    /// In SteamVR's own window.
    OnDesktop,
    Refused,
}

impl Buttons {
    pub fn words(self) -> &'static str {
        match self {
            Buttons::OnDesktop => tr("The buttons are open on your computer's screen."),
            Buttons::Refused => tr("SteamVR didn't open them. Look in its settings, under Controllers."),
        }
    }
}

/// Everything VR settings shows that is not a setting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceStatus {
    pub calibration: Calibration,
    /// There is a line-up to take off.
    pub undo: bool,
    pub other: Other,
    /// The play space jumped lately, and was put right.
    pub jumped: Option<shaking::Jumped>,
    /// How far the space was dragged (metres) and turned (degrees), while it is.
    pub moved: Option<(f32, f32)>,
    /// The last pull moved nothing.
    pub stuck: Option<Stuck>,
    /// Said for a while after they were asked for.
    pub buttons: Option<Buttons>,
    /// The next button pressed will do this.
    pub listening: Option<buttons::Which>,
    /// The controllers in the hands.
    pub pads: buttons::Pads,
}

/// What a surface asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Calibrate,
    /// The other way: each tracker shaken with a controller.
    Shake,
    /// One of them, to mend what a jump left.
    QuickShake,
    /// Enough were shaken.
    ShakesDone,
    Cancel,
    /// What was put right after a jump, as it was.
    UndoJump,
    Undo,
    /// Space Calibrator turned off for good, and on again as it was.
    DisableOther,
    EnableOther,
    /// The dragged space back where it was.
    PutBack,
    /// What Fast walk carried the person before it was switched off, given back.
    WalkBack,
    /// N4N0's bindings in SteamVR, in the headset or on the computer's screen.
    Bindings { desktop: bool },
    /// The next button pressed on a controller does this; asked again, no more.
    Listen(buttons::Which),
}

/// A state of the calibration in words: what it is, one line, and what can be pressed.
pub struct View {
    pub title: &'static str,
    pub line: String,
    /// The one press this state is for.
    pub main: Option<(Ask, &'static str, &'static str)>,
    /// The two ways of calibrating are offered, side by side ([`ways`]).
    pub ways: bool,
    pub other: Option<(Ask, &'static str, &'static str)>,
    /// Space Calibrator's own switch, where there is one.
    pub tool: Option<(Ask, &'static str, &'static str)>,
    pub art: Art,
    /// Shows "Keep them lined up".
    pub follow: bool,
}

/// One of the two ways of calibrating the trackers' space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub ask: Ask,
    pub icon: &'static str,
    pub name: &'static str,
    pub line: &'static str,
    pub art: Art,
}

/// The two ways, wherever one is chosen, in this order. (Fitting the avatar to its trackers is neither: it moves nothing of the trackers' space.)
pub fn ways() -> [Way; 2] {
    [
        Way { ask: Ask::Calibrate, icon: icons::CROSSHAIR, name: tr("8 movements"), line: tr("Hold a controller and a tracker together and draw slow figure eights."), art: Art::Moving { done: 0.0, warn: false } },
        Way { ask: Ask::Shake, icon: icons::HAND_WAVING, name: tr("Shake a tracker"), line: tr("The easier way: shake it in the same hand as a controller."), art: Art::Shaking { done: 0.0, warn: false, held: true } },
    ]
}

const UNDO: (Ask, &str, &str) = (Ask::Undo, icons::ARROW_COUNTER_CLOCKWISE, orbiters_i18n::mark("Undo"));

fn within(mm: u16) -> String {
    orbiters_i18n::tr!("Your trackers match your headset within {mm} mm.", mm = mm)
}

impl SpaceStatus {
    /// What there is to say without an overlay to say it: the last one's words are of a SteamVR that is gone.
    pub fn now(&self, overlay: bool) -> Self {
        match self.calibration {
            _ if overlay => self.clone(),
            _ => Self { calibration: Calibration::SteamVrOff, ..Default::default() },
        }
    }

    /// The calibration's words now; `None` where it is not offered.
    pub fn view(&self) -> Option<View> {
        let undo = self.undo.then(|| (UNDO.0, UNDO.1, tr(UNDO.2)));
        let cancel = Some((Ask::Cancel, icons::X, tr("Cancel")));
        let plain = |title, line: &str, art| View { title, line: line.to_string(), main: None, ways: false, other: None, tool: None, art, follow: false };
        let disable = Some((Ask::DisableOther, icons::POWER, tr("Disable Space Calibrator")));
        let view = match &self.calibration {
            Calibration::Absent => return None,
            Calibration::SteamVrOff => plain(tr("Start SteamVR first"), tr("Then turn on your headset and trackers."), Art::Resting),
            Calibration::OneSystem => plain(tr("Nothing to line up"), tr("Your headset, controllers and trackers already share the same space."), Art::Lined),
            Calibration::NoTracker => plain(tr("Turn on a tracker"), tr("You can line it up with your headset as soon as SteamVR sees it."), Art::Missing),
            Calibration::OtherCalibrator => View {
                ways: true,
                tool: disable,
                ..plain(
                    tr("Space Calibrator is running"),
                    if self.other == Other::Refused {
                        tr("N4N0 couldn't turn it off. Turn Space Calibrator off in SteamVR's add-ons, or try N4N0's calibration beside it.")
                    } else {
                        tr("You can calibrate here too: its correction is set aside while you try N4N0's, and Undo brings it back.")
                    },
                    Art::Resting,
                )
            },
            Calibration::Settling => View { other: cancel.map(|(_, icon, label)| (Ask::Undo, icon, label)), ..plain(tr("Stand still for a moment"), tr("Setting Space Calibrator's correction aside…"), Art::Moving { done: 0.95, warn: false }) },
            Calibration::OtherMoves => View {
                main: disable,
                other: undo,
                ..plain(tr("Space Calibrator is running"), tr("It corrects your trackers by itself all the time. Disable it to calibrate them here."), Art::Resting)
            },
            Calibration::Trying { within_mm, kept } => View {
                main: disable.filter(|_| !kept),
                tool: disable.filter(|_| *kept),
                ways: true,
                other: undo,
                ..if *kept {
                    plain(tr("Lined up"), &format!("{} {}", within(*within_mm), tr("N4N0's calibration is used instead of Space Calibrator's.")), Art::Lined)
                } else {
                    plain(tr("Trying N4N0's calibration"), &format!("{} {}", within(*within_mm), tr("To keep it after SteamVR restarts, disable Space Calibrator.")), Art::Lined)
                }
            },
            Calibration::Restart => plain(tr("Restart SteamVR once"), tr("Lining your trackers up starts with SteamVR. If you see this again, turn Orbiters on in SteamVR's add-ons."), Art::Resting),
            Calibration::Ready => View {
                ways: true,
                other: undo,
                follow: true,
                ..plain(tr("Calibrate your trackers' space"), tr("For trackers that show up beside where they really are. Both ways come to the same."), Art::Resting)
            },
            Calibration::Looking => View { other: cancel, ..plain(tr("Draw slow figure eights"), tr("Hold a controller and a tracker tightly together in one hand. N4N0 is finding them…"), Art::Moving { done: 0.0, warn: false }) },
            Calibration::Measuring { done, within_mm, advice } => {
                let title = match advice {
                    Advice::GoOn => tr("Keep drawing figure eights"),
                    Advice::TurnMore => tr("Turn your wrist more"),
                    Advice::Slower => tr("A little slower"),
                    Advice::Tighter => tr("Hold them tighter together"),
                };
                let percent = (done.clamp(0.0, 1.0) * 100.0).round() as u32;
                let line = match within_mm {
                    Some(mm) => orbiters_i18n::tr!("{percent} % done, within {mm} mm so far", percent = percent, mm = mm),
                    None => orbiters_i18n::tr!("{percent} % done", percent = percent),
                };
                View { title, line, main: None, ways: false, other: cancel, tool: None, art: Art::Moving { done: *done, warn: *advice != Advice::GoOn }, follow: false }
            }
            Calibration::Shaking(shaking) => shaking.view(),
            Calibration::Failed => View {
                ways: true,
                other: undo.or(cancel.filter(|_| self.other.on())),
                ..plain(tr("That didn't line up"), tr("It took too long, or the controller and the tracker moved apart. Hold them firmly together and try again."), Art::Resting)
            },
            Calibration::Lined { within_mm } => View { ways: true, other: undo, follow: true, ..plain(tr("Lined up"), &within(*within_mm), Art::Lined) },
            Calibration::Following(follow) => {
                let (title, line, art) = match follow {
                    Follow::Looking => (tr("Look around slowly"), tr("Finding the tracker fixed to your headset…").to_string(), Art::Headset { busy: true }),
                    Follow::NoneFixed => (tr("Fix a tracker to your headset"), tr("None is on it now. Strap one on firmly, then look around slowly.").to_string(), Art::BareHeadset),
                    Follow::Steady { within_mm } => (tr("Kept lined up"), within(*within_mm), Art::Headset { busy: false }),
                    Follow::Slipped => (tr("The tracker on your headset moved"), tr("Look around slowly: N4N0 is measuring it again.").to_string(), Art::Headset { busy: true }),
                };
                View { ways: true, other: undo, follow: true, ..plain(title, &line, art) }
            }
        };
        let mut view = view;
        if view.ways && view.tool.is_none() {
            view.tool = match self.other {
                Other::Off => Some((Ask::EnableOther, icons::POWER, tr("Turn Space Calibrator on again"))),
                Other::Waits => {
                    view.line = format!("{} {}", view.line, tr("Space Calibrator is back when SteamVR next starts."));
                    disable
                }
                _ => None,
            };
        }
        Some(view)
    }

    /// A tracker can be shaken now.
    pub fn can_shake(&self) -> bool {
        matches!(self.calibration, Calibration::Ready | Calibration::Failed | Calibration::Lined { .. } | Calibration::Following(_) | Calibration::OtherCalibrator | Calibration::Trying { .. })
    }

    /// There is a space to calibrate, now or as it is being done.
    pub fn calibrates(&self) -> bool {
        self.can_shake() || self.busy()
    }

    /// Something is being measured: the picture moves.
    pub fn busy(&self) -> bool {
        matches!(self.calibration, Calibration::Looking | Calibration::Settling | Calibration::Measuring { .. } | Calibration::Shaking(_) | Calibration::Following(Follow::Looking | Follow::Slipped))
    }

    /// How far the space is from where it was, in words.
    pub fn moved_words(&self) -> Option<String> {
        let (metres, degrees) = self.moved?;
        let metres = format!("{metres:.1}");
        Some(if degrees.abs() >= 0.5 {
            orbiters_i18n::tr!("Moved {metres} m and turned {degrees}°", metres = metres, degrees = degrees.abs().round() as i32)
        } else {
            orbiters_i18n::tr!("Moved {metres} m", metres = metres)
        })
    }
}

impl View {
    /// Its main button is what is to be done now, not only what can be.
    pub fn calls(&self) -> bool {
        !matches!(self.art, Art::Lined | Art::Headset { .. } | Art::BareHeadset)
    }
}

/// The two gestures with the buttons as they are: a picture, what it does, and how.
pub fn gestures(settings: &VrSpaceSettings, pads: buttons::Pads) -> [(Gesture, &'static str, String); 2] {
    let button = |press: SpacePress| pads.name(press.button, press.hand);
    let grab = settings.grab;
    let drag = if grab.twice { orbiters_i18n::tr!("{button}: press twice, keep holding, and pull.", button = button(grab)) } else { orbiters_i18n::tr!("{button}: hold, and pull.", button = button(grab)) };
    let turn = match settings.turn {
        Some(p) if p.twice => (Gesture::Twist, tr("One hand turns"), orbiters_i18n::tr!("{button}: press twice, keep holding, and turn your hand.", button = button(p))),
        Some(p) => (Gesture::Twist, tr("One hand turns"), orbiters_i18n::tr!("{button}: hold, and turn your hand.", button = button(p))),
        None if buttons::both_turn(settings) => (Gesture::Wheel, tr("Both hands turn"), tr("Do the same with both, then turn them like a wheel.").into()),
        None => (Gesture::Wheel, tr("Nothing turns it yet"), tr("Choose a button for it.").into()),
    };
    [(Gesture::Pull, tr("One hand moves"), drag), turn]
}

/// "Keep them lined up" and what it needs.
pub fn follow_words() -> (&'static str, &'static str) {
    (tr("Keep them lined up"), tr("With one tracker fixed to your headset, small shifts are corrected while you play."))
}

/// "Put my space back when it jumps" and what it is.
pub fn mend_words() -> (&'static str, &'static str) {
    (tr("Correct sudden jumps"), tr("When your headset or trackers suddenly shift, your space is put back, and you can undo it."))
}

/// What the double press cannot tell by itself: one hold keeps an object and never drags, two quick presses on it do.
pub fn grip_words() -> &'static str {
    tr("Let go of what you're holding first: grip also grabs in VRChat.")
}

/// Walking and turning in SteamVR before VRChat has an instance ([`crate::overlay`]'s `home_walk`).
pub fn walk_words() -> (&'static str, &'static str) {
    (tr("Walk and turn outside VRChat"), tr("The sticks you walk and turn with in VRChat do the same in SteamVR, until you're in a world."))
}

pub fn drag_words() -> (&'static str, &'static str) {
    (tr("Space drag and turn"), tr("Move your place in the world with your hands"))
}

/// The calibration's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Art {
    /// A controller and a tracker side by side.
    Resting,
    /// The tracker is an outline.
    Missing,
    /// Held together along a figure eight, the ring around filled as far as the measure is.
    Moving { done: f32, warn: bool },
    /// The same shaken; not held yet, the two lie side by side.
    Shaking { done: f32, warn: bool, held: bool },
    /// The room beside where it was, or `back` there.
    Jumped { back: bool },
    Lined,
    /// A tracker on a headset.
    Headset { busy: bool },
    /// A headset, and where a tracker would go on it.
    BareHeadset,
}

#[derive(Clone, Copy)]
pub struct Inks {
    pub ink: Color32,
    pub quiet: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub ground: Color32,
}

fn turned(v: Vec2, a: f32) -> Vec2 {
    let (s, c) = a.sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// A VR controller: its ring and its grip, `s` tall.
fn controller(p: &Painter, at: Pos2, s: f32, a: f32, ink: Color32) {
    let ring = at + turned(vec2(0.0, -0.22 * s), a);
    p.circle_stroke(ring, 0.25 * s, Stroke::new(0.085 * s, ink));
    let (top, foot) = (at + turned(vec2(0.0, 0.02 * s), a), at + turned(vec2(0.0, 0.42 * s), a));
    p.line_segment([top, foot], Stroke::new(0.2 * s, ink));
    p.circle_filled(top, 0.1 * s, ink);
    p.circle_filled(foot, 0.1 * s, ink);
}

/// A tracker: a puck with three feet.
fn puck(p: &Painter, at: Pos2, s: f32, a: f32, ink: Color32, ground: Color32, outline: bool) {
    let points: Vec<Pos2> = (0..60)
        .map(|i| {
            let t = i as f32 / 60.0 * std::f32::consts::TAU;
            at + turned(vec2(t.cos(), t.sin()) * s * (0.36 + 0.075 * (3.0 * t).cos()), a - std::f32::consts::FRAC_PI_2)
        })
        .collect();
    if outline {
        for pair in points.chunks(4) {
            p.line_segment([pair[0], pair[2]], Stroke::new(0.045 * s, ink));
        }
        return;
    }
    p.add(Shape::Path(egui::epaint::PathShape { points, closed: true, fill: ink, stroke: Stroke::NONE.into() }));
    p.circle_filled(at, 0.13 * s, ground);
}

fn eight(at: Pos2, wide: f32, t: f32) -> Pos2 {
    at + vec2(t.sin() * wide, (2.0 * t).sin() * wide * 0.42)
}

/// Draws `art` in `rect`; `t` in seconds makes the held pair go round.
pub fn paint_art(p: &Painter, rect: Rect, art: Art, t: f64, inks: Inks) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let s = r * 0.72;
    let ring = |done: f32, ink: Color32| {
        const TICKS: usize = 60;
        for i in 0..TICKS {
            let a = i as f32 / TICKS as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let on = (i as f32 + 0.5) / TICKS as f32 <= done;
            let d = vec2(a.cos(), a.sin());
            p.line_segment([c + d * r * 0.88, c + d * r * 0.985], Stroke::new((r * 0.03).max(1.5), if on { ink } else { inks.quiet.gamma_multiply(0.35) }));
        }
    };
    match art {
        Art::Resting | Art::Missing => {
            ring(0.0, inks.accent);
            controller(p, c + vec2(-r * 0.3, 0.02 * r), s, -0.22, inks.ink);
            let missing = art == Art::Missing;
            puck(p, c + vec2(r * 0.36, 0.0), s, 0.2, if missing { inks.quiet } else { inks.accent }, inks.ground, missing);
        }
        Art::Moving { done, warn } => {
            let ink = if warn { inks.warn } else { inks.accent };
            ring(done, inks.accent);
            let wide = r * 0.46;
            let at = (t * 1.7) as f32;
            for i in 0..56 {
                let a = i as f32 / 56.0 * std::f32::consts::TAU;
                p.circle_filled(eight(c, wide, a), r * 0.011, inks.quiet.gamma_multiply(0.5));
            }
            for i in 0..26 {
                let back = i as f32 * 0.045;
                p.circle_filled(eight(c, wide, at - back), r * 0.032 * (1.0 - i as f32 / 26.0), ink.gamma_multiply(0.75 * (1.0 - i as f32 / 26.0)));
            }
            let (here, a) = (eight(c, wide, at), (at * 1.0).cos() * 0.6);
            controller(p, here + turned(vec2(-0.2 * s, 0.0), a), s * 0.74, a, inks.ink);
            puck(p, here + turned(vec2(0.17 * s, -0.02 * s), a), s * 0.66, a, ink, inks.ground, false);
        }
        Art::Shaking { done, warn, held } => {
            let ink = if warn { inks.warn } else { inks.accent };
            ring(done, inks.accent);
            // Quick, short and never the same twice, as a hand shakes; at rest where nothing is held.
            let t = t as f32;
            let by = if held { vec2((t * 23.0).sin() + 0.4 * (t * 37.0).sin(), 0.8 * (t * 29.0 + 1.0).sin()) * r * 0.07 } else { Vec2::ZERO };
            let a = if held { 0.22 * (t * 19.0).sin() } else { 0.0 };
            let here = c + by;
            for (side, high) in [(-1.0f32, 0.0f32), (1.0, 0.0)] {
                for k in 0..2 {
                    let out = r * (0.6 + 0.1 * k as f32);
                    let points: Vec<Pos2> = (0..=8).map(|i| { let a = (i as f32 / 8.0 - 0.5) * 0.9; c + vec2(side * a.cos() * out, a.sin() * out + high) }).collect();
                    p.add(Shape::line(points, Stroke::new((r * 0.03).max(1.5), ink.gamma_multiply(if held { 0.75 - 0.3 * k as f32 } else { 0.35 - 0.1 * k as f32 }))));
                }
            }
            controller(p, here + turned(vec2(-0.2 * s, 0.02 * s), a), s * 0.82, a, inks.ink);
            puck(p, here + turned(vec2(0.2 * s, -0.02 * s), a), s * 0.72, a, ink, inks.ground, false);
        }
        Art::Jumped { back } => {
            let room = |at: Pos2| Rect::from_center_size(at, vec2(r * 0.98, r * 0.98));
            let (was, is) = (c + vec2(-r * 0.2, r * 0.2), c + vec2(r * 0.3, -r * 0.3));
            // Where it jumped to, in dashes; where it belongs, whole.
            let away = room(is);
            let corners = [away.left_top(), away.right_top(), away.right_bottom(), away.left_bottom(), away.left_top()];
            p.extend(Shape::dashed_line(&corners, Stroke::new((r * 0.035).max(1.5), inks.quiet), r * 0.1, r * 0.08));
            p.rect_filled(room(was), r * 0.2, if back { inks.accent } else { inks.quiet.gamma_multiply(0.6) });
            // A person seen from above, in the room they are in.
            let at = if back { was } else { is };
            p.circle_filled(at, r * 0.17, if back { inks.ground } else { inks.ink });
            if back {
                tick(p, c + vec2(r * 0.3, r * 0.68), r * 0.2, inks);
            }
        }
        Art::Lined => {
            ring(1.0, inks.accent);
            controller(p, c + vec2(-r * 0.27, 0.02 * r), s, 0.0, inks.ink);
            puck(p, c + vec2(r * 0.3, -0.04 * r), s, 0.0, inks.accent, inks.ground, false);
            tick(p, c + vec2(r * 0.66, r * 0.62), r * 0.2, inks);
        }
        Art::Headset { .. } | Art::BareHeadset => {
            let (busy, bare) = (art == Art::Headset { busy: true }, art == Art::BareHeadset);
            for k in (0..3).filter(|_| !bare) {
                let phase = if busy { ((t * 0.5) as f32 + k as f32 / 3.0).fract() } else { (k as f32 + 0.6) / 3.0 };
                p.circle_stroke(c + vec2(0.0, -r * 0.34), r * (0.25 + 0.6 * phase), Stroke::new((r * 0.022).max(1.2), inks.accent.gamma_multiply(0.5 * (1.0 - phase))));
            }
            let visor = Rect::from_center_size(c + vec2(0.0, r * 0.2), vec2(r * 1.16, r * 0.62));
            p.rect_filled(visor, r * 0.24, inks.ink);
            p.rect_filled(Rect::from_center_size(visor.center() + vec2(0.0, r * 0.29), vec2(r * 0.24, r * 0.16)), r * 0.07, inks.ground);
            for side in [-1.0, 1.0] {
                p.circle_filled(visor.center() + vec2(side * r * 0.28, 0.0), r * 0.13, inks.ground);
            }
            puck(p, c + vec2(0.0, -r * 0.34), s * 0.8, 0.0, if bare { inks.quiet } else { inks.accent }, inks.ground, bare);
            if !busy && !bare {
                tick(p, c + vec2(r * 0.6, r * 0.56), r * 0.2, inks);
            }
        }
    }
}

fn tick(p: &Painter, at: Pos2, r: f32, inks: Inks) {
    p.circle_filled(at, r * 1.25, inks.ground);
    p.circle_filled(at, r, inks.accent);
    let line = Stroke::new(r * 0.24, inks.ground);
    let (a, b, c) = (at + vec2(-0.42, 0.04) * r, at + vec2(-0.1, 0.36) * r, at + vec2(0.46, -0.32) * r);
    p.line_segment([a, b], line);
    p.line_segment([b, c], line);
    p.circle_filled(b, r * 0.12, inks.ground);
}

/// The space drag's gestures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// One hand pulled along an arrow.
    Pull,
    /// Two hands around a circle.
    Wheel,
    /// One hand turned where it is.
    Twist,
}

pub fn paint_gesture(p: &Painter, rect: Rect, gesture: Gesture, inks: Inks) {
    let c = rect.center();
    let r = rect.height() * 0.5;
    let line = Stroke::new((r * 0.075).max(2.0), inks.accent);
    let head = |tip: Pos2, d: Vec2| {
        let n = vec2(-d.y, d.x);
        p.add(Shape::convex_polygon(vec![tip + d * r * 0.2, tip + n * r * 0.17, tip - n * r * 0.17], inks.accent, Stroke::NONE));
    };
    let size = r * 0.95;
    if gesture != Gesture::Pull {
        let wide = if gesture == Gesture::Wheel { vec2(1.0, 0.8) } else { vec2(0.92, 0.92) };
        for side in [0.0f32, std::f32::consts::PI] {
            let points: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = side - 2.3 + i as f32 / 20.0 * 1.3;
                    c + vec2(a.cos() * r * wide.x, a.sin() * r * wide.y)
                })
                .collect();
            let (last, before) = (points[20], points[18]);
            p.add(Shape::line(points, line));
            head(last, (last - before).normalized());
        }
        if gesture == Gesture::Twist {
            orbiters_ui::widgets::icon(p, c, icons::HAND_GRABBING, size, inks.ink);
            return;
        }
        orbiters_ui::widgets::icon(p, c + vec2(-r * 0.95, 0.05 * r), icons::HAND_GRABBING, size, inks.ink);
        orbiters_ui::widgets::icon(p, c + vec2(r * 0.95, 0.05 * r), icons::HAND_GRABBING, size, inks.ink);
    } else {
        let y = c.y;
        p.line_segment([pos2(c.x - r * 0.1, y), pos2(c.x + r * 1.0, y)], line);
        head(pos2(c.x + r * 1.0, y), vec2(1.0, 0.0));
        orbiters_ui::widgets::icon(p, pos2(c.x - r * 0.75, y), icons::HAND_GRABBING, size, inks.ink);
        orbiters_ui::widgets::icon(p, pos2(c.x - r * 1.55, y), icons::HAND_GRABBING, size, inks.quiet.gamma_multiply(0.45));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(calibration: Calibration) -> SpaceStatus {
        SpaceStatus { calibration, undo: true, ..Default::default() }
    }

    #[test]
    fn it_is_not_offered_until_it_is_there_and_never_leaves_a_measure_without_a_way_out() {
        assert!(SpaceStatus::default().view().is_none());
        for running in [Calibration::Looking, Calibration::Measuring { done: 0.4, within_mm: Some(6), advice: Advice::Slower }] {
            let view = at(running).view().unwrap();
            assert_eq!((view.main.map(|m| m.0), view.ways, view.other.map(|o| o.0)), (None, false, Some(Ask::Cancel)));
        }
        // Whatever holds an offset can take it off at once.
        for held in [Calibration::Ready, Calibration::Failed, Calibration::Lined { within_mm: 3 }, Calibration::Following(Follow::Slipped), Calibration::Following(Follow::NoneFixed), Calibration::Following(Follow::Steady { within_mm: 3 })] {
            let view = at(held).view().unwrap();
            assert_eq!(view.other.map(|o| o.0), Some(Ask::Undo));
            // The tick is for what is done.
            assert_eq!(view.art == Art::BareHeadset, view.title == tr("Fix a tracker to your headset"));
            // And can be measured again as it is, without taking it off first.
            assert!(view.ways);
        }
    }

    /// The owner: "two clear ways of calibrating the trackers playspace". Wherever one can be started both can, and they are told apart by name, words
    /// and picture; nothing is offered while one of them runs.
    #[test]
    fn both_ways_are_offered_together_or_neither_is() {
        let [eight, shake] = ways();
        assert_eq!((eight.ask, shake.ask), (Ask::Calibrate, Ask::Shake));
        assert!(eight.name != shake.name && eight.line != shake.line && eight.art != shake.art && eight.icon != shake.icon);
        for (calibration, offered) in [
            (Calibration::Ready, true),
            (Calibration::Failed, true),
            (Calibration::Lined { within_mm: 3 }, true),
            (Calibration::OtherCalibrator, true),
            (Calibration::Trying { within_mm: 3, kept: false }, true),
            (Calibration::Following(Follow::Slipped), true),
            (Calibration::Looking, false),
            (Calibration::Settling, false),
            (Calibration::OtherMoves, false),
            (Calibration::Measuring { done: 0.1, within_mm: None, advice: Advice::GoOn }, false),
            (Calibration::Shaking(shaking::Shaking::default()), false),
            (Calibration::OneSystem, false),
            (Calibration::NoTracker, false),
            (Calibration::Restart, false),
        ] {
            let status = at(calibration.clone());
            assert_eq!(status.view().unwrap().ways, offered, "{calibration:?}");
            assert_eq!(status.can_shake(), offered, "{calibration:?}");
            assert_eq!(status.calibrates(), !matches!(calibration, Calibration::OneSystem | Calibration::NoTracker | Calibration::OtherMoves | Calibration::Restart), "{calibration:?}");
        }
    }

    #[test]
    fn beside_another_calibrator_every_state_offers_the_way_on_and_the_way_back() {
        let of = |calibration, other, undo| SpaceStatus { calibration, other, undo, ..Default::default() }.view().unwrap();
        let asks = |v: &View| {
            let ways = v.ways.then(|| ways().map(|w| w.ask)).into_iter().flatten();
            v.main.into_iter().map(|b| b.0).chain(ways).chain([v.other, v.tool].into_iter().flatten().map(|b| b.0)).collect::<Vec<_>>()
        };
        assert_eq!(asks(&of(Calibration::OtherCalibrator, Other::On, false)), [Ask::Calibrate, Ask::Shake, Ask::DisableOther]);
        assert_eq!(asks(&of(Calibration::Settling, Other::On, true)), [Ask::Undo]);
        assert_eq!(asks(&of(Calibration::Trying { within_mm: 4, kept: false }, Other::On, true)), [Ask::DisableOther, Ask::Calibrate, Ask::Shake, Ask::Undo]);
        assert_eq!(asks(&of(Calibration::Trying { within_mm: 4, kept: true }, Other::On, true)), [Ask::Calibrate, Ask::Shake, Ask::Undo, Ask::DisableOther]);
        assert_eq!(asks(&of(Calibration::OtherMoves, Other::On, false)), [Ask::DisableOther]);
        assert_eq!(asks(&of(Calibration::Failed, Other::On, false)), [Ask::Calibrate, Ask::Shake, Ask::Cancel]);
        assert_eq!(asks(&of(Calibration::Lined { within_mm: 4 }, Other::Off, true)), [Ask::Calibrate, Ask::Shake, Ask::Undo, Ask::EnableOther]);
        assert_eq!(asks(&of(Calibration::Ready, Other::Waits, false)), [Ask::Calibrate, Ask::Shake, Ask::DisableOther]);
        assert_ne!(of(Calibration::OtherCalibrator, Other::On, false).line, of(Calibration::OtherCalibrator, Other::Refused, false).line);
    }
}
