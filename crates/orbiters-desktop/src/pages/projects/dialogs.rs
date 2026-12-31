//! The page's dialogs, each growing out of what opened it ([`orbiters_ui::dialog`]): the package repositories, a new
//! project (from a template or a copy), and Capture's way of putting N4N0 on an avatar (the avatar, the project copy
//! when there are several, then the setup's steps until Unity confirms). The steps of one flow stay in one dialog,
//! which follows their height and slides each step in.

use orbiters_core::locks::*;
use orbiters_i18n::{mark, tr, tr_n};
use super::art::{self, glyph};
use super::state::{server, Modal, Outcome, State};
use super::ui::errors;
use crate::pages::{Cx, Go};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_projects::{avatars::Avatar, discovery::Project, setup, templates, vpm};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::dialog::{Dialog, Part};
use orbiters_ui::layout;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Tone, Variant};
use orbiters_ui::{feedback, format, icons};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub fn modals(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let Some(modal) = state.modal.clone() else { return };
    let ctx = ui.ctx().clone();
    let id = state.dialog_id();
    let nano = state.flow.as_ref().map(|f| !f.packages_only).or(state.pending.as_ref().map(|p| p.2)).unwrap_or(true);
    let names = state.flow.as_ref().map(|f| (f.avatar.name.clone(), f.project.name.clone())).or(state.pending.as_ref().map(|p| (p.1.clone(), p.0.clone())));
    let (glyph, title, subtitle, width) = match &modal {
        Modal::Repos => (icons::STACK, tr("Package repositories").to_string(), tr("VCC's and ALCOM's, and your own: what you change here stays in Orbiters").to_string(), 620.0),
        Modal::New => (glyph::FOLDER_PLUS, tr("New Unity project").into(), tr("From a VRChat template, or a copy of one of your projects").into(), 640.0),
        Modal::Avatars => (
            icons::N4N0_MARK,
            tr("Add N4N0 to your avatar").into(),
            if state.asked_add.is_some() && state.preselected.is_none() && !state.scanning() {
                // Asked from the camera and the avatar worn is in none of the listed projects (batch 1209).
                tr("The avatar you wear is not in your Unity projects here: pick the one to add N4N0 to").into()
            } else {
                tr("Pick the avatar you capture with: Unity asks you to confirm before anything changes").into()
            },
            720.0,
        ),
        Modal::ChooseProject(id) => {
            let subtitle = match state.copies(id).first().map(|(_, a)| a.name.clone()) {
                Some(name) => tr!("{name} is saved in more than one project or scene", name = name),
                None => tr("This avatar is saved in more than one project or scene").to_string(),
            };
            (icons::N4N0_MARK, tr("Which copy gets N4N0?").into(), subtitle, 620.0)
        }
        Modal::Setup if updating(state).is_some() => (
            icons::CLOUD_ARROW_UP,
            updating(state).map(|u| tr!("Update {asset} on your avatar", asset = u.name)).unwrap_or_default(),
            names.map(|(a, p)| tr!("{avatar} in {project}", avatar = a, project = p)).unwrap_or_default(),
            580.0,
        ),
        Modal::Setup => (
            if nano { icons::N4N0_MARK } else { icons::PERSON },
            if nano { tr("Add N4N0 to your avatar").into() } else { tr("Add My Avatar").into() },
            names.map(|(a, p)| tr!("{avatar} in {project}", avatar = a, project = p)).unwrap_or_default(),
            580.0,
        ),
        Modal::Duplicate(path) => {
            let subtitle = match state.scan.projects.iter().find(|p| &p.path == path).map(|p| p.name.clone()) {
                Some(name) => tr!("A copy of {name}, beside it or anywhere you choose", name = name),
                None => tr("A copy of the project, beside it or anywhere you choose").to_string(),
            };
            (icons::COPY, tr("Duplicate the project").into(), subtitle, 600.0)
        }
        Modal::Conflict => {
            let (t, s) = super::conflict::head(state);
            (glyph::PACKAGE, t, s, 620.0)
        }
        Modal::Unity6(path) => {
            let (t, s) = super::unity6_sheet::head(state, path);
            (icons::CUBE, t, s, 720.0)
        }
    };
    let step = match &modal {
        Modal::Repos => 0,
        Modal::New => 1,
        Modal::Avatars => 2,
        Modal::ChooseProject(_) => 3,
        Modal::Setup => 4,
        Modal::Duplicate(_) => 5,
        Modal::Conflict => 6,
        Modal::Unity6(_) => 7 + state.u6.sheet.step as usize,
    };
    let creating = matches!(modal, Modal::New | Modal::Duplicate(_)) && state.running() || (modal == Modal::Conflict && state.conflict.as_ref().is_some_and(|c| c.solving.running()));
    let resp = Dialog::new(id, state.modal_origin, &title)
        .origin_fill(state.modal_fill)
        .glyph(glyph)
        .subtitle(&subtitle)
        .width(width)
        .footer(modal != Modal::Repos)
        .busy(creating)
        .show(&ctx, |ui, part| match part {
            Part::Body => slide(ui, id.with(("step", step)), |ui| match &modal {
                Modal::Repos => repos(ui, cx, state),
                Modal::New => new_project(ui, state),
                Modal::Avatars => avatar_picker(ui, cx, state),
                Modal::ChooseProject(avatar) => project_choice(ui, state, avatar),
                Modal::Setup => setup_steps(ui, cx, state),
                Modal::Duplicate(path) => super::duplicate::body(ui, state, path),
                Modal::Conflict => super::conflict::body(ui, state),
                Modal::Unity6(path) => super::unity6_sheet::body(ui, cx, state, path),
            }),
            Part::Footer => match &modal {
                Modal::Repos => {}
                Modal::New => new_footer(ui, state),
                Modal::Avatars => avatar_footer(ui, cx, state),
                Modal::ChooseProject(avatar) => choice_footer(ui, cx, state, avatar),
                Modal::Setup => setup_footer(ui, cx, state),
                Modal::Duplicate(path) => super::duplicate::footer(ui, state, path),
                Modal::Conflict => super::conflict::footer(ui, state),
                Modal::Unity6(path) => super::unity6_sheet::footer(ui, cx, state, path),
            },
        });
    if resp.closed {
        state.asked_add = None;
        if state.modal == Some(Modal::Conflict) {
            state.conflict = None;
        }
        state.modal = None;
    }
}

/// A step of a dialog sliding in from the right and fading in the first time it shows.
fn slide(ui: &mut Ui, id: Id, f: impl FnOnce(&mut Ui)) {
    let k = anim::spring_from(ui.ctx(), id, [0.0], [1.0], Spring::SOFT)[0];
    let r = ui.available_rect_before_wrap();
    let mut c = ui.new_child(UiBuilder::new().max_rect(r.translate(vec2(28.0 * (1.0 - k), 0.0))).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(id));
    c.spacing_mut().item_spacing = vec2(0.0, 12.0);
    c.multiply_opacity(k.clamp(0.0, 1.0));
    f(&mut c);
    let size = vec2(r.width(), c.min_rect().height());
    ui.allocate_exact_size(size, Sense::hover());
}

/// A selectable row or tile: hover, press and the selection ring; true when pressed.
fn selectable(ui: &mut Ui, id: Id, rect: Rect, radius: f32, selected: bool) -> (egui::Response, f32, f32) {
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SOFT);
    let press = anim::toggle(ui.ctx(), id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.025 * press));
    let sel = art::selection(ui.painter(), id.with("ring"), r, radius, selected);
    widgets::frame(ui.painter(), r, radius, theme::mix(theme::surface_soft(), theme::ink_750(), hover.max(sel * 0.7)));
    (resp, hover, sel)
}

/// A switch drawn in `rect`; true when it changed.
fn switch(ui: &mut Ui, salt: impl egui::AsIdSalt, rect: Rect, on: &mut bool, enabled: bool) -> bool {
    let mut su = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("switch-slot", &salt)));
    if !enabled {
        su.disable();
    }
    widgets::toggle(&mut su, salt, on)
}

// Package repositories.

