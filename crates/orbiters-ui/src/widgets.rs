//! Widgets in the Orbiters style. Feedback is immediate on pointer down (press scale, highlight), springs carry
//! every change, and selection-like controls (segments, toggles, navigation) act on press like the web version.

use crate::anim::{self, Spring};
use crate::paint;
use crate::theme::{self, weight, Txt};
use crate::{fonts, icons, retro, shared};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Id, IdSalt, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set by an automated run (the end-to-end test) that clicks controls like a person, by their labels.
static WATCH: AtomicBool = AtomicBool::new(false);

/// Told of every control pressed, by what it is labelled (the beta's usage statistics, `orbiters-desktop`'s `usage`). Set once by the app.
static PRESS_HOOK: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

thread_local! {
    /// The label of the settings row ([`field`]) whose control is being drawn, as shown: what a toggle or slider there is named by, once it is pressed. Empty outside a row.
    static FIELD: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// The rows [`field`] drew while [`record_fields`] runs.
    static ROWS: std::cell::RefCell<Option<Vec<FieldRow>>> = const { std::cell::RefCell::new(None) };
    /// The controls drawn while [`record_controls`] runs.
    static CONTROLS: std::cell::RefCell<Option<Vec<ControlMark>>> = const { std::cell::RefCell::new(None) };
}

/// A control drawn while [`record_controls`] ran: what names it (its id salt, or a button's English label), what kind of
/// control it is, and where. Settings claims each one for a setting of its registry, or names it an action or a status.
#[derive(Clone, Debug)]
pub struct ControlMark {
    pub key: String,
    pub kind: &'static str,
    pub rect: Rect,
}

/// Runs `f`, and gives back every control drawn in it: toggles, sliders, segments, text fields, buttons, icon buttons,
/// step sliders, dropdowns, and what a page marks itself ([`mark_control`]).
pub fn record_controls<R>(f: impl FnOnce() -> R) -> (R, Vec<ControlMark>) {
    let was = CONTROLS.with(|c| c.replace(Some(Vec::new())));
    let out = f();
    let marks = CONTROLS.with(|c| c.replace(was)).unwrap_or_default();
    (out, marks)
}

/// Notes a control drawn at `rect` under `key`, while [`record_controls`] runs (a page's own control: a chip, a tile).
pub fn mark_control(key: &str, kind: &'static str, rect: Rect) {
    CONTROLS.with(|c| {
        if let Some(marks) = c.borrow_mut().as_mut() {
            marks.push(ControlMark { key: key.to_owned(), kind, rect });
        }
    });
}

/// Whether [`record_controls`] runs: what names a control is made only then.
fn recording_controls() -> bool {
    CONTROLS.with(|c| c.borrow().is_some())
}

/// [`mark_control`] by the English of a label, which is looked up only while something records.
fn mark_labelled(label: &str, kind: &'static str, rect: Rect) {
    if recording_controls() {
        mark_control(orbiters_i18n::english_of(label), kind, rect);
    }
}

/// Gives the control marked last its rect (marked before its salt was used up).
fn set_last_mark(rect: Rect) {
    CONTROLS.with(|c| {
        if let Some(last) = c.borrow_mut().as_mut().and_then(|m| m.last_mut()) {
            if last.rect == Rect::NOTHING {
                last.rect = rect;
            }
        }
    });
}

/// An id salt as a control's key for [`mark_control`]: a text salt without its quotes. Empty, and nothing made, while nothing records.
pub(crate) fn salt_key(salt: &impl std::fmt::Debug) -> String {
    if !recording_controls() {
        return String::new();
    }
    format!("{salt:?}").trim_matches('"').to_owned()
}

/// A settings row [`field`] drew while [`record_fields`] ran: its label as shown, where it is, and a shape slot under its
/// text, to paint something behind the row (a search result's highlight) once the page knows which row it wants.
#[derive(Clone)]
pub struct FieldRow {
    pub label: String,
    pub rect: Rect,
    /// The room the row gave its control, on its right, and the width left to its label and description.
    pub control: Rect,
    pub text_width: f32,
    pub behind: (Painter, egui::layers::ShapeIdx),
}

/// Runs `f`, and gives back every row [`field`] drew in it (Settings' search finds and lights its rows by them; its test
/// sees that none is drawn without a registry entry). A nested call keeps its own rows.
pub fn record_fields<R>(f: impl FnOnce() -> R) -> (R, Vec<FieldRow>) {
    let was = ROWS.with(|r| r.replace(Some(Vec::new())));
    let out = f();
    let rows = ROWS.with(|r| r.replace(was)).unwrap_or_default();
    (out, rows)
}

/// Runs `f` without its rows being recorded ([`record_fields`]): rows named by what they show (a parameter, a device found),
/// not settings of their own.
pub fn unrecorded<R>(f: impl FnOnce() -> R) -> R {
    let was = ROWS.with(|r| r.take());
    let out = f();
    ROWS.with(|r| *r.borrow_mut() = was);
    out
}

/// From now on, `hook` hears the label of every control pressed, as shown: buttons, icon buttons, segments, the switches and sliders of a settings
/// row (by the row's label). What it keeps of it is its own business: a label may be a person's or a world's name
/// ([`orbiters_i18n::control_name`] knows the app's own words). Nothing is told while no hook is set.
pub fn on_press(hook: fn(&str)) {
    let _ = PRESS_HOOK.set(hook);
}

/// A control labelled `label` (in the language now) was pressed, for [`on_press`]'s hook.
pub fn note_press(label: &str) {
    if let Some(hook) = PRESS_HOOK.get() {
        hook(label);
    }
}

fn note_field_press() {
    if PRESS_HOOK.get().is_some() {
        FIELD.with(|f| {
            let label = f.borrow();
            if !label.is_empty() {
                note_press(&label);
            }
        });
    }
}

/// Where each control was drawn: rect, whether it took clicks, the pass it was drawn in.
#[derive(Clone, Default)]
struct Drawn(HashMap<String, (Rect, bool, u64)>);

fn drawn_id() -> Id {
    Id::unique("orbiters-widget-drawn")
}

/// From now on, buttons, icon buttons, segments and the record button note where they are drawn, for [`control`]
/// (for automated runs; nothing is noted otherwise).
pub fn watch_controls() {
    WATCH.store(true, Ordering::Relaxed);
}

/// Where the control labelled `label` (an icon button by its tooltip) was drawn in the last frame, and whether it
/// took clicks then.
pub fn control(ctx: &egui::Context, label: &str) -> Option<(Rect, bool)> {
    let pass = ctx.cumulative_pass_nr();
    let drawn = ctx.data(|d| d.get_temp::<Drawn>(drawn_id()))?;
    drawn.0.get(label).filter(|(_, _, p)| p + 1 >= pass).map(|(r, enabled, _)| (*r, *enabled))
}

/// Notes where a control labelled `label` was drawn, for [`control`] (an automated run only). It goes under its English names too: a run looks for a control by its English
/// name, and finds it in every language.
pub fn note_control(ctx: &egui::Context, label: &str, rect: Rect, enabled: bool) {
    if !WATCH.load(Ordering::Relaxed) {
        return;
    }
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let drawn = &mut d.get_temp_mut_or_default::<Drawn>(drawn_id()).0;
        for english in orbiters_i18n::english_names_of(label) {
            drawn.insert((*english).to_string(), (rect, enabled, pass));
        }
        drawn.insert(label.to_string(), (rect, enabled, pass));
    });
}

/// Paints a Phosphor glyph centred on `center` (or N4N0's face, [`icons::N4N0`], its mark, [`icons::N4N0_MARK`], or
/// Blender's logo, [`icons::BLENDER`]).
pub fn icon(painter: &Painter, center: Pos2, glyph: &str, size: f32, color: Color32) {
    let color = drawn_in(glyph, color);
    if glyph == icons::N4N0 {
        return crate::n4n0_face::icon(painter, center, size, color);
    }
    if glyph == icons::N4N0_MARK {
        return crate::n4n0_logo::glyph(painter, center, size, color);
    }
    if glyph == icons::BLENDER {
        return crate::blender_logo::glyph(painter, center, size, color);
    }
    if glyph == icons::DISCORD_LOGO {
        return crate::discord_logo::glyph(painter, center, size, color);
    }
    if glyph == icons::MIRROR {
        return crate::mirror_glass::glyph(painter, center, size, color);
    }
    paint_icon_cached(painter, center, glyph, size, false, color);
}

/// Paints the filled variant of a Phosphor glyph (N4N0's face and mark are filled already).
pub fn icon_fill(painter: &Painter, center: Pos2, glyph: &str, size: f32, color: Color32) {
    let color = drawn_in(glyph, color);
    if glyph == icons::N4N0 {
        return crate::n4n0_face::icon(painter, center, size, color);
    }
    if glyph == icons::N4N0_MARK {
        return crate::n4n0_logo::glyph(painter, center, size, color);
    }
    if glyph == icons::BLENDER {
        return crate::blender_logo::glyph(painter, center, size, color);
    }
    if glyph == icons::DISCORD_LOGO {
        return crate::discord_logo::glyph(painter, center, size, color);
    }
    if glyph == icons::MIRROR {
        return crate::mirror_glass::glyph(painter, center, size, color);
    }
    paint_icon_cached(painter, center, glyph, size, true, color);
}

/// The colour a glyph that is a picture of its own (a logo, made once for each colour) is drawn in: the theme's.
fn drawn_in(glyph: &str, color: Color32) -> Color32 {
    if retro::on() && [icons::N4N0, icons::N4N0_MARK, icons::BLENDER, icons::MIRROR].contains(&glyph) {
        return retro::mapped(color);
    }
    color
}

/// Identity hasher for already-hashed 64-bit FNV-1a keys in [`FastGalleyCache`] (avoids SipHash per text/icon lookup).
#[derive(Default)]
struct IdentityU64Hasher(u64);

impl std::hash::Hasher for IdentityU64Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.wrapping_mul(0x1000_0000_01b3) ^ u64::from(b);
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }
}

type FastU64Map<V> = HashMap<u64, V, std::hash::BuildHasherDefault<IdentityU64Hasher>>;

/// Per-thread bounded galley cache avoiding per-frame `LayoutJob`/`String`/`Vec` allocations and `ctx.fonts` RwLock
/// acquisitions across the 150–250 `widgets::text`/`text_size`/`icon` calls per frame. Validated once per
/// `(egui::Context, cumulative_pass_nr)` against font generation, zoom (`ppp`), and font atlas size/clear.
struct FastGalleyCache {
    ctx_ptr: usize,
    /// Weak handle to the `TextureManager` of the cached `egui::Context`, preventing heap-address ABA reuse when
    /// short-lived contexts (e.g. offscreen canvases) are dropped and reallocated at the same address.
    ctx_weak: Option<std::sync::Weak<egui::mutex::RwLock<egui::epaint::TextureManager>>>,
    last_pass: u64,
    frame_depth: u32,
    font_gen: u32,
    ppp_bits: u32,
    atlas_size: [usize; 2],
    atlas_fill: f32,
    text: FastU64Map<(TextKey, String, std::sync::Arc<egui::Galley>)>,
    icons: FastU64Map<(IconKey, String, std::sync::Arc<egui::Galley>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TextKey {
    size: u32,
    weight: u32,
    tracking: u32,
    line_height: u32,
    wrap: u32,
    flags: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IconKey {
    size: u32,
    filled: bool,
}

impl FastGalleyCache {
    fn new() -> Self {
        Self {
            ctx_ptr: 0,
            ctx_weak: None,
            last_pass: u64::MAX,
            frame_depth: 0,
            font_gen: 0,
            ppp_bits: 0,
            atlas_size: [0, 0],
            atlas_fill: 0.0,
            text: FastU64Map::with_capacity_and_hasher(256, Default::default()),
            icons: FastU64Map::with_capacity_and_hasher(128, Default::default()),
        }
    }

    #[inline]
    fn sync(&mut self, ctx: &egui::Context) {
        if self.frame_depth > 0 {
            return;
        }
        self.sync_now(ctx);
    }

    fn sync_now(&mut self, ctx: &egui::Context) {
        let tex_mgr = ctx.tex_manager();
        let ctx_ptr = std::sync::Arc::as_ptr(&tex_mgr) as usize;
        let same_ctx = self.ctx_ptr == ctx_ptr && self.ctx_weak.as_ref().is_some_and(|w| w.strong_count() > 0 && w.as_ptr() as usize == ctx_ptr);
        let pass = ctx.cumulative_pass_nr();
        if same_ctx && self.last_pass == pass {
            return;
        }
        let font_gen = crate::faces::generation();
        let ppp_bits = ctx.pixels_per_point().to_bits();
        let (atlas_size, atlas_fill) = ctx.fonts(|f| (f.font_image_size(), f.font_atlas_fill_ratio()));
        let reset = !same_ctx
            || self.font_gen != font_gen
            || self.ppp_bits != ppp_bits
            || self.atlas_size != atlas_size
            || atlas_fill < self.atlas_fill;
        if reset {
            self.text.clear();
            self.icons.clear();
        }
        if !same_ctx {
            self.ctx_weak = Some(std::sync::Arc::downgrade(&tex_mgr));
        }
        self.ctx_ptr = ctx_ptr;
        self.last_pass = pass;
        self.font_gen = font_gen;
        self.ppp_bits = ppp_bits;
        self.atlas_size = atlas_size;
        self.atlas_fill = atlas_fill;
    }
}

/// RAII guard for [`enter_frame`]: validates the thread-local galley cache once at frame start so all subsequent
/// `widgets::text` / `text_size` / `icon` calls in that frame avoid locking `egui::Context`.
pub struct FrameGuard {
    _private: (),
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        GALLEY_CACHE.with(|cell| {
            let mut cache = cell.borrow_mut();
            cache.frame_depth = cache.frame_depth.saturating_sub(1);
        });
    }
}

/// Syncs the per-thread galley cache once for `ctx` and suppresses per-call `egui::Context` locks until the guard drops.
pub fn enter_frame(ctx: &egui::Context) -> FrameGuard {
    GALLEY_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.sync_now(ctx);
        cache.frame_depth += 1;
    });
    FrameGuard { _private: () }
}

