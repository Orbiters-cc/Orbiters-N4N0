//! The N4N0 tab's cards, in Settings › N4N0 companion since batch 1201 D made the tab Social (talking to N4N0 is the bar at the top of the window, `crate::chat_bar`, on every page, and N4N0's conversation in Social): what N4N0 knows of the avatar (the N4N0 prop and its panel),
//! calls, saved videos, what Orbiters costs this computer, and testing what everyone sees of N4N0 (its states, sample
//! texts, away, hidden, touched). N4N0's settings (the bot, the AFK message, carried and held parameters, its menu, calls
//! on or off, its ears and its assistant) are in Settings › N4N0 companion and Voice & assistant (REQUEST21 2): the
//! heading's Settings button goes there.

use super::{section, Cx};
use crate::ipc::N4n0Command;
use crate::state::{CallLink, CallPhase, CallView, N4n0Face, N4n0Status};
use egui::{pos2, vec2, Align2, Layout, Sense, Ui, UiBuilder};
use orbiters_i18n::{mark, tr, tr_ctx, tr_latin, tr_n};
use orbiters_n4n0::NO_PANEL;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

#[derive(Default)]
pub struct State {
    /// The avatar gun's card and its picker (`super::avatar_gun`).
    gun: super::avatar_gun::State,
    /// The Live card: its five minutes and the view chosen.
    live: Live,
}

/// The Live card (batch 1208): the points the service published, kept here for five minutes (`crate::perf::live`).
#[derive(Default)]
pub struct Live {
    pub series: crate::perf::live::Series,
    pub view: LiveView,
}

/// What the Live graph compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveView {
    #[default]
    FrameTime,
    Processor,
    GraphicsCard,
    Memory,
}

impl State {
    /// The avatar gun's card and picker (the screenshot review stages them).
    pub fn gun_mut(&mut self) -> &mut super::avatar_gun::State {
        &mut self.gun
    }

    /// The Live card (the screenshot review stages it).
    pub fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    /// Whether the N4N0 companion sub-tab holds decoded textures safe to shed while unseen.
    pub fn has_unseen_cache(&self) -> bool {
        self.gun.has_unseen_cache()
    }

    /// Releases decoded textures held by the N4N0 companion sub-tab.
    pub fn release_pictures(&mut self) -> bool {
        self.gun.release_pictures()
    }
}

/// Friend alerts (controller/friend_watch.rs, batch 1130 K): each with the friend's name as Home shows it, what it waits for,
/// once or every time, and its Stop; how they are told; how to make one.
fn friend_alerts(ui: &mut Ui, cx: &Cx) {
    let snap = cx.snap;
    let watches = &snap.friend_watch.watches;
    let sub = if watches.is_empty() { tr("Ask N4N0 to tell you when a friend goes blue, comes online…").to_string() } else { tr_n("{count} alert", "{count} alerts", watches.len() as u64) };
    // (Stream V round 2: VRCX's / VRCNext's followed copy is watched too, as `friend_watch::live_account` does.)
    let shown = match &snap.launcher.source {
        orbiters_core::launcher::Source::SignedIn { user_id, .. } => Some(user_id.as_str()),
        orbiters_core::launcher::Source::Database { following: true, account, .. } if !account.is_empty() => Some(account.as_str()),
        _ => None,
    };
    section(ui, cx, 7, icons::BELL, tr("Friend alerts"), Some(&sub), |ui| {
        for (i, w) in watches.iter().enumerate() {
            if i > 0 {
                widgets::separator(ui);
            }
            let name = snap.launcher.friends.iter().find(|f| f.id == w.friend).map_or(w.name.as_str(), |f| f.name.as_str());
            let mut desc = format!("{} · {}", w.waits(), if w.every { tr("Every time") } else { tr("Once") });
            if shown.is_some_and(|me| me != w.account) {
                desc = format!("{desc} · {}", tr("Another VRChat account"));
            }
            widgets::field(ui, name, Some(&desc), 40.0, |ui| {
                if Button::new("").icon(icons::TRASH).variant(Variant::Ghost).size(Size::Sm).hint(tr("Stop this alert")).id_salt(("friend-alert-stop", w.id)).confirm(ui) {
                    cx.ctl.friend_watch(crate::controller::friend_watch::Command::Remove { id: w.id });
                }
            });
        }
        if !watches.is_empty() {
            ui.add_space(4.0);
        }
        let how = if shown.is_none() {
            tr("Friend alerts watch your VRChat friends list: sign in to VRChat in Settings.")
        } else if crate::system_notice::reach() == crate::system_notice::Reach::Off {
            // A Mac whose System Settings refuse the app's notifications (Mac round 2): the window tells it.
            tr("Notifications of Orbiters - N4N0 are off in System Settings › Notifications: N4N0 tells you in this window.")
        } else if crate::system_notice::reach() == crate::system_notice::Reach::Yes && cfg!(target_os = "macos") {
            // A Mac (batch 1201 C): Notification Center, and no VR overlay there.
            tr("N4N0 tells you with a notification of macOS, in its Notification Center.")
        } else if crate::system_notice::reach() == crate::system_notice::Reach::Yes && orbiters_core::here::LINUX {
            tr("N4N0 tells you with a notification of your desktop, while this window is open.")
        } else if crate::system_notice::reach() == crate::system_notice::Reach::Yes {
            tr("N4N0 tells you with a Windows notification, and in the headset while the VR overlay runs.")
        } else {
            tr("N4N0 tells you in this window: this system shows no notifications from Orbiters yet.")
        };
        note(ui, how, theme::fg_3());
        ui.add_space(8.0);
    })
}

