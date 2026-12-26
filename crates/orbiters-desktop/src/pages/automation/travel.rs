//! Flows that arrive (batch 1239; [`document`]): out of files, by a friend's share, by a link. What is in one is said before it is added,
//! turned off, onto the playground; a newer version of one that is there says what becomes of theirs.

use super::look::{self, Blocks, Sides};
use super::share;
use super::{draw, Kept, Row};
use crate::automations_view::{Came, Own};
use crate::pages::auto_accept::{heading, para};
use crate::pages::{launcher, Job};
use draw::Tint;
use egui::{pos2, vec2, Id, Rect, Sense, Ui};
use orbiters_core::account::{Api, Server};
use orbiters_core::automations_shared::{self as shared, Item, Link};
use orbiters_i18n::{tr, tr_n};
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows::document::{self, Document, Refused};
use orbiters_n4n0_core::flows::{self, Flow};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::{feedback, icons};
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The most files opened at once.
const FILES_MOST: usize = 20;

/// No document's id.
const NOBODYS: &str = "00000000-0000-0000-0000-000000000000";

/// Why there is nothing in it to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Refused(Refused),
    Said(String),
}

impl Why {
    fn says(&self) -> String {
        match self {
            Why::Refused(why) => why.says(),
            Why::Said(why) => why.clone(),
        }
    }
}

/// A document, read: a file's name or what Orbiters says of it, and what is in it.
pub struct Found {
    file: String,
    doc: Result<Document, Why>,
    flows: Vec<Option<Flow>>,
    item: Option<Item>,
}

/// A flow on its way onto the playground: where it came from, and the kept one whose place it takes.
#[derive(Clone, Debug)]
pub struct Adding {
    pub flow: Flow,
    pub came: Option<Box<Came>>,
    pub instead: Option<u64>,
}

/// What of a document is here already.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum How {
    New,
    /// This version, or a later one.
    Have(u64),
    /// Theirs is as version `was` made it: this one takes its place, with what they chose.
    Update { was: u64, flow: Box<Flow> },
    /// Theirs stays, and this one lies beside it: they `changed` it, or something new is to be chosen.
    Beside { was: u64, changed: bool },
}

/// What of the account's came from Orbiters.
pub(super) struct Here<'a> {
    pub list: &'a [Row],
    pub came: &'a [Came],
    /// Those drawn otherwise than they are kept.
    pub drafts: Vec<Own>,
    /// The documents, with their versions, of what lies on the playground and is in no flow yet.
    pub lying: Vec<(String, u64)>,
}

impl Here<'_> {
    /// What the flow `at` of version `release` of `document` finds here.
    pub fn how(&self, document: &str, at: usize, release: u64, next: &Flow) -> How {
        let of = |c: &&Came| c.document == document && c.at == at;
        let kept = |c: &Came| self.list.iter().find(|r| matches!((r.kept, c.own), (Kept::Flow(a), Own::Flow(b)) if a == b)).map(|r| &r.flow);
        let theirs = self.came.iter().filter(of).filter_map(|c| Some((c, kept(c)?))).max_by_key(|(c, _)| c.release);
        let lies = self.lying.iter().filter(|l| l.0 == document).map(|l| l.1).max();
        let Some((came, now)) = theirs else { return lies.map_or(How::New, How::Have) };
        let was = came.release.max(lies.unwrap_or(0));
        if was >= release {
            return How::Have(was);
        }
        let changed = came.changed(now) || self.drafts.contains(&came.own);
        let mut next = next.clone();
        document::carry(&came.was, now, &mut next);
        if changed || !document::left_open(&next).is_empty() || next.valid().is_err() {
            return How::Beside { was, changed };
        }
        // What they called it stays, and where it stands among theirs.
        if now.name.trim() != came.was.name.trim() {
            next.name.clone_from(&now.name);
        }
        (next.id, next.on, next.made_at, next.account) = (now.id, false, now.made_at, now.account.clone());
        How::Update { was, flow: Box::new(next) }
    }

    /// The newest version of `document` that is here.
    pub fn release(&self, document: &str) -> Option<u64> {
        let kept = self.came.iter().filter(|c| c.document == document && !c.mine).filter(|c| self.list.iter().any(|r| matches!((r.kept, c.own), (Kept::Flow(a), Own::Flow(b)) if a == b))).map(|c| c.release);
        kept.chain(self.lying.iter().filter(|l| l.0 == document).map(|l| l.1)).max()
    }
}

