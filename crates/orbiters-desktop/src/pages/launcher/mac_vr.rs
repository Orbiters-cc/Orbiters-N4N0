//! Play in VR on a Mac (`orbiters_core::mac_vr`): a press starts VRChat, as on a PC. Only where something lacks (`vr status`), or a start came to nothing, the
//! guide shows: it leads through that a step at a time and then goes on by itself. Under the Play buttons, where the headset is meanwhile.

use super::super::auto_accept::para;
use super::super::block;
use super::{destinations, Cx, State};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::app_log::Word;
use orbiters_core::launcher::{Action, EngineSetup, Game, LaunchMode, LauncherState};
use orbiters_core::log_info;
use orbiters_core::mac_vr::{Headset, Link, MacVr, Need, PairCode, PairState, Quality, Stage, VrJob, VrRun, VrStatus, VrStop, TOOLS_TERMS};
use orbiters_core::vrchat_launch::LaunchSettings;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::anim;
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Variant};
use std::time::{Duration, Instant};

/// How often the open guide asks again, and how long its first line waits for an answer before the steps show without one.
const AGAIN: Duration = Duration::from_secs(2);
const ANSWER_WITHIN: Duration = Duration::from_secs(12);
/// How long a start asked for may take to be seen under way, and how long the guide stays once VRChat draws in the headset.
const START_WITHIN: Duration = Duration::from_secs(40);
const SEEN_FOR: Duration = Duration::from_secs(6);
/// How long a pairing waits for the headset before the page says what may be in the way, and how many digits it shows.
const PAIR_HINT: Duration = Duration::from_secs(30);
const DIGITS: usize = 6;

/// What a press of Play in VR goes on with once everything is there.
#[derive(Clone, Debug)]
pub(super) enum Go {
    /// Home's Play on this profile, into the place Where has chosen.
    Home(u32),
    /// An invite's or a friend's own button.
    Do(Action),
}

struct Setup {
    go: Go,
    /// Nothing is asked of the person, so nothing is shown but the button's and the line's own words.
    quiet: bool,
    /// Newer parts for the headset were asked for by this press.
    updating: bool,
    from: Rect,
    serial: u64,
    /// The answer waited for is one after this many.
    looks: u64,
    since: Instant,
    asked: Instant,
    /// "It is plugged in", said by the person: on to Developer Mode although this Mac sees nothing on the cable.
    plugged: bool,
    /// A headset is on this Mac's USB, whether or not it answers; `None` before it was looked, or when macOS does not say.
    usb: Option<bool>,
    /// The look under way.
    looking: Option<std::sync::mpsc::Receiver<Option<bool>>>,
    usb_at: Option<Instant>,
    /// The start asked for from here.
    going: Option<Going>,
    /// A start from here came to nothing (why, unless the person gave it up): the next one is their press.
    failed: Option<Option<String>>,
    /// VRChat ended a moment ago: the next start is taken from then on, and made by itself.
    wait: Option<Instant>,
    /// VRChat was first seen drawing in the headset.
    drew: Option<Instant>,
    said: Option<At>,
    /// How the headset is connected, as the person chose; what they chose here stands until the settings say it too.
    link: Link,
    chosen: Option<Link>,
    /// Not chosen, where there may be a choice: which steps there are is not known yet.
    undecided: bool,
    /// Over Wi-Fi. "It is installed", said by the person: this Mac cannot see the headset's app.
    has_app: bool,
    /// The headset shows digits although this Mac holds it for paired: once more, asked for by the person.
    pair_again: bool,
    /// When the pairing under way began, what is typed, and how many answers there were when that was sent.
    pairing: Option<Instant>,
    code: String,
    sent: Option<u32>,
    /// A picture's: nothing is asked.
    still: bool,
}

struct Going {
    since: Instant,
    /// Starts that had come to nothing by then ([`MacVr::refused`]).
    refused: u64,
    /// It was seen under way.
    up: bool,
}

/// The guide through what VR needs, as Home keeps it.
#[derive(Default)]
pub struct Guide {
    setup: Option<Setup>,
    serial: u64,
    /// Starts that came to nothing, as last seen; none before the first look.
    refused: Option<u64>,
    /// [`Setup::has_app`], for the next time it opens.
    has_app: bool,
}

impl Guide {
    pub(super) fn is_up(&self) -> bool {
        self.setup.as_ref().is_some_and(|setup| !setup.quiet)
    }

    /// A press is being carried out without the guide: the button says that it starts.
    pub(super) fn starts(&self) -> bool {
        self.setup.as_ref().is_some_and(|setup| setup.quiet)
    }

    /// Nobody looks at the page any more: a start asked for goes on without it. One that comes to nothing brings the guide with its reason ([`turn`]); one that played to its
    /// end while the page was not drawn would be taken for one that never came.
    pub(super) fn left(&mut self) {
        self.setup.take_if(|setup| setup.quiet && setup.going.is_some());
    }

    /// The seconds until a start without the guide goes on, after a VRChat that has just ended.
    fn waits(&self) -> Option<u64> {
        self.setup.as_ref().filter(|setup| setup.quiet).and_then(|setup| match setup.said {
            Some(At::Wait(seconds)) => Some(seconds),
            _ => None,
        })
    }

    fn open(&mut self, go: Go, from: Rect, looks: u64) -> &mut Setup {
        self.serial += 1;
        let now = Instant::now();
        let asked = now.checked_sub(AGAIN).unwrap_or(now);
        self.setup.insert(Setup {
            go, quiet: false, updating: false, from, serial: self.serial, looks, since: now, asked, plugged: false, usb: None, looking: None, usb_at: None, going: None, failed: None, wait: None, drew: None, said: None,
            link: Link::Cable, chosen: None, undecided: false, has_app: self.has_app, pair_again: false, pairing: None, code: String::new(), sent: None, still: false,
        })
    }

    /// A picture's guide, at what the picture's snapshot says.
    pub fn stage(&mut self, scene: &str) {
        let setup = self.open(Go::Home(0), Rect::from_min_size(pos2(300.0, 160.0), vec2(300.0, 84.0)), 0);
        setup.still = true;
        match scene {
            "step-looking" => setup.looks = u64::MAX,
            "step-developer" => setup.usb = Some(true),
            "step-developer-unseen" => setup.plugged = true,
            "step-wait" => setup.wait = Some(setup.since + Duration::from_secs(42)),
            "step-failed" => setup.failed = Some(Some(crate::controller::engine_words("vr_no_connection"))),
            "step-connecting" | "step-open" | "step-connected" | "step-lost" => setup.going = Some(Going { since: setup.since, refused: 0, up: true }),
            "wifi-pair" | "wifi-pair-failed" => setup.has_app = true,
            "wifi-waiting-long" => setup.pairing = now_before(PAIR_HINT),
            "wifi-code" => setup.code = "123".into(),
            "wifi-failed" => setup.failed = Some(Some(crate::controller::engine_words_over_wifi("vr_no_connection"))),
            "wifi-connecting" | "wifi-open" | "wifi-allow" | "wifi-connected" | "wifi-lost" => setup.going = Some(Going { since: setup.since, refused: 0, up: true }),
            "step-drawing" | "wifi-drawing" => (setup.going, setup.drew) = (Some(Going { since: setup.since, refused: 0, up: true }), Some(setup.since)),
            _ => {}
        }
    }
}

fn now_before(ago: Duration) -> Option<Instant> {
    Instant::now().checked_sub(ago)
}

/// Play in VR, pressed on the button at `from`: VRChat starts, and the guide comes only for what lacks.
pub(super) fn press(state: &mut State, go: Go, from: Rect) {
    if state.vr.starts() {
        return;
    }
    let what = match go { Go::Home(_) => "Play", Go::Do(_) => "a place's own button" }; // i18n: not shown (the log)
    log_info!("Play in VR: pressed on {what}, VRChat {game}", what = Word(what), game = Word(game_word(&state.data.game))); // i18n: not shown (the log)
    let looks = state.data.vr.looks;
    state.vr.open(go, from, looks).quiet = true;
}

/// Whether the guide has something to ask or to explain at `at`.
fn speaks(at: At, vr: &MacVr, updating: bool) -> bool {
    match at {
        At::Look | At::Going | At::Drawing | At::Wait(_) | At::Aside => false,
        // (Newer parts are got without a question.)
        At::Step(0) => !(vr.job.is_some() || updating),
        At::Choose | At::Close | At::Step(_) | At::Again => true,
    }
}

fn game_word(game: &Game) -> &'static str {
    // i18n: not shown (the log)
    match game {
        Game::NotRunning => "does not run", // i18n: not shown (the log)
        Game::Starting(_) => "starts", // i18n: not shown (the log)
        Game::Running(LaunchMode::Vr) => "runs in VR", // i18n: not shown (the log)
        Game::Running(LaunchMode::Desktop) => "runs on the desktop", // i18n: not shown (the log)
        Game::NotInstalled | Game::NoEngine => "is not set up", // i18n: not shown (the log)
    }
}

