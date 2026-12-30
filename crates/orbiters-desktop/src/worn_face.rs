//! Who tells what the worn avatar's face does: said by the overlay, carried by the state and the messages, shown by the settings.
use serde::{Deserialize, Serialize};

/// Who tells what the person's face does, for the settings to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaceFrom {
    /// And what would help, if anything is known to.
    Nobody(FaceHelp),
    VirtualDesktop,
    SteamLink,
    PicoConnect,
    Alvr,
    Beyond,
    Babble,
    VrcFaceTracking,
    /// A program that sends VRChat what VRChat takes from anybody.
    Another,
}
impl Default for FaceFrom {
    fn default() -> Self {
        Self::Nobody(FaceHelp::Nothing)
    }
}
impl FaceFrom {
    /// All that tell one.
    pub const ALL: [Self; 8] =
        [Self::VirtualDesktop, Self::SteamLink, Self::PicoConnect, Self::Alvr, Self::Beyond, Self::Babble, Self::VrcFaceTracking, Self::Another];
}

/// Where a face could come from with the headset that is connected, while it does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaceHelp {
    #[default]
    Nothing,
    VirtualDesktop,
    SteamLink,
    PicoConnect,
    Alvr,
    /// Any other headset: VRCFaceTracking knows most.
    VrcFaceTracking,
    /// VRCFaceTracking runs and says nothing.
    Silent,
}
