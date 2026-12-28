use super::*;

/// What a card's menu does: the actions of the item's window, the selection and the group, at hand on its card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    /// Reconstruct again, with or without the wearer (orbiters_core::picture::wearer_row).
    ReconstructWearer(orbiters_core::picture::WearerRow),
    Open,
    Edit,
    SharePublicly,
    ShareTo,
    Update,
    CopyLink,
    Copy,
    CopyLayers,
    Folder,
    Reconstruct,
    StopReconstruct,
    Unqueue,
    /// Its first 3D view on another of the person's computers (`made_on::key`), or here (0).
    MakeOn(u64),
    Download,
    OnOrbiters,
    Instance,
    World,
    Select,
    Export,
    Delete,
    /// A picture of another device: keep the copy here ("Keep on this device"; fetched first when it is not here).
    KeepHere,
    /// Stop fetching it from the other device.
    StopFetch,
    /// Set as background (batch 1232): the window's own background, a 3D capture through its step first.
    Background,
}

/// A capture's reconstruction as a row of its card's menu: the press it takes, what the row says, its glyph, and why it
/// takes none (none where it takes a press). A capture without a 3D view and without what makes one has no row: its card
/// says why.
pub(super) fn again_row(o: Offer, ready: bool) -> Option<(Menu, String, &'static str, Option<&'static str>)> {
    match o {
        Offer::Start { .. } => Some((Menu::Reconstruct, o.label().into(), icons::MAGIC_WAND, None)),
        Offer::Blocked { short, .. } => ready.then(|| (Menu::Reconstruct, o.label().into(), icons::MAGIC_WAND, Some(short))),
        Offer::Running { fraction, .. } | Offer::Paused { fraction, .. } => Some((Menu::StopReconstruct, tr!("Stop reconstruction · {percent}%", percent = format!("{:.0}", fraction * 100.0)), icons::X, None)),
        Offer::Away { fraction } => Some((Menu::Unqueue, tr!("Stop reconstruction · {percent}%", percent = format!("{:.0}", fraction * 100.0)), icons::X, None)),
        Offer::Waiting { .. } => Some((Menu::Unqueue, o.label().into(), icons::X, None)),
    }
}

/// A card's menu (a right press on it): what can be done with this item. A picture on this computer: Open, Edit, Share
/// publicly, Share to …, Copy (with its layers for a multi-layer picture), Show in folder; a 3D capture: Edit in 3D once
/// reconstructed, the shares, Copy public link once public, Export… once reconstructed, Reconstruct or Reconstruct again
/// (or its run to stop, or why not), Copy its picture, Open its folder; what is on Orbiters only: Ask to share
/// or the owner's shares, Copy, Download, Open on Orbiters; then the group's Instance… and World on VRChat, and Select
/// (or Deselect). With the card in a selection of several, Copy copies the selection. The picked action, once. Made only
/// as it opens and while it shows.
pub(super) fn card_menu(ui: &Ui, resp: &egui::Response, e: &Entry, select: &crate::pages::gallery_select::Selection, cx: &Cx, devices: &devices::State) -> Option<Menu> {
    orbiters_ui::popup::context_menu(
        ui,
        resp,
        "card-menu",
        || menu_rows(ui, resp, e, select, cx, devices),
        |(_, label, glyph, why)| {
            let item = orbiters_ui::popup::Item::new(label).icon(glyph);
            match *why {
                Some(why) => item.detail(tr(why)).disabled(),
                None => item,
            }
        },
    )
    .map(|row| row.0)
}

/// A row of a card's menu: what it does, says, its glyph, and why it takes no press (none where it takes one).
pub(super) type MenuRow = (Menu, String, &'static str, Option<&'static str>);