/// The resource cards at the top of Settings › N4N0 companion: Footprint (with the Translation and AI assistant
/// switches that free their memory at once) beside Live (N4N0 vs VRChat frame time, processor, graphics card and memory).
pub fn usage_cards(m: &mut super::Masonry, cx: &mut Cx, state: &mut State, key: usize, cards: &mut Vec<(&'static str, egui::Rect)>, draft: &mut orbiters_core::settings::Settings) -> bool {
    let snap = cx.snap;
    let n4n0 = &snap.n4n0;
    let mut apply = false;
    placed(m, cards, key, mark("Footprint"), |ui| section(ui, cx, key, icons::CPU, tr("Footprint"), Some(tr("What Orbiters and VRChat use on this computer")), |ui| {
        // Round 5: while this card shows, the service also measures the graphics card and the whole computer.
        if ui.is_rect_visible(ui.max_rect()) {
            crate::footprint_view::watch(ui.ctx(), cx.ctl);
        }
        if n4n0.resources.is_empty() {
            note(ui, tr("Measured every few seconds while Orbiters runs."), theme::fg_3());
            ui.add_space(8.0);
        }
        if let Some(line) = crate::footprint_view::machine(snap) {
            note(ui, &tr!("This computer: {figures}", figures = line), theme::fg_2());
            ui.add_space(8.0);
        }
        #[cfg(target_os = "macos")]
        const COLUMNS: [f32; crate::footprint_view::COLUMNS] = [72.0, 130.0, 84.0];
        #[cfg(not(target_os = "macos"))]
        const COLUMNS: [f32; crate::footprint_view::COLUMNS] = [72.0, 112.0, 52.0, 76.0, 64.0];
        let column_x = |right: f32, i: usize| right - COLUMNS[i + 1..].iter().sum::<f32>() - 12.0 * (COLUMNS.len() - 1 - i) as f32;
        let rows = crate::footprint_view::rows(snap);
        if !rows.is_empty() {
            let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
            for (i, label) in crate::footprint_view::headings().into_iter().enumerate() {
                widgets::text(ui.painter(), pos2(column_x(head.right(), i), head.center().y), Align2::RIGHT_CENTER, &Txt::caps(label));
            }
        }
        for (i, p) in rows.iter().enumerate() {
            // A process of Orbiters (its window, its service…) under the whole: no line between them, set in.
            if i > 0 && !p.part {
                widgets::separator(ui);
            }
            // A reason line with its Turn off (batch 1213) is a little taller, for the button.
            let off = p.off.filter(|_| p.note.is_some());
            let tall = if p.part { 30.0 } else { 40.0 } + match (&p.note, off) {
                (Some(_), Some(_)) => 22.0,
                (Some(_), None) => 14.0,
                _ => 0.0,
            };
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover());
            let painter = ui.painter().clone();
            let name_w = column_x(row.right(), 0) - COLUMNS[0] - row.left() - 16.0;
            let name = if p.part { Txt::new(&p.name, 12.5).color(theme::fg_2()) } else { Txt::new(&p.name, 13.5).weight(weight::MEDIUM) };
            let left = row.left() + if p.part { 16.0 } else { 0.0 };
            let name_y = if p.note.is_some() { row.center().y - if off.is_some() { 11.0 } else { 7.0 } } else { row.center().y };
            widgets::text_truncated(&painter, pos2(left, name_y), Align2::LEFT_CENTER, &name, name_w);
            if let Some(why) = &p.note {
                // On its own line under the figures: the row's whole width, its Turn off right after it (batch 1213, Enzo:
                // "add buttons to disable translation or text recognition in one click when they are activated").
                let note_y = name_y + if off.is_some() { 19.0 } else { 15.0 };
                let button = off.map(|off| Button::new(off.label()).icon(if off == crate::footprint_view::TurnOff::SpeechDownload { icons::X } else { icons::POWER }).variant(Variant::Ghost).size(Size::Sm).id_salt(("footprint-off", i)));
                let button_w = button.as_ref().map_or(0.0, |b| b.desired_width(ui));
                let room = row.right() - left - if button.is_some() { button_w + 8.0 } else { 0.0 };
                let said = widgets::text_truncated(&painter, pos2(left, note_y), Align2::LEFT_CENTER, &Txt::new(why, 11.5).color(theme::fg_3()), room);
                if let (Some(button), Some(off)) = (button, off) {
                    let at = egui::Rect::from_min_size(pos2(said.right() + 8.0, note_y - 13.0), vec2(button_w, 26.0));
                    if button.show_at(ui, at).on_hover_text(off.says()).clicked() {
                        off.apply(draft);
                        apply = true;
                        if let Some(command) = off.command() {
                            cx.ctl.n4n0(command);
                        }
                    }
                }
            }
            let painter = &painter;
            let ink = if p.part { theme::fg_3() } else { theme::fg_2() };
            for (c, value) in p.values().into_iter().enumerate() {
                widgets::text(painter, pos2(column_x(row.right(), c), name_y), Align2::RIGHT_CENTER, &Txt::new(value, if p.part { 12.0 } else { 12.5 }).color(ink).mono());
            }
        }
        if !n4n0.resources.is_empty() {
            ui.add_space(4.0);
            note(ui, crate::footprint_view::memory_note(), theme::fg_3());
            if let Some(why) = crate::footprint_view::gpu_note(snap) {
                ui.add_space(2.0);
                note(ui, why, theme::fg_3());
            }
            ui.add_space(8.0);
        }
        // Batch 1208: the two parts that hold the most, off from here to give their memory back now. Settings' own
        // switches (Translation in VR's, Assistant's): the same setting, saved with the page.
        widgets::separator(ui);
        if orbiters_core::here::HERE.reads() {
            let about = crate::footprint_view::translation_switch(snap);
            widgets::field(ui, tr("Translation"), Some(&about), 48.0, |ui| {
                let mut on = draft.translate.on_here();
                if widgets::toggle(ui, "footprint-translation", &mut on) {
                    draft.translate.turn(on);
                    apply = true;
                }
            });
            widgets::separator(ui);
        }
        let about = crate::footprint_view::speech_switch(snap);
        // The speech models' download goes on with the assistant off: its Cancel stays in reach here.
        let downloading = snap.n4n0.voice.downloading.is_some();
        let cancel_w = if downloading { Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).desired_width(ui) + 8.0 } else { 0.0 };
        widgets::field(ui, tr("AI assistant"), Some(&about), 48.0 + cancel_w, |ui| {
            // Right to left: the switch at the edge, as the other's, Cancel before it.
            apply |= widgets::toggle(ui, "footprint-assistant", &mut draft.n4n0.assistant);
            if downloading {
                ui.add_space(8.0);
                if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                    cx.ctl.n4n0(N4n0Command::CancelVoiceInstall);
                }
            }
        });
        ui.add_space(4.0);
    }));

    // Beside the footprint: N4N0's frame time, processor, graphics card and memory against VRChat's, every second.
    let live = &mut state.live;
    placed(m, cards, key + 1, mark("Live"), |ui| live_card(ui, cx, key + 1, live));
    apply
}

