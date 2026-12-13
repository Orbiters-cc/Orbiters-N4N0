//! What N4N0's assistant sends to Orbiters never holds a path of this computer (ASSISTANT-PATHS, 2026-12-01): "list my
//! photos" sent up to 12 full paths of the owner's pictures (their folders, the Windows user's name in them) to
//! `n4n0/assistant/turns`. Through the real request path: the controller as N4N0's host, N4N0's turn, its request to a
//! stand-in Orbiters on loopback (made-up pictures in the test's own temporary folders).
//! Every request it got is read as sent: no drive-letter path, no home folder, no Windows user name. The answer's card
//! still opens the picture here: the path is resolved on this computer, from the opaque reference the model had.

use super::*;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A stand-in Orbiters: each request's body as it arrived, answered with the next of `answers` (server-sent events).
/// Each request as it arrived: its request line and headers, then its body.
fn orbiters(answers: Vec<String>) -> (String, Arc<Mutex<Vec<(String, String)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    std::thread::spawn(move || {
        let mut answers = answers.into_iter();
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut length, mut line, mut head) = (0usize, String::new(), String::new());
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                if line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
                line.clear();
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            seen.lock().unwrap().push((head, String::from_utf8_lossy(&body).into_owned()));
            let mut stream = stream;
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"); // i18n: not shown
            let _ = stream.write_all(answers.next().unwrap_or_default().as_bytes());
        }
    });
    (base, bodies)
}

fn done(messages: Value, tool_calls: Value) -> String {
    format!("event: done\ndata: {}\n\n", json!({ "messages": messages, "tool_calls": tool_calls })) // i18n: not shown
}

/// What in `sent` is a path of this computer, its home folder or its user's name, if anything.
fn local_in(sent: &str) -> Option<String> {
    let chars: Vec<char> = sent.chars().collect();
    for i in 0..chars.len().saturating_sub(2) {
        let free = i == 0 || !chars[i - 1].is_ascii_alphanumeric();
        if free && chars[i].is_ascii_alphabetic() && chars[i + 1] == ':' && matches!(chars[i + 2], '\\' | '/') {
            return Some(format!("a drive-letter path: {}", chars[i..(i + 40).min(chars.len())].iter().collect::<String>()));
        }
    }
    if sent.contains(orbiters_core::paths::roots().unwrap().documents.to_string_lossy().as_ref()) {
        return Some("the test documents folder".into());
    }
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
    if home.len() > 3 {
        for form in [home.clone(), home.replace('\\', "\\\\"), home.replace('\\', "/")] {
            if sent.contains(&form) {
                return Some(format!("the home folder ({form})"));
            }
        }
    }
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    if user.chars().count() >= 3 {
        let found = sent.match_indices(&user).any(|(at, _)| {
            let before = sent[..at].chars().next_back();
            let after = sent[at + user.len()..].chars().next();
            before.is_none_or(|c| !c.is_alphanumeric()) && after.is_none_or(|c| !c.is_alphanumeric())
        });
        if found {
            return Some(format!("the Windows user's name ({user})"));
        }
    }
    None
}

#[test]
fn the_assistant_sends_no_path_of_this_computer() {
    let pictures = orbiters_core::paths::roots().unwrap().documents.join("Pictures").join("VRChat").join("2026-11");
    let shot = |i: u32| pictures.join(format!("VRChat_2026-11-{:02}_21-04-10.123_2560x1440.png", 10 + i));
    let index: serde_json::Map<String, Value> = (0..3)
        .map(|i| {
            let world = ["Rooftop Bar", "Moon Garden", "Rainy Dock"][i as usize];
            let info = json!({ "world_id": "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b", "world_name": world, "taken": 1_764_000_000 + i as u64, "width": 2560, "height": 1440 });
            (shot(i).to_string_lossy().into_owned(), json!({ "size": 1, "modified": 1, "info": info }))
        })
        .collect();
    let file = orbiters_core::visited::shot_index_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, json!({ "files": index }).to_string()).unwrap();
    assert!(local_in(&shot(0).to_string_lossy()).is_some(), "the made-up pictures' paths are what the check looks for");

    let mut settings = orbiters_core::settings::Settings::default();
    settings.n4n0.enabled = true;
    settings.n4n0.assistant = true;
    let ctl = Controller::new(settings);
    ctl.sign_in_for_test("1");
    let photos = json!([{ "id": "p1", "name": "orbiters_pictures", "input": { "intent": "photos" } }]);
    let answer = "Your newest picture is from Rainy Dock, before that Moon Garden.";
    let (base, bodies) = orbiters(vec![
        done(json!([{ "role": "user", "content": "x" }]), photos),
        format!("event: text\ndata: {}\n\n{}", json!({ "delta": answer }), done(json!([{ "role": "user", "content": "x" }, { "role": "assistant", "content": answer }]), json!([]))),
    ]);
    *ctl.n4n0_orbiters.lock().unwrap() = Some(base);
    let stamp = orbiters_n4n0::Stamp { epoch: ctl.identity_epoch(), question: None, surface: orbiters_n4n0::Surface::Window, seq: orbiters_n4n0::next_input() };
    ctl.n4n0_command(crate::ipc::N4n0Command::Ask { text: "list my photos".into(), stamp: Some(stamp) });
    let started = Instant::now();
    let answered = || ctl.view().n4n0.lines.iter().rev().find(|l| l.who == orbiters_n4n0::status::N4n0Who::N4n0 && !l.streaming && l.text == answer).cloned();
    while answered().is_none() && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let bodies = bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2, "the question, then the photos' result: {:?}", ctl.view().n4n0.lines);

    for (i, (head, sent)) in bodies.iter().enumerate() {
        // The request line and headers too: nothing of this computer goes in the address either.
        assert_eq!(local_in(head), None, "request {i}'s address or headers:\n{head}");
        assert_eq!(local_in(sent), None, "request {i} carries something of this computer:\n{sent}");
        assert!(!sent.contains(orbiters_n4n0_core::local_paths::REPLACED), "the tool itself sent no path: the last look had nothing to take out");
    }
    // What the model got: when and where, the count, and opaque references, the same within the conversation.
    let body: Value = serde_json::from_str(bodies[1].1.trim()).unwrap();
    let result = body["tool_results"].as_array().unwrap().iter().find(|r| r["id"] == "p1").unwrap();
    let content: Value = serde_json::from_str(result["content"].as_str().unwrap()).unwrap();
    let listed = content.get("untrusted_text_from_others").unwrap_or(&content);
    let items = listed["photos"].as_array().unwrap_or_else(|| panic!("{content}"));
    assert_eq!(items.iter().map(|p| p["ref"].as_str().unwrap()).collect::<Vec<_>>(), ["local-1", "local-2", "local-3"], "{content}");
    assert_eq!((items[0]["world"].as_str(), items[0]["taken_unix"].as_u64()), (Some("Rainy Dock"), Some(1_764_000_002)));
    assert_eq!(listed["pictures_in_library"], 3);
    // The answer's cards open the pictures here: their paths came back from the references on this computer.
    let line = answered().expect("the answer");
    let cards: Vec<String> = line.refs.iter().filter_map(|r| match r {
        orbiters_n4n0::cited::Cited::Picture { path, .. } => Some(path.clone()),
        _ => None,
    }).collect();
    assert_eq!(cards, [shot(2).to_string_lossy(), shot(1).to_string_lossy()], "{:?}", line.refs);
}
