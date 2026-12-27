//! `--only orbit-keyboard`: what is typed in a headset (batch 1253), as the eyes see it, in both looks: a page that stands in the room with the keyboard
//! under it ([`place`]), and the same page on the Quick Menu held in either hand, with its keys on it. Then the keyboard's keys alone, in each state
//! and language.

use super::*;
use crate::overlay::floating::space::{self, V3};
use crate::overlay::orbit::keyboard::place::{self, Scene};
use crate::overlay::orbit::keyboard::{self, Enter, Key, Look, Shift, PX, SIZE, ZOOM};
use crate::overlay::orbit::vr::{quick_menu_plane, sheet_plane, Plane, Tune};
use crate::screenshot::quiet_prompt::{ground, Ground};
use orbiters_core::settings::{MenuLook, OrbitSettings};
use orbiters_i18n::Language;
use orbiters_n4n0_core::menu::KeyboardLayout;
use orbiters_openvr::Matrix34;
use panels::{Sheet, SocialState};

const EYE_PX: u32 = 1500;
/// As much of the view as a headset's middle shows sharp.
const EYE_FOV: f32 = 84.0;

fn retro() -> OrbitSettings {
    OrbitSettings { theme: MenuLook::Retro, retro_color: panels::SWATCHES[1], retro_pictures: true, ..OrbitSettings::default() }
}

fn look(style: OrbitSettings) -> Look {
    Look { layout: KeyboardLayout::Qwerty, signs: false, shift: Shift::Off, enter: Enter::Search, hover: [None; 2], down: [false; 2], language: orbiters_i18n::language(), style, inks: Look::inks() }
}

/// Its picture as SteamVR is given it.
fn picture_of_keys(look: &Look) -> Vec<u8> {
    let mut canvas = Canvas::zoomed(PX[0], PX[1], ZOOM).in_orbit_look();
    for _ in 0..2 {
        canvas.paint(0.0, |p| keyboard::paint(p, look));
    }
    let from = canvas.pixels().to_vec();
    let mut out = from.clone();
    panels::finish_picture(&mut out, &from, PX, PX[0] as f32 / SIZE[0], [0, 0, PX[0], PX[1]]);
    out
}

/// The sheet with `page` on it, in a window: on the stand-in of the Quick Menu, or alone. The picture, and what a unit of its plane is in it.
fn sheet_on_menu(facts: &Facts, page: &dyn Fn([u32; 2]) -> Vec<u8>, menu: bool) -> (Vec<u8>, [u32; 2], egui::Pos2, f32) {
    let client = vec2(2200.0, 1500.0);
    let (w, h) = (client.x as u32, client.y as u32);
    let mut canvas = Canvas::new(w, h);
    if menu {
        stand_in_menu(Around::QuickMenu, client, &mut canvas);
    } else {
        canvas.paint(0.0, |_| {});
    }
    let mut image = canvas.pixels().to_vec();
    let back = zones::place(Zone::SheetBack, client).expect("it fits");
    let (pixels, px) = picture(&back, facts, None, None);
    blit(&mut image, w, &pixels, px, back.rect.min);
    let takeover = zones::place(Zone::Takeover, client).expect("it fits");
    let px = [takeover.rect.width() as u32, takeover.rect.height() as u32];
    blit(&mut image, w, &page(px), px, takeover.rect.min);
    (image, [w, h], back.center, back.unit)
}

/// A quad of the plane `center` and `unit` of a window are, as large as that whole window.
fn window_quad(plane: &Plane, px: [u32; 2], center: egui::Pos2, unit: f32) -> Quad {
    let off = [(px[0] as f32 / 2.0 - center.x) / unit * plane.unit, (center.y - px[1] as f32 / 2.0) / unit * plane.unit, 0.004];
    let at = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], off);
    Quad { transform: space::compose(&plane.frame, &at), width: px[0] as f32 / unit * plane.unit, height: px[1] as f32 / unit * plane.unit }
}

