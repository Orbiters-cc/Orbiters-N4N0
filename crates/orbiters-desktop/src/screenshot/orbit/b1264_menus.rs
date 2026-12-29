//! `--only b1264-menus`: our own wheel and Quick Menu while the avatar is worn before VRChat has an instance, as a headset lays them,
//! seen straight on, in English and German. Nothing of VRChat's is under them: there is none.

use super::*;
use crate::overlay::orbit::before::{Page, Pick, Shown, Worn};
use crate::overlay::floating::space::{self, V3};
use crate::overlay::orbit::vr::{self, Open};
use crate::overlay::worn::lining_up;
use egui::Pos2;
use orbiters_core::settings::OrbitSettings;

/// Pixels a unit.
const K: f32 = 2.0;

struct Room {
    from: Pos2,
    size: [u32; 2],
    image: Vec<u8>,
}

impl Room {
    fn new(parts: &[Placed]) -> Self {
        let bounds = parts.iter().fold(egui::Rect::NOTHING, |b, p| b.union(p.rect)).expand(24.0);
        let size = [(bounds.width() * K).ceil() as u32, (bounds.height() * K).ceil() as u32];
        let mut ground = Canvas::new(size[0], size[1]);
        ground.paint(0.0, |p| {
            p.rect_filled(egui::Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32)), 0.0, Color32::from_rgb(52, 62, 74));
        });
        Self { from: bounds.min, size, image: ground.pixels().to_vec() }
    }

    fn lay(&mut self, placed: &Placed, facts: &Facts, hover: Option<usize>) {
        let at = |p: Pos2| ((p - self.from) * K).to_pos2().round();
        let on = Placed { zone: placed.zone, rect: egui::Rect::from_min_max(at(placed.rect.min), at(placed.rect.max)), center: pos2(0.0, 0.0), unit: K * placed.unit };
        let (pixels, px) = picture(&on, facts, hover, None);
        blit(&mut self.image, self.size[0], &pixels, px, on.rect.min);
    }

    fn save(self, out: &Path, name: &str) -> anyhow::Result<()> {
        let path = out.join(format!("{name}.png"));
        save_png(&path, &over_ground(&self.image, self.size[0], self.size[1]))?;
        println!("{}", path.display());
        Ok(())
    }
}

fn wheel(out: &Path, name: &str, facts: &Facts, ring: bool, hover: Option<Pick>) -> anyhow::Result<()> {
    let settings = OrbitSettings { wheel_right: ring, ..OrbitSettings::default() };
    let mut parts: Vec<Placed> = Zone::around(Around::Wheel).iter().map(|z| vr::wheel_place(*z)).collect();
    vr::own_places(Open::Wheel(1), &settings, &mut parts);
    parts.retain(|p| p.zone.group().is_none() && (!p.zone.only_while_needed() || panels::needed(p.zone, facts)));
    let mut room = Room::new(&parts);
    for p in &parts {
        let at = hover.filter(|_| p.zone == Zone::WheelMenu).and_then(|pick| panels::items(p.zone, p.logical(), facts).iter().position(|i| i.action == panels::Action::Before(pick)));
        room.lay(p, facts, at);
    }
    room.save(out, name)
}

fn quick_menu(out: &Path, name: &str, facts: &Facts, hand: usize, hover: Option<usize>) -> anyhow::Result<()> {
    quick_menu_with(out, name, facts, hand, hover, None)
}

/// The size of a sheet's page here, in pixels.
pub fn page_px() -> [u32; 2] {
    let page = vr::sheet_place(Zone::Takeover).rect;
    [(page.width() * K).round() as u32, (page.height() * K).round() as u32]
}

/// Our own Quick Menu as it opens: Home on its page (`home`: its picture, of [`page_px`]).
pub fn on_home(out: &Path, name: &str, worn: Worn, hand: usize, home: &[u8]) -> anyhow::Result<()> {
    let facts = Facts {
        before: Some(Shown { worn, page: Page::First, lit: None }),
        recent: recent(),
        n4n0: true,
        vr_close: true,
        can_states: true,
        wing_on_the_left: hand == 1,
        sheet: Some(panels::Sheet::Launcher),
        sheet_title: "Home".into(),
        ..Default::default()
    };
    quick_menu_with(out, name, &facts, hand, None, Some(home))
}

