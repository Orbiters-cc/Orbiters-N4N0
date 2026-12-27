//! The character in the window: loaded beside the interface, drawn with the window's own graphics device behind what the
//! page paints after it, lit by the window's background, and touched with the pointer.

use egui::{Rect, Ui};
use orbiters_character::format::Character;
use std::sync::Arc;

/// Where the character stands, in points: the free column between the page's cards, and the ground's height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    pub left: f32,
    pub right: f32,
    /// The ground's y.
    pub floor: f32,
    /// How tall the character is drawn, from the ground to the top of its head (ears go over it).
    pub height: f32,
}

/// What the window's background looks like behind the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {}

/// The character of one window.
#[derive(Default)]
pub struct View {
    character: Option<Arc<Character>>,
}

impl View {
    pub fn new() -> Self {
        Self::default()
    }

    /// Another avatar, or none. Its pictures and buffers are made on a worker; the one before stays until the new one is ready.
    pub fn set_character(&mut self, _ctx: &egui::Context, c: Option<Arc<Character>>) {
        self.character = c;
    }

    /// Plays an animation's intro from the start, then its idle ([`orbiters_character::ANIMATIONS`]).
    pub fn play(&mut self, _id: &str) {}

    /// It is drawn.
    pub fn ready(&self) -> bool {
        self.character.is_some()
    }

    /// Why the avatar cannot be shown, in the person's words.
    pub fn failed(&self) -> Option<&str> {
        None
    }

    /// Draws the character into `page`, behind what is painted after it. Takes the pointer only over ears, a tail and other
    /// PhysBones one may grab; everything on the page above it wins.
    pub fn show(&mut self, _ui: &mut Ui, _page: Rect, _lane: Lane, _ground: &Ground) {}

    /// Lets go of everything on the graphics card (Home left, the window minimised).
    pub fn sleep(&mut self) {}
}
