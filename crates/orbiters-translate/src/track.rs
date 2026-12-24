//! Lines followed from look to look, so that a translation stays put: a line seen again (same text, about the same
//! place in the world) refines its place a little at a time; a line not found again where the eye could see it goes; a
//! line out of view stays where it was for a while (it is anchored to the world: looking back finds it there).
//!
//! Places are in the anchor space of [`crate::motion`], which moves with VRChat's world as the person walks and turns with
//! the sticks. What that estimate gets wrong shows when a look finds followed lines again somewhere else: all lines then
//! move by what those re-readings agree on ([`Tracker::update`]'s re-anchoring), which keeps a translation on its sign
//! after walking with a stick.
//!
//! Covered pixels and peripheral views cannot confirm the words. World tracks request a strict stereo reread after
//! twenty visible seconds. An overdue check alone never withdraws the row. Known time offscreen does not use this budget.
//! Missing OCR and disproving the source are distinct observations.

use crate::geometry::{self, add, normalized, scale, sub, V3};
use crate::paint::Room;
use crate::place::Placed;

/// What a flat picture shows round a line and in its box ([`crate::pipeline::clear_room`]), in the box's heights.
#[derive(Clone, Copy, Debug)]
pub struct Clear {
    /// Free straight above and below it; and along it with what is then free above and below all of that.
    pub near: Room,
    pub wide: Room,
    /// Free within its box before its letters begin, from the top and from the bottom.
    pub letters: [f32; 2],
    /// How much of its box something else takes, from the top and from the bottom (0: nothing).
    pub others: [f32; 2],
}

/// A line of the room no look read more surely than this, in both eyes, is as often another line: it is not shown yet.
const WORLD_SURE: f32 = 0.8;
/// Read at least this surely, one look at a row is enough beside a settled row of its sign.
const VOUCHED_SURE: f32 = 0.85;
/// Read this surely in both eyes, a line of at least [`FIRST_LETTERS`] letters is shown after one look (the ruler, batch 1235: of 103
/// such first readings one was wrong, three letters long; of the 21 less sure ones seven were).
pub(crate) const FIRST_SURE: f32 = 0.97;
const FIRST_LETTERS: usize = 4;

/// Looks in a row a line may be missed where it should be seen before it can go.
pub const MISSES: u32 = 2;
/// And how long it must have gone unconfirmed then, seconds (two looks at the fastest pace are 0.7 s).
pub const MISS_S: f64 = 1.2;
/// After the sticks moved the player since a line was confirmed, its cover may be off its text until a look finds the
/// text again and re-anchors: it may not be found where it should be for this long before it goes (the sandbox: a
/// cover moved off its sign by a short stick turn went after 1.2 s, before the sign was read again).
pub const MOVED_MISS_S: f64 = 3.0;
/// The board replay had 1.0-2.2 s between most of its final in-view looks.
/// Give a settled world row two ordinary 1.5 s reads from the first contradiction.
const SETTLED_MISS_S: f64 = 3.0;
const SOURCE_RECHECK_S: f64 = 20.0;
const INCONCLUSIVE_S: f64 = 10.0;
pub(crate) const PROVISIONAL_S: f64 = 8.0;

/// Seconds a line off the screen stays (looking away and back within this finds it where it was).
pub const OUT_OF_VIEW_S: f64 = 6.0;
/// Seconds a line on screen but outside the part read stays unconfirmed.
pub const UNCONFIRMED_S: f64 = 20.0;
/// Off screen longer than this (seconds), a line is drawn at once on its return but looked at again under its label
/// ([`Track::returned`]); back sooner (a glance aside), it is drawn confirmed as it was, with no dip: signs do not change in a
/// glance (orchestrator 2026-12-06: a whole board dipping on every glance back is visible).
pub const RECHECK_AWAY_S: f64 = 10.0;
/// How much of a new measurement a known line takes.
const FOLLOW: f32 = 0.35;
/// Seconds a text found to move with the head (VRChat's notices, another app's overlay) is left alone.
pub const HEAD_LOCKED_S: f64 = 60.0;
/// A world row whose words were only ever read within this many seconds of their first read: a short-lived text, as far as
/// anything tells (a VRChat or SteamVR notice read while the head stayed still looks like a sign on the world).
pub const SHORT_LIVED_S: f64 = 10.0;
/// Such a row's first source check is due this long after its words were last read, not [`SOURCE_RECHECK_S`].
pub const SHORT_RECHECK_S: f64 = 4.0;
/// And it goes once its words have gone this long unread. Its own label covers them, so only a source check reads them, and
/// a check needs a still head with the row in the middle of the view: batch 1213, a notice's line ("Starting: OVR Advanced
/// Settings") stayed 3.5 minutes over the place where the notice had been, its first check tried after 3 minutes and unproved.
pub const SHORT_UNCONFIRMED_S: f64 = 12.0;
/// Before that, from this long unread, the check no longer waits for a still head, nor for the row to be in the middle of the
/// view: the words are looked at while the person walks or turns, so that a sign's line never goes with its words still there.
pub const SHORT_URGENT_S: f64 = 6.0;
/// Between two such checks of one row that could not see its words.
const URGENT_RETRY_S: f64 = 1.5;
/// So many of them in a row that find no words, and a line read for a moment only goes as a notice does.
const EMPTY_OPENINGS: u8 = 3;
/// The net: no line is kept, whatever kept it (covered, masked, at the edge, checks unproved), once its words have gone this
/// long unread. A row restored by a read of its words keeps its identity ([`Tracker`]'s dormant rows).
pub const UNCONFIRMED_MOST_S: f64 = 90.0;
/// Unread for half of that, a line's words are looked at whatever the head does, as [`SHORT_URGENT_S`] does for a possible
/// notice: a person who never stops moving gives no quiet moment for the ordinary checks.
pub const URGENT_S: f64 = 45.0;
/// Visible, unchanged source checks grow from [`SOURCE_RECHECK_S`] to at most this, so that a still sign whose checks succeed
/// is read again well within [`UNCONFIRMED_MOST_S`] (with room for two inconclusive tries, 10 and 20 s apart).
const RECHECK_MOST_S: f64 = 40.0;

/// This many settled lines on one plane, near each other, are a sign.
const SIGN_LINES: usize = 6;

/// Read again at its place in the room from another direction: a sign does, a notice comes along with the eyes. Each view is
/// its middle in the room and in the eye's space.
fn stands_in_the_room(first: (V3, V3), now: (V3, V3)) -> bool {
    let (a, b) = (geometry::norm(first.1), geometry::norm(now.1));
    if a.min(b) < 0.1 { return false; }
    let turned = (geometry::dot(first.1, now.1) / (a * b)).clamp(-1.0, 1.0).acos();
    turned >= 5_f32.to_radians() && geometry::norm(sub(now.0, first.0)) < 0.5 * turned * b
}

/// Two lines written on the same sign, as far as their places tell: one plane, near each other.
fn one_sign(a: &Placed, b: &Placed) -> bool {
    let apart = sub(b.centre(), a.centre());
    let faces = geometry::axis(&a.pose, 2);
    geometry::norm(apart) < (0.5 * a.distance).max(1.5)
        && geometry::dot(faces, geometry::axis(&b.pose, 2)) > 25_f32.to_radians().cos()
        && geometry::dot(apart, faces).abs() < (0.03 * a.distance).max(0.1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    pub background: [u8; 3],
    pub text: [u8; 3],
}

/// A letter whose upper and lower ink edges were independently visible along
/// the read run, in fractions of the fitted source rectangle from its top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterBody {
    /// An isolated optical glyph, or the whole run when the strokes join.
    pub letter: Option<char>,
    pub top: f32,
    pub bottom: f32,
}

/// A line read in one look and placed in the room.
#[derive(Clone, Debug)]
pub struct Sighting {
    pub text: String,
    pub confidence: f32,
    /// Its letters and how sure each is; empty: all as sure as the line.
    pub letters: Vec<crate::spelling::Letter>,
    pub placed: Placed,
    pub colours: Colours,
    /// The stereo source already includes the whole visible word and its edge feather.
    pub ink_bounded: bool,
    /// Clear space measured immediately before the word, in metres. Only its background cover can use it.
    pub leading_room: f32,
    pub letter_body: Option<LetterBody>,
    /// On a flat picture: the rectangles round its box with nothing else on them ([`crate::pipeline::clear_room`]).
    pub clear: Option<Clear>,
    /// Grey samples of a ring around the line, to tell later whether its surroundings changed.
    pub context: Vec<f32>,
    /// Its middle in the eye's own space (where it is before the eye, whichever way the head looks).
    pub in_eye: V3,
}

/// What a look could tell about a line already followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Its place was in the part of the eye read, uncovered: it should have been found if still there.
    Open,
    /// Under its own translation: only its surroundings could be compared.
    Covered { changed: bool },
    /// The words are partly outside the read, or a returned line is still behind its own mask.
    /// Neither is evidence against an established track.
    Masked,
    /// On screen, but outside the part read (or under another of our overlays): nothing to tell.
    Edge,
    /// Off the screen: behind or beside the eye.
    Away,
}

/// What a look's following did beyond the lines themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Followed {
    /// All lines moved by this (anchor space): the world was not where the motion estimate had it. After a turn about
    /// the head (`turned`), what was left once that turn was undone.
    pub moved: Option<V3>,
    /// All lines first turned by this, radians about the vertical through `about` (the head at the look): a stick turn
    /// misjudged. A turn error moves each line by its own amount (more the further it is, and the other way behind):
    /// one shift for all, as before 0.3.5-dev.54, set the lines looked at right and left the others off.
    pub turned: Option<f32>,
    pub about: V3,
    /// Lines found again that agreed on it.
    pub agreeing: usize,
    /// It was only measured ([`Tracker::hold_anchors`]): the lines did not move.
    pub held: bool,
}

#[derive(Clone, Debug)]
pub struct Track {
    /// Delay tier that actually uncovered this row, including later increases required by the mirror.
    pub mirror_delay_step: u8,
    /// Capture time, interval until the next attempt, and eye position at an inconclusive opening.
    pub inconclusive_opening: Option<(f64, f64, V3)>,
    pub source_strokes: Option<Box<crate::pipeline::SourceStrokes>>,
    pub id: u64,
    /// What its looks read, joined (a world row).
    pub spelling: crate::spelling::Spelling,
    /// One look was enough: both eyes read it alike and very surely, or surely and right by a settled row of its sign (the sign
    /// stands still then, and the neighbour's label can hide this row from the next look on).
    pub vouched: bool,
    /// The text as read (the best read so far), and its key for the translation cache.
    pub text: String,
    pub key: String,
    pub confidence: f32,
    pub placed: Placed,
    pub colours: Colours,
    pub context: Vec<f32>,
    pub first: f64,
    /// Last read: its words themselves (covered by its translation, unchanged surroundings keep it but are no sighting of the
    /// words: batch 1207 review, a board's letters changed under an unchanged border were kept for good).
    pub last_seen: f64,
    /// Time of this identity's first painted quad, on the source check clock.
    pub first_shown_at: Option<f64>,
    /// Earliest confirmed-uncovered miss since these words were last read. A delayed look supplies no evidence.
    pub first_failed_check: Option<f64>,
    /// Visible, unchanged source checks grow from 20 s to at most two minutes.
    pub check_interval: f64,
    /// Earliest retry after an inconclusive attempt to uncover this source.
    pub retry_after: f64,
    /// One follow-up turn after a clean opening in which the source could not be read.
    pub retry_open: bool,
    /// Last on screen.
    pub in_view: f64,
    /// [`Tracker::moved`] when it was last confirmed.
    pub moved_at: [f32; 2],
    /// Its middle in the eye's space when last read ([`Sighting::in_eye`]).
    pub in_eye: V3,
    pub sightings: u32,
    pub misses: u32,
    pub first_miss: f64,
    /// First read while the sticks moved the player ([`Tracker::moving`]): its place was as unsure as the world's then.
    pub born_moving: bool,
    /// Back on screen after it was off it ([`Seen::Away`]) longer than [`RECHECK_AWAY_S`], not yet read again there. Drawn at once (on its words from the first
    /// frame back, the look-away gain of batch 1206), but unconfirmed: the reader looks under its label ([`Seen::Open`]: the
    /// overlay hides it for that look) and a read of its words confirms it; not found in [`MISSES`] looks, it goes, so a label
    /// shows over words that changed or went, or through something now in front, that long at most (batch 1207 review: kept
    /// alive 90 s by an unchanged border; orchestrator 2026-12-06: drawn at once, confirmed within a short budget).
    pub returned: bool,
    /// A differing source read once at this position. A second clean read must agree.
    pub pending_source: Option<String>,
    /// Failed attempts to see beneath this label since its source was last confirmed.
    pub unverified_peeks: u8,
    /// A world overlay needs independent reads of the same words before covering them.
    pub world_source: bool,
    pub ink_bounded: bool,
    /// Clear space measured immediately before the word, in metres. Only its background cover can use it.
    pub leading_room: f32,
    pub letter_body: Option<LetterBody>,
    /// [`Sighting::clear`] as its last two reads had it: what passes before a sign once (a star, a hand) takes no room from it.
    pub clear: [Option<Clear>; 2],
    /// A fast capture confirmed the words but needs a quiet look for their pose.
    pub needs_still: bool,
    /// Its middle when first read: in the room (moved with the anchors since), and in the eye's space.
    pub first_view: (V3, V3),
    /// Something shows it to be written on the world, not a notice before the eyes ([`stands_in_the_room`], [`one_sign`]).
    pub on_world: bool,
    /// When it was last out of sight ([`Seen::Away`]).
    pub away_at: f64,
    /// Looks in a row under its hidden label that found no words, without a proof that they are gone.
    pub empty_openings: u8,
}

