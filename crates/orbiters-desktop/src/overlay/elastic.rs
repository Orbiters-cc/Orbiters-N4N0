//! How a list gives past its ends and comes back, as AppKit's and UIKit's scroll views do, and VRChat's own menus (Enzo, on a Mac: "the
//! apple like scroll stretch / bounce, to make it feel more natural to mac users. Also note that vrchat also have that effect").
//!
//! Pulled past an end, a list follows less and less: Apple's rubber band, (1 - 1 / (x c / d + 1)) d for a pull x in a view d long, with
//! c 0.55 ([`band`]). Let go there, or carried into an end by a throw or macOS's momentum, a critically damped spring brings it back to its
//! end ([`spring`]): past it in proportion to its speed, then home in about half a second, never beyond its end the other way. A trackpad's
//! scroll ([`Trackpad`]) goes with the fingers and macOS's momentum one to one within the ends; the spring takes over from the momentum as
//! it reaches an end, and what is left of that momentum is ignored.
//!
//! What a real trackpad says, and when (Enzo, on 0.3.13-dev.10, with his own hands: "it stays stuck at the top of the stretch"): the fingers laid (MayBegin,
//! nothing in it), moving (Began, Changed), lifted (Ended, nothing in it; Cancelled if they never moved), then macOS's momentum only if they left with speed
//! (Began a few milliseconds after their Ended, Changed, Ended), cut short with no end of it said when fingers are laid again. Lifted held still, **nothing more
//! comes at all**: the spring then runs on the loop's own frames. An event may also never reach the list (it went to whatever window was under the pointer, or
//! came while the mouse was not ours): a list that hears nothing more of what holds it for [`FINGERS_LOST`] is let go, past its end too.

use std::time::{Duration, Instant};

/// Apple's rubber band's constant: of a pull as long as the view, a little over a third shows.
pub const FOLLOWS: f32 = 0.55;
/// The spring that brings a list back to its end, critically damped, in radians a second: out by 100 units at rest, it is within a third of a unit of
/// its end 0.46 s later; carried into its end at 2000 units a second, it goes 41 past it and is back within 0.55 s of reaching it.
pub const RETURN: f32 = 18.0;
/// The fastest a list runs past its end, in its units a second: it goes no further past than this / (RETURN e), 61 units.
pub const PAST_SPEED: f32 = 3000.0;
/// How far from its end, and how slow, a list coming back is at rest there.
pub const REST_WITHIN: f32 = 0.3;
pub const REST_BELOW: f32 = 8.0;

/// Where a list is shown for a place `wanted`, from 0 to `max`, in a view `length` long: within its ends where it is wanted; past them less and
/// less, never as far as the view is long.
pub fn band(wanted: f32, max: f32, length: f32) -> f32 {
    let d = length.max(1.0);
    let past = |x: f32| (1.0 - 1.0 / (x * FOLLOWS / d + 1.0)) * d;
    if wanted < 0.0 {
        -past(-wanted)
    } else if wanted > max {
        max + past(wanted - max)
    } else {
        wanted
    }
}

/// Where a list shown at `shown` was wanted, for [`band`]: the same within its ends, further out past them.
pub fn unband(shown: f32, max: f32, length: f32) -> f32 {
    let d = length.max(1.0);
    let unpast = |b: f32| {
        let b = b.min(d * 0.999);
        b / ((d - b) * FOLLOWS / d)
    };
    if shown < 0.0 {
        -unpast(-shown)
    } else if shown > max {
        max + unpast(shown - max)
    } else {
        shown
    }
}

/// A list at `x` going at `v` (its units a second), past its end `end`, `dt` seconds later: pulled back by a critically damped spring, exactly
/// (no step of time flings it).
pub fn spring(x: f32, v: f32, end: f32, dt: f32) -> (f32, f32) {
    let (y, w) = (x - end, RETURN);
    let c = v + w * y;
    let fade = (-w * dt).exp();
    (end + (y + c * dt) * fade, (c - w * (y + c * dt)) * fade)
}

/// One frame, `dt` long, of a list at `x` going at `v` past an end of its `0..=max`: the spring pulls it home, exactly. Back at its end it rests there; flung back in through
/// it (a spring from rest, or going out, never crosses its end), it is at its end going in at the speed it has, which its own throw takes on from there (as on an iPhone: let
/// go moving inwards, a list does not stop dead at its end). Barely past and barely moving: there. Every list's spring is this one ([`Scroller`]).
pub fn home(x: f32, v: f32, max: f32, dt: f32) -> (f32, f32) {
    let max = max.max(0.0);
    let (end, outside) = if x < 0.0 { (0.0, true) } else { (max, false) };
    if x >= 0.0 && x <= max {
        return (x, v);
    }
    let (mut x, mut v) = spring(x, v, end, dt);
    if (x >= end) == outside || x == end {
        x = end;
        if v.abs() < 30.0 {
            v = 0.0;
        }
    }
    if (x < 0.0 || x > max) && (x - end).abs() < REST_WITHIN && v.abs() < REST_BELOW {
        (x, v) = (end, 0.0);
    }
    (x, v)
}

/// What a trackpad's scroll event is part of, as macOS says it: the fingers on it (laid, moving or still), lifting, macOS's momentum after them,
/// or the end of it all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum Scrolled {
    Fingers,
    Lifted,
    Momentum,
    Over,
}

/// What a trackpad's event did to a list ([`Trackpad::event`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moved {
    /// Nothing (macOS's momentum after the spring took over, or the end of it all).
    Nothing,
    /// It shows here now: where the fingers or the momentum have it.
    To(f32),
    /// It shows here and goes at this speed, its units a second: the spring has it from now on (let go past an end, or carried into one by
    /// the momentum).
    Bounce(f32, f32),
}

