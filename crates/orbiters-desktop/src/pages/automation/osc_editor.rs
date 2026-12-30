//! The editor of one OSC route (batch 1237): the flow editor's column of blocks, From, Change it, Send to, one open at a time. Nothing
//! runs before "Turn on" or "Save"; what stands in the way (a circle, a port of VRChat's own) is said beside the button as it is
//! written, by the same rules the service runs it by ([`routes::check`]).
//!
//! Other devices are heard only after a press of its own, which first says that Windows will ask about its firewall.

use super::draw::{self, Tint, TILE};
use super::editor::{caption, caret, choices, Choice};
use super::learn::Ear;
use super::osc::{change_says, from_glyph, from_says, to_glyph, to_says};
use crate::osc_routes_view::Command;
use crate::pages::auto_accept::para;
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Id, Rect, Response, Sense, Shape, Ui, UiBuilder};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::routes::{self, midi, number, As, Change, From, Here, How, No, Place, Reach, Route, Scale, To, Wire, VRCHAT_SENDS_TO};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::icons;
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Variant};
use std::net::Ipv4Addr;

const HEAD: f32 = 64.0;
const RADIUS: f32 = 18.0;
const INSET: f32 = 14.0;
const GAP: f32 = 20.0;
const GAP_ADD: f32 = 52.0;
const LABELS: f32 = 104.0;
const LEAST: f32 = 440.0;
/// The most places one route sends to.
const PLACES: usize = 8;

/// A block of a route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Block {
    From,
    Change,
    To(usize),
}

/// A block as the column keeps it, through every move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    From,
    Change,
    To(u64),
    AddChange,
    AddTo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Avatar,
    Port,
    Device,
    Midi,
    Lights,
    Wire,
}

impl Kind {
    /// The most a value of its is, where that is known: an avatar's parameters go from 0 to 1.
    fn most(self, path: &str) -> Option<u16> {
        match self {
            Kind::Avatar => Some(1),
            Kind::Midi if path.contains("pitch") => Some(midi::PITCH_MOST),
            Kind::Midi => Some(midi::VALUE_MOST),
            Kind::Lights => Some(255),
            Kind::Port | Kind::Device | Kind::Wire => None,
        }
    }
}

/// One end of a route as it is written: where it comes from, or one of those it goes to.
struct End {
    key: u64,
    kind: Kind,
    /// Of another device: the one it goes to, the only one heard, the one called (empty: this computer).
    ip: String,
    port: String,
    path: String,
    /// Its MIDI device.
    name: String,
    how: How,
    universe: String,
    /// Beyond this computer: other devices are heard, or everybody on the network is told.
    out: bool,
    /// The connection is waited for, not made.
    waits: bool,
    slip: bool,
}

impl End {
    fn new(key: u64, kind: Kind) -> End {
        End { key, kind, ip: String::new(), port: String::new(), path: String::new(), name: String::new(), how: How::ArtNet, universe: "1".into(), out: false, waits: false, slip: false }
    }

    fn wire(key: u64, w: &Wire) -> End {
        End { ip: w.to.filter(|ip| !ip.is_loopback()).map(|ip| ip.to_string()).unwrap_or_default(), port: written(w.port), out: w.others, waits: w.to.is_none(), slip: w.slip, ..End::new(key, Kind::Wire) }
    }

    fn of(key: u64, to: &To) -> End {
        let new = |kind| End::new(key, kind);
        let end = match &to.place {
            Place::Avatar => new(Kind::Avatar),
            Place::Port { port } => End { port: written(*port), ..new(Kind::Port) },
            Place::Device { ip, port } => End { ip: ip.to_string(), port: written(*port), ..new(Kind::Device) },
            Place::Midi { name } => End { name: name.clone(), ..new(Kind::Midi) },
            Place::Lights { how, universe, to } => {
                let ip = match to { Reach::Device(ip) => ip.to_string(), _ => String::new() };
                End { how: *how, universe: universe.to_string(), out: *to != Reach::Here, ip, ..new(Kind::Lights) }
            }
            Place::Wire(w) => End::wire(key, w),
        };
        End { path: to.path.clone(), ..end }
    }

    fn source(from: &From) -> End {
        let new = |kind| End::new(0, kind);
        match from {
            From::Avatar => new(Kind::Avatar),
            From::Port { port, others, only } => End { port: written(*port), out: *others, ip: only.map(|ip| ip.to_string()).unwrap_or_default(), ..new(Kind::Port) },
            From::Midi { name } => End { name: name.clone(), ..new(Kind::Midi) },
            From::Lights { how, universe, others } => End { how: *how, universe: universe.to_string(), out: *others, ..new(Kind::Lights) },
            From::Wire(w) => End::wire(0, w),
        }
    }

    /// (One the protocol has not stands for one that cannot be read: what it has is said.)
    fn universe(&self) -> u16 {
        self.universe.trim().parse().unwrap_or(u16::MAX)
    }

    fn connection(&self) -> Wire {
        let to = if self.waits { None } else if self.ip.trim().is_empty() { Some(Ipv4Addr::LOCALHOST) } else { Some(read_ip(&self.ip).unwrap_or(Ipv4Addr::UNSPECIFIED)) }; // network: not a socket (what cannot be read, refused before it is kept)
        Wire { to, port: read_port(&self.port), slip: self.slip, others: self.waits && self.out }
    }

    fn place(&self) -> Place {
        let port = read_port(&self.port);
        match self.kind {
            Kind::Avatar => Place::Avatar,
            Kind::Port => Place::Port { port },
            Kind::Device => Place::Device { ip: read_ip(&self.ip).unwrap_or(Ipv4Addr::UNSPECIFIED), port }, // network: not a socket (as above)
            Kind::Midi => Place::Midi { name: self.name.clone() },
            Kind::Lights => Place::Lights { how: self.how, universe: self.universe(), to: if !self.out { Reach::Here } else { read_ip(&self.ip).map_or(Reach::All, Reach::Device) } },
            Kind::Wire => Place::Wire(self.connection()),
        }
    }

    fn from(&self) -> From {
        match self.kind {
            Kind::Avatar => From::Avatar,
            Kind::Port | Kind::Device => From::Port { port: read_port(&self.port), others: self.out, only: read_ip(&self.ip).filter(|_| self.out) },
            Kind::Midi => From::Midi { name: self.name.clone() },
            Kind::Lights => From::Lights { how: self.how, universe: self.universe(), others: self.out },
            Kind::Wire => From::Wire(self.connection()),
        }
    }

