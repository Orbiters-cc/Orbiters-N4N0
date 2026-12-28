//! What Home says of the avatar worn while it comes from another computer of the person's, or why it does not.

use crate::home_character::elsewhere::{computer, Line};
use crate::state::Snapshot;
use orbiters_i18n::tr;

/// None when the computer is not known by its name any more.
pub fn words(snap: &Snapshot, line: Line) -> Option<String> {
    let computer = computer(snap)?;
    Some(match line {
        Line::Coming => tr!("Coming from {computer}…", computer = computer),
        Line::Playing => tr!("{computer} has it. It comes when the game there is over.", computer = computer),
        Line::UpdateThere => tr!("Update N4N0 on {computer} to see it here.", computer = computer),
        Line::UpdateHere => tr("Update N4N0 here to see it.").to_string(),
        Line::Unreadable => tr!("{computer} couldn't read its Unity project.", computer = computer),
        Line::Not => tr!("It couldn't be brought from {computer}. Try again", computer = computer),
    })
}
