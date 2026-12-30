//! The panels in desktop mode (`orbiters-desktop --orbit-desktop --service <port> <token>`): a process of its own, started by the service while VRChat
//! runs without SteamVR. Each panel is a borderless topmost layered window over VRChat's, that never takes the focus. Where a picture's alpha is 0 clicks pass
//! to the game, so only the panels are in its way. All of it goes as soon as VRChat is not in front.

mod capture;
mod hand;
mod hand_dxbc;
pub mod hand_record;
mod input;
mod pace;
mod widgets;
mod window;

#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;

pub(in crate::overlay::orbit) use capture::{client_in_frame, source_box, Gpu};
pub(in crate::overlay::orbit) use input::pump;
pub use input::{pointer, scroll};
pub(in crate::overlay::orbit) use widgets::feedback;
pub(crate) use widgets::{camera_keep_off, paint_corner, Corner, WidgetCtx};
pub(crate) use window::{cursor, intersect_dib_rect, stack, take_presses, PanelWindow};
pub(in crate::overlay::orbit) use window::{exclude_overlays_now, lay_hwnd, placed_at, record_mouse, record_wheel, DesktopGpuSheet};

use capture::{Answer, Ask, Capture, Looker};
use input::{alt_held, button_down, card_window_at, client_origin, client_size, cursor_at, front_is, front_said, full_screen_exclusive, seen_at, switch_key_held, Keys};
use widgets::{report_picture_with_extra, EarMark, MismatchNoted, Pill, VideoBadge};
use window::{drain_clicks, mouse_has_events, on_screen, pressed_at, Windows, EXCLUDE_OVERLAYS, MOUSE, WHEEL};

#[cfg(test)]
use capture::Capture as _;
#[cfg(test)]
use input::kept_from_game;
#[cfg(test)]
use widgets::{composed, composed_with_extra, lay_over, report_picture};
#[cfg(test)]
use window::{catches_mouse, place_in_order};
#[cfg(test)]
use super::zones::Placed;
#[cfg(test)]
use super::Panel;
#[cfg(test)]
use windows::core::Interface;
#[cfg(test)]
use windows::Graphics::Capture::Direct3D11CaptureFramePool;
#[cfg(test)]
use windows::Graphics::DirectX::DirectXPixelFormat;
#[cfg(test)]
use windows::Win32::Foundation::{COLORREF, LRESULT, POINT, RECT, SIZE, WPARAM};
#[cfg(test)]
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
#[cfg(test)]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(test)]
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, RegisterClassW, SetWindowPos, ShowWindow,
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::desk_shared::{hit, Clicks, Hints, Presence, SCROLL_TO_PICK};
use super::detect::{self, MenuKey, Seen, Watcher};
use super::zones::{self, Around, Zone};
use super::Panels;
use crate::backend::Ctl;
use crate::ipc::{Client, Endpoint, Role};
use crate::state::{OrbitStatus, Snapshot};
use anyhow::Context as _;
use egui::{pos2, vec2, Pos2, Vec2};
use orbiters_i18n::mark;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsIconic, IsWindow};

/// A turn of the loop with nothing showing while VRChat has the keyboard (Esc/R caught via GetAsyncKeyState LSB + raw edge).
const REST: Duration = Duration::from_millis(50);
/// A turn of the loop while VRChat is minimized or behind another window and nothing is showing.
const DEEP_REST: Duration = Duration::from_millis(150);
/// How long desktop panels stay closed before idle caches, hidden HWNDs/DIBs, GPU sheet textures, and widget atlases are evicted.
use super::desk_shared::IDLE_EVICT;
/// With something showing: the pointer follows at about 120 a second, each panel at most once a frame.
pub(in crate::overlay::orbit) const TURN: Duration = Duration::from_millis(8);
/// A key that brought no menu is said in the log at most this often: R is a letter too, and VRChat's chat box takes it.
const MISSED_EVERY: Duration = Duration::from_secs(30);
/// VRChat's main window's class.
const UNITY_CLASS: &str = "UnityWndClass";

