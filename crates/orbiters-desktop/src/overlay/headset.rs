//! Home in a headset on a Mac while no game runs there: the page SteamVR's dashboard tab shows ([`super::tab`]), in the panel obelisk-cli's lobby puts before the wearer
//! (`orbiters_core::headset_panel`). A process of its own, which the service starts once a headset is there and which ends when it is gone; it holds no window, no graphics
//! device and no port. The room, the hands' beams and the place of the panel are the lobby's.

use super::tab::{self, Tab};
use crate::backend::{Ctl, Remote};
use crate::ipc::{Client, Endpoint, Role};
use crate::state::Snapshot;
use anyhow::Context as _;
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2};
use orbiters_core::headset_panel::{self as panel, Hand, Panel};
use orbiters_core::launcher::{Game, LaunchMode};
use orbiters_core::mac_vr::{Lobby, Stage};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const _: () = assert!(panel::HOME.px[0] == tab::PX[0] && panel::HOME.px[1] == tab::PX[1], "the panel's picture is the page's");
/// The program's argument, and the one with the panel's file.
pub const ARGUMENT: &str = "--headset-panel"; // i18n: not shown (a program's argument)
pub const FILE: &str = "--panel"; // i18n: not shown (a program's argument)

/// A look at the hands while one points at the panel, while none does, and while the game has the headset.
const POINTED: Duration = Duration::from_millis(11);
const IDLE: Duration = Duration::from_millis(33);
const AWAY: Duration = Duration::from_millis(150);
/// At most 45 pictures a second, as SteamVR's tab.
const FRAME: Duration = Duration::from_millis(22);
/// How long the page is kept while the game has the headset.
const EVICT_AFTER: Duration = Duration::from_secs(20);
/// Lines a second at the stick's end, and how far it moves before it counts.
const SCROLL: f32 = 20.0;
const STILL: f32 = 0.15;
/// The corners' radius, in pixels.
const CORNER: f32 = 36.0;

/// The hands on the panel as egui's one pointer: the one that pressed last has it, and while it holds the trigger, it alone.
#[derive(Debug, Default)]
pub struct Hands {
    pointer: usize,
    holds: bool,
    /// Where egui has the pointer; none: off the page.
    at: Option<Pos2>,
}

impl Hands {
    fn to(&mut self, u: f32, v: f32, out: &mut Vec<Event>) -> Pos2 {
        let at = pos2(u * tab::SIZE.x, v * tab::SIZE.y);
        if self.at != Some(at) {
            self.at = Some(at);
            out.push(Event::PointerMoved(at));
        }
        at
    }

    fn gone(&mut self, out: &mut Vec<Event>) {
        if self.at.take().is_some() {
            out.push(Event::PointerGone);
        }
    }

    /// Lets go of what is held and of the page: nothing under the pointer is pressed by it.
    pub fn let_go(&mut self, out: &mut Vec<Event>) {
        if std::mem::take(&mut self.holds) {
            super::let_go(out);
            self.at = None;
        }
        self.gone(out);
    }

    /// What the hands did (`events`, `whole` unless some of it was lost) and where they are now, `past` seconds after the last look. The hand that pressed, for its tick.
    pub fn turn(&mut self, (events, whole): (Vec<panel::Event>, bool), hands: Option<[Hand; 2]>, past: f32, out: &mut Vec<Event>) -> Option<usize> {
        if !whole {
            self.let_go(out);
        }
        let mut pressed = None;
        for e in events {
            let hand = (e.hand as usize).min(1);
            let mine = hand == self.pointer;
            let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            match e.kind {
                panel::DOWN if e.button == panel::TRIGGER && !self.holds => {
                    (self.pointer, self.holds) = (hand, true);
                    let at = self.to(e.u, e.v, out);
                    out.push(button(at, true));
                    pressed = Some(hand);
                }
                panel::UP if e.button == panel::TRIGGER && self.holds && mine => {
                    self.holds = false;
                    let at = self.to(e.u, e.v, out);
                    out.push(button(at, false));
                }
                panel::LEAVE if mine && !self.holds => self.gone(out),
                _ => {}
            }
        }
        // (Being written just now: at the next look.)
        let Some(hands) = hands else { return pressed };
        let on = |hand: usize| hands[hand].active != 0 && hands[hand].on != 0;
        if !self.holds && !on(self.pointer) && on(1 - self.pointer) {
            self.pointer = 1 - self.pointer;
        }
        let hand = hands[self.pointer];
        if on(self.pointer) {
            self.to(hand.u, hand.v, out);
            let past_still = |v: f32| if v.is_finite() && v.abs() > STILL { v.clamp(-1.0, 1.0) } else { 0.0 };
            let delta = vec2(past_still(hand.stick_x), past_still(hand.stick_y)) * SCROLL * past.min(0.1);
            if delta != egui::Vec2::ZERO {
                out.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel });
            }
        } else if !self.holds {
            self.gone(out);
        }
        pressed
    }

    fn pointing(&self) -> bool {
        self.at.is_some() || self.holds
    }
}

