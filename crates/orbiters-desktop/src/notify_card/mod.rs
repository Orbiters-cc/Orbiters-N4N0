//! The desktop's news cards as they are seen (batch 1310, Enzo: "25 Half card, half handle, with real blur behind"): left the person, right one
//! large press. What a card says and what its press does is [`crate::desktop_notify`]'s; here are its shape, its movement and its
//! drawing, and on Windows the windows it is shown in (`host`) with the live blur of what is behind (`blur`).
//!
//! **Nothing at rest**: the windows, the drawing and what blurs are made when news comes and are gone with the last card.
//!
//! Everything here is in points, from the top left of a card's own canvas ([`CANVAS`]): the card stands in its bottom right corner, which is
//! at the same place of the screen while it opens, and the canvas moves with it.

pub mod tone;

#[cfg(windows)]
mod blur;
#[cfg(windows)]
mod host;
#[cfg(all(test, windows))]
mod over_windows;
#[cfg(windows)]
pub use host::{start, Door};

use crate::desktop_notify::{joins, says_of, DesktopNotice, Face, Faces, Handle, Says, MAX_CARDS};
use crate::shared_marks;
use crate::state::Snapshot;
use egui::epaint::Primitive;
use egui::{pos2, vec2, Align, ClippedPrimitive, Color32, ColorImage, Galley, Painter, Pos2, Rect, TextureHandle, TextureId, Vec2};
use orbiters_core::appearance::AppearanceSettings;
use orbiters_ui::anim::Spring;
use orbiters_ui::glass::Tuning;
use orbiters_ui::look::{self, Tokens};
use orbiters_ui::looks::{self, Fill, Looks};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, n4n0_logo, paint, widgets};
use std::collections::HashMap;
use std::sync::Arc;
use tone::Tone;

/// From the screen's edges, and between two cards.
pub const MARGIN: f32 = 16.0;
pub const GAP: f32 = 10.0;
/// Around a card in its canvas: its shadow's reach, and past the screen's edge when it bounces.
pub const PAD: f32 = 28.0;
/// As large as a card ever gets, six lines of words and three pictures with their press, and [`PAD`] around it.
pub const CANVAS: Vec2 = vec2(500.0, 232.0);

const NAME: f32 = 14.5;
const NAME_LINE: f32 = 20.0;
const WORDS: f32 = 12.5;
const WORDS_LINE: f32 = 18.0;
/// The sign before the words, and its room.
const SIGN: f32 = 13.0;
const SIGN_ROOM: f32 = 18.0;
/// The words' room, for one person and for several.
const TEXT_W: f32 = 236.0;
const TEXT_W_SEVERAL: f32 = 190.0;
/// Right of the name: N4N0's mark, which becomes the ×.
const MARK_ROOM: f32 = 26.0;
const LEAST_H: f32 = 66.0;
/// A picture's radius, and how far the next one stands from it.
const FACE: f32 = 21.0;
const FACE_STEP: f32 = 1.15;
const LEFT: f32 = 13.0;
const HANDLE_W: (f32, f32) = (66.0, 112.0);
/// Between the two pieces, and their corners outside and towards each other.
const SLIT: f32 = 4.0;
const CORNER: f32 = 18.0;
const INNER: f32 = 6.0;

/// Entrances: a small bounce, once.
const LAND: Spring = Spring { stiffness: 260.0, damping: 20.0, mass: 0.9 };
/// The handle comes after its card.
const GRIP_AFTER: f32 = 0.2;
/// News that comes while others are up waits until they made room.
const WAIT: f32 = 0.16;
const ROOM: f32 = 0.26;
const LEAVES: f32 = 0.36;
/// Less motion: only in and out of sight.
const FADE: f32 = 0.12;
const CROSS: f32 = 0.3;
/// Left at least, once it is pointed at no more.
const STAYS: f32 = 1.6;

// --- How it looks ---

/// The look a card is drawn in: the person's own, on the ground it lies on.
#[derive(Clone, Debug, PartialEq)]
pub struct Dress {
    pub tokens: Tokens,
    pub looks: Looks,
    /// What is behind shows through so; none: a plate of its own colour.
    pub tone: Option<Tone>,
    /// The light on the glass's edge, 0 where it is no glass.
    pub rim: f32,
    /// The brightest the words' ground gets.
    pub ground: Color32,
    /// Less motion.
    pub still: bool,
}

