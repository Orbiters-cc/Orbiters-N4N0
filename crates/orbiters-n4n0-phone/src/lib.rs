//! Orbiters - N4N0's phone apps, their Rust side: the phones' shared core (`orbiters_n4n0_mobile`) made callable from
//! Swift and Kotlin with UniFFI. The interfaces are SwiftUI and Compose, in the phones' own repositories; this crate
//! gives them flat views to draw ([`view::ViewState`], [`devices::DevicesView`]) and takes what is pressed. What only the
//! phone's system can do comes back through [`bridge::Device`].
//!
//! Each phone repository has a small library crate that re-exports this one (`uniffi_reexport_scaffolding!`), so that both
//! apps have the same interface to the core and neither has a copy of it.

pub mod bridge;
pub mod devices;
pub mod keys;
pub mod media;
pub mod view;

uniffi::setup_scaffolding!("n4n0_core");
