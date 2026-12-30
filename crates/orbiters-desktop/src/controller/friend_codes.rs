//! The codes of the person's VRChat friends (messages, "Want to play", shared 3D views, calls) go to Orbiters while `settings.consent.friends` says
//! so; the senders ask it. Turned off in Settings, Orbiters is asked to forget those it holds, at once and again until
//! it heard it (`settings.consent.friends_to_forget`: also after a restart). Those of a shared view are in its memory alone and go as the view's
//! presence is taken back (`shared_view.rs`).

use super::rest::Part;
use super::scheduler::{Lane, Step};
use super::{Controller, Shared};
use orbiters_core::account::Api;
use std::time::Duration;

/// Asked again after this long when Orbiters could not be told.
const AGAIN: Duration = Duration::from_secs(60);

pub(super) fn spawn(ctl: Shared) {
    ctl.schedule(
        Lane::Io,
        "friend-codes",
        |s| (Part::of(&s.account), s.settings.development, s.settings.consent.friends_to_forget),
        |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return Step::Done;
            }
            // (Signed out: once somebody signs in.)
            let owed = ctl.with_settings(|s| s.consent.friends_to_forget);
            let Some((api, token)) = ctl.messages_signed().filter(|_| owed) else { return Step::Wait(None) };
            Step::Wait((!ctl.friend_codes_forget(&api, &token)).then_some(AGAIN))
        },
    );
}

/// Whether asking again would change nothing: Orbiters did it, or has nothing there for this account.
pub(super) fn heard(status: u16) -> bool {
    (200..300).contains(&status) || (400..500).contains(&status) && !matches!(status, 401 | 408 | 429)
}

impl Controller {
    pub(super) fn friend_codes_on(&self) -> bool {
        self.with_settings(|s| s.consent.friends)
    }

    /// A list of the friends' codes was just sent. Turned off while it was on its way, it may have come in after the request to forget: owed again.
    pub(super) fn friend_codes_sent(self: &Shared) {
        if !self.friend_codes_on() {
            self.update_settings(|s| s.consent.friends_to_forget = true);
        }
    }

    /// Orbiters is asked to forget the friends' codes it holds; whether it heard all of it.
    pub(super) fn friend_codes_forget(self: &Shared, api: &Api, token: &str) -> bool {
        let done = self.messages_forget_friends(api, token) & self.calls_forget_friends(api, token);
        if done {
            // (Turned on again meanwhile, nothing is owed.)
            self.update_settings(|s| s.consent.friends_to_forget = false);
        }
        done
    }
}