impl Dress {
    /// `blurs`: this computer shows what is behind now.
    pub fn of(a: &AppearanceSettings, blurs: bool, still: bool) -> Self {
        let looks = crate::appearance::looks(a);
        let tokens = Tokens::of(&crate::appearance::look(a));
        let plain_theme = looks.theme == looks::Theme::Normal;
        let tuning: Tuning = crate::appearance::glass(a);
        let tone = Tone::of(looks.frames, tuning, &tokens).filter(|_| blurs && plain_theme);
        let ground = tone.map_or(tokens.ink_850, |t| t.brightest());
        let rim = if tone.is_some() && looks.frames == Fill::Glass { (0.6 * tuning.light.max(0.0)).min(1.0) } else { 0.0 };
        Self { tokens: tone.map_or(tokens, |t| t.words(tokens)), looks, tone, rim, ground, still }
    }

    fn wear<R>(&self, f: impl FnOnce() -> R) -> R {
        theme::in_tokens(&self.tokens, || looks::with(self.looks, f))
    }

    /// `drawn` in the one colour of a theme that has only one, as a page's own colours are when it is drawn; pictures keep theirs.
    pub fn in_theme(&self, drawn: &mut [ClippedPrimitive]) {
        if !matches!(self.looks.theme, looks::Theme::Retro { .. }) {
            return;
        }
        looks::with(self.looks, || {
            for one in drawn {
                if let Primitive::Mesh(mesh) = &mut one.primitive {
                    if mesh.texture_id == TextureId::default() {
                        mesh.vertices.iter_mut().for_each(|v| v.color = orbiters_ui::retro::mapped(v.color));
                    }
                }
            }
        });
    }

    /// The outline of a piece whose corners are as round as `r` says (a circle's radius each, from the top left on).
    pub fn outline(&self, rect: Rect, r: [f32; 4]) -> Vec<Pos2> {
        looks::with(self.looks, || paint::squircle_points_corners(rect, r.map(theme::squircle)))
    }
}

// --- Its movement ---

/// A value on its way to another.
#[derive(Clone, Copy, Debug, Default)]
struct Goes {
    at: f32,
    to: f32,
    speed: f32,
}

impl Goes {
    fn by(&mut self, spring: Spring, dt: f32, still: bool) -> bool {
        let off = self.at - self.to;
        // (A thousandth of the way, or a twentieth of a point.)
        let least = (self.to.abs() * 0.0002).max(0.002);
        if still || off.abs() < least && self.speed.abs() < least * 20.0 {
            let moved = off != 0.0;
            (self.at, self.speed) = (self.to, 0.0);
            return moved;
        }
        let (off, speed) = spring.after(off, self.speed, dt);
        (self.at, self.speed) = (self.to + off, speed);
        true
    }

    /// To `to`, from there at once the first time.
    fn aim(&mut self, to: f32, first: bool) {
        self.to = to;
        if first {
            (self.at, self.speed) = (to, 0.0);
        }
    }
}

fn ease(t: f32) -> f32 {
    orbiters_ui::anim::ease::in_out(t.clamp(0.0, 1.0))
}

fn part_of(t: f32, from: f32, long: f32) -> f32 {
    ((t - from) / long).clamp(0.0, 1.0)
}

/// What is under the pointer on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Its page.
    Body,
    /// Its one press.
    Handle,
    /// × puts it away.
    Close,
}

/// Where a card's pieces are in its canvas, for the pointer and for what blurs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub plate: Rect,
    /// How round the plate's corners are, from the top left on.
    pub corners: [f32; 4],
    pub handle: Option<Rect>,
    pub close: Rect,
}

impl Plan {
    const NONE: Plan = Plan { plate: Rect::NOTHING, corners: [CORNER; 4], handle: None, close: Rect::NOTHING };

    pub fn part_at(&self, p: Pos2) -> Option<Part> {
        if self.handle.is_some_and(|h| h.contains(p)) {
            Some(Part::Handle)
        } else if self.close.contains(p) {
            Some(Part::Close)
        } else {
            self.plate.contains(p).then_some(Part::Body)
        }
    }
}

