//! VR settings (batch 1233), where the Tracking page was: the body trackers and the space calibration across the top, then tracking smoothing and the
//! space drag beside each other. What they say is `crate::vr_space`'s, the headset's sheet's too.

use super::*;
use crate::vr_space::buttons::{self, Preset, Which};
use crate::vr_space::{self, Art, Ask, Inks};
use orbiters_core::settings::{SpaceButton, SpaceHand, SpacePress, VrSpaceSettings};
use orbiters_ui::popup;

pub(super) fn page(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    // Without SteamVR (a Mac) there is no space of its to move and no driver to smooth with.
    let steam_vr = orbiters_core::here::HERE.driver;
    top(ui, cx, tr(vr_space::TITLE), if steam_vr { tr("Trackers, headset and space") } else { tr("What you wear while you play") }, acts);
    super::trackers::card(ui, cx, inks());
    if !steam_vr {
        return;
    }
    let space = cx.snap.steamvr.space.now(cx.snap.steamvr.running && cx.snap.steamvr.overlay);
    if let Some(view) = space.view() {
        calibration(ui, cx, view);
        ui.add_space(24.0);
    }
    let mut m = super::super::Masonry::new(ui, "home-vr-settings");
    m.add(2, |ui| {
        drag(ui, cx);
        ui.add_space(24.0);
    });
    m.add(3, |ui| {
        smoothing(ui, cx, menu, acts);
        ui.add_space(24.0);
    });
    m.finish(ui);
}

fn inks() -> Inks {
    Inks { ink: theme::fg(), quiet: theme::fg_4(), accent: theme::accent(), warn: theme::WARN, ground: theme::surface() }
}

