use super::*;
use orbiters_link::{device_id_of, memory::MemoryBoard};
#[path = "../examples/support/mod.rs"]
mod support;
use support::*;

struct Pair {
    a: Exchange,
    b: Exchange,
    left: Arc<Background>,
    right: Arc<Background>,
    local: Arc<Sandbox>,
    remote: Arc<Sandbox>,
    dir: PathBuf,
    _tmp: tempfile::TempDir,
}
impl Pair {
    fn new(old: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let a = Exchange::default();
        let b = Exchange::default();
        let board = MemoryBoard::new();
        let local = Sandbox::new(root.join("local"), None);
        let remote = Sandbox::new(root.join("remote"), None);
        local.capacity.locked().class = Class::Integrated;
        let left = link(&board, &local.root, [3; 32], device_id_of(&[4; 32]), Some(&a), None);
        let right = link(&board, &remote.root, [4; 32], left.id(), (!old).then_some(&b), None);
        attach(&a, &left, right.id(), &local, "v1");
        attach(&b, &right, left.id(), &remote, "v1");
        connect(&left, right.id());
        connect(&right, left.id());
        let dir = root.join("capture");
        fixture(&dir, 2 << 20);
        Self { a, b, left, right, local, remote, dir, _tmp: tmp }
    }
    fn start(&self, wait: bool) {
        self.a.command(Command::Make { dir: self.dir.clone(), target: Target::Device(peer(self.right.id())), wait })
    }
    /// The limit is on standing still: a busy machine takes its time, and that is no fault.
    fn until(&self, what: impl Fn(&Job) -> bool) -> Job {
        let start = Instant::now();
        let mut moved = start;
        let mut last = Snapshot::default();
        loop {
            let s = self.a.snapshot().unwrap();
            if let Some(job) = s.jobs.iter().find(|j| what(j)) {
                return job.clone();
            }
            if s != last {
                moved = Instant::now();
                last = s.clone();
            }
            let still = moved.elapsed() < Duration::from_secs(18) && start.elapsed() < Duration::from_secs(180);
            assert!(still, "source {s:?}, worker {:?}", self.b.snapshot());
            thread::sleep(Duration::from_millis(25));
        }
    }
}
impl Drop for Pair {
    fn drop(&mut self) {
        self.a.stop();
        self.b.stop();
    }
}
#[test]
fn direct_round_trip() {
    let pair = Pair::new(false);
    let start = Instant::now();
    pair.start(false);
    let early = pair.until(|j| j.first);
    assert_eq!(early.progress, 200);
    assert!(rec::read_first(&pair.dir).is_some());
    let dest = pair.b.snapshot().unwrap().jobs[0].clone();
    assert!(dest.incoming && dest.device == peer(pair.left.id()));
    for private in ["audio.wav", "video.mp4", "keyframes/000009.qoi"] {
        assert!(!dest.dir.join(private).exists())
    }
    assert!(!fs::read_to_string(dest.dir.join("manifest.json")).unwrap().contains("private"));
    let job = pair.until(|j| j.state == State::Finished);
    eprintln!("input {} bytes, first and result {} bytes, elapsed {:?}", job.sent, job.received, start.elapsed());
    let (a, b) = (*pair.a.service().traffic.locked(), *pair.b.service().traffic.locked());
    eprintln!("input {:?}, return {:?}, control {} bytes across both links", b, a, a.0 + b.0 - a.1 - b.1);
    assert_eq!(a.1 + b.1, job.sent + job.received);
    assert_eq!(job.sent, 2 * (2 << 20) + 2 * 2048 + 512);
    assert_eq!(pair.local.published.locked().as_slice(), [true, false]);
    assert!(rec::read_preview(&pair.dir).is_some() && !rec::first_dir(&pair.dir).exists());
    assert!(rec::dir(&pair.dir).join("held-out/000001.qoi").is_file());
    let report: serde_json::Value = serde_json::from_slice(&fs::read(rec::dir(&pair.dir).join(rec::REPORT_FILE)).unwrap()).unwrap();
    assert_eq!(report["made_on"], peer(pair.right.id()));
    assert_eq!(pair.local.here.load(Ordering::Relaxed), 0);
}