/// Where the guide is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// The first answer is on its way.
    Look,
    /// How the headset is to be connected: the person's choice.
    Choose,
    /// A VRChat runs on the desktop.
    Close,
    /// Something lacks: this one of [`steps`].
    Step(usize),
    /// VRChat ended a moment ago: this many seconds until it starts.
    Wait(u64),
    /// What runs VRChat is set up first, on Home itself.
    Aside,
    /// Nothing lacks, and a start from here came to nothing: the person's press.
    Again,
    /// It starts, or runs without a picture in the headset yet.
    Going,
    Drawing,
}

impl At {
    fn word(self, link: Link) -> &'static str {
        // i18n: not shown (the log)
        match self {
            At::Choose => "how to connect the headset", // i18n: not shown (the log)
            At::Step(1) if link == Link::Wifi => "the app from Meta's store", // i18n: not shown (the log)
            At::Step(2) if link == Link::Wifi => "the pairing", // i18n: not shown (the log)
            At::Look => "looking for the headset", // i18n: not shown (the log)
            At::Close => "VRChat runs on the desktop: it closes first", // i18n: not shown (the log)
            At::Step(0) => "the parts", // i18n: not shown (the log)
            At::Step(1) => "the headset on the cable", // i18n: not shown (the log)
            At::Step(2) => "Developer Mode", // i18n: not shown (the log)
            At::Step(3) => "USB debugging allowed", // i18n: not shown (the log)
            At::Step(_) => "the streaming app", // i18n: not shown (the log)
            At::Wait(_) => "VRChat ended a moment ago: it starts after its wait", // i18n: not shown (the log)
            At::Aside => "VRChat is set up first", // i18n: not shown (the log)
            At::Again => "a start came to nothing, the next is their press", // i18n: not shown (the log)
            At::Going => "the start", // i18n: not shown (the log)
            At::Drawing => "VRChat draws in the headset", // i18n: not shown (the log)
        }
    }

    /// The step the list stands at; none before anything is known.
    fn step(self, link: Link) -> Option<usize> {
        match self {
            At::Look | At::Choose | At::Close | At::Aside => None,
            At::Step(step) => Some(step),
            At::Again | At::Going | At::Wait(_) => Some(steps(link).len() - 1),
            At::Drawing => Some(steps(link).len()),
        }
    }
}

/// Takes in what the engine and the game say since the last frame, and says where that leaves the guide. `making`: a new instance is made for the start.
fn stand(setup: &mut Setup, data: &LauncherState, launch: &LaunchSettings, making: bool) -> At {
    let vr = &data.vr;
    let launch = LaunchSettings { mac_vr_link: setup.chosen.or(launch.mac_vr_link), ..launch.clone() };
    (setup.link, setup.undecided) = (launch.mac_vr_link.unwrap_or_default(), launch.mac_vr_link.is_none() && vr.knows_wifi);
    let flat = data.game == Game::Running(LaunchMode::Desktop);
    let in_vr = matches!(data.game, Game::Starting(LaunchMode::Vr) | Game::Running(LaunchMode::Vr));
    let setting_up = matches!(&data.engine_setup, Some(step) if !matches!(step, EngineSetup::Failed(_)));
    if setup.going.is_some() && setting_up && matches!(data.game, Game::NotInstalled | Game::NoEngine) {
        return At::Aside;
    }
    if setup.still {
        // (A picture stands as it was staged.)
    } else if let Some(going) = setup.going.as_mut() {
        going.up |= in_vr;
        let busy = making || matches!(data.game, Game::Starting(_)) || setting_up || data.engine_trouble.as_ref().is_some_and(|t| t.repairing);
        // (What is said and what runs may come a moment apart: a start that failed is over, whatever still shows as starting.)
        let over = if vr.refused > going.refused {
            Some(vr.stopped.as_ref().map(|stop| stop.why.clone()))
        } else if in_vr || busy {
            None
        } else if going.up || flat {
            Some(None)
        } else {
            (going.since.elapsed() >= START_WITHIN).then(|| Some(tr("VRChat did not start.").to_string()))
        };
        if let Some(why) = over {
            // Back to what lacks, as the engine sees it now.
            let wait = vr.stopped.as_ref().filter(|_| vr.refused > going.refused).and_then(|stop| stop.wait);
            setup.wait = wait.map(|seconds| Instant::now() + Duration::from_secs(seconds));
            (setup.going, setup.failed, setup.drew) = (None, wait.is_none().then_some(why), None);
            (setup.looks, setup.since, setup.asked) = (vr.looks, Instant::now(), Instant::now().checked_sub(AGAIN).unwrap_or(setup.asked));
        }
    }
    if setup.going.is_some() {
        if data.game == Game::Running(LaunchMode::Vr) && vr.run.is_some_and(|run| matches!(run.state, Stage::Connected | Stage::Back) && run.fps.is_some_and(|fps| fps > 0.0)) {
            setup.drew.get_or_insert_with(Instant::now);
        }
        return if setup.drew.is_some() { At::Drawing } else { At::Going };
    }
    if flat {
        // (What the headset is like is asked once that one is closed.)
        (setup.looks, setup.since) = (vr.looks, Instant::now());
        return At::Close;
    }
    if let Some(until) = setup.wait {
        let left = until.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            (setup.looks, setup.since) = (vr.looks, Instant::now());
            return At::Wait(left.as_secs() + 1);
        }
        setup.wait = None;
    }
    // A newer engine is on its way: what it can do decides the steps.
    if (vr.engine.is_some() || vr.engine_asked) && vr.pairing.is_none() && vr.job.is_none() {
        (setup.looks, setup.since) = (vr.looks, Instant::now());
        return At::Look;
    }
    // What was whole when last looked at is over Wi-Fi: the start itself says if that is over. (A cable is looked at first: it may be out.)
    if setup.quiet && launch.mac_vr_link == Some(Link::Wifi) && setup.failed.is_none() && vr.job.is_none() && vr.pairing.is_none() && vr.status.as_ref().is_some_and(|status| status.lacks(Link::Wifi).is_none()) {
        return At::Going;
    }
    // (Whether Wi-Fi is a choice hangs on the invitation, read once in a run.)
    if (vr.looks <= setup.looks || (vr.knows_wifi && !vr.invitation_known)) && setup.since.elapsed() < ANSWER_WITHIN {
        return At::Look;
    }
    if vr.asks_link(&launch) && vr.pairing.is_none() {
        setup.failed = None;
        return At::Choose;
    }
    match &vr.pairing {
        Some(pairing) => {
            setup.pairing.get_or_insert_with(Instant::now);
            setup.pair_again &= pairing.state != PairState::Paired;
        }
        None => (setup.pairing, setup.sent) = (None, None),
    }
    if setup.link == Link::Wifi && (vr.pairing.is_some() || setup.pair_again) {
        setup.failed = None;
        return At::Step(2);
    }
    match vr.status.as_ref().map(|status| status.lacks(setup.link)) {
        Some(None) if vr.job.is_none() && vr.look_failed.is_none() && vr.looks > setup.looks && setup.failed.is_none() => At::Going,
        // (What was put there is seen a moment before its job is over.)
        Some(None) if vr.job.is_some() && setup.failed.is_none() => At::Step(if vr.job == Some(VrJob::InstallApp) { 4 } else { 0 }),
        Some(None) => At::Again,
        _ => {
            // Something does lack: once it is there, the start goes on by itself.
            setup.failed = None;
            At::Step(step(vr.status.as_ref(), setup))
        }
    }
}

