use super::*;
use crate::overlay::menu_ui;

/// The height of Home's heading: the title's line, nothing over or under it (batch 1209).
pub(super) const HOME_HEADING_H: f32 = 40.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn home(ui: &mut Ui, cx: &mut Cx, menu: &Menu, copied: Option<&str>, network: &mut super::super::network::State, launcher: &mut super::super::launcher::State, wearing: &mut super::wearing::State, said: crate::home_character::Said, acts: &mut Vec<Act>) {
    let mut customize = false;
    // The title alone (Enzo, batch 1209: no "N4N0 menu" over it, no hint under it); while N4N0 listens, its state beside it.
    block(ui, cx, 0, HOME_HEADING_H, |ui, rect| {
        // Where the page's look is chosen, in sight (batch 1129 E2): Settings' Appearance.
        let b = Button::new(tr("Customize")).icon(icons::PALETTE).variant(Variant::Ghost).size(Size::Sm).id_salt("home-customize").hint(tr("The colors, the font and the background of Home and every page"));
        let bw = b.desired_width(ui);
        let mid = rect.top() + HOME_HEADING_H / 2.0;
        customize = b.show_at(ui, Rect::from_min_size(pos2(rect.right() - bw, mid - 16.0), vec2(bw, 32.0))).clicked();
        let title = super::super::header::title_text(tr("Home"));
        let title_w = widgets::text_size(ui, &title).x;
        let p = ui.painter();
        widgets::text(p, pos2(rect.left(), mid), Align2::LEFT_CENTER, &title);
        if menu.listening {
            // N4N0 listens: its dot breathes, after the title.
            let x = rect.left() + title_w + 18.0;
            widgets::status_dot(p, pos2(x + 5.0, mid + 2.0), Tone::Ok, true);
            let line = Txt::new(layout::text(menu, Content::Status), 13.0).color(theme::accent());
            widgets::text_truncated(p, pos2(x + 18.0, mid + 2.0), Align2::LEFT_CENTER, &line, (rect.right() - bw - 16.0 - x - 18.0).max(0.0));
        }
    });
    if customize {
        cx.go = Some(super::super::Go::Settings("appearance"));
    }

    // In a headset, VR settings first of all (batch 1291, the owner: "make the VR settings menu easier to access"): under the rest of Home
    // they were below what shows, and lining the trackers up is what one comes for there.
    if let Some(tile) = features().find(|t| t.0 == Target::Tracking).filter(|_| super::super::in_dashboard()) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), COMPACT_H), Sense::hover());
        feature_compact(ui, cx, HOME_ONLY.len(), tile, rect, menu, copied, acts);
    }

    // In a Mac's headset what one comes for is first and whole, under no scrolling: Play, then Where, then Wearing.
    let play_first = super::super::in_headset();
    // The avatars worn lately, and which one now (batch 1252).
    if !play_first {
        super::wearing::section(ui, cx, wearing, 1, said);
    }

    // Play in VR, Play in Desktop (always, with the VRChat profile they start on), an invite received with both in it;
    // then the account's own profile, changed where it shows (REQUEST15 7).
    // Where VRChat starts into (REQUEST20 2), above the Play buttons it goes with.
    if play_first {
        super::super::launcher::destinations::play_head(ui, cx, launcher, 1);
        super::super::launcher::hero(ui, cx, launcher, 1);
        super::super::launcher::destinations::row(ui, cx, launcher, 1);
        super::wearing::section(ui, cx, wearing, 1, said);
    } else {
        super::super::launcher::destinations::row(ui, cx, launcher, 1);
        super::super::launcher::hero(ui, cx, launcher, 1);
    }
    super::super::launcher::options_dialog(ui, cx, launcher);
    super::super::launcher::mine_card(ui, cx, launcher, 3);
    // The VRChat account played here, not linked to the member yet (b1203): Yes links it at once.
    super::super::vrchat_link_card::card(ui, cx, 2);

    // Until a VRChat on the network is connected, the first thing to do: most of what follows goes through it.
    if !orbiters_core::osc::VRCHAT_RUNS_HERE && !matches!(cx.snap.lan.link, crate::state::LanLink::Connected | crate::state::LanLink::Off) {
        super::super::network::card_saving(ui, cx, 1, network);
    }

    let w = ui.available_width();
    // With the launcher beside them (Play, the account's profile, friends), the features take a compact row: they
    // matter more in game and in the overlay than in this window (REQUEST15 7c). Alone on Home, their cards. Home keeps
    // three of them (REQUEST21 6), side by side, and All tools, at the caption's end, has every one.
    let compact = launcher.shown();
    {
        let p = ui.painter().clone();
        let (cap, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        widgets::text(&p, pos2(cap.left() + 2.0, cap.center().y), Align2::LEFT_CENTER, &Txt::caps(tr("N4N0's features")));
        let more = Button::new(tr("All tools")).icon(icons::SQUARES_FOUR).variant(Variant::Ghost).size(Size::Sm).id_salt("home-all-tools").hint(tr("Every tool of N4N0's menu: fast walk, YouTube, the 3D picture, music, the light, saved states, previous instances, the QR code scanner"));
        let mw = more.desired_width(ui);
        if more.show_at(ui, Rect::from_min_size(pos2(cap.right() - mw, cap.top() - 1.0), vec2(mw, 32.0))).clicked() {
            acts.push(Act::Tools(true));
        }
        // Public Avatars (batch 1201 E): a gallery of public avatars to wear, beside All tools.
        let avatars = Button::new(tr(crate::public_avatars::TITLE)).icon(icons::PERSON_ARMS_SPREAD).variant(Variant::Ghost).size(Size::Sm).id_salt("home-public-avatars").hint(tr(crate::public_avatars::SUB));
        let aw = avatars.desired_width(ui);
        if avatars.show_at(ui, Rect::from_min_size(pos2(cap.right() - mw - 8.0 - aw, cap.top() - 1.0), vec2(aw, 32.0))).clicked() {
            acts.push(Act::Avatars);
        }
        ui.add_space(-10.0);
    }
    let gap = if compact { COMPACT_GAP } else { GAP };
    let tiles: Vec<_> = home_tiles().collect();
    let count = tiles.len();
    // One row of them, as wide as the page; under each other where three would not keep their names.
    let narrow_min = if compact { COMPACT_MIN } else { TILE_MIN - 30.0 };
    let cols = if (w - gap * (count as f32 - 1.0)) / count as f32 >= narrow_min { count } else { 1 };
    let card_w = (w - gap * (cols - 1) as f32) / cols as f32;
    let card_h = if compact { COMPACT_H } else { tile_height(card_w.min(TILE_MAX)) };
    let rows = count.div_ceil(cols);
    let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * (card_h + gap) - gap), Sense::hover());
    let cell = |i: usize| area.min + vec2((i % cols) as f32 * (card_w + gap), (i / cols) as f32 * (card_h + gap));
    for (i, tile) in tiles.into_iter().enumerate() {
        let rect = Rect::from_min_size(cell(i), vec2(card_w, card_h));
        orbiters_ui::turn::card(ui, Id::unique(("feature-hangs", i)), rect, if compact { 14.0 } else { theme::CARD_RADIUS }, |ui| {
            if compact {
                feature_compact(ui, cx, i, tile, rect, menu, copied, acts);
            } else {
                feature(ui, cx, i, tile, rect, menu, copied, acts);
            }
        });
    }
    // (What N4N0 says no longer shows here: the assistant lives in Social, batch 1201 C round 4; All tools keeps it in its grid.)
    // "Import database" (batch 1214): a card for each recorder found here whose history is not in the app's own yet.
    // On a Mac too, where the settings list the same tools (batch 1236).
    const TOOLS_HERE: bool = crate::controller::vrchat_cache::HERE;
    let mut drawn = 0;
    if TOOLS_HERE && !super::super::db_import_card::of(cx.snap).is_empty() {
        ui.add_space(if compact { COMPACT_GAP } else { GAP });
    }
    if TOOLS_HERE {
        drawn = super::super::db_import_card::cards(ui, cx, 1 + count);
    }
    // Automation (batch 1237): how many are on, and the way to the page beside the side menu's entry.
    ui.add_space(if compact { COMPACT_GAP } else { GAP });
    super::super::automation::card::home(ui, cx, 1 + count + drawn);
    drawn += 1;
    // Free space: Quick clean and Move VRC pics (batch 1201 C round 4), where VRChat runs on this computer.
    if crate::controller::vrchat_cache::HERE {
        ui.add_space(if compact { COMPACT_GAP } else { GAP });
        super::super::vrchat_cache_card::card(ui, cx, 1 + count + drawn);
    }
}