/// How much of the panel's pixel is there: its corners are round, as Orbiters' are.
pub fn corner(x: usize, y: usize) -> f32 {
    let into = |at: usize, size: u32| {
        let (at, size) = (at as f32 + 0.5, size as f32);
        CORNER - at.min(size - at)
    };
    let (dx, dy) = (into(x, tab::PX[0]), into(y, tab::PX[1]));
    if dx <= 0.0 || dy <= 0.0 {
        return 1.0;
    }
    (CORNER + 0.5 - (dx.powi(4) + dy.powi(4)).powf(0.25)).clamp(0.0, 1.0)
}

/// Whether the game has the headset, from the moment its start reached it: what happens then is told by the lobby's own words. A start that came to nothing gives it back.
pub(super) fn game_has_it(snap: &Snapshot, headset: u32) -> bool {
    let reached = snap.launcher.vr.run.is_some_and(|run| matches!(run.state, Stage::Connected | Stage::Back | Stage::Lost));
    headset & panel::GAME != 0
        || match snap.launcher.game {
            Game::Running(LaunchMode::Vr) => true,
            Game::Starting(LaunchMode::Vr) => reached,
            _ => false,
        }
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let endpoint = Endpoint::from_args(args).context("--headset-panel needs --service <port> <token>")?; // i18n: not shown (a program's error)
    let file = args.iter().position(|a| a == FILE).and_then(|at| args.get(at + 1)).context("--headset-panel needs --panel <file>")?; // i18n: not shown (a program's error)
    crate::worlds::keep_by_default(super::PICTURES_HOLD);
    let client = Client::connect(&endpoint, Role::Headset)?;
    let backend: Ctl = Arc::new(Remote(client.clone()));
    crate::member::through(backend.clone());
    crate::usage::forward(backend.clone());
    #[cfg(target_os = "macos")]
    super::orbit::desktop_mac::stay_awake();
    let mut drawn = Drawn::open(Path::new(file))?;
    while !client.should_close() && backend.view().launcher.vr.lobby == Some(Lobby::Connected) {
        std::thread::sleep(drawn.turn(&backend));
    }
    Ok(())
}

/// Home on the panel.
struct Drawn {
    panel: Panel,
    tab: Tab,
    surface: Option<tab::Surface>,
    hands: Hands,
    events: Vec<Event>,
    settling: crate::backend::Settling,
    began: Instant,
    looked: Instant,
    shown: Option<Arc<Snapshot>>,
    next: Option<Instant>,
    last: Option<Instant>,
    hidden_since: Option<Instant>,
}

impl Drawn {
    fn open(file: &Path) -> anyhow::Result<Self> {
        let panel = Panel::open(file).context("the headset's panel")?; // i18n: not shown (a program's error)
        let now = Instant::now();
        Ok(Self {
            panel, tab: Tab::default().in_headset(), surface: None, hands: Hands::default(), events: Vec::new(), settling: Default::default(), began: now, looked: now, shown: None,
            next: Some(now), last: None, hidden_since: None,
        })
    }

