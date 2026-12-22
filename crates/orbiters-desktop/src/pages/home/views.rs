use super::*;

pub(super) fn call(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    let sub = if menu.calls_ready { layout::text(menu, Content::CallsTitle) } else { tr("Friends who are online, a press away").to_string() };
    top(ui, cx, tr_ctx("voice call", "Call"), &sub, acts);
    if let Some(call) = &menu.call {
        let ringing = matches!(call, Call::Ringing { .. });
        let name = layout::text(menu, Content::CallName);
        let state = layout::text(menu, Content::CallState);
        section(ui, cx, 1, icons::PHONE, &name, Some(&state), |ui| {
            ui.add_space(14.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            let mut x = row.left();
            if ringing {
                let answer = Button::new(tr("Answer")).icon(icons::PHONE).variant(Variant::Primary).id_salt(("orbiters-home-answer", menu.call_number));
                let w = answer.desired_width(ui);
                if answer.confirm_at(ui, Rect::from_min_size(pos2(x, row.top()), vec2(w, 40.0))) {
                    acts.push(Act::Press(Target::Answer));
                }
                x += w + 8.0;
            }
            let end = Button::new(if ringing { tr("Decline") } else { tr("Hang up") }).icon(icons::PHONE_X).variant(Variant::Danger).id_salt(("orbiters-home-hang-up", menu.call_number));
            let w = end.desired_width(ui);
            if end.confirm_at(ui, Rect::from_min_size(pos2(x, row.top()), vec2(w, 40.0))) {
                acts.push(Act::Press(Target::HangUp));
            }
            ui.add_space(8.0);
        });
        return;
    }
    if !menu.calls_ready {
        return note_card(ui, cx, 1, icons::PHONE, tr("Calls are not available"), tr(&menu.call_note));
    }
    if menu.contacts.is_empty() {
        return note_card(ui, cx, 1, icons::USERS, tr("No friend online"), tr("Friends who can take a call show here as soon as they are online."));
    }
    section(ui, cx, 1, icons::USERS, tr("Friends"), Some(tr("Online, and able to take a call")), |ui| {
        ui.add_space(4.0);
        for (i, contact) in menu.contacts.iter().enumerate() {
            if i > 0 {
                widgets::separator(ui);
            }
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
            let call = Button::new(tr("Call")).icon(icons::PHONE).size(Size::Sm).id_salt(("orbiters-home-call", i));
            let call_w = call.desired_width(ui);
            {
                let p = ui.painter();
                let face = pos2(row.left() + 18.0, row.center().y);
                p.circle_filled(face, 18.0, theme::ink_750());
                widgets::icon(p, face, icons::USER, 17.0, theme::fg_3());
                let name = Txt::new(&contact.name, 13.5).weight(weight::MEDIUM);
                widgets::text_truncated(p, pos2(row.left() + 48.0, row.center().y), Align2::LEFT_CENTER, &name, row.width() - 48.0 - call_w - 16.0);
            }
            if call.show_at(ui, Rect::from_min_size(pos2(row.right() - call_w, row.center().y - 16.0), vec2(call_w, 32.0))).clicked() {
                acts.push(Act::Call(i));
            }
        }
    });
}

pub(super) fn photo(ui: &mut Ui, cx: &Cx, menu: &Menu, blocked: Option<&str>, acts: &mut Vec<Act>) {
    // What stopped the last picture ("Open the camera before") shows by the buttons, plainly.
    let warning = menu.notice.as_deref().filter(|_| menu.countdown.is_none()).map(tr);
    let sub = match menu.countdown {
        Some(n) => tr!("Starting in {n}… hold still", n = n),
        None => tr("VRChat's camera flies, then comes back where it was").to_string(),
    };
    top(ui, cx, tr("3D picture"), &sub, acts);
    // The two pictures, as on the Capture page.
    let w = ui.available_width();
    let gap = 16.0;
    let card_w = (w - gap) / 2.0;
    let (row, _) = ui.allocate_exact_size(vec2(w, 112.0), Sense::hover());
    let takes = [
        (PhotoMode::People, icons::USERS, theme::VIOLET, mark("3D picture of people"), mark("Goes around the people here")),
        (PhotoMode::World, icons::GLOBE_HEMISPHERE_WEST, theme::accent(), mark("3D picture of the world"), mark("Goes through the place, avatars left out")),
    ];
    for (i, (mode, glyph, tint, title, note)) in takes.into_iter().enumerate() {
        let rect = Rect::from_min_size(row.min + vec2(i as f32 * (card_w + gap), 0.0), vec2(card_w, 112.0));
        let (rect, alpha) = super::super::entering(ui, cx, 1 + i, rect);
        let enabled = menu.countdown.is_none() && blocked.is_none();
        let id = Id::unique(("orbiters-home-take", i));
        let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
        widgets::note_control(ui.ctx(), title, rect, enabled);
        let hover = anim::toggle(ui.ctx(), id.with("hover"), enabled && resp.hovered(), Spring::SOFT);
        let press = anim::toggle(ui.ctx(), id.with("press"), enabled && resp.is_pointer_button_down_on(), Spring::SNAPPY);
        if enabled && widgets::pressed(&resp) {
            widgets::note_press(title);
            acts.push(Act::Press(Target::TakeOf(mode)));
        }
        if enabled {
            resp.on_hover_cursor(CursorIcon::PointingHand);
        } else if let Some(why) = blocked {
            resp.on_hover_text(why);
        }
        let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.02 * press));
        let mut p = ui.painter().clone();
        p.multiply_opacity(alpha * if enabled { 1.0 } else { 0.5 });
        widgets::frame(&p, r, theme::CARD_RADIUS, theme::mix(theme::surface(), tint, 0.10 + 0.08 * hover));
        let chip = Rect::from_min_size(pos2(r.left() + 22.0, r.center().y - 26.0), vec2(52.0, 52.0));
        p.rect_filled(chip, theme::radius(16.0), theme::alpha(tint, 0.18));
        widgets::icon(&p, chip.center(), glyph, 26.0, tint);
        let x = chip.right() + 18.0;
        widgets::text_truncated(&p, pos2(x, r.center().y - 12.0), Align2::LEFT_CENTER, &Txt::new(tr(title), 19.0).weight(weight::SEMIBOLD), r.right() - x - 16.0);
        widgets::text_truncated(&p, pos2(x, r.center().y + 14.0), Align2::LEFT_CENTER, &Txt::new(tr(note), 13.5).color(theme::fg_2()), r.right() - x - 16.0);
    }
    if let Some(warning) = warning {
        let galley = ui.painter().layout_job(Txt::new(warning, 14.0).weight(weight::SEMIBOLD).color(theme::WARN).line_height(20.0).job(w - 28.0));
        let (row, _) = ui.allocate_exact_size(vec2(w, galley.size().y), Sense::hover());
        let p = ui.painter();
        widgets::icon(p, pos2(row.left() + 9.0, row.top() + 10.0), icons::WARNING, 18.0, theme::WARN);
        p.galley(pos2(row.left() + 28.0, row.top()), galley, theme::WARN);
    }
    section(ui, cx, 3, icons::CUBE_FOCUS, tr("Camera"), Some(tr("The timer and the flight stay as chosen")), |ui| {
        let mut timer = menu.photo_timer;
        let timers: Vec<SegOption<u32>> = TIMERS.iter().zip(strings::TIMERS).map(|(&t, label)| SegOption::new(t, menu_text(label))).collect();
        widgets::field(ui, tr("Timer"), Some(tr("Time to get ready after you press.")), 240.0, |ui| {
            if widgets::segmented(ui, "orbiters-home-timer", &mut timer, &timers, true) {
                if let Some(i) = TIMERS.iter().position(|&t| t == timer) {
                    acts.push(Act::Press(Target::Timer(i as u8)));
                }
            }
        });
        widgets::separator(ui);
        let mut length = menu.photo_length;
        let lengths: Vec<SegOption<PhotoLength>> = PhotoLength::ALL
            .iter()
            .zip(super::super::capture::flight_labels())
            .zip(super::super::capture::FLIGHT_HINTS)
            .map(|((&l, label), hint)| SegOption::new(l, label).hint(tr(hint)))
            .collect();
        widgets::field(ui, tr("Camera flight"), Some(tr("Longer flights see more.")), 200.0, |ui| {
            if widgets::segmented(ui, "orbiters-home-length", &mut length, &lengths, true) {
                if let Some(i) = PhotoLength::ALL.iter().position(|&l| l == length) {
                    acts.push(Act::Press(Target::Length(i as u8)));
                }
            }
        });
    });
}

