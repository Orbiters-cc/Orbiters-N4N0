//! Shared by Home and YouTube. Keep status and failure reasons localizable in either renderer.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Checking,
    Missing,
    Downloading { done: u64, total: u64 },
    Installing,
    Starting,
    Ready,
    Installed,
    Failed(Failure),
}

impl Status {
    pub fn in_progress(self) -> bool {
        matches!(self, Self::Downloading { .. } | Self::Installing | Self::Starting)
    }

    pub fn shown(self) -> bool {
        matches!(
            self,
            Self::Missing | Self::Downloading { .. } | Self::Installing | Self::Starting | Self::Ready | Self::Failed(_)
        )
    }

    pub fn can_install(self) -> bool {
        matches!(self, Self::Missing | Self::Failed(_))
    }

    pub fn percent(self) -> Option<u8> {
        match self {
            Self::Downloading { done, total } if total > 0 => Some(((done.saturating_mul(100)) / total).min(100) as u8),
            _ => None,
        }
    }

    pub fn fraction(self) -> Option<f32> {
        match self {
            Self::Downloading { done, total } if total > 0 => Some((done as f64 / total as f64).clamp(0.0, 1.0) as f32),
            _ => None,
        }
    }

    /// Compact label for the Home Tools chip and the YouTube search button.
    pub fn short_label(self) -> String {
        use orbiters_i18n::tr;
        match self {
            Self::Downloading { .. } => match self.percent() {
                Some(percent) => orbiters_i18n::tr!("Downloading {percent}%", percent = percent),
                None => tr("Downloading…").to_string(),
            },
            Self::Installing => tr("Installing…").to_string(),
            Self::Starting => tr("Starting…").to_string(),
            Self::Ready => tr("Ready").to_string(),
            _ => tr("Fix video players").to_string(),
        }
    }

    /// Detailed progress or explanation for hover tooltips.
    pub fn detail_label(self) -> String {
        use orbiters_i18n::tr;
        match self {
            Self::Downloading { done, total } if total > 0 => {
                let pct = self.percent().unwrap_or(0);
                let done_mb = format!("{:.1} MB", done as f64 / (1024.0 * 1024.0));
                let total_mb = format!("{:.1} MB", total as f64 / (1024.0 * 1024.0));
                orbiters_i18n::tr!("Downloading VRCVideoCacher… {percent}% ({done} / {total})", percent = pct, done = done_mb, total = total_mb)
            }
            Self::Downloading { .. } => tr("Downloading VRCVideoCacher…").to_string(),
            Self::Installing => tr("Installing VRCVideoCacher…").to_string(),
            Self::Starting => tr("Starting VRCVideoCacher…").to_string(),
            Self::Ready => tr("VRCVideoCacher is running and set to start with VRChat.").to_string(),
            Self::Failed(f) => format!("{}\n{}", f.says(), tr("Press to try again.")),
            _ => tr("Installs VRCVideoCacher to help YouTube playback, starts it, and sets it to start with VRChat.").to_string(),
        }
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
