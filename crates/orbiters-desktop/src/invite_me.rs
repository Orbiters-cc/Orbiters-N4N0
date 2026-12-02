//! "Invite me" wherever it is in the window (batch 1201 A, Enzo: "when clicking on the button 'Invite me', make it show a
//! load animation until the invitation has been sent ... otherwise explain what happened and what the user can do to solve
//! this"): the one busy face a pressed Invite me takes while VRChat (or Orbiters' account) answers, the one way its answer
//! is said, and the words of every failure with what to do about it. The sending itself stays where it was (the person's
//! own VRChat account through `vrchat_data`, else Orbiters' account through N4N0's `invite_route`); this only says it.

use crate::controller::vrchat_data::WorldError;
use egui::{pos2, vec2, Align2, Painter, Rect};
use orbiters_core::vrchat_api::Error as Api;
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{feedback, icons, widgets};

/// What a pressed Invite me (or Join) is doing while it waits.
pub fn sending_words(join: bool) -> &'static str {
    if join {
        tr("Joining…")
    } else {
        tr("Sending your invite…")
    }
}

/// Why an invite to oneself (through the person's own VRChat account) did not go, and what to do about it.
pub fn failure_words(e: &WorldError) -> String {
    match e {
        // Checked again after the request too: VRChat may have taken it (A03).
        WorldError::AccountChanged => tr("Your VRChat account changed while this was asked: it may have been sent. Look at your VRChat notifications before pressing again.").into(),
        WorldError::SignInRequired => {
            tr("Nothing was sent: you are not signed in to VRChat in Orbiters - N4N0. Sign in from Settings › VRChat, then press Invite me again.").into()
        }
        WorldError::InvalidWorld => tr("Nothing was sent: VRChat no longer knows this world.").into(),
        WorldError::NotListed => tr("Nothing was sent: that instance is no longer listed. Pick one from the new list.").into(),
        WorldError::Full => tr("Nothing was sent: that instance is full. Pick another one, or make a new one.").into(),
        WorldError::Closed => tr("Nothing was sent: that instance has closed. Pick another one.").into(),
        WorldError::NotJoinable => tr("Nothing was sent: that instance takes only invited people or a group's members.").into(),
        WorldError::BridgeBusy => e.words(),
        WorldError::NotStarted(_) => e.words(),
        WorldError::Api(api) => api_words(api),
    }
}

/// Whether nothing went for certain (VRChat refused it, or it never left): then pressing again is safe, and offered. When
/// the outcome is not known (the account changed after the request, an answer lost), no second press is offered: it could
/// send a second invite (A03).
pub fn not_sent(e: &WorldError) -> bool {
    !matches!(e, WorldError::AccountChanged | WorldError::Api(Api::Unavailable | Api::OutcomeUnknown))
}

/// A VRChat refusal of an invite, and what to do about it.
pub fn api_words(e: &Api) -> String {
    match e {
        Api::Unauthorized => tr("Nothing was sent: your VRChat session expired. Sign in again from Settings › VRChat.").into(),
        Api::RateLimited(wait) => orbiters_i18n::tr!("Nothing was sent: VRChat asks to wait {seconds} s. Press Invite me again then.", seconds = wait.as_secs().max(1)),
        // A request that left may have been taken before its answer was lost (A03).
        Api::Unavailable => tr("VRChat's answer did not come back: it may have been sent. Look at your VRChat notifications before pressing again.").into(),
        Api::DeadlineExceeded => tr("Nothing was sent: the request expired before it went. Press Invite me again.").into(),
        Api::OutcomeUnknown => tr("VRChat may have sent it: look at your VRChat notifications before pressing again.").into(),
        Api::NotFound => tr("Nothing was sent: VRChat no longer knows that instance. Pick another one.").into(),
        Api::Refused(403, _) => tr("Nothing was sent: VRChat does not let you into that instance. Pick another one.").into(),
        other => orbiters_i18n::tr!("Nothing was sent: {error}", error = other),
    }
}