// The Mac media reader sees Music and Spotify, neither of which provides
// a YouTube video ID. Only a link entered here goes to the player.
#[cfg(target_os = "macos")]
fn music_link(ui: &mut Ui, why: crate::hand_player::PlayerWhy, acts: &mut Vec<Act>) {
    let key = Id::unique("music-youtube-link");
    let mut link = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_default();
    ui.horizontal(|ui| {
        let button = Button::new(tr("Play")).icon(icons::MONITOR_PLAY).variant(Variant::Primary).id_salt("music-play-link");
        let width = button.desired_width(ui).max(110.);
        let field = (ui.available_width() - width - 12.).max(60.);
        let at = ui.cursor().min + vec2(field + 12., 0.);
        let edit = widgets::text_field(ui, key, &mut link, tr(crate::hand_player::LINK_HINT), field, false);
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let id = orbiters_n4n0_core::youtube::video_in_address(&link);
        let enabled = !why.greyed() && id.is_some();
        let pressed = button.enabled(enabled).hint(why.says()).show_at(ui, Rect::from_min_size(at, vec2(width, 36.))).clicked();
        if enabled && (pressed || enter) {
            if let Some(id) = id {
                acts.push(Act::PlayVideo(id, String::new()));
                link.clear();
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(key, link));
}

#[cfg(target_os = "macos")]
#[test]
fn music_plays_a_pasted_youtube_link_only_on_request() {
    use crate::hand_player::PlayerWhy;
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut acts = Vec::new();
    let key = Id::unique("music-youtube-link");
    let pos = pos2(580., 20.);
    for (link, why, count) in [
        ("https://example.test/video", PlayerWhy::Can, 0),
        ("https://youtu.be/aqz-KE-bpKQ", PlayerWhy::NoPlayer, 0),
        ("https://youtu.be/aqz-KE-bpKQ", PlayerWhy::Can, 1),
    ] {
        ctx.data_mut(|d| d.insert_temp(key, link.to_string()));
        for events in [vec![], vec![egui::Event::PointerMoved(pos)], [true, false].map(|pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
        }).to_vec()] {
            let input = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 100.))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| music_link(ui, why, &mut acts));
            out.textures_delta.clear();
        }
        assert_eq!(acts.len(), count);
    }
    assert!(matches!(acts.as_slice(), [Act::PlayVideo(id, _)] if id == "aqz-KE-bpKQ"));
}

