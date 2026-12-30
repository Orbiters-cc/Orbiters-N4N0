//! `orbiters-desktop --headset-overlay-run [--out <folder>] [--keep] [--by-hand]`: N4N0's overlay in a Mac's headset (`docs/mac-vr-overlay.md`), its own process from its start to its end, against
//! a stand-in of `vrhost` (`orbiters_openvr::headset::stand_in`) and a service of this process. No engine, headset, game, account or window is there; every folder is this
//! run's own, and the only connection is the overlay's to the service, inside this computer. The steps are printed as they are reached, with a picture of Home for each that has
//! one in `--out`; the first that is not reached in its time ends the run with an error and the overlay's own log.
//!
//! `--by-hand` leaves the other end to a real `vrhost`: it prints the memory's name and where Options is on Home, then takes the game's course from its input, a word a line
//! (`starts`, `loads`, `runs`, `over`), until that ends, and says when the overlay's process does.
//!
//! What the stand-in does not have: what the headset makes of the pictures, VRChat, and the minute the overlay waits for a `vrhost` that is gone (the stand-in says at once that it went
//! long ago). The overlay's own sounds are heard.

use crate::controller::Controller;
use crate::ipc::Endpoint;
use crate::overlay::{headset, tab, EXIT_STEAMVR_GONE};
use crate::service::Service;
use crate::overlay::floating::space::{compose, inverse, vrchat_touch_laser};
use anyhow::Context as _;
use orbiters_core::launcher::{Game, LaunchMode};
use orbiters_core::mac_vr::{Lobby, Stage, VrRun};
use orbiters_openvr::headset::file::{self, Frame, Place, Quad, Sample};
use orbiters_openvr::headset::{raw_in_grip, stand_in::Host};
use orbiters_openvr::Matrix34;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A frame of the stand-in's headset, and what the whole run may take.
const STEP: Duration = Duration::from_millis(11);
const ALL: Duration = Duration::from_secs(55);

/// The overlay's process and the memory: whatever ends the run takes them with it.
struct Over {
    child: Child,
    memory: String,
}

impl Drop for Over {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        file::unlink(&self.memory);
    }
}

struct Run {
    host: Host,
    over: Over,
    began: Instant,
    /// What the headset still reads: a quad and its buffer.
    reads: Vec<(usize, usize)>,
    grips: [Place; 2],
    aims: [Place; 2],
    /// The game's pictures so far, while it has the headset.
    game: Option<u64>,
}

fn shown(quads: &[Quad], home: bool) -> impl Iterator<Item = (usize, &Quad)> {
    quads.iter().enumerate().filter(move |(_, q)| q.flags & file::SHOWN != 0 && q.latest != 0 && q.alpha > 0.0 && (q.flags & file::POINTER != 0) == home)
}

impl Run {
    /// One frame of the headset: its life, where the head and the hands are, the game's picture, and a look at the list.
    fn frame(&mut self) -> Vec<Quad> {
        let now = file::now_ns() as i64;
        self.host.beat();
        self.host.sample(Sample { at_ns: now, valid: 7, head: Place { p: [0.0, 1.6, 0.0], ..Place::default() }, grip: self.grips, aim: self.aims, ..Sample::default() });
        if let Some(number) = &mut self.game {
            *number += 1;
            self.host.frame(Frame { number: *number, sampled_ns: now, shown_ns: now, cpu_ms: 5.0, gpu_ms: 5.0 });
        }
        let quads = self.host.look();
        let named: Vec<(usize, usize)> = quads.iter().enumerate().filter(|(_, q)| q.flags & file::SHOWN != 0 && q.latest != 0).map(|(i, q)| (i, (q.latest & 0xff) as usize)).collect();
        for (quad, buffer) in std::mem::replace(&mut self.reads, named.clone()) {
            if !named.contains(&(quad, buffer)) {
                self.host.done(quad, buffer);
            }
        }
        quads
    }

