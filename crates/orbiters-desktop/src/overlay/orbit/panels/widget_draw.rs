//! How a widget of an arranged All tools is drawn (batch 1314; [`super::all_tools`]): the live ones and a tool's small tile. Each shows more where it is larger, never the
//! same picture stretched, and says in one quiet line when it has nothing. The large tiles and what plays are drawn as they are on the page nobody arranged.

use super::all_tools::{face as named, Part, Person, Piece, WidgetFacts};
use super::*;
use orbiters_core::widget_grid::Cells;

const PAD: f32 = 14.0;
/// Under a widget's name, where what it lists begins.
const HEAD: f32 = 46.0;
const LINE: f32 = 52.0;

/// A list's rows: in one column, two from three cells on.
pub(super) fn listed(rect: Rect, size: Cells) -> Vec<Rect> {
    if size.1 < 2 {
        return Vec::new();
    }
    let cols = if size.0 >= 3 { 2 } else { 1 };
    let rows = ((rect.height() - HEAD) / LINE).floor() as usize;
    let w = (rect.width() - PAD * 2.0 + 10.0) / cols as f32;
    (0..rows * cols).map(|i| Rect::from_min_size(pos2(rect.left() + PAD + (i % cols) as f32 * w, rect.top() + HEAD + (i / cols) as f32 * LINE), vec2(w - 10.0, LINE - 6.0))).collect()
}

/// Faces side by side, as many as fit.
pub(super) fn faces(rect: Rect, size: Cells) -> Vec<Rect> {
    if size.1 < 2 {
        return Vec::new();
    }
    let (d, gap) = (40.0, 9.0);
    let cols = ((rect.width() - PAD * 2.0 + gap) / (d + gap)).floor().max(1.0);
    let rows = ((rect.height() - HEAD - 8.0 + gap) / (d + gap)).floor().max(1.0);
    let step = (rect.width() - PAD * 2.0 - d) / (cols - 1.0).max(1.0);
    (0..(cols * rows) as usize).map(|i| Rect::from_min_size(pos2(rect.left() + PAD + (i as f32 % cols) * step, rect.top() + HEAD + (i as f32 / cols).floor() * (d + gap)), Vec2::splat(d))).collect()
}

/// `n` tall pictures side by side.
pub(super) fn cards(rect: Rect, n: usize) -> Vec<Rect> {
    let (gap, n) = (8.0, n.max(1));
    let w = (rect.width() - PAD * 2.0 - gap * (n as f32 - 1.0)) / n as f32;
    (0..n).map(|i| Rect::from_min_max(pos2(rect.left() + PAD + i as f32 * (w + gap), rect.top() + HEAD), pos2(rect.left() + PAD + i as f32 * (w + gap) + w, rect.bottom() - 12.0))).collect()
}

/// The widget's surface: its colour in its ground, its edge lit when pointed at.
fn ground(p: &Painter, rect: Rect, tint: Color32, hovered: bool, pressed: bool) {
    let radius = look::radius(look::ROW_RADIUS);
    p.tile_filled(rect, radius, look::tonal(tint, look::tone(hovered, pressed)));
    if hovered {
        edge(p, rect, look::bright(tint));
    }
}

fn edge(p: &Painter, rect: Rect, ink: Color32) {
    p.tile_stroke(rect.shrink(1.0), look::radius(look::ROW_RADIUS), Stroke::new(2.0, ink), egui::StrokeKind::Middle);
}

fn head(p: &Painter, rect: Rect, icon: &str, name: &str, right: &str, tint: Color32) {
    let y = rect.top() + 25.0;
    widgets::icon(p, pos2(rect.left() + PAD + 10.0, y), icon, 21.0, look::bright(tint));
    let font = look::font(14.0, weight::SEMIBOLD);
    let wide = if right.is_empty() { 0.0 } else { p.layout_no_wrap(right.to_string(), font.clone(), look::muted()).size().x + 10.0 };
    p.text(pos2(rect.right() - PAD, y), Align2::RIGHT_CENTER, right, font, look::muted());
    let (name, font) = fitted(p, name, 17.5, weight::BOLD, rect.width() - PAD * 2.0 - 30.0 - wide, 14.0);
    p.text(pos2(rect.left() + PAD + 30.0, y), Align2::LEFT_CENTER, name, font, look::label());
}