pub(super) fn music(ui: &mut Ui, cx: &Cx, menu: &Menu, picture: &dyn Fn(&str) -> Option<TextureId>, copied: Option<&str>, acts: &mut Vec<Act>) {
    let media = menu.media.as_ref().filter(|m| !m.title.is_empty());
    let sub = match media {
        Some(_) => layout::text(menu, Content::MediaState),
        None => tr("What this computer plays, and its volume").to_string(),
    };
    top(ui, cx, tr("Music"), &sub, acts);
    let from = media.map(|m| m.app.as_str()).filter(|app| !app.is_empty()).map(|app| tr!("From {app}", app = app));
    let mut m = super::super::Masonry::new(ui, "home-music");
    m.add(1, |ui| {
        section(ui, cx, 1, icons::MUSIC_NOTES, tr("Now playing"), from.as_deref(), |ui| {
            ui.add_space(14.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 108.0), Sense::hover());
            let art = Rect::from_min_size(row.min, vec2(192.0, 108.0));
            let controls_w = 40.0 + 10.0 + 48.0 + 10.0 + 40.0;
            {
                let p = ui.painter();
                match media.and_then(|m| m.art.as_deref()).and_then(picture) {
                    Some(texture) => thumbnail(p, art, Some(texture), 12.0),
                    None => {
                        thumbnail(p, art, None, 12.0);
                        widgets::icon(p, art.center(), icons::MUSIC_NOTES, 30.0, theme::fg_4());
                    }
                }
                let x = art.right() + 20.0;
                let text_w = (row.right() - x - if media.is_some() { controls_w + 24.0 } else { 0.0 }).max(80.0);
                let lines = [
                    (Content::MediaTitle, 26.0, Txt::new("", 17.0).weight(weight::SEMIBOLD)),
                    (Content::MediaArtist, 52.0, Txt::new("", 13.0).color(theme::fg_2())),
                    (Content::MediaAlbum, 74.0, Txt::new("", 12.5).color(theme::fg_3())),
                ];
                for (content, dy, style) in lines {
                    let line = Txt { text: layout::text(menu, content), ..style };
                    widgets::text_truncated(p, pos2(x, row.top() + dy), Align2::LEFT_CENTER, &line, text_w);
                }
            }
            if let Some(m) = media {
                let (cy, mut x) = (row.center().y, row.right() - controls_w);
                // Previous, or back to the start of what has nothing before it.
                let previous = !layout::target_state(menu, Target::MediaPrevious).hidden;
                if icon_button(ui, Rect::from_min_size(pos2(x, cy - 20.0), Vec2::splat(40.0)), icons::SKIP_BACK, tr("Previous"), previous) {
                    acts.push(Act::Press(Target::MediaPrevious));
                }
                x += 50.0;
                let play = Button::new("")
                    .icon(if m.playing { icons::PAUSE } else { icons::PLAY })
                    .variant(Variant::Primary)
                    .size(Size::Lg)
                    .width(48.0)
                    .enabled(m.can_play_pause)
                    .hint(if m.playing { tr("Pause") } else { tr("Play") })
                    .id_salt("orbiters-home-play");
                if play.show_at(ui, Rect::from_min_size(pos2(x, cy - 24.0), Vec2::splat(48.0))).clicked() {
                    acts.push(Act::Press(Target::MediaPlayPause));
                }
                x += 58.0;
                if icon_button(ui, Rect::from_min_size(pos2(x, cy - 20.0), Vec2::splat(40.0)), icons::SKIP_FORWARD, tr("Next"), m.can_next) {
                    acts.push(Act::Press(Target::MediaNext));
                }
            }
            if let Some(m) = media.filter(|m| m.duration.is_some_and(|d| d > 0)) {
                ui.add_space(8.0);
                timeline(ui, m, acts);
            }
            ui.add_space(14.0);
            // The YouTube video a browser or YouTube's app plays, found on YouTube: its link copied, then dropped as a card,
            // as a search result's.
            if let Some((video, link)) = media.and_then(|m| Some((m.video.as_deref()?, m.link()?))) {
                widgets::separator(ui);
                let drop_why = drop_offer(cx.snap, menu, !layout::target_state(menu, Target::DropPlaying).hidden || menu.copied.as_deref() == Some(video));
                let drop = drop_why.is_some();
                let was_copied = drop || copied == Some(video);
                let play = crate::hand_player::SUPPORTED.then(|| crate::hand_player::PlayerWhy::of_snapshot(cx.snap));
                let width = 124.0 + if drop { 8.0 + 96.0 } else { 0.0 } + if play.is_some() { 8.0 + 196.0 } else { 0.0 };
                let title = media.map(|m| m.title.clone()).unwrap_or_default();
                let shown = link.strip_prefix("https://www.").unwrap_or(&link);
                widgets::field(ui, tr("On YouTube"), Some(shown), width, |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    let (label, glyph) = if was_copied { (tr("Copied"), icons::CHECK) } else { (tr("Copy link"), icons::COPY) };
                    let copy = Button::new(label).icon(glyph).size(Size::Sm).width(124.0).id_salt("orbiters-home-copy-playing");
                    if copy.hint(tr("Paste it in a world's video player")).show(ui).clicked() {
                        acts.push(Act::Press(Target::CopyPlaying));
                    }
                    // On the hand player (batch 1214, updated b1219): disabled/grayed out when worn avatar lacks N4N0.
                    if let Some(why) = play {
                        let button = Button::new(tr("Play on hand player")).icon(icons::MONITOR_PLAY).variant(Variant::Ghost).size(Size::Sm).width(196.0).enabled(!why.greyed()).id_salt("orbiters-home-play-playing");
                        if button.hint(why.says()).show(ui).clicked() && !why.greyed() {
                            acts.push(Act::PlayVideo(video.to_string(), title.clone()));
                        }
                    }
                    if let Some(why) = drop_why {
                        if drop_button(why).id_salt("orbiters-home-drop-playing").confirm(ui) {
                            acts.push(drop_act(why, Target::DropPlaying));
                        }
                    }
                });
            }
            #[cfg(target_os = "macos")]
            if crate::hand_player::SUPPORTED && media.and_then(|m| m.video.as_ref()).is_none() {
                widgets::separator(ui);
                music_link(ui, crate::hand_player::PlayerWhy::of_snapshot(cx.snap), acts);
            }
            // The app playing alone, where Windows gives each app a volume (Enzo, 2026-11-16); the speakers where apps have none.
            let app = media.map(|m| m.app.as_str()).filter(|app| !app.is_empty());
            let volume = match menu.playing_volume() {
                Some(PlayingVolume::App(volume)) => Some((volume, app.map_or_else(|| tr("Only this app: other sounds stay as they are.").to_string(), |app| tr!("Only {app}: other sounds stay as they are.", app = app)))),
                Some(PlayingVolume::Computer(volume)) => Some((volume, tr("This computer's speakers.").to_string())),
                Some(PlayingVolume::NotFound) => {
                    widgets::separator(ui);
                    let why = app.map_or_else(|| tr("No sound from this app to set yet.").to_string(), |app| tr!("No sound from {app} to set yet.", app = app));
                    widgets::field(ui, tr("Volume"), Some(&why), 340.0, |ui| {
                        // Off, and nothing set in its place: not the computer's volume, not another app's.
                        ui.add_enabled_ui(false, |ui| {
                            let mut none = 0.0;
                            widgets::slider(ui, "orbiters-home-volume", &mut none, 0.0..=100.0, 1.0, |_| "\u{2013}".to_string());
                        });
                    });
                    None
                }
                None => None,
            };
            if let Some((volume, says)) = volume {
                widgets::separator(ui);
                widgets::field(ui, tr("Volume"), Some(&says), 340.0, |ui| {
                    let mut percent = volume.percent as f32;
                    let format = |v: f32| if volume.muted { tr("Muted").to_string() } else { format!("{v:.0} %") };
                    if widgets::slider(ui, "orbiters-home-volume", &mut percent, 0.0..=100.0, 1.0, format) {
                        acts.push(Act::Volume(percent.round() as u8));
                    }
                    ui.add_space(6.0);
                    let (glyph, label) = if volume.muted { (icons::SPEAKER_X, tr("Unmute")) } else { (icons::SPEAKER_HIGH, tr("Mute")) };
                    if IconButton::new(glyph, label).show(ui).clicked() {
                        acts.push(Act::Press(Target::Mute));
                    }
                });
            }
        })
    });
    m.add(2, |ui| card_out(ui, cx, 2, acts));
    // What the world's video player plays (VRChat's log): watched here from where the world is, or saved.
    if let Some(video) = &menu.world_video {
        let title = video.title.clone().unwrap_or_else(|| video.url.clone());
        m.add(3, |ui| {
            section(ui, cx, 3, icons::MONITOR_PLAY, tr("In the world"), Some(tr("What the world's video player plays now")), |ui| {
                widgets::field(ui, &title, Some(&video.url), 260.0, |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    if Button::new(tr("Save")).icon(icons::FLOPPY_DISK).size(Size::Sm).show(ui).clicked() {
                        acts.push(Act::Press(Target::SaveVideo));
                    }
                    if Button::new(tr("Watch"))
                        .icon(icons::MONITOR_PLAY)
                        .variant(Variant::Primary)
                        .size(Size::Sm)
                        .hint(tr("Opens it in your browser, where the world's player is"))
                        .show(ui)
                        .clicked()
                    {
                        acts.push(Act::Press(Target::WatchVideo));
                    }
                });
            })
        });
    }
    m.finish(ui);
}

