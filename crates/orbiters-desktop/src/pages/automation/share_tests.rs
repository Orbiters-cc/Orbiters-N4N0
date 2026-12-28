//! What leaves, who gets it, and what comes out of the store, worked by a pointer.

use super::super::tests::signed_in;
use super::super::travel::{came, found_there};
use super::super::window_tests::Window;
use super::super::Tab;
use super::*;
use orbiters_core::automations_shared::{Access, Card, Version};
use orbiters_core::launcher::Status;
use orbiters_core::shares::Grant;
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows::{Start, Step, Who};

const DOCUMENT: &str = "6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10";
const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";

/// "When Kira joins me, set my status and tell me".
fn about_kira(status: Status) -> Flow {
    let kira = Who::People { people: vec![Person::new(KIRA, "Kira")] };
    Flow::new(Start::Someone { who: kira, comes: true }, vec![Step::Status { status }, Step::Tell { text: "Kira is here".into() }])
}

/// The same, as the version `release` of a document says it.
fn document(status: Status, release: u64) -> Document {
    let mut doc = Document::of(&[about_kira(status)], "The host is here", "en", "0.3.18").unwrap().0;
    (doc.id, doc.release) = (Some(DOCUMENT.into()), release);
    doc
}

fn origin() -> Rect {
    Rect::from_center_size(pos2(640.0, 300.0), vec2(40.0, 40.0))
}

/// The page with one flow, and a member of Orbiters signed in.
fn page(flow: impl FnOnce(&str) -> Flow, tab: Tab) -> Window {
    let (mut snap, me) = signed_in();
    snap.account.member = Some("production/42".into());
    snap.account.state = crate::state::AccountState::SignedIn { username: "Pixel Fox".into() };
    snap.automations.flows = vec![flow(&me)];
    snap.automations.account = Some(me);
    Window::on(snap, tab)
}

fn shares(w: &mut Window, came: Option<Came>, to: To) {
    let flow = w.snap.automations.flows[0].clone();
    w.state.share = Some(Sharing::new(1, origin(), &flow, Some(Own::Flow(flow.id)), came, to).ok().unwrap());
}

/// Whom a flow is about is in nothing that leaves; what a text says of them is said before it does.
#[test]
fn who_it_is_about_stays_here() {
    let mut s = Sharing::new(1, origin(), &about_kira(Status::AskMe), None, None, To::Friends).ok().unwrap();
    assert_eq!(s.blanks, ["Kira"]);
    let text = s.text();
    assert!(!text.contains(KIRA) && text.matches("Kira").count() == 1, "in the text that was written alone: {text}");
    assert_eq!(s.look.texts.iter().filter(|t| t.names.is_some()).count(), 1, "and that one is pointed out");
    let read = Document::read(text.as_bytes()).unwrap();
    assert!(!read.title.contains("Kira") && read.title.contains("friend"), "nor in the title it gets by itself: {}", read.title);
    assert!(!s.refused());
    s.now.name = "Kira is here".into();
    s.look_again();
    assert!(s.written.is_empty(), "a title that is a text of the flow too is told of once");
    s.stage_blank(0, "the host");
    s.now.name = "The host is here".into();
    let read = Document::read(s.text().as_bytes()).unwrap();
    assert_eq!((read.title.as_str(), read.blanks[0].name.as_str(), read.id), ("The host is here", "the host", None));
    // A name of theirs in the words about it is seen as it is typed; an id there, Orbiters would refuse.
    s.now.words = format!("For {KIRA}");
    s.look_again();
    assert!(s.refused());
}

