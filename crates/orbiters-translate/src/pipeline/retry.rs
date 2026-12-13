use crate::geometry::{add, axis, dot, norm, origin, scale, sub, EyeView};
use crate::ocr::TextBox;
use crate::track::Track;

type Corners = [[f32; 2]; 4];

#[derive(Clone, Debug)]
pub struct CropRequest {
    corners: Corners,
    pub(super) area: [u32; 4],
}

impl CropRequest {
    pub(super) fn new(b: &TextBox, from: [u32; 2], area: [u32; 4]) -> Self {
        Self { corners: b.corners.map(|[x, y]| [x + from[0] as f32, y + from[1] as f32]), area }
    }
}

/// Compare along and across the source line so that the next row of a tilted sign
/// doesn't consume its neighbour's retry. A crop can show just one end of a word.
fn same_line(source: &Corners, fragment: &Corners, established: bool) -> bool {
    let [dx, dy] = [0, 1].map(|i| source[1][i] - source[0][i]);
    [[dx, dy], [-dy, dx]].into_iter().all(|[x, y]| {
        let span = |corners: &Corners| {
            corners.iter().map(|p| p[0] * x + p[1] * y)
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
        };
        let (a, b) = span(source);
        let (c, d) = span(fragment);
        // A known source must cover most of the fragment. Between two partial reads,
        // either can be the smaller one as the detector crop shifts or widens.
        let width = if established { d - c } else { (d - c).min(b - a) };
        width > 0.0 && b.min(d) - a.max(c) >= width * 0.55
    })
}

struct Attempts {
    corners: Corners,
    count: u8,
    requested_this_look: bool,
    /// When the last attempt was spent (the look's time).
    last: f64,
}

/// How long a cut read twice in vain stays spent across turns (a step rearms it at once).
const SPENT_FOR_S: f64 = 30.0;
const MAX_RECENT_CUTS: usize = 128;

#[derive(Default)]
pub(crate) struct CropRetries {
    reference: Option<EyeView>,
    lines: Vec<Attempts>,
}

impl CropRetries {
    /// Only the source that crossed a crop edge may enter through its wider look.
    /// Other tracks outside that search have not been tested for absence.
    pub(crate) fn wanted(&self, placed: &crate::place::Placed) -> bool {
        let Some(reference) = self.reference else { return false };
        let [Some(a), Some(b), Some(c), Some(d)] = placed.corners().map(|p| reference.project(p)) else { return false };
        self.lines.iter().any(|l| l.requested_this_look && same_line(&l.corners, &[a,b,c,d], false))
    }

    pub(crate) fn continuation(&self, view: &EyeView, request: &CropRequest) -> bool {
        let Some(reference) = self.reference else { return false };
        let corners = reference_corners(view, &reference, request.corners);
        self.lines.iter().any(|l| l.requested_this_look && same_line(&l.corners, &corners, false))
    }

    pub(crate) fn next(&mut self, view: &EyeView, requests: &[CropRequest], tracks: &[Track], now: f64) -> Option<[u32; 4]> {
        self.lines.retain(|l| now - l.last < SPENT_FOR_S);
        if self.lines.is_empty() && requests.is_empty() { return None; }
        // Relative to the view where the budget began, so gradual turns and steps
        // also rearm it. The thresholds are the reader's four-degree / ten-cm idle band.
        let moved = self.reference.is_none_or(|r| r.size != view.size || r.mirror != view.mirror || norm(sub(origin(&r.eye), origin(&view.eye))) >= 0.1);
        let turned = self.reference.is_some_and(|r| (0..3).map(|i| dot(axis(&r.eye, i), axis(&view.eye, i))).sum::<f32>() <= 1.0 + 2.0 * 4_f32.to_radians().cos());
        if self.lines.is_empty() || moved || turned {
            // A turn alone keeps the cuts already read twice in vain, moved to the new view (the same place in the world):
            // reading saccades swing the head past four degrees every second, and on batch 1207's near17g board one empty
            // cut at the reading crop's edge was retried every 7 s for the whole minute at rest. A step, or time, rearms it.
            let old = self.reference;
            self.lines.retain(|l| !moved && l.count >= 2);
            if let Some(old) = old {
                for l in &mut self.lines { l.corners = reference_corners(&old, view, l.corners); }
            }
            self.reference = Some(*view);
        }
        let reference = self.reference.as_ref().unwrap();
        // Even a small nod can move a thin row by its entire height. Compare cuts
        // in one view. Their depth is still unknown, as for an unmeasured OCR line.
        let mut established = Vec::new();
        for track in tracks {
            if track.last_seen != now && (requests.is_empty() || !track.settled()) { continue; }
            let [Some(a), Some(b), Some(c), Some(d)] = track.placed.corners().map(|p| view.project(p)) else { continue };
            let source = [a, b, c, d];
            // A whole sighting succeeded. A provisional track may still need a second one.
            if track.last_seen == now {
                if let [Some(a), Some(b), Some(c), Some(d)] = track.placed.corners().map(|p| reference.project(p)) {
                    self.lines.retain(|l| !same_line(&[a, b, c, d], &l.corners, true));
                }
            }
            if track.settled() { established.push(source); }
        }
        for l in &mut self.lines { l.requested_this_look = false; }
        let mut next = None;
        for r in requests {
            if established.iter().any(|s| same_line(s, &r.corners, true)) { continue; }
            let corners = reference_corners(view, reference, r.corners);
            let line = match self.lines.iter_mut().find(|l| same_line(&l.corners, &corners, false)) {
                Some(l) => l,
                None => {
                    if self.lines.len() >= MAX_RECENT_CUTS { continue; }
                    self.lines.push(Attempts { corners, count: 0, requested_this_look: false, last: now });
                    self.lines.last_mut().unwrap()
                }
            };
            if !line.requested_this_look {
                // One shifted/wider look, and one more if it too cuts the line
                // (for example on a second axis). A failed detection still spends the look.
                if line.count >= 2 { continue; }
                line.count += 1;
                line.last = now;
                line.requested_this_look = true;
            }
            super::edge::include(&mut next, r.area);
        }
        next
    }
}

