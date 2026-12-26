//! Home's "Import database" cards (batch 1214, owner: "auto-detect if the user has VRCX, VRCNext or VRCX-0 … show an
//! 'Import database' card for each of them in the Home tab"): one compact row a recorder, in the Free space tile's
//! shape, saying what its database holds for the account (friends, dates) with one button; while it imports, how far it
//! is; when done, what came in, until it is closed (then it does not come back unless the database grows notably).
//! The work is the service's (`controller/db_import.rs`); nothing here reads a database.

use super::Cx;
use crate::controller::vrchat_cache::bytes_said;
use crate::parts::db_import::{Ask, Card, CardState, Imported, No, Tool, Why};
use crate::parts::other_tools::name;
use crate::presence_heatmap_ui::fmt_date;
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_i18n::{tr, tr_n_grouped};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

const HEIGHT: f32 = 60.0;
/// Between two of the cards: they read as one list, the section's gap stays around it.
const ROW_GAP: f32 = 8.0;

/// Asks the service to look for the recorders (a few counts each, on its own thread) once a window for each account on
/// show: none is known before the friends list comes, and another account has other databases.
pub fn ensure_looked(ctx: &egui::Context, ctl: &crate::backend::Ctl, account: Option<&str>) {
    let Some(account) = account else { return };
    let asked = Id::unique("home-db-import-asked");
    if ctx.data(|d| d.get_temp::<String>(asked)).as_deref() != Some(account) {
        ctx.data_mut(|d| d.insert_temp(asked, account.to_string()));
        ctl.db_import(Ask::Look);
    }
}

/// The cards, one list of rows 8 points apart (`index`: the first one's entrance step). Returns how many were drawn.
pub fn cards(ui: &mut Ui, cx: &mut Cx, index: usize) -> usize {
    let account = crate::controller::social::any_account_of(cx.snap);
    ensure_looked(ui.ctx(), &cx.ctl, account);
    let shown = &cx.snap.db_import;
    let cards = of(cx.snap);
    let Some(account) = account.filter(|_| !cards.is_empty()) else { return 0 };
    for (i, c) in cards.iter().enumerate() {
        if i > 0 {
            ui.add_space(ROW_GAP - ui.spacing().item_spacing.y);
        }
        card(ui, cx, index + i, name(&shown.called, c.tool), c, account);
    }
    cards.len()
}

/// The cards of the account on show. Another one's are not shown while the look for this one is under way.
pub fn of(snap: &crate::controller::Snapshot) -> &[Card] {
    let account = crate::controller::social::any_account_of(snap);
    if account.is_some() && snap.db_import.is_of(account) { &snap.db_import.cards } else { &[] }
}

/// "From 3 Mar 2023 to 12 Dec 2026", or nothing when the dates are not known.
fn span(first: i64, last: i64) -> Option<String> {
    (first > 0 && last >= first).then(|| tr!("from {first} to {last}", first = fmt_date(first), last = fmt_date(last)))
}

/// What a database held, in words: whose activity (or who was met, of a tool that does not follow the friends) and which visits, whichever there are,
/// and from when to when.
fn held(tool: Tool, people: u64, visits: u64, rows: u64, first: i64, last: i64) -> String {
    let what = if tool.import_only() && !tool.keeps_friends() {
        tr_n_grouped("{count} person", "{count} people", people)
    } else {
        tr_n_grouped("{count} friend's activity", "{count} friends' activity", people)
    };
    let went = tr_n_grouped("{count} visit", "{count} visits", visits);
    let what = match (people, visits) {
        (0, 0) => tr_n_grouped("{count} record", "{count} records", rows),
        (0, _) => went,
        (_, 0) => what,
        _ => tr!("{what} and {visits}", what = what, visits = went),
    };
    match span(first, last) {
        Some(span) => tr!("{what}, {span}", what = what, span = span),
        None => what,
    }
}

/// People the tool wrote without an id: how many meetings stayed out.
pub fn nameless(n: u64) -> Option<String> {
    (n > 0).then(|| tr_n_grouped("Left out: {count} meeting its tool kept by name only.", "Left out: {count} meetings its tool kept by name only.", n))
}

/// What does not say whose it is: how much stayed out.
pub fn unsaid(n: u64) -> Option<String> {
    (n > 0).then(|| tr_n_grouped("Left out: {count} entry that does not say whose it is.", "Left out: {count} entries that do not say whose they are.", n))
}

/// Asks whether a database that does not say whose it is belongs into the history on show (`name`: that account's).
pub fn whose(app: &str, name: Option<&str>) -> String {
    match name {
        Some(name) => tr!("Nothing in this {app} database says whose it is. Add it to {name}'s history?", app = app, name = name),
        None => tr!("Nothing in this {app} database says whose it is. Add it to your history?", app = app),
    }
}

pub fn came_in(tool: Tool, i: &Imported) -> String {
    held(tool, i.people, i.visits, i.rows, i.first_at, i.last_at)
}

