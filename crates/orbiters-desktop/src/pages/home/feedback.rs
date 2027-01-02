//! Tell the Orbiters team: an idea, a problem, or anything else, written in one place ([`orbiters_core::feedback`]). Who will read it is
//! said beside Send before it goes; for an idea that is the person's own switch, on by default. A problem takes the app's last lines
//! along, and what it takes can be read first: the very bytes ([`Sealed`]).

pub mod mine;

use super::super::{Go, Job};
use super::*;
use crate::problem_report::{self, What};
use orbiters_core::diagnostics::prepared::{Prepared, Sealed};
use orbiters_core::diagnostics::send::PICTURE_MOST;
use orbiters_core::feedback::{self, Kind, New, Went};
use orbiters_i18n::tr_n;
use orbiters_ui::widgets::Chip;
use std::hash::Hasher as _;
use std::sync::Arc;

/// A picture the person added: as it goes, and as it shows (made from those very bytes).
#[derive(Clone)]
struct Picture {
    png: Arc<Vec<u8>>,
    texture: egui::TextureHandle,
}

/// A picture file, ready to go: its PNG and its pixels; none when the choosing was given up.
type Picked = Option<Result<(Vec<u8>, egui::ColorImage), ()>>;

/// What a problem's report was made of last, that report, and its words when they show.
struct Made {
    of: u64,
    sealed: Sealed,
    shown: Vec<String>,
}

#[derive(Default)]
pub struct State {
    kind: Kind,
    choice: Option<What>,
    text: String,
    /// The idea's switch, turned off: it starts on for each one written.
    private: bool,
    picture: Option<Picture>,
    picking: Job<Picked>,
    unread: bool,
    /// The app's last lines left out, and what goes being read.
    no_lines: bool,
    reading: bool,
    preparing: Job<(Option<String>, Prepared)>,
    /// What the report is made from, and for whom.
    prepared: Option<(Option<String>, Prepared)>,
    made: Option<Made>,
    sending: Job<Went>,
    /// What became of the last one sent.
    went: Option<Went>,
    /// What went last and under which number: the same again goes under the same.
    tried: Option<(u64, String)>,
    /// Whether Orbiters takes these at their own place, and for whom that was asked.
    open: Option<(String, bool)>,
    asking: Job<(String, bool)>,
    visit: Option<u64>,
    /// What was sent, and the conversation about each.
    pub(super) mine: mine::State,
    /// Reading the lines or asking Orbiters broke: not again on this visit.
    gave_up: bool,
    /// Shown for a picture or a test: nothing is asked of Orbiters, read or sent; who is signed in.
    staged: Option<Option<String>>,
    #[cfg(test)]
    pub(super) sent: Vec<New>,
}

fn hash_of(of: impl std::hash::Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

fn choice_key(what: What) -> &'static str {
    match what {
        What::HearsNot => "does_not_hear",
        What::Menu => "menu_wrong",
        What::Missing => "not_shown",
        What::Slow => "slow",
        What::Closed => "closed",
        What::Other => "other",
    }
}

/// A picture small enough to go: as large as fits.
fn fitting(mut img: image::RgbaImage, most: usize) -> anyhow::Result<(Vec<u8>, image::RgbaImage)> {
    let smaller = |img: &image::RgbaImage, by: f32| {
        let side = |v: u32| ((v as f32 * by) as u32).max(1);
        image::imageops::resize(img, side(img.width()), side(img.height()), image::imageops::FilterType::Triangle)
    };
    let longest = img.width().max(img.height());
    if longest > 1600 {
        img = smaller(&img, 1600.0 / longest as f32);
    }
    loop {
        let png = super::super::groups::art::encode_png(&img)?;
        if png.len() <= most || img.width().max(img.height()) <= 8 {
            return Ok((png, img));
        }
        img = smaller(&img, ((most as f32 / png.len() as f32).sqrt() * 0.95).clamp(0.3, 0.9));
    }
}

fn picked(path: &std::path::Path) -> Result<(Vec<u8>, egui::ColorImage), ()> {
    let (png, img) = super::super::groups::art::load_source(path).and_then(|img| fitting(img, PICTURE_MOST)).map_err(|_| ())?;
    let image = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    Ok((png, image))
}

impl State {
    /// The page opens on this kind (a door of its own).
    pub fn preset(&mut self, kind: Kind) {
        if !self.sending.running() {
            self.kind = kind;
            self.went = None;
        }
    }