/// What others notice of it is in sight as the window opens, over all that is left out and goes along; and whoever is to be chosen
/// has no face.
#[test]
fn what_others_notice_is_read_first() {
    let mut w = page(|me| Flow { id: 7, account: me.into(), ..about_kira(Status::AskMe) }, Tab::Flows);
    w.launcher.row_faces.clear();
    shares(&mut w, None, To::Friends);
    w.settle();
    let y = |w: &Window, says: &str| w.texts.iter().find(|t| t.0 == says).unwrap_or_else(|| panic!("{says}: {:?}", w.texts)).1;
    assert!(y(&w, "Others notice it") < y(&w, "Left out, for whoever adds it to choose"));
    shares(&mut w, None, To::Store);
    w.settle();
    let agrees = w.texts.iter().find(|t| t.0.starts_with("Everyone can add it for free")).expect("what publishing means").1;
    assert!((agrees - y(&w, "Publish")).abs() < 24.0, "beside the button");
    assert!(!w.launcher.row_faces.iter().any(|f| orbiters_n4n0_core::flows::document::is_blank(&f.0)), "{:?}", w.launcher.row_faces);
}

/// A friend is pressed, and the button says how many it goes to. With nobody to ask as, nothing is sent and it is said why.
#[test]
fn a_friend_is_chosen_then_it_goes() {
    let mut w = page(|me| Flow { id: 7, account: me.into(), ..about_kira(Status::AskMe) }, Tab::Flows);
    shares(&mut w, None, To::Friends);
    w.settle();
    w.said();
    let friend = w.snap.launcher.friends[0].name.clone();
    w.click(w.at(&friend).center());
    assert_eq!(w.state.share.as_ref().unwrap().chosen.len(), 1);
    w.click(w.at("Share with 1 friend").center());
    let s = w.state.share.as_ref().expect("the window stays");
    assert_eq!(s.failed.as_deref(), Some("Sign in to Orbiters in Settings first."));
    assert!(w.said().is_empty(), "nothing is told to the service before Orbiters has it");
}

/// A friend ticked went to the front at once, and the next press landed on somebody else.
#[test]
fn a_friend_stays_in_place_as_they_are_ticked() {
    let mut w = page(|me| Flow { id: 7, account: me.into(), ..about_kira(Status::AskMe) }, Tab::Flows);
    shares(&mut w, None, To::Friends);
    w.settle();
    let friends = crate::pages::sharing::found_friends(&w.snap.launcher.friends.iter().map(|f| Friend { id: f.id.clone(), name: f.name.clone(), image: None }).collect::<Vec<_>>(), &Query::new(""));
    let last = friends[2].name.clone();
    let was = w.at(&last);
    w.click(was.center());
    w.settle();
    assert_eq!(w.state.share.as_ref().unwrap().chosen.len(), 1);
    assert!((w.at(&last).min - was.min).length() < 1.0, "{was} to {}", w.at(&last));
}

/// Changed after it was shared: said, and one press sends it to whoever has it.
#[test]
fn a_changed_one_can_be_sent_again() {
    let was = document(Status::AskMe, 1).flows("").remove(0).unwrap();
    let grant = Grant { id: 3, vrchat_user_id: "usr_00000000-0000-4000-8000-0000000000b2".into(), display_name: Some("Moss".into()), ..Default::default() };
    let item = Item { id: 9, document_id: DOCUMENT.into(), release: 1, mine: true, grants: vec![grant], ..Default::default() };
    for (now, changed) in [(Status::AskMe, false), (Status::Busy, true)] {
        let mut w = page(|me| Flow { id: 7, account: me.into(), ..about_kira(now) }, Tab::Flows);
        shares(&mut w, Some(Came { own: Own::Flow(7), ..came(DOCUMENT, 1, 0, true, None, String::new(), &was) }), To::Friends);
        w.state.share.as_mut().unwrap().stage(item.clone(), &[]);
        w.settle();
        assert_eq!(widgets::control(&w.ctx, "Send your changes").is_some(), changed);
    }
}

