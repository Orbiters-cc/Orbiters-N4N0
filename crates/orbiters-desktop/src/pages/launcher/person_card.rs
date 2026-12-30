//! The card at the left of someone's profile (batch 1239): their picture whole and at its own proportions, their icon over
//! its corner, their name on their nameplate, then who they are to the account and to VRChat, their badges, the
//! account's note, and at its foot what identifies them. It never scrolls: where the window is low it says less, step by
//! step ([`LEVELS`]), and what it leaves out is in its "…" menu.

use super::modal::{day_of, language_name, platform};
use super::{cover_uv, flying, rank_color, rank_name, status_name, Cx, State};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Ui, Vec2};
use orbiters_core::launcher::{Decoration, Friend, Profile};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::shared::{self, Fit, Picture, Wash};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{paint, widgets};

pub(super) const RADIUS: f32 = 18.0;
/// The margin of what is under the picture.
const PAD: f32 = 16.0;
const ICON: f32 = 80.0;
/// How far a frame goes beyond the icon on each side, of the icon's own side.
const FRAME: f32 = 0.15;
/// How far the icon goes down under the picture's edge.
const ICON_DROP: f32 = 34.0;
const MENU: f32 = 32.0;
const NAME_H: f32 = 44.0;
const CHIP_H: f32 = 22.0;
const BADGE: f32 = 30.0;
const FOOT_ROW: f32 = 26.0;
const ADD_NOTE_H: f32 = 32.0;
/// How strongly an effect shows under what is written (whole over the picture).
const EFFECT_UNDER_WORDS: f32 = 0.4;
/// The strip in the picture's place for someone without one: their colour, room for the icon.
const NO_PICTURE_H: f32 = 84.0;

/// Whose card it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Who {
    /// The account's own.
    Own,
    Friend,
    /// Someone who is no friend, by what VRChat says of them: where they are and their status are not the account's to see.
    Known,
    /// Someone met in a room, only the name known.
    Met,
}

impl Who {
    pub(super) fn stranger(self) -> bool {
        matches!(self, Who::Known | Who::Met)
    }
}

/// How much the card says, the most first.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Level {
    /// Of the picture's own height.
    picture: f32,
    status: usize,
    badge_rows: usize,
    note: usize,
    /// Their ID (in the "…" menu too).
    id: bool,
}

const LEVELS: [Level; 6] = [
    Level { picture: 1.0, status: 2, badge_rows: 2, note: 3, id: true },
    Level { picture: 0.88, status: 2, badge_rows: 2, note: 2, id: true },
    Level { picture: 0.76, status: 2, badge_rows: 1, note: 1, id: true },
    Level { picture: 0.66, status: 1, badge_rows: 1, note: 1, id: true },
    Level { picture: 0.66, status: 1, badge_rows: 1, note: 1, id: false },
    Level { picture: 0.45, status: 1, badge_rows: 1, note: 1, id: false },
];

/// The height of the picture at its own proportions in a card `width` wide: whole between a square and as wide as a
/// strip; one taller than a square is cut to it.
fn picture_height(size: Vec2, width: f32) -> f32 {
    if size.x <= 0.0 || size.y <= 0.0 {
        return width * 0.75;
    }
    (width * size.y / size.x).clamp(NO_PICTURE_H, width)
}

/// Up to `rows` lines of `txt` in `width`, cut with an ellipsis.
fn lines(ui: &Ui, txt: &Txt, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = txt.job(width);
    job.wrap.max_rows = rows;
    ui.painter().layout_job(job)
}

/// A small tag of the card.
struct Tag {
    glyph: Option<&'static str>,
    text: String,
    ink: Color32,
    fill: Color32,
}

impl Tag {
    fn txt(&self) -> Txt {
        Txt::new(&self.text, 11.5).weight(weight::SEMIBOLD).color(self.ink)
    }

    fn width(&self, ui: &Ui) -> f32 {
        widgets::text_size(ui, &self.txt()).x + if self.glyph.is_some() { 34.0 } else { 18.0 }
    }
}

