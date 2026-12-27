//! The playground as it is kept with the account ([`crate::automations_view::Status::board`]): where each flow lies, what is drawn and
//! not in a flow yet, the view and whether the palette is folded. A stack this version cannot read is written back as it was.

use super::doc::Drawn;
use super::{Play, View};
use crate::automations_view::{Came, Own};
use egui::vec2;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Default, Serialize, Deserialize)]
struct Board {
    /// The view the person left. (One from before batch 1246 is under `view`, chosen or not, and was often too small to read: it is not
    /// taken over.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seen: Option<[f32; 3]>,
    #[serde(default)]
    folded: bool,
    /// The list was used last.
    #[serde(default)]
    list: bool,
    /// The share of a friend's that "Not now" was pressed on.
    #[serde(default)]
    passed: u64,
    #[serde(default)]
    stacks: Vec<Value>,
}

/// One stack. `of`: the flow it is; `drawn`: what is drawn, where that is not the flow as it is kept.
#[derive(Serialize, Deserialize)]
struct Lies {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    of: Option<Own>,
    at: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drawn: Option<Drawn>,
    /// Where it came from, while it is in no flow yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    came: Option<Came>,
    /// The block of the person's own that lies open here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mine: Option<String>,
}

impl Play {
    /// Lays down what `board` holds; the flows themselves come from the account's.
    pub(super) fn read(&mut self, board: &str) {
        let Ok(all) = serde_json::from_str::<Board>(board) else { return };
        let fine = |v: &[f32]| v.iter().all(|x| x.is_finite() && x.abs() < 1e6);
        self.view = all.seen.filter(|v| fine(v)).map(|[x, y, zoom]| View { at: vec2(x, y), zoom: zoom.clamp(super::ZOOMS[0], super::ZOOMS[1]) });
        self.viewed = self.view.is_some();
        (self.folded, self.list, self.passed) = (all.folded, all.list, all.passed);
        for stack in all.stacks {
            match serde_json::from_value::<Lies>(stack.clone()) {
                Ok(lies) if fine(&lies.at) => {
                    if let Some(own) = lies.of {
                        self.places.insert(own, lies.at);
                    }
                    if let Some(drawn) = lies.drawn {
                        let key = self.doc.add(lies.of, lies.at, drawn);
                        if let Some(s) = self.doc.stack_mut(key) {
                            s.mine = lies.mine;
                        }
                        if let Some(own) = lies.of {
                            self.owns.insert(key, own);
                        } else if let Some(came) = lies.came {
                            self.came.insert(key, came);
                        }
                    }
                }
                _ => self.strange.push(stack),
            }
        }
        self.board = self.written();
    }

    pub(super) fn written(&self) -> String {
        let mut stacks: Vec<Value> = self.strange.clone();
        let here = self.doc.stacks.iter().map(|s| Lies { of: s.of, at: s.at, drawn: (!self.drawn_as_kept(s)).then(|| s.drawn()), came: self.came.get(&s.key).filter(|_| s.of.is_none()).cloned(), mine: s.mine.clone() });
        stacks.extend(here.filter_map(|l| serde_json::to_value(l).ok()));
        let board = Board { seen: self.view.filter(|_| self.viewed).map(|v| [v.at.x, v.at.y, v.zoom]), folded: self.folded, list: self.list, passed: self.passed, stacks };
        serde_json::to_string(&board).unwrap_or_default()
    }
}
