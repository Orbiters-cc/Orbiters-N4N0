//! The system's own notifications (batch 1130 K: a friend alert reaches the person with the window closed): on Windows a
//! toast under the app's own name, an AppUserModelID registered for this user as unpackaged apps register theirs
//! (`HKCU\Software\Classes\AppUserModelId\<id>`, its name and icon: no shortcut, no package). Where the system gives none
//! to this app yet (`orbiters_core::here::Here::system_notifications`), nothing is shown here and the caller says so. A Mac
//! shows them in its Notification Center as the app's own (UserNotifications, under the bundle's name and icon: Mac round 2,
//! batch 1202; the first one asks macOS's permission), Linux through `notify-send` where it is installed (batch 1201 C); a
//! refusal or a failure there falls back to the window's own notice, as everywhere (`show` says so with an error).
//! Tests never reach the system: what would be shown is kept for them to read.

use orbiters_core::app_log::{Fault, Plain};

/// This app's id for Windows' notifications.
pub const APP_ID: &str = "Orbiters.N4N0";

/// Whether this system shows them.
pub fn here() -> bool {
    orbiters_core::here::HERE.system_notifications
}

/// Whether the system's notifications reach the person now, for the window's notes: `Off` on a Mac where they are refused
/// in System Settings, or its question was never answered (macOS says the same of both), `Moved` on one that runs the app from where
/// it was downloaded, which gets no answer to give, `No` where this system or this program has none (a Mac's program outside its
/// application).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Yes,
    Off,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Moved,
    No,
}

/// A Mac: what the window says to somebody whose notifications do not come, and what to do about it. `None`: they come, or there are none.
pub fn mac_advice(reach: Reach) -> Option<&'static str> {
    use orbiters_i18n::tr;
    match reach {
        Reach::Off => Some(tr("macOS does not let N4N0 notify you yet. Answer its question in Notification Center, or allow Orbiters - N4N0 in System Settings › Notifications. Until then, N4N0 tells you in this window.")),
        Reach::Moved => Some(tr("N4N0 runs from where it was downloaded, and macOS does not let it notify you from there. Quit it, move it to the Applications folder and open it there. Until then, N4N0 tells you in this window.")),
        Reach::Yes | Reach::No => None,
    }
}

/// Whether a Mac runs the application at `path` from where it was downloaded: a disk image, or the hidden copy macOS makes of one
/// that was never moved.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn never_moved(path: &str) -> bool {
    path.starts_with("/Volumes/") || path.contains("/AppTranslocation/")
}

/// What macOS's refusal of a notification, or of the question itself, says: its error's domain is named, and a "not allowed" is the
/// person's own choice or one they have yet to make.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn refusal(domain: &str, code: i64) -> NotShown {
    match (domain, code) {
        ("UNErrorDomain", 1) => NotShown::chosen("macOS does not allow the app's notifications"), // i18n: not shown (the log)
        ("UNErrorDomain", _) => NotShown::failed("macOS did not take the notification, UNErrorDomain's number", Some(code)), // i18n: not shown (the log)
        ("NSCocoaErrorDomain", _) => NotShown::failed("macOS did not take the notification, NSCocoaErrorDomain's number", Some(code)), // i18n: not shown (the log)
        _ => NotShown::failed("macOS did not take the notification, another domain's number", Some(code)), // i18n: not shown (the log)
    }
}

/// What Windows' refusal of a notification says, by its number (winerror.h's `WPN_E_*`): its notification service is not there
/// (0x803E0105, "the notification platform is unavailable"), or the person, or whoever looks after
/// the computer, turned notifications off. States of the computer, not failures of the app's.
#[cfg_attr(not(any(test, windows)), allow(dead_code))]
fn windows_refusal(code: u32) -> NotShown {
    let state = match code {
        0x803E_0105 => "Windows' notification service is not there, its number", // i18n: not shown (the log)
        0x803E_0111 | 0x803E_0112 | 0x803E_0114 => "notifications are off in Windows, its number", // i18n: not shown (the log)
        _ => return NotShown::failed("Windows did not take it, its number", Some(i64::from(code))), // i18n: not shown (the log)
    };
    NotShown { why: Fault { what: state, code: Some(i64::from(code)) }, chosen: true }
}

