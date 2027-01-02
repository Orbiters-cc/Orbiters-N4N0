use super::mask::*;
use super::send::{self, Outcome, Sender, System, Turn};
use super::*;
use std::path::Path;

const CURRENT_TOKEN: &str = "orbit-11111111-22222222-33333333-01-02-2026";
const OTHER_TOKEN: &str = "orbit-aaaaaaaa-bbbbbbbb-cccccccc-05-06-2026";
const AVATAR_ID: &str = "avtr_12345678-1234-1234-1234-123456789abc";

/// The Unity tools' test identity, and the names this app knows (a VRChat account, a friend).
fn masker() -> Masker {
    Masker::new(&Identity {
        user_folder: Some(r"C:\Users\Jane Doe".into()),
        user_name: Some("Jane Doe".into()),
        computer_name: Some("JANE-PC".into()),
        api_host: Some("api.orbiters.cc".into()),
        secrets: vec![CURRENT_TOKEN.into()],
        names: vec!["foxmember".into(), "Mira Vale".into(), "PugLover".into()],
    })
}

fn masked(text: &str) -> String {
    masker().redact(text, 4000)
}

/// The Unity tools' `SensitiveTextIsMasked`, case for case, then this app's own.
#[test]
fn what_the_unity_tools_mask_and_what_this_app_handles_is_masked() {
    let cases: &[(&str, &str)] = &[
        ("Cookie: session=one; second=two", "two"),
        ("token=secret-value", "secret-value"),
        ("Authorization: Bearer abc.def-123", "abc.def-123"),
        ("Retrying with Bearer abcdefgh12345", "abcdefgh12345"),
        ("{\"password\":\"private value\"}", "private value"),
        ("Request https://example.test/model?token=private", "example.test"),
        (r"C:\Users\Creator\Private Project\Assets\avatar.fbx", "Creator"),
        (r"C:\Users\Creator\Private Project\Assets\avatar.fbx", "Private Project"),
        (r"Could not open C:\Users\Jane Doe\Downloads\Fox.unitypackage: denied", "Doe"),
        (r"Could not open C:\Users\John Smith\Desktop\Fox.unitypackage: denied", "Smith"),
        ("/home/creator/private/avatar.fbx", "creator"),
        ("/Users/some person/Projects/avatar.fbx", "person"),
        ("Could not read /Users/Jane Doe/Library/Logs/Unity/Editor.log", "Doe"),
        ("Assets/Private Avatar/body.fbx", "Private Avatar"),
        ("creator@example.test", "creator@example.test"),
        ("https://example.test/u?mail=creator%40example.test", "creator"),
        ("Sent to creator%40example.test", "creator"),
        ("The signed-in token orbit-11111111-22222222-33333333-01-02-2026 was refused", "11111111"),
        ("Another account's token orbit-aaaaaaaa-bbbbbbbb-cccccccc-05-06-2026 was refused", "aaaaaaaa"),
        ("VRChat cookie authcookie_0123abcd-4567-89ef-0123-456789abcdef", "0123abcd"),
        ("ghp_abcdefghijklmnopqrstuvwxyz0123456789 leaked", "ghp_abcdefghijklmnopqrstuvwxyz"),
        ("key sk-abcdefghijklmnopqrstuvwxyz0123456789ABCD", "abcdefghijklmnopqrstuvwxyz0123456789"),
        ("License ABCDEF12-34567890-ABCDEF12-34567890 rejected", "34567890"),
        ("license_key: abcd efgh", "abcd efgh"),
        ("The avatar avtr_12345678-1234-1234-1234-123456789abc is not yours", "12345678-1234"),
        ("Owner usr_12345678-1234-1234-1234-123456789abc", "12345678-1234"),
        ("Signed in as foxmember", "foxmember"),
        ("Jane Doe on JANE-PC", "Jane"),
        ("Jane Doe on JANE-PC", "JANE-PC"),
        ("{\"displayName\":\"Somebody Else\"}", "Somebody Else"),
        // And what this app's own lines and VRChat's answers hold: cookies, friends, worlds, instances, messages, the computer.
        // VRChat's sign-in and its API.
        ("Cookie: auth=authcookie_0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0; twoFactorAuth=abcdefABCDEF0123456789", "0f1e2d3c"),
        ("Cookie: auth=authcookie_0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0; twoFactorAuth=abcdefABCDEF0123456789", "abcdefABCDEF"),
        ("GET https://api.vrchat.cloud/api/1/users/usr_0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0?apiKey=JlE5Jldo5Jibnk5O5hTx6XVqsJu4WJ26 failed", "JlE5Jldo"),
        ("GET https://api.vrchat.cloud/api/1/users/usr_0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0 failed", "0f1e2d3c"),
        ("twoFactorAuth: 123456ABCDEF", "123456"),
        // An instance: its world, its owner, its nonce.
        ("joining wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b:12345~private(usr_b2d4f6a8-3c5e-4a7b-9d1f-2b3c4d5e6f70)~nonce(a1b2c3d4e5)", "4cf554b4"),
        ("joining wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b:12345~private(usr_b2d4f6a8-3c5e-4a7b-9d1f-2b3c4d5e6f70)~nonce(a1b2c3d4e5)", "b2d4f6a8"),
        ("joining wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b:12345~private(usr_b2d4f6a8-3c5e-4a7b-9d1f-2b3c4d5e6f70)~nonce(a1b2c3d4e5)", "a1b2c3d4e5"),
        ("an old account usr_8Jov9XEdpo", "8Jov9XEdpo"),
        // People and places this app knows by name, and quoted ones.
        ("Mira Vale joined", "Mira Vale"),
        ("invite from mira_vale", "mira_vale"),
        ("PugLover is online", "PugLover"),
        ("could not invite \"Someone Unknown\" to \"The Great Pug\"", "Someone Unknown"),
        ("could not invite \"Someone Unknown\" to \"The Great Pug\"", "The Great Pug"),
        ("{\"worldName\":\"The Great Pug\",\"location\":\"wrld_x:1\"}", "The Great Pug"),
        ("{\"message\":\"meet me at the usual place\"}", "usual place"),
        ("the avatar \u{201C}Fox Deluxe\u{201D} was uploaded by Some Creator.", "Fox Deluxe"),
        ("the avatar \u{201C}Fox Deluxe\u{201D} was uploaded by Some Creator.", "Some Creator"),
        // The computer and its user, in every spelling.
        (r"C:\\Users\\Jane Doe\\AppData\\Local\\Orbiters\\logs", "Jane"),
        ("C:/Users/Jane Doe/AppData/Local/Orbiters", "Doe"),
        (r"C:\Users\JANEDO~1\AppData\Local\Temp\x.tmp", "JANEDO"),
        ("on jane-pc as JaneDoe", "jane-pc"),
        ("on jane-pc as JaneDoe", "JaneDoe"),
        // A share's link of another site, a mail, a key in a query.
        ("opened https://drive.example.com/file/d/abc/view", "drive.example.com"),
        ("mail mira.vale@example.org", "mira.vale"),
        ("https://api.orbiters.cc/n4n0/share?code=ABCD1234&sig=0123456789abcdef", "0123456789abcdef"),
        // The Orbiters credential handed to a child process on its command line.
        ("--token orbit-aaaaaaaa-bbbbbbbb-cccccccc-05-06-2026 --port 1234", "aaaaaaaa"),
        ("the window starts with --token 9f8e7d6c5b4a39281706f5e4d3c2b1a0", "9f8e7d6c5b4a"),
        // A JWT, a private key.
        ("jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U", "dozjgNry"),
        ("-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n-----END PRIVATE KEY-----", "MIIEvQIB"),
    ];
    for (text, secret) in cases {
        let out = masked(text);
        assert!(!out.contains(secret), "{text:?} kept {secret:?}: {out:?}");
    }
}

/// The Unity tools' `AnotherAccountsNameAndAvatarAreMasked`.
#[test]
fn another_account_s_name_and_avatar_are_masked() {
    let message = format!("[My Avatar] Build & Publish stopped before the build: the blueprint ID {AVATAR_ID} of Fox belongs to \u{201C}Juno's Fox\u{201D} published by Some Other Person. VRChat would refuse the upload. Clear the ID to upload it as a new avatar.");
    let out = masked(&message);
    assert!(!out.contains("Some Other Person"), "{out}");
    assert!(!out.contains("Juno's Fox"), "{out}");
    assert!(!out.contains("12345678-1234"), "{out}");
    assert!(out.contains("VRChat would refuse the upload."), "the reason stays: {out}");
    assert!(masked("It was published by another VRChat account.").contains("published by another VRChat account"));
}

