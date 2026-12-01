//! Public Avatars in the window (batch 1201 E, `docs/public-avatars.md`): opened from Home's "N4N0's features", in Home's
//! place, Escape or its caption back to Home. A search field and two filters over the gallery (`crate::public_avatars`:
//! what the avatar databases find, VRChat's featured avatars, the account's favourites), its cards in one scrolling grid,
//! and beside it the avatar picked: its VRChat picture, who made it, its platforms and ranks, and Equip, which puts it on
//! in VRChat on this press only (controller/public_avatars.rs) and says what to do when it cannot.

use super::Cx;
use crate::controller::public_avatars as equip;
use crate::controller::vrchat_data::Scope;
use crate::public_avatars::{self as gallery, Checked, Gallery, Kind, Load, Section};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, TextureId, Ui, UiBuilder};
use orbiters_core::avatar_search::{Filters, Platform, PublicAvatar, Rank};
use orbiters_i18n::{fill, mark, tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Variant};

/// The narrowest card, the room under its picture, the side pane's width.
const CARD_MIN: f32 = 150.0;
const CARD_BODY: f32 = 50.0;
const GAP: f32 = 14.0;

#[derive(Default)]
pub struct State {
    gallery: Gallery,
    pictures: Option<crate::worlds::Pictures>,
    /// Made-up pictures by avatar (the screenshot review).
    staged: std::collections::HashMap<String, egui::TextureHandle>,
}

impl State {
    /// The screenshot review's made-up gallery and pictures.
    pub fn stage(&mut self, ctx: &egui::Context, query: &str, found: Option<Section>, featured: Section, favorites: Section, selected: Option<(&str, Checked)>, pictures: &dyn Fn(usize) -> egui::ColorImage) {
        self.staged.clear();
        for (i, a) in found.iter().chain([&featured, &favorites]).flat_map(|s| s.avatars.iter()).enumerate() {
            if i % 6 != 5 {
                self.staged.insert(a.id.clone(), ctx.load_texture("public-avatar-stand-in", pictures(i), egui::TextureOptions::LINEAR));
            }
        }
        self.gallery.stand_in(query, found, featured, favorites, selected);
    }

    pub fn gallery_mut(&mut self) -> &mut Gallery {
        &mut self.gallery
    }
}

/// A platform's name, the same in every language.
pub fn platform_name(p: Platform) -> &'static str {
    match p {
        Platform::Pc => "PC",           // i18n: not shown (a platform's name)
        Platform::Android => "Android", // i18n: not shown (a platform's name)
        Platform::Ios => "iOS",         // i18n: not shown (a platform's name)
    }
}

/// VRChat's word for a rank.
pub fn rank_name(r: Rank) -> &'static str {
    match r {
        Rank::Excellent => tr_ctx("performance rank", "Excellent"),
        Rank::Good => tr_ctx("performance rank", "Good"),
        Rank::Medium => tr_ctx("performance rank", "Medium"),
        Rank::Poor => tr_ctx("performance rank", "Poor"),
        Rank::VeryPoor => tr_ctx("performance rank", "Very Poor"),
    }
}

/// A rank's colour, as VRChat's ranks read: green to red.
pub fn rank_colour(r: Rank) -> Color32 {
    match r {
        Rank::Excellent => Color32::from_rgb(0x4a, 0xde, 0x80),
        Rank::Good => Color32::from_rgb(0x86, 0xd9, 0x5f),
        Rank::Medium => Color32::from_rgb(0xfa, 0xcc, 0x15),
        Rank::Poor => Color32::from_rgb(0xfb, 0x92, 0x3c),
        Rank::VeryPoor => Color32::from_rgb(0xf8, 0x71, 0x71),
    }
}

/// What the page asks of Home.
pub enum Out {
    Home,
}

