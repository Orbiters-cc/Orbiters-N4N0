//! Scan's flight before the live map (`world_map::SCANS_BY_THE_MAP` off): three rings around the starting point, kept clear of what the
//! coverage map (orbiters-capture's coverage) says is in the way: at eye height looking out, high looking in and down at the middle,
//! low looking out and a little up.

use super::{Flight, MAX_SPEED, MAX_TURN, RATE_HZ};
use orbiters_core::protocol::{coverage, CoverageMap};

/// Directions the free space is measured in, around the starting point.
const DIRECTIONS: usize = 32;
/// Farthest a ring reaches, and how close it comes to what is in the way (share of the free distance).
const REACH_M: f32 = 8.0;
const CLEARANCE: f32 = 0.7;

impl Flight {
    /// Once around `centre` at height `y`, `radius(direction)` out (direction in degrees, as yaw), each pose's gaze
    /// from `gaze(direction)` (pitch, yaw), starting where the ring is at `from_direction`.
    fn ring(&mut self, centre: [f32; 3], y: f32, from_direction: f32, radius: &dyn Fn(f32) -> f32, gaze: &dyn Fn(f32) -> (f32, f32)) {
        // Long enough for the slower of the turn and the path at its widest.
        let widest = (0..DIRECTIONS).map(|k| radius(from_direction + 360.0 * k as f32 / DIRECTIONS as f32)).fold(0.0f32, f32::max);
        let seconds = (std::f32::consts::TAU * widest / MAX_SPEED).max(360.0 / MAX_TURN);
        let n = ((seconds * RATE_HZ as f32).round() as usize).max(DIRECTIONS);
        let roll = self.last()[5];
        for i in 1..=n {
            let a = from_direction + 360.0 * i as f32 / n as f32;
            let r = radius(a);
            let w = a.to_radians();
            let (pitch, yaw) = gaze(a);
            self.poses.push([centre[0] + r * w.sin(), y, centre[2] + r * w.cos(), pitch, yaw, roll]);
        }
    }
}

/// How far the camera can go from `from` in each of [`DIRECTIONS`] directions (yaw degrees `360 k / DIRECTIONS`) before
/// something in the way, or a place the depth frames never saw beyond the first metre, capped at [`REACH_M`].
pub fn free_distances(map: Option<&CoverageMap>, from: [f32; 3]) -> [f32; DIRECTIONS] {
    let Some(map) = map else { return [1.0; DIRECTIONS] };
    let step = map.cell_m * 0.5;
    std::array::from_fn(|k| {
        let w = (360.0 * k as f32 / DIRECTIONS as f32).to_radians();
        let mut free = 0.0;
        let mut d = step;
        while d <= REACH_M {
            let blocked = match map.at(from[0] + d * w.sin(), from[2] + d * w.cos()) {
                Some((sectors, bits)) => bits & coverage::OBSTACLE != 0 || (sectors == 0 && d > 1.0),
                None => d > 1.0,
            };
            if blocked {
                break;
            }
            free = d;
            d += step;
        }
        free
    })
}

/// How fast a ring's radius may change with its direction, metres per radian: at most a few centimetres between two
/// poses, never a jump into a gap.
const RADIUS_SLOPE: f32 = 0.5;

/// A ring's radius towards `direction` (degrees): at most `wanted` and [`CLEARANCE`] of the free distance in every
/// measured direction, changing no faster than [`RADIUS_SLOPE`] (the lower envelope of those limits, each lowered by
/// what the envelope can rise between two measured directions, so it never exceeds them in between either).
fn ring_radius(free: &[f32; DIRECTIONS], wanted: f32, direction: f32) -> f32 {
    let half_gap = (180.0 / DIRECTIONS as f32).to_radians();
    (0..DIRECTIONS)
        .map(|k| {
            let towards = 360.0 * k as f32 / DIRECTIONS as f32;
            let apart = ((direction - towards).rem_euclid(360.0)).min((towards - direction).rem_euclid(360.0)).to_radians();
            wanted.min(CLEARANCE * free[k]) - RADIUS_SLOPE * half_gap + RADIUS_SLOPE * apart
        })
        .fold(f32::MAX, f32::min)
        .max(0.0)
}

/// The yaw equal to `target` (mod 360) nearest to `from`, so turning never goes the long way round.
fn near(from: f32, target: f32) -> f32 {
    from + (target - from + 180.0).rem_euclid(360.0) - 180.0
}