fn wait_for(mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        // Only the patience before giving up: a busy PC needed more than fifteen seconds for one whole hand-over.
        assert!(start.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(25))
    }
}
#[test]
fn copies_are_reused_by_content_and_play_pauses_the_job() {
    let p = Pair::new(false);
    let copy = p.remote.root.join("kept");
    fixture(&copy, 2 << 20);
    *p.remote.copy.locked() = Some(copy.clone());
    p.remote.hold.store(true, Ordering::Relaxed);
    p.start(false);
    let j = p.until(|j| j.first);
    assert_eq!(j.sent, 0);
    p.remote.capacity.locked().playing = true;
    p.until(|j| j.state == State::Paused);
    p.remote.hold.store(false, Ordering::Relaxed);
    p.remote.capacity.locked().playing = false;
    p.until(|j| j.state == State::Finished);
    assert!(!rec::dir(&copy).exists());
    assert!(p.local.published.locked().as_slice() == [true, false]);
}
#[test]
fn stop_waits_for_neither_the_gpu_nor_reconnection() {
    let p = Pair::new(false);
    p.remote.hold.store(true, Ordering::Relaxed);
    p.start(true);
    p.until(|j| j.first);
    p.a.command(Command::Stop(p.dir.clone()));
    p.until(|j| j.state == State::Stopped);
    wait_for(|| p.remote.cancels.load(Ordering::Relaxed) > 0);
    assert_eq!(p.local.here.load(Ordering::Relaxed), 0);
    assert!(!rec::dir(&p.dir).exists() && !rec::first_dir(&p.dir).exists());
}
#[test]
fn old_peer_falls_back() {
    let p = Pair::new(true);
    p.start(false);
    p.until(|j| j.state == State::Local(Some(Reason::Update)));
    assert_eq!(p.local.here.load(Ordering::Relaxed), 1)
}
#[test]
fn refusal_and_space_checked_before_frame_bytes() {
    let p = Pair::new(false);
    for (state, why) in [
        (Capacity { off: true, ..Default::default() }, Reason::Off),
        (Capacity { playing: true, ..Default::default() }, Reason::Playing),
        (Capacity { battery: true, ..Default::default() }, Reason::Battery),
        (Capacity { queue: 3, ..Default::default() }, Reason::Busy),
        (Capacity::default(), Reason::NoSpace),
    ] {
        *p.remote.capacity.locked() = state;
        p.remote.free.store(1, Ordering::Relaxed);
        p.start(false);
        let j = p.until(|j| j.state == State::Local(Some(why)));
        assert_eq!(j.sent, 0);
        assert!(p.remote.start_time().is_none());
    }
    assert_eq!(p.local.here.load(Ordering::Relaxed), 5);
}
#[test]
fn updates_and_worker_death_come_home() {
    let p = Pair::new(false);
    p.b.stop();
    attach(&p.b, &p.right, p.left.id(), &p.remote, "v2");
    p.start(false);
    p.until(|j| j.state == State::Local(Some(Reason::Update)));
    p.b.stop();
    attach(&p.b, &p.right, p.left.id(), &p.remote, "v1");
    p.remote.fail.store(true, Ordering::Relaxed);
    p.start(false);
    p.until(|j| j.state == State::Local(Some(Reason::Worker)));
    assert_eq!(p.local.here.load(Ordering::Relaxed), 2);
}
#[test]
fn automatic_counts_both_transfers_and_measured_training() {
    let p = Pair::new(false);
    let s = p.a.service();
    let list = List::input(&p.dir, &|| false).unwrap();
    let who = peer(p.right.id());
    let offer = s.estimate(&p.dir, &list);
    assert_eq!(offer.fastest, Some(who.clone()));
    assert!(s.speeds.locked()[&who] > 0);
    s.speeds.locked().insert(who.clone(), 128 << 10);
    assert_eq!(s.estimate(&p.dir, &list).fastest, None);
    s.speeds.locked().insert(who.clone(), 1 << 30);
    p.local.capacity.locked().measured_ms = measurement(&rec::Report { iterations: 3000, seconds: 40.999, ..Default::default() });
    let offer = s.estimate(&p.dir, &list);
    assert_eq!(offer.here_seconds, offer.choices[0].seconds);
    assert_eq!(offer.fastest, None);
    p.a.command(Command::Make { dir: p.dir.clone(), target: Target::Automatic, wait: false });
    p.until(|j| j.state == State::Local(None));
    p.remote.capacity.locked().measured_ms = Some(1500);
    p.a.command(Command::Make { dir: p.dir.clone(), target: Target::Automatic, wait: false });
    p.until(|j| j.state == State::Finished);
}
#[test]
fn stale_deleted_and_changed_inputs_never_publish() {
    for change in 0..4 {
        let p = Pair::new(false);
        p.remote.hold.store(true, Ordering::Relaxed);
        p.start(false);
        p.until(|j| j.first);
        match change {
            0 => fs::remove_dir_all(&p.dir).unwrap(),
            1 => render(&p.dir, false, 2),
            2 => {
                fs::remove_dir_all(&p.dir).unwrap();
                fixture(&p.dir, 2 << 20)
            }
            _ => fs::write(p.dir.join("keyframes/000000.qoi"), b"new").unwrap(),
        }
        p.remote.hold.store(false, Ordering::Relaxed);
        p.until(|j| j.state == State::Failed(Reason::Changed));
        if change == 0 {
            assert!(!p.dir.exists())
        }
        if change == 1 {
            assert_eq!(rec::read_report(&p.dir).unwrap().gaussians, 2)
        }
        assert_eq!(*p.local.published.locked(), vec![true]);
        assert_eq!(p.local.here.load(Ordering::Relaxed), 0)
    }
}
#[test]
fn waiting_survives_revocation_and_restart() {
    let p = Pair::new(false);
    p.remote.hold.store(true, Ordering::Relaxed);
    p.start(true);
    p.until(|j| j.first);
    p.b.turn(&p.right, vec![], Some(Instant::now()), || unreachable!());
    p.until(|j| matches!(j.state, State::Waiting(Reason::Offline)));
    wait_for(|| p.remote.cancels.load(Ordering::Relaxed) > 0);
    assert_eq!(p.local.here.load(Ordering::Relaxed), 0);
    p.a.stop();
    p.b.stop();
    p.remote.hold.store(false, Ordering::Relaxed);
    attach(&p.b, &p.right, p.left.id(), &p.remote, "v1");
    attach(&p.a, &p.left, p.right.id(), &p.local, "v1");
    p.until(|j| j.state == State::Finished);
    assert_eq!(*p.local.published.locked(), vec![true, false]);
}
#[test]
fn direct_link_drops_during_training() {
    let p = Pair::new(false);
    p.remote.hold.store(true, Ordering::Relaxed);
    p.start(false);
    p.until(|j| j.first);
    p.b.stop();
    p.right.block_on(|link| async { link.disconnect(p.left.id()) });
    p.until(|j| j.state == State::Local(Some(Reason::Offline)));
    assert_eq!(p.local.here.load(Ordering::Relaxed), 1)
}
#[test]
fn hostile_paths_sizes_offsets_and_substituted_replies() {
    let p = Pair::new(false);
    let list = List::input(&p.dir, &|| false).unwrap();
    for rel in
        ["../escape", "keyframes/../a", "/system", "keyframes/000001.qoi:stream", "frames.bin/xx", "audio.wav", "KEYFRAMES/000001.qoi", "depth/00000.d16"]
    {
        let mut bad = list.clone();
        bad.files[0].rel = rel.into();
        assert_eq!(bad.validate(), Err(Reason::Invalid), "{rel}");
    }
    let mut bad = list.clone();
    bad.files[0].size = u64::MAX;
    assert_eq!(bad.validate(), Err(Reason::Invalid));
    let src = Source::new(p.dir.clone(), list).unwrap();
    for range in [
        Range { len: 1, file: u32::MAX, offset: 0 },
        Range { len: 1, file: 0, offset: u64::MAX },
        Range { len: u32::MAX, file: 0, offset: 0 },
        Range { len: 0, file: 0, offset: 0 },
    ] {
        assert_eq!(src.read(range), Err(Reason::Invalid));
    }
    p.remote.hold.store(true, Ordering::Relaxed);
    p.start(false);
    p.until(|j| j.first);
    let service = p.b.service();
    let i = service.incoming.locked().clone().unwrap();
    let forged = Key { input: [0; 32], nonce: i.key.nonce };
    assert!(service.call(p.left.id(), Ask::Page(forged, Part::Input, 0)).is_err());
    let source = i.first.locked().clone().unwrap();
    *i.result.locked() = Some(source.clone());
    i.update.locked().result = Some(source.hash);
    p.until(|j| j.state == State::Local(Some(Reason::Invalid)));
    assert!(!rec::dir(&p.dir).exists());
}
#[test]
fn expired_lease_current_account_and_roster_are_independent() {
    let p = Pair::new(false);
    let s = p.a.service();
    let d = p.right.id();
    assert!(s.call(d, Ask::Status).is_ok());
    p.remote.current.store(false, Ordering::Release);
    assert!(s.call(d, Ask::Status).is_err());
    p.remote.current.store(true, Ordering::Release);
    p.b.turn(&p.right, vec![p.left.id()], Some(Instant::now()), || unreachable!());
    assert!(s.call(d, Ask::Status).is_err());
    p.b.turn(&p.right, vec![], Some(Instant::now() + Duration::from_secs(60)), || unreachable!());
    assert!(s.call(d, Ask::Status).is_err());
    assert!(std::hint::black_box(RECONSTRUCT).direct_only);
}

// A subprocess owns both ends so the real endpoint can be disconnected
// at an exact write boundary without exposing global hooks to other tests.
static DROP: std::sync::OnceLock<(Arc<Background>, Arc<Background>)> = std::sync::OnceLock::new();
static DROPPED: AtomicBool = AtomicBool::new(false);
pub fn interrupt(stage: &str) {
    if std::env::var("ORBITERS_3D_TEST_CUT").as_deref() == Ok(stage) {
        if let Some((a, b)) = DROP.get() {
            if !DROPPED.swap(true, Ordering::SeqCst) {
                a.block_on(|link| async { link.disconnect(b.id()) });
                wait_for(|| !matches!(a.status().borrow().peers.get(&b.id()), Some(PeerPath::Direct { .. })));
                thread::sleep(Duration::from_millis(450));
                connect(a, b.id());
                connect(b, a.id());
            }
        } else {
            std::process::exit(42)
        }
    }
}
#[test]
fn crash_recovery() {
    if let Some(root) = std::env::var_os("ORBITERS_3D_TEST_ROOT") {
        let root = PathBuf::from(root);
        let a = Exchange::default();
        let b = Exchange::default();
        let board = MemoryBoard::new();
        let local = Sandbox::new(root.join("local"), None);
        let remote = Sandbox::new(root.join("worker"), None);
        let left = link(&board, &local.root, [3; 32], device_id_of(&[4; 32]), Some(&a), None);
        let right = link(&board, &remote.root, [4; 32], left.id(), Some(&b), None);
        connect(&left, right.id());
        connect(&right, left.id());
        let dir = root.join("capture");
        let drop_link = std::env::var_os("ORBITERS_3D_TEST_DROP").is_some();
        if drop_link {
            assert!(DROP.set((left.clone(), right.clone())).is_ok())
        }
        attach(&b, &right, left.id(), &remote, "v1");
        attach(&a, &left, right.id(), &local, "v1");
        if std::env::var_os("ORBITERS_3D_TEST_CUT").is_some() {
            a.command(Command::Make { dir: dir.clone(), target: Target::Device(peer(right.id())), wait: true });
        }
        wait_for(|| a.snapshot().unwrap().jobs.iter().any(|j| j.state == State::Finished));
        assert_eq!(local.here.load(Ordering::Relaxed), 0);
        assert_eq!(drop_link, DROPPED.load(Ordering::SeqCst));
        assert!(rec::read_preview(&dir).is_some());
        assert!(!rec::first_dir(&dir).exists());
        a.stop();
        b.stop();
        return;
    }
    for stage in ["request", "input", "training", "first", "trained", "result", "installed"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fixture(&root.join("capture"), 2 << 20);
        for cut in [true, false] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", "tests::crash_recovery", "--nocapture"]).env("ORBITERS_3D_TEST_ROOT", &root);
            if cut {
                child.env("ORBITERS_3D_TEST_CUT", stage);
            }
            assert_eq!(child.status().unwrap().code(), Some(if cut { 42 } else { 0 }), "{stage}, cut={cut}");
        }
    }
}