/// All tools (REQUEST21 6): every feature of N4N0's menu as Home had them, the window's whole grid of cards, with what
/// N4N0 says in the rest of the last row. Back (or Escape) goes to Home.
pub(super) fn tools(ui: &mut Ui, cx: &mut Cx, menu: &Menu, copied: Option<&str>, acts: &mut Vec<Act>) {
    block(ui, cx, 0, 100.0, |ui, rect| {
        let back = Button::new(tr("Home")).icon(icons::ARROW_LEFT).variant(Variant::Ghost).size(Size::Sm).hint(tr("Back to Home")).id_salt("all-tools-back");
        let w = back.desired_width(ui);
        let link = Rect::from_min_size(rect.min, vec2(w, 32.0));
        widgets::note_control(ui.ctx(), tr("Back to Home"), link, true);
        if widgets::activated(&back.show_at(ui, link)) {
            acts.push(Act::Tools(false));
        }
        super::super::heading_in(
            ui,
            Rect::from_min_max(pos2(rect.left(), rect.top() + 44.0), rect.max),
            tr("All tools"),
            Some(tr("Every tool of N4N0's menu, as on your avatar's screen and in VR")),
            rect.width() * 0.8,
        );
    });
    let w = ui.available_width();
    let cols = home_columns(w);
    let card_w = (w - GAP * (cols - 1) as f32) / cols as f32;
    let card_h = tile_height(card_w);
    // The features, the Automation page, then what N4N0 says in the rest of the last row (one place at least): the grid stays whole.
    let count = features().count() + 1;
    let cells = count + 1;
    let rows = cells.div_ceil(cols);
    let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * (card_h + GAP) - GAP), Sense::hover());
    let cell = |i: usize| area.min + vec2((i % cols) as f32 * (card_w + GAP), (i / cols) as f32 * (card_h + GAP));
    for (i, tile) in features().enumerate() {
        feature(ui, cx, i, tile, Rect::from_min_size(cell(i), vec2(card_w, card_h)), menu, copied, acts);
    }
    super::super::automation::card::tool(ui, cx, count, Rect::from_min_size(cell(count - 1), vec2(card_w, card_h)));
    let span = cols - count % cols;
    let at = cell(count);
    said(ui, cx, 1 + count, Rect::from_min_size(at, vec2(span as f32 * (card_w + GAP) - GAP, card_h)), menu);
}

