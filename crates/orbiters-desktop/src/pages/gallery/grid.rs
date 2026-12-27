use super::*;

/// What a card's body takes under its picture.
pub(super) const CARD_BODY: f32 = 70.0;
/// The narrowest card, as Visited worlds' (the same card): both pages get as many columns at every width.
pub(super) const CARD_MIN: f32 = 270.0;
/// A picture's corners in the tile layouts (masonry, rows).
pub const TILE_RADIUS: f32 = 16.0;

/// The corners of a card's picture in `layout` (the window grows out of them).
pub(super) fn picture_radius(layout: GalleryLayout) -> f32 {
    if arrangement::tiles(layout) {
        TILE_RADIUS
    } else {
        20.0
    }
}

/// What stays empty under the last card where what stood there went, `gone` high: enough for the page not to end above the view's bottom, `short`
/// of it now. It would move up otherwise, and the cards with it, under the pointer. Scrolled up, it goes.
pub(super) fn held_under(scrolled: f32, short: f32, gone: f32) -> f32 {
    if scrolled > 0.5 { short.min(gone).max(0.0) } else { 0.0 }
}

/// Keep the anchor, which `moved` this far in the list, at its screen coordinate, while leaving normal scrolling and the
/// top of the feed alone.
pub(super) fn anchored_scroll_offset(offset: f32, moved: Option<f32>) -> Option<f32> {
    let delta = moved.filter(|_| offset > 1.0)?;
    (delta.abs() > 0.1).then_some((offset + delta).max(0.0))
}

/// The shapes of the pictures the listing gave no size for, by entry key, and their revision.
#[derive(Default)]
pub(super) struct Shapes {
    known: HashMap<String, f32>,
    rev: u64,
}

impl Shapes {
    /// A picture's shape from metadata or its decoded thumbnail. Layout never uses an oscillating spring.
    fn of(&self, e: &Entry) -> f32 {
        match e.size.filter(|s| s[0] > 0 && s[1] > 0) {
            Some([w, h]) => w as f32 / h as f32,
            None => self.known.get(&e.key).copied().unwrap_or(arrangement::STAND_IN),
        }
    }

    /// Its thumbnail is decoded: the list takes its shape at the next frame.
    pub(super) fn learn(&mut self, ctx: &egui::Context, e: &Entry, t: &TextureHandle) {
        let shape = t.size_vec2().x / t.size_vec2().y.max(1.0);
        if self.known.get(&e.key) != Some(&shape) {
            self.known.insert(e.key.clone(), shape);
            self.rev += 1;
            anim::wake(ctx);
        }
    }
}

impl State {
    /// What the places of the list are made from ([`arrangement::Places`]).
    pub(super) fn places_key(&self, layout: GalleryLayout, width: f32, spacing: f32) -> arrangement::Key {
        // (The communities' galleries decide the headings' heights: the list is made again when they change.)
        let aspects = if arrangement::tiles(layout) { self.aspects.rev } else { 0 };
        arrangement::Key { entries: self.entries_rev, aspects, layout, width, spacing, size: self.card_size.unwrap_or(1.0) }
    }

    pub(super) fn make_places(&mut self, key: arrangement::Key, entries: &[Entry]) -> arrangement::Places {
        self.places_made += 1;
        let groups = groups(entries, |e| self.community.whole(e) || assets::owns(&e.key));
        let head = |first: usize| self.community.header_height(&entries[first]).unwrap_or(52.0);
        arrangement::Places::make(key, self.places_made, &groups, head, |i| self.aspects.of(&entries[i]), CARD_MIN, CARD_BODY)
    }
}

/// This computer's pictures of the worlds the member has pictures of on Orbiters are hashed, each once, to find which
/// they are. Looked at when the list is made: what decides it is what makes the list again.
pub(super) fn hash_what_may_match(ctx: &egui::Context, state: &mut State) {
    if state.fixture || state.hash_job.running() {
        return;
    }
    let worlds: std::collections::HashSet<_> =
        state.feed.items.iter().filter(|i| i.mine && i.picture.is_some() && i.source_key.is_some()).map(|i| i.world.id.as_str()).collect();
    let paths: Vec<_> = state
        .locals
        .iter()
        .filter(|e| e.source_key.is_none() && worlds.contains(e.world_id.as_str()))
        .filter_map(|e| match &e.local {
            Some(controller::Local::Picture(p)) if !state.hash_asked.contains(p) => Some(p.clone()),
            _ => None,
        })
        .collect();
    if !paths.is_empty() {
        state.hash_asked.extend(paths.iter().cloned());
        state.hash_job = Job::spawn(ctx, move || crate::worlds::hashes(paths));
    }
}