/// A trackpad's scroll under way: where the fingers and the momentum have taken the list (past its ends too, what the band shows less of),
/// where that showed it, how fast what shows goes, since when the fingers are off with no momentum yet, and when it was last heard of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pub raw: f32,
    shown: f32,
    speed: f32,
    moved: Option<(Instant, f32)>,
    lifted: Option<Instant>,
    momentum: bool,
    last: Instant,
}

/// A list's trackpad: the scroll under way, and whether what is left of macOS's momentum is nothing now (the spring has the list).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trackpad {
    pub glide: Option<Glide>,
    bounced: bool,
}

/// How long after the fingers lift macOS's momentum may take to begin; how long momentum, or fingers at rest on the trackpad, may say nothing
/// before the scroll is taken to be over (an end that never came: it went to another window, or was read while the mouse was not ours). Fingers held
/// still past an end for longer than this find it springing home under them, and their next movement takes it on from where it shows: a list never rests
/// stretched for longer once nothing is heard of what holds it (Enzo, on 0.3.13-dev.10: "it stays stuck at the top of the stretch"; 1.5 s there).
const MOMENTUM_COMES: Duration = Duration::from_millis(60);
const MOMENTUM_LOST: Duration = Duration::from_millis(400);
pub const FINGERS_LOST: Duration = Duration::from_millis(400);
/// How long a speed is measured over: the last moments of it, as what counts is how it left the fingers.
const SPEED_OVER: f32 = 0.03;

impl Glide {
    fn measure(&mut self, to: f32, now: Instant) {
        match self.moved {
            Some((at, was)) => {
                let dt = now.duration_since(at).as_secs_f32();
                if dt > 0.001 {
                    self.speed += ((to - was) / dt - self.speed) * (dt / SPEED_OVER).min(1.0);
                    self.moved = Some((now, to));
                }
            }
            None => self.moved = Some((now, to)),
        }
    }
}

impl Trackpad {
    /// One event of a trackpad's: the list by `by` of its units (towards its end positive), as `how` says, shown at `shown` now, from 0 to
    /// `max`, in a view `length` long. `elastic`: past its ends it gives and comes back (else it stops at them: Reduce motion).
    pub fn event(&mut self, shown: f32, by: f32, how: Scrolled, max: f32, length: f32, elastic: bool, now: Instant) -> Moved {
        match how {
            Scrolled::Over => {
                *self = Trackpad::default();
                return Moved::Nothing;
            }
            Scrolled::Momentum if self.bounced => return Moved::Nothing,
            Scrolled::Fingers => self.bounced = false,
            _ => {}
        }
        // Moved by another hand since (the button, the wheel, the spring): on from where it shows, never back to where the fingers had it before.
        if self.glide.is_some_and(|g| (g.shown - shown).abs() > 0.01) {
            self.glide = None;
        }
        // Fingers lifting from no scroll of ours (it is over already: let go past an end, nothing more was heard of it, or another hand took the list; or a thumb
        // that rested on a MacBook's trackpad through a drag of its button): nothing, above all no throw stopped and nothing taken back to where they were laid.
        if how == Scrolled::Lifted && by == 0.0 && self.glide.is_none() {
            return Moved::Nothing;
        }
        // (laid on a list that moves, it stops where it shows: past its end too)
        let from = if elastic { unband(shown, max, length) } else { shown.clamp(0.0, max) };
        let glide = self.glide.get_or_insert(Glide { raw: from, shown, speed: 0.0, moved: None, lifted: None, momentum: false, last: now });
        glide.last = now;
        glide.momentum = how == Scrolled::Momentum;
        glide.lifted = (how == Scrolled::Lifted).then_some(glide.lifted.unwrap_or(now));
        // (macOS's momentum knows nothing of the list's end; nor the fingers of how far past it nothing more shows)
        let far = 2.0 * length.max(1.0);
        glide.raw = if elastic { (glide.raw + by).clamp(-far, max + far) } else { (glide.raw + by).clamp(0.0, max) };
        let to = if elastic { band(glide.raw, max, length) } else { glide.raw };
        // (the momentum's speed up to its end, where it went one to one; the fingers' as what shows went)
        let inside = glide.speed;
        glide.measure(to, now);
        glide.shown = to;
        let past = glide.raw < 0.0 || glide.raw > max;
        // Carried into its end by the momentum, or let go past it: the spring has it, at the speed it had, and the rest of the momentum is
        // nothing.
        if elastic && past && matches!(how, Scrolled::Momentum | Scrolled::Lifted) {
            let speed = if how == Scrolled::Momentum { inside } else { glide.speed }.clamp(-PAST_SPEED, PAST_SPEED);
            *self = Trackpad { glide: None, bounced: true };
            return Moved::Bounce(to, speed);
        }
        Moved::To(to)
    }

    /// Ends the scroll under way when it is over by what was heard: the fingers left with no momentum after them, or nothing more came of it
    /// ([`FINGERS_LOST`]). Whether one ended.
    pub fn expire(&mut self, now: Instant) -> bool {
        let over = self.glide.is_some_and(|g| {
            let quiet = now.saturating_duration_since(g.last);
            g.lifted.is_some_and(|t| now.saturating_duration_since(t) >= MOMENTUM_COMES) || quiet >= if g.momentum { MOMENTUM_LOST } else { FINGERS_LOST }
        });
        if over {
            self.glide = None;
        }
        over
    }

    /// The fingers or the momentum have the list now.
    pub fn holds(&self) -> bool {
        self.glide.is_some()
    }

    /// Another hand took the list (the button pressed on it): the scroll under way is nothing now, and so is what is left of macOS's momentum, until the fingers
    /// come back.
    pub fn taken(&mut self) {
        *self = Trackpad { glide: None, bounced: true };
    }
}

/// What moved a list in one scroll of it ([`Trace`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Trackpad,
    Drag,
}

