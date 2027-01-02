//! The New Year's thanks in the headset (`orbiters_core::new_year_thanks` says when): fireworks whose sparks become a word and then three lines,
//! upright in the room a metre before the person. Once for each person, at a quiet moment; the menu button, or anything that opens, ends them.
//!
//! A thread of its own with a graphics device of its own draws them, as menus close into fireworks (`fireworks_stage`). It is there from
//! shortly before until they are over, and all of it is gone then. On Windows: elsewhere there is no headset to say them in.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::state::Snapshot;
use orbiters_core::new_year_thanks::{self as when, Facts, Say, Thanks};
use orbiters_openvr as vr;
use std::time::{Duration, Instant};

/// Whether they are due is looked at so often.
const EVERY: Duration = Duration::from_millis(250);
/// Made and not said, for something came in the way: kept so long.
const KEPT: Duration = Duration::from_secs(60);
/// An owner who asked to see them has so long to put the headset on.
const ASKED_FOR: Duration = Duration::from_secs(600);
/// Under every menu of ours, over what is marked in the view.
#[cfg(windows)]
const ORDER: u32 = 9;

/// What the overlay's loop knows.
pub struct Cx<'a> {
    pub steamvr: &'a vr::Client,
    pub snap: &'a Snapshot,
    /// SteamVR's keys for its overlay begin with this.
    pub key: &'a str,
    pub hz: Option<f32>,
    pub now: Now,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// Someone wears the headset.
    pub worn: bool,
    /// VRChat has the headset's scene, in a world that does not load.
    pub in_world: bool,
    /// SteamVR's dashboard, a menu of VRChat's or one of ours is open; and VRChat's camera or the menu around it.
    pub menu: bool,
    pub camera: bool,
    /// Someone calls, or everything is being quit.
    pub calls: bool,
    /// A menu button is held.
    pub button: bool,
}

impl Now {
    /// Nothing is in the way; `anywhere`: outside VRChat, too.
    fn quiet(self, anywhere: bool) -> bool {
        self.worn && (self.in_world || anywhere) && !self.menu && !self.camera && !self.calls && !self.button
    }

    /// What ends them. (A camera that comes to hand does not: VRChat's needs no menu.)
    fn ends(self, anywhere: bool, held: bool) -> bool {
        !self.worn || !(self.in_world || anywhere) || self.menu || self.calls || (self.button && !held)
    }
}

/// How often an owner asked to see them, and until when the last time holds.
#[derive(Default)]
struct Asked {
    known: Option<u32>,
    until: Option<Instant>,
}

impl Asked {
    /// (What was asked before this overlay began is no wish of now.)
    fn step(&mut self, count: u32, owner: bool, now: Instant) -> bool {
        if self.known.replace(count).is_some_and(|k| k != count) && owner {
            self.until = Some(now + ASKED_FOR);
        }
        self.until = self.until.filter(|u| owner && now < *u);
        self.until.is_some()
    }
}

#[derive(Default)]
pub struct ThanksHost {
    thanks: Option<Thanks>,
    asked: Asked,
    looked: Option<Instant>,
    #[cfg(windows)]
    said: Option<Said>,
    /// They cannot be drawn on this computer.
    failed: bool,
}

/// The thread that says them, and how far it is.
#[cfg(windows)]
struct Said {
    speaker: speaker::Speaker,
    /// Last wanted.
    wanted: Instant,
    /// They play; none until then.
    plays: Option<Plays>,
}
#[cfg(windows)]
#[derive(Clone, Copy)]
struct Plays {
    /// An owner asked: it is not their one time.
    tried: bool,
    read: bool,
    /// The menu button was held in the turn before.
    held: bool,
    ends: bool,
}

impl ThanksHost {
    /// They can be seen.
    pub fn playing(&self) -> bool {
        #[cfg(windows)]
        return self.said.as_ref().is_some_and(|s| s.plays.is_some());
        #[cfg(not(windows))]
        false
    }

    pub fn update(&mut self, cx: &Cx, now: Instant) {
        #[cfg(windows)]
        self.turn(cx, now);
        #[cfg(not(windows))]
        let _ = (cx, now);
    }

    /// Everything of it is gone.
    pub fn destroy(&mut self) {
        #[cfg(windows)]
        {
            self.said = None;
        }
    }

