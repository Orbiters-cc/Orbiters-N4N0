//! What the play space has to say while no menu is up (batch 1235): it jumped and was put right, with Undo and a quick calibration
//! for a few seconds; and a calibration, whose hands are busy, step by step: shaking, or the eight movements (batch 1295), and how it ended. A card low before the person, standing
//! where it opened, and before the avatar's mirror; a trigger on it is its own, not VRChat's.
//!
//! What it says is `crate::vr_space`'s, as the pages have it; what is pressed is asked as they ask it.

use crate::overlay::floating::laser::Laser;
use crate::overlay::floating::space::{self, Quad};
use crate::overlay::presented::Presented;
use crate::overlay::Canvas;
use crate::vr_space::{self, Art, Ask, Calibration, Inks, SpaceStatus, View};
use egui::{pos2, vec2, Align2, Color32, Rect, Stroke, Ui};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;
use std::time::{Duration, Instant};

const PX: [u32; 2] = [1080, 344];
const WIDTH_M: f32 = 0.372;
const ORDER: u32 = 898;
/// Before the person, and under their eyes: low in the view, never over what they look at. (Nearer than the sheet the avatar is seen on, 0.7 m: it was
/// 0.95 away once, and as large to the eye, and the avatar was before its words, 2026-12-30.)
const AWAY: f32 = 0.57;
const UNDER: f32 = 0.276;
/// Turned further than this from it, or gone from it, it comes along.
const TURNED: f32 = 1.2;
const LEFT_BEHIND: f32 = 1.9;
/// How long a jump is told.
const SAYS_JUMP: Duration = Duration::from_secs(5);
/// How long what became of a calibration stays; and why it did not work, with both ways to go on.
const SAYS_END: Duration = Duration::from_secs(8);
const SAYS_WHY_NOT: Duration = Duration::from_secs(30);
/// A menu up over a jump just told: said once it is gone, if that is soon.
const WAITS: Duration = Duration::from_secs(20);
/// A picture that moves is made again this often.
const MOVES_EVERY: Duration = Duration::from_millis(80);

type Press = (Ask, &'static str, &'static str, bool);

/// What the card says now.
struct Says {
    art: Art,
    title: String,
    line: String,
    buttons: Vec<Press>,
}

fn of_view(view: View) -> Says {
    let buttons = view.main.into_iter().map(|(a, i, l)| (a, i, l, true)).chain(view.other.map(|(a, i, l)| (a, i, l, false))).collect();
    Says { art: view.art, title: view.title.into(), line: view.line, buttons }
}

fn of_jump(status: &SpaceStatus) -> Option<Says> {
    let jump = status.jumped.as_ref()?;
    let (title, line) = jump.words();
    let mut buttons: Vec<Press> = Vec::new();
    if jump.can_undo() {
        buttons.push((Ask::UndoJump, orbiters_ui::icons::ARROW_COUNTER_CLOCKWISE, orbiters_i18n::tr("Undo"), false));
    }
    if status.can_shake() {
        buttons.push((Ask::QuickShake, orbiters_ui::icons::CROSSHAIR, orbiters_i18n::tr("Quick calibration"), true));
    }
    Some(Says { art: Art::Jumped { back: jump.can_undo() }, title: title.into(), line, buttons })
}

/// What is told, and until when.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    Jump { until: Option<Instant>, told: Instant },
    /// A calibration goes on, by that way.
    Guides { way: Ask },
    Ended { until: Instant, way: Ask },
}

/// The way a calibration goes on by, while one does; `was`: by which it did a turn ago (beside another calibrator either waits a moment at its end).
fn under_way(calibration: &Calibration, was: Option<Ask>) -> Option<Ask> {
    match calibration {
        Calibration::Shaking(_) => Some(Ask::Shake),
        Calibration::Looking | Calibration::Measuring { .. } => Some(Ask::Calibrate),
        Calibration::Settling => Some(was.unwrap_or(Ask::Calibrate)),
        _ => None,
    }
}

/// How long its end is told: it worked, or it did not. One that was left says nothing.
fn told_for(calibration: &Calibration) -> Option<Duration> {
    match calibration {
        Calibration::Lined { .. } | Calibration::Trying { .. } | Calibration::Following(_) => Some(SAYS_END),
        Calibration::Failed => Some(SAYS_WHY_NOT),
        _ => None,
    }
}