/// What keeps a list from coming home by itself, for [`Trace::frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Nothing,
    Button,
    Trackpad,
    Picture,
}

/// How long a list may be away from its rest after the last thing heard of its scroll before its line says so (it should never be: a list comes home in well under a
/// second).
const NOT_HOME: Duration = Duration::from_secs(3);

/// A numbers-only account of one scroll of a list, for `vr-test.log`, so that what a real hand did can be read afterwards (nothing of what the list shows, nor whose it
/// is): which of a trackpad's phases were heard, how many events moved nothing, how many ends were read while the mouse was not ours, how far it was asked to go, how far
/// past its end it showed, when and where the spring took it (or the throw: the drag let go), when nothing more was heard of a scroll whose end never came, and when
/// it was home and at rest; or, still away 3 s after the last of it, what held it. Times in seconds from its first event.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    by: Option<By>,
    began: Option<Instant>,
    heard: Option<Instant>,
    /// Fingers, lifted, momentum, over.
    phases: [u32; 4],
    last: Option<Scrolled>,
    nothing: u32,
    unheard: u32,
    asked: f32,
    furthest: f32,
    let_go: Option<(f32, f32, f32)>,
    lost: Option<f32>,
    /// Which list it was, and how many times the last guard let it go home ([`Scroller::frame`]).
    surface: Option<Surface>,
    guarded: u32,
}

impl Trace {
    fn since(&self, now: Instant) -> f32 {
        self.began.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32())
    }

    fn begin(&mut self, by: By, now: Instant) {
        if self.by.is_some_and(|was| was != by) {
            *self = Trace::default();
        }
        self.by = Some(by);
        self.began.get_or_insert(now);
        self.heard = Some(now);
    }

    /// A trackpad's event, `by` its units towards the list's end, as `how` says.
    pub fn heard(&mut self, how: Scrolled, by: f32, now: Instant) {
        self.begin(By::Trackpad, now);
        self.phases[how as usize] += 1;
        self.last = Some(how);
        self.asked += by;
    }

    /// The trackpad's event moved nothing (the momentum after the spring took the list, fingers lifting from no scroll of ours).
    pub fn nothing(&mut self) {
        self.nothing += 1;
    }

    /// A trackpad's end read in a turn the mouse was not ours (handed on all the same, with nothing in it).
    pub fn unheard(&mut self) {
        self.unheard += 1;
    }

    /// The button pressed on the list, and the list where the pointer has it since.
    pub fn dragged(&mut self, by: f32, now: Instant) {
        self.begin(By::Drag, now);
        self.asked += by;
    }

    /// The spring (or the throw) has the list from now: `past` its end by so much, at `speed`.
    pub fn let_go(&mut self, past: f32, speed: f32, now: Instant) {
        if self.by.is_some() {
            self.let_go = Some((self.since(now), past, speed));
            self.heard = Some(now);
        }
    }

    /// The scroll under way was ended by nothing more heard of it (its end never came), past its end by `past`.
    pub fn expired(&mut self, past: f32, now: Instant) {
        if self.by == Some(By::Trackpad) && !matches!(self.last, Some(Scrolled::Lifted | Scrolled::Over)) {
            self.lost = Some(self.since(now));
            if past != 0.0 && self.let_go.is_none() {
                self.let_go = Some((self.since(now), past, 0.0));
            }
        }
    }

    /// The list shows `past` its end now; `rests`: nothing has it and it is at rest within its ends; `holder`: what keeps it from coming home by itself. At rest after
    /// a scroll, its line; still away long after the last of it, its line too, with what held it.
    pub fn frame(&mut self, past: f32, rests: bool, holder: Holder, now: Instant) -> Option<String> {
        let heard = self.heard?;
        if past.abs() > self.furthest.abs() {
            self.furthest = past;
        }
        let stuck = !rests && now.saturating_duration_since(heard) >= NOT_HOME;
        if !rests && !stuck {
            return None;
        }
        let [fingers, lifted, momentum, over] = self.phases;
        let let_go = self.let_go.map_or_else(|| "-".to_string(), |(at, past, speed)| format!("{at:.2} s {past:.1} past at {speed:.0}/s")); // i18n: not shown (the scroll trace, a log's line)
        let lost = self.lost.map_or_else(|| "-".to_string(), |at| format!("{at:.2} s")); // i18n: not shown (the scroll trace, a log's line)
        let by = if self.by == Some(By::Drag) { "drag" } else { "trackpad" }; // i18n: not shown (the scroll trace, a log's line)
        let on = self.surface.map_or_else(|| "a list".to_string(), |s| format!("{s:?}")); // i18n: not shown (the scroll trace, a log's line)
        let home = if stuck { format!("NOT home {:.2} s after the last of it, {past:.1} past, held by {holder:?}", now.saturating_duration_since(heard).as_secs_f32()) } else { format!("home {:.2} s", self.since(now)) }; // i18n: not shown (the scroll trace, a log's line)
        let line = format!(
            "scroll: {by} on {on}, fingers {fingers} lifted {lifted} momentum {momentum} over {over}, moved nothing {}, ends read while the mouse was not ours {}, asked {:.1} units, furthest past {:.1}, let go {let_go}, end never heard {lost}, let home by the last guard {}, {home}", // i18n: not shown (the scroll trace, a log's line)
            self.nothing, self.unheard, self.asked, self.furthest, self.guarded
        ); // i18n: not shown (a log's line)
        *self = Trace { surface: self.surface, ..Trace::default() };
        Some(line)
    }
}

