//! What the fireworks in the headset are drawn with, whichever they are: a graphics device of its own, and one overlay before the eyes that
//! has each eye's picture for where the head will be. For a thread of its own: what menus close with (`closing_fireworks`) and the New Year's
//! thanks (`new_year_thanks`).

use super::worlds::interop::{OverlaySide, RenderSide};
use super::worlds::{pacing::prediction, render};
use super::worn::drawn::{Board, Headset};
use super::worn::seen;
use super::worn::view::{Pane, Thrift, Took};
use anyhow::Context as _;
use eframe::wgpu;
use orbiters_character::glam::Vec3;
use orbiters_character::wear::Pose;
use orbiters_core::app_log::fault;
use orbiters_fireworks::{Engine, Eye, Targets};
use orbiters_openvr::{self as vr, Matrix34};
use std::time::{Duration, Instant};

/// Where the sheet stands that both eyes' pictures are on, before them, metres: about where the menu was.
const SHEET_AHEAD: f32 = 0.7;
/// The picture reaches this much farther than the eye sees, tangents: a head that turns fast sees it from beside where it was drawn for.
const BEYOND: f32 = 0.05;
/// Sparks are soft: finer than this, pixels a tangent, they gain nothing.
pub(super) const FINEST: f32 = 760.0;
/// Sizes go by this many pixels.
const STEP: u32 = 64;
/// Its overlay has so many pictures at most, 22 MB each at their largest and for some seconds: beside a game at half the headset's rate five were
/// 48 pictures a second at 72 Hz, seven are all 72.
const PICTURES: usize = 8;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub(super) const GONE: &str = "SteamVR is gone"; // i18n: not shown (the log)
const OVERLAY_ERROR: &str = "SteamVR overlay error"; // i18n: not shown (the log)

/// SteamVR, for the thread.
pub(super) struct Link {
    pub(super) overlays: vr::OverlaySource,
    pub(super) poses: vr::HeadPoseSource,
}

/// Where a head looks, level.
pub(super) fn ahead_of(head: &Matrix34) -> [f32; 3] {
    let look = head.m.map(|row| -row[2]);
    let level = look[0].hypot(look[2]);
    if level > 0.05 { [look[0] / level, 0.0, look[2] / level] } else { [0.0, 0.0, -1.0] }
}

/// Another draw of the same fireworks each time.
pub(super) fn chance() -> u32 {
    (orbiters_core::clock::now_ns() as u32 / 101).wrapping_mul(2_654_435_761) >> 8
}

/// The end of a thread that was told to end. (A graphics driver that hangs, or a program still being made, must not hold the overlay's loop: its end is
/// its own then.)
pub(super) fn let_go(thread: std::thread::JoinHandle<()>) {
    let since = Instant::now();
    while !thread.is_finished() && since.elapsed() < Duration::from_millis(500) {
        std::thread::sleep(Duration::from_millis(2));
    }
    if thread.is_finished() {
        let _ = thread.join();
    }
}

pub(super) struct Stage3d {
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) engine: Engine,
    pub(super) render: RenderSide,
    pub(super) overlay_side: OverlaySide,
    pub(super) board: Board,
    targets: Targets,
    /// Both eyes' picture, drawn before SteamVR's copy of it is written.
    sheet: Option<(wgpu::Texture, wgpu::TextureView)>,
    pub(super) thrift: Thrift,
    ready: f64,
    /// How often there was no picture free to draw into, and SteamVR's count of its frames as it was told last.
    waited: u32,
    frame: Option<u32>,
    pub(super) poses: Box<[vr::Pose; vr::MAX_DEVICES]>,
}

