//! The headset's own keyboard (batch 1253, the owner: "The keyboard is too small and it would be nice if it was a separate element that
//! appears a bit on an angle to make it easier to use and closer to the user"): what its keys are, where each lies, what a press on one
//! says, and how it is drawn. Where it stands is [`place`]'s, whose text it types in is [`super::typing`]'s, and its overlay and the hands'
//! lasers are `super::vr::keyboard`'s. It is there for menus that stand in the room: on the hand that holds them the page has its keys, and on a screen
//! the computer has a keyboard.
//!
//! Its keys hang free, with nothing behind them, as everything that floats does. The room round a key is the key's: a laser between two is on
//! the nearer one, never on nothing.

pub mod place;

use super::panels::look::{self, Tiles as _};
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Stroke};
use orbiters_core::settings::OrbitSettings;
use orbiters_i18n::{tr, Language};
use orbiters_n4n0_core::menu::erase::{Erase, HeldBackspace, WORDS_AT_ONCE};
use orbiters_n4n0_core::menu::{KeyInput, KeyboardLayout};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};
use std::time::{Duration, Instant};

/// A key's room across and down, in the picture's units, and how much of it is left clear round the key.
pub const ACROSS: f32 = 100.0;
pub const DOWN: f32 = 92.0;
const CLEAR: f32 = 8.0;
/// Ten letters and the wide column at their right.
pub const KEYS_WIDE: f32 = 11.5;
pub const ROWS: usize = 5;
/// The picture, in its units.
pub const SIZE: [f32; 2] = [KEYS_WIDE * ACROSS, ROWS as f32 * DOWN];
/// Pixels for each of them.
pub const ZOOM: f32 = 1.4;
pub const PX: [u32; 2] = [1610, 644];

/// Shift pressed again this soon stays on.
const TWICE: Duration = Duration::from_millis(400);
/// An arrow held goes on after the first, then this often.
const ARROW: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(90)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Space,
    Backspace,
    /// Search, Send or Done: what the field does with what is typed.
    Enter,
    Shift,
    /// The letters' page or the signs'.
    Other,
    Left,
    Right,
    /// Puts the keyboard away.
    Away,
}

/// What the wide key does with the field's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Enter {
    Search,
    Send,
    #[default]
    Done,
}

/// The letters a language writes with beside the plain ones; those of the others after them, as far as there is room.
fn accents(language: Language) -> Vec<char> {
    let own = match language {
        Language::Fr => "éèêëàâçùûôîïœ",
        Language::Es => "áéíóúñü¿¡",
        Language::PtBr => "áàâãéêíóôõúç",
        Language::De => "äöüß",
        Language::Pl => "ąćęłńóśźż",
        _ => "",
    };
    let mut all: Vec<char> = own.chars().collect();
    for c in "éèàçùêôïûñäöüß".chars() {
        if all.len() < ACCENTS && !all.contains(&c) {
            all.push(c);
        }
    }
    all
}
const ACCENTS: usize = 14;

/// Every key and its room. The rooms cover the whole keyboard and none lies over another.
pub fn keys(layout: KeyboardLayout, signs: bool, language: Language) -> Vec<(Key, Rect)> {
    let room = |x: f32, row: usize, wide: f32, rows: f32| Rect::from_min_size(pos2(x * ACROSS, row as f32 * DOWN), vec2(wide * ACROSS, rows * DOWN));
    let mut out = Vec::new();
    let mut row = |n: usize, from: f32, chars: &mut dyn Iterator<Item = char>| {
        for (i, c) in chars.enumerate() {
            out.push((Key::Char(c), room(from + i as f32, n, 1.0, 1.0)));
        }
    };
    row(0, 0.0, &mut "1234567890".chars());
    if signs {
        let accents = accents(language);
        row(1, 0.0, &mut "@#&%*()/:;".chars());
        row(2, 0.0, &mut accents[..10].iter().copied());
        row(3, 1.5, &mut accents[10..].iter().copied().chain("\"_+,.?".chars()));
    } else {
        let [upper, middle, lower] = match layout {
            KeyboardLayout::Qwerty => ["qwertyuiop", "asdfghjkl'", "zxcvbnm,.?"],
            KeyboardLayout::Azerty => ["azertyuiop", "qsdfghjklm", "wxcvbn',.?"],
        };
        row(1, 0.0, &mut upper.chars());
        row(2, 0.0, &mut middle.chars());
        row(3, 1.5, &mut lower.chars());
    }
    row(4, 8.5, &mut "-!".chars());
    out.extend([
        (Key::Backspace, room(10.0, 0, 1.5, 1.0)),
        (Key::Enter, room(10.0, 1, 1.5, 2.0)),
        (Key::Shift, room(0.0, 3, 1.5, 1.0)),
        (Key::Other, room(0.0, 4, 1.5, 1.0)),
        (Key::Left, room(1.5, 4, 1.0, 1.0)),
        (Key::Right, room(2.5, 4, 1.0, 1.0)),
        (Key::Space, room(3.5, 4, 5.0, 1.0)),
        (Key::Away, room(10.5, 4, 1.0, 1.0)),
    ]);
    out
}