/// The lists a trackpad scrolls, and what else a scroll may move, by fixed names alone (`vr-test.log` says which took a gesture, and nothing of what it shows): the sheets'
/// lists by their sheet, Worlds' own list, and the zoom of a capture turning on Worlds' side panel or of a picture shown large.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Worlds,
    Pictures,
    Instances,
    Results,
    VideoHistory,
    AvatarGun,
    PublicAvatars,
    Talk,
    /// A world's capture turning on Worlds' side panel: zoomed.
    WorldView,
    /// A picture shown large (a 3D one turning): zoomed.
    Picture,
}

/// Why a scroll event that reached the overlay moved nothing of ours.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// No game window of VRChat's found or shown this turn.
    NoGame,
    /// No menu of ours up.
    NoMenu,
    /// The mouse was the game's this turn (only a gesture's end is handed on then).
    MouseNotOurs,
    /// The mouse's movement points round VRChat's wheel.
    AroundTheWheel,
    /// No page of ours is open.
    NoPage,
    /// The page open has no list (All tools, Settings, a page of N4N0's menu...).
    PageDoesNotScroll,
    /// A picture is shown large with nothing to zoom.
    PictureShown,
    /// The button holds the list (a drag): fingers resting on the trackpad meanwhile are nothing.
    ButtonHolds,
}

/// What became of a scroll event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    By(Surface),
    Dropped(Dropped),
}

/// Where a list's ends are and how it gives past them: from 0 to `max`, in a view `length` long; `elastic`, past its ends it gives (else Reduce motion: it stops there).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub max: f32,
    pub length: f32,
    pub elastic: bool,
}

/// How long a list may show past an end with no button on it and no scroll event heard before it goes home whatever else says it is held ([`Scroller::frame`]).
pub const LAST_GUARD: Duration = Duration::from_millis(400);

/// What a trackpad does to one list, the same for every list that scrolls (Enzo, on 0.3.13-dev.13: "still the same issue of the scroll getting stuck at the stretch
/// position": Worlds' list had a trackpad of its own whose spring moved only when its page was painted for another reason, and nothing of it was traced). It holds the
/// trackpad's scroll under way, when the list last heard of any scroll, and its trace; the list itself (where it is, how fast it goes) stays its own, as do its wheel,
/// drag and headset's throw. A list hands it each trackpad event ([`Scroller::event`]) and asks it at each of the loop's turns, whatever is painted ([`Scroller::frame`]),
/// whether nothing holds it: then, past an end, its spring is [`home`].
#[derive(Clone, Debug, Default)]
pub struct Scroller {
    pad: Trackpad,
    trace: Trace,
    heard: Option<Instant>,
}

impl Scroller {
    /// The list it is, for its trace (another sheet's list: anew).
    pub fn on(&mut self, surface: Surface) {
        if self.trace.surface != Some(surface) {
            *self = Scroller { trace: Trace { surface: Some(surface), ..Trace::default() }, ..Scroller::default() };
        }
    }

    /// A trackpad's event, `by` of the list's units towards its end, as `how` says, the list shown at `shown`; `button`: the button holds the list (a drag), and the
    /// fingers then hold nothing, stop nothing and take nothing back (a thumb resting on a MacBook's trackpad while its button is pressed says MayBegin, and Cancelled when
    /// it lifts). What the list does now.
    pub fn event(&mut self, shown: f32, by: f32, how: Scrolled, span: Span, button: bool, now: Instant) -> Moved {
        self.heard = Some(now);
        if button {
            self.pad.taken();
            return Moved::Nothing;
        }
        self.trace.heard(how, by, now);
        let moved = self.pad.event(shown, by, how, span.max, span.length, span.elastic, now);
        match moved {
            Moved::Nothing => self.trace.nothing(),
            Moved::Bounce(to, speed) => self.trace.let_go(to - to.clamp(0.0, span.max.max(0.0)), speed, now),
            Moved::To(_) => {}
        }
        moved
    }

    /// The event before [`Scroller::event`] was a gesture's end read in a turn the mouse was not ours.
    pub fn ended_away(&mut self) {
        self.trace.unheard();
    }

    /// The button pressed on the list: the trackpad's scroll under way is over, and so is what is left of macOS's momentum.
    pub fn taken(&mut self) {
        self.pad.taken();
    }

    /// The button's drag moved the list by `by`.
    pub fn dragged(&mut self, by: f32, now: Instant) {
        self.trace.dragged(by, now);
    }

    /// Let go by the button: past its end by `past`, thrown at `speed`.
    pub fn thrown(&mut self, past: f32, speed: f32, now: Instant) {
        self.trace.let_go(past, speed, now);
    }

    /// The fingers or macOS's momentum have the list now.
    pub fn holds(&self) -> bool {
        self.pad.holds()
    }

    /// Nothing of a trackpad's scroll goes on (another page, the list put elsewhere).
    pub fn forget(&mut self) {
        self.pad = Trackpad::default();
    }

    /// One turn of the loop, whatever is painted, the list shown at `shown` going at `speed` by itself; `holder`: what else holds it (the button, a picture over it).
    /// The trackpad's scroll ends when its end was heard or nothing more came of it; and, the last guard, a list that shows past an end with no button on it and no
    /// scroll event heard for [`LAST_GUARD`] is let go whatever the trackpad's state says. Whether nothing holds it now (past an end, its spring then brings it [`home`]),
    /// and the trace's line when there is one to write.
    pub fn frame(&mut self, shown: f32, speed: f32, span: Span, holder: Holder, now: Instant) -> (bool, Option<String>) {
        let past = shown - shown.clamp(0.0, span.max.max(0.0));
        if self.pad.expire(now) {
            self.trace.expired(past, now);
        }
        let quiet = self.heard.is_none_or(|t| now.saturating_duration_since(t) >= LAST_GUARD);
        if past != 0.0 && holder != Holder::Button && quiet && self.pad.holds() {
            self.pad.taken();
            self.trace.guarded += 1;
        }
        let holder = match holder {
            Holder::Nothing if self.pad.holds() => Holder::Trackpad,
            other => other,
        };
        let rests = holder == Holder::Nothing && speed == 0.0 && past == 0.0;
        (holder == Holder::Nothing, self.trace.frame(past, rests, holder, now))
    }

