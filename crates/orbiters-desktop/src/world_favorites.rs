//! The person's VRChat world favourites as the window and the menus around VRChat show them (batch 1129, stream D): what
//! `controller::world_favorites` read and publishes, and a world's star from it.

use orbiters_core::vrchat_api::{WorldFavorite, WORLD_GROUP_MOST};
use serde::{Deserialize, Serialize};

/// The person's VRChat world favourites as the surfaces show them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The VRChat account they are of: another account signed in shows nothing of them.
    pub user: Option<String>,
    /// Its world favourite groups (tag, name), in VRChat's order.
    pub groups: Vec<(String, String)>,
    pub worlds: Vec<WorldFavorite>,
    /// They were read for `user`.
    pub read: bool,
    /// The last read for `user` failed, and why (read again when Previous instances shows again).
    pub failed: Option<String>,
    /// The world being put in or taken out now.
    pub busy: Option<String>,
    /// What the last press did.
    pub said: Option<Said>,
}

/// What a press did: for which world, in words, whether it failed; its number tells a new one from the last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub id: u64,
    pub world: String,
    pub words: String,
    pub failed: bool,
}

/// A world's star, as the account signed in has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Star {
    /// Not known: no VRChat account here, or not read yet. Pressed, it says why or reads first.
    Unknown,
    /// Not a favourite.
    Off,
    /// In the group of this tag and name.
    On { group: String, name: String },
    /// Being put in or taken out.
    Busy,
}

impl Status {
    /// `world`'s star for the account `user` signed in.
    pub fn star(&self, user: Option<&str>, world: &str) -> Star {
        if user.is_none() || self.user.as_deref() != user {
            return Star::Unknown;
        }
        if self.busy.as_deref() == Some(world) {
            return Star::Busy;
        }
        if !self.read {
            return Star::Unknown;
        }
        match self.worlds.iter().find(|f| f.world == world) {
            Some(f) => Star::On { group: f.group.clone(), name: self.group_name(&f.group).to_string() },
            None => Star::Off,
        }
    }

    /// The name the account gave the group `tag` (its tag when VRChat gave none).
    pub fn group_name<'a>(&'a self, tag: &'a str) -> &'a str {
        self.groups.iter().find(|(t, _)| t == tag).map_or(tag, |(_, n)| n.as_str())
    }

    /// How many worlds the group `tag` holds.
    pub fn held(&self, tag: &str) -> usize {
        self.worlds.iter().filter(|f| f.group == tag).count()
    }

    /// The first group, in VRChat's order, with room for one more: where a press with no group chosen puts a world.
    pub fn first_with_room(&self) -> Option<&str> {
        self.groups.iter().map(|(t, _)| t.as_str()).find(|t| self.held(t) < WORLD_GROUP_MOST)
    }
}