/// Home's compact features: their height, the room between them, the narrowest before a row takes one fewer.
pub(super) const COMPACT_H: f32 = 60.0;
pub(super) const COMPACT_GAP: f32 = 10.0;
pub(super) const COMPACT_MIN: f32 = 172.0;


/// The narrowest a Home tile gets before the row takes one fewer, the widest before it takes one more past six, and
/// the most tiles on a row (two rows of six hold every feature and what N4N0 says).
pub(super) const TILE_MIN: f32 = 210.0;
pub(super) const TILE_MAX: f32 = 440.0;
pub(super) const MAX_COLUMNS: usize = 8;

/// Home's columns at `width`: as many tiles of [`TILE_MIN`] as fit, two to six (four on the default window); past six,
/// enough to keep tiles under [`TILE_MAX`].
pub(super) fn home_columns(width: f32) -> usize {
    let fit = (((width + GAP) / (TILE_MIN + GAP)).floor() as usize).clamp(2, 6);
    let wide = ((width + GAP) / (TILE_MAX + GAP)).ceil() as usize;
    fit.max(wide).min(MAX_COLUMNS)
}

/// A tile's height at `width`: wider tiles on very wide windows grow a little taller, so they keep a card's shape.
pub(super) fn tile_height(width: f32) -> f32 {
    CARD_H + ((width - 260.0) * 0.2).clamp(0.0, 40.0)
}