    /// Stretched past its start by fingers that hold it still and are heard of no more, as a test forces it: the trackpad still says it holds the list as if it had
    /// just heard of it, and only the last guard can let it go.
    #[cfg(test)]
    pub fn held_unheard_for_test(&mut self, shown: f32, now: Instant) {
        let _ = self.event(shown, 0.0, Scrolled::Fingers, Span { max: 0.0, length: 500.0, elastic: true }, false, now);
        if let Some(glide) = self.pad.glide.as_mut() {
            glide.last = now + Duration::from_secs(3600);
        }
    }
}

/// A precise scroll event as macOS gave it, to count each kind that reaches the overlay ([`Intake`]): its phase and momentum phase (NSEventPhase's bits), whether it
/// moved nothing, CoreGraphics' continuous flag, its scroll count (the legacy count of a gesture's accelerated flicks), its momentum option phase (CoreGraphics' field
/// 173, undocumented), and whether the window under the pointer was one of ours (macOS sends a gesture's events to the view under the pointer as it began, whatever lies
/// under it later: `None` when it did not say).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Raw {
    pub phase: u32,
    pub momentum: u32,
    pub empty: bool,
    pub continuous: bool,
    pub count: i64,
    pub option: i64,
    pub over_ours: Option<bool>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Raw {
    /// What a trackpad's event is part of, from its two phases alone, for any combination of them (an event with neither is fingers whose end may never be said:
    /// the scroll is then over when nothing more comes of it).
    pub fn scrolled(&self) -> Scrolled {
        const ENDED: u32 = 8 | 16;
        if self.momentum != 0 {
            if self.momentum & ENDED != 0 { Scrolled::Over } else { Scrolled::Momentum }
        } else if self.phase & ENDED != 0 {
            Scrolled::Lifted
        } else {
            Scrolled::Fingers
        }
    }
}

/// NSEventPhase's bits by name, as `vr-test.log` writes a combination: "-" for none.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn phase_name(bits: u32) -> String {
    const NAMES: [(u32, &str); 6] = [(1, "Began"), (2, "Stationary"), (4, "Changed"), (8, "Ended"), (16, "Cancelled"), (32, "MayBegin")]; // i18n: not shown (NSEventPhase's names, in the log)
    let mut named: Vec<String> = NAMES.iter().filter(|(b, _)| bits & b != 0).map(|(_, n)| n.to_string()).collect();
    let rest = bits & !63;
    if rest != 0 {
        named.push(format!("0x{rest:x}")); // i18n: not shown (the scroll trace, a log's line)
    }
    if named.is_empty() { "-".into() } else { named.join("+") }
}

/// How long nothing comes before a gesture's account is written.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const INTAKE_QUIET: Duration = Duration::from_millis(600);

