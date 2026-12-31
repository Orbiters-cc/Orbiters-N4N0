//! Whether the computer has heavy work to do for others: what the avatar out on the desktop makes way for (`controller::buddy::rests`).
//!
//! It goes by the points of the one recording there is (`super::recorder`): the whole processor and the busiest graphics card, each the
//! mean since the point before, every three or nine seconds. Nothing is read for it alone. The avatar's own share is not counted: it never
//! goes away for what it takes itself.
use std::time::Duration;

/// This busy, percent, the processor or a graphics card is under heavy load; and this little of both is none.
pub const BUSY: f32 = 85.0;
pub const FREE: f32 = 60.0;
/// It is heavy once it has been so for this long, and over once there has been this little for so long.
pub const BUSY_FOR: Duration = Duration::from_secs(10);
pub const FREE_FOR: Duration = Duration::from_secs(30);
/// A mean over longer than this is of a time the computer slept in: it says nothing.
const TOO_LONG: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    heavy: bool,
    /// For how long it has been otherwise than `heavy` says.
    since: Duration,
}

impl Load {
    /// A point: the processor and the busiest graphics card, percent, without the avatar's share (none: not known), as the mean `over` this long.
    /// Whether the load is heavy.
    pub fn point(&mut self, processor: Option<f32>, graphics: Option<f32>, over: Duration) -> bool {
        let Some(most) = processor.into_iter().chain(graphics).filter(|p| p.is_finite()).reduce(f32::max).filter(|_| over <= TOO_LONG) else {
            self.since = Duration::ZERO;
            return self.heavy;
        };
        let otherwise = if self.heavy { most < FREE } else { most >= BUSY };
        self.since = if otherwise { self.since + over } else { Duration::ZERO };
        if self.since >= if self.heavy { FREE_FOR } else { BUSY_FOR } {
            *self = Self { heavy: !self.heavy, since: Duration::ZERO };
        }
        self.heavy
    }

    pub fn heavy(&self) -> bool {
        self.heavy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How it goes over these points of `every` seconds, by the graphics card.
    fn over(load: &mut Load, every: u64, points: &[f32]) -> Vec<bool> {
        points.iter().map(|p| load.point(Some(12.0), Some(*p), Duration::from_secs(every))).collect()
    }

    /// Ten seconds of it, whatever the cadence; a moment of it is none.
    #[test]
    fn heavy_after_ten_seconds() {
        assert_eq!(over(&mut Load::default(), 3, &[90.0, 90.0, 90.0, 90.0, 90.0]), [false, false, false, true, true]);
        assert_eq!(over(&mut Load::default(), 9, &[90.0, 90.0]), [false, true]);
        assert_eq!(over(&mut Load::default(), 3, &[99.0, 99.0, 99.0, 84.0, 99.0, 99.0, 99.0]), [false; 7], "a shader compiled");
        assert_eq!(over(&mut Load::default(), 9, &[99.0, 20.0, 99.0, 20.0]), [false; 4]);
    }

    /// At the edge it does not come and go: it is over only after half a minute of clearly less.
    #[test]
    fn it_does_not_flicker_at_the_edge() {
        let mut load = Load::default();
        over(&mut load, 3, &[90.0; 4]);
        assert!(over(&mut load, 3, &[84.0, 86.0, 70.0, 83.0, 61.0].repeat(40)).into_iter().all(|heavy| heavy));
        assert!(over(&mut load, 3, &[&[20.0f32; 9][..], &[61.0]].concat().repeat(5)).into_iter().all(|heavy| heavy), "a pause between two rounds");
        assert_eq!(over(&mut load, 3, &[59.0; 10]), [[true; 9].as_slice(), &[false]].concat());
        assert!(over(&mut load, 3, &[84.0, 70.0].repeat(40)).into_iter().all(|heavy| !heavy));
    }

    /// Either of the two is enough; one that is not known is not in the way; neither known, or the computer slept: as it was.
    #[test]
    fn the_processor_or_the_graphics_card() {
        let three = Duration::from_secs(3);
        let mut load = Load::default();
        (0..4).for_each(|_| drop(load.point(Some(97.0), None, three)));
        assert!(load.heavy());
        (0..20).for_each(|_| drop(load.point(Some(10.0), Some(88.0), three)));
        assert!(load.heavy(), "the one is over, the other is not");
        (0..9).for_each(|_| drop(load.point(Some(10.0), Some(20.0), three)));
        assert!(load.point(None, None, three) && load.point(Some(f32::NAN), None, three));
        assert!(load.point(Some(10.0), Some(20.0), three), "and it is counted from the beginning");
        let mut slept = Load::default();
        assert!(!slept.point(Some(99.0), Some(99.0), Duration::from_secs(4000)) && slept.since.is_zero());
    }
}
