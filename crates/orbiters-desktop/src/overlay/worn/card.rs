//! The graphics device every avatar in the headset is drawn on, and what draws them: made once, on a thread of its own as the overlay begins, before SteamVR answers, and kept
//! for as long as that runs.
//!
//! Making one, and letting go of one even more, waits inside the graphics card's driver for whatever else the computer does: seconds of it on
//! 2026-12-30 (up to 2.3 s made and 5.4 s let go of, with no SteamVR at all; 62 s once beside it), while files, windows and everything else answered
//! at once. So no avatar waits for that again, but the first of an overlay that has only just begun.
//!
//! The driver may take it away (its update, a reset): whoever draws ends, and the next that asks has it made anew. Only once all that was on the lost
//! one is gone, though: until then Direct3D has no other for this process ([`render::device_again`]).
use super::since;
use crate::overlay::worlds::render;
use eframe::wgpu;
use orbiters_character::stage::worn::Programs;
use orbiters_character::stage::Pipes;
use orbiters_core::app_log::fault;
use orbiters_core::locks::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Whoever drew on a device the driver took away ends with this.
pub const LOST: &str = "the graphics card was reset"; // i18n: not shown (the log)

pub struct Card {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub programs: Arc<Programs>,
    /// The adapter's number while the computer runs.
    pub luid: u64,
    lost: Arc<AtomicBool>,
    uploads: Turns,
}

/// One wardrobe worker. A picture lets one waiting batch through, never a credit for a later one.
#[derive(Default)]
struct Turns {
    picture: Mutex<Option<Instant>>,
    bell: Condvar,
}

impl Turns {
    fn after_picture(&self) {
        // The drawing thread never waits for the worker or does its submission.
        if let Some(mut picture) = self.picture.try_locked() {
            *picture = Some(Instant::now());
            self.bell.notify_one();
        }
    }

    fn wait(&self, urgent: &AtomicBool, stop: &AtomicBool) {
        const IDLE: Duration = Duration::from_millis(50);
        let mut picture = self.picture.locked();
        let began = Instant::now();
        while !urgent.load(Ordering::Acquire) && !stop.load(Ordering::Relaxed) {
            // A worker woken late could otherwise put its copies in front of the next eye.
            if picture.is_some_and(|at| at > began && at.elapsed() < Duration::from_millis(2)) {
                return;
            }
            // With the headset on the desk or nothing in view, allow one batch per idle interval.
            if began.elapsed() >= IDLE && picture.is_none_or(|at| at.elapsed() >= IDLE) {
                return;
            }
            picture = self.bell.wait_timeout(picture, IDLE).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }
}

impl Card {
    pub fn after_picture(&self) {
        self.uploads.after_picture();
    }

    pub fn before_upload(&self, urgent: &AtomicBool, stop: &AtomicBool) {
        self.uploads.wait(urgent, stop);
    }

    /// An avatar was requested or cancelled while its next batch was waiting.
    pub fn wake_wardrobe(&self) {
        let _held = self.uploads.picture.locked();
        self.uploads.bell.notify_one();
    }

    /// The driver took it away, or it has no memory left.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// [`Self::lost`], asked of the card itself: one that rests is told nothing.
    pub fn is_gone(&self) -> bool {
        if !self.lost() && crate::gpu::taken_away(&self.device) {
            crate::gpu::saw_one_taken_away();
            self.lost.store(true, Ordering::Relaxed);
        }
        self.lost()
    }

