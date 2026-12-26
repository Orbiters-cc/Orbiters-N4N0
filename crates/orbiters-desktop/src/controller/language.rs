//! The language with the account, on a thread of its own so nothing waits on the network: a pick goes up, a change on the website comes down. Unreachable
//! (or a server without this yet), nothing changes: the last language known stays until the next try.

use super::rest::Part;
use super::{Controller, Shared};
use std::time::{Duration, Instant};

/// How often the account is asked: a change on the website shows here within this.
const ASK_EVERY: Duration = Duration::from_secs(5 * 60);
/// How often a pick that did not reach the account tries again.
const SEND_EVERY: Duration = Duration::from_secs(60);

/// What is due now.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Due {
    Nothing,
    /// Signed out: what the account said no longer applies (a pick not sent is the person's, and stays).
    Forget,
    /// A pick goes up.
    Send(Option<String>),
    /// What the account says.
    Ask,
}

/// What the language wants, from what is known. `signed_in`: `None` until the account was read at all: nothing is forgotten on the way up.
pub(super) fn due(signed_in: Option<bool>, language: Option<&str>, unsent: bool, new_account: bool, since_try: Option<Duration>) -> Due {
    match signed_in {
        None => Due::Nothing,
        Some(false) if language.is_some() && !unsent => Due::Forget,
        Some(false) => Due::Nothing,
        Some(true) if unsent => {
            if new_account || since_try.is_none_or(|t| t >= SEND_EVERY) {
                Due::Send(language.map(str::to_string))
            } else {
                Due::Nothing
            }
        }
        Some(true) if new_account || since_try.is_none_or(|t| t >= ASK_EVERY) => Due::Ask,
        Some(true) => Due::Nothing,
    }
}

/// `language` (a tag kept here) as the account has it: the furry English is this app's own, and goes up as English.
fn as_account(language: Option<&str>) -> Option<String> {
    language.map(|tag| orbiters_i18n::normalize(tag).map_or(tag, |l| l.plain().tag()).to_string())
}

/// Whether an account can have `language`: the website has no Russian or German, and refuses them (production 12-24, 0.3.17: "HTTP 400"). Such a
/// pick stays this computer's: never sent, and so never replaced by what the account says.
fn account_has(language: Option<&str>) -> bool {
    use orbiters_i18n::Language;
    !matches!(language.and_then(orbiters_i18n::normalize), Some(Language::Ru | Language::De))
}

/// How long until [`due`] has something by the clock alone: the next try, with an account (what else it follows wakes it).
pub(super) fn wait(signed_in: Option<bool>, unsent: bool, since_try: Option<Duration>) -> Option<Duration> {
    let every = if unsent { SEND_EVERY } else { ASK_EVERY };
    (signed_in == Some(true)).then(|| every.saturating_sub(since_try.unwrap_or(every)).max(Duration::from_secs(1)))
}

/// The language's requests to Orbiters, failing for a while ([`super::streak::Quiet::warns`]).
static LANGUAGE: super::streak::Quiet = super::streak::Quiet::new("language with the account"); // i18n: not shown (the log)