pub(super) fn light(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    let Some(light) = menu.light else {
        top(ui, cx, tr("Light"), tr("N4N0 as a light everyone around sees"), acts);
        return note_card(ui, cx, 1, icons::LIGHTBULB, tr("No light on this N4N0"), &layout::text(menu, Content::LightNote));
    };
    top(ui, cx, tr("Light"), &layout::text(menu, Content::LightState), acts);
    section(ui, cx, 1, icons::LIGHTBULB, tr("N4N0's light"), Some(&layout::text(menu, Content::LightNote)), |ui| {
        widgets::field(ui, tr("Light"), None, 48.0, |ui| {
            let mut on = light.on;
            if widgets::toggle(ui, "orbiters-home-light", &mut on) {
                acts.push(Act::Press(Target::LightSwitch));
            }
        });
        widgets::separator(ui);
        let name = strings::LIGHT_COLORS.get(light.color as usize).map_or("", |&t| menu_text(t));
        widgets::field(ui, tr("Colour"), Some(name), swatches_width(), |ui| {
            if let Some(i) = swatches(ui, light.color) {
                acts.push(Act::Press(Target::LightColor(i)));
            }
        });
        widgets::separator(ui);
        let mut level = light.level_choice();
        let levels: Vec<SegOption<usize>> = (0..LIGHT_LEVELS.len()).map(|i| SegOption::new(i, strings::LIGHT_LEVELS.get(i).map_or("", |&t| menu_text(t)))).collect();
        widgets::field(ui, tr_ctx("lamp", "Brightness"), None, 260.0, |ui| {
            if widgets::segmented(ui, "orbiters-home-light-level", &mut level, &levels, true) {
                acts.push(Act::Press(Target::LightLevel(level as u8)));
            }
        });
    });
}