    fn new(luid: Option<u64>) -> anyhow::Result<Self> {
        // The window keeps them too: compiled at every start they were most of what an avatar took to be on the card.
        if !cfg!(test) {
            wgpu::hal::dx12::keep_compiled_shaders(orbiters_core::paths::cache_dir().join("shaders"));
        }
        let began = Instant::now();
        wgpu::hal::dx12::next_queue_first();
        let (adapter, device, queue) = first(|| render::device_again(luid, true))?;
        let opened = began.elapsed();
        since::mark(since::Mark::Device, std::time::SystemTime::now());
        let luid = render::adapter_luid(&adapter).ok_or_else(|| fault("the headset's adapter", None, "the headset's adapter"))?; // i18n: not shown (the log)
        let lost = Arc::new(AtomicBool::new(false));
        // (No memory left: drawing on what could not be made shows nothing, so that is an end as well.)
        crate::gpu::report_errors_into("worn avatar", &device, lost.clone()); // i18n: not shown (the app log's words)
        let to = lost.clone();
        device.set_device_lost_callback(move |why, _words| {
            // (Let go of by this process: nobody asks for it any more.)
            if why != wgpu::DeviceLostReason::Destroyed {
                crate::gpu::saw_one_taken_away();
                to.store(true, Ordering::Relaxed);
            }
        });
        let programs = Arc::new(Programs::new(Arc::new(Pipes::new(&device))));
        let card = Self { adapter, device, queue, programs, luid, lost, uploads: Turns::default() };
        log_info!("worn avatar: the card's device after {ms} ms", ms = opened.as_millis()); // i18n: not shown (the log)
        Ok(card)
    }
}

/// `what` done by a thread that Windows lets go before every other of this process's class, and as before after it. With the processor all busy a
/// device was there in 0.84 s so (0.25 to 2.4, nine times by turns) and in 2.5 s without (0.85 to 3.0); the whole process put first gained nothing.
fn first<T>(what: impl FnOnce() -> T) -> T {
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_HIGHEST};
    /// What it was: put back however `what` ends.
    struct Was(i32);
    impl Drop for Was {
        fn drop(&mut self) {
            // SAFETY: this very thread's own priority.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(self.0)) };
        }
    }
    // SAFETY: as above.
    let was = unsafe { GetThreadPriority(GetCurrentThread()) };
    // SAFETY: as above.
    let _was = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) }.is_ok().then_some(Was(was));
    what()
}

#[derive(Default)]
enum State {
    #[default]
    None,
    /// For which adapter (none: whichever Windows calls the fast one), and whose turn it is to say so ([`comes`]).
    Coming(Option<u64>, u64),
    There(Arc<Card>),
    /// Told to whoever waited for it: the next who asks has it tried again.
    Failed(String),
}

static CARD: Mutex<State> = Mutex::new(State::None);
static BELL: Condvar = Condvar::new();
/// Each one that is made has a number of its own.
static TURN: AtomicU64 = AtomicU64::new(1);

/// The one made in this turn is there, or could not be made. Not when another was asked for since: that one is what everybody waits for, and
/// this one would be in its place for a moment, for some to draw on it and the others on the next (production 60535).
fn comes(state: &mut State, turn: u64, made: Result<Arc<Card>, String>) -> bool {
    if !matches!(state, State::Coming(_, now) if *now == turn) {
        return false;
    }
    *state = made.map_or_else(State::Failed, State::There);
    true
}

/// It is there, or on its way, for this adapter.
fn fits(state: &State, luid: Option<u64>) -> bool {
    match state {
        State::None | State::Failed(_) => false,
        State::Coming(of, _) => luid.is_none() || of.is_none() || *of == luid,
        State::There(c) => !c.is_gone() && luid.is_none_or(|l| l == c.luid),
    }
}