    /// One look at the hands and the service, and a new picture when something changed; how long until the next.
    fn turn(&mut self, backend: &Ctl) -> Duration {
        let now = Instant::now();
        let past = now.saturating_duration_since(std::mem::replace(&mut self.looked, now)).as_secs_f32();
        let snap = backend.view();
        let notices = backend.take_notices();
        let did = self.panel.events();
        if game_has_it(&snap, self.panel.headset()) {
            self.panel.show(false);
            if self.hidden_since.is_none() {
                self.hidden_since = Some(now);
                self.hands.let_go(&mut self.events);
                self.tab.hidden(backend);
            }
            if let Some(surface) = &self.surface {
                surface.in_front(false);
            }
            if self.surface.is_some() && self.hidden_since.is_some_and(|since| now.duration_since(since) >= EVICT_AFTER) {
                self.surface = None;
                self.events.clear();
                self.tab.evict();
            }
            return AWAY;
        }
        if self.hidden_since.take().is_some() {
            self.next = Some(now);
        }
        crate::language::follow(&snap.settings);
        backend.shown(self.settling.turn(snap.n4n0.account_epoch, now), orbiters_n4n0::Surface::Overlay);
        let surface = self.surface.get_or_insert_with(tab::Surface::new);
        surface.in_front(true);
        if let Some(hand) = self.hands.turn(did, self.panel.hands(), past, &mut self.events) {
            self.panel.tick(hand);
        }
        let mut sooner = |at: Instant| self.next = Some(self.next.map_or(at, |next| next.min(at)));
        if !self.shown.as_ref().is_some_and(|shown| Arc::ptr_eq(shown, &snap)) || !self.events.is_empty() || !notices.is_empty() {
            self.shown = Some(snap.clone());
            sooner(now);
        }
        if let Some(at) = surface.repaint.take() {
            sooner(at);
        }
        self.tab.notices(&surface.ctx, notices);
        if let Some(still) = self.tab.backdrop(&snap, now) {
            if surface.painter.set_backdrop(Some(&still.rgba)) {
                sooner(now);
            }
        }
        if self.next.is_some_and(|next| next <= now) && self.last.is_none_or(|last| now.duration_since(last) >= FRAME) {
            self.last = Some(now);
            orbiters_ui::anim::set_live(&surface.ctx, !snap.settings.reduce_motion);
            let mut full = surface.run(&mut self.tab, &snap, backend, std::mem::take(&mut self.events), self.began.elapsed().as_secs_f64());
            self.tab.platform(&surface.ctx, &full.platform_output);
            surface.paint(&mut full);
            if let Some(damage) = surface.painter.damage() {
                self.panel.changed(damage);
            }
            let delay = tab::Surface::delay(&full);
            self.next = if delay < Duration::from_secs(3600) {
                Some(now + delay.max(FRAME))
            } else {
                self.tab.backdrop_coming().then(|| now + Duration::from_millis(100))
            };
        }
        // (Every other buffer being read: at the next look.)
        let whole = self.panel.hand_over(surface.painter.pixels(), corner);
        // Shown once it has a picture, so that nothing old or empty is.
        self.panel.show(true);
        let soon = self.next.map_or(IDLE, |next| next.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(4), IDLE));
        if self.hands.pointing() || !whole { soon.min(POINTED) } else { soon }
    }
}

