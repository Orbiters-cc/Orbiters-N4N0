//! Home as the first page of our own Quick Menu, before VRChat has an instance (batch 1291; the owner: "make it so the main quick menu is the
//! launcher screen (that we see in the N4N0 window in SteamVR) instead of the All tools"). It is that very screen, drawn by the same code
//! ([`crate::overlay::tab`]: the window's Home), its picture laid on the sheet's page as one texture: so the sheet's head, its place, its laser
//! and what it does as it closes are every page's. What Home opens that the menus have a page of their own for (All tools, VR settings) opens
//! as that page, one press away and with its Back leading here.

use super::arrange_tools::{Shelf, ToolsMap};
use super::panels::{Action, Facts, Sheet};
use super::typing::paste;
use super::{Panels, Pressed};
use crate::backend::Ctl;
use crate::overlay::tab::{Repaint, Tab};
use crate::home_ways::ForTheMenus;
use crate::state::Snapshot;
use egui::{pos2, vec2, ColorImage, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, TextureHandle, TextureId, TextureOptions, ViewportId, ViewportInfo};
use orbiters_i18n::mark;
use orbiters_n4n0_core::menu::{layout, KeyInput, Target};
use orbiters_ui::software::Software;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const TITLE: &str = mark("Home");
/// Its picture among the page's.
const PICTURE: &str = "launcher"; // i18n: not shown (a key of the picture cache)

pub(super) struct LauncherPage {
    tab: Tab,
    /// All tools being arranged in its place, while that is the page up (batch 1314), and its pictures.
    arranging: Option<ToolsMap>,
    shelf: Shelf,
    ctx: egui::Context,
    repaint: Arc<Repaint>,
    painter: Software,
    px: [u32; 2],
    began: Instant,
    events: Vec<Event>,
    pointer: Option<Pos2>,
    /// The laser's trigger went down on it and is held.
    down: bool,
    next: Option<Instant>,
    last: Option<Instant>,
    /// The state it was last drawn from.
    seen: usize,
    up: bool,
    /// Its texture lacks the last picture.
    behind: bool,
    pressed: bool,
}

/// What All tools being arranged is drawn from: the menus' facts, with their pictures on the page's shelf; for what shows beside the page.
pub(super) type Arranges<'a> = &'a mut dyn FnMut(&egui::Context, &mut Shelf, &[crate::arrange_map::Key]) -> Facts;

