//! A package of the add-on's, as the app may have it: which keys are believed, what the signed documents say ([`documents`]),
//! whether one may be fetched, installed and run ([`decide`]), and whether its bytes are the ones that were signed ([`files`]).
//! Nothing here speaks to anybody or writes anything.

pub mod decide;
pub mod documents;
pub mod files;
pub mod strict;

/// The public half of the key the add-on's releases are signed with, per environment: Base64 of its 32 bytes. Several while one
/// takes another's place. The private halves are the owner's, offline: never this repository's nor the server's. Empty, nothing is
/// ever accepted, so nothing is offered, installed or run. Never the app's own release key, which is refused.
///
/// Production: key id `8abc346f479c8951` (made 2026-12-04). Development: key id `9f952e0f7364e57d` (made 2026-12-04).
pub const PRODUCTION_KEYS: &[&str] = &["mH+LbGJE/69mCUH4cEEjUz5kSI9PYaqs+rtLyk4BSog="];
pub const DEVELOPMENT_KEYS: &[&str] = &["rYFsHlplPcpZGCAr0ePgg46ffCYjiM3NGLKnT7WG5kw="];

#[cfg(test)]
mod tests;