/// Tracking smoothing: the switch, each kind of device's time constant in milliseconds, and what the driver does now.
pub(super) fn tracking(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    let Some(tracking) = menu.tracking.clone() else {
        top(ui, cx, tr("Tracking"), tr("Smoother trackers, controllers and headset"), acts);
        return note_card(ui, cx, 1, icons::VIRTUAL_REALITY, tr("Not on this computer"), &layout::text(menu, Content::TrackingNote));
    };
    top(ui, cx, tr("Tracking"), &tracking.note, acts);
    let sub = tr("Less jitter, a little more lag: a device in steady motion trails by the milliseconds you set");
    section(ui, cx, 1, icons::VIRTUAL_REALITY, tr("Smooth tracking"), Some(sub), |ui| {
        widgets::field(ui, tr("Smoothing"), Some(tr("Orbiters - N4N0's SteamVR driver: on, off and strengths at once")), 48.0, |ui| {
            let mut on = tracking.on;
            if widgets::toggle(ui, "orbiters-home-tracking", &mut on) {
                acts.push(Act::Press(Target::TrackingSwitch));
            }
        });
        let hints = [mark("Keep it low: a smoothed headset lags behind your head"), mark("For your hands"), mark("Full-body trackers jitter most")];
        for (k, kind) in strings::TRACKING_KINDS.iter().enumerate() {
            widgets::separator(ui);
            let mut ms = tracking.ms[k] as f32;
            widgets::field(ui, menu_text(*kind), Some(tr(hints[k])), 320.0, |ui| {
                let max = orbiters_core::settings::TrackingSettings::MAX_MS as f32;
                if widgets::slider(ui, format!("orbiters-home-smoothing-{k}"), &mut ms, 0.0..=max, 1.0, smoothing_words) {
                    acts.push(Act::Smoothing(k, ms.round() as u16));
                }
            });
        }
    });
}

