//! What the member sent the Orbiters team, and the conversation about each ([`orbiters_core::feedback::mine`]): under the page's card,
//! a list; one pressed shows whole in the page's place. All of it is one member's: with another one signed in it starts anew, and an
//! answer still on its way to the first is let go.

use super::super::super::Job;
use super::*;
use orbiters_core::feedback::mine::{self, Fail, From, Item, Message, Page as Listed, Talk};
use std::collections::BTreeMap;

type Answer<T> = Result<T, Fail>;

/// One conversation: what is known of it, what the person writes in it, and what is under way.
#[derive(Default)]
struct Open {
    talk: Option<Talk>,
    /// Read anew once nothing else of it is under way.
    stale: bool,
    asking: Job<Answer<Talk>>,
    fail: Option<Fail>,
    text: String,
    saying: Job<Answer<Message>>,
    /// What was said last and under which number: the same again goes under the same.
    tried: Option<(u64, String)>,
    /// Orbiters knows it read up to here.
    read: u64,
    reading: Job<(u64, bool)>,
    switching: Job<Answer<Item>>,
    /// The picture that went with it, once asked for.
    picture: Option<egui::TextureHandle>,
    showing: Job<Answer<Option<egui::ColorImage>>>,
    confirming: bool,
    deleting: Job<Answer<()>>,
    /// Why the last thing done here did not happen, and whether it was the message.
    not_done: Option<(Fail, bool)>,
}

impl Open {
    fn busy(&self) -> bool {
        self.saying.running() || self.switching.running() || self.deleting.running()
    }
}

#[derive(Default)]
pub struct State {
    /// Whose all of it is.
    of: Option<String>,
    list: Option<Listed>,
    fail: Option<Fail>,
    /// Whether these come after the ones shown.
    listing: Job<(bool, Answer<Listed>)>,
    stale: bool,
    opens: BTreeMap<u64, Open>,
    shown: Option<u64>,
    /// Asked for by a notification before anybody was known to be signed in.
    wanted: Option<u64>,
    visit: Option<u64>,
    /// The newest of the team's the list was read with.
    latest: u64,
    /// Orbiters was told something is read: what the service shows of it is asked anew.
    pub(super) told: bool,
    #[cfg(test)]
    pub(in super::super) done: Vec<String>,
}

/// The pixels of a picture as Orbiters keeps them.
fn pixels(png: &[u8]) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(4096), Some(4096));
    reader.limits(limits);
    let img = reader.decode().ok()?.into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

impl State {
    /// This conversation, from a notification.
    pub fn want(&mut self, id: u64) {
        self.wanted = Some(id);
    }

    pub(super) fn talks(&self) -> bool {
        self.shown.is_some()
    }

    /// Words not sent yet, or something under way.
    pub(super) fn holds(&self) -> bool {
        self.opens.values().any(|o| o.busy() || !o.text.trim().is_empty())
    }

    pub(super) fn stale(&mut self) {
        self.stale = true;
    }

    pub(super) fn stage(&mut self, member: Option<&str>, list: Listed, talk: Option<Talk>) {
        *self = Self { of: member.map(str::to_string), list: Some(list), ..Self::default() };
        if let Some(talk) = talk {
            self.shown = Some(talk.item.id);
            self.opens.insert(talk.item.id, Open { talk: Some(talk), ..Open::default() });
        }
    }

    #[cfg(test)]
    pub(in super::super) fn write(&mut self, id: u64, text: &str) {
        self.opens.get_mut(&id).unwrap().text = text.into();
    }

    /// Under which number what was said last went.
    #[cfg(test)]
    pub(in super::super) fn number(&self, id: u64) -> Option<String> {
        self.opens[&id].tried.as_ref().map(|(_, number)| number.clone())
    }

    #[cfg(test)]
    pub(in super::super) fn said(&mut self, id: u64, answer: Answer<Message>) {
        if let Some(open) = self.opens.get_mut(&id) {
            open.said(answer);
        }
    }

    /// What is known of an item, newest reading first.
    fn put(&mut self, item: &Item) {
        if let Some(at) = self.list.as_mut().and_then(|l| l.items.iter_mut().find(|i| i.id == item.id)) {
            *at = item.clone();
        }
    }

    fn gone(&mut self, id: u64) {
        self.opens.remove(&id);
        if let Some(list) = &mut self.list {
            list.items.retain(|i| i.id != id);
        }
        if self.shown == Some(id) {
            self.shown = None;
        }
    }

