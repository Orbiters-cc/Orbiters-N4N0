//! A 3D picture of the world and a scan fly by the live map (crate orbiters-world-map): every depth frame goes into it as it comes, and
//! the next third of a second is planned from it while the last one flies, so the camera never waits.

use orbiters_world_map::recording::{self, LiveDepth};
use orbiters_world_map::{DepthFrame, Explorer, Limits, Pose};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Off: a picture of the world and a scan fly as they did before the map (around.rs, scan/rings.rs).
pub(super) const BY_THE_MAP: bool = true;
/// The next piece is planned this long before the last one ends: a plan takes a few hundredths of a second, and more on a busy computer.
const LEAD: Duration = Duration::from_millis(150);
/// How often it looks for new depth frames: they come a few times in each piece.
const READ_EVERY: Duration = Duration::from_millis(15);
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

/// Ends the reading with the flight, however that ends.
struct Over(Arc<AtomicBool>);

impl Drop for Over {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Flies it: `fly` sends a piece's poses in their time and says whether the picture goes on.
pub(super) fn run(explorer: &mut Explorer, mut live: LiveDepth, rate: u32, fly: impl Fn(&[Pose]) -> bool + Sync) -> bool {
    let read = move |take: &mut dyn FnMut(DepthFrame)| {
        live.each(|record, layout, codes| {
            if let Some(frame) = recording::depth_frame(record, layout, codes) {
                take(frame);
            }
        });
    };
    run_with(explorer, read, rate, fly)
}

/// `read` hands over the frames that have come since it was last asked. It runs beside the flight, not in it: a busy disk held the camera
/// for up to 1.5 s at a time.
fn run_with(
    explorer: &mut Explorer,
    mut read: impl FnMut(&mut dyn FnMut(DepthFrame)) + Send + 'static,
    rate: u32,
    fly: impl Fn(&[Pose]) -> bool + Sync,
) -> bool {
    let (came, frames) = mpsc::channel();
    // Left to itself at the end: a read that hangs holds nothing. It ends once nobody takes its frames.
    let over = Arc::new(AtomicBool::new(false));
    let flown = over.clone();
    std::thread::spawn(move || {
        while !flown.load(Ordering::Relaxed) {
            read(&mut |frame| drop(came.send(frame)));
            std::thread::sleep(READ_EVERY);
        }
    });
    let _over = Over(over);
    let mut next = explorer.next();
    while let Some(piece) = next.take() {
        let ends = Instant::now() + Duration::from_secs_f32(piece.len() as f32 / rate as f32);
        let goes_on = std::thread::scope(|scope| {
            let flight = scope.spawn(|| fly(&piece));
            // Each frame into the map as it comes, up to when the next piece is due: what is late waits for the one after.
            loop {
                let left = ends.saturating_duration_since(Instant::now()).saturating_sub(LEAD);
                match frames.recv_timeout(left) {
                    Ok(frame) if !left.is_zero() => explorer.map.add(&frame),
                    Ok(frame) => {
                        explorer.map.add(&frame);
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        std::thread::sleep(left);
                        break;
                    }
                }
            }
            next = explorer.next();
            flight.join().unwrap_or(false)
        });
        if !goes_on {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_world_map::{axes, V};
    use std::sync::Mutex;

    /// What a camera sees in the middle of a hall of 12 by 12 m, 4 m high.
    fn hall(p: &Pose) -> DepthFrame {
        let ([right, up, forward], eye) = (axes(p), [p[0], p[1], p[2]]);
        let [p00, p11] = [1.2857, 2.2857];
        let samples = (0..96 * 54).map(|i| {
            let (a, b) = (((i % 96) as f32 + 0.5) / 96.0, ((i / 96) as f32 + 0.5) / 54.0);
            let (x, y) = ((a * 2.0 - 1.0) / p00, (1.0 - b * 2.0) / p11);
            let d: V = std::array::from_fn(|k| forward[k] + right[k] * x + up[k] * y);
            let wall = |k: usize, lo: f32, hi: f32| if d[k] > 0.0 { (hi - eye[k]) / d[k] } else { (lo - eye[k]) / d[k].min(-1e-6) };
            ([a, b], wall(0, -6.0, 6.0).min(wall(1, 0.0, 4.0)).min(wall(2, -6.0, 6.0)))
        });
        DepthFrame::new([right, up, forward], eye, [p00, p11, 0.0, 0.0], samples)
    }

    /// A disk that takes its time never holds the camera: the flight goes on by what has come.
    #[test]
    fn a_slow_disk_never_holds_the_camera() {
        const RATE: u32 = 90;
        let start: Pose = [0.0, 1.6, 0.0, 0.0, 0.0, 0.0];
        let around: Vec<_> = (0..6).map(|k| hall(&[0.0, 1.6, 0.0, 0.0, 60.0 * k as f32, 0.0])).collect();
        let mut explorer = explorer(start, Some([0.0, 1.0, -0.4]), Some(1.6), Limits::picture(2.0), RATE, &around);
        let mut reads = 0;
        let read = move |take: &mut dyn FnMut(DepthFrame)| {
            reads += 1;
            std::thread::sleep(Duration::from_millis(if reads % 3 == 2 { 500 } else { 80 }));
            take(hall(&start));
        };
        let sent = Mutex::new(Vec::new());
        assert!(run_with(&mut explorer, read, RATE, |poses| {
            let begun = Instant::now();
            for i in 1..=poses.len() as u32 {
                sent.lock().unwrap().push(Instant::now());
                std::thread::sleep((Duration::from_secs(1) * i / RATE).saturating_sub(begun.elapsed()));
            }
            true
        }));
        let sent = sent.into_inner().unwrap();
        let longest = sent.windows(2).map(|w| w[1] - w[0]).max().unwrap();
        assert!(sent.len() > 90, "{} poses", sent.len());
        assert!(longest < Duration::from_millis(300), "the camera stood still for {longest:?}");
    }
}
