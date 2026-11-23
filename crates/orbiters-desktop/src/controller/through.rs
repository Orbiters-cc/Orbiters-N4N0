//! Orbiters, as an account, for what changes something there: each such request is made through [`Through`], and takes leave
//! first. The person's own share has it; what the app's add-on asked for takes it anew, right before the request is sent
//! ([`Sending`] is made by a permit of the add-on's host, or here for the person, and by nothing else), however long the
//! work waited, was prepared or was tried before.

use orbiters_core::account::Api;
use orbiters_core::maps::{Added, Part, PreviewFiles, Uploaded, UploadedPictures};
use orbiters_core::shares::{self, Item, Kind};
use std::path::Path;
use std::sync::Arc;

/// Leave to send one request, now.
pub(super) struct Sending(());

impl Sending {
    /// Under a permit of the add-on's host: for the very thing it was given for.
    pub(super) fn under(_permit: &super::addon_host::Permit<'_>) -> Self {
        Self(())
    }
}

/// How leave is taken.
#[derive(Clone)]
pub(super) enum Leave {
    /// The person asked, themselves.
    Person,
    /// Asked of the add-on's host, each time.
    Asked(Arc<dyn Fn() -> anyhow::Result<Sending> + Send + Sync>),
}

impl Leave {
    pub(super) fn now(&self) -> anyhow::Result<Sending> {
        match self {
            Leave::Person => Ok(Sending(())),
            Leave::Asked(ask) => ask(),
        }
    }
}

/// Orbiters as an account, with what it takes to change something there.
#[derive(Clone)]
pub(super) struct Through {
    api: Api,
    token: String,
    leave: Leave,
}

impl Through {
    pub(super) fn new(api: Api, token: String, leave: Leave) -> Self {
        Self { api, token, leave }
    }

    /// Leave that could be had now, before work is done that would be for nothing without it. It sends nothing.
    pub(super) fn worth_it(&self) -> anyhow::Result<()> {
        self.leave.now().map(drop)
    }

    // ---- what only reads ----

    pub(super) fn capture_item(&self, kind: Kind, id: u64) -> anyhow::Result<Item> {
        self.api.capture_item(&self.token, kind, id)
    }

    pub(super) fn capture_by_source_key(&self, world: &str, kind: Kind, key: &str) -> anyhow::Result<Option<Item>> {
        self.api.capture_by_source_key(&self.token, world, kind, key)
    }

    // ---- what changes something ----

    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_preview(&self, world: &str, files: PreviewFiles, sky: Option<&Path>, picture: Option<Vec<u8>>, metadata: &serde_json::Value, progress: impl FnMut(u64, u64) + Send + 'static) -> anyhow::Result<Uploaded> {
        let _sending = self.leave.now()?;
        self.api.add_preview(&self.token, world, files, sky, picture, metadata, progress)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn replace_capture_files(&self, id: u64, revision: u64, files: PreviewFiles, sky: Option<&Path>, picture: Option<Vec<u8>>, metadata: &serde_json::Value, progress: impl FnMut(u64, u64) + Send + 'static) -> anyhow::Result<Item> {
        let _sending = self.leave.now()?;
        self.api.replace_capture_files(&self.token, id, revision, files, sky, picture, metadata, progress)
    }

    pub(super) fn add_pictures(&self, world: &str, parts: Vec<Part>, taken: &[String], progress: impl FnMut(u64, u64) + Send + 'static) -> anyhow::Result<Added> {
        let _sending = self.leave.now()?;
        self.api.add_pictures(&self.token, world, parts, taken, progress)
    }

    pub(super) fn add_shared_pictures(&self, world: &str, parts: Vec<Part>, metadata: &serde_json::Value) -> anyhow::Result<UploadedPictures> {
        let _sending = self.leave.now()?;
        self.api.add_shared_pictures(&self.token, world, parts, metadata)
    }

    pub(super) fn share_capture(&self, kind: Kind, id: u64, share: &shares::Share) -> anyhow::Result<shares::Shared> {
        let _sending = self.leave.now()?;
        self.api.share_capture(&self.token, kind, id, share)
    }

    pub(super) fn set_capture_picture(&self, id: u64, jpeg: Vec<u8>) -> anyhow::Result<Item> {
        let _sending = self.leave.now()?;
        self.api.set_capture_picture(&self.token, id, jpeg)
    }

    /// Takes back from the public what this very work put there a moment ago (its splats changed while it was sent): it undoes
    /// what leave was had for, as that account, and asks no more.
    pub(super) fn take_back(&self, kind: Kind, id: u64, withdraw: &shares::Unshare) -> anyhow::Result<Item> {
        self.api.unshare_capture(&self.token, kind, id, withdraw)
    }
}

#[cfg(test)]
mod tests {
    /// Every request that changes something of a capture, a picture or a world on Orbiters is made here, where leave is taken:
    /// what uploads and shares has no other way to make one.
    #[test]
    fn what_changes_something_on_orbiters_goes_through_here() {
        let sources = [("shares.rs", include_str!("shares.rs")), ("maps.rs", include_str!("maps.rs")), ("paced_publish.rs", include_str!("paced_publish.rs"))];
        for (name, source) in sources {
            let code = source.split("mod tests {").next().unwrap();
            for call in ["add_preview(", "replace_capture_files(", "add_pictures(", "add_shared_pictures(", "share_capture(", "set_capture_picture("] {
                for (i, line) in code.lines().enumerate() {
                    let direct = line.contains(&format!("api.{call}")) || line.contains(&format!("Api.{call}"));
                    // The person's own, from the library, with no add-on in it: named here one by one.
                    let persons = name == "shares.rs" && call == "set_capture_picture(" && line.contains("item = api.set_capture_picture(token, item.id, jpeg)?;");
                    assert!(!direct || persons, "{name}:{}: {}", i + 1, line.trim());
                }
            }
        }
    }
}