/// A smoothing slider's value.
pub(super) fn smoothing_words(ms: f32) -> String {
    if ms < 0.5 {
        tr("Off").to_string()
    } else {
        tr!("{ms} ms", ms = format!("{ms:.0}"))
    }
}

/// Suggest features: the idea written here, sent to the Orbiters team.
pub(super) fn suggest(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    top(ui, cx, tr("Suggest a feature"), tr("What should N4N0 do next? The Orbiters team reads every idea"), acts);
    let note = layout::text(menu, Content::SuggestNote);
    section(ui, cx, 1, icons::CHAT_TEARDROP_TEXT, tr("Your idea"), (!note.is_empty()).then_some(note.as_str()), |ui| {
        ui.add_space(4.0);
        let mut text = menu.suggestion.clone();
        let w = ui.available_width();
        let frame = egui::Frame::NONE.fill(theme::control()).corner_radius(theme::radius(12.0)).inner_margin(egui::Margin::same(12));
        frame.show(ui, |ui| {
            let edit = egui::TextEdit::multiline(&mut text)
                .id_salt("orbiters-home-suggestion")
                .hint_text(tr("A feature, a fix, anything N4N0 or Orbiters - N4N0 could do better"))
                .frame(egui::Frame::NONE)
                .desired_rows(5)
                .desired_width(w - 24.0)
                .char_limit(orbiters_n4n0_core::menu::SUGGESTION_MAX)
                .font(egui::FontId::proportional(14.0));
            ui.add(edit);
        });
        if text != menu.suggestion {
            acts.push(Act::Suggestion(text.clone()));
        }
        ui.add_space(12.0);
        let ready = !text.trim().is_empty() && !menu.sending;
        let label = if menu.sending { tr("Sending…") } else { tr("Send") };
        let button = Button::new(label).icon(icons::PAPER_PLANE_TILT).variant(Variant::Primary).enabled(ready);
        let bw = button.desired_width(ui);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        if button.confirm_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.top()), vec2(bw, 36.0))) {
            acts.push(Act::Press(Target::SuggestSend));
        }
    });
    // The beta's menu mismatch buttons, the same setting as Settings › Beta feedback's switch (Enzo, 2026-11-16).
    if let Some(on) = menu.mismatch_buttons {
        ui.add_space(12.0);
        section(ui, cx, 2, icons::CHAT_CIRCLE_TEXT, tr("Beta feedback"), None, |ui| {
            widgets::field(
                ui,
                tr("Menu mismatch buttons"),
                Some(tr("Three buttons, on your wrist in VR and in a corner of VRChat's window on the desktop, to press when N4N0's menus do not match VRChat's; each press keeps a report on this computer, never what you type or say.")),
                48.0,
                |ui| {
                    let mut shown = on;
                    if widgets::toggle(ui, "home-mismatch-buttons", &mut shown) {
                        acts.push(Act::Press(Target::MismatchButtons));
                    }
                },
            );
        });
    }
}