fn quick_menu_with(out: &Path, name: &str, facts: &Facts, hand: usize, hover: Option<usize>, home: Option<&[u8]>) -> anyhow::Result<()> {
    let mut parts = vr::quick_menu_places(hand);
    vr::own_places(Open::QuickMenu(hand), &OrbitSettings::default(), &mut parts);
    parts.retain(|p| !p.zone.only_while_needed() || panels::needed(p.zone, facts));
    let mut parts: Vec<Placed> = parts.into_iter().map(|p| vr::clear_of_sheet(p, true)).collect();
    let back = vr::clear_of_sheet(vr::sheet_place(Zone::SheetBack), true);
    parts.push(back);
    let mut room = Room::new(&parts);
    for p in parts.iter().filter(|p| p.zone != Zone::SheetBack) {
        room.lay(p, facts, hover.filter(|_| p.zone == Zone::QmBefore));
    }
    let plane = vr::Plane { frame: crate::overlay::floating::space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]), unit: 1.0 };
    let (_, mut pixels, px) = vr_sheet(facts, facts.sheet.unwrap_or(panels::Sheet::All), &plane);
    if let Some(home) = home {
        let top = ((vr::sheet_place(Zone::Takeover).rect.top() - vr::sheet_place(Zone::SheetBack).rect.top()) * K).round() as u32;
        let (back_pixels, _) = sharp_picture(&back, facts, None, K);
        pixels = vr::compose_sheet(&back_pixels, px, home, page_px(), top);
    }
    let (width, at) = (room.size[0], ((back.rect.min - room.from) * K).to_pos2().round());
    blit(&mut room.image, width, &pixels, px, at);
    room.save(out, name)
}

/// An eye that looks straight ahead along `ahead` (level, but for `down` radians), and what it sees of the room.
struct Eye {
    at: V3,
    ahead: V3,
    down: f32,
}

const SEEN: [u32; 2] = [1500, 1400];

impl Eye {
    fn pixel(&self, p: V3) -> Pos2 {
        let d = space::sub(p, self.at);
        let right = space::cross(self.ahead, [0.0, 1.0, 0.0]);
        let (far, up) = (space::dot(d, self.ahead), d[1]);
        let (s, c) = self.down.sin_cos();
        let (z, y) = (far * c - up * s, up * c + far * s);
        let k = 1050.0 / z.max(0.05);
        pos2(SEEN[0] as f32 / 2.0 + space::dot(d, right) * k, SEEN[1] as f32 / 2.0 - y * k)
    }

    /// A picture whose corners (top left and around) are there, laid into `image`.
    fn lay(&self, image: &mut [u8], pixels: &[u8], px: [u32; 2], corners: [V3; 4]) {
        let [a, b, _, d] = corners.map(|c| self.pixel(c));
        let bounds = corners.iter().fold(egui::Rect::NOTHING, |r, c| r.union(egui::Rect::from_pos(self.pixel(*c))));
        let (u, v) = (b - a, d - a);
        let area = u.x * v.y - u.y * v.x;
        for y in bounds.min.y.max(0.0) as u32..(bounds.max.y.max(0.0) as u32 + 1).min(SEEN[1]) {
            for x in bounds.min.x.max(0.0) as u32..(bounds.max.x.max(0.0) as u32 + 1).min(SEEN[0]) {
                let q = pos2(x as f32 + 0.5, y as f32 + 0.5) - a;
                let (s, t) = ((q.x * v.y - q.y * v.x) / area, (u.x * q.y - u.y * q.x) / area);
                if !(0.0..1.0).contains(&s) || !(0.0..1.0).contains(&t) {
                    continue;
                }
                let from = 4 * ((t * px[1] as f32) as usize * px[0] as usize + (s * px[0] as f32) as usize);
                let to = 4 * (y * SEEN[0] + x) as usize;
                let through = 255 - pixels[from + 3] as u32;
                (0..4).for_each(|k| image[to + k] = (pixels[from + k] as u32 + image[to + k] as u32 * through / 255).min(255) as u8);
            }
        }
    }
}

