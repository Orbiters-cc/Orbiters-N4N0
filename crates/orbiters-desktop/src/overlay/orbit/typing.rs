//! Whose text is typed in on the menus' pages, and a key going into it: the computer's keyboard's and the headset's own ([`super::keyboard`])
//! go the same way, so a page is typed in the same whichever is used. N4N0's own pages (YouTube's search, a name, a friend), the 3D worlds,
//! Public Avatars, Social's search and its message, and Report a problem.

use super::keyboard::Enter;
use super::panels::{self, Sheet};
use super::Panels;
use crate::overlay::worlds::panel::Page as WorldPage;
use crate::state::Snapshot;
use orbiters_n4n0::Clipboard as _;
use orbiters_n4n0_core::menu::{KeyAction, KeyInput, Page};

/// The field typed in now, as the headset's keyboard needs to know it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// Which it is: another, and the keyboard starts from its letters again.
    pub which: Which,
    /// What its wide key does.
    pub enter: Enter,
    /// A sentence starts where the caret is, in a field that is written in sentences.
    pub starts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    Menu(Page),
    World(WorldPage),
    PublicAvatars,
    SocialSearch,
    SocialMessage,
    Problem,
    /// A field of Home's, on our own Quick Menu's first page.
    Launcher,
}

pub(super) fn paste() -> Option<String> {
    crate::device::WindowsClipboard.paste()
}

fn copy(s: &str) {
    let _ = crate::device::WindowsClipboard.copy(s);
}

impl Panels {
    /// Single source of truth for whether any text input in the overlay currently has focus (desktop or VR).
    /// Controls physical keyboard capture, desktop shortcut suppression, key routing and the headset's own keyboard.
    pub fn field_focused(&self) -> bool {
        self.typed_in().is_some()
    }

    /// Any text field of the overlay currently has focus and takes what is typed.
    pub fn typing(&self) -> bool {
        self.field_focused()
    }

