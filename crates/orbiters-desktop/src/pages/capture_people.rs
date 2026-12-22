//! What a 3D picture of people says of them: how many its camera found while it flies, and how many it went around once it is taken
//! (batch 1233). Counts only: nothing knows who they are.

use orbiters_i18n::tr;

/// While the camera flies, under the picture's name.
pub fn found(found: usize, gone: usize) -> String {
    if found == 1 {
        return tr("1 person found, going around them").into();
    }
    if gone >= found {
        return orbiters_i18n::tr!("{count} people found, all done", count = found);
    }
    orbiters_i18n::tr!("{count} people found, {gone} done so far", count = found, gone = gone)
}
