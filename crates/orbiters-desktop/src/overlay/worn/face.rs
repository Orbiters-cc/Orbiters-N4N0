//! The person's own face on the avatar worn, for its mirror: who tells it, and how the drawing asks. The drawing's thread has it for as long as the
//! avatar is worn, and lets go of it with the avatar.
use super::Cx;
use orbiters_character::format::Character;
use orbiters_character::wear::FaceTold;

/// Tells the face, on the drawing's thread: it never waits for anything there (a picture of the headset waits for it).
pub trait Teller: Send {
    /// The avatar it is for: once, as it was read and before the first picture. Which blend shapes there are is asked here; the character itself is let
    /// go of after.
    fn avatar(&mut self, character: &Character);
    /// Once a picture, `dt` seconds after the last: writes into `face` what the face is now, or none for the avatar's own. `seen`: a mirror shows it;
    /// without one nobody sees the head, and nothing has to be worked out.
    fn now(&mut self, dt: f32, seen: bool, face: &mut Option<FaceTold>);
}

/// Who tells the face of the avatar that is about to be worn; none: it blinks and looks about by itself.
pub fn teller(_cx: &Cx) -> Option<Box<dyn Teller>> {
    None
}
