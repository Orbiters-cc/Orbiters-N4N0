//! The window that shares a flow (batch 1239): with friends or by its public page, and to a file. What leaves is looked over in it first:
//! its blocks, what others notice, what is left out and what goes along. Someone who has it gets a changed one when it is sent again.

use super::look::{self, Blocks, Sides};
use crate::automations_view::{Came, Command, Own};
use crate::pages::auto_accept::{heading, para};
use crate::pages::sharing::{found_friends, standing_color, standing_lines, Standing, COPIED_FOR};
use crate::pages::{job_for, launcher, sign_in_words, Cx, ForAccount, Go, Job, Owner};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_core::account::{Api, Server};
use orbiters_core::automations_shared::{self as shared, Card, Item, Publishing, Registered, Use};
use orbiters_core::search::Query;
use orbiters_core::shares::{Delivery, Recipient, Share, Unshare};
use orbiters_core::vrchat_accounts::Friend;
use orbiters_i18n::tr;
use orbiters_n4n0_core::flows::document::{self, Document, Of, Text};
use orbiters_n4n0_core::flows::{self, Flow};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Chip, Size, Variant};
use orbiters_ui::{anim, feedback, icons};
use std::collections::{BTreeMap, BTreeSet};

/// The window's width.
pub(super) const WIDE: f32 = 800.0;
/// The most chosen at once, and the rows of friends shown.
const FRIENDS_MOST: usize = 50;
/// As long as what is new in a version may be.
const NEWS_MOST: usize = 2000;
const ROWS: usize = 3;

/// Where a flow goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Friends,
    File,
    Store,
}

/// What is asked of Orbiters.
#[derive(Clone)]
enum What {
    Share(Share),
    Unshare(Unshare),
    /// What was changed, to whoever has it.
    Send,
}

/// What came of it.
struct Done {
    item: Item,
    /// The document as Orbiters keeps it, when it was sent.
    sent: Option<Registered>,
}

/// What it was called when Orbiters last had it: told apart from what is written now.
#[derive(Clone, Default, PartialEq)]
struct Called {
    name: String,
    words: String,
    blanks: Vec<String>,
}

pub struct Sharing {
    id: Id,
    origin: Rect,
    flow: Flow,
    own: Option<Own>,
    came: Option<Came>,
    to: To,
    doc: Document,
    /// What each of its blanks is here.
    blanks: Vec<String>,
    look: document::Look,
    /// What its name and the words about it hold of the person's own.
    written: Vec<Text>,
    /// What it is called while it has no name: its sentence.
    says: String,
    now: Called,
    /// As Orbiters has it, once that is known.
    there: Option<Called>,
    /// The document it is the next version of; none: a new one.
    document: Option<String>,
    item: Option<Item>,
    /// Orbiters was asked who has it.
    asked: bool,
    asking: Job<ForAccount<anyhow::Result<(Item, String)>>>,
    doing: Job<ForAccount<anyhow::Result<Done>>>,
    /// Its public page's address is copied once it is public.
    copies: bool,
    copied: Option<f64>,
    failed: Option<String>,
    query: String,
    /// What was searched as the friends were last put in order, and who was chosen then: they stand first until another search.
    first: Option<(String, BTreeSet<String>)>,
    /// The search has had the focus: typing a name is what the list opens for.
    searched: bool,
    chosen: BTreeMap<String, String>,
    saving: Job<Result<Option<String>, String>>,
    /// What is new in this version, for the store.
    news: String,
    /// Its number in the store, once it has one.
    asset: Option<u64>,
    publishing: Job<ForAccount<Published>>,
    /// What the store says of it.
    about: Job<ForAccount<anyhow::Result<Card>>>,
    /// It is out: whether everyone sees it there.
    out: Option<bool>,
    drawn: Blocks,
}

/// What came of publishing: its number in the store and the document as Orbiters has it, as far as it went.
struct Published {
    asset: Option<u64>,
    sent: Option<Registered>,
    listed: anyhow::Result<bool>,
}

/// Registers the document `text` and puts it in the store with the picture of `flow`.
fn publish(api: &Api, token: &str, text: &str, flow: Option<&Flow>, mut p: Publishing) -> Published {
    let picture = flow.map(super::store::thumbnail).transpose();
    let sent = picture.and_then(|png| {
        p.picture = png;
        api.register_automation(token, text, Use::Store)
    });
    match sent {
        Ok(r) => {
            (p.document, p.release) = (r.document.document_id.clone(), r.document.release);
            let (asset, listed) = api.publish_automation(token, &p);
            Published { asset, sent: Some(r.document), listed }
        }
        Err(e) => Published { asset: p.asset, sent: None, listed: Err(e) },
    }
}

