use super::*;

/// What [`crate::log_warn!`] puts in the file for a line, through the macro's own expansion.
macro_rules! kept {
    (@bind $text:literal [$(($($name:ident)? , $bound:ident))*] []) => {{
        #[allow(unused_imports)]
        use crate::app_log::{ByError as _, ByNothing as _, ByPlain as _};
        // (The whole line still formats: the same arguments.)
        let whole = format!($text $(, $($name =)? $bound)*);
        assert!(!whole.is_empty());
        Site::new("orbiters_desktop::controller::shares", 12, $text).words(&[$((concat!($(stringify!($name))?), (&&&Arg($bound)).shown())),*])
    }};
    (@bind $text:literal [$($done:tt)*] [$name:ident = $value:expr $(, $($rest:tt)*)?]) => {
        match &$value { bound => kept!(@bind $text [$($done)* ($name , bound)] [$($($rest)*)?]) }
    };
    (@bind $text:literal [$($done:tt)*] [$value:expr $(, $($rest:tt)*)?]) => {
        match &$value { bound => kept!(@bind $text [$($done)* (, bound)] [$($($rest)*)?]) }
    };
    ($text:literal $(, $($values:tt)*)?) => { kept!(@bind $text [] [$($($values)*)?]) };
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("orbiters-app-log-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn at(text: &str) -> time::OffsetDateTime {
    time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).unwrap()
}

/// 59572: a reason of the source's own that begins as an id does (`not_…`: a VRChat notification) was hidden as one. An id itself stays hidden.
#[test]
fn a_reason_of_ours_that_looks_like_an_id_is_said() {
    let failed = Fault { what: "file_in_use", code: Some(32) };
    assert!(kept!("sign-in start failed ({kind})", kind = Word("not_found")).ends_with("(not found)"));
    assert!(kept!("not read: {e}", e = failed).ends_with("not read: file in use 32"));
    assert!(kept!("start: {stage}", stage = Word("first_frame")).ends_with("first_frame"), "any other word as it is");
    let id = String::from("not_0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0");
    let line = Site::new("orbiters_desktop::x", 1, "asked {id}").words(&[("id", id)]);
    assert!(line.ends_with("asked not_…") || line.ends_with("asked …"), "{line}");
}

/// XCT-27: what is never in the log, through the lines the app writes. Every value here is what one of its lines holds.
#[test]
fn a_line_holds_no_name_no_token_no_id_no_path_and_no_text() {
    let name = String::from("Mira Vale");
    let friend: &str = "someone's friend";
    let world = Some(String::from("The Great Pug"));
    let token = String::from("authcookie_0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0");
    let url = String::from("https://api.vrchat.cloud/api/1/users/usr_0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0?apiKey=JlE5Jldo5Jibnk5O5hTx6XVqsJu4WJ26");
    let log_line = String::from("2026.11.25 21:24:42 Debug      -  [Behaviour] OnPlayerJoined Mira Vale");
    let chat = String::from("meet me at the usual place");
    let error = anyhow::anyhow!("{name} is not in {}", world.as_ref().unwrap()).context(format!("asking {url}"));
    let io = std::io::Error::from_raw_os_error(5);
    let io_text = std::io::Error::other(format!("{name} could not be read"));
    let home = orbiters_home::home_dir().unwrap().join("Documents").join("My secret project").join("notes.txt");
    let session = crate::paths::documents_root().join("Sessions").join("The Great Pug 2026-11-25").join("frames.bin");
    let lines = [
        kept!("could not invite {name}: {e:#}", name = name, e = error),
        kept!("{} and {} in {:?}", name, friend, world),
        kept!("signing in with {}: {io}", token, io = io),
        kept!("{}: {}", url, io_text),
        kept!("VRChat said: {log_line}", log_line = log_line),
        kept!("not sent: {chat:?}", chat = chat),
        kept!("{} could not be read: {}", home.display(), io),
        kept!("{:?} could not be read: {}", session, io),
        kept!("{} and {}", name.as_str(), format!("{token}")),
        // Only captured: nothing of it is known here.
        Site::new("orbiters_core::shares", 1, "{name} left {world:?}").words(&[]),
    ];
    for line in &lines {
        for never in ["Mira", "Vale", "friend", "Pug", "authcookie", "0f1e2d3c", "usr_", "apiKey", "JlE5", "OnPlayerJoined", "Behaviour", "usual place", "secret", "notes", "Documents", "Sessions", "vrchat.cloud"] {
            assert!(!line.contains(never), "{never} in {line}");
        }
        if let Some(user) = orbiters_home::home_dir().and_then(|h| h.file_name().map(|n| n.to_string_lossy().into_owned())) {
            assert!(!line.contains(&user), "{line}");
        }
    }
    // What they do hold.
    assert_eq!(lines[0], "controller::shares:12 could not invite …: an error of words alone");
    assert_eq!(lines[2], "controller::shares:12 signing in with …: PermissionDenied (os 5)".replace("PermissionDenied (os 5)", &io.plain()));
    assert_eq!(lines[3], "controller::shares:12 …: Other");
    assert!(lines[6].starts_with("controller::shares:12 ~/….txt could not be read: "), "{}", lines[6]);
    assert!(lines[7].starts_with("controller::shares:12 <documents>/….bin could not be read: "), "{}", lines[7]);
    assert_eq!(lines[9], "core::shares:1 … left …");
}