    fn ask_list(&mut self, ctx: &egui::Context, before: Option<u64>) {
        let Some(member) = self.of.clone() else { return };
        self.listing = Job::spawn(ctx, move || (before.is_some(), mine::list(&member, before)));
    }

    /// What was asked for arrives, and what shows is asked for. `alone`: nothing is asked of Orbiters; `latest`: the newest of the
    /// team's the service knows of.
    pub(super) fn follow(&mut self, ctx: &egui::Context, member: Option<&String>, open: bool, visit: u64, latest: u64, alone: bool) {
        if self.of.as_ref() != member {
            *self = Self { of: member.cloned(), wanted: self.wanted, ..Self::default() };
        }
        let opened = self.visit.replace(visit) != Some(visit);
        self.stale |= opened;
        if latest > self.latest {
            (self.latest, self.stale) = (latest, true);
            if let Some(open) = self.shown.and_then(|id| self.opens.get_mut(&id)) {
                open.stale = true;
            }
        }
        if let Some(id) = self.wanted.take_if(|_| member.is_some()) {
            self.show(id);
        }
        if let Some((more, answer)) = self.listing.take() {
            self.listed(more, answer);
        }
        if self.listing.died() {
            self.fail = Some(Fail::Unreached);
        }
        let mut put = Vec::new();
        let mut gone = Vec::new();
        for (id, one) in &mut self.opens {
            if let Some(item) = one.arrived(ctx) {
                put.push(item);
            }
            if one.deleting.take().is_some_and(|went| match went {
                Ok(()) => true,
                Err(fail) => {
                    one.not_done = Some((fail, false));
                    false
                }
            }) {
                gone.push(*id);
            }
            if one.deleting.died() {
                one.not_done = Some((Fail::Unreached, false));
            }
            if let Some((up_to, true)) = one.reading.take() {
                one.read = one.read.max(up_to);
                if let Some(talk) = &mut one.talk {
                    talk.item.unread = false;
                    put.push(talk.item.clone());
                }
                self.told = true;
            }
        }
        for item in &put {
            self.put(item);
        }
        for id in gone {
            self.gone(id);
            self.told = true;
        }
        let Some(member) = member.filter(|_| !alone) else { return };
        if open && self.stale && !self.listing.running() {
            self.stale = false;
            self.ask_list(ctx, None);
        }
        let Some((id, one)) = self.shown.and_then(|id| Some((id, self.opens.get_mut(&id)?))) else { return };
        if one.stale && !one.asking.running() && !one.busy() {
            one.stale = false;
            let member = member.clone();
            one.asking = Job::spawn(ctx, move || mine::talk(&member, id));
        }
        // It is in front of the person: read.
        let last = one.talk.as_ref().filter(|t| t.item.unread).and_then(|t| t.messages.iter().filter(|m| m.from != From::You).map(|m| m.id).max());
        if let Some(up_to) = last.filter(|last| *last > one.read && !one.reading.running() && ctx.input(|i| i.viewport().focused != Some(false))) {
            let member = member.clone();
            // Not reached: at the next opening, which reads it anew.
            one.read = up_to;
            one.reading = Job::spawn(ctx, move || (up_to, mine::read(&member, id, up_to).is_ok()));
        }
    }

    fn listed(&mut self, more: bool, answer: Answer<Listed>) {
        self.fail = None;
        match (answer, &mut self.list) {
            (Ok(page), Some(list)) if more => {
                list.items.retain(|i| page.items.iter().all(|new| new.id != i.id));
                list.items.extend(page.items);
                list.more = page.more;
            }
            (Ok(page), list) => {
                // What was opened further down stays there.
                let last = page.items.last().map(|i| i.id);
                let older = list.take().filter(|_| page.more).map(|l| (l.more, l.items.into_iter().filter(|i| last.is_some_and(|last| i.id < last)).collect::<Vec<_>>()));
                let mut page = page;
                if let Some((more, older)) = older.filter(|(_, older)| !older.is_empty()) {
                    page.items.extend(older);
                    page.more = more;
                }
                *list = Some(page);
            }
            (Err(fail), _) => self.fail = Some(fail),
        }
    }

    fn show(&mut self, id: u64) {
        self.shown = Some(id);
        let open = self.opens.entry(id).or_default();
        (open.stale, open.confirming, open.read) = (true, false, 0);
        if !open.busy() {
            open.not_done = None;
        }
    }
}