/// Said of `how` where there is something to say: that they have it, and what becomes of theirs.
pub(super) fn how_says(ui: &mut Ui, how: &How, release: u64) {
    let (title, says) = match how {
        How::New => return,
        How::Have(was) if *was > release => (tr("You have it already"), orbiters_i18n::tr!("Yours is version {was}, newer than this one.", was = was)),
        How::Have(_) => (tr("You have it already"), tr("Adding it again puts another one beside it.").to_string()),
        How::Update { was, .. } => (tr("You have an older version"), orbiters_i18n::tr!("Version {release} takes the place of your version {was}, turned off. What you chose in it stays.", release = release, was = was)),
        How::Beside { changed: true, .. } => (tr("You changed yours"), orbiters_i18n::tr!("Version {release} is added beside it, turned off. Yours stays as it is.", release = release)),
        How::Beside { .. } => (tr("There is something new to choose"), orbiters_i18n::tr!("Version {release} is added beside yours, turned off. Yours stays as it is.", release = release)),
    };
    heading(ui, title);
    para(ui, &says, 13.0, theme::fg_2());
}

/// What the button that adds it says.
pub(super) fn adds(how: &How, release: u64) -> String {
    match how {
        How::New => tr("Add").into(),
        How::Have(_) => tr("Add another").into(),
        How::Update { .. } => tr("Update").into(),
        How::Beside { .. } => orbiters_i18n::tr!("Add version {release}", release = release),
    }
}

/// What is to be chosen in `flow` once it is added, a line each.
pub(super) fn to_choose(ui: &mut Ui, flow: &Flow) {
    let open = document::left_open(flow);
    if open.is_empty() {
        return;
    }
    heading(ui, tr("You choose"));
    for b in &open {
        look::line(ui, b.of.map_or(icons::MAGIC_WAND, share::glyph_of), b.says(), None, theme::fg());
    }
}

/// That it is of a newer N4N0, when it is.
pub(super) fn needs(ui: &mut Ui, doc: &Document) {
    if let Some(version) = doc.newer() {
        let says = if version.is_empty() { tr("It has a block of a newer N4N0").to_string() } else { orbiters_i18n::tr!("Needs N4N0 {version}. It is kept, and runs once you update.", version = version) };
        ui.add_space(8.0);
        look::line(ui, icons::WARNING, &says, None, theme::WARN);
    }
}

struct Shown {
    id: Id,
    found: Vec<Found>,
    drawn: Blocks,
}

/// What was read: documents, and one of the store's to be opened there.
#[derive(Default)]
struct Arrived {
    found: Vec<Found>,
    store: Option<u64>,
}

#[derive(Default)]
pub struct Files {
    serial: u64,
    origin: Option<Rect>,
    shown: Option<Shown>,
    picking: Job<Arrived>,
    /// Whether to look for what was opened from the computer.
    look: bool,
    /// What was pressed on the page is on its way from Orbiters.
    fetching: bool,
    /// One of the store's was asked for by a link.
    pub store: Option<u64>,
}

/// What a file's name may hold on every computer.
pub(super) fn file_name(title: &str) -> String {
    let name: String = title.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.trim_matches(['.', ' ']).chars().take(60).collect();
    format!("{}.{}", if name.trim().is_empty() { tr("Automation") } else { name.trim() }, document::EXTENSION)
}

fn read(paths: Vec<PathBuf>, account: &str) -> Vec<Found> {
    paths
        .into_iter()
        .take(FILES_MOST)
        .map(|path| {
            let mut bytes = Vec::new();
            // (No more of it than one may be long, whatever it is.)
            let whole = std::fs::File::open(&path).and_then(|f| f.take(document::LONG_MOST as u64 + 1).read_to_end(&mut bytes));
            let doc = if whole.is_ok() { Document::read(&bytes) } else { Err(Refused::NotOne) };
            found(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), doc, account)
        })
        .collect()
}