/// The Unity tools' `PathsKeepTheirFileLineAndReason`, and the app's own.
#[test]
fn paths_keep_their_file_line_and_reason() {
    assert_eq!(
        masked("Orbiters.MyAvatar.Editor.X:Y () (at Packages/orbiters.myavatar/Editor/X.cs:12)"),
        "Orbiters.MyAvatar.Editor.X:Y () (at Packages/orbiters.myavatar/Editor/X.cs:12)"
    );
    assert_eq!(masked("Thing:Do () (at Assets/Creator Tools/Scripts/Thing.cs:3)"), "Thing:Do () (at Assets/[path]/Thing.cs:3)");
    assert_eq!(masked("Assets/Private Avatar/body.fbx could not be imported: bad header"), "Assets/[path]/body.fbx could not be imported: bad header");
    assert_eq!(masked("Assets/MCB/generated/Temp could not be made: access denied"), "Assets/[path] could not be made: access denied");
    assert_eq!(masked(r"C:\Users\Jane Doe\Projects\Fox Avatar\Assets\Fox\Body.fbx"), r"[path]\Body.fbx");
    assert_eq!(masked("POST https://api.orbiters.cc/bugs?t=abc failed"), "POST https://api.orbiters.cc/bugs failed", "Orbiters' API keeps its route");
    assert_eq!(masked("See https://orbiters.cc/u/somebody."), "See https://orbiters.cc/[path].");
    assert_eq!(masked("POST http://127.0.0.1:4100/n4n0/metrics answered 500"), "POST http://127.0.0.1:4100/n4n0/metrics answered 500");
    // A line of the app's own log stays as it is.
    let own = "controller::shares:812 the capture could not be shared: HTTP 503 (<data>/captures/…) after 3 tries";
    assert_eq!(masked(own), own);
    assert_eq!(
        masked("could not read \"settings.json\": JSON: Syntax at 1:2"),
        "could not read \"settings.json\": JSON: Syntax at 1:2",
        "a file of the app's keeps its name"
    );
    // A backtrace's frames: the crates' files from their crate on.
    let frame = r"   3: orbiters_desktop::controller::x
             at C:\Users\Jane Doe\src\Orbiters-N4N0\crates\orbiters-desktop\src\controller\x.rs:12:5
   4: wgpu_core::device::y
             at C:\Users\Jane Doe\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\wgpu-core-26.0.1\src\device\y.rs:40:9
   5: std::rt::lang_start
             at /rustc/90b35a6239c3d8bdabc530a6a0816f7ff89a0aaf/library/std/src/rt.rs:206:5";
    let out = masker().redact(&short_paths(frame), 4000);
    assert!(out.contains(r"orbiters-desktop\src\controller\x.rs:12:5"), "{out}");
    assert!(out.contains(r"wgpu-core-26.0.1\src\device\y.rs:40:9"), "{out}");
    assert!(out.contains("library/std/src/rt.rs:206:5"), "{out}");
    // A released program names the folder of its dependencies otherwise (`xtask`'s private.rs): read the same.
    let released = r"panicked at /cargo\registry\src\index.crates.io-1949cf8c6b5b557f\wgpu-core-26.0.1\src\device\y.rs:40:9";
    assert_eq!(short_paths(released), r"panicked at wgpu-core-26.0.1\src\device\y.rs:40:9");
    assert!(!out.contains("Jane") && !out.contains("Doe"), "{out}");
}

#[test]
fn ordinary_words_are_not_taken_for_secrets_or_ids() {
    for text in [
        "Unexpected token: 'foreach'",
        "the request was not_linked (403)",
        "file_name was empty",
        "the session ended after 12 s",
        "a deadbeef facade",
        "Windows 11 (10.0.22631)",
        "frames: 1200, pictures: 3, 42.5 s",
    ] {
        assert_eq!(masked(text), text);
    }
}

/// The Unity tools' `TokensAreMaskedBeforeTheTextIsCut`.
#[test]
fn tokens_are_masked_before_the_text_is_cut() {
    let text = format!("{} {OTHER_TOKEN} and more", "x".repeat(3990));
    let out = masker().redact(&text, 4000);
    assert!(out.chars().count() <= 4000);
    assert!(!out.contains("orbit-a") && !out.contains("aaaa"), "{out}");
    // What is kept of a long text until it is masked ends before a token: never half of one.
    let kept = keep(&format!("{} {OTHER_TOKEN} tail", "x".repeat(8000 - 20)), 8000);
    assert_eq!(kept.chars().count(), 8000 - 20);
    assert!(!kept.contains("orbit"));
    let jwt = format!("eyJhbGciOiJIUzI1NiJ9.{}.{}", "a".repeat(300), "b".repeat(300));
    let json = format!("{{\"body\":\"{}\",\"token\":\"{jwt}\"}}", "x".repeat(8000 - 200));
    let kept = keep(&json, 8000);
    assert!(kept.ends_with("\"token\":"), "{}", &kept[kept.len() - 20..]);
    assert!(!kept.contains("eyJ"));
}

/// The Unity tools' `AVaryingWarningIsOneProblemForAnHour`: numbers, ids and quoted names vary, the problem is one.
#[test]
fn a_varying_warning_is_one_problem() {
    assert_eq!(signature("Mesh 12 has 300 vertices more than \u{201C}Body\u{201D}"), signature("Mesh 13 has 301 vertices more than \u{201C}Shirt\u{201D}"));
    assert_ne!(signature("Mesh 12 is gone"), signature("A different problem"));
    assert_ne!(
        signature_key(Severity::Info, Kind::Event, "a (frames 1)"),
        signature_key(Severity::Info, Kind::Event, "a (frames 2)"),
        "an event: its very words"
    );
}

/// Item 3: a JSON field's value is masked whatever the field's name (VRChat's 2FA `code`), the quote scanner never takes a
/// closing quote for an opening one, numbers of code-like fields go too.
#[test]
fn any_json_field_s_value_is_masked() {
    for (text, secret) in [
        ("{\"code\":\"123456\"}", "123456"),
        ("{\"code\": 123456}", "123456"),
        ("{\"twoFactorCode\":\"654321\",\"method\":\"totp\"}", "654321"),
        ("{\"anyField\":\"Mira's private note\"}", "private note"),
        ("body {\\\"code\\\":\\\"112233\\\"} sent", "112233"),
        ("\"a\" \"b\" \"Some Name\"", "Some Name"),
        ("\"x\":\"y\",\"pin\":4321", "4321"),
    ] {
        let out = masked(text);
        assert!(!out.contains(secret), "{text:?} kept {secret:?}: {out:?}");
    }
    assert_eq!(masked("{\"code\":\"123456\"}"), "{\"code\":\"[masked]\"}", "the field's name stays, its value goes");
    assert_eq!(masked("{\"frames\": 1200}"), "{\"frames\": 1200}", "a count stays");
    assert_eq!(masked("could not read \"settings.json\""), "could not read \"settings.json\"");
}

/// Item 3: addresses on the network, but not this computer's own, nor times and versions.
#[test]
fn ip_addresses_are_masked() {
    for (text, secret) in [
        ("connected to 192.168.1.20:1234", "192.168"),
        ("peer 10.0.0.7 left", "10.0.0.7"),
        ("from 2001:db8:85a3::8a2e:370:7334", "2001:db8"),
        ("link-local fe80::1ff:fe23:4567:890a%12", "fe80"),
    ] {
        let out = masked(text);
        assert!(!out.contains(secret), "{text:?} kept {secret:?}: {out:?}");
        assert!(out.contains(HIDDEN_IP), "{out}");
    }
    for text in [
        "at 2026-12-02T10:30:00Z",
        "Windows 11 (10.0.22631)",
        "build 10.0.22631.4602",
        "orbiters_desktop::controller::shares failed",
        "on 127.0.0.1:4100 and ::1",
        "0.0.0.0", // network: not a socket (a redaction fixture's text)
    ] {
        assert_eq!(masked(text), text);
    }
}

/// Item 8: a long line of near matches is masked in time bounded by its length (one pass, no search again a character on).
#[test]
fn a_long_adversarial_line_is_masked_in_bounded_time() {
    let mut line = String::new();
    while line.len() < 200 * 1024 {
        line.push_str("a@b.c x_usr_ab\" \"k\":\"v C:\\a\\ /home/x/ wrld_zz-zz Bearer ab \u{201C}q token=a 1.2.3 :: ");
    }
    let started = std::time::Instant::now();
    let out = masker().mask(&line);
    let took = started.elapsed();
    assert!(!out.is_empty());
    assert!(took < std::time::Duration::from_secs(20), "{took:?} for {} bytes", line.len());
    // A bounded line through the producer's cap.
    let big = "e".repeat(200 * 1024);
    assert!(capped(format_args!("wgpu: {big}"), LINE_KEEP).len() <= LINE_KEEP);
}

#[test]
fn an_event_holds_no_free_text() {
    assert_eq!(
        event_text("update: downloaded and ready", &[Fact::version("version", "0.3.13-dev.36")]),
        "update: downloaded and ready (version 0.3.13-dev.36)"
    );
    assert_eq!(
        event_text("x", &[Fact::version("version", "1.0 <script>"), Fact::count("frames", 3)]),
        "x (version ?, frames 3)",
        "a server's version that is no version is not said"
    );
    assert_eq!(reconstruction_reason("Reconstruction failed in D:\\Worlds\\The Great Pug: wgpu: OutOfMemory"), "gpu out of memory");
    assert_eq!(reconstruction_reason("could not read C:\\Users\\Mira\\Captures\\Pug: NotFound (os 2)"), "a file was missing");
    assert_eq!(reconstruction_reason("Le monde « Pug » n’a pas pu être lu"), "other", "anything else: no words of it");
}