/// A picture that came, and how old the card was then.
struct Seen {
    texture: TextureHandle,
    since: f32,
}

/// A card that is up.
pub struct Card {
    pub notice: DesktopNotice,
    pub says: Says,
    /// Its words before, going, and since when.
    before: Option<(String, &'static str)>,
    changed: f32,
    /// The press it has, or had while that closes.
    grip: Option<Handle>,
    /// Seconds since it is here, negative while it waits for room.
    age: f32,
    /// Seconds it stays yet.
    left: f32,
    leaving: Option<f32>,
    /// Pointed at, and where.
    pub pointed: Option<Part>,
    enters: Goes,
    grips: Goes,
    /// Whether it has a press: its room, and its corners.
    has_grip: Goes,
    opens: Goes,
    width: Goes,
    height: Goes,
    grip_w: Goes,
    warm: Goes,
    close: Goes,
    laid: bool,
    pub plan: Plan,
    seen: HashMap<String, Seen>,
    /// To be drawn again.
    pub stale: bool,
}

impl Card {
    fn new(notice: DesktopNotice, says: Says, wait: f32) -> Self {
        let grip = says.handle.clone();
        let has = if grip.is_some() { 1.0 } else { 0.0 };
        Self {
            left: notice.duration_ms as f32 / 1000.0,
            notice,
            says,
            before: None,
            changed: -CROSS,
            grip,
            age: -wait,
            leaving: None,
            pointed: None,
            enters: Goes::default(),
            grips: Goes::default(),
            has_grip: Goes { at: has, to: has, speed: 0.0 },
            opens: Goes::default(),
            width: Goes::default(),
            height: Goes::default(),
            grip_w: Goes::default(),
            warm: Goes::default(),
            close: Goes::default(),
            laid: false,
            plan: Plan::NONE,
            seen: HashMap::new(),
            stale: true,
        }
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    pub fn leave(&mut self) {
        self.leaving.get_or_insert(0.0);
        self.pointed = None;
    }

    fn gone(&self, still: bool) -> bool {
        self.leaving.is_some_and(|t| t >= if still { FADE } else { LEAVES })
    }

    fn take(&mut self, says: Says) {
        if says == self.says {
            return;
        }
        if (&says.line, says.icon) != (&self.says.line, self.says.icon) {
            self.before = Some((std::mem::take(&mut self.says.line), self.says.icon));
            self.changed = self.age;
        }
        if says.handle.is_some() {
            self.grip = says.handle.clone();
        }
        self.has_grip.to = if says.handle.is_some() { 1.0 } else { 0.0 };
        self.says = says;
        self.stale = true;
    }

    /// `dt` seconds on. Whether anything of it moves.
    fn step(&mut self, dt: f32, still: bool) -> bool {
        let was = self.age;
        self.age += dt;
        if self.age < 0.0 {
            return true;
        }
        let mut moves = false;
        if let Some(t) = &mut self.leaving {
            *t += dt;
            moves = true;
        } else if self.pointed.is_some() {
            self.left = self.left.max(STAYS);
        } else {
            self.left -= dt;
            if self.left <= 0.0 {
                self.leave();
                moves = true;
            }
        }
        self.enters.to = 1.0;
        self.grips.to = if self.age >= GRIP_AFTER || still { 1.0 } else { 0.0 };
        self.opens.to = if self.pointed.is_some() { 1.0 } else { 0.0 };
        self.warm.to = if self.pointed == Some(Part::Handle) { 1.0 } else { 0.0 };
        self.close.to = if self.pointed == Some(Part::Close) { 1.0 } else { 0.0 };
        // (Its place alone: nothing is drawn again for it.)
        moves |= self.enters.by(LAND, dt, still);
        let drawn = [
            self.grips.by(LAND, dt, still),
            self.has_grip.by(Spring::MORPH, dt, still),
            self.opens.by(Spring::EXPAND, dt, still),
            self.height.by(Spring::EXPAND, dt, still),
            self.width.by(Spring::MORPH, dt, still),
            self.grip_w.by(Spring::MORPH, dt, still),
            self.warm.by(Spring::SNAPPY, dt, still),
            self.close.by(Spring::SNAPPY, dt, still),
            self.age - self.changed < CROSS + dt,
            self.seen.values().any(|s| self.age - s.since < CROSS + dt),
        ];
        let drawn = drawn.contains(&true);
        self.stale |= drawn;
        // (The handle and the room above it begin by themselves.)
        moves | drawn | (was < GRIP_AFTER) | (self.age < ROOM)
    }

    /// How much of it is there, for the whole of it at once; `short` as in [`Self::aside`].
    pub fn opacity(&self, still: bool, short: bool) -> f32 {
        let away = self.leaving.unwrap_or(0.0);
        if still {
            return part_of(self.age, 0.0, FADE) * (1.0 - part_of(away, 0.0, FADE));
        }
        if self.age < 0.0 {
            return 0.0;
        }
        let come = if short { part_of(self.age, 0.0, 0.18) } else { 1.0 };
        come * (1.0 - part_of(away / LEAVES, 0.4, 0.58))
    }

    /// How far right of its place it is, in points; `short`: it may not cross the screen's edge (another screen is there).
    pub fn aside(&self, still: bool, short: bool) -> f32 {
        if still {
            return 0.0;
        }
        let in_place = self.enters.at * (1.0 - ease(self.leaving.unwrap_or(0.0) / LEAVES));
        let whole = if short { MARGIN - 2.0 } else { self.width.at + self.grip_room() + MARGIN + 8.0 };
        (1.0 - in_place) * whole
    }

    fn grip_room(&self) -> f32 {
        if self.grip.is_some() { (self.grip_w.at + SLIT) * self.has_grip.at.max(0.0) } else { 0.0 }
    }

    /// The room it takes among the others, in points: it is made as the card comes, and closes as it goes.
    fn room(&self, still: bool) -> f32 {
        let whole = self.height.at.max(self.plan.plate.height().max(0.0)) + GAP;
        if still {
            return whole;
        }
        whole * ease(self.age / ROOM) * (1.0 - ease(self.leaving.unwrap_or(0.0) / LEAVES))
    }

    /// The pictures it shows and has not got: their address, and whose.
    pub fn wants(&self) -> Vec<(String, Option<String>)> {
        let all: Vec<(String, Option<String>)> = match &self.says.faces {
            Faces::People(faces) => faces.iter().map(|f| (f.picture.clone(), Some(f.id.clone()).filter(|id| !id.is_empty()))).collect(),
            Faces::Group { picture, .. } => vec![(picture.clone(), None)],
            Faces::N4n0 => vec![],
        };
        all.into_iter().filter(|(url, _)| !url.is_empty() && !self.seen.contains_key(url)).collect()
    }

    /// The picture at `url` is there.
    pub fn give(&mut self, ctx: &egui::Context, url: &str, image: ColorImage) {
        let shown = match &self.says.faces {
            Faces::People(faces) => faces.iter().any(|f| f.picture == url),
            Faces::Group { picture, .. } => picture == url,
            Faces::N4n0 => false,
        };
        if !shown {
            return;
        }
        // At hand when the card comes: there from the first.
        let since = if self.age <= 0.05 { self.age - CROSS } else { self.age };
        // (The one they had before stands there until theirs of now is read: no second fade.)
        let since = self.seen.get(url).map_or(since, |s| s.since);
        self.seen.insert(url.to_string(), Seen { texture: ctx.load_texture(url, image, egui::TextureOptions::LINEAR), since });
        self.stale = true;
    }
}

/// The cards that are up, oldest first: the newest is the lowest.
#[derive(Default)]
pub struct Deck {
    pub cards: Vec<Card>,
}

impl Deck {
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// `notice` on the card it belongs to, or on one more.
    pub fn push(&mut self, notice: DesktopNotice, s: &Snapshot, now: i64) {
        for card in self.cards.iter_mut().filter(|c| !c.is_leaving()) {
            if joins(&mut card.notice, &notice) {
                card.left = notice.duration_ms as f32 / 1000.0;
                let says = says_of(&card.notice, s, now);
                card.take(says);
                return;
            }
        }
        let up = self.cards.iter().filter(|c| !c.is_leaving()).count();
        if up >= MAX_CARDS {
            if let Some(oldest) = self.cards.iter_mut().find(|c| !c.is_leaving()) {
                oldest.leave();
            }
        }
        let says = says_of(&notice, s, now);
        self.cards.push(Card::new(notice, says, if up > 0 { WAIT } else { 0.0 }));
    }