/// The guide, once a frame: what changed taken in, the start asked for when nothing lacks (any more), and its dialog. A start in the headset that came to nothing
/// for a reason of VR's opens it, wherever it was asked for.
pub(super) fn turn(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let data = state.data.clone();
    let vr = &data.vr;
    let clock = anim::time(ui.ctx());
    let new = state.vr.refused.replace(vr.refused).is_some_and(|before| vr.refused > before);
    if new && state.vr.setup.is_none() && vr.plays(&cx.snap.settings.launch) && vr.stopped.as_ref().is_some_and(VrStop::of_vr) {
        let go = Go::Home(super::states::next_here(&super::states::profiles(&data, state.added_profile), state.chosen_profile));
        let from = Rect::from_min_size(ui.cursor().min, vec2(200.0, 84.0));
        state.vr.open(go, from, vr.looks).failed = Some(vr.stopped.as_ref().map(|stop| stop.why.clone()));
    }
    let Some(mut setup) = state.vr.setup.take() else { return };
    let making = state.places.making().is_some();
    let at = stand(&mut setup, &data, &cx.snap.settings.launch, making);
    if at == At::Aside {
        return;
    }
    let same = |said: At| said == at || matches!((said, at), (At::Wait(_), At::Wait(_)));
    if !setup.still {
        if !setup.said.is_some_and(same) {
            log_info!("Play in VR: {at}", at = Word(at.word(setup.link))); // i18n: not shown (the log)
        }
        setup.said = Some(at);
    }
    if setup.quiet {
        // It is in the headset, or the person gave it up or quit VRChat: there is nothing more to do.
        if at == At::Drawing || setup.failed == Some(None) {
            return;
        }
        if at == At::Step(0) && vr.job.is_none() && !setup.updating && vr.failed.is_none() && vr.status.as_ref().is_some_and(VrStatus::outdated) {
            setup.updating = true;
            state.act(cx, clock, Action::VrJob(VrJob::install(setup.link)));
        } else if setup.updating && vr.failed.is_some() {
            setup.updating = false;
        }
        setup.quiet = !speaks(at, vr, setup.updating);
    }
    if at == At::Going && setup.going.is_none() && !setup.still {
        match state.places.held().filter(|_| matches!(setup.go, Go::Home(_))) {
            // The place chosen in Where closed meanwhile.
            Some(why) => setup.failed = Some(Some(why.to_owned())),
            None => {
                setup.going = Some(Going { since: Instant::now(), refused: vr.refused, up: false });
                start(state, cx, clock, setup.go.clone());
            }
        }
    }
    if !setup.still {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        if matches!(at, At::Look | At::Choose | At::Step(_) | At::Again) && vr.job.is_none() && setup.asked.elapsed() >= AGAIN {
            setup.asked = Instant::now();
            state.act(cx, clock, Action::LookVr);
        }
    }
    look_at_usb(&mut setup, at);
    if setup.quiet {
        state.vr.setup = Some(setup);
        return;
    }
    let mut asked = None;
    let closed = show(ui, &mut setup, &data, at, &mut asked);
    match asked {
        Some(Press::Job(job)) => state.act(cx, clock, Action::VrJob(job)),
        Some(Press::Stop) => cx.ctl.stop_download(crate::controller::downloads::MAC_VR),
        Some(Press::Terms) => {
            let terms = vr.status.as_ref().map_or(TOOLS_TERMS, |s| s.tools.terms()).to_owned();
            if let Err(e) = crate::controller::open_url(&terms) {
                cx.toasts.push(ui.ctx(), orbiters_ui::toast::Kind::Error, format!("{e:#}"));
            }
        }
        Some(Press::Plugged(yes)) => setup.plugged = yes,
        Some(Press::Link(link)) => {
            log_info!("Play in VR: they chose {link}", link = Word(match link { Link::Cable => "the cable", Link::Wifi => "Wi-Fi" })); // i18n: not shown (the log)
            let base = cx.snap.settings.clone();
            let mut draft = base.clone();
            draft.launch.mac_vr_link = Some(link);
            crate::pages::form::save(cx.ctl, &base, &draft);
            (setup.chosen, setup.failed, setup.pair_again) = (Some(link), None, false);
        }
        Some(Press::Invitation) => {
            // (Checked where it was read; and once more before it is opened, whoever passed it on.)
            if let Some(Err(e)) = invitation(vr).map(crate::controller::open_url) {
                cx.toasts.push(ui.ctx(), orbiters_ui::toast::Kind::Error, format!("{e:#}"));
            }
        }
        Some(Press::CopyInvitation) => {
            if let Some(address) = invitation(vr) {
                ui.ctx().copy_text(address.to_owned());
                cx.toasts.push(ui.ctx(), orbiters_ui::toast::Kind::Success, tr("Copied."));
            }
        }
        Some(Press::HasApp(yes)) => (setup.has_app, state.vr.has_app) = (yes, yes),
        Some(Press::Pair) => {
            (setup.code, setup.sent, setup.pairing) = (String::new(), None, None);
            state.act(cx, clock, Action::PairVr);
        }
        Some(Press::Code) => {
            setup.sent = vr.pairing.as_ref().map(|pairing| pairing.answers);
            state.act(cx, clock, Action::PairVrCode(PairCode(std::mem::take(&mut setup.code))));
        }
        Some(Press::StopPair) => state.act(cx, clock, Action::StopPairVr),
        Some(Press::PairAgain) => {
            if setup.going.take().is_some() {
                state.act(cx, clock, Action::StopVrStart);
            }
            (setup.pair_again, setup.failed, setup.drew) = (true, None, None);
            (setup.looks, setup.since) = (vr.looks, Instant::now());
        }
        #[cfg(target_os = "macos")]
        Some(Press::NetworkSettings) => {
            if let Err(e) = crate::pages::network::open_local_network() {
                cx.toasts.push(ui.ctx(), orbiters_ui::toast::Kind::Error, tr!("System Settings did not open: {error}", error = e));
            }
        }
        #[cfg(not(target_os = "macos"))]
        Some(Press::NetworkSettings) => {}
        Some(Press::Meta(page)) => {
            if let Err(e) = crate::controller::open_url(page) {
                cx.toasts.push(ui.ctx(), orbiters_ui::toast::Kind::Error, format!("{e:#}"));
            }
        }
        Some(Press::Play) => {
            // The start itself is the next frame's, if nothing came to lack meanwhile.
            setup.failed = None;
            (setup.looks, setup.since, setup.asked) = (vr.looks, Instant::now(), Instant::now().checked_sub(AGAIN).unwrap_or(setup.asked));
        }
        Some(Press::Desktop) => {
            // Their own choice, instead of the headset.
            if let Go::Home(profile) = setup.go {
                log_info!("Play in VR: they chose the desktop instead"); // i18n: not shown (the log)
                destinations::play(state, cx, clock, LaunchMode::Desktop, Some(profile));
                return;
            }
        }
        Some(Press::StopStart) => state.act(cx, clock, Action::StopVrStart),
        Some(Press::CloseGame) => state.act(cx, clock, Action::CloseForVr),
        None => {}
    }
    if closed && vr.pairing.is_some() && !setup.still {
        state.act(cx, clock, Action::StopPairVr);
    }
    if !closed {
        state.vr.setup = Some(setup);
    } else if at != At::Drawing && !setup.still {
        log_info!("Play in VR: the guide was closed at {at}", at = Word(at.word(setup.link))); // i18n: not shown (the log)
    }
}

/// Whether a headset is on the cable at all, looked at again and again on a thread of its own, at the two steps that go by it alone.
fn look_at_usb(setup: &mut Setup, at: At) {
    if let Some(said) = setup.looking.as_ref().map(|looking| looking.try_recv()) {
        match said {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            Ok(seen) => {
                if seen != setup.usb {
                    log_info!("Play in VR: headset on USB: {seen}", seen = Word(match seen { Some(true) => "yes", Some(false) => "no", None => "not known" })); // i18n: not shown (the log)
                }
                setup.usb = seen;
            }
        }
        setup.looking = None;
    }
    // (With the engine's own looks. A test's or a picture's is what it says it is.)
    if cfg!(test) || setup.still || !cfg!(target_os = "macos") || setup.link != Link::Cable || !matches!(at, At::Step(1 | 2)) || setup.usb_at.is_some_and(|last| last.elapsed() < AGAIN) {
        return;
    }
    setup.usb_at = Some(Instant::now());
    let (says, said) = std::sync::mpsc::channel();
    if orbiters_core::threads::start("headset-on-usb", move || {
        let _ = says.send(crate::mac_usb::headset());
    }) {
        setup.looking = Some(said);
    }
}

fn start(state: &mut State, cx: &Cx, clock: f64, go: Go) {
    match go {
        Go::Home(profile) => destinations::play(state, cx, clock, LaunchMode::Vr, Some(profile)),
        Go::Do(action) => state.act(cx, clock, action),
    }
}

/// Where a developer organization is made (its own page is behind Meta's sign-in).
/// The two pages Meta wants done before its phone app shows Developer Mode at all (owner, 2026-12-28: an account alone was not enough).
const ORGANIZATION_PAGE: &str = "https://developers.meta.com/vr/manage/organizations/create/"; // i18n: not shown (an address)
const VERIFY_PAGE: &str = "https://developers.meta.com/vr/manage/verify/"; // i18n: not shown (an address)

