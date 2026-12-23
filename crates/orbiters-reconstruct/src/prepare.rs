//! A session as the worker, `eval` and `kbench` all train or score on it: loaded within the memory budget
//! (crate::dataset), its untrusted depth marked unknown (crate::depthfix) and the world's chromatic aberration undone
//! in its keyframes (crate::aberration), so the lab's numbers are the app's.

use crate::aberration::{self, Undo};
use crate::dataset::{self, Budget, Dataset};
use crate::depthfix::{self, FixParams, FixStats};
use crate::photodepth;
use std::path::Path;

/// Depth frames made for a session without any (crate::photodepth::make), at most, and the pixels between their samples.
const MADE_FRAMES: usize = 80;
const MADE_SPACING: u32 = 8;

#[derive(Clone, Debug)]
pub struct Options {
    /// Training width at most (an integer fraction of the captured width).
    pub width: u32,
    pub budget: Budget,
    /// Depth validation (crate::depthfix).
    pub validate: bool,
    /// Undo the world's chromatic aberration when it has any (crate::aberration).
    pub aberration: bool,
    /// Whether the wearer leaves this session's views and depth (crate::wearer).
    pub wearer: WearerOut,
    /// The recorded depth checked against the photos (crate::photodepth; `None`: taken as it came).
    pub photos: Option<photodepth::Params>,
}

/// Whether [`prepare`] takes the wearer out (crate::wearer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WearerOut {
    /// As the session says (orbiters_core::picture::wearer_goes).
    #[default]
    Auto,
    Keep,
    Remove,
}