/// Shimmering places for pictures still coming: `rows` of cards in the grid, a band of mixed shapes otherwise. Their
/// rects from the top left, and their height.
pub(super) fn shimmer_cells(layout: GalleryLayout, width: f32, rows: usize) -> (Vec<Rect>, f32) {
    match layout {
        GalleryLayout::Grid => {
            let (cols, _) = orbiters_ui::layout::columns(width, CARD_MIN, arrangement::GAP);
            let (mut cells, _) = arrangement::grid(cols, width, CARD_MIN, CARD_BODY);
            let h = cells.first().map_or(0.0, |c| c.height());
            cells.truncate(cols);
            (cells, h)
        }
        _ => {
            let shapes = [4.0 / 3.0, 3.0 / 4.0, 16.0 / 9.0, 1.0, 3.0 / 2.0, 9.0 / 16.0, 4.0 / 3.0, 16.0 / 9.0];
            let n = if layout == GalleryLayout::Rows { 4 * rows } else { (width / arrangement::COLUMN_MAX).ceil() as usize * rows };
            let aspects: Vec<f32> = shapes.iter().copied().cycle().take(n.max(1)).collect();
            let (cells, _) = arrangement::arrange(layout, &aspects, width, CARD_MIN, CARD_BODY);
            // As tall as its shortest column: an even band.
            let h = rows as f32 * arrangement::ROW_HEIGHT;
            (cells.into_iter().filter(|c| c.top() < h).map(|c| Rect::from_min_max(c.min, pos2(c.right(), c.bottom().min(h)))).collect(), h)
        }
    }
}

/// A world's name as this computer knows it, for a shared picture Orbiters gives no name: this computer's captures of
/// it, its visits (the history file `history_at`, or the app's), the Map explorer's page kept here. Nothing is asked of
/// Orbiters or VRChat.
pub(super) fn known_world_name(locals: &[Entry], history: &mut Option<orbiters_core::visited::History>, history_at: Option<&std::path::Path>, id: &str) -> Option<String> {
    let placeholder = |n: &str| n.is_empty() || n == tr("Unnamed world") || n == tr("Pictures without a world") || n == id;
    if let Some(e) = locals.iter().find(|e| e.world_id == id && !placeholder(&e.world_name)) {
        return Some(e.world_name.clone());
    }
    let history = history.get_or_insert_with(|| orbiters_core::visited::History::load(&history_at.map_or_else(orbiters_core::visited::history_file, std::path::Path::to_path_buf)));
    if let Some(name) = history.worlds.get(id).and_then(|w| w.name.clone()).filter(|n| !placeholder(n)) {
        return Some(name);
    }
    crate::worlds::kept_name(id).filter(|n| !placeholder(n))
}

/// A group's heading: the world, when, what kind of instance and how many; the Instance button on the right.
/// Returns that button's rect and whether it was pressed.
pub(super) fn group_header(ui: &mut Ui, first: &Entry, last: &Entry, count: usize) -> (Rect, bool) {
    let r = ui.max_rect();
    let p = ui.painter().clone();
    let b = Button::new(tr("Instance")).icon(icons::INFO).variant(Variant::Secondary).size(Size::Sm).id_salt(("instance", &first.key));
    let bw = b.desired_width(ui);
    let br = Rect::from_min_size(pos2(r.right() - bw, r.top() + 6.0), vec2(bw, 32.0));
    widgets::text_truncated(
        &p,
        pos2(r.left(), r.top() + 12.0),
        Align2::LEFT_CENTER,
        &Txt::new(&first.world_name, 18.0).weight(weight::SEMIBOLD).tracking(-0.01),
        r.width() - bw - 24.0,
    );
    let span = crate::pages::local_span(last.taken, first.taken);
    let items = tr_n("{count} item", "{count} items", count as u64);
    let mut x = r.left();
    let y = r.top() + 36.0;
    if let Some(kind) = first.instance.as_deref().map(|i| instance_parts(i).1) {
        let t = Txt::new(tr_ctx("instance", kind), 11.0).weight(weight::SEMIBOLD).color(theme::fg_2());
        let tw = widgets::text_size(ui, &t).x;
        let pill = Rect::from_min_size(pos2(x, y - 10.0), vec2(tw + 30.0, 20.0));
        p.rect_filled(pill, theme::radius(10.0), theme::white(0.06));
        widgets::icon(&p, pos2(pill.left() + 11.0, pill.center().y), instance_glyph(kind), 11.0, theme::fg_3());
        widgets::text(&p, pos2(pill.left() + 21.0, pill.center().y), Align2::LEFT_CENTER, &t);
        x = pill.right() + 10.0;
    }
    widgets::text_truncated(&p, pos2(x, y), Align2::LEFT_CENTER, &Txt::new(format!("{span} · {items}"), 12.0).color(theme::fg_3()), br.left() - x - 16.0);
    let resp = b.show_at(ui, br);
    (br, sharing::pressed(resp))
}