#[test]
fn a_line_says_kinds_codes_counts_and_the_app_s_own_files() {
    let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
    assert_eq!(kept!("{n} of {} in {:?}, {{braces}}: {e}", 7, Duration::from_millis(1500), n = 3u8, e = refused), "controller::shares:12 3 of 7 in 1.5s, {braces}: ConnectionRefused");
    assert_eq!(kept!("answered {}", ureq::Error::StatusCode(429)), "controller::shares:12 answered HTTP 429");
    let caused = anyhow::Error::from(ureq::Error::StatusCode(500)).context("asking for someone's picture");
    assert_eq!(kept!("{e:#}", e = caused), "controller::shares:12 HTTP 500");
    let json = serde_json::from_str::<u8>("\"Mira\"").unwrap_err();
    assert_eq!(kept!("{}", json), "controller::shares:12 JSON: Data at 1:6");
    assert_eq!(kept!("{}", Word("the picture")), "controller::shares:12 the picture");
    assert_eq!(kept!("{:?}", Some(4)), "controller::shares:12 4");
    assert_eq!(kept!("{}", crate::paths::config_dir().join("settings.json").display()), "controller::shares:12 <settings>/settings.json");
    assert_eq!(kept!("{}", crate::paths::config_dir().join("pictures").join("usr_1234").join("x.json").display()), "controller::shares:12 <settings>/pictures/….json");
    assert_eq!(kept!("{}", crate::paths::config_dir().join(format!("usr_{}.json", 1234)).display()), "controller::shares:12 <settings>/….json");
    assert_eq!(kept!("{}", crate::paths::config_dir().join("sampleworld.json").display()), "controller::shares:12 <settings>/….json");
    let private_extension = crate::paths::config_dir().join("report.alpha");
    assert_eq!(kept!("{}", private_extension.display()), "controller::shares:12 <settings>/…");
    // An error of a type nobody knows here says its type, and the kinds of its causes.
    #[derive(Debug)]
    struct Odd(std::io::Error);
    impl fmt::Display for Odd {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Mira Vale's computer said no")
        }
    }
    impl std::error::Error for Odd {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }
    let odd = kept!("{}", Odd(std::io::ErrorKind::TimedOut.into()));
    assert!(odd.ends_with("Odd: TimedOut") && !odd.contains("Mira"), "{odd}");
}