    /// Words not sent yet, or on their way.
    pub fn holds(&self) -> bool {
        self.mine.holds() || self.sending.running() || (!matches!(self.went, Some(Went::Sent { .. })) && (!self.text.trim().is_empty() || self.picture.is_some()))
    }

    /// The conversation shown in the page's place.
    pub(super) fn talk(&self) -> Option<u64> {
        self.mine.shown()
    }

    /// The conversation about this one, from its notification.
    pub fn want(&mut self, item: u64) {
        self.mine.want(item);
    }

    /// What was sent, and one of them open (the screenshot review, tests).
    pub fn stage_mine(&mut self, list: feedback::mine::Page, talk: Option<feedback::mine::Talk>) {
        let member = self.staged.clone().flatten();
        self.mine.stage(member.as_deref(), list, talk);
    }

    /// Nothing outside is touched from here on: `member` is signed in, Orbiters takes these when `open`, the report is made of `lines`.
    pub fn stage(&mut self, member: Option<&str>, open: bool, lines: &[(&str, &str)]) {
        let member = member.map(str::to_string);
        self.open = member.clone().map(|m| (m, open));
        self.prepared = Some((member.clone(), Prepared::sample("http://127.0.0.1:1/", lines)));
        self.staged = Some(member);
    }

    /// Filled in as a person would (the screenshot review, tests).
    pub fn stage_words(&mut self, kind: Kind, choice: Option<What>, text: &str, private: bool) {
        (self.kind, self.choice, self.text, self.private) = (kind, choice, text.into(), private);
    }

    pub fn stage_picture(&mut self, ctx: &egui::Context, img: image::RgbaImage) {
        if let Ok((png, img)) = fitting(img, PICTURE_MOST) {
            let image = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            self.picture = Some(Picture { png: Arc::new(png), texture: ctx.load_texture("feedback-picture", image, egui::TextureOptions::LINEAR) });
        }
    }

    pub fn stage_reading(&mut self) {
        self.reading = true;
    }

    pub fn stage_went(&mut self, went: Went) {
        self.went = Some(went);
    }