/// The N4N0 tab's remaining cards, in Settings › N4N0 companion since the tab became Social (batch 1201 D, Enzo: "All the options that
/// wouldn't make sense or integrate well there from the current 'N4N0' tab will go in the settings tab"): what N4N0 knows of
/// the avatar, calls under way, the avatar gun, saved videos, friend alerts and the tests, under Settings' own
/// cards, from `key` on; each card's English title and where it went join `cards`, as Settings' own do (its search and its
/// lights find them by it, `settings_registry`).
pub fn cards(m: &mut super::Masonry, cx: &mut Cx, state: &mut State, key: usize, cards: &mut Vec<(&'static str, egui::Rect)>) {
    let snap = cx.snap;
    let n4n0 = &snap.n4n0;
    {
        {
            let avatar_sub = avatar_line(snap);
            placed(m, cards, key + 2, mark("On your avatar"), |ui| section(ui, cx, key + 2, icons::PERSON, tr("On your avatar"), Some(&avatar_sub), |ui| {
                panel_preview(ui, n4n0);
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                let mut bu = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(egui::Align::Center)));
                bu.spacing_mut().item_spacing = vec2(8.0, 0.0);
                if Button::new(tr("Show a test message")).icon(icons::PLAY).size(Size::Sm).enabled(has_panel(n4n0)).show(&mut bu).clicked() {
                    // It reaches the avatar's panel, which has no Japanese glyphs: English there.
                    cx.ctl.n4n0(N4n0Command::Say { text: tr_latin(mark("Hi, I'm N4N0. Yes, the one in the menu. No, I'm not your friend.")).into() });
                }
                if Button::new(tr("Clear")).icon(icons::X).variant(Variant::Ghost).size(Size::Sm).enabled(n4n0.panel.is_some()).show(&mut bu).clicked() {
                    cx.ctl.n4n0(N4n0Command::HidePanel);
                }
                let camera = snap.vrchat.running && !snap.is_capturing();
                if Button::new(tr("Picture in 3 s")).icon(icons::CAMERA).variant(Variant::Ghost).size(Size::Sm).enabled(camera).show(&mut bu).clicked() {
                    cx.ctl.n4n0(N4n0Command::Photo { delay_seconds: 3 });
                }
                ui.add_space(12.0);
                widgets::separator(ui);
                let menu = if n4n0.avatar_id.is_none() {
                    tr("N4N0 looks at your avatar once VRChat loads it.").to_string()
                } else if n4n0.manifest {
                    tr!("Orbiters Toolkit described this avatar's menu: N4N0 knows its {count} controls by name.", count = n4n0.controls)
                } else {
                    tr("N4N0 sees only parameter names. Upload the avatar from Unity with Orbiters Toolkit installed to give N4N0 its menu.").to_string()
                };
                widgets::field(ui, tr("Menu"), Some(&menu), 140.0, |ui| {
                    let (t, c) = if n4n0.manifest { (tr("Known by label"), theme::OK) } else if n4n0.avatar_id.is_some() { (tr("Names only"), theme::WARN) } else { ("–", theme::fg_4()) };
                    let (r, _) = ui.allocate_exact_size(vec2(130.0, 20.0), Sense::hover());
                    widgets::text(ui.painter(), r.right_center(), Align2::RIGHT_CENTER, &Txt::new(t, 12.0).color(c));
                });
                if n4n0.screen && n4n0.prop_sync == Some(8) {
                    ui.add_space(6.0);
                    note(ui, tr("N4N0's screen fills twice as fast with 16 sync values: choose 16 in Orbiters Toolkit's N4N0 settings and upload the avatar again."), theme::fg_3());
                }
            }));

            let calls = &n4n0.calls;
            let calls_sub = match (&calls.call, &calls.link) {
                // Not open to this Orbiters account yet: said, and nothing below can start one.
                (_, CallLink::ComingSoon) => tr(CALLS_SOON_SUB).to_string(),
                (Some(c), _) => call_line(c),
                (None, CallLink::Linked { .. }) if calls.contacts.is_empty() => tr("No friend with Orbiters and N4N0 on right now").to_string(),
                (None, CallLink::Linked { .. }) => tr_n("{count} friend can be called", "{count} friends can be called", calls.contacts.len() as u64),
                (None, CallLink::Off) => tr("Call VRChat friends who have Orbiters and N4N0 too").to_string(),
                (None, CallLink::SignedOut) => tr("Sign in to Orbiters to use calls").to_string(),
                #[cfg(target_os = "macos")]
                (None, CallLink::NoAccount) => tr("Sign in to VRChat in Settings or start VRChat from Home.").to_string(),
                #[cfg(not(target_os = "macos"))]
                (None, CallLink::NoAccount) => tr("Open VRChat, VRCX, VRCX-0 or VRCNext once so Orbiters knows your VRChat account").to_string(),
                (None, CallLink::NotLinked { .. }) => tr("Calls require a verified VRChat account").to_string(),
            };
            let mut accounts = false;
            // Beside Settings' own Calls card (its switch): who can be called now, the call under way, linking the account.
            placed(m, cards, key + 4, mark("Friends to call"), |ui| section(ui, cx, key + 4, icons::BROADCAST, tr("Friends to call"), Some(&calls_sub), |ui| {
                if calls.coming_soon() {
                    note(ui, tr(CALLS_SOON_WHY_PAGE), theme::fg_3());
                    ui.add_space(8.0);
                } else if !snap.settings.n4n0.calls {
                    note(ui, tr(CALLS_OFF), theme::fg_3());
                    ui.add_space(8.0);
                }
                if let CallLink::NotLinked { account, source } = &calls.link {
                    let desc = tr!("{source} found {account}. Linking it while playing doesn’t enable calls.", source = source, account = account);
                    widgets::field(ui, tr(super::vrchat_link_card::CARD), Some(&desc), 160.0, |ui| {
                        accounts = Button::new(tr("Accounts")).icon(icons::LINK_SIMPLE).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked();
                    });
                }
                if let Some(call) = &calls.call {
                    widgets::separator(ui);
                    let title = call.name.clone();
                    let line = call_line(call);
                    widgets::field(ui, &title, Some(&line), 260.0, |ui| {
                        let ringing = call.incoming && call.phase == CallPhase::Ringing;
                        let end = if ringing { tr("Decline") } else { tr("Hang up") };
                        // Each for the call it shows: another one's button is another button.
                        let number = Some(call.number);
                        if Button::new(end).icon(icons::X).variant(Variant::Ghost).size(Size::Sm).id_salt(("n4n0-call-end", number)).confirm(ui) {
                            cx.ctl.n4n0(N4n0Command::EndCall { call: number, stamp: None });
                        }
                        ui.add_space(8.0);
                        if ringing {
                            if Button::new(tr("Answer")).icon(icons::MICROPHONE).variant(Variant::Primary).size(Size::Sm).id_salt(("n4n0-call-answer", number)).confirm(ui) {
                                cx.ctl.n4n0(N4n0Command::AnswerCall { call: number, stamp: None });
                            }
                        } else {
                            let label = if call.muted { tr_ctx("call", "Unmute") } else { tr_ctx("call", "Mute") };
                            if Button::new(label).icon(icons::MICROPHONE).size(Size::Sm).id_salt(("n4n0-call-mute", number, call.muted)).show(ui).clicked() {
                                cx.ctl.n4n0(N4n0Command::MuteCall { on: !call.muted, call: number, stamp: None });
                            }
                        }
                    });
                }
                if matches!(calls.link, CallLink::Linked { .. }) {
                    for contact in &calls.contacts {
                        widgets::separator(ui);
                        widgets::field(ui, &contact.name, Some(tr("Has Orbiters and N4N0 on now")), 100.0, |ui| {
                            if Button::new(tr("Call")).icon(icons::BROADCAST).size(Size::Sm).enabled(calls.call.is_none()).confirm(ui) {
                                cx.ctl.n4n0(N4n0Command::Call { contact: contact.id.clone(), stamp: None });
                            }
                        });
                    }
                }
            }));

            if accounts {
                cx.go = Some(super::Go::Settings("account.vrchat-links"));
            }
            let videos_sub = if n4n0.videos.is_empty() { tr("Ask N4N0 to “save this video” while a world plays one").to_string() } else { tr!("{count} saved", count = n4n0.videos.len()) };
            // The avatar gun: what it is loaded with, its picker, who may change this avatar (where VRChat runs here).
            if orbiters_core::osc::VRCHAT_RUNS_HERE {
                let gun = &mut state.gun;
                placed(m, cards, key + 6, super::avatar_gun::TITLE, |ui| super::avatar_gun::card(ui, cx, key + 6, gun));
            }
            placed(m, cards, key + 5, mark("Saved videos"), |ui| section(ui, cx, key + 5, icons::FILM_STRIP, tr("Saved videos"), Some(&videos_sub), |ui| {
                if let Some(video) = &snap.vrchat.world.last_video {
                    widgets::field(ui, tr("Playing in this world"), Some(&video.url), 150.0, |ui| {
                        if Button::new(tr("Save it")).icon(icons::DOWNLOAD_SIMPLE).size(Size::Sm).show(ui).clicked() {
                            cx.ctl.n4n0(N4n0Command::SaveVideo);
                        }
                    });
                    if !n4n0.videos.is_empty() {
                        widgets::separator(ui);
                    }
                }
                for (i, v) in n4n0.videos.iter().take(12).enumerate() {
                    if i > 0 {
                        widgets::separator(ui);
                    }
                    let title = v.title.clone().unwrap_or_else(|| v.url.clone());
                    let when = super::local_time(&v.saved_utc);
                    let desc = match &v.world { Some(w) => format!("{w} · {when}"), None => when };
                    widgets::field(ui, &title, Some(&desc), 236.0, |ui| {
                        if Button::new("").icon(icons::TRASH).variant(Variant::Ghost).size(Size::Sm).hint(tr("Remove")).confirm(ui) {
                            cx.ctl.n4n0(N4n0Command::RemoveVideo { url: v.url.clone() });
                        }
                        ui.add_space(4.0);
                        if Button::new(tr("Open")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                            let _ = crate::controller::open_url(&v.url);
                        }
                        ui.add_space(4.0);
                        if Button::new(tr("Copy link")).icon(icons::COPY_SIMPLE).size(Size::Sm).show(ui).clicked() {
                            cx.ctl.n4n0(N4n0Command::CopyText { text: v.url.clone() });
                        }
                    });
                }
                if n4n0.videos.is_empty() && snap.vrchat.world.last_video.is_none() {
                    note(ui, tr("Saved videos stay on this computer. Copy a link and paste it in a world's video player."), theme::fg_3());
                    ui.add_space(8.0);
                }
            }));

            // Friend alerts N4N0 keeps (batch 1130 K): the one place they are listed and stopped.
            placed(m, cards, key + 7, mark("Friend alerts"), |ui| friend_alerts(ui, cx));

            let prop = has_panel(n4n0);
            let testing_sub = match n4n0.prop_sync {
                Some(_) if !prop => tr(NO_PANEL).to_string(),
                Some(n) => tr!("What everyone sees of your N4N0 · {count} text slots", count = n),
                None => tr("Wear an avatar with the N4N0 prop in VRChat to test it").to_string(),
            };
            placed(m, cards, key + 9, mark("Testing"), |ui| section(ui, cx, key + 9, icons::FLASK, tr("Testing"), Some(&testing_sub), |ui| {
                // The button's own width (a longer word in another language), so the description does not run under it.
                let play_w = Button::new(tr("Play every state")).icon(icons::PLAY).size(Size::Sm).desired_width(ui).max(150.0);
                widgets::field(
                    ui,
                    tr("States"),
                    Some(tr("Hold N4N0 in one state, as everyone sees it, or play them all, two seconds each. Automatic follows what N4N0 is doing.")),
                    play_w + 8.0,
                    |ui| {
                        if Button::new(tr("Play every state")).icon(icons::PLAY).size(Size::Sm).enabled(prop && !n4n0.test_cycle).show(ui).clicked() {
                            cx.ctl.n4n0(N4n0Command::TestCycle);
                        }
                    },
                );
                ui.add_space(8.0);
                let mut face = n4n0.test_face;
                let mut options = vec![widgets::SegOption::new(None, tr("Automatic"))];
                options.extend(N4n0Face::ALL.iter().map(|f| widgets::SegOption::new(Some(*f), state_label(*f))));
                ui.add_enabled_ui(prop, |ui| {
                    if widgets::segmented(ui, "n4n0-test-face", &mut face, &options, true) {
                        cx.ctl.n4n0(N4n0Command::TestFace { face });
                    }
                });
                ui.add_space(12.0);
                widgets::separator(ui);
                widgets::field(ui, tr("Panel text"), Some(tr("Sample texts on the panel: a short line, a full panel (its edges marked), several pages, every glyph.")), 0.0, |_| {});
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                let mut bu = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(egui::Align::Center)));
                bu.spacing_mut().item_spacing = vec2(8.0, 0.0);
                for (label, text) in [(tr("Short"), tr_latin(TEST_SHORT).to_string()), (tr("Full panel"), test_full_panel()), (tr("Several pages"), tr_latin(TEST_PAGES).to_string()), (tr("Every glyph"), test_every_glyph())] {
                    if Button::new(label).variant(Variant::Secondary).size(Size::Sm).enabled(prop).show(&mut bu).clicked() {
                        cx.ctl.n4n0(N4n0Command::Say { text });
                    }
                }
                if Button::new(tr("Clear")).icon(icons::X).variant(Variant::Ghost).size(Size::Sm).enabled(n4n0.panel.is_some()).show(&mut bu).clicked() {
                    cx.ctl.n4n0(N4n0Command::HidePanel);
                }
                ui.add_space(12.0);
                widgets::separator(ui);
                let mut away = n4n0.test_afk;
                widgets::field(ui, tr("Act as away"), Some(tr("The sleeping N4N0 and your AFK message, as when VRChat says you are away.")), 48.0, |ui| {
                    if widgets::toggle(ui, "n4n0-test-afk", &mut away) {
                        cx.ctl.n4n0(N4n0Command::TestAfk { on: away });
                    }
                });
                widgets::separator(ui);
                let mut diagnostics = n4n0.test_pictures;
                widgets::field(
                    ui,
                    tr("Picture diagnostics"),
                    Some(tr("The avatar's screen frames each picture in the colour of why it shows its thumbnail or its full picture, and shows the textures' state in a row at its bottom left (N4N0 screens of revision 12).")),
                    64.0,
                    |ui| {
                        if widgets::toggle(ui, "n4n0-test-pictures", &mut diagnostics) {
                            cx.ctl.n4n0(N4n0Command::TestPictures { on: diagnostics });
                        }
                    },
                );
                widgets::separator(ui);
                widgets::field(ui, tr("Touch N4N0"), Some(tr("As if your hand touched it: the menu opens (or N4N0 listens for one sentence, with that off).")), 110.0, |ui| {
                    let ears = n4n0.voice.installed && snap.settings.n4n0.assistant;
                    if Button::new(tr("Touch")).icon(icons::CROSSHAIR).variant(Variant::Secondary).size(Size::Sm).enabled(prop && ears).show(ui).clicked() {
                        cx.ctl.n4n0(N4n0Command::TestTouch);
                    }
                });
            }));
        }
    }
}

