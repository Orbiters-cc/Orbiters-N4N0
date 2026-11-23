//! What the tour tools (tour.rs) ask of the app: the Orbiters environment, a picture published as Photos & captures' Share
//! publicly does it, its files freed. Each is the app's own ([`Host`]), by the picture's name in the captures folder.

use super::game::{DiskSeen, EnvironmentSeen, Failure, PublishSeen};
use super::real_game::common_failure;
use crate::addon::host::{CaptureId, Host, Refusal};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct RealPublish(pub Arc<dyn Host>);

impl RealPublish {
    fn capture(&self, session: &Path) -> Option<CaptureId> {
        CaptureId::of(session, &self.0.state().captures)
    }
}

fn not_a_picture() -> Failure {
    Failure::new("not_a_picture", "Its folder is not a session this app can read.", "Leave it.")
}

fn failure(refusal: Refusal) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    match refusal {
        Refusal::NotACapture => not_a_picture(),
        Refusal::NotOwned => Failure::new("unknown_picture", "Orbiters - N4N0 has no record that this bridge took it: it is the person's.", "Leave it."),
        Refusal::KeptFiles(problems) => Failure::new(
            "picture_not_on_orbiters",
            format!("Its upload on Orbiters has no picture and none could be given from its folder: {problems}"),
            "Keep its files (capture_files frees most of them) and tell the person.",
        ),
        Refusal::LabelsWaiting(count) => Failure::new(
            "labels_waiting",
            format!("{count} world label changes are still waiting to be sent: switching now would send them to the other environment."),
            "Wait until world_labels says pending 0 (Orbiters - N4N0 sends them by itself), then switch.",
        )
        .retry_after(30),
        Refusal::Publishing => Failure::new("publish_under_way", "It is being published.", "Wait for it (pictures), then try again.").retry_after(30),
        Refusal::Recording => Failure::new("picture_under_way", "This picture is still recording.", "Wait for it: wait_for with until picture_saved."),
        Refusal::Failed(why) => Failure::new("not_freed", why, "Leave it and tell the person if it stays."),
        other => Failure::new("not_freed", format!("{other:?}"), "Leave it and tell the person if it stays."),
    }
}

impl super::game::Publish for RealPublish {
    fn environment(&self) -> EnvironmentSeen {
        self.0.environment()
    }

    fn set_environment(&self, development: bool) -> Result<(), Failure> {
        self.0.set_environment(development).map_err(failure)
    }

    fn sessions_dir(&self) -> PathBuf {
        self.0.state().captures
    }

    fn publish(&self, session: &Path, world_id: &str, world_name: &str, public: bool) -> Result<(), Failure> {
        let capture = self.capture(session).ok_or_else(not_a_picture)?;
        self.0.publish(&capture, world_id, world_name, public).map_err(failure)
    }

    fn published(&self, session: &Path) -> PublishSeen {
        self.capture(session).map_or(PublishSeen::None, |c| self.0.published(&c))
    }

    fn delete(&self, session: &Path, everything: bool) -> Result<u64, Failure> {
        let capture = self.capture(session).ok_or_else(not_a_picture)?;
        self.0.free_capture(&capture, everything).map_err(failure)
    }

    fn size(&self, session: &Path) -> u64 {
        self.capture(session).map_or(0, |c| self.0.capture_size(&c))
    }

    fn disks(&self) -> Vec<DiskSeen> {
        self.0.disks()
    }
}