fn repos(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    errors(ui, state, "repos");
    let busy = state.running();
    let w = ui.available_width();
    art::caps(ui, tr("Your repositories"));
    if state.view.repos.is_empty() && state.view_loading() {
        for _ in 0..2 {
            let (r, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
            feedback::shimmer(ui.painter(), r, 14.0);
        }
    }
    for r in state.view.repos.clone() {
        let (row, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
        let p = ui.painter();
        widgets::frame(p, row, 14.0, theme::surface_soft());
        let t = Rect::from_min_size(pos2(row.left() + 12.0, row.center().y - 17.0), vec2(34.0, 34.0));
        state.repo_icons_wanted.push(r.url.clone());
        art::repo_icon(p, state.repo_icons.get(&r.url), t, &r.url, r.enabled);
        let x = t.right() + 12.0;
        let tw = row.right() - 12.0 - 48.0 - 12.0 - 90.0 - x;
        widgets::text_truncated(
            p,
            pos2(x, row.center().y - 8.0),
            Align2::LEFT_CENTER,
            &Txt::new(&r.name, 13.5).weight(weight::MEDIUM).color(if r.enabled { theme::fg() } else { theme::fg_3() }),
            tw,
        );
        widgets::text_truncated(p, pos2(x, row.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(&r.url, 11.0).color(theme::fg_3()), tw);
        let sw = Rect::from_min_size(pos2(row.right() - 12.0 - 48.0, row.center().y - 14.0), vec2(48.0, 28.0));
        let mut enabled = r.enabled;
        if switch(ui, ("repo-enabled", &r.id), sw, &mut enabled, !busy) {
            if let Some(repo) = state.view.repos.iter_mut().find(|repo| repo.id == r.id) {
                repo.enabled = enabled;
            }
            let id = r.id.clone();
            state.task(&ctx, if enabled { tr("Turning the repository on…") } else { tr("Turning the repository off…") }, move || {
                orbiters_projects::runtime()?.block_on(vpm::set_enabled(&orbiters_projects::vcc_dir(), &id, enabled))?;
                Ok(Outcome::Changed(if enabled { tr("Repository on: its packages are listed again") } else { tr("Repository off: it stays saved") }.into()))
            });
        }
        let slot = Rect::from_min_size(pos2(sw.left() - 12.0 - 90.0, row.center().y - 16.0), vec2(90.0, 32.0));
        if r.builtin {
            let t = Txt::new(tr("Built in"), 11.0).color(theme::fg_3());
            let tw = widgets::text_size(ui, &t).x + 18.0;
            let pr = Rect::from_min_size(pos2(slot.right() - tw, row.center().y - 10.0), vec2(tw, 20.0));
            ui.painter().rect_filled(pr, theme::radius(10.0), theme::white(0.05));
            widgets::text(ui.painter(), pr.center(), Align2::CENTER_CENTER, &t);
        } else {
            let b = IconButton::new(glyph::TRASH_SIMPLE, mark("Remove the repository")).size(32.0, 15.0).danger().id_salt(("repo-remove", &r.id));
            if !busy && widgets::pressed_fresh(&b.show_at(ui, Rect::from_min_size(pos2(slot.right() - 32.0, slot.top()), vec2(32.0, 32.0)))) {
                let id = r.id.clone();
                state.task(&ctx, tr("Removing the repository…"), move || {
                    orbiters_projects::runtime()?.block_on(vpm::remove_repo(&orbiters_projects::vcc_dir(), &id))?;
                    Ok(Outcome::Changed(tr("Repository removed").into()))
                });
            }
        }
    }

    ui.add_space(6.0);
    art::caps(ui, tr("Add a repository"));
    let add_b = Button::new(tr("Add")).icon(icons::PLUS).variant(Variant::Primary).enabled(!state.repo_url.trim().is_empty() && !busy).id_salt("repo-add");
    let bw = add_b.desired_width(ui);
    let (row, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    {
        let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(row.min, vec2(w - bw - 8.0, 36.0))).id_salt("repo-url-slot"));
        widgets::text_field(&mut fu, "repo-url", &mut state.repo_url, "https://example.com/index.json", w - bw - 8.0, false);
    }
    let add = widgets::activated(&add_b.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.top()), vec2(bw, 36.0))));
    // Request headers, for private repositories: a disclosure that opens with a spring.
    let open_id = Id::unique("repo-headers-open");
    let mut open = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(!state.repo_headers.is_empty());
    let (hr, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let hresp = ui.interact(hr, open_id.with("row"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if widgets::activated(&hresp) {
        open = !open;
        ctx.data_mut(|d| d.insert_temp(open_id, open));
    }
    let k = anim::toggle(&ctx, open_id.with("k"), open, Spring::SOFT);
    let fg = if hresp.hovered() { theme::fg() } else { theme::fg_2() };
    let c = pos2(hr.left() + 7.0, hr.center().y);
    let s = 3.5;
    let turn = k.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
    let rot = |v: egui::Vec2| vec2(v.x * turn.cos() - v.y * turn.sin(), v.x * turn.sin() + v.y * turn.cos());
    ui.painter().line(vec![c + rot(vec2(-s * 0.5, -s)), c + rot(vec2(s * 0.5, 0.0)), c + rot(vec2(-s * 0.5, s))], egui::Stroke::new(1.6, fg));
    widgets::text(
        ui.painter(),
        pos2(hr.left() + 20.0, hr.center().y),
        Align2::LEFT_CENTER,
        &Txt::new(tr("Request headers, for a private repository"), 12.5).color(fg),
    );
    if k > 0.01 {
        let full = 96.0;
        let (area, _) = ui.allocate_exact_size(vec2(w, full * k.clamp(0.0, 1.0)), Sense::hover());
        let mut hu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(area.min, vec2(w, full))).id_salt("repo-headers"));
        hu.set_clip_rect(area.intersect(ui.clip_rect()));
        hu.multiply_opacity(k.clamp(0.0, 1.0));
        let well = Rect::from_min_size(area.min, vec2(w, 88.0));
        hu.painter().rect_filled(well, theme::radius(12.0), theme::ink_750());
        let edit = egui::TextEdit::multiline(&mut state.repo_headers)
            .id(Id::unique("repo-headers-text"))
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new(tr("One per line, e.g. Authorization: Bearer …")).color(theme::fg_4()))
            .font(egui::FontId::new(12.0, egui::FontFamily::Monospace))
            .text_color(theme::fg())
            .desired_width(w - 24.0)
            .desired_rows(4);
        hu.put(well.shrink2(vec2(12.0, 10.0)), edit);
    }
    if add {
        let url = state.repo_url.trim().to_string();
        let mut headers = BTreeMap::new();
        let mut valid = true;
        for line in state.repo_headers.lines().filter(|l| !l.trim().is_empty()) {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_string(), v.trim().to_string());
            } else {
                state.error = Some(tr("Each header needs a name and a value separated by a colon.").into());
                valid = false;
            }
        }
        if valid {
            add_repo(state, &ctx, url, headers);
            state.repo_headers.clear();
            state.repo_url.clear();
        }
    }

    ui.add_space(6.0);
    if super::repo_cards::section(ui, state) {
        state.catalog(&ctx, server(cx));
    }
}

pub(super) fn add_repo(state: &mut State, ctx: &egui::Context, url: String, headers: BTreeMap<String, String>) {
    state.task(ctx, tr("Adding the repository…"), move || {
        orbiters_projects::runtime()?.block_on(vpm::add_repo(&orbiters_projects::vcc_dir(), &url, headers))?;
        Ok(Outcome::Changed(tr("Repository added: its packages are listed now").into()))
    });
}

/// A spinner and what runs, inside a dialog.
fn progress_line(ui: &mut Ui, label: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    feedback::spinner(ui.painter(), pos2(r.left() + 9.0, r.center().y), 7.0, 2.0, theme::accent());
    widgets::text(ui.painter(), pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(label, 12.5).color(theme::fg_2()));
}

// New project.