    /// Frames until `there`, for at most `limit`.
    fn until(&mut self, what: &str, limit: Duration, mut there: impl FnMut(&Self, &[Quad]) -> bool) -> anyhow::Result<Vec<Quad>> {
        let began = Instant::now();
        loop {
            let quads = self.frame();
            if there(self, &quads) {
                println!("{:5.1} s  {what} ({} ms)", self.began.elapsed().as_secs_f32(), began.elapsed().as_millis());
                return Ok(quads);
            }
            if let Some(status) = self.over.child.try_wait()? {
                anyhow::bail!("not reached: {what}: the overlay's process ended ({status})");
            }
            if began.elapsed() > limit || self.began.elapsed() > ALL {
                let list: Vec<_> = quads.iter().enumerate().filter(|(_, q)| q.flags & file::SHOWN != 0).map(|(i, q)| (i, q.flags, q.anchor, q.latest, q.alpha)).collect();
                anyhow::bail!("not reached within {} s: {what}. Shown (quad, flags, anchor, picture, alpha): {list:?}; kept from the game: {:?}", began.elapsed().as_secs(), self.host.taken());
            }
            std::thread::sleep(STEP);
        }
    }

    fn rest(&mut self, of: Duration) {
        let until = Instant::now() + of;
        while Instant::now() < until {
            self.frame();
            std::thread::sleep(STEP);
        }
    }

    /// A short press of a control, wherever that hand points.
    fn tap(&mut self, hand: usize, button: u32) {
        self.host.press(hand, button, true);
        self.rest(Duration::from_millis(80));
        self.host.press(hand, button, false);
    }

    /// Home once its picture stays as it is.
    fn home_at_rest(&mut self, what: &str) -> anyhow::Result<(usize, Vec<u8>)> {
        let mut last = (0, Instant::now());
        let quads = self.until(what, Duration::from_secs(20), |_, quads| {
            let Some((_, home)) = shown(quads, true).next() else { return false };
            if last.0 != home.latest {
                last = (home.latest, Instant::now());
            }
            last.1.elapsed() > Duration::from_millis(700)
        })?;
        let (at, home) = shown(&quads, true).next().context("Home")?;
        Ok((at, self.host.picture(home).context("Home's picture is not where its numbers say")?))
    }
}

fn save(out: Option<&PathBuf>, name: &str, picture: &[u8]) -> anyhow::Result<()> {
    if let Some(out) = out {
        orbiters_ui::offscreen::save_png(&out.join(format!("{name}.png")), &egui::ColorImage::from_rgba_premultiplied(tab::PX.map(|n| n as usize), picture))?;
    }
    Ok(())
}

/// Where the button `label` is on the headset's Home of `snap`, from the picture's upper left, by the same page drawn here.
fn place_of(label: &str, snap: &crate::state::Snapshot) -> anyhow::Result<[f32; 2]> {
    orbiters_ui::widgets::watch_controls();
    let (surface, mut page) = (tab::Surface::new(), tab::Tab::default().in_headset());
    let still: crate::backend::Ctl = std::sync::Arc::new(crate::screenshot::Still);
    for frame in 0..90 {
        surface.run(&mut page, snap, &still, Vec::new(), f64::from(frame) / 30.0).textures_delta.clear();
    }
    let (at, _) = orbiters_ui::widgets::control(&surface.ctx, label).with_context(|| format!("no {label} on Home"))?;
    Ok([at.center().x / tab::SIZE.x, at.center().y / tab::SIZE.y])
}

/// How the right hand is held for its laser to be `laser`: the overlay takes a Touch controller's from the controller's own pose, as VRChat does.
fn held_for(laser: &Place) -> Place {
    let raw = compose(&laser.matrix(), &inverse(&vrchat_touch_laser(&Matrix34::IDENTITY)));
    Place::of(&compose(&raw, &inverse(&raw_in_grip(1)))).0
}