fn tags(profile: &Profile, who: Who) -> Vec<Tag> {
    let mut out = Vec::new();
    if who == Who::Met {
        return out;
    }
    let look = &profile.friend.look;
    let rank = rank_color(look.rank);
    out.push(Tag { glyph: None, text: rank_name(look.rank).into(), ink: rank, fill: theme::alpha(rank, 0.14) });
    if profile.adult {
        // (As VRChat writes it, in every language.)
        out.push(Tag { glyph: None, text: "18+".into(), ink: theme::fg(), fill: theme::white(0.1) }); // i18n: not shown (a mark)
    }
    if look.supporter {
        out.push(Tag { glyph: None, text: "VRC+".into(), ink: orbiters_ui::retro::kind(theme::WARN), fill: theme::alpha(orbiters_ui::retro::kind(theme::WARN), 0.14) });
    }
    if let Some((glyph, name)) = platform(profile.friend.platform) {
        out.push(Tag { glyph: Some(glyph), text: name.into(), ink: theme::fg_2(), fill: theme::white(0.06) });
    }
    out
}

/// What the person is to the account, and how they are called.
fn relation(profile: &Profile, who: Who, not_listed: &'static str) -> String {
    let who = match who {
        Who::Own => tr("Your profile"),
        Who::Friend => tr("Friend"),
        Who::Known | Who::Met => not_listed,
    };
    if profile.pronouns.trim().is_empty() { who.into() } else { format!("{who} · {}", profile.pronouns.trim()) }
}

/// The day they joined VRChat, as the interface writes a day.
fn joined(profile: &Profile) -> Option<String> {
    day_of(&profile.date_joined)?;
    let day = crate::words::local_date(&format!("{}T12:00:00Z", profile.date_joined.get(..10)?))?;
    Some(orbiters_i18n::tr!("On VRChat since {day}", day = day))
}

/// What the card is made of at one level, laid out at `width`.
struct Plan {
    level: Level,
    band: f32,
    status: Option<std::sync::Arc<egui::Galley>>,
    tags: (Vec<Tag>, Vec<Vec2>, f32),
    languages: Option<String>,
    /// How many badges show, in how many a row, and the height they take.
    badges: (usize, usize, f32),
    note: Option<std::sync::Arc<egui::Galley>>,
    /// No note yet, and one can be written: the row that offers it.
    add_note: bool,
    joined: Option<String>,
    height: f32,
}

fn plan(ui: &Ui, profile: &Profile, who: Who, width: f32, picture: f32, level: Level, writes: bool) -> Plan {
    let inner = width - 2.0 * PAD;
    let friend = &profile.friend;
    let band = if picture > NO_PICTURE_H { (picture * level.picture).max(NO_PICTURE_H) } else { picture };
    let mut h = band + ICON_DROP + 10.0 + NAME_H;
    let mut said = if who.stranger() { String::new() } else { status_name(friend.status).to_string() };
    if !friend.status_text.trim().is_empty() {
        said = if said.is_empty() { friend.status_text.trim().to_string() } else { format!("{said} · {}", friend.status_text.trim()) };
    }
    let status = (!said.is_empty()).then(|| {
        lines(ui, &Txt::new(said, 13.0).color(theme::fg_2()).line_height(18.0), inner, level.status)
    });
    h += status.as_ref().map_or(0.0, |g| 8.0 + g.size().y) + 6.0 + 18.0;
    let tags = tags(profile, who);
    let widths: Vec<f32> = tags.iter().map(|t| t.width(ui)).collect();
    let (at, tags_h) = widgets::flow(&widths, inner, CHIP_H, 6.0);
    if tags_h > 0.0 {
        h += 10.0 + tags_h;
    }
    let languages = (!profile.languages.is_empty()).then(|| profile.languages.iter().map(|l| language_name(l)).collect::<Vec<_>>().join(", "));
    if languages.is_some() {
        h += 10.0 + 18.0;
    }
    let per_row = (((inner + 8.0) / (BADGE + 8.0)).floor() as usize).max(1);
    let rows = profile.badges.len().div_ceil(per_row).min(level.badge_rows);
    let badges_h = if rows > 0 { rows as f32 * (BADGE + 8.0) - 8.0 } else { 0.0 };
    if rows > 0 {
        h += 12.0 + badges_h;
    }
    let note = (matches!(who, Who::Friend | Who::Known) && !friend.note.trim().is_empty()).then(|| lines(ui, &Txt::new(friend.note.trim(), 12.5).color(theme::fg()).line_height(17.0), inner - 24.0, level.note));
    if let Some(g) = &note {
        h += 12.0 + 24.0 + g.size().y + 8.0;
    }
    // (Where the window is low, it is in the "…" menu.)
    let add_note = writes && note.is_none() && level.id && known(friend) && matches!(who, Who::Friend | Who::Known);
    if add_note {
        h += 10.0 + ADD_NOTE_H;
    }
    let joined = joined(profile);
    let foot = usize::from(joined.is_some()) + if known(friend) { 1 + usize::from(level.id) } else { 0 };
    if foot > 0 {
        h += 10.0 + foot as f32 * FOOT_ROW;
    }
    h += 12.0;
    Plan { level, band, status, tags: (tags, at, tags_h), languages, badges: ((rows * per_row).min(profile.badges.len()), per_row, badges_h), note, add_note, joined, height: h }
}

