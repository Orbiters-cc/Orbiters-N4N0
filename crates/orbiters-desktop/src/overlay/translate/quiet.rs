//! Admission to visible source checks. Observation runs on render turns, including while OCR is busy.
use super::{Duration, Instant, Shown};
use orbiters_translate::geometry::{self, EyeView, V3};
use std::collections::{HashMap, VecDeque};

const ARRIVAL: Duration = Duration::from_secs(2);
const SPACING: Duration = Duration::from_secs(10);
// The crop budget allows at most a third of the 85 openings measured in 330 s.
// The separate spacing still applies on either side of the rolling-window boundary.
const WINDOW: Duration = Duration::from_secs(330);
const GROUP_BUDGET: usize = 28;
pub(super) const AT_ONCE: usize = 4;
/// Between two groups of urgent checks ([`orbiters_translate::track::Track::urgent`]).
const URGENT_SPACING: Duration = Duration::from_millis(1200);

struct Group {
    at: Instant,
    members: Vec<u64>,
    centre: V3,
}

struct Visible {
    since: Instant,
    last: Instant,
    eccentricity: f32,
    centre: V3,
}

#[derive(Default)]
pub(super) struct QuietChecks {
    registration: Option<u32>,
    last: Option<Instant>,
    direction: Option<V3>,
    sweeping: bool,
    visible: HashMap<u64, Visible>,
    waiting: HashMap<u64, Instant>,
    history: VecDeque<Group>,
    urgent: Option<Instant>,
    views: Option<[EyeView; 2]>,
}

fn in_crop(views: &[EyeView; 2], p: V3) -> bool {
    views.iter().enumerate().all(|(k, v)| {
        v.project(p).is_some_and(|[x, y]| {
            let u = x / v.size[0];
            let v = y / v.size[1];
            (0.15..0.85).contains(&v) && if k == 0 { (0.15..0.85).contains(&u) } else { (0.03..0.85).contains(&u) }
        })
    })
}

impl QuietChecks {
    pub fn observe(&mut self, now: Instant, registration: u32, views: Option<[EyeView; 2]>, shown: &[Shown], speed: f32) {
        if self.registration != Some(registration) {
            *self = Self::default();
            self.registration = Some(registration);
        }
        while self.history.front().is_some_and(|g| now.duration_since(g.at) >= WINDOW) {
            self.history.pop_front();
        }
        let gap = self.last.replace(now).is_none_or(|t| now.duration_since(t) > Duration::from_millis(250));
        self.views = views;
        let Some(views) = views else {
            self.visible.clear();
            self.waiting.clear();
            self.direction = None;
            return;
        };
        let direction = geometry::normalized(geometry::add(geometry::axis(&views[0].eye, 2), geometry::axis(&views[1].eye, 2)));
        // A slow sweep can change crops without crossing the fast-turn threshold.
        let swept = self.direction.is_none_or(|v| geometry::dot(direction, v) < 10_f32.to_radians().cos());
        self.sweeping = speed > 20. || (speed > 3. && (self.sweeping || swept));
        let turning = self.sweeping;
        if gap || swept || turning {
            self.visible.clear();
            self.direction = Some(direction);
        }
        if turning {
            self.waiting.clear();
            return;
        }
        let eye = geometry::origin(&views[0].eye);
        for face in shown {
            let Some(id) = face.track else { continue };
            if !face.corners().into_iter().all(|p| in_crop(&views, p)) {
                continue;
            }
            let point = geometry::origin(&face.pose);
            let off = 1. + geometry::dot(direction, geometry::normalized(geometry::sub(point, eye)));
            let row = self.visible.entry(id).or_insert(Visible { since: now, last: now, eccentricity: off, centre: point });
            row.last = now;
            row.eccentricity = off;
            row.centre = point;
        }
        self.visible.retain(|_, row| row.last == now);
        self.waiting.retain(|id, _| self.visible.contains_key(id));
    }

    pub fn stable(&self, id: u64, now: Instant) -> bool {
        self.last.is_some_and(|at| now.saturating_duration_since(at) <= Duration::from_millis(250))
            && self.visible.get(&id).is_some_and(|row| now.saturating_duration_since(row.since) >= ARRIVAL)
    }

    pub fn available(&self, now: Instant) -> bool {
        let Some(views) = self.views.as_ref() else {
            return false;
        };
        let mut used = 0;
        for group in self.history.iter().rev().take_while(|g| now.duration_since(g.at) < WINDOW) {
            if group.members.iter().any(|id| self.visible.contains_key(id)) || in_crop(views, group.centre) {
                if now.duration_since(group.at) < SPACING {
                    return false;
                }
                used += 1;
            }
        }
        used < GROUP_BUDGET
    }

    pub fn select(&mut self, now: Instant, ids: impl IntoIterator<Item = u64>) -> Vec<u64> {
        let mut rows: Vec<_> = ids.into_iter().filter(|id| self.stable(*id, now)).collect();
        self.waiting.retain(|id, _| rows.contains(id));
        for id in &rows {
            self.waiting.entry(*id).or_insert(now);
        }
        if !self.available(now) {
            return Vec::new();
        }
        // Service the oldest waiting cohort first, with central rows last within it.
        rows.sort_by(|a, b| self.waiting[a].cmp(&self.waiting[b]).then(self.visible[b].eccentricity.total_cmp(&self.visible[a].eccentricity)).then(a.cmp(b)));
        rows.truncate(AT_ONCE);
        rows
    }

