//! Whether a private 3D capture could show inside VRChat now: one shared with the person, or one of theirs they shared with somebody. Only then does
//! the notice about it come up (`pages/consent.rs`), and only then may Orbiters hear where they are (`controller/presence.rs`). It is read from the
//! person's own gallery on Orbiters, and says nothing of where they are.

use super::rest::{until, Part};
use super::scheduler::{Lane, Step};
use super::{Controller, Shared};
use orbiters_core::account::Api;
use orbiters_core::locks::*;
use orbiters_core::settings::Settings;
use orbiters_core::shares::{Item, Kind, Query, PAGE};
use std::time::{Duration, Instant};

/// Looked at again after this long while Orbiters is told where the person is: the last one may have been taken back.
const EVERY: Duration = Duration::from_secs(600);
/// A look that failed is tried again after this long.
const AGAIN: Duration = Duration::from_secs(300);
/// Pages read of each of the two lists; none among the newest of them counts as none.
const PAGES: usize = 10;

/// What a look was for: the account, the newest thing shared with it, and the shares made here.
type Key = (String, String, u64, usize);

#[derive(Default)]
pub(super) struct Look {
    key: Option<Key>,
    at: Option<Instant>,
    failed: bool,
}

/// It shows to somebody in the world by name, and is not public.
fn private(item: &Item) -> bool {
    item.kind == Kind::Capture && !item.public && item.hidden.is_none() && (!item.mine || !item.grants.is_empty())
}

/// Whether the answer matters: shared, or still to be told about.
fn wanted(s: &Settings) -> bool {
    s.world_sharing
}

fn any(api: &Api, token: &str) -> anyhow::Result<bool> {
    for filter in ["shared", "mine"] {
        let mut query = Query { filter: filter.into(), kind: Some(Kind::Capture), limit: PAGE, ..Default::default() };
        for _ in 0..PAGES {
            let page = api.captures(token, &query)?;
            if page.items.iter().any(private) {
                return Ok(true);
            }
            if page.next.is_none() || page.next == query.cursor {
                break;
            }
            query.cursor = page.next;
        }
    }
    Ok(false)
}

pub(super) fn spawn(ctl: Shared) {
    ctl.schedule(
        Lane::Io,
        "private-captures",
        |s| (Part::of(&s.account), s.settings.development, s.shared_inbox.latest, s.capture_shares.iter().filter(|j| j.outcome.is_some()).count(), wanted(&s.settings), s.vrchat.running),
        |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return Step::Done;
            }
            Step::Wait(ctl.private_captures_turn(ctl.account_api()))
        },
    );
}

impl Controller {
    /// One look for `who`, the account signed in, when one is due. How long until the next without a change.
    pub(super) fn private_captures_turn(&self, who: Option<(Api, String)>) -> Option<Duration> {
        let snap = self.view();
        let say = |are: bool| self.update_if(|s| std::mem::replace(&mut s.private_captures, are) != are);
        let Some((api, token)) = who.filter(|_| wanted(&snap.settings)) else {
            *self.private_captures.locked() = Look::default();
            say(false);
            return None;
        };
        let key: Key = (api.url(""), token.clone(), snap.shared_inbox.latest, snap.capture_shares.iter().filter(|j| j.outcome.is_some()).count());
        let rests = |look: &Look| {
            let every = if look.failed { AGAIN } else { EVERY };
            (look.failed || snap.settings.world_sharing_on() && snap.vrchat.running).then(|| until(look.at, every))
        };
        {
            let mut look = self.private_captures.locked();
            if look.key.as_ref() == Some(&key) && rests(&look).is_none_or(|wait| !wait.is_zero()) {
                return rests(&look);
            }
            // Another account: nothing of the one before counts for it.
            if look.key.as_ref().is_none_or(|(base, of, ..)| *base != key.0 || *of != key.1) {
                say(false);
            }
            look.key = Some(key);
        }
        let found = any(&api, &token);
        let mut look = self.private_captures.locked();
        (look.at, look.failed) = (Some(Instant::now()), found.is_err());
        // (One that failed changes nothing: Orbiters shows nothing of the person 30 minutes after the last report anyway.)
        if let Ok(are) = found {
            say(are);
        }
        rests(&look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a private capture somebody was given counts, and only while the answer matters is anything asked.
    #[test]
    fn a_private_capture_is_found_among_what_is_shared_and_mine() {
        let item = |more: &str| format!(r#"{{"items":[{{"type":"capture","id":7,{more}}}],"next":null}}"#);
        let grant = r#""grants":[{"id":1,"vrchatUserId":"usr_x"}]"#;
        let none = r#"{"items":[],"next":null}"#.to_string();
        for (shared, mine, are) in [
            (none.clone(), item(&format!(r#""mine":true,"public":false,{grant}"#)), true),
            (item(r#""mine":false,"public":false"#), none.clone(), true),
            (none.clone(), item(r#""mine":true,"public":false,"grants":[]"#), false),
            (item(r#""mine":false,"public":true"#), item(&format!(r#""mine":true,"public":true,{grant}"#)), false),
        ] {
            let (api, seen) = crate::controller::shares::tests::stand_in(vec![("GET /captures?filter=shared", 200, shared.clone()), ("GET /captures?filter=mine", 200, mine.clone())]);
            let ctl = Controller::new(Settings::default());
            ctl.private_captures_turn(Some((api.clone(), "t".into())));
            assert_eq!(ctl.view().private_captures, are, "{shared} {mine}");
            let asked = seen.lock().unwrap().len();
            // Turned off: nothing is read of it any more.
            ctl.update(|s| s.settings.world_sharing = false);
            assert!(ctl.private_captures_turn(Some((api, "t".into()))).is_none() && !ctl.view().private_captures);
            assert_eq!(seen.lock().unwrap().len(), asked);
        }
    }
}