    /// Whether they are to be said, and whether that is an owner's wish.
    fn wish(&mut self, snap: &Snapshot, n: Now, now: Instant) -> (Say, bool) {
        let days = &snap.settings.new_year;
        if self.asked.step(days.thanks_asked, snap.new_year_trial, now) {
            return (if n.quiet(true) { Say::Now } else { Say::Nothing }, true);
        }
        let thanks = self.thanks.get_or_insert_with(|| Thanks::new(when::load(&when::file())));
        let facts = Facts { wanted: days.wanted(), vrchat: snap.vrchat.running, in_world: n.in_world, quiet: n.quiet(false) };
        (thanks.today(&facts, now), false)
    }
}

#[cfg(windows)]
impl ThanksHost {
    fn turn(&mut self, cx: &Cx, now: Instant) {
        if self.playing() {
            return self.go_on(cx.now, now);
        }
        // (Its thread may have something to say sooner.)
        if self.looked.is_some_and(|l| now.saturating_duration_since(l) < EVERY) {
            return;
        }
        self.looked = Some(now);
        let (say, tried) = self.wish(cx.snap, cx.now, now);
        if self.said.as_ref().is_some_and(|s| s.speaker.ended()) {
            // Refused by the graphics card, or SteamVR went.
            (self.said, self.failed) = (None, true);
        }
        if say == Say::Nothing || self.failed {
            self.said.take_if(|s| now.saturating_duration_since(s.wanted) >= KEPT);
            return;
        }
        let calm = cx.snap.settings.reduce_motion;
        let tag = orbiters_i18n::language().tag();
        // (Changed since it was made.)
        self.said.take_if(|s| (s.speaker.calm, s.speaker.tag) != (calm, tag));
        if self.said.is_none() {
            let Some(overlays) = cx.steamvr.overlay_source() else { return };
            let speaker = speaker::Speaker::start(speaker::Start {
                overlays,
                poses: cx.steamvr.head_pose_source(),
                luid: cx.steamvr.dxgi_adapter_index().and_then(super::worlds::interop::luid_of_index),
                key: format!("{}.new-year-thanks", cx.key), // i18n: not shown (an overlay's name in SteamVR)
                order: ORDER,
                tag,
                calm,
            });
            self.said = Some(Said { speaker, wanted: now, plays: None });
        }
        let Some(said) = self.said.as_mut() else { return };
        said.wanted = now;
        if say != Say::Now || !said.speaker.ready() {
            return;
        }
        if tried {
            self.asked.until = None;
        } else if !self.thanks.as_mut().is_some_and(|t| when::keep(&when::file(), t.begins())) {
            log_warn!("the new year's thanks: that they were said cannot be kept, so they are not said");
            (self.said, self.failed) = (None, true);
            return;
        }
        said.speaker.say(super::worn::headset(cx.steamvr, cx.hz));
        said.plays = Some(Plays { tried, read: false, held: cx.now.button, ends: false });
    }

    /// A turn while they play.
    fn go_on(&mut self, n: Now, now: Instant) {
        let Some((said, plays)) = self.said.as_mut().and_then(|s| s.plays.map(|p| (s, p))) else { return };
        let told = said.speaker.told();
        let mut p = plays;
        if told.read && !p.read {
            p.read = true;
            if let Some(t) = self.thanks.as_mut().filter(|_| !p.tried) {
                let _ = when::keep(&when::file(), t.read());
            }
        }
        if !p.ends && n.ends(p.tried, p.held) {
            p.ends = true;
            said.speaker.stop();
        }
        p.held = n.button;
        said.plays = Some(p);
        if said.speaker.ended() {
            if let Some(t) = self.thanks.as_mut().filter(|_| !p.tried) {
                t.ended(now);
            }
            self.said = None;
        }
    }
}

#[cfg(windows)]
mod speaker {
    use super::super::fireworks_stage::{ahead_of, chance, let_go, Link, Stage3d, GONE};
    use super::super::orbit::pacing::HighResTimer;
    use super::super::worn::drawn::{next_turn, Headset};
    use orbiters_core::app_log::fault;
    use orbiters_core::locks::*;
    use orbiters_fireworks::{messages, shown, Moment, Show, Variant, Words, Written};
    use orbiters_openvr as vr;
    use orbiters_ui::letters::{self, Letters};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    /// Letters gain from more than soft sparks do: pixels a tangent.
    const FINEST: f32 = 1000.0;
    /// Ended, they fade so long.
    const FADE: f32 = 0.25;
    /// A world is neither night nor day: how bright it is taken to be.
    const DAY: f32 = 0.35;