/// How a card looks this frame.
pub(super) struct CardLook<'a> {
    pub(super) tex: Option<&'a TextureHandle>,
    /// Its splats drawn live, over the picture.
    pub(super) live: Option<live::Over>,
    /// The picture of the person who shared it with you.
    pub(super) from: Option<&'a TextureHandle>,
    /// 0 while its window is open over it.
    pub(super) shown: f32,
    pub(super) interactive: bool,
    /// A share of it is running.
    pub(super) sharing: bool,
    /// Its shared copy is being updated (Update the shared capture).
    pub(super) updating: bool,
    /// Drawn by its window, riding under it: takes no input, its hover and press let go.
    pub(super) riding: bool,
    /// Chosen in the selection; any card is (its check shows on every card).
    pub(super) selected: bool,
    pub(super) selecting: bool,
    /// Being dragged out of the window: lifted (smaller, faded) until the drop.
    pub(super) carried: bool,
    /// The picture alone, its shape kept (masonry, rows): what it is on it, its time on hover; else the grid's card.
    pub(super) tile: bool,
    /// An asset's picture: what it is ("Avatar picture") and what the asset is to the member ("Made by you").
    pub(super) about: Option<(String, String)>,
    /// A picture of another device of the member's: where it lives, or its transfer ([`devices::Caption`]).
    pub(super) elsewhere: Option<devices::Caption>,
    /// Pulsing accent highlight (`0..=1`) when jumped to from a recording-finished notice.
    pub(super) highlight: f32,
}