/// The places a released program's panics name (`xtask`'s private.rs has the compiler write `/cargo` for its own folder) are read
/// as those of a build that names it: a report is grouped with the ones before.
#[test]
fn a_released_program_s_places_group_as_before() {
    for (before, now, short) in [
        (
            r"C:\Users\Jane Doe\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\wgpu-core-26.0.1\src\device\y.rs",
            r"/cargo\registry\src\index.crates.io-1949cf8c6b5b557f\wgpu-core-26.0.1\src\device\y.rs",
            Some("wgpu-core-26.0.1/src/device/y.rs"),
        ),
        (r"C:\Users\Jane Doe\build\target\release\build\gl-1a2b\out/bindings.rs", r"/target\release\build\gl-1a2b\out/bindings.rs", None),
    ] {
        assert_eq!(crate::app_log::source_file(now), crate::app_log::source_file(before));
        assert_eq!((short_path(before), short_path(now)), (short.map(String::from), short.map(String::from)));
        assert_eq!(masker().redact(now, 4000), now, "nothing in it is anyone's");
    }
}

/// Item 3/8: a panic's frames keep functions and the crates' files, never another folder.
#[test]
fn a_panic_s_frames_are_kept_without_folders() {
    let backtrace = "   0: std::backtrace::Backtrace::force_capture\n             at /rustc/90b35a6239c3d8bdabc530a6a0816f7ff89a0aaf/library/std/src/backtrace.rs:312:9\n   1: orbiters_desktop::window::draw\n             at C:\\Users\\Jane Doe\\src\\Orbiters-N4N0\\crates\\orbiters-desktop\\src\\window.rs:40:5\n   2: wgpu_core::device::y\n             at C:\\Users\\Jane Doe\\.cargo\\registry\\src\\index.crates.io-1949cf8c6b5b557f\\wgpu-core-26.0.1\\src\\device\\y.rs:9:1\n   3: my_plugin::thing\n             at D:\\Private Worlds\\The Great Pug\\plugin.rs:3:1\n";
    let out = frames(backtrace);
    assert!(out.contains("rustc/library/std/src/backtrace.rs:312:9"), "{out}");
    assert!(out.contains("orbiters-desktop/src/window.rs:40:5"), "{out}");
    assert!(out.contains("wgpu-core-26.0.1/src/device/y.rs:9:1"), "{out}");
    assert!(out.contains("3: my_plugin::thing"), "{out}");
    for gone in ["Jane", "Private", "Pug", "Users"] {
        assert!(!out.contains(gone), "{gone}: {out}");
    }
}

/// Production 60535: a member's program has no symbols, so its frames say nothing. Its own places do, whole through the masker: numbers from the
/// program's start, within it, and nothing of a library's.
#[cfg(windows)]
#[test]
fn a_panic_says_where_in_the_program_it_was() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *const u8;
    }
    // SAFETY: this program's own header, in memory: where its second header is (0x3C), and in that how large the program is (0x50).
    let size = unsafe {
        let start = GetModuleHandleW(std::ptr::null());
        start.add(start.add(0x3C).cast::<u32>().read() as usize + 0x50).cast::<u32>().read() as usize
    };
    let callers = big_blocks::callers();
    assert!(callers.len() > 2 && callers.iter().all(|c| (0x1000..size).contains(c)), "{callers:x?} of {size:x}");
    let said = places();
    let numbers = said.strip_prefix("the program's own places: ").unwrap().trim_end();
    assert!(numbers.split(' ').all(|n| usize::from_str_radix(n, 16).is_ok_and(|n| n < size)), "{said}");
    let stack = format!("window · x.rs:1\n{said}{}", frames("   0: <unknown>\n   1: <unknown>\n"));
    assert_eq!(masker().redact(&stack, STACK_MAX), stack);
    assert!(stack.contains("1: <unknown>") && said_places(&[]).is_empty());
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("orbiters-diagnostics-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

const SESSION: &str = "0123456789abcdef0123456789abcdef";
const PROD: &str = "https://api.orbiters.cc/";
const DEV: &str = "http://127.0.0.1:4100/";

/// A report as a collector queues it: masked, of the generation now, for `env`.
fn waiting_in(dir: &Path, message: &str, severity: Severity, env: &str, account: Option<&str>) -> Waiting {
    let mut w = made(&masker(), raw(severity, Kind::Log, "orbiters_desktop::x".into(), message.into(), "service · x".into()), SESSION, &[]);
    w.generation = spool::state(dir).generation;
    w.env = env.into();
    w.account = account.map(str::to_string);
    w
}

fn queue(dir: &Path, message: &str, severity: Severity) {
    assert!(spool::append(dir, &waiting_in(dir, message, severity, PROD, None), Duration::from_secs(1)).unwrap());
}

/// The person's choice as the settings hold it, applied as the service applies it (`setting_applied`).
fn choose(dir: &Path, settings: &crate::settings::Settings) {
    spool::apply(dir, settings.diagnostics.enabled, settings.diagnostics.told, now_ms()).unwrap();
}

fn on_told() -> crate::settings::Settings {
    let mut s = crate::settings::Settings::default();
    s.diagnostics.told = true;
    s
}

fn off() -> crate::settings::Settings {
    let mut s = on_told();
    s.diagnostics.enabled = false;
    s
}

fn system() -> System {
    System { os: "Windows 11 (10.0.22631)".into(), platform: "windows".into(), vr: None }
}

/// The network as a test sees it: what was posted, and what a hook does at each step.
#[derive(Default)]
struct FakeNet {
    posted: Vec<(String, serde_json::Value, Option<String>)>,
    answers: VecDeque<send::Answer>,
    account: Option<(String, String)>,
    on_credential: Option<Box<dyn FnMut()>>,
    on_post: Option<Box<dyn FnMut()>>,
}

impl send::Net for FakeNet {
    fn credential(&mut self, _env: &str) -> Option<(String, String)> {
        if let Some(hook) = &mut self.on_credential {
            hook();
        }
        self.account.clone()
    }

    fn post(&mut self, env: &str, payload: &serde_json::Value, token: Option<&str>) -> send::Answer {
        self.posted.push((env.into(), payload.clone(), token.map(str::to_string)));
        if let Some(hook) = &mut self.on_post {
            hook();
        }
        self.answers.pop_front().unwrap_or(send::Answer { status: Some(201), retry_after: None })
    }
}

fn sender(dir: &Path) -> Sender {
    Sender::new(dir.to_path_buf(), Mode::Release).with_masker(masker())
}

fn collector(dir: &Path) -> Collector {
    Collector::new(dir.to_path_buf(), SESSION.into(), "window".into(), Arc::new(Mutex::new(VecDeque::new()))).with_masker(masker())
}

/// The collector as its thread has it: it looked at the consent before what comes next was made ([`Collector::consent`]).
fn seen(c: &mut Collector) -> &mut Collector {
    c.consent();
    c
}

/// A line made now, after the collector looked at the consent.
fn keep_line(c: &mut Collector, line: TrailLine) {
    c.consent();
    c.line(line, Instant::now());
}

fn line(text: &str) -> TrailLine {
    TrailLine { at: crate::now_utc_iso(), level: Severity::Info, text: text.into(), offset_ms: None, at_ms: now_ms() }
}

#[test]
fn the_queue_is_bounded_and_keeps_errors_first() {
    let dir = temp("queue");
    choose(&dir, &on_told());
    queue(&dir, "an error first", Severity::Error);
    for n in 0..spool::WAITING_MAX + 10 {
        queue(&dir, &format!("warning {n}"), Severity::Warn);
    }
    let all = spool::read(&dir);
    assert_eq!(all.len(), spool::WAITING_MAX);
    assert_eq!(all[0].message, "an error first", "the oldest warnings went, not the error");
    // Turned off: what waited is deleted, nothing more is added.
    choose(&dir, &off());
    assert!(spool::read(&dir).is_empty());
    let late = waiting_in(&dir, "after", Severity::Error, PROD, None);
    assert!(!spool::append(&dir, &late, Duration::from_secs(1)).unwrap());
    std::fs::remove_dir_all(&dir).ok();
}

/// Item 6: a torn line does not cost the reports after it; a failed write is said, and the problem is not taken as queued.
#[test]
fn a_torn_or_failed_write_loses_nothing_else() {
    let dir = temp("torn");
    choose(&dir, &on_told());
    let good = serde_json::to_string(&waiting_in(&dir, "after the torn one", Severity::Warn, PROD, None)).unwrap();
    std::fs::write(dir.join("reports.jsonl"), format!("{{\"id\":\"half\",\"mess\n{good}\n")).unwrap();
    assert_eq!(spool::read(&dir).len(), 1, "the valid report after a torn line reads");
    queue(&dir, "one more", Severity::Warn);
    assert_eq!(spool::read(&dir).len(), 2);
    // The queue's file cannot be replaced: the add fails and says so, and the same problem is tried again next time.
    std::fs::remove_file(dir.join("reports.jsonl")).unwrap();
    std::fs::create_dir_all(dir.join("reports.jsonl").join("x")).unwrap();
    let mut c = collector(&dir);
    assert!(seen(&mut c).report(raw(Severity::Warn, Kind::Log, "x".into(), "the disk is odd".into(), String::new()), 0).is_err());
    std::fs::remove_dir_all(dir.join("reports.jsonl")).unwrap();
    assert!(seen(&mut c).report(raw(Severity::Warn, Kind::Log, "x".into(), "the disk is odd".into(), String::new()), 0).unwrap(), "not folded: it was never queued");
    assert!(!seen(&mut c).report(raw(Severity::Warn, Kind::Log, "x".into(), "the disk is odd".into(), String::new()), 0).unwrap(), "folded once queued");
    std::fs::remove_dir_all(&dir).ok();
}

/// Item 4: while off nothing is collected, the trail neither; turned on again, the first report carries only what came after.
#[test]
fn off_means_off_for_the_trail_too() {
    let dir = temp("off");
    choose(&dir, &on_told());
    let mut c = collector(&dir);
    keep_line(&mut c, line("A before off"));
    std::thread::sleep(Duration::from_millis(5));
    choose(&dir, &off());
    keep_line(&mut c, line("B while off"));
    assert!(!seen(&mut c).report(raw(Severity::Warn, Kind::Log, "x".into(), "X while off".into(), String::new()), 0).unwrap());
    std::thread::sleep(Duration::from_millis(5));
    choose(&dir, &on_told());
    keep_line(&mut c, line("C after on"));
    assert!(seen(&mut c).report(raw(Severity::Warn, Kind::Log, "x".into(), "Y after on".into(), String::new()), 0).unwrap());
    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Taken));
    assert_eq!(net.posted.len(), 1);
    let payload = &net.posted[0].1;
    assert_eq!(payload["message"], "Y after on");
    let trail: Vec<&str> = payload["browserInfo"]["trail"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap()).collect();
    assert_eq!(trail, ["C after on"]);
    std::fs::remove_dir_all(&dir).ok();
}