/// Call's line under its name while calls are not open to this account.
pub(super) const CALLS_SOON_NOTE: &str = mark("Not open to you yet");
/// What a press on Call says while calls are not open to this account.
pub(super) const CALLS_SOON_TOLD: &str = mark("Calls are coming soon to Orbiters - N4N0. They aren't open for your account yet.");

/// "Coming soon" in a greyed-out tile's top right corner, at full strength over the dimmed tile: the feature is on its way,
/// not broken. Its edge lights while pointed at.
pub(super) fn soon_pill(ui: &Ui, r: Rect, alpha: f32, hover: f32) {
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    let txt = Txt::new(tr(orbiters_n4n0_core::menu::CALLS_SOON), 11.5).weight(weight::SEMIBOLD).color(theme::fg_2());
    let size = p.layout_job(txt.job(f32::INFINITY)).size();
    let pill = Rect::from_min_size(pos2(r.right() - INSET - size.x - 18.0, r.top() + 24.0), vec2(size.x + 18.0, size.y + 8.0));
    p.rect_filled(pill, theme::radius(pill.height() / 2.0), theme::ink_800());
    if hover > 0.01 {
        p.rect_stroke(pill, theme::radius(pill.height() / 2.0), Stroke::new(1.0, theme::alpha(theme::accent(), hover)), egui::StrokeKind::Inside);
    }
    widgets::text(&p, pill.center(), Align2::CENTER_CENTER, &txt);
}

/// The Orbiters team answered something the member sent it, not read yet: a dot on its chip.
fn news_dot(p: &Painter, cx: &Cx, target: Target, chip: Rect) {
    if target == Target::Suggest && cx.snap.feedback.unread > 0 {
        let at = chip.right_top() + vec2(-2.0, 2.0);
        p.circle_filled(at, 6.5, theme::surface());
        p.circle_filled(at, 4.5, theme::accent());
    }
}

