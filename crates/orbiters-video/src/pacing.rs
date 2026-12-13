use orbiters_core::video::{VideoFps, MAX_SOURCE_FPS};

/// Decision returned by [`FramePacer::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PacedStep {
    /// Fixed-rate mode (`30` / `60` fps): submit the current frame immediately with known fixed duration.
    Immediate { pts_100ns: i64, duration_100ns: i64 },
    /// Variable-rate mode (`Source`): a new frame arrived at `new_pending_pts`. If `emit_prev` is `Some((pts, dur))`,
    /// submit the previously buffered frame with `dur = new_pending_pts - pts`, then replace the buffer with the new frame.
    Advance { emit_prev: Option<(i64, i64)>, new_pending_pts: i64 },
}

/// Frame pacer supporting both fixed frame rates (30 / 60 fps) and variable-rate `VideoFps::Source`
/// (follows source frame arrivals up to [`MAX_SOURCE_FPS`] = 120 fps, emitting a 250 ms heartbeat on static scenes).
///
/// In `Source` mode, each frame's duration is computed from the NEXT emitted timestamp (`next_pts - this_pts`),
/// never from the interval before it, and the final frame is capped at stop time via [`FramePacer::flush_final`].
pub(crate) struct FramePacer {
    mode: VideoFps,
    epoch_ns: u64,
    next_slot: u64,
    last_emit_ns: Option<u64>,
    pending_pts_100ns: Option<i64>,
}

impl FramePacer {
    const MIN_SOURCE_GAP_NS: u64 = 1_000_000_000 / MAX_SOURCE_FPS as u64; // 8.333 ms (120 fps cap)
    const MAX_SOURCE_GAP_NS: u64 = 250_000_000; // 4 fps heartbeat floor when static/minimized
    const MIN_FINAL_DUR_100NS: i64 = 10_000; // 1 ms floor for a valid Media Foundation sample duration

    pub(crate) fn new(mode: VideoFps, epoch_ns: u64) -> Self {
        Self { mode, epoch_ns, next_slot: 0, last_emit_ns: None, pending_pts_100ns: None }
    }

    /// Evaluates whether a frame should be captured/emitted at `now_ns`.
    /// `new_source_frame` indicates a genuinely fresh frame delivered by Spout/WGC on this poll.
    pub(crate) fn step(&mut self, now_ns: u64, new_source_frame: bool) -> Option<PacedStep> {
        match self.mode {
            VideoFps::Fps30 | VideoFps::Fps60 => {
                let fps = u64::from(self.mode.as_u32());
                let slot = now_ns.saturating_sub(self.epoch_ns) * fps / 1_000_000_000;
                if slot < self.next_slot {
                    return None;
                }
                self.next_slot = slot + 1;
                let pts = (slot * 10_000_000 / fps) as i64;
                let duration = (self.next_slot * 10_000_000 / fps) as i64 - pts;
                Some(PacedStep::Immediate { pts_100ns: pts, duration_100ns: duration })
            }
            VideoFps::Source => {
                let Some(prev_ns) = self.last_emit_ns else {
                    if !new_source_frame && now_ns.saturating_sub(self.epoch_ns) < Self::MAX_SOURCE_GAP_NS {
                        return None;
                    }
                    let pts = (now_ns.saturating_sub(self.epoch_ns) / 100) as i64;
                    self.last_emit_ns = Some(now_ns);
                    self.pending_pts_100ns = Some(pts);
                    return Some(PacedStep::Advance { emit_prev: None, new_pending_pts: pts });
                };
                let elapsed = now_ns.saturating_sub(prev_ns);
                if new_source_frame {
                    if elapsed < Self::MIN_SOURCE_GAP_NS {
                        return None;
                    }
                } else if elapsed < Self::MAX_SOURCE_GAP_NS {
                    return None;
                }
                let prev_pts = self.pending_pts_100ns.unwrap_or(0);
                let raw_pts = (now_ns.saturating_sub(self.epoch_ns) / 100) as i64;
                let pts = raw_pts.max(prev_pts + 1);
                let prev_dur = (pts - prev_pts).max(1);
                self.last_emit_ns = Some(now_ns);
                self.pending_pts_100ns = Some(pts);
                Some(PacedStep::Advance { emit_prev: Some((prev_pts, prev_dur)), new_pending_pts: pts })
            }
        }
    }