enum Press {
    Job(VrJob),
    Stop,
    Terms,
    /// One of Meta's pages, by its address.
    Meta(&'static str),
    /// "It is plugged in", or back from it.
    Plugged(bool),
    /// How the headset is connected from now on.
    Link(Link),
    Invitation,
    CopyInvitation,
    /// "It is installed", or back from it.
    HasApp(bool),
    Pair,
    /// The digits typed, whole.
    Code,
    StopPair,
    PairAgain,
    NetworkSettings,
    Play,
    StopStart,
    CloseGame,
    Desktop,
}

const STEPS: [&str; 6] = [
    mark("Download the parts for the headset"),
    mark("Plug the headset in"),
    mark("Turn on Developer Mode"),
    mark("Allow USB debugging in the headset"),
    mark("Install the streaming app on the headset"),
    mark("Start VRChat in the headset"),
];

const WIFI_STEPS: [&str; 4] = [
    mark("Download the parts for the headset"),
    mark("Get the app Orbiters VR"),
    mark("Pair the headset"),
    mark("Start VRChat in the headset"),
];

fn steps(link: Link) -> &'static [&'static str] {
    match link {
        Link::Cable => &STEPS,
        Link::Wifi => &WIFI_STEPS,
    }
}

/// Meta's page the headset's app is got from: none that is not Meta's is ever opened or copied.
fn invitation(vr: &MacVr) -> Option<&str> {
    vr.invitation.as_deref().filter(|address| orbiters_core::mac_vr::metas(address))
}

/// The step what lacks belongs to.
fn step(status: Option<&VrStatus>, setup: &Setup) -> usize {
    match status.map(|status| status.lacks(setup.link)) {
        None | Some(Some(Need::Parts)) => 0,
        Some(Some(Need::Pair)) => if setup.has_app { 2 } else { 1 },
        Some(Some(Need::Headset)) => {
            let silent = status.is_some_and(|s| s.headset.state == Headset::None);
            if silent && (setup.plugged || setup.usb == Some(true)) { 2 } else { 1 }
        }
        Some(Some(Need::Allow)) => 3,
        Some(Some(Need::App)) => 4,
        Some(None) => steps(setup.link).len() - 1,
    }
}

/// The dialog; whether it was closed.
fn show(ui: &Ui, setup: &mut Setup, data: &LauncherState, at: At, asked: &mut Option<Press>) -> bool {
    let vr = &data.vr;
    let ctx = ui.ctx().clone();
    let id = Id::unique(("mac-vr-setup", setup.serial));
    let title = match at {
        At::Look => tr("Play in VR"),
        At::Choose => tr("How do you want to connect the headset?"),
        At::Close => tr("VRChat is open on this Mac"),
        At::Step(_) => tr("Get your headset ready"),
        At::Again => tr("VRChat is not in your headset yet"),
        At::Going | At::Wait(_) | At::Aside => tr("VRChat starts in your headset"),
        At::Drawing => tr("VRChat is in your headset"),
    };
    if setup.drew.is_some_and(|drew| drew.elapsed() >= SEEN_FOR) && !setup.still {
        dialog::close(&ctx, id);
    }
    let mut close = false;
    let response = Dialog::new(id, setup.from, title).glyph(icons::VIRTUAL_REALITY).width(620.0).footer(true).show(&ctx, |ui, part| match part {
        Part::Body => {
            match at {
                At::Close => para(ui, tr("VRChat runs without the headset now, and only one VRChat can run at a time. Close it, and it starts in your headset by itself."), 13.0, theme::fg_2()),
                At::Look => match vr.engine {
                    Some(percent) => waiting(ui, &tr!("Downloading what VR needs: {percent} %", percent = percent)),
                    None if vr.engine_asked => waiting(ui, tr("Looking for a newer engine…")),
                    None => waiting(ui, tr("Looking for your headset…")),
                },
                At::Choose => choose(ui, vr, asked),
                // (Said before the steps: nobody goes through them to find it out in the headset.)
                At::Step(_) | At::Again if setup.link == Link::Wifi => {
                    para(ui, tr("The sound stays on this Mac: you hear VRChat from the Mac, not from the headset."), 13.0, theme::fg_2());
                    ui.add_space(6.0);
                }
                _ => {}
            }
            let all = steps(setup.link);
            let none = matches!(at, At::Close | At::Choose) || (at == At::Look && setup.undecided);
            for (i, name) in all.iter().enumerate().filter(|_| !none) {
                let now = at.step(setup.link) == Some(i);
                let old = i == 0 && now && vr.status.as_ref().is_some_and(VrStatus::outdated);
                heading(ui, i, at.step(setup.link), if old { tr("Update the parts for the headset") } else { tr(name) });
                if now {
                    ui.horizontal_top(|ui| {
                        ui.add_space(34.0);
                        ui.vertical(|ui| {
                            match at {
                                At::Step(step) => body(ui, setup, vr, step, asked),
                                At::Again => again(ui, setup, vr),
                                At::Wait(seconds) => waiting(ui, &tr!("VRChat closed a moment ago and needs a short pause. It starts by itself in {seconds} s.", seconds = seconds)),
                                _ => going(ui, data, setup.link, asked),
                            }
                            buttons(ui, setup, vr, at, asked);
                        });
                    });
                    ui.add_space(8.0);
                }
            }
            if at == At::Drawing {
                ui.add_space(4.0);
                match setup.link {
                    Link::Cable => para(ui, tr("Put the headset on: VRChat is there. Keep the cable plugged in while you play."), 13.0, theme::fg_2()),
                    Link::Wifi => {
                        para(ui, tr("Put the headset on: VRChat is there. The sound comes from this Mac."), 13.0, theme::fg_2());
                        ui.add_space(4.0);
                        stutters(ui);
                    }
                }
            }
            ui.add_space(6.0);
        }
        Part::Footer => {
            if at == At::Close {
                buttons(ui, setup, vr, at, asked);
            }
            // (From the right.)
            if Button::new(if at == At::Close { tr("Cancel") } else { tr("Close") }).variant(Variant::Ghost).id_salt("mac-vr-close").show(ui).clicked() {
                close = true;
            }
            if matches!(at, At::Step(_) | At::Again) && vr.offers_wifi() && vr.job.is_none() && vr.pairing.is_none() {
                let (label, other) = match setup.link {
                    Link::Wifi => (tr("Use a USB cable instead"), Link::Cable),
                    Link::Cable => (tr("Use Wi-Fi instead"), Link::Wifi),
                };
                if Button::new(label).variant(Variant::Ghost).id_salt("mac-vr-other-link").show(ui).clicked() {
                    *asked = Some(Press::Link(other));
                }
            }
        }
    });
    if close {
        dialog::close(&ctx, id);
    }
    response.closed
}

/// Before the steps: over Wi-Fi or with a cable, each with what it takes; or, where Wi-Fi was chosen and is not to be had any more, that.
fn choose(ui: &mut Ui, vr: &MacVr, asked: &mut Option<Press>) {
    let mut way = |ui: &mut Ui, name: &str, about: &str, label: &str, glyph: &'static str, variant: Variant, link: Link| {
        ui.add_space(14.0);
        if !name.is_empty() {
            ui.label(Txt::new(name, 14.0).weight(weight::SEMIBOLD).color(theme::fg()).job(ui.available_width()));
            ui.add_space(2.0);
            para(ui, about, 13.0, theme::fg_2());
            ui.add_space(8.0);
        }
        if widgets::activated_fresh(&Button::new(label).icon(glyph).variant(variant).id_salt(("mac-vr-link", link)).show(ui)) {
            *asked = Some(Press::Link(link));
        }
    };
    if !vr.offers_wifi() {
        para(ui, tr("A headset cannot be set up over Wi-Fi right now. You can play with a USB cable, or try again later."), 13.0, theme::fg_2());
        way(ui, "", "", tr("Use a USB cable"), icons::VIRTUAL_REALITY, Variant::Secondary, Link::Cable);
        return;
    }
    para(ui, tr("Either way the sound stays on this Mac: you hear VRChat from the Mac, not from the headset."), 13.0, theme::fg_2());
    way(ui, tr("Over Wi-Fi"), tr("No cable, and no Developer Mode. The headset gets a free app from Meta's store."), tr("Use Wi-Fi"), icons::BROADCAST, Variant::Primary, Link::Wifi);
    way(ui, tr("With a USB cable"), tr("A steadier picture. The headset needs Developer Mode."), tr("Use a USB cable"), icons::LINK_SIMPLE, Variant::Secondary, Link::Cable);
    ui.add_space(12.0);
    para(ui, tr("You can change this later in Settings, Play VRChat."), 13.0, theme::fg_3());
}

fn stutters(ui: &mut Ui) {
    para(ui, tr("If the picture stutters, connect this Mac to the router with a cable, and the headset to its 5 GHz Wi-Fi."), 13.0, theme::fg_3());
}

