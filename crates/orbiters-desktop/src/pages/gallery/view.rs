use super::*;

/// The margin under the page's last line.
const UNDER: f32 = 40.0;

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, capture: &mut crate::pages::capture::State, projects: &mut crate::pages::projects::State) -> bool {
    let ctx = ui.ctx().clone();
    state.requests.poll(&ctx, cx);
    let page = ui.max_rect();
    let now = anim::time(&ctx);
    let development = cx.snap.settings.development;
    let server = if development { Server::Development } else { Server::Production };
    // The layout the settings keep, unless it was just chosen here (the tray saves it a moment later).
    let saved = cx.snap.settings.photos_layout;
    if !state.fixture && state.layout_saved != Some(saved) {
        state.layout_saved = Some(saved);
        state.layout = saved;
    }
    let layout = state.layout;
    let saved_size = cx.snap.settings.photos_card_size;
    if !state.fixture && state.card_size_saved != Some(saved_size) {
        state.card_size_saved = Some(saved_size);
        state.card_size = Some(arrangement::size_of(saved_size));
    }
    let tiles = arrangement::tiles(layout);
    follow_locals(state, ui, cx, server);
    if state.pictures.is_none() {
        state.pictures = Some(crate::worlds::Pictures::with_backend(&ctx, Some(cx.ctl.clone())));
    }
    follow_lists(state, &ctx, cx, server);
    if state.devices.poll(&ctx, cx) {
        state.shown_key = None;
    }
    if !state.fixture {
        state.fetched.follow(&ctx, cx.ctl.library_version(), server);
    }
    asked_picture(state, &ctx, now);
    if let Some(r) = state.feed_job.take().and_then(|r| r.take_for(state.account.owner())) {
        land_feed(state, r, anim::time(&ctx));
    }

    if let Some(hashes) = state.hash_job.take() {
        for entry in &mut state.locals {
            if let Some(controller::Local::Picture(path)) = &entry.local {
                if let Some(hash) = hashes.get(path) {
                    entry.source_key = Some(hash.clone());
                }
            }
        }
        state.shown_key = None;
    }
    if let Some(e) = state.select.save_again() {
        super::actions::save(state, &ctx, &e);
    }
    if let Some(r) = state.delete_job.take() {
        super::actions::deleted(&ctx, cx, state, r);
    }
    super::actions::online_deleted(cx, state);
    if let Some(r) = state.download_job.take() {
        let saving = state.select.saved();
        match r {
            Ok(path) => {
                state.select.say(&ctx, tr("Saved in Documents › Orbiters › Downloaded pictures"));
                let result = crate::pages::editor::files::reveal(&path);
                cx.run(&ctx, result);
            }
            Err(e) if matches!(e.downcast_ref(), Some(orbiters_core::transfer::Ended::Stopped)) => {}
            Err(e) => state.select.not_saved(&ctx, &e, saving),
        }
    }
    if state.filter.own() && state.asked.as_ref().is_some_and(|(_, q)| *q != state.sent_query()) {
        crate::pages::frame_in(&ctx, 0.3 - (now - state.query_changed));
    }
    let head = Rect::from_min_size(pos2(page.left() + crate::pages::PAD_X, page.top() + cx.top + 8.0), vec2(page.width() - crate::pages::PAD_X * 2.0, crate::pages::HEADING_H));
    let narrow = head.width() < 690.0;
    // The filters on one line, the layout, Requests and the search on the right; narrower, the layout and the search
    // go under them.
    // (Also when the row does not fit in this language: the filters ran under the layout picker in Portuguese.)
    let unseen = unseen_badge(cx.snap.shared_inbox.unseen);
    let stacked = row_stacks(head.width(), widgets::segmented_width(ui, &filter_options(unseen.as_deref()), false), requests_button().desired_width(ui));
    // Communities: the galleries as chips under the filters.
    let chips_h = if state.filter == Filter::Communities { 46.0 } else { 0.0 };
    let controls = Rect::from_min_size(pos2(head.left(), head.bottom() + 14.0), vec2(head.width(), if stacked { 88.0 } else { 40.0 } + chips_h));
    let top = controls.bottom() + 20.0;
    let q = state.query.trim().to_lowercase();
    let shown_key = (state.filter, q.clone());
    let entries = if state.shown_key.as_ref() == Some(&shown_key) {
        std::mem::take(&mut state.shown)
    } else {
        state.shown_key = Some(shown_key);
        state.select.list_changed();
        state.entries_rev += 1;
        state.shared_count = state.feed.items.iter().filter(|i| !i.mine).count();
        hash_what_may_match(&ctx, state);
        let mut entries: Vec<Entry> = state
            .locals
            .iter()
            .filter(|_| state.filter.own() && state.filter != Filter::Shared && !state.fixture_server_only)
            // Screenshots: one of this computer's, and the made-up pictures.
            .enumerate()
            .filter(|(n, e)| !state.fixture || *n == 0 || state.fixture_extra.iter().any(|x| x.key == e.key))
            .map(|(_, e)| e)
            .cloned()
            .collect();
        // The visit history, read only when a shared picture's world has no name from Orbiters.
        let mut history: Option<orbiters_core::visited::History> = None;
        #[cfg(test)]
        let history_at = state.sources.as_ref().map(|s| s.0.clone());
        #[cfg(not(test))]
        let history_at: Option<std::path::PathBuf> = None;
        for item in &state.feed.items {
            if state.filter == Filter::Mine && !item.mine || state.filter == Filter::Shared && item.mine || !state.filter.own() {
                continue;
            }
            if let Some(e) = entries.iter_mut().find(|e| controller::matches_item(e, item)) {
                e.remote = Some(Box::new(item.clone()));
                // Orbiters' name when it has one; else the one this computer gave it (never the raw id Orbiters falls back to).
                if let Some(name) = controller::item_world_name(&item.world) {
                    e.world_name = name.to_string();
                }
                if e.instance.is_none() {
                    e.instance = item.instance_id.clone();
                }
            } else {
                let mut e = controller::remote_entry(item.clone());
                if controller::item_world_name(&item.world).is_none() {
                    e.world_name = controller::shared_world_name(&item.world, |id| known_world_name(&state.locals, &mut history, history_at.as_deref(), id));
                }
                if !state.fixture {
                    // On Orbiters only (its folder here deleted, or never here): the picture Orbiters keeps of it.
                    e.picture = controller::remote_picture(item, development, false).or(e.picture);
                }
                if state.fixture_server_only {
                    e.picture = controller::remote_picture(item, development, false);
                } else if state.fixture {
                    e.picture = state.locals.iter().filter_map(|e| e.picture.clone()).nth(if item.mine { 0 } else { 1 });
                }
                entries.push(e);
            }
        }
        // The member's other devices' pictures: theirs as much as this computer's (All and Mine).
        let theirs = state.filter.own() && state.filter != Filter::Shared && !state.fixture_server_only;
        let joined = if theirs { state.devices.join(&mut entries) } else { Default::default() };
        let find = orbiters_core::search::Query::new(&q);
        entries.retain(|e| {
            find.matches(&e.world_name)
                || (!e.video_notes().is_empty() && find.matches(e.video_notes()))
                || e.people.iter().any(|p| find.matches(p))
                || (e.is_video()
                    && e.local
                        .as_ref()
                        .and_then(|l| l.path().file_stem())
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| find.matches(s)))
        });
        if theirs {
            entries.extend(state.devices.entries(&find).into_iter().filter(|e| !joined.contains(&e.key)));
        }
        if state.filter.communities() {
            entries.extend(state.community.entries(&find));
        }
        if state.filter.assets() {
            entries.extend(state.assets.entries(&find, development));
        }
        entries.retain(|e| state.filter.shows(e));
        entries.sort_by_key(|e| std::cmp::Reverse(e.taken));
        state.community.gather(&mut entries);
        entries
    };

    // The card the window came out of is left out while the window draws it (riding under it as it leaves and lands)
    // and covers it, until the window landed back on it.
    // (A multi-layer picture's window showing one of its layers still belongs to the picture's card.)
    let video = state.video_viewer.as_ref();
    let open_key = (state.dialog.as_ref().filter(|d| state.from_card && d.hides_source()).map(|d| d.layers.card_key(&d.entry).to_owned()))
        .or_else(|| video.filter(|v| state.from_card && v.hides_source()).map(|v| v.entry.key.clone()));
    let window_key = state.dialog.as_ref().map(|d| d.layers.card_key(&d.entry).to_owned()).or_else(|| video.map(|v| v.entry.key.clone()));
    let mut window_card: Option<(sharing::Source, Option<TextureHandle>)> = None;
    let loading = if state.filter == Filter::Communities {
        state.community.loading() && state.community.count() == 0
    } else if state.filter == Filter::Assets {
        state.assets.loading() && state.assets.count() == 0
    } else {
        state.local_job.running() || (state.feed_job.running() && state.feed.items.is_empty())
    };
    let from = orbiters_ui::blur::next_shape(ui);
    let mut gu = ui.new_child(UiBuilder::new().max_rect(page).id_salt("photos-captures-grid"));
    let mut clicked: Option<(Entry, Rect)> = None;
    let mut instance_clicked: Option<(Entry, Rect)> = None;
    let mut community_clicked: Option<(String, Rect)> = None;
    let mut asset_clicked: Option<(String, Rect)> = None;
    // (By key: an entry held in the grid's frame costs the main thread's stack.)
    let mut menu_picked: Option<(String, Rect, Menu)> = None;
    let modal = state.in_front() || state.delete_confirm.is_some();
    state.select.begin(development);
    let mut background = None;
    let selecting = state.select.any();
    // Preserve the visible picture when progressive batches insert or reshape content above it.
    // Use the same layout calculation as rendering; compensate only for layout changes, leaving wheel input intact.
    // The capture element at the list's top (REQUEST21 5): as it grows or shrinks out of view (scrolled past), what is
    // in view stays where it is; in view, it pushes the gallery down as it opens. Its height is known before it is drawn.
    let capture_h = capture.height(now);
    let capture_moved = if state.scroll_offset > 1.0 && state.scroll_offset >= state.capture_h { capture_h - state.capture_h } else { 0.0 };
    state.capture_h = capture_h;
    let spacing = ui.spacing().item_spacing.y;
    if state.layout_width > 0.0 {
        let key = state.places_key(layout, state.layout_width, spacing);
        if state.places.as_ref().is_none_or(|p| p.key != key) {
            state.places = Some(state.make_places(key, &entries));
        }
    }
    // Where the picture held in view went, in the places made since it was last seen.
    let anchor_moved = match (&state.scroll_anchor, &state.places) {
        (Some((key, was, made)), Some(p)) if p.made != *made => entries.iter().position(|e| e.key == *key).map(|i| p.cells[i].top() - was),
        _ => None,
    };
    let mut scroll = egui::ScrollArea::vertical().id_salt("photos-captures");
    // A new search starts at the top of its results (not held at the picture that was in view).
    if crate::pages::new_search(&mut state.searched, &q) {
        scroll = scroll.vertical_scroll_offset(0.0);
    } else if let Some(offset) = anchored_scroll_offset(state.scroll_offset, anchor_moved) {
        scroll = scroll.vertical_scroll_offset(offset + capture_moved);
    } else if capture_moved.abs() > 0.1 {
        scroll = scroll.vertical_scroll_offset(state.scroll_offset + capture_moved);
    }
    let mut capture_out = None;
    // (Out of the state while the cards change it; made for the width drawn where it is another than the last frame's.)
    let places = state.places.take();
    let mut drawn = None;
    // The cards of 3D captures, live: never beside VR, nor in the light rendering, nor on an integrated GPU (a Mac's aside).
    let may_live = cx.gpu.filter(|g| !state.fixture && !cx.snap.steamvr.running && !orbiters_ui::is_optimized() && live::allowed(g));
    if may_live.is_none() {
        state.live = None;
    }
    if let Some(l) = state.live.as_mut() {
        l.begin(&ctx, page);
    }
    let closing = state.dialog.as_ref().is_some_and(Dialog::closing);
    let output = scroll
        .auto_shrink([false, false])
        .scroll_bar_rect(Rect::from_min_max(pos2(page.left(), top), page.max))
        .show(&mut gu, |ui| {
            // The grid's empty space starts a rubber band (cards and buttons drawn later are on top of it).
            background = Some(ui.interact(ui.clip_rect(), Id::unique("photos-captures-band"), Sense::drag()));
            egui::Frame::NONE.inner_margin(egui::Margin { left: 32, right: 32, top: 0, bottom: UNDER as i8 }).show(ui, |ui| {
                ui.add_space(top - page.top());
                // The capture element: the Capture tab's content, a bar until it is needed (REQUEST21 5).
                {
                    let name_of = |dir: &std::path::Path| {
                        let key = dir.to_string_lossy();
                        entries.iter().find(|e| e.key == key).map(|e| e.world_name.clone()).filter(|n| !n.is_empty())
                    };
                    capture_out = crate::pages::capture::element(ui, cx, capture, projects, &name_of, top - page.top());
                }
                let width = ui.available_width();
                state.layout_width = width;
                // What friends share goes to a VRChat account, and reaches only the Orbiters account linked to it.
                if state.filter == Filter::Shared {
                    if let Some(text) = link_said(cx) {
                        not_linked(ui, cx, width, &text);
                    }
                }
                if entries.is_empty() {
                    if loading {
                        let (cells, h) = shimmer_cells(layout, width, 2);
                        let (area, _) = ui.allocate_exact_size(vec2(width, 56.0 + h), Sense::hover());
                        feedback::shimmer(ui.painter(), Rect::from_min_size(area.min + vec2(0.0, 6.0), vec2(220.0, 18.0)), 9.0);
                        feedback::shimmer(ui.painter(), Rect::from_min_size(area.min + vec2(0.0, 32.0), vec2(160.0, 12.0)), 6.0);
                        for c in cells {
                            crate::pages::sessions::shimmer_card(ui, c.translate(area.min.to_vec2() + vec2(0.0, 56.0)));
                        }
                    } else {
                        empty_state(ui, cx, state.filter, !q.is_empty(), (page.bottom() - top) * 0.6);
                    }
                }
                let key = state.places_key(layout, width, spacing);
                if places.as_ref().is_none_or(|p| p.key.width != width) {
                    drawn = Some(state.make_places(key, &entries));
                }
                let at = drawn.as_ref().or(places.as_ref()).expect("just made");
                let base = ui.cursor().min.round_ui();
                state.list_base = base;
                // Newly recorded video focus: scroll directly to the video card once it appears and keep its highlight glowing.
                let mut focused_index = None;
                let mut focus_highlight = 0.0f32;
                let mut clear_focus = false;
                if let Some(focus) = state.focus_video.as_mut() {
                    if let Some(idx) = entries.iter().position(|e| same_entry_path(&e.key, &focus.key)) {
                        if focus.scroll_pending {
                            if let Some(&cell) = at.cells.get(idx) {
                                let target = cell.translate(base.to_vec2());
                                ui.scroll_to_rect(target.expand(28.0), Some(egui::Align::Center));
                                focus.scroll_pending = false;
                                if focus.lit_since.is_none() {
                                    focus.lit_since = Some(now);
                                }
                                #[cfg(test)]
                                {
                                    focus.scrolled_count += 1;
                                }
                                ctx.request_repaint();
                            }
                        }
                        if let Some(lit) = focus.lit_since {
                            let age = (now - lit).max(0.0);
                            if age >= FOCUS_HIGHLIGHT_FOR {
                                clear_focus = true;
                            } else {
                                focused_index = Some(idx);
                                focus_highlight = focus_highlight_strength(age);
                                if !state.fixture {
                                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                                }
                            }
                        }
                    } else if now - focus.since > ASKED_FOR {
                        clear_focus = true;
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_millis(120));
                    }
                }
                if clear_focus {
                    state.focus_video = None;
                }
                // What is in view, and a little around it (a card's shadow, a heading on its way in).
                let (from, to) = (ui.clip_rect().top() - base.y - 24.0, ui.clip_rect().bottom() - base.y + 24.0);
                // The first headings come in one after the other, whether they are in view or not; those after together.
                for g in &at.groups {
                    let _ = crate::pages::entering(ui, cx, 1 + g.entries.start.min(8), g.heading(width));
                    if g.entries.start >= 8 {
                        break;
                    }
                }
                for group in at.groups_within(from, to) {
                    let (start, count) = (group.entries.start, group.entries.len());
                    let first = &entries[start];
                    let last = &entries[group.entries.end - 1];
                    let r = group.heading(width).translate(base.to_vec2());
                    if ui.is_rect_visible(r.expand(24.0)) {
                        let (r, a) = crate::pages::entering(ui, cx, 1 + start.min(8), r);
                        let mut hu = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("group-head", &first.key)));
                        hu.multiply_opacity(a);
                        if crate::pages::community::owns(&first.key) {
                            let pictures = state.pictures.as_mut().expect("pictures");
                            state.community.group_header(&mut hu, cx, pictures, first, last, count, !modal);
                        } else if assets::owns(&first.key) {
                            state.assets.group_header(&mut hu, cx, first, count);
                        } else {
                            let (button, pressed) = group_header(&mut hu, first, last, count);
                            match state.instance_buttons.get_mut(&first.key) {
                                Some(b) => *b = button,
                                None => drop(state.instance_buttons.insert(first.key.clone(), button)),
                            }
                            if pressed && !modal {
                                instance_clicked = Some((first.clone(), button));
                            }
                        }
                    }
                    for i in at.cells_within(group, from, to) {
                        let e = &entries[i];
                        let r = at.cells[i].translate(base.to_vec2());
                        let index = i + 1;
                        if !ui.is_rect_visible(r) {
                            continue;
                        }
                        if crate::pages::community::owns(&e.key) {
                            let pictures = state.pictures.as_mut().expect("pictures");
                            if e.size.is_none() {
                                if let Some(t) = e.picture.as_ref().and_then(|p| pictures.get(&ctx, p)) {
                                    state.aspects.learn(&ctx, e, &t);
                                }
                            }
                            let marks = state.select.marks(&e.key);
                            if let Some((thumb, resp)) = state.community.card(ui, cx, pictures, index, e, r, !modal, tiles, marks) {
                                if !modal {
                                    if let crate::pages::gallery_select::CardAct::Open = state.select.card(&resp, e, crate::pages::gallery_select::check_rect(thumb), &entries) {
                                        community_clicked = Some((e.key.clone(), thumb));
                                    }
                                    if let Some(m) = card_menu(ui, &resp, e, &state.select, cx, &state.devices) {
                                        menu_picked = Some((e.key.clone(), thumb, m));
                                    }
                                }
                                state.cards.insert(e.key.clone(), thumb);
                            }
                            state.select.place(&e.key, r);
                            continue;
                        }
                        let tex = e.picture.as_ref().and_then(|p| state.pictures.as_mut()?.get(&ctx, p));
                        if let (None, Some(t)) = (e.size, tex.as_ref()) {
                            state.aspects.learn(&ctx, e, t);
                        }
                        let person_scope = crate::controller::vrchat_data::Scope::of(cx.snap);
                        let from_tex = e.remote.as_ref().and_then(|i| i.from.as_ref()).and_then(|from| {
                            load_person_texture(&ctx, state, &person_scope, cx.snap, e, None, from.shown_name())
                        });
                        let shown = if open_key.as_ref() == Some(&e.key) { 0.0 } else { state.community.card_shown(&e.key) };
                        let about = if assets::owns(&e.key) { state.assets.labels(e) } else { None };
                        // Its copy on Orbiters coming here: no share of it.
                        let coming = cx.snap.capture_shares.iter().find(|j| j.key == e.key && j.outcome.is_none() && matches!(j.stage, controller::Stage::Receiving { .. }));
                        let from_orbiters = coming.and_then(|j| devices::from_orbiters(&ctx, j));
                        let coming = coming.filter(|_| from_orbiters.is_some());
                        let elsewhere = if from_orbiters.is_some() {
                            from_orbiters
                        } else if devices::owns(&e.key) { state.devices.caption(cx, &e.key).map(|c| devices::with_sharing(c, e)) } else { None };
                        state.devices.drawn(&e.key);
                        let running = cx.snap.capture_shares.iter().filter(|j| j.key == e.key && j.outcome.is_none() && coming.is_none_or(|c| c.id != j.id));
                        let (sharing, updating) = running.fold((false, false), |(s, u), j| (s || !j.update, u || j.update));
                        let made_of = match (&e.local, &e.edits, &e.remote) {
                            (Some(controller::Local::Session(dir)), Some(Ok(edits)), _) if e.ready => {
                                e.result.as_ref().map(|result| (live::Source::Session(dir.clone()), format!("{result} {edits}")))
                            }
                            (None, _, Some(item)) => tex.as_ref().and_then(|t| state.fetched.of(item, t.size_vec2().x / t.size_vec2().y.max(1.0))),
                            _ => None,
                        };
                        let live = match (may_live, made_of) {
                            (Some(gpu), Some((source, stamp))) if tex.is_some() => {
                                let picture = if tiles { r } else { Rect::from_min_size(r.min, vec2(r.width(), r.width() * 9.0 / 16.0)) };
                                let l = state.live.get_or_insert_with(|| {
                                    let mut l = live::Live::start(&ctx, gpu);
                                    l.begin(&ctx, page);
                                    l
                                });
                                let pointer = ctx.input(|i| i.pointer.hover_pos()).filter(|p| !modal && p.y > top && picture.contains(*p) && ui.rect_contains_pointer(picture));
                                let has = live::Held {
                                    pointer: pointer.map(|p| live::on(picture, p)),
                                    open: window_key.as_ref() == Some(&e.key) && !closing,
                                    still: cx.snap.settings.reduce_motion,
                                };
                                l.card(&ctx, gpu, &e.key, source, stamp, picture, has)
                            }
                            _ => None,
                        };
                        let look = CardLook {
                            tex: tex.as_ref(),
                            live,
                            from: from_tex.as_ref(),
                            shown,
                            interactive: !modal,
                            sharing,
                            updating,
                            riding: false,
                            selected: state.select.has(&e.key),
                            selecting,
                            carried: state.select.carried(&e.key),
                            tile: tiles,
                            about: about.clone(),
                            elsewhere: elsewhere.clone(),
                            highlight: if focused_index == Some(i) { focus_highlight } else { 0.0 },
                        };
                        let (thumb, resp) = card(ui, cx, index, e, r, &look);
                        if let Some(resp) = resp.filter(|_| !modal) {
                            if let crate::pages::gallery_select::CardAct::Open = state.select.card(&resp, e, crate::pages::gallery_select::check_rect(thumb), &entries) {
                                if assets::owns(&e.key) {
                                    asset_clicked = Some((e.key.clone(), thumb));
                                } else {
                                    clicked = Some((e.clone(), thumb));
                                }
                            }
                            if let Some(m) = card_menu(ui, &resp, e, &state.select, cx, &state.devices) {
                                menu_picked = Some((e.key.clone(), thumb, m));
                            }
                        }
                        if elsewhere.as_ref().is_some_and(|c| c.stops) && !modal && shown > 0.5 && devices::stop_button(ui, thumb, &e.key) {
                            match coming {
                                Some(job) => cx.ctl.stop_download(&job.id),
                                None => state.devices.stop(cx, &e.key),
                            }
                        }
                        if assets::owns(&e.key) {
                            state.community.note_card(&e.key, if tiles { r } else { Rect::from_min_size(r.min, vec2(r.width(), r.width() * 9.0 / 16.0)) });
                        }
                        state.select.place(&e.key, r);
                        let picture = if tiles { r } else { Rect::from_min_size(r.min, vec2(r.width(), r.width() * 9.0 / 16.0)) };
                        state.cards.insert(e.key.clone(), picture);
                        if window_key.as_ref() == Some(&e.key) {
                            let (e, tex, from_tex, about, elsewhere) = (e.clone(), tex.clone(), from_tex.clone(), about.clone(), elsewhere.clone());
                            let poster = tex.clone();
                            let source = sharing::Source {
                                home: r,
                                picture,
                                live,
                                paint: Box::new(move |ui, cx| {
                                    let look = CardLook {
                                        tex: tex.as_ref(),
                                        live,
                                        from: from_tex.as_ref(),
                                        shown: 1.0,
                                        interactive: false,
                                        sharing,
                                        updating,
                                        riding: true,
                                        selected: false,
                                        selecting: false,
                                        carried: false,
                                        tile: tiles,
                                        about: about.clone(),
                                        elsewhere: elsewhere.clone(),
                                        highlight: 0.0,
                                    };
                                    let _ = card(ui, cx, 0, &e, r, &look);
                                }),
                            };
                            window_card = Some((source, poster));
                        }
                    }
                }
                if !at.groups.is_empty() {
                    ui.add_space(at.height);
                }
                let under = ui.cursor().top();
                let more_feed = state.filter.own() && state.feed.next.is_some() && state.error.is_none();
                let more_community = state.filter.communities() && state.community.has_more() && state.community.error().is_none();
                if (more_feed || more_community) && !entries.is_empty() {
                    // Endless: the next page is asked for while the end is still a screen away, and a row of
                    // shimmering cards holds the place its pictures arrive in (a failed page says so below, with
                    // Try again, instead of asking again and again).
                    let (cells, h) = shimmer_cells(layout, width, 1);
                    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
                    if r.top() < ui.clip_rect().bottom() + ui.clip_rect().height() {
                        if more_feed && !state.feed_job.running() {
                            state.fetch(&ctx, server, true, None);
                        }
                        if more_community && !state.community.loading() {
                            state.community.more(&ctx, cx);
                        }
                    }
                    if ui.is_rect_visible(r) {
                        for c in cells {
                            crate::pages::sessions::shimmer_card(ui, c.translate(r.min.to_vec2()));
                        }
                    }
                }
                if let Some(error) = state.community.error().filter(|_| state.filter == Filter::Communities).map(str::to_owned) {
                    ui.add_space(12.0);
                    feedback::banner(
                        ui,
                        Id::unique("gallery-community-error"),
                        Tone::Danger,
                        &tr!("Your communities' galleries could not be loaded: {error}", error = error),
                        false,
                    );
                    ui.add_space(8.0);
                    let b = Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).enabled(!state.community.loading());
                    let bw = b.desired_width(ui);
                    let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                    if sharing::pressed(b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 32.0)))) {
                        state.community.retry();
                    }
                }
                if let Some(error) = state.assets.error().filter(|_| state.filter == Filter::Assets).map(str::to_owned) {
                    ui.add_space(12.0);
                    feedback::banner(ui, Id::unique("gallery-assets-error"), Tone::Danger, &tr!("Your assets could not be loaded: {error}", error = error), false);
                    ui.add_space(8.0);
                    let b = Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).enabled(!state.assets.loading()).id_salt("gallery-assets-retry");
                    let bw = b.desired_width(ui);
                    let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                    if sharing::pressed(b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 32.0)))) {
                        state.assets.retry();
                    }
                }
                if let Some(error) = state.error.clone() {
                    ui.add_space(12.0);
                    feedback::banner(ui, Id::unique("gallery-feed-error"), Tone::Danger, &tr!("Shared moments could not be loaded: {error}", error = error), false);
                    ui.add_space(8.0);
                    let b = Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).enabled(!state.feed_job.running());
                    let bw = b.desired_width(ui);
                    let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                    if sharing::pressed(b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 32.0)))) {
                        state.fetch(&ctx, server, false, cx.snap.shared_inbox.latest_item);
                    }
                }
                // The selection's bar floats over the bottom: the last row can scroll above it.
                let bar = if selecting { 64.0 } else { 0.0 };
                // One of those going leaves the cards where they are on the screen.
                let (end, high) = (ui.cursor().top(), ui.cursor().top() - under);
                let held = held_under(state.scroll_offset, page.bottom() - UNDER - bar - end, state.under_cards - high);
                state.under_cards = high + held;
                ui.add_space(held + bar);
            });
        });
    state.scroll_offset = output.state.clamped_offset().y;
    // (The groups' places are counted from under the capture element.)
    let visible_top = state.scroll_offset - capture_h;
    if let Some(crate::pages::capture::Out::Review(dir)) = capture_out {
        let key = dir.to_string_lossy().to_string();
        match entries.iter().position(|e| e.key == key) {
            Some(_) => state.review = Some(key),
            None => state.review_elsewhere = Some(dir),
        }
    }
    if let Some(l) = state.live.as_mut() {
        l.end();
    }
    // The topmost item in view; of a row's items, all at the same height, always the same one (by its key): the map
    // gives them in an order of its own at each frame, and the anchor went from one to another without a scroll.
    // (In the places this frame's offset was for: drawn at another width, the next frame's offset keeps it in view there.)
    let anchor = places.as_ref().and_then(|p| p.topmost(visible_top, |i| entries[i].key.as_str()).map(|(i, y)| (i, y, p.made)));
    match (&mut state.scroll_anchor, anchor) {
        (Some((key, y, made)), Some((i, top, of))) if *key == entries[i].key => (*y, *made) = (top, of),
        (slot, anchor) => *slot = anchor.map(|(i, y, made)| (entries[i].key.clone(), y, made)),
    }
    state.places = drawn.or(places);
    crate::pages::under_top(&gu, cx, "photos-captures", from, top, state.scroll_offset);
    if let Some(background) = &background {
        // The keys (Escape, Ctrl+A, Ctrl+C) are not the grid's under a window opened from a card's menu (Export,
        // Reconstruct again) or the requests' window: they belong to what is in front.
        let covered = modal || state.export.is_some() || state.again.is_some() || state.requests.is_out();
        state.select.update(ui, &entries, background, covered);
    }

    // Heading and the bar over the grid (drawn after it: what scrolls up goes under them).
    let (head_r, head_a) = crate::pages::entering(ui, cx, 0, head);
    let mb = Button::new(tr("Manage captures")).icon(icons::FOLDER_OPEN).hint(tr("Reconstruct, free up space and import raw captures"));
    let mw = mb.desired_width(ui);
    let fw = Button::new(tr(folders::LABEL)).icon(icons::FOLDER_OPEN).desired_width(ui);
    // The line under the title stops before the two buttons on the head's right (Night PG2-12: cut at 60 % of the
    // head whatever stood there, it ran under "Manage folders" in French and Portuguese at the minimum width).
    let sub_room = (head.width() - mw - 10.0 - fw - 12.0).min(head.width() * 0.6).max(0.0);
    {
        let mut hu = ui.new_child(UiBuilder::new().max_rect(head_r).id_salt("gallery-head"));
        hu.multiply_opacity(head_a);
        let mine = state.locals.len();
        let shared = state.shared_count;
        let communities = state.community.count();
        let assets = state.assets.count();
        let sub = if loading {
            tr("Gathering your pictures and captures…").to_string()
        } else {
            // Each part says all it says, so each language puts its own words around its number.
            let mut parts = vec![tr!("{count} on this computer", count = mine)];
            let others = state.devices.remote_count();
            if others > 0 {
                parts.push(tr!("{count} on other devices", count = others));
            }
            parts.push(tr!("{count} shared with you", count = shared));
            if communities > 0 {
                parts.push(tr!("{count} from your communities", count = communities));
            }
            if assets > 0 {
                parts.push(tr!("{count} of your assets", count = assets));
            }
            if !narrow {
                parts.push(tr("grouped by where they were taken").to_string());
            }
            parts.join(" · ")
        };
        crate::pages::heading_in(&hu, head_r, tr("Photos & captures"), Some(&sub), sub_room);
    }
    let mut manage = false;
    let b = Rect::from_min_size(pos2(head.right() - mw, head.bottom() - 40.0), vec2(mw, 40.0));
    if sharing::pressed(mb.show_at(ui, b)) {
        manage = true;
    }
    state.folders.show(ui, cx, Rect::from_min_size(pos2(b.left() - 10.0 - fw, b.top()), vec2(fw, 40.0)));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(controls).id_salt("gallery-controls"));
    let before_filter = state.filter;
    widgets::segmented(&mut cu, "gallery-filter", &mut state.filter, &filter_options(unseen.as_deref()), false);
    if state.filter == Filter::Communities {
        let chips = Rect::from_min_size(pos2(controls.left(), controls.bottom() - widgets::CHIP_H), vec2(controls.width(), widgets::CHIP_H));
        let before = state.community.chosen;
        state.community.chips(ui, chips);
        if state.community.chosen != before {
            state.shown_key = None;
        }
    }
    if state.filter != before_filter {
        state.query_changed = now - 1.0;
    }
    // The layout picker and, before it, the cards' size (batch 1215).
    let picker_w = arrangement::PICKER_W + 8.0 + arrangement::SIZER_W;
    let search = if stacked {
        Rect::from_min_size(pos2(controls.left() + picker_w + 12.0, controls.top() + 48.0), vec2(controls.width() - picker_w - 12.0, 40.0))
    } else {
        Rect::from_min_size(pos2(controls.right() - 260.0, controls.top()), vec2(260.0, 40.0))
    };
    let pending = state.requests.pending();
    let rb = requests_button();
    let rw = rb.desired_width(ui);
    let request_button = Rect::from_min_size(pos2(if stacked { controls.right() - rw } else { search.left() - 12.0 - rw }, controls.top()), vec2(rw, 40.0));
    // The layout picker: before Requests, or before the search under the filters.
    let picker = if stacked {
        Rect::from_min_size(pos2(controls.left(), controls.top() + 48.0), vec2(picker_w, 40.0))
    } else {
        Rect::from_min_size(pos2(request_button.left() - 12.0 - picker_w, controls.top()), vec2(picker_w, 40.0))
    };
    {
        let (sizer, picker) = (
            Rect::from_min_size(picker.min, vec2(arrangement::SIZER_W, 40.0)),
            Rect::from_min_size(pos2(picker.left() + arrangement::SIZER_W + 8.0, picker.top()), vec2(arrangement::PICKER_W, 40.0)),
        );
        let mut su = ui.new_child(UiBuilder::new().max_rect(sizer).id_salt("gallery-card-size"));
        let mut size = state.card_size.unwrap_or(1.0);
        let moved = arrangement::size_slider(&mut su, sizer, &mut size);
        state.card_size = Some(size);
        if moved.settled && !state.fixture {
            cx.ctl.patch_settings(serde_json::json!({ "photos_card_size": size }));
        }
        let mut pu = ui.new_child(UiBuilder::new().max_rect(picker).id_salt("gallery-layout"));
        if arrangement::picker(&mut pu, picker, &mut state.layout) && !state.fixture {
            cx.ctl.patch_settings(serde_json::json!({ "photos_layout": state.layout }));
        }
    }
    let requests_open = state.requests.open || state.requests.is_out();
    {
        let mut ru = ui.new_child(UiBuilder::new().max_rect(request_button.expand(10.0)).id_salt("requests-button"));
        // The window grows out of the button: the button is away while it is, and back as the window lands on it.
        ru.multiply_opacity(if state.requests.open && !state.requests.is_out() { 0.0 } else { state.requests.button_alpha(&ctx) });
        let resp = rb.width(rw).id_salt("requests-button").show_at(&mut ru, request_button);
        if pending > 0 {
            let k = anim::spring_from(&ctx, Id::unique(("requests-badge", pending)), [0.6], [1.0], Spring::BOUNCY)[0];
            let mut bp = ru.painter().clone();
            bp.multiply_opacity(k.clamp(0.0, 1.0));
            orbiters_ui::shared::along(&bp, resp.id, |p| {
                widgets::count_badge(p, pos2(request_button.right() - 6.0, request_button.top() + 4.0), pending);
            });
        }
        if sharing::pressed(resp) && !requests_open {
            state.requests.open = true;
        }
    }
    let mut su = ui.new_child(UiBuilder::new().max_rect(search).id_salt("gallery-search"));
    let before = state.query.clone();
    let hint = match state.filter {
        Filter::Communities => tr("Search galleries and people"),
        Filter::Assets => tr("Search your assets"),
        _ => tr("Search worlds"),
    };
    widgets::search_field(&mut su, "gallery-search", &mut state.query, hint, search.width());
    if state.query != before {
        state.typed(now);
    }
    if let Some((item, origin)) = state.requests.show(ui, cx, request_button) {
        let entry = controller::remote_entry(item);
        let mut d = Dialog::new(&ctx, entry, false);
        if let Some(o) = origin {
            d = d.from(o, 14.0);
        }
        state.dialog = Some(d);
        state.from_card = false;
    }
    if let Some((e, thumb, m)) = menu_picked.and_then(|(k, t, m)| Some((entries.iter().find(|e| e.key == k)?.clone(), t, m))) {
        let mut opened = Opened { clicked: &mut clicked, community: &mut community_clicked, asset: &mut asset_clicked, instance: &mut instance_clicked };
        act_menu(&ctx, cx, state, &entries, e, thumb, m, &mut opened);
    }
    // The other devices' tiles in view: their thumbnails come, and they count as seen.
    state.devices.flush(cx, now);
    // A tile of another device pressed is fetched first (and opens once here, below); its window opens only then.
    let clicked = clicked.filter(|(e, _)| !state.devices.clicked(cx, e));
    let arrived = if state.dialog.is_none() && clicked.is_none() { state.devices.take_open(&entries) } else { None };
    let share_to = arrived.as_ref().is_some_and(|a| a.1);
    let clicked = clicked.or_else(|| arrived.map(|(e, _)| {
        let thumb = state.cards.get(&e.key).copied().unwrap_or(Rect::from_center_size(page.center(), vec2(80.0, 80.0)));
        (e, thumb)
    }));
    if let Some((e, thumb)) = clicked {
        // One's window still on its way back is drawn in this frame too: the grid left its card's place empty for it, and the other
        // window comes with the next one.
        if state.from_card && window_key.as_ref() != Some(&e.key) {
            let home = window_card.take().filter(|(c, _)| c.home.intersects(page)).map(|(c, _)| c);
            if let Some(mut old) = state.dialog.take() {
                if let Some(c) = home {
                    old.set_origin(c.picture);
                    old.source = Some(c);
                }
                old.show(ui, cx);
            } else if let Some(mut old) = state.video_viewer.take() {
                if let Some(c) = home {
                    old.set_origin(c.picture);
                    old.source = Some(c);
                }
                old.show(ui, cx, &mut |_, _| None);
            }
        }
        if e.is_video() {
            state.dialog = None;
            state.video_viewer = Some(state.open_video(&ctx, e, false).from(thumb, picture_radius(layout)));
            state.from_card = true;
        } else {
            state.video_viewer = None;
            let mut e = e;
            if let Some(item) = e.remote.as_ref() {
                if !state.fixture && e.picture.is_none() {
                    e.picture = controller::remote_picture(item, development, false);
                }
            }
            state.dialog = Some(Dialog::new(&ctx, e, share_to).from(thumb, picture_radius(layout)));
            state.from_card = true;
        }
    }
    let mut step_to_video: Option<Entry> = None;
    if let Some(d) = state.dialog.as_mut() {
        // The items before and after it in the gallery: arrows and ←/→ go through them (not through the communities' and
        // the assets' pictures, which have a window of their own).
        // Nor through another device's picture not here yet: it opens only once fetched, from its card (review S05).
        let own = |e: &&Entry| !crate::pages::community::owns(&e.key) && !assets::owns(&e.key) && !(devices::owns(&e.key) && e.local.is_none() && e.remote.is_none());
        let card = d.layers.card_key(&d.entry);
        d.device_location = state.devices.location(cx, card);
        if entries.get(state.dialog_at).is_none_or(|e| e.key != card) {
            state.dialog_at = entries.iter().position(|e| e.key == card && own(&e)).unwrap_or(usize::MAX);
        }
        let at = (state.dialog_at < entries.len()).then_some(state.dialog_at);
        let before = at.and_then(|i| entries[..i].iter().rev().find(own));
        let after = at.and_then(|i| entries[i + 1..].iter().find(own));
        d.neighbours = (before.is_some(), after.is_some());
        let typing = ctx.memory(|m| m.focused().is_some());
        let key = ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowLeft) {
                -1
            } else if i.key_pressed(egui::Key::ArrowRight) {
                1
            } else {
                0
            }
        });
        let step = d.step.take().or((key != 0 && !typing && d.can_navigate()).then_some(key));
        if let Some(step) = step {
            if let Some(next) = if step < 0 { before } else { after } {
                if next.is_video() {
                    step_to_video = Some(next.clone());
                } else {
                    d.navigate(next.clone(), step as f32);
                }
            }
        }
        // Its card where the grid drew it this frame (it follows a scroll, another item's card); off screen, it closes
        // into the middle of the page.
        let known = window_key.as_deref() == Some(d.layers.card_key(&d.entry));
        if state.from_card && known {
            match window_card.take().filter(|(c, _)| c.home.intersects(page)) {
                Some((c, _)) => {
                    d.set_origin(c.picture);
                    d.source = Some(c);
                }
                None => d.lose_origin(),
            }
        }
        // Its picture drags out of the window as its card does ([`crate::pages::gallery_select::Selection::carry`]).
        d.drag_out = true;
        d.lifted = state.select.window_lifted(&d.entry.key);
        // (Pressed this frame, the grid drew its card before it was known to be the window's: the window comes with the next one, over the
        // card, from where the card is.)
        let waits = state.from_card && !known && !d.opened();
        let close = !waits && d.show(ui, cx);
        if waits {
            ctx.request_repaint();
        }
        if std::mem::take(&mut d.dragged) {
            let payload = crate::pages::gallery_select::window_payload(&entries, &d.entry, d.layers.card_key(&d.entry));
            state.select.carry(&ctx, &payload);
        }
        // Copy in the window (its button, its picture's menu): what a drag out of it hands out, and the picture itself.
        if std::mem::take(&mut d.copy_asked) {
            let payload = crate::pages::gallery_select::window_payload(&entries, &d.entry, d.layers.card_key(&d.entry));
            state.select.copy_from_window(&ctx, &payload, &entries);
        }
        if d.changed {
            state.shown_key = None;
            let entry = d.entry.clone();
            for e in &mut state.locals {
                if e.key == entry.key {
                    e.remote = entry.remote.clone();
                }
            }
            if let Some(item) = entry.remote {
                if let Some(i) = state.feed.items.iter_mut().find(|i| i.key() == item.key()) {
                    *i = *item;
                }
            }
            d.changed = false;
        }
        if close {
            state.dialog = None;
        }
    }
    if let Some(next_video) = step_to_video {
        let at = state.dialog.take().map_or(Rect::NOTHING, |d| d.window_rect());
        state.video_viewer = Some(state.open_video(&ctx, next_video, false).in_place_of(at, picture_radius(layout)));
        state.from_card = true;
    }
    if let Some(mut v) = state.video_viewer.take() {
        let own = |e: &&Entry| !crate::pages::community::owns(&e.key) && !assets::owns(&e.key) && !(devices::owns(&e.key) && e.local.is_none() && e.remote.is_none());
        let pos = entries.iter().position(|e| e.key == v.entry.key && own(&e));
        let before = pos.and_then(|i| entries[..i].iter().rev().find(own)).cloned();
        let after = pos.and_then(|i| entries[i + 1..].iter().find(own)).cloned();
        if !state.fixture {
            v.neighbours = (before.is_some(), after.is_some());
        }
        let known = window_key.as_ref() == Some(&v.entry.key);
        if state.from_card && known {
            match window_card.take().filter(|(c, _)| c.home.intersects(page)) {
                Some((c, poster)) => {
                    v.set_origin(c.picture);
                    v.source = Some(c);
                    if v.poster.is_none() {
                        v.poster = poster;
                    }
                }
                None => v.lose_origin(),
            }
        }
        // (As the window of a picture, above.)
        let waits = state.from_card && !known && !v.opened();
        let viewer_scope = crate::controller::vrchat_data::Scope::of(cx.snap);
        let viewer_entry = v.entry.clone();
        let out = if waits {
            ctx.request_repaint();
            Default::default()
        } else {
            v.show(ui, cx, &mut |uid, name| load_person_texture(&ctx, state, &viewer_scope, cx.snap, &viewer_entry, uid, name))
        };
        state.video_viewer = Some(v);
        if let Some(copy_p) = out.copy_file {
            state.select.copy_paths(&ctx, &[copy_p]);
        }
        if out.changed {
            state.local_dirty = true;
            state.shown_key = None;
            state.listed = None;
        }
        if let Some(copy_path) = out.open_edited {
            let meta = crate::controller::video_rec::meta_for(&copy_path).unwrap_or_default();
            let world_name = if meta.world_name.trim().is_empty() {
                copy_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
            } else {
                meta.world_name
            };
            let edited_entry = Entry {
                key: copy_path.to_string_lossy().into(),
                world_id: meta.world_id,
                world_name,
                taken: meta.taken,
                instance: meta.instance,
                source_key: None,
                people: meta.people,
                local: Some(controller::Local::Video {
                    path: copy_path,
                    duration_s: meta.duration_s,
                    notes: meta.notes,
                    favorite: meta.favorite,
                }),
                remote: None,
                content: Default::default(),
                ready: true,
                no_keyframes: false,
                picture_mode: None,
                no_depth: false,
                trimmed: false,
                result: None,
                improved: false,
                picture: None,
                size: (meta.width > 0 && meta.height > 0).then_some([meta.width, meta.height]),
                layers: Vec::new(),
                edits: None,
                uploaded_edits: None,
            };
            let opened = state.open_video(&ctx, edited_entry, false);
            state.video_viewer = Some(match state.video_viewer.take() {
                Some(old) => opened.instead_of(old),
                None => opened,
            });
        } else if let Some(step) = out.step {
            let next = if step < 0 { before } else { after };
            if let Some(next) = next {
                let old = state.video_viewer.take();
                if next.is_video() {
                    let opened = state.open_video(&ctx, next, false);
                    state.video_viewer = Some(match old {
                        Some(old) => opened.instead_of(old),
                        None => opened,
                    });
                } else {
                    let at = old.map_or(Rect::NOTHING, |v| v.window());
                    state.dialog = Some(Dialog::new(&ctx, next, false).in_place_of(at, picture_radius(layout)));
                }
                state.from_card = true;
            }
        } else if out.closed {
            state.video_viewer = None;
        }
    }
    if state.delete_confirm.is_some() {
        show_delete_confirm(&ctx, cx, state);
    }
    // The photo editor on a picture from Orbiters, over the whole window under its title bar.
    if let Some(e) = state.editor.as_mut() {
        let window = ctx.content_rect();
        let rect = Rect::from_min_max(pos2(window.left(), window.top() + crate::pages::TITLE_H), window.max);
        let mut open = true;
        orbiters_ui::front::area(&ctx, egui::Id::unique("gallery-remote-editor"), egui::Order::Foreground, true).fixed_pos(rect.min).show(&ctx, |ui| {
            ui.set_min_size(rect.size());
            open = e.show(ui, rect);
        });
        if !open {
            state.editor = None;
        }
    }
    if let Some(e) = state.export.as_mut() {
        if !e.show(&ctx) {
            state.export = None;
        }
    }
    // Reconstruct again's question, from a card's menu.
    if let Some(a) = state.again.as_mut() {
        if !a.show(&ctx, cx) {
            state.again = None;
        }
    }
    if let Some((key, thumb)) = asset_clicked {
        let keys: Vec<String> = entries.iter().filter(|e| assets::owns(&e.key)).map(|e| e.key.clone()).collect();
        if let Some((list, about, index, stand_ins)) = state.assets.window(&keys, &key, development) {
            state.community.open_pictures(&ctx, list, about, index, thumb, stand_ins);
        }
    }
    if let Some((key, thumb)) = community_clicked {
        let keys: Vec<String> = entries.iter().filter(|e| crate::pages::community::owns(&e.key)).map(|e| e.key.clone()).collect();
        state.community.open(&ctx, &key, thumb, &keys);
    }
    {
        let lifted = state.community.window_key().is_some_and(|k| state.select.window_lifted(&k));
        state.community.set_lifted(lifted);
        let pictures = state.pictures.as_mut().expect("pictures");
        state.community.show(ui, cx, pictures);
        // A community's or an asset's picture dragged out of its window: its card's file, as from the grid.
        if let Some(shown) = state.community.take_drag() {
            let payload = crate::pages::gallery_select::window_payload(&entries, &shown, &shown.key);
            state.select.carry(&ctx, &payload);
        }
    }
    if let Some((e, anchor)) = instance_clicked {
        state.serial += 1;
        let initial_roster: Vec<(Option<String>, String)> = e.people.iter().map(|n| (None, n.clone())).collect();
        state.instance = Some(Instance { entry: e.clone(), roster: initial_roster, anchor, serial: state.serial, closing: false });
        state.instance_checked = false;
        state.instance_alive = None;
        state.instance_error = None;
        state.instance_job = Job::default();
        let location = e.instance.as_ref().map(|i| format!("{}:{i}", e.world_id));
        let world_id = e.world_id.clone();
        let inst_id = e.instance.clone();
        let shot_path = match &e.local {
            Some(controller::Local::Picture(p)) => Some(p.clone()),
            _ => None,
        };
        let taken = e.taken;
        // Another device's picture: who was there as that device recorded it (its index), else as this one did.
        let recorded = if devices::owns(&e.key) { e.people.clone() } else { Vec::new() };
        let fixture = state.fixture;
        state.roster_job = Job::spawn(&ctx, move || {
            if !recorded.is_empty() {
                return recorded.into_iter().map(|n| (None, n)).collect();
            }
            if fixture || cfg!(test) {
                return Vec::new();
            }
            let from_vrcx = location.map(|l| orbiters_core::vrchat_accounts::instance_roster(&l, taken)).unwrap_or_default();
            let from_local: Vec<(Option<String>, String)> = crate::pages::sharing::who_was_there(
                shot_path.as_deref(),
                &world_id,
                inst_id.as_deref(),
                taken,
            )
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect();
            merge_instance_roster(from_vrcx, from_local)
        });
    }
    if state.stage_instance && state.instance.is_none() {
        if let Some(first) = entries.first().cloned() {
            if let Some(anchor) = state.instance_buttons.get(&first.key).copied() {
                let mut entry = first;
                entry.instance = Some("12345~friends(usr_11111111-1111-1111-1111-111111111111)~region(eu)".into());
                entry.people = vec!["Alex".into(), "Mika".into(), "Robin".into()];
                let roster = entry.people.iter().map(|n| (None, n.clone())).collect();
                state.serial += 1;
                state.instance = Some(Instance { entry, roster, anchor, serial: state.serial, closing: false });
            }
        }
    }
    instance_popover(&ctx, cx, state);
    let modal = state.dialog.is_some()
        || state.video_viewer.is_some()
        || state.delete_confirm.is_some()
        || state.instance.is_some()
        || state.community.is_open()
        || state.export.is_some()
        || state.again.is_some();
    state.select.bar(ui, page, &entries, &mut state.pictures, modal);
    state.shown = entries;
    if let Some(key) = state.review.take() {
        state.open_key(&ctx, &key);
    }
    manage
}

