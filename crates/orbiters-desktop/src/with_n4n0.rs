//! What is known here of a friend's N4N0, said truthfully (batch 1329: a person whose own link was missing read that their friend, who had
//! done every step, "doesn't use Orbiters - N4N0"). Orbiters says only who has it: both sides signed in to Orbiters with a VRChat account
//! linked, each in the other's friend list. So a friend it does not name may have no N4N0, or no link Orbiters takes; and while this side is
//! not ready, nothing is known of anybody. Which of these it is, and who can do something about it, is worked out here for the friend's
//! profile, the "has N4N0" box and Call.

use crate::parts::vrchat_link::Standing;
use crate::state::{AccountState, Snapshot};
use orbiters_i18n::{fill, mark, tr};

pub const SIGNED_OUT: &str = mark("You're signed out of Orbiters, so N4N0 can't tell whether {name} has it.");
pub const NO_VRCHAT: &str = mark("You're not signed in to VRChat in N4N0, so it can't tell whether {name} has N4N0.");
pub const CODES_OFF: &str = mark("“Let my VRChat friends find me” is off in Settings, so N4N0 can't tell whether {name} has it.");
pub const UNLINKED: &str = mark("Link your own VRChat account to Orbiters to see whether {name} has N4N0.");
pub const UNVERIFIED: &str = mark("Orbiters says whether {name} has N4N0 only to a verified VRChat account, and yours isn't verified.");
/// Where a link made with "Yes, link it" is enough: what the friend can do is in their own N4N0.
pub const NOT_SEEN: &str = mark("No N4N0 seen for {name}. If they use it, they may still have to press “{yes}” there while VRChat runs, or sign in to VRChat in it.");
/// Where Orbiters takes verified links alone.
pub const NOT_SEEN_VERIFIED: &str = mark("No N4N0 seen for {name}. If they use it, their VRChat account may not be linked to Orbiters, or the link isn't verified.");
/// Call: nobody is said to lack N4N0 because they cannot be rung now (calls off, N4N0 closed, no verified link).
/// Short on purpose: the window over the game draws it on one line after "Call" (the Social sheet's tests measure it).
pub const NO_CALL: &str = mark("Both of you need N4N0 open and a linked VRChat account.");

/// The "has N4N0" box's list, empty because this side is not ready.
pub const LIST_CODES_OFF: &str = mark("“Let my VRChat friends find me” is off in Settings, so N4N0 can't tell which friends have it.");
pub const LIST_UNVERIFIED: &str = mark("Orbiters says which friends have N4N0 only to a verified VRChat account, and yours isn't verified.");

/// The same list where Orbiters answered, takes verified links alone, and named nobody: a friend who linked theirs may well have N4N0.
pub const LIST_NONE_VERIFIED: &str = mark("None of your friends has N4N0 with a verified VRChat account yet.");

/// What is missing on this side: nothing is known of any friend until it is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mine {
    /// Nobody is signed in to Orbiters here.
    SignedOut,
    /// "Let my VRChat friends find me" is off.
    CodesOff,
    /// No VRChat account whose friends are followed here.
    NoVrchat,
    /// The account on show is not linked to the member, and linking it is enough.
    Unlinked,
    /// Orbiters takes verified links alone and this account has none, linked or not: "Yes, link it" would change nothing here, so it is not
    /// promised.
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// Orbiters named them: they have N4N0.
    Has,
    /// Orbiters answered and did not name them: one of the two is missing on their side.
    NotSeen { verified_only: bool },
    Mine(Mine),
    /// Not answered yet, or Orbiters could not be reached: nothing is said.
    Reading,
}

/// What is missing on this side, none when Orbiters can answer for the account on show.
fn mine(s: &Snapshot) -> Option<Result<Mine, ()>> {
    let signed_in = matches!(s.account.state, AccountState::SignedIn { .. } | AccountState::Offline { username: Some(_) });
    if !signed_in {
        return Some(if matches!(s.account.state, AccountState::SignedOut) { Ok(Mine::SignedOut) } else { Err(()) });
    }
    if !s.settings.consent.friends {
        return Some(Ok(Mine::CodesOff));
    }
    let Some(account) = s.social.account.as_deref() else { return Some(Ok(Mine::NoVrchat)) };
    match s.vrchat_link.standing(account) {
        Standing::Proven | Standing::Claimed => None,
        Standing::Unproven if s.vrchat_link.friends_on_claim => Some(Ok(Mine::Unlinked)),
        Standing::Unproven => Some(Ok(Mine::Unverified)),
        Standing::Reading | Standing::Unknown => Some(Err(())),
    }
}

/// Whether Orbiters has said who among the friends has N4N0, for the account on show.
fn answered(s: &Snapshot) -> bool {
    s.social.play_intents.open
}

/// What is known of every friend at once: none when Orbiters answered.
pub fn of_all(s: &Snapshot) -> Option<Known> {
    if answered(s) {
        return None;
    }
    Some(match mine(s) {
        Some(Ok(why)) => Known::Mine(why),
        _ => Known::Reading,
    })
}