/// macOS asks whether N4N0 may find devices on the network, or was told no.
fn allow_network(ui: &mut Ui, asked: &mut Option<Press>) {
    para(ui, tr("macOS asks whether N4N0 may find devices on your network: choose Allow."), 13.0, theme::fg_2());
    ui.add_space(4.0);
    para(ui, tr("No question? In System Settings, open Privacy & Security, Local Network, and turn N4N0 on."), 13.0, theme::fg_3());
    ui.add_space(8.0);
    if Button::new(tr("Open System Settings")).icon(icons::GEAR_SIX).variant(Variant::Secondary).size(widgets::Size::Sm).id_salt("mac-vr-network").show(ui).clicked() {
        *asked = Some(Press::NetworkSettings);
    }
}

/// The start under way: what the headset does, and what the person does there.
fn going(ui: &mut Ui, data: &LauncherState, link: Link, asked: &mut Option<Press>) {
    let starting = data.game != Game::Running(LaunchMode::Vr);
    if starting && link == Link::Wifi {
        match data.vr.run.map(|run| run.state) {
            Some(Stage::AllowNetwork) => {
                allow_network(ui, asked);
                return waiting(ui, tr("Waiting for your answer…"));
            }
            Some(Stage::OpenTheApp) => {
                para(ui, tr("Put the headset on and open Orbiters VR in its library."), 13.0, theme::fg_2());
                ui.add_space(4.0);
                para(ui, tr("It shows six digits? Then it is no longer paired with this Mac: pair it again."), 13.0, theme::fg_3());
                return waiting(ui, tr("Waiting for the headset…"));
            }
            _ => {}
        }
    }
    match data.vr.run.and_then(|run| run_words(Some(run), true, link)).filter(|_| starting) {
        Some((_, true)) => {
            para(ui, tr("The app did not open by itself. Put the headset on and open it there:"), 13.0, theme::fg_2());
            lines(ui, 1, &[tr("Open the headset's app library."), tr("Choose Unknown Sources in the list at the top right."), tr("Open OXRSys, and leave it open.")]);
            waiting(ui, tr("Waiting for the app in the headset…"));
        }
        Some((words, _)) => waiting(ui, &words),
        None if starting => waiting(ui, tr("Starting VRChat…")),
        None => match run_words(data.vr.run, false, link) {
            Some((words, true)) => told(ui, &words),
            _ => waiting(ui, tr("The headset is connected: VRChat is opening.")),
        },
    }
}

/// Nothing lacks, and a start came to nothing: why, and what is left to try.
fn again(ui: &mut Ui, setup: &Setup, vr: &MacVr) {
    match setup.failed.as_ref().and_then(|why| why.as_deref()) {
        Some(why) => para(ui, why, 13.0, theme::WARN),
        None if setup.link == Link::Wifi => para(ui, tr("Everything is ready. Keep this Mac and the headset on the same Wi-Fi."), 13.0, theme::fg_2()),
        None => para(ui, tr("Everything is ready. Keep the cable plugged in and the headset awake."), 13.0, theme::fg_2()),
    }
    if setup.link == Link::Wifi {
        if !setup.failed.as_ref().is_some_and(Option::is_some) {
            ui.add_space(6.0);
            stutters(ui);
        }
    } else if vr.status.as_ref().and_then(|s| s.app.as_ref()).is_some_and(|app| app.known == Some(false)) {
        ui.add_space(6.0);
        para(ui, tr("The headset has another version of the streaming app. If VR does not start, install the one N4N0 uses."), 13.0, theme::fg_3());
    }
    if vr.job == Some(VrJob::InstallApp) {
        waiting(ui, tr("Installing it on the headset…"));
    }
    failed(ui, vr, VrJob::InstallApp);
    if let Some(why) = vr.look_failed.as_ref().filter(|_| !setup.still) {
        told(ui, why);
    }
}

/// What to do one after the other, each on its own line with its number, from `first` on.
fn lines(ui: &mut Ui, first: usize, all: &[&str]) {
    ui.add_space(6.0);
    for (i, words) in all.iter().enumerate() {
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 19.0), Sense::hover());
            widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(format!("{}.", i + first), 13.0).weight(weight::SEMIBOLD).color(theme::fg_3()));
            ui.vertical(|ui| para(ui, words, 13.0, theme::fg_2()));
        });
    }
}

/// A step's line: done, now, or to come.
fn heading(ui: &mut Ui, i: usize, at: Option<usize>, name: &str) {
    let (done, now) = (at.is_some_and(|at| i < at), at == Some(i));
    let color = if now { theme::fg() } else { theme::fg_3() };
    let room = ui.available_width() - 34.0;
    let galley = ui.painter().layout_job(Txt::new(name, 14.0).weight(if now { weight::SEMIBOLD } else { weight::MEDIUM }).color(color).line_height(20.0).job(room));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y.max(20.0) + 8.0), Sense::hover());
    let p = ui.painter();
    let c = pos2(r.left() + 11.0, r.top() + 14.0);
    if done {
        widgets::icon(p, c, icons::CHECK_CIRCLE, 18.0, theme::accent());
    } else {
        let n = Txt::new((i + 1).to_string(), 13.0).weight(weight::SEMIBOLD).color(if now { theme::accent() } else { theme::fg_3() });
        widgets::text(p, c, Align2::CENTER_CENTER, &n);
    }
    p.galley(pos2(r.left() + 34.0, r.top() + 4.0), galley, color);
}

fn waiting(ui: &mut Ui, words: &str) {
    ui.add_space(8.0);
    let room = ui.available_width() - 24.0;
    let galley = ui.painter().layout_job(Txt::new(words, 13.0).color(theme::fg_3()).line_height(19.0).job(room));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), Sense::hover());
    orbiters_ui::feedback::spinner(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.5), 7.0, 2.0, theme::accent());
    ui.painter().galley(pos2(r.left() + 24.0, r.top()), galley, theme::fg_3());
}

fn failed(ui: &mut Ui, vr: &MacVr, job: VrJob) {
    if let Some((_, why)) = vr.failed.as_ref().filter(|(of, _)| *of == job && vr.job.is_none()) {
        ui.add_space(8.0);
        para(ui, why, 13.0, theme::WARN);
    }
}