/// The Live card (batch 1208, Enzo: "see the frame time of N4N0, VRChat, and the comparison of the CPU / GPU live usage of the
/// two in live in a graph"): one graph at a time, as the website's graph of a run (`super::live_chart`). While it shows, it
/// asks the service for a point a second (`crate::perf::live`); the five minutes are kept here.
fn live_card(ui: &mut Ui, cx: &Cx, index: usize, live: &mut Live) {
    use super::live_chart::{self as chart, Graph, Line, Stroke2};
    use crate::perf::live::SPAN_S;
    let snap = cx.snap;
    if snap.footprint.live {
        live.series.merge(&snap.footprint.tail);
    }
    let points = live.series.points();
    let times: Vec<u64> = points.iter().map(|p| p.at_ms).collect();
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    let facts = live_facts(points, now_ms, snap.footprint.live_every_ms);
    // The cadence said (a point every 15 s beside a game on a Mac, where the reading is kept cheap).
    let subtitle = if facts.every_ms <= 1_500 {
        tr("N4N0 beside VRChat, every second, over the last five minutes").to_string()
    } else {
        orbiters_i18n::tr!("N4N0 beside VRChat, a point every {seconds} s, over the last five minutes", seconds = (facts.every_ms as f32 / 1000.0).round())
    };
    section(ui, cx, index, icons::CHART_LINE, tr("Live"), Some(&subtitle), |ui| {
        let options = [
            widgets::SegOption::new(LiveView::FrameTime, tr("Frame time")),
            widgets::SegOption::new(LiveView::Processor, tr("Processor")),
            #[cfg(not(target_os = "macos"))]
            widgets::SegOption::new(LiveView::GraphicsCard, tr("Graphics card")),
            widgets::SegOption::new(LiveView::Memory, tr("Memory")),
        ];
        widgets::segmented(ui, "n4n0-live-view", &mut live.view, &options, true);
        ui.add_space(12.0);
        let of = |f: &dyn Fn(&crate::perf::live::LivePoint) -> Option<f32>| points.iter().map(f).collect::<Vec<_>>();
        let span_ms = SPAN_S * 1000;
        let whole = chart::whole(ui);
        let graph_of = |lines, unit, guide, floor, joins, extra_legend, extra_tip| Graph {
            unit,
            times: times.clone(),
            lines,
            guide,
            floor,
            span_ms,
            now_ms,
            joins,
            fresh: facts.fresh.is_some(),
            extra_legend,
            extra_tip,
        };
        // Several VRChats: their figures together, said.
        let several = (snap.footprint.vrchats > 1).then(|| orbiters_i18n::tr!("{count} VRChats run: their figures are added together.", count = snap.footprint.vrchats));
        let (graph, mut about) = match live.view {
            LiveView::FrameTime => {
                let mut lines = vec![Line { label: "N4N0", color: chart::N4N0, stroke: Stroke2::Solid, values: of(&|p| p.n4n0_ms) }];
                // VRChat's lines while some of the five minutes has them; what is said of them, from the newest point only.
                let has_vrchat = points.iter().any(|p| p.vrchat.is_some());
                if has_vrchat {
                    lines.push(Line { label: tr("VRChat · graphics card"), color: chart::VRCHAT, stroke: Stroke2::Solid, values: of(&|p| p.vrchat.map(|v| v.gpu_ms)) });
                    lines.push(Line { label: tr("VRChat · processor"), color: chart::VRCHAT, stroke: Stroke2::Dashed, values: of(&|p| p.vrchat.map(|v| v.cpu_ms)) });
                }
                let guide = facts.headset_ms.map(|budget| (budget, orbiters_i18n::tr!("One refresh of the headset: {ms} ms", ms = format!("{budget:.1}"))));
                let extra_legend = has_vrchat.then(|| {
                    let fps = facts.fresh.and_then(|p| p.vrchat).map(|v| format!("{:.0} FPS", v.fps)).unwrap_or_else(|| crate::footprint_view::NONE.to_string());
                    format!("{}  {fps}", tr("VRChat FPS"))
                });
                let extra_tip = has_vrchat.then(|| {
                    let vals = points.iter().map(|p| p.vrchat.map(|v| format!("{:.0} FPS", v.fps))).collect();
                    (tr("VRChat FPS"), vals)
                });
                // What frame time is here (verification L8), then where it comes from now.
                let mut about = tr("Frame time here is work, not the time from one frame to the next: N4N0's is what each turn of its loop takes, its wait left out; VRChat's two lines are the processor and graphics card time SteamVR measures for each of its frames.").to_string();
                let now = if facts.fresh.is_none() {
                    // Kept from before the card closed: nothing is known yet of what runs now.
                    tr("These readings are from before: the next comes within a second or two.")
                } else if facts.vr {
                    if guide.is_some() {
                        tr("Above the dashed line, a frame takes longer than one refresh of the headset.")
                    } else {
                        tr("SteamVR did not say the headset's refresh rate: no line is drawn for it.")
                    }
                } else if facts.window {
                    tr("On the desktop, N4N0's loop is this window's own frame time; VRChat's frame time and FPS are measured by SteamVR, in VR only.")
                } else if facts.ours {
                    tr("On the desktop, N4N0's loop is its panels' beside VRChat's menus; VRChat's frame time is measured by SteamVR, in VR only.")
                } else {
                    tr("Neither N4N0's SteamVR overlay nor its panels beside VRChat's menus run now.")
                };
                about = format!("{about} {now}");
                (graph_of(lines, "ms", guide, 5.0, live_joins(points, false), extra_legend, extra_tip), about)
            }
            LiveView::Processor => {
                let lines = vec![
                    Line { label: "N4N0", color: chart::N4N0, stroke: Stroke2::Solid, values: of(&|p| p.cpu[0]) },
                    Line { label: "VRChat", color: chart::VRCHAT, stroke: Stroke2::Solid, values: of(&|p| p.cpu[1]) },
                    Line { label: tr("Whole computer"), color: whole, stroke: Stroke2::Dotted, values: of(&|p| p.cpu[2]) },
                ];
                (graph_of(lines, "%", None, 10.0, live_joins(points, false), None, None), if cfg!(target_os = "macos") {
                    tr("Shares of the whole processor across all cores. Activity Monitor shows 100% for each full core.")
                } else {
                    tr("Shares of the whole processor, all its cores together, as Task Manager counts them.")
                }.to_string())
            }
            LiveView::GraphicsCard => {
                let lines = vec![
                    Line { label: "N4N0", color: chart::N4N0, stroke: Stroke2::Solid, values: of(&|p| p.gpu[0]) },
                    Line { label: "VRChat", color: chart::VRCHAT, stroke: Stroke2::Solid, values: of(&|p| p.gpu[1]) },
                    Line { label: tr("Whole card"), color: whole, stroke: Stroke2::Dotted, values: of(&|p| p.gpu[2]) },
                ];
                // The card shown, by name: a computer may have two, never added together. Called VRChat's only once VRChat
                // renders on it (re-check of batch 1208).
                let mut about = match &snap.footprint.gpu_card {
                    Some(card) if snap.footprint.gpu_card_of_vrchat => orbiters_i18n::tr!("On {card}, the graphics card VRChat renders on: each program's busiest engine there, as Task Manager's GPU column.", card = card),
                    Some(card) => orbiters_i18n::tr!("On {card}: VRChat renders on no card yet, so this is the one N4N0 uses, or the busiest. Each program's busiest engine there, as Task Manager's GPU column.", card = card),
                    None => tr("Shares of the graphics card: each program's busiest engine, as Task Manager's GPU column.").to_string(),
                };
                let mut cards = points.iter().map(|p| p.card).filter(|c| *c != 0);
                if cards.next().is_some_and(|first| cards.any(|c| c != first)) {
                    about = format!("{about} {}", tr("The lines break where the card shown changed."));
                }
                if snap.footprint.gpu_unavailable {
                    if let Some(why) = crate::footprint_view::gpu_note(snap) {
                        about = format!("{about} {why}");
                    }
                }
                (graph_of(lines, "%", None, 10.0, live_joins(points, true), None, None), about)
            }
            LiveView::Memory => {
                let to_gb = |i: usize| points.iter().map(|p| p.mem_mb[i].map(|mb| mb / 1024.0)).collect::<Vec<_>>();
                let lines = vec![
                    Line { label: "N4N0", color: chart::N4N0, stroke: Stroke2::Solid, values: to_gb(0) },
                    Line { label: "VRChat", color: chart::VRCHAT, stroke: Stroke2::Solid, values: to_gb(1) },
                    Line { label: tr("Whole computer"), color: whole, stroke: Stroke2::Dotted, values: to_gb(2) },
                ];
                (graph_of(lines, "GB", None, 1.0, live_joins(points, false), None, None), if cfg!(target_os = "macos") {
                    tr("Memory as Activity Monitor counts it for each program, alongside total memory in use.")
                } else {
                    tr("Memory as Task Manager counts it: each program's private memory, beside the whole computer's memory in use.")
                }.to_string())
            }
        };
        if let Some(several) = several.filter(|_| live.view != LiveView::FrameTime) {
            about = format!("{about} {several}");
        }
        chart::legend(ui, &graph);
        ui.add_space(6.0);
        let plot = chart::show(ui, egui::Id::unique("n4n0-live-graph"), &graph, 200.0, tr("Measuring every second…"));
        // Readings every second only while the graph itself is on the screen: not scrolled past, not minimized (verification L2).
        if live_on_screen(ui, plot) {
            watch_live(ui.ctx(), cx.ctl);
        }
        ui.add_space(10.0);
        // Before its first second nothing is known of what runs: the graph says it is measuring, and that is all.
        if !points.is_empty() {
            note(ui, &about, theme::fg_3());
            ui.add_space(8.0);
        }
    });
}

