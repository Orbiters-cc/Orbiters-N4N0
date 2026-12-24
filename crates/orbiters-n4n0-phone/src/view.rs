//! What the interface draws, from the core's snapshot: flat, in words (`orbiters_n4n0_mobile::format`, the same on
//! both phones), so that Swift and Kotlin only lay it out.

use orbiters_n4n0_mobile::app::{AccountState, Snapshot};
use orbiters_n4n0_mobile::connection::Phase;
use orbiters_n4n0_mobile::format;
use time::OffsetDateTime;

/// The tone of a status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Tone {
    Good,
    Waiting,
    Bad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Account {
    Checking,
    SignedOut,
    SigningIn,
    SignedIn,
}

/// A saved state, as a row.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StateRow {
    pub id: String,
    pub name: String,
    /// When it was saved and what it keeps.
    pub line: String,
    pub is_default: bool,
    pub pose: bool,
    pub size: bool,
}

/// A line under the Save field, about the last save or apply.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Note {
    pub text: String,
    pub error: bool,
}

/// A message for the person, numbered: each shows once.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub error: bool,
}

/// Everything the interface shows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ViewState {
    pub tone: Tone,
    pub phase_word: String,
    pub connected: bool,
    pub searching: bool,
    pub link_title: String,
    pub link_detail: String,
    /// What to do about the link, when something is to be done.
    pub link_hint: Option<String>,
    pub link_error: Option<String>,
    pub phone_line: String,
    pub quest_line: String,
    pub port_line: String,
    /// The Quest's address as typed, when it is not found on the Wi-Fi.
    pub quest_typed: Option<String>,

    pub has_avatar: bool,
    pub avatar_line: String,
    pub n4n0_line: String,
    pub n4n0_here: bool,
    pub carry: bool,

    pub states: Vec<StateRow>,
    pub states_line: String,
    pub saving: bool,
    pub note: Option<Note>,

    pub account: Account,
    pub account_line: String,
    pub account_error: Option<String>,

    /// Android restricts the app's battery use when false (none: cannot tell, or not Android).
    pub battery_unrestricted: Option<bool>,

    pub toast: Option<Toast>,
}

fn tone(phase: Phase) -> Tone {
    match phase {
        Phase::Connected => Tone::Good,
        Phase::Searching | Phase::Found | Phase::Starting => Tone::Waiting,
        Phase::NoWifi | Phase::Failed => Tone::Bad,
    }
}

