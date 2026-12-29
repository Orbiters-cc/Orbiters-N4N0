//! What can be done with the avatar standing on Home (batch 1284, the owner's drawing): one bar under its feet, cut into parts by
//! slanted lines, each with an icon over a short word: the other animations, out on the desktop, and what it wears. Each part
//! lights, and is pressed, up to its own slanted edges. Where the words have too little room, all of them give way to the icons,
//! which the tips and a screen reader still name in full.

use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Pos2, Rect, Response, Sense, Ui};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{morph, paint, widgets};

/// With words, and with the icons alone.
pub const TALL: f32 = 42.0;
const LOW: f32 = 32.0;
/// How far a cut leans over the bar's height, and how wide it is.
const LEAN: f32 = 0.28;
const CUT: f32 = 2.0;
/// Beside a word, at each side; and the least a part takes.
const BESIDE: f32 = 11.0;
const BESIDE_CLOSE: f32 = 6.5;
const LEAST: f32 = 50.0;
const ICON_ALONE: f32 = 46.0;
const ROUND: f32 = 13.0;

/// One part of it.
pub struct Part<'a> {
    pub id: &'a str,
    pub glyph: &'a str,
    pub word: &'a str,
    /// What it does, in full.
    pub says: &'a str,
    /// What it opens is open: it stays lit as under the mouse.
    pub open: bool,
    /// A switch, and how it stands.
    pub switch: Option<bool>,
    /// It can be pressed now; and what its tip says where it cannot.
    pub on: bool,
    pub rests: &'a str,
}

/// A part as it was drawn.
pub struct Drawn {
    pub rect: Rect,
    pub resp: Response,
    pub pressed: bool,
}

/// How wide each part is where its word takes `words`, in a bar at most `most` wide, and whether the words show: as wide as each
/// other where they fit so, else each as wide as its word needs, then with less beside it, else icons.
fn widths(words: &[f32], most: f32) -> (Vec<f32>, bool) {
    let need: Vec<f32> = words.iter().map(|w| (w + 2.0 * BESIDE).max(LEAST)).collect();
    let widest = need.iter().fold(0.0f32, |a, w| a.max(*w)).ceil();
    let (n, sum) = (need.len() as f32, need.iter().sum::<f32>());
    match () {
        () if widest * n <= most => (vec![widest; need.len()], true),
        () if sum <= most => (need, true),
        () if words.iter().map(|w| w + 2.0 * BESIDE_CLOSE).sum::<f32>() <= most => (words.iter().map(|w| w + 2.0 * BESIDE_CLOSE).collect(), true),
        () => (vec![ICON_ALONE.min(most / n); need.len()], false),
    }
}

/// Where the cut whose middle is at `x` stands at the height `y` of `bar`: it leans to the right, as a `/`.
fn cut_at(bar: Rect, x: f32, y: f32) -> f32 {
    x + (bar.center().y - y.clamp(bar.top(), bar.bottom())) * LEAN
}

/// The part of the bar's outline between two cuts (`None`: the bar's own end).
fn piece(bar: Rect, outline: &[Pos2], from: Option<f32>, to: Option<f32>) -> Vec<Pos2> {
    let mut points = outline.to_vec();
    if let Some(x) = from {
        points = paint::clip_half(&points, |p| p.x - (cut_at(bar, x, p.y) + CUT * 0.5));
    }
    if let Some(x) = to {
        points = paint::clip_half(&points, |p| (cut_at(bar, x, p.y) - CUT * 0.5) - p.x);
    }
    points
}