impl Stage3d {
    /// `key`: SteamVR's for its overlay.
    pub(super) fn new(s: &Link, luid: Option<u64>, key: &str, order: u32) -> anyhow::Result<Self> {
        // (Before what else the ordinary queues ask of the card, as the avatar's: a picture that comes late is a hitch before the eyes.)
        wgpu::hal::dx12::next_queue_first();
        let (adapter, device, queue) = render::device(luid)?;
        let luid = render::adapter_luid(&adapter).ok_or_else(|| fault("the headset's adapter", None, "the headset's adapter"))?; // i18n: not shown (the log)
        let engine = Engine::new(&device, &queue, &[(FORMAT, 1)]);
        let (render, overlay_side) = (RenderSide::new(&device)?, OverlaySide::new(luid)?);
        let mut board = s.overlays.with(|o| Board::new(o, key, "Orbiters", order)).ok_or_else(|| fault(GONE, None, GONE))??;
        board.at_most(PICTURES);
        Ok(Self {
            device,
            queue,
            engine,
            render,
            overlay_side,
            board,
            targets: Targets::default(),
            sheet: None,
            thrift: Thrift::default(),
            ready: 0.004,
            waited: 0,
            frame: None,
            poses: Box::new([vr::Pose::default(); vr::MAX_DEVICES]),
        })
    }