/// Item 4: a report queued before a turn off and on is never sent (another generation).
#[test]
fn a_report_of_another_generation_is_dropped() {
    let dir = temp("generation");
    choose(&dir, &on_told());
    queue(&dir, "before", Severity::Error);
    let before = spool::read(&dir);
    choose(&dir, &off());
    choose(&dir, &on_told());
    spool::write(&dir, &before).unwrap();
    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Nothing);
    assert!(net.posted.is_empty() && spool::read(&dir).is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn nothing_is_sent_before_the_person_was_told() {
    let dir = temp("told");
    choose(&dir, &crate::settings::Settings::default());
    queue(&dir, "a problem", Severity::Warn);
    let mut net = FakeNet::default();
    let mut s = sender(&dir);
    assert_eq!(s.turn(1000, Instant::now(), &system(), &mut net), Turn::Untold);
    assert_eq!(spool::read(&dir).len(), 1, "it waits for the notice");
    choose(&dir, &on_told());
    assert_eq!(s.turn(1000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Taken));
    assert_eq!(net.posted.len(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

/// Item 1: "Turn off" between the turn's reading of the consent and its request sends nothing; nor between a 401 and the
/// anonymous retry.
#[test]
fn a_turn_off_while_sending_sends_nothing() {
    let dir = temp("race");
    choose(&dir, &on_told());
    let key = account_key(PROD, "42");
    spool::append(&dir, &waiting_in(&dir, "a problem", Severity::Warn, PROD, Some(&key)), Duration::from_secs(1)).unwrap();
    let mut net = FakeNet { account: Some(("orbit-token".into(), key.clone())), ..Default::default() };
    let d = dir.clone();
    net.on_credential = Some(Box::new(move || choose(&d, &off())));
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Withdrawn);
    assert!(net.posted.is_empty(), "nothing went");

    let dir2 = temp("race-401");
    choose(&dir2, &on_told());
    spool::append(&dir2, &waiting_in(&dir2, "a problem", Severity::Warn, PROD, Some(&key)), Duration::from_secs(1)).unwrap();
    let mut net = FakeNet { account: Some(("orbit-token".into(), key)), ..Default::default() };
    net.answers.push_back(send::Answer { status: Some(401), retry_after: None });
    let d = dir2.clone();
    net.on_post = Some(Box::new(move || choose(&d, &off())));
    assert_eq!(sender(&dir2).turn(1000, Instant::now(), &system(), &mut net), Turn::Withdrawn);
    assert_eq!(net.posted.len(), 1, "the anonymous retry did not go");
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&dir2).ok();
}

/// Item 2: a report goes to the environment it was collected in, with a credential only of the very account it was collected
/// for; another account signed in since: anonymously; another environment: not by this sender.
#[test]
fn a_report_keeps_its_environment_and_its_account() {
    let dir = temp("attribution");
    choose(&dir, &on_told());
    let alice = account_key(PROD, "1");
    let bob = account_key(PROD, "2");
    assert_ne!(alice, bob);
    assert_ne!(account_key(PROD, "1"), account_key(DEV, "1"), "the same id on the other environment is another account");
    spool::append(&dir, &waiting_in(&dir, "alice's offline problem", Severity::Warn, PROD, Some(&alice)), Duration::from_secs(1)).unwrap();
    spool::append(&dir, &waiting_in(&dir, "a development problem", Severity::Error, DEV, Some(&bob)), Duration::from_secs(1)).unwrap();
    spool::append(&dir, &waiting_in(&dir, "a server under test's", Severity::Error, "http://127.0.0.1:9/", None), Duration::from_secs(1)).unwrap();
    let mut net = FakeNet { account: Some(("bob-token".into(), bob.clone())), ..Default::default() };
    let mut s = sender(&dir);
    let mut clock = Instant::now();
    for _ in 0..3 {
        s.turn(1000, clock, &system(), &mut net);
        clock += send::SPACING;
    }
    assert_eq!(net.posted.len(), 2, "{:?}", net.posted.iter().map(|p| &p.0).collect::<Vec<_>>());
    assert_eq!((net.posted[0].0.as_str(), net.posted[0].2.as_deref()), (PROD, None), "Alice's report: to production, without Bob's credential");
    assert_eq!((net.posted[1].0.as_str(), net.posted[1].2.as_deref()), (DEV, Some("bob-token")), "Bob's: to development, as Bob");
    assert!(spool::read(&dir).is_empty(), "the server under test's report was dropped by the release sender");

    // A server under test: its own queue, never a credential.
    let test_dir = temp("attribution-override");
    choose(&test_dir, &on_told());
    let base = "http://127.0.0.1:9/";
    spool::append(&test_dir, &waiting_in(&test_dir, "under test", Severity::Warn, base, Some(&bob)), Duration::from_secs(1)).unwrap();
    let mut net = FakeNet { account: Some(("bob-token".into(), bob)), ..Default::default() };
    let mut over = Sender::new(test_dir.clone(), Mode::Override(base.into())).with_masker(masker());
    assert_eq!(over.turn(1000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Taken));
    assert_eq!(net.posted[0].2, None);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&test_dir).ok();
}

/// Item 5: what was sent is kept as digests, never words; forgotten when turned off; a time in the future is dropped.
#[test]
fn what_was_sent_is_digests_forgotten_when_off() {
    let dir = temp("sent");
    choose(&dir, &on_told());
    queue(&dir, "Mesh 12 is gone from Mira's avatar", Severity::Warn);
    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Taken));
    let sent = std::fs::read_to_string(dir.join("reports-sent.json")).unwrap();
    assert!(!sent.contains("Mesh") && !sent.contains("gone"), "{sent}");
    let map: BTreeMap<String, i64> = serde_json::from_str(&sent).unwrap();
    assert!(map.keys().all(|k| k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit())));
    // Folded across a restart, but not by a time in the future (the clock set back).
    queue(&dir, "Mesh 13 is gone from Mira's avatar", Severity::Warn);
    assert_eq!(sender(&dir).turn(1060, Instant::now(), &system(), &mut FakeNet::default()), Turn::Nothing);
    queue(&dir, "Mesh 14 is gone from Mira's avatar", Severity::Warn);
    assert_eq!(
        sender(&dir).turn(100, Instant::now(), &system(), &mut FakeNet::default()),
        Turn::Sent(Outcome::Taken),
        "sent at 1000, the clock now at 100: forgotten"
    );
    choose(&dir, &off());
    assert!(!dir.join("reports-sent.json").exists(), "deleted when turned off");
    std::fs::remove_dir_all(&dir).ok();
}