    #[cfg(test)]
    pub(super) fn made_now(&self) -> Option<Sealed> {
        self.made.as_ref().map(|m| m.sealed.clone())
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    fn member(&self, cx: &Cx) -> Option<String> {
        match &self.staged {
            Some(member) => member.clone(),
            None => cx.snap.account.member.clone(),
        }
    }

    fn alone(&self) -> bool {
        cfg!(test) || self.staged.is_some()
    }

    /// What was asked for arrives, and what the page needs is asked for.
    fn follow(&mut self, ctx: &egui::Context, member: Option<&String>, visit: u64) {
        // What was sent before this visit is not news any more; a sign-in that had ended may be back.
        let opened = self.visit.replace(visit) != Some(visit);
        if opened && self.staged.is_none() && matches!(self.went, Some(Went::Sent { .. } | Went::SignedOut)) {
            self.went = None;
        }
        self.gave_up &= !opened;
        if let Some(found) = self.picking.take().flatten() {
            self.unread = found.is_err();
            if let Ok((png, image)) = found {
                self.picture = Some(Picture { png: Arc::new(png), texture: ctx.load_texture("feedback-picture", image, egui::TextureOptions::LINEAR) });
                self.went = None;
            }
        }
        if self.picking.died() {
            self.unread = true;
        }
        if let Some(went) = self.sending.take() {
            self.answered(went);
        }
        if self.sending.died() {
            self.went = Some(Went::Unreached);
        }
        if let Some((of, prepared)) = self.preparing.take() {
            (self.prepared, self.made) = (Some((of, prepared)), None);
        }
        self.gave_up |= self.preparing.died() | self.asking.died();
        if let Some(open) = self.asking.take() {
            self.open = Some(open);
        }
        if self.alone() {
            return;
        }
        // The lines of now, unless a report is being written: what it says it takes stays what it takes.
        let written = self.holds();
        if opened && !written {
            (self.prepared, self.made) = (None, None);
        }
        // Another person signed in: the report is not made in the first one's name.
        if self.prepared.as_ref().is_some_and(|(of, _)| of.as_ref() != member) && !self.sending.running() {
            (self.prepared, self.made) = (None, None);
        }
        if self.kind == Kind::Problem && self.prepared.is_none() && !self.preparing.running() && !self.gave_up {
            let of = member.cloned();
            self.preparing = Job::spawn(ctx, move || (of, Prepared::now()));
        }
        if self.open.as_ref().is_some_and(|(of, _)| Some(of) != member) || (opened && !written) {
            self.open = None;
        }
        if let (Some(member), None, false) = (member, &self.open, self.asking.running() || self.gave_up) {
            let member = member.clone();
            // Not reached: as closed, and asked again at the next visit.
            self.asking = Job::spawn(ctx, move || {
                let open = feedback::is_open(&member).unwrap_or(false);
                (member, open)
            });
        }
    }

    pub(super) fn answered(&mut self, went: Went) {
        match &went {
            Went::Sent { .. } => {
                (self.text, self.picture, self.choice, self.tried) = (String::new(), None, None, None);
                (self.private, self.reading, self.no_lines, self.unread) = (false, false, false, false);
                self.made = None;
                if self.staged.is_none() {
                    self.prepared = None;
                } else if let Some((_, prepared)) = &mut self.prepared {
                    prepared.sent();
                }
            }
            // Its place may have closed meanwhile.
            Went::Refused(_) if self.staged.is_none() => self.open = None,
            _ => {}
        }
        if matches!(went, Went::Sent { .. }) {
            self.mine.stale();
        }
        self.went = Some(went);
    }

    /// The report as it stands, made again only when something in it changed.
    fn report(&mut self) -> Option<&Made> {
        let words = self.text.trim();
        let of = hash_of((words, self.choice.map(What::key), self.no_lines, self.reading, self.picture.as_ref().map(|p| Arc::as_ptr(&p.png) as usize)));
        if self.made.as_ref().is_none_or(|m| m.of != of) {
            let (_, prepared) = self.prepared.as_mut()?;
            let message = problem_report::message(self.choice.unwrap_or(What::Other), words, "desktop"); // i18n: not shown (the report's words, for who reads it)
            let sealed = prepared.seal(&message, !self.no_lines, self.picture.as_ref().map(|p| p.png.as_slice()));
            let shown = if self.reading { sealed.shown() } else { Vec::new() };
            self.made = Some(Made { of, sealed, shown });
        }
        self.made.as_ref()
    }

    fn send(&mut self, ctx: &egui::Context, member: Option<String>, open: bool) {
        if self.sending.running() {
            return;
        }
        let report = if self.kind == Kind::Problem {
            let Some(sealed) = self.report().map(|m| m.sealed.clone()) else { return };
            if let Some((_, prepared)) = &mut self.prepared {
                prepared.sending(&sealed);
            }
            Some(sealed)
        } else {
            None
        };
        // A picture goes with an idea or a remark only where there is a place for it (it was not offered elsewhere).
        let picture = self.picture.as_ref().filter(|_| report.is_none() && open).map(|p| p.png.clone());
        let mut new = New { kind: self.kind, choice: self.choice.filter(|_| report.is_some()).map(choice_key), text: self.text.clone(), switch: !self.private, picture, report, client_id: String::new() };
        let content = hash_of((new.body(), &member));
        let id = match &self.tried {
            Some((of, id)) if *of == content => id.clone(),
            _ => uuid::Uuid::new_v4().simple().to_string(),
        };
        self.tried = Some((content, id.clone()));
        new.client_id = id;
        self.went = None;
        #[cfg(test)]
        self.sent.push(new.clone());
        if !self.alone() {
            self.sending = Job::spawn(ctx, move || feedback::send(&new, member.as_deref(), open));
        }
    }
}

fn kind_words(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Idea => (icons::LIGHTBULB, tr("Idea")),
        Kind::Problem => (icons::BUG, tr("Problem")),
        Kind::Feedback => (icons::CHAT_CIRCLE_TEXT, tr("Feedback")),
    }
}

/// Lines of text over the width there is.
fn words(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    let lines = ui.painter().layout_job(Txt::new(text, size).color(color).line_height(size * 1.5).job(ui.available_width()));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines.size().y), Sense::hover());
    ui.painter().galley(r.min, lines, color);
}

