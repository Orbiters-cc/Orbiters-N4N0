//! `--only floating`: what hangs beside VRChat as SteamVR gets it (overlay/floating), painted on the CPU: the band's faces
//! before the eyes, `floating-watch.png` the watch closed, and open under a laser; `floating-laser.png` the beam and its dot.
//! `settings-watch` (a window scenario): the watch's switches in Settings. (The floating panel, the old dashboard tab's
//! pages, went with them in batch 1130 P.)

use super::{over_ground, Page, Scenario};
use crate::overlay::floating::{laser, watch};
use crate::overlay::Canvas;
use orbiters_core::settings::Settings;
use orbiters_ui::offscreen::save_png;
use std::path::Path;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    // Settings' switch for closing the minimised window while playing (Interface), at three places of the page (its
    // cards' heights differ by language).
    for (name, scroll) in [("settings-close-minimized", 5800.0), ("settings-close-minimized-2", 6600.0), ("settings-close-minimized-3", 7400.0)] {
        scenarios.push(Scenario {
            name,
            page: Page::Settings,
            snapshot: scenarios[0].snapshot.clone(),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll,
            world: None,
            home: None,
            library: None,
        });
    }
    let mut snapshot = scenarios[0].snapshot.clone();
    snapshot.steamvr.running = true;
    snapshot.steamvr.overlay = true;
    snapshot.settings.floating.watch_hand = orbiters_core::settings::Hand::Right;
    scenarios.push(Scenario {
        name: "settings-watch",
        page: Page::Settings,
        snapshot,
        frames: 120,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 1850.0,
        world: None,
        home: None,
        library: None,
    });
}

