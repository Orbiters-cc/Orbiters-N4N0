//! Two sign-ins that must never be taken for each other (b1203, Enzo's friend: Home's "Sign in to VRChat" led to
//! Settings, whose only button then was the Orbiters account's "Sign in", and that opened the website). Signing in to
//! **Orbiters** happens in the browser, so every button that does it says "Orbiters" and carries the opens-in-browser
//! mark; signing in to **VRChat** happens in this app's own form (Settings › VRChat account), never on a website. Linking
//! a VRChat account to the Orbiters account is a third thing, worded on its own (`vrchat_link_card.rs`).
use orbiters_i18n::mark;

/// The button of the Orbiters sign-in (it opens the browser: `icons::ARROW_SQUARE_OUT` beside it, [`IN_BROWSER`] as its hint).
pub const SIGN_IN_ORBITERS: &str = mark("Sign in to Orbiters");
pub const IN_BROWSER: &str = mark("Opens in your browser");
/// The VRChat sign-in while nobody is signed in to Orbiters here.
pub const ORBITERS_FIRST: &str = mark("Sign in to Orbiters first");
pub const ORBITERS_FIRST_WHY: &str = mark("Signing in to VRChat here needs your Orbiters account. Sign in to Orbiters in your browser, then come back: the VRChat form is in this app, never on a website.");
/// While the Orbiters sign-in waits in the browser.
pub const FINISH_IN_BROWSER: &str = mark("Finish signing in to Orbiters in your browser. Then you can sign in to VRChat here.");
/// Orbiters said no for this Orbiters account.
pub const NOT_OPEN: &str = mark("Not open to your Orbiters account");
pub const NOT_OPEN_WHY: &str = mark("Orbiters has not opened VRChat sign-in to your Orbiters account. It shows here by itself once it does.");
/// Orbiters' answer is not known yet.
pub const CHECKING: &str = mark("Asking Orbiters whether your account can sign in to VRChat here…");
/// Home's card: a short line for each state.
pub const HOME_ORBITERS_FIRST: &str = mark("Sign in to Orbiters first, then to VRChat here.");
pub const HOME_FINISH: &str = mark("Finish signing in to Orbiters in your browser.");
pub const HOME_NOT_OPEN: &str = mark("VRChat sign-in is not open to your Orbiters account yet.");
