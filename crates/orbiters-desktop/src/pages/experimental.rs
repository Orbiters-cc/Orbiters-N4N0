//! Settings, Experimental: what the server says this account may try. For now that is the app's add-on (`crate::addon`), which
//! an account without it never sees a trace of: the section is drawn only when the service says the server said yes. Its card
//! where it is installed is `integrated.rs`; here is what both have, and what stands there where it is not.

use super::{section, Cx};
use crate::addon::front_door::clients::{Change, Client, ClientStatus, Registration};
use crate::addon::shown::{Command, Part, Run, Status, Why};
use egui::{vec2, Sense, Ui};
use orbiters_core::settings::ExperimentalSettings;
use orbiters_i18n::tr;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

mod integrated;
pub(crate) use integrated::item_line;

#[derive(Default)]
pub struct State {
    /// Which copy button was just pressed, and when.
    copied: Option<(&'static str, f64)>,
    /// The visit of the page whose look at the agents was asked for.
    checked: Option<u64>,
    /// How many of the bridge's last actions show.
    shown: usize,
}

/// What a client's row says, and which buttons it has.
struct Row {
    text: String,
    color: egui::Color32,
    /// The main button's words, when it has one.
    add: Option<String>,
    remove: bool,
}

fn row_shown(ui: &mut Ui, cx: &Cx, status: &ClientStatus, row: Row) {
    let width = ui.available_width();
    let text_width = width - 240.0;
    let said = ui.painter().layout_job(Txt::new(row.text, 12.5).color(row.color).line_height(18.0).job(text_width));
    let note_color = if status.failed { theme::WARN } else { theme::fg_3() };
    let noted = status.note.as_deref().map(|n| ui.painter().layout_job(Txt::new(n, 12.0).color(note_color).line_height(17.0).job(text_width)));
    let body = 20.0 + said.size().y + noted.as_ref().map_or(0.0, |n| n.size().y + 2.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, body.max(40.0) + 20.0), Sense::hover());
    let mut y = rect.center().y - body * 0.5;
    widgets::text(ui.painter(), egui::pos2(rect.left(), y + 9.0), egui::Align2::LEFT_CENTER, &Txt::new(status.client.name(), 13.5).weight(weight::MEDIUM));
    y += 20.0;
    let said_height = said.size().y;
    ui.painter().galley(egui::pos2(rect.left(), y), said, row.color);
    y += said_height + 2.0;
    if let Some(noted) = noted {
        ui.painter().galley(egui::pos2(rect.left(), y), noted, note_color);
    }
    let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    if status.busy {
        Button::new(tr("Working…")).variant(Variant::Secondary).size(Size::Sm).enabled(false).show(&mut buttons);
        return;
    }
    let command = |change| Command::Client { client: status.client, change };
    if row.remove && Button::new(tr("Remove")).variant(Variant::Ghost).size(Size::Sm).show(&mut buttons).clicked() {
        cx.ctl.bridge_command(command(Change::Remove));
    }
    if row.remove && row.add.is_some() {
        buttons.add_space(8.0);
    }
    if let Some(add) = row.add {
        if Button::new(&add).variant(Variant::Primary).size(Size::Sm).show(&mut buttons).clicked() {
            cx.ctl.bridge_command(command(Change::Add));
        }
    }
}

/// The agents, in a fixed order.
fn clients(status: &Status) -> Vec<&ClientStatus> {
    [Client::ClaudeCode, Client::Codex].iter().filter_map(|c| status.clients.iter().find(|s| s.client == *c)).collect()
}

/// The section; true when `draft` changed.
pub fn show(ui: &mut Ui, cx: &Cx, index: usize, state: &mut State, draft: &mut ExperimentalSettings) -> bool {
    if cx.snap.bridge.part.installed() {
        return integrated::show(ui, cx, index, state, draft);
    }
    absent(ui, cx, index, state);
    false
}

/// What is said of an add-on that is not installed.
fn part_said(status: &Status) -> String {
    match &status.part {
        // Left over, for an account that has none of it: nothing is offered to it.
        _ if !status.allowed => tr("The VRChat bridge is not installed in this Orbiters - N4N0.").into(),
        Part::None => tr("No VRChat bridge is available for this Orbiters - N4N0 today.").into(),
        Part::Unknown => tr("Orbiters has not said whether a VRChat bridge is available. It is asked again by itself.").into(),
        Part::Offered { version, bytes } => tr!("Version {version} is available ({size} MB). It is fetched from Orbiters and checked before it is installed on this computer.", version = version, size = megabytes(*bytes)),
        Part::Getting { version, bytes, of } => tr!("Getting version {version}: {percent} %", version = version, percent = percent(*bytes, *of)),
        Part::Installed { .. } => String::new(),
    }
}

fn megabytes(bytes: u64) -> u64 {
    (bytes as f64 / 1e6).ceil() as u64
}

fn percent(bytes: u64, of: u64) -> u64 {
    if of == 0 { 0 } else { bytes.min(of) * 100 / of }
}