thread_local! {
    static GALLEY_CACHE: std::cell::RefCell<FastGalleyCache> = std::cell::RefCell::new(FastGalleyCache::new());
}

#[inline]
fn fnv_mix(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn paint_icon_cached(painter: &Painter, center: Pos2, glyph: &str, size: f32, filled: bool, color: Color32) {
    if crate::cells::icon(painter, center, glyph, size, filled, color) {
        return;
    }
    let key = IconKey { size: size.to_bits(), filled };
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = fnv_mix(h, &key.size.to_le_bytes());
    h = fnv_mix(h, &[u8::from(filled)]);
    h = fnv_mix(h, glyph.as_bytes());
    let galley = GALLEY_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.sync(painter.ctx());
        if let Some((k, s, g)) = cache.icons.get(&h) {
            if *k == key && s == glyph {
                return Some(std::sync::Arc::clone(g));
            }
        }
        None
    });
    let galley = match galley {
        Some(g) => g,
        None => {
            let family = if filled { fonts::icons_fill() } else { fonts::icons() };
            let job = egui::text::LayoutJob::simple_singleline(glyph.to_owned(), FontId::new(size, family), Color32::PLACEHOLDER);
            let g = painter.layout_job(job);
            GALLEY_CACHE.with(|cell| {
                let mut cache = cell.borrow_mut();
                if cache.icons.len() >= 256 {
                    cache.icons.clear();
                }
                cache.icons.insert(h, (key, glyph.to_owned(), std::sync::Arc::clone(&g)));
            });
            g
        }
    };
    let rect = Align2::CENTER_CENTER.anchor_size(center, galley.size());
    if painter.clip_rect().intersects(rect.expand(2.0)) {
        painter.galley(rect.min, galley, color);
    }
}

/// Lays out `txt` with `Color32::PLACEHOLDER` so our fast per-thread cache (and egui's `GalleyCache`) hits
/// across all colours (hover animations, `text_size` + `text`, badges, buttons) and substitutes `txt.color` at paint time.
fn layout_placeholder(painter: &Painter, txt: &Txt, wrap_width: f32, truncated: bool) -> std::sync::Arc<egui::Galley> {
    let key = TextKey {
        size: txt.size.to_bits(),
        weight: txt.weight.to_bits(),
        tracking: txt.tracking.to_bits(),
        line_height: txt.line_height.map_or(u32::MAX, f32::to_bits),
        wrap: wrap_width.to_bits(),
        flags: u8::from(txt.mono) | (u8::from(truncated) << 1),
    };
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = fnv_mix(h, &key.size.to_le_bytes());
    h = fnv_mix(h, &key.weight.to_le_bytes());
    h = fnv_mix(h, &key.tracking.to_le_bytes());
    h = fnv_mix(h, &key.line_height.to_le_bytes());
    h = fnv_mix(h, &key.wrap.to_le_bytes());
    h = fnv_mix(h, &[key.flags]);
    h = fnv_mix(h, txt.text.as_bytes());
    let hit = GALLEY_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.sync(painter.ctx());
        if let Some((k, s, g)) = cache.text.get(&h) {
            if *k == key && s.as_str() == txt.text.as_str() {
                return Some(std::sync::Arc::clone(g));
            }
        }
        None
    });
    if let Some(g) = hit {
        return g;
    }
    let mut job = if truncated { txt.job_truncated(wrap_width) } else { txt.job(wrap_width) };
    if let Some(sec) = job.sections.first_mut() {
        sec.format.color = Color32::PLACEHOLDER;
    }
    let g = painter.layout_job(job);
    GALLEY_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.text.len() >= 1024 {
            cache.text.clear();
        }
        cache.text.insert(h, (key, txt.text.clone(), std::sync::Arc::clone(&g)));
    });
    g
}

/// Paints text with its top-left (or other anchor) at `pos`; returns the text's rect.
pub fn text(painter: &Painter, pos: Pos2, anchor: Align2, txt: &Txt) -> Rect {
    let galley = layout_placeholder(painter, txt, f32::INFINITY, false);
    let rect = anchor.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, txt.color);
    rect
}

/// Paints one line of text cut with an ellipsis to `max_width`.
pub fn text_truncated(painter: &Painter, pos: Pos2, anchor: Align2, txt: &Txt, max_width: f32) -> Rect {
    let galley = layout_placeholder(painter, txt, max_width.max(1.0), true);
    let rect = anchor.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, txt.color);
    rect
}

pub fn text_size(ui: &Ui, txt: &Txt) -> Vec2 {
    layout_placeholder(ui.painter(), txt, f32::INFINITY, false).size()
}

/// A sentence in its pieces, each with whether it is one of its values: those semibold in `colors[0]`, the words between them in
/// `colors[1]`; wrapped in `width`, cut with an ellipsis after `rows` lines.
pub fn pieces_job(pieces: &[(String, bool)], size: f32, line_height: f32, colors: [Color32; 2], width: f32, rows: usize) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (text, strong) in pieces {
        let (weight, color) = if *strong { (weight::SEMIBOLD, colors[0]) } else { (weight::REGULAR, colors[1]) };
        job.append(text, 0.0, Txt::new("", size).weight(weight).color(color).line_height(line_height).format());
    }
    job.wrap.max_width = width;
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    job
}

/// True on the frame the primary button went down on this widget; also noted for [`take_press`].
pub fn pressed(resp: &Response) -> bool {
    let down = resp.is_pointer_button_down_on() && resp.ctx.input(|i| i.pointer.primary_pressed());
    if down {
        resp.ctx.data_mut(|d| d.insert_temp(press_id(), true));
    }
    down
}

/// Activate on pointer down, with keyboard/accessibility click fallback. Suppress the matching pointer-up click.
pub fn activated(resp: &Response) -> bool {
    let key = resp.id.with("activated-on-down");
    if pressed(resp) {
        resp.ctx.data_mut(|d| d.insert_temp(key, true));
        true
    } else if resp.clicked() {
        let down = resp.ctx.data_mut(|d| d.remove_temp::<bool>(key).unwrap_or(false));
        !down || !resp.ctx.input(|i| i.pointer.primary_released())
    } else {
        if !resp.ctx.input(|i| i.pointer.primary_down()) {
            resp.ctx.data_mut(|d| d.remove_temp::<bool>(key));
        }
        false
    }
}

/// What was let go since a control appeared, each by itself: a release can stay out for good (a Mac's input method takes a key's, a
/// system window the pointer's), and what is stuck then keeps only its own presses off.
#[derive(Clone, Copy, Default)]
struct LetGo {
    pointer: bool,
    enter: bool,
    space: bool,
}

/// What a fresh control knows of itself: the last frame it was drawn in, as which stage (a button whose words change is
/// another control under the same id), and what was let go since it appeared.
#[derive(Clone, Copy)]
struct Armed {
    frame: u64,
    stage: u64,
    armed: LetGo,
}

/// Which presses of `resp` can be ones made on it, as it stands: in its first frame none can, and Enter, Space or the pointer's
/// button held as it appeared can press it only once seen up (verify3-r21 B7: the press that opens a confirmation never
/// confirms it), or, for the pointer, once it goes down anew. Asked every frame the control is drawn.
fn armed(resp: &Response, stage: u64) -> LetGo {
    let ctx = &resp.ctx;
    let frame = ctx.cumulative_frame_nr();
    let (up, anew) = ctx.input(|i| {
        let up = LetGo { pointer: !i.pointer.primary_down(), enter: !i.key_down(egui::Key::Enter), space: !i.key_down(egui::Key::Space) };
        (up, i.pointer.primary_pressed())
    });
    let key = resp.id.with("fresh-armed");
    let before = ctx.data(|d| d.get_temp::<Armed>(key));
    let (now, usable) = match before {
        // Drawn again in one frame (another pass of it): its press was the first time's.
        Some(a) if a.stage == stage && a.frame == frame => (a.armed, LetGo::default()),
        Some(a) if a.stage == stage && a.frame + 1 == frame => {
            let was = LetGo { pointer: a.armed.pointer || anew, ..a.armed };
            (LetGo { pointer: was.pointer || up.pointer, enter: was.enter || up.enter, space: was.space || up.space }, was)
        }
        _ => (up, LetGo::default()),
    };
    ctx.data_mut(|d| d.insert_temp(key, Armed { frame, stage, armed: now }));
    usable
}

/// Whether the click `resp` has this frame is a held key's: egui makes a click of the focused widget of every Enter or
/// Space, a held one's repeats included. Not a pointer's, not an accessibility tool's (even beside an unrelated repeat),
/// not a fresh press of a key `armed` lets count. A fresh press is taken here: no other control of the frame has it too.
fn held_key_click(resp: &Response, armed: LetGo) -> bool {
    if by_pointer(resp) {
        return false;
    }
    let id = resp.id;
    resp.ctx.input_mut(|i| {
        if i.has_accesskit_action_request(id, egui::accesskit::Action::Click) {
            return false;
        }
        let press = |e: &egui::Event| match e {
            egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. } => armed.enter,
            egui::Event::Key { key: egui::Key::Space, pressed: true, repeat: false, .. } => armed.space,
            _ => false,
        };
        let fresh = i.events.iter().any(press);
        i.events.retain(|e| !press(e));
        !fresh
    })
}

/// Whether the press `resp` has this frame is the pointer's: its button going down (no click yet), or its click.
fn by_pointer(resp: &Response) -> bool {
    !resp.clicked() || resp.clicked_by(egui::PointerButton::Primary)
}

fn fresh(resp: &Response, stage: u64, pressed: bool) -> bool {
    let asked = resp.ctx.input(|i| i.has_accesskit_action_request(resp.id, egui::accesskit::Action::Click));
    let armed = armed(resp, stage);
    pressed && (armed.pointer || asked || !by_pointer(resp)) && !held_key_click(resp, armed)
}

/// A click of the person's own: a pointer's, an accessibility tool's, or a fresh press of Enter or Space on the focused
/// widget, made once it was there: never a held key's repeats, nor a key or button already down when it appeared, nor the
/// press another control of the frame took. For what is hard to take back or reaches someone else: send, approve, delete,
/// sign out, share, invite, start the game. Asked every frame the control is drawn. (Also [`Button::confirm`], which tells
/// a button whose words changed from the one before.)
pub fn activated_fresh(resp: &Response) -> bool {
    fresh(resp, 0, resp.clicked())
}

/// [`activated`] (on pointer down) as [`activated_fresh`].
pub fn pressed_fresh(resp: &Response) -> bool {
    let pressed = activated(resp);
    fresh(resp, 0, pressed)
}

fn press_id() -> egui::Id {
    egui::Id::unique("orbiters-widget-press")
}

/// Whether a control was pressed since the last call (the VR overlay answers presses with a click sound).
pub fn take_press(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(press_id()).unwrap_or(false))
}

/// Status colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Warn,
    Danger,
    Off,
    Rec,
    Info,
}

impl Tone {
    pub fn color(self) -> Color32 {
        match self {
            Tone::Ok => theme::OK,
            Tone::Warn => theme::WARN,
            Tone::Danger => theme::DANGER,
            Tone::Off => theme::fg_4(),
            Tone::Rec => theme::REC,
            Tone::Info => theme::CYAN,
        }
    }
}

/// Precomputed unit-quarter-superellipse `(dx, dy, nx, ny)` points for fast zero-trig squircle meshes.
struct SquircleQuarter {
    pts: Vec<(f32, f32, f32, f32)>,
}

fn squircle_quarter(steps: usize) -> &'static [(f32, f32, f32, f32)] {
    use std::sync::OnceLock;
    fn build(steps: usize) -> SquircleQuarter {
        let root = |v: f32| v.signum() * v.abs().sqrt();
        // Quarter in [0°, 90°]: x = sqrt(cos), y = sqrt(sin); outward normal proportional to (x^3, y^3).
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let a = (90.0 * i as f32 / steps as f32).to_radians();
            let x = root(a.cos());
            let y = root(a.sin());
            let (gx, gy) = (x * x * x, y * y * y);
            let inv = 1.0 / (gx * gx + gy * gy).sqrt().max(1e-6);
            pts.push((x, y, gx * inv, gy * inv));
        }
        SquircleQuarter { pts }
    }
    match steps {
        6 => {
            static Q6: OnceLock<SquircleQuarter> = OnceLock::new();
            &Q6.get_or_init(|| build(6)).pts
        }
        8 => {
            static Q8: OnceLock<SquircleQuarter> = OnceLock::new();
            &Q8.get_or_init(|| build(8)).pts
        }
        _ => {
            static Q12: OnceLock<SquircleQuarter> = OnceLock::new();
            &Q12.get_or_init(|| build(12)).pts
        }
    }
}

