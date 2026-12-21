//! The lists bench (batch 1230, "pictures-lists"): how soon a page's rows and pictures show, and what it asks for, against a
//! stand-in for Orbiters (a server on this computer) and a stand-in for VRChat (the real client and its real pacing, one
//! request a second per kind, answered by a route), each answer after `LISTS_BENCH_DELAY_MS` (150 by default), so a slow
//! network can be shown. Nothing reaches a real server; the folders are the tests' own.
//!
//! `cargo test -p orbiters-desktop lists_bench -- --ignored --nocapture --test-threads=1`
//!
//! Per page: time from the page's first frame to its first picture and to all its visible pictures, requests (and how many
//! asked again for an address already asked in the same run), bytes, pictures decoded, and the bytes of picture textures
//! held, three times: cold (nothing on disk), again (the page left and opened again in the same run: its set of pictures
//! made anew) and warm (a second start: nothing in memory, the disk as the first run left it). Lists: time to the rows.
//! "Instant" is the page's first frame (asked and shown in the same frame).

use crate::backend::{Ctl, Local};
use crate::controller::Controller;
use crate::worlds::{Picture, Pictures};
use orbiters_core::settings::Settings;
use orbiters_core::vrchat_api::{Routed, Sent};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn delay() -> Duration {
    Duration::from_millis(std::env::var("LISTS_BENCH_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(150))
}

/// A picture as a camera would make it: smooth shapes and a little grain, so that it weighs what a real one does.
fn jpeg(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let n = (x.wrapping_mul(1_103_515_245) ^ y.wrapping_mul(12_345) ^ seed.wrapping_mul(2_654_435_761)) >> 27;
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        image::Rgb([
            ((fx * 200.0 + (fy * 9.0 + seed as f32).sin() * 40.0) as u8).wrapping_add(n as u8),
            ((fy * 180.0 + (fx * 7.0).cos() * 50.0) as u8).wrapping_add(n as u8),
            (((fx + fy) * 90.0 + seed as f32 * 13.0) as u8).wrapping_add(n as u8),
        ])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

/// The pictures the stand-ins answer with, made once.
struct Files {
    /// An event's banner (1920x1080), a gallery's picture (1600x1200), its server thumbnail (560 wide), a world's picture as
    /// VRChat keeps it (1200x900), an avatar's (1200x900), a person's (1200x900, VRChat's full profile picture).
    banner: Vec<u8>,
    gallery: Vec<u8>,
    gallery_small: Vec<u8>,
    world: Vec<u8>,
}

fn files() -> &'static Files {
    static FILES: std::sync::OnceLock<Files> = std::sync::OnceLock::new();
    FILES.get_or_init(|| Files { banner: jpeg(1920, 1080, 1), gallery: jpeg(1600, 1200, 2), gallery_small: jpeg(560, 420, 3), world: jpeg(1200, 900, 4) })
}

/// What a stand-in was asked: address and bytes answered.
#[derive(Default)]
struct Log(Mutex<Vec<(String, usize)>>);

impl Log {
    fn take(&self) -> Vec<(String, usize)> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// Orbiters on this computer: answers every request after the delay, keeps its connections open as a server does.
fn orbiters(log: Arc<Log>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || serve(stream, &log));
        }
    });
    base
}

