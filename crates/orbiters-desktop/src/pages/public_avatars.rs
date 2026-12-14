//! Public Avatars in the window (batch 1201 E, `docs/public-avatars.md`): opened from Home's "N4N0's features", in Home's
//! place, Escape or its caption back to Home. A search field, the order, and the filters (platforms, rank, last upload,
//! style, impostor, maker) over the gallery (`crate::public_avatars`: what the avatar databases find, a maker's avatars,
//! VRChat's featured avatars, the avatars worn, the account's favourites), its cards in one scrolling grid that runs to
//! the window's foot, and beside it the avatar picked: its VRChat picture, who made it (pressed: their avatars), Equip, which
//! puts it on in VRChat on this press only (controller/public_avatars.rs), and under them all VRChat says of it (its builds
//! with their ranks and sizes, dates, upload count, styles, tags, credits, listing) in a column of its own that scrolls
//! beside the grid, never inside it. Every text here was written by other people: shown, never acted on.

use super::Cx;
use crate::controller::public_avatars as equip;
use crate::controller::vrchat_data::Scope;
use crate::public_avatars::{self as gallery, Checked, Gallery, Kind, Load, Staged};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, TextureId, Ui, UiBuilder};
use orbiters_core::avatar_search::{Author, Details, Platform, PublicAvatar, Rank, Sort};
use orbiters_i18n::{fill, mark, tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Chip, SegOption, Size, Variant};

/// The narrowest card, the room under its picture.
const CARD_MIN: f32 = 150.0;
const CARD_BODY: f32 = 50.0;
/// Room left under the grid's last row, so its foot is never cut by the window's edge.
const GRID_FOOT: f32 = 32.0;

pub const ANY_STYLE: &str = mark("Any style");
pub const IMPOSTOR: &str = mark("Has an impostor");
pub const CLEAR_FILTERS: &str = mark("Clear filters");
// Batch 1216 [15]: VRChat's avatar favourites.
pub const ADD_FAVORITE: &str = mark("Add to favorites");
pub const IN_FAVORITES: &str = mark("In {group}");
pub const FAVORITE_SAVING: &str = mark("Saving…");
pub const FAVORITE_READING: &str = mark("Reading your favorites…");
pub const FAVORITE_ADD_TO: &str = mark("Add to {group}");
pub const FAVORITE_REMOVE: &str = mark("Remove from {group}");
pub const FAVORITE_FULL: &str = mark("List full");
pub const FAVORITE_VRC_PLUS: &str = mark("Needs VRC+");
pub const FAVORITE_COUNT: &str = mark("{held} of {most}");
pub const FAVORITES_REFRESH: &str = mark("Read your favorites again");

#[derive(Default)]
pub struct State {
    gallery: Gallery,
    pictures: Option<crate::worlds::Pictures>,
    /// Made-up pictures by avatar (the screenshot review).
    staged: std::collections::HashMap<String, egui::TextureHandle>,
    /// The avatar favourites were asked for this VRChat account, and when (batch 1216 [15]).
    favorites_asked: Option<(String, std::time::Instant)>,
    /// The last star press said (a toast once).
    favorite_said: u64,
}

impl State {
    /// The screenshot review's made-up gallery and pictures.
    pub fn stage(&mut self, ctx: &egui::Context, staged: Staged, pictures: &dyn Fn(usize) -> egui::ColorImage) {
        self.staged.clear();
        let sections = [&staged.found, &staged.featured, &staged.worn, &staged.favorites];
        let all = sections.into_iter().flatten().flat_map(|s| s.avatars.iter()).chain(staged.author.iter().flat_map(|(_, s)| s.avatars.iter()));
        for (i, a) in all.enumerate() {
            if i % 6 != 5 && !self.staged.contains_key(&a.id) {
                self.staged.insert(a.id.clone(), ctx.load_texture("public-avatar-stand-in", pictures(i), egui::TextureOptions::LINEAR));
            }
        }
        self.gallery.stand_in(staged);
    }

    /// Drops the GPU picture loader and its decoded textures while Public Avatars is closed (disk cache keeps them fast to reopen).
    #[cfg(target_os = "macos")]
    pub fn release_pictures(&mut self) {
        self.pictures = None;
    }
}

