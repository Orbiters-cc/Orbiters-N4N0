//! The avatar's projected screen (contracts `Docs/n4n0.md`, Screen): the menu as bytes in the screen's memory, and the
//! sender that writes them. The screen shows a picture of the page (rendered from [`super::layout`], part of the prop)
//! and draws over it what changes, read from its memory: [`bank_bytes`] bytes (744, or 1024 with 128-byte thumbnails),
//! two to an animator value.
//!
//! The owner's screen is written through local parameters (`N4N0/Screen/Pointer` and 16 values a step, as fast as
//! VRChat takes them); everyone else's through the text panel's synced channel (`N4N0/Text/Pointer` past the panel's
//! blocks, `N4N0/Text/Sync*`), a block every step: the header first, then the texts, then the thumbnails a layer at a time
//! (contracts `n4n0::thumbnail`: a blur first, sharper with each layer), so others see the page early and the pictures
//! sharpen.
//!
//! Only the bytes a page reads are ever sent for it, and resent in turn; the owner's new page clears the memory first.
//!
//! What the screen draws is not that memory but material values animated beside it, and an avatar writes one only while its
//! word in the memory is not zero (the clips are weighted by the word). A closed screen's memory is zero while its material
//! keeps the last page: clearing it, or writing a blank, then changes nothing, and the old text, pictures and hidden
//! elements stay (sandbox 2026-12-22, played again on the built avatar's own controller). So [`Audience`] keeps what is
//! drawn apart from what the memory holds, and sends blanks that must replace something: to the owner as [`BLANK`], which
//! is not zero and reads as a blank; to everyone else, whose values are synced on 8 bits, by writing what is drawn once
//! more (the word is not zero again), then the blank.
//! Everyone else's frame ([`Frame::public`]) carries no hover nor
//! press and names none of the owner's friends.

use super::layout::{self, Layout, ScreenPage, MAX_ELEMENTS, PICTURES};
use super::Menu;
use crate::text::Message;
use orbiters_contracts::n4n0::{self, params, thumbnail};
use rosc::OscType;

mod pace;
pub use pace::*;

/// The largest screen memory (128-byte thumbnails): every memory here is this long, its bytes past the avatar's
/// [`bank_bytes`] never read nor sent.
pub const BANK: usize = bank_bytes(thumbnail::MAX_BYTES);
/// The header: page, flags, hovered and pressed elements, the "on", "hidden" and "unavailable" masks, the thumbnails'
/// layer counts.
pub const HEADER: usize = 24;
pub const PAGE: usize = 0;
pub const FLAGS: usize = 1;
/// Hovered element + 1 (0: none).
pub const HOVER: usize = 2;
/// Pressed element + 1 (0: none).
pub const PRESSED: usize = 3;
/// Elements switched on, 7 to a byte (bit `i mod 7` of byte `ON + i / 7`), elements 0 to 27.
pub const ON: usize = 4;
pub const ON_BYTES: usize = 4;
/// Elements not shown, 7 to a byte, elements 0 to 55.
pub const HIDDEN: usize = 8;
pub const HIDDEN_BYTES: usize = 8;
/// How many layers of each thumbnail the screen holds (0 to 3, or 4 with 128-byte thumbnails).
pub const LAYER_COUNTS: usize = 16;
/// Elements greyed out (not available now: fast walk in desktop mode), 7 to a byte, elements 0 to 20.
pub const UNAVAILABLE: usize = 21;
pub const UNAVAILABLE_BYTES: usize = 3;
/// Where the texts start (slot offsets count from here).
pub const TEXT: usize = HEADER;
/// Where the thumbnails start: [`PICTURES`] of the avatar's thumbnail size (contracts `n4n0::thumbnail::SIZES`).
pub const PICTURES_AT: usize = TEXT + layout::TEXT_BYTES as usize;

/// The screen's memory with thumbnails of `size` bytes: 744 with 72, 1024 with 128.
pub const fn bank_bytes(size: usize) -> usize {
    PICTURES_AT + PICTURES * size
}

/// `N4N0/Screen/Pointer`: write nothing.
pub const LOCAL_NONE: i32 = 0;
/// `N4N0/Screen/Pointer`: clear the owner's screen memory.
pub const LOCAL_CLEAR: i32 = 255;
/// What a blank word's first byte goes as to the owner: a quarter of a byte, which the shader rounds to 0, but not zero, so
/// the avatar draws it (see the module). Two blank bytes make a blank word; its second byte stays 0.
pub const BLANK: f32 = 0.25 / 127.0;
/// Values per local step (`N4N0/Screen/Value0` …).
pub const LOCAL_VALUES: usize = 16;
/// `N4N0/Text/Pointer`: the screen closed (everyone else's screen hides and clears).
pub const POINTER_SCREEN_CLOSE: i32 = n4n0::POINTER_SCREEN_CLOSE;
/// `N4N0/Text/Pointer`: everyone else's screen is a dropped link card, frozen where it is until the screen closes.
pub const POINTER_SCREEN_DROP: i32 = n4n0::POINTER_SCREEN_DROP;

const _: () = assert!(bank_bytes(72) == 744 && BANK == 1024);
const _: () = assert!(HIDDEN_BYTES * 7 >= MAX_ELEMENTS);
const _: () = assert!(LAYER_COUNTS + PICTURES <= HEADER);

/// The screen's flags (header byte [`FLAGS`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub listening: bool,
    pub loading: bool,
    pub thinking: bool,
    /// The full pictures' diagnostics show (screens of revision 12, contracts `Docs/n4n0-picture.md`, Diagnostics).
    pub pictures: bool,
}

/// What the screen should hold for `menu`: [`bank_bytes`] of its thumbnails' size (the rest stays 0).
pub struct Frame {
    pub bank: [u8; BANK],
}

/// A thumbnail as the screen shows it (contracts `n4n0::thumbnail`), in both sizes a prop may keep, and the picture at
/// its full sizes when made from one (contracts `n4n0::picture`: the screens of version 8 show those once they arrived).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    small: Vec<u8>,
    large: Vec<u8>,
    full: Option<std::sync::Arc<super::pictures::Full>>,
}

impl Picture {
    /// From a 64 × 36 picture (sRGB values 0 to 1, rows top first).
    pub fn new(picture: &[[f32; 3]]) -> Self {
        Self { small: thumbnail::encode(picture, 72), large: thumbnail::encode(picture, 128), full: None }
    }

    /// With its full sizes.
    pub fn with_full(mut self, full: super::pictures::Full) -> Self {
        self.full = Some(std::sync::Arc::new(full));
        self
    }

    /// The full picture's stream for picture slot `slot` (contracts `n4n0::picture`), under this thumbnail as a prop of
    /// `size`-byte thumbnails keeps it (its signature).
    pub fn full_stream(&self, slot: usize, size: usize) -> Option<std::sync::Arc<Vec<u8>>> {
        self.full.as_ref()?.stream(slot, self.bytes(size))
    }

    /// The memory of a thumbnail of `size` bytes (72 or 128).
    pub fn bytes(&self, size: usize) -> &[u8] {
        if size >= thumbnail::MAX_BYTES {
            &self.large
        } else {
            &self.small
        }
    }
}

/// A JPEG thumbnail made into a screen picture: fitted to 64 × 36 (a cover, cropped at its middle) and encoded.
pub fn picture_of(jpeg: &[u8]) -> anyhow::Result<Picture> {
    Ok(picture_from_rgb(&crate::picture::rgb_jpeg(jpeg)?))
}

/// A picture made into a screen picture: its thumbnail (fitted to 64 × 36) and its full sizes.
pub fn picture_from_rgb(rgb: &crate::picture::Rgb) -> Picture {
    Picture::new(&crate::picture::fit(rgb, thumbnail::WIDTH, thumbnail::HEIGHT)).with_full(super::pictures::Full::from_rgb(rgb))
}

/// Glyph indices for `text` in `cols` cells (aligned as the slot says).
fn cells(text: &str, cols: usize, align: layout::Align) -> Vec<u8> {
    let folded = n4n0::panel_text(text).replace('\n', " ");
    let mut glyphs: Vec<u8> = folded.chars().filter_map(n4n0::glyph_index).take(cols).collect();
    let pad = cols - glyphs.len();
    if align == layout::Align::Center && pad > 0 {
        let mut centered = vec![0u8; pad / 2];
        centered.append(&mut glyphs);
        glyphs = centered;
    }
    glyphs.resize(cols, 0);
    glyphs
}