/// An avatar is about to be worn: it is made, unless it is there.
pub fn ahead(luid: Option<u64>) {
    let mut state = CARD.locked();
    if fits(&state, luid) {
        return;
    }
    let turn = TURN.fetch_add(1, Ordering::Relaxed);
    let was = std::mem::replace(&mut *state, State::Coming(luid, turn));
    let made = std::thread::Builder::new().name("worn-card".into()).spawn(move || {
        // (One that the driver took goes first: there is no other while it is held.)
        let was = (!matches!(&was, State::There(card) if card.lost())).then_some(was);
        let made = Card::new(luid).map(Arc::new).map_err(|e| e.to_string());
        let card = made.as_ref().ok().cloned();
        let kept = comes(&mut CARD.locked(), turn, made);
        BELL.notify_all();
        if !kept {
            log_info!("worn avatar: the card's device is not needed, another was asked for meanwhile"); // i18n: not shown (the log)
        }
        // What it draws by, while the avatar is read: whoever needs one before that makes it there.
        if let Some(card) = card.filter(|_| kept) {
            card.programs.ready(&card.device);
            // What its pictures go to SteamVR through is a device as well, kept from here on: it was made only once the headset was on. (Whoever
            // needs it says why it cannot be had.)
            drop(first(|| crate::overlay::worlds::interop::OverlaySide::new(card.luid)));
        }
        // (Of another adapter: letting go of it may take seconds.)
        drop(was);
    });
    if let Err(e) = made {
        *state = State::Failed(e.to_string());
    }
}

/// It goes, and what it draws by: another game has the headset, or nobody is to wear an avatar there any more. On a thread of its own, as that waits
/// inside the driver; the next avatar has it made anew.
pub fn let_go() {
    let mut state = CARD.locked();
    if let State::There(card) = &*state {
        let card = card.clone();
        *state = State::None;
        drop(state);
        log_info!("worn avatar: the card's device is let go of"); // i18n: not shown (the log)
        // (Without a thread it goes here.)
        let _ = std::thread::Builder::new().name("worn-card-goes".into()).spawn(move || drop(card));
    }
}

/// [`let_go`], where the driver took it.
pub fn let_go_if_lost() {
    if matches!(&*CARD.locked(), State::There(card) if card.is_gone()) {
        let_go();
    }
}

/// It, if it is there already.
pub fn there() -> Option<Arc<Card>> {
    match &*CARD.locked() {
        State::There(card) if !card.lost() => Some(card.clone()),
        _ => None,
    }
}