impl Open {
    /// What was asked for arrives; the item as it is now, when that came along.
    fn arrived(&mut self, ctx: &egui::Context) -> Option<Item> {
        let mut item = None;
        if let Some(answer) = self.asking.take() {
            self.fail = None;
            match answer {
                Ok(talk) => {
                    // One said meanwhile and not in it yet stays.
                    let said = self.talk.take().into_iter().flat_map(|old| old.messages).filter(|m| talk.messages.iter().all(|new| new.id != m.id && m.id > new.id));
                    let mut talk = talk;
                    talk.messages.extend(said.collect::<Vec<_>>());
                    item = Some(talk.item.clone());
                    self.talk = Some(talk);
                }
                Err(fail) => self.fail = Some(fail),
            }
        }
        if self.asking.died() {
            self.fail = Some(Fail::Unreached);
        }
        if let Some(answer) = self.saying.take() {
            self.said(answer);
        }
        if self.saying.died() {
            self.not_done = Some((Fail::Unreached, true));
        }
        if let Some(answer) = self.switching.take() {
            match answer {
                Ok(new) => {
                    if let Some(talk) = &mut self.talk {
                        talk.item = new.clone();
                    }
                    item = Some(new);
                }
                Err(fail) => self.not_done = Some((fail, false)),
            }
        }
        if self.switching.died() {
            self.not_done = Some((Fail::Unreached, false));
        }
        if let Some(answer) = self.showing.take() {
            match answer {
                Ok(Some(image)) => self.picture = Some(ctx.load_texture("feedback-sent-picture", image, egui::TextureOptions::LINEAR)),
                Ok(None) => self.not_done = Some((Fail::Gone, false)),
                Err(fail) => self.not_done = Some((fail, false)),
            }
        }
        if self.showing.died() {
            self.not_done = Some((Fail::Unreached, false));
        }
        item
    }

    fn said(&mut self, answer: Answer<Message>) {
        match answer {
            Ok(message) => {
                (self.text, self.tried, self.not_done) = (String::new(), None, None);
                if let Some(talk) = self.talk.as_mut().filter(|t| t.messages.iter().all(|m| m.id != message.id)) {
                    talk.messages.push(message);
                    talk.item.answered = false;
                }
            }
            Err(fail) => self.not_done = Some((fail, true)),
        }
    }
}

/// An item's state in a few words, and whether it is the team's news.
fn state_words(item: &Item) -> (String, bool) {
    if item.unread {
        return (tr("New answer").to_string(), true);
    }
    match item.status {
        mine::Status::New if item.answered => (tr("Answered").to_string(), false),
        status => (mine::status_words(item.kind, status, item.done_version.as_deref()), false),
    }
}

/// The first line of what was written, or what was chosen.
fn first_line(item: &Item) -> String {
    let line = item.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    if line.is_empty() { choice_words(item).unwrap_or(kind_words(item.kind).1).to_string() } else { line.to_string() }
}

fn choice_words(item: &Item) -> Option<&'static str> {
    let choice = item.choice.as_deref()?;
    What::ALL.into_iter().find(|what| choice_key(*what) == choice).map(|what| tr(what.words()))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

const ROW: f32 = 60.0;

/// What was sent, newest first.
pub(super) fn list(ui: &mut Ui, cx: &Cx, state: &mut State, alone: bool) {
    let mut show = None;
    let mut more = false;
    let mut again = false;
    section(ui, cx, 2, icons::TRAY, tr("What you sent"), None, |ui| {
        ui.add_space(6.0);
        let now = now_secs();
        if let Some(list) = &state.list {
            if list.items.is_empty() {
                words(ui, tr("Nothing yet. What you send shows here, with the team's answers."), 13.0, theme::fg_3());
                ui.add_space(6.0);
            }
            for item in &list.items {
                let (r, hover, pressed) = press_row(ui, Id::unique(("orbiters-feedback-mine", item.id)), ROW);
                if pressed {
                    show = Some(item.id);
                }
                if ui.is_rect_visible(r) {
                    row(ui, r, hover, item, now);
                }
            }
            if list.more {
                ui.add_space(8.0);
                let button = Button::new(tr("Show more")).icon(icons::CARET_DOWN).size(Size::Sm).enabled(!state.listing.running()).id_salt("feedback-mine-more");
                more = button.show(ui).clicked();
                ui.add_space(6.0);
            }
        } else if state.fail.is_none() {
            words(ui, tr("Loading…"), 13.0, theme::fg_3());
            ui.add_space(6.0);
        }
        if let Some(fail) = &state.fail {
            ui.add_space(6.0);
            words(ui, &mine::fail_words(fail), 13.0, theme::WARN);
            ui.add_space(8.0);
            again = Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).id_salt("feedback-mine-again").show(ui).clicked();
            ui.add_space(6.0);
        }
    });
    if let Some(id) = show {
        state.show(id);
    }
    if more && !alone {
        let last = state.list.as_ref().and_then(|l| l.items.last()).map(|i| i.id);
        state.ask_list(ui.ctx(), last);
    }
    if again {
        state.stale = true;
        ui.ctx().request_repaint();
    }
}