/// One of Home's features: its icon chip, its name and what it says now, with a switch for what turns on and off (fast
/// walk, the light), the Copy link of the YouTube video playing (music), or an arrow for what opens a page.
pub(super) fn feature(ui: &mut Ui, cx: &Cx, i: usize, tile: (Target, Icon, Text, Tint), rect: Rect, menu: &Menu, copied: Option<&str>, acts: &mut Vec<Act>) {
    let (target, icon, title, tint) = tile;
    let title = menu_text(title);
    let state = layout::target_state(menu, target);
    let (rect, alpha) = super::super::entering(ui, cx, 1 + i, rect);
    let ctx = ui.ctx().clone();
    let id = Id::unique(("orbiters-home-feature", i));
    // "Coming soon" (Call without N4N0 calls) stays greyed but takes a click, which says why.
    let enabled = state.pointable();
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    widgets::note_control(&ctx, title, rect, enabled);
    if enabled && widgets::pressed(&resp) {
        acts.push(Act::Press(target));
    }
    let hover = anim::toggle(&ctx, id.with("hover"), enabled && resp.hovered(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), enabled && resp.is_pointer_button_down_on(), Spring::SNAPPY);
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.025 * press));
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha * if state.unavailable { 0.5 } else { 1.0 });
    widgets::frame(&p, r, theme::CARD_RADIUS, theme::mix(theme::surface(), theme::ink_800(), hover));

    // The chip has the feature's colour: grey while what it switches is off, the light's own colour while it is on.
    let switched = matches!(target, Target::FastWalk | Target::Light);
    let color = match target {
        Target::Light => menu.light.filter(|l| l.on).map(|l| menu_ui::tint(Tint::Light(l.color))),
        _ if switched && !state.on => None,
        // (Each tool's own colour: YouTube's red is no danger.)
        _ => Some(orbiters_ui::retro::kind(menu_ui::tint(tint))),
    };
    let (bg, fg) = match color {
        Some(c) => (theme::alpha(c, 0.12), c),
        None => (theme::white(0.05), theme::fg_3()),
    };
    let bg = anim::color(&ctx, id.with("chip-bg"), bg, Spring::SOFT);
    let fg = anim::color(&ctx, id.with("chip-fg"), fg, Spring::SOFT);
    let chip = Rect::from_min_size(r.min + vec2(INSET, 22.0), vec2(36.0, 36.0));
    p.rect_filled(chip, theme::radius(orbiters_ui::looks::inner_radius(theme::CARD_RADIUS, INSET, 11.0)), bg);
    widgets::icon(&p, chip.center(), menu_ui::glyph(icon), 17.0, fg);
    news_dot(&p, cx, target, chip);

    let x = r.left() + INSET;
    widgets::text(&p, pos2(x, r.bottom() - 46.0), Align2::LEFT_CENTER, &Txt::new(title, 15.5).weight(weight::SEMIBOLD));
    let active = state.on
        || match target {
            Target::Call => menu.call.is_some(),
            Target::Photo => menu.countdown.is_some(),
            Target::Music => menu.media.as_ref().is_some_and(|m| m.playing && !m.title.is_empty()),
            Target::States => menu.states.iter().any(|s| s.default),
            Target::Qr => menu.qr.scanning(),
            _ => false,
        };
    // Not open yet: the pill says "Coming soon", the note why.
    let note = if state.soon { tr(CALLS_SOON_NOTE).to_string() } else { layout::text(menu, Content::TileNote(layout::note_of(target))) };
    let note = Txt::new(note, 12.5).color(if active { theme::accent() } else { theme::fg_3() });
    widgets::text_truncated(&p, pos2(x, r.bottom() - 24.0), Align2::LEFT_CENTER, &note, r.width() - 2.0 * INSET);
    if state.soon {
        soon_pill(ui, r, alpha, hover);
    }

    // The YouTube video playing: its link copied from the card (pressed apart from it), the page not opened.
    let playing = match target {
        Target::Music => menu.media.as_ref().and_then(|m| m.video.as_deref()),
        _ => None,
    };
    if let Some(video) = playing {
        let (glyph, label) = if copied == Some(video) { (icons::CHECK, tr("Link copied")) } else { (icons::COPY, tr("Copy the video's link")) };
        let br = Rect::from_center_size(pos2(r.right() - INSET - 12.0, chip.center().y), Vec2::splat(36.0));
        let mut bu = ui.new_child(UiBuilder::new().max_rect(br).id_salt(("orbiters-home-copy-playing", i)));
        bu.multiply_opacity(alpha);
        if IconButton::new(glyph, label).id_salt("copy").show_at(&mut bu, br).clicked() {
            acts.push(Act::Press(Target::CopyPlaying));
        }
        return;
    }
    // On the right: a switch over the card (pressed apart from it), or the way in.
    let switch = match target {
        Target::FastWalk => Some(Target::FastWalk),
        Target::Light if menu.light.is_some() => Some(Target::LightSwitch),
        _ => None,
    };
    match switch {
        Some(switch) => {
            let sr = Rect::from_min_size(pos2(r.right() - INSET - 48.0, chip.center().y - 14.0), vec2(48.0, 28.0));
            let mut su = ui.new_child(UiBuilder::new().max_rect(sr).id_salt(("orbiters-home-switch", i)));
            su.multiply_opacity(alpha);
            if !enabled {
                su.disable();
            }
            let mut on = state.on;
            if widgets::toggle(&mut su, "switch", &mut on) {
                acts.push(Act::Press(switch));
            }
        }
        // ("Coming soon" stands there instead: the way in would show under it.)
        None if state.soon => {}
        None => widgets::icon(&p, pos2(r.right() - INSET - 8.0, chip.center().y), icons::CARET_RIGHT, 16.0, theme::mix(theme::fg_4(), theme::fg_2(), hover)),
    }
}

