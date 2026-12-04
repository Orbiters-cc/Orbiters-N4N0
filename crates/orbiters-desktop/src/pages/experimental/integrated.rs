//! The bridge's own card, where it is installed: its switch, what it means, what agents may do with it, who has it, and what it
//! did.

use super::super::{section, Cx};
use super::{clients, not_installed, run_said, row_shown, Row, State};
use crate::addon::front_door::clients::{ClientStatus, Old, Registration};
use crate::addon::shown::{Class, Command, Consent, Item, Outcome, Part, Paused, Run, Why, HOTKEY};
use egui::{pos2, vec2, Sense, Ui};
use orbiters_core::settings::ExperimentalSettings;
use orbiters_i18n::{mark, tr};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

/// How many of the bridge's last actions show at first (older ones a press of Show more away).
const BRIDGE_LINES: usize = 12;

/// What VRChat's Terms say of this, plainly, right where it is turned on. Their Effective Date was October 23, 2026.
const TERMS: &str = mark("VRChat's Terms of Service forbid using the platform with \"automated means\" not provided by VRChat, or \"in a manner inconsistent with individual human usage\" (section 13.2). This bridge is that. VRChat can suspend or terminate your account for it. Nothing here hides it from VRChat.");

/// A button that copies `text`, and says so for a moment.
fn copy_button(ui: &mut Ui, state: &mut State, key: &'static str, label: &str, text: &str) {
    let now = ui.input(|i| i.time);
    let just = state.copied.is_some_and(|(k, at)| k == key && now - at < 1.5);
    let shown = if just { tr("Copied") } else { label };
    if Button::new(shown).icon(if just { icons::CHECK } else { icons::COPY }).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
        ui.ctx().copy_text(text.to_string());
        state.copied = Some((key, now));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(1600));
    }
}

/// A client's state in words. Only what the client said, and only buttons that can work.
fn row_of(status: &ClientStatus, listening: bool) -> Row {
    let name = status.client.name();
    let row = |text: String, color, add: Option<String>, remove| Row { text, color, add, remove };
    let update = || Some(tr("Update").to_string());
    match &status.registration {
        Registration::Unknown => row(tr("Looking…").into(), theme::fg_3(), None, false),
        Registration::NotInstalled => row(tr("Not installed on this computer.").into(), theme::fg_3(), None, false),
        Registration::NotAdded if listening => row(tr("Not added yet. New sessions get it the moment you add it.").into(), theme::fg_2(), Some(tr!("Add to {name}", name = name)), false),
        Registration::NotAdded => row(tr("Not added.").into(), theme::fg_3(), None, false),
        Registration::Added if listening => row(tr("Added. New sessions have it.").into(), theme::OK, None, true),
        Registration::Added => row(tr("Added. It answers while the bridge is on.").into(), theme::fg_2(), None, true),
        Registration::Outdated(Old::Token) => row(tr("Added with an old token, so it cannot connect.").into(), theme::WARN, update(), true),
        Registration::Outdated(Old::Address) => row(tr("Added with an old address, so it cannot connect.").into(), theme::WARN, update(), true),
        Registration::Outdated(Old::Everything) => row(tr("Added with an old address and token, so it cannot connect.").into(), theme::WARN, update(), true),
        Registration::NotConnecting(why) => row(tr!("Added, and it says it cannot connect: {why}", why = why), theme::WARN, update(), true),
        Registration::Unreadable(why) => row(tr!("It did not say what it has: {why}", why = why), theme::WARN, None, false),
    }
}

/// One agent's row: what it has, its one click, and the way back.
fn client_row(ui: &mut Ui, cx: &Cx, status: &ClientStatus, listening: bool) {
    row_shown(ui, cx, status, row_of(status, listening));
}