// Drawn the same way by the overlay's sheet: below both (`layers`).
pub use crate::public_avatars::{
    platform_name, rank_colour, rank_name, sort_name, when, within_name, ANY_TIME, MAKER_HINT, SORT_CREATED, SORT_LISTED, SORT_NAME, SORT_UPDATED,
    WITHIN, WITHIN_MONTH, WITHIN_YEAR,
};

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
    // The account's avatar favourites: read once when the page shows (the service keeps them five minutes), never per card.
    let fav_user = snap.vrchat_login.user.as_ref().filter(|_| snap.vrchat_login.allowed).map(|u| u.id.clone());
    if let Some(user) = &fav_user {
        if state.favorites_asked.as_ref().is_none_or(|(who, at)| who != user || at.elapsed() > std::time::Duration::from_secs(300)) {
            state.favorites_asked = Some((user.clone(), std::time::Instant::now()));
            cx.ctl.public_avatars(equip::Command::FavoritesRead { force: false });
        }
    }
    if let Some(said) = snap.public_avatars.favorites.said.as_ref().filter(|s| s.id > state.favorite_said) {
        let first = state.favorite_said == 0 && said.id > 0 && state.favorites_asked.is_none();
        state.favorite_said = said.id;
        if !first {
            cx.toasts.push(&ctx, if said.failed { orbiters_ui::toast::Kind::Warning } else { orbiters_ui::toast::Kind::Success }, said.words.clone());
            if !said.failed {
                // What "Your favorites" lists changed with it.
                state.gallery.favorites_again(cx.ctl, snap);
            }
        }
    }
    let full = ui.max_rect();
    // The page runs to the window's foot: the grid scrolls on under it rather than stopping short of it.
    let area = Rect::from_min_max(pos2(full.left() + 32.0, full.top() + cx.top + 8.0), pos2(full.right() - 32.0, full.bottom()));

    // The heading: back to Home, the title, what it is.
    let head = Rect::from_min_size(area.min, vec2(area.width(), 100.0));
    {
        let back = Button::new(tr("Home")).icon(icons::ARROW_LEFT).variant(Variant::Ghost).size(Size::Sm).hint(tr("Back to Home")).id_salt("public-avatars-back");
        let w = back.desired_width(ui);
        let link = Rect::from_min_size(head.min, vec2(w, 32.0));
        widgets::note_control(&ctx, tr("Back to Home"), link, true);
        if widgets::activated(&back.show_at(ui, link)) {
            out = Some(Out::Home);
        }
        super::heading_in(
            ui,
            Rect::from_min_max(pos2(head.left(), head.top() + 44.0), head.max),
            tr(gallery::TITLE),
            Some(tr(gallery::SUB)),
            head.width() * 0.8,
        );
    }

    // The search field and the order on a row; the filters as chips under them, as many rows as they need.
    let bar_top = head.bottom() + 12.0;
    let search_w = (area.width() * 0.42).clamp(220.0, 460.0);
    let mut query = state.gallery.query().to_string();
    let mut filters = state.gallery.filters.clone();
    let mut enter = false;
    let styles = state.gallery.styles();
    let filters_h;
    {
        let mut bar = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(area.left(), bar_top), vec2(area.width(), 140.0))).id_salt("public-avatars-bar"));
        let ui = &mut bar;
        let field = widgets::search_field_clearable(ui, "public-avatars-search", &mut query, tr(gallery::SEARCH_HINT), search_w);
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            enter = true;
        }
        let sorts: Vec<SegOption<'_, Sort>> = Sort::ALL.iter().map(|s| SegOption::new(*s, sort_name(*s))).collect();
        let sw = widgets::segmented_width(ui, &sorts, true);
        if search_w + 16.0 + sw <= area.width() {
            let mut row = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(area.right() - sw - 4.0, bar_top + 2.0), vec2(sw + 4.0, 36.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
            widgets::segmented(&mut row, "public-avatars-sort", &mut filters.sort, &sorts, true);
        }
        filters_h = filter_chips(ui, Rect::from_min_size(pos2(area.left(), bar_top + 50.0), vec2(area.width(), 80.0)), &mut filters, &styles);
    }
    state.gallery.set_query(&query);
    if enter {
        state.gallery.search_now();
    }
    let author_now = filters.author.clone();
    state.gallery.filters = filters;
    state.gallery.set_author(author_now);

    // The grid, and beside it the avatar picked.
    let top = bar_top + 50.0 + filters_h + 14.0;
    let pane_w = (area.width() * 0.33).clamp(290.0, 380.0);
    let grid = Rect::from_min_max(pos2(area.left(), top), pos2(area.right() - pane_w - 24.0, area.bottom()));
    let pane = Rect::from_min_max(pos2(grid.right() + 24.0, top), pos2(area.right(), full.bottom() - 20.0));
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
    let mut maker = None;
    let mut more = None;
    let mut retry = false;
    let mut sign_in = false;
    let mut fav_commands: Vec<equip::Command> = Vec::new();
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
                Kind::Author => icons::USER_CIRCLE,
                Kind::Featured => icons::SPARKLE,
                Kind::Worn => icons::PERSON_ARMS_SPREAD,
                Kind::Favorites => icons::STAR,
            };
            let title = match (section.kind, state.gallery.by_author()) {
                (Kind::Author, Some(a)) => fill(tr(gallery::BY_MAKER), &[("author", &a.name)]),
                _ => section.kind.title().to_string(),
            };
            widgets::section_header(ui, glyph, &title, (!count.is_empty()).then_some(count.as_str()));
            if let Some(note) = &section.note {
                note_line(ui, width, note, icons::INFO);
            }
            let filtered = section.avatars.is_empty() && state.gallery.filtered(section.kind);
            match &section.load {
                Load::Off(why) => {
                    note_line(ui, width, why, icons::LOCK_SIMPLE);
                    if section.kind != Kind::Found && snap.vrchat_login.user.is_none() && snap.vrchat_login.allowed && Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Secondary).size(Size::Sm).id_salt(("public-avatars-sign-in", section.kind as u8)).show(ui).clicked() {
                        sign_in = true;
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
                    let cols = orbiters_ui::layout::columns(width, CARD_MIN, super::gallery_layout::GAP).0;
                    let (rects, h) = super::gallery_layout::grid_shaped(cols, width, CARD_MIN, 4.0 / 3.0, CARD_BODY);
                    let (at, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
                    for r in rects {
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
                let pic = Rect::from_min_size(r.min, vec2(r.width(), r.width() * 3.0 / 4.0));
                // The maker's line is its own button: their avatars.
                let by = Rect::from_min_max(pos2(r.left(), pic.bottom() + 26.0), pos2(r.right(), r.bottom()));
                let card_id = Id::unique(("public-avatar", section.kind as u8, &a.id));
                let resp = ui.interact(Rect::from_min_max(r.min, pos2(r.right(), by.top())), card_id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                widgets::note_control(&ctx, &a.name, r, true);
                let by_resp = (!a.author.is_empty()).then(|| ui.interact(by, card_id.with("by"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr(MAKER_HINT)));
                let selected = state.gallery.selected_id() == Some(a.id.as_str());
                let star = snap.public_avatars.favorites.star(fav_user.as_deref(), &a.id);
                card(ui, r, a, picture(a), resp.hovered(), by_resp.as_ref().is_some_and(|b| b.hovered()), selected, worn.as_deref() == Some(a.id.as_str()), matches!(star, equip::Star::On { .. }));
                if widgets::activated(&resp) {
                    pressed = Some(a.id.clone());
                }
                // Right press: VRChat's favourites (batch 1216 [15]).
                if fav_user.is_some() {
                    if let Some(row) = orbiters_ui::popup::context_menu(ui, &resp, "favorite", || favorite_rows(&snap.public_avatars.favorites, &star), |row| row.item()) {
                        fav_commands.extend(row.command(a));
                    }
                }
                if by_resp.as_ref().is_some_and(widgets::activated) {
                    maker = Some(Author { id: a.author_id.clone(), name: a.author.clone() });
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
        // The last row stands clear of the window's foot.
        ui.add_space(GRID_FOOT);
    });
    drop(list);
    for command in fav_commands {
        cx.ctl.public_avatars(command);
    }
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
    match side(ui, cx, pane, selected, pic, worn.as_deref()) {
        Side::SignIn => sign_in = true,
        Side::Maker(a) => maker = Some(a),
        Side::Nothing => {}
    }
    if let Some(a) = maker {
        state.gallery.set_author(Some(a));
    }
    if sign_in {
        cx.go = Some(super::Go::VrchatAccount);
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.memory(|m| m.focused().is_some()) {
        out = Some(Out::Home);
    }
    out
}

/// The filters as chips in rows across `rect`: each platform, the rank, the last upload, the style, the impostor, the
/// maker picked (× takes it off), and Clear filters once any is set. Their height.
fn filter_chips(ui: &mut Ui, rect: Rect, filters: &mut orbiters_core::avatar_search::Filters, styles: &[String]) -> f32 {
    #[derive(Clone)]
    enum C {
        Platform(Platform),
        Rank,
        Within,
        Style,
        Impostor,
        Maker,
        Clear,
    }
    let rank_words = filters.at_least.map_or_else(|| tr(gallery::ANY_RANK).to_string(), |r| fill(tr(mark("{rank} or better")), &[("rank", &rank_name(r))]));
    let style_words = filters.style.clone().unwrap_or_else(|| tr(ANY_STYLE).to_string());
    let maker_words = filters.author.as_ref().map(|a| fill(tr(gallery::BY_MAKER), &[("author", &a.name)])).unwrap_or_default();
    let mut chips: Vec<(C, Chip<'_>)> = Platform::ALL.iter().map(|p| (C::Platform(*p), Chip::new(platform_name(*p)).icon(icons::DESKTOP).selected(filters.platforms.has(*p)))).collect();
    chips.push((C::Rank, Chip::new(&rank_words).icon(icons::GAUGE).selected(filters.at_least.is_some())));
    chips.push((C::Within, Chip::new(within_name(filters.updated_within)).icon(icons::CLOCK).selected(filters.updated_within.is_some())));
    if !styles.is_empty() || filters.style.is_some() {
        chips.push((C::Style, Chip::new(&style_words).icon(icons::SPARKLE).selected(filters.style.is_some())));
    }
    chips.push((C::Impostor, Chip::new(tr(IMPOSTOR)).icon(icons::USER).selected(filters.impostor)));
    if filters.author.is_some() {
        chips.push((C::Maker, Chip::new(&maker_words).icon(icons::USER_CIRCLE).selected(true).removable(true)));
    }
    if filters.set() > 0 {
        chips.push((C::Clear, Chip::new(tr(CLEAR_FILTERS)).icon(icons::X)));
    }
    let widths: Vec<f32> = chips.iter().map(|(_, c)| c.width(ui)).collect();
    let (places, h) = widgets::flow(&widths, rect.width(), 32.0, 8.0);
    let mut hit = None;
    for (i, ((what, chip), at)) in chips.into_iter().zip(places).enumerate() {
        let r = Rect::from_min_size(rect.min + at, vec2(widths[i], 32.0));
        let resp = chip.id_salt(("public-avatars-chip", i)).show_at(ui, r);
        if resp.pressed || resp.removed {
            hit = Some((what, resp.removed));
        }
    }
    match hit {
        Some((C::Platform(p), _)) => {
            let on = !filters.platforms.has(p);
            match p {
                Platform::Pc => filters.platforms.pc = on,
                Platform::Android => filters.platforms.android = on,
                Platform::Ios => filters.platforms.ios = on,
            }
        }
        Some((C::Rank, _)) => filters.at_least = RANKS[(RANKS.iter().position(|r| *r == filters.at_least).unwrap_or(0) + 1) % RANKS.len()],
        Some((C::Within, _)) => filters.updated_within = WITHIN[(WITHIN.iter().position(|w| *w == filters.updated_within).unwrap_or(0) + 1) % WITHIN.len()],
        Some((C::Style, _)) => {
            let at = filters.style.as_ref().and_then(|s| styles.iter().position(|t| t.eq_ignore_ascii_case(s)));
            filters.style = match at {
                None if filters.style.is_none() => styles.first().cloned(),
                None => None,
                Some(i) => styles.get(i + 1).cloned(),
            };
        }
        Some((C::Impostor, _)) => filters.impostor = !filters.impostor,
        Some((C::Maker, _)) => filters.author = None,
        Some((C::Clear, _)) => *filters = orbiters_core::avatar_search::Filters { sort: filters.sort, ..Default::default() },
        None => {}
    }
    h
}

/// A line said in a list: its icon and words, wrapped.
fn note_line(ui: &mut Ui, width: f32, words: &str, glyph: &str) {
    let job = Txt::new(words, 13.0).color(theme::fg_3()).line_height(18.0).job(width - 30.0);
    let galley = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(vec2(width, galley.size().y.max(18.0)), Sense::hover());
    widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.0), glyph, 14.0, theme::fg_4());
    ui.painter().galley(pos2(r.left() + 26.0, r.top()), galley, theme::fg_3());
}

/// A card: the picture, its name, who made it (lit under the pointer: their avatars), and its platforms; ringed while
/// picked, its mark while worn.
#[allow(clippy::too_many_arguments)]
fn card(ui: &Ui, r: Rect, a: &PublicAvatar, picture: Option<TextureId>, hovered: bool, maker_hovered: bool, selected: bool, worn: bool, favorite: bool) {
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
    // In the account's VRChat favourites.
    if favorite {
        let badge = pos2(pic.left() + 16.0, pic.top() + 16.0);
        p.circle_filled(badge, 12.0, Color32::from_black_alpha(150));
        widgets::icon_fill(p, badge, icons::STAR, 14.0, theme::WARN);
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
        let ink = if maker_hovered { theme::accent() } else { theme::fg_3() };
        let at = widgets::text_truncated(p, pos2(r.left() + 2.0, pic.bottom() + 35.0), Align2::LEFT_CENTER, &Txt::new(&a.author, 12.0).color(ink), r.width() - 4.0);
        if maker_hovered {
            p.line_segment([pos2(at.left(), at.bottom() + 1.0), pos2(at.right(), at.bottom() + 1.0)], egui::Stroke::new(1.0, ink));
        }
    }
}

/// A row of the favourites' list (the side pane's button, a card's right press).
enum FavoriteRow {
    /// Put in the group of this tag; its name and what it holds; why it takes nothing (full, VRC+), if so.
    Add { tag: String, label: String, detail: String, refused: bool },
    Remove { label: String },
    /// Said while the favourites are being read, or could not be.
    Note(String),
}

impl FavoriteRow {
    fn item(&self) -> orbiters_ui::popup::Item<'_> {
        use orbiters_ui::popup::Item;
        match self {
            FavoriteRow::Add { label, detail, refused, .. } => {
                let item = Item::new(label).icon(icons::STAR).detail(detail);
                if *refused {
                    item.disabled()
                } else {
                    item
                }
            }
            FavoriteRow::Remove { label } => Item::new(label).icon(icons::TRASH).danger(),
            FavoriteRow::Note(words) => Item::new(words).disabled(),
        }
    }

    fn command(&self, a: &PublicAvatar) -> Option<equip::Command> {
        match self {
            FavoriteRow::Add { tag, refused: false, .. } => Some(equip::Command::Favorite { avatar: a.id.clone(), name: a.name.clone(), group: Some(tag.clone()), on: true }),
            FavoriteRow::Remove { .. } => Some(equip::Command::Favorite { avatar: a.id.clone(), name: a.name.clone(), group: None, on: false }),
            _ => None,
        }
    }
}

/// What the favourites' list offers for an avatar of star `star`: taken out of its group, or put in one of the groups (a full
/// one, or one that needs VRC+ again, said and not pressable); while they are read, that.
fn favorite_rows(f: &equip::Favorites, star: &equip::Star) -> Vec<FavoriteRow> {
    match star {
        equip::Star::On { name, .. } => vec![FavoriteRow::Remove { label: fill(tr(FAVORITE_REMOVE), &[("group", name)]) }],
        equip::Star::Busy => Vec::new(),
        _ if f.groups.is_empty() => vec![FavoriteRow::Note(f.failed.clone().unwrap_or_else(|| tr(FAVORITE_READING).to_string()))],
        _ => f
            .groups
            .iter()
            .map(|g| {
                let held = f.held(&g.tag);
                let detail = if !g.usable {
                    tr(FAVORITE_VRC_PLUS).to_string()
                } else if held >= f.per_group {
                    tr(FAVORITE_FULL).to_string()
                } else {
                    fill(tr(FAVORITE_COUNT), &[("held", &held), ("most", &f.per_group)])
                };
                FavoriteRow::Add { tag: g.tag.clone(), label: fill(tr(FAVORITE_ADD_TO), &[("group", &g.name)]), detail, refused: !f.has_room(&g.tag) }
            })
            .collect(),
    }
}

/// What a press in the side pane asks.
enum Side {
    Nothing,
    SignIn,
    Maker(Author),
}

/// The side pane: the avatar picked (its picture, name, maker, Equip on top; all VRChat says of it under them, in a column
/// that scrolls by itself), or how to pick one.
fn side(ui: &mut Ui, cx: &mut Cx, pane: Rect, selected: Option<(PublicAvatar, Checked)>, picture: Option<TextureId>, worn: Option<&str>) -> Side {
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
        return Side::Nothing;
    };
    let mut asked = Side::Nothing;
    // The picture: as wide as the pane, no taller than a third of it (the details keep room on a short window).
    let pic_h = (inner.width() * 0.75).min(inner.height() * 0.34).max(120.0);
    let pic = Rect::from_min_size(inner.min, vec2(inner.width(), pic_h));
    let radii = [theme::squircle(14.0); 4];
    match picture {
        Some(id) => orbiters_ui::paint::squircle_texture(&p, pic, radii, id, crate::avatar_gun_ui::cover_uv(pic.size(), pic.width() / pic.height()), Color32::WHITE),
        None => {
            orbiters_ui::paint::fill_convex(&p, &orbiters_ui::paint::squircle_points_corners(pic, radii), |_| theme::ink_750());
            widgets::icon(&p, pic.center(), icons::USER, 44.0, theme::fg_4());
        }
    }
    let mut y = pic.bottom() + 20.0;
    widgets::text_truncated(&p, pos2(inner.left(), y), Align2::LEFT_CENTER, &Txt::new(&a.name, 19.0).weight(weight::SEMIBOLD), inner.width());
    y += 22.0;
    if !a.author.is_empty() {
        // The maker: pressed, their avatars.
        let words = fill(tr(gallery::BY), &[("author", &a.author)]);
        let t = Txt::new(&words, 13.0);
        let w = widgets::text_size(ui, &t).x.min(inner.width());
        let r = Rect::from_min_size(pos2(inner.left(), y - 10.0), vec2(w, 20.0));
        let resp = ui.interact(r, Id::unique(("public-avatar-maker", &a.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr(MAKER_HINT));
        widgets::note_control(&ui.ctx().clone(), &words, r, true);
        let ink = if resp.hovered() { theme::accent() } else { theme::fg_3() };
        let at = widgets::text_truncated(&p, pos2(inner.left(), y), Align2::LEFT_CENTER, &t.color(ink), inner.width());
        p.line_segment([pos2(at.left(), at.bottom() + 1.0), pos2(at.right(), at.bottom() + 1.0)], egui::Stroke::new(1.0, theme::alpha(ink, 0.6)));
        if widgets::activated(&resp) {
            asked = Side::Maker(Author { id: a.author_id.clone(), name: a.author.clone() });
        }
        y += 22.0;
    }
    // Equip, and what it says.
    let view = gallery::equip_view(snap, &a.id, &checked, worn);
    if !view.hidden {
        let equip_rect = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 40.0));
        if Button::new(view.label).icon(view.glyph).variant(Variant::Primary).enabled(view.enabled).id_salt("public-avatar-equip").show_at(ui, equip_rect).clicked() && view.enabled {
            match view.press {
                gallery::EquipPress::Equip => cx.ctl.public_avatars(equip::Command::Equip { id: a.id.clone(), name: a.name.clone() }),
                gallery::EquipPress::SignIn => asked = Side::SignIn,
            }
        }
        y = equip_rect.bottom() + 10.0;
    }
    if let Some((words, warn)) = view.line {
        let colour = if warn { theme::WARN } else { theme::fg_3() };
        let galley = p.layout_job(Txt::new(words, 12.5).color(colour).line_height(17.0).job(inner.width()));
        let h = galley.size().y;
        p.galley(pos2(inner.left(), y), galley, colour);
        y += h + 8.0;
        if view.sign_in {
            let b = Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Secondary).size(Size::Sm).id_salt("public-avatar-sign-in");
            let w = b.desired_width(ui);
            if b.show_at(ui, Rect::from_min_size(pos2(inner.left(), y), vec2(w, 32.0))).clicked() {
                asked = Side::SignIn;
            }
            y += 40.0;
        }
    }
    // Undo: the avatar worn before put back (batch 1216 [14]).
    if let Some(words) = &view.undo {
        let b = Button::new(words).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).id_salt("public-avatar-undo");
        let w = b.desired_width(ui).min(inner.width());
        if b.show_at(ui, Rect::from_min_size(pos2(inner.left(), y), vec2(w, 32.0))).clicked() {
            cx.ctl.public_avatars(equip::Command::Undo);
        }
        y += 40.0;
    }
    // VRChat's favourites (batch 1216 [15]): whether it is one, put in a list (each with what it holds), taken out.
    let fav_user = snap.vrchat_login.user.as_ref().filter(|_| snap.vrchat_login.allowed).map(|u| u.id.clone());
    if fav_user.is_some() && !view.hidden {
        let favorites = &snap.public_avatars.favorites;
        let star = favorites.star(fav_user.as_deref(), &a.id);
        let (label, enabled) = match &star {
            equip::Star::On { name, .. } => (fill(tr(IN_FAVORITES), &[("group", name)]), true),
            equip::Star::Busy => (tr(FAVORITE_SAVING).to_string(), false),
            _ => (tr(ADD_FAVORITE).to_string(), true),
        };
        let refresh = 32.0;
        let row = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width() - refresh - 8.0, 32.0));
        let b = Button::new(&label).icon(icons::STAR).variant(Variant::Secondary).size(Size::Sm).enabled(enabled).id_salt(("public-avatar-favorite", &a.id));
        let desired = b.desired_width(ui);
        let w = desired.min(row.width());
        let at = Rect::from_min_size(row.min, vec2(w, 32.0));
        let resp = b.show_at(ui, at);
        if matches!(star, equip::Star::On { .. }) {
            // Filled in, as the worlds' star: over the button's own, where the button centres its icon and words (a small
            // button's padding 14, its icon 14).
            let icon_x = at.center().x - (desired - 28.0) / 2.0 + 7.0;
            widgets::icon_fill(&p, pos2(icon_x, at.center().y), icons::STAR, 14.0, theme::WARN);
        }
        let rows = favorite_rows(favorites, &star);
        let items: Vec<orbiters_ui::popup::Item<'_>> = rows.iter().map(|r| r.item()).collect();
        let width = orbiters_ui::popup::list_width(ui, &items).max(w);
        if let Some(i) = orbiters_ui::popup::list_from(&ui.ctx().clone(), Id::new(("public-avatar-favorite-list", &a.id)), at, resp.clicked() && enabled, &items, None, width) {
            if let Some(command) = rows.get(i).and_then(|r| r.command(&a)) {
                cx.ctl.public_avatars(command);
            }
        }
        let again = Rect::from_min_size(pos2(at.right() + 8.0, y), vec2(refresh, 32.0));
        let reading = favorites.reading;
        if widgets::IconButton::new(if reading { icons::CIRCLE_NOTCH } else { icons::ARROW_CLOCKWISE }, tr(FAVORITES_REFRESH)).show_at(ui, again).clicked() && !reading {
            cx.ctl.public_avatars(equip::Command::FavoritesRead { force: true });
        }
        y += 40.0;
    }
    p.line_segment([pos2(inner.left(), y + 2.0), pos2(inner.right(), y + 2.0)], egui::Stroke::new(1.0, theme::white(0.06)));
    // All VRChat says of it, in a column of its own: it scrolls beside the grid, never inside it.
    let column = Rect::from_min_max(pos2(inner.left(), y + 8.0), inner.max);
    let details = match &checked {
        Checked::Public(d) => Some(d.as_ref().clone()),
        _ => None,
    };
    let mut col = ui.new_child(UiBuilder::new().max_rect(column).id_salt("public-avatar-details"));
    egui::ScrollArea::vertical().id_salt(("public-avatar-details", &a.id)).auto_shrink([false, false]).show(&mut col, |ui| {
        let w = ui.available_width() - 10.0;
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
        details_column(ui, w, &a, details.as_ref(), &checked);
        ui.add_space(12.0);
    });
    asked
}