/// The scan's rings from where the look-around ended (`start`, the camera's own pose), kept clear of what `map` says is
/// in the way; `floor_y` sets the low and high rings' heights when known. Ends exactly at `start`, some turns later.
pub fn rings(start: [f32; 6], map: Option<&CoverageMap>) -> Vec<[f32; 6]> {
    let centre = [start[0], start[1], start[2]];
    let free = free_distances(map, centre);
    let floor = map.and_then(|m| m.floor_y).filter(|f| *f < start[1] - 0.8).unwrap_or(start[1] - 1.6);
    // Eye height is the camera's own; low is a crouch, high a raised arm, under 2.3 m above the floor.
    let (low, high) = (floor + 0.55, (start[1] + 0.8).min(floor + 2.3));
    let middle = [centre[0], floor + 0.5, centre[2]];
    let mut f = Flight { poses: vec![start] };
    let roll = start[5];
    let point = |r: f32, a: f32, y: f32| {
        let w = a.to_radians();
        [centre[0] + r * w.sin(), y, centre[2] + r * w.cos()]
    };
    // The rings start in front of the camera.
    let a0 = start[4];
    // 1. Eye height, 1.5 m out, looking out and a little down.
    let r1 = |a: f32| ring_radius(&free, 1.5, a);
    let p = point(r1(a0), a0, start[1]);
    let base = start[4];
    f.move_to([p[0], p[1], p[2], 8.0, base, roll], 0.0);
    f.ring(centre, start[1], a0, &r1, &|a| (8.0, base + (a - a0)));
    // 2. High, 2.5 m out, looking in and down at the middle.
    let r2 = |a: f32| ring_radius(&free, 2.5, a);
    let down_to_middle = |a: f32| (high - middle[1]).atan2(r2(a).max(0.5)).to_degrees();
    let p = point(r2(a0), a0, high);
    let base = near(base + 360.0, a0 + 180.0);
    f.move_to([p[0], p[1], p[2], down_to_middle(a0), base, roll], 0.0);
    f.ring(centre, high, a0, &r2, &|a| (down_to_middle(a), base + (a - a0)));
    // 3. Low, 1.2 m out, looking out and a little up.
    let r3 = |a: f32| ring_radius(&free, 1.2, a);
    let p = point(r3(a0), a0, low);
    let base = near(base + 360.0, a0);
    f.move_to([p[0], p[1], p[2], -10.0, base, roll], 0.0);
    f.ring(centre, low, a0, &r3, &|a| (-10.0, base + (a - a0)));
    // Home.
    let home_yaw = near(base + 360.0, start[4]);
    f.move_to([start[0], start[1], start[2], start[3], home_yaw, roll], 0.0);
    let mut poses = f.poses;
    if let Some(last) = poses.last_mut() {
        *last = [start[0], start[1], start[2], start[3], home_yaw, roll];
    }
    poses
}

#[cfg(test)]
mod tests {
    use super::super::tests::{smooth_all_along, POSE};
    use super::*;

    /// A room 10 × 10 m around the start whose east wall stands 2 m away: a coverage map of floor with that wall.
    fn room() -> CoverageMap {
        let (cell, n) = (0.5f32, 40u32);
        let (x0, z0) = (POSE[0] - 10.0, POSE[2] - 10.0);
        let mut cells = vec![0u8; (2 * n * n) as usize];
        for iz in 0..n {
            for ix in 0..n {
                let (x, z) = (x0 + (ix as f32 + 0.5) * cell, z0 + (iz as f32 + 0.5) * cell);
                let i = (2 * (iz * n + ix)) as usize;
                let wall = (x - POSE[0] >= 2.0 && x - POSE[0] < 2.5) || (x - POSE[0]).abs() > 5.0 || (z - POSE[2]).abs() > 5.0;
                cells[i] = 6;
                cells[i + 1] = if wall { coverage::OBSTACLE } else { coverage::FLOOR | coverage::HIGH };
            }
        }
        CoverageMap { cell_m: cell, x0, z0, width: n, depth: n, cells, floor_y: Some(0.0), hints: Vec::new() }
    }

    #[test]
    fn rings_keep_clear_of_the_wall_at_three_heights() {
        let map = room();
        let poses = rings(POSE, Some(&map));
        smooth_all_along(&poses);
        assert_eq!(poses.first(), Some(&POSE));
        let last = poses.last().unwrap();
        assert!(last[..4].iter().zip(&POSE[..4]).all(|(a, b)| (a - b).abs() < 1e-4) && ((last[4] - POSE[4]) % 360.0).abs() < 1e-3, "{last:?}");
        // Never past 70 % of the way to the east wall (2 m away), nor 5 m out anywhere.
        let east = poses.iter().map(|p| p[0] - POSE[0]).fold(f32::MIN, f32::max);
        assert!(east <= 0.7 * 2.0 + 0.05, "east {east}");
        let far = poses.iter().map(|p| ((p[0] - POSE[0]).powi(2) + (p[2] - POSE[2]).powi(2)).sqrt()).fold(0.0f32, f32::max);
        assert!(far > 2.3 && far <= 2.5 + 1e-3, "farthest {far}");
        // Low (a crouch over the floor at 0), eye height and high (under 2.3 m).
        let heights: Vec<f32> = poses.iter().map(|p| p[1]).collect();
        let (lo, hi) = (heights.iter().copied().fold(f32::MAX, f32::min), heights.iter().copied().fold(f32::MIN, f32::max));
        assert!((lo - 0.55).abs() < 1e-3 && (hi - 2.3).abs() < 1e-3, "heights {lo}..{hi}");
        // Looking down at the middle from high, a little up from low; every heading.
        assert!(poses.iter().any(|p| p[1] > 2.2 && p[3] > 20.0));
        assert!(poses.iter().any(|p| p[1] < 0.6 && p[3] < -5.0));
        let mut headings: Vec<i32> = poses.iter().map(|p| (p[4].rem_euclid(360.0) / 30.0) as i32).collect();
        headings.sort();
        headings.dedup();
        assert_eq!(headings.len(), 12);
        // Under a minute.
        assert!(poses.len() < 60 * RATE_HZ as usize, "{} s", poses.len() / RATE_HZ as usize);
    }

    #[test]
    fn without_a_map_the_rings_stay_within_reach_of_the_camera() {
        let poses = rings(POSE, None);
        smooth_all_along(&poses);
        let far = poses.iter().map(|p| ((p[0] - POSE[0]).powi(2) + (p[2] - POSE[2]).powi(2)).sqrt()).fold(0.0f32, f32::max);
        assert!(far <= CLEARANCE + 1e-3, "{far}");
    }
}
