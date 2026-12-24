//! Settings' "Database backup" card (batch 1215): a copy of N4N0's local database (each VRChat account's history:
//! friends' presence, visits, people met, videos, avatars worn, imports) made while the app runs, by SQLite itself
//! (`orbiters_core::history_backup`), into a folder the person chooses or Documents › Orbiters › Database backups. The
//! free space is checked before anything is written; the backups there are listed with their date and size. Restoring is
//! by hand (N4N0 quit, a backup's files put back in its history folder), said on the card: the app keeps the database
//! open in several places while it runs, so replacing it under them is not offered.

use super::{section, Cx, Job};
use egui::{pos2, vec2, Align2, Rect, Sense, Ui};
use orbiters_core::history_backup::{self as backup, Backup, Refusal};
use orbiters_core::settings::Settings;
use orbiters_i18n::{tr, tr_n};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size};
use orbiters_ui::{format, icons};
use std::path::PathBuf;

/// Backups listed on the card, the newest first; the others are in the folder.
const LISTED: usize = 5;

/// What a look at the folders found.
#[derive(Clone, Debug, Default)]
struct Look {
    root: PathBuf,
    backups: Vec<Backup>,
    /// What a backup would take, and the free space where it goes.
    need: u64,
    free: Option<u64>,
    stores: usize,
}

#[derive(Default)]
pub struct State {
    look: Option<Look>,
    looking: Job<Look>,
    /// The visit and folder the last look was for.
    looked: Option<(u64, PathBuf)>,
    making: Job<Result<Backup, Refusal>>,
    /// What the last press gave.
    said: Option<Result<Backup, Refusal>>,
    picking: Job<Option<PathBuf>>,
    /// A folder that could not be opened, and why.
    not_opened: Option<String>,
}

/// The folder backups go to.
pub fn root(settings: &Settings) -> PathBuf {
    settings.db_backup_dir.clone().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(backup::default_dir)
}

fn look(root: PathBuf, social: PathBuf) -> Look {
    let stores = backup::stores(&social);
    // The free space of the folder, or of the nearest folder above it that is there.
    let free = root.ancestors().find(|a| a.is_dir()).and_then(orbiters_core::disk::free_space);
    Look { backups: backup::list(&root), need: backup::needed(&stores) + backup::KEEP_FREE, free, stores: stores.len(), root }
}

#[cfg(test)]
fn social() -> PathBuf {
    orbiters_core::paths::test_roots().config.join("social")
}

#[cfg(not(test))]
fn social() -> PathBuf {
    backup::social_dir()
}

pub(super) fn when(at: i64) -> String {
    use time::format_description::well_known::Rfc3339;
    let iso = time::OffsetDateTime::from_unix_timestamp(at).ok().and_then(|t| t.format(&Rfc3339).ok()).unwrap_or_default();
    crate::words::local_time(&iso)
}

fn refusal(r: &Refusal) -> String {
    match r {
        Refusal::Nothing => tr("N4N0 has recorded nothing yet: there is no database to back up.").into(),
        Refusal::Space { need, free } => tr!("Not enough space: the backup needs {need}, the drive has {free} free.", need = format::bytes(*need as f64), free = format::bytes(*free as f64)),
        Refusal::Failed(e) => tr!("The backup could not be made: {error}", error = e),
    }
}