/// A paragraph in the details column.
fn para(ui: &mut Ui, w: f32, words: &str, size: f32, colour: Color32) {
    if words.trim().is_empty() {
        return;
    }
    let galley = ui.painter().layout_job(Txt::new(words, size).color(colour).line_height(size + 5.0).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
    ui.painter().galley(r.min, galley, colour);
}

/// A titled part of the details column.
fn heading(ui: &mut Ui, w: f32, words: &str) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    widgets::text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &Txt::caps(words));
}

/// Words as small pills in rows (tags, styles): shown, never pressed.
fn pills(ui: &mut Ui, w: f32, words: &[String], warn: bool) {
    if words.is_empty() {
        return;
    }
    let txts: Vec<Txt> = words.iter().map(|t| Txt::new(t, 11.5).weight(weight::MEDIUM).color(if warn { theme::WARN } else { theme::fg_2() })).collect();
    let widths: Vec<f32> = txts.iter().map(|t| (widgets::text_size(ui, t).x + 16.0).min(w)).collect();
    let (places, h) = widgets::flow(&widths, w, 22.0, 6.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    for ((t, at), width) in txts.into_iter().zip(places).zip(widths) {
        let chip = Rect::from_min_size(r.min + at, vec2(width, 22.0));
        ui.painter().rect_filled(chip, theme::radius(11.0), if warn { theme::alpha(theme::WARN, 0.12) } else { theme::white(0.06) });
        widgets::text_truncated(ui.painter(), pos2(chip.left() + 8.0, chip.center().y), Align2::LEFT_CENTER, &t, width - 14.0);
    }
}

/// A label and its value, on one line (the value wraps under when long).
fn row(ui: &mut Ui, w: f32, label: &str, value: &str) {
    if value.trim().is_empty() {
        return;
    }
    let label_w = (w * 0.42).min(140.0);
    let galley = ui.painter().layout_job(Txt::new(value, 12.5).color(theme::fg()).line_height(17.0).job(w - label_w));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(17.0)), Sense::hover());
    widgets::text_truncated(ui.painter(), pos2(r.left(), r.top() + 8.5), Align2::LEFT_CENTER, &Txt::new(label, 12.5).color(theme::fg_3()), label_w - 8.0);
    ui.painter().galley(pos2(r.left() + label_w, r.top()), galley, theme::fg());
}