/// One of Home's features in the compact grid: its icon chip, its name over what it says now, and on the right its
/// switch, its Copy link or the way in, as [`feature`] has them.
#[allow(clippy::too_many_arguments)]
pub(super) fn feature_compact(ui: &mut Ui, cx: &Cx, i: usize, tile: (Target, Icon, Text, Tint), rect: Rect, menu: &Menu, copied: Option<&str>, acts: &mut Vec<Act>) {
    let (target, icon, title, tint) = tile;
    let title = menu_text(title);
    let state = layout::target_state(menu, target);
    let (rect, alpha) = super::super::entering(ui, cx, 1 + i, rect);
    let ctx = ui.ctx().clone();
    let id = Id::unique(("orbiters-home-feature", i));
    // "Coming soon" (Call without N4N0 calls) stays greyed but takes a click, which says why.
    let enabled = state.pointable();
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    widgets::note_control(&ctx, title, rect, enabled);
    if enabled && widgets::pressed(&resp) {
        acts.push(Act::Press(target));
    }
    let hover = anim::toggle(&ctx, id.with("hover"), enabled && resp.hovered(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), enabled && resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * press));
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha * if state.unavailable { 0.5 } else { 1.0 });
    widgets::frame(&p, r, 14.0, theme::mix(theme::surface(), theme::ink_800(), hover));
    let switched = matches!(target, Target::FastWalk | Target::Light);
    let color = match target {
        Target::Light => menu.light.filter(|l| l.on).map(|l| menu_ui::tint(Tint::Light(l.color))),
        _ if switched && !state.on => None,
        // (Each tool's own colour: YouTube's red is no danger.)
        _ => Some(orbiters_ui::retro::kind(menu_ui::tint(tint))),
    };
    let (bg, fg) = match color {
        Some(c) => (theme::alpha(c, 0.12), c),
        None => (theme::white(0.05), theme::fg_3()),
    };
    let bg = anim::color(&ctx, id.with("chip-bg"), bg, Spring::SOFT);
    let fg = anim::color(&ctx, id.with("chip-fg"), fg, Spring::SOFT);
    let chip = Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 16.0), vec2(32.0, 32.0));
    p.rect_filled(chip, theme::radius(orbiters_ui::looks::inner_radius(14.0, 12.0, 10.0)), bg);
    widgets::icon(&p, chip.center(), menu_ui::glyph(icon), 15.0, fg);
    news_dot(&p, cx, target, chip);
    let active = state.on
        || match target {
            Target::Call => menu.call.is_some(),
            Target::Photo => menu.countdown.is_some(),
            Target::Music => menu.media.as_ref().is_some_and(|m| m.playing && !m.title.is_empty()),
            Target::States => menu.states.iter().any(|s| s.default),
            Target::Qr => menu.qr.scanning(),
            _ => false,
        };
    // On the right: a switch, the playing video's Copy link, or the way in.
    let switch = match target {
        Target::FastWalk => Some(Target::FastWalk),
        Target::Light if menu.light.is_some() => Some(Target::LightSwitch),
        _ => None,
    };
    let playing = match target {
        Target::Music => menu.media.as_ref().and_then(|m| m.video.as_deref()),
        _ => None,
    };
    // Not open yet: a "Coming soon" pill where the way in would be.
    let soon = state.soon.then(|| Txt::new(tr(orbiters_n4n0_core::menu::CALLS_SOON), 11.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
    let soon_w = soon.as_ref().map_or(0.0, |t| p.layout_job(t.job(f32::INFINITY)).size().x + 16.0);
    let end = if switch.is_some() { 56.0 } else if playing.is_some() { 40.0 } else if soon.is_some() { soon_w + 18.0 } else { 24.0 };
    let x = chip.right() + 10.0;
    let room = r.right() - end - x;
    // Not open yet: its name alone, beside the pill that says so (a second line would be cut there).
    let title_y = if state.soon { r.center().y } else { r.center().y - 9.0 };
    widgets::text_truncated(&p, pos2(x, title_y), Align2::LEFT_CENTER, &Txt::new(title, 13.5).weight(weight::SEMIBOLD), room);
    if !state.soon {
        let note = Txt::new(layout::text(menu, Content::TileNote(layout::note_of(target))), 11.5).color(if active { theme::accent() } else { theme::fg_3() });
        widgets::text_truncated(&p, pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &note, room);
    }
    resp.on_hover_text(title);
    if let Some(txt) = soon {
        let size = p.layout_job(txt.job(f32::INFINITY)).size();
        let pill = Rect::from_min_size(pos2(r.right() - 12.0 - size.x - 16.0, r.center().y - size.y / 2.0 - 4.0), vec2(size.x + 16.0, size.y + 8.0));
        let mut pp = ui.painter().clone();
        pp.multiply_opacity(alpha);
        pp.rect_filled(pill, theme::radius(pill.height() / 2.0), theme::ink_800());
        if hover > 0.01 {
            pp.rect_stroke(pill, theme::radius(pill.height() / 2.0), Stroke::new(1.0, theme::alpha(theme::accent(), hover)), egui::StrokeKind::Inside);
        }
        widgets::text(&pp, pill.center(), Align2::CENTER_CENTER, &txt);
        return;
    }
    if let Some(video) = playing {
        let (glyph, label) = if copied == Some(video) { (icons::CHECK, tr("Link copied")) } else { (icons::COPY, tr("Copy the video's link")) };
        let br = Rect::from_center_size(pos2(r.right() - 24.0, r.center().y), Vec2::splat(32.0));
        let mut bu = ui.new_child(UiBuilder::new().max_rect(br).id_salt(("orbiters-home-copy-playing", i)));
        bu.multiply_opacity(alpha);
        if IconButton::new(glyph, label).size(32.0, 15.0).id_salt("copy").show_at(&mut bu, br).clicked() {
            acts.push(Act::Press(Target::CopyPlaying));
        }
        return;
    }
    match switch {
        Some(switch) => {
            let sr = Rect::from_min_size(pos2(r.right() - 12.0 - 48.0, r.center().y - 14.0), vec2(48.0, 28.0));
            let mut su = ui.new_child(UiBuilder::new().max_rect(sr).id_salt(("orbiters-home-switch", i)));
            su.multiply_opacity(alpha);
            if !enabled {
                su.disable();
            }
            let mut on = state.on;
            if widgets::toggle(&mut su, "switch", &mut on) {
                acts.push(Act::Press(switch));
            }
        }
        None => widgets::icon(&p, pos2(r.right() - 16.0, r.center().y), icons::CARET_RIGHT, 14.0, theme::mix(theme::fg_4(), theme::fg_2(), hover)),
    }
}

/// What N4N0 said last (or heard: the owner's own words), in the last row of the features: N4N0 beside its caption, the
/// words under them.
pub(super) fn said(ui: &mut Ui, cx: &Cx, index: usize, rect: Rect, menu: &Menu) {
    let (r, alpha) = super::super::entering(ui, cx, index, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, r, theme::CARD_RADIUS, theme::surface());
    if r.height() <= COMPACT_H + 0.5 {
        // A compact grid's: N4N0, its caption and its words on one line.
        let chip = Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 16.0), vec2(32.0, 32.0));
        p.rect_filled(chip, theme::radius(orbiters_ui::looks::inner_radius(theme::CARD_RADIUS, 12.0, 10.0)), theme::alpha(theme::accent(), 0.12));
        n4n0_face(&p, chip.center(), 9.0);
        let caption = match (&menu.heard, menu.heard_private) {
            (None, _) => "N4N0",
            (Some(_), true) => tr("You said"),
            (Some(_), false) => tr("N4N0 says"),
        };
        widgets::text(&p, pos2(chip.right() + 12.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::caps(caption));
        let (text, color) = match menu.heard.as_deref() {
            Some(text) => (format!("“{text}”"), theme::fg_2()),
            None => (tr("Nothing said yet: N4N0's answers show here.").to_string(), theme::fg_3()),
        };
        widgets::text_truncated(&p, pos2(chip.right() + 12.0, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(text, 12.5).color(color), r.right() - chip.right() - 24.0);
        return;
    }
    let chip = Rect::from_min_size(r.min + vec2(INSET, 22.0), vec2(36.0, 36.0));
    p.rect_filled(chip, theme::radius(orbiters_ui::looks::inner_radius(theme::CARD_RADIUS, INSET, 11.0)), theme::alpha(theme::accent(), 0.12));
    n4n0_face(&p, chip.center(), 10.0);
    let caption = match (&menu.heard, menu.heard_private) {
        (None, _) => "N4N0",
        (Some(_), true) => tr("You said"),
        (Some(_), false) => tr("N4N0 says"),
    };
    widgets::text(&p, pos2(chip.right() + 12.0, chip.center().y), Align2::LEFT_CENTER, &Txt::caps(caption));
    let (text, color) = match menu.heard.as_deref() {
        Some(text) => (format!("“{text}”"), theme::fg_2()),
        None => (tr("Nothing said yet: N4N0's answers show here.").to_string(), theme::fg_3()),
    };
    let mut job = Txt::new(text, 13.0).color(color).line_height(18.0).job(r.width() - 2.0 * INSET);
    job.wrap.max_rows = 2;
    let lines = p.layout_job(job);
    p.galley(pos2(r.left() + INSET, chip.bottom() + 10.0), lines, color);
}

/// N4N0 itself, `radius` large: its green dot with its eyes, as the menu's back shows it.
pub(super) fn n4n0_face(p: &Painter, center: Pos2, radius: f32) {
    let s = radius / 26.0;
    let look = crate::shared_marks::glance(p.ctx(), center) * (radius / 11.0);
    p.circle_filled(center, radius, theme::accent());
    for side in [-1.0, 1.0] {
        let eye = Rect::from_center_size(center + vec2(side * 9.0 * s, -2.0 * s) + look, vec2(7.0 * s, 13.0 * s));
        p.rect_filled(eye, theme::radius(3.5 * s), menu_ui::CARD);
    }
}

/// The top of a feature's page: back to Home (or to All tools, when it was opened there), over its heading.
pub(super) fn top(ui: &mut Ui, cx: &Cx, title: &str, sub: &str, acts: &mut Vec<Act>) {
    let to_tools = ui.ctx().data(|d| d.get_temp::<bool>(Id::unique("home-back-to-tools"))).unwrap_or(false);
    block(ui, cx, 0, 100.0, |ui, rect| {
        let back = Button::new(if to_tools { tr("All tools") } else { tr("Home") }).icon(icons::ARROW_LEFT).variant(Variant::Ghost).size(Size::Sm);
        let w = back.desired_width(ui);
        if back.show_at(ui, Rect::from_min_size(rect.min, vec2(w, 32.0))).clicked() {
            acts.push(Act::Home);
        }
        super::super::heading(ui, Rect::from_min_max(pos2(rect.left(), rect.top() + 44.0), rect.max), title, Some(sub));
    });
}

/// A card that only explains (nothing to show, nothing to call yet): its heading and a few lines under it.
pub(super) fn note_card(ui: &mut Ui, cx: &Cx, index: usize, glyph: &str, title: &str, text: &str) {
    section(ui, cx, index, glyph, title, None, |ui| {
        let w = ui.available_width() - 48.0;
        let lines = ui.painter().layout_job(Txt::new(text, 12.5).color(theme::fg_3()).line_height(19.0).job(w));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines.size().y + 8.0), Sense::hover());
        ui.painter().galley(pos2(r.left() + 48.0, r.top()), lines, theme::fg_3());
    });
}

