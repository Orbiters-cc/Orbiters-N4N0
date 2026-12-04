//! Orbiters, as an account, for what changes something there: each such request is made through [`Through`], whose leave is
//! taken as the request is handed to the network (`orbiters_core::handoff`), after whatever was prepared, waited for or
//! connected. The person's own share has it; what the app's add-on asked for takes it anew each time ([`Sending`] is made by a
//! permit of the add-on's host, or here for the person, and by nothing else), however long the work waited or was tried before.

use orbiters_core::account::Api;
use orbiters_core::handoff::Handoff;
use orbiters_core::maps::{Added, Part, PreviewFiles, Uploaded, UploadedPictures};
use orbiters_core::shares::{self, Item, Kind};
use std::path::Path;
use std::sync::Arc;

/// Leave for one request, as it goes.
pub(super) struct Sending(());

impl Sending {
    /// Under a permit of the add-on's host: for the very thing it was given for.
    pub(super) fn under(_permit: &super::addon_host::Permit<'_>) -> Self {
        Self(())
    }
}

/// A test's, called as a request is about to go.
pub(super) type Wire = Option<Arc<dyn Fn() + Send + Sync>>;
type Ask = Arc<dyn Fn() -> anyhow::Result<Sending> + Send + Sync>;

/// How leave is taken.
#[derive(Clone)]
pub(super) enum Leave {
    /// The person asked, themselves.
    Person,
    /// Asked of the add-on's host, each time: for what it asked for, and for undoing what that did (with its own answer, which
    /// needs less: only that it is the same account's).
    Asked { send: Ask, undo: Ask, wire: Wire },
}

impl Leave {
    pub(super) fn now(&self) -> anyhow::Result<Sending> {
        match self {
            Leave::Person => Ok(Sending(())),
            Leave::Asked { send, .. } => send(),
        }
    }

    /// Leave for one request, taken as it is handed to the network.
    pub(super) fn handoff(&self) -> Handoff {
        let leave = self.clone();
        Handoff::new(move || leave.now().map(drop)).with_wire(self.wire())
    }

    fn undoing(&self) -> Option<Handoff> {
        match self.clone() {
            Leave::Person => None,
            Leave::Asked { undo, wire, .. } => Some(Handoff::new(move || undo().map(drop)).with_wire(wire)),
        }
    }

    fn wire(&self) -> Wire {
        match self {
            Leave::Person => None,
            Leave::Asked { wire, .. } => wire.clone(),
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

    /// A test's stand-in Orbiters in place of the one there is.
    #[cfg(test)]
    pub(super) fn at(self, api: Api) -> Self {
        Self { api, ..self }
    }

    /// Leave that could be had now, before work is done that would be for nothing without it. It sends nothing.
    pub(super) fn worth_it(&self) -> anyhow::Result<()> {
        self.leave.now().map(drop)
    }

    /// `request`, made with leave taken as it goes: refused, why.
    fn send<R>(&self, request: impl FnOnce(&Api, &str) -> anyhow::Result<R>) -> anyhow::Result<R> {
        match &self.leave {
            // The person's own: as it always went, on the connection there is.
            Leave::Person => request(&self.api, &self.token),
            leave => Self::handed(&self.api, &self.token, leave.handoff(), request),
        }
    }

    fn handed<R>(api: &Api, token: &str, handoff: Handoff, request: impl FnOnce(&Api, &str) -> anyhow::Result<R>) -> anyhow::Result<R> {
        let done = request(&api.handing(handoff.clone()), token);
        match handoff.why() {
            Some(why) => Err(why),
            None => done,
        }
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
        self.send(|api, token| api.add_preview(token, world, files, sky, picture, metadata, progress))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn replace_capture_files(&self, id: u64, revision: u64, files: PreviewFiles, sky: Option<&Path>, picture: Option<Vec<u8>>, metadata: &serde_json::Value, progress: impl FnMut(u64, u64) + Send + 'static) -> anyhow::Result<Item> {
        self.send(|api, token| api.replace_capture_files(token, id, revision, files, sky, picture, metadata, progress))
    }

    pub(super) fn add_pictures(&self, world: &str, parts: Vec<Part>, taken: &[String], progress: impl FnMut(u64, u64) + Send + 'static) -> anyhow::Result<Added> {
        self.send(|api, token| api.add_pictures(token, world, parts, taken, progress))
    }

    pub(super) fn add_shared_pictures(&self, world: &str, parts: Vec<Part>, metadata: &serde_json::Value) -> anyhow::Result<UploadedPictures> {
        self.send(|api, token| api.add_shared_pictures(token, world, parts, metadata))
    }

    pub(super) fn share_capture(&self, kind: Kind, id: u64, share: &shares::Share) -> anyhow::Result<shares::Shared> {
        self.send(|api, token| api.share_capture(token, kind, id, share))
    }

    pub(super) fn set_capture_picture(&self, id: u64, jpeg: Vec<u8>) -> anyhow::Result<Item> {
        self.send(|api, token| api.set_capture_picture(token, id, jpeg))
    }

    /// Takes back from the public the item this very work put there a moment ago (its splats changed while it was sent): that
    /// item, as this account, while it is at the revision it was put there at (`revision`; changed since, by whoever, it is
    /// left as they have it).
    pub(super) fn take_back(&self, kind: Kind, id: u64, revision: Option<u64>) -> anyhow::Result<()> {
        match self.capture_item(kind, id) {
            Ok(now) => {
                anyhow::ensure!(now.public, "it is not public any more"); // i18n: not shown (the share's log)
                anyhow::ensure!(revision.is_none_or(|r| now.capture.as_ref().is_some_and(|c| c.revision() == r)), "it changed since"); // i18n: not shown
            }
            // Not known: the person's own is taken back all the same (it was put there a moment ago, by them).
            Err(_) if matches!(self.leave, Leave::Person) => {}
            Err(e) => return Err(e),
        }
        let withdraw = shares::Unshare { public: true, recipients: Vec::new(), all: false };
        let unshare = |api: &Api, token: &str| api.unshare_capture(token, kind, id, &withdraw);
        match self.leave.undoing() {
            None => unshare(&self.api, &self.token).map(drop),
            Some(handoff) => Self::handed(&self.api, &self.token, handoff, unshare).map(drop),
        }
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
            for call in ["add_preview(", "replace_capture_files(", "add_pictures(", "add_shared_pictures(", "share_capture(", "set_capture_picture(", "unshare_capture("] {
                for (i, line) in code.lines().enumerate() {
                    let direct = line.contains(&format!("api.{call}")) || line.contains(&format!("Api.{call}"));
                    // The person's own, from the library, with no add-on in it: named here one by one.
                    let persons = name == "shares.rs" && (line.contains("item = api.set_capture_picture(token, item.id, jpeg)?;") || line.contains("let item = whose.api.unshare_capture(&whose.token, item.kind, item.id, &request)?;"));
                    assert!(!direct || persons, "{name}:{}: {}", i + 1, line.trim());
                }
            }
        }
    }
}