/// What the step `at` asks for, and how it stands.
fn body(ui: &mut Ui, setup: &mut Setup, vr: &MacVr, at: usize, asked: &mut Option<Press>) {
    let status = vr.status.as_ref();
    let parts = VrJob::install(setup.link);
    if at == 0 && status.is_none() {
        match &vr.look_failed {
            Some(why) => para(ui, why, 13.0, theme::WARN),
            None => waiting(ui, tr("Looking for your headset…")),
        }
        return;
    }
    match at {
        1 if setup.link == Link::Wifi => get_the_app(ui),
        2 if setup.link == Link::Wifi => pair(ui, setup, vr, asked),
        0 => {
            let needs = match status.map_or(0, |status| status.to_download(setup.link)) {
                _ if status.is_some_and(VrStatus::outdated) => tr("N4N0 needs a newer version of what sends VRChat's picture to the headset.").to_string(),
                0 => tr("N4N0 downloads what sends VRChat's picture to the headset.").to_string(),
                bytes => tr!("N4N0 downloads what sends VRChat's picture to the headset: {size}.", size = orbiters_ui::format::bytes(bytes as f64)),
            };
            para(ui, &needs, 13.0, theme::fg_2());
            if setup.link == Link::Cable && status.is_some_and(|s| !s.tools.installed) {
                ui.add_space(4.0);
                para(ui, tr("Google's platform-tools, which reach the headset over the cable, come from Google. By downloading them you accept Google's terms."), 13.0, theme::fg_2());
            }
            if vr.job.is_some_and(VrJob::downloads) {
                let words = match vr.percent {
                    Some(percent) => tr!("Downloading: {percent} %", percent = percent),
                    None => tr("Downloading…").to_string(),
                };
                waiting(ui, &words);
                if let Some(percent) = vr.percent {
                    ui.add_space(8.0);
                    // (Not the storage bar, which turns to a warning's colours as it fills.)
                    bar(ui, percent as f32 / 100.0);
                }
            }
            failed(ui, vr, parts);
        }
        1 => {
            para(ui, tr("Plug it into this Mac itself with a USB cable that carries data (some only charge), and keep the headset awake."), 13.0, theme::fg_2());
            match status.map(|s| s.headset.state).unwrap_or_default() {
                Headset::Several => told(ui, tr("Several devices are plugged in: leave only the headset.")),
                Headset::Unsupported => told(ui, tr("What is plugged in is no Quest headset N4N0 knows. Unplug it and plug in your Quest.")),
                Headset::Offline | Headset::Other => told(ui, tr("The headset is there but does not answer: wake it, or unplug the cable and plug it in again.")),
                _ => {
                    waiting(ui, tr("Waiting for the headset…"));
                    if status.is_some_and(|s| s.headset.other_adb) {
                        told(ui, tr("Another program on this Mac uses USB debugging and may hold the headset: quit it (SideQuest or Android Studio, for example)."));
                    }
                }
            }
        }
        2 => {
            para(ui, tr("The headset only answers this Mac with Developer Mode on. Meta asks for this once:"), 13.0, theme::fg_2());
            lines(ui, 1, &[
                tr("On Meta's developer site, create an organization. Any name will do. Use the account of your headset."),
                tr("Verify that account with a phone number or a payment method (not PayPal). You must be 18 or older."),
            ]);
            ui.horizontal_wrapped(|ui| {
                for (label, page) in [(tr("Create an organization"), ORGANIZATION_PAGE), (tr("Verify your account"), VERIFY_PAGE)] {
                    if Button::new(label).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost).size(widgets::Size::Sm).id_salt(page).show(ui).clicked() {
                        *asked = Some(Press::Meta(page));
                    }
                }
            });
            lines(ui, 3, &[
                tr("In the Meta Horizon app on your phone, tap the headset icon, then your headset at the top."),
                tr("Open Headset Settings, then Developer Mode, and turn it on."),
            ]);
            ui.add_space(6.0);
            para(ui, tr("No Developer Mode in the app? Meta hides it until the organization exists and the account is verified. Then sign out of the app and in again, with the headset's main account."), 13.0, theme::fg_3());
            ui.add_space(4.0);
            let still = if setup.usb == Some(true) {
                tr("It is on already? In the headset, open Quick Control, the gear, Developer, and turn on MTP Notification. Still nothing: restart the headset and plug it in again.")
            } else {
                tr("It is on already? This Mac sees no headset on the cable: try another one, as some only charge. Still nothing: restart the headset and plug it in again.")
            };
            para(ui, still, 13.0, theme::fg_3());
            waiting(ui, tr("Waiting for the headset…"));
        }
        3 => {
            para(ui, tr("Put the headset on: it asks whether to allow USB debugging. Choose \"Always allow from this computer\"."), 13.0, theme::fg_2());
            ui.add_space(6.0);
            para(ui, tr("No question there? With the headset on, unplug the cable and plug it in again. Still none: in the headset, open Quick Control, the gear, Developer, and turn on MTP Notification."), 13.0, theme::fg_3());
            waiting(ui, tr("Waiting for your answer in the headset…"));
        }
        _ => {
            if let Some(model) = status.and_then(|s| s.headset.model.as_deref()).filter(|m| !m.is_empty()) {
                let line = match status.and_then(|s| s.headset.battery) {
                    Some(battery) => tr!("{headset} is connected, its battery at {percent} %.", headset = model, percent = battery),
                    None => tr!("{headset} is connected.", headset = model),
                };
                para(ui, &line, 13.0, theme::fg_2());
                ui.add_space(4.0);
            }
            para(ui, tr("OXRSys, a free app by another developer, shows VRChat in the headset. N4N0 installs it over the cable. You can remove it in Settings."), 13.0, theme::fg_2());
            if vr.job == Some(VrJob::InstallApp) {
                waiting(ui, tr("Installing it on the headset…"));
            }
            failed(ui, vr, VrJob::InstallApp);
        }
    }
    if let Some(why) = vr.look_failed.as_ref().filter(|_| !setup.still) {
        told(ui, why);
    }
}

/// Over Wi-Fi, step 2: the headset's app, from Meta's store. This Mac cannot see whether it is there.
fn get_the_app(ui: &mut Ui) {
    lines(ui, 1, &[
        tr("Open the invitation here or on your phone, and sign in with the Meta account of your headset."),
        tr("Accept it, then choose \"Install on headset\"."),
    ]);
    ui.add_space(6.0);
    para(ui, tr("You must be 18 or older. The app is a preview, and Meta shows it only to people with this link."), 13.0, theme::fg_3());
    ui.add_space(4.0);
    para(ui, tr("Orbiters VR is made from OXRSys, a free app by another developer."), 13.0, theme::fg_3());
}

/// Step 3: the digits the headset shows, typed here.
fn pair(ui: &mut Ui, setup: &mut Setup, vr: &MacVr, asked: &mut Option<Press>) {
    let Some(pairing) = &vr.pairing else {
        para(ui, tr("Put the headset on and open Orbiters VR in its library. It shows six digits, which you type here."), 13.0, theme::fg_2());
        ui.add_space(4.0);
        para(ui, tr("The headset and this Mac must be on the same Wi-Fi."), 13.0, theme::fg_2());
        ui.add_space(4.0);
        para(ui, tr("macOS may ask whether N4N0 may find devices on your network. It needs that to reach the headset."), 13.0, theme::fg_3());
        if let Some(why) = &vr.pair_failed {
            told(ui, why);
        }
        return;
    };
    let headset = pairing.headset.as_deref().filter(|name| !name.is_empty());
    match pairing.state {
        PairState::Waiting => {
            para(ui, tr("Put the headset on and open Orbiters VR in its library."), 13.0, theme::fg_2());
            waiting(ui, tr("Waiting for the headset…"));
            if setup.pairing.is_some_and(|since| since.elapsed() >= PAIR_HINT) {
                ui.add_space(8.0);
                para(ui, tr("Nothing yet? Check that both are on the same Wi-Fi. Guest networks often keep devices apart."), 13.0, theme::fg_3());
            }
        }
        PairState::AllowNetwork => {
            allow_network(ui, asked);
            waiting(ui, tr("Waiting for your answer…"));
        }
        PairState::Paired => match headset {
            Some(headset) => para(ui, &tr!("Paired with {headset}. You only do this once.", headset = headset), 13.0, theme::fg_2()),
            None => para(ui, tr("The headset is paired. You only do this once."), 13.0, theme::fg_2()),
        },
        PairState::EnterCode | PairState::WrongCode => {
            match headset {
                _ if pairing.state == PairState::WrongCode => para(ui, tr("Those were not the digits. Look at the headset again: it may show new ones."), 13.0, theme::WARN),
                Some(headset) => para(ui, &tr!("{headset} shows six digits. Type them here.", headset = headset), 13.0, theme::fg_2()),
                None => para(ui, tr("The headset shows six digits. Type them here."), 13.0, theme::fg_2()),
            }
            if setup.sent == Some(pairing.answers) {
                return waiting(ui, tr("Checking the digits…"));
            }
            ui.add_space(8.0);
            // (As high as the button, so that the field stands in its middle.)
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let field = widgets::text_field(ui, "mac-vr-code", &mut setup.code, "123 456", 132.0, true); // i18n: not shown (digits as an example)
                // (The hands are on the keyboard: the digits go in without a press on the field first.)
                let asked_for = Id::unique(("mac-vr-code-asked", setup.serial, pairing.answers));
                if !ui.ctx().data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(asked_for), true)) && !setup.still {
                    field.request_focus();
                }
                if field.changed() {
                    setup.code.retain(|c| c.is_ascii_digit());
                    setup.code.truncate(DIGITS);
                }
                let whole = setup.code.len() == DIGITS;
                // (The field leaves the cursor at its text's end, 12 points inside its frame.)
                ui.add_space(20.0);
                let press = widgets::activated_fresh(&Button::new(tr("Pair")).icon(icons::CHECK).variant(Variant::Primary).enabled(whole).id_salt("mac-vr-code-send").show(ui));
                if whole && (press || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) {
                    *asked = Some(Press::Code);
                }
            });
        }
    }
}

fn told(ui: &mut Ui, words: &str) {
    ui.add_space(8.0);
    para(ui, words, 13.0, theme::WARN);
}

fn bar(ui: &mut Ui, done: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let p = ui.painter();
    if orbiters_ui::retro::on() {
        return orbiters_ui::retro::level(p, r, done, theme::accent());
    }
    p.rect_filled(r, theme::radius(3.0), theme::white(0.07));
    p.rect_filled(Rect::from_min_size(r.min, vec2((r.width() * done.clamp(0.0, 1.0)).max(6.0), 6.0)), theme::radius(3.0), theme::accent());
}