/// The rows of a card's menu ([`card_menu`]).
pub(super) fn menu_rows(ui: &Ui, resp: &egui::Response, e: &Entry, select: &crate::pages::gallery_select::Selection, cx: &Cx, devices: &devices::State) -> Vec<MenuRow> {
    let mut acts: Vec<(Menu, String, &'static str)> = vec![(Menu::Open, tr("Open").into(), icons::ARROWS_OUT)];
    // Another device's picture not here: open it (it comes first), keep it here, or stop it coming; nothing that needs its
    // bytes here before they are (sharing is offered once it is here, with the same steps as any picture of this computer).
    // One shared too has what its copy on Orbiters allows as well.
    let away = devices::owns(&e.key) && e.local.is_none();
    if away && e.remote.is_some() {
        acts.extend(devices::menu_rows(devices, cx, &e.key).into_iter().filter(|r| !matches!(r.0, Menu::Open | Menu::ShareTo)));
    } else if away {
        acts = devices::menu_rows(devices, cx, &e.key);
        if e.instance.is_some() {
            acts.push((Menu::Instance, tr("Instance…").into(), icons::INFO));
        }
        if e.world_id.starts_with("wrld_") {
            acts.push((Menu::World, tr("World on VRChat").into(), icons::GLOBE_HEMISPHERE_WEST));
        }
        return acts.into_iter().map(|(menu, label, glyph)| (menu, label, glyph, None)).collect();
    }
    if !away && devices.kept(&e.key) == Some(false) {
        acts.extend(devices::menu_rows(devices, cx, &e.key));
    }
    // Why the row at this place takes no press.
    let mut off: Option<(usize, &'static str)> = None;
    let item = e.remote.as_ref();
    let public = item.is_some_and(|i| i.public);
    let several = select.has(&e.key) && select.keys.len() > 1;
    let delete = |acts: &mut Vec<(Menu, String, &'static str)>| {
        // (Without how many: what is only on Orbiters stays, the question says the number.)
        acts.push((Menu::Delete, if several { tr("Delete the selected") } else { tr("Delete") }.into(), icons::TRASH));
    };
    let copy = |what: &str| if several { tr!("Copy the {count} selected", count = select.keys.len()) } else { tr(what).to_string() };
    let mine_shares = |acts: &mut Vec<(Menu, String, &'static str)>| {
        if e.edited_since_upload() && item.is_none_or(|i| i.hidden.is_none()) {
            // As its window says it: shared (publicly or with friends), or only uploaded.
            let label = if item.is_some_and(|i| i.public || !i.grants.is_empty()) { tr("Update the shared capture") } else { tr("Update the uploaded copy") };
            acts.push((Menu::Update, label.into(), icons::CLOUD_ARROW_UP));
        }
        if e.ready && item.is_none_or(|i| i.can_share && i.hidden.is_none()) {
            if !public {
                acts.push((Menu::SharePublicly, tr("Share publicly").into(), icons::GLOBE));
            }
            acts.push((Menu::ShareTo, tr("Share to …").into(), icons::USERS));
        }
    };
    match &e.local {
        Some(controller::Local::Video { .. }) => {
            acts[0] = (Menu::Open, tr("Play video").into(), icons::PLAY);
            acts.push((Menu::Edit, tr("Edit").into(), icons::SLIDERS_HORIZONTAL));
            acts.push((Menu::Copy, copy(mark("Copy")), icons::COPY));
            acts.push((Menu::Background, tr("Set as background").into(), icons::IMAGE));
            acts.push((Menu::Folder, tr("Show in folder").into(), icons::FOLDER_OPEN));
            delete(&mut acts);
        }
        Some(controller::Local::Picture(_)) => {
            acts.push((Menu::Edit, tr("Edit").into(), icons::SLIDERS_HORIZONTAL));
            mine_shares(&mut acts);
            acts.push((Menu::Copy, copy(mark("Copy")), icons::COPY));
            if !e.layers().is_empty() && !several {
                acts.push((Menu::CopyLayers, tr("Copy with its layers").into(), icons::STACK));
            }
            acts.push((Menu::Background, tr("Set as background").into(), icons::IMAGE));
            acts.push((Menu::Folder, tr("Show in folder").into(), icons::FOLDER_OPEN));
            if deletable(e, cx.snap) {
                delete(&mut acts);
            }
        }
        Some(controller::Local::Session(_)) => {
            let row = again::offer_of(e, cx.snap).and_then(|o| again_row(o, e.ready));
            let mut reconstruct = |acts: &mut Vec<(Menu, String, &'static str)>| {
                if let Some((m, label, glyph, why)) = row.clone() {
                    if let Some(why) = why {
                        off = Some((acts.len(), why));
                    }
                    acts.push((m, label, glyph));
                }
                // Where else it can be made, while it has none yet.
                if let Some(controller::Local::Session(dir)) = e.local.as_ref().filter(|_| !e.ready && row.as_ref().is_some_and(|r| r.3.is_none())) {
                    let ways = cx.snap.plan(dir).map(|p| p.ways).unwrap_or_default();
                    acts.extend(ways.into_iter().take(2).map(|w| (Menu::MakeOn(w.device.as_deref().map_or(0, crate::made_on::key)), w.label, icons::DESKTOP)));
                }
            };
            // Without a 3D view it is the first thing to do; with one, it stands with what else is done to it.
            if !e.ready {
                reconstruct(&mut acts);
            }
            if e.ready && cx.gpu.is_some() {
                acts.push((Menu::Edit, tr("Edit in 3D").into(), icons::SLIDERS_HORIZONTAL));
            }
            mine_shares(&mut acts);
            if public {
                acts.push((Menu::CopyLink, tr("Copy public link").into(), icons::LINK_SIMPLE));
            }
            if e.ready {
                acts.push((Menu::Export, tr("Export…").into(), icons::UPLOAD_SIMPLE));
                reconstruct(&mut acts);
                // Read at the right press and kept with the card: an open menu is made every frame.
                if let Some(controller::Local::Session(dir)) = &e.local {
                    let row_id = resp.id.with("wearer-row");
                    let ctx = ui.ctx();
                    if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary)) && resp.contains_pointer() {
                        let row = orbiters_core::picture::wearer_row(dir);
                        ctx.data_mut(|d| d.insert_temp(row_id, row));
                    }
                    if let Some(Some(row)) = ctx.data(|d| d.get_temp::<Option<orbiters_core::picture::WearerRow>>(row_id)) {
                        if matches!(again::offer_of(e, cx.snap), Some(Offer::Start { .. })) {
                            acts.push((Menu::ReconstructWearer(row), row.label().into(), if row.takes_out() { icons::USER_MINUS } else { icons::USER_PLUS }));
                        }
                    }
                }
            }
            acts.push((Menu::Copy, copy(mark("Copy its picture")), icons::COPY));
            if e.ready && cx.gpu.is_some() {
                acts.push((Menu::Background, tr("Set as background").into(), icons::IMAGE));
            }
            acts.push((Menu::Folder, tr("Open its folder").into(), icons::FOLDER_OPEN));
            if deletable(e, cx.snap) {
                delete(&mut acts);
            }
        }
        None => {
            match item {
                Some(i) if i.mine => mine_shares(&mut acts),
                Some(i) if i.can_share && i.hidden.is_none() => acts.push((Menu::ShareTo, tr("Ask to share").into(), icons::PAPER_PLANE_TILT)),
                _ => {}
            }
            let capture = item.is_some_and(|i| i.kind == orbiters_core::shares::Kind::Capture);
            if capture && public {
                acts.push((Menu::CopyLink, tr("Copy public link").into(), icons::LINK_SIMPLE));
            }
            // A copy of a picture from Orbiters edited (its full picture fetched), saved among this computer's.
            if !capture && crate::pages::editor::can_edit(e, cx.snap.settings.development) {
                acts.push((Menu::Edit, tr("Edit").into(), icons::SLIDERS_HORIZONTAL));
            }
            if select.can_hand_out(e) {
                acts.push((Menu::Copy, copy(if capture { mark("Copy its picture") } else { mark("Copy") }), icons::COPY));
                if !capture {
                    acts.push((Menu::Download, tr("Download").into(), icons::DOWNLOAD_SIMPLE));
                }
            }
            if crate::pages::community::owns(&e.key) || assets::owns(&e.key) || capture && public {
                acts.push((Menu::OnOrbiters, tr("Open on Orbiters").into(), icons::ARROW_SQUARE_OUT));
            }
            if uploaded(e) {
                delete(&mut acts);
            }
        }
    }
    if e.instance.is_some() && !crate::pages::community::owns(&e.key) && !assets::owns(&e.key) {
        acts.push((Menu::Instance, tr("Instance…").into(), icons::INFO));
    }
    if e.world_id.starts_with("wrld_") {
        acts.push((Menu::World, tr("World on VRChat").into(), icons::GLOBE_HEMISPHERE_WEST));
    }
    let selected = select.has(&e.key);
    acts.push((Menu::Select, if selected { tr("Deselect") } else { tr("Select") }.into(), if selected { icons::X_CIRCLE } else { icons::CHECK_CIRCLE }));
    acts.into_iter().enumerate().map(|(i, (menu, label, glyph))| (menu, label, glyph, off.filter(|(at, _)| *at == i).map(|(_, why)| why))).collect()
}

