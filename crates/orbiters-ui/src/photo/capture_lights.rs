//! The lamps a person puts into a 3D capture in Edit in 3D, as its document holds them (so that undo and redo have them): the same fields and
//! the same file as `orbiters_reconstruct::lights`, which this crate does not know; the desktop's test holds the two together. They light
//! the place itself, not the picture of it, so nothing here draws them.

use serde::{Deserialize, Serialize};

/// The most lamps a capture has.
pub const MAX_LAMPS: usize = 8;
/// How much of the capture's own light stays once a first lamp is in it: at all of it, a lamp hardly shows.
pub const OWN_WITH_LAMPS: f32 = 0.7;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureLamp {
    pub id: u32,
    pub on: bool,
    /// Where it is in the world, metres.
    pub at: [f32; 3],
    pub color: [u8; 3],
    /// 0 to 1.
    pub strength: f32,
    /// How far it lights, metres.
    pub reach: f32,
    /// How soft its shadows' edges are, 0 to 1.
    pub softness: f32,
    pub shadows: bool,
    /// Its lens flare, 0 (none) to 1.
    pub flare: f32,
}

impl Default for CaptureLamp {
    fn default() -> Self {
        Self { id: 0, on: true, at: [0.0; 3], color: [255, 184, 120], strength: 0.5, reach: 8.0, softness: 0.4, shadows: true, flare: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureLights {
    /// How much of the light the capture was recorded in stays, 0 to 1.
    pub own: f32,
    pub lamps: Vec<CaptureLamp>,
}

impl Default for CaptureLights {
    fn default() -> Self {
        Self { own: 1.0, lamps: Vec::new() }
    }
}

impl CaptureLights {
    /// Nothing in them: the capture as it was recorded.
    pub fn is_none(&self) -> bool {
        self.lamps.is_empty() && self.own >= 1.0
    }

    pub fn lamp(&self, id: u32) -> Option<&CaptureLamp> {
        self.lamps.iter().find(|l| l.id == id)
    }

    pub fn lamp_mut(&mut self, id: u32) -> Option<&mut CaptureLamp> {
        self.lamps.iter_mut().find(|l| l.id == id)
    }

    /// Puts `lamp` in, after the lamp `after` or at the end; the first one turns the capture's own light down with it. Whether there was room.
    pub fn add(&mut self, lamp: CaptureLamp, after: Option<u32>) -> bool {
        if self.lamps.len() >= MAX_LAMPS {
            return false;
        }
        if self.lamps.is_empty() && self.own >= 1.0 {
            self.own = OWN_WITH_LAMPS;
        }
        let at = after.and_then(|id| self.lamps.iter().position(|l| l.id == id)).map_or(self.lamps.len(), |i| i + 1);
        self.lamps.insert(at, lamp);
        true
    }

    /// Takes the lamp `id` out; without lamps the capture is as it was recorded again. Returns the lamp beside it, to be chosen next.
    pub fn remove(&mut self, id: u32) -> Option<u32> {
        let i = self.lamps.iter().position(|l| l.id == id)?;
        self.lamps.remove(i);
        if self.lamps.is_empty() {
            self.own = 1.0;
        }
        self.lamps.get(i.saturating_sub(1)).map(|l| l.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::Edit;

    fn lamp(id: u32) -> CaptureLamp {
        CaptureLamp { id, ..Default::default() }
    }

    #[test]
    fn the_first_lamp_turns_the_captures_own_light_down_and_the_last_one_out_turns_it_up_again() {
        let mut l = CaptureLights::default();
        assert!(l.is_none());
        assert!(l.add(lamp(1), None));
        assert_eq!(l.own, OWN_WITH_LAMPS);
        l.own = 0.3;
        assert!(l.add(lamp(2), None) && l.add(lamp(3), Some(1)));
        assert_eq!(l.own, 0.3, "only the first one changes it");
        assert_eq!(l.lamps.iter().map(|l| l.id).collect::<Vec<_>>(), [1, 3, 2]);
        assert_eq!(l.remove(3), Some(1));
        assert_eq!(l.remove(9), None);
        assert_eq!(l.remove(1), Some(2));
        assert_eq!(l.remove(2), None);
        assert!(l.is_none());
        // Turned down by hand before the first lamp: left there.
        let mut dark = CaptureLights { own: 0.2, ..Default::default() };
        assert!(dark.add(lamp(1), None));
        assert_eq!(dark.own, 0.2);
        for id in 2..=MAX_LAMPS as u32 {
            assert!(dark.add(lamp(id), None));
        }
        assert!(!dark.add(lamp(20), None), "no room");
        assert_eq!(dark.lamps.len(), MAX_LAMPS);
    }

    /// An edit without lamps is saved as before they were there, one of before opens, and an edit's new layers and lamps never share an id.
    #[test]
    fn an_edit_carries_its_lamps_and_gives_no_id_twice() {
        assert!(!serde_json::to_string(&Edit::default()).unwrap().contains("lights"));
        assert_eq!(serde_json::from_str::<Edit>("{}").unwrap(), Edit::default());
        let mut edit = Edit::default();
        let mut lights = CaptureLights::default();
        lights.add(lamp(7), None);
        edit.set_lights(lights.clone());
        assert_eq!((edit.lights.clone(), edit.next_id), (lights, 8));
        let back: Edit = serde_json::from_str(&serde_json::to_string(&edit).unwrap()).unwrap();
        assert_eq!(back, edit);
        assert!(edit.is_identity(), "they change the place, not the picture's layers");
    }
}