impl Track {
    /// A neighbouring provisional reading cannot spend this row's first quiet
    /// period, or bypass a longer wait after an inconclusive opening.
    pub(crate) fn can_lend_cover(&self, now: f64) -> bool {
        self.first_shown_at.is_some_and(|shown| now >= shown + SOURCE_RECHECK_S)
            && now >= self.last_seen + SOURCE_RECHECK_S && now >= self.retry_after
    }

    /// Its words must be looked at now ([`SHORT_URGENT_S`]).
    pub fn urgent(&self, now: f64) -> bool {
        let unread = now - self.last_seen;
        if !self.world_source || !self.settled() { return false; }
        if self.passing() {
            unread >= SHORT_URGENT_S && self.inconclusive_opening.is_none_or(|(at, _, _)| now >= at + URGENT_RETRY_S)
        } else {
            // Spaced as the ordinary checks are: a line whose words cannot be made out does not blink on and on. One read for
            // a moment only is looked at as soon as a notice: a message in the world that went takes its label along.
            unread >= if self.short_lived() { SHORT_URGENT_S } else { URGENT_S } && now >= self.retry_after
        }
    }

    pub fn wants_peek(&self, now: f64) -> bool {
        if self.urgent(now) { return true; }
        let interval = if self.short_lived() { SHORT_RECHECK_S.min(self.check_interval) } else { self.check_interval };
        now >= self.retry_after && (self.returned || (self.world_source && now >= self.last_seen + interval))
    }

    /// Its words were only ever read within [`SHORT_LIVED_S`] of their first read (a world row only: the desktop reads every
    /// line's words at every look).
    pub fn short_lived(&self) -> bool {
        self.world_source && self.last_seen - self.first < SHORT_LIVED_S
    }

    /// As far as anything tells, it may be a notice: read only for a moment, and nothing shows it to be on the world. Until
    /// 0.3.17-nightly.33 every row read only for a moment was taken for one, so a sign's lines went after 12 s in front of a
    /// person walking or turning: their own labels cover them, and a check needs a still head.
    pub fn passing(&self) -> bool {
        self.short_lived() && !self.on_world
    }

    /// Its words have gone unread longer than any line is kept: [`SHORT_UNCONFIRMED_S`] for a world row that may be a
    /// notice, [`UNCONFIRMED_MOST_S`] for any other.
    pub fn unconfirmed_too_long(&self, now: f64) -> bool {
        let unread = now - self.last_seen;
        // A message in the world that went: read for a moment only, and its place looked at again and again without a word.
        let went = self.short_lived() && self.empty_openings >= EMPTY_OPENINGS;
        // Nothing could look at it while it was out of sight: back in view, its words get the time to be looked at.
        unread > if self.passing() || went { SHORT_UNCONFIRMED_S } else { UNCONFIRMED_MOST_S } && now - self.away_at > SHORT_URGENT_S
    }

    /// The words were looked for under the hidden label and not found, which does not yet prove them gone.
    pub(crate) fn found_empty(&mut self, now: f64, eye: V3) {
        self.first_failed_check = None;
        self.empty_openings = self.empty_openings.saturating_add(1);
        self.inconclusive(now, eye);
        if self.short_lived() && self.empty_openings < EMPTY_OPENINGS { self.retry_after = now + URGENT_RETRY_S; }
    }

    pub(crate) fn new_check_view(&self, eye: V3) -> bool {
        let Some((_,_,prior)) = self.inconclusive_opening else { return false; };
        let centre = self.placed.centre();
        let old = sub(prior,centre);
        let new = sub(eye,centre);
        let (a,b) = (geometry::norm(old),geometry::norm(new));
        if a.min(b) <= 0.001 { return false; }
        // A 25% change in projected scale, or a 10 degree change in viewing direction
        // changes the sampling of these strokes. A stationary turn about the eye does neither.
        a.max(b) >= 1.25*a.min(b) || geometry::dot(old,new) < a*b*10_f32.to_radians().cos()
    }

    pub(crate) fn wants_peek_from(&self, now: f64, eye: V3) -> bool {
        self.wants_peek(now) || self.inconclusive_opening.is_some_and(|(at,_,_)|
            now >= at + INCONCLUSIVE_S && self.new_check_view(eye))
    }

    pub fn failed_world_opening(&mut self, now: f64, eye: V3, copied: bool) {
        if copied {
            self.unverified_peeks = self.unverified_peeks.saturating_add(1);
            self.mirror_delay_step = self.mirror_delay_step.saturating_add(1).min(3);
        }
        self.inconclusive(now,eye);
    }

    pub(crate) fn inconclusive(&mut self, now: f64, eye: V3) {
        let previous = if self.new_check_view(eye) { INCONCLUSIVE_S } else {
            self.inconclusive_opening.map_or(INCONCLUSIVE_S,|(_,interval,_)| interval)
        };
        let next = (2. * previous).min(120.);
        self.inconclusive_opening = Some((now,next,eye));
        self.retry_after = now + next;
        self.retry_open = false;
    }

    /// Back-to-back samples can differ in framing or exposure. A provisional row gets
    /// at most two targeted turns in its eight-second lifetime. An established row gets
    /// one immediate retry, then yields for three seconds. Ordinary reads always count.
    pub fn attempted_focus(&mut self, now: f64) {
        if self.settled() {
            self.retry_open = !self.retry_open;
            self.retry_after = if self.retry_open { now } else { now + SETTLED_MISS_S };
        } else {
            self.retry_after = if self.retry_after <= self.last_seen { now } else { f64::INFINITY };
        }
    }

    /// Seen enough to be drawn: twice, or once with its distance measured by both eyes. Once is not enough for a line first
    /// read while the sticks moved (its place may be half a metre off, and a label drawn there covers nothing it could be read
    /// again by: batch 1206's near board kept such twins of "Chairs" and "Pickups" beside the board for minutes), nor for a
    /// single letter (the board's sliders read once as "三", shown as "3" for minutes): read twice, they are drawn.
    pub fn settled(&self) -> bool {
        if self.world_source && crate::spelling::not_a_language(&self.key) { return false; }
        self.vouched || (self.sightings >= 2 && (!self.world_source || self.confidence >= WORLD_SURE)) || (!self.world_source && self.placed.measured && !self.born_moving && self.key.chars().filter(|c| !c.is_whitespace()).count() > 1)
    }
}

/// A line's text as the cache knows it: spaces collapsed, ends trimmed, full-width forms as they are.
pub fn key(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How alike two lines read: 1 for the same letters, from the longest common subsequence.
pub fn alike(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().filter(|c| !c.is_whitespace()).collect(), b.chars().filter(|c| !c.is_whitespace()).collect());
    if a.is_empty() || b.is_empty() {
        return if a == b { 1.0 } else { 0.0 };
    }
    let mut row = vec![0u16; b.len() + 1];
    for &x in &a {
        // What the row above had one column before.
        let mut corner = 0;
        for (j, &y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y { corner + 1 } else { above.max(row[j]) };
            corner = above;
        }
    }
    2.0 * row[b.len()] as f32 / (a.len() + b.len()) as f32
}

use crate::spelling::same_line;

/// Whether two keys are one line's: the same, or read a little differently.
fn one_line(a: &str, b: &str) -> bool {
    a == b || alike(a, b) >= 0.75
}

/// Stereo depth and anchor error limit position matching. Beyond a quarter metre one line alone
/// cannot identify the sign, even when the world estimate is very uncertain.
fn tolerance(a: &Placed, b: &Placed, error: [f32; 2]) -> f32 {
    let distance = a.distance.max(b.distance);
    (0.06 + 0.06 * distance + error[0].hypot(error[1] * distance)).min(0.25)
}

/// Positive stereo evidence about the lettering occupying the old row. A long replacement
/// can share its start with a short one even when their centres are far apart.
pub(crate) fn occupies_row(old: &Placed, new: &Placed) -> bool {
    let delta = sub(new.centre(), old.centre());
    let along = geometry::dot(delta, geometry::axis(&old.pose, 0)).abs();
    let across = geometry::dot(delta, geometry::axis(&old.pose, 1)).abs();
    let depth = geometry::dot(delta, geometry::axis(&old.pose, 2)).abs();
    let overlap = 0.5 * (old.width + new.width) - along;
    overlap >= 0.5 * old.width.min(new.width) && across < 0.45 * old.height.min(new.height)
        && depth < 0.25 && geometry::dot(geometry::axis(&old.pose, 0), geometry::axis(&new.pose, 0)) > 15_f32.to_radians().cos()
}

/// A blend of two placements: `t` of the way from `a` to `b`.
pub fn blend(a: &Placed, b: &Placed, t: f32) -> Placed {
    let c = geometry::lerp(a.centre(), b.centre(), t);
    let z = normalized(geometry::lerp(geometry::axis(&a.pose, 2), geometry::axis(&b.pose, 2), t));
    let x0 = geometry::lerp(geometry::axis(&a.pose, 0), geometry::axis(&b.pose, 0), t);
    let x = normalized(sub(x0, scale(z, geometry::dot(x0, z))));
    let y = geometry::cross(z, x);
    Placed {
        pose: geometry::from_axes(x, y, z, c),
        width: a.width + (b.width - a.width) * t,
        height: a.height + (b.height - a.height) * t,
        measured: a.measured || b.measured,
        distance: a.distance + (b.distance - a.distance) * t,
    }
}

#[derive(Default)]
pub struct Tracker {
    pub(crate) world_reads: bool,
    /// Where this look read lines whose label would lie on the edge of one not surely read yet: they wait for the second look.
    pub(crate) wait: Vec<V3>,
    pub tracks: Vec<Track>,
    next: u64,
    // Invisible, previously established rows. A new complete stereo read can reuse the ID immediately.
    dormant: Vec<Track>,
    /// How far the sticks moved the player so far, all told (metres walked, radians turned: [`crate::motion`]), set by
    /// the caller before each look. A line found again elsewhere moves all lines only as far as that motion since it was
    /// confirmed can have been misjudged: standing still, the same text a metre away is another sign.
    pub moved: [f32; 2],
    /// Re-anchoring is measured but not done (a development switch, to measure how far lines slide without it).
    pub hold_anchors: bool,
    /// The eyes anchor already corrected the world transform for this look.
    pub eyes_registered: bool,
    /// Change of the eye pose over the photographed game/overlay timing difference.
    pub capture_motion: Option<geometry::M34>,
    /// Texts found to move with the head, and until when they are left alone.
    pub head_locked: Vec<(String, V3, f64)>,
    /// The sticks moved the player during this look's picture or just before: VRChat shows its motion a little after
    /// the sticks are read, so where lines are found then says nothing reliable of where the world is (in the sandbox a
    /// look during a turn moved every line 24 cm one way, and the next look 57 cm back). No re-anchoring then.
    pub moving: bool,
    /// Estimated translation and angular standard deviations, metres and radians.
    pub anchor_error: [f32; 2],
    /// The head at this look (anchor space), set by the caller: a turn misjudged is undone about it.
    pub head: Option<V3>,
    /// One picture, places exact (the desktop: VRChat's window read as both eyes, nothing measured): a line read again is where it was read, not
    /// part of the way there; and a line not found near where it was is the line of the same text elsewhere in view, when it alone has that text in
    /// the look and among the lines followed (the view turned faster than its translation was followed). Before (batch 1130 M round 12), it was a new
    /// line that showed two looks later while the old one stayed where its text had been.
    pub snap: bool,
    /// How long a line out of view is kept (seconds); [`OUT_OF_VIEW_S`] when `None`. The desktop keeps them a minute: its lines lie in the world as exactly
    /// as the view's turn is measured (batch 1206), so turning back finds each where it was, translated, with no new look.
    pub away_s: Option<f64>,
    /// The line whose label this look hid to read its words uncovered (set by the caller for that look): its read
    /// replaces where it was.
    pub verified_rows: Vec<u64>,
    /// Lines that went because their words went unread too long ([`Track::unconfirmed_too_long`]): id and seconds unread,
    /// for the log (taken by the caller).
    pub expired: Vec<(u64, f64)>,
}

/// The signed angle about up (+Y) from `a` to `b`, seen from `about`, in the horizontal plane; `None` too near it.
fn yaw_between(about: V3, a: V3, b: V3) -> Option<f32> {
    let (a, b) = (sub(a, about), sub(b, about));
    let (la, lb) = ((a[0] * a[0] + a[2] * a[2]).sqrt(), (b[0] * b[0] + b[2] * b[2]).sqrt());
    (la > 0.3 && lb > 0.3).then(|| (a[2] * b[0] - a[0] * b[2]).atan2(a[0] * b[0] + a[2] * b[2]))
}

