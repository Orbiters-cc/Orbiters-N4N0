//! The sharp pictures between two computers on this one, of made-up projects.
use super::pictures::*;
use super::tests::{connect, fixture, host, start_with};
use super::*;
use orbiters_link::{device_id_of, memory::MemoryBoard, wire::PROJECT_PICTURE};
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::{tempdir, TempDir};

fn drawn(w: u32, h: u32, tint: u8) -> image::DynamicImage {
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb([tint, (x * 255 / w) as u8, (y * 255 / h) as u8])).into()
}
fn jpeg(picture: &image::DynamicImage) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&picture.to_rgb8()).unwrap();
    out
}

type Shown = Arc<Mutex<Option<(String, Source)>>>;
/// `a` has the project, `b` shows it.
struct Two {
    a: Exchange,
    b: Exchange,
    one: Arc<worker::Service>,
    two: Arc<worker::Service>,
    books: (Book, Book),
    /// The picture of the project on `a`.
    shown: Shown,
    games: [Arc<AtomicBool>; 2],
    root: PathBuf,
    _keep: (TempDir, Arc<Background>, Arc<Background>),
}
impl Two {
    fn new(handlers: impl FnOnce(&Exchange) -> Handlers) -> Self {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fixture(&root.join("Sample"));
        let (a, b) = (Exchange::default(), Exchange::default());
        let board = MemoryBoard::new();
        let sender = start_with(&board, &root, 1, 2, handlers(&a));
        let receiver = start_with(&board, &root, 2, 1, b.handlers(Handlers::new()));
        connect(&sender, &receiver);
        let lease = Some(Instant::now() + Duration::from_secs(60));
        let (shown, games): (Shown, [Arc<AtomicBool>; 2]) = Default::default();
        let playing = |i: usize| -> Check {
            let game: Arc<AtomicBool> = Arc::clone(&games[i]);
            Arc::new(move || game.load(Ordering::SeqCst))
        };
        let (path, now) = (root.join("Sample"), shown.clone());
        let list = move || {
            let (cover_jpeg, picture) = now.locked().clone().map(|(c, s)| (c, Some(s))).unwrap_or_default();
            vec![Local { path: path.clone(), hidden: false, cover_jpeg, picture }]
        };
        let one = a.attach(
            &sender,
            vec![receiver.id()],
            lease,
            Host { list: Arc::new(list), playing: playing(0), ..host(root.join("a"), Default::default(), Default::default()) },
        );
        let two = b.attach(&receiver, vec![sender.id()], lease, Host { playing: playing(1), ..host(root.join("b"), Default::default(), Default::default()) });
        Two { a, b, one, two, books: Default::default(), shown, games, root, _keep: (dir, sender, receiver) }
    }
    /// The project's picture is this file from now on, and both computers know; the name of its sharp one.
    fn show(&mut self, file: &str, bytes: &[u8], kept: bool) -> Id {
        let path = self.root.join(file);
        fs::write(&path, bytes).unwrap();
        let small = image::load_from_memory(bytes).unwrap().thumbnail(96, 96);
        let small = base64::engine::general_purpose::STANDARD.encode(jpeg(&small));
        *self.shown.locked() = Some((small.clone(), Source { stamp: file_stamp(&path).unwrap(), path, kept }));
        self.one.round(&self.a, &mut self.books.0, true).unwrap();
        self.two.round(&self.b, &mut self.books.1, true).unwrap();
        assert_eq!(self.b.snapshot().unwrap().projects[0].cover_jpeg, small, "the small one is there first");
        name(&small)
    }
    fn sent(&self) -> usize {
        self.two.pictures.asked.load(Ordering::SeqCst)
    }
    /// Asks, and waits until nothing more is being fetched.
    fn want(&self, names: &[Id]) {
        self.b.want_pictures(names.to_vec());
        let until = Instant::now() + Duration::from_secs(20);
        while self.two.pictures.fetching() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn size(&self, name: Id) -> Option<(u32, u32)> {
        load(&self.two.host.pictures, &[name]).first().map(|(_, p)| p.dimensions())
    }
}

#[test]
fn the_sharp_picture_comes_once_and_again_when_it_changed() {
    let mut t = Two::new(|a| a.handlers(Handlers::new()));
    // One the app keeps is as its own cards have it: the very same bytes.
    let own = jpeg(&drawn(480, 360, 20));
    let first = t.show("first.jpg", &own, true);
    t.want(&[first]);
    assert_eq!(t.size(first), Some((480, 360)));
    let file = fs::read_dir(&t.two.host.pictures).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read(file).unwrap(), own);
    t.want(&[first]);
    assert_eq!(t.sent(), 1, "kept: not asked for again");
    // A large one of the project's own is made as wide as it is drawn, a little one is never made larger.
    let mut png = std::io::Cursor::new(Vec::new());
    drawn(1600, 1200, 90).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let second = t.show("second.png", png.get_ref(), false);
    t.want(&[second]);
    assert_eq!((t.size(second), t.b.pictures()), (Some((800, 600)), 2));
    let third = t.show("third.jpg", &jpeg(&drawn(300, 200, 160)), false);
    t.want(&[third]);
    assert_eq!(t.size(third), Some((300, 200)));
    // Only what is listed now is given: not the picture before it, nor this one as another project's.
    let ask = |project: &str, picture| {
        let to = device_id_of(&[1; 32]);
        let bytes = t.b.request(to, PROJECT_PICTURE, &postcard::to_stdvec(&Asks { project: project.into(), picture }).unwrap()).unwrap();
        postcard::from_bytes::<Answer>(&bytes).unwrap()
    };
    let id = t.b.snapshot().unwrap().projects[0].key.id.clone();
    assert!(matches!(ask(&id, third), Answer::Picture(_)));
    assert!(matches!(ask(&id, second), Answer::Nothing));
    assert!(matches!(ask("another", third), Answer::Nothing));
    // The computer is still one of the person's, then it is not.
    let device = t.b.snapshot().unwrap().projects[0].key.device.clone();
    keep_only_from(&t.two.host.pictures, &[device]);
    assert!(t.size(first).is_some() && t.size(third).is_some());
    keep_only_from(&t.two.host.pictures, &["another".into()]);
    assert_eq!(fs::read_dir(&t.two.host.pictures).unwrap().count(), 0);
}