/// Batch 1209: errors built of words alone, and Orbiters' typed refusals, said "an error of words alone". A [`Fault`] and
/// those refusals now say their kind and code, and never their words (the person's name, the server's sentence).
#[test]
fn faults_and_orbiters_refusals_say_their_kind_never_their_words() {
    let shown = fault("HTTP status", Some(503), "Mira Vale's server said 503");
    assert_eq!(shown.to_string(), "Mira Vale's server said 503", "a person reads the words of before");
    assert_eq!(kept!("{e:#}", e = shown), "controller::shares:12 HTTP status 503");
    assert_eq!(fault_of(&shown), Some(Fault { what: "HTTP status", code: Some(503) }));
    let wrapped = fault("no keyframe", None, "Mira's session").context("Mira's capture");
    assert_eq!(kept!("{e:#}", e = wrapped), "controller::shares:12 no keyframe");
    let limited: anyhow::Error = crate::shares::RateLimited { retry_after_s: 30, message: "Mira, slow down".into() }.into();
    assert_eq!(kept!("{e:#}", e = limited), "controller::shares:12 HTTP 429 rate limited, again in 30 s");
    let refused: anyhow::Error = crate::community::Refused { status: 403, code: Some("not_member".into()), message: "Mira is not in".into() }.into();
    assert_eq!(kept!("{e:#}", e = refused), "controller::shares:12 HTTP 403 not member");
    let store: anyhow::Error = crate::keystore::StoreError::Locked("Mira's keyring".into()).into();
    assert_eq!(kept!("{e:#}", e = store), "controller::shares:12 key store: locked");
}

/// 60213, 60165: what the source itself says of a failure reaches the log, and what was put into its words does not.
#[test]
fn a_reason_is_read_by_the_source_s_words_and_the_codes_only() {
    let bare = |empty: bool| -> anyhow::Result<()> {
        anyhow::ensure!(!empty, "The avatar is marked EditorOnly");
        Ok(())
    };
    assert_eq!(kept!("{e:#}", e = readable(bare(true).unwrap_err())), "controller::shares:12 The avatar is marked EditorOnly");
    let named = String::from("Mira's Fox");
    assert_eq!(kept!("{e:#}", e = readable(anyhow::anyhow!("No visible meshes: {named}"))), "controller::shares:12 an error of words alone");
    let io = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::TimedOut)).context("reading it");
    assert_eq!(kept!("{e:#}", e = readable(io)), "controller::shares:12 TimedOut", "its kind says more");
    let reason = |words| Reason { words, phrases: &["CreateTexture2D", "device was lost"] }.plain();
    assert_eq!(reason("CreateTexture2D: Mira's words 77 (0x887A0005)"), "CreateTexture2D 0x887A0005");
    assert_eq!(reason("Mira: SteamVR overlay error 23"), "other words 23");
}

/// The second look, on what a mistake in a line's making would let through.
#[test]
fn what_looks_like_a_secret_or_a_person_s_is_taken_out() {
    let home = orbiters_home::home_dir().unwrap().to_string_lossy().into_owned();
    for (from, to) in [
        ("Authorization: Bearer abc.def", "Authorization: Bearer …"),
        ("token: s3cr3t and more", "token: … and more"),
        ("auth=authcookie_11112222-3333", "auth=…"),
        ("for usr_11112222-3333-4444-5555-666677778888, in wrld_11112222:123~private(usr_1)", "for …, in …(…)"),
        ("signed eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.x", "signed …"),
        ("GET https://me:pass@orbiters.cc/api/x?token=1#y failed", "GET https://orbiters.cc/… failed"),
        ("(http://127.0.0.1:4100)", "(http://127.0.0.1:4100)"),
        ("wrote to mira.vale@example.com", "wrote to …"),
        ("key 0123456789abcdef0123456789abcdef", "key …"),
        (r"D:\Users\Mira Vale\AppData\x.json is gone", r"~\AppData\x.json is gone"),
        ("/home/mira/x.json: 3 of 4", "~/x.json: 3 of 4"),
        ("then 2026.11.25 21:24:42 Log - [Network] joined The Great Pug", "then (a line of VRChat's log)"),
        ("nothing of that: 3 times in 4.5s at shares.rs:120 (os 5)", "nothing of that: 3 times in 4.5s at shares.rs:120 (os 5)"),
        ("pictures were cannot_found_here, e=5", "pictures were cannot_found_here, e=5"),
    ] {
        assert_eq!(redacted(from), to, "{from}");
    }
    let mine = redacted(&format!("{home}\\x and {} and {}", home.to_uppercase(), home.replace('\\', "/")));
    assert!(!mine.to_lowercase().contains(&home.to_lowercase()) && mine.starts_with('~'), "{mine}");
}

