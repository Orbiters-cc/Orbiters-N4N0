//! Backspace on the pages' keyboards, pressed and held ([`orbiters_n4n0_core::menu::erase`] keeps the iPhone's times and words): N4N0's own
//! pages (YouTube's search, a name, a friend), the 3D worlds, Public Avatars and Social. The press takes its letter as any key does;
//! what holding it takes afterwards comes from here, once a turn.
use super::panels::{self, Action, Sheet};
use super::Panels;
use orbiters_n4n0_core::menu::{erase::{Erase, HeldBackspace, WORDS_AT_ONCE}, layout, KeyInput, Target};
use std::time::Instant;

impl Panels {
    /// Whether the pointer is on the Backspace of the page's keyboard (the 3D worlds' panel follows its own).
    fn on_backspace(&self) -> bool {
        let Some(page) = self.takeover.as_ref() else { return false };
        let Some(hover) = page.hover else { return false };
        match self.facts.sheet {
            Some(Sheet::Menu) => {
                let menu = self.stage.presented_scene.as_ref().and_then(|s| s.menu()).unwrap_or(&self.stage.host.menu);
                !panels::states_sheet::on_states(menu) && layout::shown(menu).elements.get(hover).is_some_and(|e| e.target == Target::Backspace)
            }
            Some(Sheet::Worlds) => false,
            _ => page.items.get(hover).is_some_and(|i| matches!(i.action, Action::PublicAvatarBackspace | Action::SocialBackspace | Action::ProblemBackspace)),
        }
    }

    /// A press just taken: on Backspace, it is held from now.
    pub(super) fn backspace_pressed(&mut self) {
        self.backspace_held = self.on_backspace().then(|| HeldBackspace::pressed(self.turn_at.unwrap_or_else(Instant::now)));
    }

    /// Whether Backspace has something to take in the page's field.
    fn can_erase(&self) -> bool {
        match self.facts.sheet {
            Some(Sheet::Menu) => self.stage.host.menu.can_erase(),
            Some(Sheet::Social) if self.social.finding => self.social.search_cursor.can_erase(&self.social.search),
            Some(Sheet::Social) => self.social.draft_cursor.can_erase(&self.social.draft),
            Some(Sheet::Problem) => self.problem.typing && self.problem.cursor.can_erase(&self.problem.words),
            _ => self.avatars_typing && self.avatars_cursor.can_erase(self.avatars.query()),
        }
    }

    /// `key` (Backspace, or a held one's word) in Social's field, or in Public Avatars'.
    pub(super) fn erase_typed(&mut self, key: &KeyInput) {
        if self.facts.sheet == Some(Sheet::Problem) {
            self.problem_erase(key);
        } else if self.facts.sheet == Some(Sheet::Social) {
            if self.social.finding {
                let _ = self.social.search_cursor.apply(&mut self.social.search, panels::social_sheet::MESSAGE_MOST, true, key, || None, |_| {});
                self.social_list_to_top();
            } else {
                let most = panels::social_sheet::most_typed(&self.action_facts().social);
                let _ = self.social.draft_cursor.apply(&mut self.social.draft, most, true, key, || None, |_| {});
            }
        } else {
            let mut query = self.avatars.query().to_string();
            let _ = self.avatars_cursor.apply(&mut query, orbiters_core::avatar_search::QUERY_MAX, true, key, || None, |_| {});
            self.avatars.set_query(&query);
        }
        self.dirty_takeover();
    }

    /// One turn of a Backspace held down, after the turn's presses and let-gos. Off the key, or with nothing left to take, it is over.
    /// Returns whether something went: it clicks as a press does.
    pub fn hold_backspace(&mut self, snap: &crate::state::Snapshot) -> bool {
        if self.facts.sheet == Some(Sheet::Worlds) {
            self.backspace_held = None;
            return self.stage.worlds.as_mut().is_some_and(|w| w.hold_backspace());
        }
        let Some(held) = self.backspace_held.as_mut() else { return false };
        let due = held.due(self.turn_at.unwrap_or_else(Instant::now));
        if !self.on_backspace() || !self.can_erase() {
            self.backspace_held = None;
            return false;
        }
        let (key, times) = match due {
            None => return false,
            Some(Erase::Letter) => (KeyInput::Backspace, 1),
            Some(Erase::Words) => (KeyInput::BackspaceWord, WORDS_AT_ONCE),
        };
        for _ in 0..times {
            if self.facts.sheet == Some(Sheet::Menu) {
                let host = &mut self.stage.host;
                let effects = host.menu.key(key.clone(), || None);
                let _ = host.effects(effects, snap, &self.backend);
                host.dirty = true;
            } else {
                self.erase_typed(&key);
            }
        }
        true
    }
}