/// A document called `file`, as it is shown to `account`.
pub fn found(file: String, doc: Result<Document, Refused>, account: &str) -> Found {
    let flows = doc.as_ref().map(|d| d.flows(account)).unwrap_or_default();
    Found { file, doc: doc.map_err(Why::Refused), flows, item: None }
}

/// The same of one that came from Orbiters.
pub fn found_there(item: Item, doc: Result<Document, Refused>, account: &str) -> Found {
    Found { item: Some(item), ..found(String::new(), doc, account) }
}

/// One of Orbiters', by its number: as the member signed in, else as anyone.
fn fetch(member: Option<(Api, String)>, server: Server, id: &str, account: &str) -> Found {
    let answer = match &member {
        Some((api, token)) => api.automation(Some(token), id),
        None => Api::new(server).automation(None, id),
    };
    match answer {
        Ok((item, text)) => {
            let doc = Document::read(text.as_bytes());
            // What is asked for is what is read: another one under this number is not it.
            let doc = doc.and_then(|d| if d.id.as_deref() == Some(id) { Ok(d) } else { Err(Refused::Changed) });
            found_there(item, doc, account)
        }
        Err(e) => {
            let why = match shared::not_there(&e) {
                true if member.is_none() => tr("It was not shared with everyone. Sign in to Orbiters in Settings, then open it again.").to_string(),
                true => tr("It is not shared any more, or not with you.").into(),
                false => e.to_string(),
            };
            Found { file: tr("Shared automation").into(), doc: Err(Why::Said(why)), flows: Vec::new(), item: None }
        }
    }
}

pub fn is_one(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(document::EXTENSION))
}

impl Files {
    fn show_now(&mut self, origin: Rect, found: Vec<Found>) {
        self.serial += 1;
        self.origin = Some(origin);
        self.shown = Some(Shown { id: Id::unique(("automation-file", self.serial)), found, drawn: Blocks::default() });
    }

    /// Asks for files to open.
    pub fn choose(&mut self, ctx: &egui::Context, origin: Rect, account: &str) {
        if self.picking.running() {
            return;
        }
        let account = account.to_string();
        self.origin = Some(origin);
        self.picking = Job::spawn(ctx, move || {
            let paths = rfd::FileDialog::new().set_title(tr("Open automations")).add_filter(tr("Automations"), &[document::EXTENSION]).pick_files();
            Arrived { found: read(paths.unwrap_or_default(), &account), store: None }
        });
    }

    /// Files and links may have been opened from the computer: they are looked for with the next frame.
    pub fn look(&mut self) {
        self.look = true;
    }

    /// Reads those opened from the computer, if there are any.
    pub fn opened(&mut self, ctx: &egui::Context, page: Rect, account: &str, server: Server) {
        if !std::mem::take(&mut self.look) || self.picking.running() {
            return;
        }
        let (account, member) = (account.to_string(), crate::member::reading(server));
        self.origin = Some(Rect::from_center_size(page.center(), vec2(40.0, 40.0)));
        self.picking = Job::spawn(ctx, move || {
            use crate::automation_open::Opened;
            let (mut paths, mut links, mut store) = (Vec::new(), Vec::new(), None);
            for one in crate::automation_open::take() {
                match one {
                    Opened::File(path) => paths.push(path),
                    Opened::Link(Link::Automation(id)) => links.push(id),
                    Opened::Link(Link::Store(asset)) => store = Some(asset),
                }
            }
            let mut found = read(paths, &account);
            let room = FILES_MOST.saturating_sub(found.len());
            found.extend(links.iter().take(room).map(|id| fetch(member.as_ref().map(|m| m.api()), server, id, &account)));
            Arrived { found, store }
        });
    }

    /// Reads one that is on Orbiters, by its document's id: pressed on the page.
    pub fn link(&mut self, ctx: &egui::Context, origin: Rect, id: String, account: &str, server: Server) {
        if self.picking.running() {
            return;
        }
        let (account, member) = (account.to_string(), crate::member::now(server));
        (self.origin, self.fetching) = (Some(origin), true);
        self.picking = Job::spawn(ctx, move || Arrived { found: vec![fetch(member.map(|m| m.api()), server, &id, &account)], store: None });
    }

