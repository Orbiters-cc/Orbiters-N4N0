use super::*;

pub(super) fn youtube(
    ui: &mut Ui,
    cx: &Cx,
    menu: &Menu,
    picture: &dyn Fn(&str) -> Option<TextureId>,
    focus: &mut bool,
    copied: Option<&str>,
    player: Option<&mut (crate::hand_player::Session, crate::hand_player::view::View)>,
    acts: &mut Vec<Act>,
) {
    top(ui, cx, "YouTube", tr("Find a video, then copy its link for the world's video player"), acts);
    let w = ui.available_width().min(MAX_W);
    block(ui, cx, 1, 40.0, |ui, rect| {
        let button_w = 104.0;
        let field = Rect::from_min_size(rect.min, vec2(w - button_w - 12.0, 40.0));
        let mut fu = ui.new_child(UiBuilder::new().max_rect(field).layout(Layout::left_to_right(Align::Center)));
        let mut text = menu.query.clone();
        let resp = widgets::search_field(&mut fu, "orbiters-home-search", &mut text, tr("Search YouTube"), field.width());
        if std::mem::take(focus) {
            resp.request_focus();
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let search = Button::new(tr("Search")).variant(Variant::Primary).enabled(!text.trim().is_empty()).width(button_w);
        let clicked = search.show_at(ui, Rect::from_min_size(pos2(field.right() + 12.0, rect.top()), vec2(button_w, 40.0))).clicked();
        if text != menu.query {
            acts.push(Act::Query(text.clone()));
        }
        if (enter || clicked) && !text.trim().is_empty() {
            acts.push(Act::Press(Target::Search));
        }
    });
    // The card dropped from here, out in the world: taken back from the top of the page.
    card_out(ui, cx, 2, acts);
    let playing = player.as_ref().map(|p| p.0.video_id.clone());
    if let Some(player) = player {
        hand_player_section(ui, cx, player, acts);
    }
    match menu.page {
        Page::Results => results(ui, cx, menu, picture, copied, playing.as_deref(), acts),
        _ => suggestions(ui, cx, menu, acts),
    }
}

/// The link card out in the world (dropped from the results or the music): its title and link, the time it has left,
/// and Take back.
pub(super) fn card_out(ui: &mut Ui, cx: &Cx, index: usize, acts: &mut Vec<Act>) {
    let Some(card) = cx.snap.n4n0.card.as_ref() else { return };
    let left = match card.left {
        0..60 => tr("less than a minute left").to_string(),
        s => tr!("{minutes} min left", minutes = s.div_ceil(60)),
    };
    let sub = tr!("In the world, where anyone near can grab it · {left}", left = left);
    section(ui, cx, index, icons::HAND_DEPOSIT, tr("Your link card is out"), Some(&sub), |ui| {
        let title = if card.title.trim().is_empty() { tr("Link card") } else { card.title.as_str() };
        let shown = card.link.strip_prefix("https://").unwrap_or(&card.link);
        widgets::field(ui, title, Some(shown.strip_prefix("www.").unwrap_or(shown)), 150.0, |ui| {
            let take = Button::new(tr("Take back")).icon(icons::X_CIRCLE).size(Size::Sm).width(150.0).hint(tr("Takes the card out of the world"));
            if take.id_salt("orbiters-home-take-back").show(ui).clicked() {
                acts.push(Act::Press(Target::TakeBack));
            }
        });
    });
}

/// Where what plays is, as a bar to drag or click along (where the app lets others move in its timeline), the time at
/// either end; an app that does not says so under it.
pub(super) fn timeline(ui: &mut Ui, media: &Media, acts: &mut Vec<Act>) {
    let Some(length) = media.duration.filter(|d| *d > 0) else { return };
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let label_w = 58.0;
    let bar = Rect::from_min_max(pos2(row.left() + label_w, row.center().y - 3.0), pos2(row.right() - label_w, row.center().y + 3.0));
    let id = Id::unique("orbiters-home-timeline");
    let sense = if media.can_seek { Sense::click_and_drag() } else { Sense::hover() };
    let resp = ui.interact(bar.expand2(vec2(10.0, 12.0)), id, sense);
    let pointer = resp.interact_pointer_pos().or(resp.hover_pos()).map(|p| ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
    let held = media.can_seek && (resp.dragged() || resp.is_pointer_button_down_on());
    let at = media.position.unwrap_or(0).min(length);
    let fraction = match (held, pointer) {
        (true, Some(f)) => f,
        _ => at as f32 / length as f32,
    };
    if media.can_seek && (resp.drag_stopped() || resp.clicked()) {
        if let Some(f) = pointer {
            acts.push(Act::Seek((f * length as f32).round() as u32));
        }
    }
    if media.can_seek {
        resp.clone().on_hover_cursor(CursorIcon::PointingHand);
    }
    let hover = anim::toggle(ui.ctx(), id.with("hover"), media.can_seek && (resp.hovered() || held), Spring::SNAPPY);
    let p = ui.painter();
    p.rect_filled(bar, theme::radius(3.0), theme::white(0.08));
    let filled = Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * fraction, bar.max.y));
    p.rect_filled(filled, theme::radius(3.0), if media.can_seek { theme::accent() } else { theme::fg_3() });
    if media.can_seek {
        p.circle_filled(pos2(filled.right(), bar.center().y), 4.0 + 3.0 * hover, theme::fg());
    }
    let shown_at = if held { (fraction * length as f32).round() as u64 } else { at as u64 };
    let time = |s: u64| Txt::new(orbiters_n4n0_core::menu::clock(s), 12.0).color(theme::fg_3());
    widgets::text(p, pos2(row.left(), row.center().y), Align2::LEFT_CENTER, &time(shown_at));
    widgets::text(p, pos2(row.right(), row.center().y), Align2::RIGHT_CENTER, &time(length as u64));
    if !media.can_seek {
        let app = if media.app.is_empty() { tr("This player") } else { media.app.as_str() };
        let (note, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        let txt = Txt::new(tr!("{app} lets no app move in its timeline", app = app), 12.0).color(theme::fg_4());
        widgets::text(ui.painter(), pos2(bar.left(), note.center().y), Align2::LEFT_CENTER, &txt);
    }
}

pub(super) fn suggestions(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    let shown: Vec<&str> = menu.shown_suggestions().collect();
    if shown.is_empty() {
        let text = tr("Type what you want to watch and press Enter. A result's Copy link puts it in the clipboard, ready to paste in the world's video player.");
        return note_card(ui, cx, 2, icons::YOUTUBE_LOGO, tr("Search YouTube"), text);
    }
    section(ui, cx, 2, icons::MAGNIFYING_GLASS, tr("Suggestions"), None, |ui| {
        ui.add_space(4.0);
        for (i, text) in shown.iter().enumerate() {
            let (r, hover, pressed) = press_row(ui, Id::unique(("orbiters-home-suggestion", i)), 44.0);
            if pressed {
                acts.push(Act::Press(Target::Suggestion(i as u8)));
            }
            let p = ui.painter();
            widgets::icon(p, pos2(r.left() + 8.0, r.center().y), icons::MAGNIFYING_GLASS, 14.0, theme::fg_4());
            let line = Txt::new(*text, 13.5).color(theme::mix(theme::fg_2(), theme::fg(), hover));
            widgets::text_truncated(p, pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, &line, r.width() - 40.0);
        }
    });
}

/// The hand player playing here: the video, its title, its controls.
pub(super) fn hand_player_section(ui: &mut Ui, cx: &Cx, player: &mut (crate::hand_player::Session, crate::hand_player::view::View), acts: &mut Vec<Act>) {
    let (session, view) = player;
    let title = if session.title.trim().is_empty() { tr("YouTube video").to_string() } else { session.title.clone() };
    section_up_to(ui, cx, MAX_W, 2, icons::MONITOR_PLAY, tr("Hand player"), Some(&title), |ui| {
        ui.add_space(4.0);
        let w = ui.available_width();
        let h = (w * 9.0 / 16.0).min(460.0) + crate::hand_player::view::CONTROLS_H;
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        view.designs = cx.snap.n4n0.player_designs;
        let did = view.show(ui, rect, session);
        if did.closed {
            acts.push(Act::ClosePlayer);
        }
        if did.design {
            crate::pages::settings_n4n0::change_design(cx);
        }
        where_it_shows(ui, &crate::hand_player::place::of(ui.ctx(), cx.snap, &session.video_id), acts);
    });
}

/// Under the hand player: where its video is seen and what is missing, then the buttons that do something about it (batch 1292).
fn where_it_shows(ui: &mut Ui, place: &crate::hand_player::place::Place, acts: &mut Vec<Act>) {
    ui.add_space(6.0);
    let line = ui.painter().layout_job(Txt::new(&place.line, 13.0).color(theme::fg_2()).line_height(19.0).job(ui.available_width()));
    let (note, _) = ui.allocate_exact_size(vec2(ui.available_width(), line.size().y), Sense::hover());
    ui.painter().galley(note.min, line, theme::fg_2());
    if place.steps.is_empty() {
        ui.add_space(8.0);
        return;
    }
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (i, step) in place.steps.iter().enumerate() {
            let look = if i == 0 { Variant::Secondary } else { Variant::Ghost };
            if Button::new(step.label()).size(Size::Sm).variant(look).hint(step.says()).id_salt(("hand-player-step", i)).show(ui).clicked() {
                acts.push(Act::PlayerStep(*step));
            }
        }
    });
    ui.add_space(8.0);
}