fn new_project(ui: &mut Ui, state: &mut State) {
    let ctx = ui.ctx().clone();
    errors(ui, state, "new");
    let w = ui.available_width();
    let busy = state.running();
    if busy {
        creating(ui, state);
    }
    if busy {
        ui.disable();
    }
    let options = [SegOption::new(false, tr("From a template")), SegOption::new(true, tr("Copy a project"))];
    widgets::segmented(ui, "new-mode", &mut state.duplicate, &options, false);
    let projects: Vec<Project> = state.scan.projects.iter().filter(|p| p.registered && !p.missing).cloned().collect();
    if state.duplicate {
        art::caps(ui, tr("Project to copy"));
        if projects.is_empty() {
            feedback::banner(ui, Id::unique("new-no-projects"), Tone::Info, tr("Add a project to your list first: it can then be copied here."), false);
        }
        for (i, p) in projects.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
            let (resp, _, _) = selectable(ui, Id::unique(("copy-source", &p.path)), r, 14.0, state.duplicate_index == i);
            let pt = ui.painter();
            art::cover(pt, state, p, Rect::from_min_size(pos2(r.left() + 10.0, r.center().y - 22.0), vec2(44.0, 44.0)), [10.0; 4], 1.0);
            let x = r.left() + 66.0;
            widgets::text_truncated(pt, pos2(x, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(&p.name, 13.5).weight(weight::MEDIUM), w - 90.0);
            let what = if p.avatars.is_empty() { p.kind.label().to_string() } else { tr_n("{count} avatar", "{count} avatars", p.avatars.len() as u64) };
            let meta = tr!("Unity {version} · {what}", version = p.unity, what = what);
            widgets::text_truncated(pt, pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(meta, 11.5).color(theme::fg_3()), w - 90.0);
            if widgets::activated(&resp) {
                state.duplicate_index = i;
                if state.new_name.is_empty() || state.new_name.ends_with(" copy") || state.new_name == "My new avatar" { // i18n: not shown (the English suffix and default of a suggested folder name, matched as they were set)
                    state.new_name = format!("{} copy", p.name);
                }
            }
        }
        note(ui, tr("Copies Assets, Packages and the project's settings. Generated files (Library, Temp) and Git history stay behind."));
    } else {
        art::caps(ui, tr("Template"));
        if state.templates.is_empty() {
            feedback::banner(ui, Id::unique("new-no-templates"), Tone::Info, tr("No VCC template was found in Templates or VRCTemplates."), false);
        }
        // With Creator Companion installed, its covers head the cards (as in VCC); without, an icon tile.
        let covers = state.templates.iter().any(|t| t.banner.is_some());
        let (cols, tw) = layout::columns(w, 220.0, 10.0);
        let cover_h = ((tw - 12.0) / 8.0).round();
        let card_h = if covers { 6.0 + cover_h + 52.0 } else { 72.0 };
        let rows = state.templates.len().div_ceil(cols);
        let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * (card_h + 10.0) - 10.0), Sense::hover());
        for (i, t) in state.templates.clone().iter().enumerate() {
            let r = Rect::from_min_size(area.min + vec2((i % cols) as f32 * (tw + 10.0), (i / cols) as f32 * (card_h + 10.0)), vec2(tw, card_h));
            let selected = state.template_index == i;
            let id = Id::unique(("template", &t.name));
            let (resp, hover, sel) = selectable(ui, id, r, 16.0, selected);
            // VRChat's own templates are told apart by their id: their names are translated.
            let lower = if t.builtin { format!("{} {}", t.id, t.name) } else { t.name.clone() }.to_lowercase(); // i18n: not shown (the kind of template, matched in English)
            let (g, tint) = if lower.contains("world") {
                (icons::GLOBE, theme::VIOLET)
            } else if lower.contains("avatar") {
                (icons::PERSON_ARMS_SPREAD, theme::BLUE)
            } else {
                (icons::CUBE, theme::CYAN)
            };
            let pt = ui.painter();
            let sub = match (t.unity.is_empty(), t.builtin) {
                (false, true) => tr!("Unity {version} · VRChat's", version = t.unity),
                (false, false) => format!("Unity {}", t.unity),
                (true, _) => tr("Your template").into(),
            };
            if covers {
                let cover = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(tw - 12.0, cover_h));
                template_cover(pt, state, t.banner.as_ref(), cover, id, hover, g, tint);
                let x = r.left() + 14.0;
                let tw = r.width() - 28.0 - 30.0;
                widgets::text_truncated(pt, pos2(x, cover.bottom() + 17.0), Align2::LEFT_CENTER, &Txt::new(&t.name, 13.5).weight(weight::MEDIUM), tw);
                widgets::text_truncated(pt, pos2(x, cover.bottom() + 35.0), Align2::LEFT_CENTER, &Txt::new(sub, 11.5).color(theme::fg_3()), tw);
                art::check(pt, pos2(r.right() - 24.0, cover.bottom() + 26.0), sel);
            } else {
                art::tile(pt, Rect::from_min_size(pos2(r.left() + 14.0, r.center().y - 20.0), vec2(40.0, 40.0)), g, tint);
                let x = r.left() + 66.0;
                widgets::text_truncated(
                    pt,
                    pos2(x, r.center().y - 9.0),
                    Align2::LEFT_CENTER,
                    &Txt::new(&t.name, 13.5).weight(weight::MEDIUM),
                    r.right() - x - 30.0,
                );
                widgets::text_truncated(pt, pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(sub, 11.5).color(theme::fg_3()), r.right() - x - 30.0);
                art::check(pt, pos2(r.right() - 16.0, r.top() + 16.0), sel);
            }
            if widgets::activated(&resp) {
                state.template_index = i;
            }
        }
    }

    art::caps(ui, tr("Name"));
    widgets::text_field(ui, "new-name", &mut state.new_name, tr("My avatar"), w, false);
    if let Err(e) = templates::validate_name(&state.new_name) {
        if !state.new_name.is_empty() {
            inline_warning(ui, &e.to_string());
        }
    }
    art::caps(ui, tr("Location"));
    let (row, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    {
        let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(row.min, vec2(w - 44.0, 36.0))).id_salt("new-location-slot"));
        widgets::text_field(&mut fu, "new-location", &mut state.new_location, tr("Choose a folder"), w - 44.0, false);
    }
    let browse = IconButton::new(icons::FOLDER_OPEN, mark("Choose a folder")).size(36.0, 16.0).backdrop(theme::control()).id_salt("new-browse");
    if !busy && widgets::activated(&browse.show_at(ui, Rect::from_min_size(pos2(row.right() - 36.0, row.top()), vec2(36.0, 36.0)))) {
        state.task(&ctx, tr("Choose a location…"), move || Ok(Outcome::Picked(rfd::FileDialog::new().pick_folder())));
    }
    let template = state.templates.get(state.template_index).cloned();
    if !state.duplicate && template.as_ref().is_some_and(|t| t.unity.is_empty()) {
        art::caps(ui, tr("Unity version"));
        widgets::text_field(ui, "new-unity", &mut state.new_unity, tr("The exact editor version installed, e.g. 2022.3.22f1"), w, false);
    }
    if !state.new_name.is_empty() && !state.new_location.is_empty() {
        // As the location is written (forward or back slashes).
        let sep = if state.new_location.contains('\\') { '\\' } else { '/' };
        let target = format!("{}{sep}{}", state.new_location.trim_end_matches(['/', '\\']), state.new_name);
        let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        widgets::icon(ui.painter(), pos2(r.left() + 7.0, r.center().y), glyph::ARROW_RIGHT, 13.0, theme::fg_4());
        widgets::text_truncated(ui.painter(), pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(target, 12.0).color(theme::fg_3()), w - 22.0);
    }
}

/// A template's cover from Creator Companion in `rect`: shimmering while it loads, then fading in (a little closer on
/// hover); a template VCC has no cover for keeps a strip in its colour with its icon.
#[allow(clippy::too_many_arguments)]
fn template_cover(p: &egui::Painter, state: &State, file: Option<&PathBuf>, rect: Rect, id: Id, hover: f32, glyph: &str, tint: egui::Color32) {
    let radii = [11.0, 11.0, 11.0, 11.0];
    let tex = file.and_then(|f| state.banners.get(f));
    let k = feedback::loaded(p.ctx(), id.with("cover"), tex.is_some());
    if k < 1.0 {
        if file.is_some() && state.banner_job.running() {
            feedback::shimmer(p, rect, 11.0);
        } else {
            feedback::fill_corners(p, rect, radii, theme::alpha(tint, 0.12 * (1.0 - k)));
            widgets::icon(p, rect.center(), glyph, (rect.height() * 0.5).clamp(14.0, 22.0), theme::alpha(tint, 1.0 - k));
        }
    }
    if let Some(t) = tex {
        feedback::cover(p, rect, radii, t, 1.0 + 0.04 * hover + 0.06 * (1.0 - k), k);
    }
}

/// How far the creation or the copy got.
pub(super) fn creating(ui: &mut Ui, state: &State) {
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    {
        let p = state.copy_progress.locked().clone();
        let label = state.acting().unwrap_or_default().to_string();
        let (r, _) = ui.allocate_exact_size(vec2(w, if p.total > 0 { 92.0 } else { 52.0 }), Sense::hover());
        let pt = ui.painter();
        widgets::frame(pt, r, 14.0, theme::alpha(theme::accent(), 0.07));
        feedback::spinner(pt, pos2(r.left() + 22.0, r.top() + 26.0), 8.0, 2.2, theme::accent());
        let heading = if p.total > 0 { format!("{} · {:.0}%", tr(&p.phase), 100.0 * p.copied as f32 / p.total.max(1) as f32) } else { label };
        widgets::text(pt, pos2(r.left() + 42.0, r.top() + 26.0), Align2::LEFT_CENTER, &Txt::new(heading, 13.5).weight(weight::MEDIUM));
        if p.total > 0 {
            let bar = Rect::from_min_size(pos2(r.left() + 16.0, r.top() + 50.0), vec2(r.width() - 32.0, 6.0));
            pt.rect_filled(bar, theme::radius(3.0), theme::white(0.08));
            let f = anim::value(&ctx, Id::unique("new-copy-progress"), p.copied as f32 / p.total.max(1) as f32, Spring::SOFT).clamp(0.0, 1.0);
            pt.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * f).max(6.0), 6.0)), theme::radius(3.0), theme::accent());
            let files = tr!("{copied} of {total} files · {file}", copied = format::integer(p.copied as f64), total = format::integer(p.total as f64), file = p.file);
            widgets::text_truncated(
                pt,
                pos2(r.left() + 16.0, r.top() + 74.0),
                Align2::LEFT_CENTER,
                &Txt::new(files, 11.5).color(theme::fg_3()),
                r.width() - 32.0,
            );
        }
    }
}

pub(super) fn note(ui: &mut Ui, text: &str) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 12.0).color(theme::fg_3()).line_height(18.0).job(w - 22.0));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 7.0, r.top() + 9.0), icons::INFO, 13.0, theme::fg_4());
    ui.painter().galley(pos2(r.left() + 22.0, r.top()), g, theme::fg_3());
}

pub(super) fn inline_warning(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 7.0, r.center().y), icons::WARNING, 13.0, theme::WARN);
    widgets::text(ui.painter(), pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(text, 12.0).color(theme::WARN));
}

fn new_source(state: &State) -> Option<(PathBuf, String)> {
    if state.duplicate {
        state.scan.projects.iter().filter(|p| p.registered && !p.missing).nth(state.duplicate_index).map(|p| (p.path.clone(), p.unity.clone()))
    } else {
        state.templates.get(state.template_index).map(|t| (t.path.clone(), if t.unity.is_empty() { state.new_unity.clone() } else { t.unity.clone() }))
    }
}

