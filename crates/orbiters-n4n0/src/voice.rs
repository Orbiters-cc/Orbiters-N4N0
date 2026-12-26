//! N4N0's ears: the voice worker (protocol `orbiters_core::voice`, started through the platform's [`Ears`]) runs while
//! VRChat does and N4N0's assistant is on with its models installed, so a sentence is transcribed without waiting for
//! models to load. It opens the microphone only while N4N0 listens, or all along when the wake word is on, and keeps
//! only its small VAD loaded between sentences. On the desktop it is a process below normal priority: VRChat comes
//! first.
//!
//! [`Ears`]: crate::Ears

use orbiters_core::locks::*;
use crate::command::{Stamp, Surface};
use crate::platform::VoiceWorker;
use crate::runtime::{N4n0, Shared, Source};
use crate::status::{NoticeKind, N4n0Who, VoiceStatus};
use orbiters_core::settings::N4n0Settings;
use orbiters_core::voice::{self, VoiceCommand, VoiceEvent};
use orbiters_i18n::tr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// The app gives up on a sentence after this (the worker ends its own sooner).
pub const LISTEN_LIMIT: Duration = Duration::from_secs(35);
/// A worker that ended on its own is not started again before this, doubled each time it does so again.
const RESTART_AFTER: Duration = Duration::from_secs(30);
/// After this many ends in a row, the worker is started again only when someone presses Talk.
const CRASHES_MOST: u32 = 3;
/// A worker that ran this long before it ended starts the count of ends over.
const CRASH_WINDOW: Duration = Duration::from_secs(10 * 60);
/// A worker started for a sentence while VRChat is closed (the window's Talk button) stays this long after it, so
/// the next press does not load the models again.
const LISTEN_LEASE: Duration = Duration::from_secs(120);
/// Cancelled listens remembered, so that a sentence answering one is dropped.
const CANCELLED_KEPT: usize = 32;
/// Windows' "the program could not find a library it needs" (STATUS_DLL_NOT_FOUND).
const DLL_NOT_FOUND: u32 = 0xC000_0135;
/// What the worker says before it loads the recogniser: a worker that stops with this as its last line stopped while
/// loading the models.
const LOADING_LINE: &str = "loading the speech recogniser"; // i18n: not shown

/// What wakes the ears' thread.
#[derive(Default)]
pub(crate) struct Bell {
    rung: Mutex<bool>,
    bell: Condvar,
    /// The assistant was on when they last looked: once off, they look once more, to stop.
    was_on: AtomicBool,
    /// A flow waits for a phrase: they look at each change, assistant or not.
    for_flows: AtomicBool,
}

impl Bell {
    pub(crate) fn ring(&self) {
        *self.rung.locked() = true;
        self.bell.notify_all();
    }

    /// Until it rings, or `due`.
    pub(crate) fn wait(&self, due: Option<Instant>) {
        let mut rung = self.rung.locked();
        while !std::mem::take(&mut *rung) {
            rung = match due.map(|due| due.saturating_duration_since(Instant::now())) {
                Some(Duration::ZERO) => return,
                Some(left) => self.bell.wait_timeout_locked(rung, left).0,
                None => self.bell.wait_locked(rung),
            };
        }
    }
}

/// The settings the ears follow: none of them while the assistant is off.
pub(crate) fn followed(s: &N4n0Settings) -> Option<(&str, bool, &[String])> {
    (s.enabled && s.assistant).then_some((s.mic_device.as_str(), s.wake_word, s.wake_words.as_slice()))
}

/// A running worker, and what it was started with.
struct Worker {
    inner: Box<dyn VoiceWorker>,
    /// Its number: its end is told by it.
    serial: u64,
    /// The microphone and wake words it was started with (or switched to since).
    mic: String,
    wake_word: bool,
    wake_words: Vec<String>,
    /// The flows' phrases it listens for.
    phrases: Vec<String>,
    started: Instant,
}

#[derive(Default)]
pub(crate) struct VoiceRuntime {
    handle: Option<Worker>,
    /// The phrases the app's flows wait for now ([`N4n0::listen_for`]).
    phrases: Vec<String>,
    /// They wait for some again soon: the worker stays, its microphone closed.
    resting: bool,
    /// The Ask page has the microphone (open): the wake word waits.
    ask_owned: bool,
    wake_requested: bool,
    /// When the Ask page last closed: a wake sentence whose sound began before it was heard for the page's visit, never
    /// for after it.
    wake_from: Option<Instant>,
    installer: Option<Worker>,
    /// The last worker's number.
    workers: u64,
    ended_at: Option<Instant>,
    /// Workers that ended on their own in a row (each start after one waits longer), and how many of them while
    /// loading the models.
    crashes: u32,
    load_crashes: u32,
    /// The models load no more (the worker stopped twice while loading them): the next install repairs them.
    repair: bool,
    /// The last listen's number, and (while it still waits for its sentence) what its Talk press saw.
    next_listen: u64,
    current: Option<(u64, Stamp)>,
    /// Listens cancelled before their sentence came (newest last).
    cancelled: std::collections::VecDeque<u64>,
    /// Keeps the worker while a sentence asked for with VRChat closed is under way.
    lease_until: Option<Instant>,
}

