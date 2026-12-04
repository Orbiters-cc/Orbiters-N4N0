//! Copy the link, the name or the ID of a VRChat user, world or instance (batch 1205, Enzo: "Make it easy to copy the ID,
//! link and name of maps and users like with VRCX"). One set of rows for every place that shows one: a friend's row and
//! profile, a conversation's head, a world's card and page, an instance's row, Home's Where, the previous instances. A
//! place with a menu adds [`items`] to it and hands the pick to [`copy`]; a place without one draws [`button`], our round
//! "…" with the same rows. What was copied is said in a toast.

use orbiters_i18n::tr;
use orbiters_ui::popup::{self, Item};
use orbiters_ui::{icons, toast};

/// What is copied from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A VRChat account (`usr_…`) and the name it shows.
    User { id: String, name: String },
    /// A world (`wrld_…`) and its name.
    World { id: String, name: String },
    /// An instance of a world (its id after the world's, `12345~region(eu)`), and the world's name.
    Instance { world: String, instance: String, name: String },
}

/// Which of its texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Copy {
    Link,
    Name,
    Id,
}

impl Target {
    pub fn user(id: &str, name: &str) -> Self {
        Target::User { id: id.into(), name: name.into() }
    }

    pub fn world(id: &str, name: &str) -> Self {
        Target::World { id: id.into(), name: name.into() }
    }

    pub fn instance(world: &str, instance: &str, name: &str) -> Self {
        Target::Instance { world: world.into(), instance: instance.into(), name: name.into() }
    }

    /// Its page on VRChat's website; an instance's link opens it there (and in the game from there).
    pub fn link(&self) -> String {
        match self {
            Target::User { id, .. } => format!("https://vrchat.com/home/user/{id}"),
            Target::World { id, .. } => format!("https://vrchat.com/home/world/{id}"),
            Target::Instance { world, instance, .. } => format!("https://vrchat.com/home/launch?worldId={world}&instanceId={instance}"),
        }
    }

    /// VRChat's id: an instance's is its location (`wrld_…:12345~region(eu)`), as VRChat and its tools write it.
    pub fn id(&self) -> String {
        match self {
            Target::User { id, .. } | Target::World { id, .. } => id.clone(),
            Target::Instance { world, instance, .. } => format!("{world}:{instance}"),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Target::User { name, .. } | Target::World { name, .. } | Target::Instance { name, .. } => name.trim(),
        }
    }

    /// The text `what` copies.
    pub fn text(&self, what: Copy) -> String {
        match what {
            Copy::Link => self.link(),
            Copy::Name => self.name().to_string(),
            Copy::Id => self.id(),
        }
    }

    /// Whether there is anything to copy: an id of VRChat's kind (a name alone is not enough to find it again).
    pub fn known(&self) -> bool {
        match self {
            Target::User { id, .. } => id.starts_with("usr_"),
            Target::World { id, .. } => id.starts_with("wrld_"),
            Target::Instance { world, instance, .. } => world.starts_with("wrld_") && !instance.is_empty(),
        }
    }
}

/// What can be copied from `target`, in the menus' order: its link, its name (when it has one), its ID. Nothing for an
/// unknown one.
pub fn picks(target: &Target) -> Vec<Copy> {
    if !target.known() {
        return Vec::new();
    }
    [Copy::Link, Copy::Name, Copy::Id].into_iter().filter(|c| *c != Copy::Name || !target.name().is_empty()).collect()
}

/// A row of a menu for `what`.
pub fn item(target: &Target, what: Copy) -> Item<'static> {
    match (what, target) {
        (Copy::Link, Target::Instance { .. }) => Item::new(tr("Copy invite link")).icon(icons::LINK_SIMPLE),
        (Copy::Link, _) => Item::new(tr("Copy link")).icon(icons::LINK_SIMPLE),
        (Copy::Name, _) => Item::new(tr("Copy name")).icon(icons::TEXT_T),
        (Copy::Id, _) => Item::new(tr("Copy ID")).icon(icons::TAG),
    }
}