/// What the Live card says of its points at `now_ms` (batch 1208, verification L4): kept from before it closed, they are drawn
/// at their real ages, and only the newest, when fresh, says what runs now (VR or the desktop, the headset's rate).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LiveFacts {
    /// How often points come now, ms: as the service says (a second when it says nothing).
    every_ms: u64,
    /// The newest point, when within a gap of now.
    fresh: Option<crate::perf::live::LivePoint>,
    /// From it: VRChat's frames from SteamVR (VR), N4N0's loop running, window loop fallback, one refresh of the headset.
    vr: bool,
    ours: bool,
    window: bool,
    headset_ms: Option<f32>,
}

/// Freshness goes by the service's cadence now, or the newest point's own if slower (re-check of batch 1208, L4/L6: the
/// median of the last twenty intervals blanked the readings for ten points after the cadence changed).
fn live_facts(points: &std::collections::VecDeque<crate::perf::live::LivePoint>, now_ms: u64, every_said_ms: u32) -> LiveFacts {
    use super::live_chart as chart;
    let every_ms = u64::from(every_said_ms).max(1_000);
    let fresh = points.back().copied().filter(|p| now_ms.saturating_sub(p.at_ms) <= chart::gap_ms(every_ms.max(point_every(p))));
    let vrchat = fresh.and_then(|p| p.vrchat);
    LiveFacts {
        every_ms,
        fresh,
        vr: vrchat.is_some(),
        ours: fresh.is_some_and(|p| p.n4n0_ms.is_some()),
        window: fresh.is_some_and(|p| p.n4n0_window),
        headset_ms: vrchat.and_then(|v| v.budget_ms),
    }
}