/// Initializes per-monitor DPI awareness and WinRT MTA for the desktop overlay process or benchmark.
pub(in crate::overlay::orbit) fn init_dpi_and_winrt() {
    // SAFETY: at the start of the process, before any window.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

/// Constructs the production desktop-overlay `Panels` instance (shared with `--orbit-scroll-bench`).
pub(in crate::overlay::orbit) fn desktop_panels(backend: Ctl) -> Panels {
    Panels::new(backend, 1.0, true).in_windows()
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let endpoint = Endpoint::from_args(args).context("--orbit-desktop needs --service <port> <token>")?;
    init_dpi_and_winrt();
    // The overlay's budget for pictures, as beside SteamVR (overlay::run): the window's larger one kept up to 48 MB of worlds' pictures here (batch 1213).
    if !crate::overlay::ram_before() {
        crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD);
    }
    let client = Client::connect(&endpoint, Role::Orbit)?;
    let backend: Ctl = Arc::new(crate::backend::Remote(client.clone()));
    crate::member::through(backend.clone());
    crate::usage::forward(backend.clone());
    let mut game = Game::default();
    let mut pace = pace::Pace::default();
    let mut windows = Windows::default();
    let mut panels = desktop_panels(backend.clone());
    let mut watcher = Watcher::default();
    // Which capture of VRChat's window is asked for, and up to which of its log's room changes the menus were followed.
    let mut capture_number = 0_u32;
    let mut rooms_followed: Option<u64> = None;
    // Said in the log: where each menu was found (the Quick Menu, the wheel), and when a key last brought none.
    let mut found_said = [None::<super::find_menu::Place>; 2];
    let mut missed_said: Option<Instant> = None;
    // The capture and its looks, off this thread: nothing here waits for the GPU.
    let looker = Looker::start();
    let mut camera_log = CameraLog::default();
    // Asked once a second at most while VRChat is foreground: it is the shell's.
    let mut exclusive_said = (false, None::<Instant>);
    let mut keys = Keys::default();
    let mut hints = Hints::default();
    let mut widget_ctx = WidgetCtx::default();
    let mut pill = Pill::default();
    let mut video_badge = VideoBadge::default();
    let mut ear_mark = EarMark::default();
    let mut pointer = pointer::Pointer::default();
    let mut scroller = scroll::Scroller::default();
    let mut said: Option<OrbitStatus> = None;
    let mut last_turn = Instant::now();
    let mut camera = detect::CameraWatch::default();
    let mut was_menu = false;
    let mut was_watching = false;
    let mut wheel_coming_seen = false;
    let mut panel_seen_ns: Option<u64> = None;
    let mut frames_seen = FrameRate::default();
    let mut clicks = Clicks::start();
    let mut hand_screen = hand::Surface::default();
    let mut corner = Corner::default();
    let mut noted = MismatchNoted::default();
    let mut swapped: Option<(Seen, Around)> = None;
    let mut refocus = super::desk_shared::Refocus::default();
    let mut alt_pointer = super::desk_shared::AltPointer::default();
    let mut alt_front_said = false;
    let mut camera_said_off: Option<Option<bool>> = None;
    let mut meter = crate::perf::TurnMeter::new("orbit-desktop", Instant::now());
    let mut translations = super::desk_translate::Host::default();
    let mut notice = super::desk_notice::Card::<crate::controller::explorer::WorldNotice>::default();
    let mut gun_card = super::desk_notice::Card::<crate::controller::avatar_gun::Card>::default();
    let mut capture_card = super::desk_notice::Card::<crate::overlay::offer_card::OfferCard>::default();
    let mut group_photo_card = super::desk_notice::Card::<crate::parts::social_notice::GroupPhotoCard>::default();
    let mut want_to_play_card = super::desk_notice::Card::<crate::parts::social_notice::WantToPlayCard>::default();
    let mut link_card = super::desk_notice::Card::<crate::vrchat_link_ui::LinkCard>::default();
    let mut stop_card = super::desk_notice::Card::<super::desk_stop::StopChip>::default();
    let mut stop_session = 0_u64;
    let mut stop_was = false;
    let mut capture_up: Option<u64> = None;
    let mut settling = crate::backend::Settling::default();
    let mut pacer = super::pacing::ScrollPacer::new(super::pacing::monitor_refresh_hz(None));
    let mut hz_checked: Option<(HWND, Instant)> = None;
    let timer = super::pacing::HighResTimer::new();
    let mut last_cursor = cursor_at();
    let mut idle_since: Option<Instant> = None;
    let mut idle_evicted = false;
    let watch = crate::overlay::stall::watch_panels();
    loop {
        watch.turn();
        let turn = Instant::now();
        let dt = turn.duration_since(last_turn).as_secs_f32();
        last_turn = turn;
        pump();
        let snap = backend.view();
        super::ground::follow_settings(&snap.settings);
        backend.shown(settling.turn(snap.n4n0.account_epoch, turn), orbiters_n4n0::Surface::Overlay);
        if client.should_close() || !super::wanted_on_desktop(&snap) {
            // Nothing here needs putting back: taking it down one by one (a capture's thread waited for, the hooks', the graphics card)
            // kept the process there until it was ended from outside, 3 s at every Quit and update (59530, 59600).
            #[cfg(not(test))]
            crate::ipc::leave_now();
            #[cfg(test)]
            return Ok(());
        }
        let mismatch_on = crate::mismatch::switches(&snap.settings).buttons;
        crate::mismatch::set_on(mismatch_on);
        let corner_on = crate::mismatch::shown(mismatch_on, snap.vrchat.pid);
        super::desk_dev_press::step(|down, window| MOUSE.with(|m| m.borrow_mut().push((down, window))), card_window_at);
        // Fast path: skip all 9 MOUSE partition drains when no mouse edges arrived this turn.
        let (corner_clicks, notice_clicks, gun_clicks, capture_clicks, group_photo_clicks, want_to_play_clicks, link_clicks, stop_clicks, badge_clicks) =
            if mouse_has_events() {
                (
                    drain_clicks(|h| corner.owns(HWND(h as *mut _))),
                    drain_clicks(|h| notice.owns(h)),
                    drain_clicks(|h| gun_card.owns(h)),
                    drain_clicks(|h| capture_card.owns(h)),
                    drain_clicks(|h| group_photo_card.owns(h)),
                    drain_clicks(|h| want_to_play_card.owns(h)),
                    drain_clicks(|h| link_card.owns(h)),
                    drain_clicks(|h| stop_card.owns(h)),
                    drain_clicks(|h| video_badge.owns(h)),
                )
            } else {
                Default::default()
            };
        if badge_clicks.into_iter().any(|down| down) {
            if let Some((session, _, _)) = video_badge.displayed {
                clicks.play();
                match video_badge.pressed(pressed_at()) {
                    Some(super::desk_shared::BadgePress::Stop) => backend.video_indicator(session, 0),
                    Some(super::desk_shared::BadgePress::Mic(mic)) => backend.patch_settings(mic.press()),
                    None => {}
                }
            }
        }
        let recording = matches!(snap.video_rec.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording);
        let exclude_capture = snap.video_rec.window_mode && recording;
        EXCLUDE_OVERLAYS.with(|c| c.set(exclude_capture));
        let found = game.find(&snap);
        if let Some(second) = pace.turn(found.filter(|h| snap.senses.frames && on_screen(*h))) {
            backend.pace(second);
        }
        let front = found.is_some_and(front_is);
        // Exclusive full screen shows no other window: only query shell state while VRChat is actually in front.
        if front && exclusive_said.1.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(1)) {
            let now_exclusive = full_screen_exclusive();
            if now_exclusive != exclusive_said.0 {
                super::super::vr_log::line(&format!("desk: exclusive full screen {now_exclusive}")); // i18n: not shown (a log's line)
            }
            exclusive_said = (now_exclusive, Some(Instant::now()));
        }
        let exclusive = exclusive_said.0 && front;
        let status = OrbitStatus {
            note: exclusive.then(|| mark("VRChat is in exclusive full screen, which no other window can be above. Use a window or borderless full screen.").to_string()),
            needs: None,
            pointing: None,
            steamvr_overrides: None,
            camera_note: None,
            camera_provisional: false,
            camera_panel_seen_ns: panel_seen_ns,
            camera_scale_measured: false,
            camera_marks: false,
        };
        if said.as_ref() != Some(&status) {
            backend.orbit_status(status.clone());
            said = Some(status);
        }
        let presence = found.map_or(Presence::of(false, false, exclusive, false), |h| Presence::of(true, on_screen(h), exclusive, front));
        let shown_on = found.filter(|_| presence.show);
        let keyboard = presence.keyboard;
        crate::mismatch::note_change(
            "window: VRChat on screen, its size, its keyboard", // i18n: not shown (a menu mismatch report's line)
            &mut noted.front,
            shown_on.map(|w| {
                let s = client_size(w);
                (s.x as i32, s.y as i32, keyboard)
            }),
        );
        // Ours one above the other, in their order.
        macro_rules! raise_all {
            () => {{
                translations.raise();
                windows.raise_all();
                pill.raise();
                notice.raise();
                gun_card.raise();
                capture_card.raise();
                group_photo_card.raise();
                want_to_play_card.raise();
                link_card.raise();
                stop_card.raise();
                video_badge.raise();
                ear_mark.raise();
                pointer.raise();
                corner.raise();
            }};
        }
        if let Some(game) = shown_on {
            let layer = (!keyboard).then_some(game);
            let changed = stack::set(layer);
            if changed
                || layer.is_some_and(|g| {
                    !stack::holds(
                        g,
                        &hand_screen.window().map(|w| w.hwnd()).into_iter().chain(shown_windows(
                            &windows,
                            &pointer,
                            &corner,
                            &pill,
                            &translations,
                            &[
                                notice.window.as_ref(),
                                gun_card.window.as_ref(),
                                capture_card.window.as_ref(),
                                group_photo_card.window.as_ref(),
                                want_to_play_card.window.as_ref(),
                                link_card.window.as_ref(),
                                stop_card.window.as_ref(),
                                video_badge.window.as_ref(),
                                ear_mark.window.as_ref(),
                            ],
                        )).collect::<Vec<_>>(),
                    )
                })
            {
                // The video on the avatar's screen is part of the game's picture: under everything of ours.
                if let Some(video) = hand_screen.window() {
                    video.raise();
                }
                raise_all!();
            }
        }
        if snap.video_rec.desktop_badge && recording && !exclusive && snap.vrchat.running && snap.vrchat.pid.is_some() {
            video_badge.show(&snap, shown_on.map(|w| (client_origin(w), client_size(w))), &mut widget_ctx);
        } else {
            video_badge.hide();
        }
        ear_mark.show(!exclusive && crate::senses_view::listens(&snap), shown_on.map(|w| (client_origin(w), client_size(w))), turn, &mut widget_ctx);
        set_all_overlays_excluded(
            exclude_capture,
            &windows,
            &pointer,
            &corner,
            &pill,
            &video_badge,
            &translations,
            &[
                notice.window.as_ref(),
                gun_card.window.as_ref(),
                capture_card.window.as_ref(),
                group_photo_card.window.as_ref(),
                want_to_play_card.window.as_ref(),
                link_card.window.as_ref(),
                stop_card.window.as_ref(),
                ear_mark.window.as_ref(),
            ],
        );
        panels.video_badge_visibility(&snap, video_badge.presented_for(&snap));
        if let Some(video) = hand_screen.window() {
            video.set_exclude_from_capture(exclude_capture);
        }
        let Some(window) = shown_on else {
            hand_screen.stop();
            translations.update(&snap, &backend, None, true, None, Default::default());
            was_watching = false;
            panels.video_visibility(&snap, false, false);
            corner.show(false, pos2(0.0, 0.0), vec2(0.0, 0.0), &[], turn, &mut widget_ctx);
            notice.hide();
            gun_card.hide();
            capture_card.hide();
            group_photo_card.hide();
            want_to_play_card.hide();
            link_card.hide();
            stop_card.hide();
            panels.let_go(turn);
            pill.show(None, pos2(0.0, 0.0), vec2(0.0, 0.0), &mut widget_ctx);
            camera.reset();
            panel_seen_ns = None;
            looker.ask(None);
            let _ = looker.answers();
            camera_log.turn(turn.elapsed(), false, None, camera.take_went(), snap.camera_open_said, vec2(0.0, 0.0), false);
            if watcher.wants_frames() || !panels.is_empty() {
                watcher.reset();
                let _ = watcher.take_went();
                if let Some(menu) = panels.open_menu() {
                    let there = found.is_some();
                    crate::mismatch::menu_event(&format!("desktop: ours round VRChat's {menu:?} went: its window cannot be drawn over (window there {there}, exclusive full screen {exclusive}, in front {front})")); // i18n: not shown (the log)
                }
                pointer.stop();
                panels.set_open(None, Vec::new(), &snap);
                windows.hide_all();
            }
            panels.serve_menu(&snap);
            keys.reset();
            refocus = Default::default();
            alt_pointer = Default::default();
            pacer.reset();
            let since = *idle_since.get_or_insert(turn);
            if !idle_evicted && turn.duration_since(since) >= IDLE_EVICT {
                evict_desktop_idle(
                    &mut panels,
                    &mut windows,
                    &mut pointer,
                    &mut corner,
                    &mut pill,
                    &mut video_badge,
                    &mut ear_mark,
                    &mut widget_ctx,
                    &mut notice,
                    &mut gun_card,
                    &mut capture_card,
                    &mut group_photo_card,
                    &mut want_to_play_card,
                    &mut link_card,
                    &mut stop_card,
                );
                idle_evicted = true;
            }
            beat(&mut meter, &backend, turn);
            std::thread::sleep(if video_badge.showing() { REST } else { DEEP_REST });
            continue;
        };
        let orbit_look = crate::appearance::orbit(&snap.settings);
        super::panels::set_style(&orbit_look);
        let camera_wanted = camera_tools_here(&snap);
        if !camera_wanted {
            camera.reset();
        }
        crate::mismatch::note_change("input: Left Alt held", &mut noted.alt, alt_held()); // i18n: not shown (a menu mismatch report's line)
        crate::mismatch::note_change("vrchat: camera open (OSC)", &mut noted.camera, snap.camera_open_said); // i18n: not shown (a menu mismatch report's line)
        let size = client_size(window);
        camera.follow_size(size);
        let mut key_pressed = false;
        let menu_keys = keyboard && !panels.typing();
        // Nothing of ours round VRChat's menus, and nothing that depends on them: its keys and its window are not read for them.
        let follows_menus = crate::panels_wanted::follows_menus(&snap.settings, camera_wanted, snap.camera_open_said);
        if !follows_menus && watcher.seen() != Seen::Resting {
            watcher.reset();
            let _ = watcher.take_went();
        }
        if let Some(key) = if menu_keys { keys.pressed() } else { keys.reset(); None } {
            key_pressed = true;
            crate::mismatch::note("input: key", || format!("{key:?}")); // i18n: not shown (a menu mismatch report's line)
            if follows_menus {
                watcher.pressed(key, turn);
            }
            if key == MenuKey::Esc {
                camera.esc(turn);
            }
        }
        let camera_frames = camera_wanted && camera.wants_frames(snap.camera_open_said, turn);
        let hand = snap.n4n0.hand.as_ref().zip(crate::hand_player::desktop_game(&snap))
            .filter(|(h, _)| h.mine && snap.n4n0.player_open && crate::hand_player::resolve::is_video_id(&h.video))
            .and_then(|(h, pid)| Some(hand_screen.follow(window, size, pid, &h.video, h.window_session?, h.tag)));
        if hand.is_none() {
            hand_screen.stop();
        }
        for answer in looker.answers() {
            hand_screen.observe(answer.at, answer.hand);
            if answer.menu.is_none() && answer.camera.is_none() {
                continue;
            }
            frames_seen.count(answer.at);
            camera_log.look(&answer);
            if let Some(look) = answer.menu {
                let detect::MenuSight { menu: found, coming, .. } = look;
                crate::mismatch::note_change("look: VRChat's window shows (menu, the wheel's rim coming)", &mut noted.look, (found, coming)); // i18n: not shown (a menu mismatch report's line)
                wheel_coming_seen = coming;
                watcher.looked(look, answer.at);
            }
            if let Some(look) = answer.camera.filter(|_| camera_wanted) {
                camera.look(look, answer.at);
            }
        }
        // (a log read before this started, or of another VRChat, is no news)
        let moves = &snap.vrchat.world.moves;
        if rooms_followed.is_some_and(|n| n <= moves.count && moves.after(n).any(|m| m.room)) && matches!(watcher.seen(), Seen::Open(_)) {
            watcher.left_world(turn);
        }
        rooms_followed = Some(moves.count);
        if watcher.starved(turn) {
            capture_number = capture_number.wrapping_add(1);
        }
        let asked = (watcher.wants_frames() || camera_frames || hand.is_some()).then(|| Ask {
            window: window.0 as isize,
            pid: snap.vrchat.pid.unwrap_or(0),
            client: size,
            menus: watcher.wants_frames(),
            menu_every: watcher.look_every(turn),
            looks: watcher.looks_at(turn),
            capture: capture_number,
            camera: camera_frames,
            shown: camera.shown(),
            open: snap.camera_open_said == Some(true),
            hand,
        });
        looker.ask(asked);
        let seen = watcher.tick(turn);
        if let Some((menu, why, open_for)) = watcher.take_went() {
            crate::mismatch::menu_event(&format!("desktop: VRChat's {menu:?} taken as closed after {} ms: {why} (VRChat in front {keyboard}, window {} x {})", open_for.as_millis(), size.x, size.y)); // i18n: not shown (the log)
        }
        if let Some(missed) = watcher.take_missed().filter(|_| missed_said.is_none_or(|at: Instant| turn.duration_since(at) >= MISSED_EVERY)) {
            missed_said = Some(turn);
            crate::mismatch::menu_event(&format!("desktop: {:?} was pressed and no menu of VRChat's was recognised: {missed}. Window {} x {}, VRChat's {}", missed.key, size.x, size.y, super::vr::menus_on_screen_settings())); // i18n: not shown (the log)
        }
        // Where VRChat's menus are, as they were last found: ours lie round there.
        let menus_at = [Around::QuickMenu, Around::Wheel].map(|menu| watcher.place_of(menu));
        if let Seen::Open(menu @ (Around::QuickMenu | Around::Wheel)) = seen {
            let (i, place) = (usize::from(menu == Around::Wheel), watcher.place_of(menu));
            if found_said[i].is_none_or(|said| !said.same(&place)) {
                found_said[i] = Some(place);
                crate::mismatch::menu_event(&format!("desktop: VRChat's {menu:?} found {place}. Window {} x {}, VRChat's {}", size.x, size.y, super::vr::menus_on_screen_settings())); // i18n: not shown (the log)
            }
        }
        let [quick_menu_at, wheel_at] = menus_at.map(|place| place.frame(size));
        if noted.seen != Some(seen) {
            crate::mismatch::note("decide: seen", || format!("{:?} -> {seen:?} ({})", noted.seen, watcher.why())); // i18n: not shown (a menu mismatch report's line)
            noted.seen = Some(seen);
        }
        let menu = match seen {
            Seen::Open(Around::Wheel) if snap.settings.orbit.around_wheel() => Some(Around::Wheel),
            Seen::Open(Around::QuickMenu) if snap.settings.orbit.around_quick_menu() => Some(Around::QuickMenu),
            _ => None,
        };
        let menu = match swapped {
            Some((at, other)) if at == seen => Some(other),
            _ => {
                swapped = None;
                menu
            }
        };
        let was = refocus;
        let (menu, look_again) = refocus.turn(keyboard, key_pressed, seen, menu, turn);
        if look_again {
            watcher.refocused(turn);
        }
        if was != refocus {
            super::super::vr_log::line(&format!("desk: keyboard {keyboard}, ours {was:?} -> {refocus:?}")); // i18n: not shown (a log's line)
        }
        if camera_said_off.is_some_and(|said| said != snap.camera_open_said) {
            camera_said_off = None;
        }
        let menu_up = matches!(seen, Seen::Open(_));
        if was_menu && !menu_up {
            camera.menu_went(turn);
        }
        let watching = watcher.wants_frames();
        let menu_settled = was_watching && !watching;
        was_watching = watching;
        was_menu = menu_up;
        if !watching {
            wheel_coming_seen = false;
        }
        let panel = if camera_wanted { camera.tick(snap.camera_open_said, turn) } else { None };
        panel_seen_ns = match panel {
            Some(_) if panel_seen_ns.is_none_or(|at| orbiters_core::clock::now_ns().saturating_sub(at) >= 500_000_000) => Some(orbiters_core::clock::now_ns()),
            Some(_) => panel_seen_ns,
            None => None,
        };
        let mut open = menu.or(panel.filter(|_| !menu_up && camera_said_off.is_none()).map(|_| Around::Camera));
        crate::mismatch::note_change("decide: ours follow", &mut noted.open, open); // i18n: not shown (a menu mismatch report's line)
        let origin = client_origin(window);
        let keep_off = match (open, panel) {
            (Some(Around::Camera), Some(panel)) => camera_keep_off(panel, size, |z| panels.all().any(|p| p.zone == z && p.shown)),
            _ => Vec::new(),
        };
        corner.folded = crate::mismatch::folded(&snap.settings);
        corner.show(corner_on, origin, size, &keep_off, turn, &mut widget_ctx);
        // What the person sees now, small, for a report they make: VRChat's window with ours over it.
        macro_rules! as_shown {
            () => {{
                let ours: Vec<&PanelWindow> = windows
                    .list
                    .values()
                    .chain(corner.window.as_ref())
                    .chain(pill.window.as_ref())
                    .chain(notice.window.as_ref())
                    .chain(gun_card.window.as_ref())
                    .chain(capture_card.window.as_ref())
                    .chain(group_photo_card.window.as_ref())
                    .chain(want_to_play_card.window.as_ref())
                    .chain(link_card.window.as_ref())
                    .chain(stop_card.window.as_ref())
                    .chain(pointer.window())
                    .chain(translations.windows())
                    .collect();
                let extra = windows.gpu_sheet.as_mut().and_then(DesktopGpuSheet::readback_bgra);
                report_picture_with_extra(window, origin, size, &ours, extra.as_ref())
            }};
        }
        let mut asked = corner.keyed().filter(|_| corner_on && keyboard && !panels.typing());
        let mut close = false;
        for down in corner_clicks {
            if down && asked.is_none() && !close {
                let at = cursor_at();
                if corner.fold_clicked(at) {
                    corner.folded = !corner.folded;
                    backend.patch_settings(crate::mismatch::fold(corner.folded));
                    corner.show(corner_on, origin, size, &keep_off, turn, &mut widget_ctx);
                    clicks.play();
                    continue;
                }
                close = corner.close_clicked(at);
                if !close {
                    asked = corner.clicked(at);
                }
            }
        }
        if close {
            crate::mismatch::close(snap.vrchat.pid);
            corner.show(false, origin, size, &keep_off, turn, &mut widget_ctx);
            clicks.play();
            super::super::vr_log::line("desk mismatch: closed by its X for this VRChat session"); // i18n: not shown (a log's line)
        }
        if let Some(kind) = asked.filter(|_| corner_on && !close) {
            corner.pressed(kind, turn);
            corner.show(true, origin, size, &keep_off, turn, &mut widget_ctx);
            clicks.play();
            let state = vec![
                ("seen".to_owned(), format!("{seen:?}")),
                ("watcher".to_owned(), watcher.why()),
                ("ours follow".to_owned(), format!("{open:?}")), // i18n: not shown (a menu mismatch report's line)
                ("layout shown (ours)".to_owned(), format!("{open:?}, {:?}{}", snap.settings.orbit.layout, if swapped.is_some() { ", swapped by the person" } else { "" })), // i18n: not shown (a menu mismatch report's line)
                ("ours".to_owned(), panels.doing()),
                ("VRChat's camera panel seen".to_owned(), format!("{:?}", panel.is_some())), // i18n: not shown (a menu mismatch report's line)
                ("window client size".to_owned(), format!("{} x {}", size.x, size.y)), // i18n: not shown (a menu mismatch report's line)
                ("Left Alt held".to_owned(), alt_held().to_string()), // i18n: not shown (a menu mismatch report's line)
            ];
            let picture = if crate::mismatch::switches(&snap.settings).picture {
                as_shown!()
            } else {
                None
            };
            crate::mismatch::press(kind, crate::mismatch::Context { surface: "desktop".into(), state, ..Default::default() }, &snap.settings, snap.vrchat.world.log_file.clone(), picture);
            open = feedback(kind, open, seen, snap.camera_open_said, &mut watcher, &mut swapped, &mut camera_said_off);
            pointer.stop();
            super::super::vr_log::line(&format!("desk mismatch: {kind:?} pressed, ours now follow {open:?}")); // i18n: not shown (a log's line)
        }
        let camera_shown = panel.filter(|_| open == Some(Around::Camera));
        let places = match (open, panel) {
            (Some(Around::Camera), Some(panel)) => zones::camera_on_screen(panel, size),
            (Some(menu), _) => zones::layout_at(menu, size, snap.settings.orbit.layout == orbiters_core::settings::OrbitLayout::Strip, if menu == Around::Wheel { wheel_at } else { quick_menu_at }),
            (None, _) => Vec::new(),
        };
        (panels.takeover_place, panels.back_place) = zones::sheet_places_at(size, quick_menu_at, snap.settings.orbit.page_size(true));
        panels.hint_place = zones::place_in(Zone::SheetHint, size, quick_menu_at);
        panels.set_peek_client(Some(size));
        panels.set_peek_menus([quick_menu_at, wheel_at]);
        if panels.open_menu() != open {
            crate::mismatch::menu_event(&format!("desktop menu {:?} -> {open:?} capture {seen:?} swapped {} {}", panels.open_menu(), swapped.is_some(), watcher.why())); // i18n: not shown (diagnostics)
        }
        panels.set_open(open, places, &snap);
        panels.serve_menu(&snap);
        panels.serve_assistant(&snap);
        panels.serve_avatar_gun(&snap);
        let covered = menu_up || snap.vrchat.world.main_menu.up() || ours_cover(!panels.is_empty(), camera_shown.is_some(), panels.sheet_open());
        let reads_window = super::desk_translate::reads_window(&snap.settings.translate);
        let walking_keys = keyboard
            && !panels.typing()
            && reads_window
            && [0x57_i32, 0x41, 0x53, 0x44, 0x26, 0x28, 0x25, 0x27]
                .into_iter()
                .any(|vk| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0);
        let walking_osc = snap.vrchat.motion.is_some_and(|m| m.speed > 0.1);
        let gate_input = super::desk_translate::MenuGate {
            vrchat_menu_open: watching || wheel_coming_seen || snap.vrchat.world.main_menu.up(),
            n4n0_menu_open: !panels.is_empty() || panels.typing() || pointer.active(),
            menu_settled,
            walking: walking_keys || walking_osc,
        };
        translations.update(
            &snap,
            &backend,
            Some(super::desk_translate::OnScreen { window, origin, client: size, pid: snap.vrchat.pid.unwrap_or(0) }),
            covered,
            camera_shown,
            gate_input,
        );
        clicks.countdown(snap.n4n0.photo_countdown);
        panels.follow_note(&snap);
        // Corner cards & stop chip: skip building `parts` and querying cursor/Alt when no card is candidate or currently showing.
        {
            if reads_window && !stop_was {
                stop_session += 1;
            }
            stop_was = reads_window;
            let now_ms = crate::controller::unix_ms();
            let gun = snap.avatar_gun.card.as_ref().filter(|c| c.up(now_ms));
            let capture = crate::overlay::offer_card::wanted(&snap, crate::overlay::offer_card::desk_asking(), capture_up, crate::overlay::offer_card::desk_sharing()).filter(|_| gun.is_none());
            if capture.is_none() {
                crate::overlay::offer_card::desk_ask(None);
            }
            capture_up = capture.as_ref().map(|c| c.offer.id);
            let group_photo = snap.social_notice.group_photo.as_ref().filter(|c| c.up(now_ms) && gun.is_none() && capture.is_none());
            let want_to_play = snap.social_notice.want_to_play.as_ref().filter(|c| c.up(now_ms) && gun.is_none() && capture.is_none() && group_photo.is_none());
            let link = crate::vrchat_link_ui::LinkCard::of(&snap.vrchat_link).filter(|_| gun.is_none() && capture.is_none() && group_photo.is_none() && want_to_play.is_none());
            let world_notice = snap.explorer.notice.as_ref().filter(|_| gun.is_none() && capture.is_none() && group_photo.is_none() && want_to_play.is_none() && link.is_none());
            let vrchat_menu = open.is_some() || menu_up || matches!(seen, Seen::Open(_)) || snap.vrchat.world.main_menu.up();
            let stop = super::desk_stop::shown(reads_window, vrchat_menu, !panels.is_empty() || pointer.active()).then_some(super::desk_stop::StopChip { session: stop_session });
            let any_card_active = gun.is_some()
                || capture.is_some()
                || group_photo.is_some()
                || want_to_play.is_some()
                || link.is_some()
                || world_notice.is_some()
                || stop.is_some()
                || gun_card.showing()
                || capture_card.showing()
                || group_photo_card.showing()
                || want_to_play_card.showing()
                || link_card.showing()
                || notice.showing()
                || stop_card.showing();
            if any_card_active {
                let mut parts: Vec<egui::Rect> = panels.all().filter(|p| p.shown).map(|p| p.placed.rect).collect();
                match seen {
                    Seen::Open(Around::QuickMenu) => parts.push(super::desk_notice::menu_rect(Around::QuickMenu, quick_menu_at)),
                    Seen::Open(Around::Wheel) => parts.push(super::desk_notice::menu_rect(Around::Wheel, wheel_at)),
                    _ => {}
                }
                parts.extend(corner.shown_at());
                let alt = keyboard && alt_held();
                let wheel_digits = open == Some(Around::Wheel) && !panels.sheet_open();
                let card_keys = keyboard && !wheel_digits && !panels.typing();
                let room = super::desk_notice::Room {
                    away: matches!(seen, Seen::Open(Around::Camera)) || panel.is_some(),
                    parts: &parts,
                    origin,
                    client: size,
                    hold: matches!(seen, Seen::Open(_)) || !panels.is_empty() || alt,
                    keys: card_keys,
                    alt,
                };
                let key = keys.card_digit(card_keys && alt);
                let pointed = pointer
                    .at()
                    .filter(|p| gun_card.covers(*p) || capture_card.covers(*p) || group_photo_card.covers(*p) || want_to_play_card.covers(*p) || link_card.covers(*p) || notice.covers(*p));
                let pointer_clicks = if pointed.is_some() { pointer.take_buttons() } else { Vec::new() };
                let cursor_now = cursor_at();
                let input = |own: Vec<bool>| match pointed {
                    Some(p) => super::desk_notice::Input { clicks: pointer_clicks.clone(), cursor: (p.x.round() as i32, p.y.round() as i32), key },
                    None => super::desk_notice::Input { clicks: own, cursor: cursor_now, key },
                };
                if gun_card.update(&backend, gun, &room, &input(gun_clicks), turn, &mut widget_ctx) {
                    clicks.play();
                }
                if capture_card.update(&backend, capture.as_ref(), &room, &input(capture_clicks), turn, &mut widget_ctx) {
                    clicks.play();
                }
                if let Some(c) = group_photo {
                    crate::social_notice_ui::prime_art(&c.group_icon, None, &backend, &snap);
                }
                if group_photo_card.update(&backend, group_photo, &room, &input(group_photo_clicks), turn, &mut widget_ctx) {
                    clicks.play();
                }
                if let Some(c) = want_to_play {
                    crate::social_notice_ui::prime_art(&c.from_icon, Some(&c.from_id), &backend, &snap);
                }
                if want_to_play_card.update(&backend, want_to_play, &room, &input(want_to_play_clicks), turn, &mut widget_ctx) {
                    clicks.play();
                }
                if let Some(c) = &link {
                    crate::social_notice_ui::prime_art(&c.image_url, Some(&c.offer_id), &backend, &snap);
                }
                if link_card.update(&backend, link.as_ref(), &room, &input(link_clicks), turn, &mut widget_ctx) {
                    clicks.play();
                }
                if notice.update(&backend, world_notice, &room, &input(notice_clicks), turn, &mut widget_ctx) {
                    clicks.play();
                }
                let cards_keyed = gun_card.showing() || capture_card.showing() || group_photo_card.showing() || want_to_play_card.showing() || link_card.showing() || notice.showing();
                let stop_room = super::desk_notice::Room { away: room.away, parts: room.parts, origin, client: size, hold: false, keys: room.keys && !cards_keyed, alt: room.alt };
                let stop_input = super::desk_notice::Input { clicks: stop_clicks, cursor: cursor_now, key: key.filter(|_| !cards_keyed) };
                if stop_card.update(&backend, stop.as_ref(), &stop_room, &stop_input, turn, &mut widget_ctx) {
                    clicks.play();
                }
            }
        }
        if panels.is_empty() {
            panels.video_visibility(&snap, false, false);
            pointer.stop();
            windows.hide_all();
            pacer.reset();
            let words = panels.away_words(&snap);
            // VRChat's own menus lie before the avatar's screen, and hide its marks: the video goes as they are asked for, not when the marks are gone.
            let clear = hand.is_some() && seen == Seen::Resting && !snap.vrchat.world.main_menu.up() && !snap.n4n0.screen_open && words.is_none();
            if !clear {
                hand_screen.cover();
            } else if hand_screen.show(turn, origin, size) {
                // It came up over ours: they go back above it.
                raise_all!();
            }
            let video_light = snap.settings.n4n0.player_room_light && snap.n4n0.player_light;
            if let Some(rgb) = hand_screen.colour(turn, video_light, snap.settings.n4n0.player_light_strength) {
                backend.n4n0(crate::ipc::N4n0Command::Player { order: orbiters_n4n0::hand::PlayerOrder::Light { rgb } });
            }
            pill.show(words, origin, size, &mut widget_ctx);
            let since = *idle_since.get_or_insert(turn);
            if !idle_evicted && turn.duration_since(since) >= IDLE_EVICT {
                evict_desktop_idle(
                    &mut panels,
                    &mut windows,
                    &mut pointer,
                    &mut corner,
                    &mut pill,
                    &mut video_badge,
                    &mut ear_mark,
                    &mut widget_ctx,
                    &mut notice,
                    &mut gun_card,
                    &mut capture_card,
                    &mut group_photo_card,
                    &mut want_to_play_card,
                    &mut link_card,
                    &mut stop_card,
                );
                idle_evicted = true;
            }
            beat(&mut meter, &backend, turn);
            camera_log.turn(turn.elapsed(), false, panel, camera.take_went(), snap.camera_open_said, size, camera_frames);
            if watcher.wants_frames() || hand.is_some() && hand_screen.window().is_none() {
                std::thread::sleep(TURN);
            } else if translations.needs_display_rate() || hand.is_some() {
                super::desk_mouse::wait_display_refresh();
            } else if camera_frames {
                std::thread::sleep(Duration::from_millis(16));
            } else if !keyboard {
                translations.wait_idle(DEEP_REST);
            } else {
                translations.wait_idle(REST);
            }
            continue;
        }
        hand_screen.cover();
        idle_since = None;
        idle_evicted = false;
        let cursor_accent = egui::Color32::from_rgb(orbit_look.accent[0], orbit_look.accent[1], orbit_look.accent[2]);
        // SAFETY: a plain query; a window gone answers 0, read as 96.
        cursor::follow(cursor_accent, unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(window) });
        if hz_checked.is_none_or(|(h, at)| h != window || at.elapsed() >= Duration::from_secs(2)) {
            let rate = crate::screen_rate::of_window(Some(window));
            pacer.set_refresh_hz(super::pacing::paced(rate));
            meter.screen(rate);
            hz_checked = Some((window, turn));
        }
        pill.show(None, origin, size, &mut widget_ctx);
        panels.follow(&snap, backend.library_version());
        panels.menu_turn(&snap);
        let cursor = cursor_at();
        let pointer_moved = cursor != last_cursor || pointer.active();
        last_cursor = cursor;
        let sheet_on_wheel = open == Some(Around::Wheel) && panels.sheet_open();
        let typing = panels.typing();
        let alt = alt_held() && !typing;
        let was_on = alt_pointer.holds();
        let wanted = alt_pointer.turn(super::desk_shared::AltTurn { alt, keyboard, wheel: open == Some(Around::Wheel), sheet_on_wheel, switching: switch_key_held() });
        if alt_pointer.holds() && !keyboard && !alt_front_said {
            alt_front_said = true;
            super::super::vr_log::line(&format!("desk: Alt pointer kept while {} is in front", front_said())); // i18n: not shown (a log's line)
        }
        if was_on && !alt_pointer.holds() {
            let why = if open != Some(Around::Wheel) { "the wheel went" } else if !alt { "Alt let go" } else { "a key that changes windows" }; // i18n: not shown (a log's line)
            super::super::vr_log::line(&format!("desk: Alt pointer ended: {why}, VRChat in front {keyboard}")); // i18n: not shown (a log's line)
            alt_front_said = false;
        }
        pointer::hold(alt_pointer.holds());
        pointer.follow(wanted, origin, size, wheel_at, window, sheet_on_wheel);
        scroller.follow(SCROLL_TO_PICK && keyboard && open == Some(Around::Wheel) && !pointer.active() && !panels.sheet_open());
        let scrolled = scroller.lit();
        let _ = scrolled;
        panels.set_pointing((pointer.active() || panels.picture_waiting()) && !panels.sheet_open(), !snap.settings.reduce_motion);
        panels.set_key_caps(keyboard && alt_held() && !typing);
        let at = pointer.at().unwrap_or(pos2(cursor.0 as f32, cursor.1 as f32));
        let on = match scrolled {
            Some(cell) => panels.cell_point(cell),
            None => (open != Some(Around::Wheel) || pointer.at().is_some()).then(|| hit(&panels, at - origin.to_vec2())).flatten(),
        };
        let on = on.filter(|_| keyboard || pointer.at().is_some() || seen_at(cursor, window));
        panels.hover(on);
        hints.follow(open, pointer.active());
        panels.set_hint(hints.now(open, pointer.active()));
        for (down, _) in MOUSE.with(|m| std::mem::take(&mut *m.borrow_mut())) {
            press(&mut panels, down, &snap, &mut windows, &clicks);
        }
        let wheel = WHEEL.swap(0, std::sync::atomic::Ordering::Relaxed);
        if wheel != 0 {
            panels.wheel(wheel as f32 / 120.0);
        }
        if let Some(cell) = keys.digit(keyboard && open == Some(Around::Wheel) && !panels.sheet_open() && !typing) {
            if panels.press_cell(cell, &snap).clicked {
                clicks.play();
            }
        }
        for down in pointer.take_buttons() {
            press(&mut panels, down, &snap, &mut windows, &clicks);
        }
        if let Some(cell) = scroller.take_click() {
            if panels.press_cell(cell, &snap).clicked {
                clicks.play();
            }
        }
        if !pointer.active() && !button_down() && panels.all().any(|p| p.pressed.is_some()) {
            panels.release();
        }
        panels.step_springs(dt);
        // The bug was pressed: what showed at the press, before its page comes up ([`crate::problem_report`]).
        if crate::problem_report::board().wanted() {
            crate::problem_report::board().taken(as_shown!());
        }
        let painted = windows.painted;
        let (came_up, sheet_presented) = windows.show(&mut panels, &snap, origin, open);
        if came_up {
            pointer.raise();
            corner.raise();
        }
        if let Some(paint_dur) = sheet_presented {
            meter.presented(Instant::now(), paint_dur);
        }
        panels.video_visibility(&snap, false, keyboard && windows.list.get(&Zone::CameraVideo).is_some_and(|w| w.alpha > 0 && w.presented()));
        beat(&mut meter, &backend, turn);
        camera_log.turn(turn.elapsed(), windows.painted != painted, panel, camera.take_went(), snap.camera_open_said, size, camera_frames);
        let pace = pacer.step(panels.animating() || sheet_presented.is_some(), pointer_moved, Instant::now());
        match menu_up_wait(pace, translations.needs_display_rate(), turn.elapsed()) {
            MenuUpWait::Timed(wait, high_res) => timer.sleep(wait, high_res),
            MenuUpWait::DisplayRefresh => super::desk_mouse::wait_display_refresh(),
        }
    }
}