    /// What they say as things are now.
    pub fn follow(&mut self, s: &Snapshot, now: i64) {
        for card in self.cards.iter_mut().filter(|c| !c.is_leaving()) {
            let says = says_of(&card.notice, s, now);
            card.take(says);
        }
    }

    /// `dt` seconds on. Whether anything moves, and so the next picture is due at once.
    pub fn step(&mut self, dt: f32, still: bool) -> bool {
        let mut moves = false;
        for card in &mut self.cards {
            moves |= card.step(dt, still);
        }
        self.cards.retain(|c| !c.gone(still));
        moves
    }

    /// Seconds until one of them leaves by itself.
    pub fn next(&self) -> f32 {
        self.cards.iter().filter(|c| c.pointed.is_none()).map(|c| c.left).fold(f32::INFINITY, f32::min).max(0.0)
    }

    /// How far each card's foot is above the lowest place, in points.
    pub fn feet(&self, still: bool) -> Vec<f32> {
        let mut feet = vec![0.0; self.cards.len()];
        let mut y = 0.0;
        for (i, card) in self.cards.iter().enumerate().rev() {
            feet[i] = y;
            y += card.room(still);
        }
        feet
    }

    /// Card `i` is pointed at there, and no other; `None`: none is. Whether that is new.
    pub fn point(&mut self, at: Option<(usize, Part)>) -> bool {
        let mut new = false;
        for (i, card) in self.cards.iter_mut().enumerate() {
            let part = at.filter(|(n, _)| *n == i && !card.is_leaving()).map(|(_, part)| part);
            new |= std::mem::replace(&mut card.pointed, part) != part;
            card.stale |= new;
        }
        new
    }