impl Tracker {
    /// On a verified hide, an exact reread overlapping the original piece of
    /// lettering belongs to this crop even when the old pose missed a word end.
    pub(crate) fn same_uncovered_row(&self, t: &Track, sight: &Sighting) -> bool {
        let p = &sight.placed;
        let delta = sub(p.centre(), t.placed.centre());
        sight.placed.measured && same_line(&t.key, &key(&sight.text))
            && geometry::norm(delta) < tolerance(&t.placed, p, self.anchor_error)
            && geometry::dot(delta, geometry::axis(&t.placed.pose, 1)).abs() < 0.45 * p.height.min(t.placed.height)
            && geometry::dot(delta, geometry::axis(&t.placed.pose, 0)).abs() + 0.5 * p.height.min(t.placed.height) < 0.5 * (p.width + t.placed.width)
    }

    /// A remembered spelling can adjudicate a fresh near-match in the same footprint
    /// after a miss. Dormant rows remain ineligible for display and scheduled checks.
    pub(crate) fn known_rows(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().chain(&self.dormant)
    }

    pub(crate) fn forget_rows(&mut self) {
        self.tracks.clear();
        self.dormant.clear();
    }

    /// Stereo reads, including words the owner already understands, can disprove a source.
    /// Clipped rows and rows still under any overlay cannot vote. A simultaneous exact
    /// reading of the original words makes the association ambiguous.
    fn discard_disproved(&mut self, sightings: &[Sighting], other: &[Sighting], seen: &dyn Fn(&Track) -> Seen) {
        let keep = |t: &Track| {
            if !t.world_source { return true; }
            let mut changed = false;
            for s in sightings.iter().chain(other).filter(|s| occupies_row(&t.placed, &s.placed)) {
                if same_line(&t.key, &key(&s.text)) { return true; }
                changed = true;
            }
            !changed || seen(t) != Seen::Open
        };
        self.tracks.retain(&keep);
        self.dormant.retain(keep);
    }

    /// One look's lines. `seen` says, for each line already followed, what this look could tell about it.
    pub fn update(&mut self, now: f64, sightings: Vec<Sighting>, seen: &dyn Fn(&Track) -> Seen) -> Followed {
        self.update_with_other_words(now, sightings, &[], seen)
    }

    /// Lines whose words went unread too long go ([`Track::unconfirmed_too_long`]), whatever a look could tell of them or
    /// whether any look comes at all (a menu over the view pauses the looks: the caller calls this meanwhile). An established
    /// world row is remembered as dormant, so that the next read of its words gives it back its identity at once.
    /// Returns whether any line went.
    pub fn expire(&mut self, now: f64) -> bool {
        let before = self.expired.len();
        let mut i = 0;
        while i < self.tracks.len() {
            if !self.tracks[i].unconfirmed_too_long(now) {
                i += 1;
                continue;
            }
            let t = self.tracks.remove(i);
            self.expired.push((t.id, now - t.last_seen));
            if t.world_source && t.settled() && t.placed.measured {
                if self.dormant.len() == crate::core::MOST_SHOWN { self.dormant.remove(0); }
                self.dormant.push(t);
            }
        }
        self.expired.len() > before
    }