/// One card, as Visited worlds' and Capture files': the picture with what it is and who sees it, then its kind,
/// time and who it is from; in the tile layouts the picture alone, in its shape, who it is from on it and its kind
/// and time over its bottom on hover. Returns its picture's rect and, when it takes input, its response (a click
/// opens or selects it, a drag takes it out of the window: [`crate::pages::gallery_select`]).
pub(super) fn card(ui: &mut Ui, cx: &Cx, i: usize, e: &Entry, rect: Rect, look: &CardLook<'_>) -> (Rect, Option<egui::Response>) {
    let ctx = ui.ctx().clone();
    let id = Id::unique(("gallery-card", &e.key));
    let resp = (!look.riding).then(|| ui.interact(rect, id, if look.interactive { Sense::click_and_drag() } else { Sense::hover() }));
    let resp = resp.map(|r| if look.interactive { r.on_hover_cursor(CursorIcon::PointingHand) } else { r });
    // Entrance: up and in, 35 ms apart.
    let delay = 0.08 + i.min(12) as f64 * 0.035;
    let elapsed = anim::time(&ctx) - cx.entered;
    if elapsed < delay {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay - elapsed));
    }
    let enter = anim::spring_from(&ctx, id.with(("enter", cx.visit)), [0.0], [if elapsed >= delay { 1.0 } else { 0.0 }], Spring::SOFT)[0];
    let hover = anim::toggle(&ctx, id.with("hover"), resp.as_ref().is_some_and(|r| r.hovered()) && look.interactive, Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), resp.as_ref().is_some_and(|r| r.is_pointer_button_down_on()) && look.interactive, Spring::SNAPPY);
    // Lifted while dragged out (it settles back with a bounce), a little inset while chosen.
    let lift = anim::toggle(&ctx, id.with("lift"), look.carried, if look.carried { Spring::SNAPPY } else { Spring::BOUNCY });
    let chosen = anim::toggle(&ctx, id.with("chosen"), look.selected, Spring::SNAPPY);
    let scale = (0.97 + 0.03 * enter) * (1.0 - 0.03 * press) * (1.0 - 0.07 * lift) * (1.0 - 0.025 * chosen);
    let r = Rect::from_center_size(rect.center() + vec2(0.0, 20.0 * (1.0 - enter) - 4.0 * hover), rect.size() * scale);
    let mut p = ui.painter().clone();
    p.multiply_opacity(enter.clamp(0.0, 1.0) * look.shown * (1.0 - 0.6 * lift.clamp(0.0, 1.0)));

    let tile = look.tile;
    let (thumb, corners) = if tile {
        (r, [TILE_RADIUS; 4])
    } else {
        widgets::frame(&p, r, theme::CARD_RADIUS, theme::mix(theme::surface(), theme::ink_800(), hover));
        (Rect::from_min_size(r.min, vec2(r.width(), r.width() * 9.0 / 16.0)), [20.0, 20.0, 0.0, 0.0])
    };
    let radius = CornerRadius { nw: corners[0] as u8, ne: corners[1] as u8, se: corners[2] as u8, sw: corners[3] as u8 };
    // A layer alone keeps its transparency: over a checkerboard.
    if look.tex.is_some() && matches!(e.picture, Some(crate::worlds::Picture::Layer { .. })) {
        crate::pages::gallery_layers::checkerboard(&p, thumb, corners, 1.0);
    }
    let zoom = 1.0 + 0.06 * ease::out_cubic(hover);
    crate::pages::sessions::thumb_shape(&p, thumb, radius, look.tex, zoom);
    if let Some(l) = look.live {
        paint::squircle_texture(&p, thumb, corners.map(theme::squircle), l.id, live::cover(thumb, l.shape, zoom), Color32::WHITE.gamma_multiply(l.alpha));
    }
    let from = e.remote.as_ref().filter(|i| !i.mine).and_then(|i| i.from.as_ref());
    // A tile darkens its bottom for who it is from, and more on hover for its kind and time.
    let bottom = if tile { 0.15 + 0.6 * ease::out_cubic(hover.clamp(0.0, 1.0)) + if from.is_some() { 0.25 } else { 0.0 } } else { 0.75 };
    let shade = if tile { paint::squircle_points_corners(thumb, corners.map(theme::squircle)) } else { paint::rounded_rect_points_corners(thumb, corners) };
    paint::fill_gradient(
        &p,
        &shade,
        &Gradient::vertical(
            thumb,
            &[
                (0.0, theme::alpha(theme::ink_950(), 0.25)),
                (0.3, Color32::TRANSPARENT),
                (if tile { 0.55 } else { 0.6 }, Color32::TRANSPARENT),
                (1.0, theme::alpha(theme::ink_950(), bottom.min(0.85))),
            ],
        ),
    );

    // What it is (top left), who sees it (top right).
    let job = match &e.local {
        Some(controller::Local::Session(d)) => cx.snap.run_of(d),
        _ => None,
    };
    let job = job.as_ref();
    let queued = matches!(&e.local, Some(controller::Local::Session(d)) if cx.snap.reconstruct_queue.contains(d));
    let video_badge;
    let (kind_label, kind_color) = if e.is_video() {
        let secs = e.video_duration_s().map(|s| s.round() as u64).unwrap_or_else(|| look.elsewhere.as_ref().map_or(0, |c| c.duration_s.into()));
        video_badge = if secs > 0 {
            format!("{} · {}:{:02}", tr("Video"), secs / 60, secs % 60)
        } else {
            tr("Video").to_string()
        };
        (video_badge.as_str(), theme::REC)
    } else if e.is_picture() {
        (tr("Picture"), theme::fg_2())
    } else if e.no_keyframes {
        (tr("No 3D"), theme::DANGER)
    } else if e.improved {
        (tr("3D · improved"), theme::accent())
    } else {
        ("3D", theme::accent())
    };
    if e.is_video() && !look.elsewhere.as_ref().is_some_and(|c| c.stops) {
        // Centered play badge over video cards so they stand out from still photos at a glance.
        let play_r = if tile { 18.0 } else { 22.0 };
        paint_play_badge(&p, thumb, play_r, hover);
    }
    // The check on its corner; the badges step aside for it.
    let card_radius = if tile { TILE_RADIUS } else { theme::CARD_RADIUS };
    let check =
        if look.riding { 0.0 } else { crate::pages::gallery_select::paint_card(&p, &ctx, &e.key, r, thumb, card_radius, look.selected, look.selecting, hover) };
    let mut x = thumb.left() + 12.0 + (crate::pages::gallery_select::CHECK + 6.0) * check;
    // A tile says what it is when it is not a picture (most are).
    if !tile || !e.is_picture() {
        x += crate::pages::sessions::badge(&p, ui, pos2(x, thumb.top() + 12.0), kind_label, theme::black(0.55), kind_color, false) + 6.0;
    }
    if e.video_favorite() {
        let star_r = Rect::from_min_size(pos2(x, thumb.top() + 12.0), vec2(22.0, 22.0));
        p.circle_filled(star_r.center(), 11.0, theme::black(0.55));
        widgets::icon(&p, star_r.center(), icons::STAR, 12.5, theme::WARN);
        x += 28.0;
    }
    if let Some(layers) = crate::pages::gallery_layers::label(e) {
        x += crate::pages::gallery_layers::badge(&p, ui, pos2(x, thumb.top() + 12.0), icons::STACK, &layers, false) + 6.0;
    }
    if let Some(j) = job {
        let (label, color) = crate::pages::sessions::job_badge(j, cx.snap);
        crate::pages::sessions::badge(&p, ui, pos2(x, thumb.top() + 12.0), &label, theme::black(0.55), color, false);
    } else if queued {
        crate::pages::sessions::badge(&p, ui, pos2(x, thumb.top() + 12.0), tr("Waiting to reconstruct"), theme::black(0.55), theme::fg_2(), false);
    } else if look.updating {
        crate::pages::sessions::badge(&p, ui, pos2(x, thumb.top() + 12.0), tr("Updating…"), theme::black(0.55), theme::accent(), false);
    } else if look.sharing {
        crate::pages::sessions::badge(&p, ui, pos2(x, thumb.top() + 12.0), tr("Sharing…"), theme::black(0.55), theme::accent(), false);
    }
    if let Some(c) = look.elsewhere.as_ref() {
        devices::paint(&p, ui, thumb, tile, x - thumb.left(), c);
    }
    // A narrow card can truncate the destination on the recording's badge.
    let resp = if let Some(c) = look.elsewhere.as_ref().filter(|_| e.is_video() && e.local.is_some()) {
        resp.map(|r| r.on_hover_text(c.line.clone()))
    } else {
        resp
    };
    // (Where it lives and who sees it are in one pill when another device has it.)
    if let Some(item) = e.remote.as_ref().filter(|i| i.mine && look.elsewhere.as_ref().is_none_or(|c| c.badge.is_none())) {
        if item.public {
            crate::pages::sessions::badge(&p, ui, pos2(thumb.right() - 12.0, thumb.top() + 12.0), tr("Public"), theme::alpha(theme::OK, 0.22), theme::OK, true);
        } else if !item.grants.is_empty() {
            crate::pages::sessions::badge(
                &p,
                ui,
                pos2(thumb.right() - 12.0, thumb.top() + 12.0),
                &tr!("Shared · {count}", count = item.grants.len()),
                theme::black(0.55),
                theme::fg_2(),
                true,
            );
        }
    }
    if let Some(j) = job {
        // Along the picture's bottom (inside a tile's rounded corners).
        let inset = if tile { 12.0 } else { 0.0 };
        let bar = Rect::from_min_max(pos2(thumb.left() + inset, thumb.bottom() - 3.0 - inset * 0.5), pos2(thumb.right() - inset, thumb.bottom() - inset * 0.5));
        let f = anim::spring_from(&ctx, id.with("reconstruct"), [0.0], [crate::pages::sessions::overall_progress(j)], Spring::SOFT)[0].clamp(0.0, 1.0);
        let round = if tile { 1.5 } else { 0.0 };
        p.rect_filled(bar, round, theme::white(0.08));
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, 3.0)), round, crate::pages::sessions::job_bar(j));
    }

    // Kind and time, then who sees it or who it is from.
    let bx = r.left() + 16.0;
    let title = if let Some((kind, _)) = &look.about {
        kind.as_str()
    } else if e.is_video() {
        tr("Video")
    } else if e.is_picture() {
        tr("VRChat picture")
    } else if e.picture_mode == Some(orbiters_core::settings::PictureMode::World) {
        tr("3D picture of the world")
    } else if e.picture_mode == Some(orbiters_core::settings::PictureMode::People) {
        tr("3D picture of people")
    } else if e.ready {
        tr("3D capture")
    } else if e.no_keyframes {
        tr("No keyframes")
    } else {
        tr("Capture")
    };
    let time = crate::pages::local_clock(e.taken);
    if look.highlight > 0.01 {
        let outer = r.expand(2.5);
        p.rect_stroke(outer, theme::radius(card_radius + 2.5), egui::Stroke::new(5.0, theme::alpha(theme::accent(), 0.24 * look.highlight)), egui::StrokeKind::Outside);
        p.rect_stroke(r, theme::radius(card_radius), egui::Stroke::new(2.5, theme::alpha(theme::accent(), 0.95 * look.highlight)), egui::StrokeKind::Outside);
    }
    if tile {
        tile_caption(&p, ui, thumb, title, &time, from.map(|f| (f.shown_name(), look.from)), hover);
        return (thumb, resp.filter(|_| look.interactive));
    }
    let tt = Txt::new(&time, 12.0).color(theme::fg_3());
    let tw = widgets::text_size(ui, &tt).x;
    widgets::text(&p, pos2(r.right() - 16.0, thumb.bottom() + 22.0), Align2::RIGHT_CENTER, &tt);
    widgets::text_truncated(&p, pos2(bx, thumb.bottom() + 22.0), Align2::LEFT_CENTER, &Txt::new(title, 14.5).weight(weight::SEMIBOLD), r.width() - 48.0 - tw);
    let line_y = thumb.bottom() + 46.0;
    if let Some(from) = from {
        let ar = Rect::from_center_size(pos2(bx + 9.0, line_y), vec2(18.0, 18.0));
        widgets::avatar(&p, ar, look.from, from.shown_name());
        widgets::text_truncated(
            &p,
            pos2(ar.right() + 7.0, line_y),
            Align2::LEFT_CENTER,
            &Txt::new(tr!("from {name}", name = from.shown_name()), 12.0).weight(weight::MEDIUM).color(theme::fg_2()),
            r.right() - ar.right() - 23.0,
        );
    } else {
        let (glyph, label, color) = match &e.remote {
            // Another device's picture: where it lives, or its transfer.
            _ if look.elsewhere.is_some() => {
                let c = look.elsewhere.as_ref().expect("a caption");
                (c.glyph, c.line.clone(), c.color)
            }
            // Its splats edited since it was uploaded: what Orbiters shows is not what its 3D view shows.
            _ if e.edited_since_upload() && !look.updating => {
                let shared = e.remote.as_ref().is_some_and(|i| i.public || !i.grants.is_empty());
                let label = match (e.reconstructed_since_upload(), shared) {
                    (true, true) => tr("Reconstructed since shared: update it"),
                    (true, false) => tr("Reconstructed since uploaded: update it"),
                    (false, true) => tr("Edited since shared: update it"),
                    (false, false) => tr("Edited since uploaded: update it"),
                };
                (icons::CLOUD_ARROW_UP, label.to_string(), theme::WARN)
            }
            Some(i) if i.public => (icons::GLOBE, tr("Public on Orbiters").to_string(), theme::OK),
            Some(i) if !i.grants.is_empty() => (icons::USERS, tr!("Shared with {count}", count = i.grants.len()), theme::fg_2()),
            Some(_) => (icons::LOCK_SIMPLE, tr("Only you").to_string(), theme::fg_3()),
            None if look.about.is_some() => (icons::TAG, look.about.as_ref().map(|a| a.1.clone()).unwrap_or_default(), theme::accent()),
            None if e.no_keyframes => (icons::WARNING, tr("Recorded without the capture strip: nothing to make 3D from").to_string(), theme::DANGER),
            None if !e.ready && !e.is_picture() && !e.is_video() => (icons::MAGIC_WAND, tr("Reconstruct it to share it").to_string(), theme::fg_3()),
            None => (icons::HARD_DRIVE, tr("On this computer").to_string(), theme::fg_3()),
        };
        widgets::icon(&p, pos2(bx + 7.0, line_y), glyph, 13.0, color);
        widgets::text_truncated(&p, pos2(bx + 20.0, line_y), Align2::LEFT_CENTER, &Txt::new(label, 12.0).color(color), r.width() - 52.0);
    }
    (thumb, resp.filter(|_| look.interactive))
}

