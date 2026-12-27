//! A flow's blocks to be looked at alone: in the window that shares one, in what arrives, on the store's cards. Drawn as the playground
//! draws them.

use super::doc::{Block, Doc, Drawn, Stack};
use super::layout::{self, Laid};
use super::surface::{line, paint_line, Look};
use super::{Cam, Piece, View};
use crate::pages::launcher;
use egui::{Painter, Pos2, Ui, Vec2};
use orbiters_n4n0_core::flows::document;
use orbiters_n4n0_core::flows::Flow;
use std::collections::HashMap;

pub struct Still {
    stack: Stack,
    pub(super) laid: Laid<Piece>,
    /// What is left to choose in it, as it is called.
    blanks: Vec<String>,
    /// Not all of it is there.
    pub cut: bool,
}

/// How many blocks are in `blocks`, with what they hold.
fn count(blocks: &[Block]) -> usize {
    blocks.iter().map(|b| 1 + b.lists.iter().map(|l| count(l)).sum::<usize>()).sum()
}

/// Leaves the first `n` of `blocks` as they are read, each with those of its own that are among them.
fn first(blocks: &mut Vec<Block>, n: &mut usize) {
    blocks.retain_mut(|b| {
        if *n == 0 {
            return false;
        }
        *n -= 1;
        b.lists.iter_mut().for_each(|l| first(l, n));
        true
    });
}

impl Still {
    /// All of `flow`, `wide` at 100 %.
    pub fn of(ui: &Ui, flow: &Flow, wide: f32) -> Still {
        let blanks = document::left_open(flow).iter().map(|b| b.says().to_string()).collect();
        let mut doc = Doc::default();
        let key = doc.add(None, [0.0, 0.0], Drawn::of(flow));
        doc.shown_whole();
        let at = doc.stacks.iter().position(|s| s.key == key).unwrap_or(0);
        let stack = doc.stacks.swap_remove(at);
        let laid = layout::lay_still(&stack, wide, &mut |of, w| line(ui, &of, w));
        Still { stack, laid, blanks, cut: false }
    }

    /// What starts `flow`, and as many whole blocks after it as fit in a height of `high`: never a part of one.
    pub fn within(ui: &Ui, flow: &Flow, wide: f32, high: f32) -> Still {
        let mut still = Still::of(ui, flow, wide);
        let whole = still.stack.blocks.clone();
        let mut left = count(&whole);
        while still.laid.size.y > high && left > 0 {
            left -= 1;
            still.stack.blocks.clone_from(&whole);
            first(&mut still.stack.blocks, &mut left.clone());
            still.laid = layout::lay_still(&still.stack, wide, &mut |of, w| line(ui, &of, w));
            still.cut = true;
        }
        still
    }

    /// How large it is at 100 %.
    pub fn size(&self) -> Vec2 {
        self.laid.size
    }

    /// Draws it, its corner at `at`.
    pub fn paint(&self, p: &Painter, launcher: &mut launcher::State, at: Pos2, zoom: f32) {
        let look = Look { cam: Cam { from: at, view: View { at: Vec2::ZERO, zoom } }, at, marks: HashMap::new(), flow: None, loose: false, ghost: false, blanks: &self.blanks };
        for l in &self.laid.lines {
            paint_line(p, launcher, &self.stack, l, l.rect, &look, 0.0, false, false);
        }
    }

    /// What is written on its blocks (automated runs).
    #[cfg(test)]
    pub fn says(&self) -> Vec<String> {
        self.laid.lines.iter().filter(|l| !l.pieces.is_empty()).map(|l| l.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ")).collect()
    }
}