#[test]
fn disconnected_at_each_stage() {
    for stage in ["request", "input", "training", "first", "trained", "result", "installed"] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fixture(&root.join("capture"), 2 << 20);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::crash_recovery", "--nocapture"])
            .env("ORBITERS_3D_TEST_ROOT", &root)
            .env("ORBITERS_3D_TEST_CUT", stage)
            .env("ORBITERS_3D_TEST_DROP", "yes")
            .status()
            .unwrap();
        assert!(status.success(), "{stage}");
    }
}

#[test]
fn resume_only_missing_bytes_and_reject_corrupt_input() {
    let p = Pair::new(false);
    let list = List::input(&p.dir, &|| false).unwrap();
    let source = Source::new(p.dir.clone(), list.clone()).unwrap();
    let key = Key { input: source.hash, nonce: [1; 16] };
    let outgoing = Arc::new(Outgoing::default());
    *outgoing.published.locked() = Some((p.right.id(), key, source));
    p.a.service().outgoing.locked().insert(p.dir.clone(), outgoing);
    let s = p.b.service();
    let partial = p.remote.root.join("partial");
    let halt = AtomicBool::new(false);
    let stop = || halt.load(Ordering::Acquire);
    let pull = Pull { service: &s, device: p.left.id(), key, part: Part::Input, role: Role::Helper(key), stop: &stop };
    let mut before = 0;
    assert_eq!(
        pull.fetch(&partial, &list, |n| {
            before = n;
            if n >= CHUNK as u64 {
                halt.store(true, Ordering::Release)
            }
        }),
        Err(Reason::Stopped)
    );
    halt.store(false, Ordering::Release);
    let mut after = 0;
    pull.fetch(&partial, &list, |n| after = n).unwrap();
    assert_eq!(before + after, list.bytes());
    fs::write(partial.join("keyframes/000000.qoi"), vec![77; 128]).unwrap();
    let mut repaired = 0;
    pull.fetch(&partial, &list, |n| repaired = n).unwrap();
    assert_eq!(repaired, (4 << 20) - 128);
    fs::write(partial.join("keyframes/000000.qoi"), vec![77; 2 << 20]).unwrap();
    assert_eq!(pull.fetch(&partial, &list, |_| panic!()), Err(Reason::Invalid));
    assert!(!partial.join("keyframes/000000.qoi").exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(p.dir.join("frames.bin"), partial.join("keyframes/000000.qoi")).unwrap();
        assert_eq!(pull.fetch(&partial, &list, |_| panic!()), Err(Reason::Invalid));
    }
}

