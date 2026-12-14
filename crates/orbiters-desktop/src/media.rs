//! The computer's music and volume, for N4N0's menu and N4N0's assistant: Windows' media controls (the app that played
//! last: Spotify, a browser, any app that tells Windows), its art, and the default speakers' volume, read by this
//! process's watcher (`orbiters_n4n0::media::Watcher`) on a thread of its own, only while something shows them. The
//! SteamVR overlay, the window and the tray service each have theirs.
//!
//! The volume shown beside what plays is the playing app's own on Windows (its audio sessions on every output device,
//! as Windows' volume mixer has one slider per app: `orbiters_n4n0::media::app_sound`); the speakers' volume is still
//! read and set for N4N0's assistant, which speaks of the computer's volume.
//!
//! macOS tells other programs nothing about what plays (its media controls are closed to them), so a Mac reads the two
//! players that answer Apple events, Music and Spotify, when they are already running. What else plays is not shown.

pub use orbiters_n4n0::media::{Art, Reading, Watcher, ART_HEIGHT, ART_WIDTH};
use std::sync::{Arc, OnceLock};

/// Art larger than this is not read.
#[cfg(any(windows, target_os = "macos"))]
const ART_MAX_BYTES: u64 = 4 << 20;

/// Whether a list of the processes (`list`) still says who makes each of the sounds (`sound_pids`; 0: a sound of no
/// process): each one's process is in it, under the same number AND started at the same time as `started` reads now.
/// A number Windows gave again to another program is another process (night3, verifier point 5).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn processes_still_hold(sound_pids: &[u32], list: &[orbiters_n4n0::media::app_sound::Process], started: impl Fn(u32) -> Option<u64>) -> bool {
    sound_pids.iter().filter(|pid| **pid != 0).all(|pid| list.iter().find(|p| p.pid == *pid).is_some_and(|p| p.started == started(*pid)))
}

/// The process's watcher, reading this system's music (its thread starts at the first want or command).
pub fn watcher() -> &'static Arc<Watcher> {
    static WATCHER: OnceLock<Arc<Watcher>> = OnceLock::new();
    WATCHER.get_or_init(|| Arc::new(Watcher::new(|| Box::new(platform::Media::new()))))
}

#[cfg(windows)]
mod platform {
    use super::{Reading, ART_MAX_BYTES};
    use orbiters_n4n0::media::app_sound::{AppVolume, Mixer, Process, Sound};
    use orbiters_n4n0::media::{art, MediaBackend};
    use orbiters_n4n0_core::menu::{AppSound, Media as Playing, MediaCommand, Volume};
    use std::collections::HashMap;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

    /// 100 ns ticks between 1601 (Windows' epoch) and 1970.
    const EPOCH_GAP_TICKS: i64 = 11_644_473_600 * 10_000_000;

    pub struct Media {
        manager: Option<Manager>,
        /// The playing app's own sounds in Windows' mixer: what the card's volume reads and sets.
        apps: AppVolume<Sessions>,
        /// What the last art was read for (the same song keeps its art), and how many times it was asked for (apps
        /// often give a new song's art a moment after its title).
        art_for: Option<(String, String, String)>,
        art_tries: u8,
        /// The default speakers' volume as last found, and when (Night PG2-8: found again at every reading, a device
        /// enumerator made each second): found again after [`SPEAKERS_FOR`] (the default device may have changed) or
        /// when reading it fails.
        speakers: Option<(std::time::Instant, IAudioEndpointVolume)>,
        /// The YouTube video a browser plays, read from its own address bar ([`BrowserLink`]).
        browser: BrowserLink,
        /// What the browser's address bar showed at the last reading (never shown, logged or sent to the assistant as is).
        candidate: Option<String>,
        /// When the last command ran: the browser's address bar is not read again for [`QUIET_AFTER_COMMAND`] after it
        /// (a read can take a browser's UI Automation hundreds of milliseconds, and the next level of a dragged slider would
        /// wait behind it: batch 1216 [16]).
        commanded: Option<std::time::Instant>,
    }

    const QUIET_AFTER_COMMAND: std::time::Duration = std::time::Duration::from_secs(3);

    /// How long the default speakers found are read before they are looked for again.
    const SPEAKERS_FOR: std::time::Duration = std::time::Duration::from_secs(5);

    /// Times a song's art is asked for before it goes without.
    const ART_TRIES: u8 = 3;

    impl Media {
        pub fn new() -> Self {
            // SAFETY: this thread's own COM apartment, multithreaded, for the media controls and the speakers.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Self { manager: None, apps: AppVolume::new(Sessions::default()), art_for: None, art_tries: 0, speakers: None, browser: BrowserLink::default(), candidate: None, commanded: None }
        }

        fn session(&mut self) -> Option<Session> {
            if self.manager.is_none() {
                self.manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
            }
            self.manager.as_ref()?.GetCurrentSession().ok()
        }

        fn run_command(&mut self, command: MediaCommand) -> windows::core::Result<()> {
            self.commanded = Some(std::time::Instant::now());
            match command {
                MediaCommand::Volume(percent) => {
                    let speakers = speakers()?;
                    // SAFETY: plain calls on the default speakers' volume; no event context.
                    unsafe {
                        speakers.SetMute(false, std::ptr::null())?;
                        speakers.SetMasterVolumeLevelScalar(percent.min(100) as f32 / 100.0, std::ptr::null())
                    }
                }
                // SAFETY: as above.
                MediaCommand::Mute(muted) => unsafe { speakers()?.SetMute(muted, std::ptr::null()) },
                // The playing app's own sounds, and nothing else (the speakers' volume, other apps' sounds).
                MediaCommand::AppVolume(_) | MediaCommand::AppMute(_) => {
                    let Some(id) = self.session().and_then(|s| s.SourceAppUserModelId().ok()).map(|id| id.to_string_lossy()) else { return Ok(()) };
                    let done = match command {
                        MediaCommand::AppVolume(percent) => self.apps.set_level(&id, percent),
                        MediaCommand::AppMute(muted) => self.apps.set_muted(&id, muted),
                        _ => Ok(()),
                    };
                    // E_FAIL: logged by the media thread.
                    done.map_err(|e| windows::core::Error::new(windows::core::HRESULT(0x8000_4005_u32 as i32), e))
                }
                _ => {
                    let Some(session) = self.session() else { return Ok(()) };
                    let done = match command {
                        MediaCommand::PlayPause => session.TryTogglePlayPauseAsync()?,
                        MediaCommand::Play => session.TryPlayAsync()?,
                        MediaCommand::Pause => session.TryPauseAsync()?,
                        MediaCommand::Next => session.TrySkipNextAsync()?,
                        // From the timeline's start (most apps' is 0), in 100 ns ticks; the app answers whether it moved.
                        MediaCommand::Seek(seconds) => {
                            let start = session.GetTimelineProperties().and_then(|t| t.StartTime()).map(|t| t.Duration).unwrap_or(0);
                            let moved = session.TryChangePlaybackPositionAsync(start + seconds as i64 * 10_000_000)?.join()?;
                            if !moved {
                                // E_FAIL: the app said no.
                                return Err(windows::core::Error::new(windows::core::HRESULT(0x8000_4005_u32 as i32), "the app did not move in its timeline")); // i18n: not shown (a refused command is only logged by the media thread)
                            }
                            return Ok(());
                        }
                        _ => session.TrySkipPreviousAsync()?,
                    };
                    done.join().map(|_| ())
                }
            }
        }

        /// What plays now, the volume and the art (read again only for another song).
        fn read_now(&mut self, previous: &Reading) -> Reading {
            if self.speakers.as_ref().is_none_or(|(at, _)| at.elapsed() >= SPEAKERS_FOR) {
                self.speakers = speakers().ok().map(|s| (std::time::Instant::now(), s));
            }
            let volume = self.speakers.as_ref().and_then(|(_, s)| {
                // SAFETY: reads of the default speakers' volume.
                let (level, muted) = unsafe { (s.GetMasterVolumeLevelScalar().ok()?, s.GetMute().ok()?.as_bool()) };
                Some(Volume { percent: (level * 100.0).round().clamp(0.0, 100.0) as u8, muted })
            });
            if volume.is_none() {
                // Unplugged, say: looked for again at the next reading.
                self.speakers = None;
            }
            let Some(session) = self.session() else {
                self.art_for = None;
                return Reading { media: None, volume, art: None };
            };
            let mut media = playing(&session);
            if let Some(m) = media.as_mut() {
                // A browser's YouTube video by its own address, when its window shows it (else the watcher searches YouTube for it).
                // Only a candidate: it becomes the link once YouTube shows it public with this title (`Links::fill`).
                if self.commanded.is_none_or(|at| at.elapsed() >= QUIET_AFTER_COMMAND) {
                    self.candidate = self.browser.video(&m.app, &m.title);
                }
                // Read every time: a change in Windows' mixer or in the app shows within a reading.
                m.sound = match session.SourceAppUserModelId() {
                    Ok(id) => self.apps.read(&id.to_string_lossy()),
                    Err(_) => AppSound::NotFound,
                };
            }
            let key = media.as_ref().map(|m| (m.title.clone(), m.artist.clone(), m.album.clone()));
            let changed = key != self.art_for;
            if changed {
                self.art_for = key;
                self.art_tries = 0;
            }
            let art = match &media {
                Some(_) if !changed && previous.art.is_some() => previous.art.clone(),
                Some(m) if self.art_tries < ART_TRIES => {
                    self.art_tries += 1;
                    thumbnail(&session).and_then(|bytes| art(m, &bytes))
                }
                _ => None,
            };
            let media = media.map(|mut m| {
                m.art = art.as_ref().map(|a| a.key.clone());
                m
            });
            Reading { media, volume, art }
        }
    }