/// Releases hidden desktop panel caches, layered HWNDs/HBITMAPs, GPU sheet texture banks,
/// and idle widget contexts/atlases after desktop menus stay closed for [`IDLE_EVICT`].
#[allow(clippy::too_many_arguments)]
fn evict_desktop_idle(
    panels: &mut Panels,
    windows: &mut Windows,
    pointer: &mut pointer::Pointer,
    corner: &mut Corner,
    pill: &mut Pill,
    video_badge: &mut VideoBadge,
    ear_mark: &mut EarMark,
    widget_ctx: &mut WidgetCtx,
    notice: &mut super::desk_notice::Card<crate::controller::explorer::WorldNotice>,
    gun_card: &mut super::desk_notice::Card<crate::controller::avatar_gun::Card>,
    capture_card: &mut super::desk_notice::Card<crate::overlay::offer_card::OfferCard>,
    group_photo_card: &mut super::desk_notice::Card<crate::parts::social_notice::GroupPhotoCard>,
    want_to_play_card: &mut super::desk_notice::Card<crate::parts::social_notice::WantToPlayCard>,
    link_card: &mut super::desk_notice::Card<crate::vrchat_link_ui::LinkCard>,
    stop_card: &mut super::desk_notice::Card<super::desk_stop::StopChip>,
) {
    panels.evict_idle_caches(false);
    panels.stage.canvas.mark_gpu_behind();
    windows.evict_idle();
    pointer.evict();
    corner.evict();
    pill.evict();
    video_badge.evict();
    ear_mark.evict();
    notice.evict();
    gun_card.evict();
    capture_card.evict();
    group_photo_card.evict();
    want_to_play_card.evict();
    link_card.evict();
    stop_card.evict();
    let any_widget_up = corner.showing()
        || pill.showing()
        || video_badge.showing()
        || ear_mark.showing()
        || notice.showing()
        || gun_card.showing()
        || capture_card.showing()
        || group_photo_card.showing()
        || want_to_play_card.showing()
        || link_card.showing()
        || stop_card.showing();
    if !any_widget_up {
        widget_ctx.evict();
    }
    orbiters_translate::builtin::trim_process_heap();
}