impl Frame {
    /// The owner's screen memory for `menu` on its page: `hover` and `pressed` are element indices of that page's
    /// layout, `size` the bytes of each thumbnail the prop keeps, `pictures` the thumbnails known by key (a video id,
    /// the music's art key: [`layout::picture_key`]).
    pub fn new(menu: &Menu, hover: Option<usize>, pressed: Option<usize>, flags: Flags, size: usize, pictures: &dyn Fn(&str) -> Option<Picture>) -> Self {
        Self::build(menu, hover, pressed, flags, size, pictures, false)
    }

    /// Everyone else's screen memory for `menu`: no hover nor press (they changed with every move of the owner's finger
    /// and held the rest back, one block a step), and the owner's friends never named ([`layout::text_for`]).
    pub fn public(menu: &Menu, flags: Flags, size: usize, pictures: &dyn Fn(&str) -> Option<Picture>) -> Self {
        Self::build(menu, None, None, flags, size, pictures, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        menu: &Menu,
        hover: Option<usize>,
        pressed: Option<usize>,
        flags: Flags,
        size: usize,
        pictures: &dyn Fn(&str) -> Option<Picture>,
        public: bool,
    ) -> Self {
        let mut bank = [0u8; BANK];
        if !menu.open {
            return Self { bank };
        }
        let page = ScreenPage::of(menu);
        let layout = layout::cached(page);
        bank[PAGE] = page as u8;
        bank[FLAGS] = flags.listening as u8 | (flags.loading as u8) << 1 | (flags.thinking as u8) << 2 | (flags.pictures as u8) << 3;
        bank[HOVER] = hover.filter(|&h| h < layout.elements.len()).map_or(0, |h| h as u8 + 1);
        bank[PRESSED] = pressed.filter(|&p| p < layout.elements.len()).map_or(0, |p| p as u8 + 1);
        for (i, element) in layout.elements.iter().enumerate() {
            let state = layout::state_for(menu, element, public);
            if state.on && i < ON_BYTES * 7 {
                bank[ON + i / 7] |= 1 << (i % 7);
            }
            if state.hidden {
                bank[HIDDEN + i / 7] |= 1 << (i % 7);
            }
            if state.unavailable && i < UNAVAILABLE_BYTES * 7 {
                bank[UNAVAILABLE + i / 7] |= 1 << (i % 7);
            }
        }
        for slot in &layout.slots {
            let text = layout::slot_text_for(menu, slot, public);
            let at = TEXT + slot.offset as usize;
            bank[at..at + slot.cols as usize].copy_from_slice(&cells(&text, slot.cols as usize, slot.align));
        }
        // The results' thumbnails, the music's art.
        for picture in &layout.pictures {
            let Some(thumb) = layout::picture_key_for(menu, picture, public).and_then(|key| pictures(&key)) else { continue };
            let at = PICTURES_AT + picture.result as usize * size;
            bank[at..at + size].copy_from_slice(thumb.bytes(size));
            bank[LAYER_COUNTS + picture.result as usize] = thumbnail::layers_in(size) as u8;
        }
        Self { bank }
    }

    /// The layout of the page this frame shows.
    pub fn layout(menu: &Menu) -> &'static Layout {
        layout::cached(ScreenPage::of(menu))
    }
}

/// The byte ranges in the order an audience gets them again: header, texts, then each layer of every thumbnail.
fn priority(size: usize) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![0..LAYER_COUNTS, LAYER_COUNTS..HEADER, TEXT..PICTURES_AT];
    for layer in 1..=thumbnail::layers_in(size) {
        out.extend(layer_bytes(size, layer));
    }
    out
}

/// Where layer `layer` (from 1) of each thumbnail of `size` bytes ends, in bytes from its first.
fn layer_end(layer: usize) -> usize {
    thumbnail::LAYERS[layer - 1]
}

/// The bytes of layer `layer` (from 1) of every thumbnail of `size` bytes.
fn layer_bytes(size: usize, layer: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    let start = if layer > 1 { layer_end(layer - 1) } else { 0 };
    (0..PICTURES).map(move |p| {
        let at = PICTURES_AT + p * size;
        at + start..at + layer_end(layer)
    })
}

/// The bytes page `page` reads (contracts `Docs/n4n0.md`, Memory) with thumbnails of `size` bytes: the header, the
/// page's text slots and, on the results page, the thumbnails. The rest of the memory is never sent for that page (its
/// bytes count as equal whatever they hold), nor resent. Page 0 (nothing shown) reads the header only.
fn visible(page: u8, size: usize) -> &'static [bool; BANK] {
    type Masks = Vec<[bool; BANK]>;
    static MASKS: std::sync::OnceLock<[Masks; 2]> = std::sync::OnceLock::new();
    let masks = MASKS.get_or_init(|| {
        thumbnail::SIZES.map(|size| {
            let mut header = [false; BANK];
            header[..HEADER].fill(true);
            let mut masks = vec![header; ScreenPage::ALL.len() + 1];
            for page in ScreenPage::ALL {
                let l = layout::cached(page);
                let mask = &mut masks[page as usize];
                for s in &l.slots {
                    let at = TEXT + s.offset as usize;
                    mask[at..at + s.cols as usize].fill(true);
                }
                // The thumbnails the page has: the results' five, the music's art, a card's picture.
                for p in &l.pictures {
                    let at = PICTURES_AT + p.result as usize * size;
                    mask[at..at + size].fill(true);
                }
            }
            masks
        })
    });
    let masks = &masks[usize::from(size >= thumbnail::MAX_BYTES)];
    masks.get(page as usize).unwrap_or(&masks[0])
}

/// While nothing differs, the header goes again every this many blocks (for whoever just loaded the avatar: the
/// page's picture shows at once, its texts follow).
const HEADER_EVERY: usize = 6;

/// What one step of a screen channel sends (contracts `Docs/n4n0.md`, Screen): the pointer or the values, never both.
/// VRChat may apply values a frame or more before a pointer sent with them, which wrote a block with the next one's
/// bytes; so a block goes in three steps: the pointer to 0 (nothing written), its values, the pointer to it.
#[derive(Clone, Debug, PartialEq)]
pub enum Send {
    /// The pointer to 0: the next block's values follow.
    Rest,
    /// The values of a block (from 0), written once the pointer moves to it.
    Values(usize, Vec<u8>),
    /// The pointer to a block (from 0).
    Pointer(usize),
    /// The memory cleared (the owner's pointer 255; everyone else's 254, which also closes their screen until the next
    /// block).
    Clear,
}

impl Send {
    /// Whether this step moves the pointer onto a block (which then stays there a whole step).
    pub fn moves_to_block(&self) -> bool {
        matches!(self, Send::Pointer(_))
    }

    /// Whether the pointer stays as this step set it a whole step: on a block, or clearing.
    pub fn holds(&self) -> bool {
        matches!(self, Send::Pointer(_) | Send::Clear)
    }
}

/// One audience's copy of the screen's memory, as the steps sent it: the owner (local values) or everyone else (the
/// synced text channel). Each block sent is the most urgent one that differs from what it should hold, among the
/// bytes its page reads; when none does, the page's blocks go again in turn.
pub struct Audience {
    /// Bytes a step writes.
    block: usize,
    /// The bytes of each thumbnail the prop keeps (72 or 128): its memory is [`bank_bytes`] of it.
    size: usize,
    sent: [u8; BANK],
    /// What the screen draws, as far as the blocks sent say: it outlives the memory, which a closed screen loses.
    drawn: [u8; BANK],
    /// Bytes whose `drawn` is not known (another run of the app wrote them, a clear that may have been lost).
    unsure: [bool; BANK],
    /// Those the last clear made so.
    clearing: Vec<usize>,
    /// The owner's: blanks go as [`BLANK`], a new page clears first.
    owner: bool,
    /// Whether `sent` is known (cleared, then written); after a reload the screen's memory is not.
    known: bool,
    /// The next of the page's blocks resent when nothing differs, and how many went since the header did.
    resync: usize,
    since_header: usize,
    /// The owner's blocks still to go once more, at the pace of new ones, since something last changed: what was lost on
    /// the way is put right in seconds, not at the resends' slow pace.
    again: usize,
    /// The blocks the page reads, in the order they are resent, and the page they are for.
    page_blocks: (u8, Vec<usize>),
    order: Vec<std::ops::Range<usize>>,
    /// The block whose values go next (the pointer rests at 0), and the block the pointer moves to next.
    queued: Option<usize>,
    pending: Option<usize>,
    /// The page the memory's words are of, since it was last clear.
    page: Option<u8>,
    /// The last block the pointer moved to: closing may have come before it was read.
    last: Option<usize>,
    /// The pointer rests at 0.
    resting: bool,
    /// The block in its steps (or the last one) is a resend: nothing differed when it was picked.
    resending: bool,
}