/// Zero-trig, single-allocation filled squircle mesh matching [`paint::squircle_mesh`] pixel-for-pixel.
pub fn squircle_mesh_fast(rect: Rect, radius: f32, color: Color32, feather: f32) -> egui::Mesh {
    paint::squircle_mesh(rect, radius, color, feather)
}

/// A frame with squircle corners (the website's panels and cards), `radius` as for a circular corner.
pub fn frame(painter: &Painter, rect: Rect, radius: f32, fill: Color32) {
    if !painter.clip_rect().intersects(rect.expand(2.0)) {
        return;
    }
    paint::fill_squircle(painter, rect, theme::squircle(radius), fill);
}

/// [`frame`] in the place kept for it before what lies on it was drawn (`painter.add(Shape::Noop)`), once its size is known.
pub fn frame_at(painter: &Painter, at: egui::layers::ShapeIdx, rect: Rect, radius: f32, fill: Color32) {
    if crate::looks::boxed() {
        painter.set(at, egui::Shape::rect_filled(rect, theme::radius(radius), fill));
        return;
    }
    painter.set(at, egui::Shape::mesh(paint::squircle_mesh(rect, theme::squircle(radius), fill, 1.0 / painter.ctx().pixels_per_point())));
    crate::surface::filled(painter, at, rect, radius, fill);
}

/// A flat card behind `rect`.
pub fn card(painter: &Painter, rect: Rect, radius: f32) {
    frame(painter, rect, radius, theme::surface());
}

/// Fast zero-trig stroked squircle outline mesh using precomputed quarter-superellipse points/normals.
fn squircle_stroke_mesh_fast(rect: Rect, radius: f32, stroke: Stroke, feather: f32) -> egui::Mesh {
    let hw = rect.width() * 0.5;
    let hh = rect.height() * 0.5;
    let r = radius.clamp(0.0, hw.min(hh));
    let steps = if r <= 0.5 { 0 } else if r <= 12.0 { 6 } else if r <= 24.0 { 8 } else { 12 };
    let half_w = (stroke.width * 0.5).max(0.25);
    let color = stroke.color;
    let clear = Color32::TRANSPARENT;
    let uv = egui::epaint::WHITE_UV;
    let tl = pos2(rect.left() + r, rect.top() + r);
    let tr = pos2(rect.right() - r, rect.top() + r);
    let br = pos2(rect.right() - r, rect.bottom() - r);
    let bl = pos2(rect.left() + r, rect.bottom() - r);
    let q = squircle_quarter(steps);
    let mut ring: Vec<(Pos2, f32, f32)> = Vec::with_capacity(if steps == 0 { 4 } else { 4 * (steps + 1) });
    let mut push = |p: Pos2, nx: f32, ny: f32| {
        if let Some((prev, _, _)) = ring.last() {
            if (p.x - prev.x).abs() < 1e-3 && (p.y - prev.y).abs() < 1e-3 {
                return;
            }
        }
        ring.push((p, nx, ny));
    };
    if steps == 0 {
        let d = std::f32::consts::FRAC_1_SQRT_2;
        push(rect.left_top(), -d, -d);
        push(rect.right_top(), d, -d);
        push(rect.right_bottom(), d, d);
        push(rect.left_bottom(), -d, d);
    } else {
        for &(x, y, nx, ny) in q { push(pos2(tl.x - x * r, tl.y - y * r), -nx, -ny); }
        for &(x, y, nx, ny) in q { push(pos2(tr.x + y * r, tr.y - x * r), ny, -nx); }
        for &(x, y, nx, ny) in q { push(pos2(br.x + x * r, br.y + y * r), nx, ny); }
        for &(x, y, nx, ny) in q { push(pos2(bl.x - y * r, bl.y + x * r), -ny, nx); }
    }
    if ring.len() > 2 && (ring[0].0.x - ring.last().unwrap().0.x).abs() < 1e-3 && (ring[0].0.y - ring.last().unwrap().0.y).abs() < 1e-3 {
        ring.pop();
    }
    let n = ring.len() as u32;
    let mut mesh = egui::Mesh::default();
    if n < 3 {
        return mesh;
    }
    mesh.vertices.reserve(4 * ring.len());
    mesh.indices.reserve(18 * ring.len());
    for &(p, nx, ny) in &ring {
        let nvec = vec2(nx, ny);
        mesh.vertices.push(egui::epaint::Vertex { pos: p - nvec * (half_w + feather), uv, color: clear });
        mesh.vertices.push(egui::epaint::Vertex { pos: p - nvec * half_w, uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: p + nvec * half_w, uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: p + nvec * (half_w + feather), uv, color: clear });
    }
    for i in 0..n {
        let j = if i + 1 == n { 0 } else { i + 1 };
        let (a, b) = (4 * i, 4 * j);
        mesh.indices.extend_from_slice(&[
            a, a + 1, b + 1, a, b + 1, b,
            a + 1, a + 2, b + 2, a + 1, b + 2, b + 1,
            a + 2, a + 3, b + 3, a + 2, b + 3, b + 2,
        ]);
    }
    mesh
}

/// A raised panel (popovers, toasts, dialogs) with the website's soft shadow. One that opens over the page is made of what elements are
/// (Settings, Appearance, "Cards, buttons and fields").
pub fn panel(painter: &Painter, rect: Rect, radius: f32) {
    if !painter.clip_rect().intersects(rect.expand(44.0)) || crate::glass::popover(painter, rect, radius).is_some() {
        return;
    }
    if retro::on() {
        retro::window(painter, rect, radius, theme::surface_strong());
        return;
    }
    paint::shadow(painter, rect, radius, vec2(0.0, 12.0), 30.0, -8.0, theme::black(0.35));
    let plain = crate::looks::now().elements != crate::looks::Fill::Transparent && painter.layer_id() != egui::LayerId::background();
    frame(painter, rect, radius, if plain { crate::surface::opaque(theme::surface_strong()) } else { theme::surface_strong() });
    if crate::looks::corners() != crate::looks::Corners::Squircle {
        paint::stroke_squircle(painter, rect, theme::squircle(radius), theme::hairline());
        return;
    }
    let feather = 1.0 / painter.ctx().pixels_per_point();
    painter.add(egui::Shape::mesh(squircle_stroke_mesh_fast(rect, theme::squircle(radius), theme::hairline(), feather)));
}

/// Pulsing status dot (10 points), the pulse ring only while live.
pub fn status_dot(painter: &Painter, center: Pos2, tone: Tone, pulse: bool) {
    let c = tone.color();
    if pulse && anim::is_live(painter.ctx()) {
        let t = anim::clock(painter.ctx(), 30.0);
        let k = (t % 1.0) as f32;
        let e = anim::ease::out_cubic(k);
        painter.circle_filled(center, 5.0 * (1.0 + e), theme::alpha(c, 0.6 * (1.0 - e)));
    }
    painter.circle_filled(center, 5.0, c);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Primary,
    Secondary,
    Ghost,
    Danger,
    Glass,
    /// Going ahead despite a warning (sharing something flagged explicit): amber, like [`Variant::Danger`] is red.
    Warn,
    /// The one way out of something running, which has to be found at a glance: solid red.
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Sm,
    Md,
    Lg,
}

/// A pill button. Clicks on release (Unity's and the platform's usual behaviour); the press shows at once.
pub struct Button<'a> {
    label: &'a str,
    icon: Option<&'a str>,
    variant: Variant,
    size: Size,
    enabled: bool,
    width: Option<f32>,
    hint: Option<&'a str>,
    id_salt: Option<IdSalt>,
    named: bool,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, icon: None, variant: Variant::Secondary, size: Size::Md, enabled: true, width: None, hint: None, id_salt: None, named: false }
    }

    /// Its words are a name (a folder's, a session's): written as it was given in Retro too, which has its buttons in capitals.
    pub fn named(mut self) -> Self {
        self.named = true;
        self
    }

    fn words(&self) -> std::borrow::Cow<'a, str> {
        if self.named {
            self.label.into()
        } else {
            retro::caps(self.label)
        }
    }

    /// [`Button::show`] for what is hard to take back or reaches someone else: true on a press of the person's own
    /// ([`activated_fresh`]). "Delete" turned into "Delete it?" is another control, that press of "Delete" not its own.
    pub fn confirm(self, ui: &mut Ui) -> bool {
        let stage = self.stage();
        let resp = self.show(ui);
        fresh(&resp, stage, resp.clicked())
    }

    /// [`Button::confirm`] in a given rect, as [`Button::show_at`].
    pub fn confirm_at(self, ui: &mut Ui, rect: Rect) -> bool {
        let stage = self.stage();
        let resp = self.show_at(ui, rect);
        fresh(&resp, stage, resp.clicked())
    }

    /// Its words, as what tells a stage from the next.
    fn stage(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        orbiters_i18n::english_of(self.label).hash(&mut h);
        h.finish() | 1
    }

    /// What tells this button from others with the same label and icon in one place (rows of a list), for
    /// [`Button::show_at`]; also keeps a button whose label changes (Hold to talk, Listening…) the same button.
    pub fn id_salt(mut self, salt: impl egui::AsIdSalt) -> Self {
        self.id_salt = Some(IdSalt::new(salt));
        self
    }

    pub fn icon(mut self, glyph: &'a str) -> Self {
        self.icon = Some(glyph);
        self
    }

    pub fn variant(mut self, v: Variant) -> Self {
        self.variant = v;
        self
    }

    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }

    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn hint(mut self, h: &'a str) -> Self {
        self.hint = Some(h);
        self
    }

    fn metrics(&self) -> (f32, f32, f32, f32, f32) {
        // height, padding, text size, gap, icon size
        match self.size {
            Size::Sm => (32.0, 14.0, 12.5, 6.0, 14.0),
            Size::Md => (40.0, 18.0, 13.5, 8.0, 15.0),
            Size::Lg => (48.0, 24.0, 15.0, 10.0, 17.0),
        }
    }

    pub fn desired_width(&self, ui: &Ui) -> f32 {
        let (h, _, size, gap, icon_size) = self.metrics();
        let text_w = if self.label.is_empty() { 0.0 } else { text_size(ui, &Txt::new(self.words(), size).weight(weight::MEDIUM)).x };
        let icon_w = if self.icon.is_some() { icon_size + if self.label.is_empty() { 0.0 } else { gap } } else { 0.0 };
        let (left, right) = self.sides(h);
        self.width.unwrap_or(left + icon_w + text_w + right)
    }

    /// The space at its left and right ends, `height` high: words keep the size's padding; an icon has as much beside it as over and
    /// under it, so that it sits in the middle of the round end.
    fn sides(&self, height: f32) -> (f32, f32) {
        let (_, pad, _, _, icon_size) = self.metrics();
        let round = if self.icon.is_some() { ((height - icon_size) * 0.5).clamp(0.0, pad) } else { pad };
        (round, if self.label.is_empty() { round } else { pad })
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let (h, _, size, gap, icon_size) = self.metrics();
        let w = self.desired_width(ui);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), if self.enabled { Sense::click() } else { Sense::hover() });
        note_control(ui.ctx(), self.label, rect, self.enabled);
        mark_labelled(self.label, "button", rect);
        if resp.clicked() {
            note_press(self.label);
        }
        self.paint(ui, rect, &resp, size, gap, icon_size);
        let resp = if self.enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        match self.hint {
            Some(hint) => resp.on_hover_text(hint),
            None => resp,
        }
    }

    /// Shows the button in a given rect (for layouts that place it themselves). Its id comes from its label's English and its icon
    /// (or [`Button::id_salt`]), never from where it is: a button that moves (scrolling, an entrance, a scale-in)
    /// stays one widget, so a press on it still clicks and no state is left behind at every position it passed; nor from its
    /// language, so a language change while it is held or open behind a popup leaves it the same button.
    pub fn show_at(self, ui: &mut Ui, rect: Rect) -> Response {
        let (_, _, size, gap, icon_size) = self.metrics();
        let key = self.id_salt.unwrap_or_else(|| IdSalt::new((orbiters_i18n::english_of(self.label), self.icon)));
        let resp = ui.interact(rect, ui.scope_id().with("button").with_salt(key), if self.enabled { Sense::click() } else { Sense::hover() });
        if self.enabled {
            pressed(&resp);
        }
        note_control(ui.ctx(), self.label, rect, self.enabled);
        mark_labelled(self.label, "button", rect);
        if resp.clicked() {
            note_press(self.label);
        }
        self.paint(ui, rect, &resp, size, gap, icon_size);
        let resp = if self.enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        match self.hint {
            Some(hint) => resp.on_hover_text(hint),
            None => resp,
        }
    }

    fn paint(&self, ui: &Ui, rect: Rect, resp: &Response, size: f32, gap: f32, icon_size: f32) {
        let ctx = ui.ctx();
        let hover = anim::toggle(ctx, resp.id.with("hover"), self.enabled && resp.hovered(), Spring::SNAPPY);
        let press = anim::toggle(ctx, resp.id.with("press"), self.enabled && resp.is_pointer_button_down_on(), Spring::SNAPPY);
        // A dialog landing back on it bounces it.
        let scale = (1.0 - 0.04 * press) * crate::morph::bounce(ctx, rect);
        let bg = Rect::from_center_size(rect.center(), rect.size() * scale);
        let mut painter = ui.painter().clone();
        if !self.enabled {
            // On top of the fade of what it sits in (a card's entrance), not instead of it.
            painter.multiply_opacity(0.4);
        }
        let r = bg.height() * 0.5;
        // A window may open from it: its shape, icon and label become the window's own ([`shared`]).
        let mut taking = shared::source(&painter, resp.id, None, rect);
        let fg = if retro::on() {
            // (What is a danger or a warning is given its form where the pass ends; its words are words.)
            retro::button(&painter, bg, self.variant, hover, press)
        } else {
            let (fill, fg) = match self.variant {
                Variant::Primary => (theme::mix(theme::accent(), theme::accent_hover(), hover), theme::on_accent()),
                Variant::Secondary => (theme::mix(theme::control(), theme::ink_600(), hover), theme::fg()),
                Variant::Ghost => (if hover > 0.001 { theme::white(0.06 * hover) } else { Color32::TRANSPARENT }, theme::mix(theme::fg_2(), theme::fg(), hover)),
                Variant::Danger => (theme::alpha(theme::DANGER, 0.15 + 0.07 * hover), theme::DANGER),
                Variant::Stop => (theme::mix(theme::DANGER, theme::fg(), 0.12 * hover), theme::ink_900()),
                Variant::Glass => (theme::mix(theme::surface_strong(), theme::ink_700(), hover), theme::fg()),
                Variant::Warn => (theme::alpha(theme::WARN, 0.16 + 0.08 * hover), theme::WARN),
            };
            taking.ground(&painter, shared::Ground { rect: bg, radius: r, fill, round: true }, |p| {
                if fill != Color32::TRANSPARENT {
                    p.rect_filled(bg, theme::radius(r), fill);
                }
            });
            if matches!(self.variant, Variant::Primary | Variant::Stop) {
                crate::cells::shade(&painter, bg, self.variant);
            }
            fg
        };
        let label_galley = if self.label.is_empty() {
            None
        } else {
            let txt = Txt::new(self.words(), size).weight(weight::MEDIUM).color(fg);
            Some(layout_placeholder(&painter, &txt, f32::INFINITY, false))
        };
        let text_w = label_galley.as_ref().map_or(0.0, |g| g.size().x);
        let icon_w = if self.icon.is_some() { icon_size + if self.label.is_empty() { 0.0 } else { gap } } else { 0.0 };
        // As wide as it asks for: the icon in its round end. Wider (a width given to it), what it holds goes to its middle.
        let (left, right) = self.sides(rect.height());
        let spare = (rect.width() - (left + icon_w + text_w + right)).max(0.0);
        let aside = (right - left) * 0.5 * (1.0 - spare / (2.0 * right).max(1.0)).max(0.0);
        let mut x = bg.center().x - (text_w + icon_w) * 0.5 - aside;
        if let Some(glyph) = self.icon {
            let at = Rect::from_center_size(pos2(x + icon_size * 0.5, bg.center().y), Vec2::splat(icon_size));
            taking.part(shared::ICON, &painter, |p| {
                icon(p, at.center(), glyph, icon_size, fg);
                at
            });
            x += icon_w;
        }
        if let Some(galley) = label_galley {
            let low = capitals_low(&painter, &Txt::new(self.words(), size).weight(weight::MEDIUM));
            let rect = Align2::LEFT_CENTER.anchor_size(pos2(x, bg.center().y - low), galley.size());
            taking.part(shared::TITLE, &painter, |p| {
                p.galley(rect.min, galley, fg);
                rect
            });
        }
        taking.done(&painter);
    }
}