fn new_footer(ui: &mut Ui, state: &mut State) {
    let ctx = ui.ctx().clone();
    let source = new_source(state);
    let valid = templates::validate_name(&state.new_name).is_ok();
    // A copy is checked as Duplicate checks it: its size against the room on the destination's disk, the folder free,
    // the project's Library not being moved (PROJECTS-3).
    let copy_problem = match (&source, state.duplicate && valid && !state.new_location.is_empty() && !state.running()) {
        (Some((path, _)), true) => match state.scan.projects.iter().find(|p| &p.path == path).cloned() {
            Some(project) => {
                let (name, location) = (state.new_name.clone(), state.new_location.clone());
                super::duplicate::copy_problem(&ctx, state, &project, &name, &location)
            }
            None => None,
        },
        // From a template: the place alone.
        (Some(_), false) if !state.duplicate && valid && !state.new_location.is_empty() && !state.running() => super::duplicate::place_problem(&ctx, state),
        _ => None,
    };
    // Said once known (not while the size is being measured).
    if let Some(problem) = copy_problem.as_deref().filter(|p| *p != tr("Checking required disk space…")) {
        inline_warning(ui, problem);
    }
    let enabled = source.as_ref().is_some_and(|(_, u)| !u.is_empty()) && valid && !state.new_location.is_empty() && !state.running() && copy_problem.is_none();
    let label = match (state.running(), state.duplicate) {
        (true, true) => tr("Copying…"),
        (true, false) => tr("Creating…"),
        (false, true) => tr("Copy the project"),
        (false, false) => tr("Create the project"),
    };
    let b = Button::new(label).icon(icons::PLUS).variant(Variant::Primary).enabled(enabled).id_salt("new-create");
    if widgets::activated(&b.show(ui)) {
        let (source, unity) = source.unwrap();
        let name = state.new_name.clone();
        let location = PathBuf::from(state.new_location.trim());
        let duplicate = state.duplicate;
        state.copy_cancel = Arc::new(AtomicBool::new(false));
        *state.copy_progress.locked() = Default::default();
        let cancel = state.copy_cancel.clone();
        let progress = state.copy_progress.clone();
        let id = state.dialog_id();
        // A failure restoring the new project's packages is the new project's (PROJECTS-39).
        state.last_change = Some((location.join(&name), vpm::Change::Resolve));
        state.task(&ctx, if duplicate { tr("Copying the project…") } else { tr("Creating the project…") }, move || {
            let path = orbiters_projects::runtime()?.block_on(templates::create(
                &orbiters_projects::vcc_dir(),
                &source,
                &location,
                &name,
                &unity,
                duplicate,
                &cancel,
                &progress,
            ))?;
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            // A copy is ready only when nothing it needs has to come from elsewhere first (PROJECTS-22).
            let later = if duplicate { templates::packages_only_in_library(&path) } else { vec![] };
            let said = if later.is_empty() {
                tr!("{name} is ready, in Orbiters' list", name = name)
            } else {
                tr!("{name} is copied and listed, but Unity must download {packages} again when it first opens it", name = name, packages = later.join(", "))
            };
            Ok(Outcome::Added(path.clone(), super::duplicate::with_left_out(said, &progress)))
        });
        let _ = id;
    }
    if state.running() {
        let p = state.copy_progress.locked().clone();
        if p.phase == mark("Copying project") && widgets::activated(&Button::new(tr("Stop copying")).variant(Variant::Ghost).id_salt("new-stop").show(ui)) {
            state.copy_cancel.store(true, Ordering::Relaxed);
        }
    } else if widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("new-cancel").show(ui)) {
        state.close_modal(&ctx);
    }
}

// Capture's avatar picker.

/// The registered projects' avatars, each once (with how many copies it has), the one worn first.
fn avatar_list(state: &State, worn: Option<&String>) -> Vec<(Project, Avatar, usize)> {
    let mut avatars: BTreeMap<String, (Project, Avatar, usize)> = BTreeMap::new();
    let mut projects: Vec<&Project> = state.scan.projects.iter().filter(|p| p.registered).collect();
    projects.sort_by_key(|p| std::cmp::Reverse(p.modified));
    for p in projects {
        for a in &p.avatars {
            avatars.entry(a.id.clone()).and_modify(|v| v.2 += 1).or_insert(((*p).clone(), a.clone(), 1));
        }
    }
    let mut list: Vec<_> = avatars.into_values().collect();
    list.sort_by_key(|(_, a, _)| (Some(&a.id) != worn, !state.is_owned(&a.id), a.name.to_lowercase()));
    list
}

/// The avatar selected for the person in the add dialog: the list's first (the avatar worn comes first), or, asked from the camera's "Add
/// N4N0 to my avatar" (`asked`, batch 1209), the avatar worn only, and none where no listed project holds it: they choose.
pub(super) fn preselect(list: &[(Project, Avatar, usize)], asked: Option<&Option<String>>) -> Option<String> {
    match asked {
        Some(worn) => worn.clone().filter(|id| list.iter().any(|(_, a, _)| &a.id == id)),
        None => list.first().map(|(_, a, _)| a.id.clone()),
    }
}

/// The avatar the picker marks as worn: the one the camera's "Add N4N0 to my avatar" asked with,
/// else the one VRChat reports now.
fn picker_worn(cx: &Cx, state: &State) -> Option<String> {
    state.asked_add.clone().flatten().or_else(|| cx.snap.n4n0.avatar_id.clone())
}

fn avatar_picker(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    errors(ui, state, "avatars");
    let worn = picker_worn(cx, state);
    let list = avatar_list(state, worn.as_ref());
    if state.preselected.as_ref().is_none_or(|id| !list.iter().any(|(_, a, _)| &a.id == id)) {
        state.preselected = preselect(&list, state.asked_add.as_ref());
    }
    let w = ui.available_width();
    let (cols, tw) = layout::columns(w, 180.0, 12.0);
    let th = (tw * 0.78).round();
    let tile_h = th + 62.0;
    if list.is_empty() {
        if state.scanning() {
            let (area, _) = ui.allocate_exact_size(vec2(w, tile_h), Sense::hover());
            for i in 0..cols.min(3) {
                let r = Rect::from_min_size(area.min + vec2(i as f32 * (tw + 12.0), 0.0), vec2(tw, tile_h));
                widgets::frame(ui.painter(), r, 16.0, theme::surface_soft());
                feedback::shimmer(ui.painter(), Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(tw - 12.0, th - 6.0)), 12.0);
                feedback::shimmer(ui.painter(), Rect::from_min_size(pos2(r.left() + 14.0, r.top() + th + 16.0), vec2(tw * 0.5, 12.0)), 6.0);
                feedback::shimmer(ui.painter(), Rect::from_min_size(pos2(r.left() + 14.0, r.top() + th + 38.0), vec2(tw * 0.34, 10.0)), 5.0);
            }
            progress_line(ui, tr("Finding the avatars of your projects…"));
        } else {
            let (r, _) = ui.allocate_exact_size(vec2(w, 236.0), Sense::hover());
            let p = ui.painter();
            widgets::frame(p, r, 18.0, theme::white(0.02));
            art::tile(p, Rect::from_center_size(r.center() + vec2(0.0, -70.0), vec2(48.0, 48.0)), icons::PERSON_ARMS_SPREAD, theme::BLUE);
            widgets::text(p, r.center() + vec2(0.0, -24.0), Align2::CENTER_CENTER, &Txt::new(tr("No uploaded avatar found yet"), 15.0).weight(weight::SEMIBOLD));
            let g = p.layout_job({
                let mut job =
                    Txt::new(tr("Add your avatar's Unity project on the Unity projects page. An avatar shows up once it was uploaded and its scene saved."), 12.5)
                        .color(theme::fg_3())
                        .line_height(19.0)
                        .job(420.0);
                job.halign = egui::Align::Center;
                job
            });
            p.galley(pos2(r.center().x, r.center().y - 6.0), g, theme::fg_3());
            let b = Button::new(tr("Open Unity projects")).icon(glyph::ARROW_RIGHT).size(Size::Sm).id_salt("avatars-go-projects");
            let bw = b.desired_width(ui);
            if widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(r.center().x - bw * 0.5, r.bottom() - 52.0), vec2(bw, 32.0)))) {
                state.close_modal(&ctx);
                cx.go = Some(Go::Projects);
            }
        }
        return;
    }
    let rows = list.len().div_ceil(cols);
    let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * (tile_h + 12.0) - 12.0), Sense::hover());
    let mut proceed = None;
    for (i, (p, a, n)) in list.iter().enumerate() {
        let r = Rect::from_min_size(area.min + vec2((i % cols) as f32 * (tw + 12.0), (i / cols) as f32 * (tile_h + 12.0)), vec2(tw, tile_h));
        let id = Id::unique(("pick-avatar", &a.id));
        let selected = state.preselected.as_ref() == Some(&a.id);
        let (resp, hover, sel) = selectable(ui, id, r, 18.0, selected);
        let pt = ui.painter();
        let thumb = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(tw - 12.0, th - 6.0));
        art::avatar(pt, state, a, thumb, [13.0; 4], 1.0 + 0.04 * hover);
        if worn.as_ref() == Some(&a.id) {
            let t = Txt::new(tr("Wearing now"), 10.5).weight(weight::SEMIBOLD).color(theme::fg());
            let bw = widgets::text_size(ui, &t).x + 30.0;
            let br = Rect::from_min_size(thumb.min + vec2(8.0, 8.0), vec2(bw, 22.0));
            pt.rect_filled(br, theme::radius(11.0), theme::black(0.62));
            widgets::status_dot(pt, pos2(br.left() + 12.0, br.center().y), Tone::Ok, false);
            widgets::text(pt, pos2(br.left() + 22.0, br.center().y), Align2::LEFT_CENTER, &t);
        }
        art::check(pt, pos2(thumb.right() - 16.0, thumb.top() + 16.0), sel);
        widgets::text_truncated(
            pt,
            pos2(r.left() + 14.0, thumb.bottom() + 20.0),
            Align2::LEFT_CENTER,
            &Txt::new(&a.name, 14.0).weight(weight::SEMIBOLD),
            tw - 28.0,
        );
        let sub = if *n > 1 { tr!("In {n} projects", n = n) } else { p.name.clone() };
        widgets::text_truncated(pt, pos2(r.left() + 14.0, thumb.bottom() + 40.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.0).color(theme::fg_3()), tw - 28.0);
        if widgets::activated(&resp) {
            state.preselected = Some(a.id.clone());
        }
        if resp.double_clicked() && !state.running() {
            proceed = Some(a.id.clone());
        }
    }
    if let Some(id) = proceed {
        state.choose_avatar(&ctx, id, server(cx));
    }
}