/// What it says when it has nothing to show: one quiet line in what is left of it.
fn quiet(p: &Painter, room: Rect, words: &str) {
    let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(14.5, weight::MEDIUM), look::muted(), room.width());
    job.wrap.max_rows = ((room.height() / 19.0).floor() as usize).clamp(1, 4);
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = p.layout_job(job);
    p.galley(pos2(room.left(), room.center().y - galley.size().y / 2.0), galley, look::muted());
}

/// An icon over a name of up to two lines, in one cell; the name smaller where a word of it is longer than the cell.
fn small(p: &Painter, rect: Rect, icon: &str, name: &str, tint: Color32) {
    let room = rect.width() - 14.0;
    let laid = |size: f32| {
        let mut job = egui::text::LayoutJob::simple(name.to_string(), look::font(size, weight::SEMIBOLD), look::label(), room);
        (job.halign, job.wrap.max_rows, job.wrap.overflow_character) = (egui::Align::Center, 2, Some('\u{2026}'));
        p.layout_job(job)
    };
    let longest = |size: f32| name.split_whitespace().map(|w| p.layout_no_wrap(w.to_string(), look::font(size, weight::SEMIBOLD), look::label()).size().x).fold(0.0, f32::max);
    let mut size = 15.0;
    while size > 11.5 && (longest(size) > room || laid(size).elided) {
        size -= 0.5;
    }
    let galley = laid(size);
    let high = 28.0 + 6.0 + galley.size().y;
    let top = rect.center().y - high / 2.0;
    widgets::icon(p, pos2(rect.center().x, top + 14.0), icon, 28.0, look::bright(tint));
    p.galley(pos2(rect.center().x, top + 34.0), galley, look::label());
}

/// In one cell, what a glance is for: a figure beside the icon, and what it is of under them.
fn figure(p: &Painter, rect: Rect, icon: &str, figure: &str, of: &str, tint: Color32) {
    let c = rect.center();
    let (figure, font) = fitted(p, figure, 27.0, weight::BOLD, rect.width() - 34.0 - 10.0, 13.0);
    let wide = p.layout_no_wrap(figure.clone(), font.clone(), look::label()).size().x;
    let x = c.x - (wide + 34.0) / 2.0;
    widgets::icon(p, pos2(x + 13.0, c.y - 13.0), icon, 26.0, look::bright(tint));
    p.text(pos2(x + 34.0, c.y - 13.0), Align2::LEFT_CENTER, figure, font, look::label());
    let (words, font) = fitted(p, of, 14.5, weight::SEMIBOLD, rect.width() - 12.0, 11.0);
    p.text(pos2(c.x, c.y + 20.0), Align2::CENTER_CENTER, words, font, look::label());
}

/// What a tool does, and the first sentence of it.
fn does(action: Option<Action>, facts: &Facts) -> [String; 2] {
    let said = action.and_then(|a| tile_line(a, facts).or_else(|| caption(a, facts).map(|c| c.1))).unwrap_or_default();
    let first = said.split_inclusive(['.', '\u{3002}', '!']).next().unwrap_or_default().trim_end().to_string();
    [said, first]
}