fn row(ui: &Ui, r: Rect, hover: f32, item: &Item, now: u64) {
    let p = ui.painter();
    let (glyph, _) = kind_words(item.kind);
    widgets::icon(p, pos2(r.left() + 10.0, r.center().y), glyph, 18.0, theme::fg_3());
    let (state, news) = state_words(item);
    let mut right = r.right() - 4.0;
    widgets::icon(p, pos2(right - 6.0, r.center().y), icons::CARET_RIGHT, 13.0, theme::mix(theme::fg_4(), theme::fg_2(), hover));
    right -= 24.0;
    if news {
        p.circle_filled(pos2(right - 4.0, r.center().y), 4.0, theme::accent());
        right -= 20.0;
    }
    let left = r.left() + 34.0;
    let line = Txt::new(first_line(item), 14.0).color(theme::fg()).weight(if news { weight::SEMIBOLD } else { weight::MEDIUM });
    widgets::text_truncated(p, pos2(left, r.center().y - 10.0), Align2::LEFT_CENTER, &line, right - left);
    let when = super::super::super::ago(ui.ctx(), item.changed_at.max(item.created_at), now);
    let under = Txt::new(format!("{state} · {when}"), 12.0).color(if news { theme::accent() } else { theme::fg_3() });
    widgets::text_truncated(p, pos2(left, r.center().y + 11.0), Align2::LEFT_CENTER, &under, right - left);
}

/// The item shown, whole.
pub(super) fn talk(ui: &mut Ui, cx: &mut Cx, state: &mut State, alone: bool) {
    let Some(id) = state.shown else { return };
    let member = state.of.clone();
    let known = state.opens.get(&id).and_then(|o| o.talk.as_ref().map(|t| t.item.clone())).or_else(|| state.list.as_ref().and_then(|l| l.items.iter().find(|i| i.id == id).cloned()));
    let now = now_secs();
    let mut back = false;
    super::super::super::block(ui, cx, 0, 100.0, |ui, rect| {
        let button = Button::new(tr("Back")).icon(icons::ARROW_LEFT).variant(Variant::Ghost).size(Size::Sm).id_salt("feedback-talk-back");
        let w = button.desired_width(ui);
        back = button.show_at(ui, Rect::from_min_size(rect.min, vec2(w, 32.0))).clicked();
        let title = known.as_ref().map_or(tr("What you sent"), |item| kind_words(item.kind).1);
        let sub = known.as_ref().map(|item| {
            let status = mine::status_words(item.kind, item.status, item.done_version.as_deref());
            format!("{status} · {}", super::super::super::ago(ui.ctx(), item.created_at, now))
        });
        super::super::super::heading(ui, Rect::from_min_max(pos2(rect.left(), rect.top() + 44.0), rect.max), title, sub.as_deref());
    });
    // The page's own Escape goes to Home: from here it goes to the list.
    back |= ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    if back {
        state.shown = None;
        if state.opens.get(&id).is_some_and(|o| o.fail == Some(Fail::Gone)) {
            state.gone(id);
        }
        return;
    }
    let one = state.opens.entry(id).or_default();
    let mut again = false;
    let Some(talk) = one.talk.clone() else {
        section(ui, cx, 1, icons::CHAT_CIRCLE_TEXT, tr("What you wrote"), None, |ui| {
            ui.add_space(6.0);
            match &one.fail {
                None => words(ui, tr("Loading…"), 13.0, theme::fg_3()),
                Some(fail) => {
                    words(ui, &mine::fail_words(fail), 13.0, theme::WARN);
                    if *fail != Fail::Gone {
                        ui.add_space(8.0);
                        again = Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).id_salt("feedback-talk-again").show(ui).clicked();
                    }
                }
            }
            ui.add_space(8.0);
        });
        one.stale |= again;
        return;
    };
    let mut asked = Vec::new();
    section(ui, cx, 1, kind_words(talk.item.kind).0, tr("What you wrote"), None, |ui| {
        ui.add_space(8.0);
        written(ui, one, &talk.item, &mut asked);
        ui.add_space(8.0);
    });
    section(ui, cx, 2, icons::CHAT_CIRCLE_TEXT, tr("The conversation"), None, |ui| {
        ui.add_space(8.0);
        messages(ui, &talk, now);
        if let Some(fail) = &one.fail {
            words(ui, &mine::fail_words(fail), 13.0, theme::WARN);
            ui.add_space(12.0);
        }
        answer(ui, one, &mut asked);
        ui.add_space(8.0);
    });
    section(ui, cx, 3, icons::TRASH, tr("Delete it"), None, |ui| {
        ui.add_space(8.0);
        delete(ui, one, &talk.item, &mut asked);
        ui.add_space(8.0);
    });
    for ask in asked {
        run(ui.ctx(), one, &talk.item, ask, member.as_deref(), alone, cx);
        #[cfg(test)]
        state.done.push(format!("{ask:?} {id}"));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Say,
    Public(bool),
    Picture,
    Open,
    Delete,
}