#[test]
fn only_the_training_choices_travel() {
    use orbiters_core::{
        picture::{Picture, WearerChoice},
        settings::PictureMode,
    };
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("source");
    fixture(&dir, 128);
    fs::write(dir.join("skeleton.bin"), b"poses").unwrap();
    fs::write(dir.join("measured.json"), br#"{"eye_heights":[[0,1.65]]}"#).unwrap();
    Picture { mode: PictureMode::World, ..Default::default() }.save(&dir).unwrap();
    WearerChoice { take_out: false }.save(&dir).unwrap();
    let a = List::input(&dir, &|| false).unwrap();
    assert!(!a.files.iter().any(|f| f.rel == "skeleton.bin"));
    WearerChoice { take_out: true }.save(&dir).unwrap();
    let b = List::input(&dir, &|| false).unwrap();
    assert_ne!(a.digest(), b.digest());
    assert!(b.files.iter().any(|f| f.rel == "skeleton.bin"));
    let dst = temp.path().join("remote");
    fs::create_dir(&dst).unwrap();
    fs::copy(dir.join("frames.bin"), dst.join("frames.bin")).unwrap();
    b.prepare(&dst, &|| false, None).unwrap();
    assert!(orbiters_core::picture::wearer_goes(&dst));
    assert!(!Picture::trains_faces(&dst));
    assert_eq!(orbiters_core::measured::eye_height(&dst, None), Some(1.65));
}

#[test]
fn rejects_a_well_formed_result_from_another_job() {
    let p = Pair::new(false);
    p.remote.hold.store(true, Ordering::Relaxed);
    p.start(false);
    p.until(|j| j.first);
    let receiver = p.b.service();
    let i = receiver.incoming.locked().clone().unwrap();
    let wrong = p.remote.root.join("different");
    render(&wrong, false, 4);
    let root = rec::dir(&wrong);
    let report = root.join(rec::REPORT_FILE);
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    v["remote_job"] = serde_json::json!("another");
    v["input_hash"] = serde_json::json!(orbiters_pictures::hex(&[7; 32]));
    fs::write(report, v.to_string()).unwrap();
    let list = List::output(&root, Part::Result, &|| false, None).unwrap();
    let source = Source::new(root, list).unwrap();
    let hash = source.hash;
    *i.result.locked() = Some(source);
    i.update.locked().result = Some(hash);
    let job = p.until(|j| matches!(j.state, State::Finished | State::Local(_) | State::Failed(_)));
    assert_eq!(job.state, State::Local(Some(Reason::Invalid)));
    assert!(!rec::dir(&p.dir).exists());
}

mod review {
    use super::*;
    fn active() -> Pair {
        let p = Pair::new(false);
        p.remote.hold.store(true, Ordering::Release);
        p.start(true);
        p.until(|j| j.first);
        p
    }
    fn settled(p: &Pair) -> State {
        // No limit of its own: after a restart the honest way is longer than 5 s when one answer does not come (2 s until the next try) or the disk
        // is slow to confirm. Standing still is what `until` ends, and it says where both computers stood.
        let began = Instant::now();
        let state = p.until(|j| matches!(j.state, State::Finished | State::Stopped | State::Failed(_) | State::Local(_))).state;
        eprintln!("settled after {:?}", began.elapsed());
        state
    }
    #[test]
    fn a1_stop_on_helper_is_final() {
        for wait in [true, false] {
            let p = Pair::new(false);
            p.remote.hold.store(true, Ordering::Release);
            p.start(wait);
            p.until(|j| j.first);
            let i = p.b.service().incoming.locked().clone().unwrap();
            p.b.command(Command::Stop(i.dir.clone()));
            wait_for(|| p.remote.cancels.load(Ordering::Acquire) > 0);
            for ask in [Ask::Poll(i.key), Ask::Start(i.key, "v1".into())] {
                assert!(matches!(p.a.service().call(p.right.id(), ask), Err(Reason::Stopped)));
            }
            assert_eq!(settled(&p), if wait { State::Failed(Reason::Stopped) } else { State::Local(Some(Reason::Stopped)) });
            assert_eq!(p.remote.attempts.load(Ordering::Acquire), 1);
        }
    }
    #[test]
    fn a1_stop_survives_helper_restart_before_delivery() {
        let p = active();
        let i = p.b.service().incoming.locked().clone().unwrap();
        p.a.stop();
        p.b.command(Command::Stop(i.dir.clone()));
        wait_for(|| p.b.service().incoming.locked().is_none());
        p.b.stop();
        attach(&p.b, &p.right, p.left.id(), &p.remote, "v1");
        attach(&p.a, &p.left, p.right.id(), &p.local, "v1");
        assert_eq!(settled(&p), State::Failed(Reason::Stopped));
        assert_eq!(p.remote.attempts.load(Ordering::Acquire), 1)
    }
    #[test]
    fn a2_one_retry_then_final_even_with_wait() {
        let p = Pair::new(false);
        p.remote.fail.store(true, Ordering::Release);
        p.start(true);
        assert_eq!(settled(&p), State::Failed(Reason::Worker));
        assert_eq!(p.remote.attempts.load(Ordering::Acquire), 2);
        let q = Pair::new(false);
        q.remote.free.store(1, Ordering::Release);
        q.start(true);
        assert_eq!(settled(&q), State::Failed(Reason::NoSpace));
    }
    #[test]
    fn a3_recovery_uses_the_two_live_versions() {
        let p = active();
        p.a.stop();
        p.b.stop();
        thread::sleep(Duration::from_millis(650));
        p.remote.hold.store(false, Ordering::Release);
        attach(&p.b, &p.right, p.left.id(), &p.remote, "v2");
        attach(&p.a, &p.left, p.right.id(), &p.local, "v2");
        assert_eq!(settled(&p), State::Finished);
    }
    #[test]
    fn a4_hold_first_and_final_on_either_end() {
        for on_sender in [true, false] {
            let p = active();
            let q = if on_sender { &p.local } else { &p.remote };
            q.capacity.locked().capturing = true;
            let bytes = p.a.service().traffic.locked().1;
            p.remote.hold.store(false, Ordering::Release);
            thread::sleep(Duration::from_millis(1700));
            assert_eq!(p.a.service().traffic.locked().1, bytes);
            assert!(!rec::dir(&p.dir).exists());
            q.capacity.locked().capturing = false;
            assert_eq!(settled(&p), State::Finished);
        }
    }
    #[test]
    fn a4_play_stops_a_partial_transfer() {
        let p = Pair::new(false);
        let list = List::input(&p.dir, &|| false).unwrap();
        let source = Source::new(p.dir.clone(), list.clone()).unwrap();
        let key = Key { input: source.hash, nonce: [1; 16] };
        let o = Arc::new(Outgoing::default());
        *o.published.locked() = Some((p.right.id(), key, source));
        p.a.service().outgoing.locked().insert(p.dir.clone(), o);
        let bg = p.b.service();
        let pull = Pull { service: &bg, device: p.left.id(), key, part: Part::Input, role: Role::Helper(key), stop: &|| false };
        let mut start = None;
        pull.fetch(&p.remote.root.join("partial"), &list, |n| {
            if start.is_none() && n >= CHUNK as u64 {
                p.remote.capacity.locked().playing = true;
                start = Some(Instant::now());
                let q = p.remote.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(700));
                    q.capacity.locked().playing = false;
                });
            } else if let Some(t) = start {
                assert!(t.elapsed() >= Duration::from_millis(650));
            }
        })
        .unwrap();
    }
    #[test]
    fn b1_silence_keeps_training_until_grace_expires() {
        let p = active();
        p.a.stop();
        p.left.block_on(|link| async { link.disconnect(p.right.id()) });
        thread::sleep(Duration::from_millis(950));
        assert_eq!(p.remote.cancels.load(Ordering::Acquire), 0);
        connect(&p.left, p.right.id());
        connect(&p.right, p.left.id());
        attach(&p.a, &p.left, p.right.id(), &p.local, "v1");
        p.remote.hold.store(false, Ordering::Release);
        assert_eq!(settled(&p), State::Finished);
        assert_eq!(p.remote.attempts.load(Ordering::Acquire), 1);
    }
    #[test]
    fn b1_silence_parks_the_checkpoint_and_releases_sleep() {
        let p = active();
        let s = p.b.service();
        let i = s.incoming.locked().clone().unwrap();
        p.a.stop();
        thread::sleep(Duration::from_millis(450));
        assert!(p.remote.awake.load(Ordering::Acquire));
        *i.last.locked() = Instant::now() - Duration::from_secs(595);
        thread::sleep(Duration::from_millis(500));
        assert!(p.remote.awake.load(Ordering::Acquire));
        *i.last.locked() = Instant::now() - Duration::from_secs(601);
        wait_for(|| s.incoming.locked().is_none());
        assert_eq!(p.remote.parked.load(Ordering::Acquire), 1);
        assert!(!p.remote.awake.load(Ordering::Acquire));
        assert!(i.dir.join("frames.bin").exists());
    }
    #[test]
    fn b2_poll_continues_through_slow_install() {
        let p = Pair::new(false);
        p.local.slow_publish.store(true, Ordering::Release);
        p.start(true);
        // From the installation's start until this test lets it end, the other computer goes on hearing from this one.
        wait_for(|| p.local.publishing.load(Ordering::Acquire));
        let i = p.b.service().incoming.locked().clone().unwrap();
        for _ in 0..3 {
            let heard = *i.last.locked();
            wait_for(|| *i.last.locked() > heard);
        }
        p.local.slow_publish.store(false, Ordering::Release);
    }
    #[test]
    fn b3_held_here_is_not_an_immediate_choice() {
        let p = Pair::new(false);
        *p.local.capacity.locked() = Capacity { playing: true, measured_ms: Some(1), ..Default::default() };
        let s = p.a.service();
        p.a.command(Command::Estimate(p.dir.clone()));
        wait_for(|| p.a.snapshot().unwrap().offer(&p.dir).is_some());
        let offer = p.a.snapshot().unwrap().offer(&p.dir).unwrap().clone();
        assert_eq!(offer.fastest, Some(peer(p.right.id())));
        assert_eq!(offer.here_after, Some(Reason::Playing));
        assert_eq!(offer.transfer_after, None);
        assert_eq!(offer.choices[0].transfer_seconds, 14);
        assert!(s.speeds.locked().is_empty());
        s.speeds.locked().insert(peer(p.right.id()), 100 << 20);
        assert_eq!(s.estimate(&p.dir, &List::sizes(&p.dir).unwrap()).choices[0].transfer_seconds, 14);
        s.speeds.locked().clear();
        p.a.command(Command::Make { dir: p.dir.clone(), target: Target::Automatic, wait: false });
        p.until(|j| j.state == State::Finished);
        assert!(p.local.capacity.locked().playing);
    }
    /// Beside a game nobody asks the other computers anything, until a capture does: one that was busy when the game started, and is free
    /// since, is offered for it.
    #[test]
    fn a_computer_free_since_the_game_started_is_offered() {
        let p = Pair::new(false);
        p.a.service().times.locked().look = Duration::from_secs(1);
        p.remote.capacity.locked().playing = true;
        p.a.command(Command::Estimate(p.dir.clone()));
        let refusal = || p.a.snapshot().unwrap().computers.first().map(|c| c.refusal);
        wait_for(|| refusal() == Some(Some(Reason::Playing)));
        p.local.capacity.locked().playing = true;
        p.a.command(Command::Dismiss(p.dir.clone()));
        thread::sleep(Duration::from_millis(500));
        p.remote.capacity.locked().playing = false;
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(refusal(), Some(Some(Reason::Playing)), "not asked");
        p.a.command(Command::Estimate(p.dir.clone()));
        wait_for(|| refusal() == Some(None));
    }
    /// The bytes are counted on the schedule's own clock: what goes there, the first picture and the result share the one cap,
    /// however slow the machine that runs this is.
    #[test]
    fn pressed_during_play_shares_a_cap_with_both_returns() {
        let p = Pair::new(false);
        p.local.capacity.locked().playing = true;
        let began = counted(&p);
        p.start(false);
        let job = p.until(|j| matches!(j.state, State::Finished | State::Paused | State::Local(_) | State::Failed(_)));
        assert_eq!(job.state, State::Finished);
        assert_eq!(*p.local.published.locked(), [true, false]);
        let (a, b) = (*p.a.service().traffic.locked(), *p.b.service().traffic.locked());
        assert_eq!((b.1, a.1), (job.sent, job.received));
        assert!(b.1 > 4 << 20 && a.1 > 3_000_000, "both ways count");
        capped(&p, began, a.1 + b.1);
    }
    /// Starts the upload schedule's clock of the computer that asks: it stands still but for what the schedule waits.
    fn counted(p: &Pair) -> Instant {
        // Past whatever the schedule holds already.
        let began = Instant::now() + Duration::from_secs(3600);
        *p.a.service().clock.locked() = Some(began);
        began
    }
    fn capped(p: &Pair, began: Instant, bytes: u64) {
        let seconds = p.a.service().clock.locked().unwrap().duration_since(began).as_secs_f64();
        let mib = bytes as f64 / (1 << 20) as f64;
        eprintln!("{mib:.3} MiB in {seconds:.3} counted seconds, {:.2} MiB/s", mib / seconds);
        assert!(mib / seconds <= 10.001, "over the cap");
        assert!(mib / seconds > 9., "and it does not wait for nothing");
    }
    #[test]
    fn pressed_during_play_simultaneous_upload_and_first_share_one_budget() {
        let p = active();
        let a = p.a.service();
        let b = p.b.service();
        let i = b.incoming.locked().clone().unwrap();
        let first = i.first.locked().clone().unwrap();
        let input = a.outgoing.locked()[&p.dir].published.locked().as_ref().unwrap().2.clone();
        let read = |s: &Service, d: DeviceId, src: &Source| {
            let (index, f) = src.list.files.iter().enumerate().max_by_key(|(_, f)| f.size).unwrap();
            let len = f.size.min(CHUNK as u64) as u32;
            let mut total = 0;
            for _ in 0..80 {
                let range = Range { file: index as u32, offset: 0, len };
                let data = s.bytes(d, Ask::Bytes(i.key, src.list.part, f.hash, range)).unwrap();
                assert_eq!(data.len(), SMALL.min(len as usize));
                total += data.len();
            }
            total
        };
        p.local.capacity.locked().playing = true;
        let began = counted(&p);
        let n = thread::scope(|scope| {
            let up = scope.spawn(|| read(&b, p.left.id(), &input));
            let down = read(&a, p.right.id(), &first);
            down + up.join().unwrap()
        });
        capped(&p, began, n as u64);
    }
    /// Chosen to spare the game: however the other computer drops it, it comes home exactly once and says why, for the host to
    /// hold until the game is over.
    #[test]
    fn during_play_every_end_there_comes_home_once() {
        let play = |p: &Pair| p.local.capacity.locked().playing = true;
        let home = |p: &Pair, why: Reason| {
            p.until(|j| j.state == State::Local(Some(why)));
            assert_eq!(p.local.here.load(Ordering::Acquire), 1, "{why:?}");
            assert!(p.local.published.locked().iter().all(|first| *first), "{why:?}: no result");
        };
        let p = Pair::new(false);
        play(&p);
        p.remote.capacity.locked().off = true;
        p.start(false);
        home(&p, Reason::Off);
        let under_way = || {
            let p = Pair::new(false);
            play(&p);
            p.remote.hold.store(true, Ordering::Release);
            p.start(false);
            p.until(|j| j.first);
            p
        };
        let p = under_way();
        p.remote.fail.store(true, Ordering::Release);
        home(&p, Reason::Worker);
        let p = under_way();
        let dir = p.b.service().incoming.locked().as_ref().unwrap().dir.clone();
        p.b.command(Command::Stop(dir));
        home(&p, Reason::Stopped);
        let p = under_way();
        p.b.stop();
        home(&p, Reason::Offline);
    }
    /// Two captures at once: each keeps its own comparison and its own refusal, and a later one of the other changes neither.
    #[test]
    fn offers_and_refusals_stay_with_their_capture() {
        let p = Pair::new(false);
        let (good, gone) = (p.dir.clone(), p.dir.with_file_name("gone"));
        let other = p.dir.with_file_name("other");
        fixture(&other, 1 << 20);
        for dir in [&good, &other, &gone] {
            p.a.command(Command::Estimate(dir.clone()));
        }
        let now = || p.a.snapshot().unwrap();
        wait_for(|| now().offer(&good).is_some() && now().offer(&other).is_some() && now().refusal(&gone).is_some());
        assert!(now().offer(&good).unwrap().bytes > now().offer(&other).unwrap().bytes);
        assert_eq!(now().refusal(&gone), Some(&Refusal { dir: gone.clone(), reason: Reason::Changed, make: false }));
        // A refused Make stays explained on its own capture while the other one is compared again and made.
        p.a.command(Command::Make { dir: gone.clone(), target: Target::Device(peer(p.right.id())), wait: false });
        wait_for(|| now().refusal(&gone).is_some_and(|r| r.make));
        p.a.command(Command::Estimate(gone.clone()));
        p.a.command(Command::Estimate(good.clone()));
        p.start(false);
        p.until(|j| j.state == State::Finished);
        assert_eq!(now().refusals, [Refusal { dir: gone.clone(), reason: Reason::Changed, make: true }]);
        assert!(now().offer(&gone).is_none() && now().offer(&other).is_some() && now().error.is_none());
        assert!(now().jobs.iter().all(|j| j.dir == good));
        p.a.command(Command::Dismiss(gone.clone()));
        wait_for(|| now().refusals.is_empty());
    }
    #[test]
    fn pressed_during_play_waits_for_recording_and_helper() {
        let p = Pair::new(false);
        *p.local.capacity.locked() = Capacity { playing: true, capturing: true, ..Default::default() };
        p.remote.capacity.locked().playing = true;
        p.start(true);
        p.until(|j| j.state == State::Paused);
        assert!(p.a.service().outgoing.locked()[&p.dir].published.locked().is_none());
        p.local.capacity.locked().capturing = false;
        p.until(|j| j.state == State::Waiting(Reason::Playing));
        assert_eq!(p.b.service().traffic.locked().1, 0);
        assert!(p.remote.start_time().is_none());
        p.remote.capacity.locked().playing = false;
        p.until(|j| j.state == State::Finished);
    }
    #[test]
    fn unpressed_during_play_waits_even_when_helping_is_allowed() {
        let p = Pair::new(false);
        *p.local.capacity.locked() = Capacity { playing: true, allowed_playing: true, ..Default::default() };
        p.a.command(Command::MakeBackground { dir: p.dir.clone(), target: Target::Device(peer(p.right.id())), wait: false });
        p.until(|j| j.state == State::Paused);
        thread::sleep(Duration::from_millis(450));
        assert_eq!(p.b.service().traffic.locked().1, 0);
        assert!(p.a.service().outgoing.locked()[&p.dir].published.locked().is_none());
        p.local.capacity.locked().playing = false;
        p.until(|j| j.state == State::Finished);
    }
    #[test]
    fn pressed_during_play_does_not_authorize_another_job() {
        let p = active();
        let a = p.a.service();
        let b = p.b.service();
        let i = b.incoming.locked().clone().unwrap();
        let input = a.outgoing.locked()[&p.dir].published.locked().as_ref().unwrap().2.clone();
        let other = Key { nonce: [7; 16], input: input.hash };
        let o = Arc::new(Outgoing::default());
        *o.published.locked() = Some((p.right.id(), other, input.clone()));
        a.outgoing.locked().insert(p.dir.with_file_name("background"), o);
        *p.local.capacity.locked() = Capacity { playing: true, allowed_playing: true, ..Default::default() };
        let ready = |k| matches!(b.call(p.left.id(), Ask::ReadyFor(k)), Ok(Answer::Ready(true)));
        let get = |k| b.bytes(p.left.id(), Ask::Bytes(k, Part::Input, input.list.files[0].hash, Range { file: 0, offset: 0, len: 10 })).unwrap();
        assert!(ready(i.key) && !ready(other));
        assert_eq!(get(i.key).len(), 10);
        assert!(get(other).is_empty());
        p.local.capacity.locked().capturing = true;
        assert!(!ready(i.key) && get(i.key).is_empty());
        p.local.capacity.locked().capturing = false;
        p.local.capacity.locked().playing = false;
        assert!(ready(other));
        assert_eq!(get(other).len(), 10);
    }
    #[test]
    fn unpressed_during_play_after_a_restart() {
        let p = active();
        p.a.stop();
        thread::sleep(Duration::from_millis(550));
        *p.local.capacity.locked() = Capacity { playing: true, allowed_playing: true, ..Default::default() };
        attach(&p.a, &p.left, p.right.id(), &p.local, "v1");
        p.until(|j| j.state == State::Paused);
        assert!(p.a.service().outgoing.locked()[&p.dir].published.locked().is_none());
        p.local.capacity.locked().playing = false;
        p.remote.hold.store(false, Ordering::Release);
        p.until(|j| j.state == State::Finished);
        assert_eq!(p.remote.attempts.load(Ordering::Acquire), 1);
    }
    #[test]
    fn b4_retired_default_goes_home() {
        let p = Pair::new(false);
        p.remote.hold.store(true, Ordering::Release);
        p.start(false);
        p.until(|j| j.first);
        p.local.current.store(false, Ordering::Release);
        p.a.stop();
        // (Its thread has a low priority: a busy PC lets it wait.)
        wait_for(|| p.local.here.load(Ordering::Acquire) > 0);
        thread::sleep(Duration::from_millis(100));
        assert_eq!(p.local.here.load(Ordering::Acquire), 1);
    }
    #[test]
    fn b4_startup_grace_finds_late_peer() {
        let p = Pair::new(false);
        p.remote.hold.store(true, Ordering::Release);
        p.start(false);
        p.until(|j| j.first);
        p.a.stop();
        thread::sleep(Duration::from_millis(550));
        p.a.turn(&p.left, vec![], Some(Instant::now() + Duration::from_secs(60)), || p.local.host("v1"));
        p.a.service().times.locked().retry = Duration::from_millis(500);
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(p.local.here.load(Ordering::Acquire), 0);
        p.remote.hold.store(false, Ordering::Release);
        attach(&p.a, &p.left, p.right.id(), &p.local, "v1");
        assert_eq!(settled(&p), State::Finished);
    }
    #[test]
    fn b5_sweep_bounds_kept_inputs() {
        let p = Pair::new(false);
        let dir = p.remote.root.join(format!("in-{}", "b".repeat(64)));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("checkpoint"), [1; 2048]).unwrap();
        p.remote.free.store(1024, Ordering::Release);
        p.b.service().recover();
        assert!(!dir.exists());
    }
    #[test]
    fn b6_exclude_paced_reports_and_use_transferred_bytes() {
        assert_eq!(measurement(&rec::Report { iterations: 3000, seconds: 1., pacing: Some(Default::default()), ..Default::default() }), None);
        let p = active();
        assert!(p.a.service().speeds.locked().contains_key(&peer(p.right.id())));
    }
    #[test]
    fn b6_expired_sample_is_replaced_and_probe_is_capped() {
        let p = Pair::new(false);
        let s = p.a.service();
        let name = peer(p.right.id());
        s.measured.locked().insert(name.clone(), Instant::now() - Duration::from_secs(601));
        s.speeds.locked().insert(name.clone(), 1);
        let offer = s.estimate(&p.dir, &List::input(&p.dir, &|| false).unwrap());
        assert_eq!(offer.fastest, Some(name.clone()));
        let speed = s.speeds.locked()[&name];
        assert!((2..=40 << 20).contains(&speed));
    }
    #[test]
    fn b7_idle_link_has_no_three_second_poll() {
        let p = Pair::new(false);
        // A new service, whose first look already follows this: a link in use is looked at every half second.
        p.a.stop();
        attach(&p.a, &p.left, p.right.id(), &p.local, "v1");
        p.a.service().times.locked().look = Duration::from_millis(500);
        thread::sleep(Duration::from_millis(500));
        let bytes = p.a.service().traffic.locked().0;
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(p.a.service().traffic.locked().0, bytes);
    }
    #[test]
    fn c2_failures_stay_until_dismissed() {
        let p = Pair::new(false);
        p.remote.fail.store(true, Ordering::Release);
        p.start(true);
        // Observe the failure before adding the second job. A busy host
        // can take longer than a second to finish both worker attempts.
        p.until(|j| j.state == State::Failed(Reason::Worker));
        let dir = p.local.root.join("next");
        fixture(&dir, 128);
        p.a.command(Command::Make { dir, target: Target::Here, wait: false });
        p.until(|j| matches!(j.state, State::Local(_)));
        assert!(p.a.snapshot().unwrap().jobs.iter().any(|j| j.dir == p.dir && j.state == State::Failed(Reason::Worker)));
        p.a.command(Command::Dismiss(p.dir.clone()));
        wait_for(|| p.a.snapshot().unwrap().jobs.iter().all(|j| j.dir != p.dir));
    }
    #[test]
    fn c3_battery_pause_keeps_work() {
        let p = active();
        p.remote.capacity.locked().battery = true;
        p.until(|j| j.state == State::Paused);
        assert_eq!(p.remote.cancels.load(Ordering::Acquire), 0);
        assert_eq!(p.a.snapshot().unwrap().jobs[0].state, State::Paused);
        p.remote.capacity.locked().battery = false;
        p.remote.hold.store(false, Ordering::Release);
        assert_eq!(settled(&p), State::Finished);
        assert_eq!(p.remote.attempts.load(Ordering::Acquire), 1);
    }
    #[test]
    fn c4_unreadable_is_quarantined_once() {
        let p = Pair::new(false);
        fs::create_dir_all(&p.local.root).unwrap();
        let file = p.local.root.join("bad.request");
        fs::write(&file, b"broken").unwrap();
        p.a.service().recover();
        assert_eq!(p.a.snapshot().unwrap().error, Some(Reason::DiskHere));
        assert!(!file.exists());
        p.a.service().view.locked().error = None;
        p.a.service().recover();
        assert_eq!(p.a.snapshot().unwrap().error, None);
    }
}