    impl MediaBackend for Media {
        fn run(&mut self, command: MediaCommand) -> Result<(), String> {
            self.run_command(command).map_err(|e| e.to_string())
        }

        fn read(&mut self, previous: &Reading) -> Reading {
            self.read_now(previous)
        }

        fn browser_video(&mut self) -> Option<String> {
            self.candidate.clone()
        }
    }

    /// How long a video read from a browser's address bar (or found not to be there) is kept for the same title before it is read again.
    const BROWSER_LINK_FOR: std::time::Duration = std::time::Duration::from_secs(15);

    /// What Windows' UI Automation may take for one read of a browser's address bar: a browser that does not answer at
    /// once is not waited for (the watcher searches YouTube instead).
    const BROWSER_LINK_TIMEOUT_MS: u32 = 400;

    /// The YouTube video a browser plays, read from the browser itself (batch 1201 C; Enzo: "I had a video playing on
    /// google chrome on youtube and it didn't show me the youtube link on 'now playing'"). Windows' media controls give
    /// a browser's video's title and channel, never its address; a browser's window is named after its tab in front, and
    /// its address bar is read by Windows' UI Automation as a screen reader reads it: no extension, nothing sent anywhere.
    ///
    /// Limits: only a YouTube tab that is the one in front of its window (another tab in front: the watcher's YouTube
    /// search instead, as before); the address bar's text, which Chrome, Edge, Brave, Opera, Vivaldi and Firefox show to
    /// UI Automation; a browser that does not answer within [`BROWSER_LINK_TIMEOUT_MS`] is not waited for. Read again only
    /// when the title changes or after [`BROWSER_LINK_FOR`], never every reading.
    ///
    /// Review 2, C05: only a window of the playing browser's own program, never one whose title says it is private, and only
    /// when exactly one window shows that title (two alike: nothing is read); what it shows is a candidate, never the link
    /// itself (`Links::fill` takes it only once YouTube shows it public with the same title). Chrome's Incognito windows whose
    /// title carries no mark cannot be told apart by their title: what they show is still never offered unless it is that public
    /// video.
    #[derive(Default)]
    pub(super) struct BrowserLink {
        automation: Option<windows::Win32::UI::Accessibility::IUIAutomation>,
        /// The browser and title last read for, when, and the video found then.
        last: Option<(String, String, std::time::Instant, Option<String>)>,
    }

    impl BrowserLink {
        pub(super) fn video(&mut self, app: &str, title: &str) -> Option<String> {
            // A browser only: an installed YouTube app has no address bar (its videos are searched for).
            if title.trim().is_empty() || app.to_ascii_lowercase().contains("youtube") || !orbiters_n4n0_core::youtube::may_play_youtube(app) {
                return None;
            }
            if let Some((browser, was, at, video)) = &self.last {
                if browser == app && was == title && at.elapsed() < BROWSER_LINK_FOR {
                    return video.clone();
                }
            }
            let video = self.read(app, title);
            self.last = Some((app.to_string(), title.to_string(), std::time::Instant::now(), video.clone()));
            video
        }