/// What the wearer gets of `backend`'s Home, through the panel's file as the other end reads it, after pressing each of `presses` (by its label): RGBA, for pictures.
#[cfg(target_os = "macos")]
pub fn picture(file: &Path, backend: &Ctl, presses: &[&str]) -> anyhow::Result<Vec<u8>> {
    panel::make(file, panel::HOME)?;
    let host = panel::stand_in::Host::open(file)?;
    let mut drawn = Drawn::open(file)?;
    host.headset(panel::CONNECTED);
    let wait = |drawn: &mut Drawn, of: Duration| {
        let until = Instant::now() + of;
        while Instant::now() < until {
            std::thread::sleep(drawn.turn(backend));
        }
    };
    orbiters_ui::widgets::watch_controls();
    wait(&mut drawn, Duration::from_secs(3));
    for press in presses {
        let (button, _) = drawn.surface.as_ref().and_then(|surface| orbiters_ui::widgets::control(&surface.ctx, press)).with_context(|| press.to_string())?;
        let at = button.center();
        let [u, v] = [at.x / tab::SIZE.x, at.y / tab::SIZE.y];
        host.hand(1, Hand { active: 1, on: 1, u, v, ..Default::default() });
        wait(&mut drawn, Duration::from_millis(300));
        host.did(panel::DOWN, 1, panel::TRIGGER, [u, v]);
        host.did(panel::UP, 1, panel::TRIGGER, [u, v]);
        wait(&mut drawn, Duration::from_millis(1500));
    }
    let (_, buffer) = host.take().context("no picture came")?; // i18n: not shown (a program's error)
    let mut picture = host.picture(buffer);
    picture.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    Ok(picture)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use panel::stand_in::Host;

    fn at(u: f32, v: f32) -> Pos2 {
        pos2(u * tab::SIZE.x, v * tab::SIZE.y)
    }

    fn hand(u: f32, v: f32) -> Hand {
        Hand { active: 1, on: 1, u, v, ..Default::default() }
    }

    /// The buttons and moves of `events`, short.
    fn said(events: &[Event]) -> Vec<(char, Pos2)> {
        events
            .iter()
            .map(|e| match e {
                Event::PointerMoved(at) => ('m', *at),
                Event::PointerButton { pos, pressed: true, .. } => ('d', *pos),
                Event::PointerButton { pos, pressed: false, .. } => ('u', *pos),
                Event::PointerGone => ('g', Pos2::ZERO),
                Event::MouseWheel { delta, .. } => ('w', delta.to_pos2()),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// Both hands through the file into egui: a press and its end between two looks is a click where it was made, the other hand cannot take or end a press that is held,
    /// the stick scrolls, a beam that leaves lets the page go, and lost presses end nothing under the pointer.
    #[test]
    fn the_hands_are_one_pointer_and_no_press_is_lost_or_made_up() {
        let folder = std::env::temp_dir().join(format!("orbiters-headset-hands-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let file = folder.join("panel");
        panel::make(&file, panel::HOME).unwrap();
        let (mut panel, host) = (Panel::open(&file).unwrap(), Host::open(&file).unwrap());
        let mut hands = Hands::default();
        let mut turn = |hands: &mut Hands| {
            let mut out = Vec::new();
            hands.turn(panel.events(), panel.hands(), 0.05, &mut out);
            said(&out)
        };
        assert_eq!(turn(&mut hands), []);
        host.did(panel::DOWN, 1, panel::TRIGGER, [0.25, 0.5]);
        host.did(panel::UP, 1, panel::TRIGGER, [0.25, 0.5]);
        host.hand(1, hand(0.5, 0.5));
        let p = at(0.25, 0.5);
        assert_eq!(turn(&mut hands), [('m', p), ('d', p), ('u', p), ('m', at(0.5, 0.5))]);
        // Held by the right hand: the left one's press, its end and where it points are nothing, and the beam's leaving ends no drag.
        host.did(panel::DOWN, 1, panel::TRIGGER, [0.5, 0.5]);
        host.did(panel::DOWN, 0, panel::TRIGGER, [0.1, 0.1]);
        host.did(panel::UP, 0, panel::TRIGGER, [0.1, 0.1]);
        host.did(panel::LEAVE, 1, 0, [1.0, 0.5]);
        host.hand(0, hand(0.1, 0.1));
        host.hand(1, Hand { on: 0, ..hand(1.0, 0.5) });
        assert_eq!(turn(&mut hands), [('d', at(0.5, 0.5))]);
        host.did(panel::UP, 1, panel::TRIGGER, [1.2, 0.5]);
        // Let go beside the page; the left hand still points at it.
        assert_eq!(turn(&mut hands), [('m', at(1.2, 0.5)), ('u', at(1.2, 0.5)), ('m', at(0.1, 0.1))]);
        host.hand(0, Hand { stick_y: 1.0, ..hand(0.1, 0.1) });
        assert_eq!(turn(&mut hands), [('w', pos2(0.0, 1.0))], "up, as a wheel's");
        host.hand(0, Hand { on: 0, ..hand(0.1, 0.1) });
        host.did(panel::LEAVE, 0, 0, [0.0, 0.1]);
        assert_eq!(turn(&mut hands), [('g', Pos2::ZERO)]);
        // More than the file holds: the press that was held is let go beside the page.
        host.hand(0, hand(0.3, 0.3));
        host.did(panel::DOWN, 0, panel::TRIGGER, [0.3, 0.3]);
        turn(&mut hands);
        for _ in 0..65 {
            host.did(panel::ENTER, 1, 0, [0.5, 0.5]);
        }
        let end = turn(&mut hands);
        assert!(matches!(end[..3], [('m', a), ('u', b), ('g', _)] if a.x < 0.0 && b.x < 0.0), "{end:?}");
        let _ = std::fs::remove_dir_all(folder);
    }
}