/// The person's own words, and what goes with them.
fn written(ui: &mut Ui, one: &mut Open, item: &Item, asked: &mut Vec<Ask>) {
    if let Some(choice) = choice_words(item) {
        words(ui, choice, 13.0, theme::fg_3());
        ui.add_space(6.0);
    }
    if !item.text.trim().is_empty() {
        words(ui, item.text.trim(), 14.5, theme::fg());
    }
    if item.has_report {
        ui.add_space(10.0);
        words(ui, tr("The app's last lines went with it."), 12.5, theme::fg_3());
    }
    if let Some(texture) = &one.picture {
        ui.add_space(12.0);
        let size = texture.size_vec2();
        let size = size * (ui.available_width() / size.x).min(360.0 / size.y).min(1.5);
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().add(RectShape::filled(r, theme::radius(12.0), Color32::WHITE).with_texture(texture.id(), uv));
    } else if item.has_picture {
        ui.add_space(12.0);
        if Button::new(tr("Show the picture")).icon(icons::IMAGE).size(Size::Sm).enabled(!one.showing.running()).id_salt("feedback-talk-picture").show(ui).clicked() {
            asked.push(Ask::Picture);
        }
    }
    if item.kind == Kind::Idea {
        ui.add_space(16.0);
        widgets::separator(ui);
        ui.add_space(8.0);
        if item.withdrawn {
            words(ui, tr("The team took it out of the Idea Box: only you and the team can read it."), 12.5, theme::fg_3());
        } else {
            let mut public = item.public;
            let idle = !one.busy();
            widgets::field(ui, tr("Public"), Some(feedback::who_reads(Kind::Idea, item.public)), 48.0, |ui| {
                if widgets::toggle(ui, "feedback-talk-public", &mut public) && idle {
                    asked.push(Ask::Public(public));
                }
            });
            if item.public && item.public_url.is_some() && !super::super::super::in_dashboard() {
                ui.add_space(8.0);
                if Button::new(tr("Open in the Idea Box")).icon(icons::ARROW_SQUARE_OUT).size(Size::Sm).id_salt("feedback-talk-open").show(ui).clicked() {
                    asked.push(Ask::Open);
                }
            }
        }
    }
    if let Some((fail, false)) = &one.not_done {
        ui.add_space(10.0);
        words(ui, &mine::fail_words(fail), 13.0, theme::WARN);
    }
}

/// What was said since, oldest first.
fn messages(ui: &mut Ui, talk: &Talk, now: u64) {
    if talk.messages.is_empty() {
        words(ui, tr("The team reads it, and answers here when there is something to say."), 13.0, theme::fg_3());
        ui.add_space(14.0);
    }
    for message in &talk.messages {
        let when = super::super::super::ago(ui.ctx(), message.created_at, now);
        if message.from == From::Status {
            let status = mine::status_words(talk.item.kind, message.status, message.done_version.as_deref());
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.center().y), icons::CHECK_CIRCLE, 15.0, theme::fg_3());
            let line = Txt::new(format!("{status} · {when}"), 13.0).color(theme::fg_2());
            widgets::text_truncated(ui.painter(), pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, &line, r.width() - 24.0);
            ui.add_space(14.0);
            continue;
        }
        let team = message.from == From::Team;
        let who = if team { tr("Orbiters team") } else { tr("You") };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let name = widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(who, 13.0).weight(weight::SEMIBOLD).color(if team { theme::accent() } else { theme::fg() }));
        widgets::text(ui.painter(), pos2(name.right() + 8.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(when, 12.0).color(theme::fg_4()));
        ui.add_space(2.0);
        words(ui, &message.text, 14.0, theme::fg_2());
        ui.add_space(14.0);
    }
}