    pub struct Start {
        pub overlays: vr::OverlaySource,
        pub poses: vr::HeadPoseSource,
        pub luid: Option<u64>,
        pub key: String,
        pub order: u32,
        /// The language, and whether the text comes without fireworks.
        pub tag: &'static str,
        pub calm: bool,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Told {
        ready: bool,
        /// The lines can be read, or could.
        pub read: bool,
    }

    #[derive(Default)]
    struct Shared {
        /// Said to this headset, once.
        say: Mutex<Option<Headset>>,
        bell: Condvar,
        told: Mutex<Told>,
        stop: AtomicBool,
        drop: AtomicBool,
    }

    /// The thread, for the overlay's loop.
    pub struct Speaker {
        shared: Arc<Shared>,
        thread: Option<std::thread::JoinHandle<()>>,
        pub tag: &'static str,
        pub calm: bool,
    }

    impl Speaker {
        pub fn start(s: Start) -> Self {
            let shared = Arc::new(Shared::default());
            let (to, tag, calm) = (shared.clone(), s.tag, s.calm);
            let thread = std::thread::Builder::new().name("new-year-thanks".into()).spawn(move || {
                if let Err(e) = run(s, &to) {
                    log_warn!("the new year's thanks: {e}", e = format!("{e:#}"));
                }
            });
            let thread = thread.map_err(|e| log_warn!("the new year's thanks: {e}", e = e)).ok();
            Self { shared, thread, tag, calm }
        }

        pub fn ready(&self) -> bool {
            self.told().ready && !self.ended()
        }
        pub fn told(&self) -> Told {
            *self.shared.told.locked()
        }
        pub fn ended(&self) -> bool {
            self.thread.as_ref().is_none_or(|t| t.is_finished())
        }
        pub fn say(&self, headset: Headset) {
            *self.shared.say.locked() = Some(headset);
            self.shared.bell.notify_one();
        }
        /// They fade away.
        pub fn stop(&self) {
            self.shared.stop.store(true, Ordering::Relaxed);
        }
    }

    impl Drop for Speaker {
        fn drop(&mut self) {
            self.shared.drop.store(true, Ordering::Relaxed);
            self.shared.bell.notify_one();
            if let Some(t) = self.thread.take() {
                let_go(t);
            }
        }
    }

    struct Speaking {
        stage: Stage3d,
        text: Text,
    }

    /// What is said, ready to be drawn.
    struct Text {
        variant: &'static Variant,
        show: Show,
        words: Written,
    }

    impl Text {
        /// (Some seconds: its programs, and every place in its letters.)
        fn new(stage: &Stage3d, tag: &str, calm: bool) -> anyhow::Result<Self> {
            let variant = shown::thanks(calm).ok_or_else(|| anyhow::anyhow!("no message"))?; // i18n: not shown (the log)
            let letters = |weight| Letters::of(tag, weight).ok_or_else(|| anyhow::anyhow!("no letters")); // i18n: not shown (the log)
            let words = stage.engine.write(&Words::new(&letters(letters::WORD)?, &letters(letters::LINES)?, &messages::message(tag)));
            Ok(Self { variant, show: stage.engine.make(variant).map_err(anyhow::Error::msg)?, words })
        }
    }

    /// Where they stand in the room, and which draw of them it is.
    struct Place {
        eye: [f32; 3],
        ahead: [f32; 3],
        seed: u32,
    }

    fn run(s: Start, shared: &Shared) -> anyhow::Result<()> {
        let began = Instant::now();
        let link = Link { overlays: s.overlays, poses: s.poses };
        let stage = Stage3d::new(&link, s.luid, &s.key, s.order)?;
        let made = Text::new(&stage, s.tag, s.calm);
        let text = match made {
            Ok(text) => text,
            Err(e) => {
                // (Its overlay is to be taken down.)
                stage.end(&link);
                return Err(e);
            }
        };
        let mut it = Speaking { stage, text };
        shared.told.locked().ready = true;
        log_info!("the new year's thanks: ready after {ms} ms", ms = began.elapsed().as_millis()); // i18n: not shown (the log)
        let headset = loop {
            if shared.drop.load(Ordering::Relaxed) {
                break None;
            }
            let mut say = shared.say.locked();
            if let Some(headset) = say.take() {
                break Some(headset);
            }
            drop(shared.bell.wait_timeout(say, Duration::from_millis(500)));
        };
        let played = headset.map_or(Ok(()), |h| it.play(&link, shared, &h));
        it.stage.hide(&link);
        it.stage.end(&link);
        played
    }