/// Why an installed add-on does not run, in a sentence.
fn why_said(why: &Why) -> String {
    match why {
        Why::NotAnswered => tr("Orbiters has not answered whether it may run. It is asked again by itself.").into(),
        Why::NotAllowed => tr("This version may not run any more. A newer one, of it or of Orbiters - N4N0, may.").into(),
        Why::Protocol => tr("This version does not fit this Orbiters - N4N0. A newer one of either may.").into(),
        Why::Over => tr("What allows this version is over, and Orbiters gave nothing newer yet.").into(),
        Why::Clock => tr("This computer's clock is wrong: it is before a time already seen.").into(),
        Why::Files => tr("Its files are not the ones that were checked: install it again, and they are fetched and checked anew.").into(),
        Why::Ends { said } => tr!("It does not stay running: {reason}", reason = said),
    }
}

/// Whether it runs, in a word.
fn run_said(run: &Run) -> String {
    match run {
        Run::Off => tr("Off").into(),
        Run::Starting => tr("Starting…").into(),
        Run::Running => tr("Running").into(),
        Run::Not { why } => why_said(why),
    }
}

/// The section where none is installed: whether one is offered, and what is left of one on this computer to turn off or take
/// away.
fn absent(ui: &mut Ui, cx: &Cx, index: usize, state: &mut State) {
    let status = &cx.snap.bridge;
    section(ui, cx, index, icons::FLASK, tr("Experimental"), None, |ui| {
        widgets::field(ui, tr("VRChat bridge"), Some(&part_said(status)), 120.0, |ui| match &status.part {
            Part::Offered { .. } if status.allowed => {
                if Button::new(tr("Install")).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Primary).size(Size::Sm).show(ui).clicked() {
                    cx.ctl.bridge_command(Command::Install);
                }
            }
            Part::Getting { .. } if status.allowed => {
                if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("bridge-install-cancel").show(ui).clicked() {
                    cx.ctl.bridge_command(Command::CancelInstall);
                }
            }
            _ => {}
        });
        not_installed(ui, status);
        // What the agents have is asked once a visit, only where they may ever have been given something.
        if state.checked != Some(cx.visit) && status.saved {
            state.checked = Some(cx.visit);
            cx.ctl.bridge_command(Command::CheckClients);
        }
        if let Some(problem) = &status.problem {
            widgets::separator(ui);
            let room = if status.keys_unreadable { 200.0 } else { 0.0 };
            widgets::field(ui, tr("It stays closed"), Some(problem), room, |ui| {
                if status.keys_unreadable && Button::new(tr("Reset the token")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                    cx.ctl.bridge_command(Command::ResetToken);
                }
            });
        }
        if status.listening || status.keys_unreadable {
            widgets::separator(ui);
            // Closed, nobody is told anything: only what is true now is said.
            let told = status.listening.then(|| tr("An agent it was added to still finds its address on this computer, and is told that it is not installed."));
            widgets::field(ui, tr("Added before"), told, 140.0, |ui| {
                if Button::new(tr("Turn off")).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
                    cx.ctl.bridge_command(Command::Stop);
                }
            });
        }
        for client in clients(status).into_iter().filter(|c| c.has_it()) {
            widgets::separator(ui);
            row_shown(ui, cx, client, absent_row(client, status.listening));
        }
        ui.add_space(6.0);
    });
}

/// Why it was not installed, or not taken off, when it was asked to be.
fn not_installed(ui: &mut Ui, status: &Status) {
    if let Some(why) = &status.install_failed {
        widgets::separator(ui);
        widgets::field(ui, tr("That did not work"), Some(why), 0.0, |_| {});
    }
}

/// An agent that still has it, where the bridge is not installed: nothing to add or update, only to take away.
fn absent_row(status: &ClientStatus, listening: bool) -> Row {
    let text = match &status.registration {
        // Closed, nothing answers it: only what is true now is said.
        Registration::Added if !listening => tr("It still has the bridge, which does not answer."),
        Registration::Added => tr("It still has the bridge, and is told that it is not installed."),
        _ => tr("It still has the bridge, with an address or token that does not work."),
    };
    Row { text: text.into(), color: theme::fg_2(), add: None, remove: true }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon::front_door::clients::Old;

    #[test]
    fn without_the_bridge_an_agent_s_row_only_takes_it_away() {
        for registration in [Registration::Added, Registration::Outdated(Old::Everything), Registration::NotConnecting("HTTP 401".into())] {
            for listening in [true, false] {
                let row = absent_row(&status(registration.clone()), listening);
                assert!(status(registration.clone()).has_it());
                assert!(row.remove && row.add.is_none());
                assert!(row.text.contains(if registration != Registration::Added { "does not work" } else if listening { "not installed" } else { "does not answer" }), "{}", row.text);
            }
        }
        for registration in [Registration::Unknown, Registration::NotInstalled, Registration::NotAdded, Registration::Unreadable("x".into())] {
            assert!(!status(registration).has_it());
        }
    }

    fn status(registration: Registration) -> ClientStatus {
        ClientStatus { client: Client::Codex, registration, busy: false, note: None, failed: false }
    }
}
