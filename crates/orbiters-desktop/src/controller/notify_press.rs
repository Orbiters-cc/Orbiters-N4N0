//! What a press on a card of the desktop does ([`crate::desktop_notify::Does`]): the launcher's own actions and the social notices' own
//! commands, as the same press on Home or in the headset does them. Nothing is said where it went through beyond what those say themselves
//! ("Invite sent" is a card of its own); where it did not, a card says why, the one pressed being gone by then.

use super::Shared;
use crate::desktop_notify::{self, DesktopNotice, Does};
use crate::parts::social_notice::SocialNoticeCommand;
use orbiters_core::launcher::Notice;
use orbiters_i18n::tr;

impl super::Controller {
    /// The handle of the card about `route` was pressed. Opening a page is the caller's (`service`).
    pub fn notify_press(self: &Shared, does: Does, route: String) {
        match does {
            Does::Launcher { action, then } => self.launcher_action_then(action, true, move |ctl, outcome| match why_not(outcome) {
                Some(why) => desktop_notify::push(DesktopNotice::failed(&why, route)),
                None => {
                    if let Some(then) = then {
                        ctl.launcher_action(then, true);
                    }
                }
            }),
            Does::Notice(command) => {
                if let SocialNoticeCommand::GroupPhotoInviteMe { id } | SocialNoticeCommand::WantToPlayAct { id } = &command {
                    desktop_notify::pressed(*id);
                }
                self.social_notice_command(command);
            }
            Does::Open(_) | Does::Nothing => {}
        }
    }
}

impl super::Controller {
    /// The social notice `id` was not done, because of `why`: said on a card where the press was made on one.
    pub(super) fn failed_on_the_desktop(&self, id: u64, why: &str, route: &str) {
        if desktop_notify::was_pressed(id) {
            desktop_notify::push(DesktopNotice::failed(why, route.to_string()));
        }
    }
}

/// Why an action was not done, from its outcome; none when it was.
fn why_not(outcome: Option<&Notice>) -> Option<String> {
    match outcome? {
        Notice::Error(text) | Notice::Failed { text, .. } => Some(text.clone()),
        Notice::CoolingDown { .. } => Some(tr("That was done a moment ago. Try again shortly.").into()),
        Notice::Sent { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::SentKind;

    #[test]
    fn only_what_was_not_done_is_said() {
        assert_eq!(why_not(None), None);
        assert_eq!(why_not(Some(&Notice::Sent { to: "usr_kite".into(), action: SentKind::Boop })), None);
        assert_eq!(why_not(Some(&Notice::Error("no".into()))).as_deref(), Some("no"));
        assert_eq!(why_not(Some(&Notice::Failed { to: "usr_kite".into(), action: SentKind::Invite, text: "no".into() })).as_deref(), Some("no"));
        assert!(why_not(Some(&Notice::CoolingDown { to: "usr_kite".into(), until: 5 })).is_some());
    }

    /// A failure is told on the desktop only where the press was made there, and once.
    #[test]
    fn a_social_notice_pressed_elsewhere_stays_where_it_is() {
        let id = 9_310_001;
        assert!(!desktop_notify::was_pressed(id));
        desktop_notify::pressed(id);
        assert!(desktop_notify::was_pressed(id) && !desktop_notify::was_pressed(id));
    }
}