    /// The same of one a friend shared, by the number of what was shared.
    pub fn arrived(&mut self, ctx: &egui::Context, origin: Rect, item: u64, account: &str, server: Server) {
        if self.picking.running() {
            return;
        }
        let (account, member) = (account.to_string(), crate::member::now(server));
        (self.origin, self.fetching) = (Some(origin), true);
        self.picking = Job::spawn(ctx, move || {
            let member = member.map(|m| m.api());
            let id = member.as_ref().and_then(|(api, token)| Some(api.shared_automation(token, item).ok()?.document_id));
            // (Taken back, or Orbiters away: reading it by no id says which.)
            Arrived { found: vec![fetch(member, server, id.as_deref().unwrap_or(NOBODYS), &account)], store: None }
        });
    }

    /// Reads `paths`: dropped on the page, or opened from the computer.
    pub fn open(&mut self, ctx: &egui::Context, origin: Rect, paths: Vec<PathBuf>, account: &str) {
        if self.picking.running() || paths.is_empty() {
            return;
        }
        let account = account.to_string();
        self.origin = Some(origin);
        self.picking = Job::spawn(ctx, move || Arrived { found: read(paths, &account), store: None });
    }

    /// What was read is on show (screenshots, tests).
    pub fn stage(&mut self, origin: Rect, found: Vec<Found>) {
        self.show_now(origin, found);
    }

    pub fn reading(&self) -> bool {
        self.picking.running()
    }

    /// The window over the page, while there is one. What is to be added, once Add was pressed.
    pub(super) fn show(&mut self, ui: &mut Ui, launcher: &mut launcher::State, page: Rect, here: &Here<'_>) -> Vec<Adding> {
        let ctx = ui.ctx().clone();
        let origin = self.origin.unwrap_or(Rect::from_center_size(page.center(), vec2(40.0, 40.0)));
        if let Some(read) = self.picking.take() {
            self.store = read.store.or(self.store);
            self.fetching = false;
            if !read.found.is_empty() {
                self.show_now(origin, read.found);
            }
        }
        let mut added = Vec::new();
        if self.fetching && self.picking.running() && self.shown.is_none() {
            // On the picture of what was pressed.
            feedback::spinner(ui.painter(), pos2(origin.left() + 20.0, origin.center().y), 12.0, 2.4, theme::accent());
        }
        let Some(shown) = self.shown.as_mut() else { return added };
        let mut over = false;
        let ready: Vec<Adding> = shown.found.iter().flat_map(|f| f.ready(here)).collect();
        let Shown { id, found, drawn } = shown;
        // One flow alone is looked at as it was made; more are said one after the other.
        let alone = match found.as_slice() {
            [one] if one.flows.len() == 1 && one.flows[0].is_some() => Some(one),
            _ => None,
        };
        let how = alone.and_then(|f| Some(f.how(here, 0, f.flows[0].as_ref()?)));
        let release = alone.and_then(|f| f.item.as_ref()).map_or(0, |i| i.release);
        let title = match alone.map(|f| f.title()) {
            Some(title) => title,
            None if ready.is_empty() => tr("Nothing to add").to_string(),
            None => tr_n("Add {count} automation", "Add {count} automations", ready.len() as u64),
        };
        let sub = match alone.and_then(|f| f.item.as_ref()) {
            Some(item) if item.mine => tr("You shared it").to_string(),
            Some(item) if !item.grants.is_empty() || item.from.is_some() => orbiters_i18n::tr!("{name} shared it with you", name = item.sender().shown_name()),
            Some(item) => orbiters_i18n::tr!("Made by {name}", name = item.owner.shown_name()),
            None if ready.is_empty() => String::new(),
            None => tr("Added turned off: nothing runs before you turn it on").into(),
        };
        let wide = if alone.is_some() { share::WIDE } else { 640.0 };
        let response = Dialog::new(*id, origin, &title).glyph(icons::DOWNLOAD_SIMPLE).subtitle(&sub).width(wide).footer(true).show(&ctx, |ui, part| match part {
            Part::Body => {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if let (Some(one), Some(how)) = (alone, &how) {
                    one.alone(ui, launcher, drawn, how, release);
                } else {
                    let many = found.len() > 1;
                    found.iter().enumerate().for_each(|(i, f)| f.body(ui, i, many));
                }
                ui.add_space(6.0);
            }
            Part::Footer => {
                if !ready.is_empty() {
                    let label = how.as_ref().map_or_else(|| tr("Add").to_string(), |h| adds(h, release));
                    let glyph = if matches!(how, Some(How::Update { .. })) { icons::ARROW_CLOCKWISE } else { icons::PLUS };
                    let b = Button::new(&label).icon(glyph).variant(Variant::Primary).id_salt("automation-file-add").show(ui);
                    if widgets::activated_fresh(&b) {
                        added.clone_from(&ready);
                        over = true;
                    }
                }
                over |= widgets::activated(&Button::new(if ready.is_empty() { tr("Close") } else { tr("Cancel") }).variant(Variant::Ghost).id_salt("automation-file-cancel").show(ui));
            }
        });
        if over {
            dialog::close(&ctx, *id);
        }
        if response.closed {
            self.shown = None;
        }
        added
    }
}