/// Every scroll event that reaches the overlay's process, counted, and what became of it, one line a gesture in `vr-test.log` once nothing more came of it for a moment:
/// so that a session with scrolling and no line of any list cannot happen again (Enzo's dev.13 session), and what a real trackpad gives is read as it came (each
/// combination of its phases, events that moved nothing, the continuous flag, the scroll count), not as the lab posts it. Numbers and fixed names only.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, Default)]
pub struct Intake {
    first: Option<Instant>,
    last: Option<Instant>,
    events: u32,
    wheel: u32,
    combos: Vec<((u32, u32), u32)>,
    last_combo: Option<(u32, u32)>,
    empty: u32,
    continuous: u32,
    count_most: i64,
    options: Vec<(i64, u32)>,
    over: [u32; 3],
    took: Vec<(Took, u32)>,
    away: u32,
    pending: u32,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Intake {
    /// A precise scroll event reached the process.
    pub fn arrived(&mut self, raw: Raw, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
        self.events += 1;
        self.pending += 1;
        let combo = (raw.phase, raw.momentum);
        match self.combos.iter_mut().find(|(c, _)| *c == combo) {
            Some((_, n)) => *n += 1,
            None => self.combos.push((combo, 1)),
        }
        self.last_combo = Some(combo);
        self.empty += u32::from(raw.empty);
        self.continuous += u32::from(raw.continuous);
        self.count_most = self.count_most.max(raw.count);
        match self.options.iter_mut().find(|(o, _)| *o == raw.option) {
            Some((_, n)) => *n += 1,
            None => self.options.push((raw.option, 1)),
        }
        self.over[match raw.over_ours {
            Some(true) => 0,
            Some(false) => 1,
            None => 2,
        }] += 1;
    }

    /// A mouse's wheel's event (lines, not points) reached it.
    pub fn wheel(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
        self.wheel += 1;
    }

    /// What became of the oldest event not yet told of; `away`: it was a gesture's end read in a turn the mouse was not ours, handed on.
    pub fn took(&mut self, took: Took, away: bool) {
        self.pending = self.pending.saturating_sub(1);
        self.away += u32::from(away);
        match self.took.iter_mut().find(|(t, _)| *t == took) {
            Some((_, n)) => *n += 1,
            None => self.took.push((took, 1)),
        }
    }

    /// The turn ended with events nothing was told of: why.
    pub fn unclaimed(&mut self, why: Dropped) {
        for _ in 0..self.pending {
            self.took(Took::Dropped(why), false);
        }
    }

    /// Once nothing more came for a moment, the account of the gesture.
    pub fn line(&mut self, now: Instant) -> Option<String> {
        let last = self.last?;
        if now.saturating_duration_since(last) < INTAKE_QUIET || self.pending > 0 {
            return None;
        }
        let combos = self.combos.iter().map(|((p, m), n)| format!("{}/{} {n}", phase_name(*p), phase_name(*m))).collect::<Vec<_>>().join(", "); // i18n: not shown (the scroll trace, a log's line)
        let took = self
            .took
            .iter()
            .map(|(t, n)| match t {
                Took::By(s) => format!("{s:?} {n}"), // i18n: not shown (the scroll trace, a log's line)
                Took::Dropped(why) => format!("dropped ({why:?}) {n}"), // i18n: not shown (the scroll trace, a log's line)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let span = self.first.map_or(0.0, |f| last.saturating_duration_since(f).as_secs_f32());
        let last_combo = self.last_combo.map_or_else(|| "-".to_string(), |(p, m)| format!("{}/{}", phase_name(p), phase_name(m))); // i18n: not shown (the scroll trace, a log's line)
        let options = self.options.iter().map(|(o, n)| format!("{o} {n}")).collect::<Vec<_>>().join(", "); // i18n: not shown (the scroll trace, a log's line)
        let [ours, other, unsaid] = self.over;
        let line = format!(
            "scroll in: {} precise events over {span:.2} s (phase/momentum: {}), nothing in {}, continuous {} of them, scroll count up to {}, momentum option phase {}, the pointer over ours {ours} another window {other} not said {unsaid}, the last {last_combo}; wheel lines {}; went to: {}; ends handed on from turns the mouse was not ours {}", // i18n: not shown (the scroll trace, a log's line)
            self.events,
            if combos.is_empty() { "-".into() } else { combos },
            self.empty,
            self.continuous,
            self.count_most,
            if options.is_empty() { "-".into() } else { options },
            self.wheel,
            if took.is_empty() { "-".into() } else { took },
            self.away
        ); // i18n: not shown (a log's line)
        *self = Intake::default();
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apple's own curve, within the ends one to one, and never as far as the view.
    #[test]
    fn a_pull_past_an_end_shows_as_apple_s_rubber_band_says() {
        assert_eq!(band(300.0, 1000.0, 500.0), 300.0);
        let want = (1.0 - 1.0 / (100.0 * 0.55 / 500.0 + 1.0)) * 500.0;
        assert!((band(-100.0, 1000.0, 500.0) + want).abs() < 1e-3 && (band(1100.0, 1000.0, 500.0) - 1000.0 - want).abs() < 1e-3);
        assert!(band(-1e6, 1000.0, 500.0) > -500.0);
        for x in [-900.0, -120.0, -3.0, 0.0, 400.0, 1000.0, 1007.0, 1600.0] {
            assert!((unband(band(x, 1000.0, 500.0), 1000.0, 500.0) - x).abs() < 0.05, "{x}");
        }
        // A list shorter than its view gives too.
        assert!(band(-40.0, 0.0, 500.0) < 0.0 && band(40.0, 0.0, 500.0) > 0.0);
    }

    /// Let go past its end it comes home in about half a second and never beyond; carried into it, it goes past in proportion to its speed.
    #[test]
    fn the_spring_brings_it_home_without_going_beyond() {
        let run = |mut x: f32, mut v: f32| {
            let (mut t, mut furthest, mut crossed) = (0.0f32, x, false);
            while !(x.abs() < REST_WITHIN && v.abs() < REST_BELOW) {
                (x, v) = spring(x, v, 0.0, 1.0 / 120.0);
                t += 1.0 / 120.0;
                furthest = furthest.max(x);
                crossed |= x < 0.0;
                assert!(t < 2.0);
            }
            (t, furthest, crossed)
        };
        for out in [40.0, 100.0, 200.0] {
            let (t, _, crossed) = run(out, 0.0);
            assert!(!crossed && (0.35..0.55).contains(&t), "{out}: {t}");
        }
        let (slow, fast) = (run(0.0, 1000.0).1, run(0.0, 2000.0).1);
        assert!((fast / slow - 2.0).abs() < 0.01 && (fast - 2000.0 / (RETURN * std::f32::consts::E)).abs() < 0.5, "{slow} {fast}");
        // A long frame is the same as many short ones.
        let (mut a, mut b) = ((150.0, -300.0), spring(150.0, -300.0, 0.0, 0.25));
        for _ in 0..25 {
            a = spring(a.0, a.1, 0.0, 0.01);
        }
        assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-2);
        b = spring(-5.0, 0.0, -5.0, 0.1);
        assert_eq!(b, (-5.0, 0.0), "at its end at rest, it stays");
    }

    /// The list moved by another hand (a drag, the wheel, a spring) while a trackpad's scroll was under way: its next event goes on from where the list shows, not from where
    /// the fingers had it before (a thumb resting on a MacBook's trackpad through a drag of its button, then lifted, took the list back to before the drag).
    #[test]
    fn a_trackpad_goes_on_from_where_the_list_shows() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(500.0, 10.0, Scrolled::Fingers, 1000.0, 500.0, true, at(0)), Moved::To(510.0));
        assert_eq!(pad.event(200.0, 10.0, Scrolled::Fingers, 1000.0, 500.0, true, at(8)), Moved::To(210.0));
        // Lifted, nothing in it, after the list was taken past its start by another hand: nothing of the fingers holds it, nothing takes it back, and the spring has it.
        assert_eq!(pad.event(-30.0, 0.0, Scrolled::Lifted, 1000.0, 500.0, true, at(16)), Moved::Nothing);
        assert!(!pad.holds());
        // A thumb that rested through a drag of the button, lifted: nothing, the throw goes on.
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(300.0, 0.0, Scrolled::Fingers, 1000.0, 500.0, true, at(0)), Moved::To(300.0));
        pad.taken();
        assert_eq!(pad.event(420.0, 0.0, Scrolled::Lifted, 1000.0, 500.0, true, at(300)), Moved::Nothing);
    }