/// The third review (2026-12-24): lines that work badly, and what is left behind.
mod lines {
    use super::*;
    fn ended(p: &Pair, within: u64) -> (State, Duration) {
        let start = Instant::now();
        loop {
            let s = p.a.snapshot().unwrap();
            if let Some(j) = s.jobs.iter().find(|j| matches!(j.state, State::Finished | State::Stopped | State::Failed(_) | State::Local(_))) {
                return (j.state, start.elapsed());
            }
            assert!(start.elapsed() < Duration::from_secs(within), "still at it after {within} s: {s:?}");
            thread::sleep(Duration::from_millis(25));
        }
    }
    #[test]
    fn a1_a_slow_line_is_slow_and_nothing_worse() {
        let p = Pair::new(false);
        // One frame that the line brings in longer than an answer may take, though not a piece of it.
        fixture(&p.dir, 400 << 10);
        fs::write(p.dir.join("keyframes/000001.qoi"), [1; 2048]).unwrap();
        p.b.service().times.locked().answer = Duration::from_millis(2500);
        *p.a.service().wire.locked() = Some(120_000);
        p.start(false);
        assert_eq!(ended(&p, 90).0, State::Finished);
        assert_eq!(p.local.here.load(Ordering::Relaxed), 0);
        assert!(p.b.service().speeds.locked()[&peer(p.left.id())] < 200_000, "and it is known to be slow");
    }
    #[test]
    fn a1_a_line_that_brings_nothing_ends_here() {
        let p = Pair::new(false);
        for s in [p.a.service(), p.b.service()] {
            *s.times.locked() = Times { answer: Duration::from_secs(1), retry: Duration::from_millis(500), ..Default::default() };
        }
        *p.a.service().wire.locked() = Some(0);
        p.start(false);
        assert_eq!(ended(&p, 60).0, State::Local(Some(Reason::Offline)));
        assert_eq!((p.b.service().traffic.locked().1, p.local.here.load(Ordering::Relaxed)), (0, 1));
    }
    /// The other computer answers all along, and each time it starts anew and fails. With `wait` it goes on, as asked.
    #[test]
    fn a1_answers_alone_are_no_progress() {
        for wait in [false, true] {
            let p = Pair::new(false);
            p.remote.hold.store(true, Ordering::Release);
            p.a.service().times.locked().retry = Duration::from_millis(500);
            let halt = Arc::new(AtomicBool::new(false));
            let (b, on) = (p.b.clone(), halt.clone());
            let cutter = thread::spawn(move || {
                while !on.load(Ordering::Acquire) {
                    if let Some(i) = b.service().incoming.locked().as_ref() {
                        i.update.locked().error = Some(Reason::Offline);
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            });
            p.start(wait);
            if wait {
                p.until(|j| j.state == State::Waiting(Reason::Offline));
                // Three times what a job that does not wait is given.
                thread::sleep(Duration::from_millis(1500));
                assert_eq!(p.local.here.load(Ordering::Relaxed), 0);
                assert!(!matches!(p.a.snapshot().unwrap().jobs[0].state, State::Failed(_) | State::Local(_)));
            } else {
                assert_eq!(ended(&p, 20).0, State::Local(Some(Reason::Offline)));
            }
            halt.store(true, Ordering::Release);
            cutter.join().unwrap();
        }
    }
    /// A frame gone after it was listed is this computer's business: the line is fine, and trying again cannot help.
    #[test]
    fn a1_a_frame_gone_here_ends_at_once() {
        for wait in [false, true] {
            let p = Pair::new(false);
            *p.a.service().wire.locked() = Some(1 << 20);
            p.start(wait);
            p.until(|j| j.sent > 0);
            fs::remove_file(p.dir.join("keyframes/000001.qoi")).unwrap();
            let (state, took) = ended(&p, 25);
            assert_eq!(state, State::Failed(Reason::Changed));
            assert!(took < Duration::from_secs(12), "{took:?}");
        }
    }
    /// The same on the way back: that computer's own disk, said of it, and this one makes the view.
    #[test]
    fn a1_a_result_gone_there_ends_with_its_reason() {
        let p = Pair::new(false);
        p.remote.hold.store(true, Ordering::Release);
        p.start(false);
        p.until(|j| j.first);
        *p.b.service().wire.locked() = Some(1 << 20);
        let i = p.b.service().incoming.locked().clone().unwrap();
        p.remote.hold.store(false, Ordering::Release);
        wait_for(|| i.result.locked().is_some());
        fs::remove_file(rec::dir(&i.dir).join(rec::PLY_FILE)).unwrap();
        assert_eq!(ended(&p, 20).0, State::Local(Some(Reason::Disk)));
        assert_eq!(p.local.here.load(Ordering::Relaxed), 1);
    }
    /// While this computer records, one "may I go on?" without an answer is a lost line, twice over if need be, and no Stop: neither for the
    /// helper that fetches the capture nor for this computer when it fetches the view.
    #[test]
    fn b1_a_cut_while_it_waits_is_no_stop() {
        let p = Pair::new(false);
        *p.a.service().wire.locked() = Some(2 << 20);
        p.a.service().times.locked().retry = Duration::from_millis(500);
        p.start(false);
        p.until(|j| j.sent > 0);
        p.local.capacity.locked().capturing = true;
        for _ in 0..2 {
            p.a.service().cut.store(true, Ordering::Release);
            // Asked once the hold is over there, or at once by a transfer that starts anew.
            wait_for(|| !p.a.service().cut.load(Ordering::Acquire));
            // Longer than a job that got no further would go on.
            thread::sleep(Duration::from_millis(800));
        }
        p.local.capacity.locked().capturing = false;
        assert_eq!(ended(&p, 60).0, State::Finished);
        assert_eq!(p.local.here.load(Ordering::Relaxed), 0);

        let p = Pair::new(false);
        p.remote.hold.store(true, Ordering::Release);
        p.start(false);
        p.until(|j| j.first);
        *p.b.service().wire.locked() = Some(2 << 20);
        p.remote.hold.store(false, Ordering::Release);
        p.until(|j| j.state == State::Returning);
        p.b.service().cut.store(true, Ordering::Release);
        assert_eq!(ended(&p, 60).0, State::Finished);
        assert!(!p.b.service().cut.load(Ordering::Acquire), "it was cut");
        assert_eq!(p.local.here.load(Ordering::Relaxed), 0);
    }
    /// With no second computer nothing runs, but for what a restart cut off: a request that goes home, and what is left of a capture sent here.
    #[test]
    fn what_a_restart_cut_off_is_seen_without_starting() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("3d");
        assert!(!Exchange::unfinished(&data));
        fs::create_dir(&data).unwrap();
        fs::write(data.join("speed"), "900").unwrap();
        fs::write(data.join("ab.ended"), "").unwrap();
        assert!(!Exchange::unfinished(&data));
        for left in ["ab.request", "in-ab", ".discard-ab"] {
            fs::create_dir(data.join(left)).unwrap();
            assert!(Exchange::unfinished(&data), "{left}");
            fs::remove_dir(data.join(left)).unwrap();
        }
    }
    /// A computer that does not answer keeps nobody waiting: a press has its row at once.
    #[test]
    fn c2_a_silent_computer_does_not_hold_a_press() {
        let p = Pair::new(false);
        // It would take a minute to answer, and is waited for as long.
        p.b.service().slow.store(60_000, Ordering::Release);
        p.a.service().times.locked().answer = Duration::from_secs(60);
        p.a.command(Command::Estimate(p.dir.clone()));
        thread::sleep(Duration::from_millis(400));
        let pressed = Instant::now();
        p.start(false);
        wait_for(|| !p.a.snapshot().unwrap().jobs.is_empty());
        assert!(pressed.elapsed() < Duration::from_secs(10), "{:?}", pressed.elapsed());
        p.b.service().slow.store(0, Ordering::Release);
        assert_eq!(ended(&p, 60).0, State::Finished);
    }
    /// The computer that helps plays: what it sends and what it takes keep to the same limits as on the computer that asks.
    #[test]
    fn b1_the_helper_s_own_game_is_spared_too() {
        let p = Pair::new(false);
        *p.remote.capacity.locked() = Capacity { playing: true, allowed_playing: true, ..Default::default() };
        let s = p.b.service();
        let began = Instant::now() + Duration::from_secs(3600);
        *s.clock.locked() = Some(began);
        p.start(false);
        assert_eq!(ended(&p, 120).0, State::Finished);
        let (a, b) = (*p.a.service().traffic.locked(), *s.traffic.locked());
        let seconds = s.clock.locked().unwrap().duration_since(began).as_secs_f64();
        let mib = (a.1 + b.1) as f64 / (1 << 20) as f64;
        eprintln!("{mib:.3} MiB in {seconds:.3} counted seconds");
        assert!(b.1 > 4 << 20 && a.1 > 3_000_000, "both ways count");
        assert!(mib / seconds <= 10.001 && mib / seconds > 9., "{:.2} MiB/s", mib / seconds);
    }
    #[test]
    fn b1_reads_on_a_playing_helper_are_small() {
        let p = Pair::new(false);
        *p.remote.capacity.locked() = Capacity { playing: true, allowed_playing: true, ..Default::default() };
        let (a, b) = (p.a.service(), p.b.service());
        let list = List::input(&p.dir, &|| false).unwrap();
        let source = Source::new(p.dir.clone(), list.clone()).unwrap();
        let key = Key { input: source.hash, nonce: [1; 16] };
        let o = Arc::new(Outgoing::default());
        *o.published.locked() = Some((p.right.id(), key, source));
        a.outgoing.locked().insert(p.dir.clone(), o);
        let pull = Pull { service: &b, device: p.left.id(), key, part: Part::Input, role: Role::Helper(key), stop: &|| false };
        let mut last = 0;
        pull.fetch(&p.remote.root.join("partial"), &list, |n| {
            assert!(n - last <= SMALL as u64, "{} bytes at once", n - last);
            last = n;
        })
        .unwrap();
        assert_eq!(last, list.bytes());
    }
    #[test]
    fn b1_a_playing_helper_looks_for_a_copy_gently() {
        let p = Pair::new(false);
        *p.remote.copy.locked() = Some(p.dir.clone());
        p.remote.search.store(64, Ordering::Relaxed);
        let look = || {
            let now = Instant::now();
            assert!(matches!(p.a.service().call(p.right.id(), Ask::Has([7; 32])), Ok(Answer::Has(true))));
            now.elapsed()
        };
        let free = look();
        assert!(free < Duration::from_millis(500), "{free:?} without a game");
        *p.remote.capacity.locked() = Capacity { playing: true, allowed_playing: true, ..Default::default() };
        // 64 MiB at 64 MiB/s.
        let playing = look();
        assert!(playing >= Duration::from_millis(900), "{playing:?} during a game");
    }
    #[test]
    fn b3_what_a_removal_left_is_removed() {
        let p = Pair::new(false);
        let left = p.remote.root.join(format!(".discard-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(left.join("keyframes")).unwrap();
        fs::write(left.join("keyframes/000000.qoi"), [1; 2048]).unwrap();
        #[cfg(unix)]
        {
            // A link is not one of ours: neither it nor what it points at is touched.
            std::os::unix::fs::symlink(&p.dir, p.remote.root.join(".discard-link")).unwrap();
        }
        p.remote.capacity.locked().capturing = true;
        p.b.service().sweep();
        assert!(left.exists(), "nothing on the disk beside a recording");
        p.remote.capacity.locked().capturing = false;
        p.b.service().sweep();
        assert!(!left.exists());
        assert!(p.dir.join("manifest.json").exists());
        #[cfg(unix)]
        assert!(fsx::is_link(&p.remote.root.join(".discard-link")));
    }
    fn sparse(dir: &Path, bytes: u64, age: u64) {
        fs::create_dir_all(dir).unwrap();
        fs::File::create(dir.join("part")).unwrap().set_len(bytes).unwrap();
        jobs::dated(dir, std::time::SystemTime::now() - Duration::from_secs(age)).unwrap();
    }
    #[test]
    fn c3_the_newest_part_way_one_stays_while_the_disk_allows() {
        let p = Pair::new(false);
        let at = |c: &str| p.remote.root.join(format!("in-{}", c.repeat(64)));
        let (old, new) = (at("a"), at("b"));
        let fill = || {
            sparse(&old, 700 << 20, 600);
            sparse(&new, 700 << 20, 60);
        };
        fill();
        // A tenth of it is less than either.
        p.remote.free.store(5 << 30, Ordering::Release);
        p.b.service().sweep();
        assert!(!old.exists() && new.exists());
        p.remote.free.store(3 << 30, Ordering::Release);
        p.b.service().sweep();
        assert!(!new.exists(), "the disk no longer allows it");
        p.remote.free.store(5 << 30, Ordering::Release);
        sparse(&new, 700 << 20, 90000);
        p.b.service().sweep();
        assert!(!new.exists(), "nor does a day");
    }
    /// The one kept for its sender never costs another computer its turn.
    #[test]
    fn c3_the_kept_one_makes_room() {
        let p = Pair::new(false);
        let kept = p.remote.root.join(format!("in-{}", "b".repeat(64)));
        sparse(&kept, 700 << 20, 60);
        *p.remote.full.locked() = Some(kept.clone());
        p.start(false);
        assert_eq!(ended(&p, 30).0, State::Finished);
        assert!(!kept.exists());
    }
    #[test]
    fn c4_receipts_end() {
        let p = Pair::new(false);
        let root = &p.remote.root;
        let of = |name: &str, days: u64| {
            let path = root.join(name);
            fs::write(&path, b"x").unwrap();
            fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 86400)).unwrap();
            path
        };
        let gone = [of("old.ended", 31), of("old.bad-1", 31)];
        let kept = [of("new.ended", 29), of("new.bad-1", 29), of("old.request", 31), of("speed", 31)];
        p.b.service().sweep();
        assert!(gone.iter().all(|f| !f.exists()) && kept.iter().all(|f| f.exists()));
    }
    #[test]
    fn c2_an_open_page_reads_the_capture_once() {
        let p = Pair::new(false);
        let s = p.a.service();
        let reads = || s.compared.load(Ordering::Relaxed);
        let again = || {
            s.view.locked().offers.clear();
            p.a.command(Command::Estimate(p.dir.clone()));
            wait_for(|| p.a.snapshot().unwrap().offer(&p.dir).is_some());
        };
        again();
        again();
        assert_eq!(reads(), 1, "nothing changed");
        let first = p.a.snapshot().unwrap().offer(&p.dir).unwrap().bytes;
        fs::write(p.dir.join("keyframes/000001.qoi"), vec![5; 3 << 20]).unwrap();
        again();
        assert_eq!(reads(), 2, "a frame changed");
        assert!(p.a.snapshot().unwrap().offer(&p.dir).unwrap().bytes > first);
        // Several at once, on a capture that is not known: one reads.
        let other = p.dir.with_file_name("other");
        fixture(&other, 24 << 20);
        for _ in 0..6 {
            p.a.command(Command::Estimate(other.clone()));
        }
        wait_for(|| p.a.snapshot().unwrap().offer(&other).is_some());
        thread::sleep(Duration::from_millis(400));
        assert_eq!(reads(), 3);
    }
    /// What goes wrong on this computer is said of this computer, and what goes wrong there of that one.
    #[test]
    fn c1_a_full_or_failing_disk_is_said_of_its_own_computer() {
        let p = Pair::new(false);
        p.local.free.store(1, Ordering::Release);
        p.start(false);
        assert_eq!(ended(&p, 30).0, State::Local(Some(Reason::NoSpaceHere)));
        let q = Pair::new(false);
        q.remote.free.store(1, Ordering::Release);
        q.start(false);
        assert_eq!(ended(&q, 30).0, State::Local(Some(Reason::NoSpace)));
    }
    #[test]
    fn c1_a_capture_that_cannot_go_is_said_so() {
        let p = Pair::new(false);
        fs::write(p.dir.join("frames.bin"), b"").unwrap();
        p.a.command(Command::Estimate(p.dir.clone()));
        wait_for(|| p.a.snapshot().unwrap().refusal(&p.dir).is_some_and(|r| r.reason == Reason::Unusable));
        p.start(false);
        assert_eq!(ended(&p, 20).0, State::Local(Some(Reason::Unusable)));
    }
    /// A computer that a job lost, or whose direct path is gone, is offered no longer; reachable again, it is at once.
    #[test]
    fn a_computer_out_of_reach_is_not_offered() {
        let p = Pair::new(false);
        let offered = || p.a.snapshot().unwrap().computers.iter().any(|c| c.refusal.is_none());
        wait_for(offered);
        p.remote.hold.store(true, Ordering::Release);
        p.start(false);
        p.until(|j| j.first);
        p.b.stop();
        assert_eq!(ended(&p, 30).0, State::Local(Some(Reason::Offline)));
        assert!(!offered(), "it was lost a moment ago");
        // Nor after the looks an open page has at it.
        p.a.service().times.locked().look = Duration::from_millis(200);
        p.a.command(Command::Estimate(p.dir.clone()));
        thread::sleep(Duration::from_secs(1));
        assert!(!offered());
        p.a.command(Command::Dismiss(p.dir.clone()));
        attach(&p.b, &p.right, p.left.id(), &p.remote, "v1");
        p.right.block_on(|link| async { link.disconnect(p.left.id()) });
        wait_for(|| p.a.snapshot().unwrap().computers.is_empty() || offered());
        connect(&p.left, p.right.id());
        connect(&p.right, p.left.id());
        wait_for(offered);
    }
}

#[test]
fn b9_reuse_only_unchanged_frame_hashes() {
    use orbiters_pictures::{
        db::Db,
        place::{Copies, Place},
        Entry, Kind,
    };
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("capture");
    fixture(&dir, 128);
    let path = dir.join("frames.bin");
    let id = fsx::hash_file(&path).unwrap();
    let store = Copies::new(Arc::new(Db::in_memory(&[1; 32])));
    let entry = Entry {
        id,
        kind: Kind::Capture,
        name: "capture".into(),
        taken: 0,
        world_id: String::new(),
        world_name: String::new(),
        instance: None,
        people: vec![],
        bytes: 512,
        dims: None,
        thumb: None,
        duration_s: 0,
    };
    store.add(&entry, dir.clone(), Place::Kept).unwrap();
    let mut index = FrameIndex::default();
    let reads = std::cell::Cell::new(0);
    let count = || {
        reads.set(reads.get() + 1);
        false
    };
    assert_eq!(index.find(&store, &id, &count), Some(dir.clone()));
    let initial = reads.replace(0);
    assert_eq!(index.find(&store, &id, &count), Some(dir.clone()));
    assert!(reads.get() < initial, "the same hash was read twice");
    let m = path.metadata().unwrap();
    fs::rename(&path, dir.join("old")).unwrap();
    fs::write(&path, vec![2; m.len() as usize]).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(m.modified().unwrap()).unwrap();
    assert_eq!(index.find(&store, &id, &count), None);
}