/// What is known of the friend `id`.
pub fn of(s: &Snapshot, id: &str) -> Known {
    let reached = s.social.orbiters.open && s.social.orbiters.reachable.contains(id);
    if reached || s.social.play_intents.is_eligible(id) {
        return Known::Has;
    }
    of_all(s).unwrap_or(Known::NotSeen { verified_only: !s.vrchat_link.friends_on_claim })
}

/// The profile's line about `name`; none for who has it and while nothing is known yet.
pub fn line(known: Known, name: &str) -> Option<String> {
    let words = match known {
        Known::Has | Known::Reading => return None,
        Known::NotSeen { verified_only: false } => NOT_SEEN,
        Known::NotSeen { verified_only: true } => NOT_SEEN_VERIFIED,
        Known::Mine(Mine::SignedOut) => SIGNED_OUT,
        Known::Mine(Mine::CodesOff) => CODES_OFF,
        Known::Mine(Mine::NoVrchat) => NO_VRCHAT,
        Known::Mine(Mine::Unlinked) => UNLINKED,
        Known::Mine(Mine::Unverified) => UNVERIFIED,
    };
    Some(fill(tr(words), &[("name", &name), ("yes", &tr(crate::vrchat_link_ui::YES))]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::vrchat_link::{Linked, Status};

    const ME: &str = "usr_00000000-0000-4000-8000-0000000000a1";
    const FRIEND: &str = "usr_00000000-0000-4000-8000-0000000000b1";

    fn ready() -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        s.account.state = AccountState::SignedIn { username: "made-up".into() };
        s.settings.consent.friends = true;
        let mut social = (*s.social).clone();
        social.account = Some(ME.into());
        s.social.set(social);
        s.vrchat_link = Status { read: true, ..Default::default() };
        s
    }

    fn link(s: &mut Snapshot, proven: bool) {
        s.vrchat_link.accounts = vec![Linked { vrchat_id: ME.into(), proven, ..Default::default() }];
    }

    #[test]
    fn a_friend_is_never_said_to_lack_n4n0_while_this_side_is_what_is_missing() {
        let mut s = ready();
        s.vrchat_link.friends_on_claim = true;
        assert_eq!(of(&s, FRIEND), Known::Mine(Mine::Unlinked));
        s.vrchat_link.friends_on_claim = false;
        assert_eq!(of(&s, FRIEND), Known::Mine(Mine::Unverified), "linking would not be enough: not promised");
        link(&mut s, false);
        assert_eq!(of(&s, FRIEND), Known::Mine(Mine::Unverified));
        // Messages open on the server say nothing by themselves of who has it (batch 1329: "None of your friends has N4N0").
        let mut social = (*s.social).clone();
        social.orbiters.open = true;
        s.social.set(social);
        assert_eq!(of_all(&s), Some(Known::Mine(Mine::Unverified)));
        s.vrchat_link.friends_on_claim = true;
        assert_eq!(of(&s, FRIEND), Known::Reading, "enough now: Orbiters' answer is on its way");
        s.settings.consent.friends = false;
        assert_eq!(of(&s, FRIEND), Known::Mine(Mine::CodesOff));
        s.account.state = AccountState::SignedOut;
        assert_eq!(of(&s, FRIEND), Known::Mine(Mine::SignedOut));
    }

    #[test]
    fn once_orbiters_answered_a_friend_has_it_or_one_of_two_things_is_missing_on_their_side() {
        let mut s = ready();
        link(&mut s, true);
        let mut social = (*s.social).clone();
        social.play_intents.open = true;
        s.social.set(social.clone());
        assert_eq!((of_all(&s), of(&s, FRIEND)), (None, Known::NotSeen { verified_only: true }));
        s.vrchat_link.friends_on_claim = true;
        assert_eq!(of(&s, FRIEND), Known::NotSeen { verified_only: false });
        social.play_intents.eligible.insert(FRIEND.into());
        s.social.set(social);
        assert_eq!(of(&s, FRIEND), Known::Has);
    }

    #[test]
    fn every_line_is_said_in_every_language_with_its_names() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                for words in [SIGNED_OUT, NO_VRCHAT, CODES_OFF, UNLINKED, UNVERIFIED, NOT_SEEN, NOT_SEEN_VERIFIED, NO_CALL, LIST_CODES_OFF, LIST_UNVERIFIED, LIST_NONE_VERIFIED] {
                    assert_ne!(tr(words), words, "{language:?}: {words}");
                }
                for known in [Known::NotSeen { verified_only: false }, Known::NotSeen { verified_only: true }, Known::Mine(Mine::Unlinked)] {
                    let said = line(known, "Nova").unwrap();
                    assert!(said.contains("Nova") && !said.contains('{'), "{language:?}: {said}");
                }
            });
        }
    }
}