/// A tool in a row: its icon, its name whole, and the first of `says` there is room for; or none: never cut.
fn row(p: &Painter, rect: Rect, icon: &str, name: &str, says: [String; 2], tint: Color32) {
    let chip = Rect::from_center_size(pos2(rect.left() + 12.0 + 20.0, rect.center().y), Vec2::splat(40.0));
    p.tile_filled(chip, look::radius(12.0), theme::alpha(tint, 0.2));
    widgets::icon(p, chip.center(), icon, 25.0, look::bright(tint));
    let x = chip.right() + 11.0;
    let room = rect.right() - x - 10.0;
    let laid = |words: &str, size: f32, w: f32, rows: usize, ink: Color32| {
        let mut job = egui::text::LayoutJob::simple(words.to_string(), look::font(size, w), ink, room);
        (job.wrap.max_rows, job.wrap.overflow_character) = (rows, Some('\u{2026}'));
        p.layout_job(job)
    };
    let named = [(19.0, 1), (18.0, 1), (17.0, 1), (16.0, 1), (16.0, 2), (15.0, 2), (14.0, 2), (13.0, 2), (12.0, 2)];
    let title = named.into_iter().map(|(size, rows)| laid(name, size, weight::BOLD, rows, look::label())).find(|g| !g.elided).unwrap_or_else(|| laid(name, 12.0, weight::BOLD, 2, look::label()));
    let ink = theme::mix(look::muted(), Color32::WHITE, 0.55);
    let left = rect.height() - 14.0 - title.size().y;
    let under = says.iter().filter(|s| !s.is_empty()).find_map(|words| {
        [15.0, 14.0, 13.0].into_iter().map(|size| laid(words, size, weight::MEDIUM, 3, ink)).find(|g| !g.elided && g.size().y <= left)
    });
    let high = title.size().y + under.as_ref().map_or(0.0, |g| g.size().y + 1.0);
    let top = rect.center().y - high / 2.0;
    let foot = top + title.size().y + 1.0;
    p.galley(pos2(x, top), title, look::label());
    if let Some(under) = under {
        p.galley(pos2(x, foot), under, ink);
    }
}

fn one_line(p: &Painter, at: Pos2, align: Align2, words: &str, size: f32, w: f32, ink: Color32, room: f32) {
    let font = look::font(size, w);
    p.text(at, align, fit(p, words, &font, room.max(8.0)), font, ink);
}

/// A round mark of a widget's own colour: what a press does.
fn go(p: &Painter, rect: Rect, icon: &str, tint: Color32, hovered: bool, pressed: bool) {
    p.tile_filled(rect, look::radius(rect.height() * 0.3), look::solid(tint, look::tone(hovered, pressed)));
    widgets::icon(p, rect.center(), icon, rect.height() * 0.52, look::on(tint));
}

fn person(p: &Painter, c: Pos2, d: f32, who: &Person, facts: &Facts, under: Color32) {
    social_sheet::face(p, c, d / 2.0, who.key, &who.name, &facts.social.pictures);
    if let Some(colour) = who.dot {
        social_sheet::dot(p, c + Vec2::splat(d * 0.36), (d * 0.13).max(5.0), colour, under);
    }
}

/// A picture that fills `rect`, its foot in shade for the words on it; its colour and icon where there is none.
#[allow(clippy::too_many_arguments)]
fn picture(p: &Painter, rect: Rect, radius: f32, id: Option<TextureId>, aspect: f32, icon: &str, tint: Color32) {
    match id {
        Some(id) => {
            keep_colour(p, rect);
            look::tile_texture(p, rect, look::radius(radius), id, words::cover_uv_of(rect.size(), aspect), Color32::WHITE);
        }
        None => {
            p.tile_filled(rect, look::radius(radius), look::tonal(tint, look::Tone::Pointed));
            widgets::icon(p, rect.center() - vec2(0.0, 9.0), icon, (rect.height() * 0.4).min(52.0), look::bright(tint));
        }
    }
}

/// A shade from the picture's foot up, `high` tall, in its corners.
fn shade(p: &Painter, rect: Rect, radius: f32, high: f32) {
    let r = look::radius(radius);
    let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - high.min(rect.height())), rect.max);
    p.tile_filled(foot, egui::CornerRadius { nw: 0, ne: 0, ..r }, theme::black(0.62));
}