/// Computed geometry for the centered play badge over a video picture rect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlayBadge {
    /// Bounding rect of the circular badge (exact center == visible picture rect's center).
    pub rect: Rect,
    /// Circle radius.
    pub radius: f32,
    /// Right-pointing play triangle vertices `[top_left, bottom_left, tip]`, optically centered inside `rect`.
    pub triangle: [egui::Pos2; 3],
}

/// Computes the circular play badge and optically centered play triangle for `thumb`.
///
/// The circle sits at the exact center of `thumb` regardless of tile size or aspect, clamped so it never
/// overflows narrow or short tiles. Inside the circle, the triangle is optically centered with exact
/// vertical symmetry (shifted slightly right of geometric center to balance its vertical left edge).
pub(crate) fn video_play_badge(thumb: Rect, preferred_radius: f32) -> PlayBadge {
    let min_side = thumb.width().min(thumb.height()).max(1.0);
    let radius = preferred_radius.min(min_side * 0.28).max((min_side * 0.16).min(preferred_radius));
    let c = thumb.center();
    let rect = Rect::from_center_size(c, vec2(radius * 2.0, radius * 2.0));
    let h = radius * 0.84;
    let w = h * 0.866_025_4;
    let x_left = c.x - 0.42 * w;
    let x_right = c.x + 0.58 * w;
    let half_h = h * 0.5;
    let triangle = [pos2(x_left, c.y - half_h), pos2(x_left, c.y + half_h), pos2(x_right, c.y)];
    PlayBadge { rect, radius, triangle }
}