/// Right before the middle of `quad`, and pointing at it.
fn before(quad: &Quad, left: &Place) -> Option<Place> {
    let own = quad.pose.matrix();
    let there = match quad.anchor {
        file::ROOM => own,
        file::LEFT => compose(&left.matrix(), &own),
        _ => return None,
    };
    let away = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.3]] };
    Some(Place::of(&compose(&there, &away)).0)
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let out = args.iter().position(|a| a == "--out").and_then(|at| args.get(at + 1)).map(PathBuf::from);
    if let Some(out) = &out {
        std::fs::create_dir_all(out)?;
    }
    std::env::set_var("ORBITERS_NO_NETWORK_LISTENING", "1");
    crate::children::require_idle_host()?;
    let folder = orbiters_core::paths::local_data_root().join("headset-overlay-run");
    std::fs::create_dir_all(&folder)?;

    // A headset without a game.
    let mut snap = crate::screenshot::headset_home();
    snap.launcher.vr.knows_overlay = true;
    snap.launcher.vr.lobby = Some(Lobby::Connected);
    (snap.launcher.game, snap.steamvr.running) = (Game::NotRunning, true);
    (snap.vrchat.running, snap.vrchat.world.in_world) = (false, false);
    // (A picture that rests is one whose movements are over.)
    snap.settings.reduce_motion = true;
    let options = place_of("Options", &snap)?;
    let ctl = Controller::new(snap.settings.clone());
    ctl.set_snapshot(snap);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = Endpoint { port: listener.local_addr()?.port(), token: uuid::Uuid::new_v4().simple().to_string() };
    let exe = std::env::current_exe()?;
    let service = Service::around(ctl.clone(), endpoint.clone(), exe.clone());
    service.accept(listener)?;

    let memory = format!("/n4n0-run-{}", std::process::id());
    file::make(&memory)?;
    let alone = args.iter().any(|a| a == "--by-hand");
    let host = (!alone).then(|| Host::open(&memory)).transpose().inspect_err(|_| file::unlink(&memory))?;
    let child = Command::new(&exe).arg("--overlay").args(endpoint.args()).arg("--sandbox").arg(&folder).arg(headset::FILE).arg(&memory).stdin(Stdio::null()).spawn();
    let child = child.inspect_err(|_| file::unlink(&memory))?;
    let grips = [Place { p: [-0.2, 1.25, -0.35], ..Place::default() }, Place { p: [0.25, 1.1, -0.2], ..Place::default() }];
    let mut over = Over { child, memory };
    let Some(host) = host else {
        let done = by_hand(&mut over, &ctl, options);
        ctl.shutdown();
        return done;
    };
    let mut run = Run { host, over, began: Instant::now(), reads: Vec::new(), grips, aims: grips, game: None };
    let done = steps(&mut run, &ctl, options, out.as_ref());
    ctl.shutdown();
    if done.is_err() {
        // (Its log is written behind its loop.)
        std::thread::sleep(Duration::from_millis(300));
        let log = std::fs::read_to_string(folder.join("local/logs/vr-test.log")).unwrap_or_default();
        let lines: Vec<&str> = log.lines().collect();
        println!("the overlay's log, its end:\n{}", lines[lines.len().saturating_sub(40)..].join("\n"));
    }
    done
}