    /// What `vr-test.log` is told of a scroll: numbers only, at rest; and of a list still away long after the last of it, what held it.
    #[test]
    fn each_scroll_is_told_in_numbers() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut trace = Trace::default();
        assert_eq!(trace.frame(0.0, true, Holder::Nothing, at(0)), None, "nothing to tell");
        trace.heard(Scrolled::Fingers, -12.0, at(0));
        trace.heard(Scrolled::Fingers, -30.0, at(8));
        trace.heard(Scrolled::Lifted, 0.0, at(16));
        trace.let_go(-40.0, -300.0, at(16));
        trace.nothing();
        assert_eq!(trace.frame(-40.0, false, Holder::Nothing, at(100)), None, "still coming home");
        let line = trace.frame(0.0, true, Holder::Nothing, at(470)).expect("at rest");
        assert!(line.contains("fingers 2 lifted 1 momentum 0 over 0") && line.contains("asked -42.0") && line.contains("furthest past -40.0") && line.contains("let go 0.02 s -40.0 past at -300/s") && line.contains("home 0.47 s"), "{line}");
        assert_eq!(trace.frame(0.0, true, Holder::Nothing, at(500)), None, "told once");
        // Held stretched by the button long after the last of it: said, with what held it.
        trace.dragged(-25.0, at(1000));
        assert_eq!(trace.frame(-25.0, false, Holder::Button, at(2000)), None);
        let line = trace.frame(-25.0, false, Holder::Button, at(4100)).expect("not home");
        assert!(line.starts_with("scroll: drag") && line.contains("NOT home 3.10 s after the last of it, -25.0 past, held by Button"), "{line}");
    }

    /// The trackpad: one to one within the ends; past them the band; let go there, or carried into an end by the momentum, the spring with
    /// the speed it had, and the momentum after that is nothing until the fingers come back.
    #[test]
    fn a_trackpad_hands_its_list_to_the_spring_at_an_end() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(500.0, 10.0, Scrolled::Fingers, 1000.0, 500.0, true, at(0)), Moved::To(510.0));
        assert_eq!(pad.event(510.0, 10.0, Scrolled::Lifted, 1000.0, 500.0, true, at(8)), Moved::To(520.0));
        // Momentum at 1200 units a second into the end.
        let mut shown = 520.0;
        let mut bounced = None;
        for i in 0..80 {
            match pad.event(shown, 10.0, Scrolled::Momentum, 1000.0, 500.0, true, at(16 + i * 8)) {
                Moved::To(to) => shown = to,
                Moved::Bounce(to, speed) => {
                    bounced = Some((to, speed));
                    break;
                }
                Moved::Nothing => panic!("not yet"),
            }
        }
        let (to, speed) = bounced.expect("the end was reached");
        assert!(to > 1000.0 && to < 1010.0 && (speed - 1250.0).abs() < 100.0, "{to} {speed}");
        assert!(!pad.holds());
        assert_eq!(pad.event(to, 10.0, Scrolled::Momentum, 1000.0, 500.0, true, at(1000)), Moved::Nothing, "the rest of the momentum is nothing");
        // Fingers again: it stops where it shows, and goes with them.
        assert_eq!(pad.event(1020.0, 0.0, Scrolled::Fingers, 1000.0, 500.0, true, at(1100)), Moved::To(1020.0));
        // Pulled past the start and let go: the spring, with the band's own speed.
        let mut pad = Trackpad::default();
        let mut shown = 0.0;
        for i in 0..10 {
            if let Moved::To(to) = pad.event(shown, -20.0, Scrolled::Fingers, 1000.0, 500.0, true, at(i * 8)) {
                shown = to;
            }
        }
        assert!(shown < -100.0 * 0.5 && shown > -200.0, "{shown}");
        assert!(matches!(pad.event(shown, -20.0, Scrolled::Lifted, 1000.0, 500.0, true, at(80)), Moved::Bounce(_, v) if v < -500.0 && v > -2500.0));
        // With Reduce motion: at its end it stops, no give.
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(0.0, -50.0, Scrolled::Fingers, 1000.0, 500.0, false, at(0)), Moved::To(0.0));
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(1000.0, 50.0, Scrolled::Momentum, 1000.0, 500.0, false, at(8)), Moved::To(1000.0));
        // Over, or nothing heard for long enough: over.
        let mut pad = Trackpad::default();
        pad.event(10.0, 1.0, Scrolled::Fingers, 1000.0, 500.0, true, at(0));
        // (Enzo, on 0.3.13-dev.10: "it stays stuck at the top of the stretch": an end never heard held a list 1.5 s)
        assert!(!pad.expire(at(300)) && pad.expire(at(400)));
        // Past an end too.
        let mut pad = Trackpad::default();
        assert!(matches!(pad.event(0.0, -80.0, Scrolled::Fingers, 1000.0, 500.0, true, at(0)), Moved::To(to) if to < -10.0));
        assert!(!pad.expire(at(300)) && pad.expire(at(400)) && !pad.holds());
        pad.event(10.0, 1.0, Scrolled::Lifted, 1000.0, 500.0, true, at(0));
        assert!(pad.expire(at(70)), "lifted, no momentum came");
    }

    /// Every combination of a trackpad's two phases that macOS may give (each alone, none, both, several bits at once): what it is part of. The lab posts only a few of
    /// them; a real trackpad, a Magic Mouse or a smooth-scrolling mouse may give any.
    #[test]
    fn every_combination_of_the_two_phases_is_something() {
        const BITS: [u32; 7] = [0, 1, 2, 4, 8, 16, 32];
        for phase in BITS.into_iter().chain([1 | 4, 8 | 16, 32 | 1]) {
            for momentum in BITS.into_iter().chain([2 | 8]) {
                let raw = Raw { phase, momentum, ..Raw::default() };
                let want = match (phase, momentum) {
                    (_, m) if m & (8 | 16) != 0 => Scrolled::Over,
                    (_, m) if m != 0 => Scrolled::Momentum,
                    (p, _) if p & (8 | 16) != 0 => Scrolled::Lifted,
                    // (laid, moving, still, or neither phase said: the fingers', over when nothing more comes)
                    _ => Scrolled::Fingers,
                };
                assert_eq!(raw.scrolled(), want, "{phase} {momentum}");
            }
        }
    }

    /// Every list's spring: home from either end with no swing, never beyond; flung back in through its end, at its end going in; within its ends, nothing.
    #[test]
    fn every_list_s_spring_is_one() {
        assert_eq!(home(300.0, 50.0, 1000.0, 0.1), (300.0, 50.0));
        for (x, max) in [(-120.0, 1000.0), (1090.0, 1000.0), (40.0, 0.0)] {
            let (mut at, mut v, mut t) = (x, 0.0, 0.0);
            let end = if x < 0.0 { 0.0 } else { max };
            while at != end {
                (at, v) = home(at, v, max, 1.0 / 120.0);
                t += 1.0 / 120.0;
                assert!((at - end).signum() == (x - end).signum() || at == end, "{x}: beyond its end {at}");
                assert!(t < 1.0, "{x}: never home");
            }
            assert!((0.3..0.6).contains(&t) && v == 0.0, "{x}: {t} s {v}");
        }
        let (at, v) = home(-5.0, 3000.0, 1000.0, 0.05);
        assert!(at == 0.0 && v > 30.0, "flung in: {at} {v}");
    }

    /// The last guard: a list shown past an end, with no button on it and no scroll event for 0.4 s, is let go whatever its trackpad says; with the button on it, never;
    /// and within its ends, it is nothing to the guard. Its line says how often it let one go.
    #[test]
    fn the_last_guard_lets_a_stretched_list_go() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let span = Span { max: 1000.0, length: 500.0, elastic: true };
        let mut list = Scroller::default();
        list.on(Surface::Worlds);
        list.held_unheard_for_test(-60.0, at(0));
        assert_eq!(list.frame(-60.0, 0.0, span, Holder::Nothing, at(300)).0, false, "heard of 0.3 s ago: held");
        assert!(list.holds());
        assert_eq!(list.frame(-60.0, 0.0, span, Holder::Button, at(500)).0, false, "the button on it: held");
        assert!(list.holds());
        assert_eq!(list.frame(-60.0, 0.0, span, Holder::Nothing, at(500)).0, true, "nothing on it for 0.4 s: let go");
        assert!(!list.holds());
        let line = list.frame(0.0, 0.0, span, Holder::Nothing, at(1000)).1.expect("home: its line");
        assert!(line.starts_with("scroll: trackpad on Worlds,") && line.contains("let home by the last guard 1,"), "{line}");
        // Within its ends, fingers held still on it hold it however long.
        let mut list = Scroller::default();
        list.held_unheard_for_test(300.0, at(0));
        assert_eq!(list.frame(300.0, 0.0, span, Holder::Nothing, at(5000)).0, false);
        // The button on the list: a trackpad's events are nothing to it, and stop nothing.
        let mut list = Scroller::default();
        assert_eq!(list.event(300.0, 20.0, Scrolled::Fingers, span, true, at(0)), Moved::Nothing);
        assert!(!list.holds());
    }

    /// Every scroll event that reaches the overlay is counted with what became of it, one line a gesture once nothing more came of it: each combination of phases as
    /// macOS gave it, events that moved nothing, the continuous flag, the scroll count, and where they went or why nowhere. Numbers and fixed names only.
    #[test]
    fn every_scroll_event_is_accounted_for() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut intake = Intake::default();
        assert_eq!(intake.line(at(0)), None, "nothing to tell");
        let raw = |phase, momentum, empty| Raw { phase, momentum, empty, continuous: true, count: 1, option: 0, over_ours: Some(true) };
        intake.arrived(raw(32, 0, true), at(0));
        intake.took(Took::By(Surface::Worlds), false);
        for i in 0..5 {
            intake.arrived(raw(if i == 0 { 1 } else { 4 }, 0, false), at(8 + 8 * i));
            intake.took(Took::By(Surface::Worlds), false);
        }
        // Two in a turn the mouse was not ours: one a move, dropped; the end handed on.
        intake.arrived(raw(4, 0, false), at(60));
        intake.arrived(raw(8, 0, true), at(68));
        intake.took(Took::Dropped(Dropped::MouseNotOurs), false);
        intake.took(Took::By(Surface::Worlds), true);
        // One in a turn with no menu up: nothing took it.
        intake.arrived(Raw { phase: 0, momentum: 2, empty: false, continuous: false, count: 3, option: 2, over_ours: Some(false) }, at(80));
        assert_eq!(intake.line(at(100)), None, "the turn is not over");
        intake.unclaimed(Dropped::NoMenu);
        intake.wheel(at(90));
        assert_eq!(intake.line(at(300)), None, "the gesture may go on");
        let line = intake.line(at(700)).expect("its account");
        for part in [
            "scroll in: 9 precise events over 0.09 s",
            "MayBegin/- 1, Began/- 1, Changed/- 5, Ended/- 1, -/Stationary 1",
            "nothing in 2",
            "continuous 8 of them",
            "scroll count up to 3",
            "momentum option phase 0 8, 2 1",
            "the pointer over ours 8 another window 1 not said 0",
            "the last -/Stationary",
            "wheel lines 1",
            "went to: Worlds 7, dropped (MouseNotOurs) 1, dropped (NoMenu) 1",
            "ends handed on from turns the mouse was not ours 1",
        ] {
            assert!(line.contains(part), "{part}: {line}");
        }
        assert_eq!(intake.line(at(2000)), None, "told once");
    }
}