/// What the person can press at `at`, in the step itself, under what it says (owner, 2026-12-28). The dialog's own row has only its Close, and the one button
/// of a dialog without steps.
fn buttons(ui: &mut Ui, setup: &Setup, vr: &MacVr, at: At, asked: &mut Option<Press>) {
    use Variant::{Ghost, Primary, Secondary};
    let status = vr.status.as_ref();
    let free = vr.job.is_none();
    let failed = |job: VrJob| vr.failed.as_ref().is_some_and(|(of, _)| *of == job);
    let gone_wrong = setup.failed.as_ref().is_some_and(|why| why.is_some());
    let mut all: Vec<(&str, &'static str, Variant, &str, bool, Press)> = Vec::new();
    match at {
        _ if vr.job.is_some_and(VrJob::downloads) => all.push((tr("Stop"), icons::X, Secondary, "mac-vr-stop", true, Press::Stop)),
        At::Close => all.push((tr("Close VRChat"), icons::X, Primary, "mac-vr-close-game", true, Press::CloseGame)),
        At::Going if vr.waits => {
            all.push((tr("Stop"), icons::X, Secondary, "mac-vr-stop-start", true, Press::StopStart));
            if setup.link == Link::Wifi && vr.run.is_some_and(|run| run.state == Stage::OpenTheApp) {
                all.push((tr("Pair the headset again"), icons::BROADCAST, Ghost, "mac-vr-pair-again", true, Press::PairAgain));
            }
        }
        At::Step(0) => {
            if let Some(status) = status {
                let parts = VrJob::install(setup.link);
                let label = if failed(parts) { tr("Try again") } else if status.outdated() { tr("Update") } else { tr("Download") };
                all.push((label, icons::DOWNLOAD_SIMPLE, Primary, "mac-vr-install", free, Press::Job(parts)));
                if setup.link == Link::Cable && !status.tools.installed {
                    all.push((tr("Read Google's terms"), icons::ARROW_SQUARE_OUT, Ghost, "mac-vr-terms", true, Press::Terms));
                }
            }
        }
        At::Step(1) if setup.link == Link::Wifi => {
            let there = invitation(vr).is_some();
            all.push((tr("Open the invitation"), icons::ARROW_SQUARE_OUT, Primary, "mac-vr-invitation", there, Press::Invitation));
            all.push((tr("Copy the link"), icons::COPY, Secondary, "mac-vr-invitation-copy", there, Press::CopyInvitation));
            all.push((tr("It is installed"), icons::ARROW_RIGHT, Secondary, "mac-vr-has-app", true, Press::HasApp(true)));
        }
        At::Step(2) if setup.link == Link::Wifi => match &vr.pairing {
            Some(pairing) if pairing.state == PairState::Paired => {}
            Some(_) => all.push((tr("Stop"), icons::X, Secondary, "mac-vr-stop-pair", true, Press::StopPair)),
            None => {
                let label = if vr.pair_failed.is_some() { tr("Try again") } else { tr("Pair the headset") };
                all.push((label, icons::BROADCAST, Primary, "mac-vr-pair", free, Press::Pair));
                if !setup.pair_again {
                    all.push((tr("Back"), icons::ARROW_LEFT, Secondary, "mac-vr-back", true, Press::HasApp(false)));
                }
            }
        },
        // Nothing tells a cable that only charges from a headset without Developer Mode.
        At::Step(1) if status.is_some_and(|s| s.headset.state == Headset::None) => {
            all.push((tr("It is plugged in"), icons::ARROW_RIGHT, Secondary, "mac-vr-plugged", true, Press::Plugged(true)));
        }
        At::Step(2) if setup.usb != Some(true) => all.push((tr("Back"), icons::ARROW_LEFT, Secondary, "mac-vr-back", true, Press::Plugged(false))),
        At::Step(4) => {
            let label = if failed(VrJob::InstallApp) { tr("Try again") } else { tr("Install on the headset") };
            all.push((label, icons::DOWNLOAD_SIMPLE, Primary, "mac-vr-app", free, Press::Job(VrJob::InstallApp)));
        }
        At::Again => {
            let label = if gone_wrong { tr("Try again") } else { tr("Play in VR") };
            all.push((label, icons::VIRTUAL_REALITY, Primary, "mac-vr-play", free, Press::Play));
            if setup.link == Link::Wifi {
                all.push((tr("Pair the headset again"), icons::BROADCAST, Ghost, "mac-vr-pair-again", free, Press::PairAgain));
            }
            if setup.link == Link::Cable && status.and_then(|s| s.app.as_ref()).is_some_and(|app| app.known == Some(false)) {
                all.push((tr("Install N4N0's version"), icons::DOWNLOAD_SIMPLE, Secondary, "mac-vr-app-again", free, Press::Job(VrJob::InstallApp)));
            } else if gone_wrong && matches!(setup.go, Go::Home(_)) {
                all.push((tr("Play in Desktop"), icons::DESKTOP, Secondary, "mac-vr-desktop", free, Press::Desktop));
            }
        }
        _ => {}
    }
    if all.is_empty() {
        return;
    }
    let mut row = |ui: &mut Ui| {
        for (label, glyph, variant, salt, on, press) in all.drain(..) {
            if widgets::activated_fresh(&Button::new(label).icon(glyph).variant(variant).enabled(on).id_salt(salt).show(ui)) {
                *asked = Some(press);
            }
            ui.add_space(8.0);
        }
    };
    if at == At::Close {
        return row(ui);
    }
    ui.add_space(12.0);
    ui.horizontal_wrapped(row);
}

/// What is said of the headset while VRChat starts or runs in it: the words, and whether the person has something to do.
fn run_words(run: Option<VrRun>, starting: bool, link: Link) -> Option<(String, bool)> {
    let Some(run) = run else {
        return starting.then(|| (tr("Connecting to the headset…").to_string(), false));
    };
    Some(match run.state {
        Stage::Starting => (tr("Connecting to the headset…").to_string(), false),
        Stage::AllowNetwork => (tr("macOS asks whether N4N0 may find devices on your network: choose Allow.").to_string(), true),
        Stage::OpenTheApp if link == Link::Wifi => (tr("Put the headset on and open Orbiters VR in its library.").to_string(), true),
        Stage::OpenTheApp => (tr("Put the headset on and open the app there: Library, Unknown Sources, OXRSys.").to_string(), true),
        Stage::Connected | Stage::Back if starting => (tr("The headset is connected: VRChat is opening.").to_string(), false),
        Stage::Connected | Stage::Back => match run.fps.filter(|fps| *fps > 0.0) {
            Some(fps) => (tr!("VRChat is in your headset, at {fps} frames per second.", fps = fps.round() as u32), false),
            None => (tr("VRChat is in your headset.").to_string(), false),
        },
        Stage::Lost if link == Link::Wifi => (tr("The headset is no longer connected. VRChat waits: wake the headset and open Orbiters VR in it.").to_string(), true),
        Stage::Lost => (tr("The headset is no longer connected. VRChat waits: check the cable, wake the headset and open OXRSys in it.").to_string(), true),
        Stage::Ended if starting => return None,
        Stage::Ended => (tr("The connection to the headset has ended. Quit VRChat, then press Play in VR.").to_string(), true),
    })
}

/// The line under the Play buttons for a VRChat in the headset; whether there is one.
pub(super) fn line(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize) -> bool {
    let pause = state.vr.waits();
    let starting = match state.data.game {
        Game::Starting(LaunchMode::Vr) => true,
        Game::Running(LaunchMode::Vr) => false,
        _ if pause.is_some() => true,
        _ => return false,
    };
    let said = match pause {
        Some(seconds) => Some((tr!("VRChat closed a moment ago and needs a short pause. It starts by itself in {seconds} s.", seconds = seconds), false)),
        None => run_words(state.data.vr.run, starting, state.data.vr.run_link),
    };
    let Some((words, act)) = said else { return false };
    // The headset waits for something: the guide has the rest, such as pairing it again.
    let help = act && state.vr.starts();
    let stop = (help || pause.is_some() || (starting && state.data.vr.waits)).then(|| if help { Button::new(tr("Show me how")) } else { Button::new(tr("Stop")).icon(icons::X) }.variant(Variant::Secondary).size(widgets::Size::Sm).id_salt("mac-vr-stop-start"));
    let bw = stop.as_ref().map_or(0.0, |b| b.desired_width(ui) + 12.0);
    let room = (ui.available_width() - 46.0 - 14.0 - bw).max(80.0);
    let galley = ui.painter().layout_job(Txt::new(words, 13.0).color(theme::fg_2()).line_height(19.0).job(room));
    let height = (galley.size().y + 24.0).max(52.0);
    block(ui, cx, index, height, |ui, rect| {
        let p = ui.painter().clone();
        widgets::frame(&p, rect, 16.0, theme::surface_soft());
        let c = pos2(rect.left() + 26.0, rect.center().y);
        if act {
            widgets::icon(&p, c, icons::WARNING_CIRCLE, 17.0, theme::WARN);
        } else if starting {
            orbiters_ui::feedback::spinner(&p, c, 8.0, 2.0, theme::accent());
        } else {
            widgets::icon(&p, c, icons::VIRTUAL_REALITY, 18.0, theme::accent());
        }
        p.galley(pos2(rect.left() + 46.0, rect.center().y - galley.size().y * 0.5), galley, theme::fg_2());
        if let Some(stop) = stop {
            let at = Rect::from_min_size(pos2(rect.right() - 12.0 - (bw - 12.0), rect.center().y - 16.0), vec2(bw - 12.0, 32.0));
            if stop.show_at(ui, at).clicked() {
                match state.vr.setup.as_mut() {
                    Some(setup) if help => setup.quiet = false,
                    _ if pause.is_some() => state.vr.setup = None,
                    _ => state.act(cx, anim::time(ui.ctx()), Action::StopVrStart),
                }
            }
        }
    });
    true
}

/// How clear the headset's picture is, with what the one chosen means: in Settings, and in Home's launch options. Whether it changed.
pub fn quality(ui: &mut Ui, salt: &str, quality: &mut Quality) -> bool {
    let about = match quality {
        Quality::Smooth => tr("The steadiest, with a softer picture. Applies at the next start."),
        Quality::Balanced => tr("For most worlds. Applies at the next start."),
        Quality::Sharp => tr("The clearest, for light worlds. Applies at the next start."),
    };
    let all = [
        SegOption::new(Quality::Smooth, tr_ctx("headset picture", "Smooth")),
        SegOption::new(Quality::Balanced, tr_ctx("headset picture", "Balanced")),
        SegOption::new(Quality::Sharp, tr_ctx("headset picture", "Sharp")),
    ];
    let w = widgets::segmented_width(ui, &all, true);
    let mut changed = false;
    widgets::field(ui, tr("Picture in the headset"), Some(about), w, |ui| changed = widgets::segmented(ui, salt, quality, &all, true));
    changed
}

/// Whether Settings offers the headset without a game: the engine does it, and a headset is paired and reached over Wi-Fi.
pub fn offers_lobby(vr: &MacVr, launch: &LaunchSettings) -> bool {
    launch.mac_vr && launch.mac_vr_link == Some(Link::Wifi) && vr.offers_wifi() && vr.knows_panel && vr.status.as_ref().is_some_and(|status| !status.wifi.paired.is_empty())
}

/// Settings, Play VRChat, on a Mac whose engine offers it: the switch, and what takes VR's parts off again. Whether `on` changed.
pub fn settings(ui: &mut Ui, cx: &Cx, launch: &mut orbiters_core::vrchat_launch::LaunchSettings) -> bool {
    let vr = &cx.snap.launcher.vr;
    let mut changed = false;
    widgets::separator(ui);
    widgets::field(
        ui,
        tr("VR on this Mac (experimental)"),
        Some(if vr.offers_wifi() {
            tr("Play VRChat in a Meta Quest over Wi-Fi or a USB cable, from a second Play button on Home. It is early and can be slow, and VRChat supports neither Macs nor VR this way.")
        } else {
            tr("Play VRChat in a Meta Quest over a USB cable, from a second Play button on Home. It is early and can be slow, and VRChat supports neither Macs nor VR this way.")
        }),
        48.0,
        |ui| {
            if widgets::toggle(ui, "launch-mac-vr", &mut launch.mac_vr) {
                changed = true;
                if launch.mac_vr {
                    // The mode kept from before was never chosen here: VR is played once its own button was pressed.
                    launch.last_mode = LaunchMode::Desktop;
                }
            }
        },
    );
    if vr.offers_wifi() && launch.mac_vr {
        widgets::separator(ui);
        // (Nothing chosen yet: the guide asks at the next press, and a start without it is the cable's.)
        let mut link = launch.mac_vr_link.unwrap_or_default();
        let ways = [SegOption::new(Link::Wifi, tr("Wi-Fi")), SegOption::new(Link::Cable, tr("USB cable"))];
        let w = widgets::segmented_width(ui, &ways, true);
        widgets::field(ui, tr("Connection to the headset"), Some(tr("Wi-Fi needs no cable and no Developer Mode. A USB cable gives a steadier picture. Applies at the next start.")), w, |ui| {
            if widgets::segmented(ui, "launch-mac-vr-link", &mut link, &ways, true) {
                launch.mac_vr_link = Some(link);
                changed = true;
            }
        });
    }
    if vr.offers_quality(launch) {
        widgets::separator(ui);
        changed |= quality(ui, "launch-mac-vr-quality", &mut launch.mac_vr_quality);
    }
    if offers_lobby(vr, launch) {
        widgets::separator(ui);
        let about = match &vr.lobby_failed {
            Some(why) if launch.mac_vr_lobby => why.as_str(),
            _ => tr("Open Orbiters VR in your headset while N4N0 runs: Home is there, and Play in VR starts VRChat from it. While this is on, this Mac keeps a network port (UDP 9950) open for paired headsets."),
        };
        widgets::field(ui, tr("Home in the headset without VRChat"), Some(about), 48.0, |ui| changed |= widgets::toggle(ui, "launch-mac-vr-lobby", &mut launch.mac_vr_lobby));
    }
    // What there is to remove is known once asked; asked again now and then while it shows.
    let id = Id::unique("mac-vr-settings-look");
    let at = ui.ctx().data(|d| d.get_temp::<Instant>(id));
    if vr.job.is_none() && at.is_none_or(|at| at.elapsed() >= Duration::from_secs(5)) {
        ui.ctx().data_mut(|d| d.insert_temp(id, Instant::now()));
        cx.ctl.launcher(Action::LookVr);
    }
    let Some(status) = &vr.status else { return changed };
    let free = vr.job.is_none() && !matches!(cx.snap.launcher.game, Game::Running(LaunchMode::Vr) | Game::Starting(LaunchMode::Vr));
    for headset in status.wifi.paired.iter().filter(|_| vr.knows_wifi) {
        widgets::separator(ui);
        let label = if vr.forgetting.as_ref() == Some(&headset.id) { tr("Forgetting…") } else { tr("Forget") };
        let button = Button::new(label).icon(icons::TRASH).variant(Variant::Secondary).enabled(free && vr.forgetting.is_none() && vr.pairing.is_none()).id_salt(("launch-mac-vr-forget", &headset.id));
        let w = button.desired_width(ui);
        let about = match &vr.forget_failed {
            Some(why) => why.clone(),
            None => tr!("{headset} can connect to this Mac over Wi-Fi. Forgotten here, it cannot any more.", headset = headset.name),
        };
        widgets::field(ui, tr("Paired headset"), Some(&about), w, |ui| {
            if widgets::activated_fresh(&button.show(ui)) {
                cx.ctl.launcher(Action::ForgetVr { id: headset.id.clone() });
            }
        });
    }
    let row = |ui: &mut Ui, job: VrJob, name: &str, about: &str, salt: &str| {
        widgets::separator(ui);
        let failed = vr.failed.as_ref().filter(|(of, _)| *of == job && vr.job.is_none()).map(|(_, why)| why.as_str());
        let label = if vr.job == Some(job) { tr("Removing…") } else { tr("Remove") };
        let button = Button::new(label).icon(icons::TRASH).variant(Variant::Secondary).enabled(free).id_salt(salt);
        let w = button.desired_width(ui);
        widgets::field(ui, name, Some(failed.unwrap_or(about)), w, |ui| {
            if widgets::activated_fresh(&button.show(ui)) {
                cx.ctl.launcher(Action::VrJob(job));
            }
        });
    };
    if status.pack.installed || status.tools.installed {
        let about = match status.on_disk() {
            0 => tr("Deletes what was downloaded for the headset from this Mac. VRChat and its settings stay.").to_string(),
            bytes => tr!("Deletes what was downloaded for the headset from this Mac: {size}. VRChat and its settings stay.", size = orbiters_ui::format::bytes(bytes as f64)),
        };
        row(ui, VrJob::Remove, tr("VR parts on this Mac"), &about, "launch-mac-vr-remove");
    }
    if status.app.as_ref().is_some_and(|app| app.installed) {
        row(ui, VrJob::RemoveApp, tr("Streaming app on the headset"), tr("Removes OXRSys from the headset that is plugged in."), "launch-mac-vr-remove-app");
    }
    changed
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A headset the engine cannot see yet: by this Mac's USB it is the cable or Developer Mode, the person's word goes on where nothing is seen, and what the
    /// engine does see counts before either.
    #[test]
    fn a_silent_headset_is_the_cable_or_developer_mode_by_what_is_on_usb() {
        let mut status = VrStatus::default();
        (status.pack.installed, status.tools.installed) = (true, true);
        let mut guide = Guide::default();
        let setup = guide.open(Go::Home(0), Rect::ZERO, 0);
        let mut at = |status: &VrStatus, plugged, usb| {
            (setup.plugged, setup.usb) = (plugged, usb);
            step(Some(status), setup)
        };
        assert_eq!([None, Some(false), Some(true)].map(|usb| at(&status, false, usb)), [1, 1, 2]);
        assert_eq!([None, Some(false)].map(|usb| at(&status, true, usb)), [2, 2]);
        status.headset.state = Headset::Offline;
        assert_eq!(at(&status, true, Some(true)), 1);
        status.headset.state = Headset::Unauthorized;
        assert_eq!(at(&status, false, Some(false)), 3);
    }
}