/// How often points came when this one was made, ms (a second for a point that does not say).
fn point_every(p: &crate::perf::live::LivePoint) -> u64 {
    u64::from(p.every_ms).max(1_000)
}

/// Whether each point is joined to the one before: within a gap of their own cadences, and, for the graphics card
/// (`by_card`), on the same card (re-check of batch 1208: the window's Intel card shown before VRChat started on the RTX
/// would otherwise run on into it, under its name).
fn live_joins(points: &std::collections::VecDeque<crate::perf::live::LivePoint>, by_card: bool) -> Vec<bool> {
    use super::live_chart as chart;
    (0..points.len())
        .map(|i| {
            i > 0 && {
                let (a, b) = (&points[i - 1], &points[i]);
                chart::joined((a.at_ms, point_every(a)), (b.at_ms, point_every(b))) && (!by_card || a.card == b.card)
            }
        })
        .collect()
}

/// The graph is on the screen: its own rectangle inside what the page shows (the card's section is laid out 100,000 points
/// tall, so its rectangle always was), the window not minimized.
fn live_on_screen(ui: &Ui, plot: egui::Rect) -> bool {
    let minimized = ui.ctx().input(|i| i.viewport().minimized == Some(true));
    !minimized && crate::win_cover::is_shown(ui.ctx()) && ui.clip_rect().intersects(plot) && ui.is_visible()
}

/// The Live card shows: a point a second from the service, asked every second while it does.
fn watch_live(ctx: &egui::Context, ctl: &crate::backend::Ctl) {
    let id = egui::Id::unique("live-watch-asked");
    let now = ctx.input(|i| i.time);
    let last = ctx.data(|d| d.get_temp::<f64>(id));
    if last.is_none_or(|t| now - t >= 1.0 || now < t) {
        ctx.data_mut(|d| d.insert_temp(id, now));
        ctl.watch_live();
    }
    ctx.request_repaint_after(std::time::Duration::from_secs(1));
}