    pub(crate) fn update_with_other_words(&mut self, now: f64, sightings: Vec<Sighting>, other_words: &[Sighting], seen: &dyn Fn(&Track) -> Seen) -> Followed {
        self.expire(now);
        // A provisional read may wait through an intervening ordinary crop or a slow
        // look. The user's long keep applies only after its words have repeated.
        self.tracks.retain(|t| !t.world_source || t.settled() || now - t.last_seen <= PROVISIONAL_S);
        // Text that moves with the head is not on the world (VRChat's notices and loading screen, other apps' overlays):
        // its translation, anchored to the world, stayed after the notice went, covering it so that nothing ever told it
        // was gone (the sandbox, 2026-11-13: "You have joined an Invite instance" shown in French for minutes). Read again
        // at the same place before the eye after the head moved, while its anchor is elsewhere, it is left alone.
        self.head_locked.retain(|(_, _, until)| *until > now);
        //
        // Only a move across the view counts: a far sign's distance from both eyes varies by centimetres a pixel, so
        // standing still it is read again deeper or nearer at the same place before the eye. Before 0.3.5-dev.54 that
        // made a sign 4 m away "move with the head" when read 18 cm deeper, and it was not followed for a minute.
        let head = self.head;
        let across = |a: V3, b: V3| {
            let d = sub(b, a);
            match head {
                Some(h) => {
                    let ray = normalized(sub(b, h));
                    geometry::norm(sub(d, scale(ray, geometry::dot(d, ray))))
                }
                None => geometry::norm(d),
            }
        };
        let mut sightings = sightings;
        // The end of a line that a label or the edge of the part read cuts off is no line of its own ("d posters"): the line waits for a
        // look that reads it whole.
        if self.world_reads {
            sightings.retain(|s| !self.tracks.iter().any(|t| t.world_source && {
                let d = sub(s.placed.centre(), t.placed.centre());
                let along = geometry::dot(d, geometry::axis(&t.placed.pose, 0));
                let across = (geometry::dot(d, d) - along * along).max(0.0).sqrt();
                along.abs() < 0.5 * t.placed.width && across < 0.5 * t.placed.height.min(s.placed.height)
                    && s.placed.width < 0.85 * t.placed.width && crate::spelling::piece_of(&s.text, &t.key)
            }));
        }
        for s in &sightings {
            let k = key(&s.text);
            let radius = 0.03 + 0.02 * s.placed.distance;
            // A second sign can be centred in the eye just like the first. A matching world position is
            // positive evidence for that sign. Diagnose a HUD only across three distinct world positions.
            let same_eye = |t: &&Track| geometry::norm(sub(t.in_eye, s.in_eye)) < radius && same_line(&t.key, &k);
            let world_hit = self.tracks.iter().any(|t| geometry::norm(sub(t.placed.centre(), s.placed.centre())) < tolerance(&t.placed, &s.placed, self.anchor_error) && same_line(&t.key, &k));
            if !world_hit {
                let apart = 0.04 + 0.03 * s.placed.distance;
                let mut previous = self.tracks.iter().filter(same_eye).filter(|t| across(t.placed.centre(), s.placed.centre()) > apart);
                if let Some(first) = previous.next() {
                    if previous.any(|t| across(t.placed.centre(), first.placed.centre()) > apart)
                        && !self.head_locked.iter().any(|(h, eye, _)| *h == k && geometry::norm(sub(*eye, s.in_eye)) < radius) {
                        self.head_locked.push((k, s.in_eye, now + HEAD_LOCKED_S));
                    }
                }
            }
        }
        let locked = &self.head_locked;
        let suppressed = |k: &str, at: V3, distance: f32| locked.iter().any(|(h, eye, _)| h == k && geometry::norm(sub(*eye, at)) < 0.03 + 0.02 * distance);
        sightings.retain(|s| !suppressed(&key(&s.text), s.in_eye, s.placed.distance));
        self.tracks.retain(|t| !suppressed(&t.key, t.in_eye, t.placed.distance));
        let mut followed = if self.moving || self.eyes_registered { Followed::default() } else { self.reanchor(&sightings) };
        followed.held = self.hold_anchors && (followed.moved.is_some() || followed.turned.is_some());
        if !followed.held {
            let turn = followed.turned.map_or(geometry::IDENTITY, |a| crate::motion::turn_about(followed.about, a));
            let by = followed.moved.unwrap_or([0.0; 3]);
            if followed.moved.is_some() || followed.turned.is_some() {
                let correction = geometry::compose(&crate::motion::moved_by(by), &turn);
                // A moving read may already have provisionally placed a copy at the corrected location.
                // Coalesce only when both the independently corrected track and today's measurement agree.
                let resolved: Vec<_> = sightings.iter().filter_map(|s| {
                    let key = key(&s.text);
                    self.tracks.iter().any(|t| t.settled() &&
                        geometry::norm(sub(geometry::apply(&correction, t.placed.centre()), s.placed.centre())) < tolerance(&t.placed, &s.placed, self.anchor_error) && same_line(&t.key, &key))
                        .then_some((key, s.placed))
                }).collect();
                self.tracks.retain(|t| !t.born_moving || t.settled() || !resolved.iter().any(|(k, p)| {
                    geometry::norm(sub(t.placed.centre(), p.centre())) < tolerance(&t.placed, p, self.anchor_error) && same_line(k, &t.key)
                }));
                for t in &mut self.tracks {
                    t.placed.pose = geometry::compose(&correction, &t.placed.pose);
                    t.first_view.0 = geometry::apply(&correction, t.first_view.0);
                }
            }
        }
        let capture_motion = self.capture_motion;
        let uncertain = |p: &Placed| capture_motion.is_some_and(|motion| {
            let at = p.centre();
            geometry::norm(sub(geometry::apply(&motion, at), at)) > 0.24 * p.height
        });
        for t in &mut self.tracks {
            if t.needs_still && t.settled() && !uncertain(&t.placed) {
                t.returned = true;
            }
        }
        if self.world_reads { self.discard_disproved(&sightings, other_words, seen); }
        for s in &sightings {
            let k = key(&s.text);
            let hit = |t: &Track| occupies_row(&t.placed, &s.placed) && same_line(&t.key, &k);
            if self.tracks.iter().any(hit) { continue; }
            if let Some(i) = self.dormant.iter().position(|t| hit(t) && seen(t) == Seen::Open
                && geometry::norm(sub(t.placed.centre(), s.placed.centre())) < tolerance(&t.placed, &s.placed, self.anchor_error)) {
                let mut t = self.dormant.remove(i);
                t.returned = true;
                self.tracks.push(t);
            }
        }
        let mut matched = vec![false; self.tracks.len()];
        let mut fresh = Vec::new();
        let read: Vec<String> = sightings.iter().map(|s| key(&s.text)).collect();
        for s in sightings {
            let k = key(&s.text);
            let alone = self.snap && !self.world_reads && read.iter().filter(|r| **r == k).count() == 1;
            let best = self
                .tracks
                .iter()
                .enumerate()
                .filter(|(i, _)| !matched[*i])
                .filter_map(|(i, t)| {
                    // (How alike they read is worked out only for lines as near.)
                    let d = geometry::norm(sub(t.placed.centre(), s.placed.centre()));
                    if t.world_source {
                        let h = t.placed.height.min(s.placed.height);
                        let w = t.placed.width.min(s.placed.width);
                        let delta = sub(t.placed.centre(), s.placed.centre());
                        // A nearby row is a different source even when it spells the
                        // same thing and is inside the stereo depth error. Also never
                        // edit the words of a covered track from a read beside it.
                        let across = geometry::dot(delta, geometry::axis(&t.placed.pose, 1)).abs();
                        let along = geometry::dot(delta, geometry::axis(&t.placed.pose, 0)).abs();
                        if across > 0.45 * h || along >= 0.5 * (t.placed.width + s.placed.width)
                            || !same_line(&t.key, &k) {
                            return None;
                        }
                        if !t.settled() && (now <= t.last_seen
                            || geometry::dot(delta, geometry::axis(&t.placed.pose, 0)).abs() > 0.3 * w
                            || geometry::dot(geometry::axis(&t.placed.pose, 0), geometry::axis(&s.placed.pose, 0)) < 15_f32.to_radians().cos()
                            || t.placed.height.max(s.placed.height) > 2.0 * h || t.placed.width.max(s.placed.width) > 1.5 * w) { return None; }
                    }
                    let same_spot = t.returned && d <= 0.5 * t.placed.height.max(s.placed.height) && seen(t) == Seen::Open;
                    (d < tolerance(&t.placed, &s.placed, self.anchor_error) && (same_spot || t.world_source || one_line(&t.key, &k))).then_some((i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .or_else(|| {
                    let same: Vec<usize> = self.tracks.iter().enumerate().filter(|(i, t)| !matched[*i] && t.key == k).map(|(i, _)| i).collect();
                    (alone && same.len() == 1 && self.tracks.iter().filter(|t| t.key == k).count() == 1).then(|| (same[0], 0.0))
                });
            match best {
                Some((i, _)) => {
                    matched[i] = true;
                    let t = &mut self.tracks[i];
                    // Similar spelling helps locate a line. Only its actual source can confirm a returned label.
                    if t.returned && seen(t) != Seen::Open {
                        t.in_view = now;
                        continue;
                    }
                    if (t.returned || (t.world_source && t.settled())) && k != t.key && !(t.world_source && same_line(&t.key, &k)) {
                        if t.pending_source.as_ref() != Some(&k) {
                            t.pending_source = Some(k);
                            t.in_view = now;
                            continue;
                        }
                        // A new identity also discards its old painted translation while the new words are translated.
                        self.next += 1;
                        t.id = self.next;
                        t.first_shown_at = None;
                        t.key = k.clone();
                        t.text = s.text.clone();
                        t.confidence = s.confidence;
                        if t.world_source { t.sightings = 1; }
                    }
                    if t.world_source {
                        let letters = if s.letters.is_empty() { crate::spelling::letters_of(&s.text, s.confidence) } else { s.letters.clone() };
                        if !t.spelling.join(&letters) { t.spelling = crate::spelling::Spelling::new(&letters); }
                        let text = t.spelling.text();
                        let k = key(&text);
                        // A line already translated changes its words once two looks in a row have them so.
                        if k == t.key || !t.settled() || t.pending_source.as_ref() == Some(&k) {
                            t.pending_source = None;
                            (t.text, t.key) = (text, k);
                        } else {
                            t.pending_source = Some(k);
                        }
                    } else {
                        t.pending_source = None;
                    }
                    // A measured stereo depth replaces a guess outright.
                    // So does a measured read of its words with its label hidden (a verified peek): under a label at rest no
                    // other sighting comes, and blending kept most of a wrong place (near17g: "Pickups" read 6 cm right
                    // after the turns, its peek at rest read it where it is, the label moved only a third of the way there).
                    let peeked = self.verified_rows.contains(&t.id) && s.placed.measured;
                    let moving_read = self.world_reads && uncertain(&s.placed);
                    let routine_check = peeked && t.world_source && !t.returned && !t.needs_still && t.placed.measured;
                    let follow = if routine_check || (moving_read && t.settled()) {
                        0.0
                    } else if self.snap || peeked || (t.needs_still && !moving_read) || (s.placed.measured && !t.placed.measured) {
                        1.0
                    } else if !s.placed.measured && t.placed.measured {
                        0.1
                    } else {
                        FOLLOW
                    };
                    if follow > 0.0 {
                        t.placed = blend(&t.placed, &s.placed, follow);
                        t.ink_bounded = s.ink_bounded;
                        t.leading_room = s.leading_room;
                        t.letter_body = s.letter_body;
                    }
                    t.needs_still = moving_read;
                    if !t.world_source && s.confidence > t.confidence && t.key != k {
                        // A clearer read of the same line: its translation is asked for anew.
                        t.text = s.text;
                        t.key = k;
                    }
                    t.confidence = t.confidence.max(s.confidence);
                    if !routine_check { t.colours = s.colours; }
                    t.context = s.context;
                    t.clear = [s.clear, t.clear[0]];
                    t.in_eye = s.in_eye;
                    t.on_world |= t.world_source && s.placed.measured && stands_in_the_room(t.first_view, (s.placed.centre(), s.in_eye));
                    if t.world_source && t.settled() && now >= t.last_seen + t.check_interval {
                        t.check_interval = if t.returned || t.first_failed_check.is_some() {
                            SOURCE_RECHECK_S
                        } else {
                            (2.0 * t.check_interval).min(RECHECK_MOST_S)
                        };
                    }
                    t.last_seen = now;
                    t.inconclusive_opening = None;
                    t.first_failed_check = None;
                    t.empty_openings = 0;
                    t.retry_after = now;
                    t.retry_open = false;
                    t.in_view = now;
                    t.moved_at = self.moved;
                    t.sightings += 1;
                    t.misses = 0;
                    t.returned = false;
                    t.unverified_peeks = 0;
                }
                None => fresh.push(Track {
                    first_view: (s.placed.centre(), s.in_eye),
                    on_world: false,
                    away_at: f64::MIN,
                    empty_openings: 0,
                    source_strokes: None,
                    mirror_delay_step: 0,
                    inconclusive_opening: None,
                    id: {
                        self.next += 1;
                        self.next
                    },
                    key: k,
                    vouched: false,
                    spelling: crate::spelling::Spelling::new(&if s.letters.is_empty() { crate::spelling::letters_of(&s.text, s.confidence) } else { s.letters }),
                    text: s.text,
                    confidence: s.confidence,
                    placed: s.placed,
                    colours: s.colours,
                    context: s.context,
                    first: now,
                    last_seen: now,
                    first_shown_at: None,
                    first_failed_check: None,
                    check_interval: SOURCE_RECHECK_S,
                    retry_after: now,
                    retry_open: false,
                    in_view: now,
                    moved_at: self.moved,
                    in_eye: s.in_eye,
                    sightings: 1,
                    misses: 0,
                    first_miss: now,
                    born_moving: self.moving,
                    world_source: self.world_reads,
                    ink_bounded: s.ink_bounded,
                    leading_room: s.leading_room,
                    letter_body: s.letter_body,
                    clear: [s.clear, None],
                    needs_still: self.world_reads && uncertain(&s.placed),
                    returned: false,
                    pending_source: None,
                    unverified_peeks: 0,
                }),
            }
        }
        let mut keep = Vec::with_capacity(self.tracks.len() + fresh.len());
        let moved = self.moved;
        for (t, was_matched) in std::mem::take(&mut self.tracks).into_iter().zip(matched) {
            if was_matched {
                keep.push(t);
                continue;
            }
            let mut t = t;
            if self.verified_rows.contains(&t.id) {
                t.attempted_focus(now);
            }
            let missed = |t: &mut Track| {
                t.pending_source = None;
                if t.misses == 0 { t.first_miss = now; }
                t.misses += 1;
                t.in_view = now;
                if t.world_source && t.settled() {
                    return t.misses < MISSES || now - t.first_miss < SETTLED_MISS_S;
                }
                let moved_since = (moved[0] - t.moved_at[0]) + (moved[1] - t.moved_at[1]) > 0.05;
                t.misses < MISSES || now - t.last_seen < if moved_since { MOVED_MISS_S } else { MISS_S }
            };
            let stays = match seen(&t) {
                // (A line back from away is not drawn: nothing of ours covers it, so any cover is another's, or stale.)
                Seen::Open => {
                    let failed_again = self.verified_rows.contains(&t.id) && t.world_source && t.settled()
                        && now - *t.first_failed_check.get_or_insert(now) >= SETTLED_MISS_S;
                    missed(&mut t) && !failed_again
                },
                // What may be a notice had its surroundings change under its label: what it was read on went (its panel), so
                // it goes now; a read of its words gives it back (dormant) if they are still there.
                Seen::Covered { changed: true } if t.world_source && t.settled() && t.passing() => false,
                Seen::Covered { changed: true } if t.world_source && t.settled() => {
                    // Surroundings can expedite a source check, but cannot supply its first blank.
                    t.check_interval = SOURCE_RECHECK_S;
                    t.inconclusive_opening = None;
                    t.retry_after = now;
                    t.returned = true;
                    t.in_view = now;
                    t.misses = 0;
                    true
                }
                Seen::Covered { changed: true } => missed(&mut t),
                Seen::Covered { changed: false } if t.returned && !t.world_source => missed(&mut t),
                // Under its own translation with its surroundings unchanged: kept (a noisy compare before it is not counted
                // twice), but no sighting of its words.
                Seen::Covered { changed: false } => {
                    t.in_view = now;
                    t.misses = 0;
                    true
                }
                Seen::Masked => {
                    t.in_view = now;
                    true
                }
                Seen::Edge => {
                    t.in_view = now;
                    (t.world_source && t.settled()) || now - t.last_seen < UNCONFIRMED_S
                }
                Seen::Away => {
                    t.away_at = now;
                    if t.world_source && !t.returned { t.misses = 0; }
                    t.pending_source = None;
                    // Off screen long enough for its words to have changed: looked at again on its return.
                    t.returned |= now - t.in_view > RECHECK_AWAY_S;
                    now - t.in_view < self.away_s.unwrap_or(OUT_OF_VIEW_S)
                }
            };
            if stays {
                keep.push(t);
            } else if t.world_source && t.settled() && t.placed.measured {
                // Memory only. Never paint a dormant row, even when its old border still agrees.
                // Keep at most one screenful in this anchor registration, oldest first.
                if self.dormant.len() == crate::core::MOST_SHOWN { self.dormant.remove(0); }
                self.dormant.push(t);
            }
        }
        // A new line where a known one is (the same place, other letters): the newer read wins.
        keep.retain(|t| !fresh.iter().any(|f| geometry::norm(sub(f.placed.centre(), t.placed.centre())) < 0.5 * f.placed.height.max(t.placed.height) && t.sightings == 1 && t.last_seen < now));
        // A new stereo read confirms which physical row is occupied. A missed copy
        // inside that same piece of lettering can retire without touching an adjacent
        // row or a second sign of the same name read in this look.
        if self.world_reads {
            let confirmed: Vec<_> = keep.iter().filter(|t| t.settled() && t.last_seen == now && t.placed.measured)
                .map(|t| (t.key.clone(), t.placed)).collect();
            keep.retain(|t| t.last_seen == now || !confirmed.iter().any(|(key, p)| {
                let h = p.height.min(t.placed.height);
                let d = sub(t.placed.centre(), p.centre());
                geometry::norm(d) < (0.45 * h).min(tolerance(&t.placed, p, self.anchor_error))
                    && geometry::dot(d, geometry::axis(&p.pose, 0)).abs() < 0.3 * p.width.min(t.placed.width) && same_line(key, &t.key)
            }));
        }
        keep.extend(fresh);
        if self.world_reads {
            let stands = |t: &Track| t.world_source && t.placed.measured && !t.born_moving && !t.needs_still;
            let settled: Vec<_> = keep.iter().filter(|t| stands(t) && t.sightings >= 2 && t.settled()).map(|t| (t.placed, t.first, t.last_seen)).collect();
            // Not where the look can have been placed wrong: a line known already is read elsewhere in it (or that is a second sign), or a
            // settled row right beside was not read with it.
            let known: Vec<_> = keep.iter().filter(|t| t.first < now).map(|t| t.key.clone()).chain(self.dormant.iter().map(|t| t.key.clone())).collect();
            let astray = keep.iter().any(|t| t.first == now && known.iter().any(|k| same_line(k, &t.key)));
            for t in keep.iter_mut().filter(|t| !astray && stands(t) && !t.settled() && t.first == now && t.confidence >= FIRST_SURE) {
                t.vouched = t.key.chars().filter(|c| c.is_alphanumeric()).count() >= FIRST_LETTERS
                    && !self.wait.iter().any(|p| geometry::norm(sub(*p, t.placed.centre())) < 0.3 * t.placed.height)
                    && !settled.iter().any(|(p, _, last)| *last < now && crate::rows::next_to(p, &t.placed));
            }
            for t in keep.iter_mut().filter(|t| stands(t) && !t.settled() && t.confidence >= VOUCHED_SURE) {
                // (Read in one look with it: a look placed wrong shows the whole sign beside itself.)
                t.vouched = settled.iter().any(|(p, first, last)| (*first == t.last_seen || *last == t.last_seen) && crate::rows::next_to(p, &t.placed));
            }
        }
        self.tracks = keep;
        self.mark_signs();
        followed
    }

    /// The settled lines of one sign are on the world together: beside one known to be, or [`SIGN_LINES`] on one plane (a
    /// notice has a line or three).
    fn mark_signs(&mut self) {
        let rows: Vec<(Placed, bool)> = self.tracks.iter().filter(|t| t.world_source && t.settled()).map(|t| (t.placed, t.on_world)).collect();
        for t in self.tracks.iter_mut().filter(|t| t.world_source && t.settled() && !t.on_world) {
            let beside: Vec<bool> = rows.iter().filter(|(p, _)| one_sign(&t.placed, p)).map(|(_, known)| *known).collect();
            t.on_world = beside.contains(&true) || beside.len() >= SIGN_LINES;
        }
    }

    /// Lines measured from both eyes found again, each alone of its text in the look and near where it was followed, but
    /// further than a measurement's own noise: where they agree the world is, against where the anchors have it.
    ///
    /// When the sticks turned the player more than they walked since those lines were confirmed (a turn's error at
    /// their distance against what was walked), the error is taken as a turn about the head first, and what is left as
    /// a shift. Standing still since, one line alone never moves the others (a far line's distance from both eyes is
    /// a few centimetres per pixel: Enzo's 2026-11-14 log has lines moved 18 cm "after walking 0.00 m and turning 0
    /// degrees").
    fn reanchor(&self, sightings: &[Sighting]) -> Followed {
        // Each: where the anchors had it, where it was read, how far the sticks moved the player since it was confirmed.
        let mut pairs: Vec<(V3, V3, [f32; 2])> = Vec::new();
        let keys: Vec<String> = sightings.iter().map(|s| key(&s.text)).collect();
        for (n, s) in sightings.iter().enumerate().filter(|(_, s)| s.placed.measured) {
            let k = &keys[n];
            let since = |t: &Track| [(self.moved[0] - t.moved_at[0]).max(0.0), (self.moved[1] - t.moved_at[1]).max(0.0)];
            // As far as the sticks' motion since a line was confirmed can have been misjudged: half of what was walked,
            // and half of what was turned at that distance.
            let reach = |t: &Track| 0.25 + 0.5 * (since(t)[0] + since(t)[1] * s.placed.distance);
            let near: Vec<&Track> = self.tracks.iter().filter(|t| t.placed.measured && geometry::norm(sub(t.placed.centre(), s.placed.centre())) < reach(t) && t.settled() && same_line(&t.key, k)).collect();
            // Alone of its text in the look.
            let alone = || !keys.iter().enumerate().any(|(m, o)| m != n && one_line(o, k));
            if let Some(t) = near.first().filter(|_| near.len() == 1 && alone()) {
                pairs.push((t.placed.centre(), s.placed.centre(), since(t)));
            }
        }
        if pairs.len() < 2 {
            return Followed::default();
        }
        let by: Vec<V3> = pairs.iter().map(|(p, q, _)| sub(*q, *p)).collect();
        let Some(m) = crate::motion::median(&by) else { return Followed::default() };
        // A turn about the head, when turning is what the sticks did most since.
        let turned = self.head.and_then(|h| {
            let walked = crate::motion::median(&pairs.iter().map(|(_, _, d)| [d[0], 0.0, 0.0]).collect::<Vec<_>>())?[0];
            let turn_reach = crate::motion::median(&pairs.iter().map(|(p, _, d)| [d[1] * geometry::norm(sub(*p, h)), 0.0, 0.0]).collect::<Vec<_>>())?[0];
            if turn_reach <= walked.max(0.05) {
                return None;
            }
            let angles: Vec<V3> = pairs.iter().filter_map(|(p, q, _)| yaw_between(h, *p, *q)).map(|a| [a, 0.0, 0.0]).collect();
            let a = crate::motion::median(&angles)?[0];
            let turn = crate::motion::turn_about(h, a);
            let rest = crate::motion::median(&pairs.iter().map(|(p, q, _)| sub(*q, geometry::apply(&turn, *p))).collect::<Vec<_>>())?;
            Some((a, rest, turn))
        });
        // Where each line would be after the correction.
        let corrected = |p: V3| match &turned {
            Some((_, rest, turn)) => add(geometry::apply(turn, p), *rest),
            None => add(p, m),
        };
        let agreeing = pairs.iter().filter(|(p, q, _)| geometry::norm(sub(*q, corrected(*p))) < 0.15).count();
        let size = crate::motion::median(&pairs.iter().map(|(p, _, _)| [geometry::norm(sub(corrected(*p), *p)), 0.0, 0.0]).collect::<Vec<_>>()).map_or(0.0, |v| v[0]);
        // Two independent readings and a majority must support a common correction above stereo noise.
        let distance = sightings.iter().filter(|s| s.placed.measured).map(|s| s.placed.distance).fold(0.0f32, f32::max);
        let noise = 0.08f32.max(0.04 * distance);
        let enough = agreeing >= 2 && agreeing * 2 > by.len() && size > noise;
        match (enough, turned) {
            (false, _) => Followed { agreeing, ..Followed::default() },
            (true, Some((a, rest, _))) => Followed { moved: Some(rest), turned: Some(a), about: self.head.unwrap_or_default(), agreeing, held: false },
            (true, None) => Followed { moved: Some(m), turned: None, about: [0.0; 3], agreeing, held: false },
        }
    }

    pub fn get(&self, id: u64) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn remove(&mut self, id: u64) {
        self.tracks.retain(|t| t.id != id);
    }
}

/// The middle of a set of points.
pub fn middle(points: &[V3]) -> V3 {
    scale(points.iter().fold([0.0; 3], |a, p| add(a, *p)), 1.0 / points.len().max(1) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::IDENTITY;

    fn placed(x: f32) -> Placed {
        let mut pose = IDENTITY;
        pose[0][3] = x;
        pose[2][3] = -2.0;
        Placed { pose, width: 0.5, height: 0.08, measured: true, distance: 2.0 }
    }
    fn seen(text: &str, x: f32) -> Sighting {
        Sighting { text: text.into(), letters: vec![], confidence: 0.9, placed: placed(x), ink_bounded: false, leading_room: 0.0, letter_body: None, clear: None, colours: Colours { background: [255; 3], text: [0; 3] }, context: vec![], in_eye: [x, 0.0, -2.0] }
    }

    #[test]
    fn a_slow_first_translation_gets_twenty_visible_seconds_before_lending_its_cover() {
        let mut tracker = Tracker::default();
        tracker.world_reads = true;
        for at in [0.,1.] { tracker.update(at,vec![seen("Gate",0.)],&|_| Seen::Open); }
        let row = &mut tracker.tracks[0];
        row.first_shown_at = Some(8.);
        assert!(!row.can_lend_cover(27.99));
        assert!(row.can_lend_cover(28.));
        row.failed_world_opening(29.,[0.;3],true);
        assert!(!row.can_lend_cover(30.));
    }

    #[test]
    fn two_clean_reads_replace_changed_source_and_one_noisy_read_does_not() {
        for (old, changed) in [("Access allowed", "Access not allowed"), ("Gate 12", "Gate 13"), ("Turn left", "Turn right"), ("on", "off")] {
            let mut t = Tracker { away_s: Some(60.0), ..Tracker::default() };
            for at in [0.0, 0.3] {
                t.update(at, vec![seen(old, 0.0)], &|_| Seen::Open);
            }
            t.update(16.0, vec![], &|_| Seen::Away);
            let mut noisy = seen(&format!("{old}i"), 0.0);
            noisy.confidence = 0.99;
            t.update(16.3, vec![noisy], &|_| Seen::Open);
            assert_eq!(t.tracks[0].key, old);
            assert!(t.tracks[0].returned, "a different reading cannot confirm the source");
            t.update(16.6, vec![seen(old, 0.0)], &|_| Seen::Open);
            assert!(!t.tracks[0].returned);
            t.update(32.0, vec![], &|_| Seen::Away);
            for at in [32.3, 32.6] {
                let mut line = seen(changed, 0.01);
                line.confidence = 0.82;
                t.update(at, vec![line], &|_| Seen::Open);
            }
            assert_eq!(t.tracks.len(), 1);
            assert_eq!(t.tracks[0].key, changed);
            assert_eq!(t.tracks[0].text, changed);
            assert!(!t.tracks[0].returned);
        }
    }

    #[test]
    fn two_exits_half_a_metre_apart_keep_their_own_places() {
        let mut t = Tracker::default();
        for at in [0.0, 0.3] {
            t.update(at, vec![seen("Exit", 0.0), seen("Taxi", 1.3)], &|_| Seen::Open);
        }
        let first = t.tracks[0].id;
        t.moved = [0.6, 0.3];
        t.moving = true;
        let mut second_exit = seen("Exit", 0.5);
        second_exit.in_eye = t.get(first).unwrap().in_eye;
        t.update(0.9, vec![second_exit.clone()], &|_| Seen::Covered { changed: false });
        t.moving = false;
        let follow = t.update(1.6, vec![second_exit], &|_| Seen::Covered { changed: false });
        assert_eq!((follow.turned, follow.moved), (None, None));
        assert_eq!(t.tracks.len(), 3);
        assert_eq!(t.get(first).unwrap().placed.centre()[0], 0.0);
        assert_eq!(t.tracks.iter().find(|t| t.key == "Taxi").unwrap().placed.centre()[0], 1.3);
        assert!(t.tracks.iter().any(|t| t.key == "Exit" && t.id != first && t.settled() && t.placed.centre()[0] == 0.5));
    }

    #[test]
    fn text_that_moves_with_the_head_is_left_alone() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("Vous avez rejoint", 0.0), seen("出口", 1.0)], &|_| Seen::Open);
        // The head turned: the notice is read at the same place before the eye, half a metre away in the world.
        let mut notice = seen("Vous avez rejoint", 0.5);
        notice.in_eye = [0.0, 0.0, -2.0];
        t.update(1.0, vec![notice.clone()], &|_| Seen::Covered { changed: false });
        // A second world sign could give those two reads. The notice follows the eye again.
        let mut third = seen("Vous avez rejoint", 1.0);
        third.in_eye = notice.in_eye;
        t.update(1.5, vec![third], &|_| Seen::Covered { changed: false });
        assert!(!t.tracks.iter().any(|x| x.text == "Vous avez rejoint"), "its translation goes");
        assert!(t.tracks.iter().any(|x| x.text == "出口"), "the sign stays");
        // And is not followed again while it shows.
        t.update(2.0, vec![notice], &|_| Seen::Open);
        assert!(!t.tracks.iter().any(|x| x.text == "Vous avez rejoint"));
        // A sign read again where it is, after the head moved: not mistaken for one (its place before the eye changed).
        let mut sign = seen("出口", 1.0);
        sign.in_eye = [1.0, 0.0, -2.3];
        t.update(3.0, vec![sign], &|_| Seen::Open);
        assert!(t.tracks.iter().any(|x| x.text == "出口"));
    }

    #[test]
    fn a_line_seen_again_is_one_line_that_moves_a_little() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.update(0.5, vec![seen("出口", 0.04)], &|_| Seen::Open);
        assert_eq!(t.tracks.len(), 1);
        let x = t.tracks[0].placed.centre()[0];
        assert!(x > 0.0 && x < 0.04 * 0.5, "smoothed, not jumped: {x}");
        assert!(t.tracks[0].settled());
    }

    #[test]
    fn a_line_gone_from_where_it_was_seen_goes() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.update(0.5, vec![], &|_| Seen::Open);
        assert_eq!(t.tracks.len(), 1, "one miss is forgiven");
        t.update(1.5, vec![], &|_| Seen::Open);
        assert!(t.tracks.is_empty());
    }

