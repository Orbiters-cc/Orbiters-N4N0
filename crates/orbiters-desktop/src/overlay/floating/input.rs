//! Who points at what this turn: each hand's laser on the floating panel, N4N0's menu (and what hangs under it), the
//! panel's bar or the watch; each surface's pointer and its press; a grab and where the held panel or menu goes. Poses
//! and buttons in, what to do out, so that it is tested without SteamVR.
//!
//! Only a laser on a surface moves its pointer: a hand pointing elsewhere (at VRChat) presses nothing here, and the
//! trigger goes to VRChat as always. A press keeps its hand's laser on its surface's plane until the trigger is let go
//! (a slider dragged past the panel's edge, the Talk button held, the music's timeline), and holds the pointer where it
//! pressed until the laser has gone [`STEADY_M`] from there: pulling a trigger shakes the hand. The panel and the menu
//! are grabbed as N4N0's screen is: by a grip with the hand at them (the panel's handle within [`HANDLE_REACH_M`], or
//! their face within [`GRAB_REACH_M`]), from afar with a grip while the laser is on them (or on what hangs under them),
//! or with the trigger on the panel's handle; held, it rides the hand from where it was taken, turned towards the eyes
//! ([`space::held_on_hand`]; N4N0's menu stays turned as it was taken, [`space::turned_on_hand`]); let go, it stays.

use super::space::{self, Hit, Quad, V3};
use orbiters_openvr::Matrix34;

/// One hand this turn: its controller's pose, its laser (the tip), its trigger and its grip held.
#[derive(Clone, Copy, Debug)]
pub struct HandIn {
    pub grip: Matrix34,
    pub tip: Matrix34,
    pub trigger: bool,
    pub grab: bool,
}

/// The surfaces a laser points and presses on: the floating panel, N4N0's menu, and what hangs under the menu (the
/// 3D worlds' pill or bar).
pub const SURFACES: usize = 4;
pub const PANEL: usize = 0;
pub const MENU: usize = 1;
/// What a grip moves: the panel or the menu (a surface's [`Surface::carries`]).
pub const CARRIED: usize = 2;

/// A surface to point at: where it is, and what a grip on it moves ([`PANEL`] or [`MENU`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub quad: Quad,
    pub carries: usize,
}

/// What the lasers can point at this turn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Targets {
    pub surfaces: [Option<Surface>; SURFACES],
    /// The panel's bar (its buttons; a grip on it moves the panel).
    pub bar: Option<Quad>,
    /// The bar's handle: its part of the bar (u0, v0, u1, v1) and its middle in the play space.
    pub handle: Option<([f32; 4], V3)>,
    /// The watch, and the hand it is on (the other one presses it).
    pub watch: Option<(usize, Quad)>,
    /// The menu mismatch strip, and the hand it is on (the other one presses it).
    pub strip: Option<(usize, Quad)>,
    /// "Talk with N4N0?" before the eyes (either hand presses it).
    pub prompt: Option<Quad>,
    /// "Stop translating" at the top of the view (either hand presses it, [`super::stop`]).
    pub stop: Option<Quad>,
    /// The computer screen's button beside the watch, and the hand it is on (the other one presses it, [`super::screen`]).
    pub screen_button: Option<(usize, Quad)>,
    /// The hand the panel hangs on: the other one uses it.
    pub panel_on: Option<usize>,
    /// How far the panel is bent round the viewer ([`Quad::bent_hit`]).
    pub bend: f32,
    /// The QR codes marked in the world (either hand presses them, [`crate::overlay::codes`]).
    pub codes: [Option<Quad>; CODES],
}

/// The most QR codes marked at once.
pub const CODES: usize = crate::overlay::codes::marks::MOST;

impl Targets {
    /// Where `carried` (the panel or the menu) is: its own surface.
    fn carried(&self, carried: usize) -> Option<Quad> {
        let own = if carried == PANEL { PANEL } else { MENU };
        self.surfaces[own].map(|s| s.quad)
    }

    /// Where the laser from `o` along `d` meets surface `s`, on it or past its edges.
    fn meet(&self, s: usize, o: V3, d: V3) -> Option<Hit> {
        self.surfaces[s]?.quad.bent_hit(if s == PANEL { self.bend } else { 0.0 }, o, d)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Surface(usize),
    Bar,
    Watch,
    Strip,
    Prompt,
    Stop,
    /// The computer screen's button beside the watch.
    Screen,
    Code(usize),
}

/// A hand this near the handle takes it with its grip, as N4N0's screen's handle is taken.
pub const HANDLE_REACH_M: f32 = 0.12;
/// A hand this near a surface (its face, or past its edge) takes what it moves with its grip.
pub const GRAB_REACH_M: f32 = 0.08;
/// A fingertip this near the watch is on it.
pub const WATCH_TOUCH_M: f32 = 0.035;
/// The watch is round and small: a laser this far past its edge is still on it.
const WATCH_MARGIN_M: f32 = 0.012;
/// A press holds the pointer where it pressed until the laser has gone this far from there on the surface.
pub const STEADY_M: f32 = 0.008;

/// The panel or the menu held: by which hand, which, taken with its trigger (on the handle) or its grip, and how it goes with it.
#[derive(Clone, Copy, Debug)]
struct Hold {
    hand: usize,
    carried: usize,
    by_trigger: bool,
    way: Way,
}

#[derive(Clone, Copy, Debug)]
enum Way {
    /// The menu: on the hand as the panel (`at`), but it stays turned to the eyes as it was when taken, by its carry frame then and its place then
    /// ([`space::carried`]).
    AsTaken { at: Matrix34, carry: Matrix34, taken: Matrix34 },
    /// The panel: on the hand, in its space ([`space::held_on_hand`]).
    OnHand(Matrix34),
}

/// A surface's button held: by which hand, on which, where it pressed, and whether the pointer still stays there.
#[derive(Clone, Copy, Debug)]
struct Press {
    hand: usize,
    surface: usize,
    uv: [f32; 2],
    point: V3,
    steady: bool,
}

#[derive(Debug)]
pub struct Interaction {
    /// Each hand's trigger and grip as they were last turn (taken as held when unknown: a pull is seen go down).
    trigger: [bool; 2],
    grab: [bool; 2],
    /// The hand each surface's pointer follows.
    active: [Option<usize>; SURFACES],
    press: Option<Press>,
    hold: Option<Hold>,
    /// Each surface's pointer was on it last turn.
    pointing: [bool; SURFACES],
    /// The hand whose trigger was pulled on the band and is still held: its release there presses it.
    prompt_down: Option<usize>,
}

/// What this turn does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Each hand's laser: what it is on and where (none: hidden).
    pub lasers: [Option<(Target, Hit)>; 2],
    /// Each surface's pointer (u, v), none while no laser is on it.
    pub pointer: [Option<[f32; 2]>; SURFACES],
    /// A surface's button went down (`true`) or up (`false`): at its pointer, or where it last was.
    pub button: [Option<bool>; SURFACES],
    /// The pointer left the surface.
    pub gone: [bool; SURFACES],
    /// A laser on the bar (u, v), and a trigger pulled there.
    pub bar_hover: Option<[f32; 2]>,
    pub bar_press: Option<[f32; 2]>,
    /// A laser or a fingertip on the watch, and a trigger pulled there.
    pub watch_hover: bool,
    pub watch_press: bool,
    /// A laser or a fingertip on the mismatch strip (u, v), and a trigger pulled there.
    pub strip_hover: Option<[f32; 2]>,
    pub strip_press: Option<[f32; 2]>,
    /// A laser on "Talk with N4N0?", and a trigger pulled there.
    pub prompt_hover: bool,
    pub prompt_press: bool,
    /// Where on the band a laser is, and where a trigger pulled on it was let go, still on it (the shared view's faces
    /// act on the release; one let go off the band, or held while the band went, does nothing).
    pub prompt_at: Option<[f32; 2]>,
    pub prompt_release: Option<[f32; 2]>,
    /// A laser on "Stop translating", and a trigger pulled there.
    pub stop_hover: bool,
    pub stop_press: bool,
    /// Where on it that trigger was pulled.
    pub stop_at: Option<[f32; 2]>,
    /// A laser or a fingertip on the computer screen's button, and a trigger pulled there.
    pub screen_hover: bool,
    pub screen_press: bool,
    /// The marked QR code a laser is on, and the one a trigger was pulled on.
    pub code_hover: Option<usize>,
    pub code_press: Option<usize>,
    /// Where the held panel or menu is now; it was let go this turn (where it last was is to keep).
    pub moved: [Option<Matrix34>; CARRIED],
    pub released: [bool; CARRIED],
    /// The hand holding the panel or the menu.
    pub holding: Option<usize>,
    /// The hand holding the panel, and the panel in that hand's space.
    pub on_hand: Option<(usize, Matrix34)>,
}