/// Item 7: `Retry-After` holds the whole sender; a report answered 5xx waits alone while the others go, and is dropped after
/// a few tries.
#[test]
fn retry_after_holds_the_sender_and_a_failing_report_waits_alone() {
    let dir = temp("retry");
    choose(&dir, &on_told());
    queue(&dir, "first problem", Severity::Warn);
    queue(&dir, "second, other problem", Severity::Warn);
    let mut net = FakeNet::default();
    net.answers.push_back(send::Answer { status: Some(429), retry_after: Some(120) });
    let mut s = sender(&dir);
    let clock = Instant::now();
    assert_eq!(s.turn(1000, clock, &system(), &mut net), Turn::Sent(Outcome::Unreachable));
    assert_eq!(s.turn(1100, clock + Duration::from_secs(100), &system(), &mut net), Turn::Later, "Retry-After: 120 s");
    // Past it: the first fails on the server (5xx), the second goes next while the first waits.
    net.answers.push_back(send::Answer { status: Some(503), retry_after: None });
    assert_eq!(s.turn(1121, clock + Duration::from_secs(121), &system(), &mut net), Turn::Sent(Outcome::Failed));
    assert_eq!(s.turn(1124, clock + Duration::from_secs(124), &system(), &mut net), Turn::Sent(Outcome::Taken));
    assert_eq!(net.posted.last().unwrap().1["message"], "second, other problem");
    let left = spool::read(&dir);
    assert_eq!((left.len(), left[0].attempts), (1, 1));
    // Failing every time: dropped after a few tries.
    let mut t = 1124;
    let mut c = clock + Duration::from_secs(124);
    for _ in 0..send::ATTEMPTS {
        t += 3600;
        c += Duration::from_secs(3600);
        net.answers.push_back(send::Answer { status: Some(500), retry_after: None });
        s.turn(t, c, &system(), &mut net);
    }
    assert!(spool::read(&dir).is_empty(), "dropped after {} tries", send::ATTEMPTS);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_run_sends_at_most_its_budget_with_a_reserve_for_errors() {
    assert!(send::within_budget(149, Severity::Warn));
    assert!(!send::within_budget(150, Severity::Warn));
    assert!(send::within_budget(199, Severity::Error));
    assert!(!send::within_budget(200, Severity::Error));
    assert_eq!(send::backoff(1), Duration::from_secs(30));
    assert_eq!(send::backoff(30), send::LONGEST_BACKOFF);
    assert_eq!(send::outcome(Some(503)), Outcome::Failed);
    assert_eq!(send::outcome(Some(429)), Outcome::Unreachable);
    assert_eq!(send::outcome(Some(400)), Outcome::Refused);
}

/// Item 8: a panic's crash record (written without the queue) is masked and queued by the sender, under the consent.
#[test]
fn a_crash_record_is_masked_and_queued_by_the_sender() {
    let dir = temp("crash");
    choose(&dir, &on_told());
    let crash = Crash {
        at: crate::now_utc_iso(),
        at_ms: now_ms(),
        role: "window".into(),
        session: SESSION.into(),
        version: "0.3.13-dev.36".into(),
        env: PROD.into(),
        account: None,
        thread: "main".into(),
        place: "orbiters-desktop/src/window.rs:40:5".into(),
        message: PANIC_TEXT_WITHHELD.into(),
        frames: "1: orbiters_desktop::window::draw\n      at orbiters-desktop/src/window.rs:40:5\n".into(),
        trail: vec![("2026-12-02T10:00:00Z".into(), Severity::Info, "Mira Vale joined".into(), now_ms())],
        generation: spool::state(&dir).generation,
    };
    spool::write_crash(&dir, &serde_json::to_vec(&crash).unwrap()).unwrap();
    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Taken));
    let payload = &net.posted[0].1;
    assert_eq!(payload["errorType"], "panic");
    assert!(payload["message"].as_str().unwrap().contains(PANIC_TEXT_WITHHELD));
    assert_eq!(payload["browserInfo"]["trail"][0]["text"], "[name] joined");
    assert!(spool::crash_records(&dir).is_empty());
    // Turned off: crash records go with the rest.
    spool::write_crash(&dir, &serde_json::to_vec(&crash).unwrap()).unwrap();
    choose(&dir, &off());
    assert!(spool::crash_records(&dir).is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

/// Item 9: a run of another sign-in (a Windows sign-out without a restart) did not end badly; one of this sign-in did.
#[test]
fn a_sign_out_is_no_crash() {
    let before = Running { session: "old".into(), version: "1".into(), started: 1000, boot: 500, logon: Some("00000000000a1b2c".into()), alive: 0, memory_mb: None, left_mb: None, limit_mb: None, holders: None, installed: None, generation: 1, error: None, pid: 0 };
    assert!(ended_badly(&before, "new", Some(510), Some("00000000000a1b2c")));
    assert!(!ended_badly(&before, "new", Some(510), Some("00000000000ffff0")), "another sign-in");
    assert!(!ended_badly(&before, "new", Some(9000), Some("00000000000a1b2c")), "another start of the computer");
    assert!(!ended_badly(&before, "old", Some(510), Some("00000000000a1b2c")), "this very run");
    #[cfg(any(windows, target_os = "macos"))]
    assert!(logon_session().is_some_and(|l| l.len() == 16) && logon_session() == logon_session(), "the system says the sign-in");
}

/// macOS's word for a crash is the cause where the run left none, and a fact beside one it left.
#[cfg(target_os = "macos")]
#[test]
fn a_macs_crash_is_the_cause_where_nothing_else_is_known() {
    let of = |known, crash: Option<&str>| with_mac_crash(raw(Severity::Warn, Kind::Log, "unclean-exit".into(), ended::UNKNOWN.into(), "facts".into()), known, crash.map(Into::into));
    let crash = "EXC_BAD_ACCESS (SIGSEGV) in AppKit at +0x10";
    assert_eq!(of(false, Some(crash)).message, format!("The previous run of the app crashed: {crash}."));
    let beside = of(true, Some(crash));
    assert!(beside.message == ended::UNKNOWN && beside.stack.ends_with(crash));
    let none = of(false, None);
    assert!(none.message == ended::UNKNOWN && none.stack == "facts · macOS recorded no crash of it");
}

#[test]
fn only_the_graphics_and_window_crates_errors_are_taken() {
    for target in ["wgpu_core::device::resource", "wgpu_hal::dx12::device", "naga::front::wgsl", "egui_wgpu::renderer", "winit::platform_impl::windows"] {
        assert!(reported_target(target), "{target}");
    }
    for target in [
        "wgpu_hal::auxil::dxgi::exception",
        "wgpu_hal::vulkan::instance",
        "ureq::unversioned",
        "rustls::conn",
        "mdns_sd::service_daemon",
        "tokio::runtime",
        "cpal::host::wasapi",
    ] {
        assert!(!reported_target(target), "{target}");
    }
}

/// Production 59868, 59869: one full memory, two reports.
#[test]
fn a_full_memory_is_no_report_of_the_graphics_crates() {
    assert!(beside_only("wgpu::backend::wgpu_core: Shader translation error for stage ShaderStages(VERTEX | FRAGMENT): Not enough memory resources are available to complete this operation. (0x8007000E)"));
    // 60032, 60033: the window's surface, refused for a moment and made again.
    assert!(beside_only("wgpu_core::device::resource: surface configuration failed: no memory for the window's pictures (0x8007000E)"));
    assert!(beside_only("wgpu::backend::wgpu_core: Please report it to https://github.com/gfx-rs/wgpu"));
    assert!(!beside_only("wgpu::backend::wgpu_core: Shader translation error for stage ShaderStages(VERTEX | FRAGMENT): FXC D3DCompile error (0x80004005)"));
}

#[test]
fn a_lost_reply_keeps_one_delivery_even_after_restart() {
    let dir = temp("lost-reply");
    choose(&dir, &on_told());
    queue(&dir, "same warning", Severity::Warn);
    let id = spool::read(&dir)[0].id.clone();
    let mut net = FakeNet::default();
    net.answers.push_back(send::Answer::default());
    let clock = Instant::now();
    assert_eq!(sender(&dir).turn(1000, clock, &system(), &mut net), Turn::Sent(Outcome::Unreachable));
    assert_eq!(sender(&dir).turn(1031, clock + Duration::from_secs(31), &system(), &mut net), Turn::Sent(Outcome::Taken));
    assert!(spool::read(&dir).is_empty());
    assert_eq!(net.posted.len(), 2);
    for (_, body, credential) in net.posted {
        assert_eq!(body["deliveryId"], id);
        assert!(credential.is_none());
    }
    let fresh = waiting_in(&dir, "same warning", Severity::Warn, PROD, None);
    assert_ne!(send::payload(&fresh, &system())["deliveryId"], id);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_send_carries_the_contract_s_fields() {
    let dir = temp("payload");
    choose(&dir, &on_told());
    let report = waiting_in(&dir, "could not reach Orbiters for Mira Vale", Severity::Error, PROD, None);
    let payload = send::payload(&report, &system());
    let mut fields: Vec<&str> = payload.as_object().unwrap().keys().map(String::as_str).collect();
    fields.sort();
    assert_eq!(fields, ["browserInfo", "deliveryId", "errorType", "message", "severity", "stackTrace", "tool", "userAgent"]);
    let mut keys: Vec<&str> = payload["browserInfo"].as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["channel", "kind", "os", "platform", "session", "toolVersion", "trail"]);
    // In VR, the models too: of the run of SteamVR the report was made in.
    let models = super::vr_models::VrModels::of("Valve", "Index", &["Knuckles Left".into(), "LHR-0A1B2C3D".into()], Some("SteamVR tracking"));
    let in_vr = System { vr: Some(super::vr_models::Session::begun(models)), ..system() };
    assert_eq!(
        send::payload(&report, &in_vr)["browserInfo"]["vr"],
        serde_json::json!({"maker": "Valve", "headset": "Index", "controllers": "Knuckles Left, other", "chain": "SteamVR tracking"})
    );
    assert_eq!(payload["tool"], "N4N0");
    assert!(!payload.to_string().contains("generation") && !payload.to_string().contains("\"env\""), "what binds it stays here");
    assert!(!payload["message"].as_str().unwrap().contains("Mira"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn names_known_now_are_masked_by_name() {
    let identity = Identity { names: vec!["Kitsune Ren".into(), "ab".into(), "user".into()], ..Default::default() };
    let masker = Masker::new(&identity);
    assert_eq!(masker.mask("Kitsune Ren and kitsune_ren are online"), "[name] and [name] are online");
    assert_eq!(masker.mask("ab cd user"), "ab cd user", "too short, or a common word");
    assert_eq!(masker.mask("Kitsune Renard"), "Kitsune Renard", "whole words only");
}

/// What reaches the server: `POST /bugs`, JSON, the member's credential as every signed-in call sends it, and `Retry-After` read.
#[test]
fn a_report_is_posted_with_the_credential_and_retry_after_is_read() {
    use std::io::{BufRead as _, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for (n, stream) in listener.incoming().take(2).enumerate() {
            let mut stream = stream.unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0usize);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let answer = if n == 0 { "201 Created\r\nContent-Length: 0" } else { "429 Too Many Requests\r\nRetry-After: 75\r\nContent-Length: 0" };
            stream.write_all(format!("HTTP/1.1 {answer}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            seen.push((head, String::from_utf8(body).unwrap()));
        }
        seen
    });
    let dir = temp("post");
    choose(&dir, &on_told());
    let api = crate::account::Api::at(&base);
    let payload = send::payload(&waiting_in(&dir, "a problem", Severity::Warn, PROD, None), &system());
    assert_eq!(send::post_to(&api, Some("orbit-0123456789abcdef"), &payload), send::Answer { status: Some(201), retry_after: None });
    assert_eq!(send::post_to(&api, None, &payload), send::Answer { status: Some(429), retry_after: Some(75) });
    let seen = server.join().unwrap();
    assert!(seen[0].0.starts_with("POST /bugs HTTP/1.1"), "{}", seen[0].0);
    let header = |n: usize| seen[n].0.lines().find(|l| l.to_ascii_lowercase().starts_with("authorization:")).map(str::to_string);
    assert_eq!(header(0).as_deref(), Some("authorization: Bearer orbit-0123456789abcdef"));
    assert!(header(1).is_none());
    let body: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(body, payload);
    std::fs::remove_dir_all(&dir).ok();
}

/// Info-level lines and milestones are never uploaded on their own; they stay in the bounded recent-history ring
/// (last 60 lines / last 10 minutes, redacted, with relative times) and travel with subsequent warnings or errors.
#[test]
fn info_lines_are_never_uploaded_and_errors_carry_the_bounded_redacted_trail() {
    let dir = temp("info-trail");
    choose(&dir, &on_told());
    let mut c = collector(&dir);
    let base_ms = now_ms();

    // 1. Standalone INFO reports (log or event) are never queued by the collector.
    assert!(!seen(&mut c).report(raw(Severity::Info, Kind::Event, "event".into(), "VRChat: started".into(), "service · event".into()), 0).unwrap());
    assert!(!seen(&mut c).report(raw(Severity::Info, Kind::Log, "orbiters_desktop::x".into(), "Orbiters sign-in: signed in".into(), "service · x".into()), 0).unwrap());
    assert!(spool::read(&dir).is_empty());

    // Even an INFO report already sitting in the spool from an older build is dropped by the sender and never uploaded.
    queue(&dir, "VRChat OSC: avatar parameters arriving", Severity::Info);
    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Nothing);
    assert!(net.posted.is_empty());
    assert!(spool::read(&dir).is_empty());

    // 2. Old trail lines (> 10 minutes before the error) and lines beyond TRAIL_MAX (60) are pruned.
    keep_line(&mut c, TrailLine { at: "2026-12-02T09:40:00Z".into(), level: Severity::Info, text: "too old".into(), offset_ms: None, at_ms: base_ms.saturating_sub(TRAIL_WINDOW_MS + 60_000) });
    for i in 0..(TRAIL_MAX + 15) {
        let t_ms = base_ms + (i as u64) * 100;
        let text = if i == TRAIL_MAX + 14 {
            "event: Orbiters sign-in: signed in as Mira Vale with token=secret-value".to_string()
        } else {
            format!("event: step {i}")
        };
        keep_line(&mut c, TrailLine { at: crate::now_utc_iso(), level: Severity::Info, text, offset_ms: None, at_ms: t_ms });
    }
    let mut err = raw(Severity::Error, Kind::Log, "orbiters_desktop::x".into(), "upload failed: HTTP 503".into(), "service · x:12".into());
    err.at_ms = base_ms + ((TRAIL_MAX + 15) as u64) * 100 + 2500;
    assert!(seen(&mut c).report(err, 0).unwrap());

    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(2000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Taken));
    assert_eq!(net.posted.len(), 1);
    let payload = &net.posted[0].1;
    assert_eq!(payload["severity"], "ERROR");
    let trail = payload["browserInfo"]["trail"].as_array().unwrap();
    assert_eq!(trail.len(), TRAIL_MAX);
    assert!(!trail.iter().any(|l| l["text"].as_str().unwrap().contains("too old")));
    assert_eq!(trail[0]["text"], "event: step 15");
    let last = trail.last().unwrap();
    let last_text = last["text"].as_str().unwrap();
    assert!(last_text.contains("Orbiters sign-in: signed in"), "{last_text}");
    assert!(!last_text.contains("Mira Vale") && !last_text.contains("secret-value"), "redaction still applies: {last_text}");
    assert_eq!(last["level"], "INFO");
    let offset_ms = last["offsetMs"].as_i64().unwrap();
    assert!(offset_ms < 0 && offset_ms >= -3000, "expected relative offsetMs around -2600ms, got {offset_ms}");
    std::fs::remove_dir_all(&dir).ok();
}

fn read_mark(dir: &Path) -> Option<Running> {
    serde_json::from_slice(&std::fs::read(dir.join("service-running.json")).ok()?).ok()
}

/// Astra 1214 #1: off, then a minute of the run (a heartbeat), then on, then the process ends abruptly before its next
/// heartbeat, then a restart: the report holds nothing of while it was off (no memory, no sign of life, no line), and while
/// off the run leaves no mark at all.
#[test]
fn a_report_holds_nothing_of_before_diagnostics_were_turned_on() {
    let dir = temp("consent-mark");
    let off = spool::apply(&dir, false, true, 1_000_000).unwrap();
    let cell = Mutex::new(Some(Run::new(dir.clone(), SESSION.into(), Some(500), None)));
    cell.locked().as_mut().unwrap().follow(off, 1_000);
    assert!(read_mark(&dir).is_none(), "off: no mark");
    assert!(beat(&cell, 1_060, || Some(812)));
    assert!(read_mark(&dir).is_none(), "off: no sign of life written");
    // Turned on at 1 100 s; the process ends before its next heartbeat.
    let on = spool::apply(&dir, true, true, 1_100_000).unwrap();
    cell.locked().as_mut().unwrap().follow(on, 1_100);
    let before = read_mark(&dir).expect("on: a mark");
    assert_eq!((before.started, before.alive, before.memory_mb, before.generation), (1_100, 0, None, on.generation));
    drop(cell);
    // The restart: the lines of the log after the consent's marker, one from while off before it.
    let log = vec![
        "1970-01-01T00:17:30Z info service while off".to_string(),
        format!("1970-01-01T00:18:20Z info service {}", consent_marker(on.generation, SESSION)),
        "1970-01-01T00:18:21Z info service after it was turned on".to_string(),
    ];
    let lines = trail_after_marker(&log, &before, "", TRAIL_MAX);
    let raw = unclean_report(before, spool::state(&dir), None, None, lines, 1_200).expect("reported");
    assert!(!raw.stack.contains("812"), "{}", raw.stack);
    assert!(raw.stack.contains("it started 1 min 40 s before this start, no later sign of life"), "{}", raw.stack);
    let trail: Vec<&str> = raw.trail.as_ref().unwrap().iter().map(|l| l.text.as_str()).collect();
    assert_eq!(trail, ["service after it was turned on"]);
    // A mark of another generation (off and on again since) is never reported.
    let mut older = read_mark(&dir).unwrap();
    older.generation -= 1;
    assert!(unclean_report(older, spool::state(&dir), None, None, Vec::new(), 1_200).is_none());
    // Off now: nothing is reported, whatever the mark.
    let mark = read_mark(&dir).unwrap();
    spool::apply(&dir, false, true, 1_300_000).unwrap();
    assert!(unclean_report(mark, spool::state(&dir), None, None, Vec::new(), 1_300).is_none());
    std::fs::remove_dir_all(&dir).ok();
}

/// Turned off, the mark goes at once and a heartbeat under way does not bring it back; a quit's is never written again.
#[test]
fn turned_off_or_quit_the_mark_is_gone_for_good() {
    let dir = temp("consent-off");
    let on = spool::apply(&dir, true, true, 1_000_000).unwrap();
    let cell = Mutex::new(Some(Run::new(dir.clone(), SESSION.into(), Some(500), None)));
    cell.locked().as_mut().unwrap().follow(on, 1_000);
    assert!(beat(&cell, 1_060, || Some(5)));
    assert_eq!(read_mark(&dir).map(|m| (m.alive, m.memory_mb)), Some((1_060, Some(5))));
    let off = spool::apply(&dir, false, true, 1_070_000).unwrap();
    cell.locked().as_mut().unwrap().follow(off, 1_070);
    assert!(read_mark(&dir).is_none());
    assert!(beat(&cell, 1_120, || Some(6)));
    assert!(read_mark(&dir).is_none(), "off: the heartbeat writes nothing");
    // On again: a new mark from then.
    let again = spool::apply(&dir, true, true, 1_200_000).unwrap();
    cell.locked().as_mut().unwrap().follow(again, 1_200);
    assert_eq!(read_mark(&dir).map(|m| (m.started, m.alive, m.generation)), Some((1_200, 0, again.generation)));
    cell.locked().as_mut().unwrap().close();
    assert!(read_mark(&dir).is_none());
    assert!(!beat(&cell, 1_260, || Some(7)), "a quit's run beats no more");
    assert!(read_mark(&dir).is_none());
    std::fs::remove_dir_all(&dir).ok();
}


// Astra 1214, second look: consent by identity, off at once.

/// A run cell no test arms (the consent alone).
static NO_RUN: Mutex<Option<Run>> = Mutex::new(None);

/// How long a choice waits here for the queue's lock (2 s in the app).
const LOCK_WAIT: Duration = Duration::from_millis(50);

/// Waits for `f`, 10 s at the most.
fn eventually(what: &str, f: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn written_on(dir: &Path) -> Option<bool> {
    let state: spool::State = serde_json::from_slice(&std::fs::read(dir.join("reports-state.json")).ok()?).ok()?;
    Some(state.on)
}

/// A: the queue's lock held past a choice's wait for it during a turn off, then let go of, then a new warning offered: off at
/// once in this process and on disk, nothing queued, nothing sent, and what waited is deleted once the lock is free.
#[test]
fn a_turn_off_is_immediate_while_the_queue_s_lock_is_held() {
    let dir = temp("off-held");
    crate::diagnostics::choose(&dir, true, true, &NO_RUN, LOCK_WAIT);
    queue(&dir, "waiting before off", Severity::Warn);
    let mut c = collector(&dir);
    let held = spool::hold(&dir, Duration::ZERO).expect("the lock");
    let asked = Instant::now();
    crate::diagnostics::choose(&dir, false, true, &NO_RUN, LOCK_WAIT);
    assert!(asked.elapsed() >= LOCK_WAIT, "the shared state waited for the lock");
    assert!(!spool::state(&dir).on && spool::vetoed(&dir), "off at once, in this process and on disk");
    assert_eq!(written_on(&dir), Some(true), "the shared state is not written yet");
    assert!(!seen(&mut c).report(raw(Severity::Error, Kind::Log, "x".into(), "while the lock is held".into(), String::new()), 0).unwrap());
    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Off);
    drop(held);
    eventually("the turn off is written once the lock is free", || written_on(&dir) == Some(false));
    assert!(!dir.join("reports.jsonl").exists(), "what waited is deleted");
    assert!(!seen(&mut c).report(raw(Severity::Warn, Kind::Log, "x".into(), "a new warning".into(), String::new()), 0).unwrap());
    assert!(spool::read(&dir).is_empty());
    assert_eq!(sender(&dir).turn(2000, Instant::now(), &system(), &mut net), Turn::Off);
    assert!(net.posted.is_empty(), "nothing sent");
    std::fs::remove_dir_all(&dir).ok();
}

/// A: a sender that posted while the person turned it off does not write the queue again (it reads the consent again under
/// its lock): a purge done meanwhile stays done, and nothing of what was sent is kept.
#[test]
fn a_sender_writes_nothing_back_after_a_turn_off() {
    let dir = temp("sender-recheck");
    choose(&dir, &on_told());
    queue(&dir, "sent as it was turned off", Severity::Warn);
    let purged = dir.clone();
    let mut net = FakeNet {
        on_post: Some(Box::new(move || {
            spool::revoke(&purged);
            std::fs::remove_file(purged.join("reports.jsonl")).unwrap();
        })),
        answers: VecDeque::from([send::Answer { status: Some(503), retry_after: None }]),
        ..FakeNet::default()
    };
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Failed));
    assert!(!dir.join("reports.jsonl").exists(), "the queue is not made again");
    assert!(!dir.join(spool::SENT).exists());
    spool::forget_revocation(&dir);
    std::fs::remove_dir_all(&dir).ok();
}