impl VoiceRuntime {
    /// Whether a sentence answering listen `id` should be dropped (that listen was cancelled), forgetting it.
    fn cancelled_take(&mut self, id: u64) -> bool {
        match self.cancelled.iter().position(|&c| c == id) {
            Some(i) => {
                self.cancelled.remove(i);
                true
            }
            None => false,
        }
    }

    /// The number of the listen that waits for its sentence.
    fn current_id(&self) -> Option<u64> {
        self.current.map(|(id, _)| id)
    }

    /// The listen that waits is dropped: nothing heard for it goes anywhere, and the worker stops it.
    fn drop_current(&mut self) -> bool {
        let Some((id, _)) = self.current.take() else { return false };
        self.cancelled.push_back(id);
        while self.cancelled.len() > CANCELLED_KEPT {
            self.cancelled.pop_front();
        }
        if let Some(handle) = self.handle.as_mut() {
            let _ = handle.inner.send(&VoiceCommand::Cancel);
        }
        true
    }

    /// The installed models did not load (the worker said so, without stopping): counted like a worker that stopped while
    /// loading them. True when that makes it twice (a repair is asked for).
    fn load_failed(&mut self) -> bool {
        self.load_crashes += 1;
        let damaged = self.load_crashes >= 2;
        self.repair |= damaged;
        damaged
    }

    /// Whether the models count as installed when their files say `by_files`: never while a repair asked for is not done
    /// (one cancelled or failed leaves the files of their sizes, and still damaged).
    fn installed(&self, by_files: bool) -> bool {
        by_files && !self.repair
    }

    /// How long to wait before starting a worker again after `crashes` ends in a row: 30 s, then twice as long each
    /// time, up to 8 minutes.
    fn restart_delay(&self) -> Duration {
        RESTART_AFTER.saturating_mul(1 << self.crashes.saturating_sub(1).min(4))
    }

    /// A worker that ran for `ran` ended on its own (exit `code`, its last line `last`): counted, and what the person is
    /// told. True in the answer when the models seem damaged.
    fn ended(&mut self, ran: Duration, code: Option<i32>, last: Option<&str>) -> (String, bool) {
        self.ended_at = Some(Instant::now());
        self.crashes = if ran > CRASH_WINDOW { 1 } else { self.crashes + 1 };
        if last.is_some_and(|l| l.contains(LOADING_LINE)) {
            self.load_crashes += 1;
        } else {
            self.load_crashes = 0;
        }
        let damaged = self.load_crashes >= 2;
        self.repair |= damaged;
        let message = if code.map(|c| c as u32) == Some(DLL_NOT_FOUND) {
            tr("N4N0's ears could not start: a library they need is missing next to Orbiters - N4N0 (onnxruntime.dll or sherpa-onnx-c-api.dll). Reinstall Orbiters - N4N0.").to_string()
        } else if damaged {
            tr("N4N0's ears stopped twice while loading the speech models: they may be damaged. Install them again in Orbiters - N4N0 › Settings › Voice & assistant.").to_string()
        } else {
            // Whole sentences: where the code and the worker's last line go differs by language.
            let code = code.map(|c| format!("{:#x}", c as u32));
            let stopped = match (&code, last) {
                (Some(code), Some(line)) => tr!("N4N0's ears stopped (exit code {code}): {line}.", code = code, line = line),
                (None, Some(line)) => tr!("N4N0's ears stopped: {line}.", line = line),
                (Some(code), None) => tr!("N4N0's ears stopped (exit code {code}).", code = code),
                (None, None) => tr("N4N0's ears stopped.").to_string(),
            };
            if self.crashes >= CRASHES_MOST {
                format!("{stopped} {}", tr("They stay off until you press Talk."))
            } else {
                stopped
            }
        };
        (message, damaged)
    }
}

impl N4n0 {
    pub(crate) fn voice_readiness(&self) -> crate::status::VoiceReadiness {
        use crate::status::VoiceReadiness::*;
        if !self.with_settings(|s| s.n4n0.enabled && s.n4n0.assistant) { return AssistantOff; }
        match self.host.signed_as() {
            crate::status::SignedAs::Nobody => return SignIn,
            crate::status::SignedAs::Unknown => return SigningIn,
            crate::status::SignedAs::Member => {}
        }
        let rt = self.n4n0.locked();
        if rt.voice.downloading.is_some() { ModelsDownloading }
        else if !rt.voice.installed { ModelsMissing }
        else if rt.voice.error.is_some() { MicrophoneProblem }
        else { Ready }
    }

    /// The Ask page (N4N0's conversation) opened, entered by asking to talk to N4N0, or closed.
    pub(crate) fn ask_page(self: &Shared, open: bool) {
        self.ask_page_as(open, true);
    }