impl Found {
    fn title(&self) -> String {
        match &self.doc {
            Ok(doc) if !doc.title.is_empty() => doc.title.clone(),
            Err(Why::Refused(Refused::Newer { title, .. })) if !title.is_empty() => title.clone(),
            _ => self.file.clone(),
        }
    }

    fn how(&self, here: &Here<'_>, at: usize, flow: &Flow) -> How {
        self.item.as_ref().map_or(How::New, |i| here.how(&i.document_id, at, i.release, flow))
    }

    /// Its flows as they are added.
    fn ready(&self, here: &Here<'_>) -> Vec<Adding> {
        let all = self.flows.iter().enumerate().filter_map(|(at, f)| Some((at, f.as_ref()?)));
        all.map(|(at, flow)| {
            let came = self.item.as_ref().map(|i| {
                let by = if i.mine { String::new() } else { i.owner.shown_name().to_string() };
                came(&i.document_id, i.release, at, i.mine, None, by, flow)
            });
            adding(flow, came, self.how(here, at, flow))
        })
        .collect()
    }

    /// One flow: its blocks, what it does and what others notice, and what becomes of the one they have.
    fn alone(&self, ui: &mut Ui, launcher: &mut launcher::State, drawn: &mut Blocks, how: &How, release: u64) {
        let (Some(flow), Ok(doc)) = (self.flows.first().and_then(Option::as_ref), &self.doc) else { return };
        let mut sides = Sides::new(ui, look::LEFT);
        sides.left(ui, |ui| drawn.show(ui, launcher, release, || vec![flow.clone()]));
        sides.right(ui, |ui| {
            look::listens(ui, flow);
            if !doc.description.is_empty() {
                para(ui, &doc.description, 13.5, theme::fg());
                ui.add_space(10.0);
            }
            look::sentences(ui, flow);
            ui.add_space(4.0);
            look::notices(ui, flow);
            how_says(ui, how, release);
            // (What they chose already goes over.)
            if !matches!(how, How::Update { .. }) {
                to_choose(ui, flow);
            }
            needs(ui, doc);
        });
        sides.done(ui);
    }

    fn body(&self, ui: &mut Ui, index: usize, many: bool) {
        if index > 0 {
            ui.add_space(14.0);
            widgets::separator(ui);
        }
        let doc = match &self.doc {
            Ok(doc) => doc,
            Err(why) => {
                heading(ui, &self.title());
                para(ui, &why.says(), 13.0, theme::WARN);
                return;
            }
        };
        if many || !doc.title.is_empty() {
            heading(ui, &self.title());
        }
        if !doc.description.is_empty() {
            para(ui, &doc.description, 13.0, theme::fg_2());
            ui.add_space(6.0);
        }
        for flow in &self.flows {
            match flow {
                Some(flow) => shows(ui, flow),
                None => para(ui, tr("One of them needs a newer N4N0 and is left out"), 13.0, theme::WARN),
            }
        }
        needs(ui, doc);
    }
}