    /// Flushes the final buffered frame in `Source` mode, capping its duration at `stop_now_ns`
    /// (never extending past stop by a full heartbeat interval).
    pub(crate) fn flush_final(&mut self, stop_now_ns: u64) -> Option<(i64, i64)> {
        let prev_pts = self.pending_pts_100ns.take()?;
        let stop_pts = (stop_now_ns.saturating_sub(self.epoch_ns) / 100) as i64;
        let max_dur = (Self::MAX_SOURCE_GAP_NS / 100) as i64;
        let dur = (stop_pts - prev_pts).clamp(Self::MIN_FINAL_DUR_100NS, max_dur);
        Some((prev_pts, dur))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_fps_pacer_caps_at_120fps_handles_variable_rates_and_emits_static_heartbeats() {
        let epoch = 1_000_000_000u64;
        let mut p = FramePacer::new(VideoFps::Source, epoch);
        let mut emitted = Vec::new();
        // 1) Exact reviewer edge case: PTS 0 ms, 250 ms (heartbeat), 260 ms (fresh frame), stop at 265 ms!
        assert!(matches!(p.step(epoch, true), Some(PacedStep::Advance { emit_prev: None, new_pending_pts: 0 })));
        if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p.step(epoch + 250_000_000, false) {
            emitted.push(e);
        }
        if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p.step(epoch + 260_000_000, true) {
            emitted.push(e);
        }
        if let Some(final_e) = p.flush_final(epoch + 265_000_000) {
            emitted.push(final_e);
        }
        assert_eq!(
            emitted,
            vec![(0, 2_500_000), (2_500_000, 100_000), (2_600_000, 50_000)],
            "each frame's duration must match next PTS and final frame must cap at stop"
        );

        // 2) 5-minute simulated timeline with 90 -> 45 -> 144 Hz, static pauses, and stop 5 ms after a heartbeat.
        let mut p5 = FramePacer::new(VideoFps::Source, epoch);
        let mut samples: Vec<(i64, i64)> = Vec::new();
        let mut t_ns = epoch;
        let mut push_segment = |duration_s: u64, hz: u64| {
            let end_ns = t_ns + duration_s * 1_000_000_000;
            if hz == 0 {
                // Static pause polled every 10 ms with fresh=false.
                while t_ns < end_ns {
                    if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p5.step(t_ns, false) {
                        samples.push(e);
                    }
                    t_ns += 10_000_000;
                }
            } else {
                let step_ns = 1_000_000_000 / hz;
                while t_ns < end_ns {
                    if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p5.step(t_ns, true) {
                        samples.push(e);
                    }
                    t_ns += step_ns;
                }
            }
        };
        push_segment(60, 90);
        push_segment(60, 45);
        push_segment(60, 144); // capped <= 120 fps
        push_segment(60, 0); // 4 fps static heartbeats
        push_segment(60, 60);
        // Stop 5 ms after the last emitted timestamp.
        let stop_ns = t_ns + 5_000_000;
        if let Some(last) = p5.flush_final(stop_ns) {
            samples.push(last);
        }
        // Every adjacent pair must satisfy pts_i + dur_i == pts_{i+1} with zero gaps or overlaps!
        for win in samples.windows(2) {
            assert_eq!(win[0].0 + win[0].1, win[1].0, "duration must equal delta to next PTS: {win:?}");
            assert!(win[0].1 > 0);
        }
        let total_s = samples.last().map(|(pts, dur)| (*pts + *dur) as f64 / 10_000_000.0).unwrap();
        assert!((total_s - 300.0).abs() < 0.2, "5-minute timeline duration drifted: {total_s:.3}s");
        // Check 144 Hz segment (120..180 s) stayed capped <= 120 fps and static segment (180..240 s) stayed ~4 fps!
        let seg_144 = samples.iter().filter(|(pts, _)| *pts >= 1_200_000_000 && *pts < 1_800_000_000).count();
        let seg_static = samples.iter().filter(|(pts, _)| *pts >= 1_800_000_000 && *pts < 2_400_000_000).count();
        assert!(seg_144 <= 60 * 120 + 2 && seg_144 >= 60 * 65, "144Hz segment capped cleanly: {seg_144}");
        assert!((235..=245).contains(&seg_static), "60s static segment must emit ~240 heartbeats, got {seg_static}");
    }
}