#[test]
fn beside_a_game_nothing_is_made_and_nothing_is_asked() {
    let mut t = Two::new(|a| a.handlers(Handlers::new()));
    let made = t.show("made.jpg", &jpeg(&drawn(480, 360, 20)), false);
    t.games[0].store(true, Ordering::SeqCst);
    t.want(&[made]);
    assert_eq!((t.sent(), t.size(made)), (1, None), "it would have to be made");
    t.games[0].store(false, Ordering::SeqCst);
    let kept = t.show("kept.jpg", &jpeg(&drawn(480, 360, 90)), true);
    t.games[1].store(true, Ordering::SeqCst);
    t.want(&[kept]);
    assert_eq!(t.sent(), 1, "a game runs here");
    t.games[1].store(false, Ordering::SeqCst);
    t.games[0].store(true, Ordering::SeqCst);
    t.want(&[kept]);
    assert_eq!(t.size(kept), Some((480, 360)), "it lies ready there");
}

/// A computer whose N4N0 is from before these: its small picture stays, nothing is wrong, and it is asked once.
#[test]
fn an_older_version_keeps_its_small_picture_and_is_asked_once() {
    let mut t = Two::new(|a| a.catalogue_handler(Handlers::new()));
    let name = t.show("first.jpg", &jpeg(&drawn(480, 360, 20)), true);
    let other = t.show("second.jpg", &jpeg(&drawn(480, 360, 90)), true);
    for _ in 0..5 {
        t.want(&[name, other]);
    }
    assert_eq!((t.sent(), t.b.pictures()), (1, 0));
    t.two.round(&t.b, &mut t.books.1, true).unwrap();
    let now = t.b.snapshot().unwrap();
    assert_eq!(now.error, None);
    assert_eq!((now.projects.len(), &now.projects[0].state, now.projects[0].cover_jpeg.is_empty()), (1, &State::Available, false));
}

#[test]
fn what_is_no_such_picture_is_not_kept() {
    let sends = Arc::new(Mutex::new(Vec::new()));
    let given = sends.clone();
    let mut t = Two::new(move |a| {
        a.catalogue_handler(Handlers::new()).on_request(PROJECT_PICTURE, move |_, _| {
            let bytes = postcard::to_stdvec(&Answer::Picture(given.locked().clone())).unwrap();
            async move { Ok(bytes.into()) }
        })
    });
    let mut png = std::io::Cursor::new(Vec::new());
    drawn(48, 36, 1).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let whole = jpeg(&drawn(480, 360, 1));
    // Wider than any is, more bytes than any has, another format, cut off before its picture.
    for (i, bad) in [jpeg(&drawn(1300, 8, 1)), [whole.clone(), vec![0; 256 * 1024]].concat(), png.into_inner(), whole[..200].to_vec()].into_iter().enumerate() {
        *sends.locked() = bad;
        let name = t.show("first.jpg", &jpeg(&drawn(480, 360, 40 * i as u8 + 20)), true);
        t.want(&[name]);
        assert_eq!((t.sent(), t.size(name), t.b.pictures()), (i + 1, None, 0), "{i}");
    }
    // One that went bad on this disk is asked for again.
    *sends.locked() = whole;
    let name = t.show("first.jpg", &jpeg(&drawn(480, 360, 200)), true);
    t.want(&[name]);
    let file = fs::read_dir(&t.two.host.pictures).unwrap().next().unwrap().unwrap().path();
    fs::write(&file, b"half").unwrap();
    assert_eq!(t.size(name), None);
    t.want(&[name]);
    assert_eq!(t.size(name), Some((480, 360)));
}