/// The key at `uv` of the keyboard (0 to 1 from its top left): always one, on it.
pub fn at(keys: &[(Key, Rect)], [u, v]: [f32; 2]) -> Option<Key> {
    let p: Pos2 = pos2(u * SIZE[0], v * SIZE[1]);
    keys.iter().find(|(_, room)| p.x >= room.min.x && p.x < room.max.x && p.y >= room.min.y && p.y < room.max.y).map(|(k, _)| *k)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shift {
    #[default]
    Off,
    /// For the next letter.
    Once,
    /// Until it is pressed again.
    On,
}

/// A hand's trigger held on a key.
#[derive(Clone, Copy, Debug)]
struct Held {
    key: Key,
    erase: HeldBackspace,
    again: Instant,
}

/// What a press asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Type(KeyInput),
    Away,
}

/// The keyboard as the person left it: its page, its Shift, and what each hand holds down.
#[derive(Clone, Debug, Default)]
pub struct Keyboard {
    pub signs: bool,
    shift: Shift,
    shifted_at: Option<Instant>,
    /// Shift was pressed to have no capital where one would come by itself.
    small: bool,
    held: [Option<Held>; 2],
}

/// A letter as it is typed with Shift: one that has no single capital stays (ß).
fn capital(c: char) -> char {
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

impl Keyboard {
    /// Up for another field: its letters, no Shift.
    pub fn begin(&mut self) {
        *self = Self::default();
    }

    /// Shift as it stands: `starts`, a sentence starts here, so its first letter is a capital by itself.
    pub fn shift(&self, starts: bool) -> Shift {
        if self.shift == Shift::Off && starts && !self.small { Shift::Once } else { self.shift }
    }

    /// `hand` pressed `key`.
    pub fn press(&mut self, hand: usize, key: Key, now: Instant, starts: bool) -> Option<Asked> {
        self.held[hand] = Some(Held { key, erase: HeldBackspace::pressed(now), again: now + ARROW[0] });
        let shift = self.shift(starts);
        if key != Key::Shift {
            self.shifted_at = None;
        }
        Some(Asked::Type(match key {
            Key::Char(c) => {
                if c.is_alphabetic() {
                    if self.shift == Shift::Once {
                        self.shift = Shift::Off;
                    }
                    self.small = false;
                }
                KeyInput::Text(if shift == Shift::Off { c } else { capital(c) }.to_string())
            }
            Key::Space => KeyInput::Text(" ".into()),
            Key::Backspace => KeyInput::Backspace,
            Key::Enter => KeyInput::Enter,
            Key::Left => KeyInput::Left,
            Key::Right => KeyInput::Right,
            Key::Away => return Some(Asked::Away),
            Key::Other => {
                self.signs = !self.signs;
                return None;
            }
            Key::Shift => {
                let twice = self.shifted_at.replace(now).is_some_and(|t| now.duration_since(t) <= TWICE);
                self.shift = match (shift, twice) {
                    (Shift::Off, false) => Shift::Once,
                    (Shift::On, false) => Shift::Off,
                    (Shift::Once, false) => Shift::Off,
                    // The second of two quick presses: whatever the first made of it, it stays on.
                    (_, true) => Shift::On,
                };
                if twice {
                    self.shifted_at = None;
                }
                self.small = starts && self.shift == Shift::Off;
                return None;
            }
        }))
    }

    /// `hand` still holds its trigger, its laser on `over`: what goes on by itself now (Backspace as on an iPhone, an arrow), and how many times.
    pub fn hold(&mut self, hand: usize, over: Option<Key>, now: Instant) -> Option<(KeyInput, usize)> {
        let held = self.held[hand].as_mut()?;
        if over != Some(held.key) {
            // Off the key it is over, and does not start again by coming back.
            held.again = now + Duration::from_secs(3600);
            held.erase = HeldBackspace::pressed(now + Duration::from_secs(3600));
            return None;
        }
        match held.key {
            Key::Backspace => held.erase.due(now).map(|e| if e == Erase::Letter { (KeyInput::Backspace, 1) } else { (KeyInput::BackspaceWord, WORDS_AT_ONCE) }),
            Key::Left | Key::Right if now >= held.again => {
                held.again = now + ARROW[1];
                Some((if held.key == Key::Left { KeyInput::Left } else { KeyInput::Right }, 1))
            }
            _ => None,
        }
    }

    /// `hand` let go.
    pub fn let_go(&mut self, hand: usize) {
        self.held[hand] = None;
    }

    /// `hand`'s trigger went down on a key and is still down: it is the keyboard's wherever the laser has gone.
    pub fn holds(&self, hand: usize) -> bool {
        self.held[hand].is_some()
    }

    /// The key each hand holds down.
    pub fn down(&self) -> [Option<Key>; 2] {
        self.held.map(|h| h.map(|h| h.key))
    }
}

/// All that its picture shows: another, another picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub layout: KeyboardLayout,
    pub signs: bool,
    pub shift: Shift,
    pub enter: Enter,
    /// The key under each hand's laser, and whether it is held down.
    pub hover: [Option<Key>; 2],
    pub down: [bool; 2],
    pub language: Language,
    pub style: OrbitSettings,
    /// The app's own colours (Settings, Appearance), which are not among the menus' settings.
    pub inks: [Color32; 3],
}