/// [`text_truncated`] for one line beside an icon or alone in a pill, `pos` at the middle of its height: the middle of its capitals
/// stands there, as the icon's does, not the middle of its line ([`capitals_low`]).
pub fn text_in_line(painter: &Painter, pos: Pos2, anchor: Align2, txt: &Txt, max_width: f32) -> Rect {
    let low = capitals_low(painter, txt);
    if max_width.is_finite() {
        text_truncated(painter, pos - vec2(0.0, low), anchor, txt, max_width)
    } else {
        text(painter, pos - vec2(0.0, low), anchor, txt)
    }
}

/// How far under the middle of its line the middle of a button label's capitals stands: a font's line has more room over its letters than
/// under them, and a label set by its line hung under the icon beside it and the button's middle. Scripts without capitals stay on their line.
fn capitals_low(painter: &Painter, txt: &Txt) -> f32 {
    let latin = txt.text.chars().find(|c| c.is_alphanumeric()).is_some_and(|c| c < '\u{590}');
    if !latin {
        return 0.0;
    }
    let galley = layout_placeholder(painter, &Txt { text: "H".into(), ..txt.clone() }, f32::INFINITY, false);
    let Some((row, glyph)) = galley.rows.first().and_then(|r| r.glyphs.first().map(|g| (r, g))) else { return 0.0 };
    row.pos.y + glyph.pos.y + glyph.uv_rect.offset.y + glyph.uv_rect.size.y * 0.5 - galley.size().y * 0.5
}

/// Round icon button (36 points), lighter on hover, deeper press. Its label is the English text: it names the button for an automated run
/// ([`control`]) and for its id, and the tooltip shows it in the language now. A label written as `mark("Close")` is a text to translate.
pub struct IconButton<'a> {
    glyph: &'a str,
    label: &'a str,
    size: f32,
    icon_size: f32,
    danger: bool,
    backdrop: Option<Color32>,
    blocked: Option<&'a str>,
    id_salt: Option<IdSalt>,
}

impl<'a> IconButton<'a> {
    pub fn new(glyph: &'a str, label: &'a str) -> Self {
        Self { glyph, label, size: 36.0, icon_size: 17.0, danger: false, backdrop: None, blocked: None, id_salt: None }
    }

    /// What tells this button from others with the same icon and label in one place, for [`IconButton::show_at`].
    pub fn id_salt(mut self, salt: impl egui::AsIdSalt) -> Self {
        self.id_salt = Some(IdSalt::new(salt));
        self
    }

    pub fn size(mut self, size: f32, icon_size: f32) -> Self {
        self.size = size;
        self.icon_size = icon_size;
        self
    }

    /// Red on hover (destructive actions).
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// A resting background (over pictures).
    pub fn backdrop(mut self, c: Color32) -> Self {
        self.backdrop = Some(c);
        self
    }

    /// With a reason: greyed, pressed in no way, and its tooltip says why (in the language now).
    pub fn blocked(mut self, why: Option<&'a str>) -> Self {
        self.blocked = why;
        self
    }

    fn sense(&self) -> Sense {
        if self.blocked.is_some() { Sense::hover() } else { Sense::click() }
    }

    fn said(&self, resp: Response) -> Response {
        match self.blocked {
            Some(why) => resp.on_hover_text(why),
            None => resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(orbiters_i18n::tr(self.label)),
        }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(self.size), self.sense());
        note_control(ui.ctx(), self.label, rect, self.blocked.is_none());
        mark_labelled(self.label, "icon-button", rect);
        if resp.clicked() {
            note_press(self.label);
        }
        self.paint(ui, rect, &resp);
        self.said(resp)
    }

    /// Shows the button in a given rect; its id comes from its icon and label (or [`IconButton::id_salt`]), never
    /// from where it is.
    pub fn show_at(self, ui: &mut Ui, rect: Rect) -> Response {
        let key = self.id_salt.unwrap_or_else(|| IdSalt::new((self.glyph, orbiters_i18n::english_of(self.label))));
        let resp = ui.interact(rect, ui.scope_id().with("icon-button").with_salt(key), self.sense());
        pressed(&resp);
        note_control(ui.ctx(), self.label, rect, self.blocked.is_none());
        mark_labelled(self.label, "icon-button", rect);
        if resp.clicked() {
            note_press(self.label);
        }
        self.paint(ui, rect, &resp);
        self.said(resp)
    }

    fn paint(&self, ui: &Ui, rect: Rect, resp: &Response) {
        let ctx = ui.ctx();
        let hover = anim::toggle(ctx, resp.id.with("hover"), resp.hovered() && self.blocked.is_none(), Spring::SNAPPY);
        let press = anim::toggle(ctx, resp.id.with("press"), resp.is_pointer_button_down_on() && self.blocked.is_none(), Spring::SNAPPY);
        let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.12 * press) * crate::morph::bounce(ctx, rect));
        let p = ui.painter();
        // (A window that opens from it takes its icon with it: [`shared`].)
        let mut taking = shared::source(p, resp.id, None, rect);
        match self.backdrop {
            // (The dark under one over a picture lets it through: a bright picture in Retro's one colour is as light as the icon.)
            Some(c) if retro::on() && c.a() > 80 && c.r().max(c.g()).max(c.b()) < 40 => {
                retro::cut_box(p, r, retro::round_cut(r.width() * 0.5), theme::ink_950(), egui::Stroke::new(1.0, retro::edge()));
            }
            Some(c) => taking.ground(p, shared::Ground { rect: r, radius: r.width() * 0.5, fill: c, round: true }, |p| {
                p.circle_filled(r.center(), r.width() * 0.5, c);
            }),
            None => taking.ground(p, shared::Ground { rect: r, radius: r.width() * 0.5, fill: Color32::TRANSPARENT, round: true }, |_| {}),
        }
        let (bg, fg) = if self.blocked.is_some() {
            (Color32::TRANSPARENT, theme::fg_4())
        } else if self.danger {
            (theme::alpha(theme::DANGER, 0.15 * hover), theme::mix(theme::fg_2(), theme::DANGER, hover))
        } else {
            (theme::white(0.08 * hover), theme::mix(theme::fg_2(), theme::fg(), hover))
        };
        if hover > 0.001 {
            p.circle_filled(r.center(), r.width() * 0.5, bg);
            if retro::on() {
                p.circle_stroke(r.center(), r.width() * 0.5, Stroke::new(1.0, theme::alpha(theme::accent(), hover)));
            }
        }
        let at = Rect::from_center_size(r.center(), Vec2::splat(self.icon_size));
        taking.part(shared::ICON, p, |p| {
            icon(p, at.center(), self.glyph, self.icon_size, fg);
            at
        });
        taking.done(p);
    }
}

/// One option of a [`segmented`] control.
pub struct SegOption<'a, T> {
    pub value: T,
    pub label: &'a str,
    pub hint: Option<&'a str>,
    pub disabled: bool,
    pub badge: Option<&'a str>,
}

impl<'a, T> SegOption<'a, T> {
    pub fn new(value: T, label: &'a str) -> Self {
        Self { value, label, hint: None, disabled: false, badge: None }
    }

    pub fn hint(mut self, h: &'a str) -> Self {
        self.hint = Some(h);
        self
    }

    pub fn disabled(mut self, badge: &'a str) -> Self {
        self.disabled = true;
        self.badge = Some(badge);
        self
    }

    /// A small pill after the label (a count), the option staying choosable.
    pub fn badge(mut self, badge: &'a str) -> Self {
        self.badge = Some(badge);
        self
    }
}