/// Why nothing of a file is imported.
pub fn refusal(no: No) -> String {
    match no {
        No::NotOne => tr("Not imported: it is not a database").into(),
        No::Damaged => tr("Not imported: this database is damaged").into(),
        No::Unknown => tr("Not imported: N4N0 does not know the tool this database is from").into(),
        No::NamesOnly => tr("Not imported: its tool keeps names without VRChat's ids, so two people of one name could not be told apart").into(),
        No::Theirs(of) => tr!("Not imported: {app}'s database is only read where {app} keeps it", app = orbiters_core::history_import::app_name(of)),
        No::OtherAccount => tr("Not imported: it is another VRChat account's").into(),
        No::Unsaid(_) => tr("Not imported: nothing in it says whose it is").into(),
        No::TooMuch => tr("Not imported: it holds more than N4N0 reads from one file").into(),
        No::Gone => tr("The last import stopped part way, and N4N0's copy of its file is gone. Choose the file again.").into(),
        No::Nothing => tr("Nothing to import: it is empty").into(),
        No::Space(needed) => tr!("Stopped: it needs {size} free on this drive", size = bytes_said(needed)),
        No::Unreadable | No::Stopped => tr("Stopped: its database could not be read. Close it, then try again").into(),
    }
}

/// Why an import stopped.
pub fn stopped(why: Why) -> String {
    match why {
        Why::NoRoom(needed) => refusal(No::Space(needed)),
        Why::Unreadable => refusal(No::Unreadable),
        Why::Store => tr("Stopped: the history could not be written. Try again").into(),
        Why::Refused(no) => refusal(no),
        Why::OtherShown => tr("Nothing imported: another VRChat account came on show meanwhile. Choose the file again for this one.").into(),
    }
}

/// How far an import is: rows written, of all.
pub fn importing(done: u64, total: u64) -> String {
    if total == 0 || done == total {
        return tr("Waiting for the import before it…").into();
    }
    tr!("Importing… {percent}% · {done} of {total} records", percent = done * 100 / total, done = orbiters_i18n::grouped(done), total = orbiters_i18n::grouped(total))
}

/// What the card says under its title.
pub fn line(tool: Tool, state: &CardState) -> String {
    match state {
        CardState::Offer { preview, room, needed } => {
            if !room {
                return tr!("Needs {size} free on this drive", size = bytes_said(*needed));
            }
            held(tool, preview.people, preview.visits, preview.rows, preview.first_at, preview.last_at)
        }
        CardState::Importing { done, total } => importing(*done, *total),
        CardState::Done { imported } => tr!("Imported {what}", what = came_in(tool, imported)),
        CardState::Failed { why } => stopped(*why),
    }
}

fn title(app: &str, state: &CardState) -> String {
    match state {
        CardState::Done { .. } => tr!("{app} imported", app = app),
        _ => tr!("Import from {app}", app = app),
    }
}

fn card(ui: &mut Ui, cx: &mut Cx, index: usize, app: &str, c: &Card, account: &str) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, HEIGHT), Sense::hover());
    let (rect, alpha) = super::entering(ui, cx, index, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, rect, 14.0, theme::surface());
    let (icon, tint) = match c.state {
        CardState::Done { .. } => (icons::CHECK_CIRCLE, theme::OK),
        CardState::Failed { .. } => (icons::WARNING_CIRCLE, theme::WARN),
        _ => (icons::DOWNLOAD_SIMPLE, theme::BLUE),
    };
    let chip = Rect::from_min_size(pos2(rect.left() + 12.0, rect.center().y - 16.0), vec2(32.0, 32.0));
    p.rect_filled(chip, theme::radius(10.0), theme::alpha(tint, 0.12));
    widgets::icon(&p, chip.center(), icon, 15.0, tint);
    // The button first: the words get what is left.
    let salt = ("home-db-import", c.tool.key());
    let import = || Ask::Import { tool: c.tool, account: account.to_string() };
    let button = match &c.state {
        CardState::Offer { room, .. } => Some((Button::new(tr("Import database")).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Secondary).enabled(*room), import())),
        CardState::Failed { .. } => Some((Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary), import())),
        CardState::Done { .. } => Some((Button::new(tr("Close")).variant(Variant::Ghost), Ask::Close { tool: c.tool, account: account.to_string() })),
        CardState::Importing { .. } => None,
    };
    let mut x = rect.right() - 12.0;
    if let Some((button, ask)) = button {
        let button = button.size(Size::Sm).id_salt(salt);
        let bw = button.desired_width(ui);
        x -= bw;
        if widgets::activated(&button.show_at(ui, Rect::from_min_size(pos2(x, rect.center().y - 16.0), vec2(bw, 32.0)))) {
            cx.ctl.db_import(ask);
        }
        x -= 12.0;
    }
    let room = x - chip.right() - 12.0;
    let head = Txt::new(title(app, &c.state), 14.0).weight(weight::SEMIBOLD);
    widgets::text_truncated(&p, pos2(chip.right() + 12.0, rect.center().y - 9.0), Align2::LEFT_CENTER, &head, room);
    widgets::text_truncated(&p, pos2(chip.right() + 12.0, rect.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(line(c.tool, &c.state), 12.0).color(theme::fg_3()), room);
    if let CardState::Importing { done, total } = c.state {
        // A thin bar along the bottom, inside the card's corners.
        let track = Rect::from_min_max(pos2(chip.right() + 12.0, rect.bottom() - 9.0), pos2(rect.right() - 16.0, rect.bottom() - 6.0));
        p.rect_filled(track, theme::radius(1.5), theme::white(0.07));
        if total > 0 {
            let f = (done as f32 / total as f32).clamp(0.0, 1.0);
            p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * f, track.height())), theme::radius(1.5), theme::accent());
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
}