/// Lining up, on a stand-in's body: the marks as someone before them sees them, and what they see themselves: the mirror's place and the words.
fn lining_up(out: &Path, tag: &str) -> anyhow::Result<()> {
    use orbiters_character::glam::Vec3;
    use orbiters_character::wear::{Pose, Role, Tracked};
    let v = Vec3::new;
    let part = |side: f32, up: f32, ahead: f32| v(side, up, ahead);
    let bones = [(part(0.0, 1.0, 0.0), part(0.0, 1.42, 0.0), 0.24), (part(0.0, 1.42, 0.0), part(0.0, 1.62, 0.02), 0.13)];
    let limbs = [-1.0f32, 1.0].map(|s| {
        [(part(s * 0.1, 0.95, 0.0), part(s * 0.1, 0.5, 0.02), 0.14), (part(s * 0.1, 0.5, 0.02), part(s * 0.1, 0.08, 0.0), 0.1), (part(s * 0.1, 0.06, 0.0), part(s * 0.11, 0.04, 0.16), 0.08), (part(s * 0.17, 1.38, 0.0), part(s * 0.24, 1.1, 0.0), 0.09), (part(s * 0.24, 1.1, 0.0), part(s * 0.27, 0.84, 0.05), 0.07)]
    });
    let on = |id, role, at, part| Tracked { id, role, at: Pose::new(at, Default::default()), part };
    let trackers = [
        on(3, Some(Role::Waist), v(0.05, 1.08, 0.17), Some(part(0.0, 0.98, 0.0))),
        on(4, Some(Role::FootL), v(-0.17, 0.15, 0.12), Some(part(-0.1, 0.08, 0.0))),
        on(5, Some(Role::FootR), v(0.12, 0.13, 0.09), Some(part(0.1, 0.08, 0.0))),
        on(6, Some(Role::KneeL), v(-0.16, 0.62, 0.1), Some(part(-0.1, 0.5, 0.02))),
        on(7, Some(Role::ElbowR), v(0.36, 1.2, 0.04), Some(part(0.24, 1.1, 0.0))),
        on(8, None, v(0.75, 0.78, 0.1), None),
    ];
    let figure = |eye: &Eye, turned: bool, at: V3| {
        let mut ground = Canvas::new(SEEN[0], SEEN[1]);
        let there = |p: Vec3| eye.pixel([at[0] + p.x, at[1] + p.y, at[2] + if turned { p.z } else { -p.z }]);
        ground.paint(0.0, |p| {
            p.rect_filled(egui::Rect::from_min_size(Pos2::ZERO, vec2(SEEN[0] as f32, SEEN[1] as f32)), 0.0, Color32::from_rgb(52, 62, 74));
            if turned {
                let glass = egui::Rect::from_two_pos(eye.pixel([-0.7, 0.15, -1.1]), eye.pixel([0.7, 1.85, -1.1]));
                p.rect_filled(glass, 0.0, Color32::from_rgb(74, 86, 100));
            }
            for (a, b, wide) in bones.iter().chain(limbs.iter().flatten()) {
                let size = wide * (eye.pixel(space::add(at, [0.0, 1.0, 0.0])) - eye.pixel(at)).length();
                let ink = Color32::from_rgb(150, 160, 172);
                p.line_segment([there(*a), there(*b)], egui::Stroke::new(size, ink));
                for c in [a, b] { p.circle_filled(there(*c), size / 2.0, ink); }
            }
            p.circle_filled(there(v(0.0, 1.68, 0.03)), 0.12 * (eye.pixel(space::add(at, [0.0, 1.0, 0.0])) - eye.pixel(at)).length(), Color32::from_rgb(150, 160, 172));
        });
        ground.pixels().to_vec()
    };
    let before = Eye { at: [0.35, 1.25, -1.75], ahead: space::unit([-0.2, 0.0, 1.0]).unwrap_or([0.0, 0.0, 1.0]), down: 0.18 };
    let mut image = figure(&before, false, [0.0; 3]);
    for t in &trackers {
        let laid = lining_up::lay(t, before.at);
        for (at, long) in laid.line.into_iter().chain([(laid.tracker, 0.0)]) {
            let px = lining_up::pixels(long);
            let mut mark = Canvas::new(px[0], px[1]);
            let pixels = mark.paint(0.0, |p| lining_up::paint_mark(p, px, laid.known)).to_vec();
            before.lay(&mut image, &pixels, px, lining_up::corners(&at, long));
        }
    }
    let path = out.join(format!("b1264-lining-up-marks-{tag}.png"));
    save_png(&path, &over_ground(&image, SEEN[0], SEEN[1]))?;
    println!("{}", path.display());
    let own = Eye { at: [0.0, 1.6, 0.0], ahead: [0.0, 0.0, -1.0], down: 0.0 };
    let mut image = figure(&own, true, [0.0, 0.0, -2.2]);
    let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], own.at);
    own.lay(&mut image, lining_up::words_canvas().pixels(), lining_up::WORDS_PX, lining_up::words_corners(&head));
    let path = out.join(format!("b1264-lining-up-{tag}.png"));
    save_png(&path, &over_ground(&image, SEEN[0], SEEN[1]))?;
    println!("{}", path.display());
    Ok(())
}