    /// An address of a device that is asked for, or written, and is none.
    fn unread(&self, from: bool) -> bool {
        let asked = match self.kind {
            Kind::Device => return read_ip(&self.ip).is_none(),
            Kind::Port => from && self.out,
            Kind::Lights => !from && self.out,
            Kind::Wire => !self.waits,
            Kind::Avatar | Kind::Midi => false,
        };
        asked && !self.ip.trim().is_empty() && read_ip(&self.ip).is_none()
    }
}

fn written(port: u16) -> String {
    if port == 0 { String::new() } else { port.to_string() }
}

fn read_port(text: &str) -> u16 {
    text.trim().parse().unwrap_or(0)
}

fn read_ip(text: &str) -> Option<Ipv4Addr> {
    text.trim().parse().ok()
}

/// A number as a person writes one: "0.5", "0,5".
fn read(text: &str) -> Option<f32> {
    text.trim().replace(',', ".").parse::<f32>().ok().filter(|n| n.is_finite())
}

pub struct Editor {
    serial: u64,
    origin: Rect,
    /// What is not written in a field; the rest is read from the fields ([`Editor::route`]).
    base: Route,
    from: End,
    /// The two numbers it goes from and the two it becomes, then the bounds.
    scale: [String; 4],
    bounds: [String; 2],
    changes: bool,
    goes: Vec<End>,
    /// The range the two ends asked for by themselves, until the person writes another.
    fitted: Option<[String; 4]>,
    ear: Ear,
    /// When the MIDI devices were last asked for.
    devices: Option<f64>,
    keys: u64,
    open: Option<Key>,
    /// To open once it has slid out.
    soon: Option<(Key, f64)>,
    /// Reaching beyond this computer was pressed there, and asks before it is on.
    asks: Option<Key>,
    /// This computer's addresses on its networks, for who sends to it.
    mine: Option<Vec<Ipv4Addr>>,
    sent: Option<u64>,
    by_key: bool,
}

/// What a press asks for, done once the column is drawn.
enum Do {
    Open(Key),
    Close,
    AddChange,
    AddTo,
    Remove(Key),
}

impl Editor {
    pub fn new(serial: u64, origin: Rect, route: Route, block: Option<Block>) -> Editor {
        let c = route.change;
        let written = |n: Option<f32>| n.map(number).unwrap_or_default();
        let scale = [c.scale.map(|s| s.from[0]), c.scale.map(|s| s.from[1]), c.scale.map(|s| s.to[0]), c.scale.map(|s| s.to[1])].map(written);
        let goes: Vec<End> = route.to.iter().enumerate().map(|(n, t)| End::of(n as u64, t)).collect();
        let open = match block {
            Some(Block::From) => Some(Key::From),
            Some(Block::Change) => Some(Key::Change),
            Some(Block::To(n)) => goes.get(n).map(|g| Key::To(g.key)),
            // A new one begins with where it comes from.
            None => (route.id == 0).then_some(Key::From),
        };
        let from = End::source(&route.from);
        // One made from a card may be asked for something else: its range follows.
        let fitted = (route.id == 0 && c.scale.is_some()).then(|| scale.clone());
        Editor { serial, origin, from, scale, fitted, ear: Ear::default(), devices: None, bounds: [c.least, c.most].map(written), changes: !c.none(), keys: goes.len() as u64, goes, open, base: route, soon: None, asks: None, mine: None, sent: None, by_key: false }
    }

    /// A block opened (screenshots, tests).
    pub fn stage(&mut self, block: Block, asks: bool) {
        self.changes |= block == Block::Change;
        self.open = Some(match block {
            Block::From => Key::From,
            Block::Change => Key::Change,
            Block::To(n) => Key::To(self.goes[n].key),
        });
        self.asks = self.open.filter(|_| asks);
    }

    /// The addresses this computer has, read from nowhere (screenshots, tests).
    pub fn stage_mine(&mut self, mine: Vec<Ipv4Addr>) {
        self.mine = Some(mine);
    }

    /// The press that kept it, once.
    pub fn sent(&mut self) -> Option<u64> {
        self.sent.take()
    }

    fn id(&self) -> Id {
        Id::unique(("route-editor", self.serial))
    }

    /// The route as it is written now, and what in it cannot be read.
    pub fn route(&self) -> (Route, Option<&'static str>) {
        let mut wrong = None;
        let mut r = self.base.clone();
        r.from = self.from.from();
        if self.from.unread(true) || self.goes.iter().any(|g| g.unread(false)) {
            wrong = Some(tr("A device’s address looks like 192.168.1.20"));
        }
        // Not yet answered: saved now, it would keep to this computer while the switch looks on.
        if let Some(key) = self.asks {
            let out = match key { Key::To(k) => self.goes.iter().any(|g| g.key == k && g.out), _ => self.from.out };
            if !out {
                wrong = wrong.or(Some(if matches!(key, Key::To(k) if self.goes.iter().any(|g| g.key == k && g.kind == Kind::Lights)) { tr("Choose whether your network is told") } else { tr("Choose whether other devices are heard") }));
            }
        }
        let numbers = |texts: &[String]| -> Vec<Option<f32>> { texts.iter().map(|t| read(t)).collect() };
        let unread = |texts: &[String], read: &[Option<f32>]| texts.iter().zip(read).any(|(t, n)| n.is_none() && !t.trim().is_empty());
        let (scale, bounds) = (numbers(&self.scale), numbers(&self.bounds));
        if self.changes {
            r.change.scale = match scale[..] {
                [Some(a), Some(b), Some(c), Some(d)] => Some(Scale { from: [a, b], to: [c, d] }),
                _ => None,
            };
            (r.change.least, r.change.most) = (bounds[0], bounds[1]);
            if unread(&self.scale, &scale) || unread(&self.bounds, &bounds) {
                wrong = wrong.or(Some(tr("One of the numbers cannot be read")));
            } else if r.change.scale.is_none() && scale.iter().any(Option::is_some) {
                wrong = wrong.or(Some(tr("Write the four numbers, or none")));
            } else if r.change.scale.is_some_and(|s| s.from[0] == s.from[1]) {
                wrong = wrong.or(Some(tr("The first two numbers cannot be the same")));
            }
        } else {
            r.change = Change::default();
        }
        r.to = self.goes.iter().map(|g| To { place: g.place(), path: g.path.trim().to_string() }).collect();
        (r, wrong)
    }

