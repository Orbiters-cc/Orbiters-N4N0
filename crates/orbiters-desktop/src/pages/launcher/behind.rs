//! What the friends list says when it does not follow VRChat (batch 1129 B: a list two days old showed as live, with a small
//! grey date as the only sign). A moment of connecting is said quietly, as the sign-in's line always was; anything that keeps
//! the list from following VRChat for longer is said plainly at the list's head: since when it is not up to date, why, and
//! Try again. The service decides which ([`orbiters_core::launcher::Behind`], `controller/launcher.rs`'s `launcher_follow`).

use super::{Cx, State};
use egui::{pos2, vec2, Align2, Rect, Ui};
use orbiters_core::launcher::{Action, Behind, BehindWhy};
use orbiters_i18n::tr;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{paint, widgets};

/// When the list was last VRChat's own, in the page's words: the time today, else the day and the time.
pub(super) fn since_text(at: i64, now: i64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(at).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let offset = time::UtcOffset::local_offset_at(at).unwrap_or(time::UtcOffset::UTC);
    let (local, today) = (at.to_offset(offset), time::OffsetDateTime::from_unix_timestamp(now).unwrap_or(at).to_offset(offset).date());
    let clock = format!("{:02}:{:02}", local.hour(), local.minute());
    if local.date() == today {
        clock
    } else {
        format!("{:04}-{:02}-{:02} {clock}", local.year(), u8::from(local.month()), local.day())
    }
}

/// The title and the words of a list that does not follow VRChat.
/// `elsewhere`: VRChat is used through another computer, whose list is read every minute instead.
pub(super) fn words(behind: &Behind, now: i64, elsewhere: bool) -> (String, String) {
    let title = match behind.since {
        Some(at) => orbiters_i18n::tr!("Not updated since {when}", when = since_text(at, now)),
        None => tr("Not updated yet").to_string(),
    };
    let body = match &behind.why {
        BehindWhy::Orbiters => tr("N4N0 uses your VRChat sign-in only once Orbiters confirms it, and Orbiters can't be reached right now. N4N0 keeps trying by itself.").to_string(),
        BehindWhy::Vrchat(error) => orbiters_i18n::tr!("{error} N4N0 keeps trying by itself.", error = error.trim()),
        BehindWhy::Live if elsewhere => tr("VRChat's live updates were cut. N4N0 is reconnecting, and reads the whole list every minute until then.").to_string(),
        BehindWhy::Live => tr("VRChat's live updates were cut. N4N0 is reconnecting, and reads the whole list every 10 minutes until then.").to_string(),
        // Said quietly ([`note`]), never as a card.
        BehindWhy::Away(device) => orbiters_i18n::tr!("{device} can't be reached right now.", device = device),
        BehindWhy::Connecting => tr("Connecting to VRChat…").to_string(),
    };
    (title, body)
}