fn known(friend: &Friend) -> bool {
    orbiters_core::vrchat_accounts::is_user_id(&friend.id)
}

/// Their large picture, and its height at its own proportions in a card `width` wide (a strip without one).
fn picture(state: &mut State, profile: &Profile, who: Who, width: f32) -> (Option<egui::TextureHandle>, f32) {
    if who == Who::Met {
        return (None, NO_PICTURE_H);
    }
    let look = &profile.friend.look;
    // What they chose for the top of their profile; else, when that is not a colour of theirs, their avatar's picture.
    let url = if !look.banner.is_empty() {
        look.banner.clone()
    } else if look.banner_colour.is_none() {
        profile.picture.clone()
    } else {
        String::new()
    };
    if url.is_empty() {
        return (None, NO_PICTURE_H);
    }
    match state.wide_picture(&url) {
        Some(t) => {
            let h = picture_height(t.size_vec2(), width);
            (Some(t), h)
        }
        None => (None, width * 0.75),
    }
}

/// The card's whole height in `width` (a window of one column, which scrolls as a whole).
pub(super) fn height(ui: &Ui, state: &mut State, profile: &Profile, who: Who, width: f32) -> f32 {
    let (_, h) = picture(state, profile, who, width);
    plan(ui, profile, who, width, h, LEVELS[0], state.writes_notes()).height
}

/// The most the card can say in `room`.
fn fitting(ui: &Ui, profile: &Profile, who: Who, width: f32, picture: f32, room: f32, writes: bool) -> Plan {
    let mut last = None;
    for level in LEVELS {
        let p = plan(ui, profile, who, width, picture, level, writes);
        let fits = p.height <= room + 0.5;
        last = Some(p);
        if fits {
            break;
        }
    }
    last.expect("at least one level")
}