    /// Why it cannot run, among the others there are.
    fn stops(&self, cx: &Cx, r: &Route) -> Option<No> {
        let st = &cx.snap.osc_routes;
        let mut all: Vec<Route> = st.routes.iter().map(|s| s.route.clone()).filter(|o| o.id != r.id || r.id == 0).collect();
        let first: Vec<u64> = all.iter().filter(|o| o.on).map(|o| o.id).collect();
        all.push(Route { on: true, ..r.clone() });
        let osc = &cx.snap.osc;
        let here = Here { vrchat: cx.snap.settings.osc.vrchat_port, own: osc.port.filter(|_| osc.listening), mine: self.mine.clone().unwrap_or_default() };
        routes::check(&all, &here, &first).pop().and_then(Result::err)
    }

    /// Draws it. False once it is closed.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let ctx = ui.ctx().clone();
        let id = self.id();
        let now = anim::time(&ctx);
        if self.open.is_some() && self.base.id != 0 && !popup::any_open(&ctx) && !dialog::is_closing(&ctx, id) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.open = None;
        }
        if let Some((key, at)) = self.soon {
            if now >= at || !anim::is_live(&ctx) {
                (self.open, self.soon) = (Some(key), None);
            } else {
                crate::pages::frame_in(&ctx, at - now);
            }
        }
        if self.mine.is_none() {
            self.mine = Some(orbiters_core::osc::lan_addresses().into_iter().map(|(_, ip)| ip).collect());
        }
        let (route, wrong) = self.route();
        let title = route.title();
        let mut acts: Vec<Do> = Vec::new();
        let mut done = false;
        let response = Dialog::new(id, self.origin, &title).width(840.0).least(LEAST).footer(true).show(&ctx, |ui, part| match part {
            Part::Body => self.column(ui, cx, &route, &mut acts),
            Part::Footer => done |= self.footer(ui, cx, &route, wrong),
        });
        for d in acts {
            match d {
                Do::Open(key) => (self.open, self.soon, self.asks) = (Some(key), None, None),
                Do::Close => (self.open, self.asks) = (None, None),
                Do::AddChange => {
                    self.changes = true;
                    (self.open, self.soon) = (None, Some((Key::Change, now + 0.12)));
                }
                Do::AddTo => {
                    self.goes.push(End::new(self.keys, Kind::Port));
                    (self.open, self.soon) = (None, Some((Key::To(self.keys), now + 0.12)));
                    self.keys += 1;
                }
                Do::Remove(Key::Change) => {
                    // Taken away by the person: it does not come back by itself.
                    (self.changes, self.fitted) = (false, Some(Default::default()));
                    (self.scale, self.bounds, self.base.change) = (Default::default(), Default::default(), Change::default());
                    self.open = self.open.filter(|k| *k != Key::Change);
                }
                Do::Remove(key) => {
                    self.goes.retain(|g| key != Key::To(g.key));
                    self.open = self.open.filter(|k| *k != key);
                }
            }
        }
        if done {
            dialog::close(&ctx, id);
        }
        !response.closed
    }

    fn slots(&self) -> Vec<Key> {
        let mut out = vec![Key::From, if self.changes { Key::Change } else { Key::AddChange }];
        out.extend(self.goes.iter().map(|g| Key::To(g.key)));
        if self.goes.len() < PLACES {
            out.push(Key::AddTo);
        }
        out
    }

    fn column(&mut self, ui: &mut Ui, cx: &Cx, route: &Route, acts: &mut Vec<Do>) {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let ctx = ui.ctx().clone();
        let area = ui.available_rect_before_wrap();
        let (left, width) = (area.left(), area.width());
        let labels = if width >= 560.0 { LABELS } else { 0.0 };
        let mut y = area.top();
        let line = ui.painter().add(Shape::Noop);
        let mut joined: Vec<egui::Rangef> = Vec::new();
        let mut last: Option<(f32, bool)> = None;
        for (n, key) in self.slots().into_iter().enumerate() {
            let id = self.id().with(("block", key));
            let first = n == 0;
            let grow = if first { 1.0 } else { anim::spring_from(&ctx, id.with("room"), [0.0], [1.0], Spring::EXPAND)[0].clamp(0.0, 1.0) };
            let come = if first { 1.0 } else { anim::spring_from(&ctx, id.with("in"), [0.0], [1.0], Spring::BOUNCY)[0] };
            let add = matches!(key, Key::AddChange | Key::AddTo);
            if let Some((_, was_add)) = last {
                y += grow * if add || was_add { (GAP_ADD - 28.0) * 0.5 } else { GAP };
            }
            let top = y - 40.0 * (1.0 - come);
            let at = Rect::from_min_size(pos2(left + labels, top), vec2(width - labels, HEAD));
            let mut bu = ui.new_child(UiBuilder::new().max_rect(at).id_salt(id));
            bu.multiply_opacity((come * 1.4 - 0.2).clamp(0.0, 1.0));
            let h = if add {
                self.add_row(&mut bu, at, key, acts);
                28.0
            } else {
                if labels > 0.0 {
                    let label = match key {
                        Key::From => tr_ctx("osc route", "From"),
                        Key::Change => tr("Change it"),
                        Key::To(k) if self.goes.first().is_some_and(|g| g.key == k) => tr_ctx("osc route", "Send to"),
                        _ => tr("And to"),
                    };
                    widgets::text_truncated(bu.painter(), pos2(left, top + HEAD * 0.5), Align2::LEFT_CENTER, &Txt::new(label, 13.0).weight(weight::MEDIUM).color(theme::fg_3()), labels - 12.0);
                }
                self.block(&mut bu, cx, at, key, first, route, acts)
            };
            if let Some((bottom, _)) = last {
                joined.push(egui::Rangef::new(bottom.min(top), top));
            }
            last = Some((top + h, add));
            y += grow * h;
        }
        let x = left + labels + INSET + TILE * 0.5;
        let lines = joined.iter().filter(|r| r.span() > 0.5).map(|r| Shape::rect_filled(Rect::from_min_max(pos2(x - 1.0, r.min), pos2(x + 1.0, r.max)), 0.0, theme::white(0.14))).collect();
        ui.painter().set(line, Shape::Vec(lines));
        ui.allocate_rect(Rect::from_min_max(area.min, pos2(area.right(), y)), Sense::hover());

        // What the person calls it.
        ui.add_space(18.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
        let mut x = left + labels;
        let words = Txt::new(tr("Name"), 13.0).weight(weight::MEDIUM).color(theme::fg_3());
        if labels > 0.0 {
            widgets::text_truncated(ui.painter(), pos2(left, r.center().y), Align2::LEFT_CENTER, &words, labels - 12.0);
        } else {
            x += widgets::text(ui.painter(), pos2(left, r.center().y), Align2::LEFT_CENTER, &words).width() + 12.0;
        }
        let w = (r.right() - x).min(360.0);
        let hint = Route { name: String::new(), ..route.clone() }.title();
        let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(x, r.top()), vec2(w, 36.0))));
        widgets::text_field(&mut fu, "route-name", &mut self.base.name, &hint, w, false);

        // One that takes what the avatar says never turns itself off.
        if route.from == From::Avatar {
            return;
        }
        ui.add_space(14.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        let r = r.with_min_x(left + labels);
        let switch = Rect::from_min_size(pos2(r.right() - 48.0, r.center().y - 14.0), vec2(48.0, 28.0));
        let mut su = ui.new_child(UiBuilder::new().max_rect(switch));
        widgets::note_control(ui.ctx(), "route-stops", switch, true); // i18n: not shown (a name for the tests)
        let mut stops = !self.base.stays_on;
        if widgets::toggle(&mut su, "route-stops", &mut stops) {
            self.base.stays_on = !stops;
        }
        let title = Txt::new(tr("Stops if it goes in a circle"), 13.5).weight(weight::MEDIUM);
        let sub = Txt::new(tr("When another program sends its messages straight back"), 12.5).color(theme::fg_3());
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y - 9.0), Align2::LEFT_CENTER, &title, r.width() - 64.0);
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y + 10.0), Align2::LEFT_CENTER, &sub, r.width() - 64.0);
    }

    fn press(&mut self, resp: &Response) -> bool {
        let pressed = widgets::activated(resp);
        if pressed {
            self.by_key = resp.clicked() && !resp.clicked_by(egui::PointerButton::Primary);
        }
        pressed
    }

    fn add_row(&mut self, ui: &mut Ui, at: Rect, key: Key, acts: &mut Vec<Do>) {
        let label = if key == Key::AddChange { tr("Change it…") } else { tr("And to…") };
        let c = pos2(at.left() + INSET + TILE * 0.5, at.top() + 14.0);
        let txt = Txt::new(label, 13.0);
        let w = widgets::text_size(ui, &txt).x;
        let hit = Rect::from_min_max(pos2(c.x - 14.0, at.top()), pos2(c.x + 26.0 + w + 10.0, at.top() + 28.0));
        let resp = ui.interact(hit, ui.scope_id().with(("route-add", key)), Sense::click());
        widgets::note_control(ui.ctx(), label, hit, true);
        let hover = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
        let p = ui.painter();
        p.circle_filled(c, 14.0, theme::mix(theme::ink_750(), theme::ink_600(), hover));
        widgets::icon(p, c, icons::PLUS, 13.0, theme::mix(theme::fg_2(), theme::fg(), hover));
        widgets::text(p, pos2(c.x + 26.0, c.y), Align2::LEFT_CENTER, &txt.color(theme::mix(theme::fg_3(), theme::fg(), hover)));
        if self.press(&resp) {
            acts.push(if key == Key::AddChange { Do::AddChange } else { Do::AddTo });
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    /// One block, its height.
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, ui: &mut Ui, cx: &Cx, at: Rect, key: Key, first: bool, route: &Route, acts: &mut Vec<Do>) -> f32 {
        let ctx = ui.ctx().clone();
        let id = self.id().with(("block", key));
        let open = self.open == Some(key);
        // A window that opens with a block open has it open from its first frame: the window itself is what grows.
        let from = if open && !ctx.data(|d| d.get_temp::<bool>(self.id().with("seen")).unwrap_or(false)) { 1.0 } else { 0.0 };
        ctx.data_mut(|d| d.insert_temp(self.id().with("seen"), true));
        let t = anim::spring_from(&ctx, id.with("open"), [from], [if open { 1.0 } else { 0.0 }], Spring::EXPAND)[0].max(0.0);
        let ground = ui.painter().add(Shape::Noop);

        let (glyph, says, tint) = match key {
            Key::Change => (icons::SLIDERS_HORIZONTAL, change_says(route), Tint::Plain),
            Key::To(k) => {
                let n = self.goes.iter().position(|g| g.key == k).unwrap_or(0);
                let to = &route.to[n];
                let mut says = to_says(&to.place, &to.path);
                if matches!(to.place, Place::Port { port: 0 } | Place::Device { port: 0, .. } | Place::Wire(Wire { port: 0, .. })) {
                    says.0 = tr("Choose a port").into();
                }
                (to_glyph(&to.place), says, Tint::Accent)
            }
            _ => {
                let mut says = from_says(route);
                if matches!(route.from, From::Port { port: 0, .. } | From::Wire(Wire { port: 0, .. })) {
                    says.0 = tr("Choose a port").into();
                }
                (from_glyph(&route.from), says, Tint::Accent)
            }
        };
        let head = Rect::from_min_size(at.min, vec2(at.width(), HEAD));
        let resp = ui.interact(head, ui.scope_id().with("line"), Sense::click());
        widgets::note_control(&ctx, &says.0, head, true);
        let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
        if hover > 0.01 && !open {
            widgets::frame(ui.painter(), head, RADIUS, theme::white(0.03 * hover));
        }
        if self.press(&resp) {
            acts.push(if open { Do::Close } else { Do::Open(key) });
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let goes = key == Key::Change || (matches!(key, Key::To(_)) && self.goes.len() > 1);
        let mut right = head.right() - INSET;
        if goes {
            let r = Rect::from_center_size(pos2(right - 16.0, head.center().y), vec2(32.0, 32.0));
            if popup::menu_button(ui, ("route-block", key), r, icons::DOTS_THREE, tr("More"), &[Item::new(tr("Remove")).icon(icons::TRASH).danger()]).is_some() {
                acts.push(Do::Remove(key));
            }
            right = r.left() - 8.0;
        }
        caret(ui.painter(), pos2(right - 10.0, head.center().y), t);
        draw::block(ui.painter(), Rect::from_min_max(head.min, pos2(right - 24.0, head.bottom())), glyph, &says.0, &says.1, tint);

        let mut inner = 0.0;
        if t > 0.01 {
            let known = ctx.data(|d| d.get_temp::<f32>(id.with("panel-h"))).unwrap_or(if t > 0.98 { 4_000.0 } else { 0.0 });
            let body = Rect::from_min_size(pos2(at.left() + INSET, head.bottom()), vec2(at.width() - INSET * 2.0, 4_000.0));
            let mut pu = ui.new_child(UiBuilder::new().max_rect(body.translate(vec2(0.0, 10.0 * (1.0 - t.min(1.0))))).id_salt("panel"));
            pu.set_clip_rect(Rect::from_min_max(at.left_top(), pos2(at.right(), head.bottom() + known * t)).intersect(ui.clip_rect()));
            pu.multiply_opacity(((t - 0.3) / 0.6).clamp(0.0, 1.0));
            pu.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if !open {
                pu.disable();
            }
            match key {
                Key::Change => self.change(&mut pu),
                Key::To(k) => self.to(&mut pu, cx, k),
                _ => self.source(&mut pu, cx),
            }
            let measured = pu.min_rect().height() + INSET;
            inner = anim::spring(&ctx, id.with("panel-spring"), [measured], Spring::SNAPPY)[0];
            ctx.data_mut(|d| d.insert_temp(id.with("panel-h"), inner));
        }
        let h = HEAD + inner * t;
        let r = Rect::from_min_size(at.min, vec2(at.width(), h));
        orbiters_ui::widgets::frame_at(ui.painter(), ground, r, RADIUS + 4.0 * t.min(1.0), theme::ink_800());
        if open && t < 0.98 && !first {
            ui.scroll_to_rect(Rect::from_min_size(at.min, vec2(at.width(), HEAD + inner)), None);
        }
        h
    }

    fn source(&mut self, ui: &mut Ui, cx: &Cx) {
        let kinds = kinds(&[Kind::Avatar, Kind::Port, Kind::Midi, Kind::Lights, Kind::Wire], self.from.kind);
        let all: Vec<Choice> = kinds.iter().map(|k| kind_choice(*k)).collect();
        if let Some(i) = choices(ui, &all.iter().collect::<Vec<_>>(), 3, kinds.iter().position(|k| *k == self.from.kind), &mut self.by_key) {
            if kinds[i] != self.from.kind {
                self.from = End::new(0, kinds[i]);
                self.asks = None;
                self.base.only.clear();
                self.fit();
            }
        }
        ui.add_space(14.0);
        match self.from.kind {
            Kind::Avatar => self.which(ui, tr("Everything, or FaceTracking/*")),
            Kind::Port | Kind::Device => {
                caption(ui, tr("The port it sends to"));
                let note = orbiters_i18n::tr!("Write it in that program too. VRChat itself sends to {port}.", port = VRCHAT_SENDS_TO);
                beside(ui, 120.0, &note, |ui| {
                    let field = digits(ui, "route-port", &mut self.from.port, "9002");
                    widgets::note_control(ui.ctx(), "route-port", field.rect, true); // i18n: not shown (a name for the tests)
                    field
                });
                ui.add_space(14.0);
                self.which(ui, tr("Everything, or /face/*"));
                ui.add_space(14.0);
                self.beyond(ui, Key::From);
            }
            Kind::Midi => {
                let chosen = (!self.from.name.is_empty()).then(|| match midi::What::of(&format!("/midi/{}", self.base.only.trim())) { // i18n: not shown (an OSC address)
                    Some((_, what)) => format!("{} · {}", what.says(), self.from.name),
                    None => self.from.name.clone(),
                });
                if let Some((device, moved)) = self.ear.show(ui, cx, chosen.as_deref()) {
                    self.from.name = device;
                    self.base.only = moved.what.address(moved.channel).trim_start_matches("/midi/").to_string(); // i18n: not shown (an OSC address)
                    self.fit();
                }
                ui.add_space(14.0);
                self.devices(ui, cx, Key::From);
                caption(ui, tr("Which pad, key or knob"));
                let field = beside(ui, 260.0, tr("Empty: everything it says"), |ui| widgets::text_field(ui, "route-only", &mut self.base.only, "1/control/7", ui.available_width(), true)); // i18n: not shown in words (an address)
                if field.changed() {
                    self.fit();
                }
            }
            Kind::Lights => {
                universe(ui, "from", &mut self.from);
                ui.add_space(14.0);
                caption(ui, tr("Which channel"));
                beside(ui, 120.0, tr("1 to 512. Empty: all of them"), |ui| widgets::text_field(ui, "route-only", &mut self.base.only, "1", ui.available_width(), true));
                ui.add_space(14.0);
                self.beyond(ui, Key::From);
                if !self.from.out && self.asks != Some(Key::From) {
                    ui.add_space(8.0);
                    para(ui, tr("The lighting program has to send to 127.0.0.1, this computer: most send to the network unless told."), 12.5, theme::fg_3());
                }
            }
            Kind::Wire => {
                self.wire(ui, Key::From);
                ui.add_space(14.0);
                self.which(ui, tr("Everything, or /face/*"));
            }
        }
    }

    fn end(&mut self, key: Key) -> &mut End {
        match key {
            Key::To(k) => match self.goes.iter().position(|g| g.key == k) {
                Some(n) => &mut self.goes[n],
                None => &mut self.from,
            },
            _ => &mut self.from,
        }
    }

    /// The range that fits both ends, where the person has written none: a knob's 0 to 127 is an avatar's 0 to 1, a light's 0 to 255.
    fn fit(&mut self) {
        let empty = <[String; 4]>::default();
        if self.scale != *self.fitted.as_ref().unwrap_or(&empty) || (self.fitted.as_ref() == Some(&empty)) {
            return;
        }
        let from = self.from.kind.most(&self.base.only);
        let to = self.goes.first().map(|g| g.kind.most(&g.path));
        // A program whose range nobody knows most often counts from 0 to 1.
        let (from, to) = (from.unwrap_or(1), to.flatten().unwrap_or(1));
        if from != to {
            self.scale = ["0".into(), from.to_string(), "0".into(), to.to_string()];
            (self.fitted, self.changes) = (Some(self.scale.clone()), true);
        } else if self.fitted.take().is_some() {
            self.scale = empty;
            self.base.change.scale = None;
            self.changes = !self.base.change.none() || self.bounds.iter().any(|b| !b.trim().is_empty());
        }
    }

    /// The MIDI devices there are, one chosen by a press.
    fn devices(&mut self, ui: &mut Ui, cx: &Cx, key: Key) {
        let now = anim::time(ui.ctx());
        if self.devices.is_none_or(|at| now < at || now - at >= 2.0) {
            self.devices = Some(now);
            cx.ctl.osc_routes(Command::Devices);
        }
        crate::pages::frame_in(ui.ctx(), 2.0);
        let known = cx.snap.osc_routes.devices.as_ref();
        let mut names: Vec<String> = known.map(|d| if key == Key::From { d.ins.clone() } else { d.outs.clone() }).unwrap_or_default();
        let chosen = self.end(key).name.clone();
        let there = names.contains(&chosen);
        if !chosen.is_empty() && !there {
            names.insert(0, chosen.clone());
        }
        if names.is_empty() {
            // (What it comes from is said to be missing by the box above.)
            if key != Key::From && known.is_some() {
                caption(ui, tr("The device"));
                para(ui, tr("No MIDI device that can be sent to is connected."), 12.5, theme::fg_2());
                ui.add_space(14.0);
            }
            return;
        }
        caption(ui, tr("The device"));
        let labels: Vec<String> = names.iter().map(|n| if *n == chosen && !there && known.is_some() { orbiters_i18n::tr!("{device}, not connected", device = n) } else { n.clone() }).collect();
        let chips = labels.iter().zip(&names).map(|(l, n)| widgets::Chip::new(l).selected(*n == chosen).id_salt(("route-midi", n.as_str()))).collect();
        if let Some(i) = super::editor::chips_row(ui, chips) {
            self.end(key).name = names.swap_remove(i);
        }
        ui.add_space(14.0);
    }

    /// A connection: who makes it, where to, and how it speaks.
    fn wire(&mut self, ui: &mut Ui, key: Key) {
        let salt = |what| ("route-wire", what, key);
        let e = self.end(key);
        caption(ui, tr("Who connects"));
        if widgets::segmented(ui, salt("waits"), &mut e.waits, &[SegOption::new(false, tr("N4N0, to the program")), SegOption::new(true, tr("The program, to N4N0"))], false) {
            (e.out, e.ip) = (false, String::new());
        }
        ui.add_space(14.0);
        let e = self.end(key);
        if e.waits {
            caption(ui, tr("The port it connects to"));
            beside(ui, 120.0, tr("Write it in that program too"), |ui| digits(ui, salt("port"), &mut e.port, "3032"));
        } else {
            caption(ui, tr("The port it listens on"));
            beside(ui, 120.0, tr("That program’s own settings say it"), |ui| digits(ui, salt("port"), &mut e.port, "3032"));
            ui.add_space(14.0);
            caption(ui, tr("Its address on your network"));
            beside(ui, 200.0, tr("Empty: it is on this computer"), |ui| widgets::text_field(ui, salt("ip"), &mut e.ip, "192.168.1.20", ui.available_width(), true)); // i18n: not shown in words (an address)
        }
        if key != Key::From {
            ui.add_space(14.0);
            caption(ui, tr("Which OSC it speaks"));
            widgets::segmented(ui, salt("slip"), &mut e.slip, &[SegOption::new(false, "OSC 1.0"), SegOption::new(true, "OSC 1.1")], false); // i18n: not translated (names)
        }
        if e.waits {
            ui.add_space(14.0);
            self.beyond(ui, key);
        }
    }

    fn which(&mut self, ui: &mut Ui, hint: &str) {
        caption(ui, tr("Only the messages of this name"));
        beside(ui, 260.0, tr("* stands for anything"), |ui| {
            widgets::text_field(ui, "route-only", &mut self.base.only, hint, ui.available_width(), true)
        });
    }

    /// Whether other devices are heard, or told: off until a press that says what Windows will ask.
    fn beyond(&mut self, ui: &mut Ui, key: Key) {
        let width = ui.available_width();
        let (asks, mine) = (self.asks == Some(key), self.mine.as_ref().and_then(|m| m.first().copied()));
        let e = self.end(key);
        let tells = key != Key::From && e.kind == Kind::Lights;
        let mut on = e.out || asks;
        let (r, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        let mut su = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.right() - 48.0, r.center().y - 14.0), vec2(48.0, 28.0))));
        let turned = widgets::toggle(&mut su, ("route-others", key), &mut on);
        if turned && !on {
            (e.out, e.ip) = (false, String::new());
        }
        let out = e.out;
        let (title, sub) = if tells {
            (tr("Over the network too"), tr("Lamps and other computers on your network are told"))
        } else {
            (tr("From other devices too"), tr("A tablet, a phone or another computer on your network"))
        };
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(title, 13.5).weight(weight::MEDIUM), width - 64.0);
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), width - 64.0);
        let mut answer = turned.then_some(on);
        if asks && !out {
            ui.add_space(8.0);
            let says = match (tells, cfg!(target_os = "macos")) {
                (false, true) => tr("Your Mac may ask whether N4N0 can be reached from your network. Allow it only on a network you trust: anything on it can then send to this port."),
                (false, false) => tr("When this route runs, Windows asks whether N4N0 can go through its firewall. Allow it only on a network you trust: anything on it can then send to this port."),
                (true, true) => tr("Your Mac may ask whether N4N0 can reach your network. Every lamp and program there that listens to this universe then follows it."),
                (true, false) => tr("When this route runs, Windows may ask whether N4N0 can go through its firewall. Every lamp and program on your network that listens to this universe then follows it."),
            };
            para(ui, says, 12.5, theme::fg_2());
            ui.add_space(10.0);
            let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
            let yes = Button::new(if tells { tr("Tell the network") } else { tr("Hear other devices") }).variant(Variant::Primary).id_salt("route-others-yes");
            let w = yes.desired_width(ui);
            if widgets::activated_fresh(&yes.show_at(ui, Rect::from_min_size(r.min, vec2(w, 36.0)))) {
                answer = Some(false);
                self.end(key).out = true;
            }
            let no = Button::new(tr("Cancel")).variant(Variant::Secondary).id_salt("route-others-no");
            let w2 = no.desired_width(ui);
            if widgets::activated_fresh(&no.show_at(ui, Rect::from_min_size(pos2(r.left() + w + 8.0, r.top()), vec2(w2, 36.0)))) {
                answer = Some(false);
            }
            // The answer is in sight once it is asked, whatever is above it.
            let now = anim::time(ui.ctx());
            let since = ui.data_mut(|d| *d.get_temp_mut_or(self.id().with(("asks", key)), now));
            if now - since < 0.7 {
                ui.scroll_to_rect(r.expand(INSET), None);
                ui.ctx().request_repaint();
            }
        }
        if let Some(asks) = answer {
            ui.data_mut(|d| d.remove_temp::<f64>(self.id().with(("asks", key))));
            self.asks = asks.then_some(key);
        }
        let e = self.end(key);
        if !e.out {
            return;
        }
        ui.add_space(8.0);
        if tells {
            caption(ui, tr("Only to the device at this address"));
            beside(ui, 200.0, tr("Empty: to everyone on it"), |ui| widgets::text_field(ui, ("route-only-to", key), &mut e.ip, "192.168.1.20", ui.available_width(), true)); // i18n: not shown in words (an address)
            return;
        }
        if let Some(ip) = mine {
            para(ui, &orbiters_i18n::tr!("On the other device, send to {address}.", address = ip), 12.5, theme::fg_2());
            ui.add_space(10.0);
        }
        if e.kind == Kind::Port {
            caption(ui, tr("Only from the device at this address"));
            beside(ui, 200.0, tr("Empty: from any of them"), |ui| widgets::text_field(ui, "route-only-from", &mut e.ip, "192.168.1.20", ui.available_width(), true)); // i18n: not shown in words (an address)
        }
    }

    fn change(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        caption(ui, tr("Turn one range into another"));
        // "0 to 1 becomes 0 to 255", its numbers in fields.
        let (to, becomes) = (tr_ctx("osc range", "to"), tr_ctx("osc range", "becomes"));
        let sizes: Vec<f32> = [to, becomes, to].iter().map(|w| widgets::text_size(ui, &Txt::new(*w, 13.0)).x + 24.0).collect();
        let field = ((width - sizes.iter().sum::<f32>()) / 4.0).clamp(54.0, 90.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
        let mut x = r.left();
        for (n, hint) in ["0", "1", "0", "255"].into_iter().enumerate() {
            let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(x, r.top()), vec2(field, 36.0))));
            widgets::text_field(&mut fu, ("route-scale", n), &mut self.scale[n], hint, field, false);
            x += field;
            if let Some(w) = sizes.get(n) {
                widgets::text(ui.painter(), pos2(x + w * 0.5, r.center().y), Align2::CENTER_CENTER, &Txt::new([to, becomes, to][n], 13.0).color(theme::fg_2()));
                x += w;
            }
        }
        ui.add_space(14.0);
        caption(ui, tr("Never under, never over"));
        let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
        for (n, hint) in [tr_ctx("osc range", "Least"), tr_ctx("osc range", "Most")].into_iter().enumerate() {
            let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.left() + n as f32 * 118.0, r.top()), vec2(110.0, 36.0))));
            widgets::text_field(&mut fu, ("route-bound", n), &mut self.bounds[n], hint, 110.0, false);
        }
        ui.add_space(14.0);
        caption(ui, tr("Send it as"));
        let kinds = [(As::Same, tr("It comes")), (As::Decimal, tr("Decimal")), (As::Whole, tr("Whole number")), (As::OnOff, tr("On or off"))];
        let chips = kinds.iter().map(|(k, name)| widgets::Chip::new(name).selected(self.base.change.send_as == *k).id_salt(("route-as", *k))).collect();
        if let Some(i) = super::editor::chips_row(ui, chips) {
            self.base.change.send_as = kinds[i].0;
        }
        ui.add_space(14.0);
        caption(ui, tr("How often"));
        widgets::segmented(ui, "route-changed", &mut self.base.change.changed, &[SegOption::new(false, tr("Every message")), SegOption::new(true, tr("Only when it changes"))], false);
    }

    fn to(&mut self, ui: &mut Ui, cx: &Cx, k: u64) {
        let key = Key::To(k);
        let Some(g) = self.goes.iter().find(|g| g.key == k) else { return };
        let (first, kinds) = (self.goes[0].key == k, kinds(&[Kind::Avatar, Kind::Port, Kind::Device, Kind::Midi, Kind::Lights, Kind::Wire], g.kind));
        let all: Vec<Choice> = kinds.iter().map(|k| kind_choice(*k)).collect();
        let at = kinds.iter().position(|k| *k == g.kind);
        if let Some(i) = choices(ui, &all.iter().collect::<Vec<_>>(), 3, at, &mut self.by_key) {
            let e = self.end(key);
            if kinds[i] != e.kind {
                // A program of this computer or of another device: the port stays.
                let port = std::mem::take(&mut e.port);
                *e = End { port, ..End::new(k, kinds[i]) };
                self.asks = None;
                if first {
                    self.fit();
                }
            }
        }
        ui.add_space(14.0);
        let kind = self.end(key).kind;
        match kind {
            Kind::Avatar => {}
            Kind::Port | Kind::Device => {
                let g = self.end(key);
                if kind == Kind::Device {
                    caption(ui, tr("Its address on your network"));
                    beside(ui, 200.0, tr("Other people on it could read what is sent"), |ui| widgets::text_field(ui, ("route-ip", k), &mut g.ip, "192.168.1.20", ui.available_width(), true)); // i18n: not shown in words (an address)
                    ui.add_space(14.0);
                }
                caption(ui, tr("The port it listens on"));
                beside(ui, 120.0, tr("That program’s own settings say it"), |ui| digits(ui, ("route-to-port", k), &mut g.port, "9010"));
                ui.add_space(14.0);
            }
            Kind::Midi => {
                self.devices(ui, cx, key);
                caption(ui, tr("Which note or knob"));
                let g = self.end(key);
                let field = beside(ui, 200.0, tr("Its channel, note or control, and its number"), |ui| widgets::text_field(ui, ("route-path", k), &mut g.path, "1/note/60", ui.available_width(), true)); // i18n: not shown in words (an address)
                if field.changed() && first {
                    self.fit();
                }
                return;
            }
            Kind::Lights => {
                let g = self.end(key);
                universe(ui, "to", g);
                ui.add_space(14.0);
                caption(ui, tr("From which channel on"));
                beside(ui, 120.0, tr("1 to 512. A second value goes to the next one"), |ui| widgets::text_field(ui, ("route-path", k), &mut g.path, "1", ui.available_width(), true));
                ui.add_space(14.0);
                self.beyond(ui, key);
                return;
            }
            Kind::Wire => {
                self.wire(ui, key);
                ui.add_space(14.0);
            }
        }
        caption(ui, tr("Under which name"));
        let hint = if kind == Kind::Avatar { tr("The same, or a parameter such as Hue") } else { tr("The same, or an address such as /light/*") };
        let g = self.end(key);
        beside(ui, 320.0, tr("* is what it stood for above"), |ui| widgets::text_field(ui, ("route-path", k), &mut g.path, hint, ui.available_width(), true));
    }

    /// What stands in the way, and the button that keeps it. Whether it was pressed.
    fn footer(&mut self, ui: &mut Ui, cx: &Cx, route: &Route, wrong: Option<&'static str>) -> bool {
        let area = ui.max_rect();
        let new = route.id == 0;
        let stops = self.stops(cx, route);
        // One that is off may be kept unfinished; one that runs, or would, may not.
        let ready = wrong.is_none() && (stops.is_none() || !(new || route.on));
        let b = Button::new(if new { tr("Turn on") } else { tr("Save") }).variant(Variant::Primary).enabled(ready).id_salt("route-save");
        let w = b.desired_width(ui);
        let r = Rect::from_min_size(pos2(area.right() - w, area.top()), vec2(w, 40.0));
        let mut done = false;
        if widgets::activated_fresh(&b.show_at(ui, r)) && ready {
            let token = crate::controller::unix_ms();
            cx.ctl.osc_routes(Command::Save { route: Box::new(Route { on: route.on || new, ..route.clone() }), token });
            self.sent = Some(token);
            done = true;
        }
        let (says, ink) = match (wrong, stops) {
            (Some(wrong), _) => (wrong.to_string(), theme::WARN),
            (None, Some(no)) => (no.says(), if no == No::Unfinished { theme::fg_3() } else { theme::WARN }),
            (None, None) => (tr("It runs with this window closed too.").to_string(), theme::fg_3()),
        };
        let g = {
            let mut job = Txt::new(says, 12.5).color(ink).line_height(17.0).job(r.left() - 16.0 - area.left());
            (job.wrap.max_rows, job.halign) = (2, egui::Align::RIGHT);
            ui.painter().layout_job(job)
        };
        ui.painter().galley(pos2(r.left() - 16.0, area.center().y - g.size().y * 0.5), g, ink);
        done
    }
}

