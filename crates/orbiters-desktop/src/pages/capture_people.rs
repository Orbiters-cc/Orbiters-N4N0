//! What a 3D picture of people says of them: how many its camera found while it flies, and how many it went around once it is taken
//! (batch 1233). Counts only: nothing knows who they are.

use orbiters_i18n::tr;

/// While the camera flies, under the picture's name.
pub fn found(found: usize, gone: usize) -> String {
    if found == 1 {
        return tr("1 person found: the camera goes around them").into();
    }
    if gone >= found {
        return orbiters_i18n::tr!("{count} people found: the camera has gone to everyone", count = found);
    }
    orbiters_i18n::tr!("{count} people found: the camera has gone to {gone} so far", count = found, gone = gone)
}

/// A picture of several people is taken; `when`: what its reconstruction waits for.
pub fn taken(people: usize, when: Option<&str>) -> String {
    match when {
        None => orbiters_i18n::tr!("3D picture of {count} people taken: it is being reconstructed.", count = people),
        Some(when) => orbiters_i18n::tr!("3D picture of {count} people taken: its reconstruction starts {when}.", count = people, when = when),
    }
}
