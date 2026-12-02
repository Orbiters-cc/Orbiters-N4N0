//! The other cleanable parts of Home's Free space details (batch 1201 C round 4): each its own row, its size and its own clean
//! action, never part of Quick clean's one press. A part is Orbiters' own regenerable data (a cache it fills itself and reads back
//! when it is gone), so emptying it is safe at any time, VRChat running or not.
//!
//! A part is one registration in [`PARTS`]: something that measures and empties, behind [`Cleanable`] ([`Fns`] makes one of two
//! functions). The avatar search's disk cache (`public-avatars` and `avatars` in the app's cache root, branch b1201/e5) registers
//! there as `&Fns { id: AVATAR_SEARCH_ID, title: AVATAR_SEARCH, measure: …::measure, empty: …::empty }`.

use orbiters_i18n::mark;

/// The avatar search's row (Orbiters' own cache of it, b1201/e5).
pub const AVATAR_SEARCH_ID: &str = "avatar-search";
pub const AVATAR_SEARCH: &str = mark("Avatar search (Orbiters)");
/// A part could not be emptied.
pub const NOT_EMPTIED: &str = mark("Not emptied: {error}");

/// A part of Orbiters' own data that the details show and empty on their own.
pub trait Cleanable: Sync {
    /// Its stable name, what a surface asks it by.
    fn id(&self) -> &'static str;
    /// Its row's name (English, marked for translation).
    fn title(&self) -> &'static str;
    /// Its size on disk now.
    fn measure(&self) -> u64;
    /// Empties it; what that freed. Safe at any time.
    fn empty(&self) -> std::io::Result<u64>;
}

/// A part from a measuring and an emptying function.
pub struct Fns {
    pub id: &'static str,
    pub title: &'static str,
    pub measure: fn() -> u64,
    pub empty: fn() -> std::io::Result<u64>,
}

impl Cleanable for Fns {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn measure(&self) -> u64 {
        (self.measure)()
    }
    fn empty(&self) -> std::io::Result<u64> {
        (self.empty)()
    }
}

/// The registered parts, in their rows' order. b1201/e5 adds the avatar search here.
pub static PARTS: &[&dyn Cleanable] = &[];

pub use crate::parts::quick_clean::Part;

/// Each of `parts` measured, as the details show it.
pub fn measure(parts: &[&dyn Cleanable]) -> Vec<Part> {
    parts.iter().map(|c| Part { id: c.id().into(), title: c.title().into(), bytes: c.measure(), busy: false, said: None }).collect()
}

/// Empties the part `id` of `parts`, then measures it again: the row as it now is, `None` for a part not registered.
pub fn empty(parts: &[&dyn Cleanable], id: &str) -> Option<Part> {
    let c = parts.iter().find(|c| c.id() == id)?;
    let said = match c.empty() {
        Ok(freed) => orbiters_i18n::fill(orbiters_i18n::tr(super::quick_clean::DONE), &[("size", &super::vrchat_cache::bytes_said(freed))]),
        Err(e) => orbiters_i18n::fill(orbiters_i18n::tr(NOT_EMPTIED), &[("error", &e)]),
    };
    Some(Part { id: c.id().into(), title: c.title().into(), bytes: c.measure(), busy: false, said: Some(said) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static HELD: AtomicU64 = AtomicU64::new(0);

    fn held() -> u64 {
        HELD.load(Ordering::SeqCst)
    }

    fn drop_all() -> std::io::Result<u64> {
        Ok(HELD.swap(0, Ordering::SeqCst))
    }

    fn refuse() -> std::io::Result<u64> {
        Err(std::io::Error::other("in use"))
    }

    #[test]
    fn a_registered_part_is_measured_and_emptied_on_its_own() {
        HELD.store(212_000_000, Ordering::SeqCst);
        let search = Fns { id: AVATAR_SEARCH_ID, title: AVATAR_SEARCH, measure: held, empty: drop_all };
        let stuck = Fns { id: "stuck", title: "Stuck", measure: || 5, empty: refuse };
        let parts: [&dyn Cleanable; 2] = [&search, &stuck];
        let rows = measure(&parts);
        assert_eq!(rows.iter().map(|p| (p.id.as_str(), p.bytes)).collect::<Vec<_>>(), [(AVATAR_SEARCH_ID, 212_000_000), ("stuck", 5)]);
        // Emptying one leaves the other as it was, and says what it freed.
        let after = empty(&parts, AVATAR_SEARCH_ID).expect("registered");
        assert_eq!(after.bytes, 0);
        assert!(after.said.as_deref().is_some_and(|s| s.contains("MB")), "{after:?}");
        let failed = empty(&parts, "stuck").expect("registered");
        assert_eq!(failed.bytes, 5);
        assert!(failed.said.as_deref().is_some_and(|s| s.contains("in use")), "{failed:?}");
        assert!(empty(&parts, "nothing").is_none());
    }

    #[test]
    fn the_parts_are_never_in_quick_clean() {
        let mut s = crate::parts::quick_clean::Status { cache_bytes: 10, ..Default::default() };
        s.parts.push(Part { id: AVATAR_SEARCH_ID.into(), title: AVATAR_SEARCH.into(), bytes: 1_000, busy: false, said: None });
        assert_eq!(s.total(), 10);
    }
}