/// Those a route can have here: MIDI is Windows' and a Mac's for now (one that has it already keeps it).
fn kinds(all: &[Kind], now: Kind) -> Vec<Kind> {
    all.iter().copied().filter(|k| *k != Kind::Midi || cfg!(any(windows, target_os = "macos")) || now == Kind::Midi).collect()
}

fn kind_choice(kind: Kind) -> Choice {
    let (glyph, label) = match kind {
        Kind::Avatar => (icons::PERSON_ARMS_SPREAD, tr("My avatar")),
        Kind::Port => (icons::DESKTOP, tr("A program")),
        Kind::Device => (icons::DEVICE_MOBILE, tr("Another device")),
        Kind::Midi => (icons::DOTS_NINE, tr("A MIDI device")),
        Kind::Lights => (icons::LIGHTBULB, tr("Stage lights")),
        Kind::Wire => (icons::LINK_SIMPLE, tr("A TCP connection")),
    };
    Choice { group: "", glyph, label }
}

/// Which protocol lights speak, and which of its universes.
fn universe(ui: &mut Ui, salt: &str, e: &mut End) {
    caption(ui, tr("What the lights speak"));
    let options = How::ALL.map(|h| SegOption::new(h, h.name()));
    widgets::segmented(ui, ("route-lights", salt), &mut e.how, &options, false);
    ui.add_space(14.0);
    caption(ui, tr("Universe"));
    let says = orbiters_i18n::tr!("{first} to {last}, as the lighting program counts them", first = e.how.universes().start(), last = e.how.universes().end());
    beside(ui, 120.0, &says, |ui| digits(ui, ("route-universe", salt), &mut e.universe, "1"));
}