/// It, once it is there. Not for the overlay's own thread.
pub fn of(luid: Option<u64>) -> anyhow::Result<Arc<Card>> {
    ahead(luid);
    let mut state = CARD.locked();
    loop {
        match &*state {
            State::There(card) if fits(&state, luid) => return Ok(card.clone()),
            State::Failed(why) => return Err(anyhow::anyhow!("{why}")),
            State::Coming(..) => {}
            // It was made for another adapter meanwhile, or is lost already.
            State::There(_) | State::None => {
                drop(state);
                ahead(luid);
                state = CARD.locked();
                continue;
            }
        }
        state = BELL.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

/// Another one, in the place of the one there is.
#[cfg(test)]
pub fn another() -> anyhow::Result<Arc<Card>> {
    let card = Arc::new(Card::new(None)?);
    let was = std::mem::replace(&mut *CARD.locked(), State::There(card.clone()));
    drop(was);
    Ok(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Production 60535: the headset's adapter was known only after one was on its way for whichever is the fast one, and both ended up in use. The
    /// one made for the question before is nobody's, whichever is done first.
    #[test]
    fn one_made_for_an_older_question_is_nobody_s() {
        let none = || Err::<Arc<Card>, _>("no such adapter".to_string());
        let mut state = State::Coming(Some(2), 8);
        assert!(!comes(&mut state, 7, none()) && matches!(state, State::Coming(Some(2), 8)), "the older one's end changes nothing");
        assert!(comes(&mut state, 8, none()) && matches!(state, State::Failed(_)));
        assert!(!comes(&mut state, 7, none()) && matches!(state, State::Failed(_)), "nor once the newer one is done");
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let Ok(old) = Card::new(None).map(Arc::new) else { return };
        let gone = Arc::downgrade(&old);
        let mut state = State::Coming(None, 9);
        assert!(!comes(&mut state, 8, Ok(old)) && gone.upgrade().is_none() && matches!(state, State::Coming(None, 9)));
    }

    /// One for all who ask, and another one only once the driver took it.
    #[test]
    fn everyone_has_the_same_until_it_is_lost() {
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let Ok(first) = of(None) else { return };
        let others: Vec<_> = (0..4).map(|_| std::thread::spawn(|| of(None).unwrap())).collect();
        others.into_iter().for_each(|t| assert!(Arc::ptr_eq(&first, &t.join().unwrap())));
        assert!(Arc::ptr_eq(&first, &of(Some(first.luid)).unwrap()));
        // As its callback has it.
        first.lost.store(true, Ordering::Relaxed);
        let next = of(Some(first.luid)).unwrap();
        assert!(!Arc::ptr_eq(&first, &next) && !next.lost());
        assert!(Arc::ptr_eq(&next, &of(None).unwrap()));
    }

    /// The driver takes it while nobody draws and somebody still holds it: whoever asks next has another as soon as that one is let go of. Before, they
    /// were given the lost one, or none ("no adapter": Direct3D has no second one beside it), and the avatar stayed away.
    #[test]
    fn one_the_driver_took_is_made_anew_once_it_is_let_go_of() {
        use crate::gpu::testing;
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let _gpu = testing::lock();
        let Some((adapter, ..)) = testing::software() else { return };
        let luid = render::adapter_luid(&adapter);
        drop(adapter);
        let first = of(luid).unwrap();
        crate::gpu::take_away(&first.device);
        assert!(!first.lost(), "it rests: nobody was told");
        let holds = first.clone();
        let (began, holder) = (Instant::now(), std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            drop(holds);
        }));
        let was = Arc::downgrade(&first);
        drop(first);
        let next = of(luid).unwrap();
        assert!(was.upgrade().is_none() && !next.is_gone() && next.luid == luid.unwrap());
        assert!(began.elapsed() > Duration::from_millis(600), "there is none beside the lost one");
        // It draws: what is asked of it is done.
        next.queue.submit([next.device.create_command_encoder(&Default::default()).finish()]);
        next.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert!(!next.is_gone());
        holder.join().unwrap();
        // One that rests and is lost is let go of for whoever needs the card.
        crate::gpu::take_away(&next.device);
        drop(next);
        assert!(render::device_again(luid, false).is_ok());
        assert!(there().is_none());
        let_go();
    }

    /// Another game has the headset: nothing of it stays, and it is there again for whoever asks.
    #[test]
    fn it_is_let_go_of_and_made_anew() {
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let Ok(first) = of(None) else { return };
        let gone = Arc::downgrade(&first);
        drop(first);
        let_go();
        assert!(there().is_none());
        let_go();
        let since = Instant::now();
        while gone.upgrade().is_some() && since.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(gone.upgrade().is_none());
        assert!(!of(None).unwrap().lost());
    }

    /// The thread that makes the device goes on compiling: it may not stay in front of the one that draws. Nor after a failure.
    #[test]
    fn the_device_s_thread_goes_first_only_while_it_is_made() {
        use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_HIGHEST};
        // SAFETY: this very thread's own priority, read.
        let now = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let before = now();
        assert_eq!(first(now), THREAD_PRIORITY_HIGHEST.0);
        assert_eq!(now(), before);
        assert!(std::panic::catch_unwind(|| first(|| panic!("the driver"))).is_err());
        assert_eq!(now(), before);
    }

    /// What it draws by, made afresh, with its shaders being kept, and with them kept.
    #[test]
    #[ignore = "a measurement: alone"]
    fn what_the_kept_shaders_save() {
        let dir = std::env::temp_dir().join(format!("orbiters-kept-shaders-{}", std::process::id()));
        for what in ["compiled", "compiled and kept", "read back"] {
            let began = Instant::now();
            let card = Card::new(None).unwrap();
            let opened = began.elapsed();
            card.programs.ready(&card.device);
            println!("{what}: device {} ms, what it draws by {} ms", opened.as_millis(), (began.elapsed() - opened).as_millis());
            wgpu::hal::dx12::keep_compiled_shaders(dir.clone());
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