/// B: turned off, then the app is killed before the settings are saved, in either order of what reached the disk: the next
/// start is off; only the person's turn on lifts it, with a new consent, and only once that is written.
#[test]
fn a_turn_off_survives_a_kill_in_either_order() {
    let dir = temp("off-kill");
    crate::diagnostics::choose(&dir, true, true, &NO_RUN, LOCK_WAIT);
    let first = spool::state(&dir);
    assert!(first.on && enabled_in(&dir, true));
    // 1. Killed at once after the switch: the settings still say on, the shared state too (its lock was held).
    let held = spool::hold(&dir, Duration::ZERO).unwrap();
    crate::diagnostics::choose(&dir, false, true, &NO_RUN, LOCK_WAIT);
    spool::forget_revocation(&dir); // a new process
    assert_eq!(written_on(&dir), Some(true));
    assert!(!spool::state(&dir).on, "the kept turn off wins over the shared state");
    assert!(!enabled_in(&dir, true), "and over the settings");
    drop(held);
    eventually("written off", || written_on(&dir) == Some(false));
    // 2. Killed after the shared state was written, the settings unsaved, or the settings saved and nothing else: off.
    spool::forget_revocation(&dir);
    assert!(!spool::state(&dir).on && !enabled_in(&dir, true) && !enabled_in(&dir, false));
    // The person turns it on while the lock is held: off until the new consent is written, then on with a new id.
    // (The turn off written just now may still hold the lock for a moment.)
    let held = spool::hold(&dir, Duration::from_secs(10)).unwrap();
    crate::diagnostics::choose(&dir, true, true, &NO_RUN, LOCK_WAIT);
    assert!(!spool::state(&dir).on && spool::vetoed(&dir), "not on before it is written");
    drop(held);
    eventually("on once written", || spool::state(&dir).on);
    assert!(!spool::vetoed(&dir) && enabled_in(&dir, true));
    assert_ne!(spool::state(&dir).generation, first.generation);
    std::fs::remove_dir_all(&dir).ok();
}