/// The one wait that ends a turn with a menu up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuUpWait {
    Timed(Duration, bool),
    DisplayRefresh,
}

/// Whether ours hide VRChat's view from its translations: a menu of ours, or a page. The tiles beside the camera's panel do not, until a page opens there.
fn ours_cover(parts: bool, beside_camera: bool, page: bool) -> bool {
    page || parts && !beside_camera
}

fn menu_up_wait(pace: super::pacing::PaceDecision, translations_move: bool, spent: Duration) -> MenuUpWait {
    if !pace.high_res && translations_move {
        return MenuUpWait::DisplayRefresh;
    }
    MenuUpWait::Timed(turn_wait(pace).saturating_sub(spent), pace.high_res)
}

fn turn_wait(pace: super::pacing::PaceDecision) -> Duration {
    if pace.high_res { pace.interval } else { TURN }
}

fn beat(meter: &mut crate::perf::TurnMeter, backend: &Ctl, turn: Instant) {
    meter.turn(turn.elapsed());
    if let Some(turns) = meter.take(Instant::now()) {
        backend.perf_turns(turns);
    }
    if let Some(live) = meter.take_live(Instant::now(), || backend.view().footprint.live) {
        backend.perf_live(live);
    }
}

fn camera_tools_here(snap: &Snapshot) -> bool {
    let driven = snap.vrchat.pid.is_some_and(|pid| snap.bridge.driven.contains(&pid));
    snap.settings.orbit.camera_tiles && !driven
}