    /// The Ask page opened or closed; `listen`: entered by asking to talk to N4N0 (its Talk, N4N0 chosen), so it listens by
    /// itself (F24). Shown because the conversation was already up when Social opened, it listens only to a Talk press.
    pub(crate) fn ask_page_as(self: &Shared, open: bool, listen: bool) {
        let _lifecycle = self.voice_lifecycle.lock();
        // Closing the page ends what the page is listening to, never a sentence another holds now (the window's Talk, the
        // avatar menu's): the microphone is whoever holds Talk now, not who opened the page first (verify2).
        let someone_else = !open && self.n4n0.locked().listening.is_some_and(|(s, _)| matches!(s, Source::Window | Source::Menu | Source::Touch | Source::WakeWord | Source::Call));
        if !someone_else {
            self.voice_cancel();
        }
        {
            let wake = self.with_settings(|s| s.n4n0.wake_word);
            let mut voice = self.voice.locked();
            // The page has the microphone; closed, it is still released: the wake word waits for an explicit listen or a
            // change of its setting (the documented behaviour; reopening it needs the owner's word, verify-n4n0 9).
            voice.ask_owned = true;
            voice.wake_requested = wake;
            if !open {
                voice.wake_from = Some(Instant::now());
            }
        }
        {
            let mut rt = self.n4n0.locked();
            if !someone_else {
                rt.listening = None;
            }
            rt.voice.ask_open = open;
            rt.voice.finalizing = false;
            rt.voice.automatic = open && listen;
            rt.voice.provisional = None;
            rt.voice.speech = false;
            rt.voice.level = 0.0;
            rt.voice.silent = None;
        }
        // Someone opened the page to talk: the recogniser loads now (batch 1201 A).
        if open {
            self.voice_warm();
        }
        // Even wake-word capture must release the microphone when this page leaves. What the worker was told is kept,
        // so that the wake word's next look gives it back.
        if let Some(h) = self.voice.locked().handle.as_mut() {
            h.wake_word = false;
            let _ = h.inner.send(&VoiceCommand::WakeWord { on: false, words: vec![] });
        }
        self.ask_follow();
        self.publish();
    }

    pub(crate) fn ask_retry(self: &Shared) {
        let _lifecycle = self.voice_lifecycle.lock();
        { let mut rt = self.n4n0.locked();
          if !rt.voice.ask_open { return; }
          rt.voice.error = None;
          rt.voice.automatic = true;
          rt.voice.finalizing = false;
        }
        self.voice.locked().ended_at = None;
        self.ask_follow();
        self.publish();
    }

    pub(crate) fn ask_talk(self: &Shared, down: bool, stamp: Option<Stamp>, press: Option<u64>) {
        let _lifecycle = self.voice_lifecycle.lock();
        // A press that is not let in changes nothing of what the page listens to (verify3-r21 M6), nor does a release of
        // another press than the one held (verify4-r21 P9).
        if !self.n4n0.locked().voice.ask_open { return; }
        if !down && !self.n4n0.locked().held(Source::Overlay, press) { return; }
        let mut admitted = None;
        if down {
            admitted = self.let_in(stamp);
            if admitted.is_none() { return; }
        }
        let takeover = {
            let mut rt = self.n4n0.locked();
            if !rt.voice.ask_open { return; }
            let takeover = rt.voice.automatic;
            rt.voice.automatic = false;
            if takeover { rt.listening = None; }
            takeover
        };
        if takeover { self.voice_cancel(); }
        self.talk_admitted(down, Source::Overlay, admitted);
    }

    /// Called by the ears' thread, independently of page paint and audio callbacks.
    pub(crate) fn ask_follow(self: &Shared) {
        let _lifecycle = self.voice_lifecycle.lock();
        let ready = self.voice_readiness() == crate::status::VoiceReadiness::Ready;
        let (cancel, arm) = {
            let mut rt = self.n4n0.locked();
            let cancel = (!ready && (rt.listening.is_some() || rt.voice.finalizing))
                || (rt.voice.ask_open && rt.listening.is_some_and(|(source, _)| rt.busy_for(source)));
            if cancel { rt.listening = None; }
            let arm = ready && rt.voice.ask_open && rt.voice.automatic && rt.listening.is_none()
                && !rt.ask_busy();
            (cancel, arm)
        };
        if cancel {
            self.voice_cancel();
            if let Some(h) = self.voice.locked().handle.as_mut() {
                let _ = h.inner.send(&VoiceCommand::WakeWord { on: false, words: vec![] });
            }
            let mut rt = self.n4n0.locked();
            rt.voice.provisional = None; rt.voice.level = 0.0; rt.voice.speech = false;
            rt.voice.finalizing = false;
            if !ready { rt.voice.automatic = false; }
        }
        if arm { self.voice_listen(Source::AskAuto, None); }
    }

    /// N4N0's state changed: the ears look at it, while the assistant is on.
    pub(crate) fn ears_look(&self, readiness: crate::status::VoiceReadiness) {
        let on = readiness != crate::status::VoiceReadiness::AssistantOff;
        if self.ears.was_on.swap(on, Ordering::Relaxed) || on || self.ears.for_flows.load(Ordering::Relaxed) {
            self.ears.ring();
        }
    }

    /// Whether the speech models are on this device.
    pub(crate) fn models_installed(&self) -> bool {
        voice::installed(&self.files.models)
    }

