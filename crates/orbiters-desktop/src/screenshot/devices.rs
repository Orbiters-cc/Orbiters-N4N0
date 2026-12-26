//! `--only devices-off,devices-not-offered,devices-first,devices-first-code,devices-join,devices-member,devices-links,devices-reset,devices-vrchat-ask,devices-hand-over,devices-mismatch,devices-unavailable`:
//! Settings, Account, My devices (stream F of 2026-11-30, protocol v2), on made-up devices: off; the first
//! device (the code to send, then to type); this device asking to join (the code both show, Same code); a member with a device
//! asking to join and another compared; a start over waiting with "This was not me"; the history-mismatch stop; and Orbiters
//! unreachable.

use super::{Page, Scenario};
use crate::app::App;
use crate::device_link_view::LinkLine;
use crate::devices::{CodeOp, Joining, Request, ResetView, Shown, State, Status};

/// Opens the card for a `devices-` scene.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("devices-") {
        return false;
    }
    app.open_settings("account.devices", now);
    app.settings_mut().quietly();
    if name == "devices-remove" {
        app.settings_mut().stage_device_removal("laptop");
    }
    true
}

fn laptop() -> Shown {
    Shown { history: Some(orbiters_records::HistoryState::Synced(1_797_930_000_000)), id: "laptop".into(), name: "Travel laptop".into(), platform: "macos".into(), link: None, hand_over: None, vrchat_always: false, vrchat_through: false, vrchat_refused: false, code: "7KQ2-M9XD-4HZ8-PV31".into(), look_alike: false, conflict: false }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut base = scenarios[0].snapshot.clone();
    base.account.state = crate::state::AccountState::SignedIn { username: "SampleMember".into() };
    let scene = |name: &'static str, sync: bool, devices: Status| {
        let mut snapshot = base.clone();
        snapshot.settings.devices.sync = sync;
        snapshot.devices = devices;
        Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
    };
    let status = |state: State| Status { state, generation: 1, this_id: "this".into(), this_name: "Desk PC".into(), offered: Some(true), ..Default::default() };
    scenarios.push(scene("devices-off", false, Status { offered: Some(true), ..Default::default() }));
    // Switched on where Orbiters does not offer it: the switch stays, to be turned off (F14).
    scenarios.push(scene("devices-not-offered", true, Status { state: State::Absent, offered: Some(false), ..Default::default() }));
    scenarios.push(scene("devices-first", true, status(State::NoLog)));
    scenarios.push(scene("devices-first-code", true, Status { code_for: Some(CodeOp::Genesis), ..status(State::NoLog) }));
    let joining = Joining { sid: "s1".into(), approver: Some("Travel laptop".into()), code: Some("105274".into()), confirmed: false, broken: false };
    scenarios.push(scene("devices-join", true, Status { joining: Some(joining), ..status(State::Outside) }));
    let requests = vec![
        Request { sid: "s2".into(), id: "new".into(), name: "Living room PC".into(), platform: "windows".into(), code: Some("482913".into()), comparing: false, added: false },
        Request { sid: "s3".into(), id: "other".into(), name: "Studio PC".into(), platform: "windows".into(), code: None, comparing: false, added: false },
    ];
    scenarios.push(scene("devices-remove", true, Status { devices: vec![laptop()], vrchat_borrowed: true, ..status(State::Member) }));
    scenarios.push(scene("devices-member", true, Status { devices: vec![laptop()], requests, not_synced: 3, ..status(State::Member) }));
    // What Orbiters refused, said with what it is (B8), and changes from the other devices waiting here (B3).
    let parked = |kind: &str, why: &str| crate::devices::Parked { kind: kind.into(), why: why.into(), about: String::new() };
    let parked = vec![parked("alert", "mailbox_full"), parked("invite", "mailbox_full"), parked("device", "item_too_large"), parked("dismissed", "mailbox_full"), parked("alert", "mailbox_full"), parked("link", "bad_request")];
    // Round 6: the switch for hiding at VRChat what was dismissed on another device (off by default), the "checking" note while
    // it is not known whether Orbiters still offers it, and a change of a restored copy listed.
    let restored = vec![crate::devices::Parked { kind: "alert".into(), why: "restored".into(), about: "Moss".into() }];
    scenarios.push(scene("devices-cloned", true, status(State::Cloned)));
    scenarios.push(scene("devices-checking", true, Status { devices: vec![laptop()], parked: restored, checking: true, held_back: 1, ..status(State::Member) }));
    scenarios.push(scene("devices-parked", true, Status { devices: vec![laptop()], not_synced: 7, parked, held_back: 2, ..status(State::Member) }));
    let reset = ResetView { name: "Unknown PC".into(), short_id: "Xq3v9A".into(), effective_at: 1_796_126_400_000, own: false, genesis: "g".into() };
    scenarios.push(scene("devices-reset", true, Status { devices: vec![laptop()], reset: Some(reset), ..status(State::Member) }));
    // The direct link (experimental) on: one quiet line a device, this one only calling out.
    let linked = |id: &str, name: &str, platform: &str, link: LinkLine| Shown { history: Some(orbiters_records::HistoryState::Synced(1_797_930_000_000)), id: id.into(), name: name.into(), platform: platform.into(), link: Some(link), hand_over: None, vrchat_always: false, vrchat_through: false, vrchat_refused: false, code: "4HZ8-PV31-C3TB-0QF6".into(), look_alike: false, conflict: false };
    let devices = vec![
        linked("laptop", "Travel laptop", "macos", LinkLine::Lan),
        Shown { history: Some(orbiters_records::HistoryState::Space), ..linked("studio", "Studio PC", "windows", LinkLine::Internet) },
        Shown { history: Some(orbiters_records::HistoryState::Link), ..linked("cabin", "Cabin PC", "windows", LinkLine::NotPossible) },
        linked("office", "Office PC", "windows", LinkLine::CallsOutOnly),
    ];
    scenarios.push(scene("devices-network", true, Status {
        devices: vec![Shown { history: Some(orbiters_records::HistoryState::Synced(orbiters_core::diagnostics::now_ms().saturating_sub(300_000))), ..laptop() }],
        this_link: Some(LinkLine::LocalDenied), ..status(State::Member)
    }));
    scenarios.push(scene("devices-links", true, Status { devices, vrchat_borrowed: true, this_link: Some(LinkLine::CallsOutOnly), ..status(State::Member) }));
    // Sync 1130 S: a device asks to use this one's VRChat sign-in (Always, This time, No); another may without asking (Ask each
    // time takes that back).
    // Two devices whose names look alike: the question says so, each row shows its code.
    use crate::devices::DeedKind;
    let deed = |ago: u64, kind: DeedKind, person: &str, group: &str, role: &str, sure: bool| crate::devices::ThroughDeed { at: (orbiters_core::diagnostics::now_ms() / 1000).saturating_sub(ago), device: "Studio PC".into(), code: "R8VW-2JN5-D5GE-K1AH".into(), kind, person: person.into(), group: group.into(), role: role.into(), manages: kind == DeedKind::RoleGiven, sure, ..Default::default() };
    let deeds = vec![deed(130, DeedKind::RoleGiven, "Nova", "Night Garden", "Host", true), deed(400, DeedKind::Invite, "Nova", "", "", true), deed(401, DeedKind::SavedMessage, "", "", "", true), deed(4000, DeedKind::Profile, "", "", "", false), deed(90_000, DeedKind::Avatar, "", "", "", true)];
    let ask = crate::devices::VrchatAsk { question: "q1".into(), id: "laptop".into(), name: "Travel laptop".into(), platform: "macos".into(), code: "7KQ2-M9XD-4HZ8-PV31".into(), look_alike: true, account: "Sample Me".into(), conflict: false, borrowed: false };
    let devices = vec![
        Shown { look_alike: true, ..laptop() },
        Shown { history: Some(orbiters_records::HistoryState::Synced(1_797_930_000_000)), id: "laptop2".into(), name: "Travel Iaptop".into(), platform: "windows".into(), link: Some(LinkLine::Lan), hand_over: None, vrchat_always: false, vrchat_through: false, vrchat_refused: false, code: "C3TB-0QF6-R8VW-2JN5".into(), look_alike: true, conflict: false },
        Shown { history: Some(orbiters_records::HistoryState::Synced(1_797_930_000_000)), id: "studio".into(), name: "Studio PC".into(), platform: "windows".into(), link: Some(LinkLine::Lan), hand_over: None, vrchat_always: true, vrchat_through: true, vrchat_refused: false, code: "R8VW-2JN5-D5GE-K1AH".into(), look_alike: false, conflict: false },
    ];
    scenarios.push(scene("devices-vrchat-ask", true, Status { devices: devices.clone(), vrchat_deeds: deeds.clone(), vrchat_asks: vec![ask.clone()], this_code: "D5GE-K1AH-7KQ2-M9XD".into(), ..status(State::Member) }));
    // Round 3: two devices showing one code (a conflict: no approval offered), and a store that cannot be read (Reset).
    let conflicting = vec![Shown { conflict: true, code: "7KQ2-M9XD-4HZ8-PV31".into(), ..devices[0].clone() }, Shown { conflict: true, code: "7KQ2-M9XD-4HZ8-PV31".into(), ..devices[1].clone() }];
    scenarios.push(scene("devices-vrchat-conflict", true, Status { devices: conflicting, vrchat_asks: vec![crate::devices::VrchatAsk { conflict: true, ..ask }], this_code: "D5GE-K1AH-7KQ2-M9XD".into(), ..status(State::Member) }));
    let trouble = Some(orbiters_i18n::tr("N4N0 can't read or keep what your devices may use of your VRChat sign-in, so nothing is given or taken. It tries again by itself; Reset starts it again.").to_string());
    scenarios.push(scene("devices-vrchat-trouble", true, Status { devices, vrchat_trouble: trouble, vrchat_blocked: true, this_code: "D5GE-K1AH-7KQ2-M9XD".into(), ..status(State::Member) }));
    // Batch 1239: a device that only uses VRChat through this one (Stop sharing VRChat), and one stopped (Share VRChat again).
    let devices = vec![Shown { vrchat_through: true, ..linked("studio", "Studio PC", "windows", LinkLine::Lan) }, Shown { vrchat_refused: true, ..linked("cabin", "Cabin PC", "windows", LinkLine::Lan) }];
    scenarios.push(scene("devices-through", true, Status { devices, ..status(State::Member) }));
    // Batch 1239: a sign-in handed over and not taken, said on both: refused here (Try again), a second step asked here, a
    // passing fault here, and refused on the other device.
    use crate::devices::{HandOver, NotTaken};
    let not = |id: &str, name: &str, here: bool, why: NotTaken| Shown { hand_over: Some(HandOver { here, why }), ..linked(id, name, "windows", LinkLine::Lan) };
    let devices = vec![not("studio", "Studio PC", true, NotTaken::Refused), not("cabin", "Cabin PC", true, NotTaken::SecondStep), not("office", "Office PC", true, NotTaken::Passing), not("attic", "Attic PC", false, NotTaken::Refused)];
    scenarios.push(scene("devices-hand-over", true, Status { devices, ..status(State::Member) }));
    scenarios.push(scene("devices-mismatch", true, status(State::Mismatch)));
    // Removed by another device, or replaced: what was done through this computer stays to be read.
    let deeds = vec![crate::devices::ThroughDeed { now: "Friends".into(), ..deed(60, DeedKind::ChangeRole, "", "Night Garden", "Host", false) }].into_iter().chain(deeds).collect::<Vec<_>>();
    scenarios.push(scene("devices-removed-deeds", true, Status { vrchat_deeds: deeds.clone(), ..status(State::Removed) }));
    scenarios.push(scene("devices-replaced-deeds", true, Status { vrchat_deeds: deeds, ..status(State::Replaced) }));
    scenarios.push(scene("devices-unavailable", true, Status { state: State::Unavailable(orbiters_i18n::tr("Orbiters can't be reached for your devices right now.").into()), ..Default::default() }));
}