pub fn bench(args: &[String]) -> anyhow::Result<()> {
    let seconds: f32 = args.first().and_then(|a| a.parse().ok()).unwrap_or(20.0);
    // SAFETY: at the start of the process.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    // SAFETY: a plain query by name.
    let game = unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(w!("UnityWndClass"), w!("VRChat")) }.context("no VRChat window")?; // i18n: not shown (a developer's benchmark command)
    let capture = Capture::new(game, &Gpu::new().map_err(|e| anyhow::anyhow!(e))?).map_err(|e| anyhow::anyhow!(e))?;
    let (begin, mut mark, mut frames) = (Instant::now(), Instant::now(), 0u32);
    while begin.elapsed().as_secs_f32() < seconds {
        while let Ok(frame) = capture.pool.TryGetNextFrame() {
            drop(frame);
            frames += 1;
        }
        if mark.elapsed() >= Duration::from_secs(5) {
            println!("{:.1}", frames as f32 / mark.elapsed().as_secs_f32());
            (mark, frames) = (Instant::now(), 0);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

fn press(panels: &mut Panels, down: bool, snap: &Snapshot, windows: &mut Windows, clicks: &Clicks) {
    if down {
        let pressed = panels.press(snap);
        if pressed.clicked {
            clicks.play();
        }
        if pressed.hide {
            panels.set_open(panels.open_menu(), Vec::new(), snap);
            windows.hide_all();
        }
    } else {
        panels.release();
    }
}

#[allow(clippy::too_many_arguments)]
fn set_all_overlays_excluded(
    exclude: bool,
    windows: &Windows,
    pointer: &pointer::Pointer,
    corner: &Corner,
    pill: &Pill,
    video_badge: &VideoBadge,
    translations: &super::desk_translate::Host,
    cards: &[Option<&PanelWindow>],
) {
    windows.set_exclude_from_capture(exclude);
    for w in translations
        .windows()
        .chain([pointer.window(), corner.window.as_ref(), pill.window.as_ref(), video_badge.window.as_ref()].into_iter().flatten())
        .chain(cards.iter().copied().flatten())
    {
        w.set_exclude_from_capture(exclude);
    }
}

fn shown_windows(
    windows: &Windows,
    pointer: &pointer::Pointer,
    corner: &Corner,
    pill: &Pill,
    translations: &super::desk_translate::Host,
    cards: &[Option<&PanelWindow>],
) -> Vec<HWND> {
    let mut all: Vec<HWND> = windows.shown_hwnds().into_iter().chain(translations.windows().map(|w| w.hwnd)).collect();
    all.extend(
        [pointer.window(), corner.window.as_ref(), pill.window.as_ref()]
            .into_iter()
            .chain(cards.iter().copied())
            .flatten()
            .filter(|w| w.shown)
            .map(|w| w.hwnd),
    );
    all
}

/// VRChat's main window, found by its process and class.
#[derive(Default)]
struct Game {
    pid: Option<u32>,
    window: Option<isize>,
    last: Option<Instant>,
}

impl Game {
    fn find(&mut self, snap: &Snapshot) -> Option<HWND> {
        if self.pid != snap.vrchat.pid {
            self.pid = snap.vrchat.pid;
            self.window = None;
        }
        let pid = self.pid?;
        if let Some(h) = self.window {
            let hwnd = HWND(h as *mut _);
            // SAFETY: plain queries; a handle gone only says no.
            if unsafe { IsWindow(Some(hwnd)).as_bool() && !IsIconic(hwnd).as_bool() } && is_vrchat_window(hwnd, pid) {
                return Some(hwnd);
            }
            self.window = None;
        }
        if self.last.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return None;
        }
        self.last = Some(Instant::now());
        struct Search {
            pid: u32,
            found: Option<isize>,
        }
        unsafe extern "system" fn each(hwnd: HWND, l: LPARAM) -> windows::core::BOOL {
            // SAFETY: `l` is the `Search` below, alive through EnumWindows.
            let search = unsafe { &mut *(l.0 as *mut Search) };
            let mut owner = 0;
            // SAFETY: plain queries on a window enumerated now.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
            if owner == search.pid {
                let mut name = [0u16; 32];
                // SAFETY: the buffer is valid.
                let n = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
                if String::from_utf16_lossy(&name[..n]) == UNITY_CLASS {
                    search.found = Some(hwnd.0 as isize);
                    return windows::core::BOOL(0);
                }
            }
            true.into()
        }
        let mut search = Search { pid, found: None };
        // SAFETY: the pointer stays valid through the call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut search as *mut Search as isize)) };
        self.window = search.found;
        self.window.map(|h| HWND(h as *mut _))
    }
}

/// Whether `hwnd` is VRChat's main window: of process `pid`, of Unity's window class.
pub(in crate::overlay::orbit) fn is_vrchat_window(hwnd: HWND, pid: u32) -> bool {
    if hwnd.is_invalid() || pid == 0 {
        return false;
    }
    let mut owner = 0u32;
    let mut name = [0u16; 32];
    // SAFETY: plain queries about a window; the buffer outlives the call; a window gone answers 0.
    let n = unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        GetClassNameW(hwnd, &mut name)
    };
    owner == pid && String::from_utf16_lossy(&name[..n.max(0) as usize]) == UNITY_CLASS
}