impl LauncherPage {
    pub(super) fn new(px: [u32; 2]) -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let repaint = Repaint::of(&ctx);
        Self {
            // (A Mac's headset has Play first, and what opens outside it opens on the Mac.)
            tab: if cfg!(target_os = "macos") { Tab::of(px, Self::zoom(px)).in_headset() } else { Tab::of(px, Self::zoom(px)) },
            arranging: None,
            shelf: Shelf::default(),
            ctx,
            repaint,
            painter: Software::new(px[0], px[1]),
            px,
            began: Instant::now(),
            events: Vec::new(),
            pointer: None,
            down: false,
            next: None,
            last: None,
            seen: 0,
            up: false,
            behind: false,
            pressed: false,
        }
    }

    fn zoom(px: [u32; 2]) -> f32 {
        px[0] as f32 / layout::WIDTH as f32
    }

    pub(super) fn px(&self) -> [u32; 2] {
        self.px
    }

    /// Where the laser is on it, in the page's units (Home's points), or that it left.
    pub(super) fn point(&mut self, at: Option<Pos2>) {
        if at == self.pointer {
            return;
        }
        match at {
            Some(at) => self.events.push(Event::PointerMoved(at)),
            // Held, a drag goes on past the page's edge from where it was.
            None if self.down => return,
            None => self.events.push(Event::PointerGone),
        }
        self.pointer = at;
    }

    fn button(&mut self, pressed: bool) {
        if let Some(pos) = self.pointer.filter(|_| self.down != pressed) {
            self.down = pressed;
            self.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        }
    }

    pub(super) fn press(&mut self) {
        self.button(true);
    }

    pub(super) fn release(&mut self) {
        self.button(false);
    }

    /// The stick's scroll, by `by` of its points (up shows what is above), wherever the laser is.
    pub(super) fn scroll(&mut self, by: f32) {
        if self.pointer.is_none() {
            // What scrolls is what the pointer is over: with the laser elsewhere, one on the page's margin, where nothing is.
            let margin = pos2(3.0, self.px[1] as f32 / Self::zoom(self.px) / 2.0);
            self.pointer = Some(margin);
            self.events.push(Event::PointerMoved(margin));
        }
        let (unit, phase, source) = (egui::MouseWheelUnit::Point, egui::TouchPhase::Move, egui::MouseWheelSource::Wheel);
        self.events.push(Event::MouseWheel { unit, delta: vec2(0.0, by), phase, modifiers: Modifiers::NONE, source });
    }

    /// Whether one of its fields is typed in.
    pub(super) fn typing(&self) -> bool {
        self.up && self.ctx.text_edit_focused()
    }

    /// A key of the headset's keyboard, as the keys egui hears.
    pub(super) fn key(&mut self, key: &KeyInput) {
        let (key, modifiers) = match key {
            KeyInput::Text(text) => return self.events.push(Event::Text(text.clone())),
            KeyInput::Paste => return self.events.extend(paste().map(Event::Paste)),
            KeyInput::Copy => return self.events.push(Event::Copy),
            KeyInput::Cut => return self.events.push(Event::Cut),
            KeyInput::Backspace => (Key::Backspace, Modifiers::NONE),
            KeyInput::BackspaceWord => (Key::Backspace, if cfg!(target_os = "macos") { Modifiers::ALT } else { Modifiers::CTRL }),
            KeyInput::Delete => (Key::Delete, Modifiers::NONE),
            KeyInput::Left => (Key::ArrowLeft, Modifiers::NONE),
            KeyInput::Right => (Key::ArrowRight, Modifiers::NONE),
            KeyInput::Home => (Key::Home, Modifiers::NONE),
            KeyInput::End => (Key::End, Modifiers::NONE),
            KeyInput::SelectAll => (Key::A, Modifiers::COMMAND),
            // Done: a search searches, and the field lets go (the dashboard's own keyboard does the same).
            KeyInput::Enter => {
                self.tab.keyboard_mut().let_go();
                (Key::Enter, Modifiers::NONE)
            }
            KeyInput::Escape => return self.stop_typing(),
        };
        for pressed in [true, false] {
            self.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        }
    }

    pub(super) fn stop_typing(&mut self) {
        self.tab.keyboard_mut().let_go();
        self.next = Some(Instant::now());
    }

    /// The service's notices, as Home's toasts, while it shows.
    pub(super) fn notices(&mut self, notices: Vec<crate::controller::Notice>) {
        if self.up && !notices.is_empty() {
            self.tab.notices(&self.ctx, notices);
            self.next = Some(Instant::now());
        }
    }

    /// Whether something on it was pressed since the last call: what clicks.
    pub(super) fn take_press(&mut self) -> bool {
        std::mem::take(&mut self.pressed)
    }

    /// A turn while it shows: Home drawn again when something of it changed, at the dashboard tab's pace. Whether there is another picture, and
    /// which page of the menus' own was asked for.
    /// (`arranges`: All tools being arranged instead, which asks for All tools once it is done; from what it says it is drawn from, asked for only when it is.)
    pub(super) fn turn(&mut self, snap: &Snapshot, ctl: &Ctl, now: Instant, arranges: Option<Arranges>) -> (bool, Option<ForTheMenus>) {
        let other = arranges.is_some() != self.arranging.is_some();
        if other {
            self.arranging = arranges.is_some().then(|| ToolsMap::new(snap));
            self.shelf = Shelf::default();
        }
        let mut due = other || self.next.is_some_and(|at| at <= now) || !self.events.is_empty();
        // Shown again it is a visit: its first picture is there with the page.
        let first = !std::mem::replace(&mut self.up, true);
        let state = std::ptr::from_ref(snap) as usize;
        due |= std::mem::replace(&mut self.seen, state) != state;
        if let Some(at) = self.repaint.take() {
            self.next = Some(self.next.map_or(at, |next| next.min(at)));
            due |= at <= now;
        }
        if let Some(still) = self.tab.backdrop(snap, now) {
            due |= self.painter.set_backdrop(Some(&still.rgba));
        }
        let pace = crate::overlay::booster::panel_pace();
        let first = first || other;
        if !first && (!due || self.last.is_some_and(|last| now.saturating_duration_since(last) < pace)) {
            if due {
                self.next = Some(now);
            }
            return (false, None);
        }
        self.last = Some(now);
        orbiters_ui::anim::set_live(&self.ctx, !snap.settings.reduce_motion);
        orbiters_ui::follow(&self.ctx);
        let zoom = Self::zoom(self.px);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(self.px[0] as f32, self.px[1] as f32) / zoom)),
            time: Some(now.saturating_duration_since(self.began).as_secs_f64()),
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(zoom), focused: Some(true), ..Default::default() });
        let Self { tab, arranging, shelf, ctx, .. } = self;
        let offered = arranging.as_ref().map(ToolsMap::offered);
        let facts = arranges.zip(offered.as_ref()).map(|(facts, offered)| facts(ctx, shelf, offered));
        let mut done = false;
        let mut full = ctx.run_ui(input, |ui| match (arranging.as_mut(), facts.as_ref()) {
            (Some(map), Some(facts)) => done |= tab.dressed(snap, || map.show(ui, ctl, facts)),
            _ => tab.show(ui, snap, ctl),
        });
        // Others show beside the page now: their pictures with the next frame.
        let turned = arranging.as_ref().map(ToolsMap::offered) != offered;
        self.pressed |= orbiters_ui::widgets::take_press(&self.ctx);
        self.tab.platform(&self.ctx, &full.platform_output);
        let asked = if done { Some(ForTheMenus::AllTools) } else { self.tab.home_mut().take_for_the_menus() };
        self.painter.set_textures(&mut full.textures_delta);
        let primitives = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        self.painter.paint(&primitives, full.pixels_per_point, orbiters_ui::theme::ink_950());
        let changed = self.painter.damage().is_some();
        self.painter.free_textures(&mut full.textures_delta);
        self.behind |= changed;
        let delay = full.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        self.next = if delay < Duration::from_secs(3600) {
            Some(now + delay.max(pace))
        } else if self.tab.backdrop_coming() || self.shelf.coming() {
            Some(now + Duration::from_millis(100))
        } else {
            None
        };
        if turned {
            self.next = Some(now + pace);
        }
        (changed || first, asked)
    }

    /// Whether a change of All tools can be taken back, and that.
    pub(super) fn can_undo(&self) -> bool {
        self.arranging.as_ref().is_some_and(ToolsMap::can_undo)
    }

    pub(super) fn undo(&mut self, ctl: &Ctl) {
        if let Some(map) = self.arranging.as_mut() {
            map.undo(ctl);
            self.next = Some(Instant::now());
        }
    }

    /// The menu closed, or another page is up: what Home holds lets go, as when the dashboard's tab hides. `leads_back`: that page leads back to All tools being arranged
    /// (its Look), which is then as it was left, with what can be taken back.
    pub(super) fn hidden(&mut self, ctl: &Ctl, leads_back: bool) {
        if !leads_back {
            self.arranging = None;
            self.shelf = Shelf::default();
        }
        if !std::mem::take(&mut self.up) {
            return;
        }
        if std::mem::take(&mut self.down) {
            // Let go nowhere: nothing is pressed by it.
            self.events.clear();
        }
        self.events.push(Event::PointerGone);
        self.pointer = None;
        self.next = None;
        self.tab.hidden(ctl);
    }

    /// Its picture as the page's texture, among the page's own (they go with the interface they are of).
    pub(super) fn picture(&mut self, pictures: &mut HashMap<String, TextureHandle>, load: impl FnOnce(String, ColorImage) -> TextureHandle) -> Option<TextureId> {
        self.last?;
        let image = |painter: &Software| ColorImage::from_rgba_premultiplied([self.px[0] as usize, self.px[1] as usize], painter.pixels());
        let behind = std::mem::take(&mut self.behind);
        Some(match pictures.get_mut(PICTURE) {
            Some(texture) => {
                if behind {
                    texture.set(image(&self.painter), TextureOptions::LINEAR);
                }
                texture.id()
            }
            None => {
                let texture = load(PICTURE.to_string(), image(&self.painter));
                let id = texture.id();
                pictures.insert(PICTURE.to_string(), texture);
                id
            }
        })
    }

    /// Where the control of that name was drawn, in the page's units (`orbiters_ui::widgets::watch_controls` first).
    #[cfg(test)]
    pub(super) fn control(&self, label: &str) -> Option<Rect> {
        orbiters_ui::widgets::control(&self.ctx, label).map(|(rect, _)| rect)
    }
}