/// What [`Reach`] is now. Elsewhere than on a Mac this is [`here`] alone; a Mac's last answer of Notification Center is
/// read again in the background, never waited for (a frame asks it).
pub fn reach() -> Reach {
    if !here() {
        return Reach::No;
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        mac::reach()
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        Reach::Yes
    }
}

/// What macOS says of this app's notifications, in words of ours (pure: tested everywhere).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
enum Allowed {
    /// Never asked yet: the first notification asks.
    NotAsked,
    Refused,
    /// Allowed, quietly or not; `shown` is false when its settings put it nowhere (no banner, no Notification Center).
    Yes { shown: bool },
}

/// macOS's question in this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
enum Question {
    NotPut,
    /// On screen, or in Notification Center: nobody answered yet. (macOS says "refused" until somebody does.)
    Waits,
    Answered,
    /// macOS did not put it: asking again changes nothing in this run.
    Failed,
}

/// What a notification does with that answer: shown, or the window's notice instead (the reason, for the log), and
/// whether macOS is to be asked now (once a run).
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn verdict(allowed: Allowed, question: Question) -> (Result<(), &'static str>, bool) {
    match (allowed, question) {
        (Allowed::Yes { shown: true }, _) => (Ok(()), false),
        (Allowed::Yes { shown: false }, _) => (Err("Orbiters - N4N0's notifications show nowhere in System Settings, Notifications"), false), // i18n: not shown (the log)
        (Allowed::NotAsked, Question::NotPut) => (Err("macOS is asking whether Orbiters - N4N0 may notify; this one is told in the window"), true), // i18n: not shown (the log)
        (Allowed::NotAsked | Allowed::Refused, Question::Waits) => (Err("macOS's question whether Orbiters - N4N0 may notify was not answered yet"), false), // i18n: not shown (the log)
        (Allowed::NotAsked, _) => (Err("macOS did not ask whether Orbiters - N4N0 may notify"), false), // i18n: not shown (the log)
        (Allowed::Refused, _) => (Err("notifications of Orbiters - N4N0 are off in System Settings, Notifications"), false), // i18n: not shown (the log)
    }
}

#[cfg(test)]
static FAILS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Tests: a notification whose title holds `key` fails as a refused one does (the sink is the process's).
#[cfg(test)]
pub fn fail_for(key: &str) {
    FAILS.lock().unwrap().push(key.to_string());
}

#[cfg(test)]
static SHOWN: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// What tests would have had shown whose title says `what`, taken: tests run side by side, each with its own words.
#[cfg(test)]
pub fn take_shown_of(what: &str) -> Vec<(String, String)> {
    SHOWN.lock().unwrap().extract_if(.., |(title, _)| title.contains(what)).collect()
}

/// Tests: the page and the "sound played already" of each [`told_on`], by its title.
#[cfg(test)]
static ROUTED: std::sync::Mutex<Vec<(String, String, bool)>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub fn take_routed_of(what: &str) -> Vec<(String, String, bool)> {
    ROUTED.lock().unwrap().extract_if(.., |(title, ..)| title.contains(what)).collect()
}

/// Why a notification was not shown, in words the log keeps (a `String`'s are left out of a report: 58938, 58965, 58973 and
/// 59130 said "not shown (…)" and nothing of why).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotShown {
    pub why: Fault,
    /// The person turned the app's notifications off or has yet to answer the system, or the system gives none on this computer:
    /// nothing of the app's failed.
    pub chosen: bool,
}

impl NotShown {
    fn chosen(why: &'static str) -> Self {
        Self { why: Fault { what: why, code: None }, chosen: true }
    }