impl Look {
    /// The colours as they are now.
    pub fn inks() -> [Color32; 3] {
        [look::panel(), look::tile_hover(), look::label()]
    }
}

/// The keyboard, over nothing.
pub fn paint(p: &Painter, look: &Look) {
    for (key, room) in keys(look.layout, look.signs, look.language) {
        let hands = [0, 1].map(|h| look.hover[h] == Some(key));
        let pressed = (0..2).any(|h| hands[h] && look.down[h]);
        paint_key(p, key, room.shrink(CLEAR / 2.0), look, hands != [false; 2], pressed);
    }
}

fn paint_key(p: &Painter, key: Key, rect: Rect, now: &Look, hovered: bool, pressed: bool) {
    let set = key == Key::Shift && now.shift != Shift::Off;
    let types = matches!(key, Key::Char(_) | Key::Space);
    let (fill, ink) = if key == Key::Enter || set {
        (look::solid(look::accent(), look::tone(hovered, pressed)), look::on(look::accent()))
    } else if pressed {
        (look::tile_down(), look::label())
    } else if hovered {
        (look::tile_hover(), look::label())
    } else {
        // What types is a step lighter than what does something else: the letters stand out as one block.
        (if types { look::tile() } else { look::panel() }, look::label())
    };
    let radius = look::radius(look::TILE_RADIUS);
    p.tile_filled(rect, radius, fill);
    if !types && key != Key::Enter && !set {
        p.tile_stroke(rect, radius, Stroke::new(1.5, look::tile_hover()), egui::StrokeKind::Inside);
    }
    let words = |said: &str, size: f32, weight: f32| {
        let (said, font) = super::panels::fitted(p, said, size, weight, rect.width() - 16.0, 13.0);
        p.text(rect.center(), Align2::CENTER_CENTER, said, font, ink);
    };
    match key {
        Key::Char(c) => {
            let c = if now.shift == Shift::Off { c } else { capital(c) };
            p.text(rect.center(), Align2::CENTER_CENTER, c, look::font(40.0, weight::SEMIBOLD), ink);
        }
        Key::Space => words(tr("space"), 26.0, weight::MEDIUM),
        Key::Backspace => widgets::icon(p, rect.center(), icons::BACKSPACE, 42.0, ink),
        Key::Left => widgets::icon(p, rect.center(), icons::CARET_LEFT, 36.0, ink),
        Key::Right => widgets::icon(p, rect.center(), icons::CARET_RIGHT, 36.0, ink),
        Key::Away => {
            widgets::icon(p, rect.center() - vec2(0.0, 9.0), icons::KEYBOARD, 36.0, ink);
            widgets::icon(p, rect.center() + vec2(0.0, 22.0), icons::CARET_DOWN, 22.0, ink);
        }
        Key::Other => words(if now.signs { "ABC" } else { "@#é" }, 30.0, weight::SEMIBOLD), // i18n: not shown (letters and signs, the same in every language)
        Key::Shift => shift(p, rect.center(), ink, now.shift),
        Key::Enter => {
            let (icon, said) = match now.enter {
                Enter::Search => (icons::MAGNIFYING_GLASS, tr("Search")),
                Enter::Send => (icons::PAPER_PLANE_TILT, tr("Send")),
                Enter::Done => (icons::CHECK, tr("Done")),
            };
            widgets::icon(p, rect.center() - vec2(0.0, 24.0), icon, 44.0, ink);
            let (said, font) = super::panels::fitted(p, said, 26.0, weight::SEMIBOLD, rect.width() - 16.0, 14.0);
            p.text(rect.center() + vec2(0.0, 30.0), Align2::CENTER_CENTER, said, font, ink);
        }
    }
}

/// Shift's arrow: its outline, filled while a capital comes next, underlined while it stays on.
fn shift(p: &Painter, c: Pos2, ink: Color32, now: Shift) {
    let up = |x: f32, y: f32| c + vec2(x, y);
    let head = [up(0.0, -20.0), up(19.0, 0.0), up(-19.0, 0.0)];
    let stem = Rect::from_min_max(up(-8.5, -1.0), up(8.5, 14.0));
    if now == Shift::Off {
        let edge = vec![head[0], head[1], stem.right_top() + vec2(0.0, 1.0), stem.right_bottom(), stem.left_bottom(), stem.left_top() + vec2(0.0, 1.0), head[2]];
        p.add(egui::Shape::closed_line(edge, Stroke::new(3.0, ink)));
    } else {
        p.add(egui::Shape::convex_polygon(head.to_vec(), ink, Stroke::NONE));
        p.rect_filled(stem, 0.0, ink);
    }
    if now == Shift::On {
        p.rect_filled(Rect::from_min_max(up(-15.0, 19.0), up(15.0, 23.0)), theme::radius(2.0), ink);
    }
}

#[cfg(test)]
mod tests;