/// The calibration: its picture, what it is doing in a few words, and the one press that is for now.
fn calibration(ui: &mut Ui, cx: &Cx, view: vr_space::View) {
    // As wide as the cards under it are together.
    let (columns, w) = orbiters_ui::layout::section_columns(ui.available_width(), 24.0);
    section_up_to(ui, cx, columns as f32 * (w + 24.0) - 24.0, 1, icons::CROSSHAIR, tr("Space calibration"), Some(tr("Trackers and headset from different makers, in one space")), |ui| {
        let width = ui.available_width();
        // Beside its words, or over them where the page is narrow.
        let beside = width >= 520.0;
        let picture = if beside { vec2(210.0, 210.0) } else { vec2(width, 180.0) };
        let id = Id::unique("home-vr-calibration");
        let done = match view.art {
            Art::Moving { done, .. } | Art::Shaking { done, .. } => anim::value(ui.ctx(), id.with("done"), done, Spring::SOFT),
            _ => 0.0,
        };
        let art = match view.art {
            Art::Moving { warn, .. } => Art::Moving { done, warn },
            Art::Shaking { warn, held, .. } => Art::Shaking { done, warn, held },
            other => other,
        };
        let moving = matches!(art, Art::Moving { .. } | Art::Shaking { held: true, .. } | Art::Headset { busy: true });
        let t = if moving { anim::clock(ui.ctx(), 60.0) } else { 0.0 };
        let words = |ui: &Ui, w: f32| ui.painter().layout_job(Txt::new(&view.line, 14.0).color(theme::fg_2()).line_height(21.0).job(w));
        let text_w = if beside { width - picture.x - 32.0 } else { width };
        let title = ui.painter().layout_job(Txt::new(view.title, 22.0).weight(weight::SEMIBOLD).line_height(28.0).job(text_w));
        let line = words(ui, text_w);
        let main = view.main.map(|m| (m, if view.calls() { Variant::Primary } else { Variant::Secondary }));
        let made: Vec<_> = main
            .into_iter()
            .chain([view.second, view.other, view.tool].into_iter().flatten().map(|o| (o, Variant::Secondary)))
            .map(|((ask, glyph, label), variant)| (ask, Button::new(label).icon(glyph).variant(variant).id_salt(("home-vr-space", label))))
            .collect();
        // On as many rows as they need.
        let mut places = Vec::new();
        let (mut x, mut row) = (0.0, 0);
        for (_, button) in &made {
            let w = button.desired_width(ui).min(text_w);
            if x > 0.0 && x + w > text_w {
                (x, row) = (0.0, row + 1);
            }
            places.push((vec2(x, row as f32 * 48.0), w));
            x += w + 8.0;
        }
        let buttons_h = if made.is_empty() { 0.0 } else { 20.0 + 40.0 + row as f32 * 48.0 };
        let text_h = title.size().y + 8.0 + line.size().y + buttons_h;
        let height = if beside { picture.y.max(text_h) } else { picture.y + 16.0 + text_h };
        ui.add_space(12.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let at = Rect::from_min_size(rect.min, picture);
        vr_space::paint_art(ui.painter(), at, art, t, inks());
        let left = if beside { at.right() + 32.0 } else { rect.left() };
        let mut y = if beside { rect.center().y - text_h * 0.5 } else { at.bottom() + 16.0 };
        let title_h = title.size().y;
        let line_h = line.size().y;
        ui.painter().galley(pos2(left, y), title, theme::fg());
        y += title_h + 8.0;
        ui.painter().galley(pos2(left, y), line, theme::fg_2());
        y += line_h + 20.0;
        for ((ask, button), (at, w)) in made.into_iter().zip(places) {
            if button.show_at(ui, Rect::from_min_size(pos2(left, y) + at, vec2(w, 40.0))).clicked() {
                cx.ctl.vr_space(ask);
            }
        }
        ui.add_space(12.0);
        if view.follow {
            widgets::separator(ui);
            let (name, what) = vr_space::follow_words();
            widgets::field(ui, name, Some(what), 48.0, |ui| {
                let mut on = cx.snap.settings.vr_space.follow;
                if widgets::toggle(ui, "home-vr-follow", &mut on) {
                    cx.ctl.patch_settings(serde_json::json!({ "vr_space": { "follow": on } }));
                }
            });
            widgets::separator(ui);
            let (name, what) = vr_space::mend_words();
            widgets::field(ui, name, Some(what), 48.0, |ui| {
                let mut on = cx.snap.settings.vr_space.mend;
                if widgets::toggle(ui, "home-vr-mend", &mut on) {
                    cx.ctl.patch_settings(serde_json::json!({ "vr_space": { "mend": on } }));
                }
            });
        }
    });
}

fn drag(ui: &mut Ui, cx: &Cx) {
    let space = cx.snap.steamvr.space.now(cx.snap.steamvr.running && cx.snap.steamvr.overlay);
    let on = cx.snap.settings.vr_space.drag;
    section(ui, cx, 2, icons::HAND_GRABBING, tr("Move your space"), None, |ui| {
        let (name, what) = vr_space::walk_words();
        widgets::field(ui, name, Some(what), 48.0, |ui| {
            let mut walk = cx.snap.settings.vr_space.walk;
            if widgets::toggle(ui, "home-vr-walk", &mut walk) {
                cx.ctl.patch_settings(serde_json::json!({ "vr_space": { "walk": walk } }));
            }
        });
        widgets::separator(ui);
        let (name, what) = vr_space::drag_words();
        widgets::field(ui, name, Some(what), 48.0, |ui| {
            let mut now = on;
            if widgets::toggle(ui, "home-vr-drag", &mut now) {
                cx.ctl.patch_settings(serde_json::json!({ "vr_space": { "drag": now } }));
            }
        });
        ui.add_space(4.0);
        let width = ui.available_width();
        let half = (width - 12.0) * 0.5;
        let settings = cx.snap.settings.vr_space.clone();
        let gestures = vr_space::gestures(&settings, space.pads);
        let texts: Vec<_> = gestures
            .iter()
            .map(|(_, name, how)| {
                let p = ui.painter();
                (p.layout_job(Txt::new(*name, 13.5).weight(weight::SEMIBOLD).line_height(18.0).job(half - 32.0)), p.layout_job(Txt::new(how, 12.5).color(theme::fg_3()).line_height(18.0).job(half - 32.0)))
            })
            .collect();
        let text_h = texts.iter().map(|(a, b)| a.size().y + 4.0 + b.size().y).fold(0.0, f32::max);
        let (row, _) = ui.allocate_exact_size(vec2(width, 100.0 + text_h + 16.0), Sense::hover());
        let mut inks = inks();
        if !on {
            inks.accent = theme::fg_3();
        }
        for (i, (name, how)) in texts.into_iter().enumerate() {
            let card = Rect::from_min_size(row.min + vec2(i as f32 * (half + 12.0), 0.0), vec2(half, row.height()));
            let p = ui.painter();
            widgets::frame(p, card, 16.0, theme::control());
            vr_space::paint_gesture(p, Rect::from_min_size(card.min + vec2(0.0, 18.0), vec2(half, 64.0)), gestures[i].0, inks);
            let y = card.top() + 98.0;
            let h = name.size().y;
            p.galley(pos2(card.left() + 16.0, y), name, theme::fg());
            p.galley(pos2(card.left() + 16.0, y + h + 4.0), how, theme::fg_3());
        }
        ui.add_space(10.0);
        let mut note = |words: &str, color, strength| {
            let note = ui.painter().layout_job(Txt::new(words, 12.5).weight(strength).color(color).line_height(18.0).job(width));
            let (at, _) = ui.allocate_exact_size(vec2(width, note.size().y), Sense::hover());
            ui.painter().galley(at.min, note, color);
        };
        match (space.buttons, space.stuck.filter(|_| on)) {
            (Some(buttons), _) => note(buttons.words(), theme::fg(), weight::SEMIBOLD),
            (None, Some(stuck)) => {
                let (what, how) = stuck.words();
                note(what, theme::WARN, weight::SEMIBOLD);
                note(how, theme::fg_2(), weight::MEDIUM);
            }
            (None, None) => {}
        }
        if let Some(jump) = space.jumped {
            // What happened, and beside it what to do about it.
            let (what, how) = jump.words();
            let button = match jump.can_undo() {
                true => Some((Ask::UndoJump, icons::ARROW_COUNTER_CLOCKWISE, tr("Undo"), tr("Your space goes back to where the jump left it"))),
                false => space.can_shake().then(|| (Ask::QuickShake, icons::CROSSHAIR, tr("Quick calibration"), tr("Shake one tracker"))),
            };
            let made = button.map(|(ask, glyph, label, hint)| (ask, Button::new(label).icon(glyph).variant(Variant::Secondary).hint(hint).id_salt(("home-vr-jump", label))));
            let wide = made.as_ref().map_or(0.0, |(_, b)| b.desired_width(ui).min(width * 0.5));
            widgets::field(ui, what, Some(&how), wide, |ui| {
                let Some((ask, button)) = made else { return };
                let (rect, _) = ui.allocate_exact_size(vec2(wide, 40.0), Sense::hover());
                if button.show_at(ui, rect).clicked() {
                    cx.ctl.vr_space(ask);
                }
            });
        }
        ui.add_space(8.0);
        presets(ui, cx, &settings);
        for which in [Which::Drag, Which::Turn] {
            press(ui, cx, &settings, space.pads, which);
        }
        ui.add_space(14.0);
        let ready = cx.snap.steamvr.running && cx.snap.steamvr.overlay;
        let mut buttons = vec![(Ask::Bindings { desktop: true }, icons::SLIDERS_HORIZONTAL, tr("Advanced"), ready, if ready { tr("Opens N4N0's buttons in SteamVR") } else { tr("Start SteamVR first") })];
        if space.moved.is_some() {
            buttons.push((Ask::PutBack, icons::ARROW_COUNTER_CLOCKWISE, tr("Put my space back"), true, ""));
        }
        // Side by side, or under each other where their words are long.
        let made: Vec<_> = buttons.iter().map(|(_, glyph, label, enabled, hint)| Button::new(label).icon(glyph).variant(Variant::Secondary).enabled(*enabled).hint(hint).id_salt(("home-vr-drag", *label))).collect();
        let widths: Vec<f32> = made.iter().map(|b| b.desired_width(ui)).collect();
        let stacked = widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32 > width;
        let rows = if stacked { made.len() } else { 1 };
        let (area, _) = ui.allocate_exact_size(vec2(width, rows as f32 * 48.0 - 8.0), Sense::hover());
        let mut at = area.min;
        for ((button, w), (ask, ..)) in made.into_iter().zip(widths).zip(&buttons) {
            if button.show_at(ui, Rect::from_min_size(at, vec2(w.min(width), 40.0))).clicked() {
                cx.ctl.vr_space(*ask);
            }
            if stacked {
                at.y += 48.0;
            } else {
                at.x += w + 8.0;
            }
        }
        if let Some(words) = space.moved_words() {
            ui.add_space(10.0);
            let (r, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
            widgets::text_truncated(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &Txt::new(&words, 12.5).color(theme::fg_3()), width);
        }
        ui.add_space(4.0);
    });
}

/// The few choices of both buttons at once.
fn presets(ui: &mut Ui, cx: &Cx, settings: &VrSpaceSettings) {
    let was = Preset::of(settings);
    let mut now = was;
    let options: Vec<_> = Preset::ALL.iter().map(|p| widgets::SegOption::new(Some(*p), p.words().0).hint(p.words().1)).collect();
    if widgets::segmented(ui, "home-vr-presets", &mut now, &options, false) && now != was {
        if let Some(preset) = now {
            cx.ctl.patch_settings(preset.patch());
        }
    }
    ui.add_space(4.0);
}

/// What drags the space, or what turns it: its button, how it is held and by which hand, and what else it does in VRChat.
fn press(ui: &mut Ui, cx: &Cx, settings: &VrSpaceSettings, pads: buttons::Pads, which: Which) {
    let press = if which == Which::Drag { Some(settings.grab) } else { settings.turn };
    let hand = press.map_or(SpaceHand::Either, |p| p.hand);
    let choose = |press| cx.ctl.patch_settings(buttons::choose(settings, which, press));
    let said = buttons::said(which, settings, pads);
    let mut choices: Vec<(Option<SpaceButton>, &'static str)> = SpaceButton::ALL.into_iter().filter(|b| pads.has(*b)).map(|b| (Some(b), pads.name(b, hand))).collect();
    if which == Which::Turn {
        choices.insert(0, (None, if buttons::both_turn(settings) { tr("Both hands") } else { tr("Nothing yet") }));
    }
    let wide = (ui.available_width() * 0.5).clamp(120.0, 180.0);
    let about = press.is_none().then_some(said.how.as_str()).or(said.clash);
    widgets::field(ui, said.title, about, wide, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(wide, 36.0), Sense::hover());
        let items: Vec<_> = choices.iter().map(|(_, name)| popup::Item::new(name)).collect();
        let chosen = choices.iter().position(|(b, _)| *b == press.map(|p| p.button));
        if let Some(i) = popup::dropdown(ui, ("home-vr-press", said.title), rect, said.button, &items, chosen, true) {
            choose(choices[i].0.map(|button| SpacePress { button, ..press.unwrap_or(SpacePress::new(button, false, SpaceHand::Either)) }));
        }
    });
    let Some(press) = press else { return };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let mut twice = press.twice;
        let holds = [widgets::SegOption::new(false, tr("Hold")), widgets::SegOption::new(true, tr("Twice, then hold"))];
        if widgets::segmented(ui, ("home-vr-twice", said.title), &mut twice, &holds, true) {
            choose(Some(SpacePress { twice, ..press }));
        }
        let mut hand = press.hand;
        let hands = SpaceHand::ALL.map(|h| widgets::SegOption::new(h, buttons::hand_words(h)));
        if widgets::segmented(ui, ("home-vr-hand", said.title), &mut hand, &hands, true) {
            choose(Some(SpacePress { hand, ..press }));
        }
    });
    ui.add_space(8.0);
}