pub(super) fn shots(out: &Path, _settings: &Settings) -> anyhow::Result<()> {
    // "Talk with N4N0?" before the eyes (N4N0-11): in every language, at rest and under a laser, half its time left.
    let [w, h] = crate::wake_offer::VR_PX;
    for language in orbiters_i18n::Language::ALL {
        for (state, hover) in [("rest", false), ("laser", true)] {
            let mut canvas = Canvas::new(w, h);
            orbiters_i18n::in_language(language, || {
                for _ in 0..2 {
                    canvas.paint(0.0, |p| crate::wake_offer::paint_vr(p, hover, 0.5));
                }
            });
            let path = out.join(format!("wake-offer-vr-{}-{state}.png", language.tag()));
            save_png(&path, &over_ground(canvas.pixels(), w, h))?;
            println!("{}", path.display());
        }
    }
    // A friend alert (batch 1130 K), at rest and with a laser on its cross, in every language.
    {
        let [w, h] = crate::world_notice::VR_PX;
        let alert = |text: String| crate::controller::friend_watch::Alert { id: 1, friend: "usr_x".into(), text, until_ms: u64::MAX, for_ms: 10_000, flow: false, ask: None, yes: String::new() };
        for language in orbiters_i18n::Language::ALL {
            // And what a flow of the Automation page tells and asks (batch 1237).
            for (state, lit) in [("rest", false), ("close", true), ("flow", false), ("asks", false), ("asks-two", false), ("asks-chatgpt", false)] {
                let mut canvas = Canvas::new(w, h);
                orbiters_i18n::in_language(language, || {
                    use orbiters_n4n0_core::automations::Person;
                    let people = [Person::new("usr_a", "Pixel Fox"), Person::new("usr_b", "Mochi Byte"), Person::new("usr_c", "Nova")];
                    let a = match state {
                        "asks" | "asks-two" => crate::controller::friend_watch::Alert { flow: true, ask: Some(1), yes: orbiters_i18n::tr_ctx("flow", "Invite").into(), ..alert(crate::controller::flows::asks(&people[..if state == "asks" { 1 } else { 2 }])) },
                        "asks-chatgpt" => {
                            let (question, yes) = crate::controller::flows::question(&[&orbiters_n4n0_core::flows::Step::Invite], &people[..1]);
                            crate::controller::friend_watch::Alert { flow: true, ask: Some(1), yes: yes.into(), ..alert(orbiters_i18n::tr!("ChatGPT asks: {question}", question = question)) }
                        }
                        "flow" => crate::controller::friend_watch::Alert { flow: true, ..alert(orbiters_n4n0_core::watches::When::Online.says_of_several(&orbiters_n4n0_core::flows::all_of(&people))) },
                        _ => alert(orbiters_n4n0_core::watches::When::JoinMe.says("Pebble")),
                    };
                    for _ in 0..2 {
                        canvas.paint(0.0, |p| crate::friend_watch_ui::paint_vr(p, &a, lit, false));
                    }
                });
                let path = out.join(format!("friend-alert-vr-{}-{state}.png", language.tag()));
                save_png(&path, &over_ground(canvas.pixels(), w, h))?;
                println!("{}", path.display());
            }
        }
    }
    // The shared 3D view (REQUEST14, stage 1): a friend's offer, at rest and with a laser on Show and on Not now; the share
    // chip's friend picker with one, two and three friends here, a laser on the second; in every language.
    for language in orbiters_i18n::Language::ALL {
        for (state, hover) in [("rest", None), ("show", Some(true)), ("not-now", Some(false))] {
            let mut canvas = Canvas::new(w, h);
            orbiters_i18n::in_language(language, || {
                for _ in 0..2 {
                    canvas.paint(0.0, |p| crate::shared_view_ui::paint_offer(p, "Nova Fox", "The Black Cat", hover, 0.5));
                }
            });
            let path = out.join(format!("shared-view-offer-vr-{}-{state}.png", language.tag()));
            save_png(&path, &over_ground(canvas.pixels(), w, h))?;
            println!("{}", path.display());
        }
        let friends: Vec<String> = ["Nova Fox", "Kiri Starlight", "Maximilian von Hohenberg"].map(String::from).to_vec();
        for count in 1..=3 {
            let mut canvas = Canvas::new(w, h);
            let hover = (count > 1).then_some(1);
            orbiters_i18n::in_language(language, || {
                for _ in 0..2 {
                    canvas.paint(0.0, |p| crate::shared_view_ui::paint_pick(p, &friends[..count], hover, 0.7));
                }
            });
            let path = out.join(format!("shared-view-pick-vr-{}-{count}.png", language.tag()));
            save_png(&path, &over_ground(canvas.pixels(), w, h))?;
            println!("{}", path.display());
        }
    }
    // "Orbiters - N4N0 will minimize to save memory" (LIGHT-DESKTOP-8): the VR band in every language, at rest and under
    // a laser, 4 of its 8 seconds left; the desktop card at 100 % and 150 %, at rest and under the pointer.
    for language in orbiters_i18n::Language::ALL {
        for (state, hover) in [("rest", false), ("laser", true)] {
            let mut canvas = Canvas::new(w, h);
            orbiters_i18n::in_language(language, || {
                for _ in 0..2 {
                    canvas.paint(0.0, |p| crate::window_rest::paint_band(p, hover, 0.5, 4));
                }
            });
            let path = out.join(format!("window-rest-vr-{}-{state}.png", language.tag()));
            save_png(&path, &over_ground(canvas.pixels(), w, h))?;
            println!("{}", path.display());
        }
        for (scale, hover) in [(1.0f32, false), (1.5, true)] {
            let (cw, ch) = ((crate::window_rest::CARD.x * scale).round() as u32, (crate::window_rest::CARD.y * scale).round() as u32);
            let mut canvas = Canvas::new(cw, ch);
            orbiters_i18n::in_language(language, || {
                for _ in 0..2 {
                    canvas.paint(0.0, |p| crate::window_rest::paint_card(p, scale, hover, 0.62, 5));
                }
            });
            let state = if hover { "hover" } else { "rest" };
            let path = out.join(format!("window-rest-card-{}-{}x-{state}.png", language.tag(), scale));
            save_png(&path, &over_ground(canvas.pixels(), cw, ch))?;
            println!("{}", path.display());
        }
    }
    // The watch: closed, then open under a laser, side by side.
    let n = watch::PX;
    let mut both = vec![0u8; (n * 2 * n * 4) as usize];
    for (i, (hover, open)) in [(false, false), (true, true)].into_iter().enumerate() {
        let mut canvas = Canvas::new(n, n);
        for _ in 0..2 {
            canvas.paint(0.0, |p| watch::paint(p, hover, open));
        }
        blit(&mut both, n * 2, canvas.pixels(), n, n, i as u32 * n, 0);
    }
    let path = out.join("floating-watch.png");
    save_png(&path, &over_ground(&both, n * 2, n))?;
    println!("{}", path.display());
    // The computer screen's button beside it (batch 1237): closed, then open under a laser; and the buttons under that screen, in every
    // language where words are.
    let mut both = vec![0u8; (n * 2 * n * 4) as usize];
    for (i, (hover, open)) in [(false, false), (true, true)].into_iter().enumerate() {
        let mut canvas = Canvas::new(n, n);
        for _ in 0..2 {
            canvas.paint(0.0, |p| watch::paint_button(p, watch::Button::Screen, hover, open));
        }
        blit(&mut both, n * 2, canvas.pixels(), n, n, i as u32 * n, 0);
    }
    let path = out.join("floating-watch-screen.png");
    save_png(&path, &over_ground(&both, n * 2, n))?;
    println!("{}", path.display());
    use crate::overlay::floating::screen::bar;
    use crate::overlay::floating::screen::{keys, source};
    let mut waiting = keys::Waiting::default();
    waiting.press(keys::CTRL);
    let shown = [(1, "1"), (2, "2")].map(|(i, n)| source::Choice { source: source::Source::Monitor(i), name: n.into() });
    let windows = ["Album of a very long evening with many friends in it", "配信の設定", "Notes"].into_iter().enumerate().map(|(i, n)| source::Choice { source: source::Source::Window(i as isize), name: n.into() });
    let unders = [
        ("keys", bar::Under::Keys { labels: keys::plain_labels(), waiting }, bar::Part::Key(20)),
        ("choices", bar::Under::Choices { all: shown.into_iter().chain(windows).collect(), now: source::Source::Monitor(1) }, bar::Part::Choice(3)),
    ];
    let said = [("refused", bar::Under::Refused, 2), ("failing", bar::Under::Failing, 0)];
    for (language, (state, under, bend)) in orbiters_i18n::Language::ALL.into_iter().flat_map(|l| said.clone().map(|s| (l, s))) {
        let [w, h] = under.px();
        let look = bar::Look { hover: [None; 2], held: false, bend, on_hand: false, next_right: false, under: under.into(), language };
        let mut canvas = Canvas::new(w, h);
        orbiters_i18n::in_language(language, || {
            for _ in 0..2 {
                canvas.paint(0.0, |p| bar::paint(p, &look));
            }
        });
        let path = out.join(format!("floating-screen-bar-{state}-{}.png", language.tag()));
        save_png(&path, &over_ground(canvas.pixels(), w, h))?;
        println!("{}", path.display());
    }
    for (state, under, on) in unders {
        let [w, h] = under.px();
        let look = bar::Look { hover: [None, Some(on)], held: false, bend: 1, on_hand: true, next_right: false, under: under.into(), language: orbiters_i18n::Language::En };
        let mut canvas = Canvas::new(w, h);
        for _ in 0..2 {
            canvas.paint(0.0, |p| bar::paint(p, &look));
        }
        let path = out.join(format!("floating-screen-bar-{state}.png"));
        save_png(&path, &over_ground(canvas.pixels(), w, h))?;
        println!("{}", path.display());
    }
    let [bw, bh] = bar::Under::Nothing.px();
    for (state, hover, held) in [("rest", None, false), ("larger", Some(bar::Part::Larger), false), ("held", Some(bar::Part::Handle), true), ("right-click", None, false)] {
        let mut canvas = Canvas::new(bw, bh);
        let look = bar::Look { hover: [None, hover], held, bend: 0, on_hand: false, next_right: state == "right-click", under: Default::default(), language: orbiters_i18n::Language::En };
        for _ in 0..2 {
            canvas.paint(0.0, |p| bar::paint(p, &look));
        }
        let path = out.join(format!("floating-screen-bar-{state}.png"));
        save_png(&path, &over_ground(canvas.pixels(), bw, bh))?;
        println!("{}", path.display());
    }
    // The laser: its beam (shown 64 px wide here, its length as painted) and its dot.
    let mut beam = Canvas::new(8, 256);
    let beam_px = beam.paint(0.0, laser::paint_beam).to_vec();
    let mut dot = Canvas::new(64, 64);
    let dot_px = dot.paint(0.0, laser::paint_dot).to_vec();
    let (lw, lh) = (160u32, 256u32);
    let mut laser_img = vec![0u8; (lw * lh * 4) as usize];
    let wide = resize(&beam_px, 8, 256, 64, 256);
    blit(&mut laser_img, lw, &wide, 64, 256, 0, 0);
    blit(&mut laser_img, lw, &dot_px, 64, 64, 88, 96);
    let path = out.join("floating-laser.png");
    save_png(&path, &over_ground(&laser_img, lw, lh))?;
    println!("{}", path.display());
    Ok(())
}

