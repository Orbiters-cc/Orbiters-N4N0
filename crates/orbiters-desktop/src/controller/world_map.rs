//! A 3D picture of the world and a scan fly by the live map (crate orbiters-world-map): every depth frame goes into it as it comes, and
//! the next third of a second is planned from it while the last one flies, so the camera never waits.

use orbiters_world_map::recording::{self, LiveDepth};
use orbiters_world_map::{DepthFrame, Explorer, Limits, Pose};
use std::time::{Duration, Instant};

/// The next piece is planned this long before the last one ends: a plan takes a few hundredths of a second.
const LEAD: Duration = Duration::from_millis(100);
/// What the avatar's hips are of its eye height above the ground (orbiters_reconstruct::ground::HIPS_PER_EYE_HEIGHT).
const HIPS_PER_EYE_HEIGHT: f32 = 0.62;

/// A flight from `start` around the player with these hips and this eye height, `seen` having come before it.
pub(super) fn explorer(start: Pose, hips: Option<[f32; 3]>, eye_height: Option<f32>, limits: Limits, rate: u32, seen: &[DepthFrame]) -> Explorer {
    let body = hips.zip(eye_height.filter(|h| (0.2..5.0).contains(h)));
    let head = body.map(|(hips, eye)| [hips[0], hips[1] + (1.0 - HIPS_PER_EYE_HEIGHT) * eye, hips[2]]);
    let mut explorer = Explorer::new(start, head, limits, rate);
    if let Some((hips, eye)) = body {
        let ground = hips[1] - HIPS_PER_EYE_HEIGHT * eye;
        explorer.map.stood([hips[0], ground, hips[2]], ground + 1.12 * eye);
    }
    for frame in seen {
        explorer.map.add(frame);
    }
    explorer
}

/// Flies it: `fly` sends a piece's poses in their time and says whether the picture goes on.
pub(super) fn run(explorer: &mut Explorer, live: &mut LiveDepth, rate: u32, fly: impl Fn(&[Pose]) -> bool + Sync) -> bool {
    let mut next = explorer.next();
    while let Some(piece) = next.take() {
        let ends = Instant::now() + Duration::from_secs_f32(piece.len() as f32 / rate as f32);
        let goes_on = std::thread::scope(|scope| {
            let flight = scope.spawn(|| fly(&piece));
            std::thread::sleep(ends.saturating_duration_since(Instant::now()).saturating_sub(LEAD));
            live.each(|record, layout, codes| {
                if let Some(frame) = recording::depth_frame(record, layout, codes) {
                    explorer.map.add(&frame);
                }
            });
            next = explorer.next();
            flight.join().unwrap_or(false)
        });
        if !goes_on {
            return false;
        }
    }
    true
}
