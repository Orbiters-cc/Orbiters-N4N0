//! The closing effects' page in the menus: its pictures, made while it shows and gone with it.

use super::panels::{self, Action, Pick, Sheet};
use super::Panels;
use crate::closing_look::preview::{Colours, Previews};
use crate::state::Snapshot;
use egui::{ColorImage, TextureHandle, TextureId, TextureOptions};
use orbiters_core::settings::ClosingEffect;
use std::sync::Arc;
use std::time::Instant;

/// Pixels a unit of the page's pictures (it is 1024 units wide, and shown sharper than that).
const SHARP: f32 = 1.5;

#[derive(Default)]
pub(super) struct ClosingPage {
    previews: Previews,
    /// Each picture as the page's texture, and which one is in it.
    textures: [Option<(Arc<ColorImage>, TextureHandle)>; ClosingEffect::ALL.len()],
}

impl ClosingPage {
    pub(super) fn moving(&self) -> bool {
        self.previews.moving()
    }

    /// The pictures as the page shows them now: a texture is written again only when its picture is another.
    pub(super) fn pictures(&mut self, load: impl Fn(ColorImage) -> TextureHandle) -> [Option<TextureId>; ClosingEffect::ALL.len()] {
        std::array::from_fn(|i| {
            let image = self.previews.picture(ClosingEffect::ALL[i])?;
            match &mut self.textures[i] {
                Some((was, texture)) => {
                    if !Arc::ptr_eq(was, image) {
                        texture.set(ColorImage::clone(image), TextureOptions::LINEAR);
                        *was = image.clone();
                    }
                }
                empty => *empty = Some((image.clone(), load(ColorImage::clone(image)))),
            }
            self.textures[i].as_ref().map(|(_, texture)| texture.id())
        })
    }
}

impl Panels {
    /// A turn of the page's pictures while it is open, and none of them once it is not.
    pub(super) fn turn_closing_page(&mut self, snap: &Snapshot) {
        if self.open.is_none() || self.facts.sheet != Some(Sheet::Closing) {
            self.closing_page = None;
            return;
        }
        let pointed = self.takeover.as_ref().and_then(|panel| match panel.items.get(panel.hover?)?.action {
            Action::Set(Pick::Closing(effect)) => Some(effect),
            _ => None,
        });
        // While a colour is held on the bar, that one.
        let orbit = &self.facts.orbit;
        let colours = Colours { fire: orbit.closing_color, accent: crate::closing_look::menus_color(orbit) };
        let page = self.closing_page.get_or_insert_with(Default::default);
        if page.previews.turn(Instant::now(), pointed, orbit.closing, colours, SHARP * panels::closing_sheet::PICTURE_SCALE, snap.settings.reduce_motion) {
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
    }
}