pub(super) fn results(ui: &mut Ui, cx: &Cx, menu: &Menu, picture: &dyn Fn(&str) -> Option<TextureId>, copied: Option<&str>, playing: Option<&str>, acts: &mut Vec<Act>) {
    let sub = layout::text(menu, Content::ResultsTitle);
    // As wide as the page: the results go side by side on wide ones.
    section_up_to(ui, cx, f32::INFINITY, 2, icons::YOUTUBE_LOGO, tr("Results"), Some(&sub), |ui| {
        ui.add_space(4.0);
        if menu.loading() {
            row_columns(ui, "orbiters-home-results", ROW_MIN_W, ROW_GAP, 3, |ui, _, first| {
                if !first {
                    widgets::separator(ui);
                }
                placeholder_row(ui);
            });
            return;
        }
        let results = menu.page_results();
        row_columns(ui, "orbiters-home-results", ROW_MIN_W, ROW_GAP, results.len(), |ui, i, first| {
            if !first {
                widgets::separator(ui);
            }
            let video = &results[i];
            // After its Copy link, the row offers Drop (the avatar's screen shows the card in the world), and says it was
            // copied as long as it does.
            let drop = drop_offer(cx.snap, menu, menu.copied.as_deref() == Some(video.id.as_str()));
            let player = crate::hand_player::PlayerWhy::of_snapshot(cx.snap);
            if let Some(act) = result_row(ui, i, video, picture(&video.id), drop.is_some() || copied == Some(video.id.as_str()), drop, playing == Some(video.id.as_str()), player) {
                acts.push(act);
            }
        });
        if menu.has_previous() || menu.has_next() {
            widgets::separator(ui);
            if let Some(target) = pager(ui, menu) {
                acts.push(Act::Press(target));
            }
        }
    });
}

