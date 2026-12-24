//! A 3D picture of the world and a scan fly by the live map (crate orbiters-world-map): every depth frame goes into it as it comes, and
//! the next third of a second is planned from it while the last one flies, so the camera never waits.

use orbiters_world_map::recording::{self, LiveDepth};
use orbiters_world_map::{DepthFrame, Explorer, Limits, Pose};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Duration;

/// Off: a picture of the world flies as it did before the map (around.rs).
pub(super) const BY_THE_MAP: bool = true;
/// Off: a scan flies its rings, as before the map (scan/rings.rs). On once a scan by the map was seen in VRChat.
pub(super) const SCANS_BY_THE_MAP: bool = false;
/// The next piece is planned this long before the last one ends: a plan takes a few hundredths of a second, and more on a busy computer.
const LEAD: Duration = Duration::from_millis(150);
/// How often it looks for new depth frames: they come a few times in each piece.
const READ_EVERY: Duration = Duration::from_millis(15);
/// With this much of its way left and the next piece not there, the camera slows down along what it has: it comes to rest at the end of it,
/// over twice as long, instead of stopping dead.
const SLOWS: Duration = Duration::from_millis(100);
/// From rest to its usual pace again.
const PICKS_UP: Duration = Duration::from_millis(250);
/// The poses sent at a time.
const TOGETHER: usize = 4;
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

/// The way ahead of the camera, a pose for each turn of the clock, and how far along it is.
struct Way {
    ahead: VecDeque<Pose>,
    /// How far from the first pose to the second.
    part: f32,
    /// 1 at the usual pace.
    pace: f32,
    /// Nothing comes after what is there.
    whole: bool,
    rate: f32,
}

impl Way {
    fn new(rate: u32) -> Self {
        Self { ahead: VecDeque::new(), part: 0.0, pace: 1.0, whole: false, rate: rate as f32 }
    }

    /// How long it lasts at the usual pace.
    fn left(&self) -> Duration {
        Duration::from_secs_f32((self.ahead.len() as f32 - 1.0 - self.part).max(0.0) / self.rate)
    }

    /// The next pose, `None` past the last one. The way is the planned one at any pace: slower, never elsewhere.
    fn step(&mut self) -> Option<Pose> {
        let (first, second) = (*self.ahead.front()?, self.ahead.get(1).copied());
        let Some(second) = second else {
            if self.whole {
                self.ahead.clear();
            }
            return Some(first);
        };
        let pose = std::array::from_fn(|k| first[k] + (second[k] - first[k]) * self.part);
        let most = if self.whole { 1.0 } else { (self.left().as_secs_f32() / SLOWS.as_secs_f32()).sqrt() };
        self.pace = (self.pace + 1.0 / (PICKS_UP.as_secs_f32() * self.rate)).min(most).min(1.0);
        self.part += self.pace;
        while self.part >= 1.0 && self.ahead.len() > 1 {
            self.ahead.pop_front();
            self.part -= 1.0;
        }
        if self.ahead.len() == 1 {
            self.part = 0.0;
        }
        Some(pose)
    }
}

/// `read` hands over the frames that have come since it was last asked. It runs beside the flight, not in it: a busy disk held the camera
/// for up to 1.5 s at a time. So does the planning: late on a computer that VRChat keeps busy, it slows the camera down ([`Way`]).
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
    let Some(first) = explorer.next() else { return true };
    let way = Mutex::new(Way::new(rate));
    let locked = || way.lock().unwrap_or_else(PoisonError::into_inner);
    locked().ahead.extend(first);
    std::thread::scope(|scope| {
        let flight = scope.spawn(|| loop {
            let poses: Vec<Pose> = {
                let mut way = locked();
                (0..TOGETHER).map_while(|_| way.step()).collect()
            };
            if poses.is_empty() {
                return true;
            }
            if !fly(&poses) {
                return false;
            }
        });
        while !flight.is_finished() {
            // Each frame into the map as it comes, up to when the next piece is due: what is late waits for the one after.
            let left = locked().left().saturating_sub(LEAD);
            if !left.is_zero() {
                match frames.recv_timeout(left.min(READ_EVERY)) {
                    Ok(frame) => explorer.map.add(&frame),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(left.min(READ_EVERY)),
                }
                continue;
            }
            match explorer.next() {
                Some(piece) => locked().ahead.extend(piece),
                None => {
                    locked().whole = true;
                    break;
                }
            }
        }
        flight.join().unwrap_or(false)
    })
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

    /// A disk that takes its time never holds the camera: this one says nothing more until the flight is over, and it goes on by what has come.
    #[test]
    fn a_slow_disk_never_holds_the_camera() {
        const RATE: u32 = 900;
        let start: Pose = [0.0, 1.6, 0.0, 0.0, 0.0, 0.0];
        let around: Vec<_> = (0..6).map(|k| hall(&[0.0, 1.6, 0.0, 0.0, 60.0 * k as f32, 0.0])).collect();
        let (landed, waits) = mpsc::channel::<()>();
        let read = move |_: &mut dyn FnMut(DepthFrame)| drop(waits.recv());
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            let mut explorer = explorer(start, Some([0.0, 1.0, -0.4]), Some(1.6), Limits::picture(2.0), RATE, &around);
            let sent = Mutex::new(0);
            let flown = run_with(&mut explorer, read, RATE, |poses| {
                *sent.lock().unwrap() += poses.len();
                std::thread::sleep(Duration::from_secs(1) * poses.len() as u32 / RATE);
                true
            });
            drop(tell.send((flown, sent.into_inner().unwrap())));
        });
        // Only a flight that waits for the disk lasts this long.
        let (flown, sent) = told.recv_timeout(Duration::from_secs(120)).expect("the flight waited for the disk");
        drop(landed);
        assert!(flown && sent > RATE as usize, "{flown}, {sent} poses");
    }

    /// The next piece late: the camera slows down along its way to the end of it, waits there, and picks up its pace when more comes. By
    /// steps, not by the clock: a busy computer changes nothing here.
    #[test]
    fn a_late_plan_slows_the_camera_and_never_stops_it_dead() {
        let mut way = Way::new(90);
        let along = |x: f32| -> Pose { [x, 0.0, 0.0, 0.0, 0.0, 0.0] };
        way.ahead.extend((0..27).map(|k| along(k as f32)));
        let mut at: Vec<f32> = (0..60).map(|_| way.step().unwrap()[0]).collect();
        assert!(at.last().is_some_and(|x| (25.5..=26.0).contains(x)), "it ends where its way does: {:?}", at.last());
        way.ahead.extend((27..81).map(|k| along(k as f32)));
        at.extend((0..40).map(|_| way.step().unwrap()[0]));
        way.whole = true;
        at.extend(std::iter::from_fn(|| way.step()).map(|p| p[0]));
        assert_eq!(at.last(), Some(&80.0));
        let paces: Vec<f32> = at.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(paces.iter().all(|v| (0.0..=1.001).contains(v)), "always along its way: {paces:?}");
        // (The very last step only lands on the last pose.)
        assert!(paces[..paces.len() - 1].windows(2).all(|w| (w[1] - w[0]).abs() < 0.2), "no jolt: {paces:?}");
        assert!(paces[..15].iter().all(|v| *v > 0.999), "its usual pace while there is enough ahead");
    }
}