/// What `asked` comes to; `text`: the document, where it is sent first.
fn do_it(api: &Api, token: &str, text: Option<&str>, known: Option<Item>, what: What) -> anyhow::Result<Done> {
    let sent = text.map(|t| api.register_automation(token, t, Use::Share)).transpose()?;
    let (item, sent) = match sent {
        Some(r) => (r.item, Some(r.document)),
        None => (known, None),
    };
    let Some(item) = item else { anyhow::bail!("{}", tr("Orbiters could not complete the request")) };
    let item = match what {
        What::Share(share) => api.share_automation(token, item.id, &share)?,
        What::Unshare(unshare) => api.unshare_automation(token, item.id, &unshare)?,
        What::Send => item,
    };
    Ok(Done { item, sent })
}

pub(super) fn server(cx: &Cx) -> Server {
    if cx.snap.settings.development { Server::Development } else { Server::Production }
}

impl Sharing {
    /// `flow` is to go `to` friends, a file or the store; what leaves is looked over first. Why not, when it cannot.
    pub fn new(serial: u64, origin: Rect, flow: &Flow, own: Option<Own>, came: Option<Came>, to: To) -> Result<Sharing, &'static str> {
        let flows = std::slice::from_ref(flow);
        let name = flow.name.trim();
        let (doc, blanks) = Document::of(flows, name, orbiters_i18n::language().tag(), env!("CARGO_PKG_VERSION"))?;
        // It leaves as the title when no name is written: said of whom it is about as the document says it, never by their name.
        let says = doc.flows("").into_iter().flatten().next().map_or_else(|| tr("Automation").to_string(), |f| flows::plain(&f.sentence()));
        let mine = came.as_ref().filter(|c| c.mine);
        let names = vec![String::new(); blanks.len()];
        let mut s = Sharing {
            id: Id::unique(("automation-share", serial)),
            origin,
            says,
            look: Document::look(flows),
            written: Vec::new(),
            now: Called { name: name.into(), words: String::new(), blanks: names },
            there: None,
            document: mine.map(|c| c.document.clone()),
            asset: mine.and_then(|c| c.asset),
            flow: flow.clone(),
            own,
            came,
            to,
            doc,
            blanks,
            item: None,
            asked: false,
            asking: Job::default(),
            doing: Job::default(),
            copies: false,
            copied: None,
            failed: None,
            query: String::new(),
            first: None,
            searched: false,
            chosen: BTreeMap::new(),
            saving: Job::default(),
            news: String::new(),
            publishing: Job::default(),
            about: Job::default(),
            out: None,
            drawn: Blocks::default(),
        };
        s.look_again();
        Ok(s)
    }

    /// Its name, else as much of its sentence as a name may be long.
    fn title(&self) -> String {
        let name = self.now.name.trim();
        if name.is_empty() { &self.says } else { name }.chars().take(document::TITLE_MOST).collect::<String>().trim().into()
    }

    /// The document as it is sent or written.
    fn text(&self) -> String {
        let mut doc = self.doc.clone();
        (doc.title, doc.description, doc.id) = (self.title(), self.now.words.trim().into(), self.document.clone());
        for (b, name) in self.doc.blanks.iter().zip(&self.now.blanks) {
            doc.call(&b.id, name);
        }
        doc.write()
    }

    fn look_again(&mut self) {
        self.written = [self.now.name.trim(), self.now.words.trim()].into_iter().filter(|t| !t.is_empty()).map(|t| Document::look_at(&self.flow, t)).filter(|t| t.names.is_some() || t.personal).collect();
        // (The title is the flow's own name as a rule: said once.)
        self.written.retain(|t| !self.look.texts.iter().any(|o| o.text == t.text));
    }

    /// A text Orbiters takes no automation with.
    fn refused(&self) -> bool {
        self.look.texts.iter().chain(&self.written).any(|t| t.personal)
    }

    /// Whether someone has it already.
    fn had(&self) -> bool {
        self.item.as_ref().is_some_and(|i| i.public || !i.grants.is_empty())
    }

    /// Whether what Orbiters has is another than what is here.
    fn changed(&self) -> bool {
        self.came.as_ref().filter(|c| c.mine).is_some_and(|c| c.changed(&self.flow)) || self.there.as_ref().is_some_and(|t| *t != self.now)
    }

    /// Someone else made it, and it is still as they did.
    fn made_by(&self) -> Option<&str> {
        self.came.as_ref().filter(|c| !c.mine && !c.changed(&self.flow)).map(|c| if c.by.is_empty() { tr("Someone") } else { &c.by })
    }

    /// Who has it (screenshots, tests).
    pub fn stage(&mut self, item: Item, chosen: &[(&str, &str)]) {
        (self.asked, self.item, self.there) = (true, Some(item), Some(self.now.clone()));
        self.chosen = chosen.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect();
    }

    pub fn stage_blank(&mut self, n: usize, name: &str) {
        self.now.blanks[n] = name.into();
    }

    fn start(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner, what: What) {
        self.failed = None;
        let Some(member) = crate::member::now(server(cx)) else {
            self.failed = Some(tr("Sign in to Orbiters in Settings first.").into());
            return;
        };
        // (Taking it back sends nothing of it.)
        let text = (!matches!(what, What::Unshare(_))).then(|| self.text());
        let known = self.item.clone();
        self.doing = job_for(ctx, owner, move || {
            let (api, token) = member.api();
            do_it(&api, &token, text.as_deref(), known, what)
        });
    }

    /// Follows what Orbiters answered.
    fn follow(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner) {
        if let Some(asset) = self.asset.filter(|_| self.to == To::Store && !self.asked) {
            if let Some(member) = crate::member::reading(server(cx)) {
                self.asked = true;
                self.about = job_for(ctx, owner, move || {
                    let (api, token) = member.api();
                    api.store_automation(&token, asset)
                });
            }
        }
        // (What the store says of it is what whoever finds it there reads: it stays unless it is written anew.)
        if let Some(Ok(card)) = self.about.take().and_then(|a| a.take_for(Some(owner))) {
            if self.now.words.is_empty() {
                self.now.words = card.description;
            }
            if self.now.name.trim() == self.flow.name.trim() && !card.name.is_empty() {
                self.now.name = card.name;
            }
            self.look_again();
        }
        if !self.asked && self.to == To::Friends {
            if let Some(id) = self.document.clone() {
                if let Some(member) = crate::member::reading(server(cx)) {
                    self.asked = true;
                    self.asking = job_for(ctx, owner, move || {
                        let (api, token) = member.api();
                        api.automation(Some(&token), &id)
                    });
                }
            }
        }
        if let Some(answer) = self.asking.take() {
            match answer.take_for(Some(owner)) {
                Some(Ok((item, text))) => self.found(item, &text),
                // Shared with nobody now, or only in the store: nobody has it.
                Some(Err(e)) if shared::not_there(&e) => {}
                Some(Err(e)) => self.failed = Some(e.to_string()),
                None => {}
            }
        }
        if let Some(answer) = self.doing.take() {
            let copies = std::mem::take(&mut self.copies);
            match answer.take_for(Some(owner)) {
                Some(Ok(done)) => {
                    if let Some(sent) = done.sent {
                        self.sent(cx, sent, done.item.mine);
                    }
                    self.chosen.retain(|id, _| !done.item.grants.iter().any(|g| g.vrchat_user_id == *id));
                    if copies && done.item.public {
                        self.copy(ctx, cx, &done.item.document_id);
                    }
                    self.item = Some(done.item);
                }
                Some(Err(e)) if shared::not_yours(&e) => {
                    self.document = None;
                    self.failed = Some(tr("This one belongs to someone else. Press again to share yours as a copy.").into());
                }
                Some(Err(e)) => self.failed = Some(e.to_string()),
                None => {}
            }
        }
        if let Some(done) = self.publishing.take().and_then(|a| a.take_for(Some(owner))) {
            // (A press that is made again goes on from as far as this one came.)
            self.asset = done.asset.or(self.asset);
            if let Some(sent) = done.sent {
                self.sent(cx, sent, true);
            }
            match done.listed {
                Ok(listed) => self.out = Some(listed),
                Err(e) if shared::not_yours(&e) => {
                    self.document = None;
                    self.failed = Some(tr("This one belongs to someone else. Press again to publish yours as one of your own.").into());
                }
                Err(e) => self.failed = Some(e.to_string()),
            }
        }
    }

    /// Puts it in the store, or its next version.
    fn publish(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner) {
        self.failed = None;
        if self.now.words.trim().is_empty() {
            self.failed = Some(tr("Say in a few words what it is for: the store shows them.").into());
            return;
        }
        let Some(member) = crate::member::now(server(cx)) else {
            self.failed = Some(tr("Sign in to Orbiters in Settings first.").into());
            return;
        };
        let text = self.text();
        // Drawn as whoever finds it sees it: what is left out is left out of the picture too.
        let flow = Document::read(text.as_bytes()).ok().and_then(|d| d.flows("").into_iter().next().flatten());
        let p = Publishing { asset: self.asset, name: self.title(), description: self.now.words.trim().into(), changelog: self.news.trim().into(), ..Default::default() };
        self.publishing = job_for(ctx, owner, move || {
            let (api, token) = member.api();
            publish(&api, &token, &text, flow.as_ref(), p)
        });
    }

    /// What Orbiters has of it: who has it, and what it is called there.
    fn found(&mut self, item: Item, text: &str) {
        let mut there = Called { name: item.title.clone(), words: item.description.clone(), blanks: vec![String::new(); self.blanks.len()] };
        if let Ok(doc) = Document::read(text.as_bytes()) {
            let same = doc.blanks.len() == self.doc.blanks.len() && doc.blanks.iter().zip(&self.doc.blanks).all(|(a, b)| a.of == b.of);
            if same {
                there.blanks = doc.blanks.iter().map(|b| b.name.clone()).collect();
            }
        }
        // (What was typed meanwhile stays.)
        if self.now.words.is_empty() && self.now.blanks.iter().all(String::is_empty) {
            (self.now.words, self.now.blanks) = (there.words.clone(), there.blanks.clone());
        }
        // (Called something else here since: that goes with the next version.)
        let renamed = self.came.as_ref().is_some_and(|c| c.was.name.trim() != self.flow.name.trim());
        if self.now.name.trim() == self.flow.name.trim() && !renamed {
            self.now.name.clone_from(&there.name);
        }
        (self.there, self.item) = (Some(there), Some(item));
        self.look_again();
    }

    fn sent(&mut self, cx: &Cx, sent: Registered, mine: bool) {
        self.document = Some(sent.document_id.clone());
        self.there = Some(self.now.clone());
        // Someone else's that is passed on as it is stays theirs: their next version still comes.
        if self.made_by().is_some() {
            return;
        }
        let Some(own) = self.own else { return };
        let was = Document::read(sent.text.as_bytes()).ok().and_then(|d| d.flows("").into_iter().next().flatten());
        let asset = self.asset.or(self.came.as_ref().filter(|c| c.document == sent.document_id).and_then(|c| c.asset));
        let came = Came { own, made_at: 0, document: sent.document_id, release: sent.release, at: 0, mine, asset, by: String::new(), was: Box::new(was.unwrap_or_else(|| self.flow.clone())) };
        cx.ctl.automations(Command::Came { came: came.clone() });
        self.came = Some(came);
    }

    fn copy(&mut self, ctx: &egui::Context, cx: &Cx, document: &str) {
        ctx.copy_text(shared::public_page(document, cx.snap.settings.development));
        self.copied = Some(anim::time(ctx));
    }

    /// The window. Whether it stays.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, owner: &Owner) -> bool {
        let ctx = ui.ctx().clone();
        self.follow(&ctx, cx, owner);
        let mut over = false;
        if let Some(done) = self.saving.take() {
            match done {
                Ok(Some(_)) => over = self.to == To::File,
                // Closed without a name: it can be saved still.
                Ok(None) => {}
                Err(why) => self.failed = Some(why),
            }
        }
        let title = if self.to == To::File {
            tr("Save to a file").to_string()
        } else if self.to == To::Store {
            if self.asset.is_some() { tr("Publish a new version") } else { tr("Publish in the store") }.into()
        } else if self.flow.name.trim().is_empty() {
            tr("Share an automation").into()
        } else {
            orbiters_i18n::tr!("Share “{title}”", title = self.flow.name.trim())
        };
        let sub = match self.made_by() {
            Some(by) if self.to == To::Store => orbiters_i18n::tr!("{name} made it: only they can publish it. Change it first to make it yours.", name = by),
            _ if self.to == To::Store => tr("Whoever finds it there can add it. They get it turned off, and can change theirs.").into(),
            Some(by) if self.to == To::Friends => orbiters_i18n::tr!("{name} made it. You share a copy, as it is now.", name = by),
            _ => tr("As it is now. Whoever adds it gets it turned off, and can change theirs.").into(),
        };
        let id = self.id;
        let glyph = match self.to {
            To::File => icons::FLOPPY_DISK,
            To::Store => icons::STOREFRONT,
            To::Friends => icons::PAPER_PLANE_TILT,
        };
        let response = Dialog::new(id, self.origin, &title).glyph(glyph).subtitle(&sub).width(WIDE).footer(true).show(&ctx, |ui, part| match part {
            Part::Body => self.body(ui, cx, launcher, owner),
            Part::Footer => over |= self.footer(ui, cx, owner),
        });
        if over {
            dialog::close(&ctx, id);
        }
        !response.closed
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, owner: &Owner) {
        let mut sides = Sides::new(ui, look::LEFT);
        // The names given to what is left out stand on its blocks as whoever adds it reads them.
        let key = (&self.now.blanks, self.id);
        sides.left(ui, |ui| {
            let (doc, names) = (&self.doc, &self.now.blanks);
            self.drawn.show(ui, launcher, key, || {
                let mut doc = doc.clone();
                doc.blanks.clone().iter().zip(names).for_each(|(b, name)| doc.call(&b.id, name));
                doc.flows("").into_iter().flatten().collect()
            });
        });
        sides.right(ui, |ui| self.words(ui, cx, launcher, owner));
        sides.done(ui);
    }

    fn words(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, owner: &Owner) {
        let width = ui.available_width();
        if let Some(listed) = self.out {
            let says = if listed { tr("Everyone finds it in the store now.") } else { tr("Members who see the store already find it there. Everyone does once the store opens.") };
            look::line(ui, icons::CHECK, tr("It is published"), Some((says, theme::fg_2())), theme::fg());
            ui.add_space(10.0);
        }
        let mut typed = widgets::text_field(ui, "automation-share-name", &mut self.now.name, &self.says, width, false).changed();
        ui.add_space(8.0);
        typed |= widgets::text_field(ui, "automation-share-words", &mut self.now.words, if self.to == To::Store { tr("What it is for, in a few words") } else { tr("A few words about it (optional)") }, width, false).changed();
        if typed {
            cut(&mut self.now.name, document::TITLE_MOST);
            cut(&mut self.now.words, document::DESCRIPTION_MOST);
            self.look_again();
        }
        if self.to == To::Store && self.asset.is_some() {
            ui.add_space(8.0);
            if widgets::text_field(ui, "automation-share-news", &mut self.news, tr("What is new in this version"), width, false).changed() {
                cut(&mut self.news, NEWS_MOST);
            }
        }
        // What it does to others is read before it goes anywhere: over the rest, never under the fold.
        ui.add_space(8.0);
        look::listens(ui, &self.flow);
        look::notices(ui, &self.flow);
        if !self.blanks.is_empty() {
            heading(ui, tr("Left out, for whoever adds it to choose"));
            para(ui, tr("Yours stay on this computer. Give each a name if you like."), 12.5, theme::fg_3());
            ui.add_space(6.0);
            for (i, own) in self.blanks.iter().enumerate() {
                let of = self.doc.blanks[i].of;
                let (r, _) = ui.allocate_exact_size(vec2(width, 42.0), Sense::hover());
                let left = width * 0.45;
                let mid = r.top() + 20.0;
                widgets::icon(ui.painter(), pos2(r.left() + 10.0, mid), of.map_or(icons::MAGIC_WAND, glyph_of), 16.0, theme::fg_3());
                let shown = widgets::text_truncated(ui.painter(), pos2(r.left() + 30.0, mid), Align2::LEFT_CENTER, &Txt::new(own, 13.5), left - 60.0);
                if shown.width() + 1.0 < widgets::text_size(ui, &Txt::new(own, 13.5)).x {
                    ui.interact(shown, self.id.with(("own", i)), Sense::hover()).on_hover_text(own);
                }
                widgets::icon(ui.painter(), pos2(r.left() + left - 14.0, mid), icons::ARROW_RIGHT, 13.0, theme::fg_4());
                let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(r.left() + left + 6.0, r.top() + 2.0), r.max)).id_salt(("share-blank", i)));
                if widgets::text_field(&mut fu, ("automation-share-blank", i), &mut self.now.blanks[i], of.map_or("", Of::name), width - left - 6.0, false).changed() {
                    cut(&mut self.now.blanks[i], flows::NAME_MOST);
                }
            }
        }
        let goes = &self.look;
        if !goes.worlds.is_empty() || !goes.texts.is_empty() || !goes.parameters.is_empty() || !self.written.is_empty() {
            heading(ui, tr("Goes with it as it is"));
            for w in &goes.worlds {
                look::line(ui, icons::GLOBE, &w.name, None, theme::fg());
            }
            for t in goes.texts.iter().chain(&self.written) {
                let warns = if t.personal && self.to != To::File {
                    Some((tr("Orbiters takes no automation with someone’s VRChat id or a Discord address in a text. Take it out first."), theme::DANGER))
                } else if t.personal || t.names.is_some() {
                    Some((tr("This text names someone or something of yours"), theme::WARN))
                } else {
                    None
                };
                look::line(ui, icons::CHAT_CIRCLE_TEXT, &t.text, warns, theme::fg());
            }
            for p in &goes.parameters {
                look::line(ui, icons::SLIDERS_HORIZONTAL, p, None, theme::fg());
            }
        }
        match self.to {
            To::Friends => self.people(ui, cx, launcher, owner),
            To::Store if cx.snap.account.member.is_none() => signs_in(ui, cx),
            // (What publishing means stands beside its button.)
            To::Store | To::File => {}
        }
        if let Some(why) = &self.failed {
            ui.add_space(12.0);
            para(ui, why, 12.5, theme::DANGER);
        }
        ui.add_space(6.0);
    }

    /// Who has it, and the friends who can get it.
    fn people(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, owner: &Owner) {
        let ctx = ui.ctx().clone();
        let width = ui.available_width();
        if cx.snap.account.member.is_none() {
            signs_in(ui, cx);
            return;
        }
        let busy = self.doing.running();
        let friends: Vec<Friend> = cx.snap.launcher.friends.iter().map(|f| Friend { id: f.id.clone(), name: f.name.clone(), image: Some(f.look.icon.clone()).filter(|i| !i.is_empty()) }).collect();
        let picture = |launcher: &mut launcher::State, id: &str| launcher.face(friends.iter().find(|f| f.id == id).and_then(|f| f.image.as_deref()).unwrap_or_default(), id);
        let mut asks: Option<What> = None;
        if self.asking.running() {
            ui.add_space(14.0);
            crate::pages::sharing::working(ui, tr("Looking up who has it…"));
        }
        if let Some(item) = self.item.clone().filter(|i| i.public || !i.grants.is_empty()) {
            heading(ui, tr("Shared with"));
            let names: Vec<String> = item.grants.iter().map(|g| friends.iter().find(|f| f.id == g.vrchat_user_id).map(|f| f.name.clone()).or(g.display_name.clone()).unwrap_or_else(|| tr("Someone").into())).collect();
            let faces: Vec<_> = item.grants.iter().map(|g| picture(launcher, &g.vrchat_user_id)).collect();
            let mut chips: Vec<Chip> = Vec::new();
            if item.public {
                chips.push(Chip::new(tr("Everyone")).icon(icons::GLOBE).tone(theme::OK).removable(true).enabled(!busy).id_salt("share-public"));
            }
            for ((g, name), face) in item.grants.iter().zip(&names).zip(&faces) {
                chips.push(Chip::new(name).person(face.as_ref()).removable(true).enabled(!busy).id_salt(("share-grant", &g.vrchat_user_id)));
            }
            let first = usize::from(item.public);
            for (n, resp) in lay(ui, chips, usize::MAX).into_iter().enumerate() {
                if let Some((_, line)) = n.checked_sub(first).and_then(|i| standing_lines(&[(Standing::Is(item.grants[i].delivery()), &names[i])]).pop()) {
                    resp.response.on_hover_text(line);
                }
                if resp.removed {
                    asks = Some(What::Unshare(match n.checked_sub(first) {
                        Some(i) => Unshare { recipients: vec![item.grants[i].vrchat_user_id.clone()], ..Default::default() },
                        None => Unshare { public: true, ..Default::default() },
                    }));
                }
            }
            let stands: Vec<(Standing, &str)> = item.grants.iter().zip(&names).map(|(g, n)| (Standing::Is(g.delivery()), n.as_str())).collect();
            for (standing, says) in standing_lines(&stands) {
                ui.add_space(8.0);
                let g = ui.painter().layout_job(Txt::new(&says, 12.0).color(theme::fg_3()).line_height(17.0).job(width - 16.0));
                let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
                let dot = pos2(r.left() + 3.5, r.top() + 8.5);
                if standing == Standing::Is(Delivery::Delivered) {
                    ui.painter().circle_stroke(dot, 3.0, egui::Stroke::new(1.4, standing_color(standing)));
                } else {
                    ui.painter().circle_filled(dot, 3.5, standing_color(standing));
                }
                ui.painter().galley(pos2(r.left() + 16.0, r.top()), g, theme::fg_3());
                if standing == Standing::Is(Delivery::Sent) {
                    ui.add_space(2.0);
                    para(ui, tr("They find it in Automation once their VRChat account is linked to their Orbiters account."), 11.5, theme::fg_4());
                }
            }
            if self.changed() {
                ui.add_space(10.0);
                para(ui, tr("Yours is another now than the one they have. Send your changes, and each of them can update theirs."), 12.5, theme::fg_2());
            }
        }

        heading(ui, tr("Share with friends"));
        let search = widgets::search_field(ui, "automation-share-search", &mut self.query, tr("Search your VRChat friends"), width);
        if !self.searched {
            self.searched = search.has_focus();
            search.request_focus();
        }
        ui.add_space(10.0);
        let without: Vec<Friend> = friends.iter().filter(|f| !self.item.as_ref().is_some_and(|i| i.grants.iter().any(|g| g.vrchat_user_id == f.id))).cloned().collect();
        let mut found = found_friends(&without, &Query::new(&self.query));
        if self.query.trim().is_empty() {
            // Those chosen stay in sight, and none moves as it is pressed.
            if self.first.as_ref().is_none_or(|(q, _)| *q != self.query) {
                self.first = Some((self.query.clone(), self.chosen.keys().cloned().collect()));
            }
            found.sort_by_key(|f| !self.first.as_ref().is_some_and(|(_, first)| first.contains(&f.id)));
        } else {
            self.first = None;
        }
        if friends.is_empty() {
            para(ui, tr("No VRChat friends to show yet. People you befriend in VRChat show up here."), 12.5, theme::fg_3());
        } else if found.is_empty() && !self.query.trim().is_empty() {
            para(ui, &orbiters_i18n::tr!("No friend called \"{name}\".", name = self.query.trim()), 12.5, theme::fg_3());
        } else {
            // (No more faces are asked for than can be in sight.)
            let some = &found[..found.len().min(40)];
            let faces: Vec<_> = some.iter().map(|f| picture(launcher, &f.id)).collect();
            let chips = some.iter().zip(&faces).map(|(f, face)| {
                let on = self.chosen.contains_key(&f.id);
                Chip::new(&f.name).person(face.as_ref()).selected(on).enabled(!busy && (on || self.chosen.len() < FRIENDS_MOST)).id_salt(("share-friend", &f.id))
            });
            let shown = lay(ui, chips.collect(), ROWS);
            let left = found.len() - shown.len();
            let pressed = shown.iter().position(|r| r.pressed);
            if let Some(f) = pressed.map(|n| &found[n]) {
                if self.chosen.remove(&f.id).is_none() {
                    self.chosen.insert(f.id.clone(), f.name.clone());
                }
            }
            if left > 0 {
                ui.add_space(8.0);
                para(ui, &orbiters_i18n::tr!("{count} more: search to find them", count = left), 11.5, theme::fg_4());
            }
        }
        if let Some(what) = asks {
            self.start(&ctx, cx, owner, what);
        }
    }

    /// Its buttons, the first at the right. Whether the window is done with.
    fn footer(&mut self, ui: &mut Ui, cx: &mut Cx, owner: &Owner) -> bool {
        let ctx = ui.ctx().clone();
        let mut over = false;
        if self.to == To::Store {
            return self.store_footer(ui, cx, owner);
        }
        if self.to == To::File {
            let busy = self.saving.running();
            let b = Button::new(tr("Save…")).icon(icons::FLOPPY_DISK).variant(Variant::Primary).enabled(!busy).id_salt("automation-file-save").show(ui);
            if widgets::activated_fresh(&b) && !busy {
                self.save(&ctx);
            }
            over |= widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("automation-share-cancel").show(ui));
            return over;
        }
        let busy = self.doing.running() || self.asking.running();
        let able = !busy && !self.refused() && cx.snap.account.member.is_some();
        let n = self.chosen.len();
        let sends = n == 0 && self.had() && self.changed();
        let label = match n {
            0 if sends => tr("Send your changes").to_string(),
            0 => tr("Share").into(),
            1 => tr("Share with 1 friend").into(),
            _ => orbiters_i18n::tr!("Share with {count} friends", count = n),
        };
        let primary = Button::new(&label).icon(icons::PAPER_PLANE_TILT).variant(Variant::Primary).enabled(able && (n > 0 || sends)).id_salt("automation-share-send").show(ui);
        if widgets::activated_fresh(&primary) && able && (n > 0 || sends) {
            let recipients = self.chosen.iter().map(|(id, name)| Recipient { vrchat_user_id: id.clone(), display_name: name.clone() }).collect();
            self.start(&ctx, cx, owner, if sends { What::Send } else { What::Share(Share { recipients, ..Default::default() }) });
        }
        let now = anim::time(&ctx);
        let copied = self.copied.is_some_and(|at| now - at < COPIED_FOR);
        if let Some(at) = self.copied.filter(|_| copied) {
            crate::pages::frame_in(&ctx, at + COPIED_FOR - now);
        }
        let public = self.item.as_ref().filter(|i| i.public).map(|i| i.document_id.clone());
        let (glyph, says, hint) = match (&public, copied) {
            (_, true) => (icons::CHECK, tr("Link copied"), ""),
            (Some(_), _) => (icons::LINK_SIMPLE, tr("Copy public link"), tr("Copies the address of its page on Orbiters")),
            (None, _) => (icons::GLOBE, tr("Share publicly"), tr("Shares it publicly on Orbiters, then copies the address of its page")),
        };
        let b = Button::new(says).icon(glyph).variant(Variant::Secondary).enabled(if public.is_some() { !busy } else { able }).hint(hint).id_salt("automation-share-public").show(ui);
        if widgets::activated_fresh(&b) {
            match public {
                Some(document) if !copied => self.copy(&ctx, cx, &document),
                None if able => {
                    self.copies = true;
                    self.start(&ctx, cx, owner, What::Share(Share { public: true, ..Default::default() }));
                }
                _ => {}
            }
        }
        if self.doing.running() {
            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            feedback::spinner(ui.painter(), r.center(), 7.0, 2.0, theme::accent());
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let saving = self.saving.running();
            let b = Button::new(tr("Save to a file…")).variant(Variant::Ghost).enabled(!saving).id_salt("automation-share-file").show(ui);
            if widgets::activated_fresh(&b) && !saving {
                self.save(&ctx);
            }
        });
        over
    }

    fn store_footer(&mut self, ui: &mut Ui, cx: &mut Cx, owner: &Owner) -> bool {
        let ctx = ui.ctx().clone();
        let busy = self.publishing.running() || self.about.running();
        if let Some(asset) = self.asset.filter(|_| self.out.is_some()) {
            let b = Button::new(tr("Open on Orbiters")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Primary).id_salt("automation-publish-page").show(ui);
            if widgets::activated_fresh(&b) {
                let opened = crate::controller::open_url(&shared::store_page(asset, cx.snap.settings.development));
                cx.run(&ctx, opened);
            }
            return widgets::activated(&Button::new(tr("Close")).variant(Variant::Ghost).id_salt("automation-share-cancel").show(ui));
        }
        let able = !busy && !self.refused() && cx.snap.account.member.is_some() && self.made_by().is_none();
        let b = Button::new(if self.asset.is_some() { tr("Publish the new version") } else { tr("Publish") }).icon(icons::STOREFRONT).variant(Variant::Primary).enabled(able).id_salt("automation-publish").show(ui);
        if widgets::activated_fresh(&b) && able {
            self.publish(&ctx, cx, owner);
        }
        let over = widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("automation-share-cancel").show(ui));
        if self.publishing.running() {
            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            feedback::spinner(ui.painter(), r.center(), 7.0, 2.0, theme::accent());
        }
        if cx.snap.account.member.is_some() && self.made_by().is_none() {
            // What a press agrees to is read beside it, however long the rest of the window is.
            let says = tr("Everyone can add it for free, and gets your next versions. By publishing it you say that it is yours to publish.");
            let width = ui.available_width();
            let g = ui.painter().layout_job(Txt::new(says, 12.0).color(theme::fg_3()).line_height(16.0).job(width - 24.0));
            let (r, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
            ui.painter().galley(pos2(r.left(), r.center().y - g.size().y * 0.5), g, theme::fg_3());
        }
        over
    }

    fn save(&mut self, ctx: &egui::Context) {
        self.failed = None;
        // (A file is nobody's on Orbiters: added from one, it is a new one.)
        let was = self.document.take();
        let (text, name) = (self.text(), super::travel::file_name(&self.title()));
        self.document = was;
        self.saving = Job::spawn(ctx, move || {
            let Some(path) = rfd::FileDialog::new().set_title(tr("Save to a file")).add_filter(tr("Automations"), &[document::EXTENSION]).set_file_name(&name).save_file() else { return Ok(None) };
            match std::fs::write(&path, text) {
                Ok(()) => Ok(Some(path.display().to_string())),
                Err(e) => Err(orbiters_i18n::tr!("It could not be saved: {why}", why = e)),
            }
        });
    }
}