    fn failed(why: &'static str, code: Option<i64>) -> Self {
        Self { why: Fault { what: why, code }, chosen: false }
    }
}

impl std::fmt::Display for NotShown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.why, f)
    }
}

impl Plain for NotShown {
    fn plain(&self) -> String {
        self.why.plain()
    }
}

/// `title` over `body` as the system's notification, for `who`: whether it was shown. When not, the log says why, as a report
/// only when something failed; the caller tells it in the window.
pub fn told(who: &'static str, title: &str, body: &str) -> bool {
    here() && said(who, show(title, body))
}

/// [`told`], a click on it opening the window on `route` where the system says which one was clicked (a Mac: a flow's question has no
/// other way to its answer there). `sounded`: the app's own sound played already, and a Mac's does not play over it.
pub fn told_on(who: &'static str, title: &str, body: &str, route: &str, sounded: bool) -> bool {
    #[cfg(test)]
    ROUTED.lock().unwrap().push((title.to_string(), route.to_string(), sounded));
    #[cfg(all(target_os = "macos", not(test)))]
    let shown = || out(|| mac::post(title, body, !sounded, Some(route)));
    #[cfg(not(all(target_os = "macos", not(test))))]
    let shown = || {
        let _ = (route, sounded);
        show(title, body)
    };
    here() && said(who, shown())
}

/// Whether it was shown; when not, the log says why.
fn said(who: &'static str, shown: Result<(), NotShown>) -> bool {
    let who = orbiters_core::app_log::Word(who);
    match shown {
        Ok(()) => true,
        Err(e) if e.chosen => {
            orbiters_core::log_info!("{who}: the notification was not shown ({e})", who = who, e = e); // i18n: not shown (the log)
            false
        }
        Err(e) => {
            orbiters_core::log_warn!("{who}: the notification was not shown ({e})", who = who, e = e); // i18n: not shown (the log)
            false
        }
    }
}

/// The one way out to the person's own notifications, whatever asks and on every system: never for an app that is not theirs (a sandboxed
/// one, a harness's, a test's). A sandbox's own troubles were in the person's list as their app's (31 December 2026).
#[cfg_attr(test, allow(dead_code))]
fn out(post: impl FnOnce() -> Result<(), NotShown>) -> Result<(), NotShown> {
    let_out(crate::children::sandboxed(), post)
}

fn let_out(of_its_own: bool, post: impl FnOnce() -> Result<(), NotShown>) -> Result<(), NotShown> {
    if of_its_own {
        return Err(NotShown::chosen("an app in folders of its own shows the person none")); // i18n: not shown (the log)
    }
    post()
}

#[cfg(all(target_os = "linux", not(test)))]
fn notify_send(title: &str, body: &str) -> Result<(), NotShown> {
    let status = std::process::Command::new("notify-send").arg("--app-name=Orbiters - N4N0").arg("--").arg(title).arg(body).status().map_err(|e| NotShown::failed("notify-send did not start", e.raw_os_error().map(i64::from)))?; // i18n: not shown (a command)
    if status.success() { Ok(()) } else { Err(NotShown::failed("notify-send ended with", status.code().map(i64::from))) } // i18n: not shown (the log)
}

/// `title` over `body`, as a notification of the system's.
pub fn show(title: &str, body: &str) -> Result<(), NotShown> {
    #[cfg(test)]
    {
        if FAILS.lock().unwrap().iter().any(|k| title.contains(k.as_str())) {
            return Err(NotShown::failed("refused (a test)", None)); // i18n: not shown (a test)
        }
        SHOWN.lock().unwrap().push((title.to_string(), body.to_string()));
        Ok(())
    }
    #[cfg(all(windows, not(test)))]
    {
        out(|| win::show(title, body))
    }
    // macOS: Notification Center, as the app's own (UserNotifications).
    #[cfg(all(target_os = "macos", not(test)))]
    {
        out(|| mac::show(title, body))
    }
    // Linux: the desktop's notifications through `notify-send` (libnotify), where it is installed; else the window's.
    #[cfg(all(target_os = "linux", not(test)))]
    {
        out(|| notify_send(title, body))
    }
    #[cfg(all(not(any(windows, target_os = "macos", target_os = "linux")), not(test)))]
    {
        let _ = (title, body);
        Err(NotShown::failed("this system shows no notifications of the app yet", None)) // i18n: not shown (the log)
    }
}