impl WearerOut {
    /// Whether the wearer of the session in `dir` leaves it.
    pub fn goes(self, dir: &Path) -> bool {
        match self {
            WearerOut::Auto => orbiters_core::picture::wearer_goes(dir),
            WearerOut::Keep => false,
            WearerOut::Remove => true,
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self { width: 1920, budget: Budget::default(), validate: true, aberration: true, wearer: WearerOut::Auto, photos: Some(photodepth::Params::default()) }
    }
}

pub struct Prepared {
    pub data: Dataset,
    /// What depth validation found (`None`: not run).
    pub depth: Option<FixStats>,
    /// The aberration undone, if any: scoring passes renders through it (crate::train::score_held_out).
    pub undo: Option<Undo>,
    /// The wearer, taken out (crate::wearer): what they filled, and what was done.
    pub wearer: Option<(crate::wearer::Volume, crate::wearer::Stats)>,
    /// The wearer should have gone and nothing of them was found (or the session has no skeleton to find them by).
    pub wearer_not_found: bool,
    /// What the photos said of the recorded depth (`None`: not asked).
    pub photos: Option<photodepth::Stats>,
}

/// Loads and prepares a session; `progress` (0..1) follows the loading.
pub fn prepare(dir: &Path, options: &Options, progress: impl FnMut(f32)) -> anyhow::Result<Prepared> {
    let mut data = dataset::load_with(dir, options.width, options.budget, progress)?;
    let depth = options.validate.then(|| crate::priority::on_loading_threads(|| depthfix::mark_untrusted(&mut data, &FixParams::default())));
    // Before the aberration is undone: its realignment keeps a pixel's alpha, which says it shows the wearer.
    let goes = options.wearer.goes(dir);
    let wearer = if goes { crate::wearer::Track::read(dir).and_then(|track| crate::priority::on_loading_threads(|| crate::wearer::remove(&mut data, &track))) } else { None };
    let wearer_not_found = goes && wearer.is_none();
    let undo = if options.aberration { aberration::undo(&mut data) } else { None };
    // Last: on the photos as they are trained on, without the ones that score the result.
    let photos = options.photos.as_ref().map(|p| {
        let held_out = crate::train::held_out_views(&data, crate::train::Settings::default().hold_out_every);
        // Without any depth, from the photos alone.
        let none = data.depth_views.iter().all(|d| (0..d.depth.len()).all(|i| d.is_unknown(i)));
        crate::priority::on_loading_threads(|| if none { photodepth::make(&mut data, &held_out, MADE_FRAMES, MADE_SPACING, p) } else { photodepth::check(&mut data, &held_out, p) })
    });
    Ok(Prepared { data, depth, undo, wearer, wearer_not_found, photos })
}

impl Prepared {
    /// Lines for the log: what loading kept and left out, what validation found, what was undone.
    pub fn describe(&self) -> Vec<String> {
        let l = &self.data.loaded;
        let mut out = vec![format!(
            "{} of {} keyframes at {}×{} ({} over the memory budget, {} unreadable or of another size), {} of {} depth frames ({} over the budget, {} unreadable)",
            self.data.views.len(),
            l.keyframes,
            self.data.width,
            self.data.height,
            l.keyframes_over_budget,
            l.keyframes_skipped,
            self.data.depth_views.len(),
            l.depth_frames,
            l.depth_frames_over_budget,
            l.depth_frames_skipped
        )];
        if let Some(f) = &self.data.faces {
            out.push(format!(
                "{} of the capture rig's {} faces at {} ({} over the budget, {} unreadable or too small)",
                f.views.len(),
                l.faces + l.faces_over_budget,
                f.sizes.iter().map(|s| format!("{}×{}", s.width, s.height)).collect::<Vec<_>>().join(", "),
                l.faces_over_budget,
                l.faces_skipped
            ));
        }
        if l.faces_vignette > 0 {
            out.push(format!("the world's vignette, {} % at the frame's corners, undone in the rig's faces", l.faces_vignette));
        }
        if l.keyframes_blown + l.faces_blown > 0 {
            out.push(format!("left out as blown to white: {} keyframes, {} rig faces", l.keyframes_blown, l.faces_blown));
        }
        if let Some(p) = &l.first_problem {
            out.push(format!("first unreadable keyframe: {p}"));
        }
        if let Some(f) = self.depth.as_ref().filter(|f| f.blind_votes > 0) {
            out.push(format!(
                "nothing there looking more than 10° down: {} of {} known samples ({:.1} %){}",
                f.blind_below,
                f.blind_votes,
                f.blind_share() * 100.0,
                if f.blind_world { ": the world draws its surfaces without depth (its zeros stay sky: a backdrop from the camera's path)" } else { "" }
            ));
        }
        if let Some(f) = &self.depth {
            out.push(format!(
                "depth validation: {} of {} samples unknown ({} marked by the decoder); \"never reads\" rule {}: {} of {} tile positions never read ({} of their samples kept as sky); {} misread tiles, {} impossibly near samples",
                f.unknown_samples,
                f.samples,
                f.decoder_unknown,
                if f.never_read_rule { "on" } else { "off (this session's depth files mark what was not read)" },
                f.dead_tiles,
                f.tiles,
                f.sky_samples,
                f.misread_tiles,
                f.near_samples
            ));
        }
        if let Some(s) = self.photos.as_ref().filter(|s| s.samples > 0) {
            if s.made > 0 {
                out.push(format!("no depth recorded: {} depth frames made from the photos", s.made));
            }
            out.push(format!(
                "depth against the photos: {} of {} samples judged, {} right, {} moved nearer ({} of them plain), left out: {} among those ({} of them right), {} that other frames look through, {:.2} s",
                s.judged, s.samples, s.right, s.moved, s.between, s.dropped, s.right_dropped, s.seen_through, s.seconds
            ));
            if s.one_sided + s.two_sided > 0 {
                out.push(format!(
                    "seen from behind: {} points not shown, {} shown; what {} views see through them is left out, {:.1} keyframes' worth",
                    s.one_sided, s.two_sided, s.views_through, s.frames_through
                ));
            }
        }
        if let Some((_, s)) = &self.wearer {
            out.push(format!(
                "the wearer left: {} of {} depth hits on them, {:.1} % of the pixels of {} of {} views, {} voxels in {} still stretches, floor at {:?}",
                s.depth_samples,
                s.depth_hits,
                s.pixel_share * 100.0,
                s.views,
                s.views_total,
                s.voxels,
                s.slices,
                s.floor
            ));
        } else if self.wearer_not_found {
            out.push("the wearer should have left, and nothing of them was found".into());
        }
        if let Some(u) = &self.undo {
            out.push(format!("chromatic aberration (intensity {:.3}) undone in {} keyframes", u.intensity, self.data.views.len()));
        }
        out
    }

