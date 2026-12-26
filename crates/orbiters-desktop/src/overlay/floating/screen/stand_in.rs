//! The VR sandbox's stand-ins for the computer's screen (batch 1237), in a build the sandbox started and nowhere else. Its emulated controllers
//! press none of our own parts, and the computer it runs on is somebody's: so a hand's laser, trigger, grip and stick come from the test, by
//! the inlet the panels' presses come by ([`ask`]), and the one thing shown, clicked and typed into is the window the test opened for it
//! ([`TITLE`]). Without that window nothing is captured and nothing is pressed.

use super::bar::{Part, Under};
use super::source::{self, Source};
use crate::overlay::floating::input::{HandIn, Targets, PANEL};
use crate::overlay::floating::space;
use orbiters_core::locks::Locked;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The title of the test's window.
pub const TITLE: &str = "Orbiters stand-in screen"; // i18n: not shown (a test's window)

/// What is asked holds this long: a test that stops leaves nothing pressed.
const HOLDS: Duration = Duration::from_millis(600);

/// This build was started by the VR sandbox.
pub fn here() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HERE.get_or_init(crate::steamvr_start::sandbox_test_app)
}

/// `source` may be captured, clicked and typed into here: anything a person chooses, but the test's own window alone in the sandbox.
pub fn allows(source: Source) -> bool {
    !here() || (source != NONE && source == only())
}

/// A window there cannot be.
const NONE: Source = Source::Window(0);

/// The one source of the sandbox: the test's window.
pub fn only() -> Source {
    source::titled(TITLE).map_or(NONE, Source::Window)
}

/// What a hand's laser is to be on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    /// The button on the wrist.
    Button,
    /// The screen, there (0 to 1 from the top left).
    Screen([f32; 2]),
    Bar(Part),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    hand: usize,
    on: On,
    trigger: bool,
    grip: bool,
    stick: [f32; 2],
    at: Instant,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

/// Whoever asks in a test holds this: what is asked is one for the process.
#[cfg(test)]
pub(in crate::overlay) static ONE_TEST: Mutex<()> = Mutex::new(());

/// The hand asked for last and whether it pulls, taken away.
#[cfg(test)]
pub(in crate::overlay) fn take_asked() -> Option<(usize, bool)> {
    ASKED.locked().take().map(|a| (a.hand, a.trigger))
}

/// `screen off`, or `screen <left|right> <button | at u v | a Part's name> [trigger] [grip] [stick x y]`: what that hand does until the next one, or for
/// [`HOLDS`]. False for a word that is not the screen's.
pub fn ask(words: &str) -> bool {
    let Some(rest) = words.strip_prefix("screen ") else { return false };
    let asked = read(rest, Instant::now());
    if asked.is_none() && rest != "off" {
        crate::overlay::vr_log::line(&format!("sandbox press: screen {rest} not understood")); // i18n: not shown (a log's line)
    }
    *ASKED.locked() = asked;
    true
}

fn read(words: &str, now: Instant) -> Option<Asked> {
    let mut words = words.split_whitespace().peekable();
    let hand = match words.next()? {
        "left" => 0,
        "right" => 1,
        _ => return None,
    };
    let number = |w: Option<&str>| w?.parse::<f32>().ok().filter(|x| x.is_finite());
    let on = match words.next()? {
        "button" => On::Button,
        "at" => On::Screen([number(words.next())?, number(words.next())?]),
        name => {
            let more = (0..super::keys::count()).map(Part::Key).chain((0..source::MOST).map(Part::Choice));
            On::Bar(Part::ROW.into_iter().map(|(p, _)| p).chain(more).find(|p| format!("{p:?}") == name)?)
        }
    };
    let mut asked = Asked { hand, on, trigger: false, grip: false, stick: [0.0; 2], at: now };
    while let Some(word) = words.next() {
        match word {
            "trigger" => asked.trigger = true,
            "grip" => asked.grip = true,
            "stick" => asked.stick = [number(words.next())?, number(words.next())?],
            _ => return None,
        }
    }
    Some(asked)
}

fn asked(now: Instant) -> Option<Asked> {
    here().then(|| *ASKED.locked()).flatten().filter(|a| now.duration_since(a.at) < HOLDS)
}

/// The hand asked for points where it was asked to, from where it is, and holds what it was asked to hold. Returns which.
pub fn lend(hands: &mut [Option<HandIn>; 2], targets: &Targets, under: Option<&Under>, now: Instant) -> Option<usize> {
    let asked = asked(now)?;
    let hand = hands[asked.hand].as_mut()?;
    aim(&asked, hand, targets, under).then_some(asked.hand)
}