/// Chips in rows; the one pressed.
pub(super) fn chips(ui: &mut Ui, salt: &str, all: &[(Option<&str>, &str, bool)]) -> Option<usize> {
    let chip = |i: usize| {
        let (glyph, label, selected) = all[i];
        let chip = Chip::new(label).selected(selected).id_salt((salt, i));
        match glyph {
            Some(glyph) => chip.icon(glyph),
            None => chip,
        }
    };
    let widths: Vec<f32> = (0..all.len()).map(|i| chip(i).width(ui)).collect();
    let (at, h) = widgets::flow(&widths, ui.available_width(), widgets::CHIP_H, 8.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let mut pressed = None;
    for (i, at) in at.into_iter().enumerate() {
        if chip(i).show_at(ui, Rect::from_min_size(r.min + at, vec2(widths[i].min(r.width()), widgets::CHIP_H))).pressed {
            pressed = Some(i);
        }
    }
    pressed
}

/// The page.
pub(super) fn page(ui: &mut Ui, cx: &mut Cx, state: &mut State, acts: &mut Vec<Act>) {
    let ctx = ui.ctx().clone();
    let member = state.member(cx);
    state.follow(&ctx, member.as_ref(), cx.visit);
    let alone = state.alone();
    let open = state.open.as_ref().is_some_and(|(of, open)| *open && Some(of) == member.as_ref());
    state.mine.follow(&ctx, member.as_ref(), open, cx.visit, cx.snap.feedback.latest, alone);
    if std::mem::take(&mut state.mine.told) {
        cx.ctl.feedback_read();
    }
    if state.mine.shown().is_some() {
        return mine::talk(ui, cx, &mut state.mine, alone);
    }
    written_page(ui, cx, state, member, open, acts);
    if open {
        mine::list(ui, cx, &mut state.mine, alone);
    }
}

/// What is written to the team: the top of the page.
fn written_page(ui: &mut Ui, cx: &mut Cx, state: &mut State, member: Option<String>, open: bool, acts: &mut Vec<Act>) {
    let ctx = ui.ctx().clone();
    top(ui, cx, tr("Tell the Orbiters team"), tr("An idea, a problem with the app, or anything else you want to say"), acts);
    if let Some(Went::Sent { picture, url }) = state.went.clone() {
        return sent(ui, cx, state, picture, url);
    }
    let sending = state.sending.running();
    let mut go = None;
    let (glyph, _) = kind_words(state.kind);
    let title = match state.kind {
        Kind::Idea => tr("Your idea"),
        Kind::Problem => tr("What went wrong?"),
        Kind::Feedback => tr("What do you want to say?"),
    };
    section(ui, cx, 1, glyph, title, None, |ui| {
        ui.add_space(8.0);
        let kinds = Kind::ALL.map(|kind| {
            let (glyph, words) = kind_words(kind);
            (Some(glyph), words, state.kind == kind)
        });
        if let Some(i) = chips(ui, "feedback-kind", &kinds).filter(|_| !sending) {
            state.kind = Kind::ALL[i];
            state.went = None;
        }
        ui.add_space(12.0);
        ui.add_enabled_ui(!sending, |ui| written(ui, state, open, sending));
        ui.add_space(16.0);
        widgets::separator(ui);
        ui.add_space(14.0);
        footer(ui, &ctx, state, member, open, sending, &mut go);
        ui.add_space(8.0);
    });
    if go.is_some() {
        cx.go = go;
    }
}

/// What the person writes and adds.
fn written(ui: &mut Ui, state: &mut State, open: bool, sending: bool) {
    if state.kind == Kind::Problem {
        let whats = What::ALL.map(|what| (None, tr(what.words()), state.choice == Some(what)));
        if let Some(i) = chips(ui, "feedback-choice", &whats).filter(|_| !sending) {
            state.choice = (state.choice != Some(What::ALL[i])).then_some(What::ALL[i]);
            state.went = None;
        }
        ui.add_space(12.0);
    }
    let hint = match state.kind {
        Kind::Idea => tr("A feature, a fix, anything N4N0 or Orbiters - N4N0 could do better"),
        Kind::Problem => tr("What were you doing, and what happened instead?"),
        Kind::Feedback => tr("What you like, what you don't, a question"),
    };
    let w = ui.available_width();
    egui::Frame::NONE.fill(theme::control()).corner_radius(theme::radius(12.0)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        let edit = egui::TextEdit::multiline(&mut state.text)
            .id_salt("orbiters-home-feedback")
            .hint_text(hint)
            .frame(egui::Frame::NONE)
            .desired_rows(5)
            .desired_width(w - 24.0)
            .char_limit(feedback::TEXT_MOST)
            .font(egui::FontId::proportional(14.0));
        if ui.add(edit).changed() {
            state.went = None;
        }
    });
    // Not from the headset: the file dialog is the desktop's.
    if !super::super::in_dashboard() && (open || state.kind == Kind::Problem) {
        ui.add_space(12.0);
        picture(ui, state);
    }
    if state.kind == Kind::Problem {
        ui.add_space(8.0);
        lines(ui, state);
    }
}