    /// What a start shows at once: the models' files of their sizes ([`voice::installed_by_sizes`]); [`N4n0::models_check`]
    /// then reads their content, on a thread of its own.
    pub(crate) fn models_installed_by_sizes(&self) -> bool {
        voice::installed_by_sizes(&self.files.models)
    }

    /// Reads the installed models' content (the voice detector and the recogniser's joiner, some 30 ms) off the starting
    /// thread: files of their sizes and other content show the Install button again, which puts them right.
    pub(crate) fn models_check(self: &Shared) {
        let n = self.clone();
        let _ = std::thread::Builder::new().name("n4n0-models-check".into()).spawn(move || {
            // Only files the start showed as installed (of their sizes) are looked at again: anything else already shows Install.
            if !n.models_installed_by_sizes() || n.models_installed() {
                return;
            }
            let installing = n.voice.locked().installer.is_some();
            let changed = !installing && {
                let mut rt = n.n4n0.locked();
                std::mem::replace(&mut rt.voice.installed, false)
            };
            if changed {
                eprintln!("voice: the installed speech models are of their sizes but not their content: to be installed again");
                n.publish();
            }
        });
    }

    /// Starts a worker through the platform, numbered: what it says comes to [`N4n0::on_voice_event`], its end to
    /// [`N4n0::on_voice_exit`].
    fn voice_spawn(self: &Shared, rt: &mut VoiceRuntime) -> anyhow::Result<Worker> {
        rt.workers += 1;
        let serial = rt.workers;
        let events = {
            let n = self.clone();
            Box::new(move |e: VoiceEvent| n.on_voice_event(e))
        };
        let ended = {
            let n = self.clone();
            Box::new(move || n.on_voice_exit(serial))
        };
        let inner = self.device.ears.spawn(events, ended)?;
        Ok(Worker { inner, serial, mic: String::new(), wake_word: false, wake_words: Vec::new(), phrases: Vec::new(), started: Instant::now() })
    }

    /// Starts the voice worker when N4N0 should be able to hear (VRChat runs, or a sentence was asked for meanwhile;
    /// the assistant is on, the models are here), stops it otherwise, and passes on a changed microphone or wake
    /// word (without loading anything again). When to look again whatever changes: a worker kept for a while, or not started again
    /// yet.
    pub(crate) fn voice_follow(self: &Shared) -> Option<Instant> {
        let _lifecycle = self.voice_lifecycle.lock();
        let settings = self.with_settings(|s| s.n4n0.clone());
        // Turned off anywhere (Settings' switch included): an answer under way or a sentence it listens to stops too.
        if !(settings.enabled && settings.assistant) {
            // A mute N4N0 made for Talk counts too: switched off in Settings, it is put back (verify-n4n0 8).
            let busy = { let rt = self.n4n0.locked(); rt.answering() || rt.listening.is_some() || !rt.pending.is_empty() || rt.muted_by_n4n0 || rt.unmute_when_muted.is_some() };
            if busy { self.assistant_quiet(); }
        }
        self.ask_follow();
        let vrchat = self.host.scene().vrchat;
        let (installed, ask_open) = {
            let n = self.n4n0.locked(); (n.voice.installed, n.voice.ask_open)
        };
        let ready = self.voice_readiness() == crate::status::VoiceReadiness::Ready;
        let mut rt = self.voice.locked();
        if !ask_open && rt.wake_requested != settings.wake_word { rt.ask_owned = false; }
        rt.wake_requested = settings.wake_word;
        let leased = rt.lease_until.is_some_and(|t| Instant::now() < t);
        // The assistant's ears, and the flows': one worker, one microphone, one recogniser for both. A flow's need no account and no assistant.
        let assistant = ready && settings.enabled && settings.assistant && installed && (vrchat || leased);
        let phrases = if installed && !rt.repair { rt.phrases.clone() } else { Vec::new() };
        let wanted = assistant || !phrases.is_empty() || (rt.resting && rt.handle.is_some());
        if !wanted {
            if let Some(handle) = rt.handle.take() {
                drop(rt);
                // Its end waits a moment for the worker: not under the lock.
                drop(handle);
                self.voice_status(|v| {
                    v.running = false;
                    v.recognizer_loaded = false;
                    v.mic = None;
                    v.silent = None;
                    v.phrases = false;
                });
            }
            return None;
        }
        // Without VRChat it stays for its lease only.
        let lease_ends = rt.lease_until.filter(|_| !vrchat && assistant);
        let wake_word = assistant && settings.wake_word && !rt.ask_owned;
        let microphone = self.host.microphone(&settings.mic_device).unwrap_or_default();
        if let Some(handle) = rt.handle.as_mut() {
            if handle.mic != microphone {
                handle.mic = microphone;
                let mic = (!handle.mic.is_empty()).then(|| handle.mic.clone());
                let _ = handle.inner.send(&VoiceCommand::Mic { mic });
                // What was said of the one left says nothing of this one.
                self.n4n0.locked().voice.silent = None;
            }
            if handle.wake_word != wake_word || handle.wake_words != settings.wake_words {
                handle.wake_word = wake_word;
                handle.wake_words = settings.wake_words.clone();
                let _ = handle.inner.send(&VoiceCommand::WakeWord { on: wake_word, words: settings.wake_words.clone() });
            }
            if handle.phrases != phrases {
                handle.phrases = phrases.clone();
                let _ = handle.inner.send(&VoiceCommand::Phrases { phrases: phrases.clone() });
                self.n4n0.locked().voice.phrases = !phrases.is_empty();
            }
            return lease_ends;
        }
        // A worker that keeps stopping on its own is started less and less often, then only for a press of Talk.
        if rt.crashes >= CRASHES_MOST && !leased {
            return None;
        }
        let again = |rt: &VoiceRuntime| rt.ended_at.map(|t| t + rt.restart_delay()).filter(|at| Instant::now() < *at);
        let mut wait = again(&rt);
        if wait.is_none() {
            self.voice_start(&mut rt, &microphone, wake_word, &settings.wake_words, phrases);
            wait = again(&rt).filter(|_| rt.handle.is_none());
        }
        [wait, lease_ends].into_iter().flatten().min()
    }

