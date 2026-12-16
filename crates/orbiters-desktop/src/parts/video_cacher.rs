//! Shared by Home and YouTube. Keep failure reasons localizable in either renderer.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Checking,
    Missing,
    Installing,
    Installed,
    Failed(Failure),
}

impl Status {
    pub fn shown(self) -> bool {
        matches!(self, Self::Missing | Self::Installing | Self::Failed(_))
    }

    pub fn can_install(self) -> bool {
        matches!(self, Self::Missing | Self::Failed(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure { Download, Verify, Write, Start }

impl Failure {
    pub fn says(self) -> &'static str {
        use orbiters_i18n::tr;
        match self {
            Self::Download => tr("Download failed. Check your connection and retry."),
            Self::Verify => tr("The download did not match the official release. Retry."),
            Self::Write => tr("Could not save VRCVideoCacher. Check free space and retry."),
            Self::Start => tr("VRCVideoCacher could not start. Retry."),
        }
    }
}