/// A size in bytes, as people read sizes.
fn size(n: u64) -> String {
    orbiters_ui::format::bytes(n as f64)
}

/// The details column: what the list said, then all VRChat says once it answered (its builds first: what a player loads).
fn details_column(ui: &mut Ui, w: f32, a: &PublicAvatar, d: Option<&Details>, checked: &Checked) {
    // Each platform with its rank, from the list until VRChat says its builds.
    if d.is_none() {
        let words: Vec<String> = Platform::ALL.into_iter().filter(|q| a.platforms.has(*q)).map(|q| a.performance.of(q).map_or_else(|| platform_name(q).to_string(), |r| format!("{} · {}", platform_name(q), rank_name(r)))).collect();
        pills(ui, w, &words, false);
        para(ui, w, &a.description, 12.5, theme::fg_2());
        if *checked == Checked::Checking {
            para(ui, w, tr(gallery::CHECKING), 12.0, theme::fg_3());
        }
        if !a.updated.is_empty() {
            row(ui, w, tr(mark("Updated")), &when(&a.updated));
        }
        if !a.source.is_empty() {
            para(ui, w, &fill(tr(gallery::FROM), &[("source", &a.source)]), 11.5, theme::fg_4());
        }
        return;
    }
    let d = d.expect("some");
    para(ui, w, &a.description, 12.5, theme::fg_2());
    // Builds: platform, rank, sizes, counts, Unity's version.
    heading(ui, w, tr(mark("Builds")));
    for b in d.current() {
        let (rect, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
        let platform = b.platform.map_or("?", platform_name);
        let mut x = rect.left();
        if let Some(rank) = b.rank {
            ui.painter().circle_filled(pos2(x + 5.0, rect.center().y), 4.5, rank_colour(rank));
            x += 14.0;
        }
        let head = match (b.rank, b.impostor) {
            (Some(r), false) => format!("{platform} · {}", rank_name(r)),
            (None, false) => platform.to_string(),
            (_, true) => format!("{platform} · {}", tr(mark("Impostor"))),
        };
        let at = widgets::text(ui.painter(), pos2(x, rect.center().y), Align2::LEFT_CENTER, &Txt::new(&head, 13.0).weight(weight::SEMIBOLD));
        if let Some(n) = b.size {
            widgets::text_truncated(ui.painter(), pos2(at.right() + 10.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(fill(tr(mark("{size} download")), &[("size", &size(n))]), 12.5).color(theme::fg_2()), rect.right() - at.right() - 10.0);
        }
        let mut facts = Vec::new();
        if let Some(n) = b.unpacked {
            facts.push(fill(tr(mark("{size} unpacked")), &[("size", &size(n))]));
        }
        if let Some(n) = b.polygons {
            facts.push(fill(&orbiters_i18n::tr_n("{count} polygon", "{count} polygons", n), &[("count", &orbiters_ui::format::integer(n as f64))]));
        }
        if let Some(n) = b.materials {
            facts.push(fill(&orbiters_i18n::tr_n("{count} material", "{count} materials", n), &[("count", &n)]));
        }
        if let Some(n) = b.physbones {
            facts.push(fill(&orbiters_i18n::tr_n("{count} PhysBone", "{count} PhysBones", n), &[("count", &n)]));
        }
        if !b.unity_version.is_empty() {
            facts.push(fill(tr(mark("Unity {version}")), &[("version", &b.unity_version)]));
        }
        if b.size.is_none() {
            facts.push(tr(mark("size not given by VRChat")).to_string());
        }
        para(ui, w - 14.0, &facts.join(" · "), 12.0, theme::fg_3());
    }
    // About: dates, uploads, status, VRChat's spotlight.
    heading(ui, w, tr(mark("About")));
    row(ui, w, tr(mark("Updated")), &when(&a.updated));
    row(ui, w, tr(mark("Created")), &when(&a.created));
    row(ui, w, tr(mark("Version")), &d.version.to_string());
    row(ui, w, tr(mark("Release")), &if d.release_status == "public" { tr(mark("Public")).to_string() } else { d.release_status.clone() });
    if d.featured {
        row(ui, w, tr(mark("On VRChat")), tr(mark("Featured")));
    }
    if let Some(l) = &d.listing {
        let price = match (l.lowest_price, l.highest_price) {
            (Some(lo), Some(hi)) if lo != hi => fill(tr(mark("{low} to {high} credits")), &[("low", &lo), ("high", &hi)]),
            (Some(n), _) | (None, Some(n)) => fill(&orbiters_i18n::tr_n("{count} credit", "{count} credits", n.max(0) as u64), &[("count", &n)]),
            (None, None) => String::new(),
        };
        let since = when(&l.since);
        let value = [price, since].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        row(ui, w, tr(mark("Marketplace")), if value.is_empty() { tr(mark("Listed")) } else { &value });
    }
    if !d.styles.is_empty() {
        heading(ui, w, tr(mark("Styles")));
        pills(ui, w, &d.styles, false);
    }
    if !d.content_tags.is_empty() {
        heading(ui, w, tr(mark("Content warnings")));
        pills(ui, w, &d.content_tags.iter().map(|t| t.trim_start_matches("content_").replace('_', " ")).collect::<Vec<_>>(), true);
    }
    if !d.other_tags.is_empty() {
        heading(ui, w, tr(mark("Tags")));
        pills(ui, w, &d.other_tags.iter().map(|t| t.trim_start_matches("author_tag_").replace('_', " ")).collect::<Vec<_>>(), false);
    }
    if !d.acknowledgements.is_empty() {
        heading(ui, w, tr(mark("Credits")));
        para(ui, w, &d.acknowledgements, 12.0, theme::fg_2());
    }
    if !a.source.is_empty() {
        ui.add_space(4.0);
        para(ui, w, &fill(tr(gallery::FROM), &[("source", &a.source)]), 11.5, theme::fg_4());
    }
}