fn avatar_footer(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    let worn = picker_worn(cx, state);
    let list = avatar_list(state, worn.as_ref());
    if list.is_empty() {
        if widgets::activated(&Button::new(tr("Close")).variant(Variant::Ghost).id_salt("avatars-close").show(ui)) {
            state.close_modal(&ctx);
        }
        return;
    }
    let chosen = state.preselected.clone().filter(|id| list.iter().any(|(_, a, _)| &a.id == id));
    let copies = chosen.as_ref().map(|id| state.copies(id).len()).unwrap_or(0);
    let label = if copies > 1 { tr("Choose the copy") } else { tr("Add N4N0") };
    let b = Button::new(label)
        .icon(if copies > 1 { glyph::ARROW_RIGHT } else { icons::N4N0_MARK })
        .variant(Variant::Primary)
        .enabled(chosen.is_some() && !state.running())
        .id_salt("avatars-go");
    if widgets::activated(&b.show(ui)) {
        if let Some(id) = chosen {
            state.choose_avatar(&ctx, id, server(cx));
        }
    }
    if widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("avatars-cancel").show(ui)) {
        state.close_modal(&ctx);
    }
    if copies > 1 {
        let left = ui.available_rect_before_wrap();
        widgets::text_truncated(
            ui.painter(),
            pos2(left.left(), left.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(tr!("Saved in {copies} places: you choose which next", copies = copies), 12.0).color(theme::fg_3()),
            left.width() - 12.0,
        );
    }
}

// Several copies of the avatar.

fn project_choice(ui: &mut Ui, state: &mut State, avatar: &str) {
    errors(ui, state, "choice");
    let w = ui.available_width();
    let copies = state.copies(avatar);
    if state.choice.as_ref().is_none_or(|(p, s)| !copies.iter().any(|(cp, ca)| &cp.path == p && &ca.scene == s)) {
        state.choice = copies.first().map(|(p, a)| (p.path.clone(), a.scene.clone()));
    }
    for (p, a) in &copies {
        let (r, _) = ui.allocate_exact_size(vec2(w, 76.0), Sense::hover());
        let selected = state.choice.as_ref().is_some_and(|(cp, cs)| cp == &p.path && cs == &a.scene);
        let (resp, _, sel) = selectable(ui, Id::unique(("copy-choice", &p.path, &a.scene)), r, 16.0, selected);
        let pt = ui.painter();
        art::cover(pt, state, p, Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 26.0), vec2(52.0, 52.0)), [12.0; 4], 1.0);
        let x = r.left() + 78.0;
        let tw = r.right() - 50.0 - x;
        widgets::text_truncated(pt, pos2(x, r.center().y - 17.0), Align2::LEFT_CENTER, &Txt::new(&p.name, 14.0).weight(weight::SEMIBOLD), tw);
        widgets::text_truncated(pt, pos2(x, r.center().y + 1.0), Align2::LEFT_CENTER, &Txt::new(p.path.display().to_string(), 11.5).color(theme::fg_3()), tw);
        widgets::text_truncated(
            pt,
            pos2(x, r.center().y + 18.0),
            Align2::LEFT_CENTER,
            &Txt::new(tr!("{scene} · edited {when}", scene = a.scene, when = crate::pages::ago(ui.ctx(), p.modified, orbiters_projects::discovery::now())), 11.5).color(theme::fg_4()),
            tw,
        );
        // A radio: a ring, filled with a check once chosen.
        let c = pos2(r.right() - 26.0, r.center().y);
        pt.circle_stroke(c, 10.0, egui::Stroke::new(1.5, theme::mix(theme::fg_4(), theme::accent(), sel.clamp(0.0, 1.0))));
        art::check(pt, c, sel);
        if widgets::activated(&resp) {
            state.choice = Some((p.path.clone(), a.scene.clone()));
        }
    }
}

fn choice_footer(ui: &mut Ui, cx: &mut Cx, state: &mut State, avatar: &str) {
    let ctx = ui.ctx().clone();
    let picked = state.copies(avatar).into_iter().find(|(p, a)| state.choice.as_ref().is_some_and(|(cp, cs)| cp == &p.path && cs == &a.scene));
    let b = Button::new(tr("Add N4N0 here")).icon(icons::N4N0_MARK).variant(Variant::Primary).enabled(picked.is_some() && !state.running()).id_salt("choice-go");
    if widgets::activated(&b.show(ui)) {
        if let Some((p, a)) = picked {
            state.install(&ctx, p, a, true, server(cx), Rect::NOTHING);
        }
    }
    if widgets::activated(&Button::new(tr("Back")).icon(icons::ARROW_LEFT).variant(Variant::Ghost).id_salt("choice-back").show(ui)) {
        state.modal = Some(Modal::Avatars);
    }
}

// The setup's steps.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Stage {
    Installing,
    Installed,
    OpenUnity,
    Confirm,
    /// Unity's question not answered after [`LOST_AFTER`]: still waited for (a person takes the time they take), with where
    /// it is, Ask again, Show Unity and Cancel (batch 1202).
    Lost,
    /// Unity's Orbiters tools are on another server than N4N0: one press puts them on the same one and goes on.
    OtherServer,
    /// Answered in Unity, or My Avatar is installing it there.
    Working,
    /// On the avatar at the version asked, by whatever route (the person's own Update press included).
    Reached,
    /// Taken back, or removed with no answer.
    Gone,
    Done,
    Declined,
    Failed,
}

/// How long Unity's question may go unanswered before the dialog says what to do (a script reload after the package change takes
/// a minute or more on a large project: 73 s on the owner's, 2026-12-02).
pub(super) const LOST_AFTER: std::time::Duration = std::time::Duration::from_secs(120);

/// Update & upload of an avatar asset (batch 1201 F), when that is what the set-up dialog does.
fn updating(state: &State) -> Option<&super::gallery_card::ItemUpdate> {
    state.flow.as_ref().map_or(state.pending_update.as_ref(), |f| f.update.as_ref())
}

fn stage(state: &State) -> Stage {
    stage_of(state.flow.as_ref(), std::time::Instant::now())
}