/// Paints the circular play badge and optically centered play triangle over `thumb`.
pub(crate) fn paint_play_badge(painter: &egui::Painter, thumb: Rect, preferred_radius: f32, hover: f32) -> PlayBadge {
    let badge = video_play_badge(thumb, preferred_radius);
    let c = badge.rect.center();
    painter.circle_filled(c, badge.radius, theme::black(0.52 + 0.18 * hover));
    painter.circle_stroke(c, badge.radius, egui::Stroke::new(1.25, theme::white(0.32 + 0.25 * hover)));
    painter.add(egui::epaint::PathShape::convex_polygon(badge.triangle.to_vec(), Color32::WHITE, egui::Stroke::NONE));
    badge
}

/// Over a tile's bottom: who shared it with you (always), its kind and time (on hover).
pub(super) fn tile_caption(p: &egui::Painter, ui: &Ui, thumb: Rect, title: &str, time: &str, from: Option<(&str, Option<&TextureHandle>)>, hover: f32) {
    let y = thumb.bottom() - 12.0 - 11.0;
    let mut left = thumb.left() + 12.0;
    let tt = Txt::new(time, 11.5).weight(weight::MEDIUM).color(theme::fg_2());
    let tw = widgets::text_size(ui, &tt).x;
    if let Some((name, tex)) = from {
        let t = Txt::new(tr!("from {name}", name = name), 11.5).weight(weight::SEMIBOLD).color(theme::fg());
        let w = (widgets::text_size(ui, &t).x + 34.0).min(thumb.width() - 24.0);
        let pill = Rect::from_min_size(pos2(left, y - 11.0), vec2(w, 22.0));
        p.rect_filled(pill, theme::radius(11.0), theme::black(0.55));
        widgets::avatar(p, Rect::from_center_size(pos2(pill.left() + 11.0, pill.center().y), vec2(18.0, 18.0)), tex, name);
        widgets::text_truncated(p, pos2(pill.left() + 25.0, pill.center().y), Align2::LEFT_CENTER, &t, w - 32.0);
        left = pill.right() + 8.0;
    }
    let k = ease::out_cubic(hover.clamp(0.0, 1.0));
    if k < 0.01 {
        return;
    }
    let mut hp = p.clone();
    hp.multiply_opacity(k);
    let dy = 4.0 * (1.0 - k);
    widgets::text(&hp, pos2(thumb.right() - 12.0, y + dy), Align2::RIGHT_CENTER, &tt);
    let room = thumb.right() - 12.0 - tw - 10.0 - left;
    if room > 40.0 {
        widgets::text_truncated(&hp, pos2(left, y + dy), Align2::LEFT_CENTER, &Txt::new(title, 12.5).weight(weight::SEMIBOLD), room);
    }
}