/// The QR code scanner: what it does now (VRChat's stream camera is read while this page shows), how to turn the stream
/// camera on, and the last link it opened with Copy link and Open again.
pub(super) fn qr(ui: &mut Ui, cx: &Cx, menu: &Menu, acts: &mut Vec<Act>) {
    top(ui, cx, tr("QR code scanner"), tr("Point VRChat's stream camera at a QR code: its web link opens in your browser"), acts);
    let scanner = &menu.qr;
    let note = layout::qr_note(scanner);
    let mut m = super::super::Masonry::new(ui, "home-qr");
    m.add(1, |ui| {
        section(
            ui,
            cx,
            1,
            icons::QR_CODE,
            tr("VRChat's stream camera"),
            Some(tr("Read about three times a second while this page shows, for two minutes at most")),
            |ui| {
                use orbiters_n4n0_core::qr::QrPhase;
                let tone = match scanner.phase {
                    QrPhase::Looking => Tone::Ok,
                    QrPhase::Starting => Tone::Info,
                    QrPhase::NoCamera => Tone::Warn,
                    QrPhase::Off | QrPhase::Stopped => Tone::Off,
                };
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
                let p = ui.painter();
                widgets::status_dot(p, pos2(row.left() + 5.0, row.top() + 20.0), tone, scanner.scanning());
                let state = Txt::new(layout::qr_state(scanner), 15.0).weight(weight::SEMIBOLD);
                widgets::text(p, pos2(row.left() + 20.0, row.top() + 20.0), Align2::LEFT_CENTER, &state);
                let room = row.width() - 200.0;
                widgets::text_truncated(p, pos2(row.left() + 20.0, row.top() + 46.0), Align2::LEFT_CENTER, &Txt::new(&note, 12.5).color(theme::fg_3()), room);
                if !scanner.scanning() {
                    let button = Button::new(tr("Scan again")).icon(icons::QR_CODE).variant(Variant::Primary);
                    let bw = button.desired_width(ui);
                    if button.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.center().y - 18.0), vec2(bw, 36.0))).clicked() {
                        acts.push(Act::Press(Target::QrAgain));
                    }
                }
            },
        )
    });
    let link = scanner.link.as_deref();
    let shown = link.map_or_else(|| tr("None yet").to_string(), |l| layout::short_link(l, 90));
    let policy = tr("Only http and https links open, each once while it stays before the camera");
    let notice = menu.notice.clone();
    m.add(2, |ui| {
        section(ui, cx, 2, icons::LINK_SIMPLE, tr("Last link opened"), Some(notice.as_deref().map_or(policy, tr)), |ui| {
            widgets::field(ui, &shown, None, 260.0, |ui| {
                if Button::new(tr("Open again")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).enabled(link.is_some()).show(ui).clicked() {
                    acts.push(Act::Press(Target::QrOpen));
                }
                ui.add_space(8.0);
                if Button::new(tr("Copy link")).icon(icons::COPY).variant(Variant::Secondary).enabled(link.is_some()).show(ui).clicked() {
                    acts.push(Act::Press(Target::QrCopy));
                }
            });
        })
    });
    m.add(3, |ui| {
        note_card(
            ui,
            cx,
            3,
            icons::INFO,
            tr("Turning the stream camera on"),
            tr("In VRChat, open the camera, choose Stream, then switch Spout Stream on in the camera's settings. Settings › Spout sender picks another sender."),
        )
    });
    m.finish(ui);
}

