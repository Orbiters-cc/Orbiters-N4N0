//! Flows to and from files (batch 1239; [`document`]): what goes into one is looked over before it is written, and what is in one is said
//! before it is added, turned off, onto the playground.

use super::draw::{self, Tint};
use crate::pages::auto_accept::{heading, para};
use crate::pages::Job;
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_i18n::{tr, tr_n};
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows::document::{self, Document, Look, Of, Refused};
use orbiters_n4n0_core::flows::{self, Flow};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use orbiters_ui::icons;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The most files opened at once.
const FILES_MOST: usize = 20;

/// A flow on its way to a file.
struct Out {
    doc: Document,
    /// What each of its blanks is here.
    own: Vec<String>,
    /// What each is to be called there.
    called: Vec<String>,
    look: Look,
    says: String,
    saving: Job<Result<Option<String>, String>>,
    /// Why it could not be written.
    failed: Option<String>,
}

/// A file, read: its name, and what is in it.
pub struct Found {
    file: String,
    doc: Result<Document, Refused>,
    flows: Vec<Option<Flow>>,
}

enum Shown {
    Out(Box<Out>),
    /// What was read; and why nothing leaves or comes, said in place of it.
    In(Vec<Found>),
    Not(String),
}

#[derive(Default)]
pub struct Files {
    serial: u64,
    origin: Option<Rect>,
    shown: Option<Shown>,
    picking: Job<Vec<Found>>,
    /// Whether to look for files opened from the computer.
    look: bool,
}

/// What a file's name may hold on every computer.
fn file_name(title: &str) -> String {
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
    Found { file, doc, flows }
}

pub fn is_one(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(document::EXTENSION))
}

impl Files {
    fn show_now(&mut self, origin: Rect, shown: Shown) {
        self.serial += 1;
        (self.origin, self.shown) = (Some(origin), Some(shown));
    }

