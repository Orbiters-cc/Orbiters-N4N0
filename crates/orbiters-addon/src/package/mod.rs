//! A package of the add-on's, as the app may have it: which keys are believed, what the signed documents say ([`documents`]),
//! whether one may be fetched, installed and run ([`decide`]), and whether its bytes are the ones that were signed ([`files`]).
//! Nothing here speaks to anybody or writes anything.

pub mod decide;
pub mod documents;
pub mod files;
pub mod strict;

/// The public half of the key the add-on's releases are signed with, per environment: Base64 of its 32 bytes. Several while one
/// takes another's place. **Empty until there is one** (the private half is the owner's, never this repository's nor the server's):
/// nothing is ever accepted then, so nothing is offered, installed or run. Never the app's own release key, which is refused.
pub const PRODUCTION_KEYS: &[&str] = &[];
pub const DEVELOPMENT_KEYS: &[&str] = &[];

#[cfg(test)]
mod tests;