/// The dialog's stage for `flow` at `now`: Unity's answer first, then what the project shows of the request.
pub(super) fn stage_of(flow: Option<&super::state::Flow>, now: std::time::Instant) -> Stage {
    let Some(f) = flow else { return Stage::Installing };
    if f.other_server().is_some() {
        return Stage::OtherServer;
    }
    match f.result.as_ref().map(|r| r.status.clone()) {
        Some(setup::Status::Done) => return Stage::Done,
        Some(setup::Status::Declined) => return Stage::Declined,
        Some(setup::Status::Failed) => return Stage::Failed,
        None => {}
    }
    match f.progress {
        Some(setup::Progress::Reached { .. }) => Stage::Reached,
        Some(setup::Progress::Working { .. }) => Stage::Working,
        Some(setup::Progress::Gone) => Stage::Gone,
        _ if f.packages_only => Stage::Installed,
        _ if f.unity_open && now.saturating_duration_since(f.since) >= LOST_AFTER => Stage::Lost,
        _ if f.unity_open => Stage::Confirm,
        _ => Stage::OpenUnity,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Done,
    Now,
    Waiting,
    Later,
    Stopped(Tone),
}

fn setup_steps(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    errors(ui, state, "setup");
    if let Some(project) = state.flow.as_ref().map(|f| f.project.path.clone()) {
        if super::opening::card(ui, cx, state, &project, "setup") {
            ui.add_space(8.0);
        }
    }
    let s = stage(state);
    let nano = state.flow.as_ref().map(|f| !f.packages_only).or(state.pending.as_ref().map(|p| p.2)).unwrap_or(true);
    let result = state.flow.as_ref().and_then(|f| f.result.as_ref()).map(|r| r.message.clone()).unwrap_or_default();
    let update = updating(state).cloned();
    // What the request is about, in words: the asset updated, or N4N0 added.
    let what = update.as_ref().map_or_else(|| "N4N0".to_string(), |u| u.name.clone());
    let progress = state.flow.as_ref().and_then(|f| f.progress.clone());
    let (tone, icon, headline, message) = match (s, &update) {
        (Stage::Lost, _) => (
            Tone::Info,
            Some(icons::CLOCK),
            tr("Unity waits for your answer").to_string(),
            tr!("In Unity, press \"Add {asset}\" in the small \"Orbiters - N4N0\" window. Take your time: this page goes on once you did. If the window is not there, Ask again opens a new one.", asset = what),
        ),
        (Stage::OtherServer, _) => {
            let flow = state.flow.as_ref();
            let test = flow.and_then(|f| f.other_server()) == Some(orbiters_core::account::Server::Development);
            let others = state.unity_elsewhere();
            if flow.is_some_and(|f| f.unity.reopening && !state.session(&f.project.path).open()) && !others.is_empty() {
                (
                    Tone::Info,
                    Some(icons::CLOCK),
                    tr("Close Unity on your other projects").to_string(),
                    tr!("Unity is open on {projects} too, and would undo the change. Save and close it: adding {asset} goes on by itself then.", projects = others.join(", "), asset = what),
                )
            } else if state.unity_asks_itself() && !flow.is_some_and(|f| f.unity.reopening) {
                (
                    Tone::Info,
                    Some(icons::LINK_SIMPLE),
                    if test { tr("Orbiters in Unity is connected to the test server") } else { tr("Orbiters in Unity is not connected to the test server") }.to_string(),
                    tr!("{asset} is not on the avatar yet. Press Ask again, then \"Switch and add\" in Unity. If this comes back, close Unity and go on from here.", asset = what),
                )
            } else if flow.is_some_and(|f| f.unity.reopening && f.unity.by_hand) {
                (
                    Tone::Info,
                    Some(icons::CLOCK),
                    tr("Close Unity yourself").to_string(),
                    tr!("Unity could not be asked to close from here. Save your work in Unity and close it: adding {asset} goes on by itself then.", asset = what),
                )
            } else if flow.is_some_and(|f| f.unity.switched) {
                (
                    Tone::Info,
                    Some(icons::ARROW_CLOCKWISE),
                    tr("Unity has to be opened again").to_string(),
                    tr!("Unity still uses the Orbiters server it started with. Open it again: it asks whether to save first, then adding {asset} goes on by itself.", asset = what),
                )
            } else {
                (
                    Tone::Info,
                    Some(icons::LINK_SIMPLE),
                    if test { tr("Orbiters in Unity is connected to the test server") } else { tr("Orbiters in Unity is not connected to the test server") }.to_string(),
                    format!("{}{}", if test {
                        tr!("My Avatar is in the project, {asset} is not on the avatar yet: Unity looks for it on the test server. Connect Unity to Orbiters and it goes on by itself. This counts for all your Unity projects on this computer, and Unity may ask you to sign in to Orbiters.", asset = what)
                    } else {
                        tr!("My Avatar is in the project, {asset} is not on the avatar yet: N4N0 uses the test server and Unity does not. Connect Unity to the test server and it goes on by itself. This counts for all your Unity projects on this computer.", asset = what)
                    }, if state.unity_must_close() { format!(" {}", tr("Unity has to close for it: it asks whether to save first, and opens again by itself.")) } else { String::new() }),
                )
            }
        }
        (Stage::Working, _) => {
            let (step, asks) = match &progress {
                Some(setup::Progress::Working { step, asks, .. }) => (step.clone(), asks.clone()),
                _ => (None, None),
            };
            let said = match (asks, step) {
                (Some(question), _) => tr!("My Avatar asks something in Unity: {question} Answer it on the avatar's My Avatar panel.", question = question),
                (None, Some(step)) => tr!("{step} This page follows along.", step = step),
                (None, None) => tr("Unity said yes: My Avatar is working on it. This page follows along.").to_string(),
            };
            let title = if update.is_some() { tr!("My Avatar is updating {asset} in Unity", asset = what) } else { tr("My Avatar is adding N4N0 in Unity").to_string() };
            (Tone::Info, None, title, said)
        }
        // Only the person says so: the project does not show it.
        (Stage::Reached, _) if matches!(&progress, Some(setup::Progress::Reached { version }) if version.is_empty()) => (
            Tone::Ok,
            Some(icons::CHECK),
            tr("You finished it in Unity").to_string(),
            tr!("This page cannot see {asset} on the avatar yet: check in Unity that it is there, and save the scene. Then upload the avatar from the VRChat SDK panel (VRChat SDK menu, Show Control Panel).", asset = what),
        ),
        (Stage::Reached, _) => {
            let version = match &progress {
                Some(setup::Progress::Reached { version }) => version.clone(),
                _ => update.as_ref().map(|u| u.to.clone()).unwrap_or_default(),
            };
            (
                Tone::Ok,
                Some(icons::CHECK),
                tr!("{asset} {version} is on your avatar in Unity", asset = what, version = version),
                if update.is_some() {
                    tr("Upload the avatar again from the VRChat SDK panel in Unity (VRChat SDK menu, Show Control Panel).").to_string()
                } else {
                    tr("Upload the avatar from the VRChat SDK panel in Unity (VRChat SDK menu, Show Control Panel), then wear it in VRChat to capture.").to_string()
                },
            )
        }
        (Stage::Gone, _) => (Tone::Warn, Some(icons::X), tr("The request was taken back").to_string(), tr("Unity will not ask it any more; nothing was changed by it.").to_string()),
        (Stage::Installing, Some(_)) => (
            Tone::Info,
            None,
            tr("Updating My Avatar and Toolkit").to_string(),
            tr("Orbiters brings them up to date in the project itself, then opens it in Unity.").to_string(),
        ),
        (Stage::OpenUnity, Some(u)) => (
            Tone::Warn,
            Some(icons::CUBE),
            tr("Open the project to continue").to_string(),
            tr!("My Avatar and Toolkit are ready. Open the project in Unity: it asks you to confirm updating {asset} on the avatar.", asset = u.name),
        ),
        (Stage::Confirm, Some(u)) => (
            Tone::Info,
            Some(icons::CLOUD_ARROW_UP),
            tr("Confirm in Unity").to_string(),
            tr!("Unity opens this project: accept updating {asset} there. My Avatar replaces {from} with {to}, then the VRChat SDK's panel opens. This page follows along.", asset = u.name, from = u.from, to = u.to),
        ),
        (Stage::Done, Some(u)) => (
            Tone::Ok,
            Some(icons::CHECK),
            tr!("{asset} {version} is on your avatar in Unity", asset = u.name, version = u.to),
            tr!("{result} Upload the avatar again from the VRChat SDK panel that opened.", result = result).trim().to_string(),
        ),
        (s, _) => {
            let (tone, icon, headline, message) = match s {
        Stage::Lost | Stage::OtherServer | Stage::Working | Stage::Reached | Stage::Gone => unreachable!("said above"),
        Stage::Installing => (
            Tone::Info,
            None,
            if nano { tr("Installing My Avatar and Toolkit") } else { tr("Installing My Avatar") },
            tr("Orbiters adds the packages to the project itself: Unity does not need to be open.").to_string(),
        ),
        Stage::Installed => {
            (Tone::Ok, Some(icons::CHECK), tr("My Avatar is installed"), tr("Open the project: My Avatar's window is in Unity's Tools menu.").to_string())
        }
        Stage::OpenUnity => (
            Tone::Warn,
            Some(icons::CUBE),
            tr("Open the project to continue"),
            tr("My Avatar and Toolkit are in, N4N0 is not on the avatar yet. Open the project in Unity: it asks you to confirm adding N4N0.").to_string(),
        ),
        Stage::Confirm => (
            Tone::Info,
            Some(icons::N4N0_MARK),
            tr("Confirm in Unity"),
            tr("In Unity, press \"Add N4N0\" in the small \"Orbiters - N4N0\" window. It opens once Unity has loaded the new packages, which can take a few minutes. This page follows along.").to_string(),
        ),
        Stage::Done => (
            Tone::Ok,
            Some(icons::CHECK),
            tr("N4N0 is on your avatar in Unity"),
            tr!("{result} Upload the avatar from the VRChat SDK panel that opened, then wear it in VRChat to capture.", result = result).trim().to_string(),
        ),
        Stage::Declined => {
            (Tone::Warn, Some(icons::X), tr("You said not now in Unity"), if result.is_empty() { tr("Nothing was changed.").into() } else { result.clone() })
        }
        Stage::Failed => (Tone::Danger, Some(icons::WARNING), if nano { tr("N4N0 is not on the avatar yet") } else { tr("My Avatar is not in the project yet") }, result.clone()),
            };
            (tone, icon, headline.to_string(), message)
        }
    };
    // Several avatars of the project: how many have it, and which do not.
    let told = matches!(s, Stage::Done | Stage::Failed).then(|| state.flow.as_ref().and_then(|f| f.result.as_ref()).and_then(|r| super::several::told(r, &what))).flatten();
    let (tone, headline, message) = match told {
        Some(t) => {
            // (An update keeps its own headline: nothing was added.)
            let some = t.headline.filter(|_| update.is_none());
            let tone = if s == Stage::Failed && some.is_some() { Tone::Warn } else { tone };
            let next = (s == Stage::Done).then(|| match &update {
                Some(_) => tr("Upload the avatar again from the VRChat SDK panel in Unity (VRChat SDK menu, Show Control Panel)."),
                None => tr("Upload the avatar from the VRChat SDK panel in Unity (VRChat SDK menu, Show Control Panel), then wear it in VRChat to capture."),
            });
            (tone, some.unwrap_or(headline), [Some(t.words.as_str()), next].into_iter().flatten().collect::<Vec<_>>().join("\n"))
        }
        None => (tone, headline, message),
    };
    // Unity's own window turns its server: said where its answer is waited for.
    let itself = matches!(s, Stage::Confirm | Stage::Lost) && state.flow.as_ref().is_some_and(|f| f.unity.itself);
    let message = if itself { format!("{message} {}", tr("If the button says \"Switch and add\", it connects Unity to N4N0's server first.")) } else { message };
    // The state at the top: a big tinted disc whose icon pops in when the state changes.
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(&message, 13.0).color(theme::fg_2()).line_height(20.0).job(w - 100.0));
    let h = (g.size().y + 40.0).max(76.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let pop = anim::spring_from(&ctx, Id::unique(("setup-pop", format!("{s:?}"))), [0.4], [1.0], Spring::BOUNCY)[0];
    let c = pos2(r.left() + 38.0, r.top() + 38.0);
    let p = ui.painter();
    let col = anim::color(&ctx, Id::unique("setup-tone"), tone.color(), Spring::SOFT);
    if matches!(s, Stage::Confirm | Stage::Lost | Stage::Working) {
        // Waiting on Unity: a slow ring breathing around the disc.
        let t = anim::clock(&ctx, 30.0);
        let k = ((t % 2.0) / 2.0) as f32;
        p.circle_stroke(c, 30.0 + 7.0 * k, egui::Stroke::new(2.0, theme::alpha(col, 0.35 * (1.0 - k))));
    }
    p.circle_filled(c, 30.0 * pop.clamp(0.0, 1.2), theme::alpha(col, 0.14));
    match icon {
        Some(g) => widgets::icon(p, c, g, 26.0 * pop.clamp(0.0, 1.2), col),
        None => feedback::spinner(p, c, 13.0, 2.6, col),
    }
    widgets::text(p, pos2(r.left() + 92.0, r.top() + 20.0), Align2::LEFT_CENTER, &Txt::new(headline, 17.0).weight(weight::SEMIBOLD));
    p.galley(pos2(r.left() + 92.0, r.top() + 34.0), g, theme::fg_2());

    if let Some(warning) = state.flow.as_ref().and_then(|f| f.warning.clone()) {
        inline_warning(ui, &warning);
    }
    // The steps, on a thread.
    let mut steps: Vec<(String, Step)> = vec![(
        if update.is_some() { tr("Update My Avatar and Toolkit") } else if nano { tr("Install My Avatar and Toolkit") } else { tr("Install My Avatar") }.to_string(),
        if s == Stage::Installing {
            Step::Now
        } else if state.flow.as_ref().is_some_and(|f| s == Stage::Failed && f.request.is_none()) {
            // It stopped before Unity was asked anything.
            Step::Stopped(Tone::Danger)
        } else {
            Step::Done
        },
    )];
    let stopped_early = matches!(steps[0].1, Step::Stopped(_));
    if s == Stage::OtherServer || state.flow.as_ref().is_some_and(|f| f.unity.switched) {
        steps.push((tr("Connect Unity to the same Orbiters server").into(), if s == Stage::OtherServer { Step::Now } else { Step::Done }));
    }
    if let Some(u) = &update {
        steps.push((tr("Open the project in Unity").into(), if stopped_early || matches!(s, Stage::Installing | Stage::OtherServer) { Step::Later } else if s == Stage::OpenUnity { Step::Now } else { Step::Done }));
        steps.push((tr!("Confirm updating {asset} in Unity", asset = u.name), if stopped_early { Step::Later } else { confirm_step(s) }));
        steps.push((tr("Upload the avatar again from the VRChat SDK panel").into(), if matches!(s, Stage::Done | Stage::Reached) { Step::Now } else { Step::Later }));
    } else if nano {
        steps.push((
            tr("Open the project in Unity").into(),
            match s {
                _ if stopped_early => Step::Later,
                Stage::Installing | Stage::OtherServer => Step::Later,
                Stage::OpenUnity => Step::Now,
                _ => Step::Done,
            },
        ));
        // (On some of the avatars and not on others: a warning, as above it.)
        let confirm = if s == Stage::Failed && tone == Tone::Warn { Step::Stopped(Tone::Warn) } else { confirm_step(s) };
        steps.push((tr("Confirm adding N4N0 in Unity").into(), if stopped_early { Step::Later } else { confirm }));
        steps.push((tr("Upload the avatar and wear it in VRChat").into(), if matches!(s, Stage::Done | Stage::Reached) { Step::Now } else { Step::Later }));
    } else {
        steps.push((tr("Open the project and My Avatar's window").into(), if s == Stage::Installed { Step::Now } else { Step::Later }));
    }
    ui.add_space(4.0);
    let (area, _) = ui.allocate_exact_size(vec2(w, steps.len() as f32 * 40.0), Sense::hover());
    widgets::frame(ui.painter(), area.expand2(vec2(0.0, 8.0)), 16.0, theme::surface_soft());
    let n = steps.len();
    for (i, (label, step)) in steps.into_iter().enumerate() {
        let row = Rect::from_min_size(area.min + vec2(0.0, i as f32 * 40.0), vec2(w, 40.0));
        let c = pos2(row.left() + 28.0, row.center().y);
        let p = ui.painter();
        if i + 1 < n {
            let done = matches!(step, Step::Done);
            p.line_segment(
                [c + vec2(0.0, 12.0), c + vec2(0.0, 28.0)],
                egui::Stroke::new(2.0, if done { theme::alpha(theme::OK, 0.5) } else { theme::white(0.08) }),
            );
        }
        let k = anim::spring_from(&ctx, Id::unique(("setup-step", i, format!("{s:?}"))), [0.6], [1.0], Spring::BOUNCY)[0].clamp(0.0, 1.2);
        let (fg, weight) = match step {
            Step::Done => {
                p.circle_filled(c, 11.0 * k, theme::OK);
                widgets::icon(p, c, icons::CHECK, 12.0 * k, theme::base::ON_ACCENT);
                (theme::fg_2(), weight::REGULAR)
            }
            Step::Now => {
                p.circle_filled(c, 11.0 * k, theme::alpha(theme::accent(), 0.18));
                if s == Stage::Installing {
                    feedback::spinner(p, c, 6.5, 2.0, theme::accent());
                } else {
                    p.circle_filled(c, 4.5, theme::accent());
                }
                (theme::fg(), weight::SEMIBOLD)
            }
            Step::Waiting => {
                p.circle_filled(c, 11.0 * k, theme::alpha(theme::accent(), 0.12));
                feedback::spinner(p, c, 6.5, 2.0, theme::accent());
                (theme::fg(), weight::SEMIBOLD)
            }
            Step::Later => {
                p.circle_stroke(c, 10.0, egui::Stroke::new(1.5, theme::white(0.14)));
                widgets::text(p, c, Align2::CENTER_CENTER, &Txt::new((i + 1).to_string(), 11.0).color(theme::fg_4()));
                (theme::fg_3(), weight::REGULAR)
            }
            Step::Stopped(t) => {
                p.circle_filled(c, 11.0 * k, theme::alpha(t.color(), 0.2));
                widgets::icon(p, c, if t == Tone::Danger { icons::WARNING } else { icons::X }, 12.0 * k, t.color());
                (t.color(), weight::SEMIBOLD)
            }
        };
        widgets::text(p, pos2(row.left() + 52.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(label, 13.5).weight(weight).color(fg));
    }
    ui.add_space(6.0);
    state.acknowledge_result(&ctx);
}

/// The "confirm in Unity" step at stage `s`.
fn confirm_step(s: Stage) -> Step {
    match s {
        Stage::Installing | Stage::OpenUnity | Stage::OtherServer => Step::Later,
        // However long the person takes, it is waited for: nothing stopped.
        Stage::Confirm | Stage::Lost | Stage::Working => Step::Waiting,
        Stage::Done | Stage::Installed | Stage::Reached => Step::Done,
        Stage::Declined | Stage::Gone => Step::Stopped(Tone::Warn),
        Stage::Failed => Step::Stopped(Tone::Danger),
    }
}

fn setup_footer(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    let s = stage(state);
    let open_project = |state: &mut State, ui: &mut Ui, primary: bool| {
        let Some(project) = state.flow.as_ref().map(|f| f.project.clone()) else { return };
        let b = Button::new(tr("Open project"))
            .icon(icons::PLAY)
            .variant(if primary { Variant::Primary } else { Variant::Secondary })
            .enabled(!state.running())
            .id_salt("setup-open");
        if widgets::activated(&b.show(ui)) {
            let ctx = ui.ctx().clone();
            state.open_unity(&ctx, &project, true);
            if let Some(f) = state.flow.as_mut() {
                f.unity_open = true;
                f.since = std::time::Instant::now();
            }
        }
    };
    // Unity's window to the front (the question, or My Avatar asking), when Unity has the project open.
    let show_unity = |state: &mut State, ui: &mut Ui| {
        let Some(project) = state.flow.as_ref().map(|f| f.project.clone()).filter(|p| state.session(&p.path).open()) else { return false };
        let b = Button::new(tr("Show Unity")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).id_salt("setup-show-unity");
        if widgets::activated(&b.show(ui)) {
            let ctx = ui.ctx().clone();
            state.show_editor(&ctx, &project);
        }
        true
    };
    let cancel = |state: &mut State, cx: &mut Cx, ui: &mut Ui| {
        let b = Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("setup-cancel");
        let b = b.show(ui);
        state.anchors.insert("setup-cancel".into(), b.rect);
        if widgets::activated(&b) {
            let ctx = ui.ctx().clone();
            state.cancel_setup(&ctx, cx);
        }
    };
    match s {
        Stage::Installing => {
            Button::new(tr("Working…")).variant(Variant::Secondary).enabled(false).id_salt("setup-working").show(ui);
        }
        Stage::Done | Stage::Reached => {
            show_unity(state, ui);
            if widgets::activated(&Button::new(tr("Done")).icon(icons::CHECK).variant(Variant::Primary).id_salt("setup-done").show(ui)) {
                state.close_modal(&ctx);
            }
        }
        Stage::Working => {
            show_unity(state, ui);
            // It does not go on by itself: done another way in Unity, or asked anew.
            if state.flow.as_ref().is_some_and(|f| matches!(f.progress, Some(setup::Progress::Working { held: true, .. }))) {
                let again = Button::new(tr("Ask again")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Secondary).enabled(!state.running()).id_salt("setup-ask-again").show(ui);
                state.anchors.insert("setup-ask-again".into(), again.rect);
                if widgets::activated(&again.on_hover_text(tr("Takes the unanswered question back and asks Unity again, in a new window"))) {
                    state.ask_setup_again();
                }
                let words = if updating(state).is_some() { tr("I updated it in Unity") } else { tr("I added it in Unity") };
                let done = Button::new(words).icon(icons::CHECK).variant(Variant::Secondary).id_salt("setup-done-there").show(ui);
                state.anchors.insert("setup-done-there".into(), done.rect);
                if widgets::activated(&done) {
                    state.setup_done_in_unity(&ctx, cx);
                }
            } else if widgets::activated(&Button::new(tr("Close")).variant(Variant::Ghost).id_salt("setup-close").show(ui)) {
                // Unity goes on by itself; the dialog only stops following it (above, where the row has no room, by its cross).
                state.close_modal(&ctx);
            }
        }
        Stage::Lost => {
            cancel(state, cx, ui);
            if !show_unity(state, ui) {
                open_project(state, ui, false);
            }
            let again = Button::new(tr("Ask again")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Primary).enabled(!state.running()).id_salt("setup-ask-again");
            if widgets::activated(&again.show(ui).on_hover_text(tr("Takes the unanswered question back and asks Unity again, in a new window"))) {
                state.ask_setup_again();
            }
        }
        Stage::OtherServer => {
            let reopening = state.flow.as_ref().is_some_and(|f| f.unity.reopening);
            let restart = state.unity_must_close() || state.flow.as_ref().is_some_and(|f| f.unity.switched);
            cancel(state, cx, ui);
            if reopening {
                show_unity(state, ui);
            }
            let there = !reopening && state.unity_asks_itself();
            let words = if there {
                tr("Ask again")
            } else if reopening {
                tr("Waiting for Unity to close…")
            } else if restart {
                tr("Restart Unity and continue")
            } else {
                tr("Connect Unity and continue")
            };
            let b = Button::new(words).icon(if there { icons::ARROW_COUNTER_CLOCKWISE } else if restart { icons::ARROW_CLOCKWISE } else { icons::LINK_SIMPLE }).variant(Variant::Primary).enabled(!reopening && !state.running()).id_salt("setup-other-server").show(ui);
            state.anchors.insert("setup-other-server".into(), b.rect);
            if widgets::activated(&b) {
                if there {
                    state.ask_there(&ctx);
                } else if restart {
                    state.reopen_for_setup(&ctx);
                } else {
                    state.switch_unity(&ctx);
                }
            }
        }
        Stage::Declined | Stage::Failed | Stage::Gone => {
            let again =
                Button::new(tr("Try again")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Primary).enabled(!state.running()).id_salt("setup-again");
            if widgets::activated(&again.show(ui)) {
                // Update & upload again, the same asset on the same avatar, as the gallery offers it now.
                let again = super::gallery_card::retry_of(state);
                if let Some((project, update)) = again {
                    state.update_item(&ctx, &project, &update, server(cx), Rect::NOTHING);
                } else if let Some((project, avatar)) = state.flow.as_ref().filter(|f| f.update.is_none()).map(|f| (f.project.clone(), f.avatar.clone())) {
                    let nano = state.flow.as_ref().is_none_or(|f| !f.packages_only);
                    state.install(&ctx, project, avatar, nano, server(cx), Rect::NOTHING);
                }
            }
            open_project(state, ui, false);
        }
        Stage::Installed | Stage::OpenUnity => {
            open_project(state, ui, true);
            if widgets::activated(&Button::new(tr("Close")).variant(Variant::Ghost).id_salt("setup-close").show(ui)) {
                state.close_modal(&ctx);
            }
        }
        Stage::Confirm => {
            cancel(state, cx, ui);
            if !show_unity(state, ui) {
                open_project(state, ui, false);
            }
            let hub = Button::new(tr("Unity Hub")).icon(icons::CUBE).variant(Variant::Ghost).id_salt("setup-hub");
            if widgets::activated(&hub.show(ui)) {
                if let Some(project) = state.flow.as_ref().map(|f| f.project.path.clone()) {
                    state.open_hub_for(&ctx, &project);
                }
            }
        }
    }
}

#[cfg(test)]
mod setup_stage_tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn flow(since: Instant) -> super::super::state::Flow {
        let project = Project { name: "N4N0 sample avatar".into(), ..Project::default() };
        let item = super::super::gallery_card::ItemUpdate { asset_id: 30, name: "N4N0".into(), from: "1.0.25".into(), to: "1.0.26".into() };
        super::super::state::Flow {
            project,
            avatar: Default::default(),
            request: Some("3b1f0000-0000-4000-8000-000000000001".into()),
            unity_open: true,
            result: None,
            packages_only: false,
            warning: None,
            acknowledged: false,
            update: Some(item),
            sent: None,
            progress: None,
            since,
            reached: None,
            ended: false,
            unity: Default::default(),
        }
    }

    /// Batch 1202, the recorded sequence of 2026-12-02: written, never answered (Toolkit's question lost in a script reload), then
    /// N4N0 1.0.26 put on the avatar by the person's own Update press. The dialog used to stay on "Confirm in Unity" for good; it now
    /// says after two minutes where the question is and what to do (Ask again, Show Unity, Cancel), and moves on to the upload once
    /// the version is there, however it got there.
    #[test]
    fn the_dialog_never_waits_silently_for_an_answer_that_does_not_come() {
        let t0 = Instant::now();
        let mut f = flow(t0);
        assert_eq!(stage_of(Some(&f), t0 + Duration::from_secs(10)), Stage::Confirm);
        assert_eq!(stage_of(Some(&f), t0 + Duration::from_secs(119)), Stage::Confirm);
        assert_eq!(stage_of(Some(&f), t0 + LOST_AFTER), Stage::Lost, "said, with what to do");
        assert_eq!(confirm_step(Stage::Lost), Step::Waiting, "never failed because the person took a while (batch 1236)");
        f.progress = Some(setup::Progress::Working { step: Some("Importing…".into()), asks: None, held: false });
        assert_eq!(stage_of(Some(&f), t0 + Duration::from_secs(300)), Stage::Working, "his own Update, under way");
        f.progress = Some(setup::Progress::Reached { version: "1.0.26".into() });
        assert_eq!(stage_of(Some(&f), t0 + Duration::from_secs(300)), Stage::Reached, "on to the upload");
        assert_eq!(confirm_step(Stage::Reached), Step::Done);
        // Asked again: the wait counts from then.
        let mut f = flow(t0 + Duration::from_secs(200));
        assert_eq!(stage_of(Some(&f), t0 + Duration::from_secs(250)), Stage::Confirm);
        // Unity's own answer always wins; a request removed with no answer is said as such.
        f.result = Some(setup::ResultFile { schema: 1, id: String::new(), status: setup::Status::Declined, message: String::new(), finished_utc: String::new(), installed: vec![], reason: None, unity_server: None, avatars: vec![] });
        assert_eq!(stage_of(Some(&f), t0), Stage::Declined);
        let mut f = flow(t0);
        f.progress = Some(setup::Progress::Gone);
        assert_eq!(stage_of(Some(&f), t0), Stage::Gone);
        // Unity not open: the person opens it first (no question to wait for yet).
        let mut f = flow(t0);
        f.unity_open = false;
        assert_eq!(stage_of(Some(&f), t0 + Duration::from_secs(600)), Stage::OpenUnity);
    }
}
