//! The other cleanable parts of Home's Free space details (batch 1201 C round 4): each its own row, its size and its own clean
//! action, never part of Quick clean's one press. A part is Orbiters' own regenerable data (a cache it fills itself and reads back
//! when it is gone), so emptying it is safe at any time, VRChat running or not.
//!
//! A part is one registration in [`PARTS`]: something that measures and empties, behind [`Cleanable`] ([`Fns`] makes one of two
//! functions). The first is the avatar search's cache (`controller::avatar_cache`: `public-avatars` and `avatars` in the app's
//! cache folder), emptied through the service so it also forgets what it held in memory.

use super::Controller;
use orbiters_i18n::mark;

/// The avatar search's row (Orbiters' own cache of it, `controller::avatar_cache`).
pub const AVATAR_SEARCH_ID: &str = "avatar-search";
pub const AVATAR_SEARCH: &str = mark("Avatar search (Orbiters)");
/// A part emptied but for entries in use.
pub const PARTLY: &str = mark("{size} freed; {count} could not be removed (in use).");

/// A part of Orbiters' own data that the details show and empty on their own; `C` is what it is measured and emptied with (the
/// service's controller).
pub trait Cleanable<C: ?Sized>: Sync {
    /// Its stable name, what a surface asks it by.
    fn id(&self) -> &'static str;
    /// Its row's name (English, marked for translation).
    fn title(&self) -> &'static str;
    /// Its size on disk now.
    fn measure(&self, c: &C) -> u64;
    /// Empties it, safe at any time: the bytes freed, and how many entries could not go.
    fn empty(&self, c: &C) -> (u64, u64);
}

/// A part from a measuring and an emptying function.
pub struct Fns<C: ?Sized + 'static> {
    pub id: &'static str,
    pub title: &'static str,
    pub measure: fn(&C) -> u64,
    pub empty: fn(&C) -> (u64, u64),
}

impl<C: ?Sized + 'static> Cleanable<C> for Fns<C> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn measure(&self, c: &C) -> u64 {
        (self.measure)(c)
    }
    fn empty(&self, c: &C) -> (u64, u64) {
        (self.empty)(c)
    }
}

fn avatar_search_measure(c: &Controller) -> u64 {
    c.measure_avatar_cache().bytes
}

fn avatar_search_empty(c: &Controller) -> (u64, u64) {
    let e = c.empty_avatar_cache();
    (e.freed, e.failed)
}

/// The registered parts, in their rows' order.
pub static PARTS: &[&dyn Cleanable<Controller>] = &[&Fns { id: AVATAR_SEARCH_ID, title: AVATAR_SEARCH, measure: avatar_search_measure, empty: avatar_search_empty }];

pub use crate::parts::quick_clean::Part;

/// Each of `parts` measured, as the details show it.
pub fn measure<C: ?Sized>(parts: &[&dyn Cleanable<C>], c: &C) -> Vec<Part> {
    parts.iter().map(|p| Part { id: p.id().into(), title: p.title().into(), bytes: p.measure(c), busy: false, said: None }).collect()
}

/// Empties the part `id` of `parts`, then measures it again: the row as it now is, `None` for a part not registered.
pub fn empty<C: ?Sized>(parts: &[&dyn Cleanable<C>], c: &C, id: &str) -> Option<Part> {
    let p = parts.iter().find(|p| p.id() == id)?;
    let (freed, failed) = p.empty(c);
    let size = super::vrchat_cache::bytes_said(freed);
    let said = if failed == 0 {
        orbiters_i18n::fill(orbiters_i18n::tr(super::quick_clean::DONE), &[("size", &size)])
    } else {
        orbiters_i18n::fill(orbiters_i18n::tr(PARTLY), &[("size", &size), ("count", &failed)])
    };
    Some(Part { id: p.id().into(), title: p.title().into(), bytes: p.measure(c), busy: false, said: Some(said) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A made-up cache: its bytes held in the context.
    fn held(c: &AtomicU64) -> u64 {
        c.load(Ordering::SeqCst)
    }

    fn drop_all(c: &AtomicU64) -> (u64, u64) {
        (c.swap(0, Ordering::SeqCst), 0)
    }

    fn drop_some(c: &AtomicU64) -> (u64, u64) {
        (c.swap(5, Ordering::SeqCst) - 5, 2)
    }

    #[test]
    fn a_registered_part_is_measured_and_emptied_on_its_own() {
        let cache = AtomicU64::new(212_000_000);
        let search = Fns { id: AVATAR_SEARCH_ID, title: AVATAR_SEARCH, measure: held, empty: drop_all };
        let parts: [&dyn Cleanable<AtomicU64>; 1] = [&search];
        let rows = measure(&parts, &cache);
        assert_eq!(rows.iter().map(|p| (p.id.as_str(), p.bytes)).collect::<Vec<_>>(), [(AVATAR_SEARCH_ID, 212_000_000)]);
        let after = empty(&parts, &cache, AVATAR_SEARCH_ID).expect("registered");
        assert_eq!(after.bytes, 0);
        assert!(after.said.as_deref().is_some_and(|s| s.contains("202 MB")), "{after:?}");
        assert!(empty(&parts, &cache, "nothing").is_none());
    }

    #[test]
    fn entries_in_use_are_said() {
        let cache = AtomicU64::new(1_048_576 * 10);
        let stuck = Fns { id: "stuck", title: "Stuck", measure: held, empty: drop_some };
        let parts: [&dyn Cleanable<AtomicU64>; 1] = [&stuck];
        let after = empty(&parts, &cache, "stuck").expect("registered");
        assert_eq!(after.bytes, 5);
        assert!(after.said.as_deref().is_some_and(|s| s.contains("2 could not be removed")), "{after:?}");
    }

    #[test]
    fn the_avatar_search_is_registered_and_never_in_quick_clean() {
        assert_eq!(PARTS.iter().map(|p| (p.id(), p.title())).collect::<Vec<_>>(), [(AVATAR_SEARCH_ID, AVATAR_SEARCH)]);
        let mut s = crate::parts::quick_clean::Status { cache_bytes: 10, ..Default::default() };
        s.parts.push(Part { id: AVATAR_SEARCH_ID.into(), title: AVATAR_SEARCH.into(), bytes: 1_000, busy: false, said: None });
        assert_eq!(s.total(), 10);
    }
}