pub(super) fn draw(p: &Painter, piece: Piece, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    static NONE: std::sync::LazyLock<WidgetFacts> = std::sync::LazyLock::new(WidgetFacts::default);
    let w: &WidgetFacts = facts.widgets.as_deref().unwrap_or(&NONE);
    let (name, icon, tint) = named(piece.kind);
    let surface = look::tonal(tint, look::Tone::Rest);
    let one = piece.size.0 == 1;
    let tall = piece.size.1 > 1;
    let body = Rect::from_min_max(pos2(rect.left() + PAD, rect.top() + if tall { HEAD - 4.0 } else { 8.0 }), pos2(rect.right() - PAD, rect.bottom() - 10.0));
    let of = |id: &str| facts.widget_pictures.iter().find(|k| k.0 == id).map(|k| k.1);
    match (piece.kind, piece.part) {
        ("friends" | "here", Part::Whole) => {
            ground(p, rect, tint, hovered, pressed);
            let friends = piece.kind == "friends";
            let (people, count) = if friends { (&w.friends, w.online) } else { (&w.here, w.here.len()) };
            let nothing = if friends && !w.signed_in {
                Some(tr("Sign in to VRChat in Orbiters to see your friends"))
            } else if !friends && !w.in_world {
                Some(tr("You are not in a world now"))
            } else if count == 0 {
                Some(if friends { tr("No friend is online") } else { tr("Nobody else is here") })
            } else {
                None
            };
            if one {
                // Its number is what a glance is for.
                let number = if nothing.is_some() && !(friends && w.signed_in || !friends && w.in_world) { "\u{2013}".to_string() } else { count.to_string() };
                figure(p, rect, icon, &number, if friends { tr_ctx("friends", "online") } else { tr_ctx("people", "here") }, tint);
                return;
            }
            if tall {
                head(p, rect, icon, name, &if nothing.is_none() { count.to_string() } else { String::new() }, tint);
            }
            if let Some(words) = nothing {
                quiet(p, body, words);
                return;
            }
            if !tall {
                let (d, step) = (48.0, 56.0);
                let fits = (((rect.width() - PAD * 2.0 - 34.0) / step).floor() as usize).max(1);
                for (i, who) in people.iter().take(fits).enumerate() {
                    person(p, pos2(rect.left() + PAD + d / 2.0 + i as f32 * step, rect.center().y), d, who, facts, surface);
                }
                if count > fits {
                    p.text(pos2(rect.right() - PAD, rect.center().y), Align2::RIGHT_CENTER, format!("+{}", count - fits), look::font(16.0, weight::SEMIBOLD), look::muted());
                }
            }
        }
        ("friends", Part::One(i)) => {
            let Some(who) = w.friends.get(i as usize) else { return };
            if hovered || pressed {
                p.tile_filled(rect.expand2(vec2(5.0, 1.0)), look::radius(10.0), Color32::from_white_alpha(if pressed { 34 } else { 20 }));
            }
            person(p, pos2(rect.left() + 20.0, rect.center().y), 40.0, who, facts, surface);
            let x = rect.left() + 51.0;
            one_line(p, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &who.name, 15.5, weight::BOLD, look::label(), rect.right() - x);
            one_line(p, pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, &who.line, 13.0, weight::MEDIUM, look::muted(), rect.right() - x);
        }
        ("here", Part::One(i)) => {
            let Some(who) = w.here.get(i as usize) else { return };
            person(p, rect.center(), rect.width() * if hovered { 1.08 } else { 1.0 }, who, facts, surface);
        }
        ("friend", Part::Whole) => {
            ground(p, rect, tint, hovered, pressed);
            let Some(who) = w.people.get(piece.n as usize) else {
                if one {
                    small(p, rect, icon, name, tint);
                } else {
                    quiet(p, body, tr("This friend is not in your list now"));
                }
                return;
            };
            if one {
                person(p, pos2(rect.center().x, rect.top() + 33.0), 44.0, who, facts, surface);
                one_line(p, pos2(rect.center().x, rect.bottom() - 15.0), Align2::CENTER_CENTER, &who.name, 13.5, weight::SEMIBOLD, look::label(), rect.width() - 12.0);
                return;
            }
            person(p, pos2(rect.left() + 12.0 + 28.0, rect.center().y), 56.0, who, facts, surface);
            let x = rect.left() + 80.0;
            let room = rect.right() - x - if who.world.is_some() { 60.0 } else { 12.0 };
            one_line(p, pos2(x, rect.center().y - 11.0), Align2::LEFT_CENTER, &who.name, 17.0, weight::BOLD, look::label(), room);
            one_line(p, pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, &who.line, 13.5, weight::MEDIUM, look::muted(), room);
        }
        ("friend", Part::Go) => go(p, rect, icons::ARROW_RIGHT, look::tonal(tint, look::Tone::Held), hovered, pressed),
        ("playing", Part::Whole) => {
            ground(p, rect, tint, hovered, pressed);
            let Some((title, plays)) = &facts.music else {
                if one {
                    small(p, rect, icons::MUSIC_NOTES, tr("Nothing playing"), tint);
                } else {
                    if tall {
                        head(p, rect, icon, name, "", tint);
                    }
                    quiet(p, body, if tall { tr("What your computer plays shows here, with its controls.") } else { tr("Nothing playing") });
                }
                return;
            };
            let (from, what) = split_source(title, &facts.music_by);
            if one {
                let mark = Rect::from_center_size(pos2(rect.center().x, rect.top() + 31.0), Vec2::splat(40.0));
                go(p, mark, if *plays { icons::PAUSE } else { icons::PLAY }, tint, hovered, pressed);
                one_line(p, pos2(rect.center().x, rect.bottom() - 17.0), Align2::CENTER_CENTER, &what, 13.0, weight::SEMIBOLD, look::label(), rect.width() - 12.0);
                return;
            }
            let side = if tall { 74.0 } else { rect.height() - 22.0 };
            let art = Rect::from_min_size(rect.min + vec2(12.0, if tall { 12.0 } else { 11.0 }), Vec2::splat(side));
            match facts.art {
                Some(id) => picture(p, art, 12.0, Some(id), 16.0 / 9.0, icon, tint),
                None => {
                    p.tile_filled(art, look::radius(12.0), theme::alpha(tint, 0.22));
                    widgets::icon(p, art.center(), icons::MUSIC_NOTES, side * 0.45, tint);
                }
            }
            let x = art.right() + 12.0;
            let room = rect.right() - x - if tall { 14.0 } else { 68.0 };
            let (size, by) = if tall { (18.5, 14.5) } else { (15.5, 13.0) };
            let title = song_lines(p, &what, look::font(size, weight::BOLD), room, if tall || from.is_none() { 2 } else { 1 });
            let high = title.size().y + if from.is_some() { by + 5.0 } else { 0.0 };
            let top = art.center().y - high / 2.0;
            let foot = top + title.size().y;
            p.galley(pos2(x, top), title, look::label());
            if let Some(from) = from {
                one_line(p, pos2(x, foot + 4.0 + by / 2.0), Align2::LEFT_CENTER, &from, by, weight::MEDIUM, look::muted(), room);
            }
        }
        ("playing", _) => go(p, rect, if facts.music.as_ref().is_some_and(|m| m.1) { icons::PAUSE } else { icons::PLAY }, tint, hovered, pressed),
        ("clock", _) => {
            // (No tool: a quiet surface, its time the brightest thing on it.)
            p.tile_filled(rect, look::radius(look::ROW_RADIUS), look::tile());
            let blue = look::bright(tint);
            let fps = w.fps.map(|n| tr!("{n} fps", n = n));
            if one {
                let (time, font) = fitted(p, &w.time, 29.0, weight::BOLD, rect.width() - 14.0, 18.0);
                p.text(rect.center() - vec2(0.0, 10.0), Align2::CENTER_CENTER, time, font, look::label());
                let (under, ink) = fps.as_deref().map_or((w.date.as_str(), look::muted()), |f| (f, blue));
                one_line(p, rect.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, under, 14.0, weight::SEMIBOLD, ink, rect.width() - 10.0);
                return;
            }
            let y = if tall { rect.top() + 34.0 } else { rect.center().y };
            let (time, font) = fitted(p, &w.time, 38.0, weight::BOLD, rect.width() * 0.56, 24.0);
            p.text(pos2(rect.left() + 17.0, y), Align2::LEFT_CENTER, time, font, look::label());
            let right = rect.right() - 17.0;
            let room = rect.width() * 0.36;
            match &fps {
                Some(fps) => {
                    one_line(p, pos2(right, y - 9.0), Align2::RIGHT_CENTER, fps, 19.0, weight::BOLD, blue, room);
                    if let Some(hz) = w.hz {
                        one_line(p, pos2(right, y + 12.0), Align2::RIGHT_CENTER, &tr!("of {n} Hz", n = hz), 13.0, weight::MEDIUM, look::muted(), room);
                    }
                }
                None if !tall => one_line(p, pos2(right, y), Align2::RIGHT_CENTER, &w.date, 14.5, weight::SEMIBOLD, look::muted(), room),
                None => {}
            }
            if tall {
                let chart = Rect::from_min_max(pos2(rect.left() + 17.0, rect.top() + 66.0), pos2(right, rect.bottom() - 38.0));
                if w.past.len() >= 2 {
                    let most = w.hz.unwrap_or(0).max(w.past.iter().copied().max().unwrap_or(1)).max(1) as f32;
                    let step = chart.width() / (PAST - 1) as f32;
                    let from = chart.right() - (w.past.len() - 1) as f32 * step;
                    let points: Vec<Pos2> = w.past.iter().enumerate().map(|(i, n)| pos2(from + i as f32 * step, chart.bottom() - chart.height() * (*n as f32 / most).min(1.0))).collect();
                    for pair in points.windows(2) {
                        let under = vec![pair[0], pair[1], pos2(pair[1].x, chart.bottom()), pos2(pair[0].x, chart.bottom())];
                        p.add(Shape::convex_polygon(under, theme::alpha(blue, 0.14), Stroke::NONE));
                    }
                    p.add(Shape::line(points, Stroke::new(2.0, blue)));
                } else {
                    quiet(p, chart, if fps.is_some() { tr("The last minute comes here") } else { tr("The frame rate shows in the headset, while VRChat runs.") });
                }
                one_line(p, pos2(rect.left() + 17.0, rect.bottom() - 19.0), Align2::LEFT_CENTER, &w.date, 14.0, weight::MEDIUM, look::muted(), rect.width() - 34.0);
            }
        }
        ("world", _) => {
            let world = w.worlds.get(piece.n as usize);
            let id = world.and_then(|t| of(&t.id));
            let radius = look::ROW_RADIUS;
            picture(p, rect, radius, id, 4.0 / 3.0, icon, tint);
            let name = world.map_or(name, |t| t.name.as_str());
            let there = world.filter(|t| t.friends > 0 && !one).map(|t| if t.friends == 1 { tr("1 friend there").to_string() } else { tr!("{n} friends there", n = t.friends) });
            let size = if one { 13.0 } else { 16.5 };
            let high = if there.is_some() { 48.0 } else if one { 26.0 } else { 34.0 };
            shade(p, rect, radius, high);
            let foot = rect.bottom() - high / 2.0;
            let x = rect.left() + if one { 9.0 } else { 13.0 };
            let room = rect.right() - x - 9.0;
            one_line(p, pos2(x, foot - if there.is_some() { 9.0 } else { 0.0 }), Align2::LEFT_CENTER, name, size, weight::BOLD, Color32::WHITE, room);
            if let Some(there) = there {
                one_line(p, pos2(x, foot + 11.0), Align2::LEFT_CENTER, &there, 13.0, weight::SEMIBOLD, theme::mix(theme::OK, Color32::WHITE, 0.45), room);
            }
            if hovered || pressed {
                edge(p, rect, if pressed { theme::OK } else { look::bright(theme::OK) });
            }
        }
        ("automation", _) => {
            ground(p, rect, tint, hovered, pressed);
            let flow = w.flows.get(piece.n as usize);
            if one {
                small(p, rect, icon, flow.map_or(name, |f| f.name.as_str()), tint);
                return;
            }
            let chip = Rect::from_center_size(pos2(rect.left() + PAD + 21.0, rect.center().y), Vec2::splat(42.0));
            p.tile_filled(chip, look::radius(12.0), theme::alpha(tint, 0.2));
            widgets::icon(p, chip.center(), icon, 24.0, look::bright(tint));
            let Some(flow) = flow else {
                quiet(p, Rect::from_min_max(pos2(chip.right() + 12.0, rect.top() + 8.0), rect.max - vec2(12.0, 8.0)), tr("This automation is no longer here"));
                return;
            };
            let x = chip.right() + 12.0;
            let run = Rect::from_center_size(pos2(rect.right() - 12.0 - 20.0, rect.center().y), Vec2::splat(40.0));
            one_line(p, pos2(x, rect.center().y - 11.0), Align2::LEFT_CENTER, &flow.name, 16.5, weight::BOLD, look::label(), run.left() - x - 8.0);
            one_line(p, pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, &flow.line, 13.5, weight::MEDIUM, look::muted(), run.left() - x - 8.0);
            go(p, run, icons::PLAY, tint, hovered, pressed);
        }
        ("avatars", Part::One(i)) => {
            let Some(a) = w.avatars.get(i as usize) else { return };
            picture(p, rect, 11.0, of(&a.id), 4.0 / 3.0, icon, tint);
            shade(p, rect, 11.0, 26.0);
            let name = if a.name.trim().is_empty() { tr("Unnamed avatar") } else { a.name.as_str() };
            one_line(p, pos2(rect.center().x, rect.bottom() - 13.0), Align2::CENTER_CENTER, name, 13.0, weight::SEMIBOLD, Color32::WHITE, rect.width() - 10.0);
            if a.worn || hovered || pressed {
                let ink = if a.worn { look::accent() } else { look::bright(tint) };
                p.tile_stroke(rect.shrink(1.25), look::radius(11.0), Stroke::new(2.5, ink), egui::StrokeKind::Middle);
            }
        }
        ("avatars", _) => {
            ground(p, rect, tint, hovered, pressed);
            head(p, rect, icon, name, "", tint);
            if w.avatars.is_empty() {
                quiet(p, body, if w.signed_in { tr("The avatars you wear will show up here.") } else { tr("Sign in to VRChat in Orbiters to see your avatars") });
            }
        }
        ("states", Part::One(i)) => {
            let Some((_, name, marked)) = w.states.get(i as usize) else { return };
            p.tile_filled(rect, look::radius(12.0), Color32::from_white_alpha(if pressed { 44 } else if hovered { 34 } else { 18 }));
            let mark = if *marked { 26.0 } else { 0.0 };
            one_line(p, pos2(rect.left() + 13.0, rect.center().y), Align2::LEFT_CENTER, name, 15.0, weight::SEMIBOLD, look::label(), rect.width() - 24.0 - mark);
            if *marked {
                widgets::icon(p, pos2(rect.right() - 18.0, rect.center().y), icons::BOOKMARKS_SIMPLE, 17.0, look::bright(tint));
            }
        }
        ("states", _) if tall => {
            ground(p, rect, tint, hovered, pressed);
            head(p, rect, icon, name, "", tint);
            if w.states.is_empty() {
                quiet(p, body, tr("No saved state of this avatar yet"));
            }
        }
        // How much there is to free (batch 1332); nothing of it until it is measured, nor when there is nothing.
        ("free-space", _) if facts.free_space_bytes > 0 => {
            ground(p, rect, tint, hovered, pressed);
            let amount = free_space_words(facts.free_space_bytes).unwrap_or_default();
            if one { figure(p, rect, icon, &amount, name, tint) } else { row(p, rect, icon, name, [does(Some(Action::FreeSpace), facts)[0].clone(), amount], tint) }
        }
        _ => {
            ground(p, rect, tint, hovered, pressed);
            let recording = piece.kind == "record" && facts.camera.video_of(true) != crate::state::VideoRecState::Idle;
            let on = piece.kind == "walk" && facts.fast_walk || recording;
            if on && !hovered {
                edge(p, rect, look::bright(tint));
            }
            let clock = recording.then(|| clock(facts.camera.video_seconds as u32));
            let name = clock.as_deref().unwrap_or(name);
            if one { small(p, rect, icon, name, tint) } else { row(p, rect, icon, name, does(all_tools::action_of(piece.kind), facts), tint) }
        }
    }
}

/// How many seconds of frame rate the clock keeps.
pub const PAST: usize = 60;
