//! The bios of the account's friends (batch 1260), for the friends list's search: VRChat's friends pages carry none, so each is read
//! from the friend's own answer, one after the other at the friends' graph's pace, and kept for a month.
//!
//! What another tool's copy on this computer has of a bio counts as read when that tool read it: with VRCX beside it, few are left to
//! ask for. A bio is in the search and on the profile alone, and goes to nobody.

use crate::group_explore::{self as gx, Budget, Pacer, Went};
use crate::vrchat_accounts::is_user_id;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// One request every six seconds at most, 400 in an hour, none for a quarter of an hour once VRChat said to wait.
pub const BUDGET: Budget = crate::friend_graph::BUDGET;

/// Friends' bios by their id: those who wrote one.
pub type Bios = BTreeMap<String, String>;

/// What is kept of a friend.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    pub bio: String,
    /// Their profile could not be read: not asked again soon.
    #[serde(default)]
    pub refused: bool,
}

/// How a request ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Bio(String),
    /// This one alone could not be read (gone, or not shown).
    Refused,
    /// Not the time to ask, for so many seconds at least.
    Stop(i64),
    /// N4N0's own connection was busy: the same one at the next turn.
    Busy,
}

/// What to do now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    Ask(String),
    Wait(i64),
    Done,
}

/// The bios known of one account's friends, and the pace they are read at.
#[derive(Clone, Debug, Default)]
pub struct Reader {
    whose: String,
    kept: HashMap<String, (i64, Kept)>,
    pacer: Pacer,
    /// Nothing is asked before.
    until: i64,
}

impl Reader {
    /// `whose`: the account, by whatever names it for good. `until`: nothing is asked before (kept from the last time).
    pub fn of(whose: &str, kept: impl IntoIterator<Item = (String, i64, Kept)>, until: i64) -> Self {
        Reader { whose: whose.into(), kept: kept.into_iter().map(|(id, at, k)| (id, (at, k))).collect(), until, ..Default::default() }
    }
    pub fn is_of(&self, whose: &str) -> bool {
        self.whose == whose
    }
    pub fn until(&self) -> i64 {
        self.until
    }

    /// What another tool here has: it stands where it is newer than what is known.
    pub fn told(&mut self, copies: impl IntoIterator<Item = (String, i64, String)>) {
        for (id, at, bio) in copies {
            if is_user_id(&id) && self.kept.get(&id).is_none_or(|(known, k)| *known < at || k.refused) {
                self.kept.insert(id, (at, Kept { bio, refused: false }));
            }
        }
    }

    /// Whose turn it is among `order` ([`gx::order`]).
    pub fn turn(&self, order: &[String], now: i64) -> Turn {
        let reads: gx::Reads = self.kept.iter().map(|(id, (at, k))| (id.clone(), (*at, k.refused))).collect();
        let Some(next) = gx::next_due(order, &reads, now, &BUDGET) else { return Turn::Done };
        match self.pacer.wait(now, &BUDGET).max(self.until - now) {
            wait if wait > 0 => Turn::Wait(wait),
            _ => Turn::Ask(next.to_string()),
        }
    }

    /// The request for `friend` ended so: what is to be kept of them, if anything.
    pub fn took(&mut self, friend: &str, answer: Answer, now: i64) -> Option<Kept> {
        let (went, kept) = match answer {
            Answer::Bio(bio) => (Went::Read, Some(Kept { bio, refused: false })),
            // (What was known of them stays readable.)
            Answer::Refused => (Went::Failed, Some(Kept { bio: self.kept.get(friend).map(|(_, k)| k.bio.clone()).unwrap_or_default(), refused: true })),
            Answer::Busy => (Went::Failed, None),
            Answer::Stop(seconds) => {
                self.until = now + BUDGET.after_refusal.max(seconds);
                (Went::Wait, None)
            }
        };
        self.pacer.used(now, went, &BUDGET);
        if let Some(kept) = &kept {
            self.kept.insert(friend.into(), (now, kept.clone()));
        }
        kept
    }