    /// Whether the menus stand still in the room, or are on the hand that holds them (`super::vr` lays them and says so): what is typed goes on in the other
    /// keyboard, with its words, its caret and its layout, which are the field's. A key held as they change is over with: the trigger still down
    /// presses none of the other's.
    pub fn set_stands(&mut self, stands: bool) {
        if self.stands == stands {
            return;
        }
        self.stands = stands;
        self.facts.keys_apart = stands && !self.facts.desktop;
        self.backspace_held = None;
        self.stage.host.dirty = true;
        self.dirty_takeover();
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.set_keys_apart(self.facts.keys_apart);
        }
    }

    fn typed_in(&self) -> Option<Which> {
        self.open?;
        match self.facts.sheet? {
            Sheet::Menu => ((self.menu_typing || !self.facts.no_page_keys()) && self.stage.host.menu.shows_keyboard()).then_some(Which::Menu(self.stage.host.menu.page)),
            Sheet::Worlds => self.stage.worlds.as_ref().filter(|w| w.typing()).map(|w| Which::World(w.page())),
            Sheet::Social => self.social.typing.then_some(if self.social.finding { Which::SocialSearch } else { Which::SocialMessage }),
            Sheet::PublicAvatars => self.avatars_typing.then_some(Which::PublicAvatars),
            Sheet::Problem => self.problem.typing.then_some(Which::Problem),
            Sheet::Launcher | Sheet::Arrange => self.launcher.as_ref().is_some_and(|page| page.typing()).then_some(Which::Launcher),
            _ => None,
        }
    }

    /// The field the headset's keyboard comes up for: none on a screen, which has the computer's, and none while the menus are on the hand that holds
    /// them, where the page has its keys (Home has none of its own: it comes up for it wherever the menus are).
    pub fn keyboard_for(&self) -> Option<Field> {
        let which = self.typed_in().filter(|which| (self.facts.keys_apart || *which == Which::Launcher && !self.facts.desktop) && self.takeover.is_some())?;
        let enter = match which {
            Which::Menu(Page::Search) | Which::World(WorldPage::Typing) | Which::PublicAvatars => Enter::Search,
            Which::SocialMessage => Enter::Send,
            _ => Enter::Done,
        };
        let starts = match which {
            Which::SocialMessage => panels::social_sheet::starts_a_sentence(&self.social.draft, self.social.draft_cursor),
            Which::Problem => panels::social_sheet::starts_a_sentence(&self.problem.words, self.problem.cursor),
            _ => false,
        };
        Some(Field { which, enter, starts })
    }

    /// Whether Backspace has something to take in the field.
    pub fn can_erase(&mut self) -> bool {
        match self.typed_in() {
            Some(Which::Menu(_)) => self.stage.host.menu.can_erase(),
            Some(Which::World(_)) => self.stage.worlds.as_mut().is_some_and(|w| w.can_erase()),
            Some(Which::PublicAvatars) => self.avatars_cursor.can_erase(self.avatars.query()),
            Some(Which::SocialSearch) => self.social.search_cursor.can_erase(&self.social.search),
            Some(Which::SocialMessage) => self.social.draft_cursor.can_erase(&self.social.draft),
            Some(Which::Problem) => self.problem.cursor.can_erase(&self.problem.words),
            Some(Which::Launcher) => true,
            None => false,
        }
    }

    /// `key` of the headset's keyboard, in the field. Its page is painted again, and what the key ends (a search sent, a message) ends.
    pub fn type_key(&mut self, key: &KeyInput, snap: &Snapshot) {
        match self.typed_in() {
            Some(Which::Menu(_)) => {
                let host = &mut self.stage.host;
                let effects = host.menu.key(key.clone(), paste);
                host.dirty = true;
                if host.effects(effects, snap, &self.backend) {
                    self.close_sheet();
                }
            }
            Some(Which::World(_)) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.type_keys(std::slice::from_ref(key));
                }
                self.dirty_takeover();
            }
            Some(Which::PublicAvatars) => self.avatars_key(key),
            // Done: what it found stays, to press the one meant (the computer's Enter opens the first).
            Some(Which::SocialSearch) if *key == KeyInput::Enter => self.stop_typing(),
            Some(Which::SocialSearch | Which::SocialMessage) => self.social_key(key, snap),
            Some(Which::Problem) => self.problem_key(key),
            Some(Which::Launcher) => {
                if let Some(page) = self.launcher.as_mut() {
                    page.key(key);
                }
            }
            None => {}
        }
        self.report_menu();
    }

    /// The headset's keyboard put away: what was typed stays, and pressing the field brings it back.
    pub fn stop_typing(&mut self) {
        match self.typed_in() {
            Some(Which::Menu(_)) => self.menu_typing = false,
            Some(Which::World(_)) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.stop_typing();
                }
            }
            Some(Which::PublicAvatars) => {
                self.avatars_typing = false;
                self.avatars.search_now();
            }
            Some(Which::SocialSearch | Which::SocialMessage) => {
                self.social.typing = false;
                self.social.finding = false;
            }
            Some(Which::Problem) => self.problem.typing = false,
            Some(Which::Launcher) => {
                if let Some(page) = self.launcher.as_mut() {
                    page.stop_typing();
                }
            }
            None => return,
        }
        self.report_menu();
        self.dirty_takeover();
    }

    /// `key` in Public Avatars' search.
    pub(super) fn avatars_key(&mut self, key: &KeyInput) {
        let mut query = self.avatars.query().to_string();
        match self.avatars_cursor.apply(&mut query, orbiters_core::avatar_search::QUERY_MAX, true, key, paste, copy) {
            KeyAction::Ignored => return,
            KeyAction::Edited => {
                self.avatars.set_query(&query);
                self.avatars_to_top();
            }
            KeyAction::Submit => {
                self.avatars.search_now();
                // In a headset the keyboard goes, to show what it found; the computer's stays on.
                self.avatars_typing &= self.facts.desktop;
                self.avatars_to_top();
            }
            KeyAction::Leave => self.avatars_typing = false,
        }
        self.dirty_takeover();
    }

    /// `key` in Social's search, or in its message.
    pub(super) fn social_key(&mut self, key: &KeyInput, snap: &Snapshot) {
        let finding = self.social.finding;
        let most = if finding { panels::social_sheet::MESSAGE_MOST } else { panels::social_sheet::most_typed(&self.action_facts().social) };
        let (into, cursor) = if finding { (&mut self.social.search, &mut self.social.search_cursor) } else { (&mut self.social.draft, &mut self.social.draft_cursor) };
        match cursor.apply(into, most, false, key, paste, copy) {
            KeyAction::Ignored => {}
            KeyAction::Edited => {
                if finding {
                    self.social_list_to_top();
                }
                self.dirty_takeover();
            }
            // Enter in the search: the first friend it finds, opened (the keys let go).
            KeyAction::Submit if finding => match Some(&self.social.search).filter(|s| !s.trim().is_empty()).and_then(|s| panels::social_sheet::first_found(snap, s)) {
                Some(key) => self.social_pick(key, snap),
                None => {
                    self.social.typing = false;
                    self.report_menu();
                }
            },
            KeyAction::Submit => self.social_send_draft(snap),
            KeyAction::Leave => self.stop_typing(),
        }
    }

    /// `key` in the report's words. Enter ends them; it sends nothing (Send is pressed).
    pub(super) fn problem_key(&mut self, key: &KeyInput) {
        let d = &mut self.problem;
        match d.cursor.apply(&mut d.words, crate::problem_report::WORDS_MOST, true, key, paste, copy) {
            KeyAction::Edited => self.dirty_takeover(),
            KeyAction::Ignored => {}
            KeyAction::Submit | KeyAction::Leave => self.stop_typing(),
        }
    }
}