impl Audience {
    /// The owner's screen: what it draws is not known yet (the app may start with the avatar worn).
    pub fn owner(size: usize) -> Self {
        Self { owner: true, unsure: [true; BANK], ..Self::new(LOCAL_VALUES, size) }
    }

    /// Everyone else's screen, `block` synced values a step.
    pub fn new(block: usize, size: usize) -> Self {
        Self {
            block: block.max(2),
            size,
            sent: [0; BANK],
            drawn: [0; BANK],
            unsure: [false; BANK],
            clearing: Vec::new(),
            owner: false,
            known: false,
            resync: 0,
            since_header: 0,
            again: 0,
            page_blocks: (0, Vec::new()),
            order: priority(size),
            queued: None,
            pending: None,
            page: None,
            last: None,
            resting: false,
            resending: false,
        }
    }

    pub fn blocks(&self) -> usize {
        bank_bytes(self.size).div_ceil(self.block)
    }

    /// The screen's memory is unknown again (messages lost): it is cleared first, and what the owner's draws is unknown.
    pub fn forget(&mut self) {
        if self.owner {
            self.unsure = [true; BANK];
        }
        self.known = false;
        self.queued = None;
        self.pending = None;
        self.resting = false;
        self.resending = false;
    }

    /// The owner's screen closed: its memory is gone, what it draws stays for the next opening, which then sends only
    /// what differs (a clear would change nothing: it draws over the memory's words alone), and the page once more after.
    pub fn closed(&mut self) {
        if self.known {
            self.cleared(false);
            self.again = usize::MAX;
        }
    }

    /// The last clear was read by the avatar: nothing is drawn where the memory held something.
    pub fn clear_read(&mut self) {
        for i in std::mem::take(&mut self.clearing) {
            (self.drawn[i], self.unsure[i]) = (0, false);
        }
    }

    /// The screen's memory is clear without a step saying so (closing cleared everyone else's; a loaded avatar starts
    /// clear); what it draws stays. `pointer_writes_nothing`: the pointer was left where it writes nothing (closed), so a block's values
    /// may go first.
    pub fn cleared(&mut self, pointer_writes_nothing: bool) {
        // A block between its steps may have been drawn or not.
        if let Some(block) = self.queued.or(self.pending).or(self.last).filter(|_| self.owner) {
            self.unsure[block * self.block..((block + 1) * self.block).min(BANK)].fill(true);
        }
        self.known = true;
        self.sent = [0; BANK];
        self.queued = None;
        self.pending = None;
        self.page = None;
        self.last = None;
        self.resting = pointer_writes_nothing;
        self.resending = false;
    }

    /// The pointer was moved where it writes nothing (a dropped card's freeze, 253), a block's steps not under way: the
    /// next block's values may go first.
    pub fn park(&mut self) {
        if !self.mid_block() {
            self.resting = true;
        }
    }

    /// Whether a block is between its steps: nothing else may use the channel until it is done.
    pub fn mid_block(&self) -> bool {
        self.queued.is_some() || self.pending.is_some()
    }

    /// Something else moved the pointer onto a block of its own (the link card's): the next block rests first, or its
    /// values would write that block.
    pub fn moved_elsewhere(&mut self) {
        if !self.mid_block() {
            self.resting = false;
        }
    }

    /// Whether the block in its steps, or the last one, was sent again only because nothing differed.
    pub fn resending(&self) -> bool {
        self.resending
    }

    /// Whether the memory holds all of `want` its page reads, no block being in its steps: what goes next would only
    /// be sent again.
    pub fn settled(&self, want: &[u8; BANK]) -> bool {
        self.known && !self.mid_block() && self.differing(&self.presentable(want)).is_none()
    }

    /// [`Self::settled`], no blank left to send where something else may still be drawn, and every block sent once more:
    /// only the slow resends remain.
    pub fn whole(&self, want: &[u8; BANK]) -> bool {
        self.settled(want) && self.again == 0 && self.doubtful(want[PAGE]).is_none()
    }

    /// The next step for `want`: the owner's new page's clear, else the next block (a changed one by urgency, else one in turn)
    /// in three steps, the pointer to 0, its values, the pointer to it.
    pub fn step(&mut self, want: &[u8; BANK]) -> Send {
        // The owner's new page: the memory is cleared first (a block between its steps with it), then the header goes.
        // Everyone else's is not: clearing closes their screen, after which its old text stays drawn; as it is, each blank
        // replaces what it should.
        if self.owner && self.known && self.page.is_some_and(|page| page != want[PAGE]) {
            self.known = false;
        }
        if !self.known {
            // Clearing writes nothing: the next block's values may go at once. It may be lost, and then what was drawn
            // still is: the blanks there go too, after the page.
            if self.owner {
                self.clearing = (0..BANK).filter(|&i| self.live(i)).collect();
                for &i in &self.clearing {
                    self.unsure[i] = true;
                }
            }
            self.cleared(true);
            return Send::Clear;
        }
        if let Some(block) = self.pending.take() {
            self.resting = false;
            self.last = Some(block);
            return Send::Pointer(block);
        }
        let block = match self.queued.take() {
            Some(block) => block,
            None => {
                let next = self.next(want);
                self.resending = next.is_none();
                let block = next.unwrap_or_else(|| {
                    let block = self.resend(want[PAGE]);
                    self.refill(block, want);
                    block
                });
                if !self.resting {
                    self.resting = true;
                    self.queued = Some(block);
                    return Send::Rest;
                }
                block
            }
        };
        self.pending = Some(block);
        self.page = Some(want[PAGE]);
        Send::Values(block, self.bytes(block))
    }

    /// Whether the memory must be cleared before writing (and is then taken as clear).
    pub fn take_clear(&mut self) -> bool {
        if self.known {
            return false;
        }
        self.known = true;
        self.sent = [0; BANK];
        true
    }

    /// Whether the memory's word of byte `i` is not zero.
    fn live(&self, i: usize) -> bool {
        let word = i & !1;
        self.sent[word] != 0 || self.sent[word + 1] != 0
    }

    /// What byte `i` counts as: to the owner what it draws, where that is known (an avatar worn while the screen was
    /// closed still draws the last page: only what changed goes); else what the memory holds.
    fn shown(&self, i: usize) -> u8 {
        if self.owner && !self.unsure[i] { self.drawn[i] } else { self.sent[i] }
    }

    /// Whether byte `i`, a blank, still shows what an earlier page drew there.
    fn stale(&self, i: usize) -> bool {
        !self.unsure[i] && self.sent[i] == 0 && self.drawn[i] != 0 && !self.live(i)
    }

    /// The first block of page `page` with a byte whose drawing is not known.
    fn doubtful(&self, page: u8) -> Option<usize> {
        let mask = visible(page, self.size);
        (0..BANK).find(|&i| self.unsure[i] && mask[i]).map(|i| i / self.block)
    }

    /// `block` is written: what its words draw from then on. (`live`: which were not zero before; a zero written over a
    /// zero draws nothing, except the owner's [`BLANK`].)
    fn wrote(&mut self, block: usize, live: impl Fn(usize) -> bool) {
        self.clearing.clear();
        for i in block * self.block..((block + 1) * self.block).min(BANK) {
            if self.owner || self.live(i) || live(i) {
                self.drawn[i] = self.sent[i];
                self.unsure[i] = false;
            }
        }
    }

    /// What `want` holds once the thumbnails' layer counts say only what this audience has whole: a layer is counted
    /// once every byte of it was sent.
    fn presentable(&self, want: &[u8; BANK]) -> [u8; BANK] {
        let mut out = *want;
        for p in 0..PICTURES {
            let at = PICTURES_AT + p * self.size;
            let mut layers = 0;
            for layer in 1..=thumbnail::layers_in(self.size) {
                let end = at + layer_end(layer);
                if want[LAYER_COUNTS + p] as usize >= layer && (at..end).all(|i| self.shown(i) == want[i] && (self.owner || !self.stale(i))) {
                    layers = layer as u8;
                } else {
                    break;
                }
            }
            out[LAYER_COUNTS + p] = layers;
        }
        out
    }