    /// Why a session gives no Gaussians to start from: no depth frames at all, or none that could be read.
    pub fn nothing_to_seed(&self) -> String {
        let d = &self.data;
        // Samples the frames carry that are not unknown.
        let known: usize = d.depth_views.iter().map(|v| (0..v.depth.len()).filter(|&i| !v.is_unknown(i)).count()).sum();
        if d.loaded.depth_frames == 0 {
            "This session has no depth frames to start from: record with the capture kit's depth frames on.".into()
        } else if d.depth_views.is_empty() {
            format!("None of this session's {} depth frames could be read (missing or damaged files).", d.loaded.depth_frames)
        } else if known == 0 {
            format!(
                "Every depth sample of this session's {} depth frames is unknown: the world's post-processing (chromatic aberration, bloom) breaks the depth symbols. Turn it down in the world, or capture in another one.",
                d.depth_views.len()
            )
        } else {
            format!("This session's {} depth frames give nothing to start from (no sample over the scene).", d.depth_views.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::fixture;
    use orbiters_contracts::depth::{DepthLayout, UNKNOWN};

    fn options() -> Options {
        Options { width: 640, budget: Budget::UNLIMITED, ..Default::default() }
    }

    /// The checkpoint's key takes this answer: a choice changed since a pause cannot go on from what it trained.
    #[test]
    fn whether_the_wearer_goes_follows_the_session_and_the_lab() {
        let s = fixture::session("wearer-goes", 64, 36, 2, &[]);
        assert!(!WearerOut::Auto.goes(&s.dir) && !WearerOut::Keep.goes(&s.dir) && WearerOut::Remove.goes(&s.dir));
        orbiters_core::picture::WearerChoice { take_out: true }.save(&s.dir).unwrap();
        assert!(WearerOut::Auto.goes(&s.dir) && !WearerOut::Keep.goes(&s.dir));
    }

    /// A session whose every depth sample the decoder could not read says so (it used to be told to record depth
    /// frames, which it had); a session without depth frames is told that.
    #[test]
    fn a_session_with_nothing_to_seed_says_why() {
        let (w, h) = (640u32, 360u32);
        let (gw, gh) = DepthLayout::new(w, h).expect("layout").grid_size();
        let s = fixture::session("all-unknown", w, h, 3, &vec![Some(vec![UNKNOWN; (gw * gh) as usize]); 25]);
        let p = prepare(&s.dir, &options(), |_| {}).expect("prepare");
        assert_eq!(p.data.depth_views.len(), 25);
        assert!(p.depth.as_ref().is_some_and(|f| !f.never_read_rule && f.unknown_samples == f.samples));
        assert!(crate::init::from_depth(&p.data, 1000, &[], |_| {}).is_empty());
        assert!(p.nothing_to_seed().contains("Every depth sample"), "{}", p.nothing_to_seed());
        let none = fixture::session("no-depth", w, h, 3, &[]);
        let p = prepare(&none.dir, &options(), |_| {}).expect("prepare");
        assert!(p.nothing_to_seed().contains("no depth frames"), "{}", p.nothing_to_seed());
        assert!(p.undo.is_none(), "random colours show no aberration");
        assert!(p.describe()[0].starts_with("3 of 3 keyframes at 640×360"), "{:?}", p.describe());
    }
}