    /// They are drawn elsewhere from now on: again, with their pictures.
    pub fn undress(&mut self) {
        for card in &mut self.cards {
            card.seen.clear();
            card.stale = true;
        }
    }
}

// --- Its drawing ---

/// Its words, laid out closed and open.
struct Block {
    name: [Arc<Galley>; 2],
    line: [Arc<Galley>; 2],
    width: f32,
    closed: f32,
    open: f32,
}

fn laid(p: &Painter, txt: Txt, room: f32, rows: usize) -> Arc<Galley> {
    let mut job = txt.job(room);
    job.wrap.max_rows = rows;
    p.layout_job(job)
}

fn name_txt(d: &Dress, says: &Says) -> Txt {
    let color = says.rank.map_or(theme::fg(), |rank| look::lightened(shared_marks::rank_color(rank), d.ground, look::AA));
    Txt::new(&says.title, NAME).weight(weight::SEMIBOLD).line_height(NAME_LINE).color(color)
}

fn line_txt(line: &str) -> Txt {
    Txt::new(line, WORDS).line_height(WORDS_LINE).color(theme::fg_2())
}

fn block(p: &Painter, d: &Dress, says: &Says) -> Block {
    let several = matches!(&says.faces, Faces::People(f) if f.len() > 1);
    let most = if several { TEXT_W_SEVERAL } else { TEXT_W };
    let name = [1, 2].map(|rows| laid(p, name_txt(d, says), most - MARK_ROOM, rows));
    let line = [says.lines, 6].map(|rows| laid(p, line_txt(&says.line), most - SIGN_ROOM, rows));
    let height = |i: usize| name[i].size().y + if says.line.is_empty() { 0.0 } else { line[i].size().y };
    let width = (name[1].size().x + MARK_ROOM).max(line[1].size().x + SIGN_ROOM).ceil().min(most);
    Block { width, closed: height(0), open: height(1), name, line }
}

fn label(p: &Painter, handle: &Handle) -> Arc<Galley> {
    let mut job = Txt::new(handle.label, WORDS).weight(weight::SEMIBOLD).line_height(15.0).color(theme::on_accent()).job(HANDLE_W.1 - 20.0);
    job.wrap.max_rows = 2;
    job.halign = Align::Center;
    // (Narrow where two lines let it be: the wide one is for a long word.)
    let mut narrow = job.clone();
    narrow.wrap.max_width = 78.0;
    let narrow = p.layout_job(narrow);
    if narrow.elided || narrow.rows.iter().take(narrow.rows.len() - 1).any(|r| !r.text().ends_with(' ')) { p.layout_job(job) } else { narrow }
}

/// How wide a label is, laid around a middle of nought.
fn label_width(galley: &Galley) -> f32 {
    galley.rows.iter().map(|r| r.size.x).fold(0.0, f32::max)
}

fn faces_width(faces: &Faces) -> f32 {
    let n = if let Faces::People(f) = faces { f.len().max(1) } else { 1 };
    2.0 * FACE + (n - 1) as f32 * FACE * FACE_STEP
}

impl Card {
    /// Draws the card in its canvas, whose top left is `p`'s origin, and says where its pieces are.
    pub fn paint(&mut self, p: &Painter, d: &Dress) {
        d.wear(|| self.painted(p, d));
        self.stale = false;
    }