    /// The most urgent block whose bytes the page reads differ from `want` (already [`Self::presentable`]): the header,
    /// the texts, then the thumbnails a layer at a time, the layers' count once a layer of them all went (one block
    /// saying so for the five, rather than one per thumbnail).
    fn differing(&self, want: &[u8; BANK]) -> Option<usize> {
        let mask = visible(want[PAGE], self.size);
        // The first block holding a byte of `range` (only those count) that differs, or is drawn as an earlier page left it.
        let first_of = |range: std::ops::Range<usize>, stale: bool| {
            let mut b = range.start / self.block;
            while b * self.block < range.end {
                let (from, to) = ((b * self.block).max(range.start), ((b + 1) * self.block).min(range.end));
                if (from..to).any(|i| mask[i] && (self.shown(i) != want[i] || (stale && !self.owner && self.stale(i)))) {
                    return Some(b);
                }
                b += 1;
            }
            None
        };
        let first = |range| first_of(range, true);
        let counted = |level: u8| (0..PICTURES).any(|p| mask[LAYER_COUNTS + p] && self.shown(LAYER_COUNTS + p) < want[LAYER_COUNTS + p].min(level));
        // A thumbnail that changed hides first (its layers' count down), so its old layers never show with the new.
        if (0..PICTURES).any(|p| mask[LAYER_COUNTS + p] && want[LAYER_COUNTS + p] < self.shown(LAYER_COUNTS + p)) {
            return Some(LAYER_COUNTS / self.block);
        }
        // So does one an earlier page left drawn, or what it greyed out.
        if let Some(b) = first(0..LAYER_COUNTS) {
            return Some(b);
        }
        if let Some(i) = (LAYER_COUNTS..HEADER).find(|&i| mask[i] && self.stale(i) && (!self.owner || self.shown(i) != want[i])) {
            return Some(i / self.block);
        }
        // Everyone else gets the page's own texts before the blanks: over the text channel each costs two slow blocks.
        if let Some(b) = first_of(TEXT..PICTURES_AT, self.owner).or_else(|| first(TEXT..PICTURES_AT)) {
            return Some(b);
        }
        for layer in 1..=thumbnail::layers_in(self.size) {
            if let Some(b) = layer_bytes(self.size, layer).find_map(&first) {
                return Some(b);
            }
            if counted(layer as u8) {
                return Some(LAYER_COUNTS / self.block);
            }
        }
        first(LAYER_COUNTS..HEADER)
    }

    /// The next block to write for `want`, by urgency, and marks it sent; `None` when the screen holds all its page
    /// reads. The block's other bytes are sent as the memory holds them.
    pub fn next(&mut self, want: &[u8; BANK]) -> Option<usize> {
        let want = self.presentable(want);
        let block = self.differing(&want).or_else(|| self.doubtful(want[PAGE]))?;
        let mask = visible(want[PAGE], self.size);
        let range = block * self.block..((block + 1) * self.block).min(BANK);
        let before = self.sent;
        for i in range.clone() {
            if mask[i] {
                self.sent[i] = want[i];
            }
        }
        if !self.owner {
            // A blank word drawn otherwise: what is drawn goes once more, and the blank next, as any change.
            let stale: Vec<usize> = range.filter(|&i| mask[i] && self.stale(i) && before[i & !1] == 0 && before[i | 1] == 0).collect();
            for i in stale {
                let word = i & !1;
                (self.sent[word], self.sent[word + 1]) = (self.drawn[word], self.drawn[word + 1]);
            }
        }
        self.wrote(block, |i| before[i & !1] != 0 || before[i | 1] != 0);
        if self.owner {
            self.again = usize::MAX;
        }
        Some(block)
    }

    /// A block to write again while nothing differs (for whoever loaded the avatar since, and to repair a block
    /// VRChat dropped): page `page`'s blocks in turn, its texts before its pictures, the header every [`HEADER_EVERY`].
    pub fn resend(&mut self, page: u8) -> usize {
        if self.page_blocks.0 != page || self.page_blocks.1.is_empty() {
            let mask = visible(page, self.size);
            let mut blocks: Vec<usize> = Vec::new();
            for range in &self.order {
                for b in range.start / self.block..range.end.div_ceil(self.block) {
                    let read = (b * self.block..((b + 1) * self.block).min(BANK)).any(|i| mask[i]);
                    if read && !blocks.contains(&b) {
                        blocks.push(b);
                    }
                }
            }
            self.page_blocks = (page, blocks);
            self.resync = 0;
        }
        self.since_header += 1;
        let blocks = &self.page_blocks.1;
        if self.again == usize::MAX {
            // From the first, the header in between counted.
            self.resync = 0;
            self.again = blocks.len() + blocks.len().div_ceil(HEADER_EVERY - 1);
        }
        self.again = self.again.saturating_sub(1);
        let block = if self.since_header >= HEADER_EVERY {
            0
        } else {
            let block = blocks[self.resync % blocks.len()];
            self.resync = (self.resync + 1) % blocks.len();
            block
        };
        if block == 0 {
            self.since_header = 0;
        }
        self.wrote(block, |_| false);
        block
    }

    /// The owner's memory of `block`, lost when the screen closed though what it drew stayed, is `want`'s again.
    fn refill(&mut self, block: usize, want: &[u8; BANK]) {
        if self.owner {
            let (want, mask) = (self.presentable(want), visible(want[PAGE], self.size));
            for i in (block * self.block..((block + 1) * self.block).min(BANK)).filter(|&i| mask[i]) {
                self.sent[i] = want[i];
            }
            self.wrote(block, |_| false);
        }
    }

    /// The bytes of `block` as this audience holds them.
    pub fn bytes(&self, block: usize) -> Vec<u8> {
        let from = block * self.block;
        (from..from + self.block).map(|i| self.sent.get(i).copied().unwrap_or(0)).collect()
    }
}

fn parameter(name: &str) -> String {
    format!("{}{name}", orbiters_core::osc::PARAMETERS_PREFIX)
}

/// The screen's local parameters (contracts `Docs/n4n0.md`, Screen).
pub mod local {
    use orbiters_contracts::n4n0::params;

    pub const OPEN: &str = params::SCREEN_OPEN;
    pub const POINTER: &str = params::SCREEN_POINTER;
    pub const VALUE_PREFIX: &str = params::SCREEN_VALUE_PREFIX;
    /// `N4N0/Screen/Touch/L0` …: how near the left (`L`) or right (`R`) index fingertip is to each touch point (0 to 1).
    pub const TOUCH_PREFIX: &str = params::SCREEN_TOUCH_PREFIX;
    /// `N4N0/Screen/Aim/L0` …: how near the point along each index finger is (screen version 7).
    pub const AIM_PREFIX: &str = params::SCREEN_AIM_PREFIX;
    /// `N4N0/Screen/Others0` …: how near everyone else's index fingertips are (screen version 7).
    pub const OTHERS_PREFIX: &str = params::SCREEN_OTHERS_PREFIX;
    /// `N4N0/Screen/Eye0` … and `N4N0/Screen/Gaze0` …: how near the eyes and the gaze point are to each touch point
    /// (desktop mode's looking).
    pub const EYE_PREFIX: &str = params::SCREEN_EYE_PREFIX;
    pub const GAZE_PREFIX: &str = params::SCREEN_GAZE_PREFIX;

    pub fn value(i: usize) -> String {
        format!("{VALUE_PREFIX}{i}")
    }
}

/// The owner's step through the local pointer (block `b` is pointer `b + 1`) or values.
pub fn local_messages(send: &Send) -> Vec<Message> {
    match send {
        Send::Rest => vec![(parameter(local::POINTER), OscType::Int(0))],
        Send::Values(_, bytes) => {
            // A blank word goes as one that is drawn ([`BLANK`]).
            let blank = |i: usize| i % 2 == 0 && bytes[i] == 0 && bytes.get(i + 1).is_none_or(|b| *b == 0);
            let value = |i: usize| if blank(i) { BLANK } else { n4n0::sync_value(bytes[i]) };
            (0..bytes.len()).map(|i| (parameter(&local::value(i)), OscType::Float(value(i)))).collect()
        }
        Send::Pointer(block) => vec![(parameter(local::POINTER), OscType::Int(*block as i32 + 1))],
        Send::Clear => local_clear(),
    }
}

/// The owner's screen memory cleared.
pub fn local_clear() -> Vec<Message> {
    vec![(parameter(local::POINTER), OscType::Int(LOCAL_CLEAR))]
}

pub fn local_open(open: bool) -> Message {
    (parameter(local::OPEN), OscType::Bool(open))
}