fn reference_corners(view: &EyeView, reference: &EyeView, corners: Corners) -> Corners {
    corners.map(|p| {
        let (o, ray) = view.ray(p);
        reference.project(add(o, scale(ray, crate::place::FALLBACK_DISTANCE))).unwrap_or(p)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{rotation, Mirror, IDENTITY};

    #[test]
    fn a_wider_look_admits_the_requested_row_only() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [800.0; 2] };
        let row = |x, y, w| TextBox { corners: [[x, y], [x + w, y], [x + w, y + 20.0], [x, y + 20.0]], score: 1.0, vertical: false };
        let request = CropRequest::new(&row(120.0, 320.0, 60.0), [0; 2], [0, 80, 680, 640]);
        let mut retries = CropRetries::default();
        assert_eq!(retries.next(&view, &[request], &[], 0.0), Some([0, 80, 680, 640]));
        let plane = crate::place::Plane { point: [0.0, 0.0, -2.0], normal: [0.0, 0.0, 1.0] };
        for (b, wanted) in [(row(40.0, 320.0, 150.0), true), (row(40.0, 348.0, 150.0), false), (row(420.0, 320.0, 70.0), false)] {
            assert_eq!(retries.wanted(&crate::place::on_plane(&view, &b, &plane, true).unwrap()), wanted);
            assert_eq!(retries.continuation(&view, &CropRequest::new(&b, [0; 2], [0, 0, 800, 800])), wanted);
        }
    }

    #[test]
    fn fixed_view_releases_spent_cuts_and_bounds_history_on_changing_screens() {
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.,1.,-1.,1.]), size: [800.;2] };
        let mut retries = CropRetries::default();
        for index in 0..200 {
            let y = index as f32 * 3.;
            let r = CropRequest { corners: [[10.,y],[20.,y],[20.,y+1.],[10.,y+1.]], area: [0,0,800,800] };
            retries.next(&view, &[r], &[], 1.);
        }
        assert_eq!(retries.lines.len(), MAX_RECENT_CUTS);
        retries.next(&view, &[], &[], 31.);
        assert!(retries.lines.is_empty());
    }

    #[test]
    fn each_cut_has_two_attempts_until_the_view_changes() {
        let mut view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [800.0; 2] };
        let request = |y, area| CropRequest { corners: [[100.0, y], [400.0, y], [400.0, y + 4.0], [100.0, y + 4.0]], area };
        let a = request(235.0, [0, 150, 600, 500]);
        let b = request(265.0, [200, 150, 600, 500]);
        let mut retries = CropRetries::default();
        let mut now = 0.0;
        let mut at = |view: &EyeView, requests: &[CropRequest]| retries.next(view, requests, &[], now);
        assert_eq!(at(&view, &[a.clone(), a.clone()]), Some(a.area), "both cuts share a capture");
        assert_eq!(at(&view, &[]), None, "the wider look found no word");
        assert_eq!(at(&view, std::slice::from_ref(&a)), Some(a.area));
        for cm in [1, 3, 5, 9] {
            view.eye[0][3] = cm as f32 / 100.0;
            assert_eq!(at(&view, std::slice::from_ref(&a)), None);
        }
        assert_eq!(at(&view, &[a.clone(), b.clone()]), Some(b.area), "the neighbouring row still gets its own attempts");
        view.eye[0][3] = 0.11;
        assert_eq!(at(&view, &[a.clone(), b.clone()]), Some([0, 150, 800, 500]), "the step rearms both rows");
        assert_eq!(at(&view, std::slice::from_ref(&a)), Some(a.area));
        let world_row = a.corners.map(|p| {
            let (o, ray) = view.ray(p);
            add(o, scale(ray, 2.0))
        });
        // Reading saccades swing past the four degrees all the time: a turn alone leaves a cut read twice in vain
        // spent (near17g retried one empty cut every 7 s at rest); time rearms it.
        let shifted = |view: &EyeView| CropRequest { corners: world_row.map(|p| view.project(p).unwrap()), area: a.area };
        for degrees in [1.0_f32, 3.0, 5.0, -2.0, 7.0] {
            view.eye = rotation([1.0, 0.0, 0.0], degrees.to_radians(), [0.11, 0.0, 0.0]);
            assert_eq!(at(&view, &[shifted(&view)]), None, "{degrees} degrees");
        }
        now = SPENT_FOR_S + 0.1;
        let mut at = |view: &EyeView, requests: &[CropRequest]| retries.next(view, requests, &[], now);
        view.eye = rotation([1.0, 0.0, 0.0], 1.0_f32.to_radians(), [0.11, 0.0, 0.0]);
        assert_eq!(at(&view, &[shifted(&view)]), Some(a.area), "the turn after the spent time rearms it");
    }
}