    fn voice_start(self: &Shared, rt: &mut VoiceRuntime, mic: &str, wake_word: bool, wake_words: &[String], phrases: Vec<String>) {
        match self.voice_spawn(rt) {
            Ok(mut handle) => {
                handle.mic = mic.to_string();
                handle.wake_word = wake_word;
                handle.wake_words = wake_words.to_vec();
                let start = VoiceCommand::Start {
                    models: self.files.models.clone(),
                    mic: (!mic.is_empty()).then(|| mic.to_string()),
                    wake_word,
                    wake_words: wake_words.to_vec(),
                };
                let listen = (!phrases.is_empty()).then(|| VoiceCommand::Phrases { phrases: phrases.clone() });
                for command in std::iter::once(start).chain(listen) {
                    if let Err(e) = handle.inner.send(&command) {
                        eprintln!("voice: {e:#}");
                    }
                }
                self.n4n0.locked().voice.phrases = !phrases.is_empty();
                handle.phrases = phrases;
                rt.handle = Some(handle);
            }
            Err(e) => {
                rt.ended_at = Some(Instant::now());
                let message = format!("{e:#}");
                self.voice_status(move |v| v.error = Some(message));
            }
        }
    }

    /// The phrases the app's flows wait for, as they are now; none: the ears are N4N0's alone, or closed. `resting`: none now, but some again
    /// soon (the person is muted): the microphone closes and the worker stays, so that they are heard as soon as they speak again.
    pub fn listen_for(&self, phrases: Vec<String>, resting: bool) {
        let mut rt = self.voice.locked();
        if rt.phrases != phrases || rt.resting != resting {
            self.ears.for_flows.store(!phrases.is_empty() || resting, Ordering::Relaxed);
            (rt.phrases, rt.resting) = (phrases, resting);
            drop(rt);
            self.ears.ring();
        }
    }

    /// Whether the person is muted in VRChat, as it last said.
    pub fn muted(&self) -> bool {
        self.n4n0.locked().mute_self
    }

    /// N4N0 listens for a sentence from `source` (the worker starts if it was not running, as for the window's Talk
    /// button with VRChat closed, and stays a while after).
    /// `stamp`: what the Talk press that starts it saw; a listen N4N0 starts by itself is stamped now.
    pub(crate) fn voice_listen(self: &Shared, source: Source, stamp: Option<Stamp>) {
        let _lifecycle = self.voice_lifecycle.lock();
        if self.voice_readiness() != crate::status::VoiceReadiness::Ready { return; }
        let settings = self.with_settings(|s| s.n4n0.clone());
        let ask = {
            let n = self.n4n0.locked();
            if n.busy_for(source) || (source == Source::AskAuto && (!n.voice.ask_open || !n.voice.automatic)) { return; }
            n.voice.ask_open
        };
        // Installed with the identity held: a handover comes before it (and nothing is listened to) or clears it.
        let later = self.later();
        let Some(_held) = later.fence() else { return };
        let here = if source == Source::AskAuto { Surface::Overlay } else { Surface::Avatar };
        let stamp = stamp.unwrap_or_else(|| self.own_stamp(here));
        let mut rt = self.voice.locked();
        if !ask { rt.ask_owned = false; }
        rt.lease_until = Some(Instant::now() + LISTEN_LIMIT + LISTEN_LEASE);
        if rt.handle.is_none() {
            rt.ended_at = None;
            let phrases = rt.phrases.clone();
            self.voice_start(&mut rt, &self.host.microphone(&settings.mic_device).unwrap_or_default(), settings.wake_word && !ask, &settings.wake_words, phrases);
        }
        let hold = matches!(source, Source::Menu | Source::Window | Source::Overlay);
        rt.next_listen += 1;
        let id = rt.next_listen;
        rt.current = Some((id, stamp));
        {
            let mut n = self.n4n0.locked();
            n.listening = Some((source, Instant::now()));
            n.voice.silent = None;
            n.voice.press = matches!(source, Source::Window | Source::Overlay).then_some(stamp.seq);
        }
        if let Some(handle) = rt.handle.as_mut() {
            // The sentence as it is spoken shows on the Ask page only: elsewhere, no work for it.
            if let Err(e) = handle.inner.send(&VoiceCommand::Listen { hold, id, live: ask }) {
                eprintln!("voice: {e:#}");
            }
        }
    }