fn picture(ui: &mut Ui, state: &mut State) {
    if let Some(shown) = state.picture.clone() {
        let size = shown.texture.size_vec2();
        let k = (ui.available_width() / size.x).min(360.0 / size.y).min(1.5);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y * k), Sense::hover());
        let at = Rect::from_min_size(r.min, size * k);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().add(RectShape::filled(at, theme::radius(12.0), Color32::WHITE).with_texture(shown.texture.id(), uv));
        ui.add_space(8.0);
        if Button::new(tr("Remove")).icon(icons::TRASH).size(Size::Sm).id_salt("feedback-picture-remove").show(ui).clicked() {
            state.picture = None;
            state.went = None;
        }
        return;
    }
    let choosing = state.picking.running();
    if Button::new(tr("Add a picture")).icon(icons::IMAGE).size(Size::Sm).enabled(!choosing).show(ui).clicked() && !state.alone() {
        state.unread = false;
        let ctx = ui.ctx().clone();
        state.picking = Job::spawn(&ctx, || {
            let path = rfd::FileDialog::new().set_title(tr("Choose a picture")).add_filter(tr("Pictures"), &crate::controller::invite_picture::KINDS).pick_file()?;
            Some(picked(&path))
        });
    }
    if state.unread {
        ui.add_space(6.0);
        words(ui, tr("That picture could not be read."), 12.5, theme::WARN);
    }
}

/// The app's last lines, and what goes, word for word.
fn lines(ui: &mut Ui, state: &mut State) {
    let count = state.prepared.as_ref().map_or(0, |(_, p)| p.lines());
    let mut with = !state.no_lines;
    widgets::field(ui, tr("The app's last lines"), Some(tr("What the app wrote about itself just before, with names and folders hidden. They often show the cause.")), 48.0, |ui| {
        if widgets::toggle(ui, "feedback-lines", &mut with) {
            state.no_lines = !with;
            state.went = None;
        }
    });
    let label = if state.reading {
        tr("Hide what goes").to_string()
    } else if with && count > 0 {
        tr_n("Show what goes ({count} line)", "Show what goes ({count} lines)", count as u64)
    } else {
        tr("Show what goes").to_string()
    };
    let caret = if state.reading { icons::CARET_UP } else { icons::CARET_DOWN };
    if Button::new(&label).icon(caret).size(Size::Sm).id_salt("feedback-reading").show(ui).clicked() {
        state.reading = !state.reading;
    }
    if !state.reading {
        return;
    }
    ui.add_space(10.0);
    let has_picture = state.picture.is_some();
    let Some(made) = state.report() else { return };
    let w = ui.available_width();
    egui::Frame::NONE.fill(theme::control()).corner_radius(theme::radius(12.0)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(w - 24.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        for row in &made.shown {
            words(ui, row, 12.0, theme::fg_2());
        }
        if has_picture {
            words(ui, tr("And your picture, as it shows above."), 12.0, theme::fg_2());
        }
    });
}