/// The rank filter's choices.
const RANKS: [Option<Rank>; 3] = [None, Some(Rank::Good), Some(Rank::Medium)];

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) -> Option<Out> {
    let ctx = ui.ctx().clone();
    let snap = cx.snap;
    let mut out = None;
    if state.gallery.follow(Some(cx.ctl), snap) {
        ctx.request_repaint();
    }
    if let Some(at) = state.gallery.wake_at() {
        ctx.request_repaint_after(at.saturating_duration_since(std::time::Instant::now()));
    }
    if state.gallery.loading() || state.pictures.as_ref().is_some_and(|p| p.loading()) {
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
    let full = ui.max_rect();
    let area = Rect::from_min_max(pos2(full.left() + 32.0, full.top() + cx.top + 8.0), pos2(full.right() - 32.0, full.bottom() - 24.0));

    // The heading: Home's caption the way back, the title, what it is.
    let head = Rect::from_min_size(area.min, vec2(area.width(), 72.0));
    {
        let id = Id::new("public-avatars-back");
        let caption = Txt::caps(tr("Home"));
        let size = widgets::text_size(ui, &caption);
        let link = Rect::from_min_size(pos2(head.left() - 6.0, head.top() - 4.0), vec2(size.x + 34.0, 22.0));
        let resp = ui.interact(link, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Back to Home"));
        widgets::note_control(&ctx, tr("Back to Home"), link, true);
        let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
        let p = ui.painter();
        p.rect_filled(link, theme::radius(11.0), theme::white(0.06 * hover));
        let ink = theme::mix(theme::fg_3(), theme::fg(), hover);
        widgets::icon(p, pos2(link.left() + 14.0, link.center().y), icons::ARROW_LEFT, 12.0, ink);
        widgets::text(p, pos2(link.left() + 26.0, head.top() + 7.0), Align2::LEFT_CENTER, &caption.color(ink));
        widgets::text(p, pos2(head.left(), head.top() + 34.0), Align2::LEFT_CENTER, &Txt::new(tr(gallery::TITLE), 30.0).weight(weight::SEMIBOLD).tracking(-0.015));
        widgets::text_truncated(p, pos2(head.left(), head.top() + 62.0), Align2::LEFT_CENTER, &Txt::new(tr(gallery::SUB), 13.0).color(theme::fg_3()), head.width() * 0.8);
        if widgets::activated(&resp) {
            out = Some(Out::Home);
        }
    }

    // The search field and the filters, on one row where they fit.
    let bar_top = head.bottom() + 12.0;
    let search_w = (area.width() * 0.4).clamp(220.0, 440.0);
    let mut query = state.gallery.query().to_string();
    let mut filters = state.gallery.filters;
    let mut enter = false;
    let mut bar = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(area.left(), bar_top), vec2(area.width(), 88.0))).id_salt("public-avatars-bar"));
    let filters_w;
    {
        let ui = &mut bar;
        let field = widgets::search_field_clearable(ui, "public-avatars-search", &mut query, tr(gallery::SEARCH_HINT), search_w);
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            enter = true;
        }
        let platforms: Vec<SegOption<'_, Option<Platform>>> = std::iter::once(SegOption::new(None, tr(gallery::ANY_PLATFORM))).chain(Platform::ALL.map(|p| SegOption::new(Some(p), platform_name(p)))).collect();
        let rank_words: Vec<String> = RANKS.iter().map(|r| r.map_or_else(|| tr(gallery::ANY_RANK).to_string(), |r| fill(tr(mark("{rank} or better")), &[("rank", &rank_name(r))]))).collect();
        let ranks: Vec<SegOption<'_, Option<Rank>>> = RANKS.iter().zip(&rank_words).map(|(r, w)| SegOption::new(*r, w.as_str())).collect();
        let (pw, rw) = (widgets::segmented_width(ui, &platforms, true), widgets::segmented_width(ui, &ranks, true));
        filters_w = pw + rw + 12.0;
        let one_row = search_w + 16.0 + filters_w <= area.width();
        let at = if one_row { pos2(area.left() + search_w + 16.0, bar_top + 4.0) } else { pos2(area.left(), bar_top + 48.0) };
        let mut row = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(filters_w + 4.0, 36.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row.spacing_mut().item_spacing = vec2(12.0, 0.0);
        widgets::segmented(&mut row, "public-avatars-platform", &mut filters.platform, &platforms, true);
        widgets::segmented(&mut row, "public-avatars-rank", &mut filters.at_least, &ranks, true);
    }
    let two_rows = search_w + 16.0 + filters_w > area.width();
    state.gallery.set_query(&query);
    if enter {
        state.gallery.search_now();
    }
    state.gallery.filters = filters;

    // The grid, and beside it the avatar picked.
    let top = bar_top + if two_rows { 96.0 } else { 54.0 };
    let pane_w = (area.width() * 0.32).clamp(280.0, 360.0);
    let grid = Rect::from_min_max(pos2(area.left(), top), pos2(area.right() - pane_w - 24.0, area.bottom()));
    let pane = Rect::from_min_max(pos2(grid.right() + 24.0, top), pos2(area.right(), area.bottom()));
    let scope = Scope::of(snap);
    let mut picture = {
        let (pictures, staged) = (&mut state.pictures, &state.staged);
        let ctl = cx.ctl.clone();
        let ctx = ctx.clone();
        let scope = scope.clone();
        move |a: &PublicAvatar| -> Option<TextureId> {
            if let Some(t) = staged.get(&a.id) {
                return Some(t.id());
            }
            if a.thumbnail.is_empty() {
                return None;
            }
            let pictures = pictures.get_or_insert_with(|| crate::worlds::Pictures::with_backend(&ctx, Some(ctl.clone())));
            pictures.get(&ctx, &crate::worlds::Picture::Avatar { scope: scope.clone(), avatar_id: a.id.clone(), url: a.thumbnail.clone() }).map(|t| t.id())
        }
    };
    let worn = snap.n4n0.avatar_id.clone();
    let mut pressed = None;
    let mut more = None;
    let mut retry = false;
    let mut sign_in = false;
    let mut list = ui.new_child(UiBuilder::new().max_rect(grid).id_salt("public-avatars-grid"));
    egui::ScrollArea::vertical().id_salt("public-avatars-list").auto_shrink([false, false]).show(&mut list, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 12.0);
        let width = ui.available_width() - 12.0;
        for section in state.gallery.sections() {
            let count = match section.load {
                Load::Loading if section.avatars.is_empty() => tr("Loading…").to_string(),
                _ if !section.avatars.is_empty() => fill(&orbiters_i18n::tr_n("{count} avatar", "{count} avatars", section.avatars.len() as u64), &[("count", &section.avatars.len())]),
                _ => String::new(),
            };
            let glyph = match section.kind {
                Kind::Found => icons::MAGNIFYING_GLASS,
                Kind::Featured => icons::SPARKLE,
                Kind::Favorites => icons::STAR,
            };
            widgets::section_header(ui, glyph, section.kind.title(), (!count.is_empty()).then_some(count.as_str()));
            if let Some(note) = &section.note {
                note_line(ui, width, note, icons::INFO);
            }
            let filtered = section.avatars.is_empty() && state.gallery.filtered(section.kind);
            match &section.load {
                Load::Off(why) => {
                    note_line(ui, width, why, icons::LOCK_SIMPLE);
                    if section.kind != Kind::Found && !snap.vrchat_login.user.is_some() && snap.vrchat_login.allowed {
                        if Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Secondary).size(Size::Sm).id_salt(("public-avatars-sign-in", section.kind as u8)).show(ui).clicked() {
                            sign_in = true;
                        }
                    }
                    continue;
                }
                Load::Failed(why) => {
                    note_line(ui, width, why, icons::WARNING_CIRCLE);
                    if Button::new(tr(gallery::RETRY)).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).id_salt(("public-avatars-retry", section.kind as u8)).show(ui).clicked() {
                        retry = true;
                    }
                }
                Load::Loading if section.avatars.is_empty() => {
                    let (rects, h) = super::gallery_layout::grid_shaped(4, width, CARD_MIN, 4.0 / 3.0, CARD_BODY);
                    let (at, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
                    let cols = orbiters_ui::layout::columns(width, CARD_MIN, super::gallery_layout::GAP).0;
                    for r in rects.into_iter().take(cols) {
                        let r = r.translate(at.min.to_vec2());
                        let pic = Rect::from_min_size(r.min, vec2(r.width(), r.width() * 3.0 / 4.0));
                        orbiters_ui::paint::fill_convex(ui.painter(), &orbiters_ui::paint::squircle_points_corners(pic, [12.0; 4]), |_| theme::white(0.05));
                        ui.painter().rect_filled(Rect::from_min_size(pos2(r.left(), pic.bottom() + 12.0), vec2(r.width() * 0.6, 9.0)), theme::radius(4.5), theme::white(0.05));
                    }
                    continue;
                }
                _ => {}
            }
            if section.avatars.is_empty() {
                let words = if filtered {
                    tr(gallery::FILTERED_OUT)
                } else if section.kind == Kind::Found && section.load == (Load::Ready { more: false }) && section.note.is_none() {
                    tr(gallery::NOTHING_FOUND)
                } else {
                    ""
                };
                if !words.is_empty() {
                    note_line(ui, width, words, icons::MAGNIFYING_GLASS);
                }
                continue;
            }
            let (rects, h) = super::gallery_layout::grid_shaped(section.avatars.len(), width, CARD_MIN, 4.0 / 3.0, CARD_BODY);
            let (at, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            let clip = ui.clip_rect();
            for (a, r) in section.avatars.iter().zip(rects) {
                let r = r.translate(at.min.to_vec2());
                if !r.intersects(clip.expand(200.0)) {
                    continue;
                }
                let id = Id::new(("public-avatar", section.kind as u8, &a.id));
                let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                widgets::note_control(&ctx, &a.name, r, true);
                let selected = state.gallery.selected_id() == Some(a.id.as_str());
                card(ui, r, a, picture(a), resp.hovered(), selected, worn.as_deref() == Some(a.id.as_str()));
                if widgets::activated(&resp) {
                    pressed = Some(a.id.clone());
                }
            }
            if section.load == (Load::Ready { more: true }) && Button::new(tr(gallery::MORE)).icon(icons::PLUS).variant(Variant::Secondary).size(Size::Sm).id_salt(("public-avatars-more", section.kind as u8)).show(ui).clicked() {
                more = Some(section.kind);
            }
            if section.load == Load::Loading {
                note_line(ui, width, tr("Loading…"), icons::CIRCLE_NOTCH);
            }
            ui.add_space(6.0);
        }
    });
    drop(list);
    if let Some(id) = pressed {
        state.gallery.select(&id, Some(cx.ctl), snap);
    }
    if let Some(kind) = more {
        state.gallery.more(kind, Some(cx.ctl), snap);
    }
    if retry {
        state.gallery.again();
    }

    // The avatar picked.
    let selected = state.gallery.selected();
    let pic = selected.as_ref().and_then(|(a, _)| picture(a));
    if side(ui, cx, pane, selected, pic, worn.as_deref()) {
        sign_in = true;
    }
    if sign_in {
        cx.go = Some(super::Go::VrchatAccount);
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.memory(|m| m.focused().is_some()) {
        out = Some(Out::Home);
    }
    out
}