/// F: a state that is missing or does not read makes a new random consent, and everything of before goes.
#[test]
fn a_lost_state_makes_a_new_random_consent_and_forgets_everything_of_before() {
    let dir = temp("lost-state");
    let first = spool::apply(&dir, true, true, now_ms()).unwrap().generation;
    let leave_everything = |dir: &Path| {
        let waiting = Waiting { generation: first, ..waiting_in(dir, "of before", Severity::Warn, PROD, None) };
        spool::write(dir, &[waiting]).unwrap();
        spool::write_crash(dir, b"{}").unwrap();
        for name in spool::RUN_FILES {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
    };
    let nothing_left = |dir: &Path| spool::read(dir).is_empty() && spool::crash_records(dir).is_empty() && spool::RUN_FILES.iter().all(|n| !dir.join(n).exists());
    leave_everything(&dir);
    std::fs::remove_file(dir.join("reports-state.json")).unwrap();
    let second = spool::apply(&dir, true, true, now_ms()).unwrap().generation;
    assert!(nothing_left(&dir));
    leave_everything(&dir);
    std::fs::write(dir.join("reports-state.json"), b"{\"generation\":").unwrap();
    let third = spool::apply(&dir, true, true, now_ms()).unwrap().generation;
    assert!(nothing_left(&dir));
    for (a, b) in [(first, second), (second, third), (first, third)] {
        assert!(a != b && a.abs_diff(b) > 1 << 64, "random, never a count: {a:x} {b:x}");
    }
    // Off and on again: a new one too.
    spool::apply(&dir, false, true, now_ms()).unwrap();
    assert_ne!(spool::apply(&dir, true, true, now_ms()).unwrap().generation, third);
    std::fs::remove_dir_all(&dir).ok();
}

/// C, Astra's example with fixed times: a capture logged at 12:00:30 while off, the clock set back 30 s, diagnostics turned on
/// at 12:00:05.500 on the corrected clock, an abrupt end at 12:00:35, a restart at 12:00:40. The report's trail is what the
/// run logged after its consent's marker, in the order of the file: not the 12:00:30 line, not an unrelated run's line of
/// the same minutes, not the window's, not the next run's.
#[test]
fn a_clock_set_back_brings_no_line_of_while_it_was_off() {
    const CONSENT: u128 = 0x5a17_0c1d_9e3b_44f2_8a61_0d7e_c2b9_1f03;
    let marker = consent_marker(CONSENT, SESSION);
    let older = consent_marker(0x77, SESSION);
    let log: Vec<String> = [
        "2026-12-12T11:59:58Z info service diagnostics: run 0123456789abcdef0123456789abcdef starts",
        &format!("2026-12-12T12:00:02Z info service {older}"),
        "2026-12-12T12:00:15Z info service an unrelated run's line",
        "2026-12-12T12:00:30Z info service event: capture saved while off",
        &format!("2026-12-12T12:00:05Z info service {marker}"),
        "2026-12-12T12:00:10Z warn window the window's line",
        "2026-12-12T12:00:12Z info service after the turn on",
        "2026-12-12T12:00:34Z warn service the last line before the end",
        "2026-12-12T12:00:40Z info service diagnostics: run fedcba9876543210fedcba9876543210 starts",
        "2026-12-12T12:00:41Z info service the next run's line",
    ]
    .iter()
    .map(|l| l.to_string())
    .collect();
    let started = time::OffsetDateTime::parse("2026-12-12T12:00:05Z", &time::format_description::well_known::Rfc3339).unwrap().unix_timestamp();
    let before = Running {
        session: SESSION.into(),
        version: "0.3.14-nightly.56".into(),
        started,
        boot: started - 3_600,
        logon: None,
        alive: 0,
        memory_mb: None,
        left_mb: None,
        limit_mb: None,
        holders: None,
        installed: None,
        generation: CONSENT,
        error: None,
        pid: 0,
    };
    const NEXT: &str = "fedcba9876543210fedcba9876543210";
    let lines = trail_after_marker(&log, &before, NEXT, TRAIL_MAX);
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["service after the turn on", "service the last line before the end"]);
    let state = spool::State { generation: CONSENT, on: true, told: true, since_ms: 0 };
    let raw = unclean_report(before.clone(), state, None, None, lines, started + 35).expect("reported");
    assert!(!raw.trail.unwrap().iter().any(|l| l.text.contains("while off") || l.text.contains("unrelated")));
    // No marker of its consent: no trail at all.
    let without: Vec<String> = log.iter().filter(|l| !l.contains(&marker)).cloned().collect();
    assert!(trail_after_marker(&without, &before, NEXT, TRAIL_MAX).is_empty());
    // The last lines only, up to the most.
    assert_eq!(trail_after_marker(&log, &before, NEXT, 1).len(), 1);
    // The app opened again while it ran: that start left at once, and what the run said after it is its trail too.
    let mut opened = log.clone();
    let at = opened.iter().position(|l| l.contains("the last line before the end")).unwrap();
    opened.insert(at, "2026-12-12T12:00:20Z info service diagnostics: run 00000000000000000000000000000abc starts".into());
    let texts: Vec<String> = trail_after_marker(&opened, &before, NEXT, TRAIL_MAX).into_iter().map(|l| l.text).collect();
    assert_eq!(texts, ["service after the turn on", "service the app was started again", "service the last line before the end"]);
}