/// Where a flow came from, before it is one of the account's.
#[allow(clippy::too_many_arguments)]
pub(super) fn came(document: &str, release: u64, at: usize, mine: bool, asset: Option<u64>, by: String, flow: &Flow) -> Came {
    Came { own: Own::Flow(0), made_at: 0, document: document.into(), release, at, mine, asset, by, was: Box::new(flow.clone()) }
}

pub(super) fn adding(flow: &Flow, came: Option<Came>, how: How) -> Adding {
    match how {
        How::Update { flow, .. } => Adding { instead: Some(flow.id), flow: *flow, came: came.map(Box::new) },
        _ => Adding { flow: flow.clone(), came: came.map(Box::new), instead: None },
    }
}

/// A flow of several in plain sentences: what it does, when it listens, all that others notice of it, and what is left to choose.
fn shows(ui: &mut Ui, flow: &Flow) {
    let width = ui.available_width();
    let left = draw::PAIR_W + 16.0;
    let mut under: Vec<(String, egui::Color32)> = Vec::new();
    if let Some(says) = look::listens_says(flow) {
        under.push((says.into(), theme::fg()));
    }
    for part in [flow.checks_say(), flow.otherwise_says()].into_iter().flatten() {
        under.push((flows::plain(&part), theme::fg_3()));
    }
    let noticed = look::noticed(flow);
    if !noticed.is_empty() {
        // (All of it, however much: this is what a stranger's is judged by.)
        let names = noticed.iter().map(|n| n.says.as_str()).collect::<Vec<_>>().join(", ");
        under.push((orbiters_i18n::tr!("Others notice it: {things}", things = names), theme::fg_2()));
    }
    let open = document::left_open(flow);
    if !open.is_empty() {
        let names = flows::all_of(&open.iter().map(|b| Person::new("", b.says())).collect::<Vec<_>>());
        under.push((orbiters_i18n::tr!("You choose: {things}", things = names), theme::accent()));
    }
    let p = ui.painter().clone();
    let says = p.layout_job(widgets::pieces_job(&flows::pieces(&flow.sentence()), 14.5, 21.0, [theme::fg(), theme::fg_2()], width - left, 6));
    let under: Vec<_> = under.into_iter().map(|(t, c)| p.layout_job(Txt::new(t, 12.5).color(c).line_height(18.0).job(width - left))).collect();
    let h = (says.size().y + under.iter().map(|g| g.size().y + 3.0).sum::<f32>()).max(draw::TILE) + 20.0;
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    draw::pair(&p, pos2(r.left(), r.top() + 10.0 + draw::TILE * 0.5), |_| false, draw::start_glyph(&flow.start), flow.steps.first().map_or(icons::MAGIC_WAND, draw::step_glyph), [Tint::Accent, Tint::Plain]);
    let mut at = pos2(r.left() + left, r.top() + 10.0);
    let next = says.size().y;
    p.galley(at, says, theme::fg());
    at.y += next;
    for g in under {
        at.y += 3.0;
        let next = g.size().y;
        p.galley(at, g, theme::fg());
        at.y += next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Status;
    use orbiters_n4n0_core::flows::{Start, Step, Who};

    #[test]
    fn a_name_is_a_files_on_every_computer() {
        assert_eq!(file_name("Tell me: when Kira / Moss comes?"), "Tell me when Kira Moss comes.automation");
        assert_eq!(file_name(" ... "), "Automation.automation");
        assert!(file_name(&"é".repeat(300)).chars().count() < 80);
        assert!(is_one(Path::new("C:/a/B.AUTOMATION")) && !is_one(Path::new("C:/a/b.json")));
    }

    #[test]
    fn what_cannot_be_read_is_said_and_nothing_is_added() {
        let dir = std::env::temp_dir().join(format!("orbiters-automation-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (bad, good) = (dir.join("bad.automation"), dir.join("good.automation"));
        std::fs::write(&bad, b"{").unwrap();
        let flow = Flow::new(flows::Start::Press, vec![flows::Step::Picture]);
        std::fs::write(&good, Document::of(std::slice::from_ref(&flow), "A picture", "en", "1.0.0").unwrap().0.write()).unwrap();
        let read = read(vec![bad, dir.join("not there.automation"), good], "usr_1");
        let _ = std::fs::remove_dir_all(&dir);
        let not_one = Some(Why::Refused(Refused::NotOne));
        assert_eq!(read.iter().map(|f| f.doc.as_ref().err().cloned()).collect::<Vec<_>>(), [not_one.clone(), not_one, None]);
        let added = read[2].flows[0].as_ref().unwrap();
        assert_eq!((&added.steps, added.on, added.account.as_str()), (&flow.steps, false, "usr_1"));
        assert!(read[0].flows.is_empty());
    }

    const DOCUMENT: &str = "6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10";

    /// "When (someone) joins me, set my status": as a friend shared it, whom it is about left open.
    fn shared(status: Status) -> Flow {
        let kira = Who::People { people: vec![Person::new("usr_00000000-0000-4000-8000-0000000000aa", "Kira")] };
        let flow = Flow::new(Start::Someone { who: kira, comes: true }, vec![Step::Status { status }]);
        Document::of(&[flow], "Host", "en", "1.0.0").unwrap().0.flows("usr_1").remove(0).unwrap()
    }

    /// The same, chosen and kept as the flow 4.
    fn kept(status: Status) -> Flow {
        let mut flow = shared(status);
        let own = Person::new("usr_00000000-0000-4000-8000-0000000000bb", "Moss");
        let open = document::left_open(&flow);
        document::fill_in(&mut flow, &open.iter().map(|b| (b.id.clone(), (b.of.unwrap(), own.clone()))).collect());
        Flow { id: 4, made_at: 9, on: true, ..flow }
    }

    #[test]
    fn a_newer_version_takes_the_place_of_what_was_left_as_it_came() {
        let came = [Came { own: Own::Flow(4), made_at: 9, ..came(DOCUMENT, 1, 0, false, None, "Pixel Fox".into(), &shared(Status::AskMe)) }];
        let row = |flow: Flow| vec![Row { kept: Kept::Flow(4), flow }];
        let list = row(kept(Status::AskMe));
        let here = Here { list: &list, came: &came, drafts: Vec::new(), lying: Vec::new() };
        assert_eq!(here.release(DOCUMENT), Some(1));
        assert_eq!(here.how(DOCUMENT, 0, 1, &shared(Status::AskMe)), How::Have(1));
        assert_eq!(here.how("another", 0, 1, &shared(Status::AskMe)), How::New);
        let How::Update { was: 1, flow } = here.how(DOCUMENT, 0, 2, &shared(Status::Busy)) else { panic!("not an update") };
        assert_eq!((flow.id, flow.on, &flow.steps), (4, false, &vec![Step::Status { status: Status::Busy }]));
        assert_eq!(flow.start.who().unwrap().people()[0].name, "Moss", "whom they chose stays");

        // Changed by them, on the playground or already kept: theirs stays.
        let list = row(Flow { steps: vec![Step::Invite], ..kept(Status::AskMe) });
        let changed = Here { list: &list, ..Here { list: &[], came: &came, drafts: Vec::new(), lying: Vec::new() } };
        assert_eq!(changed.how(DOCUMENT, 0, 2, &shared(Status::Busy)), How::Beside { was: 1, changed: true });
        let drawn = Here { drafts: vec![Own::Flow(4)], ..here };
        assert_eq!(drawn.how(DOCUMENT, 0, 2, &shared(Status::Busy)), How::Beside { was: 1, changed: true });
        // Deleted: it is a new one again; and one that lies there and is in no flow yet is had.
        let none = Here { list: &[], came: &came, drafts: Vec::new(), lying: vec![(DOCUMENT.into(), 1)] };
        assert_eq!(none.how(DOCUMENT, 0, 1, &shared(Status::AskMe)), How::Have(1));
        assert_eq!(Here { lying: Vec::new(), ..none }.how(DOCUMENT, 0, 1, &shared(Status::AskMe)), How::New);
    }
}