    /// The held sentence ended (the Talk button was let go): the worker transcribes it.
    pub(crate) fn voice_finish(self: &Shared) {
        crate::timing::mark(crate::timing::Stage::Released);
        if let Some(handle) = self.voice.locked().handle.as_mut() {
            let _ = handle.inner.send(&VoiceCommand::Finish);
        }
    }

    /// An assistant surface opened (the Ask page, N4N0's menu in VR): the running worker loads its recogniser now, so the
    /// sentence that follows does not wait seconds for it (batch 1201 A). Starts nothing: a worker that is not running is
    /// started by the Talk press, which loads it too.
    pub(crate) fn voice_warm(self: &Shared) {
        if self.voice_readiness() != crate::status::VoiceReadiness::Ready || !self.with_settings(|s| s.n4n0.enabled && s.n4n0.assistant) {
            return;
        }
        if let Some(handle) = self.voice.locked().handle.as_mut() {
            let _ = handle.inner.send(&VoiceCommand::Warm);
        }
    }

    /// The sentence being listened to is dropped: nothing the worker heard for it goes anywhere.
    pub(crate) fn voice_cancel(self: &Shared) {
        let _lifecycle = self.voice_lifecycle.lock();
        let mut rt = self.voice.locked();
        if !rt.drop_current() { return; }
        drop(rt);
        let mut n = self.n4n0.locked();
        n.voice.provisional = None;
        n.voice.level = 0.0;
        n.voice.speech = false;
        n.voice.finalizing = false;
        n.voice.silent = None;
    }

    /// The sentence being listened to was the last member's (an identity handover: nothing acts, so the lifecycle's lock is
    /// not needed, and not taken).
    pub(crate) fn voice_forget(&self) {
        self.voice.locked().drop_current();
    }

    /// Downloads the speech models in a worker of their own, its progress on the N4N0 page: what is missing or cut
    /// short, or all of it when they stopped loading (a repair).
    pub(crate) fn voice_install(self: &Shared) {
        let mut rt = self.voice.locked();
        let repair = rt.repair;
        if rt.installer.is_some() || (self.models_installed() && !repair) {
            return;
        }
        match self.voice_spawn(&mut rt) {
            Ok(mut handle) => {
                let _ = handle.inner.send(&VoiceCommand::Install { models: self.files.models.clone(), repair });
                rt.installer = Some(handle);
                drop(rt);
                self.voice_status(|v| {
                    v.downloading = Some(0.0);
                    v.error = None;
                });
            }
            Err(e) => {
                drop(rt);
                self.notify(NoticeKind::Error, tr!("Could not start the download: {error}", error = format!("{e:#}")));
            }
        }
    }

    /// Stops the speech models' download (the N4N0 page's Cancel): the installing worker removes what it unpacked and
    /// leaves; its end puts the Install button back.
    pub(crate) fn voice_cancel_install(&self) {
        if let Some(installer) = self.voice.locked().installer.as_mut() {
            if let Err(e) = installer.inner.send(&VoiceCommand::Cancel) {
                eprintln!("voice install: {e:#}");
            }
        }
    }

    /// Stops the voice workers (the app quits).
    pub(crate) fn voice_stop(&self) {
        let (handle, installer) = {
            let mut rt = self.voice.locked();
            (rt.handle.take(), rt.installer.take())
        };
        // Each waits a moment for its worker: not under the lock.
        drop(handle);
        drop(installer);
    }

    fn voice_status(&self, f: impl FnOnce(&mut VoiceStatus)) {
        f(&mut self.n4n0.locked().voice);
        self.publish();
    }