/// The card in `r`. `opened`: when the window opened (its picture settles).
pub(super) fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, r: Rect, profile: &Profile, who: Who, opened: f64) {
    let ctx = ui.ctx().clone();
    let friend = &profile.friend;
    let p = ui.painter().clone();
    // What it shares with the row it came out of is drawn once, on its way between the two.
    let flight = shared::flight(&p);
    let (texture, natural) = picture(state, profile, who, r.width());
    let writes = state.writes_notes() && known(friend);
    let plan = fitting(ui, profile, who, r.width(), natural, r.height(), writes);
    // The picture's height eases when its real proportions come.
    let band_h = anim::spring_from(&ctx, Id::unique(("person-card-picture", opened.to_bits())), [plan.band], [plan.band], Spring::SNAPPY)[0];
    widgets::frame(&p, r, RADIUS, theme::surface_soft());

    let band = Rect::from_min_size(r.min, vec2(r.width(), band_h));
    let corners = [RADIUS, RADIUS, 0.0, 0.0];
    let wash = friend.look.banner_colour.map_or_else(|| widgets::name_color(&friend.name), |[r, g, b]| Color32::from_rgb(r, g, b));
    match &texture {
        Some(t) => {
            // (It settles into its place when it does not come from the row.)
            let begins = if flight.carries(flying::BAND) { 1.0 } else { 0.0 };
            let settle = anim::spring_from(&ctx, Id::unique(("person-card-settle", opened.to_bits())), [begins], [1.0], Spring::SOFT)[0];
            if settle < 1.0 && !flight.carries(flying::BAND) {
                let uv = cover_uv(t.size_vec2(), band.size());
                let uv = Rect::from_center_size(uv.center(), uv.size() / (1.0 + 0.05 * (1.0 - settle)));
                paint::squircle_texture(&p, band, corners.map(theme::squircle), t.id(), uv, Color32::WHITE);
            } else {
                flight.picture(flying::BAND, &p, band, Picture::new(t.id(), t.size_vec2(), Fit::Cover, corners));
            }
        }
        None => flight.wash(flying::BAND, &p, band, Wash::new(corners, move |q| {
            theme::mix(theme::alpha(wash, 0.6), theme::alpha(theme::mix(wash, theme::VIOLET, 0.5), 0.28), (q.x * 0.7 + q.y * 0.3).clamp(0.0, 1.0))
        })),
    }

    // (What they wear is read whole only here; until then, the still pictures the lists have.)
    let pixels = |points: Vec2| (points * ctx.pixels_per_point()).ceil();
    let seen = ui.is_rect_visible(r);
    let worn = |state: &mut State, of: &Option<Decoration>, points: Vec2| {
        let px = pixels(points);
        of.as_ref().filter(|_| seen).and_then(|d| super::decor::texture(&ctx, state, d, [px.x as u32, px.y as u32]))
    };
    // Their effect, over the picture and the card's ground and under everything that is read or pressed: whole over the
    // picture, softer under the words, so that they stay as easy to read.
    if let Some(t) = worn(state, &profile.worn.effect, r.size()) {
        for (part, tint) in [(Rect::everything_above(band.bottom()), Color32::WHITE), (Rect::everything_below(band.bottom()), theme::white(EFFECT_UNDER_WORDS))] {
            let p = p.with_clip_rect(p.clip_rect().intersect(part));
            let (at, uv, ends) = effect_at(t.size_vec2(), r);
            let points = paint::squircle_points(r, theme::squircle(RADIUS));
            // (One that ends on the card thins out before it does.)
            let fade = at.height() * EFFECT_ENDS;
            let shown = |y: f32| if ends { ((at.bottom() - y) / fade.max(1.0)).clamp(0.0, 1.0) } else { 1.0 };
            let stops: &[f32] = if ends { &[at.bottom() - fade, at.bottom()] } else { &[] };
            paint::texture_graded(&p, &points, at, t.id(), uv, paint::Along::Down, stops, |q| tint.gamma_multiply(shown(q.y)));
        }
    }

    // Their icon over the picture's corner, in their frame.
    let icon = Rect::from_min_size(pos2(r.left() + PAD, band.bottom() + ICON_DROP - ICON), Vec2::splat(ICON));
    let face = (who != Who::Met).then(|| state.picture(&friend.look.icon).or_else(|| state.picture(&profile.picture)).or_else(|| state.kept_face(&friend.id))).flatten();
    let ring = icon.expand(ICON * FRAME);
    let frame = worn(state, &profile.worn.icon_frame, ring.size()).or_else(|| state.picture(&friend.look.icon_frame));
    let under = flight.with(flying::FACE, icon, icon.expand(4.0));
    orbiters_ui::retro::face(frame.is_some(), || {
        state.modal.as_ref().map_or_else(orbiters_ui::glass::Pane::default, |m| m.pane.clone()).disc(&p, under.center(), under.width() * 0.5);
    });
    flight.part(flying::FACE, &p, |p| {
        orbiters_ui::retro::face(frame.is_some(), || widgets::avatar(p, icon, face.as_ref(), &friend.name));
        icon
    });
    if let Some(frame) = &frame {
        if flight.carries(flying::FRAME) {
            flight.part(flying::FRAME, &p, |p| flying::framed(p, frame, ring));
        } else {
            flying::framed(&p, frame, flight.with(flying::FACE, icon, ring));
        }
    }

    // The menu: everything there is to do with them.
    let menu = Rect::from_center_size(pos2(r.right() - PAD - MENU * 0.5 + 4.0, band.bottom() + 8.0 + MENU * 0.5), Vec2::splat(MENU));
    if who == Who::Friend {
        crate::pages::friend_menu::button(ui, cx.snap, "launcher-profile-menu", menu, friend);
    } else {
        crate::pages::copy_menu::button(ui, "launcher-profile-copy", menu, &crate::pages::copy_menu::Target::user(&friend.id, &friend.name));
    }

    let x = r.left() + PAD;
    let inner = r.width() - 2.0 * PAD;
    let mut y = band.bottom() + ICON_DROP + 10.0;

    // The name, on their nameplate.
    let plate = Rect::from_min_size(pos2(r.left() + 8.0, y), vec2(r.width() - 16.0, NAME_H));
    if let Some(d) = &profile.worn.nameplate {
        let art = worn(state, &profile.worn.nameplate, plate.size());
        flight.part(flying::PLATE, &p, |p| {
            nameplate(p, plate, d.colours, art.as_ref());
            plate
        });
    } else if let Some(t) = state.picture(&friend.look.nameplate) {
        widgets::frame(&p, plate, 12.0, theme::surface_strong());
        flight.picture(flying::PLATE, &p, plate, flying::nameplate(&t, 12.0, 1.0));
    }
    let mut name_x = x;
    if !who.stranger() {
        flight.part(flying::DOT, &p, |p| flying::dot(p, pos2(x + 5.0, plate.center().y), 5.5, 8.0, theme::alpha(theme::surface_strong(), 0.8), friend));
        name_x += 20.0;
    }
    let name = Txt::new(&friend.name, 20.0).weight(weight::SEMIBOLD).tracking(-0.02).color(rank_color(friend.look.rank));
    let said = flight.text(flying::NAME, &p, pos2(name_x, plate.center().y), Align2::LEFT_CENTER, &name, plate.right() - 10.0 - name_x);
    if widgets::text_size(ui, &name).x > said.width() + 1.0 {
        ui.interact(said, Id::unique(("person-card-name", &friend.id)), Sense::hover()).on_hover_text(&friend.name);
    }
    y = plate.bottom();

    if let Some(g) = &plan.status {
        y += 8.0;
        let sr = Rect::from_min_size(pos2(x, y), g.size());
        p.galley(sr.min, g.clone(), theme::fg_2());
        if g.elided {
            ui.interact(sr, Id::unique(("person-card-status", &friend.id)), Sense::hover()).on_hover_text(friend.status_text.trim());
        }
        y = sr.bottom();
    }
    y += 6.0;
    widgets::text_truncated(&p, pos2(x, y + 9.0), Align2::LEFT_CENTER, &Txt::new(relation(profile, who, state.not_listed(&friend.id)), 12.5).color(theme::fg_3()), inner);
    y += 18.0;

    let (tags, at, tags_h) = &plan.tags;
    if *tags_h > 0.0 {
        y += 10.0;
        for (tag, at) in tags.iter().zip(at) {
            let chip = Rect::from_min_size(pos2(x, y) + *at, vec2(tag.width(ui).min(inner), CHIP_H));
            p.rect_filled(chip, theme::radius(CHIP_H * 0.5), tag.fill);
            let mut tx = chip.left() + 9.0;
            if let Some(glyph) = tag.glyph {
                widgets::icon(&p, pos2(tx + 6.0, chip.center().y), glyph, 12.5, tag.ink);
                tx += 16.0;
            }
            widgets::text_truncated(&p, pos2(tx, chip.center().y), Align2::LEFT_CENTER, &tag.txt(), chip.right() - 8.0 - tx);
        }
        y += tags_h;
    }
    if let Some(languages) = &plan.languages {
        y += 10.0;
        line(ui, &friend.id, Rect::from_min_size(pos2(x, y), vec2(inner, 18.0)), icons::TRANSLATE, languages, theme::fg_2());
        y += 18.0;
    }
    if plan.badges.0 > 0 {
        y += 12.0;
        badges(ui, state, pos2(x, y), profile, plan.badges.0, plan.badges.1);
        y += plan.badges.2;
    }
    if let Some(g) = &plan.note {
        y += 12.0;
        let nr = Rect::from_min_size(pos2(x, y), vec2(inner, 24.0 + g.size().y + 8.0));
        // Pressed, it is written again.
        let id = Id::unique(("person-card-note", &friend.id));
        let resp = ui.interact(nr, id, if writes { Sense::click() } else { Sense::hover() });
        let hover = anim::toggle(&ctx, id.with("hover"), writes && resp.hovered(), Spring::SNAPPY);
        widgets::frame(&p, nr, 10.0, theme::alpha(orbiters_ui::retro::kind(theme::WARN), 0.08 + 0.06 * hover));
        if writes {
            widgets::icon(&p, pos2(nr.right() - 16.0, nr.top() + 14.0), icons::PENCIL_SIMPLE, 13.0, theme::mix(theme::fg_4(), theme::fg(), hover));
        }
        widgets::icon(&p, pos2(nr.left() + 17.0, nr.top() + 14.0), icons::NOTE, 13.0, orbiters_ui::retro::kind(theme::WARN));
        widgets::text_truncated(&p, pos2(nr.left() + 28.0, nr.top() + 14.0), Align2::LEFT_CENTER, &Txt::caps(tr("Your note")), inner - 60.0);
        p.galley(pos2(nr.left() + 12.0, nr.top() + 24.0), g.clone(), theme::fg());
        let resp = if g.elided { resp.on_hover_text(friend.note.trim()) } else { resp };
        if writes && widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)) {
            crate::pages::friend_note::open(&ctx, &friend.id, &friend.name, &friend.note, nr.left_bottom());
        }
    } else if plan.add_note {
        y += 10.0;
        let nr = Rect::from_min_size(pos2(x - 8.0, y), vec2(inner + 16.0, ADD_NOTE_H));
        if foot_row(ui, &friend.id, nr.shrink2(vec2(8.0, 0.0)), icons::NOTE, tr("Add a note"), false, icons::PLUS) {
            crate::pages::friend_note::open(&ctx, &friend.id, &friend.name, "", nr.left_bottom());
        }
    }

    // What identifies them, at the card's foot.
    let rows = usize::from(plan.joined.is_some()) + if known(friend) { 1 + usize::from(plan.level.id) } else { 0 };
    let mut y = r.bottom() - 12.0 - rows as f32 * FOOT_ROW;
    if let Some(joined) = &plan.joined {
        line(ui, &friend.id, Rect::from_min_size(pos2(x, y), vec2(inner, FOOT_ROW)), icons::CALENDAR_BLANK, joined, theme::fg_3());
        y += FOOT_ROW;
    }
    if known(friend) {
        let target = crate::pages::copy_menu::Target::user(&friend.id, &friend.name);
        let row = |i: usize| Rect::from_min_size(pos2(x, y + i as f32 * FOOT_ROW), vec2(inner, FOOT_ROW));
        if foot_row(ui, &friend.id, row(0), icons::GLOBE, tr("Open on VRChat"), false, icons::ARROW_SQUARE_OUT) {
            ctx.open_url(egui::OpenUrl::new_tab(target.link()));
        }
        if plan.level.id && foot_row(ui, &friend.id, row(1), icons::TAG, &friend.id, true, icons::COPY) {
            crate::pages::copy_menu::copy(&ctx, &target, crate::pages::copy_menu::Copy::Id);
        }
    }
}