/// [`picks`] as menu rows.
pub fn items(target: &Target) -> Vec<(Item<'static>, Copy)> {
    picks(target).into_iter().map(|c| (item(target, c), c)).collect()
}

/// Puts `what` of `target` on the clipboard and says so.
pub fn copy(ctx: &egui::Context, target: &Target, what: Copy) {
    ctx.copy_text(target.text(what));
    let said = match what {
        Copy::Link => tr("Link copied"),
        Copy::Name => tr("Name copied"),
        Copy::Id => tr("ID copied"),
    };
    toast::post(ctx, toast::Kind::Success, said);
}

/// A round "…" in `rect` whose menu copies `target`'s link, name or ID (where no menu was there to take the rows). Nothing
/// is drawn for an unknown one.
pub fn button(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, rect: egui::Rect, target: &Target) {
    let picks = picks(target);
    if picks.is_empty() {
        return;
    }
    let items: Vec<Item<'_>> = picks.iter().map(|c| item(target, *c)).collect();
    if let Some(i) = popup::menu_button(ui, id_salt, rect, icons::DOTS_THREE, tr("Copy link, name or ID"), &items) {
        copy(ui.ctx(), target, picks[i]);
    }
}

/// A right press on `response` (a row, a card with no menu of its own) opens a menu that copies `target`'s link, name or ID.
pub fn context(ui: &egui::Ui, response: &egui::Response, id_salt: impl std::hash::Hash + std::fmt::Debug, target: &Target) {
    if let Some((_, what)) = popup::context_menu(ui, response, ("copy-menu", id_salt), || items(target), |(item, _)| *item) {
        copy(ui.ctx(), target, what);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The links are VRChat's own pages; an instance's ID is its location and its link the launch page; a nameless one has
    /// no "Copy name"; an id of another kind gives nothing to copy.
    #[test]
    fn links_names_and_ids_are_vrchat_s() {
        let user = Target::user("usr_00000000-1111-2222-3333-444444444444", " Pebble ");
        assert_eq!(user.text(Copy::Link), "https://vrchat.com/home/user/usr_00000000-1111-2222-3333-444444444444");
        assert_eq!((user.text(Copy::Name).as_str(), user.text(Copy::Id).as_str()), ("Pebble", "usr_00000000-1111-2222-3333-444444444444"));
        let world = Target::world("wrld_1", "Quiet Garden");
        assert_eq!(world.text(Copy::Link), "https://vrchat.com/home/world/wrld_1");
        let here = Target::instance("wrld_1", "12345~region(eu)", "Quiet Garden");
        assert_eq!(here.text(Copy::Link), "https://vrchat.com/home/launch?worldId=wrld_1&instanceId=12345~region(eu)");
        assert_eq!(here.text(Copy::Id), "wrld_1:12345~region(eu)");
        assert_eq!(picks(&user), [Copy::Link, Copy::Name, Copy::Id]);
        assert_eq!(picks(&Target::world("wrld_1", "  ")), [Copy::Link, Copy::Id]);
        assert!(picks(&Target::user("", "Pebble")).is_empty() && picks(&Target::instance("wrld_1", "", "x")).is_empty());
    }

    /// A pick puts its text on the clipboard and asks for a toast saying what was copied.
    #[test]
    fn a_pick_copies_and_says_so() {
        let ctx = egui::Context::default();
        let mut copied = Vec::new();
        for what in [Copy::Link, Copy::Name, Copy::Id] {
            let mut out = ctx.run_ui(Default::default(), |ui| copy(ui.ctx(), &Target::world("wrld_1", "Quiet Garden"), what));
            out.textures_delta.clear();
            copied.extend(out.platform_output.commands.iter().filter_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            }));
        }
        assert_eq!(copied, ["https://vrchat.com/home/world/wrld_1", "Quiet Garden", "wrld_1"]);
        let said: Vec<String> = toast::posted(&ctx).into_iter().map(|(_, m)| m).collect();
        assert_eq!(said, ["Link copied", "Name copied", "ID copied"]);
    }
}