/// How it ended, and where it did not work the same again, the other way, and away with it.
fn of_end(status: &SpaceStatus, way: Ask) -> Option<Says> {
    let says = status.view().map(of_view)?;
    if status.calibration != Calibration::Failed {
        return Some(Says { buttons: Vec::new(), ..says });
    }
    let mut buttons = vec![(way, orbiters_ui::icons::ARROW_CLOCKWISE, orbiters_i18n::tr("Try again"), true)];
    buttons.extend(vr_space::ways().into_iter().filter(|w| w.ask != way).map(|w| (w.ask, w.icon, w.name, false)));
    buttons.push((Ask::Cancel, orbiters_ui::icons::X, orbiters_i18n::tr("Close"), false));
    Some(Says { buttons, ..says })
}

#[derive(Default)]
pub(super) struct SpaceCard {
    why: Option<Why>,
    began: Option<Instant>,
    /// The last jump told: the first seen is one from before this overlay.
    jump: Option<u64>,
    shown: Option<(vr::OverlayHandle, Canvas, Presented)>,
    refused: bool,
    visible: bool,
    place: Option<Quad>,
    painted: Option<(SpaceStatus, [Option<usize>; 2], orbiters_i18n::Language, bool)>,
    painted_at: Option<Instant>,
    /// Where the last painting put the buttons.
    rects: Vec<Rect>,
    triggers_was: [bool; 2],
    /// Its Cancel was pressed: that it stopped needs no telling.
    cancelled: bool,
    /// How wide SteamVR has it, metres, and where.
    wide: f32,
    stands: Option<Matrix34>,
}

fn button_rects(ui: &Ui, buttons: &[Press]) -> Vec<Rect> {
    let mut x = TEXT_X;
    let room = PX[0] as f32 - 40.0 - TEXT_X - 14.0 * buttons.len().saturating_sub(1) as f32;
    let wide: Vec<f32> = buttons.iter().map(|(_, _, label, _)| ui.painter().layout_job(Txt::new(*label, 25.0).weight(weight::SEMIBOLD).job(f32::INFINITY)).size().x + 98.0).collect();
    let share = (room / wide.iter().sum::<f32>().max(1.0)).min(1.0);
    wide.iter()
        .map(|w| {
            let rect = Rect::from_min_size(pos2(x, PX[1] as f32 - 34.0 - 76.0), vec2(w * share, 76.0));
            x += w * share + 14.0;
            rect
        })
        .collect()
}

const TEXT_X: f32 = 286.0;

fn paint(ui: &mut Ui, says: &Says, pointed: [Option<usize>; 2], t: f64) -> Vec<Rect> {
    let p = ui.painter().clone();
    let card = Rect::from_min_size(pos2(0.0, 0.0), vec2(PX[0] as f32, PX[1] as f32)).shrink(4.0);
    p.add(egui::Shape::mesh(widgets::squircle_mesh_fast(card, theme::squircle(54.0), theme::alpha(theme::ink_950(), 0.94), 1.0)));
    let inks = Inks { ink: theme::fg(), quiet: theme::fg_4(), accent: theme::accent(), warn: theme::WARN, ground: theme::ink_950() };
    vr_space::paint_art(&p, Rect::from_center_size(pos2(150.0, card.center().y), vec2(212.0, 212.0)), says.art, t, inks);
    let width = card.right() - 36.0 - TEXT_X;
    let rects = button_rects(ui, &says.buttons);
    let floor = rects.first().map_or(card.bottom() - 30.0, |r| r.top() - 16.0);
    // Smaller where a language's words are longer, until both fit over the buttons.
    let made = [1.0f32, 0.9, 0.8, 0.72].into_iter().map(|k| {
        let title = p.layout_job(Txt::new(&says.title, 34.0 * k).weight(weight::SEMIBOLD).line_height(41.0 * k).job(width));
        let line = p.layout_job(Txt::new(&says.line, 25.0 * k).color(theme::fg_2()).line_height(33.0 * k).job(width));
        (title, line)
    });
    let room = floor - card.top() - 28.0;
    let mut last = None;
    for (title, line) in made {
        let high = title.size().y + 8.0 + line.size().y;
        last = Some((title, line, high));
        if high <= room {
            break;
        }
    }
    let Some((title, line, high)) = last else { return rects };
    let mut y = card.top() + 28.0 + ((room - high) * 0.5).max(0.0);
    let h = title.size().y;
    p.galley(pos2(TEXT_X, y), title, theme::fg());
    y += h + 8.0;
    p.galley(pos2(TEXT_X, y), line, theme::fg_2());
    for (i, (rect, (_, icon, label, main))) in rects.iter().zip(&says.buttons).enumerate() {
        let on = pointed.contains(&Some(i));
        let (fill, ink): (Color32, Color32) = if *main { (theme::accent(), theme::on_accent()) } else { (theme::white(if on { 0.2 } else { 0.11 }), theme::fg()) };
        p.add(egui::Shape::mesh(widgets::squircle_mesh_fast(*rect, theme::squircle(24.0), fill, 1.0)));
        if on {
            p.rect_stroke(rect.shrink(1.5), theme::radius(24.0), Stroke::new(3.0, theme::alpha(ink, 0.7)), egui::StrokeKind::Inside);
        }
        widgets::icon(&p, pos2(rect.left() + 42.0, rect.center().y), icon, 30.0, ink);
        let made = |size: f32| Txt::new(*label, size).weight(weight::SEMIBOLD).color(ink);
        let room = rect.width() - 94.0;
        let natural = p.layout_job(made(25.0).job(f32::INFINITY)).size().x;
        widgets::text_truncated(&p, pos2(rect.left() + 68.0, rect.center().y), Align2::LEFT_CENTER, &made(25.0 * (room / natural).clamp(0.6, 1.0)), room + 4.0);
    }
    rects
}