impl Panels {
    /// The first page of our own Quick Menu, unless a page is up already.
    pub fn open_launcher(&mut self, snap: &Snapshot) {
        if self.facts.sheet.is_none() {
            self.open_sheet(Sheet::Launcher, TITLE, snap);
        }
    }

    /// A turn of Home while it is the page up; nothing of it goes on once it is not.
    pub(super) fn turn_launcher(&mut self, snap: &Snapshot) {
        let arranges = self.facts.sheet == Some(Sheet::Arrange);
        let shows = self.open.is_some() && (arranges || self.facts.sheet == Some(Sheet::Launcher));
        let Some(px) = self.takeover.as_ref().map(|page| page.px).filter(|_| shows) else {
            if let Some(page) = self.launcher.as_mut() {
                page.hidden(&self.backend, self.open.is_some() && self.trail.contains(&Action::ArrangeTools));
            }
            return;
        };
        if self.launcher.as_ref().is_some_and(|page| page.px() != px) {
            if let Some(mut page) = self.launcher.take() {
                page.hidden(&self.backend, false);
            }
        }
        let mut page = self.launcher.take().unwrap_or_else(|| LauncherPage::new(px));
        let ctl = self.backend.clone();
        let mut facts = |ctx: &egui::Context, shelf: &mut Shelf, offered: &[crate::arrange_map::Key]| self.facts_to_arrange(ctx, shelf, offered);
        let (changed, asked) = page.turn(snap, &ctl, Instant::now(), arranges.then_some(&mut facts as Arranges));
        self.launcher = Some(page);
        if changed {
            self.dirty_takeover();
        }
        let action = match asked {
            // (Done: back to where it was opened from, All tools.)
            Some(ForTheMenus::AllTools) if arranges => return self.go_back(snap, &mut Pressed::default()),
            Some(ForTheMenus::AllTools) => Action::All,
            Some(ForTheMenus::VrSettings) => Action::Page(Target::Tracking),
            None => return,
        };
        crate::usage::press(&super::usage_name(&action));
        self.act(action, snap, &mut Pressed::default());
    }

    /// What was pressed on Home clicks, as every press on the menus.
    pub fn take_launcher_press(&mut self) -> bool {
        self.launcher.as_mut().is_some_and(LauncherPage::take_press)
    }

    /// The service's notices, for the page that shows them as Home does.
    pub fn launcher_notices(&mut self, notices: Vec<crate::controller::Notice>) {
        if let Some(page) = self.launcher.as_mut() {
            page.notices(notices);
        }
    }
}