/// A line said in a list: its icon and words, wrapped.
fn note_line(ui: &mut Ui, width: f32, words: &str, glyph: &str) {
    let job = Txt::new(words, 13.0).color(theme::fg_3()).line_height(18.0).job(width - 30.0);
    let galley = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(vec2(width, galley.size().y.max(18.0)), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.0), glyph, 14.0, theme::fg_4());
    ui.painter().galley(pos2(r.left() + 26.0, r.top()), galley, theme::fg_3());
}

/// A card: the picture, its name, who made it, and its platforms; ringed while picked, its mark while worn.
fn card(ui: &Ui, r: Rect, a: &PublicAvatar, picture: Option<TextureId>, hovered: bool, selected: bool, worn: bool) {
    let p = ui.painter();
    let pic = Rect::from_min_size(r.min, vec2(r.width(), r.width() * 3.0 / 4.0));
    let radii = [theme::squircle(12.0); 4];
    match picture {
        Some(id) => orbiters_ui::paint::squircle_texture(p, pic, radii, id, crate::avatar_gun_ui::cover_uv(pic.size(), 4.0 / 3.0), Color32::WHITE),
        None => {
            orbiters_ui::paint::fill_convex(p, &orbiters_ui::paint::squircle_points_corners(pic, radii), |_| theme::ink_750());
            widgets::icon(p, pic.center(), icons::USER, 30.0, theme::fg_4());
        }
    }
    if selected {
        p.rect_stroke(pic.expand(1.5), theme::radius(13.5), egui::Stroke::new(2.5, theme::accent()), egui::StrokeKind::Middle);
    } else if hovered {
        p.rect_stroke(pic.shrink(1.0), theme::radius(12.0), egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.7)), egui::StrokeKind::Middle);
    }
    if worn {
        let badge = pos2(pic.right() - 16.0, pic.top() + 16.0);
        p.circle_filled(badge, 12.0, theme::accent());
        widgets::icon(p, badge, icons::CHECK_CIRCLE, 14.0, theme::on_accent());
    }
    // Its platforms, small, over the picture's foot.
    let mut x = pic.left() + 8.0;
    for platform in Platform::ALL.into_iter().filter(|q| a.platforms.has(*q)) {
        let words = Txt::new(platform_name(platform), 10.5).weight(weight::SEMIBOLD).color(Color32::WHITE);
        let w = widgets::text_size(ui, &words).x + 12.0;
        let chip = Rect::from_min_size(pos2(x, pic.bottom() - 26.0), vec2(w, 18.0));
        p.rect_filled(chip, theme::radius(9.0), Color32::from_black_alpha(150));
        widgets::text(p, chip.center(), Align2::CENTER_CENTER, &words);
        x += w + 4.0;
    }
    let name = Txt::new(&a.name, 13.5).weight(weight::SEMIBOLD).color(if selected { theme::accent() } else { theme::fg() });
    widgets::text_truncated(p, pos2(r.left() + 2.0, pic.bottom() + 15.0), Align2::LEFT_CENTER, &name, r.width() - 4.0);
    if !a.author.is_empty() {
        widgets::text_truncated(p, pos2(r.left() + 2.0, pic.bottom() + 35.0), Align2::LEFT_CENTER, &Txt::new(&a.author, 12.0).color(theme::fg_3()), r.width() - 4.0);
    }
}

