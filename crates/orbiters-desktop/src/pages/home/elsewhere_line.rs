//! What Home says of the avatar worn while it comes from another computer of the person's, or why it does not.

use crate::home_character::elsewhere::{computer, Line};
use crate::state::Snapshot;
use orbiters_i18n::{mark, tr};
use orbiters_ui::icons;
use orbiters_ui::widgets::{Button, Size, Variant};

/// Beside "it couldn't be brought".
pub const AGAIN: &str = mark("Try again");
/// A computer's name is no longer than this in a line: what is said of it stays to be read.
const NAME: usize = 26;

pub fn again(id: &'static str) -> Button<'static> {
    Button::new(tr(AGAIN)).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).size(Size::Sm).id_salt(id)
}

/// Asks for it once more.
pub fn ask_again(cx: &super::Cx) {
    let action = crate::devices::Action::Avatar(orbiters_avatar_link::Command::Again);
    cx.ctl.devices(crate::devices::Command { generation: cx.snap.devices.generation, action });
}

fn short(name: &str) -> String {
    match name.char_indices().nth(NAME) {
        Some(_) => format!("{}…", name.chars().take(NAME - 1).collect::<String>().trim_end()),
        None => name.to_string(),
    }
}

/// None when the computer is not known by its name any more.
pub fn words(snap: &Snapshot, line: Line) -> Option<String> {
    let computer = short(computer(snap)?);
    let computer = computer.as_str();
    let words = match line {
        Line::Coming => tr!("Coming from {computer}…", computer = computer),
        Line::Playing => tr!("{computer} has it. It comes when the game there is over.", computer = computer),
        Line::UpdateThere => tr!("Update N4N0 on {computer} to see it here.", computer = computer),
        Line::UpdateHere => tr("Update N4N0 here to see it.").to_string(),
        Line::Unreadable => tr!("{computer} couldn't read its Unity project.", computer = computer),
        Line::Not => tr!("It couldn't be brought from {computer}.", computer = computer),
    };
    // (A name cut short at the end of the sentence has its dots.)
    Some(words.replace("……", "…").replace("….", "…"))
}