fn sampled(pixels: &[u8], px: [u32; 2], uv: [f32; 2]) -> [f32; 4] {
    let (x, y) = ((uv[0] * px[0] as f32 - 0.5).max(0.0), (uv[1] * px[1] as f32 - 0.5).max(0.0));
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(px[0] as usize - 1), (y0 + 1).min(px[1] as usize - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let at = |x: usize, y: usize, c: usize| f32::from(pixels[(y * px[0] as usize + x) * 4 + c]);
    std::array::from_fn(|c| (at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx) * (1.0 - ty) + (at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx) * ty)
}

/// What an eye at `eye`, looking down by `down` degrees and to the side by `side`, sees of the pictures, each over the ones before it, as SteamVR draws them in their order.
fn seen(eye: V3, down: f32, side: f32, things: &[(Quad, &[u8], [u32; 2])]) -> Vec<u8> {
    let mut view = ground(Ground::Dark, EYE_PX, EYE_PX);
    let (sd, cd) = down.to_radians().sin_cos();
    let (ss, cs) = side.to_radians().sin_cos();
    let ahead = [ss * cd, -sd, -cs * cd];
    let right = [cs, 0.0, ss];
    let up = space::cross(right, ahead);
    let half = (EYE_FOV / 2.0).to_radians().tan();
    for y in 0..EYE_PX {
        for x in 0..EYE_PX {
            let mut sum = [0.0f32; 4];
            for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let (a, b) = (((x as f32 + sx) / EYE_PX as f32 * 2.0 - 1.0) * half, (1.0 - (y as f32 + sy) / EYE_PX as f32 * 2.0) * half);
                let way = space::unit(std::array::from_fn(|i| ahead[i] + right[i] * a + up[i] * b)).unwrap();
                let hits: Vec<_> = things.iter().filter_map(|(quad, pixels, px)| Some((quad.hit(eye, way, 0.0)?, pixels, px))).collect();
                let mut out = [0.0f32; 4];
                for (hit, pixels, px) in hits {
                    let c = sampled(pixels, *px, hit.uv);
                    out = std::array::from_fn(|i| c[i] + out[i] * (1.0 - c[3] / 255.0));
                }
                sum = std::array::from_fn(|i| sum[i] + out[i] / 4.0);
            }
            let at = ((y * EYE_PX + x) * 4) as usize;
            for i in 0..3 {
                view[at + i] = (sum[i] + f32::from(view[at + i]) * (1.0 - sum[3] / 255.0)).round().min(255.0) as u8;
            }
        }
    }
    view
}

/// Where the Quick Menu is, held at `at` with its face to the eyes.
fn held(eye: V3, at: V3, hand: usize) -> Plane {
    let to = space::unit(space::sub(eye, at)).unwrap();
    let right = space::unit(space::cross([0.0, 1.0, 0.0], to)).unwrap();
    let menu = space::from_axes(right, space::cross(to, right), to, at);
    let grip = space::compose(&menu, &space::inverse(&quick_menu_plane(&Matrix34::IDENTITY, hand, &Tune::default(), 1.0).frame));
    quick_menu_plane(&grip, hand, &Tune::default(), 1.0)
}