/// Whether VRChat's main window (process `pid`) is on the screen.
pub(crate) fn vrchat_window_shows(pid: u32) -> bool {
    unsafe extern "system" fn each(hwnd: HWND, found: windows::Win32::Foundation::LPARAM) -> windows::core::BOOL {
        // SAFETY: `found` is the `(pid, whether)` below, for the duration of `EnumWindows`.
        let found = unsafe { &mut *(found.0 as *mut (u32, bool)) };
        // SAFETY: a plain query.
        found.1 = unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool() && is_vrchat_window(hwnd, found.0);
        (!found.1).into()
    }
    let mut found = (pid, false);
    // SAFETY: the callback reads `found` only during the call.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::EnumWindows(Some(each), windows::Win32::Foundation::LPARAM(&mut found as *mut _ as isize)) };
    found.1
}

/// How often VRChat's frames arrive in the capture, written to the log every 10 s while it runs.
#[derive(Default)]
struct FrameRate {
    since: Option<Instant>,
    frames: u32,
}

impl FrameRate {
    fn count(&mut self, now: Instant) {
        self.frames += 1;
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) >= Duration::from_secs(10) {
            log_info!("orbit: {} looks in {:.1} s", self.frames, now.duration_since(since).as_secs_f32());
            self.since = Some(now);
            self.frames = 0;
        }
    }
}