/// Where a card's menu opens what it opens (as a press on the card would, the instance popover from the card).
pub(super) struct Opened<'a> {
    pub(super) clicked: &'a mut Option<(Entry, Rect)>,
    pub(super) community: &'a mut Option<(String, Rect)>,
    pub(super) asset: &'a mut Option<(String, Rect)>,
    pub(super) instance: &'a mut Option<(Entry, Rect)>,
}

/// Whether a card's Delete takes this one: a file or a folder of this computer's own (a copy of another computer's picture is that
/// computer's), and no capture that is being reconstructed (its menu stops that).
pub(super) fn deletable(e: &Entry, snap: &crate::state::Snapshot) -> bool {
    match &e.local {
        Some(controller::Local::Video { .. }) => true,
        Some(controller::Local::Picture(_)) => !devices::owns(&e.key),
        Some(controller::Local::Session(_)) => {
            !devices::owns(&e.key) && !matches!(again::offer_of(e, snap), Some(Offer::Running { .. } | Offer::Paused { .. } | Offer::Away { .. }))
        }
        None => false,
    }
}

/// Whether it is an upload of the member's own, which Delete can take from Orbiters.
pub(super) fn uploaded(e: &Entry) -> bool {
    e.remote.as_ref().is_some_and(|i| i.mine) && !crate::pages::community::owns(&e.key) && !assets::owns(&e.key) && !devices::owns(&e.key)
}