fn serve(mut s: std::net::TcpStream, log: &Log) {
    let mut buf = Vec::new();
    loop {
        let mut chunk = [0u8; 4096];
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        buf.drain(..end);
        let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
        std::thread::sleep(delay());
        let f = files();
        let (kind, body): (&str, Vec<u8>) = if path.contains("/banner") {
            ("image/jpeg", f.banner.clone())
        } else if path.starts_with("/maps/worlds/") {
            let id = path.trim_start_matches("/maps/worlds/").to_string();
            let page = serde_json::json!({"world": {"worldId": id, "name": format!("Made-up world {}", &id[id.len() - 4..]), "authorName": "Someone",
                "imageUrl": format!("https://files.example/img/{id}-full.jpg"), "thumbnailUrl": format!("https://files.example/img/{id}.jpg"), "tags": []},
                "previews": [], "pictureCount": 0, "pictures": []});
            ("application/json", page.to_string().into_bytes())
        } else if path.contains("thumbnail=true") || path.contains("width=") {
            ("image/jpeg", f.gallery_small.clone())
        } else if path.starts_with("/img/wrld_") {
            ("image/jpeg", f.world.clone())
        } else if path.starts_with("/img/") {
            ("image/jpeg", f.gallery.clone())
        } else {
            ("application/json", b"{}".to_vec())
        };
        log.0.lock().unwrap().push((path, body.len()));
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n", body.len());
        if s.write_all(head.as_bytes()).and_then(|()| s.write_all(&body)).is_err() {
            return;
        }
    }
}

fn uuid(n: u32, tag: u32) -> String {
    format!("{tag:08x}-0000-4000-8000-{n:012x}")
}

fn person(n: u32, online: bool) -> serde_json::Value {
    let id = format!("usr_{}", uuid(n, 0xf));
    serde_json::json!({"id": id, "displayName": format!("Friend {n}"), "status": if online {"active"} else {"offline"}, "statusDescription": "",
        "location": if online {"private"} else {"offline"}, "state": if online {"online"} else {"offline"}, "platform": "standalonewindows",
        "currentAvatarThumbnailImageUrl": format!("https://api.vrchat.cloud/api/1/file/file_{}/1/file", uuid(n, 0xa)), "tags": []})
}

/// VRChat as the routed client answers it: `online` and `offline` friends, a month of 20 events per calendar, pictures.
fn vrchat_route(online: u32, offline: u32) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    Arc::new(move |s: &Sent| {
        std::thread::sleep(delay());
        let u = s.url.as_str();
        if u.contains("/file/") {
            return Routed::Bytes(200, files().world.clone());
        }
        if let Some(rest) = u.split("/instances/").nth(1) {
            let (world, id) = rest.split_once(':').unwrap_or((rest, ""));
            return Routed::Answer(200, serde_json::json!({"worldId": world, "instanceId": id, "accessType": "public", "ownerId": "usr_test", "region": "eu",
                "n_users": 3, "capacity": 20, "active": true}));
        }
        if u.contains("/worlds/wrld_") {
            let ids: Vec<_> = (0..16).map(|n| serde_json::json!([format!("{n}~region(eu)"), 3, {}])).collect();
            return Routed::Answer(200, serde_json::json!({"instances": ids}));
        }
        if u.contains("/auth/user/friends") {
            let off = u.contains("offline=true");
            let offset: u32 = u.split("offset=").nth(1).and_then(|v| v.split('&').next()).and_then(|v| v.parse().ok()).unwrap_or(0);
            let (from, total) = if off { (100_000, offline) } else { (0, online) };
            let items: Vec<_> = (offset..total.min(offset + 100)).map(|n| person(from + n, !off)).collect();
            return Routed::Answer(200, serde_json::Value::Array(items));
        }
        if u.contains("/auth/user") {
            return Routed::Answer(200, serde_json::json!({"id": "usr_test", "displayName": "Tester", "status": "active", "friends": []}));
        }
        if u.contains("/calendar") {
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            let iso = |t: i64| time::OffsetDateTime::from_unix_timestamp(t).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap();
            let items: Vec<_> = (0..20)
                .map(|n| {
                    serde_json::json!({"id": format!("cal_{}{n}", u.len()), "ownerId": format!("grp_{}", uuid(n, 0xb)), "ownerName": "Made-up group",
                        "title": format!("Made-up event {n}"), "description": "", "startsAt": iso(now + 3600 * (n as i64 + 1)), "endsAt": iso(now + 3600 * (n as i64 + 3)),
                        "accessType": "public", "category": "music"})
                })
                .collect();
            return Routed::Answer(200, serde_json::json!({"results": items, "hasNext": false}));
        }
        Routed::Answer(200, serde_json::json!([]))
    })
}

