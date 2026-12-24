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
    fn until(&self, what: impl Fn(&Job) -> bool) -> Job {
        let start = Instant::now();
        loop {
            let s = self.a.snapshot().unwrap();
            if let Some(job) = s.jobs.iter().find(|j| what(j)) {
                return job.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(18), "source {s:?}, worker {:?}", self.b.snapshot());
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
        assert!(start.elapsed() < Duration::from_secs(15));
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
    for range in [Range { file: u32::MAX, offset: 0 }, Range { file: 0, offset: u64::MAX }] {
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
    let pull = Pull { service: &s, device: p.left.id(), key, part: Part::Input, stop: &stop };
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
    b.prepare(&dst).unwrap();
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
    let list = List::output(&root, Part::Result, &|| false).unwrap();
    let source = Source::new(root, list).unwrap();
    let hash = source.hash;
    *i.result.locked() = Some(source);
    i.update.locked().result = Some(hash);
    let job = p.until(|j| matches!(j.state, State::Finished | State::Local(_) | State::Failed(_)));
    assert_eq!(job.state, State::Local(Some(Reason::Invalid)));
    assert!(!rec::dir(&p.dir).exists());
}