/// The first `N4N0/Text/Pointer` of the screen for a prop with `sync` values: right after the panel's blocks.
pub fn first_pointer(sync: usize) -> usize {
    n4n0::pointer_count(sync) + 1
}

/// Whether a prop with `sync` values and thumbnails of `size` bytes can address the whole screen through
/// `N4N0/Text/Pointer` (pointers up to 252: 253 freezes a dropped card, 254 closes the screen): 128-byte thumbnails need
/// 8 values or more.
pub fn fits(sync: usize, size: usize) -> bool {
    thumbnail::SIZES.contains(&size) && first_pointer(sync) + bank_bytes(size).div_ceil(sync) - 1 < POINTER_SCREEN_DROP as usize
}

/// Everyone else's step through the text panel's synced pointer (block `b` is pointer `first_pointer(sync) + b`) or
/// values.
pub fn synced_messages(sync: usize, send: &Send) -> Vec<Message> {
    match send {
        Send::Rest => vec![(parameter(params::TEXT_POINTER), OscType::Int(0))],
        Send::Values(_, bytes) => {
            bytes.iter().take(sync).enumerate().map(|(i, &b)| (parameter(&params::text_sync(i)), OscType::Float(n4n0::sync_value(b)))).collect()
        }
        Send::Pointer(block) => vec![(parameter(params::TEXT_POINTER), OscType::Int((first_pointer(sync) + block) as i32))],
        Send::Clear => synced_close(),
    }
}

/// Everyone else's screen closes (and clears).
pub fn synced_close() -> Vec<Message> {
    vec![(parameter(params::TEXT_POINTER), OscType::Int(POINTER_SCREEN_CLOSE))]
}

/// The link card's memory (screen version 7, contracts `n4n0::card`): the words of `bank` (a card page's frame) the card
/// keeps, two bytes each, its picture's with `picture`.
pub fn card_bytes(bank: &[u8; BANK], size: usize, picture: bool) -> Vec<u8> {
    n4n0::card::words(size, picture).into_iter().flat_map(|w| [bank[2 * w], bank[2 * w + 1]]).collect()
}

/// Everyone's copy of the link card's memory, as the synced channel's steps wrote it (every client reads the card's
/// blocks, its owner's too): a new card clears it first, then each block that differs goes in the screen's three steps
/// (the pointer to 0, its values, the pointer to it); once all went, they go again in turn now and then, for whoever
/// loaded the avatar since.
pub struct CardSender {
    sync: usize,
    want: Vec<u8>,
    sent: Vec<u8>,
    /// The memory must be cleared first (a new card, an avatar load).
    clear: bool,
    /// The next block resent in turn, and when the next pass of resends is due.
    resend: usize,
    resend_due: Option<std::time::Instant>,
    queued: Option<usize>,
    pending: Option<(usize, Vec<u8>)>,
    resting: bool,
    /// How long after the memory went whole its blocks go again ([`CARD_RESEND`] for the card).
    every: std::time::Duration,
}

/// How long after a card went whole its blocks go again (one pass), for whoever loaded the avatar since.
pub const CARD_RESEND: std::time::Duration = std::time::Duration::from_secs(30);

impl CardSender {
    /// A sender for a card of `bytes` on a prop with `sync` values; its memory is cleared first.
    pub fn new(sync: usize, bytes: Vec<u8>) -> Self {
        let sync = sync.max(2);
        Self { sync, sent: vec![0; bytes.len()], want: bytes, clear: true, resend: 0, resend_due: None, queued: None, pending: None, resting: false, every: CARD_RESEND }
    }

    /// The same sender, its passes of resends `every` apart (the hand player's memory: 10 s, contracts A4).
    pub fn resending_every(mut self, every: std::time::Duration) -> Self {
        self.every = every;
        self
    }

    /// The same card's bytes again (its picture arrived): what changed goes next.
    pub fn update(&mut self, bytes: Vec<u8>) {
        if bytes.len() == self.want.len() {
            self.want = bytes;
        }
    }

    /// What the memory should hold.
    pub fn wanted(&self) -> &[u8] {
        &self.want
    }

    /// The memory was cleared without a step saying so (an avatar loaded): everything goes again, cleared first.
    pub fn forget(&mut self) {
        self.clear = true;
        self.queued = None;
        self.pending = None;
        self.resting = false;
    }

    /// Something else (the screen, the panel) moved the pointer onto a block of its own: the next block rests first.
    pub fn moved_elsewhere(&mut self) {
        if !self.mid_block() {
            self.resting = false;
        }
    }

    pub fn blocks(&self) -> usize {
        self.want.len().div_ceil(self.sync)
    }

    /// When the next pass of resends is due, while nothing else waits.
    pub fn resend_due(&self) -> Option<std::time::Instant> {
        self.resend_due
    }

    /// Whether a block is between its steps: nothing else may use the channel until it is done.
    pub fn mid_block(&self) -> bool {
        self.queued.is_some() || self.pending.is_some()
    }

    /// Whether the card has a step to send at `now`: the clear, a block between its steps, one that differs, or a pass
    /// of resends (under way, or due).
    pub fn wants(&self, now: std::time::Instant) -> bool {
        self.clear || self.mid_block() || self.differing().is_some() || self.resend > 0 || self.resend_due.is_some_and(|due| now >= due)
    }

    fn differing(&self) -> Option<usize> {
        (0..self.blocks()).find(|&b| {
            let range = b * self.sync..((b + 1) * self.sync).min(self.want.len());
            self.want[range.clone()] != self.sent[range]
        })
    }

    fn bytes(&self, block: usize) -> Vec<u8> {
        let mut out = vec![0; self.sync];
        let from = block * self.sync;
        let to = (from + self.sync).min(self.want.len());
        out[..to - from].copy_from_slice(&self.want[from..to]);
        out
    }

    /// The next step at `now`: the clear, else the next block in three steps (a differing one, else one in turn).
    pub fn step(&mut self, now: std::time::Instant) -> Send {
        if self.clear {
            self.clear = false;
            self.sent.iter_mut().for_each(|b| *b = 0);
            // The clear writes no block: the next block's values may go at once.
            self.resting = true;
            return Send::Clear;
        }
        if let Some((block, bytes)) = self.pending.take() {
            self.resting = false;
            let from = block * self.sync;
            let to = (from + self.sync).min(self.want.len());
            // Intent may change during the Values to Pointer interval.
            self.sent[from..to].copy_from_slice(&bytes[..to - from]);
            // The card went whole for the first time: its first pass of resends waits.
            if self.differing().is_none() && self.resend == 0 && self.resend_due.is_none() {
                self.resend_due = Some(now + self.every);
            }
            return Send::Pointer(block);
        }
        let block = match self.queued.take() {
            Some(block) => block,
            None => {
                let block = match self.differing() {
                    Some(block) => block,
                    None => {
                        // All went: a pass of resends, a block a step, then a wait before the next pass.
                        self.resend_due = None;
                        let block = self.resend;
                        self.resend += 1;
                        if self.resend >= self.blocks() {
                            self.resend = 0;
                            self.resend_due = Some(now + self.every);
                        }
                        block
                    }
                };
                if !self.resting {
                    self.resting = true;
                    self.queued = Some(block);
                    return Send::Rest;
                }
                block
            }
        };
        let bytes = self.bytes(block);
        self.pending = Some((block, bytes.clone()));
        Send::Values(block, bytes)
    }
}

/// The card's step through the synced channel (block `b` is pointer `n4n0::card::first_pointer(sync, size) + b`; the
/// clear, pointer 252).
pub fn card_messages(sync: usize, size: usize, send: &Send) -> Vec<Message> {
    match send {
        Send::Rest => vec![(parameter(params::TEXT_POINTER), OscType::Int(0))],
        Send::Values(_, bytes) => {
            bytes.iter().take(sync).enumerate().map(|(i, &b)| (parameter(&params::text_sync(i)), OscType::Float(n4n0::sync_value(b)))).collect()
        }
        Send::Pointer(block) => vec![(parameter(params::TEXT_POINTER), OscType::Int((n4n0::card::first_pointer(sync, size) + block) as i32))],
        Send::Clear => vec![(parameter(params::TEXT_POINTER), OscType::Int(n4n0::card::POINTER_CLEAR))],
    }
}