impl Default for Interaction {
    fn default() -> Self {
        Self { trigger: [true; 2], grab: [true; 2], active: [None; SURFACES], press: None, hold: None, pointing: [false; SURFACES], prompt_down: None }
    }
}

impl Interaction {
    /// The hand holding the panel or the menu.
    pub fn holding(&self) -> Option<usize> {
        self.hold.map(|h| h.hand)
    }

    /// What `hand` holds.
    pub fn held_by(&self, hand: usize) -> Option<usize> {
        self.hold.filter(|h| h.hand == hand).map(|h| h.carried)
    }

    /// What is held goes `by` metres farther from its hand (nearer: negative), along the line between them and between `least` and `most`.
    pub fn push(&mut self, by: f32, least: f32, most: f32) {
        let Some(hold) = self.hold.as_mut() else { return };
        let (Way::AsTaken { at: held, .. } | Way::OnHand(held)) = &mut hold.way;
        let away = space::position(held);
        let far = space::length(away);
        if far < 1e-3 {
            return;
        }
        // One taken nearer or farther than that is not pulled to the limit, it only cannot go on.
        let to = (far + by).clamp(least.min(far), most.max(far));
        let at = space::scale(away, to / far);
        for (row, x) in at.into_iter().enumerate() {
            held.m[row][3] = x;
        }
    }

    /// What is held turns to the eyes of `head` again, `seconds` after the last turn, the hands at `grips`.
    pub fn face(&mut self, head: &Matrix34, grips: [Option<Matrix34>; 2], seconds: f32) {
        let Some((hold, grip)) = self.hold.as_mut().and_then(|h| grips[h.hand].map(|g| (h, g))) else { return };
        match &mut hold.way {
            Way::OnHand(at) => *at = space::held_on_hand(&grip, at, space::position(head), seconds),
            Way::AsTaken { at, carry, taken } => {
                let as_taken = space::carried(&space::carry(space::position(&grip), head), carry, taken);
                *at = space::turned_on_hand(&grip, at, &as_taken, seconds);
            }
        }
    }

    /// Everything let go (the dashboard took the controllers, nothing to point at). Returns the surface whose button
    /// was held (its end is the caller's to send). The buttons are then taken as held: one held meanwhile presses
    /// nothing when there is something to point at again, only a new pull does.
    pub fn reset(&mut self) -> Option<usize> {
        let pressed = self.press.map(|p| p.surface);
        *self = Self::default();
        pressed
    }