/// The width of each option of a [`segmented`] control, as it lays them out.
fn segment_widths<T>(ui: &Ui, options: &[SegOption<'_, T>], small: bool, size: f32) -> Vec<f32> {
    let pad_x = if small { 12.0 } else { 14.0 };
    let badge_txt = |b: &str| Txt::new(b.to_uppercase(), 9.5).weight(weight::SEMIBOLD).tracking(0.04).color(theme::fg_2());
    options
        .iter()
        .map(|o| {
            let t = text_size(ui, &Txt::new(retro::caps(o.label), size).weight(weight::MEDIUM)).x;
            let b = o.badge.map(|b| text_size(ui, &badge_txt(b)).x + 12.0 + 6.0).unwrap_or(0.0);
            t + b + pad_x * 2.0
        })
        .collect()
}

/// The whole width a [`segmented`] control takes with these options (its track), in this language: for a row to know
/// whether it fits before it is drawn.
pub fn segmented_width<T>(ui: &Ui, options: &[SegOption<'_, T>], small: bool) -> f32 {
    segment_widths(ui, options, small, if small { 12.0 } else { 13.0 }).iter().sum::<f32>() + 8.0
}

/// The options' widths fitted to `avail` (Night PG2-9: a control wider than its column pushed the column out, and
/// everything laid out after it went past the panel's edge): as they are when they fit; else their padding shrinks, down
/// to 6 points a side; then they share what there is in proportion (their labels are then cut).
fn fit_segments(mut widths: Vec<f32>, pad_x: f32, avail: f32) -> Vec<f32> {
    let natural = widths.iter().sum::<f32>() + 8.0;
    if widths.is_empty() || natural <= avail || !avail.is_finite() {
        return widths;
    }
    let n = widths.len() as f32;
    let less = (natural - avail).min(n * 2.0 * (pad_x - 6.0).max(0.0)) / n;
    for w in &mut widths {
        *w -= less;
    }
    let inner = widths.iter().sum::<f32>();
    if inner + 8.0 > avail {
        let k = ((avail - 8.0).max(0.0) / inner).min(1.0);
        for w in &mut widths {
            *w *= k;
        }
    }
    widths
}

/// Segmented control whose highlight slides between options with a bouncy spring. Returns true when the value
/// changed (on press). Never wider than the room it is given ([`fit_segments`]).
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, id_salt: impl egui::AsIdSalt, value: &mut T, options: &[SegOption<'_, T>], small: bool) -> bool {
    let key = salt_key(&id_salt);
    let id = ui.scope_id().with(id_salt);
    let (item_h, size) = if small { (28.0, 12.0) } else { (32.0, 13.0) };
    let badge_txt = |b: &str| Txt::new(b.to_uppercase(), 9.5).weight(weight::SEMIBOLD).tracking(0.04).color(theme::fg_2());
    let pad_x = if small { 12.0 } else { 14.0 };
    let mut widths = segment_widths(ui, options, small, size);
    // (What is beside the words: the track's own edge, and 6 points a side of each.)
    let beside = 8.0 + options.len() as f32 * 12.0;
    let wide = widths.iter().sum::<f32>() - options.len() as f32 * pad_x * 2.0;
    let fitted = retro::fit(size, wide, ui.available_width() - beside);
    if fitted != size {
        widths = segment_widths(ui, options, small, fitted);
    }
    let size = fitted;
    let widths = fit_segments(widths, pad_x, ui.available_width());
    let track_w = widths.iter().sum::<f32>() + 8.0;
    let (track, _) = ui.allocate_exact_size(vec2(track_w, item_h + 8.0), Sense::hover());
    mark_control(&key, "segments", track);
    let painter = ui.painter();
    painter.rect_filled(track, theme::radius(track.height() * 0.5), theme::surface_soft());
    if retro::on() {
        painter.rect_stroke(track, theme::radius(track.height() * 0.5), Stroke::new(1.0, retro::dim()), StrokeKind::Inside);
    }

    let mut rects = Vec::with_capacity(options.len());
    let mut x = track.left() + 4.0;
    for w in &widths {
        rects.push(Rect::from_min_size(pos2(x, track.top() + 4.0), vec2(*w, item_h)));
        x += w;
    }
    let mut changed = false;
    let mut responses = Vec::with_capacity(options.len());
    for (i, o) in options.iter().enumerate() {
        let resp = ui.interact(rects[i], id.with(i), if o.disabled { Sense::hover() } else { Sense::click() });
        // `activated`: a pointer's press, or a key's or an accessibility tool's click (batch 1214: the heatmap's period
        // could not be changed without a mouse).
        if !o.disabled && activated(&resp) && *value != o.value {
            *value = o.value;
            changed = true;
            note_press(o.label);
        }
        note_control(ui.ctx(), o.label, rects[i], !o.disabled);
        responses.push(resp);
    }

    // Highlight under the active option, sprung in track-local coordinates (so scrolling never animates). The bounce
    // overshoots by a fifth of the move: it stays inside the track.
    if let Some(active) = options.iter().position(|o| o.value == *value) {
        let r = rects[active];
        let [l, w] = anim::spring(ui.ctx(), id.with("pill"), [r.left() - track.left(), r.width()], Spring::BOUNCY);
        let w = w.clamp(0.0, (track.width() - 8.0).max(0.0));
        let l = l.clamp(4.0, (track.width() - 4.0 - w).max(4.0));
        let pill = Rect::from_min_size(pos2(track.left() + l, r.top()), vec2(w, r.height()));
        painter.rect_filled(pill, theme::radius(pill.height() * 0.5), if retro::on() { theme::accent() } else { theme::ink_600() });
    }

    for (i, o) in options.iter().enumerate() {
        let active = o.value == *value;
        let hovered = responses[i].hovered() && !o.disabled;
        let target = if active {
            Color32::WHITE
        } else if hovered {
            theme::fg_2()
        } else {
            theme::fg_3()
        };
        let color = anim::color(ui.ctx(), id.with(("c", i)), target, Spring::SNAPPY);
        let mut p = ui.painter().clone();
        if o.disabled {
            p.multiply_opacity(0.45);
        }
        let label = Txt::new(retro::caps(o.label), size).weight(weight::MEDIUM).color(color);
        let label_galley = layout_placeholder(&p, &label, f32::INFINITY, false);
        let lw = label_galley.size().x;
        let badge_galley = o.badge.map(|b| {
            let bt = badge_txt(b);
            let g = layout_placeholder(&p, &bt, f32::INFINITY, false);
            (bt.color, g)
        });
        let bw = badge_galley.as_ref().map_or(0.0, |(_, g)| g.size().x + 12.0 + 6.0);
        let room = rects[i].width() - 12.0;
        let x0 = if lw + bw <= room {
            let x0 = rects[i].center().x - (lw + bw) * 0.5;
            let rect = Align2::LEFT_CENTER.anchor_size(pos2(x0, rects[i].center().y - capitals_low(&p, &label)), label_galley.size());
            p.galley(rect.min, label_galley, color);
            x0
        } else {
            // Squeezed into a column narrower than the labels: cut, from the left padding.
            let x0 = rects[i].left() + 6.0;
            text_in_line(&p, pos2(x0, rects[i].center().y), Align2::LEFT_CENTER, &label, (room - bw).max(0.0));
            x0
        };
        let lw = lw.min((room - bw).max(0.0));
        if let Some((bcol, bgal)) = badge_galley {
            let bs = bgal.size();
            let br = Rect::from_min_size(pos2(x0 + lw + 6.0, rects[i].center().y - 8.0), vec2(bs.x + 12.0, 16.0));
            p.rect_filled(br, theme::radius(8.0), theme::white(0.1));
            let tr = Align2::CENTER_CENTER.anchor_size(br.center() - vec2(0.0, capitals_low(&p, &badge_txt(options[i].badge.unwrap_or_default()))), bs);
            p.galley(tr.min, bgal, bcol);
        }
    }
    for (i, resp) in responses.into_iter().enumerate() {
        let resp = if options[i].disabled { resp.on_hover_cursor(CursorIcon::NotAllowed) } else { resp.on_hover_cursor(CursorIcon::PointingHand) };
        if let Some(h) = options[i].hint {
            resp.on_hover_text(h);
        }
    }
    changed
}

#[cfg(test)]
mod segmented_tests {
    use super::fit_segments;

    /// Night PG2-9: a control wider than its column is fitted to it; one that fits is as it was.
    #[test]
    fn a_segmented_control_is_never_wider_than_its_room() {
        let natural = vec![60.0, 80.0, 70.0, 64.0];
        assert_eq!(fit_segments(natural.clone(), 14.0, 400.0), natural, "it fits: unchanged");
        let tighter = fit_segments(natural.clone(), 14.0, 260.0);
        assert!((tighter.iter().sum::<f32>() + 8.0 - 260.0).abs() < 0.01, "padding shrunk to fit: {tighter:?}");
        let shared = fit_segments(natural.clone(), 14.0, 150.0);
        assert!(shared.iter().sum::<f32>() + 8.0 <= 150.01, "{shared:?}");
        assert!(shared.windows(2).all(|w| w[0] > 0.0 && w[1] > 0.0));
    }
}

/// Switch: the knob springs across, the track turns to the accent and the knob to what can be told from it. Acts on press.
pub fn toggle(ui: &mut Ui, id_salt: impl egui::AsIdSalt, on: &mut bool) -> bool {
    mark_control(&salt_key(&id_salt), "toggle", Rect::NOTHING);
    let id = ui.scope_id().with(id_salt);
    let (rect, _) = ui.allocate_exact_size(vec2(48.0, 28.0), Sense::hover());
    set_last_mark(rect);
    let resp = ui.interact(rect, id, Sense::click());
    let mut changed = false;
    // (Enter and Space on the focused switch too.)
    if activated(&resp) {
        *on = !*on;
        changed = true;
        note_field_press();
    }
    let ctx = ui.ctx();
    let k = anim::toggle(ctx, id.with("k"), *on, Spring::BOUNCY);
    let fill = anim::toggle(ctx, id.with("f"), *on, Spring::SOFT).clamp(0.0, 1.0);
    let press = anim::toggle(ctx, id.with("p"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let track = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.08 * press));
    let p = ui.painter();
    if retro::on() {
        retro::switch(p, track, k.clamp(0.0, 1.0), fill, resp.hovered());
        resp.on_hover_cursor(CursorIcon::PointingHand);
        return changed;
    }
    if crate::cells::on() {
        crate::cells::switch(p, track, k.clamp(0.0, 1.0), fill);
        resp.on_hover_cursor(CursorIcon::PointingHand);
        return changed;
    }
    // (A switch is one whatever the corners and the cards: a mesh, which neither takes.)
    paint::fill_convex(p, &paint::circular_points_corners(track, [track.height() * 0.5; 4]), |_| theme::mix(theme::ink_600(), theme::accent(), fill));
    let knob_r = 10.0 * (1.0 - 0.08 * press);
    let x = track.left() + 4.0 + knob_r + k * (track.width() - 8.0 - knob_r * 2.0);
    let c = pos2(x, track.center().y);
    let accent = theme::accent();
    p.circle_filled(c, knob_r, theme::mix(Color32::WHITE, crate::look::knob_on(accent, theme::on_accent()), fill));
    resp.on_hover_cursor(CursorIcon::PointingHand);
    changed
}

/// Slider with a green fill and a springy knob; the value label sits on the right.
pub fn slider(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    format: impl Fn(f32) -> String,
) -> bool {
    slider_for(ui, id_salt, value, range, step, 80.0, format)
}

/// Bar and gap of a slider, before its value.
pub const SLIDER_BAR: f32 = 192.0 + 12.0;

/// A [`slider`] whose value takes up to `value_width` beside the bar ([`SLIDER_BAR`] and that is its width).
pub fn slider_for(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    value_width: f32,
    format: impl Fn(f32) -> String,
) -> bool {
    slider_in(ui, id_salt, value, range, step, SLIDER_BAR - 12.0, value_width, format)
}

/// The same with a bar of this length.
#[allow(clippy::too_many_arguments)]
pub fn slider_in(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    bar_width: f32,
    value_width: f32,
    format: impl Fn(f32) -> String,
) -> bool {
    mark_control(&salt_key(&id_salt), "slider", Rect::NOTHING);
    let id = ui.scope_id().with(id_salt);
    let (min, max) = (*range.start(), *range.end());
    let (rect, _) = ui.allocate_exact_size(vec2(SLIDER_BAR + value_width, 28.0), Sense::hover());
    set_last_mark(rect);
    let track_rect = Rect::from_min_size(rect.min, vec2(bar_width, 28.0));
    let resp = ui.interact(track_rect, id, Sense::click_and_drag());
    if resp.drag_stopped() || (resp.clicked() && !resp.dragged()) {
        note_field_press();
    }
    let mut changed = false;
    if let (true, Some(p)) = (resp.is_pointer_button_down_on() || resp.dragged(), resp.interact_pointer_pos()) {
        let t = ((p.x - track_rect.left()) / track_rect.width()).clamp(0.0, 1.0);
        let mut v = min + t * (max - min);
        if step > 0.0 {
            v = (v / step).round() * step;
        }
        v = v.clamp(min, max);
        if (v - *value).abs() > f32::EPSILON {
            *value = v;
            changed = true;
        }
    }
    let t = if max > min { ((*value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    let ctx = ui.ctx();
    let fill_t = anim::value(ctx, id.with("fill"), t, Spring::SNAPPY).clamp(0.0, 1.0);
    // The knob bounces, but never off the bar's ends (into the value's label).
    let knob_t = anim::value(ctx, id.with("knob"), t, Spring::BOUNCY).clamp(0.0, 1.0);
    let hover = anim::toggle(ctx, id.with("hover"), resp.hovered() || resp.dragged(), Spring::SNAPPY);
    let p = ui.painter();
    let bar = Rect::from_center_size(track_rect.center(), vec2(track_rect.width(), 6.0));
    if retro::on() {
        retro::level(p, bar.expand2(vec2(0.0, 2.0)), fill_t, theme::accent());
        let knob = Rect::from_center_size(pos2(bar.left() + bar.width() * knob_t, bar.center().y), vec2(8.0 + 2.0 * hover, 22.0));
        retro::cut_box(p, knob, 0.0, retro::hot(), Stroke::new(2.0, theme::ink_950()));
    } else if crate::cells::on() {
        crate::cells::level(p, bar, fill_t, theme::accent());
        crate::cells::handle(p, pos2(bar.left() + bar.width() * knob_t, bar.center().y), hover);
    } else {
        p.rect_filled(bar, theme::radius(3.0), theme::white(0.09));
        if fill_t > 0.0 {
            let fill = Rect::from_min_size(bar.min, vec2((bar.width() * fill_t).max(6.0), bar.height()));
            p.rect_filled(fill, theme::radius(3.0), theme::accent());
        }
        let c = pos2(bar.left() + bar.width() * knob_t, bar.center().y);
        let r = 9.0 + 1.0 * hover;
        p.circle_filled(c, r, Color32::WHITE);
    }
    let label = Txt::new(format(*value), 12.5).color(theme::fg_2());
    text(p, pos2(rect.right(), rect.center().y), Align2::RIGHT_CENTER, &label);
    resp.on_hover_cursor(CursorIcon::PointingHand);
    changed
}

/// Single-line text field: dark well, hairline, indigo focus ring.
pub fn text_field(ui: &mut Ui, id_salt: impl egui::AsIdSalt, value: &mut String, hint: &str, width: f32, mono: bool) -> Response {
    let key = salt_key(&id_salt);
    let id = ui.scope_id().with(id_salt);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
    mark_control(&key, "text-field", rect);
    field_frame(ui, rect, id, value, hint, Well { mono, leading: None, radius: 12.0, clear: false })
}

/// Search field: pill with a magnifier.
pub fn search_field(ui: &mut Ui, id_salt: impl egui::AsIdSalt, value: &mut String, hint: &str, width: f32) -> Response {
    let id = ui.scope_id().with(id_salt);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
    field_frame(ui, rect, id, value, hint, Well { mono: false, leading: Some(icons::MAGNIFYING_GLASS), radius: 20.0, clear: false })
}

/// A [`search_field`] with an × at its end while something is typed: it empties the field (a change, like typing) and
/// leaves the focus there to type the next thing.
pub fn search_field_clearable(ui: &mut Ui, id_salt: impl egui::AsIdSalt, value: &mut String, hint: &str, width: f32) -> Response {
    let key = salt_key(&id_salt);
    let id = ui.scope_id().with(id_salt);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
    mark_control(&key, "search-field", rect);
    field_frame(ui, rect, id, value, hint, Well { mono: false, leading: Some(icons::MAGNIFYING_GLASS), radius: 20.0, clear: true })
}

/// Look of a text well.
struct Well<'a> {
    mono: bool,
    leading: Option<&'a str>,
    radius: f32,
    /// Room for an × at its end, shown while there is text.
    clear: bool,
}

fn field_frame(ui: &mut Ui, rect: Rect, id: Id, value: &mut String, hint: &str, well: Well<'_>) -> Response {
    let Well { mono, leading, radius, clear } = well;
    let focused = ui.memory(|m| m.has_focus(id));
    let ring = anim::toggle(ui.ctx(), id.with("ring"), focused, Spring::SNAPPY);
    let p = ui.painter().clone();
    // The website's input: a flat zinc field, a green ring while focused.
    p.rect_filled(rect, theme::radius(radius), theme::ink_750());
    if retro::on() {
        retro::field(&p, rect, radius, ring);
    } else if ring > 0.01 {
        p.rect_stroke(rect, theme::radius(radius), Stroke::new(2.0, theme::alpha(theme::accent(), 0.8 * ring)), StrokeKind::Outside);
    }
    let mut inner = rect.shrink2(vec2(12.0, 0.0));
    if let Some(glyph) = leading {
        icon(&p, pos2(rect.left() + 18.0, rect.center().y), glyph, 15.0, theme::fg_4());
        inner.min.x = rect.left() + 34.0;
    }
    if clear {
        inner.max.x = rect.right() - 38.0;
    }
    let font = if mono { FontId::new(12.0, egui::FontFamily::Monospace) } else { theme::font(13.0, weight::REGULAR) };
    let edit = egui::TextEdit::singleline(value)
        .id(id)
        .frame(egui::Frame::NONE)
        .hint_text(egui::RichText::new(hint.to_string()).color(theme::fg_3()).font(font.clone()))
        .font(font)
        .text_color(theme::fg())
        .desired_width(inner.width())
        .margin(egui::Margin::ZERO)
        .align(egui::Align2::LEFT_CENTER);
    let mut resp = ui.put(inner, edit);
    if clear && !value.is_empty() {
        let x = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(28.0, 28.0));
        if activated(&IconButton::new(icons::X, orbiters_i18n::mark("Clear")).size(28.0, 13.0).id_salt(id.with("clear")).show_at(ui, x)) {
            value.clear();
            resp.mark_changed();
            resp.request_focus();
        }
    }
    resp
}

/// Status chip of the capture page: tinted icon tile, caption and a value that slides when it changes.
pub fn status_chip(ui: &mut Ui, rect: Rect, id: Id, glyph: &str, label: &str, value: &str, tone: Tone) {
    let p = ui.painter();
    frame(p, rect, 16.0, theme::surface());
    let tile = Rect::from_min_size(pos2(rect.left() + 14.0, rect.center().y - 18.0), vec2(36.0, 36.0));
    let (bg, fg) = match tone {
        Tone::Ok => (theme::alpha(theme::OK, 0.1), theme::OK),
        Tone::Warn => (theme::alpha(theme::WARN, 0.1), theme::WARN),
        Tone::Danger => (theme::alpha(theme::DANGER, 0.1), theme::DANGER),
        Tone::Rec => (theme::alpha(theme::REC, 0.12), theme::REC),
        Tone::Info => (theme::alpha(theme::CYAN, 0.1), theme::CYAN),
        Tone::Off => (theme::white(0.05), theme::fg_4()),
    };
    let bg = anim::color(ui.ctx(), id.with("bg"), bg, Spring::SOFT);
    let fg = anim::color(ui.ctx(), id.with("fg"), fg, Spring::SOFT);
    p.rect_filled(tile, theme::radius(crate::looks::inner_radius(16.0, 14.0, 12.0)), bg);
    icon(p, tile.center(), glyph, 16.0, fg);
    let x = tile.right() + 12.0;
    let max_w = rect.right() - x - 12.0;
    text(p, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &Txt::caps(label));
    sliding_value(
        ui,
        id.with("value"),
        pos2(x, rect.center().y + 9.0),
        Align2::LEFT_CENTER,
        value,
        &Txt::new("", 13.0).weight(weight::MEDIUM).color(theme::fg()),
        max_w,
    );
}

#[derive(Clone)]
struct Slide {
    current: String,
    previous: Option<String>,
    since: f64,
}

/// A line of text that slides up and fades into its new value when it changes (anchored at `pos`).
pub fn sliding_value(ui: &Ui, id: Id, pos: Pos2, anchor: Align2, value: &str, style: &Txt, max_w: f32) {
    let ctx = ui.ctx();
    let now = anim::time(ctx);
    let dur = 0.18;
    let live = anim::is_live(ctx);
    let (since, prev_anim): (f64, Option<String>) = ctx.data_mut(|d| {
        let s = d.get_temp_mut_or_insert_with(id, || Slide { current: value.to_string(), previous: None, since: -10.0 });
        if s.current != value {
            s.previous = Some(std::mem::replace(&mut s.current, value.to_string()));
            s.since = now;
        }
        let anim_active = live && (now - s.since) < dur;
        (s.since, if anim_active { s.previous.clone() } else { None })
    });
    let k = if live && (now - since) < dur { anim::ease::out_cubic((anim::since(ctx, since, dur) / dur) as f32) } else { 1.0 };
    let p = ui.painter();
    if let (Some(prev), true) = (prev_anim, k < 1.0) {
        let t = Txt { text: prev, color: theme::alpha(style.color, 1.0 - k), ..style.clone() };
        text_truncated(p, pos + vec2(0.0, -6.0 * k), anchor, &t, max_w);
    }
    if !value.is_empty() {
        let t = Txt { text: value.to_string(), color: if k < 1.0 { theme::alpha(style.color, k) } else { style.color }, ..style.clone() };
        text_truncated(p, pos + vec2(0.0, 6.0 * (1.0 - k)), anchor, &t, max_w);
    }
}

/// A number easing towards `value` (the web's AnimatedNumber); settles within display precision.
pub fn animated_number(ui: &Ui, id: Id, value: f64) -> f64 {
    let v = value as f32;
    let eps = (v.abs() * 2e-4).max(0.01);
    anim::spring_eps(ui.ctx(), id, [v], [v], Spring::NUMBER, eps)[0] as f64
}

/// What a [`stat_tile`] shows.
pub struct Stat<'a> {
    pub glyph: &'a str,
    pub label: &'a str,
    pub number: &'a str,
    pub sub: &'a str,
    /// Icon colour (a status), or the quiet default.
    pub accent: Option<Color32>,
}

/// Stat tile: caption and icon, a big counting number, a sub line; a step lighter on hover.
pub fn stat_tile(ui: &mut Ui, rect: Rect, id: Id, stat: &Stat<'_>) {
    let Stat { glyph, label, number, sub, accent } = *stat;
    let resp = ui.interact(rect, id, Sense::hover());
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SOFT);
    let r = rect;
    let p = ui.painter();
    frame(p, r, theme::TILE_RADIUS, theme::mix(theme::surface(), theme::ink_800(), hover));
    text(p, r.left_top() + vec2(16.0, 22.0), Align2::LEFT_CENTER, &Txt::caps(label));
    icon(p, r.right_top() + vec2(-24.0, 22.0), glyph, 16.0, accent.unwrap_or(theme::fg_4()));
    text_truncated(
        p,
        pos2(r.left() + 16.0, r.center().y + 2.0),
        Align2::LEFT_CENTER,
        &Txt::new(number, 28.0).weight(weight::SEMIBOLD).tracking(-0.01),
        r.width() - 32.0,
    );
    text_truncated(p, pos2(r.left() + 16.0, r.bottom() - 20.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.0).color(theme::fg_3()), r.width() - 32.0);
}

/// What a small tag's icon adds to its width: it stands in the middle of the round end, 4 points before the words.
const PILL_ICON: f32 = 12.0;

/// Small rounded tag with an optional icon (counts on session cards).
pub fn pill(ui: &mut Ui, glyph: Option<&str>, label: &str) -> Response {
    let t = Txt::new(label, 11.5).color(theme::fg_2());
    let g = layout_placeholder(ui.painter(), &t, f32::INFINITY, false);
    let ts = g.size();
    let w = ts.x + 16.0 + if glyph.is_some() { PILL_ICON } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, theme::radius(10.0), theme::white(0.06));
    let mut x = rect.left() + 8.0;
    if let Some(gl) = glyph {
        icon(p, pos2(rect.left() + 10.0, rect.center().y), gl, 12.0, theme::fg_4());
        x += PILL_ICON;
    }
    let tr = Align2::LEFT_CENTER.anchor_size(pos2(x, rect.center().y - capitals_low(p, &t)), ts);
    p.galley(tr.min, g, t.color);
    resp
}