impl Controller {
    pub(super) fn start_language(self: &Shared) {
        let mut token: Option<String> = None;
        let mut tried: Option<Instant> = None;
        let mut told = false;
        self.schedule(
            super::scheduler::Lane::Io,
            "language",
            |s| (Part::of(&s.settings), Part::of(&s.account)),
            move |ctl| {
                if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                    return super::scheduler::Step::Done;
                }
                ctl.language_turn(&mut token, &mut tried, &mut told);
                let unsent = ctl.with_settings(|s| s.language_unsent);
                super::scheduler::Step::Wait(wait(ctl.language_account().as_ref().map(Option::is_some), unsent, tried.map(|t| t.elapsed())))
            },
        );
    }

    fn language_turn(self: &Shared, token: &mut Option<String>, tried: &mut Option<Instant>, told: &mut bool) {
        // The two fields asked, not a copy of every setting once a second (LIGHT-DESKTOP-15).
        let (language, unsent) = self.with_settings(|s| (s.language.clone(), s.language_unsent));
        let account = self.language_account();
        let signed_in = account.as_ref().map(Option::is_some);
        let now_token = account.as_ref().and_then(|a| a.as_ref().map(|(_, t)| t.clone()));
        let new_account = now_token.is_some() && now_token != *token;
        if account.is_some() {
            *token = now_token;
        }
        let what = due(signed_in, language.as_deref(), unsent, new_account, tried.map(|t| t.elapsed()));
        let Some(Some((api, credential))) = account else {
            if what == Due::Forget {
                self.update_settings(|s| {
                    if !s.language_unsent {
                        s.language = None;
                    }
                });
            }
            return;
        };
        let mut note = |e: anyhow::Error| {
            // A refused credential is the account's one path (batch 1209), not this feature's warning.
            if self.orbiters_refused(&e, &credential) {
                return;
            }
            // Offline, a timeout or Orbiters restarting (production 12-12..12-14: "HTTP: timed out", "HTTP 503", "os 11001" as
            // warnings): the log's line once a run, a warning once that lasted, or for anything else.
            if LANGUAGE.warns(&e) {
                log_warn!("language with the account: {e:#}", e = e);
            } else if !std::mem::replace(told, true) {
                log_info!("language with the account: {e:#}", e = e);
            }
        };
        match what {
            Due::Send(language) => {
                *tried = Some(Instant::now());
                if !account_has(language.as_deref()) {
                    return;
                }
                match api.set_language(&credential, as_account(language.as_deref()).as_deref()) {
                    // Picked again meanwhile: that one still has to go.
                    Ok(_) => {
                        LANGUAGE.answered();
                        self.update_settings(|s| {
                            if s.language == language {
                                s.language_unsent = false;
                            }
                        })
                    }
                    Err(e) => note(e),
                }
            }
            Due::Ask => {
                *tried = Some(Instant::now());
                match api.language(&credential) {
                    Ok(answer) => {
                        LANGUAGE.answered();
                        let answer = answer.map(|l| l.tag().to_string());
                        // The account says English of the furry one picked here: the same choice.
                        if answer != as_account(language.as_deref()) {
                            self.update_settings(|s| {
                                if !s.language_unsent {
                                    s.language = answer;
                                }
                            });
                        }
                    }
                    Err(e) => note(e),
                }
            }
            Due::Forget | Due::Nothing => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATER: Option<Duration> = Some(Duration::from_secs(3600));
    const JUST_NOW: Option<Duration> = Some(Duration::from_secs(1));

    #[test]
    fn nothing_is_forgotten_before_the_account_is_known() {
        assert_eq!(due(None, Some("ja"), false, false, None), Due::Nothing);
    }

    #[test]
    fn signing_out_goes_back_to_the_computer_but_keeps_a_pick_not_sent() {
        assert_eq!(due(Some(false), Some("ja"), false, false, None), Due::Forget);
        assert_eq!(due(Some(false), None, false, false, None), Due::Nothing);
        assert_eq!(due(Some(false), Some("ja"), true, false, None), Due::Nothing);
    }

    #[test]
    fn the_furry_english_is_english_to_the_account() {
        assert_eq!(as_account(Some("en-x-furry")).as_deref(), Some("en"));
        assert_eq!(as_account(Some("de")).as_deref(), Some("de"));
        assert_eq!(as_account(None), None);
    }

    /// Every language is one or the other: a new one is thought of here.
    #[test]
    fn only_the_languages_of_the_website_go_up() {
        let kept: Vec<_> = orbiters_i18n::Language::ALL.into_iter().filter(|l| !account_has(Some(l.tag()))).map(|l| l.tag()).collect();
        assert_eq!(kept, ["ru", "de"]);
        assert!(account_has(None), "same as this computer clears the account's");
        // Kept as not sent, the pick is neither asked over nor forgotten when signed out.
        assert_eq!(due(Some(true), Some("de"), true, false, JUST_NOW), Due::Nothing);
        assert_eq!(due(Some(false), Some("de"), true, false, None), Due::Nothing);
    }

    #[test]
    fn a_pick_goes_up_and_tries_again_at_its_pace() {
        assert_eq!(due(Some(true), Some("fr"), true, false, None), Due::Send(Some("fr".into())));
        assert_eq!(due(Some(true), None, true, false, None), Due::Send(None), "same as this computer clears the account's");
        assert_eq!(due(Some(true), Some("fr"), true, false, JUST_NOW), Due::Nothing, "the server is down: not every second");
        assert_eq!(due(Some(true), Some("fr"), true, false, LATER), Due::Send(Some("fr".into())));
        assert_eq!(due(Some(true), Some("fr"), true, true, JUST_NOW), Due::Send(Some("fr".into())), "picked before signing in: it goes up when signed in");
    }

    /// The thread sleeps until then, never past what is due.
    #[test]
    fn it_sleeps_until_something_is_due() {
        assert_eq!((wait(None, true, None), wait(Some(false), true, LATER)), (None, None), "nobody to ask");
        for unsent in [false, true] {
            for since in [None, JUST_NOW, LATER, Some(Duration::from_secs(59)), Some(Duration::from_secs(299))] {
                let left = wait(Some(true), unsent, since).unwrap();
                let then = Some(since.unwrap_or(ASK_EVERY) + left);
                assert_ne!(due(Some(true), Some("fr"), unsent, false, then), Due::Nothing, "{unsent} {since:?}");
                assert!(left <= ASK_EVERY);
            }
        }
    }

    #[test]
    fn the_account_is_asked_on_signing_in_and_now_and_then() {
        assert_eq!(due(Some(true), None, false, true, JUST_NOW), Due::Ask);
        assert_eq!(due(Some(true), Some("ja"), false, false, None), Due::Ask, "at the start");
        assert_eq!(due(Some(true), Some("ja"), false, false, JUST_NOW), Due::Nothing);
        assert_eq!(due(Some(true), Some("ja"), false, false, LATER), Due::Ask);
    }
}