/// What Delete asks about: the card's own, or with it in a selection all of that which can be deleted.
pub(super) fn to_delete(entries: &[Entry], select: &crate::pages::gallery_select::Selection, e: &Entry, snap: &crate::state::Snapshot) -> Option<PendingDelete> {
    let these: Vec<&Entry> = if select.has(&e.key) { entries.iter().filter(|o| select.has(&o.key)).collect() } else { vec![e] };
    let online: Vec<Entry> = these.iter().filter(|e| uploaded(e)).map(|e| (*e).clone()).collect();
    let these: Vec<&Entry> = these.into_iter().filter(|e| deletable(e, snap)).collect();
    let Some(first) = these.first() else {
        let name = online.first()?.world_name.clone();
        return Some(PendingDelete { items: Vec::new(), name, online, also: true, cancel_rect: None, confirm_rect: None });
    };
    let file = |p: &std::path::Path| p.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).map(str::to_owned);
    let name = match first.local.as_ref()? {
        controller::Local::Session(_) => first.world_name.clone(),
        l => file(l.path()).unwrap_or_else(|| first.world_name.clone()),
    };
    Some(PendingDelete {
        name,
        online,
        also: false,
        items: these
            .iter()
            .filter_map(|e| {
                let local = e.local.clone()?;
                // A picture VRChat saved in layers is all of its files.
                let layers = e.layers().iter().map(|l| l.path.clone()).filter(|p| p != local.path()).collect();
                Some((local, layers))
            })
            .collect(),
        cancel_rect: None,
        confirm_rect: None,
    })
}

