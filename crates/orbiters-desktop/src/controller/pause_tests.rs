//! What the controller does around a paused reconstruction, with a stand-in worker: `cmd` waiting for a line, then saying
//! what it was told to and leaving. The real worker's side is orbiters_reconstruct::checkpoint's tests, and the walk with
//! the real worker `--only pause-resume` (crate::screenshot::pause_resume).

use super::*;
use crate::pages::reconstruct_again::{self as again, Offer};
use crate::pages::sessions::overall_progress;
use orbiters_core::reconstruction::Stage;

/// A session's folder with a checkpoint-shaped file in it.
fn session(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("orbiters-pause-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(orbiters_core::reconstruction::CHECKPOINT_FILE), b"kept").unwrap();
    dir
}

/// A controller with a run of `dir` under way, half trained, whose worker says `lines` once it is asked anything.
fn running(ctl: &Shared, dir: &Path, integrated: bool, lines: &str) {
    running_with(ctl, dir, integrated, lines, || {});
}

fn running_with(ctl: &Shared, dir: &Path, integrated: bool, lines: &str, before_event: impl Fn() + Send + 'static) {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("cmd");
    cmd.raw_arg(format!(r#"/S /C "set /p asked= {lines}""#));
    let events = ctl.clone();
    let exit = ctl.clone();
    let exits = stand_in_exits(ctl);
    exits.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let handle = ReconstructHandle::spawn_command(cmd, move |e| {
        before_event();
        events.on_reconstruct_event(e);
    }, |_| {}, move || {
        exit.on_reconstruct_exit();
        exits.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }).unwrap();
    *ctl.reconstruction.lock().unwrap() = Some(Reconstruction {
        handle,
        dir: dir.to_path_buf(),
        told: false,
        integrated,
        pausing: None,
        seen: None,
        freed: false,
        freed_at: None,
        paused_at: None,
        last_progress: Instant::now(),
        stopped: false,
        improve: false,
    });
    ctl.update(|s| {
        let mut job = ReconstructionJob::new(dir.to_path_buf(), integrated);
        job.stage = Stage::Training;
        job.at(500, 1000, 42_000, Some(30.0), 10.0);
        s.reconstruction = Some(job);
    });
}

const PAUSED: &str = r#"& echo {"event":"pausing"} & echo {"event":"paused","kept":true,"message":null}"#; // i18n: not shown

/// How many stand-ins each controller started, and how many finished leaving. `on_reconstruct_exit` takes the run off
/// `ctl.reconstruction` first and only then deletes what it leaves and clears what shows, so a run being gone from there
/// does not mean its exit is over: on a busy computer a test looking at that moment saw the old state.
fn stand_in_exits(ctl: &Shared) -> Arc<(std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize)> {
    static EXITS: Mutex<Vec<(usize, Arc<(std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize)>)>> = Mutex::new(Vec::new());
    let id = Arc::as_ptr(ctl) as usize;
    let mut all = EXITS.lock().unwrap();
    if let Some((_, e)) = all.iter().find(|(i, _)| *i == id) {
        return e.clone();
    }
    let e = Arc::new(Default::default());
    all.push((id, Arc::clone(&e)));
    e
}

/// Waits until every stand-in of `ctl` has left and its exit is over.
fn gone(ctl: &Shared) {
    use std::sync::atomic::Ordering::SeqCst;
    let exits = stand_in_exits(ctl);
    let until = Instant::now() + Duration::from_secs(30);
    while ctl.reconstruction.lock().unwrap().is_some() || exits.1.load(SeqCst) < exits.0.load(SeqCst) {
        assert!(Instant::now() < until, "the stand-in never left");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn toast(ctl: &Shared, words: &str) -> bool {
    ctl.take_notices().iter().any(|n| matches!(n, Notice::Toast { message, .. } if message.contains(words)))
}

fn capturing(ctl: &Shared, on: bool) {
    ctl.update(|s| s.capture.state = if on { CaptureState::Recording } else { CaptureState::Idle });
}

/// night2 (the verifier): a worker that said it saw the pause is not stopped at the 15 s of one that never answers (it
/// is reading back where it stands and giving the GPU back), and is still stopped once its longer limit passes.
#[test]
fn a_worker_that_saw_the_pause_has_longer_but_not_for_ever() {
    let s = Duration::from_secs;
    assert!(!pause_overdue(s(10), None));
    assert!(pause_overdue(s(16), None), "silent: stuck after 15 s, as before");
    assert!(!pause_overdue(s(40), Some(s(30))), "it saw the pause: it may go on reading back");
    assert!(pause_overdue(s(90), Some(s(61))), "bounded");
    assert!(!post_pause_overdue(Some(s(30)), None));
    assert!(post_pause_overdue(Some(s(121)), None), "a hung checkpoint writer is bounded");
    assert!(!post_pause_overdue(Some(s(10)), Some(s(10))));
    assert!(post_pause_overdue(Some(s(10)), Some(s(16))), "a worker lingering after Paused is reaped");
    assert!(!vr_stall_overdue(true, false, true, s(120)), "integrated GPU does not stall VR discrete GPU");
    assert!(!vr_stall_overdue(false, true, true, s(120)), "already told");
    assert!(!vr_stall_overdue(false, false, false, s(120)), "not in VR");
    assert!(!vr_stall_overdue(false, false, true, s(30)), "making progress");
    assert!(vr_stall_overdue(false, false, true, s(60)), "starved at 0% GPU in VR: pause to release RAM/VRAM");
}

#[test]
fn a_starved_vr_reconstruction_pauses_and_releases_worker_until_vr_ends() {
    let ctl = Controller::new(Settings { reconstruct_while_playing: WhilePlaying::GraphicsCard, ..Settings::default() });
    let dir = session("vr-stall");
    ctl.update(|s| {
        s.vrchat.running = true;
        s.steamvr.running = true;
    });
    running(&ctl, &dir, false, PAUSED);
    // Simulate 61 seconds with zero progress (governor starved by VRChat in VR).
    ctl.reconstruction.lock().unwrap().as_mut().unwrap().last_progress = Instant::now() - VR_STALL_PAUSE - Duration::from_secs(1);
    ctl.check_pausing();
    gone(&ctl);
    let j = ctl.view().reconstruction.clone().expect("progress stays on show as paused");
    assert!(j.paused, "paused to release GPU/RAM");
    assert!(ctl.held_for_vrchat(), "held while VRChat continues running in VR");
    assert!(ctl.running_reconstruction().is_none(), "worker exited and freed memory");
    // Once VRChat closes, the stall hold clears cleanly.
    ctl.update(|s| s.vrchat.running = false);
    ctl.vrchat_changed(false);
    assert!(!ctl.held_for_vrchat(), "hold clears when VRChat closes");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// More training while nobody is here (super::improve_ctl): stopped by somebody back, a capture or VRChat, it keeps what it did,
/// leaves nothing on show or in line, and says nothing.
#[test]
fn more_training_stops_without_a_trace_and_keeps_what_it_did() {
    let ctl = Controller::new(Settings::default());
    let dir = session("improve-back");
    let improving = |ctl: &Shared| {
        running(ctl, &dir, false, PAUSED);
        ctl.reconstruction.lock().unwrap().as_mut().unwrap().improve = true;
    };
    for stop in [Controller::stop_improving as fn(&Controller), Controller::capture_takes_the_gpu] {
        improving(&ctl);
        assert_eq!(ctl.improving(), Some(dir.clone()));
        stop(&ctl);
        gone(&ctl);
        assert!(ctl.view().reconstruction.is_none() && ctl.view().reconstruct_queue.is_empty(), "nothing on show, nothing in line");
        assert!(orbiters_reconstruct::checkpoint::exists(&dir), "what it did is kept");
        assert!(!toast(&ctl, "reconstruction") && !toast(&ctl, "Reconstruction"), "nothing said");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// It crashed, failed or was stopped by hand: not tried again for the same result, and no error for something nobody asked for.
#[test]
fn more_training_that_failed_is_not_tried_again() {
    let ctl = Controller::new(Settings::default());
    for lines in ["", r#"& echo {"event":"error","message":"no graphics memory"}"#] {
        let dir = session("improve-failed");
        let result = orbiters_core::reconstruction::dir(&dir);
        std::fs::create_dir_all(&result).unwrap();
        running(&ctl, &dir, false, lines);
        {
            let mut run = ctl.reconstruction.lock().unwrap();
            let run = run.as_mut().unwrap();
            run.improve = true;
            // (The stand-in leaves once it is asked anything.)
            run.handle.pause().unwrap();
        }
        gone(&ctl);
        assert!(result.join(orbiters_core::reconstruction::TRIED_FILE).is_file(), "noted");
        assert!(!orbiters_reconstruct::checkpoint::exists(&dir));
        assert!(!ctl.take_notices().iter().any(|n| matches!(n, Notice::Toast { .. })), "nothing said");
        assert!(ctl.view().reconstruction.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_capture_pauses_the_run_and_its_progress_stays_on_show() {
    let ctl = Controller::new(Settings::default());
    let dir = session("capture");
    capturing(&ctl, true);
    let (acknowledge, wait_for_ack) = std::sync::mpsc::channel();
    let wait_for_ack = std::cell::Cell::new(Some(wait_for_ack));
    running_with(&ctl, &dir, false, PAUSED, move || {
        if let Some(wait) = wait_for_ack.take() {
            let _ = wait.recv();
        }
    });
    let before = ctl.view().reconstruction.as_ref().map(overall_progress).unwrap();
    assert!((before - 0.52).abs() < 1e-5);
    let (asked, wait_for_request) = std::sync::mpsc::channel();
    let capture = ctl.clone();
    let request = std::thread::spawn(move || {
        capture.capture_takes_the_gpu();
        let _ = asked.send(());
    });
    // Capture returns even though the worker's reply is still blocked.
    wait_for_request.recv_timeout(Duration::from_secs(30)).expect("the capture waited for the worker's reply");
    request.join().unwrap();
    assert!(toast(&ctl, "continues from where it was"), "the notice");
    let j = ctl.view().reconstruction.clone().unwrap();
    assert!(j.paused && overall_progress(&j) == before);
    assert_eq!(ctl.view().reconstruct_queue, vec![dir.clone()], "first in line");
    assert!(!ctl.pause_reconstruction(), "asked once");
    acknowledge.send(()).unwrap();
    gone(&ctl);
    let j = ctl.view().reconstruction.clone().expect("on show, paused");
    assert!(j.paused && overall_progress(&j) == before && j.iteration == 500);
    assert!(orbiters_reconstruct::checkpoint::exists(&dir));
    // What it shows wherever it shows anything, and why.
    let snap = ctl.view();
    let facts = again::Facts { dir: &dir, reconstructed: false, no_keyframes: false, no_depth: false, trimmed: false };
    match again::offer(&facts, &snap) {
        Offer::Paused { fraction, why } => {
            assert_eq!(fraction, before);
            assert!(why.contains("when the capture ends"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    assert!(again::offer(&facts, &snap).running() && again::offer(&facts, &snap).label() == "Stop reconstruction");
    let (badge, _) = crate::pages::sessions::job_badge(&j, &snap);
    assert_eq!(badge, "Paused 52% · continues after the capture");
    // Not while the capture runs.
    ctl.next_reconstruction();
    assert!(ctl.running_reconstruction().is_none());
    assert_eq!(ctl.view().reconstruct_queue, vec![dir.clone()]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A run going on shows what it kept while it reads its session again, then its steps; one that cannot go on says so.
#[test]
fn progress_never_falls_while_a_run_goes_on() {
    let ctl = Controller::new(Settings::default());
    let dir = session("floor");
    capturing(&ctl, true);
    running(&ctl, &dir, false, PAUSED);
    ctl.capture_takes_the_gpu();
    gone(&ctl);
    let kept = overall_progress(&ctl.view().reconstruction.clone().unwrap());
    // What start_reconstruction does, then what the worker says.
    ctl.update(|s| {
        let j = s.reconstruction.as_mut().unwrap();
        j.paused = false;
        j.resuming = true;
    });
    ctl.on_reconstruct_event(ReconstructEvent::Stage { stage: Stage::Loading, progress: 0.0 });
    assert_eq!(overall_progress(&ctl.view().reconstruction.clone().unwrap()), kept, "reading the session again does not go back");
    ctl.on_reconstruct_event(ReconstructEvent::Resumed { iteration: 500, iterations: 1000, gaussians: 42_000, psnr: Some(30.0), seconds: 10.0 });
    ctl.on_reconstruct_event(ReconstructEvent::Stage { stage: Stage::Loading, progress: 0.9 });
    let j = ctl.view().reconstruction.clone().unwrap();
    assert!(j.resuming && j.iteration == 500 && overall_progress(&j) == kept);
    ctl.on_reconstruct_event(ReconstructEvent::Stage { stage: Stage::Training, progress: 0.5 });
    let j = ctl.view().reconstruction.clone().unwrap();
    assert!(!j.resuming && overall_progress(&j) == kept);
    // Its checkpoint turned out useless: from the start, and said.
    ctl.on_reconstruct_event(ReconstructEvent::Stage { stage: Stage::Seeding, progress: 0.0 });
    let j = ctl.view().reconstruction.clone().unwrap();
    assert!(overall_progress(&j) <= 0.06 && j.iteration == 0 && j.psnr.is_none());
    assert!(toast(&ctl, "it starts over"));
    // A pause that could not be kept says why.
    ctl.on_reconstruct_event(ReconstructEvent::Paused { kept: false, message: Some("only 900 MB is free on the disk".into()) });
    assert!(toast(&ctl, "only 900 MB"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Stop means stop, paused or running: no job, nothing waiting, nothing to go on from.
#[test]
fn stopping_a_paused_or_running_reconstruction_leaves_nothing() {
    let ctl = Controller::new(Settings::default());
    let dir = session("stop");
    capturing(&ctl, true);
    running(&ctl, &dir, false, PAUSED);
    ctl.capture_takes_the_gpu();
    gone(&ctl);
    assert!(ctl.stop_reconstruction());
    assert!(ctl.view().reconstruction.is_none() && ctl.view().reconstruct_queue.is_empty());
    assert!(!orbiters_reconstruct::checkpoint::exists(&dir), "paused and stopped");
    assert!(!ctl.stop_reconstruction(), "nothing left to stop");

    std::fs::write(dir.join(orbiters_core::reconstruction::CHECKPOINT_FILE), b"kept").unwrap();
    running(&ctl, &dir, false, "");
    assert!(ctl.stop_reconstruction());
    gone(&ctl);
    assert!(ctl.view().reconstruction.is_none() && ctl.view().reconstruct_queue.is_empty());
    assert!(!orbiters_reconstruct::checkpoint::exists(&dir), "stopped while it went on from it");

    // Stopped while it pauses.
    std::fs::write(dir.join(orbiters_core::reconstruction::CHECKPOINT_FILE), b"kept").unwrap();
    running(&ctl, &dir, false, PAUSED);
    ctl.capture_takes_the_gpu();
    assert!(ctl.stop_reconstruction());
    gone(&ctl);
    assert!(ctl.view().reconstruction.is_none() && ctl.view().reconstruct_queue.is_empty());
    assert!(!orbiters_reconstruct::checkpoint::exists(&dir));

    // Taken off the list after the app opened on it.
    std::fs::write(dir.join(orbiters_core::reconstruction::CHECKPOINT_FILE), b"kept").unwrap();
    ctl.change_queue(|q| q.push_back(dir.clone()));
    ctl.unqueue_reconstruction(&dir);
    assert!(!orbiters_reconstruct::checkpoint::exists(&dir));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A pause that came too late: it finished, or failed. Nothing goes on, and what shows is over.
#[test]
fn a_run_that_ends_as_it_is_asked_to_pause_is_over() {
    let ctl = Controller::new(Settings::default());
    let dir = session("late");
    capturing(&ctl, true);
    running(&ctl, &dir, false, r#"& echo {"event":"error","message":"late"}"#);
    ctl.capture_takes_the_gpu();
    gone(&ctl);
    assert!(toast(&ctl, "failed: late"));
    assert!(ctl.view().reconstruction.is_none() && ctl.view().reconstruct_queue.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A worker that leaves without a word while pausing goes on from its last checkpoint: the file is what counts. One that
/// crashes unasked starts over: what it went on from may be what crashed it.
#[test]
fn a_worker_that_dies_keeps_or_loses_what_it_should() {
    let ctl = Controller::new(Settings::default());
    let dir = session("dies");
    capturing(&ctl, true);
    running(&ctl, &dir, false, "");
    ctl.capture_takes_the_gpu();
    gone(&ctl);
    assert!(ctl.view().reconstruction.as_ref().is_some_and(|j| j.paused) && ctl.view().reconstruct_queue == vec![dir.clone()]);
    assert!(orbiters_reconstruct::checkpoint::exists(&dir));
    assert!(!toast(&ctl, "stopped unexpectedly"));
    ctl.change_queue(VecDeque::clear);
    ctl.update(|s| s.reconstruction = None);

    // Unasked: the stand-in leaves as soon as it is told anything, so tell it nothing a pause would.
    running(&ctl, &dir, false, "");
    ctl.reconstruction.lock().unwrap().as_mut().unwrap().handle.cancel();
    gone(&ctl);
    assert!(toast(&ctl, "stopped unexpectedly"));
    assert!(!orbiters_reconstruct::checkpoint::exists(&dir));
    assert!(ctl.view().reconstruction.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// All pauses behave alike: held for VRChat whenever the run started, moved between GPUs as the setting says.
#[test]
fn a_run_follows_where_the_setting_has_it_beside_vrchat() {
    let settings_with = |w: WhilePlaying| Settings { reconstruct_while_playing: w, ..Settings::default() };
    let dir = session("playing");

    // Beside VRChat on the card when the setting says so: VRChat starting changes nothing.
    let ctl = Controller::new(settings_with(WhilePlaying::GraphicsCard));
    capturing(&ctl, true);
    running(&ctl, &dir, false, PAUSED);
    ctl.update(|s| s.vrchat.running = true);
    ctl.vrchat_changed(true);
    assert!(ctl.running_reconstruction().is_some() && !ctl.view().reconstruction.clone().unwrap().paused);
    ctl.stop_reconstruction();
    gone(&ctl);

    // After VRChat: it pauses, says so, and says when it goes on.
    std::fs::write(dir.join(orbiters_core::reconstruction::CHECKPOINT_FILE), b"kept").unwrap();
    let ctl = Controller::new(settings_with(WhilePlaying::AfterVrchat));
    running(&ctl, &dir, false, PAUSED);
    ctl.update(|s| s.vrchat.running = true);
    ctl.vrchat_changed(true);
    assert!(ctl.view().reconstruction.clone().unwrap().paused);
    assert!(toast(&ctl, "once VRChat closes"));
    gone(&ctl);
    assert!(crate::pages::sessions::pause_why(&ctl.view()).contains("once VRChat closes"));
    assert!(ctl.running_reconstruction().is_none(), "held");

    // On a break it may run; the headset back on pauses it.
    ctl.change_queue(VecDeque::clear);
    *ctl.headset_off_since.lock().unwrap() = Some(Instant::now() - HEADSET_BREAK * 2);
    running(&ctl, &dir, false, PAUSED);
    ctl.follow_while_playing();
    assert!(!ctl.view().reconstruction.clone().unwrap().paused, "on a break");
    ctl.set_headset(Some(true));
    assert!(ctl.view().reconstruction.clone().unwrap().paused, "the break is over");
    gone(&ctl);

    // On the integrated GPU beside VRChat: to the card once it closes, keeping what it did.
    let ctl = Controller::new(settings_with(WhilePlaying::IntegratedGpu));
    capturing(&ctl, true);
    ctl.update(|s| s.vrchat.running = true);
    running(&ctl, &dir, true, PAUSED);
    ctl.follow_while_playing();
    assert!(!ctl.view().reconstruction.clone().unwrap().paused, "where the setting has it");
    ctl.update(|s| s.vrchat.running = false);
    ctl.vrchat_changed(false);
    assert!(ctl.view().reconstruction.clone().unwrap().paused);
    assert!(toast(&ctl, "on the graphics card"));
    gone(&ctl);

    // And to the integrated GPU when VRChat starts beside a run on the card.
    ctl.change_queue(VecDeque::clear);
    running(&ctl, &dir, false, PAUSED);
    ctl.update(|s| s.vrchat.running = true);
    ctl.vrchat_changed(true);
    assert!(ctl.view().reconstruction.clone().unwrap().paused);
    assert!(toast(&ctl, "on the integrated GPU"));
    gone(&ctl);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Closing the app asks it to keep what it has, and waits for it within reason; the next start finds it.
#[test]
fn quitting_keeps_a_run_for_the_next_time() {
    let dir = session("quit");
    let root = dir.parent().unwrap().to_path_buf();
    let settings = Settings { sessions_dir: root, ..Settings::default() };
    let ctl = Controller::new(settings);
    running(&ctl, &dir, false, PAUSED);
    let asked = Instant::now();
    ctl.shutdown();
    assert!(asked.elapsed() < QUIT_PAUSE_LIMIT, "it left by itself");
    assert!(ctl.reconstruction.lock().unwrap().is_none());
    assert!(orbiters_reconstruct::checkpoint::exists(&dir));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Batch 1231: a first picture opens while its run sharpens it. A pause keeps it (the run goes on to the final one), the
/// window's badge says it sharpens while it runs; a stop, or a worker that crashes, takes it away with what it went on
/// from: nothing soft is left that could pass for a finished capture.
#[test]
fn a_first_picture_lives_as_long_as_its_run() {
    use orbiters_core::reconstruction::{first_dir, read_first, FIRST_FILE, PLY_FILE};
    let soft = |dir: &Path| {
        let first = first_dir(dir);
        std::fs::create_dir_all(&first).unwrap();
        std::fs::write(first.join(PLY_FILE), b"soft splats").unwrap();
        std::fs::write(first.join(FIRST_FILE), br#"{"iteration":100,"iterations":1000,"created_utc":"2026-12-21T12:00:00Z"}"#).unwrap();
    };
    let ctl = Controller::new(Settings::default());
    let dir = session("first");
    soft(&dir);
    capturing(&ctl, true);
    running(&ctl, &dir, false, r#"& echo {"event":"first_picture","iteration":100,"iterations":1000} & echo {"event":"pausing"} & echo {"event":"paused","kept":true,"message":null}"#);
    ctl.capture_takes_the_gpu();
    gone(&ctl);
    let j = ctl.view().reconstruction.clone().expect("on show, paused");
    assert!(j.first && j.paused, "{j:?}");
    assert!(read_first(&dir).is_some(), "a pause keeps the first picture");
    let snap = ctl.view();
    assert!(crate::pages::sessions::job_badge(&j, &snap).0.starts_with("Paused 52%"), "paused says paused");
    let running_job = ReconstructionJob { paused: false, ..j.clone() };
    assert_eq!(crate::pages::sessions::job_badge(&running_job, &snap).0, "Sharpening 52%");

    // Stopped: nothing of it stays.
    assert!(ctl.stop_reconstruction());
    assert!(!first_dir(&dir).exists() && !orbiters_reconstruct::checkpoint::exists(&dir));

    // A worker that crashes after its first picture: the capture is not finished, and says so by having no 3D.
    std::fs::write(dir.join(orbiters_core::reconstruction::CHECKPOINT_FILE), b"kept").unwrap();
    soft(&dir);
    capturing(&ctl, false);
    running(&ctl, &dir, false, "");
    ctl.reconstruction.lock().unwrap().as_mut().unwrap().handle.cancel();
    gone(&ctl);
    assert!(toast(&ctl, "stopped unexpectedly"));
    assert!(!first_dir(&dir).exists(), "a crash leaves no soft picture behind");
    assert!(ctl.view().reconstruction.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Batch 1235, row 23: from VR, the 3D of one capture is put off to the end of VR or asked for now, whatever the setting says of the others. Put off, a
/// run under way leaves the card, says when it goes on, and is still in line after N4N0 is closed.
#[test]
fn a_3d_put_off_to_the_end_of_vr_waits_for_it_and_one_asked_for_now_does_not() {
    use crate::state::MakeWhen;
    let root = std::env::temp_dir().join(format!("orbiters-make-when-{}", uuid::Uuid::new_v4()));
    let made = |name: &str| {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), b"{}").unwrap();
        dir
    };
    let (dir, other) = (made("one"), made("two"));
    std::fs::write(dir.join(orbiters_core::reconstruction::CHECKPOINT_FILE), b"kept").unwrap();
    let list = root.join("make-3d-after-vr.json");
    let with = |w: WhilePlaying| Settings { reconstruct_while_playing: w, sessions_dir: root.clone(), ..Settings::default() };
    let in_vr = |ctl: &Shared| ctl.update(|s| {
        s.vrchat.running = true;
        s.steamvr.running = true;
    });

    let ctl = Controller::new(with(WhilePlaying::GraphicsCard));
    in_vr(&ctl);
    running(&ctl, &dir, false, PAUSED);
    ctl.reconstruct_when(dir.clone(), MakeWhen::AfterVr).unwrap();
    assert!(ctl.view().reconstruction.clone().unwrap().paused, "it leaves the card at once");
    assert!(toast(&ctl, "once you leave VR"));
    gone(&ctl);
    assert!(ctl.running_reconstruction().is_none(), "held");
    assert_eq!(ctl.view().reconstruct_queue, vec![dir.clone()], "in line, with what it did");
    assert!(orbiters_reconstruct::checkpoint::exists(&dir));
    assert!(crate::pages::sessions::pause_why(&ctl.view()).contains("once you leave VR"));
    assert!(!ctl.held(&other), "the others go by the setting");
    assert!(list.is_file());

    // The headset off a minute, or SteamVR closed: it is over.
    assert!(!ctl.after_vr_due());
    *ctl.headset_off_since.lock().unwrap() = Some(Instant::now() - HEADSET_BREAK * 2);
    assert!(ctl.after_vr_due() && !ctl.held(&dir));
    *ctl.headset_off_since.lock().unwrap() = None;
    assert!(ctl.held(&dir));

    // N4N0 closed meanwhile: the next one has it in line, for then.
    let next = Controller::new(with(WhilePlaying::GraphicsCard));
    in_vr(&next);
    next.go_on_after_vr();
    assert_eq!(next.view().reconstruct_queue, vec![dir.clone()]);
    assert!(next.held(&dir) && next.view().made_after_vr(&dir));

    // Asked for now where the setting waits for VRChat: first in line, and nothing holds it (a capture under way keeps the stand-in's place free).
    let ctl = Controller::new(with(WhilePlaying::AfterVrchat));
    in_vr(&ctl);
    capturing(&ctl, true);
    ctl.queue_reconstruction(other.clone()).unwrap();
    ctl.queue_reconstruction(dir.clone()).unwrap();
    assert!(ctl.held(&dir) && ctl.view().made_after_vr(&dir));
    ctl.vr_stall_held.store(true, Ordering::Relaxed);
    ctl.reconstruct_when(dir.clone(), MakeWhen::Now).unwrap();
    assert_eq!(ctl.view().reconstruct_queue, vec![dir.clone(), other.clone()]);
    assert!(!ctl.held(&dir) && !ctl.view().made_after_vr(&dir) && ctl.held(&other));
    // Taken off the list: nothing is remembered of it, here or on the disk.
    ctl.reconstruct_when(dir.clone(), MakeWhen::AfterVr).unwrap();
    ctl.unqueue_reconstruction(&dir);
    assert!(ctl.view().reconstruct_when.is_empty() && !list.exists());
    std::fs::remove_dir_all(&root).unwrap();
}