/// The person turned away from it, or left it behind.
fn left(place: &Matrix34, head: &Matrix34) -> bool {
    let (eyes, at) = (space::position(head), space::position(place));
    let to = [at[0] - eyes[0], at[2] - eyes[2]];
    let far = (to[0] * to[0] + to[1] * to[1]).sqrt();
    let ahead = [-head.m[0][2], -head.m[2][2]];
    let long = (ahead[0] * ahead[0] + ahead[1] * ahead[1]).sqrt();
    far > LEFT_BEHIND || (far > 0.15 && long > 0.3 && (to[0] * ahead[0] + to[1] * ahead[1]) / (far * long) < TURNED.cos())
}

impl SpaceCard {
    /// What there is to say of `status` now; `clear`: no menu, dashboard or bare head in the way.
    fn step(&mut self, status: &SpaceStatus, clear: bool, now: Instant) {
        let was = if let Some(Why::Guides { way }) = self.why { Some(way) } else { None };
        let goes_on = under_way(&status.calibration, was);
        let n = status.jumped.as_ref().map_or(0, |j| j.n);
        let new = self.jump.is_some_and(|was| n > was);
        self.jump = Some(n);
        self.why = match self.why {
            _ if goes_on.is_some() => goes_on.map(|way| Why::Guides { way }),
            Some(Why::Guides { way }) => told_for(&status.calibration).filter(|_| !self.cancelled).map(|long| Why::Ended { until: now + long, way }),
            _ if new => Some(Why::Jump { until: None, told: now }),
            Some(Why::Jump { until: None, told }) if clear => Some(Why::Jump { until: Some(now + SAYS_JUMP), told }),
            Some(Why::Jump { until: None, told }) if now.saturating_duration_since(told) > WAITS => None,
            Some(Why::Jump { until: Some(until), .. } | Why::Ended { until, .. }) if now >= until => None,
            // Undone, or taken over by a page.
            Some(Why::Jump { .. }) if n == 0 => None,
            why => why,
        };
        self.cancelled &= goes_on.is_some();
    }

    fn says(&self, status: &SpaceStatus) -> Option<Says> {
        match self.why? {
            Why::Jump { .. } => of_jump(status),
            Why::Guides { .. } => status.view().map(of_view),
            Why::Ended { way, .. } => of_end(status, way),
        }
    }

    /// Something of it is up or about to be.
    pub(super) fn active(&self) -> bool {
        self.why.is_some() || self.visible
    }

    fn hide(&mut self, overlay: &vr::Overlay) {
        if let Some((handle, ..)) = self.shown.as_ref().filter(|_| self.visible) {
            let _ = overlay.hide(*handle);
        }
        self.visible = false;
        self.place = None;
    }

    pub(super) fn destroy(&mut self, overlay: &vr::Overlay) {
        if let Some((handle, ..)) = self.shown.take() {
            let _ = overlay.destroy(handle);
        }
        (self.wide, self.stands) = (0.0, None);
        self.visible = false;
    }