/// Paints a small tag with its left edge centred on `left_center`; returns its width.
pub fn pill_at(painter: &Painter, ui: &Ui, left_center: Pos2, glyph: Option<&str>, label: &str) -> f32 {
    pill_within(painter, ui, left_center, glyph, label, f32::INFINITY)
}

/// [`pill_at`] no wider than `room`: a longer text ends in an ellipsis.
pub fn pill_within(painter: &Painter, _ui: &Ui, left_center: Pos2, glyph: Option<&str>, label: &str, room: f32) -> f32 {
    let t = Txt::new(label, 11.5).color(theme::fg_2());
    let g = layout_placeholder(painter, &t, room - 16.0 - if glyph.is_some() { PILL_ICON } else { 0.0 }, room.is_finite());
    let ts = g.size();
    let w = ts.x + 16.0 + if glyph.is_some() { PILL_ICON } else { 0.0 };
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - 10.0), vec2(w, 20.0));
    if !painter.clip_rect().intersects(rect.expand(2.0)) {
        return w;
    }
    painter.rect_filled(rect, theme::radius(10.0), theme::white(0.06));
    let mut x = rect.left() + 8.0;
    if let Some(gl) = glyph {
        icon(painter, pos2(rect.left() + 10.0, rect.center().y), gl, 12.0, theme::fg_4());
        x += PILL_ICON;
    }
    let tr = Align2::LEFT_CENTER.anchor_size(pos2(x, rect.center().y - capitals_low(painter, &t)), ts);
    painter.galley(tr.min, g, t.color);
    w
}

/// Section heading of a settings card: a tinted icon tile (as the website's forms), title and subtitle.
pub fn section_header(ui: &mut Ui, glyph: &str, title: &str, subtitle: Option<&str>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let p = ui.painter();
    let tile = Rect::from_min_size(pos2(rect.left(), rect.center().y - 18.0), vec2(36.0, 36.0));
    // (In the corner of a card: 18 round, 24 inside.)
    p.rect_filled(tile, theme::radius(crate::looks::inner_radius(18.0, 24.0, 11.0)), theme::alpha(theme::accent(), 0.12));
    icon(p, tile.center(), glyph, 17.0, theme::accent());
    let x = tile.right() + 12.0;
    match subtitle {
        Some(sub) => {
            text_truncated(p, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(retro::caps(title), 15.5).weight(weight::SEMIBOLD), rect.right() - x);
            text_truncated(p, pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.0).color(theme::fg_3()), rect.right() - x);
        }
        None => {
            text_truncated(p, pos2(x, rect.center().y), Align2::LEFT_CENTER, &Txt::new(retro::caps(title), 15.5).weight(weight::SEMIBOLD), rect.right() - x);
        }
    }
}

/// A settings row: label and wrapped description on the left, the control on the right. `control_width` is the
/// width the control needs.
pub fn field(ui: &mut Ui, label: &str, description: Option<&str>, control_width: f32, control: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    let text_w = (width - control_width - 24.0).max(120.0);
    let label_txt = Txt::new(label, 13.5).weight(weight::MEDIUM);
    let label_g = layout_placeholder(ui.painter(), &label_txt, text_w, false);
    let desc_g = description.map(|d| layout_placeholder(ui.painter(), &Txt::new(d, 12.0).color(theme::fg_3()).line_height(18.0), text_w, false));
    let text_h = label_g.size().y + desc_g.as_ref().map(|g| g.size().y + 2.0).unwrap_or(0.0);
    let h = text_h.max(36.0) + 28.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    ROWS.with(|r| {
        if let Some(rows) = r.borrow_mut().as_mut() {
            let slot = ui.painter().add(egui::Shape::Noop);
            let control = Rect::from_min_max(pos2(rect.right() - control_width, rect.top()), rect.max);
            rows.push(FieldRow { label: label.to_owned(), rect, control, text_width: width - control_width - 24.0, behind: (ui.painter().clone(), slot) });
        }
    });
    if ui.is_rect_visible(rect.expand(4.0)) {
        let p = ui.painter();
        let mut y = rect.center().y - text_h * 0.5;
        let lh = label_g.size().y;
        p.galley(pos2(rect.left(), y), label_g, theme::fg());
        y += lh + 2.0;
        if let Some(g) = desc_g {
            p.galley(pos2(rect.left(), y), g, theme::fg_3());
        }
    }
    let control_rect = Rect::from_min_max(pos2(rect.right() - control_width, rect.top()), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(control_rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    // The row's label names its control's presses, in the one buffer every row writes its own to: what it is in English is looked up on a press, if anything asks.
    let was = FIELD.with(|f| {
        let mut f = f.borrow_mut();
        // A row in a row keeps its outer one's.
        let was = (!f.is_empty()).then(|| f.clone());
        f.clear();
        f.push_str(label);
        was
    });
    control(&mut child);
    FIELD.with(|f| {
        let mut f = f.borrow_mut();
        f.clear();
        f.push_str(was.as_deref().unwrap_or_default());
    });
}

/// Hairline between rows.
pub fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, theme::white(0.05)));
}