/// Their nameplate as VRChat draws it: its colours from the left to the right, its picture whole at the right. The name's end
/// of it stays dark enough to read the name on.
fn nameplate(p: &egui::Painter, plate: Rect, colours: Option<[[u8; 3]; 2]>, art: Option<&egui::TextureHandle>) {
    const R: f32 = 12.0;
    widgets::frame(p, plate, R, theme::surface_strong());
    let points = paint::squircle_points(plate, theme::squircle(R));
    let along = |at: Pos2| ((at.x - plate.left()) / plate.width().max(1.0)).clamp(0.0, 1.0);
    // (In the one colour of Retro both would be the same bright block, and the name's end of it mud: the plate and its picture.)
    if let Some([a, b]) = colours.filter(|_| !orbiters_ui::retro::on()).map(|c| c.map(|[r, g, b]| Color32::from_rgb(r, g, b))) {
        paint::fill_convex(p, &points, |at| theme::mix(a, b, along(at)));
    }
    if let Some(t) = art {
        let size = t.size_vec2();
        let w = (plate.height() * size.x / size.y.max(1.0)).min(plate.width());
        // (One wider than the plate shows its right end.)
        let part = (w * size.y / (plate.height() * size.x).max(1.0)).clamp(0.0, 1.0);
        let r = Rect::from_min_max(pos2(plate.right() - w, plate.top()), plate.max);
        let left = if w + R >= plate.width() { theme::squircle(R) } else { 0.0 };
        paint::squircle_texture(p, r, [left, theme::squircle(R), theme::squircle(R), left], t.id(), Rect::from_min_max(pos2(1.0 - part, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    paint::fill_convex(p, &points, |at| theme::black(0.62 * (1.0 - along(at) / 0.85).clamp(0.0, 1.0)));
}

/// How much of an effect's height it thins out over, where it ends on the card.
const EFFECT_ENDS: f32 = 0.16;

/// Where an effect's picture is laid over the card `card`, and which part of it: as wide as the card, from its top, in its own
/// proportions, as it was drawn; what is lower than the card is cut off. True where it ends before the card does.
fn effect_at(picture: Vec2, card: Rect) -> (Rect, Rect, bool) {
    if picture.x <= 0.0 || picture.y <= 0.0 || !card.is_positive() {
        return (card, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), false);
    }
    let whole = card.width() * picture.y / picture.x;
    let shown = whole.min(card.height());
    (Rect::from_min_size(card.min, vec2(card.width(), shown)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, shown / whole)), whole < card.height() - 0.5)
}

/// An icon and a line of words of `who`'s card, whole on pointing when it is cut.
fn line(ui: &mut Ui, who: &str, r: Rect, glyph: &str, text: &str, ink: Color32) {
    let p = ui.painter().clone();
    widgets::icon(&p, pos2(r.left() + 7.0, r.center().y), glyph, 13.5, theme::fg_4());
    let txt = Txt::new(text, 12.5).color(ink);
    let room = r.width() - 22.0;
    let said = widgets::text_truncated(&p, pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &txt, room);
    if widgets::text_size(ui, &txt).x > room {
        ui.interact(said, Id::unique(("person-card-line", who, glyph)), Sense::hover()).on_hover_text(text);
    }
}

/// A line of the foot of `who`'s card that does something when pressed; `does` is the icon of it, at its end under the pointer.
/// (All that can be pointed at in someone's window is named after them too: another one may be on its way back meanwhile.)
fn foot_row(ui: &mut Ui, who: &str, r: Rect, glyph: &str, text: &str, mono: bool, does: &str) -> bool {
    let id = Id::unique(("person-card-foot", who, glyph));
    let resp = ui.interact(r, id, Sense::click());
    // (An id is no name for a control: what a press on it does is.)
    widgets::note_control(ui.ctx(), if mono { orbiters_i18n::mark("Copy ID") } else { text }, r, true);
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
    let p = ui.painter().clone();
    p.rect_filled(r.expand2(vec2(8.0, 0.0)), theme::radius(8.0), theme::white(0.06 * hover));
    widgets::icon(&p, pos2(r.left() + 7.0, r.center().y), glyph, 13.5, theme::fg_4());
    let mut txt = Txt::new(text, if mono { 11.0 } else { 12.5 }).color(theme::mix(theme::fg_3(), theme::fg(), hover));
    if mono {
        txt = txt.mono();
    }
    widgets::text_truncated(&p, pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &txt, r.width() - 42.0);
    widgets::icon(&p, pos2(r.right() - 7.0, r.center().y), does, 12.5, theme::alpha(theme::fg_2(), 0.35 + 0.65 * hover));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let resp = if mono { resp.on_hover_text(tr("Copy ID")) } else { resp };
    widgets::activated(&resp)
}

/// Their badges, `shown` of them `per_row` a row; the last place says how many more there are.
fn badges(ui: &mut Ui, state: &mut State, at: Pos2, profile: &Profile, shown: usize, per_row: usize) {
    let more = profile.badges.len() - shown;
    for (i, b) in profile.badges.iter().take(shown).enumerate() {
        let r = Rect::from_min_size(at + vec2((i % per_row) as f32, (i / per_row) as f32) * (BADGE + 8.0), Vec2::splat(BADGE));
        let p = ui.painter().clone();
        if more > 0 && i + 1 == shown {
            p.circle_filled(r.center(), BADGE * 0.5, theme::white(0.08));
            let rest: Vec<&str> = profile.badges[i..].iter().map(|b| b.name.as_str()).collect();
            widgets::text(&p, r.center(), Align2::CENTER_CENTER, &Txt::new(format!("+{}", more + 1), 11.5).weight(weight::SEMIBOLD).color(theme::fg_2()));
            ui.interact(r, Id::unique(("person-card-badges-more", &profile.friend.id)), Sense::hover()).on_hover_text(rest.join(", "));
            return;
        }
        let resp = ui.interact(r, Id::unique(("launcher-badge", &profile.friend.id, &b.id)), Sense::hover());
        match state.picture(&b.picture) {
            Some(t) => {
                // Whole, whatever its shape: VRChat's badges are drawn on nothing.
                let size = t.size_vec2();
                let k = BADGE / size.x.max(size.y).max(1.0);
                p.image(t.id(), Rect::from_center_size(r.center(), size * k), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => {
                p.circle_filled(r.center(), BADGE * 0.5, theme::white(0.06));
                widgets::icon_fill(&p, r.center(), icons::SEAL_CHECK, 16.0, theme::CYAN);
            }
        }
        let said = if b.description.trim().is_empty() || b.description == b.name { b.name.clone() } else { format!("{}\n{}", b.name, b.description) };
        resp.on_hover_text(said);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Badge;

    /// A picture is as high as its own proportions ask, one taller than wide cut to a square, a thin one never thinner
    /// than the strip.
    #[test]
    fn the_picture_keeps_its_proportions() {
        assert_eq!(picture_height(vec2(640.0, 480.0), 300.0), 225.0);
        assert_eq!(picture_height(vec2(640.0, 360.0), 320.0), 180.0);
        assert_eq!(picture_height(vec2(300.0, 900.0), 300.0), 300.0);
        assert_eq!(picture_height(vec2(4000.0, 100.0), 300.0), NO_PICTURE_H);
        assert_eq!(picture_height(Vec2::ZERO, 300.0), 225.0);
    }

    /// An effect is laid over the card as it was drawn: as wide as it, its proportions kept, whatever the two are like.
    #[test]
    fn an_effect_keeps_its_proportions_on_any_card() {
        let card = Rect::from_min_size(pos2(40.0, 30.0), vec2(300.0, 600.0));
        for picture in [vec2(300.0, 600.0), vec2(300.0, 460.0), vec2(300.0, 1200.0), vec2(600.0, 600.0), vec2(900.0, 2000.0)] {
            let (at, uv, ends) = effect_at(picture, card);
            assert!(card.expand(0.01).contains_rect(at) && at.min == card.min && at.width() == card.width(), "{picture:?}: {at:?}");
            let (x, y) = (at.width() / (uv.width() * picture.x), at.height() / (uv.height() * picture.y));
            assert!((x / y - 1.0).abs() < 1e-3, "{picture:?} is drawn {x} by {y} as large");
            assert_eq!(ends, at.bottom() < card.bottom() - 0.5, "{picture:?}");
        }
    }

    /// A nameplate lies in a row as VRChat's own draws it: all of its height at the row's right end, never stretched nor enlarged.
    #[test]
    fn a_nameplate_shows_all_of_its_height_at_the_rows_end() {
        let row = Rect::from_min_size(pos2(20.0, 50.0), vec2(280.0, 56.0));
        for picture in [vec2(1024.0, 256.0), vec2(512.0, 256.0), vec2(4096.0, 256.0)] {
            let (at, uv) = Picture::new(Default::default(), picture, Fit::End, [12.0; 4]).laid(row);
            assert_eq!((at.right(), at.y_range(), uv.y_range(), uv.right()), (row.right(), row.y_range(), egui::Rangef::new(0.0, 1.0), 1.0), "{picture:?}");
            assert!(at.left() >= row.left() - 0.01, "{picture:?}: {at:?}");
            let (x, y) = (at.width() / (uv.width() * picture.x), at.height() / picture.y);
            assert!((x / y - 1.0).abs() < 1e-3, "{picture:?} is drawn {x} by {y} as large");
        }
    }

    /// In a low window the card says less and still fits; with room it says everything.
    #[test]
    fn the_card_fits_the_window_by_saying_less() {
        let ctx = egui::Context::default();
        orbiters_ui::fonts::install(&ctx);
        let friend = Friend { id: "usr_00000000-0000-4000-8000-000000000001".into(), name: "Nova".into(), status_text: "a status text long enough to take two lines of the card".into(), note: "a note ".repeat(40), ..Default::default() };
        let badges = (0..30).map(|i| Badge { id: format!("bdg_{i}"), name: format!("Badge {i}"), ..Default::default() }).collect();
        let profile = Profile { friend, badges, languages: vec!["eng".into(), "fra".into()], date_joined: "2021-04-01".into(), adult: true, ..Default::default() };
        let mut seen = false;
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let whole = fitting(ui, &profile, Who::Friend, 300.0, 225.0, 2000.0, true);
                assert_eq!(whole.level, LEVELS[0]);
                let low = fitting(ui, &profile, Who::Friend, 290.0, 217.0, 596.0, true);
                assert!(low.height <= 596.5, "{}", low.height);
                assert!(low.band < 217.0 && low.badges.0 > 0, "its picture smaller, badges still there");
                assert!(whole.height > low.height);
                seen = true;
            });
            out.textures_delta.clear();
        }
        assert!(seen);
    }
}