/// Who reads it, and Send.
fn footer(ui: &mut Ui, ctx: &egui::Context, state: &mut State, member: Option<String>, open: bool, sending: bool, go: &mut Option<Go>) {
    let problem = state.kind == Kind::Problem;
    let said = match &state.went {
        Some(Went::Unreached) => Some(tr("Orbiters could not be reached. What you wrote is still here.").to_string()),
        Some(Went::Refused(why)) if !why.is_empty() => Some(why.clone()),
        Some(Went::Refused(_)) => Some(tr("Orbiters did not take it. What you wrote is still here.").to_string()),
        Some(Went::SignedOut) => Some(tr("Your sign-in ended. Sign in again, then send it: what you wrote is still here.").to_string()),
        _ => None,
    };
    if let Some(said) = said {
        words(ui, &said, 13.0, theme::WARN);
        ui.add_space(12.0);
    }
    let sign_in = !problem && (member.is_none() || state.went == Some(Went::SignedOut));
    let label = if sign_in {
        tr("Sign in")
    } else if sending {
        tr("Sending…")
    } else if state.went == Some(Went::Unreached) {
        tr("Try again")
    } else {
        tr("Send")
    };
    // Whether Orbiters takes it in its own place decides who reads an idea: it does not go before that is known.
    let known = member.is_none() || state.open.is_some() || state.gave_up || problem;
    let ready = sign_in || (!sending && known && (!state.text.trim().is_empty() || (problem && state.choice.is_some())) && (!problem || state.prepared.is_some()));
    let button = Button::new(label).icon(if sign_in { icons::SIGN_IN } else { icons::PAPER_PLANE_TILT }).variant(Variant::Primary).enabled(ready).id_salt(("feedback-send", sign_in));
    let bw = button.desired_width(ui);

    let switch = state.kind == Kind::Idea && open && !sign_in;
    let who = if sign_in {
        tr("Sign in to your Orbiters account to send it. What you wrote stays here.")
    } else if problem && member.is_none() {
        tr("You're signed out: the team can read it, but can't answer you.")
    } else {
        feedback::who_reads(state.kind, switch && !state.private)
    };
    let left = if switch { 64.0 } else { 28.0 };
    let width = ui.available_width();
    let lines = ui.painter().layout_job(Txt::new(who, 12.5).color(theme::fg_3()).line_height(18.0).job((width - left - bw - 24.0).max(120.0)));
    let text_h = lines.size().y + if switch { 21.0 } else { 0.0 };
    let (row, _) = ui.allocate_exact_size(vec2(width, text_h.max(40.0)), Sense::hover());
    let mut y = row.center().y - text_h * 0.5;
    if switch {
        let mut public = !state.private;
        let mut at = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(row.left(), row.center().y - 14.0), vec2(48.0, 28.0))));
        if widgets::toggle(&mut at, "feedback-public", &mut public) && !sending {
            state.private = !public;
            state.went = None;
        }
        widgets::text(ui.painter(), pos2(row.left() + left, y + 9.0), Align2::LEFT_CENTER, &Txt::new(tr("Public"), 13.5).weight(weight::MEDIUM));
        y += 21.0;
    } else {
        let glyph = if sign_in { icons::SIGN_IN } else { icons::LOCK_SIMPLE };
        widgets::icon(ui.painter(), pos2(row.left() + 8.0, row.center().y), glyph, 16.0, theme::fg_3());
    }
    ui.painter().galley(pos2(row.left() + left, y), lines, theme::fg_3());
    if button.confirm_at(ui, Rect::from_center_size(pos2(row.right() - bw * 0.5, row.center().y), vec2(bw, 40.0))) {
        if sign_in {
            state.went = None;
            *go = Some(Go::Settings("account.orbiters"));
        } else {
            state.send(ctx, member, open);
        }
    }
}

/// Orbiters has it.
fn sent(ui: &mut Ui, cx: &mut Cx, state: &mut State, picture: Option<bool>, url: Option<String>) {
    let mut show = false;
    let mut again = false;
    section(ui, cx, 1, icons::CHECK_CIRCLE, tr("Sent. Thank you!"), None, |ui| {
        ui.add_space(8.0);
        let text = if url.is_some() { tr("It's in the Idea Box now.") } else { tr("The Orbiters team reads every one.") };
        words(ui, text, 13.5, theme::fg_2());
        if picture == Some(false) {
            ui.add_space(6.0);
            words(ui, tr("Your picture could not be kept. The rest arrived."), 13.0, theme::WARN);
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if url.is_some() && !super::super::in_dashboard() {
                show = Button::new(tr("Open")).icon(icons::ARROW_SQUARE_OUT).show(ui).clicked();
            }
            again = Button::new(tr("Write another")).icon(icons::PLUS).show(ui).clicked();
        });
        ui.add_space(8.0);
    });
    if let (true, Some(url)) = (show, url) {
        let opened = crate::controller::open_url(&url);
        cx.run(ui.ctx(), opened);
    }
    if again {
        state.went = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever was chosen goes: made smaller until it fits, its shape kept.
    #[test]
    fn a_picture_is_made_to_fit() {
        let mut n = 7u32;
        let noise = image::RgbaImage::from_fn(900, 600, |_, _| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgba([(n >> 8) as u8, (n >> 16) as u8, (n >> 24) as u8, 255])
        });
        let (png, img) = fitting(noise, 60 * 1024).unwrap();
        assert!(png.len() <= 60 * 1024, "{}", png.len());
        let shape = img.width() as f32 / img.height() as f32;
        assert!(img.width() > 80 && (shape - 1.5).abs() < 0.05, "{}x{}", img.width(), img.height());
        let small = image::RgbaImage::new(40, 30);
        assert_eq!(fitting(small, PICTURE_MOST).unwrap().1.dimensions(), (40, 30), "a small one stays as it is");
    }
}
