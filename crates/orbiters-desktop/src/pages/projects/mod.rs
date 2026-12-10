//! Unity projects, shared with Capture's avatar setup picker. All filesystem and network work lives in jobs.
pub(crate) mod art;
mod blend;
mod builds;
mod conflict;
mod dialogs;
mod duplicate;
mod gallery_card;
mod menus;
mod missing_card;
mod opening;
mod package_fixtures;
mod packages_card;
mod panel;
mod photoshoot;
mod preview;
mod preview_gpu;
mod repo_cards;
mod state;
mod storage_card;
mod thumb_cache;
mod toolkit_update;
mod ui;
mod unity6;
mod unity6_card;
mod unity6_fixtures;
mod unity6_sheet;
mod unity_session;
mod vrchat_picture;
mod world_card;
pub use state::Poke;
pub use state::State;
pub use toolkit_update::{refusal as toolkit_refusal, ToolkitOffer};
pub use ui::{capture_card, modals, prepare, show};

/// The window's page for the camera's "Add N4N0 to my avatar" (batch 1209): Unity projects with the dialog that adds N4N0 open, on
/// `worn` (the avatar VRChat says is worn, `avtr_…`) when a listed project holds it ([`State::ask_add_n4n0`]).
pub fn add_n4n0_page(worn: Option<&str>) -> String {
    format!("{ADD_N4N0}{}", worn.unwrap_or_default()) // i18n: not shown (a page's name for the app)
}

/// What [`add_n4n0_page`] asked: `Some(worn)` for its page (`worn` none when not known), `None` for another page.
pub fn add_n4n0_asked(page: &str) -> Option<Option<String>> {
    page.strip_prefix(ADD_N4N0).map(|id| Some(id.trim().to_string()).filter(|id| !id.is_empty()))
}

const ADD_N4N0: &str = "add-n4n0:"; // i18n: not shown (a page's name for the app)