/// A row of a card that acts on the pointer's press (a suggestion), a little lighter under the pointer; returns its rect,
/// how much it is hovered, and whether it was pressed.
pub(super) fn press_row(ui: &mut Ui, id: Id, height: f32) -> (Rect, f32, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    let pressed = widgets::pressed(&resp);
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let down = anim::toggle(ui.ctx(), id.with("down"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    if hover + down > 0.0 {
        ui.painter().rect_filled(rect.expand2(vec2(12.0, 0.0)), theme::radius(12.0), theme::white(0.04 * hover + 0.05 * down));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand);
    (rect, hover, pressed)
}

/// A round icon button, or its icon greyed out while it does nothing; true when clicked.
pub(super) fn icon_button(ui: &mut Ui, rect: Rect, glyph: &str, label: &str, enabled: bool) -> bool {
    if enabled {
        return IconButton::new(glyph, label).size(rect.width(), 18.0).show_at(ui, rect).clicked();
    }
    widgets::icon(ui.painter(), rect.center(), glyph, 18.0, theme::alpha(theme::fg_4(), 0.6));
    false
}

/// A picture with rounded corners, or its place while it loads.
pub(super) fn thumbnail(p: &Painter, r: Rect, texture: Option<TextureId>, radius: f32) {
    match texture {
        Some(id) => {
            p.add(RectShape::filled(r, theme::radius(radius), Color32::WHITE).with_texture(id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        }
        None => {
            p.rect_filled(r, theme::radius(radius), theme::surface_soft());
        }
    }
}

