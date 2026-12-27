//! Shared by Home and YouTube. Keep status and failure reasons localizable in either renderer.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Checking,
    Missing,
    /// Steam was asked for it: the person confirms there, then Steam downloads it.
    InSteam,
    Downloading { done: u64, total: u64 },
    Installing,
    Starting,
    Ready,
    Installed,
    Failed(Failure),
}

impl Status {
    pub fn in_progress(self) -> bool {
        matches!(self, Self::InSteam | Self::Downloading { .. } | Self::Installing | Self::Starting)
    }

    pub fn shown(self) -> bool {
        matches!(
            self,
            Self::Missing | Self::InSteam | Self::Downloading { .. } | Self::Installing | Self::Starting | Self::Ready | Self::Failed(_)
        )
    }

    pub fn can_install(self) -> bool {
        matches!(self, Self::Missing | Self::Failed(_))
    }

    /// Its own download can be stopped (one of Steam's is Steam's to stop).
    pub fn can_stop(self) -> bool {
        matches!(self, Self::Downloading { .. })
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
            Self::InSteam => tr("Confirm in Steam").to_string(),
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
            Self::InSteam => tr("Steam installs VRCVideoCacher: confirm in the window it opened.").to_string(),
            Self::Installing => tr("Installing VRCVideoCacher…").to_string(),
            Self::Starting => tr("Starting VRCVideoCacher…").to_string(),
            Self::Ready => tr("VRCVideoCacher is running and set to start with VRChat.").to_string(),
            Self::Failed(f) => format!("{}\n{}", f.says(), tr("Press to try again.")),
            _ if steam_here() => tr("Installs VRCVideoCacher from Steam (free) to help YouTube playback, starts it, and sets it to start with VRChat.").to_string(),
            _ => tr("Installs VRCVideoCacher from its publisher's GitHub to help YouTube playback, starts it, and sets it to start with VRChat.").to_string(),
        }
    }
}

/// Whether Steam is on this computer (looked for once: it is asked in every frame a pointer rests on the button). A test
/// or a picture has none.
fn steam_here() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !cfg!(test) && *HERE.get_or_init(|| orbiters_core::paths::roots().is_none() && orbiters_core::vrchat_start::steam_exe().is_some())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    Download,
    Verify,
    Write,
    Start,
    /// Steam did not install it: not confirmed there, or not finished.
    Steam,
}

impl Failure {
    pub fn says(self) -> &'static str {
        use orbiters_i18n::tr;
        match self {
            Self::Download => tr("Download failed. Check your connection and retry."),
            Self::Verify => tr("The download did not match the official release. Retry."),
            Self::Write => tr("Could not save VRCVideoCacher. Check free space and retry."),
            Self::Start => tr("VRCVideoCacher could not start. Retry."),
            Self::Steam => tr("Steam did not install VRCVideoCacher. Try again and confirm in Steam."),
        }
    }
}