/// The side pane: the avatar picked and Equip, or how to pick one. Whether Sign in to VRChat was pressed.
fn side(ui: &mut Ui, cx: &mut Cx, pane: Rect, selected: Option<(PublicAvatar, Checked)>, picture: Option<TextureId>, worn: Option<&str>) -> bool {
    let snap = cx.snap;
    let p = ui.painter().clone();
    widgets::card(&p, pane, 18.0);
    let inner = pane.shrink(18.0);
    let Some((a, checked)) = selected else {
        let c = inner.center() - vec2(0.0, 30.0);
        widgets::icon(&p, c - vec2(0.0, 26.0), icons::PERSON_ARMS_SPREAD, 40.0, theme::fg_4());
        let mut job = Txt::new(tr(gallery::PICK_ONE), 13.0).color(theme::fg_3()).line_height(18.0).job(inner.width() - 20.0);
        job.halign = egui::Align::Center;
        p.galley(pos2(c.x, c.y + 10.0), p.layout_job(job), theme::fg_3());
        return false;
    };
    let pic = Rect::from_min_size(inner.min, vec2(inner.width(), inner.width() * 3.0 / 4.0));
    let radii = [theme::squircle(14.0); 4];
    match picture {
        Some(id) => orbiters_ui::paint::squircle_texture(&p, pic, radii, id, crate::avatar_gun_ui::cover_uv(pic.size(), 4.0 / 3.0), Color32::WHITE),
        None => {
            orbiters_ui::paint::fill_convex(&p, &orbiters_ui::paint::squircle_points_corners(pic, radii), |_| theme::ink_750());
            widgets::icon(&p, pic.center(), icons::USER, 44.0, theme::fg_4());
        }
    }
    let mut y = pic.bottom() + 20.0;
    widgets::text_truncated(&p, pos2(inner.left(), y), Align2::LEFT_CENTER, &Txt::new(&a.name, 19.0).weight(weight::SEMIBOLD), inner.width());
    y += 22.0;
    if !a.author.is_empty() {
        widgets::text_truncated(&p, pos2(inner.left(), y), Align2::LEFT_CENTER, &Txt::new(fill(tr(gallery::BY), &[("author", &a.author)]), 13.0).color(theme::fg_3()), inner.width());
        y += 24.0;
    }
    // Each platform with its rank.
    let mut x = inner.left();
    for platform in Platform::ALL.into_iter().filter(|q| a.platforms.has(*q)) {
        let words = match a.performance.of(platform) {
            Some(rank) => format!("{} · {}", platform_name(platform), rank_name(rank)),
            None => platform_name(platform).to_string(),
        };
        let t = Txt::new(words, 12.0).weight(weight::MEDIUM);
        let w = widgets::text_size(ui, &t).x + if a.performance.of(platform).is_some() { 30.0 } else { 18.0 };
        if x + w > inner.right() {
            x = inner.left();
            y += 28.0;
        }
        let chip = Rect::from_min_size(pos2(x, y - 2.0), vec2(w, 24.0));
        p.rect_filled(chip, theme::radius(12.0), theme::white(0.06));
        let mut tx = chip.left() + 9.0;
        if let Some(rank) = a.performance.of(platform) {
            p.circle_filled(pos2(chip.left() + 12.0, chip.center().y), 4.0, rank_colour(rank));
            tx += 12.0;
        }
        widgets::text(&p, pos2(tx, chip.center().y), Align2::LEFT_CENTER, &t);
        x += w + 6.0;
    }
    if a.platforms.known() {
        y += 32.0;
    }
    // Equip, its state, then the rest of what is known.
    let view = gallery::equip_view(snap, &a.id, &checked, worn);
    let mut clicked_sign_in = false;
    if !view.hidden {
        let equip_rect = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 40.0));
        if Button::new(view.label).icon(view.glyph).variant(Variant::Primary).enabled(view.enabled).id_salt("public-avatar-equip").show_at(ui, equip_rect).clicked() && view.enabled {
            cx.ctl.public_avatars(equip::Command::Equip { id: a.id.clone(), name: a.name.clone() });
        }
        y = equip_rect.bottom() + 12.0;
    }
    if let Some((words, warn)) = view.line {
        let colour = if warn { theme::WARN } else { theme::fg_3() };
        let galley = p.layout_job(Txt::new(words, 12.5).color(colour).line_height(17.0).job(inner.width()));
        let h = galley.size().y;
        p.galley(pos2(inner.left(), y), galley, colour);
        y += h + 10.0;
        if view.sign_in {
            let b = Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Secondary).size(Size::Sm).id_salt("public-avatar-sign-in");
            let w = b.desired_width(ui);
            clicked_sign_in = b.show_at(ui, Rect::from_min_size(pos2(inner.left(), y), vec2(w, 32.0))).clicked();
            y += 42.0;
        }
    }
    // The description, in the room left above the source line.
    let foot = inner.bottom() - 18.0;
    if !a.description.is_empty() && foot - y > 36.0 {
        let mut job = Txt::new(&a.description, 12.5).color(theme::fg_2()).line_height(17.0).job(inner.width());
        job.wrap.max_rows = (((foot - y - 10.0) / 17.0).floor() as usize).max(1);
        let galley = p.layout_job(job);
        p.galley(pos2(inner.left(), y), galley, theme::fg_2());
    }
    if !a.source.is_empty() {
        widgets::text_truncated(&p, pos2(inner.left(), inner.bottom() - 6.0), Align2::LEFT_CENTER, &Txt::new(fill(tr(gallery::FROM), &[("source", &a.source)]), 11.5).color(theme::fg_4()), inner.width());
    }
    clicked_sign_in
}