/// Progress bar (storage usage): sprung width, green or a warning colour.
pub fn progress(ui: &mut Ui, id: Id, fraction: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter();
    let f = anim::spring_from(ui.ctx(), id, [0.0], [fraction.clamp(0.0, 1.0)], Spring::SOFT)[0].clamp(0.0, 1.0);
    if retro::on() {
        retro::level(p, rect, f, if fraction > 0.9 { theme::DANGER } else { theme::accent() });
        return;
    }
    if crate::cells::on() {
        crate::cells::level(p, rect, f, if fraction > 0.9 { theme::DANGER } else if fraction > 0.7 { theme::WARN } else { theme::accent() });
        return;
    }
    p.rect_filled(rect, theme::radius(height * 0.5), theme::white(0.07));
    if f > 0.001 {
        let fill = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(height), height));
        if fraction > 0.9 {
            p.rect_filled(fill, theme::radius(height * 0.5), theme::DANGER);
        } else if fraction > 0.7 {
            p.rect_filled(fill, theme::radius(height * 0.5), theme::WARN);
        } else {
            p.rect_filled(fill, theme::radius(height * 0.5), theme::accent());
        }
    }
}

/// Opacity and vertical offset of a staggered entrance (`index` steps of 50 ms after `start`).
pub fn entrance(ui: &Ui, id: Id, start: f64, index: usize) -> (f32, f32) {
    let ctx = ui.ctx();
    let delay = 0.05 + index as f64 * 0.05;
    let elapsed = anim::time(ctx) - start;
    // Drawn at rest (the window's first frames, batch 1230): there already.
    let target = if elapsed >= delay || anim::at_rest(ctx) { 1.0 } else { 0.0 };
    if elapsed < delay {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay - elapsed));
    }
    let v = anim::spring_from(ctx, id, [0.0], [target], Spring::SOFT)[0];
    (v.clamp(0.0, 1.0), 18.0 * (1.0 - v))
}

/// A colour of its own for each name, for people without a picture (one of the theme's accents).
pub fn name_color(name: &str) -> Color32 {
    let palette = [theme::CYAN, theme::VIOLET, theme::INDIGO, theme::BLUE, theme::PURPLE, theme::accent(), theme::WARN, theme::REC];
    let hash = name.bytes().fold(2_166_136_261u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619));
    palette[hash as usize % palette.len()]
}

/// A person in the circle inscribed in `rect`: their picture (cropped to fill it), else their initial on their own
/// colour ([`name_color`]).
pub fn avatar(painter: &Painter, rect: Rect, picture: Option<&egui::TextureHandle>, name: &str) {
    match picture {
        Some(t) => {
            let size = t.size_vec2();
            let (ia, ta) = (size.x / size.y.max(1.0), rect.width() / rect.height().max(1.0));
            let (w, h) = if ta > ia { (1.0, ia / ta) } else { (ta / ia, 1.0) };
            paint::circle_texture(painter, rect, t.id(), Rect::from_center_size(pos2(0.5, 0.5), vec2(w, h)), Color32::WHITE);
        }
        None => {
            let c = name_color(name);
            painter.circle_filled(rect.center(), rect.width().min(rect.height()) * 0.5, theme::alpha(c, 0.2));
            let initial = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
            text(painter, rect.center(), Align2::CENTER_CENTER, &Txt::new(initial, rect.height() * 0.42).weight(weight::SEMIBOLD).color(c));
        }
    }
}

/// A count on a control (requests waiting): a green pill centred on `center`; returns its rect.
pub fn count_badge(painter: &Painter, center: Pos2, count: usize) -> Rect {
    count_badge_colored(painter, center, count, theme::accent(), theme::on_accent())
}

/// Same sizing as the standard count, with a quiet tone for pending items.
pub fn count_badge_colored(painter: &Painter, center: Pos2, count: usize, fill: Color32, ink: Color32) -> Rect {
    let t = Txt::new(if count > 99 { "99+".to_string() } else { count.to_string() }, 10.5).weight(weight::BOLD).color(ink);
    let g = layout_placeholder(painter, &t, f32::INFINITY, false);
    let ts = g.size();
    // One figure in a circle; more of them clear the round ends as they clear the top.
    let r = Rect::from_center_size(center, vec2(if count < 10 { 18.0 } else { ts.x + 14.0 }, 18.0));
    painter.rect_filled(r, theme::radius(9.0), fill);
    let tr = Align2::CENTER_CENTER.anchor_size(r.center() - vec2(0.0, capitals_low(painter, &t)), ts);
    painter.galley(tr.min, g, ink);
    r
}

/// Height of a [`Chip`].
pub const CHIP_H: f32 = 32.0;

/// A rounded chip: a person (their picture or initial) or an icon, a label, then a check while it is chosen or an ×
/// that removes it. Choosing acts on press, like the other selection controls.
pub struct Chip<'a> {
    label: &'a str,
    glyph: Option<&'a str>,
    tone: Option<Color32>,
    person: Option<Option<&'a egui::TextureHandle>>,
    selected: bool,
    removable: bool,
    control: bool,
    enabled: bool,
    id_salt: Option<IdSalt>,
}

/// What happened to a [`Chip`] this frame.
pub struct ChipResponse {
    pub response: Response,
    /// Pressed, anywhere but its ×.
    pub pressed: bool,
    /// Its × was pressed.
    pub removed: bool,
}

impl<'a> Chip<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, glyph: None, tone: None, person: None, selected: false, removable: false, control: false, enabled: true, id_salt: None }
    }

    /// It does something of its own, as a button beside it does, rather than naming one of several: written as those are.
    pub fn control(mut self) -> Self {
        self.control = true;
        self
    }

    pub fn icon(mut self, glyph: &'a str) -> Self {
        self.glyph = Some(glyph);
        self
    }

    /// The icon's colour (a status: green for public).
    pub fn tone(mut self, c: Color32) -> Self {
        self.tone = Some(c);
        self
    }

    /// A person's chip: their picture when there is one, else their initial. With an icon too, it is a small badge on the
    /// picture.
    pub fn person(mut self, picture: Option<&'a egui::TextureHandle>) -> Self {
        self.person = Some(picture);
        self
    }

    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }

    /// An × at its end ([`ChipResponse::removed`]).
    pub fn removable(mut self, r: bool) -> Self {
        self.removable = r;
        self
    }

    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }

    /// What tells it from other chips with the same label in one place.
    pub fn id_salt(mut self, salt: impl egui::AsIdSalt) -> Self {
        self.id_salt = Some(IdSalt::new(salt));
        self
    }

    fn label_txt(&self) -> Txt {
        Txt::new(if self.control { retro::caps(self.label) } else { self.label.into() }, 12.5).weight(weight::MEDIUM)
    }

    fn lead(&self) -> f32 {
        if self.person.is_some() {
            36.0
        } else if self.glyph.is_some() {
            29.0
        } else {
            14.0
        }
    }

    fn trail(&self) -> f32 {
        if self.removable || self.selected {
            32.0
        } else {
            14.0
        }
    }

    /// Its width with its label whole.
    pub fn width(&self, ui: &Ui) -> f32 {
        self.lead() + text_size(ui, &self.label_txt()).x + self.trail()
    }

    pub fn show_at(self, ui: &mut Ui, rect: Rect) -> ChipResponse {
        let key = self.id_salt.unwrap_or_else(|| IdSalt::new((self.label, self.glyph)));
        let id = ui.scope_id().with("chip").with_salt(key);
        let resp = ui.interact(rect, id, if self.enabled { Sense::click() } else { Sense::hover() });
        let x_zone = Rect::from_min_max(pos2(rect.right() - 30.0, rect.top()), rect.max);
        let over_x = self.removable && resp.interact_pointer_pos().or(resp.hover_pos()).is_some_and(|p| x_zone.contains(p));
        let act = self.enabled && activated(&resp);
        note_control(ui.ctx(), self.label, rect, self.enabled);
        let ctx = ui.ctx();
        let hover = anim::toggle(ctx, id.with("hover"), self.enabled && resp.hovered() && !over_x, Spring::SNAPPY);
        let x_hover = anim::toggle(ctx, id.with("x-hover"), self.enabled && resp.hovered() && over_x, Spring::SNAPPY);
        let press = anim::toggle(ctx, id.with("press"), self.enabled && resp.is_pointer_button_down_on() && !over_x, Spring::SNAPPY);
        let sel = anim::toggle(ctx, id.with("selected"), self.selected, Spring::BOUNCY);
        let k = sel.clamp(0.0, 1.0);
        let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.04 * press));
        let mut p = ui.painter().clone();
        if !self.enabled {
            p.multiply_opacity(0.45);
        }
        let idle = theme::mix(theme::control(), theme::ink_600(), hover);
        let chosen = theme::alpha(theme::accent(), 0.16 + 0.06 * hover);
        p.rect_filled(r, theme::radius(r.height() * 0.5), theme::mix(idle, chosen, k));
        let fg = theme::mix(theme::mix(theme::fg_2(), theme::fg(), hover), theme::fg(), k);
        if let Some(picture) = self.person {
            // As far from the chip's round end as from its top and bottom, however high it is.
            let d = (r.height() - 8.0).clamp(8.0, 24.0);
            let a = Rect::from_center_size(pos2(r.left() + r.height() * 0.5, r.center().y), vec2(d, d));
            avatar(&p, a, picture, self.label);
            if k > 0.01 {
                p.circle_stroke(a.center(), d * 0.5 + 0.75, Stroke::new(1.5, theme::alpha(theme::accent(), k)));
            }
            if let Some(g) = self.glyph {
                let c = a.center() + vec2(9.0, 8.0);
                p.circle_filled(c, 7.5, theme::surface_strong());
                icon(&p, c, g, 10.0, self.tone.unwrap_or(fg));
            }
        } else if let Some(g) = self.glyph {
            icon(&p, pos2(r.left() + r.height() * 0.5, r.center().y), g, 14.0, self.tone.unwrap_or(fg));
        }
        let label_max = r.width() - self.lead() - self.trail() + 2.0;
        text_in_line(&p, pos2(r.left() + self.lead(), r.center().y), Align2::LEFT_CENTER, &self.label_txt().color(fg), label_max.max(8.0));
        let end = pos2(r.right() - 16.0, r.center().y);
        if self.removable {
            p.circle_filled(end, 10.0, theme::white(0.1 * x_hover));
            icon(&p, end, icons::X, 12.0, theme::mix(theme::fg_3(), theme::fg(), x_hover));
        } else if k > 0.01 {
            let mut cp = p.clone();
            cp.multiply_opacity(k);
            icon(&cp, end + vec2(0.0, 4.0 * (1.0 - sel)), icons::CHECK, 13.0, theme::accent());
        }
        let resp = if self.enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        ChipResponse { pressed: act && !over_x, removed: act && over_x, response: resp }
    }
}

