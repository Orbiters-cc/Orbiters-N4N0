//! What the signed-in computer looks up itself before it does something in a group for another one: the group as VRChat has it
//! then, and this app's own rules on it ([`g::can`]). That the asking computer looked too counts for nothing.

use super::carry::Why;
use super::deed::Deed;
use crate::groups::{self as g, Action, Actor, Authority, Catalogue, MyMember};
use crate::vrchat_api::groups::Failure;
use crate::vrchat_api::Client;

/// What a deed was done to, by name, where it was read on the way: VRChat's own words, fit for one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub group: Option<String>,
    pub role: Option<String>,
    pub person: Option<String>,
    /// The role's new name, where it was given one.
    pub now: Option<String>,
    /// The role manages or moderates the group.
    pub manages: bool,
}

fn failed(f: Failure) -> Why {
    match f {
        Failure::SignedOut => Why::SignedOut,
        Failure::RateLimited(seconds) => Why::Wait(seconds),
        Failure::Forbidden => Why::Refused(403, String::new()),
        Failure::NotFound => Why::Refused(404, String::new()),
        // It was a read: nothing was done.
        _ => Why::Unavailable,
    }
}

/// Whether `deed` may be done for another computer by the account `me`, by a look at VRChat now; one that is of no group is not
/// looked at. Why not, or what it is done to.
pub(super) fn look(c: &mut Client, me: &str, deed: &Deed) -> Result<Names, Why> {
    let group = match deed {
        Deed::LeaveGroup { group }
        | Deed::GroupPicture { group, .. }
        | Deed::MemberRole { group, .. }
        | Deed::NewRole { group, .. }
        | Deed::ChangeRole { group, .. }
        | Deed::DeleteRole { group, .. }
        | Deed::NewPost { group, .. }
        | Deed::DeletePost { group, .. } => group,
        _ => return Ok(Names::default()),
    };
    // What is waited for, and what else is read, before the group: nothing comes between that and the change.
    let (mut rights, mut membership, mut person) = (None, None, None);
    c.ready_to_write().map_err(failed)?;
    match deed {
        Deed::NewRole { role, .. } if !role.permissions.is_empty() => rights = c.group_permission_catalogue(group).map_err(failed)?,
        // Opened to people nobody chose: which of its rights manage is for VRChat's own list to say.
        Deed::ChangeRole { change, .. } if change.self_assignable == Some(true) || change.added_on_join == Some(true) => rights = c.group_permission_catalogue(group).map_err(failed)?,
        Deed::MemberRole { user, .. } if user != me => {
            let member = c.group_member(group, user).map_err(failed)?.filter(|m| m.is_of(group, user)).ok_or(Why::Refused(404, String::new()))?;
            (membership, person) = (member.membership(), member.display_name);
        }
        _ => {}
    }
    let found = c.group(group).map_err(failed)?;
    let role = |id: &String| found.roles.iter().flatten().find(|r| r.id == *id);
    let action = match deed {
        // Its owner never leaves it this way.
        Deed::LeaveGroup { .. } if found.owner_id == me || found.owner_id.is_empty() => return Err(Why::NotAllowed),
        Deed::LeaveGroup { .. } => return Ok(Names { group: named(&found.name), ..Default::default() }),
        Deed::GroupPicture { .. } => Action::ApplyArt,
        Deed::MemberRole { user, role, add, .. } => {
            if user == me {
                membership = found.my_member.as_ref().and_then(MyMember::membership);
            }
            Action::AssignRole { role, user, membership: membership.as_ref().ok_or(Why::Unavailable)?, add: *add }
        }
        Deed::NewRole { role, .. } => Action::CreateRole { draft: role },
        Deed::ChangeRole { role, change, .. } => Action::EditRole { role, change },
        Deed::DeleteRole { role, .. } => Action::DeleteRole { role },
        _ => Action::Post,
    };
    if g::widens(&action, found.roles.as_deref(), rights.as_deref()) {
        return Err(Why::NotAllowed);
    }
    match g::can(action, Actor::of(&found, me), &Catalogue { roles: found.roles.as_deref(), permissions: rights.as_deref() }) {
        Authority::Allowed(_) => {}
        Authority::Refused(_) => return Err(Why::Refused(403, String::new())),
        Authority::Unknown(_) => return Err(Why::Unavailable),
    }
    let mut names = Names { group: named(&found.name), person: person.as_deref().and_then(named), ..Default::default() };
    match deed {
        Deed::MemberRole { role: id, .. } | Deed::ChangeRole { role: id, .. } | Deed::DeleteRole { role: id, .. } => {
            let role = role(id);
            (names.role, names.manages) = (role.and_then(|r| named(&r.name)), role.is_none_or(g::is_managing));
        }
        Deed::NewRole { role, .. } => {
            let opened = crate::groups::RoleDraft { self_assignable: true, ..role.clone() };
            (names.role, names.manages) = (named(&role.name), g::widens(&Action::CreateRole { draft: &opened }, None, rights.as_deref()));
        }
        _ => {}
    }
    if let Deed::ChangeRole { change: crate::groups::RoleChange { name: Some(now), .. }, .. } = deed {
        names.now = named(now).filter(|now| names.role.as_ref() != Some(now));
    }
    Ok(names)
}

/// A name as it stands in a line of the person's list; one with nothing to show is none.
fn named(name: &str) -> Option<String> {
    Some(g::label(name, 64)).filter(|n| !n.is_empty())
}