/// A Mac: where a click on a notice shown by [`show_routed`] takes the person (the service's: its window, on that page).
#[cfg(target_os = "macos")]
pub fn route_clicks(open: std::sync::Arc<dyn Fn(String) + Send + Sync>) {
    #[cfg(not(test))]
    mac::route_clicks(open);
    #[cfg(test)]
    let _ = open;
}

/// `title` over `body` as the system's notification with no sound of the system's (the app's own already played), a click on
/// it opening the window on `route` where the system says which one was clicked (a Mac; elsewhere [`show`]).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn show_routed(title: &str, body: &str, route: &str) -> Result<(), NotShown> {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        out(|| mac::post(title, body, false, Some(route)))
    }
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        let _ = route;
        show(title, body)
    }
}

/// `text` inside an XML element.
#[cfg_attr(not(windows), allow(dead_code))]
fn escaped(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

/// The toast's XML: its title, its line.
#[cfg_attr(not(windows), allow(dead_code))]
fn toast_xml(title: &str, body: &str) -> String {
    format!(r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#, escaped(title), escaped(body))
}

/// A Mac's Notification Center (Mac round 2, batch 1202): the app's own notifications, under the bundle's name and icon. Only a
/// program inside its application has them (`cargo run`'s has no bundle, and UserNotifications throws there: never asked).
/// macOS is asked once a run, at the first notification and never at the start; its settings are read at each one. The service
/// sets the delegate when it starts (`mac.rs`): a notification shows while the app is in front, and a click opens the window.
#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))]
pub mod mac {
    use orbiters_core::locks::Locked;
    use super::{never_moved, refusal, verdict, Allowed, NotShown, Question, Reach};
    use block2::{DynBlock, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AllocAnyThread};
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions, UNNotificationRequest,
        UNNotificationResponse, UNNotificationSetting, UNNotificationSettings, UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;

    /// macOS answers at once; past this, the window's notice is used.
    const ANSWER_WITHIN: Duration = Duration::from_secs(3);

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "OrbitersNoticeDelegate"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            /// The app in front still shows it (a banner, and in the list).
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(&self, _: &UNUserNotificationCenter, _: &UNNotification, done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
                done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
            }

            /// A click on one: the window, in front.
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(&self, _: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
                let id = response.notification().request().identifier().to_string();
                match (route_of(&id), ON_ROUTE.get()) {
                    (Some(route), Some(open)) => open(route),
                    _ => {
                        if let Some(open) = ON_CLICK.get() {
                            open();
                        }
                    }
                }
                done.call(());
            }
        }
    );

    impl Delegate {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY: NSObject's init on a freshly allocated object of this class.
            unsafe { msg_send![super(this), init] }
        }
    }

    /// Whether this program runs inside an application with a bundle identifier: UserNotifications needs one.
    fn bundled() -> bool {
        NSBundle::mainBundle().bundleIdentifier().is_some_and(|id| !id.to_string().is_empty())
    }

    /// The app's notification center, its delegate set once a run; `None` outside an application.
    fn center() -> Option<Retained<UNUserNotificationCenter>> {
        if !bundled() {
            return None;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        static DELEGATE: std::sync::Once = std::sync::Once::new();
        DELEGATE.call_once(|| {
            let delegate = Delegate::new();
            center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            // The center holds it weakly: kept for the life of the process.
            std::mem::forget(delegate);
        });
        Some(center)
    }

    /// What a click on one does (the service's: its window, in front).
    static ON_CLICK: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

    /// The service's start: the delegate, so that a click on one shown before (or while the window is in front) is heard,
    /// and `on_click` called. Nothing is asked of the person here.
    pub fn install(on_click: fn()) {
        let _ = ON_CLICK.set(on_click);
        let _ = center();
    }

    fn allowed_of(s: &UNNotificationSettings) -> Allowed {
        let status = s.authorizationStatus();
        if status == UNAuthorizationStatus::NotDetermined {
            Allowed::NotAsked
        } else if status == UNAuthorizationStatus::Denied {
            Allowed::Refused
        } else {
            Allowed::Yes { shown: s.alertSetting() == UNNotificationSetting::Enabled || s.notificationCenterSetting() == UNNotificationSetting::Enabled }
        }
    }

    /// What macOS says now (waits for its answer, a short while).
    fn settings(center: &UNUserNotificationCenter) -> Result<Allowed, NotShown> {
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |s: NonNull<UNNotificationSettings>| {
            // SAFETY: the settings macOS passes live for the call.
            let _ = tx.send(allowed_of(unsafe { s.as_ref() }));
        });
        center.getNotificationSettingsWithCompletionHandler(&done);
        match (rx.recv_timeout(ANSWER_WITHIN), LAST.load(Ordering::SeqCst)) {
            (Ok(allowed), _) => {
                remember(Some(allowed));
                Ok(allowed)
            }
            // A Mac that is busy (just started, just awake): what it said before holds, and the notification waits with it.
            (Err(_), 3) => Ok(Allowed::Yes { shown: true }),
            (Err(_), _) => Err(NotShown::failed("macOS did not say whether the app may notify", None)), // i18n: not shown (the log)
        }
    }

    /// An error's domain and code, nothing of its text.
    fn named(e: Option<&NSError>) -> Option<String> {
        e.map(|e| format!("{} {}", e.domain(), e.code()))
    }

    static QUESTION: Mutex<Question> = Mutex::new(Question::NotPut);

    /// macOS's question, asked (its answer is the person's; the next notification reads it).
    fn ask(center: &UNUserNotificationCenter) {
        let done = RcBlock::new(|granted: objc2::runtime::Bool, e: *mut NSError| {
            // SAFETY: the error, if any, lives for the call.
            let e = unsafe { e.as_ref() };
            *QUESTION.locked() = if e.is_some() { Question::Failed } else { Question::Answered };
            let e = named(e);
            orbiters_core::log_info!("notifications: macOS's permission answered: allowed {granted}, {e}", granted = granted.as_bool(), e = e.unwrap_or_else(|| "no error".into())); // i18n: not shown (the log)
            remember(None);
        });
        center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &done);
    }

    /// Where a click on a notice with a page opens it (the service's: the window, on that page).
    static ON_ROUTE: std::sync::OnceLock<std::sync::Arc<dyn Fn(String) + Send + Sync>> = std::sync::OnceLock::new();
    /// The pages of the last notices shown, by their identifiers (a click on an older one, or one of a run before, opens the
    /// window as it is).
    static ROUTES: std::sync::Mutex<std::collections::VecDeque<(String, String)>> = std::sync::Mutex::new(std::collections::VecDeque::new());
    const ROUTES_KEPT: usize = 64;

    pub fn route_clicks(open: std::sync::Arc<dyn Fn(String) + Send + Sync>) {
        let _ = ON_ROUTE.set(open);
    }

    fn route_of(id: &str) -> Option<String> {
        ROUTES.locked().iter().find(|(i, _)| i == id).map(|(_, r)| r.clone())
    }

    pub fn show(title: &str, body: &str) -> Result<(), NotShown> {
        post(title, body, true, None)
    }

    /// One notification: with macOS's sound or none, and the page a click on it opens.
    pub fn post(title: &str, body: &str, sound: bool, route: Option<&str>) -> Result<(), NotShown> {
        let center = center().ok_or(NotShown::chosen("this program runs outside its application, and macOS gives notifications to applications only"))?; // i18n: not shown (the log)
        let allowed = settings(&center)?;
        let (allowed, ask_now) = {
            let mut question = QUESTION.locked();
            let (allowed, ask_now) = verdict(allowed, *question);
            if ask_now {
                *question = Question::Waits;
            }
            (allowed, ask_now)
        };
        if ask_now {
            ask(&center);
        }
        allowed.map_err(NotShown::chosen)?;
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        if sound {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = format!("orbiters-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)); // i18n: not shown (an identifier)
        if let Some(route) = route.filter(|r| !r.is_empty()) {
            let mut routes = ROUTES.locked();
            routes.push_back((id.clone(), route.to_string()));
            while routes.len() > ROUTES_KEPT {
                routes.pop_front();
            }
        }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&id), &content, None);
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |e: *mut NSError| {
            // SAFETY: the error, if any, lives for the call.
            let refused = unsafe { e.as_ref() }.map(|e| refusal(&e.domain().to_string(), e.code() as i64));
            // Nobody waits any more: the log has it.
            if let Err(mpsc::SendError(Some(why))) = tx.send(refused) {
                orbiters_core::log_info!("notifications: macOS refused one late ({why})", why = why); // i18n: not shown (the log)
            }
        });
        center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
        match rx.recv_timeout(ANSWER_WITHIN) {
            Ok(None) => Ok(()),
            Ok(Some(why)) => Err(why),
            // It has it and is busy: shown when it can be, never told a second time in the window.
            Err(_) => {
                orbiters_core::log_info!("notifications: macOS has one and did not say yet that it is shown"); // i18n: not shown (the log)
                Ok(())
            }
        }
    }

    /// The last answer, for the window's notes: 0 unknown, 1 not asked, 2 refused, 3 shown, 4 shown nowhere.
    static LAST: AtomicU8 = AtomicU8::new(0);
    /// When it was last asked for, in seconds of the process' clock (0: never).
    static READ_AT: AtomicU64 = AtomicU64::new(0);
    static READING: AtomicBool = AtomicBool::new(false);

    fn remember(allowed: Option<Allowed>) {
        let code = match allowed {
            None => 0,
            Some(Allowed::NotAsked) => 1,
            Some(Allowed::Refused) => 2,
            Some(Allowed::Yes { shown: true }) => 3,
            Some(Allowed::Yes { shown: false }) => 4,
        };
        LAST.store(code, Ordering::SeqCst);
        if code == 0 {
            READ_AT.store(0, Ordering::SeqCst);
        }
    }

    fn seconds() -> u64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs() + 1
    }

    /// The last answer, read again in the background every 10 s while it is asked for (the window's notes).
    pub fn reach() -> Reach {
        if !bundled() {
            return Reach::No;
        }
        let now = seconds();
        let at = READ_AT.load(Ordering::SeqCst);
        if (at == 0 || now.saturating_sub(at) >= 10) && !READING.swap(true, Ordering::SeqCst) {
            READ_AT.store(now, Ordering::SeqCst);
            let center = UNUserNotificationCenter::currentNotificationCenter();
            let done = RcBlock::new(|s: NonNull<UNNotificationSettings>| {
                // SAFETY: the settings macOS passes live for the call.
                remember(Some(allowed_of(unsafe { s.as_ref() })));
                READ_AT.store(seconds(), Ordering::SeqCst);
                READING.store(false, Ordering::SeqCst);
            });
            center.getNotificationSettingsWithCompletionHandler(&done);
        }
        match LAST.load(Ordering::SeqCst) {
            2 | 4 if never_moved(&NSBundle::mainBundle().bundlePath().to_string()) => Reach::Moved,
            2 | 4 => Reach::Off,
            _ => Reach::Yes,
        }
    }
}