/// The play space being measured, as whoever shakes a tracker sees it: before the first shake, on the way and once it is known. The real trackers,
/// which nobody in the headset sees, are drawn as grey spots under the marks: that is where those have to arrive.
pub fn measured(out: &Path, tag: &str) -> anyhow::Result<()> {
    use crate::overlay::space_live::{self, Live};
    use orbiters_smooth::calibrate::{exp, Rigid};
    let eye = Eye { at: [0.0, 1.6, 0.0], ahead: [0.0, 0.0, -1.0], down: 0.5 };
    let at = |x: f64, y: f64, z: f64, turned: f64| Rigid { q: exp([0.0, turned, 0.0]), t: [x, y, z] };
    let ours = [(0, at(0.0, 1.6, 0.0, 0.0)), (1, at(-0.32, 1.0, -0.6, 0.0)), (2, at(0.12, 1.12, -0.75, 0.0))];
    let real = [(3, at(0.15, 1.16, -0.73, 0.4)), (4, at(-0.35, 0.1, -1.5, 0.2)), (5, at(0.2, 0.1, -1.6, -0.3)), (6, at(0.75, 0.5, -1.7, 0.9))];
    // Where the second system's space belongs in the headset's; SteamVR has it nowhere near.
    let belongs = at(0.35, 0.12, -0.3, 0.45);
    let raw: Vec<_> = ours.iter().map(|(i, r)| (*i, space_live::matrix(r))).chain(real.iter().map(|(i, r)| (*i, space_live::matrix(&belongs.inverse().then(r))))).collect();
    let about = belongs.inverse().then(&real[0].1).t;
    for (step, part, done, held) in [("1-before", 0.0, 0.0, true), ("2-on-its-way", 0.55, 0.45, true), ("3-nearly", 0.92, 0.85, true), ("4-there", 1.0, 1.0, false)] {
        let mut live = Live::new(Rigid::IDENTITY.toward_about(&belongs, about, part), Rigid::IDENTITY, 0.0);
        (live.trackers, live.done, live.held) = (0b111_1000, done, held.then_some((2, 3)));
        let laid = space_live::lay(&live, 1.0, &raw, &space_live::matrix(&Rigid::IDENTITY), &mut Vec::new());
        let mut ground = Canvas::new(SEEN[0], SEEN[1]);
        let mut image = ground
            .paint(0.0, |p| {
                p.rect_filled(egui::Rect::from_min_size(Pos2::ZERO, vec2(SEEN[0] as f32, SEEN[1] as f32)), 0.0, Color32::from_rgb(52, 62, 74));
                let floor = egui::Stroke::new(2.0, Color32::from_rgb(70, 82, 96));
                for k in -4..=4 {
                    let x = k as f32 * 0.5;
                    p.line_segment([eye.pixel([x, 0.0, -0.9]), eye.pixel([x, 0.0, -4.0])], floor);
                }
                for k in 2..=8 {
                    let z = k as f32 * -0.5;
                    p.line_segment([eye.pixel([-2.0, 0.0, z]), eye.pixel([2.0, 0.0, z])], floor);
                }
                for (_, r) in &real {
                    p.circle_filled(eye.pixel(r.t.map(|v| v as f32)), 14.0, Color32::from_rgb(110, 120, 132));
                }
                for (_, r) in &ours[1..] {
                    let [x, y, z] = r.t.map(|v| v as f32);
                    p.line_segment([eye.pixel([x, y + 0.02, z - 0.03]), eye.pixel([x, y - 0.05, z + 0.07])], egui::Stroke::new(36.0, Color32::from_rgb(28, 32, 38)));
                }
            })
            .to_vec();
        for (pixels, px, corners) in space_live::pictures(&laid) {
            eye.lay(&mut image, &pixels, px, corners);
        }
        let path = out.join(format!("b1291-calibration-{step}-{tag}.png"));
        save_png(&path, &over_ground(&image, SEEN[0], SEEN[1]))?;
        println!("{}", path.display());
    }
    Ok(())
}

