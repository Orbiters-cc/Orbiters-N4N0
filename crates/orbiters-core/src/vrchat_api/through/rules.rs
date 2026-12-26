//! What the signed-in computer looks up itself before it does something in a group for another one: the group as VRChat has it
//! then, and this app's own rules on it ([`g::can`]). That the asking computer looked too counts for nothing.

use super::carry::Why;
use super::deed::Deed;
use crate::groups::{self as g, Action, Actor, Authority, Catalogue, MyMember};
use crate::vrchat_api::groups::Failure;
use crate::vrchat_api::Client;

/// What a deed was done to, by name, where it was read on the way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub group: Option<String>,
    pub role: Option<String>,
    pub person: Option<String>,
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
        Deed::MemberRole { user, .. } if user != me => {
            let member = c.group_member(group, user).map_err(failed)?.filter(|m| m.is_of(group, user)).ok_or(Why::Refused(404, String::new()))?;
            (membership, person) = (member.membership(), member.display_name);
        }
        _ => {}
    }
    let found = c.group(group).map_err(failed)?;
    let role = |id: &String| found.roles.iter().flatten().find(|r| r.id == *id).map(|r| r.name.clone());
    let action = match deed {
        // Its owner never leaves it this way.
        Deed::LeaveGroup { .. } if found.owner_id == me || found.owner_id.is_empty() => return Err(Why::NotAllowed),
        Deed::LeaveGroup { .. } => return Ok(Names { group: Some(found.name), ..Default::default() }),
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
    if g::widens(&action, found.roles.as_deref()) {
        return Err(Why::NotAllowed);
    }
    match g::can(action, Actor::of(&found, me), &Catalogue { roles: found.roles.as_deref(), permissions: rights.as_deref() }) {
        Authority::Allowed(_) => {}
        Authority::Refused(_) => return Err(Why::Refused(403, String::new())),
        Authority::Unknown(_) => return Err(Why::Unavailable),
    }
    let role = match deed {
        Deed::MemberRole { role: id, .. } | Deed::ChangeRole { role: id, .. } | Deed::DeleteRole { role: id, .. } => role(id),
        Deed::NewRole { role, .. } => Some(role.name.clone()),
        _ => None,
    };
    Ok(Names { group: Some(found.name), role, person })
}
