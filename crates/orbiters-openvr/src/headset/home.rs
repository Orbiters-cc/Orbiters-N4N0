//! SteamVR's dashboard, as far as there is one here: Home alone, before the wearer. It stands there by itself while no game has the headset, and over a game the left
//! controller's menu button opens and closes it.

use super::file::{self, Hand};
use crate::{event, Event};
use std::collections::VecDeque;

/// Whether the left controller's menu button is Home's, and so never the game's. SteamVR has it for its dashboard on Touch controllers.
pub const MENU_BUTTON_IS_HOME: bool = true;
/// As wide as SteamVR's dashboard looks, near enough that a pixel of the page is about one of the headset's; and how far away.
pub const WIDTH_M: f32 = 1.6;
pub const AWAY_M: f32 = 1.6;
/// Lines a second at the stick's end, and how far it moves before it counts.
const SCROLL: f32 = 20.0;
const STILL: f32 = 0.15;
/// More than anybody does between two looks: what is older is of no use to the page.
const MOST: usize = 256;

#[derive(Debug, Default)]
pub struct Home {
    pub open: bool,
    /// A game had the headset at the last look.
    game: Option<bool>,
    /// Nothing of Home is shown: a game is on its way, and the engine says so there.
    pub away: bool,
    mouse: Mouse,
}

impl Home {
    /// One look: whether it was opened now, and belongs before the wearer anew.
    pub fn turn(&mut self, game: bool, menu_pressed: bool) -> bool {
        let was = self.open;
        if self.game.replace(game) != Some(game) {
            self.open = !game;
        }
        let pressed = MENU_BUTTON_IS_HOME && menu_pressed && !self.away;
        if pressed && game {
            self.open = !self.open;
        }
        // (Without a game there is nothing else to see: the button brings it back before the eyes.)
        self.open && (!was || (pressed && !game))
    }

    pub fn shows(&self) -> bool {
        self.open && !self.away
    }

    /// What it keeps from the game: its button always, and everything while it shows, as SteamVR's dashboard does.
    pub fn takes(&self) -> [u32; 2] {
        if self.shows() { [file::ALL; 2] } else { [if MENU_BUTTON_IS_HOME { 1 << file::MENU } else { 0 }, 0] }
    }

    /// What the hands did on Home (quad `quad`) as SteamVR's laser mouse says it, in units of `scale` from the lower left.
    pub fn point(&mut self, quad: u32, events: Option<&[file::Event]>, hands: Option<[Hand; 2]>, scale: [f32; 2], past_s: f32, out: &mut VecDeque<Event>) {
        if self.shows() {
            self.mouse.turn(quad, events, hands, scale, past_s, out);
        } else {
            self.mouse.let_go(out);
        }
        while out.len() > MOST {
            out.pop_front();
        }
    }
}

/// Both hands as one mouse: the one that pressed last has it, and while it holds the trigger, it alone.
#[derive(Debug, Default)]
struct Mouse {
    hand: usize,
    holds: bool,
    at: Option<[f32; 2]>,
}

impl Mouse {
    fn to(&mut self, u: f32, v: f32, [w, h]: [f32; 2], out: &mut VecDeque<Event>) -> [f32; 2] {
        let at = [u * w, (1.0 - v) * h];
        if self.at != Some(at) {
            self.at = Some(at);
            out.push_back(Event::mouse_event(event::MOUSE_MOVE, at[0], at[1], 0));
        }
        at
    }

    fn let_go(&mut self, out: &mut VecDeque<Event>) {
        self.holds = false;
        if self.at.take().is_some() {
            out.push_back(Event::mouse_event(event::FOCUS_LEAVE, 0.0, 0.0, 0));
        }
    }

    fn turn(&mut self, quad: u32, events: Option<&[file::Event]>, hands: Option<[Hand; 2]>, scale: [f32; 2], past_s: f32, out: &mut VecDeque<Event>) {
        if events.is_none() {
            // (Some was lost, perhaps the release of what is held.)
            self.let_go(out);
        }
        for e in events.into_iter().flatten().filter(|e| e.hand < 2) {
            let hand = e.hand as usize;
            match e.kind {
                file::DOWN if e.button == file::TRIGGER && e.quad == quad && !self.holds => {
                    (self.hand, self.holds) = (hand, true);
                    let [x, y] = self.to(e.u, e.v, scale, out);
                    out.push_back(Event::mouse_event(event::MOUSE_BUTTON_DOWN, x, y, 1));
                }
                // (Wherever it is let go: what was pressed on the page is let go there.)
                file::UP if e.button == file::TRIGGER && self.holds && hand == self.hand => {
                    self.holds = false;
                    let [x, y] = match self.at {
                        Some(at) if e.quad != quad => at,
                        _ => self.to(e.u, e.v, scale, out),
                    };
                    out.push_back(Event::mouse_event(event::MOUSE_BUTTON_UP, x, y, 1));
                }
                file::LEAVE if e.quad == quad && hand == self.hand && !self.holds => self.let_go(out),
                _ => {}
            }
        }
        // (Being written just now: at the next look.)
        let Some(hands) = hands else { return };
        let on = |hand: usize| hands[hand].active != 0 && hands[hand].on == quad;
        if !self.holds && !on(self.hand) && on(1 - self.hand) {
            self.hand = 1 - self.hand;
        }
        let hand = hands[self.hand];
        if on(self.hand) {
            self.to(hand.u, hand.v, scale, out);
            let moved = hand.stick.map(|v| if v.is_finite() && v.abs() > STILL { v.clamp(-1.0, 1.0) * SCROLL * past_s.min(0.1) } else { 0.0 });
            if moved != [0.0; 2] {
                out.push_back(Event::scroll_event(event::SCROLL_SMOOTH, moved[0], moved[1]));
            }
        } else if !self.holds {
            self.let_go(out);
        }
    }
}