/// Whether this run names the app in the person's registry: their own app alone. A capture of the interface, a sandboxed app or a
/// test keeps its icon in a folder that goes with it, and the person's notifications would point there (batch 1234).
#[cfg(windows)]
fn registers() -> bool {
    !crate::children::sandboxed()
}

#[cfg(all(windows, not(test)))]
mod win {
    use super::{NotShown, APP_ID};
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ};

    /// The app's id, with its name and icon, for this user: once a run (what a toast shows above its words).
    fn register() {
        static DONE: std::sync::Once = std::sync::Once::new();
        DONE.call_once(|| {
            if !super::registers() {
                return;
            }
            let icon = icon_file();
            let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
            let mut hkey = HKEY::default();
            let opened = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, windows::core::PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut hkey, None) };
            if opened.is_err() {
                orbiters_core::log_warn!("notifications: the app's name could not be registered ({opened:?})", opened = opened); // i18n: not shown (the log)
                return;
            }
            let set = |name: &str, value: &str| {
                let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
                unsafe { RegSetValueExW(hkey, &HSTRING::from(name), None, REG_SZ, Some(bytes)) }
            };
            let _ = set("DisplayName", "Orbiters - N4N0");
            if let Some(icon) = icon {
                let _ = set("IconUri", &icon.to_string_lossy());
            }
            let _ = unsafe { RegCloseKey(hkey) };
        });
    }

    /// The app's mark as a picture file, for the toast (written once beside the settings).
    fn icon_file() -> Option<std::path::PathBuf> {
        let path = orbiters_core::paths::config_dir().join("notification-icon.png");
        let icon: &[u8] = include_bytes!("../assets/128x128@2x.png");
        // Written again when the app's icon changed (batch 1213: an older copy kept the icon of before).
        if std::fs::read(&path).is_ok_and(|kept| kept == icon) {
            return Some(path);
        }
        std::fs::write(&path, icon).ok()?;
        Some(path)
    }

    pub fn show(title: &str, body: &str) -> Result<(), NotShown> {
        register();
        let shown = || -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(super::toast_xml(title, body)))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
        };
        shown().map_err(|e| super::windows_refusal(e.code().0 as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run in folders of its own (a test's here, given as the screenshot tool's are) leaves the person's registry alone.
    #[cfg(windows)]
    #[test]
    fn a_run_in_its_own_folders_names_no_app_in_the_registry() {
        assert!(orbiters_core::paths::roots().is_some(), "folders of its own (precondition)");
        assert!(!registers());
    }

    /// Three notifications of a sandboxed app were in the person's own list. Every call that shows one goes through the one door, and the
    /// door is shut for an app that is not theirs.
    #[test]
    fn an_app_in_folders_of_its_own_never_shows_the_person_a_notification() {
        assert!(crate::children::sandboxed(), "as a sandboxed app, a screenshot's and this test are (precondition)");
        assert!(out(|| panic!("it got out")).is_err_and(|e| e.chosen), "and it is no fault");
        assert!(let_out(false, || Ok(())).is_ok(), "the person's own app shows them");
        for call in ["win::show(", "mac::show(", "mac::post(", "notify_send("] {
            let beside = |line: &&str| line.contains(call) && !line.contains("fn ") && !line.contains('"') && !line.contains(&format!("out(|| {call}"));
            assert_eq!(include_str!("system_notice.rs").lines().find(beside), None);
        }
    }

    /// Why one was not shown is in the log's own words, a report's too; the person's own choice is no report.
    #[test]
    fn why_a_notification_was_not_shown_is_kept_by_the_log() {
        assert_eq!(NotShown::failed("Windows did not take it, its number", Some(2_147_944_453)).plain(), "Windows did not take it, its number 2147944453");
        for asked in [Allowed::Refused, Allowed::NotAsked, Allowed::Yes { shown: false }] {
            let why = verdict(asked, Question::Answered).0.map_err(NotShown::chosen).unwrap_err();
            assert!(why.chosen && !why.plain().contains('…') && why.plain().len() > 20, "{why:?}");
        }
        fail_for("Told Sparrow");
        assert!(!told("a test", "Told Sparrow", ""), "the caller tells it in the window");
        assert!(told("a test", "Told Finch", "") && take_shown_of("Told Finch").len() == 1);
    }

    /// Notifications turned off on a computer are its state, said in the log with their number; any other number is a failure.
    #[test]
    fn windows_without_notifications_is_no_failure() {
        let off = windows_refusal(0x803E_0105);
        assert!(off.chosen && off.plain().ends_with(" 2151547141"), "{off:?}");
        assert!(windows_refusal(0x803E_0111).chosen && !windows_refusal(0x8007_0005).chosen && !windows_refusal(0x803E_0110).chosen);
    }

    #[test]
    fn a_toast_says_its_words_as_text_only() {
        let xml = toast_xml("Kira <3 & co", "is in blue \"now\"");
        assert!(xml.contains("<text>Kira &lt;3 &amp; co</text>") && xml.contains("<text>is in blue &quot;now&quot;</text>"), "{xml}");
        assert!(!toast_xml("a\u{7}b", "").contains('\u{7}'));
        assert!(here() == cfg!(any(windows, target_os = "macos", target_os = "linux")), "Windows, macOS (Notification Center) and Linux (notify-send) show them");
    }

    /// A Mac's answer: shown only when allowed and put somewhere; refused, or allowed and shown nowhere, falls back to the
    /// window's notice; never asked yet, the window tells this one and macOS is asked, once a run.
    #[test]
    fn a_mac_shows_them_only_where_allowed_and_asks_once() {
        use Question::*;
        assert_eq!(verdict(Allowed::Yes { shown: true }, NotPut), (Ok(()), false));
        assert!(verdict(Allowed::Yes { shown: false }, NotPut).0.is_err());
        assert_eq!(verdict(Allowed::Refused, NotPut).1, false, "a refusal is never asked again");
        let (first, ask) = verdict(Allowed::NotAsked, NotPut);
        assert!(first.is_err() && ask, "the first one asks, and the window tells it");
        for put in [Waits, Answered, Failed] {
            assert_eq!(verdict(Allowed::NotAsked, put).1, false, "asked once a run");
        }
        // Refused, not answered and not asked are told apart: macOS says "refused" while its question waits.
        let says = |allowed, question| verdict(allowed, question).0.unwrap_err();
        assert!(says(Allowed::Refused, Waits).contains("not answered") && says(Allowed::Refused, Answered).contains("are off"));
        assert!(says(Allowed::NotAsked, Failed).contains("did not ask"));
    }

    /// macOS's own "not allowed" is no failure of ours; anything else is one, with its domain and number.
    #[test]
    fn a_macs_refusal_is_a_choice_and_its_errors_say_their_domain() {
        assert!(refusal("UNErrorDomain", 1).chosen);
        let e = refusal("UNErrorDomain", 1401);
        assert!(!e.chosen && e.plain() == "macOS did not take the notification, UNErrorDomain's number 1401", "{e:?}");
        assert!(refusal("NSPOSIXErrorDomain", 5).plain().ends_with("another domain's number 5"));
    }

    /// The window says what to do: answer or allow; or move the app, where macOS runs it from its download.
    #[test]
    fn a_mac_says_what_to_do_about_notifications_that_do_not_come() {
        assert!(never_moved("/private/var/folders/x/AppTranslocation/0A/d/Orbiters - N4N0.app") && never_moved("/Volumes/Orbiters/Orbiters - N4N0.app"));
        assert!(!never_moved("/Applications/Orbiters - N4N0.app") && !never_moved("/Users/someone/Applications/Orbiters - N4N0.app"));
        assert!(mac_advice(Reach::Off).unwrap().contains("Notification Center") && mac_advice(Reach::Moved).unwrap().contains("Applications folder"));
        assert!(mac_advice(Reach::Yes).is_none() && mac_advice(Reach::No).is_none());
    }
}