/// `src` (premultiplied, `sw` × `sh`) over `dst` (`dw` wide) at (`x`, `y`).
fn blit(dst: &mut [u8], dw: u32, src: &[u8], sw: u32, sh: u32, x: u32, y: u32) {
    let dh = dst.len() as u32 / 4 / dw;
    for j in 0..sh.min(dh.saturating_sub(y)) {
        for i in 0..sw.min(dw.saturating_sub(x)) {
            let s = ((j * sw + i) * 4) as usize;
            let d = (((y + j) * dw + x + i) * 4) as usize;
            let a = src[s + 3] as u32;
            for c in 0..4 {
                dst[d + c] = (src[s + c] as u32 + dst[d + c] as u32 * (255 - a) / 255).min(255) as u8;
            }
        }
    }
}

/// A premultiplied picture resized by averaging (smaller) or nearest (larger) samples.
fn resize(src: &[u8], sw: u32, sh: u32, nw: u32, nh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let (x0, x1) = (x * sw / nw, ((x + 1) * sw / nw).max(x * sw / nw + 1).min(sw));
            let (y0, y1) = (y * sh / nh, ((y + 1) * sh / nh).max(y * sh / nh + 1).min(sh));
            let mut sum = [0u32; 4];
            for j in y0..y1 {
                for i in x0..x1 {
                    let s = ((j * sw + i) * 4) as usize;
                    (0..4).for_each(|c| sum[c] += src[s + c] as u32);
                }
            }
            let n = (x1 - x0) * (y1 - y0);
            let d = ((y * nw + x) * 4) as usize;
            (0..4).for_each(|c| out[d + c] = (sum[c] / n.max(1)) as u8);
        }
    }
    out
}