/// A field of `width` with a word about it at its right, or under it where that has no room.
fn beside(ui: &mut Ui, width: f32, says: &str, field: impl FnOnce(&mut Ui) -> Response) -> Response {
    let whole = ui.available_width();
    let width = width.min(whole);
    let room = whole - width - 14.0;
    let g = ui.painter().layout_job({
        let mut job = Txt::new(says, 12.5).color(theme::fg_3()).line_height(17.0).job(if room >= 150.0 { room } else { whole });
        job.wrap.max_rows = 2;
        job
    });
    let under = room < 150.0;
    let (r, _) = ui.allocate_exact_size(vec2(whole, if under { 42.0 + g.size().y } else { 36.0 }), Sense::hover());
    let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(r.min, vec2(width, 36.0))));
    let resp = field(&mut fu);
    let at = if under { pos2(r.left(), r.top() + 42.0) } else { pos2(r.left() + width + 14.0, r.top() + 18.0 - g.size().y * 0.5) };
    ui.painter().galley(at, g, theme::fg_3());
    resp
}

/// A port: digits only, five at most.
fn digits(ui: &mut Ui, salt: impl egui::AsIdSalt, text: &mut String, hint: &str) -> Response {
    let resp = widgets::text_field(ui, salt, text, hint, ui.available_width(), false);
    if resp.changed() {
        text.retain(|c| c.is_ascii_digit());
        text.truncate(5);
    }
    resp
}

#[cfg(test)]
#[path = "osc_tests.rs"]
mod tests;