/// The card; whether `draft` changed (its folder).
pub fn card(ui: &mut Ui, cx: &Cx, index: usize, state: &mut State, draft: &mut Settings) -> bool {
    let ctx = ui.ctx().clone();
    let mut apply = false;
    if let Some(chosen) = state.picking.take() {
        if let Some(dir) = chosen {
            draft.db_backup_dir = Some(dir);
            apply = true;
        }
    }
    let root = root(draft);
    if let Some(made) = state.making.take() {
        state.said = Some(made);
        state.looked = None;
    }
    if let Some(l) = state.looking.take() {
        state.look = Some(l);
    }
    // Looked at again on each visit, after a backup and when the folder changes.
    let key = (cx.visit, root.clone());
    if state.looked.as_ref() != Some(&key) && !state.looking.running() {
        state.looked = Some(key);
        let (r, s) = (root.clone(), social());
        state.looking = Job::spawn(&ctx, move || look(r, s));
    }
    let making = state.making.running();
    let look = state.look.as_ref().filter(|l| l.root == root);
    let room = look.is_none_or(|l| l.free.is_none_or(|f| f >= l.need));
    let sub = match look.and_then(|l| l.backups.first()) {
        Some(last) => tr!("Last backup {when}", when = when(last.at)),
        None => tr("Your history of friends, visits and imports, copied while N4N0 runs").into(),
    };
    section(ui, cx, index, icons::CLOCK_COUNTER_CLOCKWISE, tr("Database backup"), Some(&sub), |ui| {
        let about = match look {
            Some(l) if l.stores == 0 => tr("N4N0 has recorded nothing yet: there is no database to back up.").to_string(),
            Some(l) if !room => tr!("Not enough space: the backup needs {need}, the drive has {free} free.", need = format::bytes(l.need as f64), free = format::bytes(l.free.unwrap_or(0) as f64)),
            Some(l) => match l.free {
                Some(f) => tr!("A copy of N4N0's database as it is now, up to {size}. {free} free on that drive.", size = format::bytes((l.need - backup::KEEP_FREE) as f64), free = format::bytes(f as f64)),
                None => tr!("A copy of N4N0's database as it is now, up to {size}.", size = format::bytes((l.need - backup::KEEP_FREE) as f64)),
            },
            None => tr("Checking the space it needs…").to_string(),
        };
        let can = !making && room && look.is_some_and(|l| l.stores > 0);
        widgets::field(ui, tr("Back up now"), Some(&about), 195.0, |ui| {
            let b = Button::new(tr("Back up now")).icon(if making { icons::HOURGLASS_MEDIUM } else { icons::DOWNLOAD_SIMPLE }).size(Size::Sm).enabled(can);
            if b.show(ui).clicked() && can {
                let (r, s) = (root.clone(), social());
                state.said = None;
                state.not_opened = None;
                state.making = Job::spawn(&ctx, move || backup::create(&backup::stores(&s), &r, backup::now_local()));
            }
        });
        // What the last press gave.
        let said = state.not_opened.as_ref().map(|e| (icons::WARNING_CIRCLE, e.clone(), theme::WARN)).or_else(|| {
            state.said.as_ref().map(|said| match said {
                Ok(b) => (icons::CHECK_CIRCLE, tr!("Backed up: {size}, in {folder}", size = format::bytes(b.bytes as f64), folder = format::folder_name(&b.dir)), theme::OK),
                Err(r) => (icons::WARNING_CIRCLE, refusal(r), theme::WARN),
            })
        });
        if let Some((glyph, line, tint)) = said {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
            widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.center().y), glyph, 14.0, tint);
            widgets::text_truncated(ui.painter(), pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(line, 12.0).color(tint), r.width() - 24.0);
        }
        widgets::separator(ui);
        let shown = root.display().to_string();
        widgets::field(ui, tr("Backups folder"), Some(&shown), 250.0, |ui| {
            if Button::new(tr("Change")).icon(icons::FOLDER).size(Size::Sm).id_salt("db-backup-change").show(ui).clicked() && !state.picking.running() {
                let start = root.clone();
                state.picking = Job::spawn(&ctx, move || rfd::FileDialog::new().set_directory(&start).pick_folder());
            }
            ui.add_space(8.0);
            let there = root.is_dir();
            if Button::new(tr("Open folder")).icon(icons::FOLDER_OPEN).size(Size::Sm).id_salt("db-backup-open").enabled(there).show(ui).clicked() && there {
                state.not_opened = crate::controller::open_path(&root).err().map(|e| e.to_string());
            }
        });
        // The backups there, the newest first.
        if let Some(l) = look.filter(|l| !l.backups.is_empty()) {
            for b in l.backups.iter().take(LISTED) {
                if let Some(e) = backup_row(ui, b) {
                    state.not_opened = Some(e);
                }
            }
            if l.backups.len() > LISTED {
                let more = tr_n("{count} more in the folder", "{count} more in the folder", (l.backups.len() - LISTED) as u64);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
                widgets::text(ui.painter(), pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(more, 12.0).color(theme::fg_3()));
            }
        }
        widgets::separator(ui);
        widgets::field(
            ui,
            tr("Restore a backup"),
            Some(tr("By hand, with N4N0 closed: quit it from its tray icon, then copy a backup's files into its history folder, replacing those there. N4N0 reads them at its next start.")),
            220.0,
            |ui| {
                if Button::new(tr("Open the history folder")).icon(icons::FOLDER_OPEN).size(Size::Sm).id_salt("db-backup-history").show(ui).clicked() {
                    let s = social();
                    let _ = std::fs::create_dir_all(&s);
                    state.not_opened = crate::controller::open_path(&s).err().map(|e| e.to_string());
                }
            },
        );
    });
    apply
}

/// One backup: its date, its size, and the way to it. Why Show could not show it.
fn backup_row(ui: &mut Ui, b: &Backup) -> Option<String> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, theme::radius(10.0), theme::white(0.03));
    widgets::icon(p, pos2(r.left() + 18.0, r.center().y), icons::CLOCK_COUNTER_CLOCKWISE, 14.0, theme::fg_3());
    let size = if b.files > 1 { tr_n("{size} · {count} account", "{size} · {count} accounts", b.files as u64).replace("{size}", &format::bytes(b.bytes as f64)) } else { format::bytes(b.bytes as f64) };
    let show = Rect::from_min_size(pos2(r.right() - 84.0, r.center().y - 13.0), vec2(76.0, 26.0));
    let date = widgets::text_truncated(p, pos2(r.left() + 36.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(when(b.at), 12.5).weight(weight::MEDIUM).color(theme::fg_2()), r.width() * 0.5);
    widgets::text_truncated(p, pos2(date.right() + 12.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(size, 12.0).color(theme::fg_3()), (show.left() - date.right() - 20.0).max(0.0));
    let salt = ("db-backup-show", b.dir.to_string_lossy().to_string());
    let pressed = Button::new(tr("Show")).size(Size::Sm).width(show.width()).id_salt(salt).show_at(ui, show).clicked();
    pressed.then(|| super::editor::files::reveal(&b.dir).err().map(|e| e.to_string())).flatten()
}