    pub fn step(&mut self, head: &Matrix34, hands: [Option<HandIn>; 2], targets: &Targets) -> Outcome {
        let mut out = Outcome::default();
        let trigger = hands.map(|h| h.is_some_and(|h| h.trigger));
        let grab = hands.map(|h| h.is_some_and(|h| h.grab));
        let (was_trigger, was_grab) = (self.trigger, self.grab);
        let pulled = |i: usize| trigger[i] && !was_trigger[i];
        let gripped = |i: usize| grab[i] && !was_grab[i];

        // The held panel or menu follows its hand, until that hand lets go (or is lost, or it closed).
        if let Some(hold) = self.hold {
            let holds = if hold.by_trigger { trigger[hold.hand] } else { grab[hold.hand] };
            match hands[hold.hand].filter(|_| holds && targets.carried(hold.carried).is_some()) {
                Some(h) => {
                    let (Way::AsTaken { at, .. } | Way::OnHand(at)) = &hold.way;
                    out.moved[hold.carried] = Some(space::compose(&h.grip, at));
                }
                None => {
                    self.hold = None;
                    out.released[hold.carried] = true;
                }
            }
        }

        // Where each laser is: the nearest of what it meets; a press keeps its laser on its surface's plane.
        for (i, hand) in hands.iter().enumerate() {
            let Some(h) = hand else { continue };
            if self.hold.is_some_and(|hold| hold.hand == i) {
                continue;
            }
            let (o, d) = space::ray(&h.tip);
            if let Some(p) = self.press.filter(|p| p.hand == i) {
                out.lasers[i] = targets.meet(p.surface, o, d).map(|hit| (Target::Surface(p.surface), hit));
                continue;
            }
            let mut best: Option<(Target, Hit)> = None;
            let mut consider = |target: Target, hit: Option<Hit>| {
                if let Some(hit) = hit {
                    if best.is_none_or(|(_, b)| hit.distance < b.distance) {
                        best = Some((target, hit));
                    }
                }
            };
            let own = targets.panel_on == Some(i);
            for s in (0..SURFACES).filter(|s| !(own && *s == PANEL)) {
                consider(Target::Surface(s), targets.meet(s, o, d).filter(|hit| hit.uv.iter().all(|x| (0.0..=1.0).contains(x))));
            }
            consider(Target::Bar, targets.bar.filter(|_| !own).and_then(|q| q.hit(o, d, 0.0)));
            consider(Target::Prompt, targets.prompt.and_then(|q| q.hit(o, d, 0.0)));
            consider(Target::Stop, targets.stop.and_then(|q| q.hit(o, d, 0.0)));
            for (c, code) in targets.codes.iter().enumerate() {
                consider(Target::Code(c), code.and_then(|q| q.hit(o, d, 0.0)));
            }
            if let Some((_, watch)) = targets.watch.filter(|(on, _)| *on != i) {
                let (at, gap) = watch.nearest(o);
                if gap < WATCH_TOUCH_M {
                    best = Some((Target::Watch, at));
                } else {
                    consider(Target::Watch, watch.hit(o, d, WATCH_MARGIN_M));
                }
            }
            // The computer screen's button, beside the watch: of the two, the one the finger or the laser is nearer.
            if let Some((_, button)) = targets.screen_button.filter(|(on, _)| *on != i) {
                let to_watch = targets.watch.filter(|(on, _)| *on != i).map_or(f32::MAX, |(_, watch)| watch.nearest(o).1);
                let (at, gap) = button.nearest(o);
                if gap < WATCH_TOUCH_M && gap < to_watch {
                    best = Some((Target::Screen, at));
                } else if let Some(hit) = button.hit(o, d, WATCH_MARGIN_M).filter(|_| to_watch >= WATCH_TOUCH_M) {
                    let off = |h: &Hit| (h.uv[0] - 0.5).hypot(h.uv[1] - 0.5);
                    let nearer = match &best {
                        Some((Target::Watch, watch)) => off(&hit) < off(watch),
                        Some((_, other)) => hit.distance < other.distance,
                        None => true,
                    };
                    if nearer {
                        best = Some((Target::Screen, hit));
                    }
                }
            }
            out.lasers[i] = best;
            // The mismatch strip as the watch: its fingertip near it wins, else a laser on it when nearer than the rest.
            if let Some((_, strip)) = targets.strip.filter(|(on, _)| *on != i) {
                let (at, gap) = strip.nearest(o);
                if gap < super::strip::TOUCH_M {
                    out.lasers[i] = Some((Target::Strip, at));
                } else if let Some(hit) = strip.hit(o, d, 0.0).filter(|h| out.lasers[i].is_none_or(|(_, b)| h.distance < b.distance)) {
                    out.lasers[i] = Some((Target::Strip, hit));
                }
            }
        }

        // A grip with the laser on a surface (or the panel's bar), at the panel's handle or at a surface takes what it
        // moves (from the other hand, too).
        for (i, hand) in hands.iter().enumerate() {
            let Some(h) = *hand else { continue };
            if !gripped(i) || self.press.is_some_and(|p| p.hand == i) {
                continue;
            }
            let hand = space::position(&h.grip);
            let own = targets.panel_on == Some(i);
            let carried = match out.lasers[i] {
                Some((Target::Surface(s), _)) => targets.surfaces[s].map(|s| s.carries),
                Some((Target::Bar, _)) => Some(PANEL),
                _ => None,
            }
            .or_else(|| targets.handle.filter(|_| !own).filter(|(_, at)| space::length(space::sub(hand, *at)) < HANDLE_REACH_M).map(|_| PANEL))
            .or_else(|| targets.surfaces.iter().enumerate().filter(|(s, _)| !(own && *s == PANEL)).filter_map(|(_, s)| *s).find(|s| s.quad.nearest(hand).1 < GRAB_REACH_M).map(|s| s.carries));
            let at = carried.and_then(|c| Some((c, out.moved[c].or(targets.carried(c).map(|q| q.transform))?)));
            if let Some((carried, at)) = at {
                self.take(&mut out, i, carried, false, &h, head, at);
            }
        }

        // A trigger pulled: on the watch, a bar's button (the handle takes the panel), a surface's button.
        for (i, hand) in hands.iter().enumerate() {
            let Some(h) = *hand else { continue };
            if !pulled(i) || self.hold.is_some_and(|hold| hold.hand == i) {
                continue;
            }
            match out.lasers[i] {
                Some((Target::Watch, _)) => {
                    crate::mismatch::menu_event(&format!("watch trigger down hand {i}")); // i18n: not shown (diagnostics)
                    out.watch_press = true;
                }
                Some((Target::Prompt, _)) => {
                    out.prompt_press = true;
                    self.prompt_down = Some(i);
                }
                Some((Target::Strip, hit)) => out.strip_press = Some(hit.uv),
                Some((Target::Stop, hit)) => (out.stop_press, out.stop_at) = (true, Some(hit.uv)),
                Some((Target::Screen, _)) => out.screen_press = true,
                Some((Target::Code(c), _)) => out.code_press = Some(c),
                Some((Target::Bar, hit)) => match (targets.handle, targets.carried(PANEL)) {
                    (Some((r, _)), Some(panel)) if (r[0]..=r[2]).contains(&hit.uv[0]) && (r[1]..=r[3]).contains(&hit.uv[1]) => {
                        let at = out.moved[PANEL].unwrap_or(panel.transform);
                        self.take(&mut out, i, PANEL, true, &h, head, at);
                    }
                    _ => out.bar_press = Some(hit.uv),
                },
                Some((Target::Surface(s), hit)) if self.press.is_none() => {
                    self.active[s] = Some(i);
                    self.press = Some(Press { hand: i, surface: s, uv: hit.uv, point: hit.point, steady: true });
                    out.button[s] = Some(true);
                }
                _ => {}
            }
        }

        // Each surface's pointer: the pressing hand's, else the hand it followed while that one stays on it, else
        // whichever is on it (the right first).
        let on = |i: usize, s: usize| matches!(out.lasers[i], Some((Target::Surface(t), _)) if t == s);
        for s in 0..SURFACES {
            self.active[s] = match self.press.filter(|p| p.surface == s) {
                Some(p) => Some(p.hand),
                None => self.active[s].filter(|&i| on(i, s)).or_else(|| [1, 0].into_iter().find(|&i| on(i, s))),
            };
            if let Some((_, hit)) = self.active[s].and_then(|i| out.lasers[i]) {
                out.pointer[s] = Some(hit.uv);
                if let Some(p) = self.press.as_mut().filter(|p| p.surface == s && p.steady) {
                    if space::length(space::sub(hit.point, p.point)) < STEADY_M {
                        out.pointer[s] = Some(p.uv);
                    } else {
                        p.steady = false;
                    }
                }
            }
        }
        // The press ends as its trigger is let go (or its hand is lost, or its surface went).
        if let Some(p) = self.press {
            if !trigger[p.hand] || targets.surfaces[p.surface].is_none() {
                self.press = None;
                out.button[p.surface] = Some(false);
            }
        }
        for s in 0..SURFACES {
            out.gone[s] = self.pointing[s] && out.pointer[s].is_none();
            self.pointing[s] = out.pointer[s].is_some();
        }

        let first = self.active[PANEL];
        let hover = |t: Target| first.into_iter().chain([1, 0]).find_map(|i| out.lasers[i].filter(|(on, _)| *on == t)).map(|(_, hit)| hit.uv);
        out.bar_hover = hover(Target::Bar);
        out.watch_hover = hover(Target::Watch).is_some();
        out.strip_hover = hover(Target::Strip);
        out.prompt_at = hover(Target::Prompt);
        out.prompt_hover = out.prompt_at.is_some();
        out.stop_hover = hover(Target::Stop).is_some();
        out.screen_hover = hover(Target::Screen).is_some();
        out.code_hover = out.code_press.or_else(|| (0..CODES).find(|c| hover(Target::Code(*c)).is_some()));
        // The band's release: on it still, the trigger let go; gone under the held trigger (or the hand lost), nothing.
        if let Some(h) = self.prompt_down {
            if targets.prompt.is_none() || hands[h].is_none() {
                self.prompt_down = None;
            } else if !trigger[h] {
                self.prompt_down = None;
                if let Some((Target::Prompt, hit)) = out.lasers[h] {
                    out.prompt_release = Some(hit.uv);
                }
            }
        }
        out.holding = self.holding();
        out.on_hand = self.hold.and_then(|h| if let Way::OnHand(at) = h.way { Some((h.hand, at)) } else { None });
        self.trigger = trigger;
        self.grab = grab;
        out
    }