fn aim(asked: &Asked, hand: &mut HandIn, targets: &Targets, under: Option<&Under>) -> bool {
    let at = match asked.on {
        On::Button => targets.screen_button.map(|(_, q)| q.point(0.0, [0.5; 2])),
        On::Screen(uv) => targets.surfaces[PANEL].map(|s| s.quad.point(targets.bend, uv)),
        On::Bar(part) => targets.bar.zip(under).map(|(q, under)| {
            let (c, [w, h]) = (part.rect().center(), under.px().map(|x| x as f32));
            q.point(0.0, [c.x / w, c.y / h])
        }),
    };
    let from = space::position(&hand.grip);
    // (Its laser goes along its back.)
    let tip = at.and_then(|at| space::facing(from, space::add(from, space::sub(from, at)), [0.0, 1.0, 0.0]));
    // Held, what it was on may be gone from there: it is held all the same.
    hand.tip = tip.unwrap_or(hand.tip);
    (hand.trigger, hand.grab) = (asked.trigger && tip.is_some(), asked.grip);
    true
}

/// The stick of `hand` as the test has it.
pub fn stick(hand: usize, now: Instant) -> Option<[f32; 2]> {
    asked(now).filter(|a| a.hand == hand).map(|a| a.stick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::floating::input::Surface;
    use crate::overlay::floating::space::Quad;

    #[test]
    fn what_is_asked_is_read_whole_or_not_at_all() {
        let now = Instant::now();
        let a = read("right at 0.25 0.5 trigger stick 0 -1", now).unwrap();
        assert_eq!(a, Asked { hand: 1, on: On::Screen([0.25, 0.5]), trigger: true, grip: false, stick: [0.0, -1.0], at: now });
        assert_eq!(read("left Keyboard grip", now).map(|a| (a.hand, a.on, a.grip)), Some((0, On::Bar(Part::Keyboard), true)));
        assert_eq!(read("right Key(20) trigger", now).map(|a| a.on), Some(On::Bar(Part::Key(20))));
        assert_eq!(read("right button", now).map(|a| a.on), Some(On::Button));
        for wrong in ["off", "", "right", "both button", "right at 0.5", "right at x 1", "right Nothing", "right button hold", "right at 0 0 stick 1"] {
            assert_eq!(read(wrong, now), None, "{wrong}");
        }
        let _one = ONE_TEST.locked();
        assert!(!ask("CloseSheet"), "another part's word is left to it");
    }

    #[test]
    fn a_lent_laser_meets_what_it_was_asked_to() {
        let quad = Quad { transform: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.1, 1.4, -1.3]), width: 1.6, height: 0.9 };
        let bar = Quad { transform: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.1, 0.8, -1.3]), width: 0.6, height: 0.3 };
        let mut targets = Targets { bar: Some(bar), bend: 0.1, ..Default::default() };
        targets.surfaces[PANEL] = Some(Surface { quad, carries: PANEL });
        let under = Under::Keys { labels: super::super::keys::plain_labels(), waiting: Default::default() };
        let grip = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.3, 1.1, -0.2]);
        let lent = |words: &str| {
            let mut hand = HandIn { grip, tip: grip, trigger: false, grab: false };
            assert!(aim(&read(words, Instant::now()).unwrap(), &mut hand, &targets, Some(&under)));
            hand
        };
        let hand = lent("right at 0.9 0.2 trigger");
        let (o, d) = space::ray(&hand.tip);
        let uv = quad.bent_hit(0.1, o, d).unwrap().uv;
        assert!((uv[0] - 0.9).abs() < 1e-3 && (uv[1] - 0.2).abs() < 1e-3 && hand.trigger && !hand.grab, "{uv:?}");
        let (o, d) = space::ray(&lent("right Key(20)").tip);
        assert_eq!(Part::at(bar.hit(o, d, 0.0).unwrap().uv, &under), Some(Part::Key(20)));
        assert!(!lent("right button trigger").trigger, "what is not there is not pressed");
    }

    #[test]
    fn outside_the_sandbox_nothing_is_lent_and_everything_may_be_shown() {
        assert!(!here() && allows(Source::Main) && allows(Source::Window(7)));
        let _one = ONE_TEST.locked();
        assert!(ask("screen right button trigger"));
        assert_eq!((stick(1, Instant::now()), lend(&mut [None; 2], &Targets::default(), None, Instant::now())), (None, None));
    }
}