/// Everyone else's copy of the screen's place and size (screen version 18, contracts `n4n0::place`): one block of the text
/// channel, sent in the screen's three steps (the pointer to 0, its values, the pointer to it). The settling pointer says
/// "go there" and stays up longer, as `N4N0/Screen/Settle` did; the quiet one carries a new size, and the place again now and
/// then for whoever loaded the avatar since.
pub struct PlaceSender {
    sync: usize,
    /// The block to send next (bytes, settling), and the one between its steps.
    want: Option<([u8; 4], bool)>,
    queued: Option<([u8; 4], bool)>,
    pending: Option<bool>,
    /// The pointer writes nothing now: the values may go at once.
    resting: bool,
}

impl PlaceSender {
    pub fn new(sync: usize) -> Self {
        Self { sync: sync.max(4), want: None, queued: None, pending: None, resting: false }
    }

    /// The block to send at the next turn; a settling one is never downgraded by a quiet one waiting with it.
    pub fn send(&mut self, bytes: [u8; 4], settle: bool) {
        let settle = settle || self.want.is_some_and(|(_, s)| s);
        self.want = Some((bytes, settle));
    }

    /// The text channel's values (4, 8 or 16), as the panel's sender says.
    pub fn set_sync(&mut self, sync: usize) {
        self.sync = sync.max(4);
    }

    /// Nothing waits any more (another avatar, the screen closed for everyone).
    pub fn forget(&mut self) {
        self.want = None;
        self.queued = None;
        self.pending = None;
        self.resting = false;
    }

    /// Something else moved the pointer onto a block of its own: the next block rests first.
    pub fn moved_elsewhere(&mut self) {
        if !self.mid_block() {
            self.resting = false;
        }
    }

    /// Whether a block is between its steps: nothing else may use the channel until it is done.
    pub fn mid_block(&self) -> bool {
        self.queued.is_some() || self.pending.is_some()
    }

    /// Whether there is a step to send.
    pub fn wants(&self) -> bool {
        self.want.is_some() || self.mid_block()
    }

    /// The next step: the pointer to 0 (unless it writes nothing already), the values, the pointer to the block.
    pub fn step(&mut self) -> PlaceSend {
        if let Some(settle) = self.pending.take() {
            self.resting = false;
            return PlaceSend::Pointer(settle);
        }
        let Some((bytes, settle)) = self.queued.take().or_else(|| self.want.take()) else { return PlaceSend::Nothing };
        if !self.resting {
            self.resting = true;
            self.queued = Some((bytes, settle));
            return PlaceSend::Rest;
        }
        self.pending = Some(settle);
        PlaceSend::Values(bytes)
    }

    /// The step's messages on the text channel.
    pub fn messages(&self, send: &PlaceSend) -> Vec<Message> {
        let (quiet, settles) = n4n0::place::pointers(self.sync);
        match send {
            PlaceSend::Nothing => Vec::new(),
            PlaceSend::Rest => vec![(parameter(params::TEXT_POINTER), OscType::Int(0))],
            PlaceSend::Values(bytes) => (0..self.sync)
                .map(|i| (parameter(&params::text_sync(i)), OscType::Float(n4n0::sync_value(bytes.get(i).copied().unwrap_or(0)))))
                .collect(),
            PlaceSend::Pointer(settle) => vec![(parameter(params::TEXT_POINTER), OscType::Int(if *settle { settles } else { quiet }))],
        }
    }
}