    /// One picture for both eyes, `draw`n into a target of that size. `finest`: pixels a tangent, more would gain it nothing. False: there was none free to
    /// draw into.
    pub(super) fn picture(&mut self, s: &Link, headset: &Headset, finest: f32, draw: impl FnOnce(&Engine, &mut wgpu::CommandEncoder, &mut Targets, &[Eye], &wgpu::TextureView, [u32; 2])) -> anyhow::Result<bool> {
        let began = Instant::now();
        let timing = s.overlays.frame_timing();
        let frame = timing.map(|t| t.frame_index);
        self.frame = frame;
        let since = s.poses.time_since_vsync().unwrap_or(0.0);
        if !s.poses.poses_at(prediction(self.ready, 0.0, headset.hz, since, headset.photons, 0.0), &mut self.poses) {
            return Err(fault(GONE, None, GONE));
        }
        let Some(head) = self.poses.first().filter(|p| p.pose_is_valid).map(|p| seen::pose(&p.device_to_absolute)) else { return Ok(false) };
        self.board.tidy(frame, began);
        let pane = Pane { at: head.flipped().of(Pose { at: Vec3::Z * SHEET_AHEAD, ..Pose::HERE }) };
        let at = headset.eyes.map(|e| head.of(e.at).flipped().at);
        let parts = headset.eyes.map(|e| {
            let [l, r, d, u] = e.sides;
            Some([l - BEYOND, r + BEYOND, d - BEYOND, u + BEYOND])
        });
        let per_metre = headset.fine.min(finest) * self.thrift.fine() / SHEET_AHEAD;
        let Some((start, need)) = pane.takes(at, parts, per_metre, STEP) else { return Ok(false) };
        self.board.made_for(self.thrift.fine());
        let size = self.board.sized(need, began);
        let Some(slot) = self.board.free(&self.device, &self.render, frame, began)? else {
            self.waited += 1;
            return Ok(false);
        };
        let (sides, middle, wide) = pane.sides(at, start, size, per_metre);
        // The sheet's axes, as SteamVR has them.
        let turned = seen::matrix(pane.at.flipped());
        let axis = |k: usize| [0, 1, 2].map(|row| turned.m[row][k]);
        let eyes = [0, 1].map(|n| {
            let [l, r, d, _] = sides[n];
            Eye {
                rect: [n as u32 * size[0], 0, size[0], size[1]],
                at: Pose { at: at[n], ..Pose::HERE }.flipped().at.to_array(),
                right: axis(0),
                up: axis(1),
                ahead: axis(2).map(|v| -v),
                left: l,
                low: d,
                per: size[0] as f32 / (r - l).max(0.01),
            }
        });
        let both = [2 * size[0], size[1]];
        let extent = wgpu::Extent3d { width: both[0], height: both[1], depth_or_array_layers: 1 };
        if self.sheet.as_ref().is_none_or(|(t, _)| t.size() != extent) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("new year"), // i18n: not shown (a GPU debug label)
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.sheet = Some((texture, view));
        }
        let Some((sheet, view)) = self.sheet.as_ref() else { return Ok(false) };
        let mut enc = self.device.create_command_encoder(&Default::default());
        draw(&self.engine, &mut enc, &mut self.targets, &eyes, view, both);
        enc.copy_texture_to_texture(sheet.as_image_copy(), self.board.picture(slot).as_image_copy(), extent);
        self.queue.submit([enc.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("the card")?; // i18n: not shown (the log)
        let took = began.elapsed().as_secs_f64();
        let shown = s.overlays.with(|o| -> Result<(), i32> {
            self.board.show(o, slot, &mut self.overlay_side, frame, began)?;
            self.board.place(o, middle, wide)?;
            self.board.set(o, 1.0);
            Ok(())
        });
        match shown {
            None => return Err(fault(GONE, None, GONE)),
            Some(Ok(())) => {}
            Some(Err(code)) => return Err(fault(OVERLAY_ERROR, Some(code as i64), OVERLAY_ERROR)),
        }
        self.ready += (took - self.ready) * 0.1;
        let dropped = timing.is_some_and(|t| t.num_dropped_frames > 0);
        self.thrift.took(Took { card: took, own: took, whole: took, frame: 1.0 / f64::from(headset.hz.max(1.0)), size, dropped }, began);
        Ok(true)
    }

    /// How often no picture was free so far, and SteamVR's count of its frames: for the log's line, before and after.
    pub(super) fn counts(&self) -> (u32, Option<u32>) {
        (self.waited, self.frame)
    }

    /// What [`Self::counts`] came to since `before`, in words.
    pub(super) fn since(&self, before: (u32, Option<u32>)) -> String {
        let frames = self.frame.zip(before.1).map_or(0, |(now, then)| now.wrapping_sub(then));
        format!("{} times none free, {frames} frames by SteamVR's count", self.waited - before.0) // i18n: not shown (a log's line)
    }

    pub(super) fn hide(&mut self, s: &Link) {
        let frame = s.overlays.frame_timing().map(|t| t.frame_index);
        let _ = s.overlays.with(|o| self.board.set(o, 0.0));
        self.board.leave(frame, Instant::now());
    }

    /// Its overlay is SteamVR's no more.
    pub(super) fn end(mut self, s: &Link) {
        let _ = s.overlays.with(|o| self.board.destroy(o));
        // SteamVR may be reading the last picture still; and the pictures go before the context they are destroyed by is flushed.
        std::thread::sleep(super::worn::drawn::KEPT_FOR);
        self.board.clear();
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.overlay_side.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::floating::screen::stand_in::ONE_TEST;
    use orbiters_core::locks::*;

    /// SteamVR counts the game's frames: beside a game at half the headset's 72 Hz they stood still every third picture (145 in three seconds, as
    /// the owner's log had it), and beside one at a third they still move more often than not.
    #[test]
    fn a_slow_game_does_not_make_them_stand_still() {
        let _one = ONE_TEST.locked();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
        // (No graphics card here.)
        let Ok(mut it) = Stage3d::new(&link, None, "test.slow-game", 12) else { return };
        let mut start = Instant::now();
        for (every, least) in [(1, 216), (2, 214), (3, 160)] {
            it.board.sized([64, 64], start);
            let mut pictures = 0;
            for n in 0..216u32 {
                let (now, frame) = (start + Duration::from_secs_f64(f64::from(n) / 72.0), Some(1000 * every + n / every));
                if let Some(k) = it.board.free(&it.device, &it.render, frame, now).unwrap() {
                    link.overlays.with(|o| it.board.show(o, k, &mut it.overlay_side, frame, now)).unwrap().unwrap();
                    pictures += 1;
                }
            }
            assert!(pictures >= least, "a game at 1/{every}: {pictures} pictures of 216");
            start += Duration::from_secs(10);
        }
        it.end(&link);
    }
}