    fn painted(&mut self, p: &Painter, d: &Dress) {
        let b = block(p, d, &self.says);
        let faces = faces_width(&self.says.faces);
        let grip = self.grip.clone().map(|h| (label(p, &h), h));
        let (closed, open) = (LEAST_H.max(b.closed + 24.0), LEAST_H.max(b.closed + 24.0) + (b.open - b.closed).max(0.0));
        let first = !self.laid;
        self.laid = true;
        self.width.aim(LEFT + faces + 12.0 + b.width + 16.0 + 1.0, first);
        self.height.aim(if self.pointed.is_some() { open } else { closed }, first);
        if let Some((label, _)) = &grip {
            self.grip_w.aim((label_width(label) + 20.0).clamp(HANDLE_W.0, HANDLE_W.1).ceil(), first);
        }

        // The pieces, from the canvas' bottom right.
        let end = CANVAS.to_pos2() - vec2(PAD, PAD);
        let h = self.height.at.min(CANVAS.y - 2.0 * PAD);
        let shown = self.has_grip.at.clamp(0.0, 1.2);
        let right = end.x - self.grip_room();
        let plate = Rect::from_min_max(pos2(right - self.width.at, end.y - h), pos2(right, end.y));
        let inner = INNER + (CORNER - INNER) * (1.0 - shown.min(1.0));
        let corners = [CORNER, inner, inner, CORNER];
        let handle = grip.as_ref().filter(|_| shown > 0.01).map(|_| {
            // Its own way in, after the card's.
            let out = if d.still { 0.0 } else { (1.0 - self.grips.at * shown.min(1.0)) * (self.grip_w.at + MARGIN + 8.0) };
            Rect::from_min_size(pos2(end.x - self.grip_w.at + out, end.y - h), vec2(self.grip_w.at, h))
        });

        let plate_line = d.outline(plate, corners);
        let handle_line = handle.map(|r| d.outline(r, [INNER, CORNER, CORNER, INNER]));
        // One shadow for the two once they stand together: where theirs met there was an edge.
        let together = handle.map_or(0.0, |r| 1.0 - part_of(r.left() - plate.right(), SLIT, 20.0));
        if together < 1.0 {
            shade(p, &plate_line, 1.0 - together);
            if let Some(line) = &handle_line {
                // (Not on the plate, which is seen through.)
                shade(&p.with_clip_rect(Rect::everything_right_of(plate.right())), line, 1.0 - together);
            }
        }
        if let Some(r) = handle.filter(|_| together > 0.0) {
            shade(p, &d.outline(plate.union(r), [CORNER; 4]), together);
        }
        self.plate(p, d, &plate_line);
        let beside = pos2(plate.left() + LEFT + faces, plate.top() + closed * 0.5);
        self.faces(p, beside);
        self.words(p, &b, plate, faces, closed);
        if let (Some(line), Some(r), Some((label, handle))) = (handle_line, handle, grip) {
            let fill = theme::mix(theme::accent(), theme::accent_hover(), self.warm.at);
            paint::fill_convex(p, &line, |_| fill);
            let top = r.center().y - (label.size().y + 22.0) * 0.5;
            widgets::icon(p, pos2(r.center().x, top + 9.0), handle.icon, 19.0, theme::on_accent());
            p.galley(pos2(r.center().x, top + 22.0), label, theme::on_accent());
        }
        let mark = pos2(plate.right() - 20.0, plate.top() + (closed - b.closed) * 0.5 + NAME_LINE * 0.5);
        self.mark(p, mark);
        self.plan = Plan {
            plate,
            corners,
            handle: handle.filter(|_| self.says.handle.is_some()),
            close: Rect::from_center_size(mark, Vec2::splat(32.0)).intersect(plate),
        };
    }