/// The store shows what is written about it, so it is not published without; what someone else made is not theirs to publish.
#[test]
fn it_is_published_with_words_and_by_who_made_it() {
    let mut w = page(|me| Flow { id: 7, account: me.into(), ..about_kira(Status::AskMe) }, Tab::Flows);
    shares(&mut w, None, To::Store);
    w.settle();
    w.click(w.at("Publish").center());
    let failed = w.state.share.as_ref().unwrap().failed.clone().unwrap_or_default();
    assert!(failed.starts_with("Say in a few words"), "{failed}");
    let theirs = came(DOCUMENT, 1, 0, false, Some(41), "Moss".into(), &document(Status::AskMe, 1).flows("").remove(0).unwrap());
    let s = Sharing::new(2, origin(), &about_kira(Status::AskMe), Some(Own::Flow(7)), Some(theirs.clone()), To::Store).ok().unwrap();
    assert_eq!((s.made_by(), s.asset), (Some("Moss"), None));
    let changed = Sharing::new(2, origin(), &about_kira(Status::Busy), Some(Own::Flow(7)), Some(theirs), To::Store).ok().unwrap();
    assert_eq!((changed.made_by(), changed.document.as_deref()), (None, None), "changed, it is one of their own");
}

fn card(release: u64) -> Card {
    let version = Version { id: 5, version: release, document_id: DOCUMENT.into(), ..Default::default() };
    Card { id: 41, name: "The host is here".into(), access: Access { state: "free".into(), scopes: vec!["public".into()] }, release: Some(version), ..Default::default() }
}

/// Out of the store: seen first, then on the playground and off; it is known from then on where it came from.
#[test]
fn one_of_the_store_is_looked_at_then_added_turned_off() {
    let mut w = page(|me| Flow { id: 7, account: me.into(), ..about_kira(Status::AskMe) }, Tab::Store);
    w.state.store.stage(vec![card(3)], None);
    w.state.tab = Tab::Store;
    w.settle();
    assert!(widgets::control(&w.ctx, "The host is here").is_some(), "the card is there");
    w.state.store.stage(vec![card(3)], Some((card(3), document(Status::Busy, 3))));
    w.settle();
    w.said();
    w.click(w.at("Add").center());
    assert!(w.state.tab == Tab::Play);
    assert_eq!(w.state.play.lying(), [(DOCUMENT.to_string(), 3)]);
    assert!(!w.said().iter().any(|s| s.starts_with("SaveFlow")), "whom it is about is open still");
}

/// A newer version takes the place of the one kept, with whom they chose, turned off; and the service hears which version it is now.
#[test]
fn a_newer_version_is_taken_in_by_one_press() {
    let was = document(Status::AskMe, 2).flows("").remove(0).unwrap();
    let mut w = page(|me| Flow { id: 7, on: true, account: me.into(), ..about_kira(Status::AskMe) }, Tab::Flows);
    w.snap.automations.came = vec![Came { own: Own::Flow(7), ..came(DOCUMENT, 2, 0, false, None, "Pixel Fox".into(), &was) }];
    let me = w.snap.automations.account.clone().unwrap();
    let item = Item { id: 9, document_id: DOCUMENT.into(), release: 3, title: "The host is here".into(), ..Default::default() };
    w.state.files.stage(origin(), vec![found_there(item, Ok(document(Status::Busy, 3)), &me)]);
    w.settle();
    w.said();
    w.click(w.at("Update").center());
    let said = w.said();
    let saved = said.iter().find(|s| s.starts_with("SaveFlow")).unwrap_or_else(|| panic!("{said:?}"));
    assert!(saved.contains("id: 7") && saved.contains("on: false") && saved.contains("Busy") && saved.contains(KIRA), "{saved}");
    assert!(said.iter().any(|s| s.starts_with("Came") && s.contains("release: 3") && s.contains("Flow(7)")), "{said:?}");
}

/// Said over the playground once: "Not now" is kept with the board.
#[test]
fn what_a_friend_shared_is_said_until_not_now() {
    use crate::controller::shared_inbox::Newest;
    let mut w = page(|me| Flow { id: 7, account: me.into(), ..about_kira(Status::AskMe) }, Tab::Play);
    w.snap.shared_inbox.automations.latest = 12;
    w.snap.shared_inbox.automations.newest = Some(Newest { item: 9, by: "Moss".into(), title: "Karaoke night".into() });
    w.settle();
    w.said();
    w.click(w.at("Not now").center());
    let said = w.said();
    assert!(said.iter().any(|s| s.starts_with("Board") && s.contains("12")), "{said:?}");
    assert!(widgets::control(&w.ctx, "Not now").is_none());
}