        fn read(&mut self, app: &str, title: &str) -> Option<String> {
            use windows::Win32::System::Variant::VARIANT;
            use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, IUIAutomation2, TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_ValueValuePropertyId};
            use windows::core::Interface;
            let window = playing_window(app, title)?;
            if self.automation.is_none() {
                // SAFETY: this thread's COM apartment (`Media::new`); a failure leaves it for the next read.
                let made: windows::core::Result<IUIAutomation> = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL) };
                let automation = made.ok()?;
                if let Ok(two) = automation.cast::<IUIAutomation2>() {
                    // SAFETY: plain setters of this client's own timeouts.
                    unsafe {
                        let _ = two.SetConnectionTimeout(BROWSER_LINK_TIMEOUT_MS);
                        let _ = two.SetTransactionTimeout(BROWSER_LINK_TIMEOUT_MS);
                    }
                }
                self.automation = Some(automation);
            }
            let automation = self.automation.as_ref()?;
            // SAFETY: a window found just now (one gone meanwhile makes a call fail); the address bar is the first edit field in a
            // browser's window, in its toolbar, before the page.
            let address = unsafe {
                let element = automation.ElementFromHandle(window).ok()?;
                let edit = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_EditControlTypeId.0)).ok()?;
                let bar = element.FindFirst(TreeScope_Descendants, &edit).ok()?;
                let value = bar.GetCurrentPropertyValue(UIA_ValueValuePropertyId).ok()?;
                windows::core::BSTR::try_from(&value).map(|b| b.to_string()).unwrap_or_default()
            };
            // Only a video's id is kept of it; the address itself goes nowhere.
            orbiters_n4n0_core::youtube::video_in_address(&address)
        }
    }

    /// The file name of the program a window belongs to.
    fn program_of(h: windows::Win32::Foundation::HWND) -> Option<String> {
        use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let mut pid = 0;
        // SAFETY: a window handed over just now; its process opened to read its program's name only, closed when dropped.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buffer = [0u16; 1024];
            let mut size = buffer.len() as u32;
            let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buffer.as_mut_ptr()), &mut size);
            let _ = windows::Win32::Foundation::CloseHandle(process);
            read.ok()?;
            let path = String::from_utf16_lossy(&buffer[..size as usize]);
            std::path::Path::new(&path).file_name().map(|f| f.to_string_lossy().into_owned())
        }
    }

    /// The one window of the playing browser (`app`) whose address may be read for the video titled `title`
    /// ([`orbiters_n4n0_core::youtube::the_playing_window`]).
    fn playing_window(app: &str, title: &str) -> Option<windows::Win32::Foundation::HWND> {
        let all = windows_titled();
        let described: Vec<(String, String)> = all.iter().map(|(h, name)| (name.clone(), program_of(*h).unwrap_or_default())).collect();
        orbiters_n4n0_core::youtube::the_playing_window(&described, app, title).map(|i| all[i].0)
    }

    /// The visible windows on screen whose title says YouTube, with their titles.
    fn windows_titled() -> Vec<(windows::Win32::Foundation::HWND, String)> {
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, IsWindowVisible};
        unsafe extern "system" fn each(h: HWND, data: LPARAM) -> windows::core::BOOL {
            // SAFETY: `data` is the list below, alive for the call to `EnumWindows` on this thread only.
            let found = unsafe { &mut *(data.0 as *mut Vec<(HWND, String)>) };
            // SAFETY: a window handed over by `EnumWindows`; its title into a buffer of ours.
            unsafe {
                if IsWindowVisible(h).as_bool() {
                    let mut text = [0u16; 512];
                    let n = GetWindowTextW(h, &mut text);
                    if n > 0 {
                        found.push((h, String::from_utf16_lossy(&text[..n as usize])));
                    }
                }
            }
            windows::core::BOOL(1)
        }
        let mut all: Vec<(HWND, String)> = Vec::new();
        // SAFETY: the callback fills `all` during this call only.
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut Vec<(HWND, String)> as isize));
        }
        all.retain(|(_, name)| name.to_lowercase().contains("youtube"));
        all
    }

    fn speakers() -> windows::core::Result<IAudioEndpointVolume> {
        // SAFETY: COM calls on this thread's apartment; the enumerator and device are released when dropped.
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
        }
    }

    fn playing(session: &Session) -> Option<Playing> {
        let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let text = |value: windows::core::Result<windows::core::HSTRING>| value.map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default();
        let info = session.GetPlaybackInfo().ok()?;
        let controls = info.Controls().ok()?;
        let flag = |value: windows::core::Result<bool>| value.unwrap_or(false);
        let playing = info.PlaybackStatus().ok() == Some(Status::Playing);
        let (mut position, mut duration) = (None, None);
        if let Ok(timeline) = session.GetTimelineProperties() {
            let (start, end) = (timeline.StartTime().map(|t| t.Duration).unwrap_or(0), timeline.EndTime().map(|t| t.Duration).unwrap_or(0));
            if end > start {
                let mut at = timeline.Position().map(|t| t.Duration).unwrap_or(0) - start;
                // The app says where it was when it last told Windows: it played on since.
                if playing {
                    if let (Ok(updated), Ok(now)) = (timeline.LastUpdatedTime(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)) {
                        let now = now.as_nanos() as i64 / 100 + EPOCH_GAP_TICKS;
                        if updated.UniversalTime > 0 && now > updated.UniversalTime {
                            at += now - updated.UniversalTime;
                        }
                    }
                }
                let length = end - start;
                duration = Some((length / 10_000_000) as u32);
                position = Some((at.clamp(0, length) / 10_000_000) as u32);
            }
        }
        Some(Playing {
            title: text(properties.Title()),
            artist: text(properties.Artist()),
            album: text(properties.AlbumTitle()),
            app: session.SourceAppUserModelId().map(|id| orbiters_n4n0::media::app_name(&id.to_string_lossy())).unwrap_or_default(),
            playing,
            can_play_pause: flag(controls.IsPlayPauseToggleEnabled()) || flag(controls.IsPlayEnabled()) || flag(controls.IsPauseEnabled()),
            can_previous: flag(controls.IsPreviousEnabled()),
            can_next: flag(controls.IsNextEnabled()),
            // The app takes a position (a browser's page that handles "seekto", Spotify, Windows' Media Player).
            can_seek: flag(controls.IsPlaybackPositionEnabled()),
            position,
            duration,
            art: None,
            // Looked up on YouTube by the watcher (`orbiters_n4n0::media::Links`).
            video: None,
            // Read from the mixer by `read_now`.
            sound: AppSound::NotFound,
        })
    }

    /// Windows' audio sessions on every output device that is on (a headset's as much as the default speakers'), and
    /// the processes they belong to (`orbiters_n4n0::media::app_sound` tells which are the playing app's).
    #[derive(Default)]
    pub struct Sessions {
        /// The volumes of the sessions the last [`Mixer::sounds`] listed, in its order.
        volumes: Vec<windows::Win32::Media::Audio::ISimpleAudioVolume>,
        /// What was read of each process (its start time and package), by its number, parent and program: a process
        /// is opened once.
        known: HashMap<(u32, u32, String), (Option<u64>, Option<String>)>,
        /// The processes as last listed, and when: listed again only when a sound belongs to a process not in it, or
        /// after [`PROCESSES_FOR`]. (Every reading, once a second while anything showed the music, took a snapshot of
        /// all the computer's processes: most of the window's CPU, with hundreds of processes.)
        processes: Option<(std::time::Instant, Vec<Process>)>,
        /// The processes the last [`Mixer::sounds`] found sounds of.
        sound_pids: Vec<u32>,
    }

    /// How long a list of the processes is used while every sound's process is in it.
    const PROCESSES_FOR: std::time::Duration = std::time::Duration::from_secs(30);

    impl Mixer for Sessions {
        fn sounds(&mut self) -> Vec<Sound> {
            use windows::core::Interface;
            use windows::Win32::Media::Audio::{
                AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, ISimpleAudioVolume, DEVICE_STATE_ACTIVE,
            };
            self.volumes.clear();
            self.sound_pids.clear();
            let mut out = Vec::new();
            // SAFETY: COM calls on this thread's apartment, on interfaces held here; each is released when dropped.
            unsafe {
                let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
                let Ok(collection) = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return out };
                for i in 0..collection.GetCount().unwrap_or(0) {
                    let Ok(device) = collection.Item(i) else { continue };
                    let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                    let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
                    for j in 0..sessions.GetCount().unwrap_or(0) {
                        let Ok(control) = sessions.GetSession(j) else { continue };
                        let Ok(state) = control.GetState() else { continue };
                        // Expired: the app closed its streams (a paused browser); Windows keeps the session and its volume for
                        // it, and it is the app's sound while it has no live one (`app_sound`).
                        let expired = state == AudioSessionStateExpired;
                        let control2 = control.cast::<IAudioSessionControl2>().ok();
                        let pid = control2.as_ref().and_then(|c| c.GetProcessId().ok()).unwrap_or(0);
                        // Windows' own name of the session: it carries the program's path, whatever process holds it now.
                        let program = control2.as_ref().and_then(|c| c.GetSessionIdentifier().ok()).and_then(|id| {
                            let text = id.to_string().ok();
                            windows::Win32::System::Com::CoTaskMemFree(Some(id.0 as _));
                            text.and_then(|t| orbiters_n4n0::media::app_sound::program_in_identifier(&t))
                        });
                        let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
                        let (Ok(level), Ok(muted)) = (volume.GetMasterVolume(), volume.GetMute()) else { continue };
                        // Only a live session's process must still be the same one for the list of processes to stand.
                        if !expired {
                            self.sound_pids.push(pid);
                        }
                        out.push(Sound { device: i.to_string(), pid, level, muted: muted.as_bool(), playing: state == AudioSessionStateActive, expired, program });
                        self.volumes.push(volume);
                    }
                }
            }
            out
        }

        fn processes(&mut self) -> Vec<Process> {
            if let Some((at, list)) = &self.processes {
                let fresh = at.elapsed() < PROCESSES_FOR;
                // Each sound's process the same one: its number AND when it started (Windows gives a number of an
                // ended process to another, and the player's mute must never reach that one).
                if fresh && super::processes_still_hold(&self.sound_pids, list, |pid| opened(pid).0) {
                    return list.clone();
                }
            }
            let list = self.list_processes();
            self.processes = Some((std::time::Instant::now(), list.clone()));
            list
        }

        fn windows_of(&mut self, id: &str) -> Vec<u32> {
            self.find_windows(id)
        }

        fn set(&mut self, index: usize, level: Option<f32>, muted: Option<bool>) -> Result<(), String> {
            self.set_sound(index, level, muted)
        }
    }

    impl Sessions {
        pub(super) fn list_processes(&mut self) -> Vec<Process> {
            use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
            let mut out = Vec::new();
            // SAFETY: a snapshot closed below, read with an entry of the size it says.
            unsafe {
                let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
                let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
                let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
                while more {
                    let length = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                    out.push(Process {
                        pid: entry.th32ProcessID,
                        parent: entry.th32ParentProcessID,
                        exe: String::from_utf16_lossy(&entry.szExeFile[..length]),
                        started: None,
                        package: None,
                    });
                    more = Process32NextW(snapshot, &mut entry).is_ok();
                }
                let _ = windows::Win32::Foundation::CloseHandle(snapshot);
            }
            let mut known = HashMap::with_capacity(out.len());
            for process in &mut out {
                let key = (process.pid, process.parent, process.exe.clone());
                let read = self.known.remove(&key).unwrap_or_else(|| opened(process.pid));
                (process.started, process.package) = read.clone();
                known.insert(key, read);
            }
            // The processes that ended are forgotten.
            self.known = known;
            out
        }

        fn find_windows(&mut self, id: &str) -> Vec<u32> {
            use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY};
            use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
            use windows::Win32::System::Variant::VT_LPWSTR;
            use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
            use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
            /// `PKEY_AppUserModel_ID`: the app a window says it is, by which the taskbar groups it.
            const APP_ID: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
            unsafe extern "system" fn each(h: HWND, data: LPARAM) -> windows::core::BOOL {
                // SAFETY: `data` is the list below, alive for the call to `EnumWindows` on this thread only.
                let found = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
                // SAFETY: a window handed over by `EnumWindows`.
                if unsafe { IsWindowVisible(h) }.as_bool() {
                    found.push(h);
                }
                windows::core::BOOL(1)
            }
            let mut windows: Vec<HWND> = Vec::new();
            let mut out = Vec::new();
            // SAFETY: the callback fills `windows` during this call only; a window gone meanwhile only makes a call fail;
            // the property's value is cleared when dropped.
            unsafe {
                let _ = EnumWindows(Some(each), LPARAM(&mut windows as *mut Vec<HWND> as isize));
                for h in windows {
                    let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(h) else { continue };
                    let Ok(value) = store.GetValue(&APP_ID) else { continue };
                    let value: PROPVARIANT = value;
                    let inner = &value.Anonymous.Anonymous;
                    if inner.vt != VT_LPWSTR || !inner.Anonymous.pwszVal.to_string().is_ok_and(|w| w.trim().eq_ignore_ascii_case(id.trim())) {
                        continue;
                    }
                    let mut pid = 0;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    if pid != 0 && !out.contains(&pid) {
                        out.push(pid);
                    }
                }
            }
            out
        }

        fn set_sound(&mut self, index: usize, level: Option<f32>, muted: Option<bool>) -> Result<(), String> {
            let volume = self.volumes.get(index).ok_or("that sound ended")?; // i18n: not shown (logged by the media thread)
            // SAFETY: a session's volume held since the last listing; no event context.
            unsafe {
                if let Some(level) = level {
                    volume.SetMasterVolume(level.clamp(0.0, 1.0), std::ptr::null()).map_err(|e| e.to_string())?;
                }
                if let Some(muted) = muted {
                    volume.SetMute(muted, std::ptr::null()).map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        }
    }

    /// When process `pid` started, and its app id when it belongs to a package (a store app). Only what any program
    /// may ask of another (`PROCESS_QUERY_LIMITED_INFORMATION`); a process that refuses gives nothing.
    fn opened(pid: u32) -> (Option<u64>, Option<String>) {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, FILETIME};
        use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
        use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        if pid == 0 {
            return (None, None);
        }
        // SAFETY: a handle opened here for reading and closed below; buffers of the sizes passed.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return (None, None) };
            let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            let started = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user)
                .ok()
                .map(|_| (created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64);
            let mut wide = [0u16; 256];
            let mut length = wide.len() as u32;
            let package = (GetApplicationUserModelId(process, &mut length, Some(PWSTR(wide.as_mut_ptr()))) == ERROR_SUCCESS)
                .then(|| String::from_utf16_lossy(&wide[..(length as usize).saturating_sub(1).min(wide.len())]))
                .map(|id| id.trim_end_matches('\0').to_string())
                .filter(|id| !id.is_empty());
            let _ = CloseHandle(process);
            (started, package)
        }
    }

    /// The art's bytes (JPEG or PNG), when the app gives some.
    fn thumbnail(session: &Session) -> Option<Vec<u8>> {
        let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let stream = properties.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()?;
        if size == 0 || size > ART_MAX_BYTES {
            return None;
        }
        let buffer = Buffer::Create(size as u32).ok()?;
        let read = stream.ReadAsync(&buffer, size as u32, InputStreamOptions::None).ok()?.join().ok()?;
        let reader = DataReader::FromBuffer(&read).ok()?;
        let mut bytes = vec![0u8; read.Length().ok()? as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        Some(bytes)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use orbiters_n4n0::media::app_sound::app_pids;
        use std::time::Duration;
        use windows::Win32::Media::Audio::{IAudioClient, IAudioRenderClient, ISimpleAudioVolume, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED};
        use windows::Win32::System::Com::CoTaskMemFree;

        /// Every other sound of the mixer, by device and process: (device, pid, level in thousandths, muted), sorted.
        fn others(mixer: &mut Sessions, me: u32) -> Vec<(String, u32, i32, bool)> {
            let mut out: Vec<_> = mixer.sounds().into_iter().filter(|s| s.pid != me).map(|s| (s.device, s.pid, (s.level * 1000.0).round() as i32, s.muted)).collect();
            out.sort();
            out
        }

        /// The real mixer, quietly: this test's own process plays silence on the default speakers and is "the app";
        /// its volume is read, set, changed from outside (through the stream's own volume, as Windows' mixer does) and
        /// read again, and every other sound on every device is checked untouched. Nothing is heard and no one else's
        /// volume moves (`cargo test -p orbiters-desktop media::platform::tests -- --ignored --nocapture`).
        #[test]
        #[ignore]
        fn sets_only_this_process_sound_on_this_computer() {
            // SAFETY: this thread's apartment; a shared-mode stream of silence on the default speakers, stopped below.
            let (client, own) = unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
                let client: IAudioClient = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap().Activate(CLSCTX_ALL, None).unwrap();
                let format = client.GetMixFormat().unwrap();
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, format, None).unwrap();
                CoTaskMemFree(Some(format as _));
                let frames = client.GetBufferSize().unwrap();
                let render: IAudioRenderClient = client.GetService().unwrap();
                render.GetBuffer(frames).unwrap();
                render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32).unwrap();
                client.Start().unwrap();
                let own: ISimpleAudioVolume = client.GetService().unwrap();
                (client, own)
            };
            let me = std::process::id();
            let exe = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
            let mut apps = AppVolume::new(Sessions::default());
            let before = others(&mut apps.mixer, me);
            let first = (0..30).find_map(|_| match apps.read(&exe) {
                AppSound::Level(v) => Some(v),
                _ => {
                    std::thread::sleep(Duration::from_millis(100));
                    None
                }
            });
            println!("{exe} (pid {me}): {first:?}, {} other sounds", before.len());
            let first = first.expect("this process's sound is found in the mixer");
            apps.set_level(&exe, 30).unwrap();
            // SAFETY: reads and sets of this stream's own volume.
            let level = unsafe { own.GetMasterVolume() }.unwrap();
            assert!((level - 0.30).abs() < 0.005, "the stream's own volume is now {level}");
            assert_eq!(apps.read(&exe), AppSound::Level(Volume { percent: 30, muted: false }));
            // SAFETY: as above.
            unsafe {
                own.SetMasterVolume(0.6, std::ptr::null()).unwrap();
                own.SetMute(true, std::ptr::null()).unwrap();
            }
            assert_eq!(apps.read(&exe), AppSound::Level(Volume { percent: 60, muted: true }), "a change made elsewhere shows");
            apps.set_level(&exe, first.percent).unwrap();
            assert_eq!(apps.read(&exe), AppSound::Level(Volume { percent: first.percent, muted: false }), "turning it up unmutes");
            let after = others(&mut apps.mixer, me);
            // SAFETY: the stream started above.
            unsafe {
                let _ = client.Stop();
            }
            // Sounds that came or went meanwhile (another app starting) are not counted; every one in both is unchanged.
            let changed: Vec<_> = before.iter().filter(|b| !after.contains(b) && after.iter().any(|a| a.0 == b.0 && a.1 == b.1)).collect();
            println!("other sounds before {} after {}; changed: {changed:?}", before.len(), after.len());
            assert!(changed.is_empty(), "another app's sound moved: {changed:?}");
        }

        /// Batch 1216 [16] ("the sound slider on Now playing didn't work for Chrome or had an insane delay"): the card's
        /// slider dragged as the window drags it (a command every frame, 60 a second), through the watcher and this
        /// computer's real mixer, against what Windows' mixer says the playing app's volume is, read on a thread of its
        /// own every 2 ms. Only a probe page plays (`ORBITERS_PROBE_TITLE`: its title must be what Windows says plays,
        /// else nothing is set); every sound of the app is put back as it was at the end. Prints the delays
        /// (`ORBITERS_PROBE_TITLE=... cargo test -p orbiters-desktop the_slider_reaches_the_playing_app -- --ignored --nocapture`).
        #[test]
        #[ignore]
        fn the_slider_reaches_the_playing_app() {
            use orbiters_n4n0::media::{Links, Watcher};
            use std::sync::atomic::{AtomicBool, Ordering};
            use std::sync::{Arc, Mutex};
            use std::time::Instant;
            let title = std::env::var("ORBITERS_PROBE_TITLE").expect("ORBITERS_PROBE_TITLE: the probe page's title");
            let mut probe = Media::new();
            let session = probe.session().expect("something tells Windows it plays");
            let id = session.SourceAppUserModelId().unwrap().to_string_lossy();
            let shown = playing(&session).map(|m| m.title).unwrap_or_default();
            assert!(shown.contains(&title), "{shown:?} plays ({id}), not the probe: nothing is set");
            println!("playing: {id} {shown:?}");
            // The app's sounds as Windows' mixer has them, read apart from the code measured.
            fn app_volumes(id: &str) -> (Sessions, Vec<usize>) {
                let mut mixer = Sessions::default();
                let sounds = mixer.sounds();
                let processes = mixer.processes();
                let pids = app_pids(id, &processes, || Vec::new());
                let program = orbiters_n4n0::media::app_sound::program_of(id);
                let mine = sounds.iter().enumerate().filter(|(_, s)| !s.expired && ((s.pid != 0 && pids.contains(&s.pid)) || (s.program.is_some() && s.program == program))).map(|(i, _)| i).collect();
                (mixer, mine)
            }
            let (before_mixer, before) = app_volumes(&id);
            // SAFETY: reads of sessions' volumes held by `before_mixer`.
            let kept: Vec<(usize, f32, bool)> = before.iter().map(|i| unsafe { (*i, before_mixer.volumes[*i].GetMasterVolume().unwrap(), before_mixer.volumes[*i].GetMute().unwrap().as_bool()) }).collect();
            println!("the app's live sounds: {} {:?}", kept.len(), kept);
            assert!(!kept.is_empty(), "no live sound of {id}");
            // The reader: Windows' mixer's level of the app (the loudest of its live sounds), its changes timed.
            let seen: Arc<Mutex<Vec<(Instant, u8)>>> = Arc::default();
            let stop = Arc::new(AtomicBool::new(false));
            let reader = {
                let (seen, stop, id) = (seen.clone(), stop.clone(), id.clone());
                std::thread::spawn(move || {
                    // SAFETY: this thread's own apartment.
                    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    let (mut mixer, mut mine) = app_volumes(&id);
                    let mut listed = Instant::now();
                    while !stop.load(Ordering::Relaxed) {
                        if listed.elapsed() > Duration::from_millis(300) {
                            (mixer, mine) = app_volumes(&id);
                            listed = Instant::now();
                        }
                        // SAFETY: reads of sessions' volumes held by `mixer`.
                        let level = mine.iter().filter_map(|i| unsafe { mixer.volumes[*i].GetMasterVolume().ok() }).fold(0.0f32, f32::max);
                        let percent = (level * 100.0).round() as u8;
                        let mut seen = seen.lock().unwrap();
                        if seen.last().is_none_or(|(_, p)| *p != percent) {
                            seen.push((Instant::now(), percent));
                        }
                        drop(seen);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                })
            };
            let watcher = Watcher::with_links(|| Box::new(Media::new()), Links::new(Arc::new(|_, _| Ok(Vec::new()))));
            let now_level = || seen.lock().unwrap().last().map(|(_, p)| *p);
            // The card appears: what it shows against the mixer.
            let first = watcher.fresh(Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(50));
            println!("card appears: shows {:?}, the mixer has {:?}", first.media.as_ref().map(|m| m.sound), now_level());
            let mut sent: Vec<(Instant, u8)> = Vec::new();
            // A drag: 20 → 80 → 20 over two seconds, a command a frame.
            let began = Instant::now();
            let mut last = 0;
            while began.elapsed() < Duration::from_secs(2) {
                let t = began.elapsed().as_secs_f32();
                let percent = if t < 1.0 { 20.0 + 60.0 * t } else { 80.0 - 60.0 * (t - 1.0) }.round() as u8;
                if percent != last {
                    // Timed before it is sent: the watcher may set it before `command` returns.
                    sent.push((Instant::now(), percent));
                    watcher.command(MediaCommand::AppVolume(percent));
                    last = percent;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            let drag_end = Instant::now();
            let settle = loop {
                if now_level() == Some(last) {
                    break Some(drag_end.elapsed());
                }
                if drag_end.elapsed() > Duration::from_secs(60) {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            // Single steps, held still between them.
            let mut steps = Vec::new();
            for percent in [55u8, 35, 65, 45, 50] {
                std::thread::sleep(Duration::from_millis(400));
                let at = Instant::now();
                watcher.command(MediaCommand::AppVolume(percent));
                while now_level() != Some(percent) && at.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                steps.push(at.elapsed().as_millis());
            }
            stop.store(true, Ordering::Relaxed);
            reader.join().unwrap();
            // While dragging: each level the mixer took, against when the slider was last at it.
            let seen = seen.lock().unwrap().clone();
            let mut lags: Vec<u128> = seen
                .iter()
                .filter(|(at, _)| *at >= began && *at <= drag_end + Duration::from_secs(60))
                .filter_map(|(at, p)| sent.iter().rev().find(|(s, q)| q == p && s <= at).map(|(s, _)| (*at - *s).as_millis()))
                .collect();
            lags.sort();
            let pick = |q: f32| lags.get(((lags.len() as f32 - 1.0) * q).round() as usize).copied();
            println!(
                "drag: {} commands, the mixer took {} levels; delay median {:?} ms, p95 {:?} ms, max {:?} ms; settled {:?} after the last",
                sent.len(),
                lags.len(),
                pick(0.5),
                pick(0.95),
                lags.last(),
                settle
            );
            println!("single steps: {steps:?} ms");
            // Put back as it was.
            for (i, level, muted) in kept {
                // SAFETY: sessions' volumes held by `before_mixer`.
                unsafe {
                    let _ = before_mixer.volumes[i].SetMasterVolume(level, std::ptr::null());
                    let _ = before_mixer.volumes[i].SetMute(muted, std::ptr::null());
                }
            }
        }

        /// What plays now and which of the mixer's sounds are its, read only: nothing is set
        /// (`cargo test -p orbiters-desktop maps_what_plays_now -- --ignored --nocapture`).
        #[test]
        #[ignore]
        fn maps_what_plays_now() {
            let mut media = Media::new();
            let Some(session) = media.session() else {
                println!("nothing tells Windows it plays");
                return;
            };
            let id = session.SourceAppUserModelId().unwrap().to_string_lossy();
            let mut mixer = Sessions::default();
            let sounds = mixer.sounds();
            let processes = mixer.processes();
            let pids = app_pids(&id, &processes, || mixer.windows_of(&id));
            println!("playing: {id:?} ({})", orbiters_n4n0::media::app_name(&id));
            for p in processes.iter().filter(|p| pids.contains(&p.pid)) {
                println!("  process {} {} (parent {}, package {:?})", p.pid, p.exe, p.parent, p.package);
            }
            for s in &sounds {
                let exe = processes.iter().find(|p| p.pid == s.pid).map_or("?", |p| p.exe.as_str());
                println!("  {} sound: device {} pid {} {exe} level {:.2} muted {} playing {} expired {} program {:?}", if pids.contains(&s.pid) { "APP" } else { "   " }, s.device, s.pid, s.level, s.muted, s.playing, s.expired, s.program);
            }
            println!("the card shows: {:?}", AppVolume::new(Sessions::default()).read(&id));
        }
    }
}

/// Music and Spotify through `osascript`. It is started only for a player that is running, which is looked up in the
/// process list first (asking macOS for free, and never launching the player), and its scripts look once more. The
/// first Apple event to a player makes macOS ask the person whether this app may control it; refused, the player is
/// left alone, and looked at again now and then in case the person changed their mind in System Settings (macOS does
/// not ask a second time).
#[cfg(target_os = "macos")]
mod platform {
    use super::{Reading, ART_MAX_BYTES};
    use block2::RcBlock;
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use orbiters_n4n0::media::{art, MediaBackend};
    use orbiters_n4n0_core::menu::{Media as Playing, MediaCommand, Volume};
    use orbiters_sound::coreaudio as ca;
    use std::os::raw::{c_int, c_void};
    use std::process::{Command, Output, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, Instant};

    /// A player that answers Apple events.
    pub(super) struct App {
        /// Its bundle identifier: what the scripts name, and what macOS's question is about.
        id: &'static str,
        /// Its name, as shown, and its program in its bundle.
        name: &'static str,
        /// The units its tracks' length comes in, to a second.
        length_per_second: u32,
        /// Tells a link to its art in its track.
        art_link: bool,
    }

    const APPS: [App; 2] = [
        App { id: "com.apple.Music", name: "Music", length_per_second: 1, art_link: false }, // i18n: not shown
        App { id: "com.spotify.client", name: "Spotify", length_per_second: 1000, art_link: true }, // i18n: not shown
    ];

    /// How long a reading waits for a player: longer, and it goes on without it (the volume still reads) and looks for
    /// the answer next time. The first Apple event waits for the person's answer to macOS's question.
    const ANSWER_WAIT: Duration = Duration::from_secs(1);
    /// A command to a player, or its art, waits this much.
    const COMMAND_WAIT: Duration = Duration::from_secs(5);
    /// A player that refused is looked at again after this, without a word. macOS does not ask again.
    const REFUSED_FOR: Duration = Duration::from_secs(60);
    /// While a player plays, the other one is read one reading in this many (a look that costs another program).
    const OTHER_EVERY: u32 = 5;
    /// Times a song's art is asked for before it goes without.
    const ART_TRIES: u8 = 3;
    /// Between the fields of a reading: never in a title.
    const SEPARATOR: char = '\u{1f}';
    /// Distributed notifications posted by Music and Spotify whenever playback starts, pauses, stops or changes track.
    const NOTIFICATIONS: [&str; 2] = [
        "com.apple.Music.playerInfo",
        "com.spotify.client.PlaybackStateChanged",
    ];
    /// How long a stopped or paused player's last reading is reused while neither a distributed notification nor a
    /// command from us has arrived (avoids spawning `osascript` every second while a player sits open and idle).
    const IDLE_RECHECK: Duration = Duration::from_secs(5);

    /// The script that reads `app`: nothing when it stopped, else its state, title, artist, album, position and length
    /// in whole seconds (a real number written out would depend on the person's language), and a link to the art.
    pub(super) fn read_script(app: &App) -> String {
        let id = app.id;
        let per_second = app.length_per_second;
        let art = if app.art_link { "my field(artwork url of theTrack)" } else { "\"\"" }; // i18n: not shown
        format!(
            /* i18n: not shown */ r#"on field(v)
	if v is missing value then return ""
	return v as text
end field
if application id "{id}" is not running then return ""
tell application id "{id}"
	set theState to player state as text
	if theState is "stopped" then return ""
	set theTrack to current track
	set separator to character id 31
	set theLength to 0
	try
		set theLength to (duration of theTrack) div {per_second}
	end try
	set thePosition to 0
	try
		set thePosition to (player position) div 1
	end try
	return theState & separator & my field(name of theTrack) & separator & my field(artist of theTrack) & separator & my field(album of theTrack) & separator & thePosition & separator & theLength & separator & {art}
end tell"#
        )
    }

    /// The script that fetches the art of `app`'s track, for an app that keeps it itself.
    pub(super) fn art_script(app: &App) -> String {
        let id = app.id;
        format!(
            /* i18n: not shown */ r#"if application id "{id}" is not running then return ""
tell application id "{id}"
	if (count of artworks of current track) is 0 then return ""
	return raw data of artwork 1 of current track
end tell"#
        )
    }

    /// The script that makes `app` do `what`.
    pub(super) fn command_script(app: &App, what: &str) -> String {
        let id = app.id;
        format!(r#"if application id "{id}" is running then tell application id "{id}" to {what}"#) // i18n: not shown
    }

    /// What `command` is in a player's words, for those a player takes.
    pub(super) fn player_words(command: MediaCommand) -> Option<String> {
        Some(match command {
            MediaCommand::PlayPause => "playpause".into(),
            MediaCommand::Play => "play".into(),
            MediaCommand::Pause => "pause".into(),
            MediaCommand::Next => "next track".into(), // i18n: not shown
            MediaCommand::Previous => "previous track".into(), // i18n: not shown
            MediaCommand::Seek(seconds) => format!("set player position to {seconds}"), // i18n: not shown
            MediaCommand::Volume(_) | MediaCommand::Mute(_) | MediaCommand::AppVolume(_) | MediaCommand::AppMute(_) => return None,
        })
    }

    /// A reading of `app`, with the link to its art if it tells one.
    pub(super) fn parse(app: &App, output: &str) -> Option<(Playing, Option<String>)> {
        let mut fields = output.trim_end_matches(['\r', '\n']).split(SEPARATOR);
        let state = fields.next()?;
        let title = fields.next()?.trim().to_string();
        if title.is_empty() {
            return None;
        }
        let artist = fields.next().unwrap_or_default().trim().to_string();
        let album = fields.next().unwrap_or_default().trim().to_string();
        let position = fields.next().and_then(|p| p.trim().parse::<u32>().ok());
        let duration = fields.next().and_then(|d| d.trim().parse::<u32>().ok()).filter(|d| *d > 0);
        let link = fields.next().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string);
        let media = Playing {
            title,
            artist,
            album,
            app: app.name.to_string(),
            playing: state == "playing",
            can_play_pause: true,
            can_previous: true,
            can_next: true,
            can_seek: duration.is_some(),
            position: duration.and(position).map(|p| p.min(duration.unwrap_or(u32::MAX))),
            duration,
            art: None,
            video: None,
            // macOS has no volume per app: the card's is the computer's, as before.
            sound: orbiters_n4n0_core::menu::AppSound::Unknown,
        };
        Some((media, link))
    }

    /// The bytes of a picture as `osascript` writes binary data: `«data tdtaFFD8…»`.
    pub(super) fn parse_data(output: &str) -> Option<Vec<u8>> {
        let hex = output.trim().strip_prefix("«data ")?.strip_suffix('»')?;
        let hex = hex.get(4..)?.as_bytes();
        if !hex.len().is_multiple_of(2) || hex.len() as u64 / 2 > ART_MAX_BYTES {
            return None;
        }
        let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        hex.chunks_exact(2).map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?)).collect()
    }

    /// Whether each player in `apps` is running, in one scan of the process table (by name and bundle path). No
    /// program is started for this and nothing is asked of the person.
    fn running_matching(apps: &[App]) -> Vec<bool> {
        extern "C" {
            fn proc_listallpids(buffer: *mut c_void, size: c_int) -> c_int;
            fn proc_name(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
            fn proc_pidpath(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
        }
        let mut found = vec![false; apps.len()];
        if apps.is_empty() {
            return found;
        }
        let bundle_ends: Vec<String> = apps.iter().map(|app| format!(".app/Contents/MacOS/{}", app.name)).collect();
        let mut pids = vec![0 as c_int; 4096];
        let size = (pids.len() * std::mem::size_of::<c_int>()) as c_int;
        // SAFETY: the buffers are as long as the sizes given, and the calls write within them and say how much.
        unsafe {
            let count = proc_listallpids(pids.as_mut_ptr().cast(), size);
            let mut name = [0u8; 64];
            let mut path = vec![0u8; 4096];
            for pid in pids.iter().take(count.max(0) as usize) {
                let length = proc_name(*pid, name.as_mut_ptr().cast(), name.len() as u32);
                if length <= 0 {
                    continue;
                }
                let proc_bytes = &name[..length as usize];
                let mut path_len: Option<usize> = None;
                for (i, app) in apps.iter().enumerate() {
                    if found[i] || proc_bytes != app.name.as_bytes() {
                        continue;
                    }
                    let plen = *path_len.get_or_insert_with(|| {
                        let l = proc_pidpath(*pid, path.as_mut_ptr().cast(), path.len() as u32);
                        l.max(0) as usize
                    });
                    if plen > 0 && path[..plen].ends_with(bundle_ends[i].as_bytes()) {
                        found[i] = true;
                    }
                }
                if found.iter().all(|&f| f) {
                    break;
                }
            }
        }
        found
    }

    /// Whether a player's program is running, by its name and where it is in its bundle. No program is started for this
    /// and nothing is asked of the person.
    fn running(app: &App) -> bool {
        running_matching(std::slice::from_ref(app))[0]
    }

    /// Subscribes to Music's and Spotify's distributed notifications on a private `NSOperationQueue` so `notify_gen`
    /// advances immediately whenever playback state changes, without needing a run loop on the media thread.
    struct DistributedObservers {
        queue: Retained<AnyObject>,
        tokens: Vec<Retained<AnyObject>>,
    }

    // SAFETY: `NSDistributedNotificationCenter` observer tokens and `NSOperationQueue` are thread-safe to retain and
    // pass to `removeObserver:` on drop.
    unsafe impl Send for DistributedObservers {}

    impl DistributedObservers {
        fn start(notify_gen: Arc<AtomicU64>) -> Self {
            autoreleasepool(|_| {
                // SAFETY: Cocoa class queries and thread-safe `NSDistributedNotificationCenter` observer registration.
                unsafe {
                    let center: *mut AnyObject = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
                    let queue: Retained<AnyObject> = msg_send![class!(NSOperationQueue), new];
                    let mut tokens = Vec::with_capacity(NOTIFICATIONS.len());
                    if !center.is_null() {
                        for name in NOTIFICATIONS {
                            let notify_gen = Arc::clone(&notify_gen);
                            let ns_name = NSString::from_str(name);
                            let block = RcBlock::new(move |_note: *mut AnyObject| {
                                notify_gen.fetch_add(1, Ordering::Relaxed);
                            });
                            let token: Option<Retained<AnyObject>> = msg_send![
                                center,
                                addObserverForName: &*ns_name,
                                object: std::ptr::null::<AnyObject>(),
                                queue: &*queue,
                                usingBlock: &*block
                            ];
                            if let Some(token) = token {
                                tokens.push(token);
                            }
                        }
                    }
                    Self { queue, tokens }
                }
            })
        }
    }

    impl Drop for DistributedObservers {
        fn drop(&mut self) {
            autoreleasepool(|_| {
                // SAFETY: removing tokens previously registered on the default distributed notification center.
                unsafe {
                    let center: *mut AnyObject = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
                    if !center.is_null() {
                        for token in self.tokens.drain(..) {
                            let _: () = msg_send![center, removeObserver: &*token];
                        }
                    }
                    let _: () = msg_send![&*self.queue, cancelAllOperations];
                }
            });
        }
    }

    /// What `osascript` answered, on a thread of its own: a first Apple event may wait a while for the person, and
    /// `osascript` ends by itself after its two minutes.
    fn ask(script: String) -> mpsc::Receiver<std::io::Result<Output>> {
        let (tx, rx) = mpsc::channel();
        use orbiters_core::app_log::OrLog as _;
        std::thread::Builder::new().name("media-script".into()).spawn(move || {
            let _ = tx.send(Command::new("/usr/bin/osascript").arg("-e").arg(script).stdin(Stdio::null()).output());
        }).or_log("a thread could not be started");
        rx
    }

    /// What became of a question to a player.
    enum Answer {
        Text(String),
        /// macOS refuses this app the player, or the person did.
        Refused,
        /// It failed or has not answered yet: said nothing about the player.
        Nothing,
    }

    fn answer(app: &App, output: std::io::Result<Output>, said: &mut bool) -> Answer {
        let output = match output {
            Ok(output) => output,
            Err(e) => {
                if !std::mem::replace(said, true) {
                    log_warn!("media: {}: osascript: {e}", app.name, e = e);
                }
                return Answer::Nothing;
            }
        };
        if output.status.success() {
            return Answer::Text(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let error = String::from_utf8_lossy(&output.stderr);
        // errAEEventNotPermitted: the person's answer, quietly respected.
        if error.contains("-1743") {
            return Answer::Refused;
        }
        // The player quit meanwhile, or has no track (`-600`, `-1728`): nothing to say. Anything else once.
        if !error.contains("-600") && !error.contains("-1728") && !std::mem::replace(said, true) {
            log_warn!("media: {}: {}", app.name, error.trim());
        }
        Answer::Nothing
    }

    /// Cached stopped or paused reading of one player, reused until `IDLE_RECHECK` elapses or a distributed
    /// notification changes `notify_gen`.
    struct IdleCache {
        at: Instant,
        notify_gen: u64,
        reading: Option<(Playing, Option<String>)>,
    }

    impl IdleCache {
        fn fresh(&self, now: Instant, notify_gen: u64) -> bool {
            self.notify_gen == notify_gen && now.saturating_duration_since(self.at) < IDLE_RECHECK
        }
    }

    /// What is known of one player.
    #[derive(Default)]
    struct Player {
        /// A reading still on its way, and the notification generation when it was sent.
        waiting: Option<(mpsc::Receiver<std::io::Result<Output>>, u64)>,
        refused_until: Option<Instant>,
        /// Last stopped or paused reading, to avoid spawning `osascript` every second while idle.
        idle_cache: Option<IdleCache>,
        /// An unexpected error of this player was said already.
        said: bool,
    }

    pub struct Media {
        players: [Player; APPS.len()],
        /// The player shown last: commands go to it.
        current: Option<usize>,
        reads: u32,
        /// What the last art was read for (the same song keeps its art), and how many times it was asked for.
        art_for: Option<(String, String, String)>,
        art_tries: u8,
        /// Bumped by Music's and Spotify's distributed notifications.
        notify_gen: Arc<AtomicU64>,
        _observers: DistributedObservers,
    }

    impl Media {
        pub fn new() -> Self {
            let notify_gen = Arc::new(AtomicU64::new(0));
            let _observers = DistributedObservers::start(Arc::clone(&notify_gen));
            Self { players: Default::default(), current: None, reads: 0, art_for: None, art_tries: 0, notify_gen, _observers }
        }

        /// What `index` plays, unless it is not running, refused, stopped or has not answered yet.
        fn read_player(&mut self, index: usize, is_running: bool) -> Option<(Playing, Option<String>)> {
            let app = &APPS[index];
            let player = &mut self.players[index];
            let now = Instant::now();
            if player.refused_until.is_some_and(|t| now < t) {
                return None;
            }
            player.refused_until = None;
            if player.waiting.is_none() {
                if !is_running {
                    player.idle_cache = None;
                    return None;
                }
                let gen_now = self.notify_gen.load(Ordering::Relaxed);
                if let Some(cache) = player.idle_cache.as_ref().filter(|c| c.fresh(now, gen_now)) {
                    return cache.reading.clone();
                }
                player.waiting = Some((ask(read_script(app)), gen_now));
            }
            let output = match player.waiting.as_ref()?.0.recv_timeout(ANSWER_WAIT) {
                Ok(output) => output,
                Err(mpsc::RecvTimeoutError::Timeout) => return None,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    player.waiting = None;
                    return None;
                }
            };
            let sent_gen = player.waiting.take().map_or(0, |(_, g)| g);
            match answer(app, output, &mut player.said) {
                Answer::Text(text) => {
                    let parsed = parse(app, &text);
                    if parsed.as_ref().is_none_or(|(m, _)| !m.playing) {
                        player.idle_cache = Some(IdleCache { at: Instant::now(), notify_gen: sent_gen, reading: parsed.clone() });
                    } else {
                        player.idle_cache = None;
                    }
                    parsed
                }
                Answer::Refused => {
                    player.idle_cache = None;
                    player.refused_until = Some(Instant::now() + REFUSED_FOR);
                    None
                }
                Answer::Nothing => {
                    player.idle_cache = Some(IdleCache { at: Instant::now(), notify_gen: sent_gen, reading: None });
                    None
                }
            }
        }

        /// The art's bytes (JPEG or PNG), when the player gives some.
        fn fetch_art(&mut self, index: usize, link: Option<&str>) -> Option<Vec<u8>> {
            if APPS[index].art_link {
                // The player's own address, kept to its own secure scheme.
                let link = link?.replacen("http://", "https://", 1);
                let agent = orbiters_core::http_agent(Some(Duration::from_secs(3)), Some(COMMAND_WAIT));
                let mut body = agent.get(&link).call().ok()?.into_body();
                return body.with_config().limit(ART_MAX_BYTES).read_to_vec().ok();
            }
            let output = ask(art_script(&APPS[index])).recv_timeout(COMMAND_WAIT).ok()?;
            match answer(&APPS[index], output, &mut self.players[index].said) {
                Answer::Text(text) => parse_data(&text),
                _ => None,
            }
        }

        /// What plays now, the volume and the art (read again only for another song). The player that plays comes
        /// first, then the one shown last.
        fn read_now(&mut self, previous: &Reading) -> Reading {
            let volume = ca::output_volume().map(|(level, muted)| Volume { percent: (level * 100.0).round().clamp(0.0, 100.0) as u8, muted });
            self.reads = self.reads.wrapping_add(1);
            let running_now = running_matching(&APPS);
            let mut found: Option<(usize, Playing, Option<String>)> = None;
            let shown_first = self.current.into_iter().chain((0..APPS.len()).filter(|i| Some(*i) != self.current)).collect::<Vec<_>>();
            for index in shown_first {
                if found.as_ref().is_some_and(|(_, m, _)| m.playing) && !self.reads.is_multiple_of(OTHER_EVERY) {
                    break;
                }
                if let Some((media, link)) = self.read_player(index, running_now[index]) {
                    if found.as_ref().is_none_or(|(_, m, _)| media.playing && !m.playing) {
                        found = Some((index, media, link));
                    }
                }
            }
            let Some((index, media, link)) = found else {
                // A player that has not answered yet keeps what it last said (the answer that comes will tell).
                if self.current.is_some_and(|i| self.players[i].waiting.is_some()) {
                    return Reading { media: previous.media.clone(), volume, art: previous.art.clone() };
                }
                self.current = None;
                self.art_for = None;
                return Reading { media: None, volume, art: None };
            };
            self.current = Some(index);
            let key = Some((media.title.clone(), media.artist.clone(), media.album.clone()));
            let changed = key != self.art_for;
            if changed {
                self.art_for = key;
                self.art_tries = 0;
            }
            let art_now = if !changed && previous.art.is_some() {
                previous.art.clone()
            } else if self.art_tries < ART_TRIES {
                self.art_tries += 1;
                self.fetch_art(index, link.as_deref()).and_then(|bytes| art(&media, &bytes))
            } else {
                None
            };
            let media = Playing { art: art_now.as_ref().map(|a| a.key.clone()), ..media };
            Reading { media: Some(media), volume, art: art_now }
        }
    }

    impl MediaBackend for Media {
        fn run(&mut self, command: MediaCommand) -> Result<(), String> {
            match command {
                MediaCommand::Volume(percent) => {
                    ca::set_output_mute(false)?;
                    ca::set_output_volume(percent.min(100) as f32 / 100.0)
                }
                MediaCommand::Mute(muted) => ca::set_output_mute(muted),
                _ => {
                    let (Some(index), Some(words)) = (self.current, player_words(command)) else { return Ok(()) };
                    let app = &APPS[index];
                    if self.players[index].refused_until.is_some() || !running(app) {
                        return Ok(());
                    }
                    self.players[index].idle_cache = None;
                    let Ok(output) = ask(command_script(app, &words)).recv_timeout(COMMAND_WAIT) else {
                        return Err(format!("{} did not answer", app.name)); // i18n: not shown (a refused command is only logged by the media thread)
                    };
                    match answer(app, output, &mut self.players[index].said) {
                        Answer::Refused => self.players[index].refused_until = Some(Instant::now() + REFUSED_FOR),
                        Answer::Text(_) | Answer::Nothing => {}
                    }
                    Ok(())
                }
            }
        }

        fn read(&mut self, previous: &Reading) -> Reading {
            self.read_now(previous)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_reading_becomes_what_plays() {
            let (m, link) = parse(&APPS[0], "playing\u{1f}Song\u{1f}Singer\u{1f}Album\u{1f}12\u{1f}200\u{1f}\n").unwrap();
            assert_eq!((m.title.as_str(), m.artist.as_str(), m.album.as_str(), m.app.as_str()), ("Song", "Singer", "Album", "Music"));
            assert!(m.playing && m.can_seek && m.can_play_pause && m.can_next && m.can_previous);
            assert_eq!((m.position, m.duration, link), (Some(12), Some(200), None));
            // Paused, with a link to its art; a stream without a length cannot be moved in.
            let (m, link) = parse(&APPS[1], "paused\u{1f}Song\u{1f}\u{1f}\u{1f}3\u{1f}0\u{1f}https://i.scdn.co/image/ab\n").unwrap();
            assert!(!m.playing && !m.can_seek);
            assert_eq!((m.position, m.duration, m.artist.as_str()), (None, None, ""));
            assert_eq!(link.as_deref(), Some("https://i.scdn.co/image/ab"));
            // A position beyond the end stays at the end.
            assert_eq!(parse(&APPS[0], "playing\u{1f}Song\u{1f}\u{1f}\u{1f}300\u{1f}200\u{1f}").unwrap().0.position, Some(200));
        }

        #[test]
        fn a_stopped_player_or_no_title_shows_nothing() {
            assert!(parse(&APPS[0], "\n").is_none());
            assert!(parse(&APPS[0], "").is_none());
            assert!(parse(&APPS[0], "playing\u{1f} \u{1f}a\u{1f}b\u{1f}1\u{1f}2\u{1f}").is_none());
        }

        #[test]
        fn binary_data_reads_back() {
            assert_eq!(parse_data("«data tdtaFFD8FF00»\n"), Some(vec![0xff, 0xd8, 0xff, 0x00]));
            assert_eq!(parse_data("«data JPEGffd8»"), Some(vec![0xff, 0xd8]));
            assert_eq!(parse_data("«data tdtaFFD»"), None);
            assert_eq!(parse_data("«data tdtaZZ»"), None);
            assert_eq!(parse_data(""), None);
            assert_eq!(parse_data("not data"), None);
        }

        #[test]
        fn commands_say_what_players_understand() {
            assert_eq!(player_words(MediaCommand::Seek(42)).as_deref(), Some("set player position to 42"));
            assert_eq!(player_words(MediaCommand::Next).as_deref(), Some("next track"));
            assert_eq!(player_words(MediaCommand::Volume(3)), None);
            assert_eq!(
                command_script(&APPS[1], "pause"),
                r#"if application id "com.spotify.client" is running then tell application id "com.spotify.client" to pause"#
            );
        }

        #[test]
        fn a_refusal_is_quiet_and_other_failures_are_said_once() {
            use std::os::unix::process::ExitStatusExt;
            let failed = |error: &str| Ok(Output { status: std::process::ExitStatus::from_raw(1 << 8), stdout: Vec::new(), stderr: error.as_bytes().to_vec() });
            let mut said = false;
            assert!(matches!(answer(&APPS[0], failed("execution error: Not authorized to send Apple events to Music. (-1743)"), &mut said), Answer::Refused));
            assert!(!said);
            assert!(matches!(answer(&APPS[0], failed("execution error: Music got an error: Application isn't running. (-600)"), &mut said), Answer::Nothing));
            assert!(matches!(answer(&APPS[0], failed("Can't get current track. (-1728)"), &mut said), Answer::Nothing));
            assert!(!said);
            assert!(matches!(answer(&APPS[0], failed("something else"), &mut said), Answer::Nothing));
            assert!(said);
        }

        /// The scripts in the words of the player's own dictionary, read from its bundle: compiling starts nothing.
        #[test]
        fn the_scripts_compile_and_start_nothing() {
            let dir = std::env::temp_dir().join(format!("orbiters-media-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let installed = |app: &App| match app.name {
                "Music" => std::path::Path::new("/System/Applications/Music.app").is_dir(),
                _ => std::path::Path::new("/Applications/Spotify.app").is_dir(),
            };
            for app in APPS.iter().filter(|a| installed(a)) {
                let was_running = running(app);
                let mut scripts =
                    vec![read_script(app), command_script(app, "playpause"), command_script(app, "next track"), command_script(app, "previous track")];
                scripts.push(command_script(app, "set player position to 42"));
                if !app.art_link {
                    scripts.push(art_script(app));
                }
                for script in scripts {
                    let out = Command::new("/usr/bin/osacompile").arg("-o").arg(dir.join("s.scpt")).arg("-e").arg(&script).output().unwrap();
                    assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
                }
                assert_eq!(running(app), was_running, "{} was not started", app.name);
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// What `osascript` itself writes reads back as these parsers expect: a reading's fields joined as the read script
        /// joins them (a real number cut to whole seconds, a missing value empty), and binary data. No player is asked.
        #[test]
        fn what_osascript_writes_is_what_is_parsed() {
            let run = |script: &str| {
                let out = Command::new("/usr/bin/osascript").arg("-e").arg(script).output().unwrap();
                assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
                String::from_utf8(out.stdout).unwrap()
            };
            let reading = run(r#"on field(v)
	if v is missing value then return ""
	return v as text
end field
set separator to character id 31
return "playing" & separator & my field("Sóng “x”") & separator & my field(missing value) & separator & my field("Album") & separator & (12.7 div 1) & separator & (215.6 div 1) & separator & """#);
            let (media, link) = parse(&APPS[0], &reading).unwrap();
            assert_eq!((media.title.as_str(), media.artist.as_str(), media.album.as_str()), ("Sóng “x”", "", "Album"));
            assert_eq!((media.playing, media.position, media.duration, link), (true, Some(12), Some(215), None));
            assert_eq!(parse_data(&run("return «data tdtaFFD8FF00»")), Some(vec![0xff, 0xd8, 0xff, 0x00]));
        }

        /// What a player that is not running gets: nothing is started for it.
        #[test]
        fn no_process_of_that_name_is_no_player() {
            let nobody = App { id: "cc.orbiters.no-such-player", name: "OrbitersNoSuchPlayer", length_per_second: 1, art_link: false };
            assert!(!running(&nobody));
            assert_eq!(running_matching(&[nobody]), vec![false]);
        }

        #[test]
        fn idle_cache_reuses_until_notification_or_window() {
            let t0 = Instant::now();
            let cache = IdleCache { at: t0, notify_gen: 7, reading: None };
            assert!(cache.fresh(t0 + Duration::from_secs(1), 7), "reused while quiet");
            assert!(!cache.fresh(t0 + Duration::from_secs(1), 8), "invalidated by a distributed notification");
            assert!(!cache.fresh(t0 + IDLE_RECHECK, 7), "refreshed after IDLE_RECHECK");
        }
    }
}

#[cfg(target_os = "linux")]
#[path = "linux/media.rs"]
mod platform;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Night3, verifier point 5: a sound whose process number was given again to another program (another start
    /// time) is not the player's any more: the list is read again before a volume or a mute is sent.
    #[test]
    fn a_process_is_its_number_and_when_it_started() {
        use orbiters_n4n0::media::app_sound::Process;
        let player = Process { pid: 40, parent: 1, exe: "Spotify.exe".into(), started: Some(1_000), package: None };
        let list = vec![player];
        assert!(processes_still_hold(&[40, 0], &list, |_| Some(1_000)), "the same process");
        assert!(!processes_still_hold(&[40], &list, |_| Some(2_000)), "its number given to another program");
        assert!(!processes_still_hold(&[41], &list, |_| Some(1_000)), "a process not in the list");
        assert!(processes_still_hold(&[], &list, |_| None), "no sound");
    }

    /// What this computer plays now (`cargo test -p orbiters-desktop media -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn reads_this_computer() {
        let reading = watcher().fresh(Duration::from_secs(5));
        println!("media: {:?}", reading.media);
        println!("volume: {:?}", reading.volume);
        println!("art: {:?}", reading.art.as_ref().map(|a| (&a.key, a.rgb.width, a.rgb.height)));
        assert!(reading.volume.is_some(), "this computer has speakers");
        // A YouTube video in a browser: found on YouTube within a few readings.
        if reading.media.as_ref().is_some_and(|m| orbiters_n4n0_core::youtube::worth_looking_up(&m.app, &m.title, &m.artist, &m.album)) {
            let found = (0..10).find_map(|_| watcher().fresh(Duration::from_secs(5)).media.and_then(|m| m.link()));
            println!("YouTube link found: {}", found.is_some());
        }
    }

    /// Night: what one reading of the music costs on this computer, and its parts (the window's `orbiters-media`
    /// thread used 93 of its 107 CPU-seconds with nothing playing). `cargo test -p orbiters-desktop
    /// what_a_media_reading_costs_here -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn what_a_media_reading_costs_here() {
        use orbiters_n4n0::media::app_sound::Mixer;
        use orbiters_n4n0::media::MediaBackend;
        let cpu = || {
            use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
            let (mut a, mut b, mut kernel, mut user) = Default::default();
            // SAFETY: this thread's own times.
            unsafe { GetThreadTimes(GetCurrentThread(), &mut a, &mut b, &mut kernel, &mut user).unwrap() };
            let ticks = |t: windows::Win32::Foundation::FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 10_000.0;
            ticks(kernel) + ticks(user)
        };
        let times = 20;
        let mut sessions = platform::Sessions::default();
        let t = cpu();
        for _ in 0..times {
            sessions.list_processes();
        }
        println!("list of the processes: {:.2} ms of CPU each", (cpu() - t) / times as f64);
        let t = cpu();
        for _ in 0..times {
            sessions.sounds();
        }
        println!("audio sessions: {:.2} ms of CPU each", (cpu() - t) / times as f64);
        let mut media = platform::Media::new();
        let mut previous = Reading::default();
        previous = media.read(&previous);
        let t = cpu();
        for _ in 0..times {
            previous = media.read(&previous);
        }
        println!("a whole reading (processes listed again only when needed): {:.2} ms of CPU each", (cpu() - t) / times as f64);
        println!("playing: {:?}", previous.media.as_ref().map(|m| (&m.app, m.playing, &m.sound)));
    }
}