/// What the bridge is doing, in a sentence.
fn status_line(cx: &Cx) -> (String, egui::Color32) {
    let status = &cx.snap.bridge;
    match (&status.paused, &status.client) {
        (Some(Paused::Person { .. }), _) => (tr("Paused: you are using the computer. The agent goes on 30 seconds after you stop.").into(), theme::WARN),
        (Some(Paused::Held), _) if !status.capabilities.hotkey || cx.snap.addon_consent.held => (tr("Paused until you resume here.").into(), theme::WARN),
        (Some(Paused::Held), _) => (tr!("Paused until you resume (here, or {hotkey}).", hotkey = HOTKEY), theme::WARN),
        (None, Some(client)) if status.acting => (tr!("{name} is acting now.", name = client.name), theme::OK),
        (None, Some(client)) if client.connected => (tr!("{name} is connected.", name = client.name), theme::OK),
        (None, Some(client)) => (tr!("{name} was here, and is not connected now.", name = client.name), theme::fg_2()),
        (None, None) => (tr("Waiting for an MCP client. No client has connected.").into(), theme::fg_2()),
    }
}

/// A file a request is about: its whole name, and under it where it is and which it is.
pub(crate) fn item_line(item: &Item) -> String {
    let mut line = format!("{}
{}", item.name, item.folder);
    if item.bytes > 0 {
        line += &format!("  ·  {:.1} MB", item.bytes as f64 / 1e6);
    }
    if item.at > 0 {
        line += &format!("  ·  {}", super::super::local_time_unix(item.at));
    }
    line
}

/// What an agent asked the person for, with the answer's two buttons, and everything it is about (all of it, in the page's own
/// scroll): nothing else waits for them.
fn requests(ui: &mut Ui, cx: &Cx, consent: &Consent, width: f32) {
    for request in &consent.requests {
        let allow = Button::new(tr("Allow once")).variant(Variant::Primary).size(Size::Sm).id_salt(("allow", request.id));
        let refuse = Button::new(tr("Refuse")).variant(Variant::Ghost).size(Size::Sm).id_salt(("refuse", request.id));
        let room = width - 16.0 - 24.0 - allow.desired_width(ui) - 8.0 - refuse.desired_width(ui) - 14.0;
        let text = ui.painter().layout_job(Txt::new(tr!("An agent asks you: {what}", what = request.about), 13.5).weight(weight::MEDIUM).line_height(19.0).job(room));
        let items: Vec<_> = request.items.iter().map(|i| ui.painter().layout_job(Txt::new(item_line(i), 11.5).color(theme::fg_2()).line_height(17.0).job(width - 32.0))).collect();
        let head = text.size().y.max(32.0);
        let below = if items.is_empty() { 0.0 } else { items.iter().map(|g| g.size().y).sum::<f32>() + 8.0 };
        let (rect, _) = ui.allocate_exact_size(vec2(width, head + below + 24.0), Sense::hover());
        widgets::frame(ui.painter(), rect, 12.0, theme::accent().gamma_multiply(0.10));
        let top = egui::Rect::from_min_size(rect.min + vec2(0.0, 12.0), vec2(width, head));
        ui.painter().galley(pos2(rect.left() + 16.0, top.center().y - text.size().y * 0.5), text, theme::fg());
        let mut y = top.bottom() + 8.0;
        for item in items {
            let h = item.size().y;
            ui.painter().galley(pos2(rect.left() + 16.0, y), item, theme::fg_2());
            y += h;
        }
        let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(top.shrink2(vec2(14.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if allow.show(&mut buttons).clicked() {
            cx.ctl.bridge_command(Command::Answer { request: request.id, allow: true });
        }
        buttons.add_space(8.0);
        if refuse.show(&mut buttons).clicked() {
            cx.ctl.bridge_command(Command::Answer { request: request.id, allow: false });
        }
        ui.add_space(10.0);
    }
}

/// A kind of thing: its name and what allowing it means.
pub(super) fn words(class: Class) -> (&'static str, &'static str) {
    match class {
        Class::Instances => (tr("Make private instances"), tr("Under your VRChat account, for the worlds it goes to. Off: it cannot go to a world on your account.")),
        Class::Labels => (tr("Label worlds"), tr("Under your Orbiters account, in worlds one of its VRChats was seen in. Off: it cannot.")),
        Class::Publish => (tr("Publish to Orbiters"), tr("3D pictures it took, also as the 3D views of your Unity worlds. Off: each one asks you.")),
        Class::Delete => (tr("Delete its own pictures' files"), tr("Only 3D pictures it took itself, never yours. Off: each one asks you.")),
        Class::Environment => (tr("Switch Orbiters' environment"), tr("It asks you each time.")),
        Class::Pictures => (tr("Share your VRChat pictures"), tr("Of the worlds your Unity projects make. It asks you each time, with their names.")),
    }
}

/// What agents may do once and for all, each off until switched on, and what was done with it.
fn may_do(ui: &mut Ui, cx: &Cx, consent: &Consent, width: f32) {
    ui.add_space(6.0);
    widgets::text(ui.painter(), ui.cursor().min + vec2(0.0, 7.0), egui::Align2::LEFT_CENTER, &Txt::new(tr("What agents may do"), 13.5).weight(weight::MEDIUM));
    ui.add_space(22.0);
    for class in Class::ALL.into_iter().filter(|c| c.standing()) {
        let (name, means) = words(class);
        let mut on = consent.allowed.contains(&class);
        widgets::field(ui, name, Some(means), 48.0, |ui| {
            let id = match class {
                Class::Instances => "agents-may-instances",
                Class::Labels => "agents-may-labels",
                Class::Publish => "agents-may-publish",
                Class::Delete => "agents-may-delete",
                Class::Environment => "agents-may-environment",
                Class::Pictures => "agents-may-pictures",
            };
            if widgets::toggle(ui, id, &mut on) {
                cx.ctl.bridge_command(Command::Permission { class, on });
            }
        });
        widgets::separator(ui);
    }
    for class in Class::ALL.into_iter().filter(|c| !c.standing()) {
        let (name, means) = words(class);
        widgets::field(ui, name, Some(means), 0.0, |_| {});
        widgets::separator(ui);
    }
    if !consent.uses.is_empty() {
        let mut galleys = vec![ui.painter().layout_job(Txt::new(tr("Done with your word"), 12.5).color(theme::fg_3()).line_height(20.0).job(width))];
        for done in &consent.uses {
            let when = super::super::local_time_unix(done.at);
            let what = match done.outcome {
                Outcome::Done => done.about.clone(),
                Outcome::Begun => tr!("{what} (begun)", what = done.about),
                Outcome::Failed => tr!("{what} (failed)", what = done.about),
                Outcome::Stopped => tr!("{what} (called off)", what = done.about),
            };
            let color = if done.outcome == Outcome::Failed { theme::WARN } else { theme::fg_2() };
            galleys.push(ui.painter().layout_job(Txt::new(format!("{when}  {what}"), 11.5).mono().color(color).line_height(17.0).job(width)));
        }
        let height = galleys.iter().map(|g| g.size().y).sum::<f32>() + 18.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let mut y = rect.top() + 8.0;
        for g in galleys {
            let h = g.size().y;
            ui.painter().galley(pos2(rect.left(), y), g, theme::fg_2());
            y += h;
        }
    }
    ui.add_space(6.0);
}

/// The program itself: which version, whether it runs, the newer one, and how it came and goes. Orbiters adds it to the installation
/// of an account it is granted to, updates it and takes it off with the grant (`addon::manager`), so the person has nothing to install
/// or take off: only files that are not the checked ones are taken off here, and come again by themselves.
fn program(ui: &mut Ui, cx: &Cx) {
    let status = &cx.snap.bridge;
    let Part::Installed { version, run, update } = &status.part else { return };
    let newer = update.as_ref().map(|v| tr!("Version {version} is available.", version = v)).unwrap_or_default();
    let said = format!("{} {} {newer}
{}", tr!("Version {version}.", version = version), run_said(run), tr("Orbiters adds it to this installation for your account and keeps it up to date. It is taken off this computer if that ends."));
    let spoilt = matches!(run, Run::Not { why: Why::Files });
    // The text has the whole row when there is no button beside it (review: it wrapped at half the width).
    let buttons = if spoilt || update.is_some() { 300.0 } else { 0.0 };
    widgets::field(ui, tr("Added by Orbiters"), Some(said.trim_end()), buttons, |ui| {
        if spoilt && Button::new(tr("Install it again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
            cx.ctl.bridge_command(Command::Uninstall);
        }
        if update.is_some() {
            ui.add_space(8.0);
            if Button::new(tr("Update it")).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Primary).size(Size::Sm).show(ui).clicked() {
                cx.ctl.bridge_command(Command::Install);
            }
        }
    });
    not_installed(ui, status);
    widgets::separator(ui);
}

/// The section; true when `draft` changed.
pub(super) fn show(ui: &mut Ui, cx: &Cx, index: usize, state: &mut State, draft: &mut ExperimentalSettings) -> bool {
    let mut changed = false;
    let status = &cx.snap.bridge;
    section(ui, cx, index, icons::FLASK, tr("Experimental"), Some(tr("Offered to this account by Orbiters, and not finished")), |ui| {
        let note = if status.capabilities.all() {
            tr("Lets an agent such as Claude Code start VRChat in desktop mode, go from private instance to private instance, look around and take 3D pictures, through a service on this computer only. Your own keyboard or mouse pauses it.")
        } else {
            tr("Lets an agent such as Claude Code start VRChat on this Mac, go from private instance to private instance and look at its window, through a service on this computer only. On a Mac it cannot walk, click or take 3D pictures yet. Your own keyboard or mouse pauses it.")
        };
        widgets::field(ui, tr("VRChat bridge"), Some(note), 48.0, |ui| {
            changed |= widgets::toggle(ui, "vrchat-bridge", &mut draft.vrchat_bridge);
        });

        program(ui, cx);

        // The risk, in a filled note: on or off, this is what the switch above means.
        let width = ui.available_width();
        let text = ui.painter().layout_job(Txt::new(tr(TERMS), 12.0).color(theme::fg_2()).line_height(18.0).job(width - 70.0));
        let (rect, _) = ui.allocate_exact_size(vec2(width, text.size().y + 24.0), Sense::hover());
        widgets::frame(ui.painter(), rect, 12.0, theme::WARN.gamma_multiply(0.09));
        widgets::icon(ui.painter(), egui::pos2(rect.left() + 26.0, rect.top() + 21.0), icons::WARNING, 17.0, theme::WARN);
        ui.painter().galley(egui::pos2(rect.left() + 50.0, rect.top() + 12.0), text, theme::fg_2());
        ui.add_space(12.0);

        // What the agents have is asked once a visit: it may have changed in a terminal.
        if state.checked != Some(cx.visit) {
            state.checked = Some(cx.visit);
            cx.ctl.bridge_command(Command::CheckClients);
        }

        if let Some(problem) = &status.problem {
            // Keys that can never be read: the way out is here, not only in a restart.
            let room = if status.keys_unreadable { 200.0 } else { 0.0 };
            widgets::field(ui, tr("It stays closed"), Some(problem), room, |ui| {
                if status.keys_unreadable && Button::new(tr("Reset the token")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                    cx.ctl.bridge_command(Command::ResetToken);
                }
            });
        }
        let consent = &cx.snap.addon_consent;
        // The way back, first and hard to miss, whatever the bridge says of itself and whatever it asks.
        if draft.vrchat_bridge || status.listening {
            let stop = Button::new(tr("Stop: take back control")).icon(icons::PROHIBIT).variant(Variant::Stop).size(Size::Lg).width(width).show(ui);
            if stop.clicked() {
                cx.ctl.bridge_command(Command::Stop);
            }
            ui.add_space(8.0);
        }
        requests(ui, cx, consent, width);
        if !status.listening {
            // Off: an agent that has it can still be cleaned up, and nothing is offered that could not answer.
            for client in clients(status) {
                if client.has_it() {
                    client_row(ui, cx, client, false);
                    widgets::separator(ui);
                }
            }
            if draft.vrchat_bridge {
                may_do(ui, cx, consent, width);
            }
            return;
        }

        // What it is doing now, with the way to hold it.
        let (line, color) = status_line(cx);
        let hold = status.paused == Some(Paused::Held);
        let shown = ui.painter().layout_job(Txt::new(line, 13.5).weight(weight::MEDIUM).color(color).job(width - 180.0));
        let (row, _) = ui.allocate_exact_size(vec2(width, shown.size().y.max(36.0) + 16.0), Sense::hover());
        ui.painter().circle_filled(egui::pos2(row.left() + 5.0, row.center().y), 4.0, color);
        ui.painter().galley(egui::pos2(row.left() + 20.0, row.center().y - shown.size().y * 0.5), shown, color);
        let mut controls = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let label = if hold { tr("Resume") } else { tr("Pause") };
        if Button::new(label).icon(if hold { icons::PLAY } else { icons::PAUSE }).variant(Variant::Secondary).size(Size::Sm).show(&mut controls).clicked() {
            cx.ctl.bridge_command(if hold { Command::Resume } else { Command::Pause });
        }
        ui.add_space(8.0);
        widgets::separator(ui);

        // A Mac's screenshots need macOS's Screen Recording for the service, which only the person can give.
        if status.screen_recording == Some(false) {
            widgets::field(
                ui,
                tr("Screen recording"),
                Some(tr("macOS does not let Orbiters - N4N0 see VRChat's window yet, so the agent cannot look at it. Allow it, switch Orbiters - N4N0 on in System Settings if macOS opens it, then quit and reopen Orbiters - N4N0.")),
                200.0,
                |ui| {
                    if Button::new(tr("Allow screen recording")).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                        cx.ctl.bridge_command(Command::AllowScreenRecording);
                    }
                },
            );
            widgets::separator(ui);
        }

        may_do(ui, cx, consent, width);
        // One click, per agent.
        for client in clients(status) {
            client_row(ui, cx, client, true);
            widgets::separator(ui);
        }

        let address = status.address.clone().unwrap_or_default();
        let token = status.token.clone().unwrap_or_default();
        widgets::field(ui, tr("Address"), Some(&address), 100.0, |ui| copy_button(ui, state, "address", tr("Copy"), &address));
        widgets::separator(ui);
        widgets::field(ui, tr("Token"), Some(tr("For any other MCP client, with the address above. Whoever has it can drive VRChat here, so keep it to yourself. A new one also updates the agents above.")), 240.0, |ui| {
            copy_button(ui, state, "token", tr("Copy"), &token);
            ui.add_space(8.0);
            if Button::new(tr("New token")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
                cx.ctl.bridge_command(Command::NewToken);
            }
        });
        widgets::separator(ui);
        let hotkey = if !status.capabilities.hotkey {
            tr("Pause above holds it until you resume.").to_string()
        } else if status.hotkey_taken {
            tr!("{hotkey} is taken by another program: your own input and Stop still work.", hotkey = HOTKEY)
        } else {
            tr!("{hotkey} pauses it until pressed again.", hotkey = HOTKEY)
        };
        widgets::field(ui, tr("Taking over"), Some(&tr!("Any key or mouse movement of yours pauses it and releases what it held. {hotkey}", hotkey = hotkey)), 0.0, |_| {});
        widgets::separator(ui);
        ui.add_space(12.0);
        widgets::text(ui.painter(), ui.cursor().min + vec2(0.0, 7.0), egui::Align2::LEFT_CENTER, &Txt::new(tr("Recent actions"), 13.5).weight(weight::MEDIUM));
        ui.add_space(24.0);
        // The last actions, newest at the bottom, in the page's own scroll (never a scroll area inside it); older ones
        // come above them a press of Show more at a time, as the notice log's do.
        state.shown = state.shown.max(BRIDGE_LINES);
        if status.log.len() > state.shown {
            let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
            let mut bu = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
            let more = tr!("Show more ({count} more)", count = status.log.len() - state.shown);
            if Button::new(&more).variant(Variant::Ghost).size(Size::Sm).id_salt("bridge-log-more").show(&mut bu).clicked() {
                state.shown += 40;
            }
            ui.add_space(6.0);
        }
        let mut galleys = Vec::new();
        if status.log.is_empty() {
            galleys.push((ui.painter().layout_job(Txt::new(tr("Nothing yet."), 11.5).mono().color(theme::fg_3()).line_height(17.0).job(width - 24.0)), theme::fg_3()));
        }
        for line in status.log.iter().skip(status.log.len().saturating_sub(state.shown)) {
            let color = if line.ok { theme::fg_2() } else { theme::WARN };
            // Today's actions: the time says enough.
            let when = super::super::local_time_unix(line.at);
            let time = when.rsplit(", ").next().unwrap_or(&when);
            let text = format!("{time}  {}", line.text);
            galleys.push((ui.painter().layout_job(Txt::new(text, 11.5).mono().color(color).line_height(17.0).job(width - 24.0)), color));
        }
        let height = galleys.iter().map(|(g, _)| g.size().y).sum::<f32>() + 24.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        ui.painter().rect_filled(rect, theme::radius(12.0), theme::ink_900());
        let mut y = rect.top() + 12.0;
        for (g, color) in galleys {
            let h = g.size().y;
            ui.painter().galley(pos2(rect.left() + 12.0, y), g, color);
            y += h;
        }
        ui.add_space(14.0);
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon::front_door::clients::Client;

    fn status(registration: Registration) -> ClientStatus {
        ClientStatus { client: Client::Codex, registration, busy: false, note: None, failed: false }
    }

    /// Every kind of thing is said, and only what is asked each time says so.
    #[test]
    fn every_permission_says_what_off_means() {
        for class in Class::ALL {
            let (name, means) = words(class);
            assert!(!name.is_empty() && means.contains(if class.standing() { "Off:" } else { "each time" }), "{class:?}");
            assert_eq!(means.contains("asks you"), class.asked(), "{class:?}");
        }
    }

    #[test]
    fn each_state_offers_only_what_can_work() {
        let row = |r, listening| row_of(&status(r), listening);
        let not_installed = row(Registration::NotInstalled, true);
        assert!(not_installed.text.contains("not installed") || not_installed.text.contains("Not installed"));
        assert!(not_installed.add.is_none() && !not_installed.remove);
        assert_eq!(row(Registration::NotAdded, true).add.as_deref(), Some("Add to Codex"));
        assert!(row(Registration::NotAdded, false).add.is_none(), "nothing would answer it");
        let added = row(Registration::Added, true);
        assert!(added.add.is_none() && added.remove);
        for old in [Old::Token, Old::Address, Old::Everything] {
            let outdated = row(Registration::Outdated(old), true);
            assert_eq!(outdated.add.as_deref(), Some("Update"));
            assert!(outdated.remove && outdated.text.contains("old"));
        }
        let failing = row(Registration::NotConnecting("HTTP 401".into()), true);
        assert!(failing.text.contains("HTTP 401") && failing.add.is_some() && failing.remove);
        let unreadable = row(Registration::Unreadable("broken".into()), true);
        assert!(unreadable.text.contains("broken") && unreadable.add.is_none() && !unreadable.remove);
    }
}