/// Tracking smoothing: the switch, each kind of device's time constant in milliseconds, and what the driver does now.
fn smoothing(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    let Some(tracking) = menu.tracking.clone() else {
        return note_card(ui, cx, 3, icons::WAVEFORM, tr("Smooth tracking"), &layout::text(menu, Content::TrackingNote));
    };
    section(ui, cx, 3, icons::WAVEFORM, tr("Smooth tracking"), (!tracking.note.is_empty()).then_some(tracking.note.as_str()), |ui| {
        widgets::field(ui, tr("Smoothing"), Some(tr("Less jitter, a little more lag: a device in steady motion trails by the milliseconds you set")), 48.0, |ui| {
            let mut on = tracking.on;
            if widgets::toggle(ui, "orbiters-home-tracking", &mut on) {
                acts.push(Act::Press(Target::TrackingSwitch));
            }
        });
        let hints = [mark("Keep it low: a smoothed headset lags behind your head"), mark("For your hands"), mark("Full-body trackers jitter most")];
        for (k, kind) in strings::TRACKING_KINDS.iter().enumerate() {
            widgets::separator(ui);
            let mut ms = tracking.ms[k] as f32;
            widgets::field(ui, menu_text(*kind), Some(tr(hints[k])), 288.0, |ui| {
                let max = orbiters_core::settings::TrackingSettings::MAX_MS as f32;
                if widgets::slider(ui, format!("orbiters-home-smoothing-{k}"), &mut ms, 0.0..=max, 1.0, smoothing_words) {
                    acts.push(Act::Smoothing(k, ms.round() as u16));
                }
            });
        }
    });
}
