//! The panels' side of "Report a problem" ([`super::panels::problem_sheet`]): what is being written, the keys and the voice that write it, and Send.
use super::panels::{self, Action, Sheet};
use super::Panels;
use crate::problem_report::{Board, What, WORDS_MOST};
use crate::state::Snapshot;
use orbiters_n4n0_core::menu::{FieldCursor, KeyAction, KeyInput};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The report being written.
pub(super) struct Draft {
    pub what: Option<What>,
    pub words: String,
    pub cursor: FieldCursor,
    pub typing: bool,
    pub dictating: Option<Instant>,
    pub with_picture: bool,
    keys_seen: Option<u32>,
    dictation_seen: Option<u32>,
    pub board: Arc<Board>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            what: None,
            words: String::new(),
            cursor: FieldCursor::default(),
            typing: false,
            dictating: None,
            with_picture: true,
            keys_seen: None,
            dictation_seen: None,
            board: crate::problem_report::board(),
        }
    }
}

impl Draft {
    /// The page goes: nothing listens or types for it any more. What was written stays for the way back.
    pub(super) fn leave(&mut self) {
        (self.typing, self.dictating) = (false, None);
    }
}

impl Panels {
    pub(super) fn problem_facts(&self, snap: &Snapshot) -> panels::problem_sheet::ProblemFacts {
        let d = &self.problem;
        panels::problem_sheet::ProblemFacts {
            what: d.what,
            words: d.words.clone(),
            cursor: d.cursor,
            typing: d.typing,
            keys: d.typing && !self.facts.desktop,
            keyboard: self.stage.host.menu.layout,
            dictating: d.dictating.is_some(),
            can_dictate: snap.settings.n4n0.enabled && self.assistant_now(snap),
            with_picture: d.with_picture,
            shot: d.board.shot().map(|s| (s.id, s.image.size)),
            picture: None,
            sending: d.board.sending(),
            signed_in: snap.account.state.username().is_some(),
        }
    }

    /// A press on the page, or the bug that opens it.
    pub(super) fn problem_act(&mut self, action: Action, snap: &Snapshot, out: &mut super::Pressed) {
        match action {
            Action::Problem if self.facts.sheet == Some(Sheet::Problem) => return self.go_back(snap, out),
            Action::Problem => {
                // What shows now is taken before the page covers it ([`crate::problem_report`]).
                self.problem = Draft::default();
                self.problem.board.begin();
                self.open_sheet(Sheet::Problem, panels::problem_sheet::TITLE, snap);
            }
            Action::ProblemWhat(what) => self.problem.what = Some(what),
            Action::ProblemField => {
                self.problem.typing = true;
                self.problem.cursor.to_end();
                self.problem.keys_seen = snap.n4n0.keys.last().map(|(n, _)| *n).or(Some(0));
                self.report_menu();
            }
            Action::ProblemType(c) => {
                let typed = panels::social_sheet::typed(&self.problem.words, c);
                self.problem_key(&KeyInput::Text(typed));
            }
            Action::ProblemKeysAway => {
                self.problem.typing = false;
                self.report_menu();
            }
            Action::ProblemMic => {
                let stop = self.problem.dictating.take().is_some();
                if !stop {
                    self.problem.dictating = Some(Instant::now());
                    self.problem.dictation_seen = snap.n4n0.dictation.as_ref().map(|(n, _)| *n).or(Some(0));
                }
                self.report_menu();
                if !stop {
                    self.backend.n4n0(crate::ipc::N4n0Command::Dictate);
                }
            }
            Action::ProblemPicture => self.problem.with_picture = !self.problem.with_picture,
            Action::ProblemSend => {
                let Some(what) = self.problem.what else { return };
                self.problem.leave();
                self.report_menu();
                let surface = if self.facts.desktop { "desktop" } else { "vr" };
                self.problem.board.send(what, &self.problem.words, surface, self.problem.with_picture);
            }
            Action::ProblemAgain => {
                self.problem = Draft { with_picture: self.problem.with_picture, ..Draft::default() };
                self.problem.board.begin();
                // The page itself is what shows now: there is no moment to take a picture of.
                let _ = self.problem.board.wanted();
            }
            _ => return,
        }
        self.dirty_takeover();
    }

    fn problem_key(&mut self, key: &KeyInput) {
        let d = &mut self.problem;
        let _ = d.cursor.apply(&mut d.words, WORDS_MOST, true, key, || None, |_| {});
    }

    /// The page's Backspace held, or pressed.
    pub(super) fn problem_erase(&mut self, key: &KeyInput) {
        self.problem_key(key);
    }

    /// Once a turn: the computer's keys and N4N0's dictation for the page's field.
    pub(super) fn problem_turn(&mut self, snap: &Snapshot) {
        use orbiters_n4n0::Clipboard as _;
        if self.facts.sheet != Some(Sheet::Problem) {
            return;
        }
        if self.problem.typing {
            let newest = snap.n4n0.keys.last().map_or(0, |(n, _)| *n);
            let seen = self.problem.keys_seen.replace(newest).unwrap_or(newest);
            let mut done = false;
            for (n, key) in snap.n4n0.keys.iter().filter(|(n, _)| n.wrapping_sub(seen) as i32 > 0) {
                let _ = n;
                let d = &mut self.problem;
                let action = d.cursor.apply(&mut d.words, WORDS_MOST, true, key, || crate::device::WindowsClipboard.paste(), |s| {
                    let _ = crate::device::WindowsClipboard.copy(s);
                });
                match action {
                    KeyAction::Edited => self.dirty_takeover(),
                    KeyAction::Ignored => {}
                    // Enter ends the words; it sends nothing (Send is pressed).
                    KeyAction::Submit | KeyAction::Leave => done = true,
                }
            }
            if done {
                self.problem.typing = false;
                self.report_menu();
                self.dirty_takeover();
            }
        }
        let Some(since) = self.problem.dictating else { return };
        match &snap.n4n0.dictation {
            Some((n, text)) if self.problem.dictation_seen.is_some_and(|seen| seen != *n) => {
                self.problem.dictation_seen = Some(*n);
                let joined = if self.problem.words.trim().is_empty() { text.trim().to_string() } else { format!("{} {}", self.problem.words.trim_end(), text.trim()) };
                self.problem.words = joined.chars().take(WORDS_MOST).collect();
                self.problem.cursor.to_end();
            }
            _ if since.elapsed() > Duration::from_secs(20) => {}
            _ => return,
        }
        self.problem.dictating = None;
        self.report_menu();
        self.dirty_takeover();
    }
}