/// The note at the list's head while a signed-in account's list does not follow VRChat; where the next part starts, or
/// `None` when the list follows VRChat (nothing drawn).
pub(super) fn note(ui: &mut Ui, cx: &mut Cx, state: &mut State, inner: Rect, y: f32, clock: f64) -> Option<f32> {
    let behind = state.data.behind.clone()?;
    let p = ui.painter().clone();
    if !behind.loud() {
        // As the sign-in's line said it while connecting: a spinner and the account's name.
        let login = &cx.snap.vrchat_login;
        if let BehindWhy::Away(_) = behind.why {
            return Some(away(ui, inner, y, &behind, state.now()));
        }
        let name = login.shown_user().map(|u| u.display_name.clone()).filter(|n| !n.trim().is_empty());
        let text = match name {
            _ if login.user.is_some() => tr("Reading your friends from VRChat…").to_string(),
            // Sync 1130 S: another of the member's devices gives its sign-in.
            _ if login.connecting_from().is_some() => login.connecting_from().unwrap_or_default(),
            Some(name) => orbiters_i18n::tr!("Connecting to VRChat as {name}…", name = name),
            None => tr("Connecting to VRChat…").to_string(),
        };
        let row = Rect::from_min_size(pos2(inner.left() + 2.0, y), vec2(inner.width() - 4.0, 36.0));
        widgets::frame(&p, row, 12.0, theme::white(0.04));
        orbiters_ui::feedback::spinner(&p, pos2(row.left() + 18.0, row.center().y), 6.0, 2.0, theme::fg_3());
        widgets::text_truncated(&p, pos2(row.left() + 34.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(&text, 12.5).color(theme::fg_2()), row.width() - 44.0);
        return Some(y + row.height() + 10.0);
    }
    // Said plainly, as the sign-in's card is laid out, in the warning's colour.
    let (title, body) = words(&behind, state.now(), state.data.elsewhere);
    let w = inner.width() - 4.0;
    let body = Txt::new(&body, 12.0).color(theme::fg_2()).line_height(16.0);
    let galley = ui.painter().layout_job(body.job(w - 28.0));
    let h = 14.0 + 18.0 + galley.size().y + 12.0 + 32.0 + 12.0;
    let card = Rect::from_min_size(pos2(inner.left() + 2.0, y), vec2(w, h));
    widgets::frame(&p, card, 14.0, theme::alpha(theme::WARN, 0.1));
    paint::stroke_squircle(&p, card, theme::squircle(14.0), egui::Stroke::new(1.0, theme::alpha(theme::WARN, 0.24)));
    widgets::icon(&p, pos2(card.left() + 22.0, card.top() + 23.0), icons::WARNING_CIRCLE, 15.0, theme::WARN);
    widgets::text_truncated(&p, pos2(card.left() + 36.0, card.top() + 23.0), Align2::LEFT_CENTER, &Txt::new(&title, 13.0).weight(weight::SEMIBOLD), w - 48.0);
    p.galley(pos2(card.left() + 14.0, card.top() + 14.0 + 18.0 + 4.0), galley, theme::fg_2());
    let b = widgets::Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(widgets::Variant::Secondary).size(widgets::Size::Sm).id_salt("launcher-behind-again");
    let bw = b.desired_width(ui);
    if b.show_at(ui, Rect::from_min_size(pos2(card.left() + 14.0, card.bottom() - 12.0 - 32.0), vec2(bw, 32.0))).clicked() {
        state.act(cx, clock, Action::Refresh);
        state.mine.read_again();
        state.mine_listed.clear();
    }
    Some(y + h + 10.0)
}

/// The computer VRChat is used through cannot be reached: one quiet line, with the time of what is on show.
fn away(ui: &mut Ui, inner: Rect, y: f32, behind: &Behind, now: i64) -> f32 {
    let (title, body) = words(behind, now, true);
    let p = ui.painter().clone();
    let row = Rect::from_min_size(pos2(inner.left() + 2.0, y), vec2(inner.width() - 4.0, 52.0));
    widgets::frame(&p, row, 12.0, theme::white(0.04));
    widgets::icon(&p, pos2(row.left() + 18.0, row.center().y), icons::CLOCK, 15.0, theme::fg_3());
    let w = row.width() - 44.0;
    widgets::text_truncated(&p, pos2(row.left() + 34.0, row.top() + 17.0), Align2::LEFT_CENTER, &Txt::new(&body, 12.5).color(theme::fg_2()), w);
    widgets::text_truncated(&p, pos2(row.left() + 34.0, row.top() + 35.0), Align2::LEFT_CENTER, &Txt::new(&title, 12.0).color(theme::fg_3()), w);
    y + row.height() + 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_795_000_000;

    #[test]
    fn a_list_from_another_day_says_the_day_and_one_of_today_the_time() {
        let today = since_text(NOW - 60, NOW);
        assert_eq!(today.len(), 5, "{today}");
        let before = since_text(NOW - 2 * 86_400, NOW);
        assert!(before.len() == 16 && before.contains('-') && before.ends_with(&since_text(NOW - 2 * 86_400, NOW - 2 * 86_400)), "{before}");
    }

    #[test]
    fn every_reason_is_said_with_its_way_out_and_none_is_quiet_but_connecting() {
        for why in [BehindWhy::Orbiters, BehindWhy::Vrchat("VRChat could not be reached. Try again shortly.".into()), BehindWhy::Live] {
            let behind = Behind { since: Some(NOW - 2 * 86_400), why };
            assert!(behind.loud());
            let (title, body) = words(&behind, NOW, false);
            assert!(title.contains(&since_text(NOW - 2 * 86_400, NOW)), "{title}");
            assert!(!body.is_empty());
        }
        assert!(!Behind { since: None, why: BehindWhy::Connecting }.loud());
        assert_eq!(words(&Behind { since: None, why: BehindWhy::Orbiters }, NOW, false).0, "Not updated yet");
    }
}