/// Where items of `widths` go when they wrap in rows `max_w` wide, `gap` apart both ways, rows `row_h` high: each
/// item's top-left offset, and the height they take (0 for none).
pub fn flow(widths: &[f32], max_w: f32, row_h: f32, gap: f32) -> (Vec<Vec2>, f32) {
    let mut out = Vec::with_capacity(widths.len());
    let (mut x, mut y) = (0.0f32, 0.0f32);
    for &w in widths {
        let w = w.min(max_w);
        if x > 0.0 && x + w > max_w {
            x = 0.0;
            y += row_h + gap;
        }
        out.push(vec2(x, y));
        x += w + gap;
    }
    let h = if widths.is_empty() { 0.0 } else { y + row_h };
    (out, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1230: an area first shown at rest (the window's first frames) is there as it is; one shown later fades in.
    #[test]
    fn at_rest_an_area_shows_without_fading_in() {
        let ctx = egui::Context::default();
        let mut seen = Vec::new();
        // Two frames each: an area's first is egui's measuring of it, unseen.
        for (t, rest) in [(1.0, true), (1.01, true), (2.0, false), (2.01, false)] {
            let input = egui::RawInput { time: Some(t), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() };
            let mut last = 0.0;
            let mut out = ctx.run_ui(input, |ui| {
                crate::anim::set_at_rest(ui.ctx(), rest);
                crate::front::area(ui.ctx(), Id::new(("card", rest)), egui::Order::Foreground, false).fixed_pos(pos2(10.0, 10.0)).show(ui.ctx(), |ui| {
                    ui.label("card");
                    last = ui.opacity();
                });
            });
            out.textures_delta.clear();
            seen.push(last);
        }
        assert_eq!(seen[1], 1.0, "at rest: there {seen:?}");
        assert!(seen[3] < 0.5, "later: fading in {seen:?}");
    }

    /// Where the shapes of a button lie: its ground, its icon and its words.
    fn button_parts(button: impl Fn() -> Button<'static>, wider: f32) -> (Rect, Rect, Rect) {
        use egui::epaint::Shape;
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let (mut ground, mut parts) = (Rect::NOTHING, Vec::new());
        for f in 0..3 {
            let input = egui::RawInput { time: Some(f as f64 / 60.0), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 200.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let size = vec2(button().desired_width(ui) + wider, button().metrics().0);
                ground = Rect::from_min_size(pos2(20.0, 20.0), size);
                button().show_at(ui, ground);
            });
            out.textures_delta.clear();
            parts.clear();
            for s in &out.shapes {
                if let Shape::Text(t) = &s.shape {
                    parts.push(t.galley.rect.translate(t.pos.to_vec2()));
                }
            }
        }
        assert_eq!(parts.len(), 2, "an icon and words: {parts:?}");
        (ground, parts[0], parts[1])
    }

    /// The icon of a button stood 5 to 8.5 points further from its round end than from its top.
    #[test]
    fn a_buttons_icon_sits_in_the_middle_of_its_round_end() {
        for size in [Size::Sm, Size::Md, Size::Lg] {
            let button = || Button::new("Share it").icon(icons::PLUS).size(size);
            let (ground, icon, words) = button_parts(button, 0.0);
            let (side, over) = (icon.center().x - ground.left(), icon.center().y - ground.top());
            assert!((side - over).abs() < 1.0, "beside {side}, over {over}");
            let (after, pad) = (ground.right() - words.right(), button().metrics().1);
            assert!((after - pad).abs() < 1.0, "the words keep their space: {after}, {pad}");
            // Given more width than it asks for, what it holds is in its middle.
            let (ground, icon, words) = button_parts(button, 120.0);
            let (before, after) = (icon.left() - ground.left(), ground.right() - words.right());
            assert!((before - after).abs() < 1.5, "in the middle: {before}, {after}");
        }
    }

    /// Batch 1230: drawn at rest (the window's first frames), a block entered this very moment is there already, where a
    /// block entered the same way after them still enters.
    #[test]
    fn at_rest_an_entrance_is_there_at_once() {
        let ctx = egui::Context::default();
        let mut seen = Vec::new();
        for (t, rest) in [(1.0, true), (1.0, false)] {
            let input = egui::RawInput { time: Some(t), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                crate::anim::set_at_rest(ui.ctx(), rest);
                seen.push(entrance(ui, Id::new(("block", rest)), crate::anim::time(ui.ctx()), 2));
            });
            out.textures_delta.clear();
        }
        assert_eq!(seen[0], (1.0, 0.0), "at rest: there");
        assert!(seen[1].0 < 0.5, "after it: entering {:?}", seen[1]);
    }

    /// One frame of a page with a button, focused when `focus`: egui's own click, and [`activated_fresh`],
    /// [`Button::confirm`] and [`pressed_fresh`] of three buttons, the focused one's.
    fn pressing(ctx: &egui::Context, events: Vec<egui::Event>, focus: bool) -> (bool, bool, Id) {
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() };
        input.events = events;
        let mut seen = (false, false, Id::NULL);
        let mut out = ctx.run_ui(input, |ui| {
            let resp = ui.button("Yes");
            if focus {
                ui.memory_mut(|m| m.request_focus(resp.id));
            }
            seen = (resp.clicked(), activated_fresh(&resp), resp.id);
        });
        out.textures_delta.clear();
        seen
    }

    /// One frame of a three-way choice: what it holds after `events`, and the id of its second option.
    fn choosing(ctx: &egui::Context, value: &mut u8, events: Vec<egui::Event>) -> Id {
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() };
        input.events = events;
        let mut second = Id::NULL;
        let mut out = ctx.run_ui(input, |ui| {
            let options = [SegOption::new(0u8, "A"), SegOption::new(1u8, "B"), SegOption::new(2u8, "C")];
            let scope = ui.scope_id();
            segmented(ui, "choice", value, &options, true);
            second = scope.with("choice").with(1usize);
        });
        out.textures_delta.clear();
        second
    }

    /// Batch 1214: a choice of segments took a pointer's press only, so a keyboard or an accessibility tool could not
    /// change the heatmap's period. Its click now chooses too.
    #[test]
    fn a_segment_is_chosen_by_an_accessibility_tool_s_click() {
        let ctx = egui::Context::default();
        let mut value = 0u8;
        let second = choosing(&ctx, &mut value, Vec::new());
        let tool = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: second.accesskit_id(),
            data: None,
        });
        choosing(&ctx, &mut value, vec![tool]);
        assert_eq!(value, 1, "the tool's click chose the second option");
        choosing(&ctx, &mut value, Vec::new());
        assert_eq!(value, 1);
    }

    /// Verify-r21 blocker 2, verify2-r21 m3: egui turns a held Enter's (or Space's) repeats into clicks of the focused
    /// button. What is hard to take back takes a pointer's press, an accessibility tool's, or a fresh key press only; an
    /// accessibility press counts beside an unrelated held key's repeat.
    #[test]
    fn a_fresh_activation_is_no_held_key_s_repeat() {
        use egui::{Event, Key, Modifiers};
        let ctx = egui::Context::default();
        pressing(&ctx, Vec::new(), true);
        let id = pressing(&ctx, Vec::new(), false).2;
        let key = |key: Key, pressed: bool| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        let tool = || {
            Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: id.accesskit_id(),
                data: None,
            })
        };
        for k in [Key::Enter, Key::Space] {
            let at = |events: Vec<Event>| { let (clicked, fresh, _) = pressing(&ctx, events, false); (clicked, fresh) };
            assert_eq!(at(vec![key(k, true)]), (true, true), "{k:?}: a fresh press");
            assert_eq!(at(vec![key(k, true)]), (true, false), "{k:?} held: egui's click of its repeat is nobody's press");
            assert_eq!(at(vec![key(k, true), tool()]), (true, true), "{k:?} held, and an accessibility tool's press");
            assert_eq!(at(vec![key(k, true)]), (true, false));
            at(vec![key(k, false)]);
            assert_eq!(at(vec![tool()]), (true, true), "an accessibility tool's press");
        }
        // A pointer's, even with a key held.
        pressing(&ctx, vec![key(Key::Enter, true)], false);
        let p = pos2(20.0, 18.0);
        let button = |pressed: bool| Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        pressing(&ctx, vec![Event::PointerMoved(p), button(true)], false);
        let (clicked, fresh, _) = pressing(&ctx, vec![key(Key::Enter, true), button(false)], false);
        assert_eq!((clicked, fresh), (true, true), "a pointer's press beside a held key's repeat");
    }

    /// A button under one id, "Delete" then (once pressed) "Delete it?", as the pages confirm a deletion: frame by frame.
    struct Deletion {
        ctx: egui::Context,
        confirming: bool,
        deleted: usize,
        /// Another control drawn after it under the same focus when it was pressed.
        id: Option<Id>,
    }

    impl Deletion {
        fn new() -> Self {
            let mut d = Self { ctx: egui::Context::default(), confirming: false, deleted: 0, id: None };
            d.frame(Vec::new(), false);
            d.frame(Vec::new(), true);
            d
        }

        fn frame(&mut self, events: Vec<egui::Event>, focus: bool) {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
            let Self { ctx, confirming, deleted, id } = self;
            let mut out = ctx.clone().run_ui(input, |ui| {
                let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 40.0));
                *id = Some(ui.scope_id().with("button").with_salt(IdSalt::new("d")));
                if focus {
                    ui.memory_mut(|m| m.request_focus(id.unwrap()));
                }
                if Button::new(if *confirming { "Delete it?" } else { "Delete" }).id_salt("d").confirm_at(ui, rect) {
                    if *confirming {
                        *deleted += 1;
                    }
                    *confirming = !*confirming;
                }
            });
            out.textures_delta.clear();
        }
    }

    fn enter(pressed: bool) -> egui::Event {
        egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    /// Verify3-r21 B7: a key that was down when a control appeared never presses it, however long it is held; let go and
    /// pressed again, it does.
    #[test]
    fn a_key_already_down_presses_nothing_that_appeared() {
        let mut d = Deletion::new();
        // Held from the first press on: egui makes a click of every frame it repeats in.
        for _ in 0..8 {
            d.frame(vec![enter(true)], false);
        }
        assert!(d.confirming && d.deleted == 0, "one held Enter confirms nothing ({} deleted)", d.deleted);
        // Let go as it is pressed anew in one frame's events: still not seen up.
        d.frame(vec![enter(false), enter(true)], false);
        assert_eq!(d.deleted, 0);
        d.frame(vec![enter(false)], false);
        d.frame(Vec::new(), false);
        d.frame(vec![enter(true)], false);
        assert_eq!(d.deleted, 1, "a new press does");
        // The next "Delete" under it does not take that press either.
        for _ in 0..4 {
            d.frame(vec![enter(true)], false);
        }
        assert!(!d.confirming && d.deleted == 1);
    }

    /// The pointer's button held as the confirmation appeared under it: its letting go is not a press of it.
    #[test]
    fn a_pointer_already_down_presses_nothing_that_appeared() {
        use egui::{Event, Modifiers, PointerButton};
        let mut d = Deletion::new();
        let p = pos2(30.0, 30.0);
        let button = |pressed: bool| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        d.frame(vec![Event::PointerMoved(p)], false);
        d.frame(vec![button(true)], false);
        d.confirming = true;
        d.frame(Vec::new(), false);
        d.frame(vec![button(false)], false);
        assert_eq!(d.deleted, 0, "a press that began on what was there before");
        d.frame(vec![button(true)], false);
        d.frame(vec![button(false)], false);
        assert_eq!(d.deleted, 1);
    }

    /// The Mac's test session of 2026-12-23: Home's Play, Previous instances and Settings' bins did nothing for good, while the sidebar
    /// worked. A key's release can stay out (a Mac's input method takes it, another window has it), and then everything drawn after it, on
    /// a page just opened, was taken as pressed by that key. A pointer's press is a pointer's; so is Enter's when Space is the one stuck.
    #[test]
    fn a_release_that_never_came_leaves_no_new_control_dead() {
        use egui::{Event, Key, Modifiers, PointerButton};
        let key = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let p = pos2(20.0, 18.0);
        let button = |pressed: bool| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for down_on in [false, true] {
            for stuck in [key(Key::Space), key(Key::Enter), button(true)] {
                let ctx = egui::Context::default();
                let page = |events: Vec<Event>, drawn: bool, focus: bool| {
                    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
                    let mut counted = false;
                    let mut out = ctx.run_ui(input, |ui| {
                        if drawn {
                            let resp = ui.button("Play");
                            if focus {
                                ui.memory_mut(|m| m.request_focus(resp.id));
                            }
                            counted = if down_on { pressed_fresh(&resp) } else { activated_fresh(&resp) };
                        }
                    });
                    out.textures_delta.clear();
                    counted
                };
                let what = format!("{stuck:?}, on pointer down: {down_on}");
                // Pressed on another page and never seen let go; then this page opens.
                page(vec![Event::PointerMoved(p), stuck.clone()], false, false);
                for _ in 0..3 {
                    assert!(!page(Vec::new(), true, false), "{what}: nobody pressed it");
                }
                let down = page(vec![button(true)], true, false);
                let up = page(vec![button(false)], true, false);
                assert_eq!((down, up), (down_on, !down_on), "{what}: one press of the pointer, once");
                if stuck == key(Key::Space) {
                    page(Vec::new(), true, true);
                    assert!(page(vec![key(Key::Enter)], true, false), "{what}: Enter is not Space");
                }
            }
        }
    }

    /// One press is one control's: what appears in the same frame under the same focus, and another control of that frame, do
    /// not take it too.
    #[test]
    fn one_press_is_one_controls() {
        let ctx = egui::Context::default();
        let mut pressed = Vec::new();
        let mut run = |events: Vec<egui::Event>, focus: bool| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 40.0));
                let id = ui.scope_id().with("button").with_salt(IdSalt::new("d"));
                if focus {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                if Button::new("Delete").id_salt("d").confirm_at(ui, rect) {
                    pressed.push("first");
                    // The focus moves on, to a control of the same frame.
                    let other = ui.scope_id().with("button").with_salt(IdSalt::new("other"));
                    ui.memory_mut(|m| m.request_focus(other));
                    if Button::new("Delete it?").id_salt("d").confirm_at(ui, rect) {
                        pressed.push("same id");
                    }
                }
                if Button::new("Other").id_salt("other").confirm_at(ui, rect.translate(vec2(0.0, 60.0))) {
                    pressed.push("other");
                }
                if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }))) {
                    pressed.push("the page's own shortcut");
                }
            });
            out.textures_delta.clear();
        };
        run(Vec::new(), true);
        run(Vec::new(), true);
        run(vec![enter(true)], false);
        assert_eq!(pressed, ["first"]);
    }

    #[test]
    fn chips_wrap_in_rows() {
        let (at, h) = flow(&[100.0, 120.0, 90.0, 300.0], 260.0, 32.0, 8.0);
        assert_eq!(at, vec![vec2(0.0, 0.0), vec2(108.0, 0.0), vec2(0.0, 40.0), vec2(0.0, 80.0)]);
        assert_eq!(h, 112.0);
        // Wider than a row: alone on its own, cut to the row.
        let (at, h) = flow(&[500.0, 50.0], 260.0, 32.0, 8.0);
        assert_eq!(at, vec![vec2(0.0, 0.0), vec2(0.0, 40.0)]);
        assert_eq!(h, 72.0);
        assert_eq!(flow(&[], 260.0, 32.0, 8.0).1, 0.0);
    }
}