#[test]
fn the_files_are_set_aside_and_never_more_than_five_of_two_megabytes_and_fourteen_days() {
    let dir = temp("files");
    let line = |day: &str, n: usize| format!("{day}T10:00:00Z warn window x {n} {}\n", "y".repeat(200));
    let batch: String = (0..3000).map(|n| line("2026-11-01", n)).collect();
    for _ in 0..20 {
        write(&dir, &batch, at("2026-11-01T10:00:00Z")).unwrap();
    }
    let sizes: Vec<u64> = (0..FILES).map(|n| std::fs::metadata(file(&dir, n)).unwrap().len()).collect();
    assert!(sizes.iter().all(|s| *s <= LARGEST), "{sizes:?}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "log")).count(), FILES);
    // A day on it is the same file; the third day begins another.
    write(&dir, &line("2026-11-02", 1), at("2026-11-02T10:00:00Z")).unwrap();
    assert!(std::fs::metadata(file(&dir, 0)).unwrap().len() > 1000, "the same file");
    write(&dir, &line("2026-11-03", 1), at("2026-11-03T10:00:00Z")).unwrap();
    assert!(std::fs::read_to_string(file(&dir, 0)).unwrap().starts_with("2026-11-03"));
    // Two weeks after, nothing of the first days is left.
    write(&dir, &line("2026-11-15", 1), at("2026-11-15T10:00:00Z")).unwrap();
    let left: Vec<String> = (0..FILES).filter_map(|n| std::fs::read_to_string(file(&dir, n)).ok()).map(|t| t[..10].to_string()).collect();
    assert_eq!(left, ["2026-11-15", "2026-11-03"]);
    // An idle writer still expires its active file without having to write a new line.
    expire_idle(&dir, at("2026-11-29T10:00:00Z")).unwrap();
    assert!((0..FILES).all(|n| !file(&dir, n).exists()));
    // What is no log of ours (cut by a power loss) does not stop it, and goes.
    std::fs::write(file(&dir, 0), [0; 64]).unwrap();
    write(&dir, &line("2026-11-15", 2), at("2026-11-15T10:00:00Z")).unwrap();
    assert!(std::fs::read_to_string(file(&dir, 0)).unwrap().starts_with("2026-11-15"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn several_processes_at_once_lose_no_line() {
    let dir = temp("together");
    let now = at("2026-11-25T10:00:00Z");
    std::thread::scope(|s| {
        for who in 0..4 {
            let dir = &dir;
            s.spawn(move || (0..50).for_each(|n| write(dir, &format!("2026-11-25T10:00:00Z info window {who} {n}\n"), now).unwrap()));
        }
    });
    let text = std::fs::read_to_string(file(&dir, 0)).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 200);
    lines.sort_unstable();
    lines.dedup();
    assert_eq!(lines.len(), 200, "whole lines, each once");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_line_goes_through_the_queue_to_the_file_and_nothing_is_made_before_the_first() {
    let logs = temp("queue");
    let sink = Sink::new(&logs, "window");
    assert!(sink.tx.get().is_none() && !logs.exists(), "no thread and no file while all is well");
    sink.send(Level::Info, "x:1 all is well");
    sink.send(Level::Warn, "x:2 not so well");
    sink.send(Level::Error, "x:3 not at all");
    sink.flush(Duration::from_secs(60));
    let text = std::fs::read_to_string(file(&folder(&logs), 0)).unwrap();
    let lines: Vec<&str> = text.lines().map(|l| &l[21..]).collect();
    assert_eq!(lines, ["info window x:1 all is well", "warn window x:2 not so well", "error window x:3 not at all"]);
    assert!(time::OffsetDateTime::parse(&text[..20], &time::format_description::well_known::Rfc3339).is_ok());
    // What a person copies: the errors and the warnings, the newest last, across the files.
    let now = at(&crate::now_utc_iso());
    let recent = (now - time::Duration::days(1)).format(&time::format_description::well_known::Rfc3339).unwrap();
    let expired = (now - time::Duration::days(DAYS)).format(&time::format_description::well_known::Rfc3339).unwrap();
    let older: String = (0..5).map(|n| format!("{recent} error overlay y:{n} before\n")).collect();
    std::fs::write(file(&folder(&logs), 1), older).unwrap();
    std::fs::write(file(&folder(&logs), 2), format!("{expired} error window z:1 expired\n")).unwrap();
    assert_eq!(last_errors_at(&logs, 20, now).len(), 7, "expired entries cannot be copied");
    let told: Vec<String> = last_errors(&logs, 4).iter().map(|l| l.rsplit_once(' ').unwrap().0[21..].to_string() + "|" + l.rsplit(' ').next().unwrap()).collect();
    assert_eq!(told, ["error overlay y:3|before", "error overlay y:4|before", "warn window x:2 not so|well", "error window x:3 not at|all"]);
    assert!(last_errors(&temp("none"), 4).is_empty());
    // A role that is no word of the source is not written.
    assert_eq!(Sink::new(&logs, "sampleworld").role, "app");
    std::fs::remove_dir_all(&logs).unwrap();
}

#[test]
fn what_is_said_again_and_again_is_counted() {
    let often = Site::new("x", 1, "x");
    assert_eq!((0..25).filter(|_| often.often(100).is_some()).count(), AN_HOUR as usize);
    assert_eq!(often.often(101).as_deref(), Some(" (15 more before)"));
    assert_eq!(often.often(102).as_deref(), Some(""));
    let mut kinds = BTreeMap::new();
    assert_eq!(count_failure(&mut kinds, "NotFound"), 1);
    assert_eq!(count_failure(&mut kinds, "NotFound"), 2);
    assert_eq!(count_failure(&mut kinds, "PermissionDenied"), 1);
    for n in 0..100 {
        count_failure(&mut kinds, &n.to_string());
    }
    assert_eq!(kinds.len(), 17);
    let said: Vec<(u64, String)> = (1..=1000).filter_map(|n| counted(n).map(|c| (n, c))).collect();
    assert_eq!(said, [(1, String::new()), (10, " (10 times)".into()), (100, " (100 times)".into()), (1000, " (1000 times)".into())]);
}

/// The macros compile with what `eprintln!` takes, and evaluate a value once.
#[test]
fn the_macros_take_what_eprintln_takes() {
    let calls = std::cell::Cell::new(0);
    let next = || {
        calls.set(calls.get() + 1);
        calls.get()
    };
    crate::log_info!("nothing more");
    crate::log_info!("{} and {name:>4} and {0:?}", next(), name = "a text",);
    let captured = 3;
    crate::log_info!("{captured}");
    assert_eq!(calls.get(), 1);
    let failed: Result<(), std::io::Error> = Err(std::io::ErrorKind::NotFound.into());
    failed.or_log("a file of a test could not be written");
    Ok::<(), std::io::Error>(()).or_log("nothing is said");
}

/// Production, 2026-12-02: Orbiters refusing the shared view's presence was logged as "an error of words alone", so nobody
/// could tell a VRChat account that is not linked from a broken server. Its status and code are kept; its message (words for
/// the person, which may name them) never is, nor a code that is not one of the contract's identifiers.
#[test]
fn orbiters_refusal_says_its_status_and_code_and_never_its_message() {
    use crate::account::ApiError;
    let refused = |code: Option<&str>| anyhow::Error::from(ApiError { status: 403, message: "Link Mira Vale's VRChat account".into(), code: code.map(str::to_string) });
    let e = refused(Some("not_linked"));
    assert_eq!(kept!("shared view presence: {e:#}", e = e), "controller::shares:12 shared view presence: HTTP 403 not linked");
    let e = refused(None).context("the presence");
    assert_eq!(kept!("shared view presence: {e:#}", e = e), "controller::shares:12 shared view presence: HTTP 403");
    let e = refused(Some("Mira Vale"));
    assert_eq!(kept!("shared view presence: {e:#}", e = e), "controller::shares:12 shared view presence: HTTP 403");
}

/// Production 12-17 and 12-21: "avatar favorites: not read: an error of words alone". VRChat's refusals say their kind and
/// status, never VRChat's words.
#[test]
fn vrchats_refusal_says_its_kind_and_never_its_words() {
    use crate::vrchat_api::Error;
    for (error, said) in [
        (Error::Unavailable, "VRChat: unavailable"),
        (Error::InvalidResponse, "VRChat: invalid response"),
        (Error::Refused(403, "Mira Vale may not".into()), "VRChat: HTTP 403"),
        (Error::RateLimited(std::time::Duration::from_secs(60)), "VRChat: rate limited, again in 60 s"),
    ] {
        let e = anyhow::Error::from(error);
        assert_eq!(kept!("avatar favorites: not read: {e:#}", e = e), format!("controller::shares:12 avatar favorites: not read: {said}"));
    }
}

/// Production 12-14 (issues cycle 3, item 2): "history: friends' places not kept: …". A value written inside the text
/// (`{e}`) is not one the macros were given, so the line keeps `…` in its place: the cause was lost. (A `macro_rules!` macro
/// cannot read the names out of its text, so the macros cannot take them by themselves.) Every value of every log line of
/// the app is given by name or in order, never only inside the text.
#[test]
fn every_value_of_a_log_line_is_given_to_the_macro() {
    use crate::source::{files, tokens, Kind};
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the crates' folder").to_path_buf();
    let mut lost = Vec::new();
    let mut lines = 0;
    for dir in std::fs::read_dir(&crates).expect("the crates' folder").flatten() {
        let src = dir.path().join("src");
        if !src.is_dir() {
            continue;
        }
        for file in files(&src) {
            let text = &file.text;
            let t = tokens(text);
            let at = |i: usize| t.get(i).map_or("", |k| &text[k.at.clone()]);
            for i in 0..t.len() {
                if !(matches!(at(i), "log_warn" | "log_error" | "log_info") && at(i + 1) == "!" && at(i + 2) == "(") {
                    continue;
                }
                let Some(literal) = t.get(i + 3).filter(|k| k.kind == Kind::Text).map(|k| &text[k.at.clone()]) else { continue };
                lines += 1;
                let inside = &literal[literal.find('"').map_or(0, |q| q + 1)..literal.rfind('"').unwrap_or(literal.len())];
                // The names given: `name = value` at the call's own depth.
                let (mut named, mut depth, mut j) = (Vec::new(), 1, i + 4);
                while depth > 0 && j < t.len() {
                    match at(j) {
                        "(" | "[" | "{" => depth += 1,
                        ")" | "]" | "}" => depth -= 1,
                        "," if depth == 1 && t.get(j + 1).is_some_and(|k| k.kind == Kind::Word) && at(j + 2) == "=" && at(j + 3) != "=" => named.push(at(j + 1)),
                        _ => {}
                    }
                    j += 1;
                }
                let plain = inside.replace("{{", "").replace("}}", "");
                for place in plain.split('{').skip(1) {
                    let name = place.split(['}', ':']).next().unwrap_or_default().trim();
                    if !name.is_empty() && !name.chars().all(|c| c.is_ascii_digit()) && !named.contains(&name) {
                        let line = text[..t[i].at.start].matches('\n').count() + 1;
                        lost.push(format!("{}:{line}: {{{name}}}", file.path.strip_prefix(&crates).unwrap_or(&file.path).display()));
                    }
                }
            }
        }
    }
    assert!(lines > 300, "only {lines} log lines read: the reading is broken");
    assert!(lost.is_empty(), "values written inside a log line's text, logged as `…` (give them as `name = name`):\n{}", lost.join("\n"));
}

/// The defect the test above finds, in the macros' own words: a value only inside the text is `…`.
#[test]
fn a_value_only_inside_the_text_is_lost_and_one_given_is_kept() {
    // ERROR_ACCESS_DENIED on Windows, EACCES on Unix.
    let code = if cfg!(windows) { 5 } else { 13 };
    let e = std::io::Error::from_raw_os_error(code);
    assert_eq!(kept!("places not kept: {e}"), "controller::shares:12 places not kept: …");
    assert_eq!(kept!("places not kept: {e}", e = e), format!("controller::shares:12 places not kept: PermissionDenied (os {code})"));
}
