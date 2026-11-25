//! What the tour tools (tour.rs) ask of the app: the Orbiters environment, a picture published as Photos & captures' Share
//! publicly does it, its files freed. Each is the app's own ([`Host`]), for the pictures its own record says are the bridge's.

use super::game::{DiskSeen, EnvironmentSeen, Failure, PublishSeen};
use super::real_game::{common_failure, Pictures};
use orbiters_addon::host::{CaptureHandle, Host, Refusal};
use orbiters_core::account::Server;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct RealPublish {
    host: Arc<dyn Host>,
    pictures: Pictures,
}

impl RealPublish {
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self { host, pictures: Pictures::default() }
    }

    fn capture(&self, session: &Path) -> Result<CaptureHandle, Failure> {
        self.pictures.handle(&*self.host, session).ok_or_else(|| failure(Refusal::NotYours))
    }
}

pub(super) fn server(development: bool) -> Server {
    if development {
        Server::Development
    } else {
        Server::Production
    }
}

fn failure(refusal: Refusal) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    match refusal {
        Refusal::NotACapture => Failure::new("not_a_picture", "Its folder is not a session this app can read.", "Leave it."),
        Refusal::NotYours => Failure::new(
            "unknown_picture",
            "Orbiters - N4N0 has no record that this bridge took it for this account (it keeps one from this version on): it is the person's.",
            "Leave it; they publish and delete it themselves in Photos & captures.",
        ),
        Refusal::KeptFiles => Failure::new(
            "picture_not_on_orbiters",
            "Its upload on Orbiters has no picture and none could be given from its folder.",
            "Keep its files (capture_files frees most of them) and tell the person.",
        ),
        Refusal::LabelsWaiting => Failure::new(
            "labels_waiting",
            "World label changes are still waiting to be sent: switching now would send them to the other environment.",
            "Wait until world_labels says pending 0 (Orbiters - N4N0 sends them by itself), then switch.",
        )
        .retry_after(30),
        Refusal::Publishing => Failure::new("publish_under_way", "It is being published.", "Wait for it (pictures), then try again.").retry_after(30),
        Refusal::Recording => Failure::new("picture_under_way", "This picture is still recording.", "Wait for it: wait_for with until picture_saved."),
        Refusal::Reconstructing => Failure::new("reconstruction_waiting", "Its reconstruction needs these files.", "Free it once its reconstruction is done.").retry_after(60),
        Refusal::NotMade => Failure::new("not_reconstructed", "Its 3D view is not made, so its recording is all it has.", "Free it once its reconstruction is done."),
        Refusal::NotPublished => Failure::new("not_published", "It is not published in the active environment: deleting it whole would lose it.", "publish_3d_picture first (or what capture_files, which keeps its 3D view)."),
        Refusal::Failed(why) => Failure::new("not_freed", why, "Leave it and tell the person if it stays."),
        other => Failure::new("not_freed", format!("{other:?}"), "Leave it and tell the person if it stays."),
    }
}

impl super::game::Publish for RealPublish {
    fn environment(&self) -> EnvironmentSeen {
        let env = self.host.environment();
        let server = server(env.development);
        EnvironmentSeen {
            development: env.development,
            server: server.api().to_string(),
            website: server.website().to_string(),
            // That one is signed in there; whose it is is the person's.
            account: env.signed_in.then_some((None, None)),
            other_signed_in: env.other_signed_in,
            labels_pending: u32::from(env.labels_pending),
        }
    }

    fn set_environment(&self, development: bool) -> Result<(), Failure> {
        self.host.set_environment(development).map_err(failure)
    }

    fn sessions_dir(&self) -> PathBuf {
        self.pictures.folder(&*self.host)
    }

    /// As the app's own record has it, in whichever captures folder it was made.
    fn dir_of(&self, session: &str) -> PathBuf {
        self.pictures.named(&*self.host, session).unwrap_or_else(|| self.sessions_dir().join(session))
    }

    /// The app's own record says which are the bridge's: one from before it is the person's.
    fn takes_old_pictures(&self) -> bool {
        false
    }

    fn publish(&self, session: &Path, _world_id: &str, _world_name: &str, public: bool) -> Result<(), Failure> {
        self.host.publish(&self.capture(session)?, public).map_err(failure)
    }

    fn published(&self, session: &Path) -> PublishSeen {
        self.capture(session).ok().and_then(|c| self.host.published(&c).ok()).unwrap_or(PublishSeen::None)
    }

    fn delete(&self, session: &Path, everything: bool) -> Result<u64, Failure> {
        self.host.free_capture(&self.capture(session)?, everything).map_err(failure)
    }

    fn size(&self, session: &Path) -> u64 {
        self.capture(session).ok().and_then(|c| self.host.capture_size(&c).ok()).unwrap_or(0)
    }

    fn disks(&self) -> Vec<DiskSeen> {
        self.host.space()
    }
}