pub fn shots(out: &Path) -> anyhow::Result<()> {
    let facts = |worn: Worn, page: Page, lit: Option<Pick>| Facts {
        before: Some(Shown { worn, page, lit }),
        recent: recent(),
        n4n0: true,
        vr_close: true,
        can_states: true,
        music: Some(("Morning Tide".into(), true)),
        ..Default::default()
    };
    let plain = Worn::default();
    let trackers = Worn { trackers: true, ..plain };
    let mirror = Worn { mirror: true, ..trackers };
    for language in [orbiters_i18n::Language::En, orbiters_i18n::Language::De] {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            let tag = language.tag();
            lining_up(out, tag)?;
            wheel(out, &format!("b1264-wheel-{tag}"), &facts(trackers, Page::First, None), true, None)?;
            wheel(out, &format!("b1264-wheel-mirror-{tag}"), &facts(trackers, Page::First, Some(Pick::Mirror)), true, None)?;
            wheel(out, &format!("b1264-wheel-mirror-on-{tag}"), &facts(mirror, Page::First, None), true, None)?;
            wheel(out, &format!("b1264-wheel-options-{tag}"), &facts(mirror, Page::Options, Some(Pick::Calibrate)), true, None)?;
            wheel(out, &format!("b1264-wheel-no-trackers-{tag}"), &facts(plain, Page::First, Some(Pick::Options)), false, None)?;
            for (hand, name) in [(0, "left"), (1, "right")] {
                let all = |worn| Facts { wing_on_the_left: hand == 1, sheet: Some(panels::Sheet::All), sheet_title: "All tools".into(), ..facts(worn, Page::First, None) };
                quick_menu(out, &format!("b1264-quick-menu-{name}-{tag}"), &all(trackers), hand, None)?;
                quick_menu(out, &format!("b1264-quick-menu-{name}-mirror-on-{tag}"), &all(Worn { mirror: true, ..plain }), hand, Some(0))?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// `--only b1264-update`: the update button over the Quick Menu's tiles in each of its states, in a headset on either hand and around
/// VRChat's window, in English, French and German; then in the retro look and in the strip.
pub fn update_shots(out: &Path) -> anyhow::Result<()> {
    use crate::state::{CaptureState, Snapshot, UpdateState};
    use crate::update_offer::in_the_menus;
    use orbiters_core::settings::{MenuLook, OrbitLayout, OrbitSettings};
    let hd = vec2(1280.0, 720.0);
    let snap = |state: UpdateState| {
        let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
        snap.update.state = state;
        snap
    };
    let version = || "0.3.19".to_string();
    let ready = |blocked| UpdateState::Ready { version: version(), notes: String::new(), older: false, blocked };
    let mut waiting = snap(ready(false));
    waiting.capture.state = CaptureState::Recording;
    waiting.update.restart_when_idle = true;
    let mut failed = snap(UpdateState::Failed { message: String::new() });
    failed.update.download_failed = Some(version());
    let states = [
        ("ready", snap(ready(false)), false),
        ("asked", snap(ready(false)), true),
        ("downloading", snap(UpdateState::Downloading { version: version(), fraction: 0.45 }), false),
        ("waiting", waiting, false),
        ("restarting", snap(UpdateState::Restarting { version: version(), notes: String::new(), older: false }), false),
        ("blocked", snap(ready(true)), false),
        ("failed", failed, false),
    ];
    let facts = |snap: &Snapshot, armed: bool, pointed: bool, desktop: bool, orbit: OrbitSettings| {
        let recording = snap.capture.state == CaptureState::Recording;
        let mut facts = Facts {
            recent: recent(),
            n4n0: true,
            can_states: true,
            desktop,
            vr_close: !desktop,
            recording,
            recording_seconds: recording.then_some(83),
            capture_busy: recording,
            music: Some(("Morning Tide".into(), true)),
            update: in_the_menus(snap, None, armed),
            pointed: pointed.then_some(panels::Action::Update),
            orbit,
            ..Default::default()
        };
        facts.corner.armed = armed.then_some(panels::Action::Update);
        facts
    };
    let hover = |facts: &Facts, zone: Zone, size: egui::Vec2| facts.pointed.and_then(|a| panels::items(zone, size, facts).iter().position(|i| i.action == a));
    let headset = |name: &str, hand: usize, facts: &Facts| {
        let facts = Facts { wing_on_the_left: hand == 1, ..facts.clone() };
        vr_wing_flat_on(hand, name, out, &facts, |zone, size| hover(&facts, zone, size))
    };
    let screen = |name: &str, facts: &Facts| -> anyhow::Result<()> {
        let (w, h) = (hd.x as u32, hd.y as u32);
        let mut ground = Canvas::new(w, h);
        stand_in_menu(Around::QuickMenu, hd, &mut ground);
        let mut image = ground.pixels().to_vec();
        let mut places = zones::layout_as(Around::QuickMenu, hd, facts.orbit.layout == OrbitLayout::Strip);
        places.retain(|p| !p.zone.only_while_needed() || panels::needed(p.zone, facts));
        panels::over_the_update(&mut places, facts);
        for placed in places {
            let (pixels, px) = picture(&placed, facts, hover(facts, placed.zone, placed.logical()), None);
            blit(&mut image, w, &pixels, px, placed.rect.min);
        }
        let path = out.join(format!("{name}.png"));
        save_png(&path, &over_ground(&image, w, h))?;
        println!("{}", path.display());
        Ok(())
    };
    let plain = OrbitSettings::default();
    for language in [orbiters_i18n::Language::En, orbiters_i18n::Language::Fr, orbiters_i18n::Language::De] {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            let tag = language.tag();
            for (state, snap, armed) in &states {
                headset(&format!("b1264-update-vr-{state}-{tag}"), 0, &facts(snap, *armed, true, false, plain))?;
                screen(&format!("b1264-update-desk-{state}-{tag}"), &facts(snap, *armed, true, true, plain))?;
            }
            let calm = facts(&states[0].1, false, false, false, plain);
            headset(&format!("b1264-update-vr-calm-{tag}"), 0, &calm)?;
            headset(&format!("b1264-update-vr-right-{tag}"), 1, &calm)?;
            screen(&format!("b1264-update-desk-calm-{tag}"), &facts(&states[0].1, false, false, true, plain))?;
            Ok(())
        })?;
    }
    let retro = OrbitSettings { theme: MenuLook::Retro, ..plain };
    panels::set_style(&retro);
    headset("b1264-update-vr-retro", 0, &facts(&states[0].1, false, true, false, retro))?;
    screen("b1264-update-desk-retro", &facts(&states[1].1, true, true, true, retro))?;
    panels::set_style(&plain);
    let strip = OrbitSettings { layout: OrbitLayout::Strip, ..plain };
    screen("b1264-update-desk-strip", &Facts { strip_caption: true, ..facts(&states[0].1, false, true, true, strip) })?;
    Ok(())
}