    fn plate(&self, p: &Painter, d: &Dress, line: &[Pos2]) {
        match d.tone {
            // What is behind is Windows' to draw, under this: only the edge's light, and as good as nothing that takes the pointer.
            Some(_) => {
                paint::fill_convex(p, line, |_| Color32::from_rgba_premultiplied(0, 0, 0, 2));
                if d.rim > 0.0 {
                    rim(p, line, 1.0, |n| d.rim * (0.22 + 0.78 * (-0.5 * n.x - 0.86 * n.y).max(0.0)));
                } else {
                    rim(p, line, 1.0, |_| 0.1);
                }
            }
            None => {
                paint::fill_convex(p, line, |_| theme::ink_850());
                rim(p, line, 1.0, |_| 0.1);
            }
        }
    }

    fn faces(&self, p: &Painter, end: Pos2) {
        match &self.says.faces {
            Faces::N4n0 => shared_marks::n4n0_face(p, end - vec2(FACE, 0.0), FACE),
            Faces::Group { picture, name } => {
                let r = Rect::from_center_size(end - vec2(FACE, 0.0), Vec2::splat(2.0 * FACE));
                self.face(p, r, picture, name);
            }
            Faces::People(all) => {
                let several = all.len() > 1;
                for (i, face) in all.iter().enumerate() {
                    let behind = (all.len() - 1 - i) as f32;
                    let c = end - vec2(FACE + behind * FACE * FACE_STEP, 0.0);
                    if several {
                        p.circle_filled(c, FACE + 2.5, theme::ink_900());
                    }
                    self.face(p, Rect::from_center_size(c, Vec2::splat(2.0 * FACE)), &face.picture, &face.name);
                    dot(p, c, face);
                }
            }
        }
    }

    /// Their initial, and their picture over it once it is there.
    fn face(&self, p: &Painter, r: Rect, picture: &str, name: &str) {
        let seen = self.seen.get(picture);
        let there = seen.map_or(0.0, |s| part_of(self.age - s.since, 0.0, CROSS));
        if there < 1.0 {
            p.circle_filled(r.center(), FACE, theme::ink_900());
            widgets::avatar(p, r, None, name);
        }
        if let Some(seen) = seen {
            let mut p = p.clone();
            p.multiply_opacity(there);
            widgets::avatar(&p, r, Some(&seen.texture), name);
        }
        paint::ring(p, r.center(), FACE - 0.5, 1.0, theme::white(0.14));
    }

    fn words(&self, p: &Painter, b: &Block, plate: Rect, faces: f32, closed: f32) {
        let open = self.opens.at.clamp(0.0, 1.0);
        let x = plate.left() + LEFT + faces + 12.0;
        let top = plate.top() + (closed - b.closed) * 0.5;
        // One gives way to the other where they differ.
        let two = |pair: &[Arc<Galley>; 2], x: f32, y: [f32; 2], there: f32| {
            let y = y[0] + (y[1] - y[0]) * open;
            let same = pair[0].rows.len() == pair[1].rows.len() && !pair[0].elided;
            for (i, share) in [(0, if same { 1.0 } else { 1.0 - open }), (1, if same { 0.0 } else { open })] {
                if share * there > 0.004 {
                    let mut p = p.clone();
                    p.multiply_opacity(share * there);
                    p.galley(pos2(x, y), pair[i].clone(), theme::fg());
                }
            }
        };
        two(&b.name, x, [top; 2], 1.0);
        let under = [top + b.name[0].size().y, top + b.name[1].size().y];
        let there = part_of(self.age - self.changed, 0.0, CROSS);
        let sign = |icon: &'static str, share: f32| {
            let y = under[0] + (under[1] - under[0]) * open + WORDS_LINE * 0.5;
            let mut p = p.clone();
            p.multiply_opacity(share);
            widgets::icon(&p, pos2(x + SIGN * 0.5, y), icon, SIGN, theme::fg_2());
        };
        if !self.says.line.is_empty() {
            sign(self.says.icon, there);
            two(&b.line, x + SIGN_ROOM, under, there);
        }
        if let Some((line, icon)) = self.before.as_ref().filter(|(line, _)| there < 1.0 && !line.is_empty()) {
            let room = b.width - SIGN_ROOM;
            sign(icon, 1.0 - there);
            two(&[self.says.lines, 6].map(|rows| laid(p, line_txt(line), room.max(40.0), rows)), x + SIGN_ROOM, under, 1.0 - there);
        }
    }

