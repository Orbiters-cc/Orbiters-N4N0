//! `b1306-hand-*` scenes (batch 1306): Home's avatar with a hand on the mouse: the red dot under the pointer over one of the page's cards,
//! a card that hangs crooked pressed where it is drawn, and a pull at its arm. `ORBITERS_SHOT_ANIMATION` plays another animation, and
//! `ORBITERS_SHOT_HAND` moves the pointer otherwise: `seconds,x,y,down;...` from the animation's beginning, `down` 0 or 1.

use super::{b1252_home, Scenario};
use crate::app::App;
use egui::{pos2, Event, Modifiers, PointerButton, Pos2};
use orbiters_character::made_up::{character, Build};
use std::sync::Arc;

/// Name, animation, seconds of it, and where the pointer is when: drawn for a window of 1280 by 820.
type Hand = &'static [(f32, f32, f32, bool)];
const SCENES: [(&str, &str, f32, Hand); 3] = [
    ("b1306-hand-dot", "red-dot", 9.4, &[(0.0, 700.0, 600.0, false), (7.4, 700.0, 600.0, false), (8.4, 560.0, 250.0, false)]),
    ("b1306-hand-crooked", "bit-crooked", 4.9, &[(0.0, 900.0, 700.0, false), (4.3, 900.0, 700.0, false), (4.6, 560.0, 250.0, false), (4.8, 560.0, 250.0, true)]),
    ("b1306-hand-pull", "headphones-on", 8.7, &[(0.0, 415.0, 385.0, false), (7.4, 415.0, 385.0, true), (8.1, 590.0, 330.0, true)]),
];
/// Until the avatar is read and stands there, at most.
const MADE_BY: u32 = 60;

fn of(name: &str) -> Option<&'static (&'static str, &'static str, f32, Hand)> {
    SCENES.iter().find(|s| s.0 == name)
}

fn began() -> egui::Id {
    egui::Id::unique("b1306-hand-began")
}

/// Before frame `f` of a scene.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    let Some((_, animation, ..)) = of(name) else { return };
    let host = |app: &mut App| app.home_mut().character_mut().ready();
    if f == 0 {
        b1252_home::stage(ctx, app, name);
        let worn = crate::home_character::from_file().unwrap_or_else(|| Arc::new(character(Build { fine: 2, ..Build::DIGITIGRADE })));
        let other = std::env::var("ORBITERS_SHOT_ANIMATION").ok();
        app.home_mut().character_mut().give(ctx, worn, other.as_deref().unwrap_or(animation));
    }
    if (2..MADE_BY).contains(&f) && !host(app) {
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    if host(app) && ctx.data(|d| d.get_temp::<u32>(began())).is_none() {
        ctx.data_mut(|d| d.insert_temp(began(), f));
    }
}

/// What the hand does in this frame.
pub(super) fn events(ctx: &egui::Context, name: &str, f: u32) -> Vec<Event> {
    let Some((.., hand)) = of(name) else { return vec![] };
    let other: Option<Vec<(f32, f32, f32, bool)>> = std::env::var("ORBITERS_SHOT_HAND").ok().map(|s| {
        let read = |one: &str| {
            let n: Vec<f32> = one.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 4).then(|| (n[0], n[1], n[2], n[3] > 0.5))
        };
        s.split(';').filter_map(read).collect()
    });
    let hand = other.as_deref().filter(|h| !h.is_empty()).unwrap_or(hand);
    let since = |f: u32| ctx.data(|d| d.get_temp::<u32>(began())).map_or(0.0, |b| f.saturating_sub(b) as f32 / 60.0);
    let at = |t: f32| -> (Pos2, bool) {
        let next = hand.iter().position(|h| h.0 > t).unwrap_or(hand.len());
        let a = hand[next.saturating_sub(1)];
        let b = hand[next.min(hand.len() - 1)];
        let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
        (pos2(a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k), a.3)
    };
    let ((was, held), (now, holds)) = (at(since(f.saturating_sub(1))), at(since(f)));
    let mut out = vec![];
    if f == 0 || was != now {
        out.push(Event::PointerMoved(now));
    }
    if f > 0 && held != holds {
        out.push(Event::PointerButton { pos: now, button: PointerButton::Primary, pressed: holds, modifiers: Modifiers::NONE });
    }
    out
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    let secs: Option<f32> = std::env::var("ORBITERS_SHOT_SECONDS").ok().and_then(|s| s.parse().ok());
    for (name, _, long, _) in SCENES {
        let frames = (secs.unwrap_or(long) * 60.0) as u32 + 20;
        scenarios.push(Scenario { name, page: super::Page::Home, snapshot: home.clone(), frames, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