#[derive(Default, Clone, Copy)]
struct Visit {
    first: Option<Duration>,
    all: Option<Duration>,
    requests: usize,
    repeats: usize,
    bytes: usize,
    decoded: usize,
    held: usize,
}

fn ms(d: Option<Duration>) -> String {
    match d {
        Some(d) if d < Duration::from_millis(17) => "instant".into(),
        Some(d) => format!("{} ms", d.as_millis()),
        None => "never".into(),
    }
}

/// Frames at 60 a second asking for `shown` (as a page draws its visible cards) until all are there or `most` passed.
fn visit(ctx: &egui::Context, pictures: &mut Pictures, shown: &[Picture], most: Duration) -> Visit {
    let textures = crate::overlay::PaintTextures::of(ctx);
    let began = Instant::now();
    let clock = |at: Instant| 1000.0 + at.duration_since(began).as_secs_f64() + bench_clock_offset();
    let decoded_before = crate::worlds::DECODED.load(Ordering::Relaxed);
    let mut v = Visit::default();
    loop {
        let now = Instant::now();
        let shown_now = shown.iter().filter(|p| pictures.get_at(&textures, clock(now), p).is_some()).count();
        let t = now.duration_since(began);
        if shown_now > 0 && v.first.is_none() {
            v.first = Some(t);
        }
        if shown_now == shown.len() {
            v.all = Some(t);
            break;
        }
        if t > most {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    v.decoded = crate::worlds::DECODED.load(Ordering::Relaxed) - decoded_before;
    // Every texture of this interface once (a set and the textures kept for every page hold the same ones).
    v.held = ctx.tex_manager().read().allocated().map(|(_, m)| m.bytes_used()).sum();
    advance_clock(Instant::now().duration_since(began));
    v
}

/// egui's clock keeps going from one visit to the next (a page left and opened again is later, not earlier).
static CLOCK: Mutex<f64> = Mutex::new(0.0);
fn bench_clock_offset() -> f64 {
    *CLOCK.lock().unwrap()
}
fn advance_clock(by: Duration) {
    *CLOCK.lock().unwrap() += by.as_secs_f64() + 1.0;
}

fn count(v: &mut Visit, orbiters: &[(String, usize)], vrchat: &[(String, usize)]) {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for (url, bytes) in orbiters.iter().chain(vrchat) {
        v.requests += 1;
        v.bytes += bytes;
        *seen.entry(url.as_str()).or_default() += 1;
    }
    v.repeats = seen.values().map(|n| n - 1).sum();
}

struct Bench {
    ctl: Ctl,
    controller: Arc<Controller>,
    log: Arc<Log>,
    sent: Arc<Mutex<Vec<Sent>>>,
    sent_seen: usize,
    rows: Vec<String>,
}

impl Bench {
    fn new() -> Self {
        let log = Arc::new(Log::default());
        *crate::worlds::STAND_IN.lock().unwrap() = Some(orbiters(log.clone()));
        let controller = Controller::new(Settings::default());
        let sent = controller.test_vrchat_routed_paced(vrchat_route(150, 100));
        let ctl: Ctl = Arc::new(Local::new(controller.clone()));
        Self { ctl, controller, log, sent, sent_seen: 0, rows: Vec::new() }
    }

    fn vrchat_sent(&mut self) -> Vec<(String, usize)> {
        let sent = self.sent.lock().unwrap();
        let new: Vec<_> = sent[self.sent_seen..].iter().map(|s| (s.url.clone(), if s.url.contains("/file/") { files().world.len() } else { 0 })).collect();
        self.sent_seen = sent.len();
        new
    }

    /// The page's pictures cold, again and warm.
    fn page(&mut self, name: &str, shown: Vec<Picture>, most: Duration) {
        let ctx = egui::Context::default();
        crate::worlds::at_once::start_again();
        self.log.take();
        self.vrchat_sent();
        for round in ["cold", "again", "warm"] {
            if round == "warm" {
                crate::worlds::at_once::start_again();
                crate::worlds::forget_memory_for_bench();
            }
            let mut pictures = Pictures::with_backend(&ctx, Some(self.ctl.clone()));
            let mut v = visit(&ctx, &mut pictures, &shown, most);
            std::thread::sleep(Duration::from_millis(100));
            let (o, r) = (self.log.take(), self.vrchat_sent());
            count(&mut v, &o, &r);
            self.rows.push(format!(
                "| {name} | {round} | {} | {} | {} | {} | {} | {} | {} | {:.1} MB |",
                shown.len(),
                ms(v.first),
                ms(v.all),
                v.requests,
                v.repeats,
                format_args!("{:.1} MB", v.bytes as f64 / 1e6),
                v.decoded,
                v.held as f64 / 1e6
            ));
            println!("{}", self.rows.last().unwrap());
        }
    }
}

/// A second start of the Events tab: its lists as the last run kept them (none on main: `kept_lists` is batch 1230's).
#[allow(clippy::ptr_arg)]
fn bench_events_kept(lists: &mut Vec<String>, read: Vec<(orbiters_core::group_events::Feed, Result<Vec<orbiters_core::group_events::CalendarEvent>, crate::controller::groups::Failure>)>) {
    let kept: Vec<_> = read.into_iter().filter_map(|(f, r)| Some((f, r.ok()?))).collect();
    crate::pages::kept_lists::write("events-vrchat", "bench", kept);
    let began = Instant::now();
    let again: Option<Vec<(orbiters_core::group_events::Feed, Vec<orbiters_core::group_events::CalendarEvent>)>> = crate::pages::kept_lists::read("events-vrchat", "bench", 60);
    let n: usize = again.iter().flatten().map(|(_, e)| e.len()).sum();
    lists.push(format!("| Events, VRChat's calendars (second start) | {n} events | rows after {} (kept) | 0 requests before them |", ms(Some(began.elapsed()))));
}

/// The pages' pictures, cold, again and warm, then the lists.
#[test]
#[ignore = "a bench: run it by name with --ignored --nocapture"]
fn lists_bench() {
    let _turn = stand_in_turn();
    let mut b = Bench::new();
    let scope = crate::controller::vrchat_data::Scope::of(&b.controller.view());
    assert!(scope.signed_in(), "the bench's VRChat account is signed in");
    println!("delay per request: {} ms", delay().as_millis());
    let most = Duration::from_secs(90);
    let ev: Vec<Picture> = (0..12).map(|n| Picture::EventCover { development: false, id: format!("evt-{n}") }).collect();
    b.page("Events: covers", ev, most);
    let gal: Vec<Picture> =
        (0..24).map(|n| Picture::Gallery { development: false, asset: 0, id: 1000 + n, url: format!("https://cdn.example/img/gallery-{n}.jpg"), large: false }).collect();
    b.page("Gallery: tiles", gal, most);
    let worlds: Vec<Picture> = (0..20)
        .map(|n| {
            let id = format!("wrld_{}", uuid(n, 0xc));
            Picture::Remote { url: format!("https://files.example/img/{id}.jpg"), world_id: id, large: false }
        })
        .collect();
    b.page("Worlds: cards", worlds, most);
    let avatars: Vec<Picture> = (0..20)
        .map(|n| Picture::Avatar { scope: scope.clone(), avatar_id: format!("avtr_{}", uuid(n, 0xd)), url: format!("https://api.vrchat.cloud/api/1/file/file_{}/1/file", uuid(n, 0xd)) })
        .collect();
    b.page("Avatars: cards", avatars, most);
    let places: Vec<Picture> = (0..12)
        .map(|n| {
            let id = format!("wrld_{}", uuid(n, 0xe));
            Picture::World { scope: scope.clone(), url: format!("https://api.vrchat.cloud/api/1/file/file_{}/1/file", uuid(n, 0xe)), world_id: id }
        })
        .collect();
    b.page("Friends: places", places, most);
    let faces: Vec<Picture> = (0..24)
        .map(|n| Picture::Profile { scope: scope.clone(), url: format!("https://api.vrchat.cloud/api/1/file/file_{}/1/file", uuid(n, 0xa)), user: Some(format!("usr_{}", uuid(n, 0xf))) })
        .collect();
    let faces_probe = faces[0].clone();
    b.page("Friends: faces", faces, most);
    if let Picture::Profile { scope, url, .. } = &faces_probe {
        println!("faces kept on disk after the visits: {}", crate::worlds::profile_pictures::Profiles::of(scope.account().as_ref()).has(url, crate::worlds::profile_pictures::Size::Face));
    }

    // Lists.
    let mut lists = Vec::new();
    {
        // Friends after a first sign-in (250 friends: 150 online, 100 offline), as the service reads them.
        let (client, sent) = orbiters_core::vrchat_api::routed_client(Arc::new(orbiters_core::vrchat_api::Gate::for_duration(Duration::from_secs(3600))), vrchat_route(150, 100), true);
        let lock = orbiters_core::vrchat_api::ClientLock::new(client);
        let began = Instant::now();
        let read = crate::controller::launcher::read_signed_in(&lock);
        let n = read.as_ref().map(|r| r.0.friends.len()).unwrap_or(0);
        lists.push(format!("| Friends, first sign-in | {n} friends | rows after {} | {} requests |", ms(Some(began.elapsed())), sent.lock().unwrap().len()));
    }
    {
        // Events: VRChat's three calendars, this month and the next, as the Events tab reads them.
        let began = Instant::now();
        let before = b.sent.lock().unwrap().len();
        let ctl = b.ctl.clone();
        let s = scope.clone();
        let read = crate::pages::event_sources::read_vrchat_for_bench(&|r| ctl.groups(s.clone(), r), crate::pages::events::now());
        let n: usize = read.iter().map(|(_, r)| r.as_ref().map_or(0, Vec::len)).sum();
        let asked = b.sent.lock().unwrap().len() - before;
        lists.push(format!("| Events, VRChat's calendars | {n} events | rows after {} | {asked} requests |", ms(Some(began.elapsed()))));
        bench_events_kept(&mut lists, read);
    }
    {
        // A world's instances (16 open), as the world's page asks for them: the first rows, and all of them.
        use crate::controller::vrchat_data::{Request as R, Response};
        let old = format!("wrld_{}", uuid(2, 0x99));
        let began = Instant::now();
        let before = b.sent.lock().unwrap().len();
        let listed = b.ctl.vrchat_data(scope.clone(), R::WorldInstances { world: old });
        let n = match listed {
            Ok(Response::WorldInstances(list)) => list.items.len(),
            _ => 0,
        };
        let asked = b.sent.lock().unwrap().len() - before;
        lists.push(format!("| A world's instances, as main asks (16 open) | {n} instances | rows after {} | {asked} requests |", ms(Some(began.elapsed()))));
        let world = format!("wrld_{}", uuid(1, 0x99));
        let began = Instant::now();
        let before = b.sent.lock().unwrap().len();
        let first = b.ctl.vrchat_data(scope.clone(), R::WorldInstancesFirst { world: world.clone() });
        let rows = began.elapsed();
        let mut n = 0;
        if let Ok(Response::WorldInstances(list)) = first {
            n = list.items.len();
            if !list.remaining.is_empty() {
                if let Ok(Response::WorldInstances(more)) = b.ctl.vrchat_data(scope.clone(), R::WorldInstancesNext { world: world.clone(), instances: list.remaining }) {
                    n += more.items.len();
                }
            }
        }
        let asked = b.sent.lock().unwrap().len() - before;
        lists.push(format!("| A world's instances (16 open) | {n} instances | first rows after {}, all after {} | {asked} requests |", ms(Some(rows)), ms(Some(began.elapsed()))));
    }
    {
        // Worlds: the cards' pages from Orbiters (20 cards), then a second start.
        for round in ["cold", "warm"] {
            let ctx = egui::Context::default();
            crate::worlds::at_once::start_again();
            b.log.take();
            let mut infos = crate::worlds::Infos::new(&ctx);
            let ids: Vec<String> = (0..20).map(|n| format!("wrld_{}", uuid(n, 0x77))).collect();
            let began = Instant::now();
            let mut first_frame = 0;
            let mut all = None;
            for frame in 0.. {
                let n = ids.iter().filter(|id| infos.get(id).is_some()).count();
                if frame == 0 {
                    first_frame = n;
                }
                if n == ids.len() {
                    all = Some(began.elapsed());
                    break;
                }
                if began.elapsed() > Duration::from_secs(60) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            std::thread::sleep(Duration::from_millis(300));
            let asked = b.log.take().len();
            lists.push(format!("| Worlds, card pages ({round}) | {first_frame}/20 in the first frame | all after {} | {asked} requests |", ms(all)));
        }
    }
    println!("\n| Page | Visit | Pictures | First picture | All visible | Requests | Repeats | Bytes | Decoded | Held |\n|---|---|---|---|---|---|---|---|---|---|");
    for r in &b.rows {
        println!("{r}");
    }
    println!("\n| List | Size | Rows | Requests |\n|---|---|---|---|");
    for l in &lists {
        println!("{l}");
    }
    *crate::worlds::STAND_IN.lock().unwrap() = None;
}

/// Tests that use the stand-in for Orbiters take turns (it is the process's).
fn stand_in_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Batch 1230: a picture two pages ask for at once is fetched and decoded once and handed to both; at the next start it
/// is in the page's first frame, read from this computer, and nothing is asked of the server.
#[test]
fn a_picture_two_sets_ask_is_read_once_and_is_there_at_the_next_start() {
    let _turn = stand_in_turn();
    let log = Arc::new(Log::default());
    *crate::worlds::STAND_IN.lock().unwrap() = Some(orbiters(log.clone()));
    let ctx = egui::Context::default();
    let textures = crate::overlay::PaintTextures::of(&ctx);
    let name = format!("once-{}-{}", std::process::id(), orbiters_core::clock::now_ns());
    let p = Picture::Gallery { development: false, asset: 0, id: 0, url: format!("https://cdn.example/img/{name}.jpg"), large: false };
    let (mut a, mut b) = (Pictures::new(&ctx), Pictures::new(&ctx));
    let began = Instant::now();
    let mut t = 1.0;
    loop {
        let (ta, tb) = (a.get_at(&textures, t, &p), b.get_at(&textures, t, &p));
        if ta.is_some() && tb.is_some() {
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "both pages get the picture");
        std::thread::sleep(Duration::from_millis(16));
        t += 0.016;
    }
    std::thread::sleep(Duration::from_millis(200));
    let asked = |log: &Log| log.0.lock().unwrap().iter().filter(|(u, _)| u.contains(&name)).count();
    assert_eq!(asked(&log), 1, "fetched once for both pages");
    drop((a, b));
    // The next start: nothing in memory.
    crate::worlds::at_once::start_again();
    crate::worlds::forget_memory_for_bench();
    let mut c = Pictures::new(&ctx);
    assert!(c.get_at(&textures, t + 10.0, &p).is_some(), "in the first frame");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(asked(&log), 1, "nothing asked again");
    *crate::worlds::STAND_IN.lock().unwrap() = None;
}