fn crash_of(generation: u128) -> Crash {
    Crash {
        at: crate::now_utc_iso(),
        at_ms: now_ms(),
        role: "service".into(),
        session: SESSION.into(),
        version: "0.3.14-nightly.56".into(),
        env: PROD.into(),
        account: None,
        thread: "main".into(),
        place: "orbiters-desktop/src/service.rs:10:5".into(),
        message: PANIC_TEXT_WITHHELD.into(),
        frames: String::new(),
        trail: Vec::new(),
        generation,
    }
}

/// D: a panic is collected under the consent its hook took at its start; turned off (or off and on) while its backtrace was
/// made, or with the queue's lock held by a turn off, nothing is written; a record of another consent is never read.
#[test]
fn a_panic_is_kept_only_under_the_consent_it_began_in() {
    let dir = temp("panic-consent");
    let began = spool::apply(&dir, true, true, now_ms()).unwrap().generation;
    let bytes = |g: u128| serde_json::to_vec(&crash_of(g)).unwrap();
    // Off and on again while its backtrace was made.
    spool::apply(&dir, false, true, now_ms()).unwrap();
    let now = spool::apply(&dir, true, true, now_ms()).unwrap().generation;
    assert!(!spool::write_crash_under(&dir, began, &bytes(began)).unwrap());
    // A turn off under way holds the lock: dropped, not waited for.
    let held = spool::hold(&dir, Duration::ZERO).unwrap();
    let asked = Instant::now();
    assert!(!spool::write_crash_under(&dir, now, &bytes(now)).unwrap());
    assert!(asked.elapsed() < Duration::from_millis(500));
    drop(held);
    // Off in this process only (the shared state not yet written): nothing.
    spool::revoke(&dir);
    assert!(!spool::write_crash_under(&dir, now, &bytes(now)).unwrap());
    spool::forget_revocation(&dir);
    assert!(spool::crash_records(&dir).is_empty());
    // Both read paths: another consent's record (left by a hook of before) is not read; its own is.
    spool::write_crash(&dir, &bytes(began)).unwrap();
    assert!(ended::panic_of(&dir, SESSION, now).is_none());
    let mut net = FakeNet::default();
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Nothing);
    assert!(net.posted.is_empty() && spool::crash_records(&dir).is_empty());
    assert!(spool::write_crash_under(&dir, now, &bytes(now)).unwrap());
    assert!(ended::panic_of(&dir, SESSION, now).is_some());
    assert!(ended::panic_of(&dir, SESSION, began).is_none());
    assert_eq!(sender(&dir).turn(1000, Instant::now(), &system(), &mut net), Turn::Sent(Outcome::Taken));
    std::fs::remove_dir_all(&dir).ok();
}

fn staged(dir: &Path) -> bool {
    dir.join("service-running.json.alive").exists()
}

/// E: a heartbeat takes its run and consent before it samples, and publishes only if that very consent still holds under
/// the lock; turned off before sampling, turned off and on before publishing, or quit: no sign of life of before, nothing
/// left beside the mark.
#[test]
fn a_heartbeat_publishes_only_under_the_consent_it_began_in() {
    let dir = temp("beat-barriers");
    let on = spool::apply(&dir, true, true, 1_000_000).unwrap();
    let cell = Mutex::new(Some(Run::new(dir.clone(), SESSION.into(), Some(500), None)));
    cell.locked().as_mut().unwrap().follow(on, 1_000);
    // Turned off before its memory is sampled.
    let alive = beat_with(
        &cell,
        1_060,
        || {
            let off = spool::apply(&dir, false, true, 1_050_000).unwrap();
            cell.locked().as_mut().unwrap().follow(off, 1_050);
            Some(900)
        },
        || {},
    );
    assert!(alive && read_mark(&dir).is_none() && !staged(&dir), "off: no mark, nothing beside it");
    // On; turned off and on again before it publishes: the new consent's mark, as it is.
    let on = spool::apply(&dir, true, true, 1_100_000).unwrap();
    cell.locked().as_mut().unwrap().follow(on, 1_100);
    let again = beat_with(
        &cell,
        1_160,
        || Some(901),
        || {
            assert!(staged(&dir));
            spool::apply(&dir, false, true, 1_150_000).unwrap();
            let on = spool::apply(&dir, true, true, 1_151_000).unwrap();
            cell.locked().as_mut().unwrap().follow(on, 1_151);
        },
    );
    let mark = read_mark(&dir).unwrap();
    assert!(again && !staged(&dir));
    assert_eq!((mark.started, mark.alive, mark.memory_mb, mark.generation), (1_151, 0, None, spool::state(&dir).generation));
    // Off in this process only, before it publishes (the run not yet told): not published.
    let before = read_mark(&dir).unwrap();
    beat_with(&cell, 1_200, || Some(902), || spool::revoke(&dir));
    spool::forget_revocation(&dir);
    assert_eq!(read_mark(&dir).map(|m| m.alive), Some(before.alive));
    assert!(!staged(&dir));
    // The same consent all through: published.
    assert!(beat(&cell, 1_260, || Some(903)));
    assert_eq!(read_mark(&dir).map(|m| (m.alive, m.memory_mb)), Some((1_260, Some(903))));
    // Quit before it publishes: nothing written, nothing left.
    let over = beat_with(&cell, 1_320, || Some(904), || cell.locked().as_mut().unwrap().close());
    assert!(!over && read_mark(&dir).is_none() && !staged(&dir));
    std::fs::remove_dir_all(&dir).ok();
}

/// C: a note made before the collector saw the consent it holds is not kept, whatever its time says.
#[test]
fn what_was_made_before_the_consent_was_seen_is_not_kept() {
    let dir = temp("made-before");
    choose(&dir, &on_told());
    let mut c = collector(&dir);
    c.consent();
    let made_before = raw(Severity::Warn, Kind::Log, "x".into(), "made before the turn on".into(), String::new());
    let line_before = Instant::now();
    choose(&dir, &off());
    choose(&dir, &on_told());
    let mut late = made_before.clone();
    late.at_ms = now_ms() + 60_000;
    assert!(!seen(&mut c).report(late, 0).unwrap(), "its time says later; it was made before");
    c.line(line("a line made before"), line_before);
    assert!(seen(&mut c).report(raw(Severity::Warn, Kind::Log, "x".into(), "after".into(), String::new()), 0).unwrap());
    let queued = spool::read(&dir);
    assert_eq!(queued.len(), 1);
    assert!(queued[0].trail.is_empty(), "{:?}", queued[0].trail);
    std::fs::remove_dir_all(&dir).ok();
}

/// Nobody's trial is a member's problem.
#[test]
fn a_sandbox_reports_nothing() {
    assert_eq!(super::release_mode(false), Some(Mode::Release));
    assert_eq!(super::release_mode(true), None);
}
