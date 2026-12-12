//! Embedded translation catalogs (`../orbiters-i18n/catalog/<area>/<language>.json`) for Orbiters - N4N0's
//! shipped programs. Exposed through a non-inlined function over a private `static` so editing a catalog JSON does
//! not alter this crate's `.rmeta` ABI or invalidate incremental codegen units in downstream binaries.

static CATALOGS: &[(&str, &str, &str)] = include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

/// The catalogs built in: `(area, language tag, its JSON)`.
#[inline(never)]
pub fn catalogs() -> &'static [(&'static str, &'static str, &'static str)] {
    CATALOGS
}