    /// Hand `i` takes the panel or the menu (`carried`) where it is (`at`), with its trigger or its grip.
    #[allow(clippy::too_many_arguments)]
    fn take(&mut self, out: &mut Outcome, i: usize, carried: usize, by_trigger: bool, h: &HandIn, head: &Matrix34, at: Matrix34) {
        if let Some(was) = self.hold.filter(|hold| hold.carried != carried) {
            // The other hand held the other one: it stays where it was.
            out.released[was.carried] = true;
        }
        let on_hand = space::compose(&space::inverse(&h.grip), &at);
        let way = if carried == PANEL {
            Way::OnHand(on_hand)
        } else {
            Way::AsTaken { at: on_hand, carry: space::carry(space::position(&h.grip), head), taken: at }
        };
        self.hold = Some(Hold { hand: i, carried, by_trigger, way });
        out.lasers[i] = None;
        out.moved[carried] = Some(at);
        for active in &mut self.active {
            if *active == Some(i) {
                *active = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use space::{before_eyes, facing, from_axes, position};

    const PANEL_W: f32 = 0.8;
    const PANEL_H: f32 = 0.5;

    fn head() -> Matrix34 {
        from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0])
    }

    fn targets(panel: Matrix34) -> Targets {
        let bar = space::offset(&panel, [0.0, -(PANEL_H / 2.0 + 0.035), 0.0]);
        Targets {
            surfaces: [Some(Surface { quad: Quad { transform: panel, width: PANEL_W, height: PANEL_H }, carries: PANEL }), None, None, None],
            bar: Some(Quad { transform: bar, width: 0.3, height: 0.045 }),
            handle: Some(([0.3, 0.0, 0.7, 1.0], position(&bar))),
            watch: None,
            strip: None,
            prompt: None,
            stop: None,
            screen_button: None,
            panel_on: None,
            bend: 0.0,
            codes: [None; CODES],
        }
    }

    /// A hand at `at` pointing at `towards`.
    fn hand(at: V3, towards: V3, trigger: bool, grab: bool) -> HandIn {
        let tip = facing(at, space::add(at, space::sub(at, towards)), [0.0, 1.0, 0.0]).unwrap();
        HandIn { grip: tip, tip, trigger, grab }
    }

    #[test]
    fn a_laser_on_the_panel_points_and_presses_there_only() {
        let panel = before_eyes(&head(), 0.7, 0.1);
        let t = targets(panel);
        let mut i = Interaction::default();
        let middle = position(&panel);
        let right_hand = [0.2, 1.2, -0.2];
        // Pointing at its middle: the pointer there, the right hand's laser shown, nothing pressed.
        let out = i.step(&head(), [None, Some(hand(right_hand, middle, false, false))], &t);
        let uv = out.pointer[PANEL].unwrap();
        assert!((uv[0] - 0.5).abs() < 0.01 && (uv[1] - 0.5).abs() < 0.01, "{uv:?}");
        assert!(matches!(out.lasers[1], Some((Target::Surface(PANEL), _))) && out.lasers[0].is_none() && out.button[PANEL].is_none());
        // The trigger pulled there: down.
        let out = i.step(&head(), [None, Some(hand(right_hand, middle, true, false))], &t);
        assert_eq!(out.button[PANEL], Some(true));
        // Let go: up, a click.
        let out = i.step(&head(), [None, Some(hand(right_hand, middle, false, false))], &t);
        assert_eq!(out.button[PANEL], Some(false));
        // Pointing at VRChat, away from the panel: the trigger presses nothing here and no laser shows.
        let away = [3.0, 1.0, 1.0];
        let out = i.step(&head(), [None, Some(hand(right_hand, away, false, false))], &t);
        assert!(out.gone[PANEL] && out.pointer[PANEL].is_none() && out.lasers[1].is_none());
        for trigger in [true, false, true] {
            let out = i.step(&head(), [None, Some(hand(right_hand, away, trigger, false))], &t);
            assert!(out.button[PANEL].is_none() && out.pointer[PANEL].is_none() && !out.gone[PANEL]);
        }
        // Coming back with the trigger still held clicks nothing (only a pull on it does).
        let out = i.step(&head(), [None, Some(hand(right_hand, middle, true, false))], &t);
        assert!(out.pointer[PANEL].is_some() && out.button[PANEL].is_none());
    }

    #[test]
    fn a_press_holds_still_then_drags_past_the_edge() {
        let panel = before_eyes(&head(), 0.7, 0.1);
        let t = targets(panel);
        let mut i = Interaction::default();
        let at = [0.1, 1.2, -0.1];
        let middle = position(&panel);
        i.step(&head(), [None, Some(hand(at, middle, false, false))], &t);
        let down = i.step(&head(), [None, Some(hand(at, middle, true, false))], &t).pointer[PANEL].unwrap();
        // The pull shakes the laser 4 mm: the pointer stays where it pressed.
        let shaken = i.step(&head(), [None, Some(hand(at, space::add(middle, [0.004, 0.0, 0.0]), true, false))], &t);
        assert_eq!(shaken.pointer[PANEL], Some(down));
        // Dragged on, past the panel's right edge: the pointer follows, past 1.
        let past = i.step(&head(), [None, Some(hand(at, space::add(middle, [0.6, 0.0, 0.0]), true, false))], &t);
        assert!(past.pointer[PANEL].unwrap()[0] > 1.0 && matches!(past.lasers[1], Some((Target::Surface(PANEL), _))), "{past:?}");
        // Back near where it pressed: it follows now (no longer held still).
        let back = i.step(&head(), [None, Some(hand(at, space::add(middle, [0.004, 0.0, 0.0]), true, false))], &t);
        assert_ne!(back.pointer[PANEL], Some(down));
        // Let go out there: up, then the pointer is gone with the laser.
        i.step(&head(), [None, Some(hand(at, space::add(middle, [0.6, 0.0, 0.0]), true, false))], &t);
        let up = i.step(&head(), [None, Some(hand(at, space::add(middle, [0.6, 0.0, 0.0]), false, false))], &t);
        assert_eq!(up.button[PANEL], Some(false));
        let after = i.step(&head(), [None, Some(hand(at, space::add(middle, [0.6, 0.0, 0.0]), false, false))], &t);
        assert!(after.gone[PANEL] && after.lasers[1].is_none());
    }

    #[test]
    fn a_trigger_held_before_there_was_anything_to_point_at_presses_nothing() {
        // The watch's press opened the panel with the trigger still held, or a trigger held in VRChat (a pickup) as the
        // laser comes onto the panel: only a new pull presses.
        let panel = before_eyes(&head(), 0.7, 0.1);
        let t = targets(panel);
        let (at, middle) = ([0.1, 1.2, -0.1], position(&panel));
        let mut i = Interaction::default();
        let out = i.step(&head(), [None, Some(hand(at, middle, true, true))], &t);
        assert!(out.button[PANEL].is_none() && out.holding.is_none() && out.pointer[PANEL].is_some());
        i.step(&head(), [None, Some(hand(at, middle, true, true))], &t);
        // After a reset (SteamVR's dashboard came and went) as well.
        i.step(&head(), [None, Some(hand(at, middle, false, false))], &t);
        i.reset();
        assert!(i.step(&head(), [None, Some(hand(at, middle, true, false))], &t).button[PANEL].is_none());
        i.step(&head(), [None, Some(hand(at, middle, false, false))], &t);
        assert_eq!(i.step(&head(), [None, Some(hand(at, middle, true, false))], &t).button[PANEL], Some(true), "a new pull");
    }

    #[test]
    fn a_lost_hand_lets_go_of_its_press() {
        let panel = before_eyes(&head(), 0.7, 0.1);
        let t = targets(panel);
        let mut i = Interaction::default();
        let (at, middle) = ([0.1, 1.2, -0.1], position(&panel));
        i.step(&head(), [None, Some(hand(at, middle, false, false))], &t);
        assert_eq!(i.step(&head(), [None, Some(hand(at, middle, true, false))], &t).button[PANEL], Some(true));
        let out = i.step(&head(), [None, None], &t);
        assert_eq!(out.button[PANEL], Some(false));
        assert!(out.gone[PANEL]);
        // And reset with a press held says so.
        i.step(&head(), [None, Some(hand(at, middle, false, false))], &t);
        i.step(&head(), [None, Some(hand(at, middle, true, false))], &t);
        assert_eq!(i.reset(), Some(PANEL));
        assert_eq!(i.reset(), None);
    }

    #[test]
    fn the_nearer_of_two_hands_on_the_panel_keeps_the_pointer_until_the_other_presses() {
        let panel = before_eyes(&head(), 0.7, 0.1);
        let t = targets(panel);
        let mut i = Interaction::default();
        let middle = position(&panel);
        let left_spot = space::apply(&panel, [-0.2, 0.1, 0.0]);
        let right_spot = space::apply(&panel, [0.2, -0.1, 0.0]);
        let (l, r) = ([-0.2, 1.2, -0.1], [0.2, 1.2, -0.1]);
        // The left hand points first: it has the pointer; the right one joining does not take it.
        let a = i.step(&head(), [Some(hand(l, left_spot, false, false)), None], &t).pointer[PANEL].unwrap();
        let b = i.step(&head(), [Some(hand(l, left_spot, false, false)), Some(hand(r, right_spot, false, false))], &t);
        assert_eq!(b.pointer[PANEL], Some(a));
        assert!(b.lasers[0].is_some() && b.lasers[1].is_some(), "both lasers show");
        // The right one pulls its trigger: it takes the pointer and presses where it points.
        let c = i.step(&head(), [Some(hand(l, left_spot, false, false)), Some(hand(r, right_spot, true, false))], &t);
        assert_eq!(c.button[PANEL], Some(true));
        assert!(c.pointer[PANEL].unwrap()[0] > 0.6, "{c:?}");
        // The left one pulls meanwhile: nothing (one press at a time).
        let d = i.step(&head(), [Some(hand(l, middle, true, false)), Some(hand(r, right_spot, true, false))], &t);
        assert!(d.button[PANEL].is_none() && d.pointer[PANEL].unwrap()[0] > 0.6);
    }

    #[test]
    fn the_handle_takes_the_panel_which_rides_the_hand_and_stays() {
        let panel = before_eyes(&head(), 0.7, 0.1);
        let t = targets(panel);
        let mut i = Interaction::default();
        let handle = t.handle.unwrap().1;
        // A hand at the handle (5 cm off it) grips: taken, its laser hidden.
        let at = space::add(handle, [0.0, -0.05, 0.0]);
        i.step(&head(), [Some(hand(at, [0.0, 0.0, -3.0], false, false)), None], &t);
        let out = i.step(&head(), [Some(hand(at, [0.0, 0.0, -3.0], false, true)), None], &t);
        assert_eq!(out.holding, Some(0));
        assert!(out.lasers[0].is_none());
        assert!(space::near(&out.moved[PANEL].unwrap(), &panel, 1e-4, 1e-5), "taken where it is");
        // The hand moves 20 cm left and 10 cm up: the panel goes along.
        let moved_hand = space::add(at, [-0.2, 0.1, 0.0]);
        let out = i.step(&head(), [Some(hand(moved_hand, [0.0, 0.0, -3.0], false, true)), None], &t);
        let now = out.moved[PANEL].unwrap();
        assert!(position(&now)[0] < -0.15 && position(&now)[1] > position(&panel)[1] + 0.08, "{:?}", position(&now));
        // Let go: released there (the caller keeps that place); nothing more moves it.
        let out = i.step(&head(), [Some(hand(moved_hand, [0.0, 0.0, -3.0], false, false)), None], &t);
        assert!(out.released[PANEL] && out.moved[PANEL].is_none() && out.holding.is_none());
        // Far from the handle and pointing elsewhere, a grip takes nothing.
        let far = [0.6, 1.0, 0.3];
        i.step(&head(), [Some(hand(far, [3.0, 1.0, 0.0], false, false)), None], &t);
        assert!(i.step(&head(), [Some(hand(far, [3.0, 1.0, 0.0], false, true)), None], &t).holding.is_none());
    }

    #[test]
    fn a_grip_on_the_panel_from_afar_and_a_trigger_on_the_handle_take_it_too() {
        let panel = before_eyes(&head(), 0.7, 0.1);
        let t = targets(panel);
        let at = [0.3, 1.1, 0.1];
        // Grip with the laser on the panel.
        let mut i = Interaction::default();
        i.step(&head(), [None, Some(hand(at, position(&panel), false, false))], &t);
        assert_eq!(i.step(&head(), [None, Some(hand(at, position(&panel), false, true))], &t).holding, Some(1));
        // The trigger on the handle: held while the trigger is.
        let mut i = Interaction::default();
        let handle = t.handle.unwrap().1;
        i.step(&head(), [None, Some(hand(at, handle, false, false))], &t);
        let out = i.step(&head(), [None, Some(hand(at, handle, true, false))], &t);
        assert_eq!(out.holding, Some(1));
        assert!(out.bar_press.is_none() && out.button[PANEL].is_none());
        assert_eq!(i.step(&head(), [None, Some(hand(at, handle, true, false))], &t).holding, Some(1));
        assert!(i.step(&head(), [None, Some(hand(at, handle, false, false))], &t).released[PANEL]);
        // The trigger on the bar beside the handle: a button.
        let mut i = Interaction::default();
        let bar = t.bar.unwrap();
        let smaller = space::apply(&bar.transform, [-0.13, 0.0, 0.0]);
        i.step(&head(), [None, Some(hand(at, smaller, false, false))], &t);
        let out = i.step(&head(), [None, Some(hand(at, smaller, true, false))], &t);
        assert!(out.bar_press.unwrap()[0] < 0.2 && out.holding.is_none());
    }

    #[test]
    fn the_other_hand_presses_the_watch_by_laser_or_fingertip() {
        let watch = Quad { transform: facing([-0.2, 1.2, -0.3], [0.0, 1.6, 0.0], [0.0, 1.0, 0.0]).unwrap(), width: 0.045, height: 0.045 };
        let t = Targets { watch: Some((0, watch)), ..Default::default() };
        let mut i = Interaction::default();
        let centre = position(&watch.transform);
        // The watch's own hand pointing at it: nothing.
        let own = hand([-0.25, 1.1, -0.1], centre, false, false);
        assert!(i.step(&head(), [Some(own), None], &t).lasers[0].is_none());
        // The other hand's laser on it: hovered; one pull: pressed, once.
        let other = |trigger| hand([0.15, 1.25, -0.15], centre, trigger, false);
        let out = i.step(&head(), [Some(own), Some(other(false))], &t);
        assert!(out.watch_hover && !out.watch_press && matches!(out.lasers[1], Some((Target::Watch, _))));
        assert!(i.step(&head(), [Some(own), Some(other(true))], &t).watch_press);
        assert!(!i.step(&head(), [Some(own), Some(other(true))], &t).watch_press, "held: once");
        // The fingertip on it (2 cm off its face, pointing anywhere): on it too.
        let mut i = Interaction::default();
        let tip_at = space::apply(&watch.transform, [0.0, 0.0, 0.02]);
        let poke = |trigger| hand(tip_at, [5.0, 0.0, 0.0], trigger, false);
        assert!(i.step(&head(), [None, Some(poke(false))], &t).watch_hover);
        assert!(i.step(&head(), [None, Some(poke(true))], &t).watch_press);
        // Pointing beside it, 3 cm past its edge: missed.
        let mut i = Interaction::default();
        let beside = space::apply(&watch.transform, [0.055, 0.0, 0.0]);
        let miss = |trigger| hand([0.15, 1.25, -0.15], beside, trigger, false);
        i.step(&head(), [None, Some(miss(false))], &t);
        let out = i.step(&head(), [None, Some(miss(true))], &t);
        assert!(!out.watch_hover && !out.watch_press);
    }

    /// Batch 1237: the menu's button and the screen's lie side by side: each laser and each fingertip has one of them, the nearer.
    #[test]
    fn the_watch_and_the_button_beside_it_are_pressed_apart() {
        let watch = Quad { transform: facing([-0.2, 1.2, -0.3], [0.0, 1.6, 0.0], [0.0, 1.0, 0.0]).unwrap(), width: 0.045, height: 0.045 };
        let button = Quad { transform: space::offset(&watch.transform, [-0.052, 0.0, 0.0]), ..watch };
        let t = Targets { watch: Some((0, watch)), screen_button: Some((0, button)), ..Default::default() };
        let press = |at: V3, towards: V3| {
            let mut i = Interaction::default();
            i.step(&head(), [None, Some(hand(at, towards, false, false))], &t);
            let out = i.step(&head(), [None, Some(hand(at, towards, true, false))], &t);
            (out.watch_press, out.screen_press)
        };
        let far = [0.15, 1.25, -0.1];
        let on = |x: f32, z: f32| space::apply(&watch.transform, [x, 0.0, z]);
        assert_eq!(press(far, on(0.0, 0.0)), (true, false));
        assert_eq!(press(far, on(-0.052, 0.0)), (false, true));
        assert_eq!(press(far, on(-0.022, 0.0)), (true, false), "between them, nearer the watch");
        assert_eq!(press(far, on(-0.030, 0.0)), (false, true), "between them, nearer the button");
        // Fingertips, a centimetre off.
        assert_eq!(press(on(0.0, 0.01), [5.0, 0.0, 0.0]), (true, false));
        assert_eq!(press(on(-0.052, 0.01), [5.0, 0.0, 0.0]), (false, true));
        // Its own hand presses neither.
        let mut i = Interaction::default();
        i.step(&head(), [Some(hand(far, on(-0.052, 0.0), false, false)), None], &t);
        assert!(!i.step(&head(), [Some(hand(far, on(-0.052, 0.0), true, false)), None], &t).screen_press);
    }

    /// Batch 1237: a screen on a hand is the other hand's to use and to take.
    #[test]
    fn the_hand_a_panel_hangs_on_neither_points_at_it_nor_takes_it() {
        let panel = before_eyes(&head(), 1.0, 0.1);
        let t = Targets { panel_on: Some(1), ..targets(panel) };
        let at = |x: f32, grab| Some(hand([x, 1.2, -0.2], position(&panel), false, grab));
        let mut i = Interaction::default();
        i.step(&head(), [at(-0.2, false), at(0.2, false)], &t);
        let out = i.step(&head(), [at(-0.2, false), at(0.2, true)], &t);
        assert!(out.lasers[1].is_none() && out.holding.is_none());
        assert!(matches!(out.lasers[0], Some((Target::Surface(PANEL), _))));
        assert_eq!(i.step(&head(), [at(-0.2, true), at(0.2, true)], &t).holding, Some(0));
    }

    #[test]
    fn the_held_panel_stays_on_its_hand_and_turns_slowly_to_the_eyes() {
        let panel = before_eyes(&head(), 1.0, 0.1);
        let t = targets(panel);
        let mut i = Interaction::default();
        let at = hand([0.2, 1.2, -0.2], position(&panel), false, false);
        let held = |grip: &Matrix34| [None, Some(HandIn { grip: *grip, grab: true, ..at })];
        i.step(&head(), [None, Some(at)], &t);
        let taken = i.step(&head(), held(&at.grip), &t);
        let (by, on_hand) = taken.on_hand.expect("held");
        assert_eq!(by, 1);
        assert!(space::near(&taken.moved[PANEL].unwrap(), &panel, 1e-4, 1e-5), "taken where it is");
        // The wrist rolls by 40 degrees: at once the panel goes with it, whole.
        let (s, c) = 40f32.to_radians().sin_cos();
        let turned = space::compose(&at.grip, &Matrix34 { m: [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] });
        let eyes = position(&head());
        // How far it is turned from facing the eyes upright, in degrees.
        let off = |m: &Matrix34| {
            let to = facing(position(m), eyes, [0.0, 1.0, 0.0]).unwrap();
            let trace: f32 = (0..3).map(|i| space::dot(space::axis(m, i), space::axis(&to, i))).sum();
            ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
        };
        let out = i.step(&head(), held(&turned), &t);
        assert!(space::near(&out.moved[PANEL].unwrap(), &space::compose(&turned, &on_hand), 1e-4, 1e-5));
        let first = off(&out.moved[PANEL].unwrap());
        assert!(first > 30.0, "turned with the wrist: {first}");
        // Then it is upright before the eyes again, the same at any rate of turns, its middle where the hand has it.
        let mut ends = Vec::new();
        for hz in [30.0f32, 72.0, 144.0] {
            let mut i = Interaction { hold: i.hold, trigger: [false; 2], grab: [false, true], ..Interaction::default() };
            for _ in 0..(0.3 * hz).round() as usize {
                i.face(&head(), [None, Some(turned)], 1.0 / hz);
            }
            let out = i.step(&head(), held(&turned), &t);
            let now = out.moved[PANEL].unwrap();
            assert!(space::length(space::sub(position(&now), space::apply(&turned, position(&on_hand)))) < 1e-4, "{hz} Hz: its middle stays in the hand");
            ends.push(off(&now) / first);
        }
        assert!(ends.iter().all(|e| (e - (-1.0f32).exp()).abs() < 0.02), "{ends:?}");
    }

    #[test]
    fn what_is_held_is_pushed_and_pulled_along_the_hand_s_line() {
        let panel = before_eyes(&head(), 1.0, 0.1);
        let t = targets(panel);
        let mut i = Interaction::default();
        let at = [0.2, 1.2, -0.2];
        let held = |grab| [None, Some(hand(at, position(&panel), false, grab))];
        i.step(&head(), held(false), &t);
        let before = i.step(&head(), held(true), &t).moved[PANEL].unwrap();
        assert_eq!((i.held_by(1), i.held_by(0)), (Some(PANEL), None));
        i.push(0.3, 0.3, 4.0);
        let after = i.step(&head(), held(true), &t).moved[PANEL].unwrap();
        let far = |m: &Matrix34| space::length(space::sub(position(m), at));
        assert!((far(&after) - far(&before) - 0.3).abs() < 1e-3);
        i.push(-9.0, 0.3, 4.0);
        let near = i.step(&head(), held(true), &t).moved[PANEL].unwrap();
        assert!((far(&near) - 0.3).abs() < 1e-3, "no nearer than that: {}", far(&near));
    }

    #[test]
    fn either_hand_s_laser_presses_talk_with_n4n0() {
        // N4N0-11: the band before the eyes, pressed by a pull of the trigger with a laser on it, once.
        let band = Quad { transform: facing([0.0, 1.45, -0.6], [0.0, 1.6, 0.0], [0.0, 1.0, 0.0]).unwrap(), width: 0.26, height: 0.07 };
        let t = Targets { prompt: Some(band), ..Default::default() };
        let centre = position(&band.transform);
        for left in [true, false] {
            let mut i = Interaction::default();
            let laser = |trigger| hand([if left { -0.2 } else { 0.2 }, 1.2, -0.2], centre, trigger, false);
            let hands = |trigger| if left { [Some(laser(trigger)), None] } else { [None, Some(laser(trigger))] };
            let out = i.step(&head(), hands(false), &t);
            assert!(out.prompt_hover && !out.prompt_press);
            assert!(i.step(&head(), hands(true), &t).prompt_press);
            assert!(!i.step(&head(), hands(true), &t).prompt_press, "held: once");
        }
        // Pointing away: nothing.
        let mut i = Interaction::default();
        let away = |trigger| hand([0.2, 1.2, -0.2], [3.0, 1.2, 0.0], trigger, false);
        i.step(&head(), [None, Some(away(false))], &t);
        assert!(!i.step(&head(), [None, Some(away(true))], &t).prompt_press);
    }

    /// Batch 1237: a QR code marked in the world, metres away: either hand's laser is on it and one pull of its trigger presses it, once; what is
    /// nearer before it takes the laser, and a grip on it takes nothing.
    #[test]
    fn either_hand_s_laser_presses_a_marked_code() {
        let head = head();
        let quad = |x: f32| Quad { transform: from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.5, -4.0]), width: 0.6, height: 0.8 };
        let t = Targets { codes: [Some(quad(-1.0)), None, Some(quad(1.0))], ..Default::default() };
        for left in [true, false] {
            for (code, x) in [(0, -1.0), (2, 1.0)] {
                let mut i = Interaction::default();
                let laser = |trigger, grab| hand([if left { -0.2 } else { 0.2 }, 1.2, -0.2], [x, 1.5, -4.0], trigger, grab);
                let hands = |trigger, grab| if left { [Some(laser(trigger, grab)), None] } else { [None, Some(laser(trigger, grab))] };
                let out = i.step(&head, hands(false, false), &t);
                assert_eq!((out.code_hover, out.code_press), (Some(code), None));
                assert_eq!(i.step(&head, hands(true, false), &t).code_press, Some(code));
                assert_eq!(i.step(&head, hands(true, false), &t).code_press, None, "held: once");
                let out = i.step(&head, hands(false, true), &t);
                assert!(out.holding.is_none() && out.code_press.is_none());
            }
        }
        // Between the two, nothing; and with a chip nearer in the way, the chip's.
        let mut i = Interaction::default();
        let at = |to: V3, trigger| [None, Some(hand([0.2, 1.2, -0.2], to, trigger, false))];
        i.step(&head, at([0.0, 1.5, -4.0], false), &t);
        assert_eq!(i.step(&head, at([0.0, 1.5, -4.0], true), &t).code_press, None);
        let before = Quad { transform: from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.6, 1.35, -2.1]), width: 0.8, height: 0.8 };
        let t = Targets { stop: Some(before), ..t };
        i.step(&head, at([1.0, 1.5, -4.0], false), &t);
        let out = i.step(&head, at([1.0, 1.5, -4.0], true), &t);
        assert!(out.stop_press && out.code_press.is_none() && out.code_hover.is_none());
    }

    /// Batch 1213: "Stop translating" at the top of the view, pressed by either hand's laser and a pull of its trigger, once; a
    /// laser beside it or N4N0's menu nearer before it does not press it.
    #[test]
    fn either_hand_s_laser_presses_stop_translating() {
        use super::super::stop;
        let head = head();
        let at = stop::Lazy::default().step(&head, 0.011, true);
        let chip = Quad { transform: at, width: stop::WIDTH_M, height: stop::height_m() };
        let t = Targets { stop: Some(chip), ..Default::default() };
        let centre = position(&at);
        for left in [true, false] {
            let mut i = Interaction::default();
            let laser = |trigger| hand([if left { -0.2 } else { 0.2 }, 1.2, -0.2], centre, trigger, false);
            let hands = |trigger| if left { [Some(laser(trigger)), None] } else { [None, Some(laser(trigger))] };
            let out = i.step(&head, hands(false), &t);
            assert!(out.stop_hover && !out.stop_press && matches!(out.lasers[usize::from(!left)], Some((Target::Stop, _))));
            assert!(i.step(&head, hands(true), &t).stop_press);
            assert!(!i.step(&head, hands(true), &t).stop_press, "held: once");
            assert!(!i.step(&head, hands(false), &t).stop_press);
            assert!(i.step(&head, hands(true), &t).stop_press, "pulled again: again");
        }
        // Just past its end (2 cm): missed.
        let beside = space::apply(&at, [stop::WIDTH_M / 2.0 + 0.02, 0.0, 0.0]);
        let mut i = Interaction::default();
        i.step(&head, [None, Some(hand([0.2, 1.2, -0.2], beside, false, false))], &t);
        let out = i.step(&head, [None, Some(hand([0.2, 1.2, -0.2], beside, true, false))], &t);
        assert!(!out.stop_hover && !out.stop_press);
        // N4N0's menu between the hand and it: the menu takes the laser.
        let menu = facing(space::add(space::scale(space::add(centre, [0.2, 1.2, -0.2]), 0.5), [0.0, 0.0, 0.0]), position(&head), [0.0, 1.0, 0.0]).unwrap();
        let mut t = t;
        t.surfaces[MENU] = Some(Surface { quad: Quad { transform: menu, width: 0.6, height: 0.4 }, carries: MENU });
        let mut i = Interaction::default();
        i.step(&head, [None, Some(hand([0.2, 1.2, -0.2], centre, false, false))], &t);
        let out = i.step(&head, [None, Some(hand([0.2, 1.2, -0.2], centre, true, false))], &t);
        assert!(!out.stop_press && matches!(out.lasers[1], Some((Target::Surface(MENU), _))));
    }

    /// The shared view's faces act on the trigger's release, still on the band, where it is let go; let go off the
    /// band, or held while the band went (the offer timed out, another face came), nothing happens.
    #[test]
    fn the_band_s_release_presses_and_a_band_gone_under_a_held_trigger_cancels() {
        let band = Quad { transform: facing([0.0, 1.45, -0.6], [0.0, 1.6, 0.0], [0.0, 1.0, 0.0]).unwrap(), width: 0.26, height: 0.07 };
        let t = Targets { prompt: Some(band), ..Default::default() };
        let on = |trigger| hand([0.2, 1.2, -0.2], position(&band.transform), trigger, false);
        let away = |trigger| hand([0.2, 1.2, -0.2], [3.0, 1.2, 0.0], trigger, false);
        // Pulled and let go on it: released there, once, with where.
        let mut i = Interaction::default();
        i.step(&head(), [None, Some(on(false))], &t);
        assert!(i.step(&head(), [None, Some(on(true))], &t).prompt_release.is_none(), "nothing on the pull");
        let out = i.step(&head(), [None, Some(on(false))], &t);
        let uv = out.prompt_release.expect("released on it");
        assert!((uv[0] - 0.5).abs() < 0.05 && (uv[1] - 0.5).abs() < 0.05, "{uv:?}");
        assert!(i.step(&head(), [None, Some(on(false))], &t).prompt_release.is_none(), "once");
        // Pulled on it, let go pointing away: nothing.
        i.step(&head(), [None, Some(on(true))], &t);
        i.step(&head(), [None, Some(away(true))], &t);
        assert!(i.step(&head(), [None, Some(away(false))], &t).prompt_release.is_none());
        // Pulled on it, the band goes while held, comes back: the release presses nothing.
        let none = Targets::default();
        i.step(&head(), [None, Some(on(false))], &t);
        i.step(&head(), [None, Some(on(true))], &t);
        i.step(&head(), [None, Some(on(true))], &none);
        assert!(i.step(&head(), [None, Some(on(false))], &t).prompt_release.is_none());
        // A pull that began off the band and is let go on it: nothing.
        i.step(&head(), [None, Some(away(true))], &t);
        assert!(i.step(&head(), [None, Some(on(false))], &t).prompt_release.is_none());
    }

    /// The menu mismatch strip on the left wrist, over the watch: the right hand presses one of its rows by laser or fingertip, the left
    /// hand's own laser does nothing on it, and the press says which row (its v) whatever N4N0's menu does.
    #[test]
    fn the_other_hand_presses_a_row_of_the_mismatch_strip() {
        use super::super::strip;
        let watch = Quad { transform: facing([-0.2, 1.2, -0.3], [0.0, 1.6, 0.0], [0.0, 1.0, 0.0]).unwrap(), width: 0.045, height: 0.045 };
        // Just over the watch as the eyes see it, facing them (`space::over_watch`).
        let rise = 0.045 / 2.0 + strip::GAP_M + strip::height_m() / 2.0;
        let band = Quad { transform: space::offset(&watch.transform, [0.0, rise, strip::LIFT_M]), width: strip::WIDTH_M, height: strip::height_m() };
        let t = Targets { watch: Some((0, watch)), strip: Some((0, band)), ..Default::default() };
        // The third row (Quick menu should be on), by the right hand's laser: its middle, from the band's top (`strip::row_at`).
        let v = strip::row_middle(2);
        let row = space::apply(&band.transform, [0.0, (0.5 - v) * band.height, 0.0]);
        let own = hand([-0.25, 1.1, -0.1], row, false, false);
        let mut i = Interaction::default();
        assert!(i.step(&head(), [Some(own), None], &t).strip_hover.is_none(), "its own hand: nothing");
        let other = |trigger| hand([0.15, 1.25, -0.15], row, trigger, false);
        let out = i.step(&head(), [Some(own), Some(other(false))], &t);
        assert_eq!(out.strip_hover.and_then(|uv| strip::row_at(uv[1])), Some(crate::mismatch::Kind::QuickMenuShouldBeOn));
        let out = i.step(&head(), [Some(own), Some(other(true))], &t);
        assert_eq!(out.strip_press.and_then(|uv| strip::row_at(uv[1])), Some(crate::mismatch::Kind::QuickMenuShouldBeOn));
        assert!(!out.watch_press);
        assert!(i.step(&head(), [Some(own), Some(other(true))], &t).strip_press.is_none(), "held: once");
        // The fingertip on the first row, 2 cm off its face, pointing anywhere.
        let mut i = Interaction::default();
        let tip_at = space::apply(&band.transform, [0.0, (0.5 - strip::row_middle(0)) * band.height, 0.02]);
        let poke = |trigger| hand(tip_at, [5.0, 0.0, 0.0], trigger, false);
        i.step(&head(), [None, Some(poke(false))], &t);
        let out = i.step(&head(), [None, Some(poke(true))], &t);
        assert_eq!(out.strip_press.and_then(|uv| strip::row_at(uv[1])), Some(crate::mismatch::Kind::MenuShouldBeOff));
        // Batch 1216 [13]: its X, centred over its rows, by the other hand's laser as a row.
        let [u, v] = strip::close_middle();
        let x = space::apply(&band.transform, [(u - 0.5) * band.width, (0.5 - v) * band.height, 0.0]);
        let mut i = Interaction::default();
        let aim = |trigger| hand([0.15, 1.25, -0.15], x, trigger, false);
        assert_eq!(i.step(&head(), [None, Some(aim(false))], &t).strip_hover.and_then(|uv| strip::hit_at(uv, false)), Some(strip::Hit::Close));
        assert_eq!(i.step(&head(), [None, Some(aim(true))], &t).strip_press.and_then(|uv| strip::hit_at(uv, false)), Some(strip::Hit::Close));
    }

    /// The panel to the left and N4N0's menu ahead, with the 3D worlds' pill under the menu.
    fn with_menu() -> (Targets, Matrix34, Matrix34) {
        let panel = space::facing([-0.9, 1.4, -0.6], [0.0, 1.6, 0.0], [0.0, 1.0, 0.0]).unwrap();
        let menu = before_eyes(&head(), 0.8, 0.24);
        let mut t = targets(panel);
        t.surfaces[MENU] = Some(Surface { quad: Quad { transform: menu, width: 0.9, height: 0.5 }, carries: MENU });
        let pill = space::offset(&menu, [0.0, -0.3, 0.0]);
        t.surfaces[2] = Some(Surface { quad: Quad { transform: pill, width: 0.2, height: 0.05 }, carries: MENU });
        (t, panel, menu)
    }

    #[test]
    fn the_menu_points_and_presses_beside_the_panel() {
        let (t, panel, menu) = with_menu();
        let mut i = Interaction::default();
        let at = [0.15, 1.2, -0.1];
        let middle = position(&menu);
        let out = i.step(&head(), [None, Some(hand(at, middle, false, false))], &t);
        assert!(matches!(out.lasers[1], Some((Target::Surface(MENU), _))) && out.pointer[PANEL].is_none());
        let uv = out.pointer[MENU].unwrap();
        assert!((uv[0] - 0.5).abs() < 0.01 && (uv[1] - 0.5).abs() < 0.01, "{uv:?}");
        assert_eq!(i.step(&head(), [None, Some(hand(at, middle, true, false))], &t).button, [None, Some(true), None, None]);
        // Dragged onto the panel while pressed: the press stays on the menu's plane.
        let dragged = i.step(&head(), [None, Some(hand(at, position(&panel), true, false))], &t);
        assert!(matches!(dragged.lasers[1], Some((Target::Surface(MENU), _))) && dragged.pointer[PANEL].is_none());
        let up = i.step(&head(), [None, Some(hand(at, position(&panel), false, false))], &t);
        assert_eq!(up.button[MENU], Some(false));
        // Let go, the laser is on the panel now: the menu's pointer leaves, the panel's comes.
        let on_panel = i.step(&head(), [None, Some(hand(at, position(&panel), false, false))], &t);
        assert!(on_panel.gone[MENU] && on_panel.pointer[PANEL].is_some() && on_panel.pointer[MENU].is_none());
        // The pill under the menu is a surface of its own.
        let pill = position(&t.surfaces[2].unwrap().quad.transform);
        let out = i.step(&head(), [None, Some(hand(at, pill, false, false))], &t);
        assert!(out.pointer[2].is_some() && out.pointer[MENU].is_none());
        assert_eq!(i.step(&head(), [None, Some(hand(at, pill, true, false))], &t).button[2], Some(true));
    }

    #[test]
    fn the_menu_is_grabbed_from_afar_by_its_pill_or_at_hand_and_stays() {
        let (t, panel, menu) = with_menu();
        let at = [0.15, 1.2, -0.1];
        // A grip with the laser on it: the menu rides the hand, the panel stays.
        let mut i = Interaction::default();
        i.step(&head(), [None, Some(hand(at, position(&menu), false, false))], &t);
        let out = i.step(&head(), [None, Some(hand(at, position(&menu), false, true))], &t);
        assert_eq!((out.holding, out.moved[PANEL]), (Some(1), None));
        assert!(space::near(&out.moved[MENU].unwrap(), &menu, 1e-4, 1e-5), "taken where it is");
        // The hand goes 30 cm aside, turned as it was.
        let beside = space::add(position(&menu), [0.3, 0.0, 0.0]);
        let moved = i.step(&head(), [None, Some(hand(space::add(at, [0.3, 0.0, 0.0]), beside, false, true))], &t).moved[MENU].unwrap();
        assert!(position(&moved)[0] > position(&menu)[0] + 0.2, "{:?}", position(&moved));
        assert!(space::dot(space::axis(&moved, 2), space::sub(position(&head()), position(&moved))) > 0.0, "turned toward the eyes");
        // On the hand itself: the wrist's turn takes its middle along at once, and it comes back to the eyes as it was taken.
        let there = hand(space::add(at, [0.3, 0.0, 0.0]), beside, false, true);
        let on_hand = space::compose(&space::inverse(&there.grip), &moved);
        let (s, c) = 0.6f32.sin_cos();
        let turned = space::compose(&there.grip, &Matrix34 { m: [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] });
        let twisted = HandIn { grip: turned, ..there };
        let now = i.step(&head(), [None, Some(twisted)], &t).moved[MENU].unwrap();
        assert!(space::near(&now, &space::compose(&turned, &on_hand), 1e-4, 1e-5));
        for _ in 0..144 {
            i.face(&head(), [None, Some(turned)], 1.0 / 72.0);
        }
        let back = i.step(&head(), [None, Some(twisted)], &t).moved[MENU].unwrap();
        assert!(space::length(space::sub(position(&back), position(&now))) < 1e-4, "its middle stays in the hand");
        let carry = |hand| space::carry(hand, &head());
        let as_taken = space::carried(&carry(position(&turned)), &carry(at), &menu);
        assert!((0..3).all(|n| space::dot(space::axis(&back, n), space::axis(&as_taken, n)) > 0.999), "{back:?} {as_taken:?}");
        let out = i.step(&head(), [None, Some(hand(space::add(at, [0.3, 0.0, 0.0]), position(&menu), false, false))], &t);
        assert!(out.released[MENU] && !out.released[PANEL] && out.moved == [None, None]);
        // A grip with the laser on the pill takes the menu too, where the menu is.
        let mut i = Interaction::default();
        let pill = position(&t.surfaces[2].unwrap().quad.transform);
        i.step(&head(), [None, Some(hand(at, pill, false, false))], &t);
        assert!(space::near(&i.step(&head(), [None, Some(hand(at, pill, false, true))], &t).moved[MENU].unwrap(), &menu, 1e-4, 1e-5));
        // A hand at its edge (5 cm off it), pointing away, takes it with a grip; 20 cm away it takes nothing.
        let mut i = Interaction::default();
        let near = space::apply(&menu, [0.47, 0.0, 0.03]);
        i.step(&head(), [Some(hand(near, [0.0, 5.0, 0.0], false, false)), None], &t);
        assert_eq!(i.step(&head(), [Some(hand(near, [0.0, 5.0, 0.0], false, true)), None], &t).holding, Some(0));
        let mut i = Interaction::default();
        let far = space::apply(&menu, [0.0, 0.0, 0.2]);
        i.step(&head(), [Some(hand(far, [0.0, 5.0, 0.0], false, false)), None], &t);
        assert!(i.step(&head(), [Some(hand(far, [0.0, 5.0, 0.0], false, true)), None], &t).holding.is_none());
        // The menu gone while held (closed): let go.
        let mut i = Interaction::default();
        i.step(&head(), [None, Some(hand(at, position(&menu), false, false))], &t);
        i.step(&head(), [None, Some(hand(at, position(&menu), false, true))], &t);
        let mut closed = t;
        closed.surfaces[MENU] = None;
        closed.surfaces[2] = None;
        assert!(i.step(&head(), [None, Some(hand(at, position(&menu), false, true))], &closed).released[MENU]);
        let _ = panel;
    }
}