    /// A bio read for something else (their profile was opened): no request is needed for it. Whether it is news.
    pub fn read(&mut self, friend: &str, bio: &str, now: i64) -> bool {
        let before = self.kept.insert(friend.into(), (now, Kept { bio: bio.into(), refused: false }));
        before.is_none_or(|(_, k)| k.bio != bio)
    }

    /// The bios of `friends`.
    pub fn bios(&self, friends: impl IntoIterator<Item = impl AsRef<str>>) -> Bios {
        friends
            .into_iter()
            .filter_map(|id| {
                let (_, kept) = self.kept.get(id.as_ref())?;
                (!kept.bio.trim().is_empty()).then(|| (id.as_ref().to_string(), kept.bio.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "usr_00000000-0000-4000-8000-00000000000a";
    const B: &str = "usr_00000000-0000-4000-8000-00000000000b";
    const C: &str = "usr_00000000-0000-4000-8000-00000000000c";

    fn order() -> Vec<String> {
        [A, B, C].map(String::from).to_vec()
    }

    /// One at a time at the graph's pace, each once; a wait VRChat asks for holds everyone.
    #[test]
    fn one_after_the_other_and_none_once_told_to_wait() {
        let mut r = Reader::of("me", [], 0);
        assert_eq!(r.turn(&order(), 1_000), Turn::Ask(A.into()));
        assert!(r.took(A, Answer::Bio("I draw foxes".into()), 1_000).is_some());
        assert_eq!(r.turn(&order(), 1_001), Turn::Wait(BUDGET.every - 1), "not in a burst");
        let now = 1_000 + BUDGET.every;
        assert_eq!(r.turn(&order(), now), Turn::Ask(B.into()));
        assert_eq!(r.took(B, Answer::Stop(30), now), None);
        assert_eq!(r.turn(&order(), now + 60), Turn::Wait(BUDGET.after_refusal - 60), "a quarter of an hour, whatever VRChat's own number");
        let now = now + BUDGET.after_refusal;
        assert_eq!(r.turn(&order(), now), Turn::Ask(B.into()));
        r.took(B, Answer::Refused, now);
        r.took(C, Answer::Bio("  ".into()), now + 10);
        assert_eq!(r.turn(&order(), now + 100), Turn::Done);
        assert_eq!(r.bios(order()), Bios::from([(A.to_string(), "I draw foxes".to_string())]), "nobody without one");
        // A month later: the one that was refused is tried again first, then the oldest.
        let month = 1_000 + BUDGET.fresh_for;
        assert_eq!(r.turn(&order(), month), Turn::Ask(B.into()));
        r.took(B, Answer::Refused, month);
        assert_eq!(r.turn(&order(), month + BUDGET.every), Turn::Ask(A.into()));
        assert_eq!(r.bios(order()).len(), 1, "what is known stays until then");
    }

    /// What VRCX read counts: only the others are asked for.
    #[test]
    fn another_tools_copy_is_not_asked_for_again() {
        let mut r = Reader::of("me", [(A.to_string(), 900, Kept { bio: "newer".into(), refused: false }), (B.to_string(), 900, Kept { bio: String::new(), refused: true })], 0);
        r.told([(A.to_string(), 800, "older".to_string()), (B.to_string(), 700, "from the copy".into()), ("someone".into(), 900, "no id".into())]);
        assert_eq!(r.bios(order()), Bios::from([(A.to_string(), "newer".to_string()), (B.to_string(), "from the copy".to_string())]));
        assert_eq!(r.turn(&order(), 1_000), Turn::Ask(C.into()));
        // Their profile was opened: read.
        assert!(r.read(C, "hello", 1_000) && !r.read(C, "hello", 1_001));
        assert_eq!(r.turn(&order(), 1_000), Turn::Done);
    }
}
