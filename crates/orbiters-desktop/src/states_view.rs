//! What the window's Avatar state page (`pages::states`), Settings' N4N0 (`pages::settings_n4n0`) and the overlay's Avatar state sheet
//! (`overlay::orbit::panels::states_sheet`) say alike.

use orbiters_i18n::tr;

/// The add-on's name as people know it, without its version (`locomotion-systems.json` ids and names).
fn addon_name(id_or_name: &str) -> &str {
    orbiters_n4n0_core::locomotion::addon_display_name(id_or_name)
}

/// What "Keep my pose" does, under its title on the Avatar state sheet and page.
pub const KEEP_POSE_SAYS: &str = orbiters_i18n::mark("You stay sitting or lying when you switch to an avatar with GoGo Loco, WetCat or Nirvash");

/// The line under "Keep my pose", the same on the overlay's sheet, the window's
/// Avatar state page and Settings: whether the worn avatar can keep its pose, in words for someone who does not know
/// the add-ons, and `true` when it can.
pub fn locomotion_line(locomotion: Option<&crate::state::LocomotionView>, avatar_known: bool) -> (String, bool) {
    match locomotion {
        Some(loco) => {
            let mut names = vec![addon_name(&loco.system_id).to_string()];
            for other in &loco.secondary_systems {
                let other = addon_name(other).to_string();
                if !names.contains(&other) {
                    names.push(other);
                }
            }
            (orbiters_i18n::tr!("This avatar can keep its pose ({addons})", addons = names.join(", ")), true)
        }
        None if avatar_known => (tr("This avatar has no sitting or lying add-on N4N0 knows").to_string(), false),
        None => (tr("VRChat's avatar is not known yet").to_string(), false),
    }
}

/// The Avatar state sheet's and page's line under the switch: what carrying the pose onto the avatar worn came to
/// (kept, or why not), once a switch carried one, else whether this avatar can keep a pose. `true` when all is well.
pub fn states_line(states: &crate::state::StatesView) -> (String, bool) {
    match &states.pose_carry {
        Some(report) => (orbiters_n4n0::status::pose_report_notice(report).1, report.kept()),
        None => locomotion_line(states.locomotion.as_ref(), states.avatar_id.is_some()),
    }
}
