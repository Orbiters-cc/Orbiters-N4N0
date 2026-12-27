//! The boop choice's emojis (batch 1215, owner: "Be able to select all the available specific boop emoji / sticker by right
//! clicking on a friend in the friend list and clicking "Boop ..."").
//!
//! Every account has VRChat's 65 default emojis ([`launcher_feed::DEFAULT_EMOJIS`]); an account may have more: the emojis it
//! uploaded with VRChat+ and those of its inventory. Those are read through the client (its rate limiting) when the choice
//! opens, at most once an hour per account, and kept here so every refresh of the list offers them too. Stickers are not
//! offered: VRChat's `BoopRequest` names emojis only.

use orbiters_core::locks::*;
use super::*;
use orbiters_core::launcher::BoopEmoji;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an account's emojis are taken as read.
const FRESH: Duration = Duration::from_secs(3600);

struct Kept {
    account: String,
    /// When they were asked for (a read that failed waits as long).
    asked: Instant,
    emojis: Vec<BoopEmoji>,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

/// The emojis offered for `account`: the defaults, then its own when they were read.
pub(super) fn offered(account: Option<&str>) -> Vec<BoopEmoji> {
    let mut all = launcher_feed::boop_emojis();
    if let Some(kept) = KEPT.locked().as_ref().filter(|k| Some(k.account.as_str()) == account) {
        all.extend(kept.emojis.iter().cloned());
    }
    all
}

/// Whether `account`'s emojis are due a read now; marks them asked when they are (one read at a time, one an hour).
fn due(account: &str, now: Instant) -> bool {
    let mut kept = KEPT.locked();
    if kept.as_ref().is_some_and(|k| k.account == account && now.duration_since(k.asked) < FRESH) {
        return false;
    }
    let emojis = kept.take().filter(|k| k.account == account).map(|k| k.emojis).unwrap_or_default();
    *kept = Some(Kept { account: account.to_string(), asked: now, emojis });
    true
}

impl Controller {
    /// [`Action::AccountEmojis`]: the account's own emojis read, unless they were this hour, and put in the choice.
    pub(super) fn launcher_account_emojis(&self, account: Option<&str>) {
        let (Ok(Session { client, by }), Some(account)) = (self.launcher_sender(account), account) else { return };
        if !due(account, Instant::now()) {
            return;
        }
        // Either may be missing (no VRChat+, an empty inventory): what came is offered.
        let files = send_as(&client, account, |c| c.own_files("emoji")).unwrap_or_default();
        let inventory = send_as(&client, account, |c| c.inventory_emojis()).unwrap_or_default();
        let own = launcher_feed::account_emojis(&files, &inventory);
        {
            let mut kept = KEPT.locked();
            if let Some(k) = kept.as_mut().filter(|k| k.account == account) {
                k.emojis = own;
            }
        }
        let offered = offered(Some(account));
        // On its list, or while that is still being read, beside those who are in: never on another tool's copy.
        self.change_coming(&by, |coming| coming.boop_emojis = offered.clone());
        self.publish_launcher(&by, |l| {
            if matches!(&l.source, Source::SignedIn { user_id, .. } if user_id == account) {
                l.boop_emojis = offered;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One read an hour per account; another account's are never offered.
    #[test]
    fn an_account_s_emojis_are_read_once_an_hour_and_offered_only_to_it() {
        let t = Instant::now();
        assert!(due("usr_e1", t));
        assert!(!due("usr_e1", t + Duration::from_secs(60)));
        KEPT.lock().unwrap().as_mut().unwrap().emojis = vec![BoopEmoji { id: "inv_a".into(), picture: "https://x/a.png".into(), glyph: String::new() }];
        assert_eq!(offered(Some("usr_e1")).len(), 66);
        assert_eq!(offered(Some("usr_e2")).len(), 65);
        assert!(due("usr_e1", t + FRESH + Duration::from_secs(1)), "an hour on: read again");
        assert_eq!(offered(Some("usr_e1")).len(), 66, "kept while read again");
    }
}