/// In place of whom it is shared with, while nobody is signed in to Orbiters.
fn signs_in(ui: &mut Ui, cx: &mut Cx) {
    heading(ui, tr("Share with friends"));
    para(ui, tr("Sharing needs your Orbiters account. A file does not."), 12.5, theme::fg_3());
    ui.add_space(8.0);
    let b = Button::new(tr(sign_in_words::SIGN_IN_ORBITERS)).icon(icons::SIGN_IN).variant(Variant::Secondary).size(Size::Sm).id_salt("automation-share-sign-in");
    if widgets::activated(&b.show(ui)) {
        cx.go = Some(Go::Settings("account.orbiters")); // i18n: not shown (a setting's id)
    }
}

fn cut(text: &mut String, most: usize) {
    if let Some((at, _)) = text.char_indices().nth(most) {
        text.truncate(at);
    }
}

/// Chips side by side in at most `rows` rows; what each of those shown says.
fn lay(ui: &mut Ui, chips: Vec<Chip>, rows: usize) -> Vec<widgets::ChipResponse> {
    let width = ui.available_width();
    let widths: Vec<f32> = chips.iter().map(|c| c.width(ui)).collect();
    let (at, _) = widgets::flow(&widths, width, widgets::CHIP_H, 8.0);
    let shown = at.iter().take_while(|o| o.y < rows as f32 * (widgets::CHIP_H + 8.0) - 8.0).count();
    let high = shown.checked_sub(1).map_or(0.0, |n| at[n].y + widgets::CHIP_H);
    let (area, _) = ui.allocate_exact_size(vec2(width, high), Sense::hover());
    let place = |n: usize| Rect::from_min_size(area.min + at[n], vec2(widths[n].min(width), widgets::CHIP_H));
    chips.into_iter().take(shown).enumerate().map(|(n, c)| c.show_at(ui, place(n))).collect()
}

pub(super) fn glyph_of(of: Of) -> &'static str {
    match of {
        Of::Friend => icons::USER,
        Of::Favourites => icons::STAR,
        Of::Avatar | Of::State => icons::PERSON_ARMS_SPREAD,
        Of::Community => icons::USERS,
        Of::Board | Of::Commission => icons::PENCIL_SIMPLE,
        Of::Discord => icons::DISCORD_LOGO,
        Of::Midi => icons::SLIDERS_HORIZONTAL,
        Of::Port | Of::Program => icons::BROADCAST,
        Of::Sound => icons::SPEAKER_HIGH,
    }
}

#[cfg(test)]
#[path = "share_tests.rs"]
mod tests;