pub(in crate::screenshot) fn shots(out: &Path) -> anyhow::Result<()> {
    let idle = Facts { recent: recent(), timer: 3, n4n0: true, desktop: false, vr_close: true, ..Default::default() };
    let many = social_snap(&SocialWorld { online: 14, offline: 10, long: false, signed_in: true, room: true, n4n0: true });
    let eye = [0.0, 1.6, 0.0];
    let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, eye[1]], [0.0, 0.0, 1.0, 0.0]] };
    let save = |name: &str, pixels: &[u8], px: [u32; 2]| -> anyhow::Result<()> {
        let path = out.join(format!("{name}.png"));
        save_png(&path, &over_ground(pixels, px[0], px[1]))?;
        println!("{}", path.display());
        Ok(())
    };
    for (tag, style) in [("modern", OrbitSettings::default()), ("retro", retro())] {
        panels::set_style(&style);
        let idle = Facts { orbit: style, ..idle.clone() };
        // YouTube's search, Social's message and a problem told, each on its own page: standing in the room, then in either hand.
        for (stand, at) in [("room", None), ("menu-left", Some((0, [-0.12, 1.32, -0.45]))), ("menu-right", Some((1, [0.14, 1.24, -0.42])))] {
            let apart = at.is_none();
            let idle = Facts { keys_apart: apart, ..idle.clone() };
            let social_of = |state: &SocialState| Facts { desktop: false, ..social_facts(&many, state, apart, &idle) };
            let youtube = Facts { sheet: Some(Sheet::Menu), sheet_title: "YouTube".into(), ..idle.clone() };
            let social = Facts { sheet: Some(Sheet::Social), sheet_title: panels::social_sheet::TITLE.into(), ..social_of(&SocialState { draft: "Where is Nova".into(), typing: true, ..Default::default() }) };
            let problem = {
                use panels::problem_sheet::ProblemFacts;
                let told = ProblemFacts { can_dictate: true, with_picture: true, shot: Some((1, [400, 400])), signed_in: true, what: Some(crate::problem_report::What::HearsNot), words: "It worked before I changed worlds".into(), typing: true, keys: !apart, ..Default::default() };
                Facts { sheet: Some(Sheet::Problem), sheet_title: orbiters_i18n::tr(panels::problem_sheet::TITLE).into(), problem: told, ..social_of(&SocialState::default()) }
            };
            for (page, facts, enter) in [("youtube", &youtube, Enter::Search), ("social", &social, Enter::Send), ("problem", &problem, Enter::Done)] {
                let draw = |px: [u32; 2]| if page == "youtube" { youtube_search_picture(facts, false, px) } else { sheet_picture_pointed(facts.sheet.unwrap(), facts, px, None) };
                let (image, px, center, unit) = sheet_on_menu(facts, &draw, at.is_some());
                let plane = match at {
                    Some((hand, at)) => held(eye, at, hand),
                    None => sheet_plane(&head, 1.0),
                };
                let mut things: Vec<(Quad, &[u8], [u32; 2])> = vec![(window_quad(&plane, px, center, unit), &image, px)];
                let part = |zone: Zone| plane.quad(&zones::place(zone, vec2(px[0] as f32, px[1] as f32)).map(|p| zones::Placed { rect: egui::Rect::from_min_max(((p.rect.min - center) / unit).to_pos2(), ((p.rect.max - center) / unit).to_pos2()), center: pos2(0.0, 0.0), unit: 1.0, ..p }).unwrap(), 0.0, 0.004);
                let pages = [part(Zone::Takeover), part(Zone::SheetBack)];
                let mut looked_at = space::position(&pages[0].transform);
                let keys;
                if apart {
                    // Two hands on it: one pointing, one with its trigger down.
                    keys = picture_of_keys(&Look { enter, hover: [Some(Key::Char('s')), Some(Key::Char('n'))], down: [false, true], ..look(style) });
                    let stands = place::place(&Scene { head, page: &pages, menus: &[], size: 1.0 });
                    // Looking between the page and the keys.
                    looked_at = std::array::from_fn(|i| (looked_at[i] + space::position(&stands.transform)[i]) / 2.0);
                    things.push((stands, &keys, PX));
                }
                let to = space::sub(looked_at, eye);
                let (down, side) = ((-to[1]).atan2(to[0].hypot(to[2])).to_degrees(), to[0].atan2(-to[2]).to_degrees());
                save(&format!("keyboard-{tag}-{page}-{stand}"), &seen(eye, down, side, &things), [EYE_PX, EYE_PX])?;
            }
        }
        for (state, now) in [
            ("letters", Look { hover: [Some(Key::Char('s')), Some(Key::Backspace)], down: [true, false], ..look(style) }),
            ("shift", Look { shift: Shift::Once, enter: Enter::Send, hover: [None, Some(Key::Enter)], ..look(style) }),
            ("shift-on", Look { shift: Shift::On, layout: KeyboardLayout::Azerty, hover: [Some(Key::Shift), Some(Key::Away)], ..look(style) }),
            ("signs", Look { signs: true, enter: Enter::Done, hover: [Some(Key::Other), Some(Key::Space)], down: [false, true], ..look(style) }),
        ] {
            save(&format!("keyboard-{tag}-keys-{state}"), &picture_of_keys(&now), PX)?;
        }
    }
    panels::set_style(&OrbitSettings::default());
    for language in Language::ALL {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            for (n, enter) in [Enter::Search, Enter::Send, Enter::Done].into_iter().enumerate() {
                save(&format!("keyboard-keys-{}-{n}", language.tag()), &picture_of_keys(&Look { signs: n == 2, enter, ..look(OrbitSettings::default()) }), PX)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}