    /// One turn: the lasers to draw on it.
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, clear: bool) -> [Option<Laser>; 2] {
        let now = Instant::now();
        let time = now.saturating_duration_since(*self.began.get_or_insert(now)).as_secs_f64();
        let status = cx.snap.steamvr.space.clone();
        self.step(&status, clear, now);
        let says = self.says(&status).filter(|_| clear);
        let Some(says) = says else {
            cx.actions.set_card_block([false; 2]);
            self.hide(cx.overlay);
            return [None, None];
        };
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
        let head = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute);
        if let Some(head) = &head {
            if self.place.as_ref().is_none_or(|place| left(&place.transform, head)) {
                self.place = Some(Quad { transform: space::before_eyes(head, AWAY, UNDER), width: WIDTH_M, height: WIDTH_M * PX[1] as f32 / PX[0] as f32 });
            }
            // (The mirror was opened before it, or carried there, or they went up to it.)
            if let Some(nearer) = self.place.zip(cx.mirror).and_then(|(place, mirror)| place.before(&mirror, space::position(head))) {
                self.place = Some(nearer);
            }
        }
        let Some(quad) = self.place else { return [None, None] };
        let place = quad.transform;
        if self.shown.is_none() && !self.refused {
            match crate::overlay::slots::create(cx.overlay, &format!("{key}.space-card"), "N4N0 play space") { // i18n: not shown (a name for SteamVR)
                Ok(handle) => {
                    let _ = cx.overlay.set_sort_order(handle, ORDER);
                    let _ = cx.overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
                    self.shown = Some((handle, Canvas::new(PX[0], PX[1]), Presented::default()));
                }
                Err(code) => {
                    self.refused = true;
                    crate::overlay::vr_log::line(&format!("space card: SteamVR would not make its overlay ({code})")); // i18n: not shown (a log's line)
                }
            }
        }
        let Some((handle, canvas, presented)) = self.shown.as_mut() else { return [None, None] };
        let handle = *handle;
        // Where the lasers are on it.
        let tips = cx.actions.lasers(cx.steamvr, 0.0);
        let hits: [Option<space::Hit>; 2] = std::array::from_fn(|h| {
            let (origin, direction) = space::ray(tips[h].as_ref()?);
            quad.hit(origin, direction, 0.0)
        });
        let on: [Option<usize>; 2] = std::array::from_fn(|h| {
            let hit = hits[h]?;
            let at = pos2(hit.uv[0] * PX[0] as f32, hit.uv[1] * PX[1] as f32);
            self.rects.iter().position(|r| r.expand(6.0).contains(at)).filter(|i| *i < says.buttons.len())
        });
        let active = cx.actions.blocked_active();
        let triggers = cx.actions.orbit_triggers(cx.steamvr, active);
        let pressed = (0..2).find(|&h| self.visible && active[h] && triggers[h] && !self.triggers_was[h]).and_then(|h| on[h]).and_then(|i| says.buttons.get(i));
        self.triggers_was = triggers;
        if let Some((ask, ..)) = pressed {
            cx.backend.vr_space(*ask);
            self.cancelled = *ask == Ask::Cancel;
            if matches!(self.why, Some(Why::Jump { .. } | Why::Ended { .. })) {
                self.why = None;
            }
        }
        // Looked at with a laser it stays.
        if let (Some(Why::Jump { until: Some(until), .. } | Why::Ended { until, .. }), true) = (self.why.as_mut(), hits.iter().any(Option::is_some)) {
            *until = (*until).max(now + Duration::from_secs(1));
        }
        let moves = matches!(says.art, Art::Shaking { .. } | Art::Moving { .. });
        let is = (status, on, orbiters_i18n::language(), matches!(self.why, Some(Why::Jump { .. })));
        let due = self.painted.as_ref() != Some(&is) || moves && self.painted_at.is_none_or(|t| now.saturating_duration_since(t) >= MOVES_EVERY);
        if due {
            self.painted = Some(is);
            self.painted_at = Some(now);
            let rects = &mut self.rects;
            canvas.paint_ui(time, |ui| *rects = paint(ui, &says, on, time));
            let damage = canvas.damage();
            presented.hand_over(damage, now, |r| cx.presenter.show_part(cx.overlay, handle, canvas.pixels(), PX[0], PX[1], r));
        }
        if self.wide != quad.width {
            self.wide = quad.width;
            let _ = cx.overlay.set_width_in_meters(handle, quad.width);
        }
        // (It stands where it opened: told once.)
        if self.stands != Some(place) {
            self.stands = cx.overlay.set_transform_absolute(handle, &place).is_ok().then_some(place);
        }
        if !self.visible {
            self.visible = cx.overlay.show(handle).is_ok();
        }
        // A squeeze already in the game stays there when its laser crosses the card.
        cx.actions.set_card_block(std::array::from_fn(|h| self.visible && hits[h].is_some() && (!triggers[h] || active[h])));
        let Some(head) = head else { return [None, None] };
        let devices = [cx.steamvr.controller_index(vr::ControllerRole::LeftHand), cx.steamvr.controller_index(vr::ControllerRole::RightHand)];
        std::array::from_fn(|h| {
            let (hit, device) = hits[h].zip(devices[h])?;
            Some(Laser { device, finger: None, grip: poses.get(device as usize)?.device_to_absolute, tip: tips[h]?, eyes: space::position(&head), end: hit.point, surface: place, pressed: triggers[h] })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vr_space::shaking::{Jumped, Shaken, Shaking};

    fn status(calibration: Calibration, jumped: Option<Jumped>) -> SpaceStatus {
        SpaceStatus { calibration, jumped, ..Default::default() }
    }

    #[test]
    fn a_jump_is_told_once_for_five_seconds_and_after_a_menu_that_was_in_the_way() {
        let mut card = SpaceCard::default();
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let jumped = |n| status(Calibration::Lined { within_mm: 4 }, Some(Jumped { n, cm: Some(63) }));
        card.step(&jumped(3), true, at(0));
        assert!(!card.active(), "one from before this overlay is not told again");
        card.step(&jumped(4), true, at(100));
        card.step(&jumped(4), true, at(110));
        let says = card.says(&jumped(4)).unwrap();
        assert_eq!(says.buttons.iter().map(|b| b.0).collect::<Vec<_>>(), [Ask::UndoJump, Ask::QuickShake]);
        card.step(&jumped(4), true, at(5000));
        assert!(card.active());
        card.step(&jumped(4), true, at(5200));
        assert!(!card.active());
        // Under a menu it waits, not for ever.
        card.step(&jumped(5), false, at(6000));
        card.step(&jumped(5), false, at(16_000));
        card.step(&jumped(5), true, at(16_100));
        card.step(&jumped(5), true, at(20_000));
        assert!(card.active());
        card.step(&jumped(5), true, at(21_200));
        card.step(&jumped(6), false, at(22_000));
        card.step(&jumped(6), false, at(43_000));
        assert!(!card.active());
        // Nobody saw how far: nothing to undo.
        let adrift = status(Calibration::Lined { within_mm: 4 }, Some(Jumped { n: 7, cm: None }));
        card.step(&adrift, true, at(44_000));
        assert_eq!(card.says(&adrift).unwrap().buttons.iter().map(|b| b.0).collect::<Vec<_>>(), [Ask::QuickShake]);
    }

    #[test]
    fn a_shake_is_guided_until_it_ends_and_its_end_is_said() {
        let mut card = SpaceCard::default();
        let t = Instant::now();
        let shaking = status(Calibration::Shaking(Shaking::default()), None);
        card.step(&shaking, true, t);
        assert!(card.says(&shaking).is_some_and(|s| s.buttons.iter().any(|b| b.0 == Ask::Cancel)));
        let done = status(Calibration::Lined { within_mm: 3 }, None);
        card.step(&done, true, t + Duration::from_secs(9));
        assert!(card.says(&done).is_some_and(|s| s.buttons.is_empty() && s.line.contains('3')));
        card.step(&done, true, t + Duration::from_secs(18));
        assert!(!card.active());
    }

    /// Only the shaking was guided once the menu was closed: whoever drew their eights stood before nothing, and never read that it had not worked.
    #[test]
    fn the_eight_movements_are_guided_as_the_shake_is_and_a_failure_offers_both_ways() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        for (way, begins) in [(Ask::Calibrate, Calibration::Looking), (Ask::Shake, Calibration::Shaking(Shaking::default()))] {
            let mut card = SpaceCard::default();
            card.step(&status(begins.clone(), None), true, t);
            if way == Ask::Calibrate {
                let measuring = status(Calibration::Measuring { done: 0.4, within_mm: Some(7), advice: vr_space::Advice::TurnMore }, None);
                card.step(&measuring, true, at(4));
                let says = card.says(&measuring).unwrap();
                assert!(says.line.contains("40") && matches!(says.art, Art::Moving { .. }), "how far it is, and what helps");
                assert_eq!(says.buttons.iter().map(|b| b.0).collect::<Vec<_>>(), [Ask::Cancel]);
            }
            let failed = status(Calibration::Failed, None);
            card.step(&failed, true, at(60));
            let says = card.says(&failed).expect("why not is said");
            let other = if way == Ask::Shake { Ask::Calibrate } else { Ask::Shake };
            assert_eq!(says.buttons.iter().map(|b| b.0).collect::<Vec<_>>(), [way, other, Ask::Cancel]);
            card.step(&failed, true, at(80));
            assert!(card.active(), "it stays until it is read");
            card.step(&failed, true, at(91));
            assert!(!card.active());
            // Left with its own Cancel: nothing more is said, whatever there was before.
            card.step(&status(begins, None), true, at(100));
            card.cancelled = true;
            card.step(&status(Calibration::Lined { within_mm: 3 }, None), true, at(101));
            assert!(!card.active() && !card.cancelled);
        }
    }

    #[test]
    fn it_opens_before_the_person_and_comes_along_when_they_turn_away() {
        let head = |turn: f32, x: f32| {
            let (s, c) = turn.sin_cos();
            Matrix34 { m: [[c, 0.0, s, x], [0.0, 1.0, 0.0, 1.7], [-s, 0.0, c, 0.0]] }
        };
        let place = space::before_eyes(&head(0.4, 0.0), AWAY, UNDER);
        // Before the sheet the avatar is seen on.
        assert!(space::length(space::sub(space::position(&place), space::position(&head(0.4, 0.0)))) < 0.65);
        assert!(!left(&place, &head(0.4, 0.0)) && !left(&place, &head(1.2, 0.2)));
        assert!(left(&place, &head(2.0, 0.0)) && left(&place, &head(0.4, 3.0)));
    }

    /// Written to `ORBITERS_SPACE_CARD_SHOTS` too when it is set, for a person to look at.
    #[test]
    fn everything_it_says_fits_in_every_language() {
        let trackers = |done| vec![("waist".to_string(), done), ("left_foot".to_string(), false), ("right_foot".to_string(), false)];
        let shaking = |s: Shaking| Calibration::Shaking(s);
        let jump = |cm| Some(Jumped { n: 1, cm });
        let cases = [
            ("jump", status(Calibration::Lined { within_mm: 4 }, jump(Some(63))), false),
            ("adrift", status(Calibration::Lined { within_mm: 4 }, jump(None)), false),
            ("first", status(shaking(Shaking { trackers: trackers(false), ..Default::default() }), None), true),
            ("held", status(shaking(Shaking { trackers: trackers(false), held: Some("waist".into()), done: 0.6, so_far_mm: Some(120), ..Default::default() }), None), true),
            ("loose", status(shaking(Shaking { trackers: trackers(false), held: Some("left_foot".into()), done: 0.3, loose: true, ..Default::default() }), None), true),
            ("next", status(shaking(Shaking { trackers: trackers(true), last: Some(Shaken::Good), within_mm: Some(9), ..Default::default() }), None), true),
            ("lost", status(shaking(Shaking { trackers: trackers(false), last: Some(Shaken::Lost), quick: true, ..Default::default() }), None), true),
            ("done", status(Calibration::Lined { within_mm: 3 }, None), true),
            ("eight-looking", status(Calibration::Looking, None), true),
            ("eight-measured", status(Calibration::Measuring { done: 0.62, within_mm: Some(11), advice: vr_space::Advice::Tighter }, None), true),
            ("failed", status(Calibration::Failed, None), true),
        ];
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::set_language_here(language);
            for (name, status, shake) in &cases {
                let says = match *name {
                    "done" | "failed" => of_end(status, Ask::Shake),
                    _ if *shake => status.view().map(of_view),
                    _ => of_jump(status),
                }
                .unwrap();
                let mut canvas = Canvas::new(PX[0], PX[1]);
                let mut rects = Vec::new();
                for k in 0..3 {
                    canvas.paint_ui(k as f64 * 0.1, |ui| rects = paint(ui, &says, [Some(0), None], 0.31));
                }
                assert_eq!(rects.len(), says.buttons.len());
                assert!(rects.iter().all(|r| r.right() <= PX[0] as f32 - 36.0 && r.width() >= 120.0), "{language:?} {name}: {rects:?}");
                if let Ok(dir) = std::env::var("ORBITERS_SPACE_CARD_SHOTS") {
                    crate::overlay::menu_pages::write_png(&std::path::Path::new(&dir).join(format!("card-{name}-{}.png", language.tag())), PX[0], PX[1], canvas.pixels()).unwrap();
                }
            }
        }
    }
}
