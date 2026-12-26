use super::*;
use crate::shares::Recipient;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

const ID: &str = "6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10";

/// A stand-in Orbiters answering each request in turn, and what it was asked: the request's first line, its head and its body.
fn orbiters(answers: Vec<(u16, String)>) -> (Api, Arc<Mutex<Vec<(String, String)>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for (status, body) in answers {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let (mut request, mut buffer) = (Vec::new(), [0u8; 4096]);
            while let Ok(n) = stream.read(&mut buffer) {
                request.extend_from_slice(&buffer[..n]);
                let text = String::from_utf8_lossy(&request).into_owned();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        seen.lock().unwrap().push((text[..end].to_string(), text[end + 4..].to_string()));
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let _ = write!(stream, "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (Api::at(&base), asked)
}

fn item(public: bool, grants: &[&str]) -> serde_json::Value {
    let grants: Vec<_> = grants.iter().enumerate().map(|(i, g)| serde_json::json!({ "id": i + 1, "vrchatUserId": g, "grantedBy": 7, "createdAt": "" })).collect();
    serde_json::json!({ "type": "automation", "id": 12, "documentId": ID, "release": 2, "hash": "sha256:00", "title": "Karaoke night", "description": null, "language": "en", "needs": 6,
        "uses": { "start.friend@1": "0.3.18" }, "madeWith": "0.3.18", "flows": 1, "sizeBytes": 1240, "owner": { "id": 7, "name": null }, "from": null, "public": public, "grants": grants,
        "mine": true, "canShare": true, "hidden": null })
}

fn to(friend: &str) -> Share {
    Share { recipients: vec![Recipient { vrchat_user_id: friend.into(), display_name: "Pixel Fox".into() }], ..Default::default() }
}

#[test]
fn only_the_two_links_open_anything() {
    assert_eq!(Link::parse(&format!("orbiters-n4n0://automation/{ID}")), Some(Link::Automation(ID.into())));
    assert_eq!(Link::parse(&format!("orbiters-n4n0://automation/{ID}/")), Some(Link::Automation(ID.into())));
    assert_eq!(Link::parse("orbiters-n4n0://automation-store/41"), Some(Link::Store(41)));
    let upper = ID.to_uppercase();
    for not in [
        "",
        "orbiters-n4n0:",
        "orbiters-n4n0://",
        "orbiters-n4n0://automation/",
        "orbiters-n4n0://automation-store/",
        "orbiters-n4n0://automation-store/0",
        "orbiters-n4n0://automation-store/041",
        "orbiters-n4n0://automation-store/-1",
        "orbiters-n4n0://automation-store/1234567890123456",
        "orbiters-n4n0://automation-store/4 1",
        "orbiters-n4n0://automation-store/٤",
        "orbiters-n4n0://quit",
        "ORBITERS-N4N0://automation-store/41",
        " orbiters-n4n0://automation-store/41",
        "orbiters-n4n0://automation-store/41?on=1",
        "orbiters-n4n0://automation-store/41//",
        "https://orbiters.cc/automations/6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10",
    ] {
        assert_eq!(Link::parse(not), None, "{not}");
    }
    for not in [upper.as_str(), "6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a1", "6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10a", "6f0f3c1e_3c52-4c55-9a53-6b8d1f0f7a10", "../../../../../../../../../../../etc"] {
        assert_eq!(Link::parse(&format!("orbiters-n4n0://automation/{not}")), None, "{not}");
    }
}

#[test]
fn a_document_is_registered_as_it_is_written() {
    let answer = serde_json::json!({ "document": { "documentId": ID, "release": 2, "hash": "sha256:00", "text": "{}" }, "item": item(false, &[]) }).to_string();
    let (api, asked) = orbiters(vec![(200, answer.clone()), (200, answer.replace("\"release\":2", "\"release\":0")), (409, r#"{"code":"not-yours","message":"no"}"#.into())]);
    let done = api.register_automation("t", "{\"format\":1}", Use::Share).unwrap();
    assert_eq!((done.document.release, done.item.unwrap().title.as_str()), (2, "Karaoke night"));
    // An answer that does not say which version it became is none.
    assert!(api.register_automation("t", "{}", Use::Share).is_err());
    assert!(not_yours(&api.register_automation("t", "{}", Use::Store).unwrap_err()));
    let asked = asked.lock().unwrap();
    assert!(asked[0].0.starts_with("POST /automations?use=share "), "{}", asked[0].0);
    assert!(asked[0].0.to_ascii_lowercase().contains("content-type: application/vnd.orbiters.automation+json"));
    assert_eq!(asked[0].1, "{\"format\":1}");
    assert!(asked[2].0.starts_with("POST /automations?use=store "));
}

#[test]
fn a_share_counts_as_done_only_when_it_shows() {
    let of = |v: serde_json::Value| (200, serde_json::json!({ "item": v }).to_string());
    let (api, asked) = orbiters(vec![of(item(false, &["usr_fox"])), (200, "{}".into()), of(item(false, &[])), of(item(false, &["usr_fox"])), of(item(false, &["usr_fox"])), of(item(false, &[]))]);
    assert_eq!(api.share_automation("t", 12, &to("usr_fox")).unwrap().grants.len(), 1);
    assert!(api.share_automation("t", 12, &to("usr_fox")).is_err(), "nothing says that they have it");
    let back = Unshare { recipients: vec!["usr_fox".into()], ..Default::default() };
    assert!(api.unshare_automation("t", 12, &back).is_err(), "they still have it");
    assert!(api.unshare_automation("t", 12, &back).unwrap().grants.is_empty());
    assert!(api.share_automation("t", 12, &Share::default()).is_err(), "with nobody");
    assert!(asked.lock().unwrap()[0].0.starts_with("POST /captures/automation/12/share "));
}

#[test]
fn what_is_shared_is_read_with_what_a_server_leaves_out() {
    let list = serde_json::json!({ "items": [item(true, &[])], "next": "c2" }).to_string();
    let status = r#"{"linked":true,"latest":{"grantId":9,"type":"automation","id":12,"at":"","from":{"id":7,"name":"Pixel Fox"},"title":"Karaoke night"},"unseen":2}"#;
    let document = serde_json::json!({ "item": item(true, &[]), "document": { "format": 1 } }).to_string();
    let (api, asked) = orbiters(vec![(200, list), (200, status.into()), (200, document), (404, "{}".into())]);
    let items = api.shared_automations("t", Whose::SharedWithMe, Some("c1")).unwrap();
    assert_eq!((items.items[0].description.as_str(), items.items[0].sender().shown_name(), items.next.as_deref()), ("", "Someone", Some("c2")));
    let status = api.automations_status("t").unwrap();
    assert_eq!((status.unseen, status.latest.unwrap().title.as_str()), (2, "Karaoke night"));
    assert_eq!(api.automation(None, ID).unwrap().1, r#"{"format":1}"#);
    assert!(not_there(&api.automation(Some("t"), ID).unwrap_err()));
    assert!(api.automation(Some("t"), "../users/me").is_err(), "asked of nobody");
    let asked = asked.lock().unwrap();
    assert!(asked[0].0.starts_with("GET /captures?kind=automation&filter=shared&limit=50&cursor=c1 "), "{}", asked[0].0);
    assert!(asked[1].0.starts_with("GET /captures/shared/status?kind=automation "));
    assert!(!asked[2].0.to_ascii_lowercase().contains("authorization"), "a public one needs no account");
    assert_eq!(asked.len(), 4);
}

#[test]
fn the_store_s_cards_are_read_one_by_one() {
    let card = |id: u64| {
        serde_json::json!({ "id": id, "name": "Karaoke night", "shortDescription": null, "thumbnail": null, "creator": { "id": 7, "username": "Pixel Fox" }, "price": { "cents": 0, "currency": "USD", "free": true }, "access": { "state": "free", "label": "Free", "scopes": ["public"] }, "likeCount": 4, "added": 31,
            "release": { "id": 5, "version": "3", "documentId": ID, "hash": "sha256:00", "uses": { "start.friend@1": "0.3.18" }, "flows": 1 },
            "opening": { "start": { "on": "friend", "v": 1 }, "steps": [{ "do": "tell", "v": 1 }] } })
    };
    let page = serde_json::json!({ "assets": [card(41), { "id": "strange" }, card(42)], "total": 3, "offset": 0, "limit": 24 }).to_string();
    let mut own = card(41);
    own["opening"] = serde_json::Value::Null;
    own["releases"] = serde_json::json!([{ "id": 5, "version": 3, "changelog": "Tells twice" }]);
    let (api, asked) = orbiters(vec![(200, page), (200, own.to_string()), (200, own.to_string()), (200, "{\"format\":1}".into()), (200, "{}".into()), (403, r#"{"message":"no"}"#.into())]);
    let looking = Looking { q: " karaoke ".into(), blocks: vec!["start.friend", "start.someone"], sort: Sort::Added, ..Default::default() };
    let cards = api.store_automations("t", &looking).unwrap();
    assert_eq!(cards.assets.iter().map(|c| c.id).collect::<Vec<_>>(), [41, 42], "one that does not read costs itself");
    let first = &cards.assets[0];
    assert!(first.theirs() && first.creator.name == "Pixel Fox");
    assert_eq!((first.release.as_ref().unwrap().version, first.opening.as_ref().unwrap().steps.len(), first.added), (3, 1, 31));
    assert_eq!(api.store_automation("t", 41).unwrap().releases[0].changelog, "Tells twice");
    assert!(api.store_automation("t", 42).is_err(), "another one than asked for");
    assert_eq!(api.store_document("t", 41, 5, false).unwrap(), "{\"format\":1}");
    api.store_document("t", 41, 5, true).unwrap();
    assert!(not_there(&api.store_document("t", 41, 5, true).unwrap_err()));
    let asked = asked.lock().unwrap();
    assert!(asked[0].0.starts_with("GET /automation-assets/gallery?sort=added&offset=0&q=karaoke&block=start.friend"), "{}", asked[0].0);
    assert!(asked[3].0.starts_with("GET /automation-assets/41/versions/5/document?view=1 "));
    assert!(asked[4].0.starts_with("GET /automation-assets/41/versions/5/document "), "adding it is counted");
}

#[test]
fn what_failed_in_the_middle_of_publishing_goes_on_from_there() {
    let said = |v: serde_json::Value| (200, v.to_string());
    let (api, asked) = orbiters(vec![
        said(serde_json::json!({ "id": 41, "created": true })),
        (409, r#"{"error":"Send the automation to Orbiters first, then create its version."}"#.into()),
        said(serde_json::json!({ "id": 41 })),
        said(serde_json::json!({ "id": 5, "version": "2", "status": "draft" })),
        said(serde_json::json!({ "id": 5, "status": "published", "listed": true })),
    ]);
    let mut p = Publishing { name: "Karaoke night".into(), description: "Sing".into(), picture: Some(vec![1, 2, 3]), document: ID.into(), release: 2, ..Default::default() };
    let (asset, out) = api.publish_automation("t", &p);
    assert_eq!((asset, out.is_err()), (Some(41), true));
    p.asset = asset;
    let (asset, out) = api.publish_automation("t", &p);
    assert_eq!((asset, out.unwrap()), (Some(41), true));
    let asked = asked.lock().unwrap();
    let first: Vec<&str> = asked.iter().map(|a| a.0.lines().next().unwrap()).collect();
    let base = "/automation-assets/creator/assets";
    assert_eq!(first, [
        format!("POST {base} HTTP/1.1"),
        format!("POST {base}/41/versions HTTP/1.1"),
        format!("PUT {base}/41 HTTP/1.1"),
        format!("POST {base}/41/versions HTTP/1.1"),
        format!("POST {base}/41/versions/5/publish HTTP/1.1"),
    ]);
    assert!(asked[0].1.contains("\"free\":true") && !asked[2].1.contains("\"free\""), "what it costs is not changed by a new version");
}