    /// `flow` is to be written to a file: what leaves is looked over first.
    pub fn out(&mut self, origin: Rect, flow: &Flow) {
        let name = flow.name.trim();
        let title = if name.is_empty() { flows::plain(&flow.sentence()) } else { name.to_string() };
        let shown = match Document::of(std::slice::from_ref(flow), name, orbiters_i18n::language().tag(), env!("CARGO_PKG_VERSION")) {
            Ok((doc, own)) => Shown::Out(Box::new(Out { called: vec![String::new(); own.len()], own, doc, look: Document::look(std::slice::from_ref(flow)), says: title, saving: Job::default(), failed: None })),
            Err(why) => Shown::Not(why.into()),
        };
        self.show_now(origin, shown);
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
            read(paths.unwrap_or_default(), &account)
        });
    }

    /// Files may have been opened from the computer: they are looked for with the next frame.
    pub fn look(&mut self) {
        self.look = true;
    }

    /// Reads those opened from the computer, if there are any.
    pub fn opened(&mut self, ctx: &egui::Context, page: Rect, account: &str) {
        if !std::mem::take(&mut self.look) || self.picking.running() {
            return;
        }
        let account = account.to_string();
        self.origin = Some(Rect::from_center_size(page.center(), vec2(40.0, 40.0)));
        self.picking = Job::spawn(ctx, move || read(crate::automation_open::take(), &account));
    }

    /// Reads `paths`: dropped on the page, or opened from the computer.
    pub fn open(&mut self, ctx: &egui::Context, origin: Rect, paths: Vec<PathBuf>, account: &str) {
        if self.picking.running() || paths.is_empty() {
            return;
        }
        let account = account.to_string();
        self.origin = Some(origin);
        self.picking = Job::spawn(ctx, move || read(paths, &account));
    }

    /// What was read is on show (screenshots, tests).
    pub fn stage(&mut self, origin: Rect, found: Vec<Found>) {
        self.show_now(origin, Shown::In(found));
    }

    /// The window over the page, while there is one. What is to be added, once Add was pressed.
    pub fn show(&mut self, ui: &mut Ui, page: Rect) -> Vec<Flow> {
        let ctx = ui.ctx().clone();
        let origin = self.origin.unwrap_or(Rect::from_center_size(page.center(), vec2(40.0, 40.0)));
        if let Some(found) = self.picking.poll().map(std::mem::take) {
            self.picking = Job::default();
            if !found.is_empty() {
                self.show_now(origin, Shown::In(found));
            }
        }
        let id = Id::unique(("automation-file", self.serial));
        let mut added = Vec::new();
        let Some(shown) = self.shown.as_mut() else { return added };
        let mut over = false;
        let response = match shown {
            Shown::Out(out) => {
                if let Some(done) = out.saving.poll().map(|d| std::mem::replace(d, Ok(None))) {
                    out.saving = Job::default();
                    match done {
                        Ok(Some(_)) => over = true,
                        // Closed without a name: it can be saved still.
                        Ok(None) => {}
                        Err(why) => out.failed = Some(why),
                    }
                }
                let busy = out.saving.running();
                let title = tr("Save to a file");
                Dialog::new(id, origin, title).glyph(icons::FLOPPY_DISK).subtitle(&out.says.clone()).width(600.0).footer(true).show(&ctx, |ui, part| match part {
                    Part::Body => out.body(ui),
                    Part::Footer => {
                        let b = Button::new(tr("Save…")).icon(icons::FLOPPY_DISK).variant(Variant::Primary).enabled(!busy).id_salt("automation-file-save").show(ui);
                        if widgets::activated_fresh(&b) && !busy {
                            out.save(&ctx);
                        }
                        ui.add_space(8.0);
                        over |= Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("automation-file-cancel").show(ui).clicked();
                    }
                })
            }
            Shown::In(found) => {
                let ready: Vec<&Flow> = found.iter().flat_map(|f| f.flows.iter().flatten()).collect();
                let title = if ready.is_empty() { tr("Nothing to add").to_string() } else { tr_n("Add {count} automation", "Add {count} automations", ready.len() as u64) };
                let subtitle = if ready.is_empty() { None } else { Some(tr("Added turned off: nothing runs before you turn it on")) };
                let mut d = Dialog::new(id, origin, &title).glyph(icons::DOWNLOAD_SIMPLE).width(640.0).footer(true);
                if let Some(s) = subtitle {
                    d = d.subtitle(s);
                }
                d.show(&ctx, |ui, part| match part {
                    Part::Body => {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        let many = found.len() > 1;
                        found.iter().enumerate().for_each(|(i, f)| f.body(ui, i, many));
                        ui.add_space(6.0);
                    }
                    Part::Footer => {
                        if !ready.is_empty() {
                            let b = Button::new(tr("Add")).icon(icons::PLUS).variant(Variant::Primary).id_salt("automation-file-add").show(ui);
                            if widgets::activated_fresh(&b) {
                                added = ready.iter().map(|f| (*f).clone()).collect();
                                over = true;
                            }
                            ui.add_space(8.0);
                        }
                        over |= Button::new(if ready.is_empty() { tr("Close") } else { tr("Cancel") }).variant(Variant::Ghost).id_salt("automation-file-cancel").show(ui).clicked();
                    }
                })
            }
            Shown::Not(why) => Dialog::new(id, origin, tr("Save to a file")).glyph(icons::FLOPPY_DISK).width(480.0).footer(true).show(&ctx, |ui, part| match part {
                Part::Body => para(ui, why, 13.5, theme::fg_2()),
                Part::Footer => over |= Button::new(tr("Close")).variant(Variant::Ghost).id_salt("automation-file-cancel").show(ui).clicked(),
            }),
        };
        if over {
            dialog::close(&ctx, id);
        }
        if response.closed {
            self.shown = None;
        }
        added
    }
}

fn glyph_of(of: Of) -> &'static str {
    match of {
        Of::Friend => icons::USER,
        Of::Favourites => icons::STAR,
        Of::Avatar | Of::State => icons::PERSON_ARMS_SPREAD,
        Of::Community => icons::USERS,
        Of::Board | Of::Commission => icons::PENCIL_SIMPLE,
        Of::Discord => icons::DISCORD_LOGO,
        Of::Midi => icons::SLIDERS_HORIZONTAL,
        Of::Port | Of::Program => icons::BROADCAST,
    }
}