/// A result: its thumbnail and length, its title and channel, its Copy link button and, once copied where a card can be
/// dropped, its Drop; the one clicked.
pub(super) fn result_row(ui: &mut Ui, i: usize, video: &Video, texture: Option<TextureId>, copied: bool, drop: Option<DropWhy>, playing: bool, player: crate::hand_player::PlayerWhy) -> Option<Act> {
    let drop_why = drop;
    let drop = drop.is_some();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), THUMB.y + 28.0), Sense::hover());
    let thumb = Rect::from_min_size(pos2(row.left(), row.center().y - THUMB.y / 2.0), THUMB);
    // One toolbar at the row's end, in order of weight (batch 1214, Enzo: not piled up): Copy link, then round, Play on hand player and
    // Drop (once a link is copied). Its width is kept whatever it holds, so titles end at the same place on every row.
    let button_w = 150.0;
    let round = 32.0;
    let drop_w = (round + 8.0) * 2.0;
    let x = thumb.right() + 16.0;
    let text_w = (row.right() - button_w - drop_w - 20.0 - x).max(80.0);
    {
        let p = ui.painter();
        thumbnail(p, thumb, texture, 10.0);
        // A badge in capitals, as the English one is.
        let live = tr("LIVE").to_uppercase();
        let length = if video.live { Some((live.as_str(), theme::REC, Color32::WHITE)) } else { video.duration.as_deref().map(|d| (d, theme::black(0.7), theme::fg())) };
        if let Some((label, bg, fg)) = length {
            super::super::sessions::badge(p, ui, pos2(thumb.right() - 6.0, thumb.bottom() - 28.0), label, bg, fg, true);
        }
        let mut job = Txt::new(&video.title, 14.0).weight(weight::MEDIUM).line_height(19.0).job(text_w);
        job.wrap.max_rows = 2;
        let title = p.layout_job(job);
        let title_h = title.size().y;
        let top = row.center().y - (title_h + 22.0) / 2.0;
        p.galley(pos2(x, top), title, theme::fg());
        widgets::text_truncated(p, pos2(x, top + title_h + 14.0), Align2::LEFT_CENTER, &Txt::new(&video.channel, 12.5).color(theme::fg_3()), text_w);
    }
    let (label, glyph) = if copied { (tr("Copied"), icons::CHECK) } else { (tr("Copy link"), icons::COPY) };
    let copy = Button::new(label).icon(glyph).size(Size::Sm).width(button_w).id_salt(("orbiters-home-copy", i));
    let mut clicked = None;
    let top = row.center().y - 16.0;
    if copy.show_at(ui, Rect::from_min_size(pos2(row.right() - button_w, top), vec2(button_w, 32.0))).clicked() {
        clicked = Some(Act::Press(Target::Copy(i as u8)));
    }
    let mut x = row.right() - button_w;
    let mut next = || {
        x -= 8.0 + round;
        Rect::from_min_size(pos2(x, top), vec2(round, round))
    };
    if crate::hand_player::SUPPORTED {
        // Disabled/grayed out when the worn avatar lacks N4N0's hand player: non-clickable, muted styling, translated tooltip explaining why.
        let (glyph, says) = if playing { (icons::CHECK, tr("Playing on hand player")) } else { (icons::MONITOR_PLAY, player.says()) };
        let at = next();
        if crate::hand_player::view::round_action(ui, at, egui::Id::unique(("orbiters-home-play", i)), glyph, true, !player.greyed(), says).clicked() && !playing && !player.greyed() {
            clicked = Some(Act::PlayOnHandPlayer(i));
        }
    }
    if let Some(why) = drop_why {
        let at = next();
        let says = if why.greyed() || why == DropWhy::NoAvatarYet { why.says() } else { tr("Drop it in the world as a card: whoever grabs it copies the link") };
        if crate::hand_player::view::round_action(ui, at, egui::Id::unique(("orbiters-home-drop", i)), icons::HAND_DEPOSIT, false, !why.greyed(), says).clicked() {
            clicked = Some(drop_act(why, Target::Drop(i as u8)));
        }
    }
    clicked
}

