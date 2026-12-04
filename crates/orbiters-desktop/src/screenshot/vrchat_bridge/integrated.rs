//! The section where the add-on is installed, as the owner sees it.

use super::{client, scenario, Client, ClientStatus, Old, Registration, Scenario, Snapshot};
use crate::addon::shown::{Class, ClientSeen, Consent, Item, LogLine, Outcome, Part, Paused, Request, Run, Status, Use, Why};

fn log() -> Vec<LogLine> {
    let now = orbiters_core::visited::now();
    let line = |back: u64, ok: bool, text: &str| LogLine { at: now - back, text: text.to_string(), ok };
    vec![
        line(640, true, "Open."),
        line(420, true, "A world visited"),
        line(380, true, "A look around"),
        line(372, false, "A step that did not go: another window was in front"),
        line(260, true, "3D picture of 8 s"),
        line(120, true, "A step"),
    ]
}

pub(super) fn append(scenarios: &mut Vec<Scenario>, base: &Snapshot) {
    let part = |run, update: Option<&str>| Part::Installed { version: "1.2.0".into(), run, update: update.map(str::to_string) };
    let running = Status {
        part: part(Run::Running, None),
        allowed: true,
        listening: true,
        address: Some("http://127.0.0.1:47615/mcp".into()),
        token: Some("0123456789abcdef0123456789abcdef".into()),
        client: Some(ClientSeen { name: "claude-code".into(), connected: true }),
        acting: true,
        log: log(),
        clients: vec![client(Client::ClaudeCode, Registration::Added), client(Client::Codex, Registration::NotAdded)],
        ..Default::default()
    };

    // The owner, the switch off: the section and what it means, nothing listening.
    let mut off = base.clone();
    off.bridge = Status { part: part(Run::Off, None), allowed: true, ..Default::default() };
    scenarios.push(scenario("settings-experimental-owner-off", off.clone()));

    let mut on = base.clone();
    on.settings.experimental.vrchat_bridge = true;
    on.bridge = running.clone();
    scenarios.push(scenario("settings-experimental-owner", on.clone()));

    // Running, and what Orbiters offered next was refused: why, and the one installed goes on.
    let mut refused = on.clone();
    refused.bridge.install_failed = Some("What Orbiters offered is not newer than the one this computer already had: it is not installed.".into());
    scenarios.push(scenario("settings-experimental-owner-refused", refused));

    // Installed, and it does not run: why; and a newer one.
    for (name, run, update) in [
        ("settings-experimental-starting", Run::Starting, None),
        ("settings-experimental-not-allowed", Run::Not { why: Why::NotAllowed }, Some("1.3.0")),
        ("settings-experimental-ends", Run::Not { why: Why::Ends { said: "it ended by itself".into() } }, None),
        ("settings-experimental-files", Run::Not { why: Why::Files }, None),
    ] {
        let mut shot = base.clone();
        shot.settings.experimental.vrchat_bridge = true;
        shot.bridge = Status { part: part(run, update), allowed: true, ..Default::default() };
        scenarios.push(scenario(name, shot));
    }

    // Each state an agent's row can be in.
    let mut states = |name, claude: ClientStatus, codex: ClientStatus| {
        let mut shot = on.clone();
        shot.bridge.clients = vec![claude, codex];
        shot.bridge.client = None;
        shot.bridge.acting = false;
        scenarios.push(scenario(name, shot));
    };
    states("settings-experimental-agents-new", client(Client::ClaudeCode, Registration::NotAdded), client(Client::Codex, Registration::NotInstalled));
    states(
        "settings-experimental-agents-added",
        ClientStatus { note: Some("A new Claude Code session has it; one already open has to be restarted.".into()), ..client(Client::ClaudeCode, Registration::Added) },
        client(Client::Codex, Registration::Added),
    );
    states("settings-experimental-agents-old", client(Client::ClaudeCode, Registration::Outdated(Old::Token)), client(Client::Codex, Registration::Outdated(Old::Address)));
    states(
        "settings-experimental-agents-failing",
        client(Client::ClaudeCode, Registration::NotConnecting("Server rejected the configured Authorization header (HTTP 401).".into())),
        ClientStatus {
            note: Some("It was not added: Codex's settings could not be written: Access is denied.".into()),
            failed: true,
            ..client(Client::Codex, Registration::NotAdded)
        },
    );
    states(
        "settings-experimental-agents-busy",
        ClientStatus { busy: true, ..client(Client::ClaudeCode, Registration::NotAdded) },
        client(Client::Codex, Registration::Unreadable("It did not answer within 45 s.".into())),
    );
    let mut off_added = off;
    off_added.bridge.clients = vec![client(Client::ClaudeCode, Registration::Added), client(Client::Codex, Registration::Outdated(Old::Token))];
    scenarios.push(scenario("settings-experimental-agents-off", off_added));

    let mut paused = on.clone();
    paused.bridge.paused = Some(Paused::Person { resumes_in_s: 0 });
    paused.bridge.acting = false;
    scenarios.push(scenario("settings-experimental-paused", paused));

    let mut held = on.clone();
    held.bridge.paused = Some(Paused::Held);
    held.bridge.acting = false;
    held.bridge.client = None;
    held.bridge.log = vec![];
    held.bridge.hotkey_taken = true;
    scenarios.push(scenario("settings-experimental-held", held));

    // What agents may do: one kind of thing allowed, one thing asked, and what was done.
    let now = orbiters_core::visited::now();
    let mut asking = on;
    asking.addon_consent = Consent {
        allowed: vec![Class::Instances, Class::Labels],
        requests: vec![Request { id: 1, class: Class::Publish, about: "publish the 3D picture of A Made-up World (Nov 23, 2026, 10:00 AM) for everyone on Orbiters".into(), items: vec![Item { name: "2026-11-23_10-00-00_A Made-up World".into(), folder: "D:/Made-up captures".into(), bytes: 0, at: now - 900 }], at: now }, Request { id: 2, class: Class::Pictures, about: "share 6 of your VRChat pictures of A Made-up World on Orbiters for everyone".into(), items: (1..=6).map(|i| Item { name: format!("VRChat_2026-11-23_10-0{i}-00.000_1920x1080.png"), folder: "C:/Users/someone-made-up/Pictures/VRChat/2026-11".into(), bytes: 2_400_000 + i * 31_000, at: now - 900 }).collect(), at: now }],
        uses: vec![
            Use { id: 2, outcome: Outcome::Done, at: now - 60, class: Class::Labels, about: "the label mirror on world wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b, on Orbiters".into() },
            Use { id: 1, outcome: Outcome::Failed, at: now - 600, class: Class::Instances, about: "a private instance of world wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b (region eu), made by Someone Made-up".into() },
        ],
        held: false,
    };
    scenarios.push(scenario("settings-experimental-asking", asking));
}