/// The busy face of a pressed Invite me (or Join) in `rect`: a pill with a turning spinner and what it is doing.
pub fn busy(p: &Painter, rect: Rect, words: &str, size: f32) {
    p.rect_filled(rect, theme::radius(rect.height() * 0.5), theme::control());
    feedback::spinner(p, pos2(rect.left() + rect.height() * 0.5, rect.center().y), (rect.height() * 0.19).clamp(5.0, 7.0), 2.0, theme::accent());
    let t = Txt::new(words, size).weight(weight::MEDIUM).color(theme::fg_2());
    widgets::text_truncated(p, pos2(rect.left() + rect.height() * 0.5 + 12.0, rect.center().y), Align2::LEFT_CENTER, &t, rect.width() - rect.height() * 0.5 - 20.0);
}

/// The busy pill's width for `words` at `size`.
pub fn busy_width(ui: &egui::Ui, words: &str, size: f32, height: f32) -> f32 {
    widgets::text_size(ui, &Txt::new(words, size).weight(weight::MEDIUM)).x + height * 0.5 + 24.0
}

/// What came of it, right-aligned in `rect` on up to two lines: sent (green, a check), or what went wrong and what to do
/// (red, a warning). Returns the text's rect (for its hover, which shows all of it when it is cut).
pub fn said(p: &Painter, rect: Rect, ok: bool, words: &str, size: f32) -> Rect {
    let (glyph, color) = if ok { (icons::CHECK_CIRCLE, theme::OK) } else { (icons::WARNING_CIRCLE, theme::DANGER) };
    let width = (rect.width() - 22.0).max(40.0);
    let mut job = Txt::new(words, size).color(color).job(width);
    job.wrap.max_rows = 2;
    let galley = p.layout_job(job);
    let size_v = galley.size();
    // The block's right edge on the row's: its lines start together, the icon before them.
    let at = pos2(rect.right() - size_v.x, rect.center().y - size_v.y * 0.5);
    let shown = Rect::from_min_size(at, vec2(size_v.x, size_v.y));
    p.galley(at, galley, color);
    widgets::icon(p, pos2(shown.left() - 11.0, rect.center().y), glyph, size + 2.0, color);
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every failure says that nothing went (or that it may have) and what to do next: never a bare error.
    #[test]
    fn every_failure_says_what_happened_and_what_to_do() {
        let all = [
            WorldError::AccountChanged,
            WorldError::SignInRequired,
            WorldError::InvalidWorld,
            WorldError::NotListed,
            WorldError::Full,
            WorldError::Closed,
            WorldError::NotJoinable,
            WorldError::Api(Api::Unauthorized),
            WorldError::Api(Api::RateLimited(std::time::Duration::from_secs(20))),
            WorldError::Api(Api::Unavailable),
            WorldError::Api(Api::NotFound),
            WorldError::Api(Api::Refused(403, String::new())),
        ];
        for e in all {
            let words = failure_words(&e);
            // Never "nothing was sent" when it may have gone (A03): then the words send to the notifications first.
            if not_sent(&e) {
                assert!(words.starts_with("Nothing was sent"), "{e:?}: {words}");
            } else {
                assert!(!words.contains("Nothing was sent") && words.contains("notifications"), "{e:?}: {words}");
            }
            assert!(words.len() > 40, "{e:?}: a reason and what to do: {words}");
        }
        assert!(!not_sent(&WorldError::AccountChanged) && !not_sent(&WorldError::Api(Api::Unavailable)) && not_sent(&WorldError::Full));
        assert!(failure_words(&WorldError::Api(Api::RateLimited(std::time::Duration::from_secs(20)))).contains("20 s"));
        assert!(api_words(&Api::OutcomeUnknown).contains("notifications"), "may have gone: look before pressing again");
    }
}