    /// What a voice worker said.
    pub(crate) fn on_voice_event(self: &Shared, event: VoiceEvent) {
        let _lifecycle = self.voice_lifecycle.lock();
        match event {
            VoiceEvent::Finalizing { listen } => {
                let rt = self.voice.locked();
                if rt.current_id() != Some(listen) { return; }
                crate::timing::mark(crate::timing::Stage::AudioClosed);
                { let mut n = self.n4n0.locked(); n.listening = None; n.voice.finalizing = true; }
                drop(rt);
                self.publish();
            }
            VoiceEvent::Provisional { listen, text } => {
                if self.voice_readiness() != crate::status::VoiceReadiness::Ready { return; }
                let rt = self.voice.locked();
                if rt.current_id() != Some(listen) || self.n4n0.locked().voice.finalizing { return; }
                // Never another member's words, even for a moment.
                if rt.current.is_none_or(|(_, stamp)| stamp.epoch != self.host.identity_epoch()) { return; }
                self.voice_status(|v| v.provisional = (!text.is_empty()).then_some(crate::status::ProvisionalSpeech { listen, text }));
            }
            VoiceEvent::Ready { engine, load_ms } => {
                eprintln!("voice: {engine} ready in {load_ms} ms");
                self.voice_status(|v| {
                    v.running = true;
                    v.error = None;
                });
            }
            // Only that it was said: neither the phrase nor anything around it is logged.
            VoiceEvent::Said { phrases, after_ms } => {
                eprintln!("voice: a flow's phrase was heard, {after_ms} ms after it began");
                self.voice.locked().crashes = 0;
                self.host.phrases(phrases);
            }
            VoiceEvent::Recognizer { loaded } => self.voice_status(|v| v.recognizer_loaded = loaded),
            VoiceEvent::Mic { name } => self.voice_status(|v| {
                // Another one opened: what was said of the last does not stand for it.
                if name.is_some() && v.silent != name {
                    v.silent = None;
                }
                v.mic = name;
            }),
            VoiceEvent::Silent { listen, silent } => {
                if self.voice.locked().current_id() != Some(listen) { return; }
                self.voice_status(|v| v.silent = if silent { v.mic.clone() } else { None });
            }
            VoiceEvent::Speech { active } => {
                if self.voice.locked().current.is_some() { self.voice_status(|v| v.speech = active); }
            },
            VoiceEvent::Level { level } => {
                if self.voice.locked().current.is_none() { return; }
                // Coarse steps: the meter moves, and an unchanged level is not published again.
                let level = (level.clamp(0.0, 1.0) * 20.0).round() / 20.0;
                let changed = {
                    let mut n4n0 = self.n4n0.locked();
                    let changed = n4n0.voice.level != level;
                    n4n0.voice.level = level;
                    changed
                };
                if changed {
                    self.publish();
                }
            }
            VoiceEvent::Heard { text, for_n4n0, seconds, decode_ms, listen } => {
                // Wake sentences decoded before Ask took ownership must not interrupt this visit or its answer, nor one
                // whose sound began before the page closed come after it.
                if !for_n4n0 {
                    let rt = self.voice.locked();
                    let began = Instant::now().checked_sub(Duration::from_secs_f32(if seconds.is_finite() { seconds.clamp(0.0, 600.0) } else { 0.0 }) + Duration::from_millis(decode_ms as u64));
                    if rt.ask_owned || rt.wake_from.is_some_and(|closed| began.is_none_or(|b| b < closed)) { return; }
                }
                if self.voice_readiness() != crate::status::VoiceReadiness::Ready {
                    self.ask_follow(); self.publish(); return;
                }
                if !for_n4n0 {
                    if self.n4n0.locked().ask_busy() { return; }
                    // A wake result can start a follow-up capture. It does not own a finalizing listen. When its sound began
                    // tells whether it was heard during a call (its recognition may end after hang-up).
                    let began = Instant::now().checked_sub(Duration::from_secs_f32(if seconds.is_finite() { seconds.clamp(0.0, 600.0) } else { 0.0 }) + Duration::from_millis(decode_ms as u64));
                    self.heard_since(text, None, began);
                    return;
                }
                eprintln!("voice: {seconds:.1} s transcribed in {decode_ms} ms");
                crate::timing::transcribed(seconds, decode_ms);
                // A sentence for a cancelled listen goes nowhere; one for the latest listen ends N4N0's listening, and is
                // taken as of that listen's start (its stamp), however late it was recognised.
                let stamp = {
                    let mut rt = self.voice.locked();
                    let dropped = rt.cancelled_take(listen) || rt.current_id() != Some(listen);
                    // It heard: it works.
                    rt.crashes = 0;
                    if dropped { None } else { rt.current.take().map(|(_, stamp)| stamp) }
                };
                let Some(stamp) = stamp else { return };
                // Hands-free that heard nobody speak (or only a hesitation) stops: the person is not talking to N4N0 any
                // more, and it does not listen on forever to what is said around (batch 1228 N3). Talk starts it again.
                if !orbiters_n4n0_core::wake::says_something(&text) {
                    let mut n = self.n4n0.locked();
                    if n.voice.automatic && n.voice.ask_open {
                        n.voice.automatic = false;
                    }
                } else {
                    self.n4n0.locked().voice.silent = None;
                }
                self.voice_status(|v| { v.finalizing = true; v.level = 0.0; v.provisional = None; v.speech = false; });
                self.heard(text, stamp);
                self.voice_status(|v| v.finalizing = false);
            }
            VoiceEvent::Installing { fraction } => self.voice_status(|v| v.downloading = Some(fraction)),
            VoiceEvent::Installed => {
                {
                    let mut rt = self.voice.locked();
                    rt.repair = false;
                    rt.crashes = 0;
                    rt.load_crashes = 0;
                    rt.ended_at = None;
                }
                self.voice_status(|v| {
                    v.downloading = None;
                    v.installed = true;
                    v.error = None;
                    v.repair = false;
                });
                self.notify(NoticeKind::Success, tr("N4N0 can hear now."));
            }
            VoiceEvent::Recovered { causes } => {
                // The install goes on (the publisher's copy is the pinned file), but Orbiters' copy is not: said once, so it
                // is put right before the publisher changes theirs.
                orbiters_core::log_warn!("voice: a copy of the speech models is not the pinned file; the next source's was taken: {causes}", causes = voice::Causes(&causes));
            }
            VoiceEvent::Error { message, causes, load } => {
                if load && self.voice.locked().load_failed() {
                    // Twice: the Install button shows again, and repairs them.
                    self.voice_status(|v| {
                        v.installed = false;
                        v.repair = true;
                    });
                }
                if !causes.is_empty() {
                    // The model download failed: a report says why (sizes, statuses, the server's name; never a path), so a
                    // file replaced where it is published is known the day it happens (batch 1214: five weeks of refused
                    // installs went unreported, the worker's words reaching the log as information only).
                    orbiters_core::log_error!("voice: the speech models could not be installed: {causes}", causes = voice::Causes(&causes));
                }
                self.voice_cancel();
                { let mut rt = self.n4n0.locked(); rt.listening = None; rt.voice.automatic = false; rt.voice.finalizing = false; rt.voice.provisional = None; rt.voice.level = 0.0; rt.voice.speech = false; }
                self.n4n0.locked().line(N4n0Who::Error, message.clone());
                self.voice_status(|v| v.error = Some(message));
            }
        }
    }

