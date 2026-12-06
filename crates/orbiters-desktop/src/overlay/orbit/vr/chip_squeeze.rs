//! A squeeze beginning on a settled chip can finish while the tip slips off it.
//! A different painted target always wins. The physical click is still routed
//! separately through the acknowledged SteamVR override.

use super::*;

pub(super) type Chip = (Zone, super::super::Action);
const SETTLE: Duration = Duration::from_millis(28);
const FRAME_GAP: Duration = Duration::from_millis(30);
const SLIP: Duration = Duration::from_millis(85);

#[derive(Clone, Copy, Default)]
pub(super) struct Squeeze {
    hovered: Option<(Chip, Instant, Instant)>,
    captured: Option<Chip>,
    released: bool,
    squeezing_chip: bool,
}

impl Squeeze {
    /// Keep the already active input reservation briefly after leaving a steady
    /// chip. A neutral trigger still points at nothing. Only a measured squeeze
    /// can turn that reservation into a selected chip.
    pub fn waiting(&self, now: Instant) -> Option<Chip> {
        self.hovered.and_then(|(chip, since, last)| (self.released && last.duration_since(since) >= SETTLE && now.duration_since(last) <= SLIP).then_some(chip))
    }

    pub fn step(&mut self, now: Instant, hit: Option<Chip>, pull: Option<f32>) -> Option<Chip> {
        let Some(pull) = pull else {
            *self = Self::default();
            return None;
        };
        if let Some(chip) = hit {
            let since = match self.hovered {
                Some((was, since, last)) if was == chip && now.duration_since(last) <= FRAME_GAP => since,
                _ => now,
            };
            self.hovered = Some((chip, since, now));
            if self.captured != Some(chip) {
                self.captured = None;
            }
        }
        if pull <= 0.08 {
            self.released = true;
            self.captured = None;
            self.squeezing_chip = false;
        } else if pull >= 0.15 && self.released {
            self.captured = self.waiting(now);
            self.released = false;
            self.squeezing_chip = self.captured.is_some();
        } else if self.squeezing_chip && hit.is_some() && self.hovered.is_some_and(|(_, since, last)| last.duration_since(since) >= SETTLE) {
            self.captured = hit;
        }
        if self.hovered.is_none_or(|(_, _, last)| now.duration_since(last) > SLIP) {
            self.captured = None;
            self.squeezing_chip = false;
        }
        self.captured
    }
}

/// A continuation must still have a current ray, the same visible chip and a
/// nearby intersection on its painted face (at most three radii past its rim).
pub(super) fn continuation(chip: Chip, quads: &[(Quad, Placed)], panels: &[&super::super::Panel], tip: &Matrix34) -> Option<(usize, [f32; 2], space::Hit)> {
    let (i, (quad, _)) = quads.iter().enumerate().find(|(_, (q, p))| p.zone == chip.0 && q.width > 0.)?;
    let panel = panels[i];
    let item = panel.items.iter().find(|item| item.action == chip.1)?;
    let (centre, radius) = super::super::panels::camera_cluster::target(item)?;
    let (origin, direction) = space::ray(tip);
    let hit = quad.plane_hit(origin, direction)?;
    if panel.to_logical(hit.uv).distance(centre) > 4. * radius + f32::EPSILON * panel.logical.length() * 8. {
        return None;
    }
    Some((i, [centre.x / panel.logical.x, centre.y / panel.logical.y], hit))
}
