//! Whether nobody can see a session's screen, from what the system says of it. In doubt it is seen: a figure that stands still before
//! somebody is worse than one that moves for nobody.

/// What was said last, each for itself: one that ends says nothing of the others.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Screen {
    pub locked: bool,
    /// The session is on no screen.
    pub away: bool,
    pub dark: bool,
}

impl Screen {
    pub fn unseen(&self) -> bool {
        self.locked || self.away || self.dark
    }

    /// The system, asked: what is no more so is over, whether that was said or not. It never makes a screen unseen.
    pub fn asked(&mut self, active: bool, unlocked: bool) {
        self.away &= !active;
        self.locked &= !unlocked;
    }

    /// Somebody uses it: nothing said before counts.
    pub fn used(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::Screen;

    #[test]
    fn what_was_said_late_or_never_leaves_no_screen_unseen() {
        // Another person's session came and went over a locked one: it is locked still.
        let mut s = Screen { locked: true, away: true, dark: false };
        s.away = false;
        assert!(s.unseen());
        // Taken over from afar, the old connection's end said last: it is on a screen all the same.
        let mut s = Screen { away: true, ..Default::default() };
        s.asked(true, true);
        assert!(!s.unseen());
        // Asked, it does not make up what nobody said, and a lock stays one.
        let mut s = Screen { locked: true, ..Default::default() };
        s.asked(true, false);
        assert!(s.unseen());
        s.used();
        s.asked(false, false);
        assert!(!s.unseen());
    }
}