    /// Rows whose words must be looked at now, before the quiet ones: neither a still head nor the groups' spacing is waited for.
    /// They are few (a line on a sign of one to five, read twice from one spot) and a single read of their words ends it.
    pub fn select_urgent(&mut self, now: Instant, ids: impl IntoIterator<Item = u64>) -> Vec<u64> {
        if self.urgent.is_some_and(|t| now.saturating_duration_since(t) < URGENT_SPACING) { return Vec::new(); }
        let rows: Vec<_> = ids.into_iter().take(AT_ONCE).collect();
        if !rows.is_empty() { self.urgent = Some(now); }
        rows
    }

    pub fn hid(&mut self, now: Instant, id: u64, first: bool) {
        self.waiting.remove(&id);
        if first {
            if let Some(row) = self.visible.get(&id) {
                self.history.push_back(Group { at: now, members: self.visible.keys().copied().collect(), centre: row.centre });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_translate::geometry::{Mirror, IDENTITY};

    #[test]
    fn returning_boards_stay_lit_and_quiet_over_the_filmed_five_and_a_half_minutes() {
        let start = Instant::now();
        let eyes = [EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1., 1., -1., 1.]), size: [1000.; 2] }; 2];
        for count in [9usize, 20, 40] {
            let faces: Vec<_> = (0..count)
                .map(|i| {
                    let mut pose = IDENTITY;
                    pose[0][3] = (i as f32 + 0.5) / count as f32;
                    pose[2][3] = -2.;
                    Shown { pose, width: 0.1, height: 0.04, track: Some(i as u64) }
                })
                .collect();
            let mut quiet = QuietChecks::default();
            let mut due = vec![20.; count];
            let mut period = vec![20.; count];
            let mut hides = vec![0; count];
            let mut groups = Vec::new();
            for tick in 0..=3300 {
                let elapsed = tick as f64 / 10.;
                let now = start + Duration::from_millis(tick * 100);
                // A look-away followed by arrival on the same board, including its previously overdue rows.
                let away = (1450..1600).contains(&tick);
                quiet.observe(now, 1, (!away).then_some(eyes), &faces, 0.);
                let ids = quiet.select(now, (0..count).filter(|&i| elapsed >= due[i]).map(|i| i as u64));
                if ids.is_empty() {
                    continue;
                }
                assert!(!(1450..1620).contains(&tick));
                assert!(groups.last().is_none_or(|last| tick - last >= 100));
                assert!(ids.len() <= AT_ONCE);
                if groups.is_empty() {
                    assert_eq!(ids, (count - 4..count).rev().map(|i| i as u64).collect::<Vec<_>>());
                }
                groups.push(tick);
                for (j, id) in ids.into_iter().enumerate() {
                    quiet.hid(now, id, j == 0);
                    let i = id as usize;
                    hides[i] += 1;
                    period[i] = f64::min(120., period[i] * 2.);
                    due[i] = elapsed + period[i];
                }
            }
            println!(
                "{count} rows: {} group hides, {} row hides, service per row {:?}, final group {:?}",
                groups.len(),
                hides.iter().sum::<u32>(),
                hides,
                groups.last()
            );
            assert!(groups.len() <= 85 / 3);
            assert!(hides.iter().all(|n| *n >= 2), "every row is actually rechecked");
        }
    }

    #[test]
    fn an_urgent_row_waits_for_no_still_head() {
        let start = Instant::now();
        let mut q = QuietChecks::default();
        q.observe(start, 0, None, &[], 60.);
        assert!(q.select(start, [1]).is_empty());
        assert_eq!(q.select_urgent(start, [1, 2, 3, 4, 5]), [1, 2, 3, 4]);
        assert!(q.select_urgent(start + Duration::from_millis(600), [5]).is_empty());
        assert_eq!(q.select_urgent(start + Duration::from_millis(1300), [5]), [5]);
    }

    #[test]
    fn a_new_or_returning_row_and_a_turn_each_get_two_seconds_before_a_hide() {
        let start = Instant::now();
        let eye = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1., 1., -1., 1.]), size: [1000.; 2] };
        let mut pose = IDENTITY;
        pose[2][3] = -2.;
        let first = Shown { pose, width: 0.2, height: 0.07, track: Some(1) };
        let second = Shown { track: Some(2), ..first };
        let mut q = QuietChecks::default();
        for tick in 0..=101 {
            let now = start + Duration::from_millis(tick * 100);
            let faces = if (30..40).contains(&tick) { vec![first] } else { vec![first, second] };
            q.observe(now, 0, Some([eye; 2]), &faces, if tick == 70 { 75. } else { 0. });
            if tick == 39 {
                assert!(q.stable(1, now) && !q.stable(2, now));
            }
            if tick == 59 {
                assert!(!q.stable(2, now));
            }
            if tick == 60 {
                assert!(q.stable(2, now));
            }
            if tick == 90 {
                assert!(q.select(now, [1, 2]).is_empty());
            }
            if tick == 91 {
                assert_eq!(q.select(now, [1, 2]).len(), 2);
            }
        }
    }
}