/// No VRChat account is linked to this Orbiters account (controller/shared_inbox.rs): nothing shared with the person can
/// reach them here, said with the way to change it.
pub(super) const NOT_LINKED: &str = mark(
    "No VRChat account is linked for private sharing. A link made while playing is for personal features only.",
);

/// What Shared with me says of the VRChat link, if anything: none linked, or linked to another VRChat account than the one
/// signed in to VRChat in this app (shares to that one go elsewhere).
pub(super) fn link_said(cx: &Cx) -> Option<String> {
    let login = &cx.snap.vrchat_login;
    let here = login.user.as_ref().or(login.known.as_ref()).map(|u| (u.id.as_str(), u.display_name.as_str()));
    link_text(&cx.snap.shared_inbox, here)
}

/// [`link_said`] of what Orbiters says (`inbox`) and the VRChat account signed in here, id and name.
pub(super) fn link_text(inbox: &controller_inbox::Status, here: Option<(&str, &str)>) -> Option<String> {
    match inbox.linked? {
        false => Some(tr(NOT_LINKED).to_string()),
        true => {
            let (id, name) = here?;
            (!inbox.vrchat_user_ids.is_empty() && !inbox.vrchat_user_ids.contains(&id.to_ascii_lowercase())).then(|| {
                tr!(
                    "This Orbiters account is linked to another VRChat account than {name}, the one signed in here. What friends share with {name} goes to the Orbiters account {name} is linked to.",
                    name = name
                )
            })
        }
    }
}