/// Card `key` (its English title `card`) in its column, noted where it went.
fn placed(m: &mut super::Masonry, cards: &mut Vec<(&'static str, egui::Rect)>, key: usize, card: &'static str, f: impl FnOnce(&mut Ui)) {
    m.add(key, |ui| {
        let r = ui.scope(f);
        cards.push((card, r.response.rect));
    });
}

/// The avatar gun's picker, over the page while it shows (Settings › N4N0 companion draws it after its cards).
pub fn over_page(ctx: &egui::Context, cx: &mut Cx, state: &mut State) {
    super::avatar_gun::detail(ctx, cx, &mut state.gun);
}

pub(super) fn heading_line(snap: &crate::state::Snapshot) -> String {
    let n4n0 = &snap.n4n0;
    if !snap.settings.n4n0.enabled {
        return tr("N4N0 is off").into();
    }
    if !snap.vrchat.running {
        return tr("Waiting for VRChat").into();
    }
    match (&snap.vrchat.world.avatar_name, n4n0.prop_sync) {
        (Some(a), Some(_)) => tr!("On “{avatar}”", avatar = a),
        (Some(a), None) => tr!("“{avatar}” has no N4N0: add it from My Avatar's gallery", avatar = a),
        (None, Some(_)) => tr("On your avatar").into(),
        (None, None) => tr("Your avatar has no N4N0: add it from My Avatar's gallery").into(),
    }
}

/// What Controller input does, and what the worn avatar takes of it (contracts `Docs/n4n0-input.md`).
pub(super) fn input_line(n4n0: &N4n0Status) -> String {
    let base = tr("Your touchpads and sticks reach avatars made to use N4N0's input parameters (Orbiters Toolkit's README tells creators how).");
    match (n4n0.avatar_id.is_some(), n4n0.input_params) {
        (false, _) => base.to_string(),
        (true, 0) => tr!("{base} This avatar uses none of them.", base = base),
        (true, 1) => tr!("{base} This avatar uses one.", base = base),
        (true, n) => tr!("{base} This avatar uses {count}.", base = base, count = n),
    }
}

fn avatar_line(snap: &crate::state::Snapshot) -> String {
    let n4n0 = &snap.n4n0;
    match (n4n0.prop_sync, n4n0.face) {
        (Some(_), face) if snap.vrchat.running => face_line(face).to_string(),
        (Some(n), _) => tr!("N4N0 prop with {count} text values", count = n),
        (None, _) if n4n0.avatar_id.is_some() => tr("No N4N0 prop on this avatar").into(),
        _ => tr("No avatar yet").into(),
    }
}

/// Where a call stands, in a few words.
/// The Calls section's line, and what it says under the switch, while calls are not open to this account.
pub(super) const CALLS_SOON_SUB: &str = mark("Coming soon: calls aren't open for your account yet");
/// The Calls card's first row while calls are off for this account (the switch is in Settings).
const CALLS_OFF: &str = mark("Off: nobody can call you. Turn calls on in Settings to call friends who have Orbiters and N4N0 too.");
pub(super) const CALLS_SOON_WHY_PAGE: &str = mark("Calls between VRChat friends are on their way to Orbiters - N4N0. Your Orbiters account doesn't have them yet; they'll open here once it does.");

fn call_line(call: &CallView) -> String {
    match call.phase {
        CallPhase::Calling => tr!("Calling {name}…", name = call.name),
        CallPhase::Ringing => tr!("{name} is calling", name = call.name),
        CallPhase::Connecting => tr("Connecting…").to_string(),
        CallPhase::Connected if call.connecting_again => tr("Connecting…").to_string(),
        CallPhase::Connected => {
            let since = call.connected_at_ms.map(|t| now_ms().saturating_sub(t) / 1000).unwrap_or(0);
            let time = format!("{}:{:02}", since / 60, since % 60);
            if call.muted {
                tr!("On a call · {time} · muted", time = time)
            } else {
                tr!("On a call · {time}", time = time)
            }
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A state's name in the Testing section.
fn state_label(face: N4n0Face) -> &'static str {
    match face {
        N4n0Face::Idle => tr("Idle"),
        N4n0Face::Listening => tr("Listening"),
        N4n0Face::Thinking => tr("Thinking"),
        N4n0Face::Talking => tr("Talking"),
        N4n0Face::Sleeping => tr("Sleeping"),
        N4n0Face::Happy => tr("Happy"),
        N4n0Face::Annoyed => tr("Annoyed"),
        N4n0Face::Surprised => tr("Surprised"),
    }
}

const TEST_SHORT: &str = mark("Testing, testing. Is this thing on?");
const TEST_PAGES: &str = mark("This is page one of a test that runs over several pages, to check that each page stays up long enough to read. \
Here comes page two: accents à é è ù ç ô, a little Cyrillic, Привет, and symbols ♥ ★ ♪ → ✓. \
And this is the third and last page. When it has been read, the panel goes away on its own.");

/// Four rows of exactly 32 characters, their first and last cells marked: the panel's edges.
fn test_full_panel() -> String {
    (1..=4).map(|r| format!("[{r}{}]", "·".repeat(29))).collect::<Vec<_>>().join("\n")
}

/// Every glyph of the panel but the space, in table order (two pages).
fn test_every_glyph() -> String {
    orbiters_contracts::n4n0::glyphs().iter().enumerate().filter(|(i, c)| *i > 0 && **c != '\0').map(|(_, c)| *c).collect()
}

/// What N4N0 is doing, as the subtitle says it: a whole sentence for each, so other languages can build it their way.
fn face_line(face: crate::state::N4n0Face) -> &'static str {
    use crate::state::N4n0Face::*;
    match face {
        Idle => tr("N4N0 is floating around"),
        Listening => tr("N4N0 is listening"),
        Thinking => tr("N4N0 is thinking"),
        Talking => tr("N4N0 is talking"),
        Sleeping => tr("N4N0 is asleep"),
        Happy => tr("N4N0 is happy"),
        Annoyed => tr("N4N0 is annoyed"),
        Surprised => tr("N4N0 is surprised"),
    }
}

fn note(ui: &mut Ui, text: &str, color: egui::Color32) {
    let g = ui.painter().layout_job(Txt::new(text, 12.0).color(color).job(ui.available_width()));
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

/// Whether the worn avatar's N4N0 has a panel to write on: one without the floating N4N0 has none.
fn has_panel(n4n0: &N4n0Status) -> bool {
    n4n0.prop_sync.is_some() && !n4n0.without_drone
}

/// The panel as people see it: four rows of 32 characters, white on a dark glass, empty when N4N0 is quiet.
fn panel_preview(ui: &mut Ui, n4n0: &N4n0Status) {
    let width = ui.available_width().min(520.0);
    let (r, _) = ui.allocate_exact_size(vec2(width, 112.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, theme::radius(14.0), theme::ink_950());
    match (&n4n0.panel, n4n0.prop_sync) {
        (Some(text), _) => {
            for (i, row) in text.lines().take(4).enumerate() {
                widgets::text(p, pos2(r.left() + 18.0, r.top() + 22.0 + i as f32 * 22.0), Align2::LEFT_CENTER, &Txt::new(row, 14.0).mono().color(theme::fg()));
            }
        }
        (None, Some(_)) if !has_panel(n4n0) => {
            widgets::text(p, r.center(), Align2::CENTER_CENTER, &Txt::new(tr(NO_PANEL), 12.5).color(theme::fg_4()));
        }
        (None, Some(_)) => {
            widgets::text(p, r.center(), Align2::CENTER_CENTER, &Txt::new(tr("The panel is hidden until N4N0 speaks"), 12.5).color(theme::fg_4()));
        }
        (None, None) => {
            widgets::text(p, r.center(), Align2::CENTER_CENTER, &Txt::new(tr("No N4N0 on this avatar: add it from My Avatar's gallery"), 12.5).color(theme::fg_4()));
        }
    }
    widgets::text(p, pos2(r.right() - 14.0, r.bottom() - 12.0), Align2::RIGHT_CENTER, &Txt::caps(tr("Panel")).color(theme::fg_4()));
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::perf::live::{LiveFrames, LivePoint};
    use std::collections::VecDeque;

    /// Batch 1208, verification L2: the card's section is laid out 100,000 points tall, so its rectangle stayed "visible" with
    /// the page scrolled past the card, and the readings kept coming every second. The graph's own rectangle says it.
    #[test]
    fn scrolled_past_the_graph_stops_asking() {
        let ctx = egui::Context::default();
        let input = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() };
        for (offset, expect) in [(0.0, true), (3_000.0, false)] {
            let mut seen = None;
            let mut out = ctx.run_ui(input(), |ui| {
                // Settings' own scroll, as it places the page: 300 points of it shown, the page moved up by the offset and
                // clipped to what shows (not a scroll area of its own here: the N4N0 page has none, and its source says so).
                let shown = egui::Rect::from_min_size(ui.cursor().min, vec2(400.0, 300.0));
                let mut page = ui.new_child(UiBuilder::new().max_rect(egui::Rect::from_min_size(shown.min - vec2(0.0, offset), vec2(400.0, 106_000.0))));
                page.set_clip_rect(shown);
                // The Live card at the top of the page, other cards under it.
                let inner = egui::Rect::from_min_size(page.cursor().min, vec2(400.0, 100_000.0));
                let mut section = page.new_child(UiBuilder::new().max_rect(inner));
                section.add_space(80.0);
                let (plot, _) = section.allocate_exact_size(vec2(400.0, 200.0), Sense::hover());
                seen = Some((section.is_rect_visible(section.max_rect()), live_on_screen(&section, plot)));
            });
            out.textures_delta.clear();
            let (section_said, graph_said) = seen.unwrap();
            assert!(section_said, "the section's rectangle reads visible either way: the old test");
            assert_eq!(graph_said, expect, "scrolled {offset}: the graph's own rectangle");
        }
    }

    /// Batch 1208, verification L4: points kept from before the card closed are drawn at their real ages; the newest no longer
    /// fresh, nothing is said of what runs now (VR, the headset's line), and the legend says no value "now".
    #[test]
    fn old_readings_are_never_said_as_now() {
        let vr = LiveFrames { frame_ms: 11.1, cpu_ms: 6.0, gpu_ms: 9.0, fps: 90.0, budget_ms: Some(11.1) };
        let points: VecDeque<LivePoint> = (0..60u64).map(|k| LivePoint { seq: k + 1, at_ms: 1_000_000 + k * 1000, n4n0_ms: Some(1.0), vrchat: Some(vr), ..Default::default() }).collect();
        let newest = 1_000_000 + 59 * 1000;
        let fresh = live_facts(&points, newest + 800, 1000);
        assert_eq!((fresh.every_ms, fresh.vr, fresh.ours, fresh.headset_ms), (1000, true, true, Some(11.1)));
        assert!(fresh.fresh.is_some());
        // Reopened two minutes later: the same points, two minutes old.
        let stale = live_facts(&points, newest + 120_000, 1000);
        assert_eq!(stale, LiveFacts { every_ms: 1000, ..Default::default() });
        // A cadence of 15 s (a Mac beside a game): a point 20 s old is still the newest reading, and fresh.
        let slow: VecDeque<LivePoint> = (0..5u64).map(|k| LivePoint { seq: k + 1, at_ms: 1_000_000 + k * 15_000, n4n0_ms: Some(2.0), ..Default::default() }).collect();
        let facts = live_facts(&slow, 1_000_000 + 4 * 15_000 + 20_000, 15_000);
        assert_eq!((facts.every_ms, facts.ours, facts.vr), (15_000, true, false));
    }

    /// Re-check of batch 1208 (L4/L6): a Mac goes from a point a second to one every 15 s when VRChat starts. The newest point
    /// stays fresh by the service's cadence now, and the line goes on, from the first slow point on.
    #[test]
    fn a_new_cadence_neither_blanks_nor_breaks() {
        let mut points: VecDeque<LivePoint> = (0..60u64).map(|k| LivePoint { seq: k + 1, at_ms: 1_000_000 + k * 1000, n4n0_ms: Some(1.0), every_ms: 1000, ..Default::default() }).collect();
        let last = points.back().unwrap().at_ms;
        for k in 1..=2u64 {
            points.push_back(LivePoint { seq: 60 + k, at_ms: last + k * 15_000, n4n0_ms: Some(1.0), every_ms: 15_000, ..Default::default() });
        }
        let newest = points.back().unwrap().at_ms;
        let facts = live_facts(&points, newest + 14_000, 15_000);
        assert_eq!((facts.every_ms, facts.ours), (15_000, true), "fresh at once, not after ten slow points");
        assert!(live_joins(&points, false).iter().skip(1).all(|j| *j), "no break where the cadence changed");
        // Back to a second: the last slow point is still fresh until the next comes.
        assert!(live_facts(&points, newest + 14_000, 1000).fresh.is_some());
        assert!(live_facts(&points, newest + 40_000, 1000).fresh.is_none());
    }

    /// Re-check of batch 1208: on the owner's computer (UHD 770 and RTX 4080), the Graphics view open before VRChat runs shows
    /// the window's card, never called VRChat's; when VRChat starts on the other, its line does not run on from the first.
    #[test]
    fn a_change_of_card_breaks_the_graphics_lines() {
        use crate::perf::live::card_key;
        let (intel, nvidia) = (card_key("luid_0x00000000_0x0000AAAA_phys_0"), card_key("luid_0x00000000_0x0000BBBB_phys_0"));
        assert_ne!(intel, nvidia);
        let points: VecDeque<LivePoint> = (0..6u64)
            .map(|k| LivePoint { seq: k + 1, at_ms: 1_000_000 + k * 1000, gpu: [Some(10.0), None, Some(20.0)], card: if k < 3 { intel } else { nvidia }, card_of_vrchat: k >= 3, every_ms: 1000, ..Default::default() })
            .collect();
        let joins = live_joins(&points, true);
        assert_eq!(joins, vec![false, true, true, false, true, true]);
        assert_eq!(super::super::live_chart::runs(&joins, &points.iter().map(|p| p.gpu[0]).collect::<Vec<_>>()), vec![0..3, 3..6]);
        // The other views measure no card: one line.
        assert!(live_joins(&points, false).iter().skip(1).all(|j| *j));
    }

    #[test]
    fn memory_and_window_frame_time_and_switches_are_reported() {
        let mut points: VecDeque<LivePoint> = VecDeque::new();
        points.push_back(LivePoint {
            seq: 1,
            at_ms: 1_000_000,
            mem_mb: [Some(420.0), Some(6144.0), Some(18432.0)],
            n4n0_ms: Some(3.1),
            n4n0_window: true,
            every_ms: 1000,
            ..Default::default()
        });
        let facts = live_facts(&points, 1_000_500, 1000);
        assert!(facts.ours && facts.window && !facts.vr);
        let snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert!(!crate::footprint_view::translation_switch(&snap).is_empty());
        assert!(!crate::footprint_view::speech_switch(&snap).is_empty());
    }
}

#[test]
fn test_messages_are_offered_only_where_there_is_a_panel() {
    let mut n4n0 = N4n0Status::default();
    assert!(!has_panel(&n4n0), "no N4N0");
    n4n0.prop_sync = Some(8);
    assert!(has_panel(&n4n0), "an N4N0 as every avatar had it");
    n4n0.without_drone = true;
    assert!(!has_panel(&n4n0), "its N4N0 has no drone");
}