    /// N4N0's mark, and the × in its place while the card is pointed at.
    fn mark(&self, p: &Painter, c: Pos2) {
        let cross = part_of(self.opens.at, 0.2, 0.6);
        if cross < 1.0 {
            n4n0_logo::paint(p, Rect::from_center_size(c, n4n0_logo::size_for_width(14.0)), theme::alpha(theme::mark(), 0.86 * (1.0 - cross)));
        }
        if cross > 0.0 {
            if self.close.at > 0.01 {
                p.circle_filled(c, 11.0, theme::white(0.16 * self.close.at.min(1.0)));
            }
            widgets::icon(p, c, icons::X, 13.0, theme::alpha(theme::fg(), cross));
        }
    }
}

/// Their status, at the foot of their picture.
fn dot(p: &Painter, c: Pos2, face: &Face) {
    let Some(status) = face.status else { return };
    let (r, at) = (FACE * 0.3, c + Vec2::splat(FACE * 0.7));
    p.circle_filled(at, r + 2.5, theme::ink_900());
    p.circle_filled(at, r, shared_marks::status_color(status));
}

/// The outward direction at each corner of `line`.
fn outwards(line: &[Pos2]) -> Vec<Vec2> {
    let n = line.len();
    (0..n)
        .map(|i| {
            let (a, b, c) = (line[(i + n - 1) % n], line[i], line[(i + 1) % n]);
            let (e1, e2) = ((b - a).normalized(), (c - b).normalized());
            // (Clockwise on screen.)
            (vec2(e1.y, -e1.x) + vec2(e2.y, -e2.x)).normalized()
        })
        .collect()
}

/// White along the inside of `line`, `strength` of it by which way that side looks.
fn rim(p: &Painter, line: &[Pos2], wide: f32, strength: impl Fn(Vec2) -> f32) {
    bands(p, line, &[(0.5, 0.0), (0.0, 1.0), (-wide, 1.0), (-wide - 0.6, 0.0)], |n, share| theme::white((strength(n) * share).clamp(0.0, 1.0)));
}

/// The shadow a piece throws, around it alone: under a plate that is seen through it would only make it darker.
fn shade(p: &Painter, line: &[Pos2], strength: f32) {
    const SPREAD: f32 = 18.0;
    const LOW: f32 = 4.0;
    // Out from the edge, where there is `share` of it.
    let steps: Vec<(f32, f32)> = (0..=9).map(|i| i as f32 * SPREAD / 9.0).map(|x| (x, x)).collect();
    bands(p, line, &steps, |n, x| {
        let from = (x - n.y * LOW + 1.0) / SPREAD;
        theme::black(0.24 * strength * (1.0 - from.clamp(0.0, 1.0)).powi(2) * if x >= SPREAD { 0.0 } else { 1.0 })
    });
}

/// Rings around `line`, each so far out of it, in a colour by the side they are on and their second number, blended from one to the next.
fn bands(p: &Painter, line: &[Pos2], rings: &[(f32, f32)], color: impl Fn(Vec2, f32) -> Color32) {
    let out = outwards(line);
    let n = line.len() as u32;
    let mut mesh = egui::Mesh::default();
    for (far, value) in rings {
        for (at, way) in line.iter().zip(&out) {
            mesh.colored_vertex(*at + *way * *far, color(*way, *value));
        }
    }
    for ring in 0..rings.len() as u32 - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (a, b, c, e) = (ring * n + i, ring * n + j, (ring + 1) * n + i, (ring + 1) * n + j);
            mesh.indices.extend_from_slice(&[a, b, e, a, e, c]);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests;