pub(super) fn not_linked(ui: &mut Ui, cx: &mut Cx, width: f32, text: &str) {
    feedback::banner(ui, Id::unique("gallery-shares-not-linked"), Tone::Info, text, false);
    ui.add_space(8.0);
    let b = Button::new(tr("Accounts")).icon(icons::LINK_SIMPLE).variant(Variant::Primary).size(Size::Sm).id_salt("gallery-link-vrchat");
    let bw = b.desired_width(ui);
    let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    if sharing::pressed(b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 32.0)))) {
        cx.go = Some(crate::pages::Go::Settings("account.vrchat-links"));
    }
    ui.add_space(20.0);
}

pub(super) fn empty_state(ui: &mut Ui, cx: &Cx, filter: Filter, searching: bool, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height.max(260.0)), Sense::hover());
    let (rect, alpha) = crate::pages::entering(ui, cx, 1, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    let t = anim::clock(ui.ctx(), 30.0);
    let bob = -8.0 * ease::in_out(ease::mirror(t, 2.0));
    let lr = Rect::from_center_size(rect.center() + vec2(0.0, -44.0 + bob), logo::size_for_width(70.0));
    logo::paint(&p, lr, logo::Look::default());
    let (title, text) = if searching {
        (tr("No world matches"), tr("Try another world name."))
    } else if filter == Filter::Assets {
        (
            tr("Your assets' pictures belong here"),
            tr("The pictures of the avatars and other assets you made or own on Orbiters show up here, one group for each."),
        )
    } else if filter == Filter::Communities {
        (
            tr("Your communities' pictures belong here"),
            tr("Pictures posted in the galleries of the Discord servers you're in show up here, with the events they were taken at."),
        )
    } else if filter == Filter::Captures {
        (tr("No 3D captures yet"), tr("The 3D captures you make in VRChat, and those friends share with you, show up here."))
    } else if filter == Filter::Shared {
        (tr("Nothing shared with you yet"), tr("When friends share a picture or a 3D capture with you, it shows up here."))
    } else if cfg!(target_os = "macos") {
        (tr("Your moments belong here"), tr("VRChat and N4N0's captures come from a PC. Add the folder with your VRChat pictures through Manage folders, or copy captures into your Sessions folder, and they show up here together."))
    } else {
        (tr("Your moments belong here"), tr("VRChat pictures and N4N0's 3D captures show up here together, grouped by the instance you took them in."))
    };
    widgets::text(&p, rect.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, &Txt::new(title, 17.0).weight(weight::SEMIBOLD));
    let g = p.layout_job({
        let mut job = Txt::new(text, 13.0).color(theme::fg_3()).line_height(20.0).job(400.0);
        job.halign = egui::Align::Center;
        job
    });
    p.galley(pos2(rect.center().x, rect.center().y + 34.0), g, theme::fg_3());
}