/// Previous instances: Invite me sends the player an invite back to one, from their own VRChat account when it is
/// connected here (`own_vrchat`, REQUEST20 4), else from Orbiters' VRChat account once it is their friend (Add Orbiters as
/// a friend, with its name and page, shows above the list when Orbiters asked for it). When only their own account can
/// do it, Connect VRChat shows above the list, with why.
pub(super) fn instances(ui: &mut Ui, cx: &Cx, menu: &Menu, own_vrchat: bool, acts: &mut Vec<Act>) {
    top(ui, cx, tr("Previous instances"), &layout::text(menu, Content::InstancesTitle), acts);
    let mut index = 1;
    if let Some(why) = menu.invite_vrchat.as_deref().filter(|_| !menu.invite_waiting) {
        section_up_to(ui, cx, f32::INFINITY, index, icons::SIGN_IN, tr("Invite me needs your VRChat account"), Some(why), |ui| {
            if Button::new(tr("Connect VRChat")).icon(icons::SIGN_IN).variant(Variant::Primary).show(ui).clicked() {
                acts.push(Act::VrchatAccount);
            }
        });
        index += 1;
    }
    if let Some(account) = &menu.invite_account {
        let why = tr("VRChat lets Orbiters invite only its friends: in VRChat, Social, search the name, Add friend; then Try again");
        section_up_to(ui, cx, f32::INFINITY, index, icons::USER, tr("Add Orbiters as a friend"), Some(why), |ui| {
            let link = layout::short_link(&account.link, 70);
            widgets::field(ui, &account.name, Some(&link), 420.0, |ui| {
                let again =
                    Button::new(tr("Try again")).icon(icons::PAPER_PLANE_TILT).variant(Variant::Primary).enabled(!menu.invite_waiting && menu.inviting.is_some());
                if again.show(ui).clicked() {
                    acts.push(Act::Press(Target::InviteAgain));
                }
                ui.add_space(8.0);
                if Button::new(tr("Open link")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).show(ui).clicked() {
                    acts.push(Act::Press(Target::OpenFriendLink));
                }
                ui.add_space(8.0);
                if Button::new(tr("Copy name")).icon(icons::COPY).variant(Variant::Secondary).show(ui).clicked() {
                    acts.push(Act::Press(Target::CopyFriendName));
                }
            });
        });
        index += 1;
    }
    if menu.instances.is_empty() {
        let text = if menu.instances_ready { tr("Worlds you join in VRChat show here, newest first.") } else { tr("Reading VRChat's logs…") };
        return note_card(ui, cx, index, icons::GLOBE, tr("No instance yet"), text);
    }
    let sub = if own_vrchat {
        tr("Your VRChat account invites you back: look at your VRChat notifications")
    } else {
        tr("Orbiters' VRChat account invites you back: open the invite in VRChat")
    };
    // As wide as the page: the instances go side by side on wide ones.
    section_up_to(ui, cx, f32::INFINITY, index, icons::GLOBE, tr("Instances you were in"), Some(sub), |ui| {
        ui.add_space(4.0);
        row_columns(ui, "orbiters-home-instances", ROW_MIN_W, ROW_GAP, menu.page_instances().len(), |ui, i, first| {
            if !first {
                widgets::separator(ui);
            }
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
            // This row's invite is the one asked (batch 1201 A): busy until the answer, then the answer under its name.
            let this = menu.page_instances().get(i).is_some_and(|row| menu.inviting.as_deref() == Some(row.location.as_str()));
            let busy = this && menu.invite_waiting;
            let answered = menu.invite_said.as_deref().filter(|_| this && !menu.invite_waiting);
            let invite =
                Button::new(tr("Invite me")).icon(icons::PAPER_PLANE_TILT).size(Size::Sm).enabled(!menu.invite_waiting).id_salt(("orbiters-home-invite", i));
            let sending = crate::invite_me::sending_words(false);
            let invite_w = if busy { crate::invite_me::busy_width(ui, sending, 12.5, 32.0) } else { invite.desired_width(ui) };
            let button = Rect::from_min_size(pos2(r.right() - invite_w, r.center().y - 16.0), vec2(invite_w, 32.0));
            {
                let p = ui.painter();
                let room = r.width() - invite_w - 16.0;
                let world = Txt::new(layout::text(menu, Content::InstanceWorld(i as u8)), 13.5).weight(weight::MEDIUM);
                widgets::text_truncated(p, pos2(r.left(), r.center().y - 9.0), Align2::LEFT_CENTER, &world, room);
                match answered {
                    Some(said) => {
                        let ok = menu.invite_went == Some(true);
                        let color = if ok { theme::OK } else { theme::DANGER };
                        let glyph = if ok { icons::CHECK_CIRCLE } else { icons::WARNING_CIRCLE };
                        widgets::icon(p, pos2(r.left() + 7.0, r.center().y + 11.0), glyph, 13.0, color);
                        let line = widgets::text_truncated(p, pos2(r.left() + 18.0, r.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(said, 12.0).color(color), room - 18.0);
                        ui.interact(line, Id::unique(("orbiters-home-invite-said", i)), Sense::hover()).on_hover_text(said);
                    }
                    None => {
                        let meta = Txt::new(layout::text(menu, Content::InstanceMeta(i as u8)), 12.0).color(theme::fg_3());
                        widgets::text_truncated(p, pos2(r.left(), r.center().y + 11.0), Align2::LEFT_CENTER, &meta, room);
                    }
                }
            }
            if busy {
                crate::invite_me::busy(ui.painter(), button, sending, 12.5);
                ui.ctx().request_repaint();
            } else if invite.confirm_at(ui, button) {
                acts.push(Act::Press(Target::InviteMe(i as u8)));
            }
        });
        if menu.has_previous() || menu.has_next() {
            if let Some(target) = pager(ui, menu) {
                acts.push(Act::Press(target));
            }
        }
    });
}

pub(super) const SWATCH: f32 = 26.0;
pub(super) const SWATCH_GAP: f32 = 10.0;

pub(super) fn swatches_width() -> f32 {
    LIGHT_COLORS.len() as f32 * (SWATCH + SWATCH_GAP) - SWATCH_GAP + 8.0
}

/// The light's colours as round swatches, the chosen one ringed; the one pressed (pressing turns the light on, the
/// chosen colour too).
pub(super) fn swatches(ui: &mut Ui, chosen: u8) -> Option<u8> {
    let (rect, _) = ui.allocate_exact_size(vec2(swatches_width(), 36.0), Sense::hover());
    let ctx = ui.ctx().clone();
    let mut pressed = None;
    for (i, (_, [r, g, b])) in LIGHT_COLORS.iter().enumerate() {
        let center = pos2(rect.left() + 4.0 + SWATCH / 2.0 + i as f32 * (SWATCH + SWATCH_GAP), rect.center().y);
        let id = Id::unique(("orbiters-home-colour", i));
        let resp = ui.interact(Rect::from_center_size(center, Vec2::splat(SWATCH + 8.0)), id, Sense::click());
        if widgets::pressed(&resp) {
            pressed = Some(i as u8);
        }
        let on = anim::toggle(&ctx, id.with("on"), i as u8 == chosen, Spring::SNAPPY);
        let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
        let down = anim::toggle(&ctx, id.with("down"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
        let p = ui.painter();
        let ring = theme::mix(theme::white(0.18 * hover), theme::fg(), on);
        if ring.a() > 0 {
            p.circle_stroke(center, SWATCH / 2.0 + 4.0, Stroke::new(2.0, ring));
        }
        p.circle_filled(center, SWATCH / 2.0 * (1.0 - 0.1 * down), Color32::from_rgb(*r, *g, *b));
        resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(strings::LIGHT_COLORS.get(i).map_or("", |&t| menu_text(t)));
    }
    pressed
}