/// Diagnostics for desktop camera panel tracking, written to `vr-test.log` every 10 s while active.
#[derive(Default)]
struct CameraLog {
    since: Option<Instant>,
    looks: u32,
    look_ms: f32,
    slowest_look_ms: f32,
    there: u32,
    gone: u32,
    unclear: u32,
    turns: u32,
    slowest_turn_ms: f32,
    paints: u32,
    was: Option<egui::Rect>,
}

impl CameraLog {
    fn look(&mut self, answer: &Answer) {
        if let Some(look) = answer.camera {
            let ms = answer.took.as_secs_f32() * 1000.0;
            self.looks += 1;
            self.look_ms += ms;
            self.slowest_look_ms = self.slowest_look_ms.max(ms);
            match look.at_shown {
                detect::Rim::There => self.there += 1,
                detect::Rim::Gone => self.gone += 1,
                detect::Rim::Unclear => self.unclear += 1,
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn turn(&mut self, took: Duration, painted: bool, shown: Option<egui::Rect>, went: Option<detect::CameraGone>, said: Option<bool>, client: Vec2, looking: bool) {
        if shown != self.was {
            match (self.was, shown) {
                (None, Some(at)) => super::super::vr_log::line(&format!("desk camera: column shown at {at:?} in {}x{} (osc {said:?})", client.x, client.y)), // i18n: not shown (a log's line)
                (Some(_), None) => super::super::vr_log::line(&format!("desk camera: column gone ({went:?}, osc {said:?}) in {}x{}", client.x, client.y)), // i18n: not shown (a log's line)
                (Some(_), Some(at)) => super::super::vr_log::line(&format!("desk camera: column moved to {at:?} in {}x{}", client.x, client.y)), // i18n: not shown (a log's line)
                (None, None) => {}
            }
            self.was = shown;
        }
        if !looking && shown.is_none() {
            self.since = None;
            return;
        }
        let ms = took.as_secs_f32() * 1000.0;
        self.turns += 1;
        self.slowest_turn_ms = self.slowest_turn_ms.max(ms);
        self.paints += u32::from(painted);
        let since = *self.since.get_or_insert_with(Instant::now);
        if since.elapsed() >= Duration::from_secs(10) {
            let secs = since.elapsed().as_secs_f32();
            super::super::vr_log::line(&format!(
                "desk camera: {:.0} looks/s, {:.1} ms each (slowest {:.1}); rim there {} gone {} unclear {}; {:.0} turns/s, slowest {:.1} ms, {} with a paint; shown {}", // i18n: not shown (a log's line)
                self.looks as f32 / secs,
                self.look_ms / self.looks.max(1) as f32,
                self.slowest_look_ms,
                self.there,
                self.gone,
                self.unclear,
                self.turns as f32 / secs,
                self.slowest_turn_ms,
                self.paints,
                shown.is_some()
            ));
            *self = Self { was: self.was, since: Some(Instant::now()), ..Self::default() };
        }
    }
}