/// Moves pictures (`picture` does one) and videos (`video`) to the bin, each on its own; answers what was not moved, and why.
fn delete_files(
    items: Vec<(controller::Local, Vec<std::path::PathBuf>)>,
    video: &dyn Fn(&std::path::Path) -> anyhow::Result<()>,
    picture: &dyn Fn(&std::path::Path) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut left = None;
    for (local, layers) in items {
        for path in std::iter::once(local.path()).chain(layers.iter().map(|p| p.as_path())) {
            // (One already gone is what was asked for.)
            let moved = match local {
                controller::Local::Video { .. } => video(path),
                _ if path.exists() => picture(path),
                _ => Ok(()),
            };
            if let Err(e) = moved {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                left.get_or_insert_with(|| anyhow::anyhow!("{}", tr!("{name} was not deleted: {error}", name = name, error = e)));
            }
        }
    }
    left.map_or(Ok(()), Err)
}

pub(super) fn show_delete_confirm(ctx: &egui::Context, cx: &mut Cx, state: &mut State) {
    let Some(pending) = state.delete_confirm.as_mut() else {
        return;
    };
    let viewport = ctx.content_rect();
    let mut cancelled = false;
    let mut confirmed = false;

    orbiters_ui::front::area(ctx, Id::unique("gallery-delete-confirm"), Order::Foreground, true)
        .fixed_pos(viewport.min)
        .show(ctx, |ui| {
            ui.set_min_size(viewport.size());
            let scrim = ui.interact(viewport, Id::unique("gallery-delete-scrim"), Sense::click());
            let behind = orbiters_ui::glass::page(ui.painter(), Id::unique("gallery-delete-glass"), viewport, Color32::from_black_alpha(180), 1.0);

            let panel_w = 400.0_f32.min(viewport.width() - 32.0).max(260.0);
            // Where `video_rec::recycle` puts it: a Mac's Trash, Windows' Recycle Bin.
            let mac = cfg!(target_os = "macos");
            let only_online = pending.items.is_empty();
            let mut body = match (pending.items.len(), mac) {
                (0, _) => String::new(),
                (1, true) => tr!("Moves \"{name}\" to the Trash.", name = pending.name),
                (1, false) => tr!("Moves \"{name}\" to the Recycle Bin.", name = pending.name),
                (_, true) => tr("Moves them to the Trash.").into(),
                (_, false) => tr("Moves them to the Recycle Bin.").into(),
            };
            if only_online {
                body = tr("It is only on Orbiters, and will be gone for good, for you and everyone who sees it.").into();
            } else if pending.also {
                body = format!("{body} {}", tr("What is on Orbiters is gone for good, for you and everyone who sees it."));
            } else if !pending.online.is_empty() {
                body = format!("{body} {}", tr("What is on Orbiters stays there."));
            }
            let title = match pending.items.as_slice() {
                [(controller::Local::Video { .. }, _)] => tr("Delete this video?").to_string(),
                [(controller::Local::Picture(_), _)] => tr("Delete this picture?").to_string(),
                [(controller::Local::Session(_), _)] => tr("Delete this 3D capture?").to_string(),
                [] if pending.online.len() == 1 && pending.online[0].remote.as_ref().is_some_and(|i| i.kind == orbiters_core::shares::Kind::Picture) => tr("Delete this picture from Orbiters?").to_string(),
                [] if pending.online.len() == 1 => tr("Delete this 3D capture from Orbiters?").to_string(),
                [] => tr!("Delete the {count} selected from Orbiters?", count = pending.online.len()),
                all => tr!("Delete the {count} selected?", count = all.len()),
            };
            let body = |w: f32| Txt::new(body.clone(), 13.0).color(theme::fg_2()).line_height(19.0).job(w);
            let switch = !only_online && !pending.online.is_empty();
            let panel_h = 146.0 + if switch { 44.0 } else { 0.0 } + ui.painter().layout_job(body(panel_w - 40.0)).size().y.max(20.0);
            let panel = Rect::from_center_size(viewport.center(), vec2(panel_w, panel_h));

            if (scrim.clicked() && ctx.pointer_interact_pos().is_some_and(|p| !panel.contains(p)))
                || ctx.input(|i| i.key_pressed(egui::Key::Escape))
            {
                cancelled = true;
            }

            let _words = theme::wear(&behind.window(ui.painter(), panel, 18.0).tokens());
            let mut inner = ui.new_child(UiBuilder::new().max_rect(panel.shrink(20.0)).id_salt("gallery-delete-inner"));
            let ui = &mut inner;
            let w = ui.available_width();
            let (tr_rect, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
            widgets::text_truncated(
                ui.painter(),
                pos2(tr_rect.left(), tr_rect.center().y),
                Align2::LEFT_CENTER,
                &Txt::new(title, 16.0).weight(weight::SEMIBOLD).color(theme::fg()),
                w,
            );
            ui.add_space(6.0);
            let galley = ui.painter().layout_job(body(w));
            let (br, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(20.0)), Sense::hover());
            ui.painter().galley(br.min, galley, theme::fg_2());
            if switch {
                let row = Rect::from_min_size(pos2(br.left(), br.bottom() + 14.0), vec2(w, 28.0));
                let words = Txt::new(tr("Delete from Orbiters too"), 13.0).color(theme::fg());
                widgets::text_truncated(ui.painter(), pos2(row.left(), row.center().y), Align2::LEFT_CENTER, &words, w - 60.0);
                let mut on = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(row.right() - 48.0, row.top()), row.max)).id_salt("gallery-delete-online"));
                widgets::toggle(&mut on, "gallery-delete-also", &mut pending.also);
            }

            let btn_row = Rect::from_min_max(pos2(panel.left() + 20.0, panel.bottom() - 56.0), pos2(panel.right() - 20.0, panel.bottom() - 20.0));
            let mut bu = ui.new_child(UiBuilder::new().max_rect(btn_row).id_salt("gallery-delete-buttons"));
            bu.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let del_btn = Button::new(tr("Delete")).variant(Variant::Danger).size(Size::Sm).id_salt("gallery-delete-yes");
                let del_w = del_btn.desired_width(ui);
                let (del_r, _) = ui.allocate_exact_size(vec2(del_w, 34.0), Sense::hover());
                pending.confirm_rect = Some(del_r);
                if del_btn.confirm_at(ui, del_r) {
                    confirmed = true;
                }
                ui.add_space(8.0);
                let cancel_btn = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("gallery-delete-no");
                let cancel_w = cancel_btn.desired_width(ui);
                let (cancel_r, _) = ui.allocate_exact_size(vec2(cancel_w, 34.0), Sense::hover());
                pending.cancel_rect = Some(cancel_r);
                if cancel_btn.show_at(ui, cancel_r).clicked() {
                    cancelled = true;
                }
            });
        });

    if cancelled {
        state.delete_confirm = None;
        return;
    }
    let Some(pending) = state.delete_confirm.take_if(|_| confirmed) else {
        return;
    };
    let shown = state.video_viewer.as_ref().map(|v| v.path.clone());
    if pending.items.iter().any(|(l, _)| Some(l.path()) == shown.as_deref()) {
        state.video_viewer = None;
    }
    state.select.clear();
    if pending.also && !pending.online.is_empty() {
        let mut online = pending.online.into_iter();
        let (entry, id) = (online.next().expect("one at least"), uuid::Uuid::new_v4().to_string());
        let server = if cx.snap.settings.development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
        cx.ctl.capture_share(controller::Request { id: id.clone(), server, entry, extra: online.collect(), operation: controller::Operation::Delete });
        state.deleting = Some(id);
    }
    // A capture goes with whatever is going on with it (the service says how that went); files on a thread of their own.
    let (sessions, files): (Vec<_>, Vec<_>) = pending.items.into_iter().partition(|(l, _)| matches!(l, controller::Local::Session(_)));
    for (local, _) in &sessions {
        cx.ctl.trash_session(local.path().to_path_buf());
    }
    if !files.is_empty() {
        #[cfg(test)]
        if let Some(bin) = state.deleter.clone() {
            let done = delete_files(files, bin.as_ref(), bin.as_ref());
            return deleted(ctx, cx, state, done);
        }
        state.delete_job = Job::spawn(ctx, move || delete_files(files, &crate::controller::video_rec::delete_video, &crate::controller::video_rec::recycle));
    }
}