/// The bar, its middle at `at` and its top there, not further left than `left` and at most `most` wide.
pub fn show(ui: &mut Ui, at: Pos2, left: f32, most: f32, parts: &[Part]) -> (Rect, Vec<Drawn>) {
    let ctx = ui.ctx().clone();
    let words: Vec<Txt> = parts.iter().map(|part| Txt::new(part.word, 11.5).weight(weight::MEDIUM)).collect();
    let said: Vec<f32> = words.iter().map(|w| widgets::text_size(ui, w).x).collect();
    let (wide, spelled) = widths(&said, most);
    let size = vec2(wide.iter().sum(), if spelled { TALL } else { LOW });
    let bar = Rect::from_min_size(pos2((at.x - size.x * 0.5).max(left), at.y), size);
    let p = ui.painter().clone();
    let outline = paint::squircle_points(bar, theme::squircle(ROUND));
    // (The cuts lean: under the mouse, a part reaches to where they are at its height.)
    let mouse = ctx.pointer_latest_pos().map_or(bar.center().y, |m| m.y);
    let ends = |i: usize| (i > 0 && i < parts.len()).then(|| bar.left() + wide[..i].iter().sum::<f32>());
    let mut drawn = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let (from, to) = (ends(i), ends(i + 1));
        let edge = |x: Option<f32>, end: f32| x.map_or(end, |x| cut_at(bar, x, mouse));
        let hit = Rect::from_min_max(pos2(edge(from, bar.left()), bar.top()), pos2(edge(to, bar.right()), bar.bottom()));
        let rect = Rect::from_min_max(pos2(from.unwrap_or(bar.left()), bar.top()), pos2(to.unwrap_or(bar.right()), bar.bottom()));
        widgets::note_control(&ctx, part.says, rect, part.on);
        let resp = ui.interact(hit, Id::unique(part.id), if part.on { Sense::click() } else { Sense::hover() });
        let lit = anim::toggle(&ctx, resp.id.with("hover"), part.on && (resp.hovered() || resp.has_focus()) || part.open, Spring::SNAPPY).clamp(0.0, 1.0);
        let on = anim::toggle(&ctx, resp.id.with("on"), part.switch == Some(true), Spring::SOFT).clamp(0.0, 1.0);
        let down = anim::toggle(&ctx, resp.id.with("down"), resp.is_pointer_button_down_on(), Spring::SNAPPY).clamp(0.0, 1.0);
        let plain = theme::mix(theme::alpha(theme::control(), 0.82), theme::ink_600(), lit);
        let bright = theme::mix(theme::accent(), Color32::WHITE, 0.12 * lit);
        let fill = theme::mix(theme::mix(plain, bright, on), theme::ink_600(), 0.25 * down * (1.0 - on));
        paint::fill_convex(&p, &piece(bar, &outline, from, to), |_| fill);
        let ink = theme::mix(theme::mix(theme::fg_2(), theme::fg(), lit), theme::on_accent(), on);
        let ink = if part.on { ink } else { theme::alpha(theme::fg_2(), 0.42) };
        let mid = rect.center();
        let grown = morph::bounce(&ctx, rect);
        if spelled {
            widgets::icon(&p, pos2(mid.x, bar.top() + 14.0), part.glyph, 15.0 * grown, ink);
            widgets::text_truncated(&p, pos2(mid.x, bar.bottom() - 12.0), Align2::CENTER_CENTER, &words[i].clone().color(ink), rect.width() - 8.0);
        } else {
            widgets::icon(&p, mid, part.glyph, 15.0 * grown, ink);
        }
        let (says, switch, can) = (part.says, part.switch, part.on);
        resp.widget_info(|| match switch {
            Some(on) => egui::WidgetInfo::selected(egui::Role::Switch, can, on, says),
            None => egui::WidgetInfo::labeled(egui::Role::Button, can, says),
        });
        let pressed = part.on && widgets::activated(&resp);
        let mut resp = if part.on { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        if !part.open {
            resp = resp.on_hover_text(if can { says } else { part.rests });
        }
        drawn.push(Drawn { rect, resp, pressed });
    }
    (bar, drawn)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As wide as each other where they fit, else as their words need, else icons; never wider than there is room.
    #[test]
    fn the_words_give_way_before_the_bar_grows_too_wide() {
        assert_eq!(widths(&[50.0, 45.0, 52.0], 230.0), (vec![74.0; 3], true));
        assert_eq!(widths(&[50.0, 40.0, 70.0], 230.0), (vec![72.0, 62.0, 92.0], true));
        assert_eq!(widths(&[50.0, 60.0, 70.0], 230.0), (vec![63.0, 73.0, 83.0], true));
        assert_eq!(widths(&[50.0, 90.0, 70.0], 230.0), (vec![ICON_ALONE; 3], false));
        assert_eq!(widths(&[50.0, 45.0], 230.0), (vec![72.0; 2], true));
        assert_eq!(widths(&[50.0; 3], 120.0), (vec![40.0; 3], false));
    }

    /// The parts of the bar lean alike, meet in the cuts, and leave nothing of the bar out but those.
    #[test]
    fn the_parts_lean_and_cover_the_bar() {
        let bar = Rect::from_min_size(pos2(100.0, 50.0), vec2(210.0, TALL));
        let outline = paint::squircle_points(bar, theme::squircle(ROUND));
        let area = |p: &[Pos2]| (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f32>().abs() * 0.5;
        let pieces = [(None, Some(170.0)), (Some(170.0), Some(240.0)), (Some(240.0), None)].map(|(from, to)| piece(bar, &outline, from, to));
        let covered: f32 = pieces.iter().map(|p| area(p)).sum();
        assert!((area(&outline) - covered - 2.0 * CUT * TALL).abs() < 0.5, "{covered}");
        let at = |y: f32| pieces[1].iter().filter(|p| (p.y - y).abs() < 0.01).map(|p| p.x).fold(f32::MAX, f32::min);
        assert!((at(bar.top()) - at(bar.bottom()) - TALL * LEAN).abs() < 0.01);
        assert!(cut_at(bar, 170.0, bar.top()) > 170.0 && cut_at(bar, 170.0, bar.bottom()) < 170.0);
    }
}