    /// A voice worker ended (number `serial`): the installer's job is over, or the listening one stopped on its own
    /// (crashed). One that was replaced or stopped on purpose ends without a word.
    fn on_voice_exit(self: &Shared, serial: u64) {
        let (handle, installer) = {
            let mut rt = self.voice.locked();
            if rt.installer.as_ref().is_some_and(|h| h.serial == serial) {
                (None, rt.installer.take())
            } else if rt.handle.as_ref().is_some_and(|h| h.serial == serial) {
                (rt.handle.take(), None)
            } else {
                (None, None)
            }
        };
        if let Some(installer) = installer {
            drop(installer);
            let by_files = self.models_installed();
            let installed = self.voice.locked().installed(by_files);
            self.voice_status(|v| {
                v.downloading = None;
                v.installed = installed;
            });
            return;
        }
        let Some(mut handle) = handle else { return };
        let code = handle.inner.exit_code();
        let last = handle.inner.last_line();
        let (message, damaged) = {
            let mut rt = self.voice.locked();
            // Its listen will never be answered.
            rt.current = None;
            rt.ended(handle.started.elapsed(), code, last.as_deref())
        };
        drop(handle);
        eprintln!("voice: {message}");
        {
            let mut n4n0 = self.n4n0.locked();
            n4n0.listening = None;
            n4n0.line(N4n0Who::Error, message.clone());
        }
        self.voice_status(|v| {
            v.running = false;
            v.recognizer_loaded = false;
            v.phrases = false;
            v.mic = None;
            v.silent = None;
            v.automatic = false;
            v.finalizing = false;
            v.provisional = None;
            v.speech = false;
            v.level = 0.0;
            v.error = Some(message);
            if damaged {
                // The Install button shows again: it repairs them.
                v.installed = false;
                v.repair = true;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_that_keeps_stopping_is_started_less_often_then_not() {
        let mut rt = VoiceRuntime::default();
        let soon = Duration::from_secs(5);
        let (message, damaged) = rt.ended(soon, Some(3), Some("something went wrong"));
        assert!(!damaged);
        assert_eq!(message, "N4N0's ears stopped (exit code 0x3): something went wrong.");
        assert_eq!(rt.restart_delay(), RESTART_AFTER);
        rt.ended(soon, Some(3), None);
        assert_eq!(rt.restart_delay(), RESTART_AFTER * 2);
        let (message, _) = rt.ended(soon, Some(3), None);
        assert!(message.ends_with("They stay off until you press Talk."), "{message}");
        assert_eq!(rt.crashes, CRASHES_MOST);
        // One that ran a long while starts the count over.
        rt.ended(CRASH_WINDOW + soon, None, None);
        assert_eq!(rt.crashes, 1);
    }

    #[test]
    fn models_that_do_not_load_twice_ask_for_a_repair_that_only_an_install_ends() {
        let mut rt = VoiceRuntime::default();
        assert!(!rt.load_failed());
        assert!(rt.load_failed() && rt.repair);
        // A repair cancelled or failed leaves files of their sizes: they are not installed for it.
        assert!(!rt.installed(true));
        // Only an install that ended ends it (VoiceEvent::Installed clears the request).
        rt.repair = false;
        assert!(rt.installed(true) && !rt.installed(false));
    }

    #[test]
    fn stopping_while_loading_twice_asks_for_a_repair() {
        let mut rt = VoiceRuntime::default();
        let soon = Duration::from_secs(5);
        assert!(!rt.ended(soon, Some(0xC000_0409_u32 as i32), Some(LOADING_LINE)).1);
        let (message, damaged) = rt.ended(soon, Some(0xC000_0409_u32 as i32), Some(LOADING_LINE));
        assert!(damaged && rt.repair);
        assert!(message.contains("Install them again"), "{message}");
        // A missing library is said as such (reinstalling the models would not help).
        let mut rt = VoiceRuntime::default();
        let (message, damaged) = rt.ended(soon, Some(DLL_NOT_FOUND as i32), None);
        assert!(!damaged);
        assert!(message.contains("onnxruntime.dll"), "{message}");
    }
}