/// What the service tells as a game comes and goes in the headset.
fn course(ctl: &crate::controller::Shared, word: &str) {
    ctl.update(|s| {
        match word {
            "starts" => {
                s.launcher.game = Game::Starting(LaunchMode::Vr);
                s.launcher.vr.run = Some(VrRun { state: Stage::Connected, fps: None, rate: None });
            }
            // (VRChat runs and has the person in no world yet.)
            "loads" => {
                s.launcher.game = Game::Running(LaunchMode::Vr);
                (s.launcher.vr.lobby, s.vrchat.running) = (None, true);
            }
            "runs" => {
                s.launcher.game = Game::Running(LaunchMode::Vr);
                (s.launcher.vr.lobby, s.vrchat.running, s.vrchat.world.in_world, s.vrchat.world.arrived) = (None, true, true, true);
            }
            _ => {
                s.launcher.game = Game::NotRunning;
                (s.launcher.vr.run, s.launcher.vr.lobby, s.vrchat.running) = (None, Some(Lobby::Connected), false);
                (s.vrchat.world.in_world, s.vrchat.world.arrived) = (false, false);
            }
        }
    });
}

/// Beside a real `vrhost`, until the input ends or the overlay's process does.
fn by_hand(over: &mut Over, ctl: &crate::controller::Shared, options: [f32; 2]) -> anyhow::Result<()> {
    println!("memory {}\noptions {} {}", over.memory, options[0], options[1]);
    let (to, words) = std::sync::mpsc::channel();
    std::thread::spawn(move || crate::worker::log_lines(std::io::stdin()).all(|word| to.send(word).is_ok()));
    loop {
        match words.recv_timeout(Duration::from_millis(50)) {
            Ok(word) => course(ctl, word.trim()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if let Some(status) = over.child.try_wait()? {
            println!("the overlay ended: {:?}", status.code());
            return Ok(());
        }
    }
}

fn steps(run: &mut Run, ctl: &crate::controller::Shared, options: [f32; 2], out: Option<&PathBuf>) -> anyhow::Result<()> {
    const SOON: Duration = Duration::from_secs(8);
    run.until("the overlay runs and shows Home without a game", Duration::from_secs(20), |_, quads| shown(quads, true).next().is_some())?;
    let (home, first) = run.home_at_rest("Home's picture is whole and rests")?;
    save(out, "1-home", &first)?;
    anyhow::ensure!(first.len() == (tab::PX[0] * tab::PX[1] * 4) as usize, "Home's picture has another size");
    anyhow::ensure!(first.chunks_exact(4).any(|p| p[..3] != first[..3]), "Home's picture is one colour");

    // A press on it: the right hand's trigger on Options.
    let [u, v] = options;
    run.host.hand(1, |hand| (hand.on, hand.u, hand.v) = (home as u32, u, v));
    run.rest(Duration::from_millis(300));
    run.tap(1, file::TRIGGER);
    run.until("a press of Options opened them", SOON, |run, quads| {
        let now = shown(quads, true).next().and_then(|(_, q)| run.host.picture(q)).unwrap_or_default();
        let other = now.chunks_exact(4).zip(first.chunks_exact(4)).filter(|(a, b)| a != b).count();
        other * 10 > first.len() / 4
    })?;
    let (_, opened) = run.home_at_rest("their picture rests")?;
    save(out, "2-options", &opened)?;
    run.host.hand(1, |hand| hand.on = file::NO_QUAD);

    // A start in the headset, then the game's pictures.
    course(ctl, "starts");
    run.until("a start in the headset takes Home away", SOON, |_, quads| shown(quads, true).next().is_none())?;
    run.host.headset(file::CONNECTED | file::WORN | file::GAME);
    run.game = Some(0);
    course(ctl, "loads");
    run.rest(Duration::from_secs(2));
    // No world yet: VRChat has no menu, so the same button opens N4N0's own.
    let none = shown(&run.frame(), false).count();
    run.tap(0, file::SECONDARY);
    run.until("VRChat loads: Y opened N4N0's own menu", SOON, |_, quads| shown(quads, false).count() > none)?;
    run.rest(Duration::from_millis(1500));
    run.tap(0, file::SECONDARY);
    run.until("Y again: it is gone", SOON, |_, quads| shown(quads, false).count() <= none)?;
    course(ctl, "runs");
    run.rest(Duration::from_secs(2));
    let quads = run.until("the game has its controls, but for Home's button", SOON, |run, quads| {
        shown(quads, true).next().is_none() && run.host.taken() == [1 << file::MENU, 0]
    })?;
    let up = shown(&quads, false).count();

    // VRChat's Quick Menu, by its button on the left: the tiles, and a laser on one, whose trigger the game does not get.
    run.tap(0, file::SECONDARY);
    run.until("Y brought the tiles around the Quick Menu", SOON, |_, quads| shown(quads, false).count() > up)?;
    run.rest(Duration::from_millis(1500));
    let rests = run.grips[1];
    let tiles: Vec<Place> = shown(&run.frame(), false).filter_map(|(_, q)| before(q, &run.grips[0])).collect();
    let mut kept = 0;
    for laser in &tiles {
        (run.aims[1], run.grips[1]) = (*laser, held_for(laser));
        let began = Instant::now();
        let mut takes = [false; 2];
        while takes == [false; 2] && began.elapsed() < Duration::from_millis(600) {
            run.frame();
            takes = run.host.taken().map(|kept| kept & 1 << file::TRIGGER != 0);
            std::thread::sleep(STEP);
        }
        anyhow::ensure!(!takes[0], "the left hand's trigger is kept from the game while the right one points");
        kept += usize::from(takes[1]);
        (run.aims[1], run.grips[1]) = (rests, rests);
        run.rest(Duration::from_millis(150));
    }
    println!("{:5.1} s  the right hand's laser on {} parts in turn: its trigger was kept from the game on {kept}", run.began.elapsed().as_secs_f32(), tiles.len());
    // (The caption is only read.)
    anyhow::ensure!(kept > 0 && kept + 1 >= tiles.len(), "a tile does not take the laser's trigger");
    (run.aims[1], run.grips[1]) = (rests, rests);
    run.until("it points away: the game has it back", SOON, |run, _| run.host.taken()[1] & 1 << file::TRIGGER == 0)?;
    run.tap(0, file::SECONDARY);
    run.until("Y again: the tiles are gone", SOON, |_, quads| shown(quads, false).count() <= up)?;

    // Home over the game, by the left menu button.
    run.tap(0, file::MENU);
    run.until("the menu button shows Home over the game, which gets nothing meanwhile", SOON, |run, quads| shown(quads, true).next().is_some() && run.host.taken() == [file::ALL; 2])?;
    run.tap(0, file::MENU);
    run.until("and takes it away", SOON, |run, quads| shown(quads, true).next().is_none() && run.host.taken() == [1 << file::MENU, 0])?;

    // The game ends; the headset stays.
    run.game = None;
    run.host.headset(file::CONNECTED | file::WORN);
    course(ctl, "over");
    run.until("the game ended: Home is back", SOON, |_, quads| shown(quads, true).next().is_some() && shown(quads, false).count() == 0)?;
    let (_, back) = run.home_at_rest("its picture rests")?;
    save(out, "3-home-after-the-game", &back)?;

    // `vrhost` is gone for good.
    run.host.dies();
    let gone = Instant::now();
    let status = loop {
        if let Some(status) = run.over.child.try_wait()? {
            break status;
        }
        anyhow::ensure!(gone.elapsed() < Duration::from_secs(15), "the overlay did not end after vrhost");
        std::thread::sleep(STEP);
    };
    anyhow::ensure!(status.code() == Some(EXIT_STEAMVR_GONE), "the overlay ended with {status}, not as after SteamVR's end");
    let quads = run.host.look();
    anyhow::ensure!(quads.iter().all(|q| q.flags & file::SHOWN == 0) && run.host.taken() == [0, 0], "the overlay left something shown or kept from the game: {:?}", run.host.taken());
    println!("{:5.1} s  vrhost is gone: the overlay ended by itself ({} ms) and left nothing", run.began.elapsed().as_secs_f32(), gone.elapsed().as_millis());
    println!("all steps passed");
    Ok(())
}
