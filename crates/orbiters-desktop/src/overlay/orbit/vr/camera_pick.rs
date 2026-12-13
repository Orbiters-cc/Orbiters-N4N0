use super::super::{
    Panel,
    panels::{Action, Look, camera_cluster as cc},
};
use super::*;

/// A disc seen along the controller ray projects to an ellipse. Allow the same
/// millimetres of hand jitter on its narrow axis as on its wide axis. The wide
/// axis keeps the former round reach; an acquired rim releases a little later.
pub(super) fn camera_aim(
    quads: &[(Quad, Placed)],
    panels: &[&Panel],
    origin: V3,
    direction: V3,
    held: Option<(Zone, Action)>,
) -> Option<((usize, [f32; 2], space::Hit), (Zone, Action))> {
    if let Some(hit) = cluster_pick(quads, panels, origin, direction, held) {
        return Some(hit);
    }
    let mut best = None;
    for (i, ((q, placed), p)) in quads.iter().zip(panels).enumerate() {
        if q.width <= 0. || !(placed.zone.in_camera_cluster() || placed.zone == Zone::CameraAct) {
            continue;
        }
        let normal = space::axis(&q.transform, 2);
        let cosine = space::dot(normal, direction).abs().min(1.);
        let wide = space::unit(space::cross(normal, direction));
        let unit = q.width / p.logical.x.max(1.);
        for item in &p.items {
            let (c, radius) = match cc::target(item) {
                Some(t) => t,
                None if placed.zone == Zone::CameraAct && item.action != Action::Idle => (item.rect.center(), item.rect.width().min(item.rect.height()) / 2.),
                _ => continue,
            };
            let uv = [c.x / p.logical.x, c.y / p.logical.y];
            let centre = space::apply(&q.transform, [(uv[0] - 0.5) * q.width, (0.5 - uv[1]) * q.height, 0.]);
            let delta = space::sub(centre, origin);
            let along = space::dot(delta, direction);
            if along <= 0. {
                continue;
            }
            let radial = space::sub(delta, space::scale(direction, along));
            let r = radius * unit;
            let key = (placed.zone, item.action);
            let margin = if matches!(item.look, Look::CameraOrb(_)) { 0.28 * r } else { 6. * unit };
            let reach = margin * if held == Some(key) { 1.6 } else { 1. };
            let major = wide.map_or(space::length(radial), |axis| space::dot(radial, axis));
            let minor = wide.map_or(0., |axis| space::dot(radial, space::cross(direction, axis)));
            let score = (major / (r + reach)).powi(2) + (minor / (r * cosine + reach)).powi(2);
            if score <= 1. && best.as_ref().is_none_or(|(old, _)| (score, along) < *old) {
                let hit = space::Hit { uv, point: space::add(origin, space::scale(direction, along)), distance: along };
                best = Some(((score, along), ((i, uv, hit), key)));
            }
        }
    }
    best.map(|(_, hit)| hit)
}
