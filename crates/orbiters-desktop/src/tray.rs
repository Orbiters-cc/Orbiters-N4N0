//! Tray icon of the service: show the window, start or stop recording, restart, quit. Closing the window leaves the app
//! here, capturing in the background.

#[cfg(windows)]
pub use win::Tray;

#[cfg(windows)]
mod win {
    use crate::controller::NoticeKind;
    use crate::service::Service;
    use orbiters_i18n::{language, tr, Language};
    use std::sync::Arc;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Tray {
        _icon: TrayIcon,
        show: MenuItem,
        toggle: MenuItem,
        restart: MenuItem,
        quit: MenuItem,
        capturing: bool,
        /// The language the entries were last written in.
        language: Language,
    }

    fn icon() -> anyhow::Result<tray_icon::Icon> {
        let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("../assets/32x32.png")));
        let mut reader = decoder.read_info()?;
        let mut buf = vec![0; reader.output_buffer_size().unwrap_or(32 * 32 * 4)];
        let info = reader.next_frame(&mut buf)?;
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
            png::ColorType::Rgb => buf[..info.buffer_size()].as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            other => anyhow::bail!("unexpected icon format {other:?}"), // i18n: not shown (a bundled icon, logged)
        };
        Ok(tray_icon::Icon::from_rgba(rgba, info.width, info.height)?)
    }

    impl Tray {
        /// Creates the icon; its events arrive on this thread's message loop.
        pub fn new(service: Arc<Service>) -> anyhow::Result<Self> {
            let show = MenuItem::with_id("show", tr("Show Orbiters - N4N0"), true, None);
            // Stop only: a recording starts beside VRChat's camera in VR (Enzo, F15). Greyed with nothing to stop, it says where.
            let toggle = MenuItem::with_id("toggle", tr("Start with Manual 3D pic beside VRChat's camera"), false, None);
            let restart = MenuItem::with_id("restart", tr("Restart Orbiters - N4N0"), true, None);
            let quit = MenuItem::with_id("quit", tr("Quit Orbiters - N4N0"), true, None);
            let menu = Menu::with_items(&[&show, &toggle, &PredefinedMenuItem::separator(), &restart, &quit])?;
            let tray =
                TrayIconBuilder::new().with_tooltip("Orbiters - N4N0").with_menu(Box::new(menu)).with_menu_on_left_click(false).with_icon(icon()?).build()?;

            let svc = service.clone();
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| match e.id.0.as_str() {
                "show" => svc.show_window_for(crate::service::Asks::Tray),
                "toggle" => {
                    // Starting reads VRChat's values over HTTP: not on the thread of the tray's message loop.
                    let svc = svc.clone();
                    orbiters_core::threads::start("tray-action", move || {
                        let ctl = &svc.ctl;
                        if !ctl.is_capturing() {
                            return;
                        }
                        if let Err(err) = ctl.stop_capture(crate::controller::StopOf::Person) {
                            ctl.notify(NoticeKind::Error, err.to_string());
                            svc.show_window_for(crate::service::Asks::App);
                        }
                    });
                }
                // Batch 1203 B: as the close button's Restart (`Service::restart_from_tray`), off the tray's thread.
                "restart" => {
                    let svc = svc.clone();
                    orbiters_core::threads::start("tray-action", move || svc.restart_from_tray());
                }
                // Off the tray's thread: its loop takes the icon away at once while the app saves what it records and its
                // programs leave (`Service::quit`).
                "quit" => {
                    let svc = svc.clone();
                    orbiters_core::threads::start("tray-action", move || svc.quit_by_person());
                }
                _ => {}
            }));
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    service.show_window_for(crate::service::Asks::Tray);
                }
            }));
            Ok(Self { _icon: tray, show, toggle, restart, quit, capturing: false, language: language() })
        }

        /// Keeps the menu's start/stop entry in step with the capture.
        pub fn update(&mut self, capturing: bool) {
            // Also when the language changed: the account can bring a new one after the icon was made.
            if capturing != self.capturing || language() != self.language {
                self.capturing = capturing;
                self.language = language();
                self.toggle.set_text(if capturing { tr("Stop recording") } else { tr("Start with Manual 3D pic beside VRChat's camera") });
                self.toggle.set_enabled(capturing);
                self.show.set_text(tr("Show Orbiters - N4N0"));
                self.restart.set_text(tr("Restart Orbiters - N4N0"));
                self.quit.set_text(tr("Quit Orbiters - N4N0"));
            }
        }
    }
}