    impl Speaking {
        /// From the first rocket to the last spark, or to where they are ended.
        fn play(&mut self, s: &Link, shared: &Shared, headset: &Headset) -> anyhow::Result<()> {
            if !s.poses.poses_at(0.0, &mut self.stage.poses) {
                return Err(fault(GONE, None, GONE));
            }
            let Some(head) = self.stage.poses.first().filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute) else { return Ok(()) };
            let place = Place { eye: head.m.map(|row| row[3]), ahead: ahead_of(&head), seed: chance() };
            let variant = self.text.variant;
            let timer = HighResTimer::new();
            let (mut since, mut ends): (Option<Instant>, Option<f32>) = (None, None);
            let (asked, mut pictures, mut worst) = (Instant::now(), 0u32, 0.0f64);
            let (mut turn, mut before) = (None::<Instant>, None);
            loop {
                let t = since.map_or(0.0, |s| s.elapsed().as_secs_f32());
                if ends.is_none() && shared.stop.load(Ordering::Relaxed) {
                    ends = Some(t);
                }
                let share = ends.map_or(1.0, |e| 1.0 - (t - e) / FADE);
                let late = since.is_none() && asked.elapsed() > Duration::from_secs(3);
                if t >= variant.secs || share <= 0.0 || late || shared.drop.load(Ordering::Relaxed) || (since.is_none() && ends.is_some()) {
                    break;
                }
                timer.sleep(next_turn(headset.hz, s.poses.time_since_vsync().unwrap_or(0.0), turn.map(|t| t.elapsed().as_secs_f32())), true);
                let t = since.map_or(0.0, |s| s.elapsed().as_secs_f32());
                let began = Instant::now();
                turn = Some(began);
                if self.picture(s, &place, t, share, headset)? {
                    pictures += 1;
                    worst = worst.max(began.elapsed().as_secs_f64());
                    since.get_or_insert_with(Instant::now);
                    before.get_or_insert_with(|| self.stage.counts());
                    if t >= variant.lines[0] {
                        shared.told.locked().read = true;
                    }
                } else {
                    // (SteamVR reads all of them still: the last one stays for a frame.)
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            crate::overlay::vr_log::line(&format!(
                "the new year's thanks: {pictures} pictures in {:.2} s of {:.2}, {:.1} ms at worst, fineness {:.2}, {}", // i18n: not shown (a log's line)
                since.map_or(0.0, |s| s.elapsed().as_secs_f32()),
                variant.secs,
                worst * 1000.0,
                self.stage.thrift.fine(),
                self.stage.since(before.unwrap_or_else(|| self.stage.counts())),
            ));
            Ok(())
        }

        fn picture(&mut self, s: &Link, place: &Place, t: f32, share: f32, headset: &Headset) -> anyhow::Result<bool> {
            let moment = Moment { ahead: place.ahead, day: DAY, share, ..Moment::plain(t, place.seed, place.eye) };
            let (show, words) = (&self.text.show, &self.text.words);
            self.stage.picture(s, headset, FINEST, |engine, enc, targets, eyes, to, size| engine.draw_message(enc, show, targets, &moment, words, eyes, to, size))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::overlay::floating::screen::stand_in::ONE_TEST;
        use orbiters_openvr::{stand_in, Matrix34};

        /// Both eyes see the word and the lines, with fireworks and without, and at the end nothing is left. (No graphics card, no test.)
        #[test]
        fn both_eyes_read_them_and_nothing_stays() {
            let _one = ONE_TEST.locked();
            let was = *stand_in::controls().poses.locked();
            let client = vr::Client::connect_stand_in().unwrap();
            let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
            *stand_in::controls().poses.locked() = [[0.0, 1.6, 0.0], [-0.2, 1.1, -0.35], [0.2, 1.1, -0.35]].map(|[x, y, z]| Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]] });
            let headset = crate::overlay::worn::headset(&client, Some(90.0));
            for calm in [false, true] {
                let Ok(stage) = Stage3d::new(&link, None, "test.thanks", 9) else { break };
                let text = Text::new(&stage, "fr", calm).unwrap();
                let variant = text.variant;
                let mut it = Speaking { stage, text };
                let place = Place { eye: [0.0, 1.6, 0.0], ahead: [0.0, 0.0, -1.0], seed: 7 };
                let [word, lines] = [variant.word, variant.lines].map(|[a, b]| (a + b) * 0.5);
                for (t, share, light) in [(0.0, 1.0, false), (word, 1.0, true), (lines, 1.0, true), (lines, 0.0, false), (variant.secs, 1.0, false)] {
                    let until = Instant::now() + Duration::from_secs(5);
                    while !it.picture(&link, &place, t, share, &headset).unwrap() {
                        assert!(Instant::now() < until, "no picture was free");
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    let (pixels, size) = it.stage.board.read(&it.stage.overlay_side).unwrap();
                    // (With `ORBITERS_NEW_YEAR_PICTURES=<folder>` they are kept, to be looked at.)
                    if let Some(folder) = std::env::var_os("ORBITERS_NEW_YEAR_PICTURES").map(std::path::PathBuf::from).filter(|_| light) {
                        std::fs::create_dir_all(&folder).unwrap();
                        // Over a dark world and over a bright one.
                        for (world, over) in [("dark", [0.0; 3]), ("bright", [214.0, 222.0, 232.0])] {
                            let rgb: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [0, 1, 2].map(|k| (f32::from(p[k]) + over[k] * (1.0 - f32::from(p[3]) / 255.0)).min(255.0) as u8)).collect();
                            image::save_buffer(folder.join(format!("thanks-{}-{t:.0}-{world}.png", if calm { "calm" } else { "fireworks" })), &rgb, size[0], size[1], image::ExtendedColorType::Rgb8).unwrap();
                        }
                    }
                    // Letters are among the brightest there is, and stand in the middle of what each eye sees. (The word is of gold: less blue.)
                    let least = [150, 150, if light { 100 } else { 150 }];
                    let half = size[0] / 2;
                    let bright = [0, 1].map(|e| (0..size[1]).flat_map(|y| (0..half).map(move |x| ((y * size[0] + e * half + x) * 4) as usize)).filter(|o| pixels[*o..*o + 3].iter().zip(least).all(|(v, l)| *v > l)).count());
                    if light {
                        assert!(bright.iter().all(|b| *b > 2_000), "calm {calm}, {t:.1} s: {bright:?}");
                        assert!(bright[0].abs_diff(bright[1]) * 5 < bright[0].max(bright[1]), "both eyes: {bright:?}");
                    } else {
                        // (The first sparks of the fireworks are lit as it begins; calm, nothing is.)
                        let most = if t == 0.0 && !calm { 1_000 } else { 0 };
                        assert!(bright.iter().all(|b| *b <= most), "calm {calm}, {t:.1} s: {bright:?}");
                    }
                }
                it.stage.end(&link);
            }
            assert!(!stand_in::controls().overlays().iter().any(|(k, up, _)| k.contains("test.thanks") && *up));
            *stand_in::controls().poses.locked() = was;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Now = Now { worn: true, in_world: true, menu: false, camera: false, calls: false, button: false };