    #[test]
    fn a_line_out_of_view_stays_for_a_while() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.update(4.0, vec![], &|_| Seen::Away);
        assert_eq!(t.tracks.len(), 1, "looking away a moment and back finds it");
        t.update(5.5, vec![], &|_| Seen::Away);
        assert_eq!(t.tracks.len(), 1);
        t.update(OUT_OF_VIEW_S + 0.5, vec![], &|_| Seen::Away);
        assert!(t.tracks.is_empty(), "off the screen long enough: gone");
    }

    #[test]
    fn a_line_out_of_view_is_kept_as_long_as_asked() {
        let mut t = Tracker { away_s: Some(60.0), ..Tracker::default() };
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.update(OUT_OF_VIEW_S + 10.0, vec![], &|_| Seen::Away);
        assert_eq!(t.tracks.len(), 1, "the desktop keeps a line turned away from a minute");
        t.update(61.0, vec![], &|_| Seen::Away);
        assert!(t.tracks.is_empty());
    }

    #[test]
    fn looking_back_at_it_restarts_its_time() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.update(5.0, vec![], &|_| Seen::Away);
        // On screen at the edge for a moment, then away again: counted from then.
        t.update(5.5, vec![], &|_| Seen::Edge);
        t.update(10.0, vec![], &|_| Seen::Away);
        assert_eq!(t.tracks.len(), 1);
        t.update(12.0, vec![], &|_| Seen::Away);
        assert!(t.tracks.is_empty());
    }

    #[test]
    fn at_the_edge_of_the_view_unconfirmed_it_goes_in_time() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.update(UNCONFIRMED_S - 1.0, vec![], &|_| Seen::Edge);
        assert_eq!(t.tracks.len(), 1);
        t.update(UNCONFIRMED_S + 0.5, vec![], &|_| Seen::Edge);
        assert!(t.tracks.is_empty());
    }

    #[test]
    fn a_sign_looked_at_stays_until_the_net() {
        // Looks at both paces with its translation over it; a noisy compare now and then (someone walking by) never twice in
        // a row: it stays, until its words have gone unread longer than any line is kept (batch 1213).
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        let mut now = 0.0;
        for k in 0..300 {
            now += if k % 3 == 0 { 0.35 } else { 1.5 };
            let changed = k % 17 == 5;
            t.update(now, vec![], &|_| Seen::Covered { changed });
            assert_eq!(t.tracks.len(), usize::from(now <= UNCONFIRMED_MOST_S), "look {k} at {now:.1} s");
        }
    }

    #[test]
    fn a_line_missed_in_quick_looks_waits_a_little() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.update(0.35, vec![], &|_| Seen::Open);
        t.update(0.7, vec![], &|_| Seen::Open);
        assert_eq!(t.tracks.len(), 1, "two quick misses are not yet {MISS_S} s");
        t.update(1.3, vec![], &|_| Seen::Open);
        assert!(t.tracks.is_empty());
    }

    #[test]
    fn after_the_sticks_moved_a_missed_line_waits_to_be_found_again() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.moved = [0.0, 0.3];
        for now in [0.5, 1.0, 1.5, 2.0, 2.5] {
            t.update(now, vec![], &|_| Seen::Covered { changed: true });
            assert_eq!(t.tracks.len(), 1, "{now}");
        }
        t.update(3.2, vec![], &|_| Seen::Covered { changed: true });
        assert!(t.tracks.is_empty());
    }

    #[test]
    fn found_again_elsewhere_all_lines_move_with_it() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0), seen("入口", 1.0), seen("Train", 2.0)], &|_| Seen::Open);
        // Walked 3 m with the stick and the estimate fell 60 cm short: the next look finds 出口 0.6 m further along X.
        t.moved = [3.0, 0.0];
        let f = t.update(1.5, vec![seen("出口", 0.6), seen("Train", 2.6)], &|_| Seen::Away);
        let by = f.moved.expect("re-anchored");
        assert!((by[0] - 0.6).abs() < 1e-4, "{by:?}");
        assert_eq!(t.tracks.len(), 3, "one line, not a new one beside the old");
        let other = t.tracks.iter().find(|x| x.text == "入口").unwrap();
        assert!((other.placed.centre()[0] - 1.6).abs() < 1e-4, "the line not looked at moved too");
        let exit = t.tracks.iter().find(|x| x.text == "出口").unwrap();
        assert!((exit.placed.centre()[0] - 0.6).abs() < 1e-4);
    }

    #[test]
    fn on_one_picture_a_line_read_again_is_where_it_is_read_and_found_by_its_text() {
        let mut t = Tracker { snap: true, ..Tracker::default() };
        t.update(0.0, vec![seen("Flight Tool", 0.0), seen("Respawn", 0.3)], &|_| Seen::Open);
        let id = t.tracks[0].id;
        // A little further: where it is read, not part of the way.
        t.update(0.5, vec![seen("Flight Tool", 0.05), seen("Respawn", 0.35)], &|_| Seen::Open);
        assert!((t.tracks[0].placed.centre()[0] - 0.05).abs() < 1e-4, "{:?}", t.tracks[0].placed.centre());
        // Far away after a fast turn: the same line, there at once.
        t.update(1.0, vec![seen("Flight Tool", -0.8)], &|_| Seen::Open);
        let line = t.tracks.iter().find(|l| l.key == key("Flight Tool")).unwrap();
        assert_eq!(line.id, id, "the same line");
        assert!((line.placed.centre()[0] + 0.8).abs() < 1e-4 && line.sightings == 3);
        // Two of that text in the look: neither is taken for it from afar.
        let mut t = Tracker { snap: true, ..Tracker::default() };
        t.update(0.0, vec![seen("Exit", 0.0)], &|_| Seen::Open);
        t.update(0.5, vec![seen("Exit", -0.8), seen("Exit", 0.8)], &|_| Seen::Open);
        assert!(t.tracks.iter().all(|l| l.sightings == 1), "new lines");
    }

    #[test]
    fn standing_still_the_same_text_elsewhere_is_another_sign() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        let f = t.update(0.5, vec![seen("出口", 1.0)], &|_| Seen::Open);
        assert_eq!(f.moved, None);
        // Turned a quarter turn with the stick: at 2 m a sign may be up to 0.25 + 0.5 x 1.57 x 2 m off.
        t.moved = [0.0, std::f32::consts::FRAC_PI_2];
        let f = t.update(1.0, vec![seen("出口", 2.0)], &|_| Seen::Away);
        assert_eq!(f.moved, None, "distance travelled does not identify a sign");
        assert_eq!(t.tracks.len(), 3);
    }

    #[test]
    fn after_a_stick_turn_an_isolated_read_needs_its_own_confirmation() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("Chairs", 0.0)], &|_| Seen::Open);
        let id = t.tracks[0].id;
        t.moved = [0.0, 0.6];
        t.moving = true;
        t.update(0.5, vec![seen("Chairs", 0.7)], &|_| Seen::Edge);
        assert_eq!(t.tracks.iter().filter(|t| t.settled()).count(), 1, "no visible twin from a moving read");
        assert_eq!(t.get(id).unwrap().placed.centre()[0], 0.0);
        t.moving = false;
        t.update(1.0, vec![seen("Chairs", 0.7)], &|_| Seen::Open);
        assert_eq!(t.get(id).unwrap().placed.centre()[0], 0.0);
        let second = t.tracks.iter().find(|t| t.id != id).unwrap();
        assert!(second.settled() && (second.placed.centre()[0] - 0.7).abs() < 1e-4);
        t.update(1.5, vec![seen("Chairs", 0.7), seen("Chairs", 0.0)], &|_| Seen::Open);
        assert_eq!(t.tracks.len(), 2);
    }

    #[test]
    fn a_line_first_read_while_moving_or_a_single_letter_is_drawn_once_read_again() {
        let mut t = Tracker { moving: true, ..Tracker::default() };
        t.update(0.0, vec![seen("Pickups", 0.0)], &|_| Seen::Open);
        assert!(t.tracks[0].born_moving && !t.tracks[0].settled(), "measured, but read while moving");
        t.moving = false;
        t.update(0.5, vec![seen("Pickups", 0.01)], &|_| Seen::Open);
        assert!(t.tracks[0].settled());
        // One letter (the board's sliders once read as 三): drawn only when read twice; read once, it goes as any line missed.
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("三", 0.0)], &|_| Seen::Open);
        assert!(!t.tracks[0].settled());
        t.update(0.5, vec![], &|_| Seen::Open);
        t.update(1.5, vec![], &|_| Seen::Open);
        assert!(t.tracks.is_empty(), "never confirmed, gone");
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出", 0.0)], &|_| Seen::Open);
        t.update(0.5, vec![seen("出", 0.0)], &|_| Seen::Open);
        assert!(t.tracks[0].settled(), "a real one-letter sign read twice is drawn");
        // Two letters measured once are drawn at once, as before.
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        assert!(t.tracks[0].settled());
    }

    #[test]
    fn world_text_needs_two_agreeing_looks_at_its_own_place() {
        let mut t = Tracker { world_reads: true, away_s: Some(60.0), ..Default::default() };
        t.update(0.0, vec![seen("Directory", 0.0)], &|_| Seen::Open);
        assert!(!t.tracks[0].settled(), "even a stereo reading can be a one-off");
        t.update(1.0, vec![seen("Dictionary", 0.0)], &|_| Seen::Open);
        assert!(t.tracks.iter().all(|l| !l.settled()), "another word cannot confirm a guess");
        let mut next_row = seen("Directory", 0.0);
        next_row.placed.pose[1][3] += next_row.placed.height;
        t.update(2.0, vec![next_row], &|_| Seen::Open);
        assert!(t.tracks.iter().all(|l| !l.settled()), "the same words on the next row cannot confirm the first row");
        t.update(12.0, vec![seen("Directory", 0.0)], &|_| Seen::Away);
        assert_eq!(t.tracks.len(), 1, "the minute keep cannot preserve speculative reads");
        assert!(!t.tracks[0].settled());
        t.update(13.0, vec![seen("Directory", 0.0)], &|_| Seen::Open);
        assert!(t.tracks[0].settled());
        let id = t.tracks[0].id;
        for at in [14., 15.] {
            let mut neighbour=seen("Directory",0.0);
            neighbour.placed.pose[1][3]=neighbour.placed.height;
            t.update(at,vec![neighbour],&|_| Seen::Covered {changed:false});
        }
        assert_eq!(t.get(id).unwrap().placed.pose[1][3], 0.0, "an adjoining row must not drag a covered label off its words");
        assert_eq!(t.tracks.iter().filter(|l| l.settled()).count(),2);
    }

    #[test]
    fn a_long_line_misread_by_a_letter_is_confirmed_and_keeps_the_surest_letters() {
        let read = |text: &str, unsure: char| {
            let mut s = seen(text, 0.0);
            s.letters = text.chars().map(|c| (c, if c == unsure { 0.6 } else { 0.98 })).collect();
            s
        };
        let mut t = Tracker { world_reads: true, ..Default::default() };
        t.update(0.0, vec![read("アバターの表清は全機同時に変わります", '清')], &|_| Seen::Open);
        t.update(1.0, vec![read("アバターの表情は全機同時に変わります", '-')], &|_| Seen::Open);
        assert_eq!(t.tracks.len(), 1);
        assert!(t.tracks[0].settled());
        assert_eq!(t.tracks[0].key, "アバターの表情は全機同時に変わります");
    }

    #[test]
    fn one_sure_look_is_enough_beside_a_settled_row_read_with_it() {
        let row = |word: &str, y: f32, sure: f32| { let mut s = seen_at(word, [0.0, y, -2.5]); s.placed.height = 0.08; s.confidence = sure; s };
        // The label of the first row hides the second from the second look on.
        let after = |second: Sighting| {
            let mut t = Tracker { world_reads: true, ..Default::default() };
            t.update(0.0, vec![row("Semi-Auto", 0.0, 0.95), second], &|_| Seen::Open);
            assert!(t.tracks.iter().all(|t| !t.settled()), "nothing is shown after one look");
            t.update(1.0, vec![row("Semi-Auto", 0.0, 1.0)], &|_| Seen::Masked);
            t.tracks.iter().any(|t| t.key == "Poker table" && t.settled())
        };
        assert!(after(row("Poker table", -0.08, 0.95)));
        assert!(!after(row("Poker table", -0.08, 0.8)), "not surely read");
        assert!(!after(row("Poker table", -0.6, 0.95)), "not beside it");
        // A row read in another look than its neighbour: that look can have been placed wrong.
        let mut t = Tracker { world_reads: true, ..Default::default() };
        for at in [0.0, 1.0] { t.update(at, vec![row("Semi-Auto", 0.0, 1.0)], &|_| Seen::Open); }
        t.update(2.0, vec![row("Poker table", -0.08, 0.97)], &|_| Seen::Masked);
        assert!(t.tracks.iter().any(|t| t.key == "Poker table" && !t.settled()));
    }

    #[test]
    fn a_line_both_eyes_read_very_surely_is_shown_after_one_look() {
        let row = |word: &str, x: f32, sure: f32| { let mut s = seen_at(word, [x, 0.0, -2.5]); s.confidence = sure; s };
        let shown = |t: &Tracker, word: &str| t.tracks.iter().any(|t| t.key == word && t.settled());
        let mut t = Tracker { world_reads: true, ..Default::default() };
        t.update(0.0, vec![row("Drawing room", 0.0, 0.99), row("Kitchen", 1.0, 0.93), row("F可能", 2.0, 0.99)], &|_| Seen::Open);
        assert!(shown(&t, "Drawing room"), "sure");
        assert!(!shown(&t, "Kitchen"), "less sure: the second look");
        assert!(!shown(&t, "F可能"), "a piece of a line is read as surely as a line");
        // A look placed wrong shows the known line elsewhere: nothing new in it is taken at once.
        t.update(1.0, vec![row("Drawing room", 3.0, 0.99), row("Garage door", 4.0, 0.99)], &|_| Seen::Away);
        assert!(!shown(&t, "Garage door"));
        assert_eq!(t.tracks.iter().filter(|t| t.settled()).count(), 1);
        // A line whose letters cannot all be right waits, however often it is read so.
        let mut t = Tracker { world_reads: true, ..Default::default() };
        for at in [0.0, 1.0, 2.0] { t.update(at, vec![row("半自動ポーカ一桌", 0.0, 0.99)], &|_| Seen::Open); }
        assert!(t.tracks.iter().all(|t| !t.settled()));
        // Nor in a look taken while moving.
        let mut t = Tracker { world_reads: true, moving: true, ..Default::default() };
        t.update(0.0, vec![row("Drawing room", 0.0, 0.99)], &|_| Seen::Open);
        assert!(t.tracks.iter().all(|t| !t.settled()));
    }

    #[test]
    fn the_uncovered_end_of_a_followed_line_is_no_line_of_its_own() {
        let row = |word: &str, x: f32, width: f32| { let mut s = seen_at(word, [x, 0.0, -2.5]); s.placed.width = width; s.placed.height = 0.1; s.confidence = 0.99; s };
        let mut t = Tracker { world_reads: true, ..Default::default() };
        let mut whole = row("Simple exhibition with only avatars and posters", 0.0, 0.82);
        whole.confidence = 0.7;
        t.update(0.0, vec![whole], &|_| Seen::Open);
        for at in [0.5, 1.0] { t.update(at, vec![row("d posters", 0.27, 0.28)], &|_| Seen::Masked); }
        assert_eq!(t.tracks.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["Simple exhibition with only avatars and posters"]);
        // The same words on the next row are another line.
        let mut next = row("posters", 0.27, 0.28);
        next.placed.pose[1][3] -= 0.12;
        t.update(1.5, vec![next], &|_| Seen::Masked);
        assert_eq!(t.tracks.len(), 2);
    }

    #[test]
    fn no_re_anchoring_from_a_look_taken_while_moving() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0), seen("入口", 1.0)], &|_| Seen::Open);
        t.moved = [3.0, 0.0];
        t.moving = true;
        let f = t.update(1.5, vec![seen("出口", 0.6)], &|_| Seen::Away);
        assert_eq!(f.moved, None);
        assert!((t.tracks.iter().find(|x| x.text == "入口").unwrap().placed.centre()[0] - 1.0).abs() < 1e-6);
        // The next look, the sticks at rest again: now it does.
        t.moving = false;
        let f = t.update(3.0, vec![seen("出口", 0.6), seen("入口", 1.6)], &|_| Seen::Open);
        assert!(f.moved.is_some());
        assert_eq!(t.tracks.len(), 2, "independent readings resolve the provisional copy");
        assert!((t.tracks[0].placed.centre()[0] - 0.6).abs() < 1e-4);
    }

    #[test]
    fn a_small_difference_is_noise_not_a_move() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0), seen("入口", 1.0)], &|_| Seen::Open);
        t.moved = [3.0, 0.0];
        let f = t.update(0.5, vec![seen("出口", 0.03), seen("入口", 1.02)], &|_| Seen::Open);
        assert_eq!(f.moved, None);
    }

    #[test]
    fn two_signs_alike_do_not_re_anchor() {
        // Two 出口 in one look: which is which cannot be told.
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        t.moved = [3.0, 0.0];
        let f = t.update(0.5, vec![seen("出口", 0.7), seen("出口", -0.7)], &|_| Seen::Open);
        assert_eq!(f.moved, None);
    }

    #[test]
    fn lines_that_disagree_do_not_re_anchor() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0), seen("入口", 2.0), seen("非常口", 4.0)], &|_| Seen::Open);
        t.moved = [3.0, 0.0];
        let f = t.update(0.5, vec![seen("出口", 0.5), seen("入口", 1.5), seen("非常口", 4.0)], &|_| Seen::Open);
        assert_eq!(f.moved, None, "{f:?}");
    }

    #[test]
    fn a_covered_line_stays_until_its_surroundings_change() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0)], &|_| Seen::Open);
        for k in 1..10 {
            t.update(k as f64, vec![], &|_| Seen::Covered { changed: false });
        }
        assert_eq!(t.tracks.len(), 1);
        t.update(11.0, vec![], &|_| Seen::Covered { changed: true });
        assert_eq!(t.tracks.len(), 1, "one changed compare may be someone passing");
        t.update(12.5, vec![], &|_| Seen::Covered { changed: true });
        assert!(t.tracks.is_empty());
    }

    #[test]
    fn other_lines_and_other_places_are_other_tracks() {
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("出口", 0.0), seen("入口", 1.0)], &|_| Seen::Open);
        t.update(0.5, vec![seen("出口", 2.0)], &|_| Seen::Open);
        assert_eq!(t.tracks.len(), 3, "the same text a metre away is another sign");
        // Other letters where a line was seen only once: the newer read replaces it.
        t.update(1.0, vec![seen("非常口", 1.0)], &|_| Seen::Open);
        assert!(t.tracks.iter().any(|x| x.text == "非常口") && !t.tracks.iter().any(|x| x.text == "入口"));
    }

    #[test]
    fn misreads_of_one_line_are_one_line() {
        assert!(alike("Добро пожаловать", "Добро пожаловат") > 0.9);
        assert!(alike("出口はこちら", "入口はあちら") < 0.75);
        // The longest common subsequence, worked out whole.
        let whole = |a: &str, b: &str| {
            let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            let mut t = vec![vec![0usize; b.len() + 1]; a.len() + 1];
            for i in 0..a.len() {
                for j in 0..b.len() {
                    t[i + 1][j + 1] = if a[i] == b[j] { t[i][j] + 1 } else { t[i][j + 1].max(t[i + 1][j]) };
                }
            }
            2.0 * t[a.len()][b.len()] as f32 / (a.len() + b.len()) as f32
        };
        let texts = ["abcabba", "cbabac", "aaaa", "a", "出口はこちら", "入口はあちら", "Добропожаловать", "ябод", "abcabbaabcabba"];
        for a in texts {
            for b in texts {
                assert_eq!(alike(a, b), whole(a, b), "{a} {b}");
            }
        }
        let mut t = Tracker::default();
        t.update(0.0, vec![seen("Добро пожаловат", 0.0)], &|_| Seen::Open);
        let mut better = seen("Добро пожаловать", 0.01);
        better.confidence = 0.97;
        t.update(0.5, vec![better], &|_| Seen::Open);
        assert_eq!(t.tracks.len(), 1);
        assert_eq!(t.tracks[0].text, "Добро пожаловать");
    }

    /// A line read at `p` (anchor space), measured from both eyes; its place before the eye as if the head were at the
    /// origin looking down -Z.
    /// Its rows read over more than [`SHORT_LIVED_S`] before (a sign seen a while): the tests of checks and misses of an
    /// established row, not of a short-lived one's end.
    fn established(t: &mut Tracker) {
        for row in &mut t.tracks { row.first -= SHORT_LIVED_S; }
    }

    fn seen_at(text: &str, p: V3) -> Sighting {
        let mut pose = IDENTITY;
        for i in 0..3 {
            pose[i][3] = p[i];
        }
        let distance = geometry::norm(p);
        Sighting { text: text.into(), letters: vec![], confidence: 0.9, placed: Placed { pose, width: 0.5, height: 0.08, measured: true, distance }, ink_bounded: false, leading_room: 0.0, letter_body: None, clear: None, colours: Colours { background: [255; 3], text: [0; 3] }, context: vec![], in_eye: p }
    }

    #[test]
    fn two_focused_attempts_leave_a_provisional_row_open_to_normal_evidence() {
        let mut tracker = Tracker { world_reads: true, ..Default::default() };
        tracker.update(0., vec![seen("Entrance", 0.)], &|_| Seen::Open);
        let id = tracker.tracks[0].id;
        let t = &mut tracker.tracks[0];
        t.attempted_focus(1.5);
        assert!(t.retry_after <= 3.);
        t.attempted_focus(3.);
        assert!(t.retry_after > PROVISIONAL_S);
        tracker.update(4.5, vec![seen("Entrance", 0.)], &|_| Seen::Open);
        let t = tracker.get(id).unwrap();
        assert!(t.settled() && t.retry_after == 4.5);
    }

    #[test]
    fn a_clean_but_unreadable_opening_gets_one_immediate_retry_then_yields() {
        let mut tracker = Tracker { world_reads: true, ..Default::default() };
        for at in [0.,1.] { tracker.update(at, vec![seen("Entrance", 0.)], &|_| Seen::Open); }
        established(&mut tracker);
        let id = tracker.tracks[0].id;
        assert!(!tracker.get(id).unwrap().wants_peek(20.99));
        tracker.verified_rows = vec![id];
        tracker.update(21., vec![], &|_| Seen::Masked);
        let t = tracker.get(id).unwrap();
        assert!(t.retry_open && t.wants_peek(22.5));
        tracker.update(22.5, vec![], &|_| Seen::Masked);
        let t = tracker.get(id).unwrap();
        assert!(!t.retry_open && !t.wants_peek(24.) && t.wants_peek(25.5));
        assert_eq!(t.last_seen, 1.);
        tracker.update(25.5, vec![seen("Entrance", 0.)], &|_| Seen::Open);
        let t = tracker.get(id).unwrap();
        assert!(!t.retry_open && !t.wants_peek(26.));
        let view = geometry::EyeView { eye: IDENTITY, mirror: geometry::Mirror::whole_eye([-1.,1.,-1.,1.]), size: [256.;2] };
        let pending = |at| crate::pipeline::pending_source(&tracker.tracks, &[], &[view;2], [[0,0,256,256];2], at);
        assert!(pending(49.4).is_none());
        assert_eq!(pending(49.5).unwrap().track, id, "the hidden expired row can ask for its source again");
    }

    #[test]
    fn two_disjoint_controls_on_one_baseline_keep_separate_identities() {
        let row = |x| {
            let mut s = seen_at("Go", [x, 0., -2.]);
            s.placed.width = 0.06;
            s.placed.height = 0.03;
            s
        };
        for (start, other) in [(0., 0.14), (0.14, 0.)] {
            let mut tracker = Tracker { world_reads: true, ..Default::default() };
            for at in [0., 1.] { tracker.update(at, vec![row(start)], &|_| Seen::Open); }
            let first = tracker.tracks[0].id;
            for at in [2., 3.] {
                tracker.update(at, vec![row(other)], &|_| Seen::Covered { changed: false });
            }
            assert_eq!(tracker.get(first).unwrap().placed.centre()[0], start);
            assert_eq!(tracker.tracks.iter().filter(|t| t.settled()).count(), 2);
        }
    }

    #[test]
    fn unchanged_border_schedules_bounded_source_reads_while_a_still_row_keeps_its_identity() {
        let mut tracker = Tracker { world_reads: true, ..Tracker::default() };
        for time in [0., 1.] { tracker.update(time, vec![seen("Entrance", 0.)], &|_| Seen::Open); }
        established(&mut tracker);
        let id = tracker.tracks[0].id;
        let pose = tracker.tracks[0].placed.pose;
        let mut reads = Vec::new();
        for second in 2..=301 {
            let at = second as f64;
            if tracker.get(id).unwrap().wants_peek(at) {
                tracker.verified_rows = vec![id];
                reads.push(second);
                tracker.update(at, vec![seen("Entrance", 0.001)], &|_| Seen::Open);
            } else {
                tracker.verified_rows.clear();
                tracker.update(at, vec![], &|_| Seen::Covered { changed: false });
            }
            let t = tracker.get(id).unwrap();
            assert!(t.settled() && t.last_seen <= at);
            assert_eq!(t.placed.pose, pose);
        }
        // Every 40 s at most (batch 1213: read again well within the net), the first after 20.
        assert_eq!(reads, [21,61,101,141,181,221,261,301]);
        let stable = tracker.get(id).unwrap();
        assert_eq!(stable.check_interval, 40.);
        assert!(!stable.wants_peek(340.) && stable.wants_peek(341.));
        // Same border, new lettering at the first due check after the last confirmation.
        tracker.update(341., vec![seen("Exit", 0.)], &|_| Seen::Open);
        assert!(tracker.get(id).is_none());
        assert!(!tracker.tracks[0].settled());
        tracker.update(342., vec![seen("Exit", 0.)], &|_| Seen::Open);
        assert!(tracker.tracks[0].settled());
        assert_eq!(tracker.tracks[0].key, "Exit");
        assert_eq!(tracker.tracks[0].check_interval, 20.);
        established(&mut tracker);
        tracker.update(362., vec![seen("Exit", 0.)], &|_| Seen::Open);
        assert_eq!(tracker.tracks[0].check_interval, 40.);
        tracker.update(363., vec![], &|_| Seen::Covered { changed: true });
        let reset = &tracker.tracks[0];
        assert_eq!(reset.check_interval, 20.);
        assert!(!reset.wants_peek(362.99) && reset.wants_peek(363.));
        let id = reset.id;
        for at in [370.,371.,372.] { tracker.update(at, vec![], &|_| Seen::Covered { changed: true }); }
        tracker.verified_rows = vec![id];
        tracker.update(373., vec![], &|_| Seen::Open);
        assert!(tracker.get(id).is_some(), "the changed ring cannot count as a blank check");
        tracker.update(376., vec![], &|_| Seen::Open);
        assert!(tracker.get(id).is_none());
    }

    #[test]
    fn changing_captions_disprove_immediately_and_only_consecutive_agreement_can_settle() {
        let mut tracker = Tracker { world_reads: true, ..Tracker::default() };
        for (i, caption) in ["First", "First", "Second", "Third", "Second", "Fourth", "Fourth"].iter().enumerate() {
            tracker.update(i as f64, vec![seen(caption, 0.)], &|_| Seen::Open);
            assert_eq!(tracker.tracks.len(), 1);
            let line = &tracker.tracks[0];
            assert_eq!(line.text, *caption);
            assert_eq!(line.settled(), i == 1 || i == 6);
        }
    }

    #[test]
    fn occlusion_withdraws_then_one_exact_stereo_read_restores_the_settled_line() {
        let mut tracker = Tracker { world_reads: true, away_s: Some(60.), ..Tracker::default() };
        for time in [0., 1.] { tracker.update(time, vec![seen("Pickups", 0.)], &|_| Seen::Open); }
        let id = tracker.tracks[0].id;
        for time in [10., 11.5, 13.] { tracker.update(time, vec![], &|_| Seen::Open); }
        assert!(tracker.get(id).is_none());
        for time in [15., 30., 50.] { tracker.update(time, vec![], &|_| Seen::Masked); }
        assert!(tracker.tracks.is_empty());
        tracker.update(96., vec![seen("Pickups", 0.)], &|_| Seen::Open);
        assert!(tracker.get(id).unwrap().settled() && tracker.get(id).unwrap().last_seen == 96.);
    }

    #[test]
    fn archived_words_can_check_a_spelling_but_a_verified_change_replaces_them() {
        let mut tracker = Tracker { world_reads: true, ..Tracker::default() };
        for time in [0., 1.] { tracker.update(time, vec![seen("Gate", 0.)], &|_| Seen::Open); }
        for time in [5., 6.5, 8.] { tracker.update(time, vec![], &|_| Seen::Open); }
        assert!(tracker.tracks.is_empty());
        assert_eq!(tracker.known_rows().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Gate"]);
        for time in [10., 11.5] { tracker.update(time, vec![seen("Late", 0.)], &|_| Seen::Open); }
        assert_eq!(tracker.known_rows().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Late"]);
        assert!(tracker.tracks[0].settled());
    }

    #[test]
    fn settled_rows_keep_their_ids_through_peripheral_views_and_short_return_misses() {
        let mut tracker = Tracker { world_reads: true, ..Tracker::default() };
        let board = || (0..6).map(|i| seen_at("Sign", [0., 0.2 * i as f32, -4.])).collect();
        for at in [0., 1.] { tracker.update(at, board(), &|_| Seen::Open); }
        let ids: Vec<_> = tracker.tracks.iter().map(|t| t.id).collect();
        for (at, view) in [(132., Seen::Masked), (134., Seen::Away), (136., Seen::Edge)] {
            tracker.update(at, vec![], &|_| view);
        }
        for t in &mut tracker.tracks { t.returned = true; }
        for at in [137., 138.5] { tracker.update(at, vec![], &|_| Seen::Open); }
        tracker.update(139., board(), &|_| Seen::Open);
        assert_eq!(ids, tracker.tracks.iter().map(|t| t.id).collect::<Vec<_>>());
        assert!(tracker.tracks.iter().all(|t| t.last_seen == 139. && t.sightings == 3));
    }

    #[test]
    fn old_world_words_survive_short_misses_but_absence_or_a_verified_change_ends_them() {
        let start = || {
            let mut t = Tracker { world_reads: true, ..Tracker::default() };
            for at in [0., 0.5] { t.update(at, vec![seen("Gate", 0.)], &|_| Seen::Open); }
            established(&mut t);
            t
        };
        let mut t = start();
        let id = t.tracks[0].id;
        // The observed 16.8 s old read and a 1.5 s gap between negative looks.
        for at in [16.8, 18.3] {
            t.update(at, vec![], &|_| Seen::Open);
            assert!(t.get(id).unwrap().settled());
        }
        t.update(18.4, vec![], &|_| Seen::Covered { changed: false });
        for at in [25., 26.5, 27.9] {
            t.update(at, vec![], &|_| Seen::Open);
            assert!(t.get(id).is_some());
        }
        t.update(27.95, vec![], &|_| Seen::Masked); // another row's crop retry cannot renew this one
        t.update(28., vec![], &|_| Seen::Open);
        assert!(t.get(id).is_none());
        for changed in [false, true] {
            let mut t = start();
            for at in [16.8, 18.3, 19.9] { t.update(at, vec![], &|_| Seen::Covered { changed: true }); }
            assert!(t.get(id).unwrap().returned);
            let word = if changed { "Closed" } else { "Gate" };
            for at in [21., 22.] { t.update(at, vec![seen(word, 0.)], &|_| Seen::Open); }
            assert_eq!(t.tracks.len(), 1);
            assert_eq!(t.tracks[0].text, word);
            assert_eq!(t.tracks[0].id == id, !changed);
        }
    }

    #[test]
    fn a_moving_peek_confirms_the_words_and_a_quiet_peek_places_them() {
        let mut t = Tracker { world_reads: true, eyes_registered: true, ..Tracker::default() };
        let row = |x: f32, y: f32| {
            let mut s = seen_at("Sign", [x, y, -4.21]);
            s.placed.width = 0.231;
            s.placed.height = 0.117;
            s
        };
        let first = row(-0.344, 1.609);
        let moving = row(-0.446, 1.639);
        for at in [0., 1.] { t.update(at, vec![first.clone()], &|_| Seen::Open); }
        let id = t.tracks[0].id;
        t.verified_rows = vec![id];
        // near17i track 73: 1.65 degrees of yaw in the preceding 45 ms.
        t.capture_motion = Some(geometry::rotation([0., 1., 0.], 1.65_f32.to_radians(), [0.; 3]));
        t.update(2., vec![moving.clone()], &|_| Seen::Open);
        assert_eq!(t.get(id).unwrap().placed.centre(), first.placed.centre());
        assert!(t.get(id).unwrap().needs_still);
        t.verified_rows.clear();
        t.capture_motion = None;
        t.update(3., vec![], &|_| Seen::Covered { changed: false });
        assert!(t.get(id).unwrap().returned);
        let quiet = row(-0.310, 1.610);
        t.verified_rows = vec![id];
        assert!(t.same_uncovered_row(t.get(id).unwrap(), &quiet));
        assert!(!t.same_uncovered_row(t.get(id).unwrap(), &row(-0.310, 1.726)));
        t.update(4., vec![quiet.clone()], &|_| Seen::Open);
        assert_eq!(t.get(id).unwrap().placed.centre(), quiet.placed.centre());
        assert!(!t.get(id).unwrap().needs_still && !t.get(id).unwrap().returned);

        // A word first seen while moving can still show; its stable read is
        // due as soon as its projected position is quiet.
        let mut t = Tracker { world_reads: true, capture_motion: Some(crate::motion::moved_by([0.125,0.,0.])), ..Tracker::default() };
        for at in [0., 1.] { t.update(at, vec![moving.clone()], &|_| Seen::Open); }
        assert!(t.tracks[0].settled() && t.tracks[0].needs_still);
        t.capture_motion = None;
        t.update(2., vec![], &|_| Seen::Covered { changed:false });
        assert!(t.tracks[0].returned);
    }

    #[test]
    fn registered_board_keeps_its_rows_across_disagreeing_looks_and_a_backward_step() {
        let mut tracker = Tracker { eyes_registered: true, world_reads: true, ..Default::default() };
        let row = |word, p| {
            let mut s = seen_at(word, p);
            s.placed.height = 0.120;
            s
        };
        let board = || vec![row("North", [-0.383, 0.643, -4.296]), row("South", [-0.379, 1.477, -4.320]),
            row("Entrance", [-0.214, 1.112, -4.318])];
        for now in [0., 1.] { tracker.update(now, board(), &|_| Seen::Open); }
        let first = tracker.tracks[0].id;
        let entrance = tracker.tracks[2].id;
        tracker.moved = [1.8, 7.7];
        // The near17h 15:04:37 common shift, observed on two rows. It must not move the third.
        let mut wrong = board();
        wrong.truncate(2);
        for s in &mut wrong {
            s.placed.pose[0][3] += 0.162;
            s.placed.pose[1][3] -= 0.177;
        }
        let f = tracker.update(3., wrong, &|_| Seen::Masked);
        assert!(f.moved.is_none() && f.turned.is_none());
        assert_eq!(tracker.get(entrance).unwrap().placed.centre(), board()[2].placed.centre());
        let mut again = row("North", [-0.380, 0.646, -4.305]);
        again.placed.distance = 5.67;
        tracker.update(13., vec![again.clone()], &|_| Seen::Open);
        assert_eq!(tracker.tracks.iter().filter(|t| t.key == "North").count(), 1);
        assert_eq!(tracker.get(first).unwrap().sightings, 3);

        // A previously independent track now lies within the same ink. Its
        // exact-key reread retires the missed twin, while the next row survives.
        let mut twin = tracker.get(first).unwrap().clone();
        twin.id = 100;
        twin.placed.pose[2][3] -= 0.025;
        tracker.tracks.push(twin.clone());
        twin.id = 101;
        twin.placed.pose[1][3] += 0.120;
        tracker.tracks.push(twin);
        tracker.update(14., vec![again], &|_| Seen::Masked);
        assert!(tracker.get(100).is_none());
        assert!(tracker.get(101).is_some());
    }

    /// near17g: "Pickups" was found 6 cm right of its words and its label sat a letter off; the peek at rest read the
    /// words where they are, but a blend moved the label only a third of the way. A verified peek's read replaces it.
    #[test]
    fn a_verified_peek_puts_the_label_where_its_words_are() {
        for (peek, expected) in [(true, -0.606), (false, -0.546 + 0.35 * (-0.606 + 0.546))] {
            let mut t = Tracker::default();
            t.update(0.0, vec![seen_at("Pickups", [-0.546, 1.25, -4.3])], &|_| Seen::Open);
            t.update(0.5, vec![seen_at("Pickups", [-0.546, 1.25, -4.3])], &|_| Seen::Open);
            let id = t.tracks[0].id;
            t.verified_rows = peek.then_some(id).into_iter().collect();
            t.update(60.0, vec![seen_at("Pickups", [-0.606, 1.25, -4.3])], &|_| Seen::Open);
            let x = t.get(id).expect("the same line").placed.centre()[0];
            assert!((x - expected as f32).abs() < 2e-3, "peek {peek}: {x}");
        }
    }

    /// A glance aside (3 s) brings a line back confirmed as it was: nothing to look at again, no dip; away 15 s, it comes back
    /// drawn but to be looked at again.
    #[test]
    fn only_a_line_away_longer_than_the_recheck_is_looked_at_again() {
        let gate = [0.0, 0.0, -2.0];
        let away = |s: f64| {
            let mut t = Tracker { away_s: Some(60.0), ..Tracker::default() };
            t.update(0.0, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
            t.update(0.5, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
            let mut now = 0.5;
            while now < 0.5 + s {
                now += 0.5;
                t.update(now, vec![], &|_| Seen::Away);
            }
            t.update(now + 0.1, vec![], &|_| Seen::Covered { changed: false });
            t
        };
        let glance = away(3.0);
        assert!(glance.tracks.len() == 1 && glance.tracks[0].settled() && !glance.tracks[0].returned);
        let long = away(RECHECK_AWAY_S - 1.0);
        assert!(!long.tracks[0].returned);
        let long = away(15.0);
        assert!(long.tracks[0].settled() && long.tracks[0].returned, "to be looked at again");
    }

    /// Batch 1207 review and the orchestrator's rule: a line kept off screen ("Gate open") is drawn at once on its return,
    /// unconfirmed; the look under its label that does not find its words (the board says "Gate closed" now, or something
    /// stands in front) takes it away within two looks, and an unchanged border round it is no sighting of its words.
    /// Found there, it is confirmed. Under its own label at rest, unchanged surroundings keep it but never renew its sighting.
    #[test]
    fn a_line_back_from_away_is_drawn_at_once_and_goes_unless_its_words_are_read() {
        let gate = [0.0, 0.0, -2.0];
        let mut t = Tracker { away_s: Some(60.0), ..Tracker::default() };
        t.update(0.0, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
        t.update(0.5, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
        for k in 1..16 {
            t.update(k as f64, vec![], &|_| Seen::Away);
        }
        assert!(t.tracks.len() == 1 && t.tracks[0].settled() && t.tracks[0].returned, "drawn at once, unconfirmed");
        // The changed sign, looked under: another text read there, not its own.
        t.update(16.0, vec![seen_at("Gate closed", gate)], &|_| Seen::Open);
        t.update(16.4, vec![seen_at("Gate closed", gate)], &|_| Seen::Open);
        assert!(!t.tracks.iter().any(|t| t.text == "Gate open"), "the stale label goes: {:?}", t.tracks.iter().map(|t| &t.text).collect::<Vec<_>>());
        assert!(t.tracks.iter().any(|t| t.text == "Gate closed"));
        // A stale cover (an unchanged border, its label still drawn) is no sighting either.
        let mut t = Tracker { away_s: Some(60.0), ..Tracker::default() };
        t.update(0.0, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
        t.update(0.5, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
        t.update(16.0, vec![], &|_| Seen::Away);
        for k in 17..21 {
            t.update(k as f64, vec![], &|_| Seen::Covered { changed: false });
        }
        assert!(t.tracks.is_empty());
        // The same words read under it on its return: confirmed, and kept under its label at rest without renewing its sighting.
        let mut t = Tracker { away_s: Some(60.0), ..Tracker::default() };
        t.update(0.0, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
        t.update(0.5, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
        t.update(16.0, vec![], &|_| Seen::Away);
        assert!(t.tracks[0].returned);
        t.update(16.4, vec![seen_at("Gate open", gate)], &|_| Seen::Open);
        assert!(t.tracks.len() == 1 && t.tracks[0].settled() && !t.tracks[0].returned);
        for k in 17..40 {
            t.update(k as f64, vec![], &|_| Seen::Covered { changed: false });
        }
        assert!(t.tracks.len() == 1 && t.tracks[0].last_seen == 16.4);
    }

    /// Enzo's 2026-11-14 log: "found lines again 65 cm from their anchors after walking 4.49 m and turning 131 degrees".
    /// Short stick turns came out 3.5 to 11 degrees off in the sandbox. A turn misjudged by 10 degrees, found again on
    /// two signs ahead: every line turns back about the head, the one behind too (one shift for all, as before, would
    /// have moved the line behind the wrong way).
    #[test]
    fn a_misjudged_turn_is_undone_about_the_head() {
        let mut t = Tracker { head: Some([0.0; 3]), ..Tracker::default() };
        let (exit, entrance, behind) = ([0.0, 0.0, -3.0], [2.0, 0.0, -3.0], [0.5, 0.0, 4.0]);
        t.update(0.0, vec![seen_at("出口", exit), seen_at("入口", entrance), seen_at("非常口", behind)], &|_| Seen::Open);
        // Turned two radians with the stick since, and the estimate was 10 degrees short.
        t.moved = [0.0, 2.0];
        let error = crate::motion::turn_about([0.0; 3], 10f32.to_radians());
        let f = t.update(1.0, vec![seen_at("出口", geometry::apply(&error, exit)), seen_at("入口", geometry::apply(&error, entrance))], &|t: &Track| if t.text == "非常口" { Seen::Away } else { Seen::Open });
        let turned = f.turned.expect("a turn");
        assert!((turned.to_degrees() - 10.0).abs() < 0.5, "{}", turned.to_degrees());
        assert!(geometry::norm(f.moved.unwrap_or_default()) < 0.02, "no shift left over: {f:?}");
        for (text, was) in [("出口", exit), ("入口", entrance), ("非常口", behind)] {
            let now = t.tracks.iter().find(|x| x.text == text).unwrap().placed.centre();
            let want = geometry::apply(&error, was);
            assert!(geometry::norm(sub(now, want)) < 0.02, "{text}: {now:?}, the world has it at {want:?}");
        }
    }

    /// Walking more than turning since: a shift, as before (the walking speed learns from it).
    #[test]
    fn a_misjudged_walk_is_still_a_shift() {
        let mut t = Tracker { head: Some([0.0; 3]), ..Tracker::default() };
        t.update(0.0, vec![seen_at("出口", [0.0, 0.0, -3.0]), seen_at("入口", [2.0, 0.0, -3.0])], &|_| Seen::Open);
        t.moved = [3.0, 0.05];
        let f = t.update(1.0, vec![seen_at("出口", [0.0, 0.0, -2.5]), seen_at("入口", [2.0, 0.0, -2.5])], &|_| Seen::Open);
        assert_eq!(f.turned, None);
        assert!((f.moved.unwrap()[2] - 0.5).abs() < 1e-4, "{f:?}");
    }

    /// Standing still, a far line read 18 cm from where it was is its distance's noise: nothing moves. Two lines that
    /// agree are not noise.
    #[test]
    fn standing_still_one_line_alone_moves_nothing() {
        let mut t = Tracker { head: Some([0.0; 3]), ..Tracker::default() };
        t.update(0.0, vec![seen_at("出口", [0.0, 0.0, -3.0]), seen_at("入口", [1.5, 0.0, -3.0])], &|_| Seen::Open);
        let f = t.update(1.0, vec![seen_at("出口", [0.0, 0.0, -2.82])], &|_| Seen::Open);
        assert_eq!((f.moved, f.turned), (None, None));
        assert_eq!(t.tracks.len(), 2, "read deeper at the same place before the eye: still the sign, not a notice");
        let f = t.update(2.0, vec![seen_at("出口", [0.0, 0.0, -2.78]), seen_at("入口", [1.5, 0.0, -2.78])], &|_| Seen::Open);
        assert!(f.moved.is_some(), "{f:?}");
    }
}