/// Drop beside a link just copied (batch 1129 D): `Can` where a card can be dropped; while VRChat has not said which avatar is worn,
/// as it is (`NoAvatarYet`); greyed with why where the avatar is known not to drop cards; none without VRChat, or before the copy.
pub(super) fn drop_offer(snap: &crate::state::Snapshot, menu: &Menu, copied: bool) -> Option<DropWhy> {
    if !copied {
        return None;
    }
    match DropWhy::of_status(menu.can_drop, &snap.n4n0) {
        DropWhy::Can => Some(DropWhy::Can),
        _ if !snap.vrchat.running => None,
        // Hide Drop completely when the worn avatar does not have N4N0 installed (or is not yet confirmed to have N4N0).
        why if !why.visible() => None,
        why => Some(why),
    }
}

/// Its button: the accent's where a card drops (or may, not known yet); subdued with a no-entry sign where the avatar is known
/// without N4N0's link card, its hint saying why and what a click does (the way to add it).
pub(super) fn drop_button(why: DropWhy) -> Button<'static> {
    if why.greyed() {
        return Button::new(tr("Drop")).icon(icons::PROHIBIT).size(Size::Sm).variant(Variant::Ghost).width(96.0).hint(why.says());
    }
    let hint = if why == DropWhy::NoAvatarYet { why.says() } else { tr("Drop it in the world as a card: whoever grabs it copies the link") };
    Button::new(tr("Drop")).icon(icons::HAND_DEPOSIT).size(Size::Sm).variant(Variant::Primary).width(96.0).hint(hint)
}

/// What its click does: the drop, the way to add N4N0, or a word on what it waits for.
pub(super) fn drop_act(why: DropWhy, target: Target) -> Act {
    match why {
        DropWhy::Can => Act::Press(target),
        DropWhy::NoAvatarYet => Act::DropWaits,
        DropWhy::NoN4n0 | DropWhy::NoCard => Act::AddN4n0,
    }
}

/// A result's place while the search runs.
pub(super) fn placeholder_row(ui: &mut Ui) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), THUMB.y + 28.0), Sense::hover());
    let p = ui.painter();
    let thumb = Rect::from_min_size(pos2(row.left(), row.center().y - THUMB.y / 2.0), THUMB);
    p.rect_filled(thumb, theme::radius(10.0), theme::surface_soft());
    let x = thumb.right() + 16.0;
    for (dy, w) in [(-14.0, ((row.right() - x) * 0.55).max(60.0)), (10.0, 120.0)] {
        p.rect_filled(Rect::from_min_size(pos2(x, row.center().y + dy - 5.0), vec2(w, 10.0)), theme::radius(5.0), theme::white(0.06));
    }
}

/// The results' pages: the one before, where it is, the next; the one pressed.
pub(super) fn pager(ui: &mut Ui, menu: &Menu) -> Option<Target> {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let label = Txt::new(tr!("Page {page}", page = layout::text(menu, Content::PageLabel)), 12.5).color(theme::fg_3());
    widgets::text(ui.painter(), row.center(), Align2::CENTER_CENTER, &label);
    let mut pressed = None;
    for (target, glyph, name, dx, on) in [
        (Target::Previous, icons::CARET_LEFT, mark("Previous page"), -70.0, menu.has_previous()),
        (Target::Next, icons::CARET_RIGHT, mark("Next page"), 70.0, menu.has_next()),
    ] {
        if icon_button(ui, Rect::from_center_size(row.center() + vec2(dx, 0.0), Vec2::splat(36.0)), glyph, tr(name), on) {
            pressed = Some(target);
        }
    }
    pressed
}