fn answer(ui: &mut Ui, one: &mut Open, asked: &mut Vec<Ask>) {
    let saying = one.saying.running();
    let w = ui.available_width();
    ui.add_enabled_ui(!saying, |ui| {
        egui::Frame::NONE.fill(theme::control()).corner_radius(theme::radius(12.0)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            let edit = egui::TextEdit::multiline(&mut one.text)
                .id_salt("orbiters-feedback-answer")
                .hint_text(tr("Write to the team"))
                .frame(egui::Frame::NONE)
                .desired_rows(3)
                .desired_width(w - 24.0)
                .char_limit(feedback::TEXT_MOST)
                .font(egui::FontId::proportional(14.0));
            if ui.add(edit).changed() && one.not_done.as_ref().is_some_and(|(_, message)| *message) {
                one.not_done = None;
            }
        });
    });
    if let Some((fail, true)) = &one.not_done {
        ui.add_space(10.0);
        words(ui, &mine::fail_words(fail), 13.0, theme::WARN);
        ui.add_space(4.0);
        words(ui, tr("What you wrote is still here."), 13.0, theme::fg_3());
    }
    ui.add_space(12.0);
    let label = if saying { tr("Sending…") } else { tr("Send") };
    let ready = !one.busy() && !one.text.trim().is_empty();
    if Button::new(label).icon(icons::PAPER_PLANE_TILT).variant(Variant::Primary).enabled(ready).id_salt("feedback-answer-send").confirm(ui) {
        asked.push(Ask::Say);
    }
}

fn delete(ui: &mut Ui, one: &mut Open, item: &Item, asked: &mut Vec<Ask>) {
    let what = if item.public {
        tr("For good, for you and for the team: what you wrote, the picture and the conversation. It leaves the Idea Box too, with its comments.")
    } else {
        tr("For good, for you and for the team: what you wrote, the picture, the app's lines and the conversation.")
    };
    words(ui, what, 13.0, theme::fg_3());
    ui.add_space(12.0);
    let deleting = one.deleting.running();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let label = match (deleting, one.confirming) {
            (true, _) => tr("Deleting…"),
            (_, true) => tr("Delete it?"),
            _ => tr("Delete"),
        };
        if Button::new(label).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).enabled(!one.busy()).id_salt("feedback-delete").confirm(ui) {
            if one.confirming {
                asked.push(Ask::Delete);
            } else {
                one.confirming = true;
            }
        }
        if one.confirming && !deleting && Button::new(tr("Keep it")).size(Size::Sm).id_salt("feedback-keep").show(ui).clicked() {
            one.confirming = false;
        }
    });
}

/// Does what was pressed; `alone`: nothing leaves this computer.
fn run(ctx: &egui::Context, one: &mut Open, item: &Item, ask: Ask, member: Option<&str>, alone: bool, cx: &mut Cx) {
    let (Some(member), id) = (member.map(str::to_string), item.id) else { return };
    one.not_done = None;
    match ask {
        Ask::Say => {
            let text = one.text.trim().to_string();
            let of = hash_of(&text);
            let client_id = match &one.tried {
                Some((was, id)) if *was == of => id.clone(),
                _ => uuid::Uuid::new_v4().simple().to_string(),
            };
            one.tried = Some((of, client_id.clone()));
            if !alone {
                one.saying = Job::spawn(ctx, move || mine::say(&member, id, &text, &client_id));
            }
        }
        Ask::Public(public) if !alone => one.switching = Job::spawn(ctx, move || mine::set_public(&member, id, public)),
        Ask::Picture if !alone => one.showing = Job::spawn(ctx, move || mine::picture(&member, id).map(|png| pixels(&png))),
        Ask::Delete => {
            one.confirming = false;
            if !alone {
                one.deleting = Job::spawn(ctx, move || mine::delete(&member, id));
            }
        }
        Ask::Open if !alone => {
            if let Some(url) = &item.public_url {
                let opened = crate::controller::open_url(url);
                cx.run(ctx, opened);
            }
        }
        _ => {}
    }
}