    #[test]
    fn nothing_open_is_covered_and_the_menu_button_ends_them() {
        assert!(HERE.quiet(false) && !HERE.ends(false, false));
        for n in [Now { worn: false, ..HERE }, Now { in_world: false, ..HERE }, Now { menu: true, ..HERE }, Now { calls: true, ..HERE }, Now { button: true, ..HERE }] {
            assert!(!n.quiet(false) && n.ends(false, false), "{n:?}");
        }
        // Held since before, it is no press. The camera alone keeps them from coming, and does not end them.
        assert!(!Now { button: true, ..HERE }.ends(false, true));
        let camera = Now { camera: true, ..HERE };
        assert!(!camera.quiet(false) && !camera.ends(false, false));
        // An owner tries them outside VRChat, too.
        let home = Now { in_world: false, ..HERE };
        assert!(home.quiet(true) && !home.ends(true, false));
    }

    #[test]
    fn only_an_owner_s_press_of_now_asks_for_them() {
        let now = Instant::now();
        let mut a = Asked::default();
        assert!(!a.step(4, true, now), "asked before the overlay began");
        assert!(a.step(5, true, now) && a.step(5, true, now + ASKED_FOR / 2));
        assert!(!a.step(5, true, now + ASKED_FOR), "not for ever");
        assert!(!a.step(6, false, now), "nobody else's");
        assert!(!a.step(6, true, now));
    }

    /// An owner's wish needs no date, and takes nothing from what was had.
    #[test]
    fn an_owner_sees_them_before_their_date() {
        let (mut host, now) = (ThanksHost::default(), Instant::now());
        let mut snap = Snapshot::new(Default::default());
        snap.new_year_trial = true;
        assert!(!host.wish(&snap, HERE, now).1);
        snap.settings.new_year.thanks_asked += 1;
        assert_eq!(host.wish(&snap, Now { menu: true, ..HERE }, now), (Say::Nothing, true), "once the menu it was asked in is closed");
        assert_eq!(host.wish(&snap, HERE, now), (Say::Now, true));
    }
}