/// A step of [`PlaceSender`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceSend {
    Nothing,
    Rest,
    Values([u8; 4]),
    /// The pointer on the block, settling or not: it stays there a whole step (a settling one longer).
    Pointer(bool),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::{Target, RESULTS_PER_PAGE};
    use crate::youtube::{Results, Video};

    fn results_menu() -> Menu {
        let mut menu = Menu::default();
        menu.open();
        let _ = menu.search_for("lofi");
        let videos = (0..7).map(|i| Video {
            id: format!("video{i:06}"),
            title: format!("Song {i}"),
            channel: "Lofi Girl".into(),
            duration: Some("1:00".into()),
            live: false,
        });
        let _ = menu.results_arrived(1, Results { videos: videos.collect(), continuation: None }, false);
        menu
    }

    fn picture(seed: u8) -> Picture {
        let pixels: Vec<[f32; 3]> = (0..thumbnail::WIDTH * thumbnail::HEIGHT)
            .map(|i| {
                let (x, y) = ((i % thumbnail::WIDTH) as f32 / 64.0, (i / thumbnail::WIDTH) as f32 / 36.0);
                [(x + seed as f32 * 0.1).fract(), y, ((x * 3.0 + y) * 0.5 + seed as f32 * 0.07).fract()]
            })
            .collect();
        Picture::new(&pixels)
    }

    #[test]
    fn a_results_page_holds_its_texts_states_and_pictures() {
        let menu = results_menu();
        let thumb = picture(9);
        let frame = Frame::new(&menu, Some(1), None, Flags { listening: true, ..Default::default() }, 72, &|id| (id == "video000001").then(|| thumb.clone()));
        let bank = frame.bank;
        assert_eq!(bank[PAGE], ScreenPage::Results as u8);
        assert_eq!(bank[FLAGS], 1);
        assert_eq!((bank[HOVER], bank[PRESSED]), (2, 0));
        let layout = Frame::layout(&menu);
        let title = layout.slots.iter().find(|s| s.content == layout::Content::ResultTitle(1)).unwrap();
        let at = TEXT + title.offset as usize;
        let glyphs: String = bank[at..at + 6].iter().map(|&g| n4n0::glyphs()[g as usize]).collect();
        assert_eq!(glyphs, "Song 1");
        // Five results on page one: nothing hidden among rows; "previous" hidden.
        let previous = layout.elements.iter().position(|e| e.target == Target::Previous).unwrap();
        assert_eq!(bank[HIDDEN + previous / 7] >> (previous % 7) & 1, 1);
        assert_eq!(bank[LAYER_COUNTS + 1], 3, "72 bytes: three layers");
        assert_eq!(bank[LAYER_COUNTS], 0, "no thumbnail for the first result yet");
        assert_eq!(&bank[PICTURES_AT + 72..PICTURES_AT + 144], thumb.bytes(72), "result 1's thumbnail, as encoded");
        assert!(bank[bank_bytes(72)..].iter().all(|&b| b == 0), "nothing past 744 bytes");
        assert!(bank.iter().all(|&b| b != n4n0::UNSENDABLE), "every byte can be sent");
        // 128-byte thumbnails: four layers, result 1 from byte 384 + 128.
        let large = Frame::new(&menu, None, None, Flags::default(), 128, &|id| (id == "video000001").then(|| thumb.clone())).bank;
        assert_eq!(large[LAYER_COUNTS + 1], 4);
        assert_eq!(&large[PICTURES_AT + 128..PICTURES_AT + 256], thumb.bytes(128));
        assert_eq!(Frame::new(&Menu::default(), None, None, Flags::default(), 72, &|_| None).bank, [0; BANK], "closed: empty");
        assert_eq!(RESULTS_PER_PAGE, PICTURES);
    }

    #[test]
    fn everyone_gets_header_texts_then_pictures_by_layer() {
        let menu = results_menu();
        let thumb = picture(3);
        let want = Frame::new(&menu, None, None, Flags::default(), 72, &|_| Some(thumb.clone())).bank;
        let mut everyone = Audience::new(8, 72);
        assert!(everyone.take_clear());
        assert!(!everyone.take_clear(), "once");
        let mut order = Vec::new();
        while let Some(block) = everyone.next(&want) {
            order.push(block);
            assert!(order.len() < 400, "it ends");
        }
        assert_eq!(everyone.sent, want, "everything arrives");
        assert_eq!(order[0], 0, "the header first");
        let text_blocks = (TEXT / 8)..PICTURES_AT.div_ceil(8);
        let first_picture = order.iter().position(|&b| b * 8 >= PICTURES_AT).unwrap();
        assert!(order[..first_picture].iter().filter(|&&b| text_blocks.contains(&b)).count() > 20, "texts before pictures");
        // After the first layer of every picture, the header says one layer each before any second-layer byte goes.
        let layer_header = order.iter().position(|&b| b == LAYER_COUNTS / 8).unwrap();
        assert!(layer_header > first_picture);
        let first_layer: Vec<usize> = layer_bytes(72, 1).map(|r| r.start / 8).collect();
        assert!(first_layer.iter().all(|b| order[..layer_header].contains(b)), "every first layer before the count");
        // Owner: 16 bytes a step, the same content.
        let mut owner = Audience::owner(72);
        owner.take_clear();
        let mut steps = 0;
        while owner.next(&want).is_some() {
            steps += 1;
        }
        assert_eq!(owner.sent, want);
        // Every block once (some twice: a 16-byte block may hold two thumbnails' layers), and the layers' count again once
        // per layer of them all (not once per thumbnail).
        assert!(steps <= bank_bytes(72).div_ceil(LOCAL_VALUES) + 2 * PICTURES + 3, "{steps} steps");
        // Nothing left: resend in turn.
        assert_eq!(owner.next(&want), None);
        assert!(owner.settled(&want));
        assert_eq!((owner.resend(want[PAGE]), owner.resend(want[PAGE])), (0, 1));
    }

    #[test]
    fn a_page_s_unread_bytes_are_never_sent_and_the_header_comes_back_often() {
        // The results page sent whole, then Home: its slots and header only.
        let mut menu = results_menu();
        let mut everyone = Audience::new(8, 72);
        everyone.cleared(false);
        let thumb = picture(3);
        let results = Frame::public(&menu, Flags::default(), 72, &|_| Some(thumb.clone())).bank;
        while everyone.next(&results).is_some() {}
        let _ = menu.press(Target::Back);
        let _ = menu.press(Target::Back);
        let home = Frame::public(&menu, Flags::default(), 72, &|_| None).bank;
        assert_eq!(home[PAGE], ScreenPage::Home as u8);
        assert_eq!(everyone.step(&home), Send::Rest, "no clear: it would close their screen with the last page still drawn");
        let mut blocks = 0;
        while everyone.next(&home).is_some() {
            blocks += 1;
        }
        let mask = visible(home[PAGE], 72);
        let read_blocks = (0..BANK.div_ceil(8)).filter(|b| (b * 8..((b + 1) * 8).min(BANK)).any(|i| mask[i])).count();
        assert!(blocks <= read_blocks && read_blocks < 30, "{blocks} blocks for Home's {read_blocks}");
        assert_eq!(everyone.sent[PICTURES_AT..], results[PICTURES_AT..], "no thumbnail byte for Home");
        // Nothing differs: the page's blocks in turn, the header among them every few.
        let resent: Vec<usize> = (0..60).map(|_| everyone.resend(home[PAGE])).collect();
        assert!(resent.iter().all(|&b| (b * 8..((b + 1) * 8).min(BANK)).any(|i| mask[i])), "only blocks Home reads: {resent:?}");
        assert!(resent.windows(HEADER_EVERY).all(|w| w.contains(&0)), "{resent:?}");
    }

    #[test]
    fn everyone_else_never_gets_the_owner_s_finger_or_friends() {
        let mut menu = Menu::default();
        menu.open();
        menu.set_contacts(vec![crate::menu::Contact { id: "u1".into(), name: "Lyra".into() }], true, "");
        let _ = menu.press(Target::Call);
        let owner = Frame::new(&menu, Some(3), Some(4), Flags::default(), 72, &|_| None).bank;
        let public = Frame::public(&menu, Flags::default(), 72, &|_| None).bank;
        assert_eq!((owner[HOVER], owner[PRESSED]), (4, 5));
        assert_eq!((public[HOVER], public[PRESSED]), (0, 0), "no hover: block 0 stays put while the finger moves");
        let lyra: Vec<u8> = "Lyra".chars().map(|c| n4n0::glyph_index(c).unwrap()).collect();
        assert!(owner.windows(4).any(|w| w == lyra));
        assert!(!public.windows(4).any(|w| w == lyra), "no friend's name for everyone else");
    }

    #[test]
    fn a_changed_thumbnail_hides_before_its_layers_change() {
        let menu = results_menu();
        let (a, b) = (picture(3), picture(4));
        let first = Frame::new(&menu, None, None, Flags::default(), 128, &|_| Some(a.clone())).bank;
        let mut owner = Audience::owner(128);
        owner.take_clear();
        while owner.next(&first).is_some() {}
        let second = Frame::new(&menu, None, None, Flags::default(), 128, &|_| Some(b.clone())).bank;
        assert_eq!(owner.next(&second), Some(LAYER_COUNTS / LOCAL_VALUES), "the layers' count first");
        assert!((0..PICTURES).all(|p| owner.sent[LAYER_COUNTS + p] == 0));
        while owner.next(&second).is_some() {}
        assert_eq!(owner.sent, second, "then the new pictures, layer by layer");
    }

    #[test]
    fn messages_and_pointers() {
        assert!(fits(4, 72) && fits(8, 72) && fits(16, 72));
        assert!(!fits(4, 128) && fits(8, 128) && fits(16, 128), "1024 bytes in blocks of 4 would pass pointer 253");
        assert!(!fits(8, 100));
        assert_eq!(first_pointer(8), 17);
        let pointer = format!("{}N4N0/Text/Pointer", orbiters_core::osc::PARAMETERS_PREFIX);
        assert_eq!(synced_messages(8, &Send::Pointer(2)), vec![(pointer.clone(), OscType::Int(19))]);
        assert_eq!(synced_messages(8, &Send::Rest), vec![(pointer, OscType::Int(0))]);
        let m = synced_messages(8, &Send::Values(2, vec![0, 1, 255, 129, 4, 5, 6, 7]));
        assert_eq!(m.len(), 8);
        assert_eq!(m[2].1, OscType::Float(n4n0::sync_value(255)));
        let l = local_messages(&Send::Values(0, vec![1; LOCAL_VALUES]));
        assert_eq!(l.len(), 16);
        assert!(l[15].0.ends_with("N4N0/Screen/Value15"));
        assert_eq!(local_messages(&Send::Pointer(0))[0].1, OscType::Int(1));
    }

    /// The owner's screen memory as the animator writes it: a block takes the values while the pointer is on it,
    /// whichever arrived last; pointer 0 writes nothing.
    fn write(memory: &mut [u8; BANK], pointer: &mut Option<usize>, values: &mut Vec<u8>, size: usize, send: &Send) {
        match send {
            Send::Rest => *pointer = None,
            Send::Pointer(b) => *pointer = Some(*b),
            Send::Values(_, bytes) => *values = bytes.clone(),
            Send::Clear => {
                *pointer = None;
                *memory = [0; BANK];
            }
        }
        if let Some(b) = *pointer {
            for (i, &v) in values.iter().enumerate() {
                if b * size + i < BANK {
                    memory[b * size + i] = v;
                }
            }
        }
    }

    #[test]
    fn blocks_go_in_three_steps_that_never_mix_pointer_and_values() {
        let menu = results_menu();
        let thumb = picture(3);
        for (size, thumbnails) in [(8, 72), (LOCAL_VALUES, 72), (8, 128), (LOCAL_VALUES, 128)] {
            let want = Frame::new(&menu, None, None, Flags::default(), thumbnails, &|_| Some(thumb.clone())).bank;
            let mut audience = Audience::new(size, thumbnails);
            audience.take_clear();
            let (mut memory, mut pointer, mut values) = ([0u8; BANK], None, Vec::new());
            let mut kinds = Vec::new();
            for _ in 0..3 * 400 {
                let send = audience.step(&want);
                kinds.push(std::mem::discriminant(&send));
                write(&mut memory, &mut pointer, &mut values, size, &send);
            }
            assert_eq!(memory, want, "{size} bytes a block, {thumbnails}-byte thumbnails");
            assert!(!audience.mid_block() || kinds.len() % 3 != 0);
            // Rest, values, pointer, in turn.
            assert_eq!(kinds[0], std::mem::discriminant(&Send::Rest));
            assert_eq!(kinds[1], std::mem::discriminant(&Send::Values(0, Vec::new())));
            assert_eq!(kinds[2], std::mem::discriminant(&Send::Pointer(0)));
        }
    }

    #[test]
    fn a_card_keeps_its_page_texts_and_picture_and_goes_whole_then_again_now_and_then() {
        use crate::menu::{Card, Pages};
        let mut menu = Menu { pages: Pages::Ten, ..Default::default() };
        menu.show_card(Card { link: "https://www.youtube.com/watch?v=video000001".into(), title: "Song".into(), video: Some("video000001".into()), left: 0 });
        let thumb = picture(5);
        let owner = Frame::public(&menu, Flags::default(), 72, &|_| Some(thumb.clone())).bank;
        assert_eq!(owner[PAGE], ScreenPage::Card as u8);
        assert_eq!(owner[LAYER_COUNTS], 3);
        assert_eq!(&owner[PICTURES_AT..PICTURES_AT + 72], thumb.bytes(72));
        // The card's memory: its words of the page, the title and link, the picture; nothing else of the page is read.
        let card = card_bytes(&owner, 72, true);
        assert_eq!(card.len(), 2 * n4n0::card::words(72, true).len());
        assert_eq!((card[0], card[2]), (ScreenPage::Card as u8, 3), "the page and the picture's layers");
        assert_eq!(&card[4..4 + 86], &owner[TEXT..TEXT + 86], "the title's two lines and the link");
        assert_eq!(&card[90..], thumb.bytes(72));
        let mask = visible(owner[PAGE], 72);
        assert!((0..BANK).filter(|&i| mask[i] && owner[i] != 0).all(|i| n4n0::card::words(72, true).contains(&(i / 2))), "every byte the page shows is the card's");
        // Cleared, then each block in three steps, then again in turn once the wait is over.
        let start = std::time::Instant::now();
        let mut sender = CardSender::new(8, card.clone());
        assert!(sender.wants(start));
        assert_eq!(sender.step(start), Send::Clear);
        let mut written = vec![0u8; card.len()];
        let mut steps = 0;
        while sender.wants(start) {
            match sender.step(start) {
                Send::Values(b, bytes) => {
                    assert!(matches!(sender.step(start), Send::Pointer(p) if p == b), "the values, then their pointer");
                    let to = (b * 8 + 8).min(card.len());
                    written[b * 8..to].copy_from_slice(&bytes[..to - b * 8]);
                }
                Send::Rest => {}
                other => panic!("{other:?}"),
            }
            steps += 1;
            assert!(steps < 200);
        }
        assert_eq!(written, card, "whole");
        assert!(!sender.wants(start + CARD_RESEND / 2), "nothing more until the wait is over");
        assert!(sender.wants(start + CARD_RESEND), "then a pass of resends");
        let prefix = orbiters_core::osc::PARAMETERS_PREFIX;
        assert_eq!(card_messages(8, 72, &Send::Clear), vec![(format!("{prefix}N4N0/Text/Pointer"), OscType::Int(252))]);
        assert_eq!(card_messages(8, 72, &Send::Pointer(2)), vec![(format!("{prefix}N4N0/Text/Pointer"), OscType::Int(17 + 93 + 2))]);
        // Only the page's own picture is read: the other thumbnails' places are never sent for it, nor resent.
        let mask = visible(owner[PAGE], 72);
        assert!(mask[PICTURES_AT] && !mask[PICTURES_AT + 72] && !mask[bank_bytes(72) - 1]);
        let music = visible(ScreenPage::Music as u8, 72);
        assert!(music[PICTURES_AT] && !music[PICTURES_AT + 72]);
        let results = visible(ScreenPage::Results as u8, 128);
        assert!(results[PICTURES_AT] && results[bank_bytes(128) - 1], "the results read all five");
    }

    #[test]
    fn a_parked_pointer_lets_the_next_block_s_values_go_first() {
        let menu = results_menu();
        let want = Frame::public(&menu, Flags::default(), 72, &|_| None).bank;
        let mut everyone = Audience::new(8, 72);
        everyone.cleared(true);
        assert!(matches!(everyone.step(&want), Send::Values(0, _)), "cleared with the pointer where it writes nothing");
        assert!(matches!(everyone.step(&want), Send::Pointer(0)));
        // The pointer on a block: the next block rests first...
        assert_eq!(everyone.step(&want), Send::Rest);
        assert!(matches!(everyone.step(&want), Send::Values(_, _)));
        assert!(matches!(everyone.step(&want), Send::Pointer(_)));
        // ...unless something moved it where it writes nothing (253) meanwhile.
        everyone.park();
        assert!(matches!(everyone.step(&want), Send::Values(_, _)), "no rest needed");
        // Parking mid-block changes nothing: the block's pointer still goes.
        everyone.park();
        assert!(matches!(everyone.step(&want), Send::Pointer(_)));
    }

    #[test]
    #[ignore = "a measure, run by hand: cargo test -p orbiters-n4n0-core steps_to_show_a_page -- --ignored --nocapture"]
    fn steps_to_show_a_page() {
        use crate::menu::Contact;
        let pages: [(&str, Target, bool, usize); 5] =
            [("Call, not ready", Target::Call, false, 0), ("Call, none online", Target::Call, true, 0), ("Call, 4 friends", Target::Call, true, 4), ("Light", Target::Light, true, 0), ("3D picture", Target::Photo, true, 0)];
        for (name, target, ready, friends) in pages {
            let mut menu = Menu::default();
            menu.open();
            let contacts = (0..friends).map(|i| Contact { id: format!("u{i}"), name: format!("Friend number {i}") }).collect();
            menu.set_contacts(contacts, ready, if ready { "" } else { "Link your VRChat account to use calls." });
            let mut audience = Audience::owner(128);
            let home = Frame::new(&menu, None, None, Flags::default(), 128, &|_| None).bank;
            while !audience.settled(&home) {
                audience.step(&home);
            }
            let _ = menu.press(target);
            let want = Frame::new(&menu, None, None, Flags::default(), 128, &|_| None).bank;
            let (mut memory, mut pointer, mut values) = ([0u8; BANK], None, Vec::new());
            let (mut header, mut steps) = (None, 0);
            while !audience.settled(&want) {
                let send = audience.step(&want);
                write(&mut memory, &mut pointer, &mut values, LOCAL_VALUES, &send);
                steps += 1;
                if header.is_none() && memory[PAGE] == want[PAGE] {
                    header = Some(steps);
                }
            }
            eprintln!("{name}: the page after {header:?} steps, all of it after {steps} (at 28 to 40 ms a step)");
        }
    }

    #[test]
    fn the_place_goes_in_three_steps_and_a_settle_is_never_lost_to_a_quiet_block() {
        let mut p = PlaceSender::new(8);
        assert!(!p.wants());
        p.send(n4n0::place::bytes([20, -10, 60], 0.0), true);
        p.send(n4n0::place::bytes([21, -10, 60], 0.0), false);
        assert_eq!(p.step(), PlaceSend::Rest);
        assert!(p.mid_block());
        let values = p.step();
        assert_eq!(values, PlaceSend::Values([21, 246, 60, 0]));
        let messages = p.messages(&values);
        assert_eq!(messages.len(), 8, "every value of the channel");
        assert_eq!(messages[1].1, OscType::Float(-10.0 / 127.0));
        assert_eq!(messages[4].1, OscType::Float(0.0));
        let pointer = p.step();
        assert_eq!(pointer, PlaceSend::Pointer(true), "the settle waited with the newer place");
        assert_eq!(p.messages(&pointer), vec![(parameter(params::TEXT_POINTER), OscType::Int(187))]);
        assert!(!p.wants());
        // The pointer still on the block: the next one rests first; after a clear elsewhere it would not need to.
        p.send(n4n0::place::bytes([0, 0, 45], 1.0), false);
        assert_eq!(p.step(), PlaceSend::Rest);
        assert!(matches!(p.step(), PlaceSend::Values(_)));
        let quiet = p.step();
        assert_eq!(p.messages(&quiet), vec![(parameter(params::TEXT_POINTER), OscType::Int(186))]);
        let mut four = PlaceSender::new(4);
        four.send([1, 2, 3, 4], true);
        four.step();
        let values = four.step();
        assert_eq!(four.messages(&values).len(), 4);
        let pointer = four.step();
        assert_eq!(four.messages(&pointer), vec![(parameter(params::TEXT_POINTER), OscType::Int(251))]);
    }
}

#[test]
fn lost_resize() {
    use std::time::{Duration, Instant};
    let t = Instant::now();
    let mut bytes = vec![0; 96];
    bytes[0] = 1;
    bytes[4] = 4;
    let mut c = CardSender::new(8, bytes.clone()).resending_every(Duration::from_secs(10));
    assert_eq!(c.step(t), Send::Clear);
    assert_eq!(c.step(t + Duration::from_millis(100)), Send::Values(0, bytes[..8].to_vec()));
    bytes[0] = 5;
    c.update(bytes.clone());
    assert_eq!(c.step(t + Duration::from_millis(180)), Send::Pointer(0));
    assert!(c.wants(t + Duration::from_millis(181)));
    assert_eq!(c.step(t + Duration::from_millis(260)), Send::Rest);
    assert_eq!(c.step(t + Duration::from_millis(340)), Send::Values(0, bytes[..8].to_vec()));
}

#[cfg(test)]
#[path = "screen/tests/leftovers.rs"]
mod leftovers;
#[cfg(test)]
#[path = "screen/tests/viewer.rs"]
mod viewer;
