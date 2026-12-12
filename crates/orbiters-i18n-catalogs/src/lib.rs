//! Embedded translation catalogs (`../orbiters-i18n/catalog/<area>/<language>.json`) for Orbiters - N4N0's
//! shipped programs. Pass [`CATALOGS`] to `orbiters_i18n::set_catalogs` at program start.

/// The catalogs built in: `(area, language tag, its JSON)`.
pub const CATALOGS: &[(&str, &str, &str)] = include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));