/// What was deleted from Orbiters leaves the page once it is gone there (the service says how it went).
pub(super) fn online_deleted(cx: &Cx, state: &mut State) {
    let Some(done) = state.deleting.as_ref().and_then(|id| cx.snap.capture_shares.iter().find(|j| j.id == *id)).and_then(|j| j.outcome.clone()) else { return };
    state.deleting = None;
    if let controller::Outcome::Deleted { items, .. } = done {
        state.feed.items.retain(|i| !items.contains(&(i.kind, i.id)));
        (state.local_dirty, state.shown_key, state.listed) = (true, None, None);
    }
}

/// The files a Delete was about were moved, or some were not: the page lists what is there.
pub(super) fn deleted(ctx: &egui::Context, cx: &mut Cx, state: &mut State, done: anyhow::Result<()>) {
    state.local_dirty = true;
    state.shown_key = None;
    state.listed = None;
    if done.is_ok() {
        state.select.say(ctx, &tr!("Moved to the {bin}", bin = tr(crate::words::BIN)));
    }
    cx.run(ctx, done);
}

/// Does what a card's menu picked (`thumb`: its picture, where windows grow out of).
#[allow(clippy::too_many_arguments)]
pub(super) fn act_menu(ctx: &egui::Context, cx: &mut Cx, state: &mut State, entries: &[Entry], e: Entry, thumb: Rect, m: Menu, opened: &mut Opened<'_>) {
    let server = if cx.snap.settings.development { Server::Development } else { Server::Production };
    match m {
        Menu::Open if crate::pages::community::owns(&e.key) => *opened.community = Some((e.key.clone(), thumb)),
        Menu::Open if assets::owns(&e.key) => *opened.asset = Some((e.key.clone(), thumb)),
        Menu::Open => *opened.clicked = Some((e, thumb)),
        Menu::KeepHere => state.devices.keep(cx, &e.key),
        // Another device's picture not here: fetched first, then its window opens on sharing (S05).
        Menu::ShareTo | Menu::SharePublicly if devices::owns(&e.key) && e.local.is_none() && e.remote.is_none() => {
            state.devices.share(cx, &e);
        }
        Menu::StopFetch => state.devices.stop(cx, &e.key),
        Menu::Edit if e.is_video() => {
            state.dialog = None;
            state.video_viewer = Some(state.open_video(ctx, e, true).from(thumb, picture_radius(state.layout)));
            state.from_card = true;
        }
        Menu::Delete => state.delete_confirm = to_delete(entries, &state.select, &e, cx.snap),
        // A picture from Orbiters: the editor at once (what was already fetched for a drag or a copy is not fetched again).
        Menu::Edit if e.local.is_none() => {
            if let Some(source) = crate::pages::editor::source_of(&e, cx.snap.settings.development) {
                if let Some(fetched) = state.select.fetched(&e.key) {
                    crate::pages::editor::files::seed(&source, &fetched);
                }
                state.editor = Some(crate::pages::editor::Editor::open(ctx, source, e.world_name.clone()));
            }
        }
        // The item's window out of its card, then what was picked in it (one window built: it is large on the stack).
        Menu::Edit | Menu::SharePublicly | Menu::ShareTo | Menu::Update => {
            state.from_card = true;
            let radius = picture_radius(state.layout);
            let d = state.dialog.insert(Dialog::new(ctx, e, m == Menu::ShareTo).from(thumb, radius));
            match m {
                Menu::Edit => d.edit(ctx, cx.snap.settings.development),
                Menu::SharePublicly => d.public(ctx, server),
                Menu::Update => d.update(ctx, server),
                _ => {}
            }
        }
        // Edited since it was shared: its link would show it as it was. Its window updates it first, then copies the link
        // (as the window's own Copy public link does).
        Menu::CopyLink if e.edited_since_upload() && e.remote.as_ref().is_some_and(|i| i.public) => {
            state.from_card = true;
            let radius = picture_radius(state.layout);
            state.dialog.insert(Dialog::new(ctx, e, false).from(thumb, radius)).update_then_copy_link(ctx, server);
        }
        Menu::CopyLink => {
            if let Some(item) = e.remote.as_ref().filter(|i| i.public) {
                let world = if item.world.id.is_empty() { &e.world_id } else { &item.world.id };
                ctx.copy_text(sharing::public_link(server, world, item.id));
                state.select.say(ctx, tr("Public link copied: paste it in Discord or anywhere, its picture shows with it"));
            }
        }
        Menu::Copy => {
            let keys: Vec<String> =
                if state.select.has(&e.key) { entries.iter().filter(|o| state.select.has(&o.key)).map(|o| o.key.clone()).collect() } else { vec![e.key.clone()] };
            state.select.copy(ctx, keys, entries);
        }
        Menu::CopyLayers => {
            let mut files: Vec<std::path::PathBuf> = Vec::new();
            if let Some(controller::Local::Picture(p)) = e.local.as_ref().filter(|_| e.has_composite()) {
                files.push(p.clone());
            }
            files.extend(e.layers().iter().map(|l| l.path.clone()));
            state.select.copy_paths(ctx, &files);
        }
        Menu::Background => {
            if let Some(local) = &e.local {
                sharing::set_as_background(ctx, local, &e.world_name);
            }
        }
        Menu::Folder => {
            let result = match &e.local {
                Some(controller::Local::Picture(p) | controller::Local::Video { path: p, .. }) => crate::pages::editor::files::reveal(p),
                Some(controller::Local::Session(d)) => crate::controller::open_path(d),
                None => Ok(()),
            };
            cx.run(ctx, result);
        }
        Menu::Reconstruct => {
            if let Some(controller::Local::Session(dir)) = &e.local {
                state.again = again::press(ctx, cx, dir, &e.world_name, e.remote.as_deref(), thumb);
            }
        }
        Menu::ReconstructWearer(row) => {
            if let Some(controller::Local::Session(dir)) = &e.local {
                match (orbiters_core::picture::WearerChoice { take_out: row.takes_out() }).save(dir) {
                    Ok(()) => state.again = again::press(ctx, cx, dir, &e.world_name, e.remote.as_deref(), thumb),
                    Err(e) => {
                        cx.run(ctx, Err(e));
                    }
                }
            }
        }
        Menu::StopReconstruct => {
            cx.ctl.stop_reconstruction();
        }
        Menu::Unqueue => {
            if let Some(controller::Local::Session(dir)) = &e.local {
                cx.ctl.unqueue_reconstruction(dir.clone());
            }
        }
        Menu::MakeOn(computer) => {
            if let Some(controller::Local::Session(dir)) = &e.local {
                let device = cx.snap.computer_of(computer);
                if computer == 0 || device.is_some() {
                    cx.ctl.reconstruct_on(dir.clone(), device);
                }
            }
        }
        Menu::Download => {
            save(state, ctx, &e);
        }
        Menu::OnOrbiters => {
            let link = if crate::pages::community::owns(&e.key) {
                e.world_id.strip_prefix("gallery:").map(|g| format!("{}gallery?tab=gallery-{g}", server.website()))
            } else if assets::owns(&e.key) {
                state.assets.page(&e.key, server)
            } else {
                e.remote.as_ref().filter(|i| i.public).map(|i| sharing::public_link(server, if i.world.id.is_empty() { &e.world_id } else { &i.world.id }, i.id))
            };
            if let Some(link) = link {
                let result = crate::controller::open_url(&link);
                cx.run(ctx, result);
            }
        }
        Menu::Export => {
            if let Some(controller::Local::Session(dir)) = &e.local {
                state.export = Some(crate::pages::splat_export::Export::open(ctx, dir, &e.world_name, thumb));
            }
        }
        Menu::Instance => *opened.instance = Some((e, thumb)),
        Menu::World => {
            let result = crate::controller::open_url(&format!("https://vrchat.com/home/world/{}", e.world_id));
            cx.run(ctx, result);
        }
        Menu::Select => state.select.toggle(&e.key),
    }
}

/// Saves a picture from Orbiters on this computer; the bar says how far it is ([`crate::pages::gallery_select::Selection::bar`]).
pub(super) fn save(state: &mut State, ctx: &egui::Context, e: &Entry) {
    if let Some(job) = state.select.download_job(ctx, e) {
        state.download_job = Job::spawn(ctx, job);
    }
}