impl Out {
    fn body(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if !self.own.is_empty() {
            heading(ui, tr("Left out, for whoever adds it to choose"));
            para(ui, tr("Yours stay on this computer. Give each a name if you like."), 12.5, theme::fg_3());
            ui.add_space(8.0);
            for (i, own) in self.own.iter().enumerate() {
                let of = self.doc.blanks[i].of;
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                let left = r.width() * 0.42;
                widgets::icon(ui.painter(), pos2(r.left() + 10.0, r.center().y), of.map_or(icons::MAGIC_WAND, glyph_of), 16.0, theme::fg_3());
                widgets::text_truncated(ui.painter(), pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(own, 13.5), left - 60.0);
                widgets::icon(ui.painter(), pos2(r.left() + left - 14.0, r.center().y), icons::ARROW_RIGHT, 13.0, theme::fg_4());
                let mut fu = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(r.left() + left + 6.0, r.top() + 2.0), r.max)).id_salt(("file-blank", i)));
                widgets::text_field(&mut fu, ("automation-file-blank", i), &mut self.called[i], of.map_or("", Of::name), r.width() - left - 6.0, false);
            }
        }
        if !self.look.worlds.is_empty() || !self.look.texts.is_empty() || !self.look.parameters.is_empty() {
            heading(ui, tr("Goes with it as it is"));
            for w in &self.look.worlds {
                line(ui, icons::GLOBE, &w.name, None);
            }
            for t in &self.look.texts {
                line(ui, icons::CHAT_CIRCLE_TEXT, &t.text, t.names.as_ref().map(|_| tr("This text names someone or something of yours")));
            }
            for p in &self.look.parameters {
                line(ui, icons::SLIDERS_HORIZONTAL, p, None);
            }
        }
        if let Some(why) = &self.failed {
            ui.add_space(12.0);
            para(ui, why, 12.5, theme::DANGER);
        }
        ui.add_space(6.0);
    }

    fn save(&mut self, ctx: &egui::Context) {
        self.failed = None;
        let mut doc = self.doc.clone();
        for (b, name) in self.doc.blanks.iter().zip(&self.called) {
            doc.call(&b.id, name);
        }
        let (text, name) = (doc.write(), file_name(&self.says));
        self.saving = Job::spawn(ctx, move || {
            let Some(path) = rfd::FileDialog::new().set_title(tr("Save to a file")).add_filter(tr("Automations"), &[document::EXTENSION]).set_file_name(&name).save_file() else { return Ok(None) };
            match std::fs::write(&path, text) {
                Ok(()) => Ok(Some(path.display().to_string())),
                Err(e) => Err(orbiters_i18n::tr!("It could not be saved: {why}", why = e)),
            }
        });
    }
}

/// Something that leaves with the flow; `warns`: said under it.
fn line(ui: &mut Ui, glyph: &str, text: &str, warns: Option<&str>) {
    let width = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 13.5).line_height(19.0).job(width - 30.0));
    let h = g.size().y + if warns.is_some() { 19.0 } else { 0.0 } + 10.0;
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 10.0, r.top() + 14.5), glyph, 15.0, if warns.is_some() { theme::WARN } else { theme::fg_3() });
    let under = r.top() + 5.0 + g.size().y + 9.0;
    ui.painter().galley(pos2(r.left() + 30.0, r.top() + 5.0), g, theme::fg());
    if let Some(warns) = warns {
        widgets::text_truncated(ui.painter(), pos2(r.left() + 30.0, under), Align2::LEFT_CENTER, &Txt::new(warns, 12.0).color(theme::WARN), width - 30.0);
    }
}

impl Found {
    fn body(&self, ui: &mut Ui, index: usize, many: bool) {
        if index > 0 {
            ui.add_space(14.0);
            widgets::separator(ui);
        }
        let doc = match &self.doc {
            Ok(doc) => doc,
            Err(why) => {
                heading(ui, if let Refused::Newer { title, .. } = why { if title.is_empty() { &self.file } else { title } } else { &self.file });
                para(ui, &why.says(), 13.0, theme::WARN);
                return;
            }
        };
        let title = if doc.title.is_empty() { &self.file } else { &doc.title };
        if many || !doc.title.is_empty() {
            heading(ui, title);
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
        if let Some(version) = doc.newer() {
            let says = if version.is_empty() { tr("It has a block of a newer N4N0").to_string() } else { orbiters_i18n::tr!("Needs N4N0 {version}. It is kept, and runs once you update.", version = version) };
            para(ui, &says, 12.5, theme::WARN);
        }
    }
}

/// A flow of a file in plain sentences: what it does, what others see of it, and what is left to choose.
fn shows(ui: &mut Ui, flow: &Flow) {
    let width = ui.available_width();
    let left = draw::PAIR_W + 16.0;
    let mut under: Vec<(String, egui::Color32)> = Vec::new();
    for part in [flow.checks_say(), flow.otherwise_says()].into_iter().flatten() {
        under.push((flows::plain(&part), theme::fg_3()));
    }
    if flow.seen() {
        under.push((if flow.all_steps().filter(|s| s.seen()).all(|s| flow.asks(s)) { tr("Others notice it. It asks you first each time.") } else { tr("Others notice it") }.into(), theme::fg_2()));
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
        std::fs::write(&good, Document::of(&[flow.clone()], "A picture", "en", "1.0.0").unwrap().0.write()).unwrap();
        let read = read(vec![bad, dir.join("not there.automation"), good], "usr_1");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read.iter().map(|f| f.doc.as_ref().err().cloned()).collect::<Vec<_>>(), [Some(Refused::NotOne), Some(Refused::NotOne), None]);
        let added = read[2].flows[0].as_ref().unwrap();
        assert_eq!((&added.steps, added.on, added.account.as_str()), (&flow.steps, false, "usr_1"));
        assert!(read[0].flows.is_empty());
    }
}