fn some_text(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// The view of `s`, at `now`.
pub fn view(s: &Snapshot, now: OffsetDateTime) -> ViewState {
    let link = &s.link;
    let quest_line = match (link.quest, link.quest_name.as_deref()) {
        (Some(ip), _) => ip.to_string(),
        (None, Some(name)) => name.to_string(),
        (None, None) => "Not found yet".into(),
    };
    let states = &s.n4n0.states;
    ViewState {
        tone: tone(link.phase),
        phase_word: link.phase.word().into(),
        connected: link.phase == Phase::Connected,
        searching: matches!(link.phase, Phase::Searching | Phase::Starting | Phase::Found),
        link_title: format::link_title(link),
        link_detail: format::link_detail(link),
        link_hint: some_text(format::link_hint(link)),
        link_error: if link.phase == Phase::Failed { link.error.clone() } else { None },
        phone_line: format::phone_line(link),
        quest_line,
        port_line: link.osc_port.map(|p| p.to_string()).unwrap_or_else(|| "—".into()),
        quest_typed: s.quest_typed.map(|ip| ip.to_string()),
        has_avatar: s.n4n0.avatar_id.is_some() || states.avatar_id.is_some(),
        avatar_line: format::avatar_line(s),
        n4n0_line: format::n4n0_line(s),
        n4n0_here: s.n4n0.prop_sync.is_some(),
        carry: s.carry,
        states: states
            .states
            .iter()
            .map(|st| StateRow {
                id: st.id.clone(),
                name: st.name.clone(),
                line: format::state_line(st, now),
                is_default: st.default,
                pose: st.pose,
                size: st.size,
            })
            .collect(),
        states_line: format::states_line(states),
        saving: states.saving,
        note: states.note.as_ref().map(|n| Note { text: n.text.clone(), error: n.error }),
        account: match s.account {
            AccountState::Checking => Account::Checking,
            AccountState::SignedOut => Account::SignedOut,
            AccountState::SigningIn => Account::SigningIn,
            AccountState::SignedIn { .. } => Account::SignedIn,
        },
        account_line: format::account_line(s),
        account_error: s.account_error.clone(),
        battery_unrestricted: s.battery_unrestricted,
        toast: s.notice.as_ref().map(|n| Toast { id: n.id, text: n.text.clone(), error: n.error }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_n4n0::status::{StateView, StatesNote};
    use orbiters_n4n0_mobile::app::{Link, Notice};
    use time::macros::datetime;

    const NOW: OffsetDateTime = datetime!(2026-10-25 12:00:00 UTC);

    #[test]
    fn searching_says_what_to_do() {
        let s = Snapshot { link: Link { phase: Phase::Searching, ..Default::default() }, account: AccountState::SignedOut, ..Default::default() };
        let v = view(&s, NOW);
        assert_eq!(v.tone, Tone::Waiting);
        assert!(v.searching && !v.connected);
        assert_eq!(v.link_title, "Looking for VRChat");
        assert!(v.link_hint.unwrap().contains("Options › OSC › Enabled"));
        assert_eq!(v.quest_line, "Not found yet");
        assert_eq!(v.port_line, "—");
        assert_eq!(v.account, Account::SignedOut);
    }

    #[test]
    fn connected_with_states() {
        let mut s = Snapshot {
            link: Link { phase: Phase::Connected, quest: Some("192.168.1.42".parse().unwrap()), osc_port: Some(41237), ..Default::default() },
            ..Default::default()
        };
        s.n4n0.avatar_id = Some("avtr_1a2b3c4d-5e6f-7a8b-9c0d-112233449f0e".into());
        s.n4n0.prop_sync = Some(8);
        s.n4n0.states.avatar_id = s.n4n0.avatar_id.clone();
        s.n4n0.states.states.push(StateView {
            id: "s1".into(),
            name: "Hoodie on".into(),
            saved_utc: "2026-10-25T11:55:00Z".into(),
            default: true,
            pose: true,
            parameters: 48,
            ..Default::default()
        });
        s.n4n0.states.note = Some(StatesNote { id: 3, text: "Applied.".into(), error: false });
        s.notice = Some(Notice { id: 7, text: "Done.".into(), error: true });
        s.account = AccountState::SignedIn { name: "Orbit".into() };
        let v = view(&s, NOW);
        assert_eq!(v.tone, Tone::Good);
        assert!(v.connected && !v.searching && v.has_avatar && v.n4n0_here);
        assert_eq!(v.link_hint, None);
        assert_eq!(v.quest_line, "192.168.1.42");
        assert_eq!(v.port_line, "41237");
        assert_eq!(v.avatar_line, "avtr_1a2b3c4d…9f0e");
        assert_eq!(
            v.states[0],
            StateRow { id: "s1".into(), name: "Hoodie on".into(), line: "Saved 5 min ago · 48 parameters".into(), is_default: true, pose: true, size: false }
        );
        assert_eq!(v.states_line, "1 saved · Hoodie on by default");
        assert_eq!(v.note, Some(Note { text: "Applied.".into(), error: false }));
        assert_eq!(v.toast, Some(Toast { id: 7, text: "Done.".into(), error: true }));
        assert_eq!(v.account_line, "Signed in as Orbit");
    }

    #[test]
    fn a_failure_says_why() {
        let s = Snapshot { link: Link { phase: Phase::Failed, error: Some("no socket".into()), ..Default::default() }, ..Default::default() };
        let v = view(&s, NOW);
        assert_eq!(v.tone, Tone::Bad);
        assert_eq!(v.link_error.as_deref(), Some("no socket"));
    }
}
