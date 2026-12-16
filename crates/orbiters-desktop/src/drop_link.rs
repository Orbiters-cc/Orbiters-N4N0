//! Why a Drop (a link card put in the world by the avatar's N4N0) can or cannot be done: what the window's Home and the menus
//! around VRChat both go by (batch 1129, stream D).

use orbiters_i18n::tr;

/// Why Drop link cannot put a card of what plays in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DropWhy {
    /// It can: the avatar's N4N0 has its link card.
    #[default]
    Can,
    /// VRChat has not said yet which avatar is worn (it loads one).
    NoAvatarYet,
    /// The avatar worn has no N4N0 at all.
    NoN4n0,
    /// The avatar's N4N0 is from before the link card.
    NoCard,
}

impl DropWhy {
    /// What N4N0's state says of the avatar worn, `can_drop` being what the menu was told, `avatar_known` whether the avatar
    /// worn was looked at since it loaded (batch 1129 D: before, nothing says it has no N4N0).
    pub fn of(can_drop: bool, avatar_known: bool, n4n0_on_avatar: bool) -> Self {
        match (can_drop, avatar_known, n4n0_on_avatar) {
            (true, ..) => DropWhy::Can,
            (false, false, _) => DropWhy::NoAvatarYet,
            (false, true, false) => DropWhy::NoN4n0,
            (false, true, true) => DropWhy::NoCard,
        }
    }

    /// From what the service says of the avatar worn ([`orbiters_n4n0::status::N4n0Status`]).
    pub fn of_status(can_drop: bool, n4n0: &orbiters_n4n0::status::N4n0Status) -> Self {
        Self::of(can_drop, n4n0.avatar_id.is_some() && n4n0.avatar_read, n4n0.prop_sync.is_some())
    }

    /// Drop is greyed: the avatar worn is known not to drop cards. While it is not known yet, it stays as it is (batch 1129 D).
    pub fn greyed(self) -> bool {
        matches!(self, DropWhy::NoN4n0 | DropWhy::NoCard)
    }

    /// Whether Drop link should be shown at all: hidden completely when the worn avatar lacks N4N0 (or is not confirmed to have N4N0).
    pub fn visible(self) -> bool {
        matches!(self, DropWhy::Can | DropWhy::NoCard)
    }

    /// Why not, in a sentence that says what to do about it (greyed, a press opens Unity projects in Orbiters' window, where
    /// Add N4N0 puts it on the avatar).
    pub fn says(self) -> &'static str {
        match self {
            DropWhy::Can => tr("A card of it in the world, for anyone to take."),
            DropWhy::NoAvatarYet => tr("Waiting for VRChat to say which avatar you wear."),
            DropWhy::NoN4n0 => tr(NEEDS_N4N0),
            DropWhy::NoCard => tr("Your N4N0 has no link card: press to update it in Unity projects."),
        }
    }
}

/// Why Drop is greyed on an avatar without N4N0, and how to add it: the overlay's caption and the window's hint.
pub const NEEDS_N4N0: &str = orbiters_i18n::mark("Needs N4N0 on your avatar: press to add it from Unity projects.");
