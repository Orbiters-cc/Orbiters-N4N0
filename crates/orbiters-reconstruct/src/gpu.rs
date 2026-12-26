//! The splatting kernels on the GPU (wgpu: Direct3D 12 or Vulkan on Windows, Vulkan on Linux, Metal on a Mac) and the
//! buffers they work on. One forward + backward + Adam step per call. Training steps are pipelined: the host never
//! waits for a step, the sort is sized from intersection counts read back a few steps later and dispatched over the
//! count the GPU wrote itself. Images and parameters are read back only when asked. A step's small parameter blocks live in buffers it
//! rewrites and its bind groups are kept while their buffers live, so a step creates neither.
//!
//! GPU errors come back as errors: every readback and step checks for one (a training device keeps the first, so a
//! run stops at it), and a renderer on someone else's device catches its own in error scopes instead of reaching that
//! device's handler. On Metal this covers what wgpu validates only: wgpu-hal 30 does not read a command buffer's status,
//! so one the system stopped goes unheard. A single dispatch of 26 s ran to its end on an M3 (measured),
//! far past the longest pass here, and [`Gpu::free_memory`] keeps runs within Metal's
//! recommended working set.

use crate::camera::Camera;
use crate::cpu;
pub use crate::dof::DepthOfField;
use crate::gaussians::{Gaussians, Seen, PACKED, SEEN_IN};
use anyhow::{anyhow, bail, Context as _};
use orbiters_i18n::tr;
use bytemuck::{Pod, Zeroable};
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use wgpu::util::DeviceExt;

mod apple_kernels;
mod order;

const GRAD2D: usize = 10;
/// [`Gpu::birth_stats`]: colour steps record each Gaussian's positional gradient and blended colour error, depth steps
/// its distance from the measured surface (shaders/param_grads.wgsl).
pub const BIRTH_STATS_COLOR: u32 = 1;
pub const BIRTH_STATS_DEPTH: u32 = 2;
const FAR: f32 = 1000.0;
/// Readbacks of intersection counts in flight: the host runs at most this many steps ahead of the GPU.
const RING: usize = 3;

/// How the backward pass adds up each Gaussian's gradients over the pixels of a tile. WGSL has no float atomics, so
/// the portable way is a compare-and-swap loop on the float's bits; native atomic adds are several times faster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientSums {
    /// Native f32 atomic adds (Vulkan with VK_EXT_shader_atomic_float, Metal).
    Float,
    /// 64-bit fixed point (units of 2⁻⁴⁰) with native i64 atomic adds (Vulkan with VK_KHR_shader_atomic_int64,
    /// D3D12 with Shader Model 6.6 through DXC). The sums do not depend on the order of the adds.
    FixedPoint,
    /// f32 adds as compare-and-swap loops (any device with subgroups).
    CompareAndSwap,
}

impl GradientSums {
    pub const ALL: [Self; 3] = [Self::Float, Self::FixedPoint, Self::CompareAndSwap];

    /// The fastest one `features` allow.
    pub fn best(features: wgpu::Features) -> Self {
        Self::ALL.into_iter().find(|s| features.contains(s.features())).unwrap_or(Self::CompareAndSwap)
    }

    /// Device features it needs.
    pub fn features(self) -> wgpu::Features {
        match self {
            Self::Float => wgpu::Features::SHADER_FLOAT32_ATOMIC,
            Self::FixedPoint => wgpu::Features::SHADER_INT64 | wgpu::Features::SHADER_INT64_ATOMIC_ALL_OPS,
            Self::CompareAndSwap => wgpu::Features::empty(),
        }
    }

    /// Bytes of one gradient slot.
    fn slot_bytes(self) -> u64 {
        if self == Self::FixedPoint {
            8
        } else {
            4
        }
    }

    /// WGSL of the backward's gradient buffer and `add`, and of the projection backward's `grad`.
    fn sources(self) -> (&'static str, &'static str) {
        match self {
            Self::Float => (include_str!("shaders/sums_float.wgsl"), include_str!("shaders/sums_read_float.wgsl")),
            Self::FixedPoint => (include_str!("shaders/sums_fixed.wgsl"), include_str!("shaders/sums_read_fixed.wgsl")),
            Self::CompareAndSwap => (include_str!("shaders/sums_cas.wgsl"), include_str!("shaders/sums_read_float.wgsl")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Float => "f32 atomics",
            Self::FixedPoint => "64-bit fixed-point atomics",
            Self::CompareAndSwap => "compare-and-swap sums",
        }
    }
}

/// Choices for a training device; [`Gpu::new`] takes the defaults.
#[derive(Clone, Copy, Debug, Default)]
pub struct DeviceOptions {
    /// Gradient sums to use (`None`: the fastest the adapter has). One the adapter lacks is an error.
    pub sums: Option<GradientSums>,
    /// Time every pass with GPU timestamps ([`Gpu::profiler`]), when the adapter can.
    pub profile: bool,
    /// The integrated GPU (by its device type: Windows' power preference may hand back the graphics card) instead of
    /// the fastest one.
    pub low_power: bool,
    /// Vulkan: the device's queue at LOW global priority (`VK_KHR_global_priority`), meant for work that should give way
    /// to interactive applications: training while VRChat runs. Where the device cannot, it trains at normal priority.
    pub low_priority: bool,
    /// Tests: the backward adds its sums as a subgroup of this many lanes would, and never with the 32-lane transposed
    /// sums (0: as the device runs). Lets a 32-lane GPU check the paths 4-, 8- and 16-lane devices take.
    pub sum_lanes: u32,
}

/// The variance the confidence control's blur adds at full amount (pixels²; shaders/common.wgsl's CONFIDENCE_BLUR).
const CONFIDENCE_BLUR: f32 = 16.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
struct Frame {
    r0: [f32; 4],
    r1: [f32; 4],
    r2: [f32; 4],
    focal: [f32; 4],
    limits: [f32; 4],
    background: [f32; 4],
    size: [u32; 4],
    counts: [u32; 4],
    loss: [f32; 4],
    reg: [f32; 4],
    confidence: [f32; 4],
    far: [f32; 4],
    horizon: [f32; 4],
    dof: [f32; 4],
    probe: [f32; 4],
    lens: [f32; 4],
}

/// How a viewer shows the splats its keyframes saw weakly, rarely, from one side only or from much farther than the eye
/// is now (common.wgsl `trust`, from crate::gaussians::Seen): faded out, blurred or turned to the haze of the horizon
/// ([`FarField::horizon`]), by
/// `amount` from 0 (as trained) to 1. Only with [`Gpu::guards`]; the sky shell never changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Confidence {
    pub amount: f32,
    pub mode: ConfidenceMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConfidenceMode {
    #[default]
    Fade,
    Blur,
    Haze,
}

/// How a viewer shows what lies beyond the reach of the depth frames (crate::gaussians::Seen::beyond): as trained,
/// fogged towards `horizon` (encoded sRGB; crate::sky::horizon) as `1 − e^(−beyond / distance)`, or cropped, fading out
/// over `distance` metres. Only with [`Gpu::guards`]; the sky shell never changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FarField {
    pub mode: FarMode,
    pub distance: f32,
    pub horizon: [f32; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FarMode {
    #[default]
    Shown,
    Fog,
    Crop,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SortInfo {
    n: u32,
    blocks: u32,
    shift: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct AdamInfo {
    lr: [f32; 16],
    beta: [f32; 4],
    n: [u32; 4],
}

/// Learning rates per parameter group.
#[derive(Clone, Copy, Debug)]
pub struct LearningRates {
    pub means: f32,
    pub log_scales: f32,
    pub rotations: f32,
    pub opacity: f32,
    pub colors: f32,
}

/// Sub-view of a resident keyframe (`Gpu::keyframes[index]`) read directly by the loss kernels without CPU pixel gather
/// or upload: step pixel `(x, y)` reads `(ox + x * stride, oy + y * stride)` from the `src_width × src_height` source.
/// When `mask_full` is true, the loss mask is also read from the full-frame `(src_width, src_height)` mask.
#[derive(Clone, Copy, Debug)]
pub struct ResidentView {
    pub index: usize,
    pub ox: u32,
    pub oy: u32,
    pub stride: u32,
    pub src_width: u32,
    pub src_height: u32,
    pub mask_full: bool,
}

/// What one training step looks at: a keyframe (colour loss) or a depth frame (depth loss).
pub enum Target<'a> {
    /// Colour loss (1 − ssim)·L1 + ssim·(1 − SSIM) over the scene pixels. With `robust` > 0, pixels inside blobs that
    /// err by more than it (mean absolute error, 0–1) leave this step's loss: what no static scene explains.
    ///
    /// A pixel of `rgba` whose alpha is 0 was left out of the keyframe (crate::wearer::is_out: it showed the wearer of
    /// the capture kit) and trains nothing, as a masked one, here and in [`Gpu::score`]: the loss kernels read it off
    /// the target they already hold, so a session the wearer left needs no mask of its own per view (it took a pass
    /// over the keyframe on one core and an upload as large as the keyframe before every colour step). Every other
    /// pixel has alpha 255: whatever makes a target sets it.
    Color { rgba: &'a [u32], scene_pixels: f32, weight: f32, ssim: f32, robust: f32 },
    Depth { samples: &'a [[f32; 4]], weight: f32 },
    /// No loss (forward only).
    None,
}

/// The learning rate of each of a Gaussian's 16 parameter slots (padding slots 0: Adam leaves them).
fn rates_of(lr: LearningRates) -> [f32; 16] {
    let mut rates = [0f32; 16];
    rates[0..3].fill(lr.means);
    rates[3..6].fill(lr.log_scales);
    rates[6..10].fill(lr.rotations);
    rates[10] = lr.opacity;
    rates[11..14].fill(lr.colors);
    rates
}

/// The longest any wait for the GPU may take: what was submitted, a read-back. Windows resets a graphics card that
/// does not answer within two seconds; a wait two minutes long is a GPU or a driver that will not answer, and it ends
/// as an error naming what was waited for instead of a thread stuck for ever (night5: tests stalled for 40 minutes).
pub const GPU_WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// Waits for what was submitted to `device`, at most [`GPU_WAIT_LIMIT`]; beyond it, or on a lost device, an error that
/// says what was waited for (`what`: a technical detail beside wgpu's own words).
pub fn wait_for_gpu(device: &wgpu::Device, what: &str) -> anyhow::Result<()> {
    wait_for_gpu_within(device, what, GPU_WAIT_LIMIT)
}

/// [`wait_for_gpu`] with another limit.
pub fn wait_for_gpu_within(device: &wgpu::Device, what: &str, limit: std::time::Duration) -> anyhow::Result<()> {
    match device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(limit) }) {
        Ok(_) => Ok(()),
        Err(e) => Err(anyhow!("{}", tr!("waiting for the GPU: {error}", error = format!("{what}: {e} ({} s)", limit.as_secs())))), // i18n: not shown (a technical detail inside the translated sentence, as wgpu's own words)
    }
}

/// [`block_on`] for at most `limit`: an error naming `what` when the future has not resolved by then. (On native
/// backends wgpu's own futures are ready at once; this bounds any other.)
pub fn block_on_within<F: Future>(what: &str, limit: std::time::Duration, f: F) -> anyhow::Result<F::Output> {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let mut f = std::pin::pin!(f);
    let start = std::time::Instant::now();
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return Ok(v);
        }
        if start.elapsed() >= limit {
            bail!("{what}: not done after {} s", limit.as_secs()); // i18n: not shown (a stall of the GPU's set-up, for the log and tests)
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
}

pub fn block_on<F: Future>(f: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
}

/// At most four tests have the graphics card at a time, each until it ends: with twenty, as many as `cargo test` starts here, all of them
/// together took twice as long. Only a test's own thread waits: one it started has its test's seat.
#[cfg(test)]
pub(crate) fn take_a_seat() {
    use std::sync::{Condvar, Mutex};
    static FREE: (Mutex<usize>, Condvar) = (Mutex::new(4), Condvar::new());
    struct Seat;
    impl Drop for Seat {
        fn drop(&mut self) {
            *FREE.0.lock().unwrap() += 1;
            FREE.1.notify_one();
        }
    }
    thread_local!(static SEAT: std::cell::OnceCell<Seat> = const { std::cell::OnceCell::new() });
    // (libtest names a test's thread after the test.)
    if std::thread::current().name().is_some_and(|n| n.contains("::")) {
        SEAT.with(|seat| {
            seat.get_or_init(|| {
                *FREE.1.wait_while(FREE.0.lock().unwrap(), |free| *free == 0).unwrap() -= 1;
                Seat
            });
        });
    }
}

#[cfg(not(test))]
fn open_instance(desc: wgpu::InstanceDescriptor) -> wgpu::Instance {
    wgpu::Instance::new(desc)
}

/// The tests' graphics systems, one for each way they are opened, kept until the program ends as the app keeps its own. With one opened and
/// closed for each test, the program once ended in the Vulkan loader: 21 threads, the driver's own among them, were in it to say something
/// about an instance (which only debug builds ask for) while others came and went.
#[cfg(test)]
fn open_instance(desc: wgpu::InstanceDescriptor) -> wgpu::Instance {
    static OPEN: std::sync::Mutex<Vec<(wgpu::Backends, wgpu::InstanceFlags, wgpu::Instance)>> = std::sync::Mutex::new(Vec::new());
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, one)) = open.iter().find(|(backends, flags, _)| (*backends, *flags) == (desc.backends, desc.flags)) {
        return one.clone();
    }
    let (backends, flags) = (desc.backends, desc.flags);
    let one = wgpu::Instance::new(desc);
    open.push((backends, flags, one.clone()));
    one
}

#[derive(Clone)]
struct Kernels {
    project: wgpu::ComputePipeline,
    scan_blocks: wgpu::ComputePipeline,
    add_sums: wgpu::ComputePipeline,
    total: wgpu::ComputePipeline,
    ranges: wgpu::ComputePipeline,
    forward: wgpu::ComputePipeline,
    present: wgpu::ComputePipeline,
    present_alpha: wgpu::ComputePipeline,
    /// The sky map in place of the constant background (crate::sky::SkyMap).
    sky_composite: wgpu::ComputePipeline,
    /// Stable radix sort sized on the GPU, three dispatches a pass (shaders/sort_viewer.wgsl).
    sort_blocks_count: wgpu::ComputePipeline,
    sort_blocks_scan: wgpu::ComputePipeline,
    sort_blocks_scatter: wgpu::ComputePipeline,
    /// A viewer's large splats: their tiles counted and their entries written by whole workgroups (shaders/project_split.wgsl's
    /// `project_big`, duplicate_split.wgsl), as a training device has done since its projection split them off.
    big_count: wgpu::ComputePipeline,
    big_duplicate: wgpu::ComputePipeline,
    big_duplicate_rest: wgpu::ComputePipeline,
    /// A viewer's forward pass that writes the picture itself, the sky map and the background under it (shaders/raster_present.wgsl): no
    /// colour buffer, no sky or present pass after it.
    forward_present: wgpu::ComputePipeline,
    forward_present_alpha: wgpu::ComputePipeline,
    /// The same for the tiles whose lists are long, four groups of pixels to a tile, after it (`forward_present_long`): on a device that
    /// allows workgroups of 1024 (the 3D pictures' device asks for the adapter's limits); without, forward_present draws every tile.
    forward_present_long: Option<wgpu::ComputePipeline>,
    forward_present_long_alpha: Option<wgpu::ComputePipeline>,
    /// Only on a training device (the backward pass needs subgroup operations).
    training: Option<Training>,
}

/// A training device's kernels. Its steps take their own paths: large Gaussians split off the projection and the tile
/// entries (shaders/project_split.wgsl, duplicate_split.wgsl), the backward with two pixels a thread on 16×16 tiles (raster_backward_blocks.wgsl), depth
/// steps on 8×8 tiles, and the projection backward fused with Adam (project_backward_adam.wgsl).
/// Training-only 4-pass 8-bit WLMS subgroup radix sort pipelines (shaders/sort_train.wgsl).
#[derive(Clone)]
struct SortTrain {
    count: wgpu::ComputePipeline,
    scan_hist_digits: wgpu::ComputePipeline,
    scan_digits: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
}

/// Training pipelines: gradient sums (f32 atomics, fixed-point, or CAS), raster backward, loss, Adam, relocation,
/// visibility, 3D filter, sky learning, two-stage cull/project/duplicate, and optional 8-bit subgroup radix sort.
#[derive(Clone)]
struct Training {
    sums: GradientSums,
    sort_train: Option<SortTrain>,
    masked: Option<apple_kernels::MaskedRaster>,
    /// One pixel a thread (16×16 reference and 8×8 specialised 2-warp kernels) and two pixels a thread on 16×16 tiles.
    backward: wgpu::ComputePipeline,
    backward_blocks: wgpu::ComputePipeline,
    backward_blocks_color: wgpu::ComputePipeline,
    backward8_color: wgpu::ComputePipeline,
    backward8_depth: wgpu::ComputePipeline,
    backward8_depth_stats: wgpu::ComputePipeline,
    loss_color: wgpu::ComputePipeline,
    ssim_partials: wgpu::ComputePipeline,
    ssim_gradient: wgpu::ComputePipeline,
    robust_residual: wgpu::ComputePipeline,
    robust_inliers: wgpu::ComputePipeline,
    depth_loss: wgpu::ComputePipeline,
    /// The parameter gradients alone (tests: [`Gpu::read_grads`]), dense Adam, indirect visible-only lazy Adam, and lazy flush.
    project_backward: wgpu::ComputePipeline,
    project_backward_adam: wgpu::ComputePipeline,
    project_backward_adam_lazy: wgpu::ComputePipeline,
    adam_flush: wgpu::ComputePipeline,
    total_with_vis: wgpu::ComputePipeline,
    relocate_classify: wgpu::ComputePipeline,
    relocate_adjust: wgpu::ComputePipeline,
    relocate_copy: wgpu::ComputePipeline,
    relocate_spawn: wgpu::ComputePipeline,
    reorder: wgpu::ComputePipeline,
    squared_error: wgpu::ComputePipeline,
    /// The largest weights (the PLY's seen statistics), and whether they reach a threshold (fading).
    visibility: wgpu::ComputePipeline,
    visibility_over: wgpu::ComputePipeline,
    /// The summed weights of a view ([`Gpu::contribution`]), and their fold into the run's.
    contribution: wgpu::ComputePipeline,
    contribution_fold: wgpu::ComputePipeline,
    filter_3d: wgpu::ComputePipeline,
    seen: wgpu::ComputePipeline,
    sky_gradient: wgpu::ComputePipeline,
    sky_adam: wgpu::ComputePipeline,
    sky_adam_dirty: wgpu::ComputePipeline,
    project_cull: wgpu::ComputePipeline,
    project_cull_lazy: wgpu::ComputePipeline,
    prep_cand: wgpu::ComputePipeline,
    project: wgpu::ComputePipeline,
    project_lazy: wgpu::ComputePipeline,
    duplicate_visible: wgpu::ComputePipeline,
    duplicate_big: wgpu::ComputePipeline,
    /// Depth steps on 8×8 tiles.
    project_cull8: wgpu::ComputePipeline,
    project_cull_lazy8: wgpu::ComputePipeline,
    project8: wgpu::ComputePipeline,
    project_lazy8: wgpu::ComputePipeline,
    project_big8: wgpu::ComputePipeline,
    duplicate_visible8: wgpu::ComputePipeline,
    duplicate_big8: wgpu::ComputePipeline,
    forward8: wgpu::ComputePipeline,
    backward8: wgpu::ComputePipeline,
    /// The forward with its loop nested (shaders/raster_forward_nested.wgsl), on 16×16 and 8×8 tiles ([`Gpu::nested_forward`]),
    /// plus a depth-only variant (load_depth, no RGB) on 8×8 tiles off D3D12.
    forward_nested: wgpu::ComputePipeline,
    forward_nested8: wgpu::ComputePipeline,
    forward_nested_depth8: Option<wgpu::ComputePipeline>,
    /// The nested forward for colour steps, which walks no pixel the loss leaves out (not on Direct3D 12, whose forward is flat).
    forward_scene: Option<wgpu::ComputePipeline>,
    forward_scene8: Option<wgpu::ComputePipeline>,
}

/// A relocation round decided on the CPU (crate::train::plan_relocation) for [`Gpu::apply_relocation`]: sources' new
/// opacity logits and log-scale deltas (`[index, logit bits, delta bits, 0]`), copies (`[target, source, three standard
/// normal offsets as bits, mode, 0, 0]`, mode 1 a long-axis split; targets are dead slots, then the slots past the end),
/// new Gaussians written whole (`[target, mean, log scales, rotation, opacity logit, colour, 0]` as bits: births at
/// measured depth, crate::births) and the new set's size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Relocation {
    pub adjust: Vec<[u32; 4]>,
    pub copies: Vec<[u32; 8]>,
    pub spawns: Vec<[u32; 16]>,
    pub len: usize,
}

/// Buffers that grow with the number of Gaussians.
struct SplatBuffers {
    cap: usize,
    params: wgpu::Buffer,
    /// The parameter gradients of a step without an Adam step (tests and the lab: [`Gpu::read_grads`]), made by the
    /// first such step. A training run takes none: its Adam step is fused into the projection backward, and 64 bytes
    /// a Gaussian of the budget stayed allocated for nothing.
    grads: Option<wgpu::Buffer>,
    m1: wgpu::Buffer,
    m2: wgpu::Buffer,
    proj: wgpu::Buffer,
    counts: wgpu::Buffer,
    offsets: wgpu::Buffer,
    /// Compact list of visible Gaussians written by project_split for indirect duplicate and lazy Adam (4 B/Gaussian).
    visible_ids: wgpu::Buffer,
    grad2d: wgpu::Buffer,
    stats: wgpu::Buffer,
    /// Each Gaussian's 3D filter variance ([`Gaussians::filter_3d`]).
    filter: wgpu::Buffer,
    /// What only a viewer's projection reads ([`Gpu::shows_as_a_viewer`]): a training run's own projection never
    /// does, and holds none (32 bytes a Gaussian of the budget).
    viewer: Option<ViewerBuffers>,
}

/// What a viewer's projection reads of each Gaussian beside its parameters (shaders/project.wgsl).
struct ViewerBuffers {
    /// What the keyframes saw of each ([`Gaussians::seen`], eight floats), for a viewer's [`Confidence`] and
    /// [`FarField`].
    seen: wgpu::Buffer,
    /// A viewer's mark of each ([`Gpu::set_marks`]), a byte each, four to a word; then, from word [`Self::cells_at`],
    /// each one's cell (crate::cull), two to a word: a view's projection skips those of the cells it cannot show. One
    /// buffer for both: the projection already binds eight storage buffers, a plain device's most.
    marks: wgpu::Buffer,
    /// The word where the cells start in [`Self::marks`].
    cells_at: u32,
}

impl ViewerBuffers {
    fn new(device: &wgpu::Device, cap: usize) -> Self {
        let cells_at = cap.div_ceil(4);
        Self { seen: storage(device, "seen", (cap * 8 * 4) as u64), marks: storage(device, "marks and cells", ((cells_at + cap.div_ceil(2)) * 4) as u64), cells_at: cells_at as u32 }
    }
}

/// The most Gaussians a viewer's buffers keep for a set of `n` ([`Gpu::upload`]): twice that (a set about as large reuses them),
/// and never fewer than a small set's.
fn viewer_room(n: usize) -> usize {
    n.saturating_mul(2).max(1 << 16)
}

#[cfg(test)]
impl SplatBuffers {
    /// The bytes these buffers take on the device.
    fn bytes(&self) -> u64 {
        let viewer = self.viewer.as_ref().map_or(0, |v| v.seen.size() + v.marks.size());
        [&self.params, &self.m1, &self.m2, &self.proj, &self.counts, &self.offsets, &self.visible_ids, &self.grad2d, &self.stats, &self.filter].iter().map(|b| b.size()).sum::<u64>()
            + self.grads.as_ref().map_or(0, wgpu::Buffer::size)
            + viewer
    }
}

/// Buffers for one image size (its loss mask lives apart, in [`Gpu::masks`], so dropping these never loses it).
struct ImageBuffers {
    width: u32,
    height: u32,
    /// The pixels and 8×8 tiles its buffers have room for: at least `width × height`, more under [`Gpu::keep_image_room`].
    room_px: u64,
    room_tiles: u64,
    out_color: wgpu::Buffer,
    out_state: wgpu::Buffer,
    d_pixel: wgpu::Buffer,
    target: wgpu::Buffer,
    ranges: wgpu::Buffer,
    /// D-SSIM partial derivatives, nine contiguous SoA f32 planes (36 B/px), sized to `room_px` on first SSIM step.
    partials: Option<wgpu::Buffer>,
    /// Robust loss: each pixel's error and the mask of pixels kept this step, made by the first step of this size that has
    /// it (a setting no shipped run has on: 8 bytes a pixel).
    robust: Option<(wgpu::Buffer, wgpu::Buffer)>,
}

/// Sort entries (two copies: the radix passes ping-pong) and the per-block digit histograms.
struct SortBuffers {
    cap: usize,
    keys: [wgpu::Buffer; 2],
    values: [wgpu::Buffer; 2],
    hist: wgpu::Buffer,
    hist_offsets: wgpu::Buffer,
}

/// The sky map behind the splats (crate::sky::SkyMap): `width` × `width / 2` texels of four floats (rgb, unused), and
/// on a training device what trains them.
struct SkyBuffers {
    width: u32,
    texels: wgpu::Buffer,
    learning: Option<SkyLearning>,
}

/// The sky map's gradient sums (four slots a texel, as the backward pass sums), Adam moments (four floats a texel),
/// and 256-texel dirty-block indirect dispatch buffers (34 KB for 2048×1024 sky).
struct SkyLearning {
    grads: wgpu::Buffer,
    m1: wgpu::Buffer,
    m2: wgpu::Buffer,
    dirty_bits: wgpu::Buffer,
    dirty_list: wgpu::Buffer,
    dirty_meta: wgpu::Buffer,
}

/// Uniform for lazy Adam catch-up (`adam_catchup.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LazyInfo {
    steps: [u32; 4],
    beta: [f32; 4],
    margin: [f32; 4],
}

/// Host-side per-step LR and bias-correction schedule for exact zero-gradient lazy Adam catch-up (32 B/step).
struct AdamSchedule {
    buf: wgpu::Buffer,
    cap: usize,
    /// Maximum learning rates seen in the current lazy span: [means, log_scales, opacity].
    span_max_lr: [f32; 3],
}

impl AdamSchedule {
    fn new(device: &wgpu::Device) -> Self {
        let cap = 4096usize;
        Self { buf: storage(device, "adam schedule", (cap * 32) as u64), cap, span_max_lr: [0.0; 3] }
    }

    fn ensure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, step: u32) -> bool {
        let need = step as usize + 1;
        if need <= self.cap {
            return false;
        }
        let mut new_cap = self.cap;
        while new_cap < need {
            new_cap *= 2;
        }
        let next = storage(device, "adam schedule", (new_cap * 32) as u64);
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.buf, 0, &next, 0, (self.cap * 32) as u64);
        queue.submit([enc.finish()]);
        self.buf = next;
        self.cap = new_cap;
        true
    }
}

/// The sky map's Adam step (shaders/sky_adam.wgsl): learning rate, β1, β2, ε; texels, step.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyAdamInfo {
    rate: [f32; 4],
    n: [u32; 4],
}

/// A readback of the auto focus's depth histogram ([`Gpu::probe`]): 0 idle, 1 in flight, 2 mapped, 3 failed; which
/// probe it holds.
struct Probe {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU32>,
    seq: u64,
}

/// A readback of one pipelined step's intersection count.
struct Readback {
    buffer: wgpu::Buffer,
    /// 0 idle, 1 in flight, 2 mapped, 3 failed.
    state: Arc<AtomicU32>,
    submission: Option<wgpu::SubmissionIndex>,
    /// The step's image size and sort capacity.
    size: (u32, u32),
    cap: u32,
}

/// Graphics memory as a run saw it when it sized itself (RECONSTRUCT-17), bytes: [`Gpu::free_memory`]'s figure (what
/// this process may still take, by the driver's budget), what every process together holds on the adapter (Windows'
/// `\GPU Adapter Memory(*)\Dedicated Usage`, the adapter matched by its LUID), and the largest device-local heap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemorySeen {
    pub headroom: Option<u64>,
    pub adapter_used: Option<u64>,
    pub heap: Option<u64>,
}

impl MemorySeen {
    /// What the card has free, every process counted: the process's headroom, and no more than the heap less what Windows
    /// says the adapter holds. Where Windows does not say, the headroom alone.
    pub fn card_free(&self) -> Option<u64> {
        match (self.headroom, self.heap, self.adapter_used) {
            (Some(headroom), Some(heap), Some(used)) => Some(headroom.min(heap.saturating_sub(used))),
            (headroom, ..) => headroom,
        }
    }
}

/// Windows' own count of an adapter's dedicated memory in use, every process's (what Task Manager shows).
#[cfg(windows)]
pub mod adapter_memory {
    /// The instance of `\GPU Adapter Memory(*)` that is the adapter `luid` (Vulkan's `deviceLUID`: LowPart then HighPart,
    /// little-endian), its first node: `luid_0x<high>_0x<low>_phys_0`, any case. None unless exactly one reading is it.
    pub fn matching(readings: &[(String, i64)], luid: [u8; 8]) -> Option<u64> {
        let low = u32::from_le_bytes([luid[0], luid[1], luid[2], luid[3]]);
        let high = u32::from_le_bytes([luid[4], luid[5], luid[6], luid[7]]);
        let name = format!("luid_0x{high:08x}_0x{low:08x}_phys_0");
        let mut found = readings.iter().filter(|(n, _)| n.eq_ignore_ascii_case(&name)).map(|(_, v)| *v);
        match (found.next(), found.next()) {
            (Some(v), None) if v >= 0 => Some(v as u64),
            _ => None,
        }
    }

    /// The dedicated memory every process holds on adapter `luid` now, bytes; None where Windows has no such counter.
    pub fn dedicated_used(luid: [u8; 8]) -> Option<u64> {
        matching(&read(), luid)
    }

    fn read() -> Vec<(String, i64)> {
        use windows::core::w;
        use windows::Win32::System::Performance::*;
        let mut query = PDH_HQUERY::default();
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: out-parameters on the stack, a static path; the first array call asks the size, the second fills a
        // buffer of that size aligned for the items, whose names point into it; the query is closed once.
        unsafe {
            if PdhOpenQueryW(windows::core::PCWSTR::null(), 0, &mut query) != 0 {
                return Vec::new();
            }
            let mut out = Vec::new();
            if PdhAddEnglishCounterW(query, w!("\\GPU Adapter Memory(*)\\Dedicated Usage"), 0, &mut counter) == 0 && PdhCollectQueryData(query) == 0 {
                let (mut bytes, mut count) = (0u32, 0u32);
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut bytes, &mut count, None) == PDH_MORE_DATA && bytes > 0 {
                    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
                    let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                    if PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut bytes, &mut count, Some(items)) == 0 {
                        out = std::slice::from_raw_parts(items, count as usize)
                            .iter()
                            .filter(|i| i.FmtValue.CStatus == 0 || i.FmtValue.CStatus == 1)
                            .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.largeValue))
                            .collect();
                    }
                }
            }
            PdhCloseQuery(query);
            out
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_adapter_is_found_by_its_luid_and_nothing_else() {
            // LowPart 0x00010918, HighPart 0: as measured on the 4080 (RECONSTRUCT-17).
            let luid = [0x18, 0x09, 0x01, 0x00, 0, 0, 0, 0];
            let readings = vec![
                ("luid_0x00000000_0x00010918_phys_0".to_string(), 9_451_000_000),
                ("luid_0x00000000_0x0000F00D_phys_0".to_string(), 1_000),
                ("luid_0x00000000_0x00010918_phys_1".to_string(), 5),
            ];
            assert_eq!(matching(&readings, luid), Some(9_451_000_000));
            assert_eq!(matching(&readings, [0x0d, 0xf0, 0, 0, 0, 0, 0, 0]), Some(1_000), "any case");
            assert_eq!(matching(&readings, [1, 2, 3, 4, 5, 6, 7, 8]), None);
            let twice = vec![readings[0].clone(), readings[0].clone()];
            assert_eq!(matching(&twice, luid), None, "ambiguous: unknown");
            // Windows' counters answer on this machine without a device (no adapter matches a made-up LUID).
            assert_eq!(dedicated_used([0xee; 8]), None);
        }

        /// REC-3: 14.9 GB of process headroom on a card with 6.9 GB free (RECONSTRUCT-17) is 6.9 GB; without Windows' count,
        /// or a heap to take it from, the headroom is all there is to go by.
        #[test]
        fn what_the_game_holds_is_not_free() {
            use super::super::MemorySeen;
            let seen = MemorySeen { headroom: Some(14_900), adapter_used: Some(9_100), heap: Some(16_000) };
            assert_eq!(seen.card_free(), Some(6_900));
            assert_eq!(MemorySeen { headroom: Some(3_000), ..seen }.card_free(), Some(3_000));
            assert_eq!(MemorySeen { adapter_used: Some(17_000), ..seen }.card_free(), Some(0));
            assert_eq!(MemorySeen { adapter_used: None, ..seen }.card_free(), Some(14_900));
            assert_eq!(MemorySeen { headroom: None, ..seen }.card_free(), None);
        }
    }
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter: String,
    k: Kernels,
    splats: Option<SplatBuffers>,
    image: Option<ImageBuffers>,
    /// A viewer whose views change size from one to the next (the overlay's wide views, batch 1229 budget): its image buffers are made once
    /// this large and every smaller view drawn in them ([`Gpu::keep_image_room`]).
    image_room: (u32, u32),
    sort: Option<SortBuffers>,
    samples: Option<(usize, wgpu::Buffer)>,
    scan_levels: Vec<(usize, wgpu::Buffer, wgpu::Buffer)>,
    frame: wgpu::Buffer,
    total_staging: wgpu::Buffer,
    /// Written by the `total` kernel: [count, count clamped to the sort, indirect workgroups x, y, z].
    total_out: wgpu::Buffer,
    /// Compact visible-Gaussian counter and indirect workgroups: [vis_count, wg_x, wg_y, 1].
    vis_meta: wgpu::Buffer,
    /// Candidate-Gaussian counter and indirect workgroups from project_cull: [cand_count, wg_x, wg_y, 1].
    cand_meta: wgpu::Buffer,
    /// Per-step LR & windowed cumulative catch-up schedule for lazy Adam.
    adam_sched: AdamSchedule,
    /// Whether Gaussians currently carry lazy step tags in m1[4*i + 3].y.
    adam_lazy: std::cell::Cell<bool>,
    /// The step count when the current lazy span began (stored tag 0 means lazy_base).
    lazy_base: std::cell::Cell<u32>,
    /// Test switch to force dense Adam (comparison reference for lazy Adam tests).
    #[cfg(test)]
    pub(crate) disable_lazy_adam: bool,
    /// Test switch: reads leave the lazy steps uncaught, as they would were a flush forgotten.
    #[cfg(test)]
    pub(crate) forget_adam_flush: bool,
    #[cfg(test)]
    pub(crate) disable_dirty_sky: bool,
    ring: Vec<Readback>,
    ring_next: usize,
    /// Per image size, a slowly decaying maximum of the intersection counts read back (sizes the sort).
    estimates: Vec<((u32, u32), u32)>,
    pub count: usize,
    /// Adam steps taken (bias correction).
    pub step: u32,
    /// Weights of the opacity and scale (per metre) regularisers per Gaussian in training steps.
    pub opacity_reg: f32,
    pub scale_reg: f32,
    /// Whether the regularisers pull on the Gaussians a step does not show too (crate::train::Settings).
    pub regularise_unseen: bool,
    /// Whether relocated Gaussians count Adam's bias correction from their restart (crate::train::Settings).
    pub adam_restart: bool,
    /// Birth statistics training steps record for relocation (shaders/common.wgsl stats_mode; crate::train::Sources):
    /// [`BIRTH_STATS_COLOR`] on colour steps, [`BIRTH_STATS_DEPTH`] on depth steps.
    pub birth_stats: u32,
    /// 3DGS-MCMC's SGLD noise on the means (shaders/project_backward_adam.wgsl `sgld`), times the position learning
    /// rate (0: none; crate::train::Settings::noise), and whether Gaussians anchored on measured depth are spared it.
    pub noise: f32,
    pub noise_gate: bool,
    /// And whether only the Gaussians a step shows take it (crate::train::Settings::noise_visible).
    pub noise_visible: bool,
    /// A viewer's guards (project.wgsl; [`Gpu::renderer`] sets them): splats fade in over the first 20 cm from the eye,
    /// those holding the eye are left out, none reaches further than 1024 px on screen, and they sort by distance from
    /// the eye. Training never uses them: what they hide there would never be corrected. A training device that is to
    /// show as a viewer (tests, the lab) has them on before its set is uploaded: the upload makes what a viewer's
    /// projection reads ([`ViewerBuffers`]), which a training run does without.
    pub guards: bool,
    /// With the guards: how the splats the keyframes saw poorly show, and the far field.
    pub confidence: Confidence,
    pub far: FarField,
    /// With the guards: the depth of field (crate::dof), and the pixel whose depth the auto focus asks for
    /// ([`Gpu::probed`]).
    pub dof: DepthOfField,
    pub probe: Option<[f32; 2]>,
    /// A viewer's cells of the set uploaded (crate::cull; none on a training device, whose steps move the Gaussians),
    /// the flags each view writes of those it can show, and whether views skip the others (on; benches and tests
    /// compare without).
    cells: Option<crate::cull::Cells>,
    cell_flags: wgpu::Buffer,
    pub cull: bool,
    /// Of the last view drawn: the Gaussians in the cells it showed, and all of them.
    pub culled: std::cell::Cell<(usize, usize)>,
    probes: Vec<Probe>,
    probe_bins: wgpu::Buffer,
    /// Probes recorded, and the newest of them read back.
    probe_seq: u64,
    probe_taken: u64,
    /// The sky map ([`Gpu::set_sky`]), its Adam learning rate, and what the kernels bind without one.
    sky: Option<SkyBuffers>,
    pub sky_lr: f32,
    no_sky: wgpu::Buffer,
    /// The 2D filter's variance in pixels² along x and y: cpu::FILTER_2D at the training resolution; a render on a
    /// coarser grid of the same rays scales it to keep the footprint.
    pub filter_2d: [f32; 2],
    /// Pipelined steps whose tile entries did not all fit the sort (they were dropped for that step).
    pub overflows: u32,
    /// A viewer's frame left entries out (it did not wait for its count): draw again ([`Gpu::needs_redraw`]).
    redraw: bool,
    /// GPU timestamps per section of each step ([`DeviceOptions::profile`]).
    pub profiler: Option<Profiler>,
    /// Training beside VRChat in VR (crate::governor): each part of a step (projection and sort; the forward pass and
    /// its loss; the backward pass and Adam) goes to the GPU alone once VRChat's frames leave its time idle, and is
    /// waited for. `paced` holds each part's GPU time as last measured.
    pub governor: Option<crate::governor::Governor>,
    /// The first reading of graphics memory ([`Gpu::memory_seen`]).
    memory_seen: std::sync::OnceLock<MemorySeen>,
    /// What the governors that left (VRChat closed, SteamVR quit) cost the run ([`Gpu::pacing`]).
    paced_before: crate::governor::Tally,
    paced: [std::time::Duration; 3],
    /// The adapter of a training device (for [`Gpu::free_memory`]), and whether it is an integrated GPU (VRChat's frames
    /// never wait for it).
    wgpu_adapter: Option<wgpu::Adapter>,
    pub integrated: bool,
    /// The first GPU error a training device reported out of band (or its loss): every later step and readback fails
    /// with it.
    errors: Arc<std::sync::Mutex<Option<String>>>,
    /// Visibility rounds: whether a weight reaches this (fading; 0: the largest weight).
    visibility_over: f32,
    /// Visibility rounds sum the weights instead ([`Gpu::contribution`]).
    visibility_sum: bool,
    /// Steps keep every colour within 0–1, what a splat file's colour bytes hold (crate::tree_tune's decode-aware
    /// re-fit and tuning).
    pub clamp_colors: bool,
    /// The keyframes on the device ([`Gpu::set_keyframes`]), and the one the next colour step trains on instead of
    /// uploading its pixels (either whole, or a strided/cropped [`ResidentView`] of it).
    keyframes: Vec<wgpu::Buffer>,
    pub resident_target: Option<usize>,
    pub resident_view: Option<ResidentView>,
    /// The list of large Gaussians a step's projection splits off (shaders/project_split.wgsl, a viewer's project.wgsl).
    big: Option<wgpu::Buffer>,
    /// The tiles [`Gpu::draw`]'s forward pass hands to its long-list kernel: [0] their count, then the tiles (raster_present.wgsl).
    long_tiles: Option<wgpu::Buffer>,
    /// [`Gpu::draw`]'s picture: the next view's forward pass writes it itself (opaque, or with transparency), taken by that view.
    present_into: Option<(wgpu::TextureView, bool)>,
    /// Whether the step being recorded is on 8×8 tiles (depth steps); tests' switches for every step on 8×8 tiles, and
    /// for the one-pixel-a-thread backward on 16×16 tiles (the reference the two-pixel one is checked against).
    tile8_step: bool,
    pub(crate) tile8_all: bool,
    /// Lab (crate::train::Settings::nested_forward): a training device's steps render with the forward whose loop is
    /// nested (shaders/raster_forward_nested.wgsl) instead of `forward`: the same entries, order and outputs.
    pub nested_forward: bool,
    /// Test switch: colour steps walk the masked pixels too (the reference of the test that they need not).
    #[cfg(test)]
    pub(crate) forward_whole: bool,
    pub(crate) reference_backward: bool,
    /// Loss masks: each image size's own ([`Gpu::set_mask`]), and those colour steps name ([`Gpu::set_step_mask`]).
    masks: Vec<(MaskKey, wgpu::Buffer)>,
    /// The mask the next colour step reads instead of its image size's own: a slot of [`Gpu::set_step_mask`], taken
    /// by the step.
    pub step_mask: Option<u32>,
    /// Gaussians the splat buffers make room for at least ([`Gpu::reserve`]).
    reserved: usize,
    /// The steps' small parameter blocks, one buffer per use with its last written bytes to skip unchanged uploads.
    uniforms: RefCell<HashMap<(&'static str, usize), (wgpu::Buffer, Vec<u8>)>>,
    /// The steps' bind groups bucketed by key hash so cache hits allocate and clone nothing.
    binds: RefCell<HashMap<u64, Vec<(BindKey, wgpu::BindGroup)>>>,
    /// Asked to pause, the long rounds of renders outside the steps stop between two views, failing with
    /// crate::checkpoint::Interrupted (crate::train::train_from starts them again).
    pub pause: Option<Arc<crate::checkpoint::Pause>>,
}

/// A bind group's pipeline and its (binding, buffer) entries.
type BindKey = (wgpu::ComputePipeline, Vec<(u32, wgpu::Buffer)>);

/// Which backward rasteriser entry point a step uses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BackwardKind {
    Full,
    MaskedColor,
    Color,
    Depth,
    DepthStats,
}

/// Which loss mask: of images this wide and high, the size's own (no slot) or the one colour steps name by this slot.
/// Masks used to be kept by size alone, so the mask of a sub-grid phase or of a face tile replaced whatever other mask
/// had its size: a rig face as large as a phase would have trained through the phase's mask.
type MaskKey = (Option<u32>, u32, u32);

/// Relocation weights on their way back from the device ([`Gpu::request_relocation_weights`]).
pub struct PendingWeights {
    staging: wgpu::Buffer,
    state: Arc<AtomicU32>,
    n: usize,
}

impl PendingWeights {
    /// The weights, once they have arrived (a step's poll moves the mapping on); `None` while in flight.
    pub fn take(&self) -> anyhow::Result<Option<Vec<f32>>> {
        match self.state.load(Ordering::SeqCst) {
            0 => Ok(None),
            1 => {
                let view = self.staging.get_mapped_range(..).map_err(|e| anyhow!("{}", tr!("reading back from the GPU: {error}", error = format!("{e:?}"))))?;
                let out = bytemuck::cast_slice::<u8, f32>(&view[..self.n * 4]).to_vec();
                drop(view);
                self.staging.unmap();
                Ok(Some(out))
            }
            _ => anyhow::bail!("{}", tr("the GPU did not hand the relocation weights back (was the device lost?)")),
        }
    }
}

/// One colour step's rasteriser buffers ([`Gpu::lab_raster_dump`]), as the kernels see them.
pub struct RasterDump {
    /// The frame uniform (shaders/common.wgsl `Frame`), as 32-bit words.
    pub frame: Vec<u32>,
    /// Projected Gaussians, 16 floats each (project.wgsl).
    pub proj: Vec<f32>,
    /// Sorted entries' Gaussian indices, and each tile's [first, end) of them.
    pub values: Vec<u32>,
    pub ranges: Vec<u32>,
    /// The forward's output (before the sky composite) and per-pixel state (T bits, one past the last entry).
    pub out_color: Vec<[f32; 4]>,
    pub out_state: Vec<[u32; 2]>,
    /// The loss's pixel gradients, and the backward's 2D gradient sums (10 floats a Gaussian).
    pub d_pixel: Vec<[f32; 4]>,
    pub grad2d: Vec<f32>,
    /// The sky map's texels (rgba) when there is one.
    pub sky: Vec<[f32; 4]>,
    pub count: usize,
    pub tiles: (u32, u32),
}

/// A downloaded set: the Gaussians, their Adam moments (packed like the parameters) and statistics (param_grads.wgsl).
pub type Download = (Gaussians, Vec<f32>, Vec<f32>, Vec<[f32; 8]>);

const QUERIES: u32 = 2048;

/// GPU timestamps around every compute pass, summed per section of the step.
pub struct Profiler {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    period_ns: f64,
    used: std::cell::Cell<u32>,
    labels: std::cell::RefCell<Vec<&'static str>>,
    section: std::cell::Cell<&'static str>,
    /// Milliseconds and passes per section.
    pub totals: std::cell::RefCell<std::collections::BTreeMap<&'static str, (f64, u64)>>,
    /// GPU milliseconds from the first pass's start to the last pass's end, summed over profiled steps, and steps.
    pub span: std::cell::Cell<(f64, u64)>,
    /// A viewer's batch of several views ([`Gpu::profile_batches`]): [`Gpu::step`] leaves the reading to [`Gpu::take_profile`].
    deferred: bool,
    /// Queue submissions since the last reading ([`Gpu::note_submit`]).
    submits: std::cell::Cell<u64>,
    /// Timed passes since the last reading.
    timed: std::cell::Cell<u64>,
}

/// One reading of a viewer's profiler ([`Gpu::take_profile`]): what a batch of views cost the GPU, pass by pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassTimes {
    /// Each section's GPU milliseconds and timed passes, in the order sections are named (`project`, `scan`, `duplicate`, `sort`, `ranges`,
    /// `forward`, `sky composite`, `present`, and what a caller timed itself: `resample`, `copy`).
    pub passes: Vec<(&'static str, f64, u64)>,
    /// The sum of every timed pass: the GPU busy with this batch.
    pub busy_ms: f64,
    /// From the first timed pass's start to the last one's end (gaps between submissions included).
    pub span_ms: f64,
    /// Compute passes (and timed copies) and queue submissions.
    pub dispatches: u64,
    pub submits: u64,
}

impl Profiler {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("timestamps"), ty: wgpu::QueryType::Timestamp, count: QUERIES });
        let bytes = QUERIES as u64 * 8;
        let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: Some("timestamps resolve"), size: bytes, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let readback = device.create_buffer(&wgpu::BufferDescriptor { label: Some("timestamps readback"), size: bytes, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self {
            set,
            resolve,
            readback,
            period_ns: queue.get_timestamp_period() as f64,
            used: std::cell::Cell::new(0),
            labels: Default::default(),
            section: std::cell::Cell::new("other"),
            totals: Default::default(),
            span: std::cell::Cell::new((0.0, 0)),
            deferred: false,
            submits: std::cell::Cell::new(0),
            timed: std::cell::Cell::new(0),
        }
    }

    fn next(&self) -> Option<u32> {
        let i = self.used.get();
        if i + 2 > QUERIES {
            return None;
        }
        self.used.set(i + 2);
        self.labels.borrow_mut().push(self.section.get());
        self.timed.set(self.timed.get() + 1);
        Some(i)
    }

    /// Reads this step's timestamps (waits for the step).
    fn collect(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let n = self.used.get();
        if n == 0 {
            return;
        }
        // The passes end before their stamps are read: Metal orders nothing between a pass and the copy of its stamps, and a
        // step's last pass still running gave those an earlier step had left in its place (a depth step's Adam read as the
        // backward pass of the colour step before it).
        let _ = wait_for_gpu(device, "the profiler's passes"); // i18n: not shown (a detail of a GPU error)
        let mut enc = device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&self.set, 0..n, &self.resolve, 0);
        enc.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, n as u64 * 8);
        queue.submit([enc.finish()]);
        self.readback.map_async(wgpu::MapMode::Read, .., |_| {});
        let _ = wait_for_gpu(device, "the profiler's timings"); // i18n: not shown (a detail of a GPU error)
        let Ok(view) = self.readback.get_mapped_range(..) else {
            // The timings did not come back (a lost device): this step's are dropped.
            self.labels.borrow_mut().clear();
            self.used.set(0);
            return;
        };
        let ticks: Vec<u64> = bytemuck::cast_slice::<u8, u64>(&view[..n as usize * 8]).to_vec();
        drop(view);
        self.readback.unmap();
        let labels = std::mem::take(&mut *self.labels.borrow_mut());
        let mut totals = self.totals.borrow_mut();
        let (own, span) = own_ticks(&ticks);
        for (label, ticks) in labels.iter().zip(own) {
            let e = totals.entry(label).or_insert((0.0, 0));
            e.0 += ticks as f64 * self.period_ns / 1e6;
            e.1 += 1;
        }
        let (s, c) = self.span.get();
        self.span.set((s + span as f64 * self.period_ns / 1e6, c + 1));
        self.used.set(0);
    }

    pub fn reset(&self) {
        self.totals.borrow_mut().clear();
        self.span.set((0.0, 0));
        self.submits.set(0);
        self.timed.set(0);
    }
}

/// Each pass's own time from its (start, end) stamps, and from the first start to the last end. Metal runs passes that
/// share no written buffer beside one another (the sky's gradient beside the backward pass): a pass counts from when
/// those that ended before it had ended, so that no moment counts twice. A pass without stamps (both 0) counts nothing.
fn own_ticks(stamps: &[u64]) -> (Vec<u64>, u64) {
    let mut own = vec![0; stamps.len() / 2];
    let mut order: Vec<usize> = (0..own.len()).filter(|&k| stamps[2 * k] != 0 && stamps[2 * k + 1] != 0).collect();
    order.sort_by_key(|&k| (stamps[2 * k + 1], stamps[2 * k]));
    let first = order.iter().map(|&k| stamps[2 * k]).min().unwrap_or(0);
    let mut done = first;
    for k in order {
        let (start, end) = (stamps[2 * k], stamps[2 * k + 1]);
        own[k] = end.saturating_sub(start.max(done));
        done = done.max(end);
    }
    (own, done - first)
}

/// The order a batch's sections are listed in ([`PassTimes::passes`]): the renderer's, then the caller's.
const SECTION_ORDER: [&str; 10] = ["project", "scan", "duplicate", "sort", "ranges", "forward", "sky composite", "present", "resample", "copy"];

fn storage(device: &wgpu::Device, label: &str, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(16).next_multiple_of(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// Workgroups for `n` invocations of 256-wide workgroups, spread over two dimensions past 65535.
fn groups(n: usize) -> (u32, u32) {
    let g = n.div_ceil(256).max(1);
    if g <= 65_535 {
        (g as u32, 1)
    } else {
        (65_535, g.div_ceil(65_535) as u32)
    }
}

fn groups_of(blocks: usize) -> (u32, u32) {
    let g = blocks.max(1);
    if g <= 65_535 {
        (g as u32, 1)
    } else {
        (65_535, g.div_ceil(65_535) as u32)
    }
}

/// Bits of a sort key below the tile id for an image of `width × height`: room for one more id than there are tiles
/// (an all-ones key, a sentinel, names no tile), and at most 24, which f32 holds exactly: with 25 or more, the
/// farthest depth rounds up to 2^bits and spills into the tile id (duplicate_split.wgsl clamps it as well).
pub fn depth_bits(width: u32, height: u32) -> u32 {
    depth_bits_for(width, height, cpu::TILE)
}

/// [`depth_bits`] for tiles of `tile` pixels a side.
pub fn depth_bits_for(width: u32, height: u32, tile: u32) -> u32 {
    let tiles = (width.div_ceil(tile) * height.div_ceil(tile)).max(2);
    // The tile id takes the bits of `tiles`' length, the depth the rest.
    tiles.leading_zeros().min(24)
}

/// The depth part of a sort key, as duplicate.wgsl computes it: log depth between the near and far planes in
/// `bits` bits, never more than fits.
pub fn depth_key(depth: f32, bits: u32) -> u32 {
    let (near, far) = (cpu::NEAR as f32, FAR);
    let t = ((depth / near).log2() / (far / near).log2()).clamp(0.0, 1.0);
    let max = (1u32 << bits) - 1;
    ((t * max as f32) as u32).min(max)
}

/// A Vulkan device on `adapter` whose queue asks for LOW global priority (`VK_KHR_global_priority`, or the older
/// `VK_EXT_global_priority`).
///
/// # Safety
/// `desc` must be what the adapter supports (as for [`wgpu::Adapter::request_device`]).
#[cfg(target_vendor = "apple")]
pub unsafe fn low_priority_device(_: &wgpu::Adapter, _: &wgpu::DeviceDescriptor<'_>) -> anyhow::Result<(wgpu::Device, wgpu::Queue)> {
    anyhow::bail!("{}", tr("Metal has no queue priorities"))
}

#[cfg(not(target_vendor = "apple"))]
pub unsafe fn low_priority_device(adapter: &wgpu::Adapter, desc: &wgpu::DeviceDescriptor<'_>) -> anyhow::Result<(wgpu::Device, wgpu::Queue)> {
    use ash::vk;
    let open = {
        // SAFETY: the hal adapter is used here only, while `adapter` lives.
        let hal = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }.with_context(|| tr("not a Vulkan adapter"))?;
        // SAFETY: a read-only query of the physical device.
        let extensions = unsafe { hal.shared_instance().raw_instance().enumerate_device_extension_properties(hal.raw_physical_device()) }?;
        let has = |name: &std::ffi::CStr| extensions.iter().any(|e| e.extension_name_as_c_str() == Ok(name));
        let extension = if has(ash::khr::global_priority::NAME) {
            ash::khr::global_priority::NAME
        } else if has(ash::ext::global_priority::NAME) {
            ash::ext::global_priority::NAME
        } else {
            anyhow::bail!("{}", tr("the GPU's Vulkan driver has no queue priorities"));
        };
        let mut priority = vk::DeviceQueueGlobalPriorityCreateInfoKHR::default().global_priority(vk::QueueGlobalPriorityKHR::LOW);
        let priority = &mut priority;
        let callback: Box<wgpu::hal::vulkan::CreateDeviceCallback<'_>> = Box::new(move |args| {
            args.extensions.push(extension);
            if let Some(queue) = args.queue_create_infos.first_mut() {
                *queue = queue.push_next(priority);
            }
        });
        // SAFETY: the callback adds a supported extension and a priority every driver accepts at LOW.
        unsafe { hal.open_with_callback(desc.required_features, &desc.required_limits, &desc.memory_hints, Some(callback)) }.map_err(|e| anyhow!("{e}"))?
    };
    // SAFETY: `open` came from this adapter, with the descriptor's features.
    unsafe { adapter.create_device_from_hal(open, desc) }.map_err(|e| anyhow!("{e}"))
}

/// Where a module's WGSL comes from, and the entries of it a device builds (crate::gpu::Gpu::build).
struct KernelSource {
    name: &'static str,
    code: String,
    entries: &'static [&'static str],
}

/// Every kernel module: the renderer's, and with `sums` a training device's (its backward built for `sum_lanes`,
/// see [`DeviceOptions::sum_lanes`]).
fn kernel_sources(sums: Option<GradientSums>, sum_lanes: u32) -> Vec<KernelSource> {
    let common = include_str!("shaders/common.wgsl");
    let raster = include_str!("shaders/raster.wgsl");
    let adam_catchup = include_str!("shaders/adam_catchup.wgsl");
    // Depth steps' kernels on 8×8 tiles (shaders/common.wgsl's TILE).
    let common8 = common.replace("const TILE: u32 = 16u;", "const TILE: u32 = 8u;");
    let source = |name: &'static str, parts: &[&str], entries: &'static [&'static str]| KernelSource { name, code: parts.join("\n"), entries };
    let mut out = vec![
        source("project", &[common, include_str!("shaders/project.wgsl")], &["main"][..]),
        source("scan", &[include_str!("shaders/scan.wgsl")], &["scan_blocks", "add_sums", "total", "total_with_vis"]),
        source("ranges", &[common, include_str!("shaders/ranges.wgsl")], &["main"]),
        source("raster forward", &[common, raster, include_str!("shaders/raster_forward.wgsl")], &["forward"]),
        source("present", &[common, include_str!("shaders/present.wgsl")], &["main"]),
        source("present alpha", &[common, include_str!("shaders/present_alpha.wgsl")], &["main"]),
        source("sky composite", &[common, include_str!("shaders/sky_lookup.wgsl"), include_str!("shaders/sky_composite.wgsl")], &["composite"]),
        source("sort viewer", &[include_str!("shaders/sort_viewer.wgsl")], &["count_blocks", "scan_hist", "scatter_blocks"]),
        source("big tiles", &[common, include_str!("shaders/project_big.wgsl")], &["project_big"]),
        source("big entries", &[common, include_str!("shaders/duplicate_split.wgsl")], &["duplicate_split", "duplicate_big"]),
        source("raster present", &[common, include_str!("shaders/sky_lookup.wgsl"), raster, include_str!("shaders/raster_present.wgsl")], &["forward_present", "forward_present_alpha", "forward_present_long", "forward_present_long_alpha"]),
    ];
    if let Some(sums) = sums {
        let (add, read) = sums.sources();
        // The 32-lane transposed sums, and how many lanes add the ten sums otherwise (0: the subgroup's).
        let lanes = format!("const SUM10: bool = {};\nconst ADD_LANES: u32 = {sum_lanes}u;\n", sum_lanes == 0);
        let sky_lookup = include_str!("shaders/sky_lookup.wgsl");
        let backward = include_str!("shaders/raster_backward.wgsl");
        let backward_blocks = include_str!("shaders/raster_backward_blocks.wgsl");
        out.extend([
            source("raster backward", &[common, raster, add, lanes.as_str(), sky_lookup, backward, backward_blocks], &["backward", "backward_blocks", "backward_blocks_color"]),
            source("sky gradient", &[common, add, sky_lookup, include_str!("shaders/sky_gradient.wgsl")], &["gradient"]),
            source("sky adam", &[read, "const GRAD2D: u32 = 4u;\n", include_str!("shaders/sky_adam.wgsl")], &["adam", "adam_dirty"]),
            source("loss", &[common, include_str!("shaders/loss.wgsl")], &["color", "squared_error"]),
            source("ssim", &[common, include_str!("shaders/ssim.wgsl")], &["ssim_partials", "ssim_gradient"]),
            source("robust", &[common, include_str!("shaders/robust.wgsl")], &["residual", "inliers"]),
            source("depth_loss", &[common, include_str!("shaders/depth_loss.wgsl")], &["main"]),
            source("project_backward", &[common, read, include_str!("shaders/param_grads.wgsl"), include_str!("shaders/project_backward.wgsl")], &["main"]),
            source("project_backward adam", &[common, read, adam_catchup, include_str!("shaders/param_grads.wgsl"), include_str!("shaders/project_backward_adam.wgsl")], &["main", "main_lazy", "adam_flush"]),
            source("relocate", &[include_str!("shaders/relocate.wgsl")], &["classify", "adjust", "copy", "spawn"]),
            source("reorder", &[include_str!("shaders/reorder.wgsl")], &["main"]),
            source("raster visibility", &[common, raster, include_str!("shaders/raster_visibility.wgsl")], &["visibility", "visibility_over"]),
            source("raster contribution", &[common, raster, include_str!("shaders/raster_contribution.wgsl")], &["contribution"]),
            source("contribution fold", &[include_str!("shaders/contribution_fold.wgsl")], &["main"]),
            source("filter3d", &[include_str!("shaders/filter3d.wgsl")], &["main"]),
            source("seen", &[include_str!("shaders/seen.wgsl")], &["main"]),
            source("project cull", &[common, adam_catchup, include_str!("shaders/project_cull.wgsl")], &["project_cull", "project_cull_lazy", "prep_cand"]),
            source("project split", &[common, adam_catchup, include_str!("shaders/project_split.wgsl")], &["project_split", "project_split_lazy"]),
            source("duplicate split", &[common, include_str!("shaders/duplicate_split.wgsl")], &["duplicate_visible", "duplicate_big"]),
            source("project cull 8", &[common8.as_str(), adam_catchup, include_str!("shaders/project_cull.wgsl")], &["project_cull", "project_cull_lazy"]),
            source("project split 8", &[common8.as_str(), adam_catchup, include_str!("shaders/project_split.wgsl")], &["project_split", "project_split_lazy"]),
            source("big tiles 8", &[common8.as_str(), include_str!("shaders/project_big.wgsl")], &["project_big"]),
            source("duplicate split 8", &[common8.as_str(), include_str!("shaders/duplicate_split.wgsl")], &["duplicate_visible", "duplicate_big"]),
            source("raster forward 8", &[common8.as_str(), raster, include_str!("shaders/raster_forward.wgsl")], &["forward"]),
            source("raster backward 8", &[common8.as_str(), raster, add, lanes.as_str(), sky_lookup, backward], &["backward", "backward_color", "backward_depth", "backward_depth_stats"]),
            source("raster forward nested", &[common, raster, include_str!("shaders/raster_forward_nested.wgsl")], &["forward_nested", "forward_nested_scene"]),
            source("raster forward nested 8", &[common8.as_str(), raster, include_str!("shaders/raster_forward_nested.wgsl")], &["forward_nested", "forward_nested_scene", "forward_nested_depth"]),
            source("sort train", &[include_str!("shaders/sort_train.wgsl")], &["count_blocks8", "scan_hist_digits", "scan_digits", "scatter_blocks8"]),
        ]);
    }
    out
}

/// On Direct3D 12 the nested forward's modules (shaders/raster_forward_nested.wgsl) hold the flattened forward under
/// its entry name: wgpu compiles HLSL there with FXC, which took 40 s over a nested raster loop (raster_forward.wgsl),
/// and a training device builds every module when it starts. [`Gpu::nested_forward`] then changes nothing on D3D12.
fn flattened_on_dx12(k: KernelSource) -> KernelSource {
    if !k.name.starts_with("raster forward nested") {
        return k;
    }
    let flat = include_str!("shaders/raster_forward.wgsl").replace("fn forward(", "fn forward_nested(");
    KernelSource { code: k.code.replace(include_str!("shaders/raster_forward_nested.wgsl"), &flat), entries: &["forward_nested"], ..k }
}

impl Gpu {
    pub fn new() -> anyhow::Result<Self> {
        Self::with_options(DeviceOptions::default())
    }

    pub fn with_options(options: DeviceOptions) -> anyhow::Result<Self> {
        #[cfg(test)]
        take_a_seat();
        // Every indirect dispatch in this crate writes its own bounded workgroup counts on the GPU (scan.wgsl,
        // project_cull.wgsl); disabling VALIDATION_INDIRECT_CALL avoids wgpu injecting a validation compute pass
        // and barrier before every indirect dispatch.
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::PRIMARY;
        instance_desc.flags.remove(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
        let instance = open_instance(instance_desc);
        let adapter = if options.low_power {
            block_on(instance.enumerate_adapters(wgpu::Backends::PRIMARY))
                .into_iter()
                .find(|a| a.get_info().device_type == wgpu::DeviceType::IntegratedGpu)
                .with_context(|| tr("this computer has no integrated GPU (or it is turned off in the BIOS): train on the graphics card, or once VRChat closes"))?
        } else {
            block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }))
                .map_err(|e| anyhow!("{}", tr!("no GPU adapter: {error}", error = e)))?
        };
        let info = adapter.get_info();
        let available = adapter.features();
        if !available.contains(wgpu::Features::SUBGROUP) {
            anyhow::bail!("{}", tr!("{name} has no subgroup operations, which reconstruction needs.", name = info.name));
        }
        let sums = match options.sums {
            Some(s) if !available.contains(s.features()) => anyhow::bail!("{}", tr!("{name} cannot do {feature}", name = info.name, feature = s.name())),
            Some(s) => s,
            None => GradientSums::best(available),
        };
        let profile = options.profile && available.contains(wgpu::Features::TIMESTAMP_QUERY);
        let mut features = wgpu::Features::SUBGROUP | sums.features();
        if profile {
            features |= wgpu::Features::TIMESTAMP_QUERY;
        }
        // NVIDIA alone: the kernels take each run of 32 invocations for one subgroup, its lanes in order. That is how its
        // cards run them, not something a subgroup size of 32 promises anywhere else.
        let sort8 = info.backend != wgpu::Backend::Dx12
            && info.vendor == 0x10de
            && available.contains(wgpu::Features::SUBGROUP_BARRIER)
            && info.subgroup_min_size == 32
            && info.subgroup_max_size == 32
            && adapter.limits().max_compute_workgroup_storage_size >= 28672;
        let apple = apple_kernels::candidate(&info, &adapter);
        if sort8 || apple {
            features |= wgpu::Features::SUBGROUP_BARRIER;
        }
        let desc = wgpu::DeviceDescriptor { label: Some("orbiters-reconstruct"), required_features: features, required_limits: adapter.limits(), ..Default::default() };
        // Metal has no queue priorities and no game shares a Mac's GPU, so there is nothing to say about it.
        let low = if options.low_priority && !cfg!(target_vendor = "apple") {
            // SAFETY: the callback only adds a supported extension and a queue priority (low_priority_device).
            match unsafe { low_priority_device(&adapter, &desc) } {
                Ok(d) => Some(d),
                Err(e) => {
                    eprintln!("training at normal GPU priority: {e:#}");
                    None
                }
            }
        } else {
            None
        };
        let low_priority = low.is_some();
        let (device, queue) = match low {
            Some(d) => d,
            None => block_on(adapter.request_device(&desc)).map_err(|e| anyhow!("{}", tr!("GPU device: {error}", error = e)))?,
        };
        let errors = Arc::new(std::sync::Mutex::new(None::<String>));
        {
            let errors = errors.clone();
            device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
                errors.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(|| e.to_string());
            }));
        }
        {
            // A driver reset or a GPU timeout while VRChat shares the GPU: the run ends with it.
            let errors = errors.clone();
            device.set_device_lost_callback(move |reason, message| {
                if reason != wgpu::DeviceLostReason::Destroyed {
                    errors.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(|| format!("the GPU device was lost ({message})"));
                }
            });
        }
        let name = format!("{} ({:?}, {}{})", info.name, info.backend, sums.name(), if low_priority { ", low priority" } else { "" });
        let mut gpu = Self::build(device, queue, name, Some(sums), options.sum_lanes, info.backend == wgpu::Backend::Dx12, sort8);
        gpu.errors = errors;
        if apple {
            gpu.enable_apple_kernels(options.sum_lanes);
        }
        gpu.integrated = info.device_type == wgpu::DeviceType::IntegratedGpu;
        gpu.wgpu_adapter = Some(adapter);
        if profile {
            gpu.profiler = Some(Profiler::new(&gpu.device, &gpu.queue));
        }
        Ok(gpu)
    }

    /// A renderer on someone else's device (a viewer's window): projection, sort and the forward pass only, so the
    /// device needs no features. [`Gpu::step`] takes only [`Target::None`] there.
    pub fn renderer(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let mut gpu = Self::build(device, queue, String::new(), None, 0, false, false);
        gpu.guards = true;
        gpu
    }

    /// A viewer's batches timed pass by pass (batch 1229 M): a profiler whose readings its caller takes once a batch ([`Gpu::take_profile`]),
    /// when the device was made with [`wgpu::Features::TIMESTAMP_QUERY`]. Without this call nothing of it exists: no query set, no buffer,
    /// no timestamp written. Whether the batches are timed.
    pub fn profile_batches(&mut self) -> bool {
        if self.profiler.is_none() && self.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            self.profiler = Some(Profiler { deferred: true, ..Profiler::new(&self.device, &self.queue) });
        }
        self.profiler.is_some()
    }

    /// A compute pass of the caller's in section `label`, timed when this device is profiled.
    pub fn profiled_pass<'e>(&self, enc: &'e mut wgpu::CommandEncoder, label: &'static str) -> wgpu::ComputePass<'e> {
        self.section(label);
        self.pass(enc)
    }

    /// The caller's copies (`copies` records them into `enc`) timed as section `label`, where the device can write timestamps between commands
    /// ([`wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS`]); otherwise recorded untimed.
    pub fn timed_copies(&self, enc: &mut wgpu::CommandEncoder, label: &'static str, copies: impl FnOnce(&mut wgpu::CommandEncoder)) {
        let stamps = self.profiler.as_ref().filter(|_| self.device.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS));
        let Some(p) = stamps else {
            copies(enc);
            return;
        };
        p.section.set(label);
        let Some(i) = p.next() else {
            copies(enc);
            return;
        };
        enc.write_timestamp(&p.set, i);
        copies(enc);
        enc.write_timestamp(&p.set, i + 1);
    }

    /// A queue submission of this renderer's or its caller's, counted while profiled.
    pub fn note_submit(&self) {
        if let Some(p) = &self.profiler {
            p.submits.set(p.submits.get() + 1);
        }
    }

    /// What the passes since the last reading cost (waits for them): `None` unless profiled ([`Gpu::profile_batches`]).
    pub fn take_profile(&self) -> Option<PassTimes> {
        let p = self.profiler.as_ref()?;
        p.collect(&self.device, &self.queue);
        let totals = p.totals.borrow();
        let mut passes: Vec<(&'static str, f64, u64)> = SECTION_ORDER.iter().filter_map(|k| totals.get(k).map(|&(ms, n)| (*k, ms, n))).collect();
        passes.extend(totals.iter().filter(|(k, _)| !SECTION_ORDER.contains(k)).map(|(k, &(ms, n))| (*k, ms, n)));
        let out = PassTimes { busy_ms: passes.iter().map(|p| p.1).sum(), span_ms: p.span.get().0, dispatches: p.timed.get(), submits: p.submits.get(), passes };
        drop(totals);
        p.reset();
        Some(out)
    }

    /// The splats the last view drew: those whose ellipse touched a tile, and the tile entries they made (reads the per-splat counts back:
    /// a bench's, never a frame's).
    pub fn last_view_counts(&self) -> anyhow::Result<(usize, u64)> {
        let s = self.splats.as_ref().with_context(|| tr("no Gaussians"))?;
        let counts: Vec<u32> = self.read(&s.counts, self.count)?;
        Ok((counts.iter().filter(|c| **c > 0).count(), counts.iter().map(|c| *c as u64).sum()))
    }

    /// The last view's tiles that had entries, and the most and the 99th percentile of entries such a tile walked (a bench's: reads the
    /// tile ranges back, batch 1229 kernels).
    pub fn last_view_tiles(&self) -> anyhow::Result<(usize, u32, u32)> {
        let i = self.image.as_ref().with_context(|| tr("nothing rendered"))?;
        let tile = if self.tile8_step { 8 } else { cpu::TILE };
        let tiles = (i.width.div_ceil(tile) * i.height.div_ceil(tile)) as usize;
        let ranges: Vec<u32> = self.read(&i.ranges, tiles * 2)?;
        let mut lengths: Vec<u32> = ranges.chunks_exact(2).map(|r| r[1].saturating_sub(r[0])).filter(|n| *n > 0).collect();
        lengths.sort_unstable();
        let at = |q: f64| lengths.get(((lengths.len().max(1) - 1) as f64 * q).round() as usize).copied().unwrap_or(0);
        Ok((lengths.len(), at(1.0), at(0.99)))
    }

    /// Memory this device can still use, bytes, on a training device: what Metal recommends it keeps to, less what it
    /// has allocated (this process's, Metal does not tell another's), and never more than the system has left, since
    /// the GPU and every program share the same RAM. Metal's own figure does not follow how full the RAM is: 12.1 GB on
    /// a 16 GB M3, whatever the others use.
    #[cfg(target_vendor = "apple")]
    pub fn free_memory(&self) -> Option<u64> {
        use objc2_metal::MTLDevice as _;
        self.wgpu_adapter.as_ref()?;
        // SAFETY: read-only queries of the device.
        let left = unsafe {
            let hal = self.device.as_hal::<wgpu::hal::api::Metal>()?;
            let raw = hal.raw_device();
            raw.recommendedMaxWorkingSetSize().saturating_sub(raw.currentAllocatedSize() as u64)
        };
        Some(crate::apple::available_memory().map_or(left, |system| system.min(left)))
    }

    /// Graphics memory this process can still take on this device's adapter, bytes (`VK_EXT_memory_budget`: the
    /// device-local heaps' budget less their usage): None on other APIs or without the extension. The usage is this
    /// process's alone, as the extension defines it, and whether the budget shrinks for what other programs hold is the
    /// driver's business: on NVIDIA 616.92 it did not (RECONSTRUCT-17, 14.9 GB "free" on a card with 6.9 GB free). So
    /// this is not the card's free memory; what the whole adapter holds is recorded beside it in the run's report
    /// ([`Gpu::memory_seen`]). What a run must have (its budget) still takes this figure until a run compares the two; what
    /// it can do without (the keyframes) takes [`Gpu::card_free`].
    #[cfg(not(target_vendor = "apple"))]
    pub fn free_memory(&self) -> Option<u64> {
        let free = self.process_headroom();
        let _ = self.memory_seen.get_or_init(|| self.memory_now(free));
        free
    }

    /// Graphics memory free on this device's adapter now, what the game and every other program hold counted
    /// ([`MemorySeen::card_free`]); on a Mac, [`Gpu::free_memory`].
    pub fn card_free(&self) -> Option<u64> {
        #[cfg(not(target_vendor = "apple"))]
        {
            self.memory_now(self.process_headroom()).card_free()
        }
        #[cfg(target_vendor = "apple")]
        {
            self.free_memory()
        }
    }

    /// What graphics memory looked like when the run first asked [`Gpu::free_memory`], `None` before it did.
    pub fn memory_seen(&self) -> Option<MemorySeen> {
        self.memory_seen.get().copied()
    }

    /// [`Gpu::free_memory`]'s figure, and what Windows says the whole adapter holds (every process).
    #[cfg(not(target_vendor = "apple"))]
    fn memory_now(&self, headroom: Option<u64>) -> MemorySeen {
        let (heap, luid) = self.heap_and_luid().unwrap_or((None, None));
        #[cfg(windows)]
        let adapter_used = luid.and_then(adapter_memory::dedicated_used);
        #[cfg(not(windows))]
        let adapter_used = {
            let _ = luid;
            None
        };
        MemorySeen { headroom, adapter_used, heap }
    }

    /// The largest device-local heap's size, and the adapter's LUID (Windows), from Vulkan.
    #[cfg(not(target_vendor = "apple"))]
    fn heap_and_luid(&self) -> Option<(Option<u64>, Option<[u8; 8]>)> {
        let adapter = self.wgpu_adapter.as_ref()?;
        // SAFETY: read-only queries of the adapter's physical device.
        unsafe {
            let hal = adapter.as_hal::<wgpu::hal::api::Vulkan>()?;
            let instance = hal.shared_instance().raw_instance();
            let physical = hal.raw_physical_device();
            let memory = instance.get_physical_device_memory_properties(physical);
            let heap = memory.memory_heaps_as_slice().iter().filter(|h| h.flags.contains(ash::vk::MemoryHeapFlags::DEVICE_LOCAL)).map(|h| h.size).max();
            let mut id = ash::vk::PhysicalDeviceIDProperties::default();
            let mut properties = ash::vk::PhysicalDeviceProperties2::default().push_next(&mut id);
            instance.get_physical_device_properties2(physical, &mut properties);
            let luid = (id.device_luid_valid == ash::vk::TRUE).then_some(id.device_luid);
            Some((heap, luid))
        }
    }

    #[cfg(not(target_vendor = "apple"))]
    fn process_headroom(&self) -> Option<u64> {
        let adapter = self.wgpu_adapter.as_ref()?;
        // SAFETY: read-only queries of the adapter's physical device.
        unsafe {
            let hal = adapter.as_hal::<wgpu::hal::api::Vulkan>()?;
            let instance = hal.shared_instance().raw_instance();
            let physical = hal.raw_physical_device();
            let extensions = instance.enumerate_device_extension_properties(physical).ok()?;
            if !extensions.iter().any(|e| e.extension_name_as_c_str() == Ok(ash::ext::memory_budget::NAME)) {
                return None;
            }
            let mut budget = ash::vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
            let heaps = {
                let mut properties = ash::vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
                instance.get_physical_device_memory_properties2(physical, &mut properties);
                properties.memory_properties
            };
            heaps.memory_heaps_as_slice().iter().enumerate().filter(|(_, h)| h.flags.contains(ash::vk::MemoryHeapFlags::DEVICE_LOCAL)).map(|(i, _)| budget.heap_budget[i].saturating_sub(budget.heap_usage[i])).max()
        }
    }

    /// Graphics memory a training run of `budget` Gaussians takes about, bytes: its per-Gaussian buffers
    /// ([`Gpu::training_bytes_per_gaussian`]) with half again for sort entries, and 256 MB of images and sort
    /// histograms.
    pub fn training_memory(&self, budget: usize) -> u64 {
        (budget * self.training_bytes_per_gaussian() * 3 / 2) as u64 + (256 << 20)
    }

    /// The bytes a training run's buffers hold per Gaussian of its budget: parameters and the two Adam moments,
    /// projections, tile counts and offsets, gradient sums, statistics, the 3D filter. 340 with four-byte sums. It
    /// counted 420 while a run also held the gradients of steps without Adam (64 bytes, which training never takes)
    /// and what a viewer's projection reads (32 bytes, of which it counted 16): at the three million of a long
    /// recording the run holds 290 MB less and this estimate is 360 MB lower, room for the budget beside VRChat
    /// (the worker cuts it to what is free) and for the keyframes on the device.
    fn training_bytes_per_gaussian(&self) -> usize {
        let sums = self.k.training.as_ref().map_or(4, |t| t.sums.slot_bytes()) as usize;
        2 * PACKED * 4 + 16 * 4 + 3 * 4 + GRAD2D * sums + 8 * 4 + 4
    }

    /// What this device keeps allocated for its views: the radix sort's room (entries) and the Gaussians its set's
    /// buffers hold. Both stay
    /// allocated until the device goes: the overlay's 3D view measures them per capture shown (`--world-sequence`).
    pub fn capacities(&self) -> (usize, usize) {
        (self.sort.as_ref().map_or(0, |s| s.cap), self.splats.as_ref().map_or(0, |s| s.cap))
    }

    /// Whether this device projects as a viewer does (shaders/project.wgsl: the guards, the confidence, the far field,
    /// the marks): a renderer always, a training device while its guards are on.
    fn shows_as_a_viewer(&self) -> bool {
        self.k.training.is_none() || self.guards
    }

    /// The gradient sums of a training device.
    pub fn sums(&self) -> Option<GradientSums> {
        self.k.training.as_ref().map(|t| t.sums)
    }

    /// Whether a viewer's last frames should be drawn again: steps after the first at an image size do not wait for
    /// their tile count while the sort has half again the room the last count needed, and a frame whose count turned
    /// out larger left entries out (the next step waits and draws it whole). Asks the device without waiting.
    pub fn needs_redraw(&mut self) -> bool {
        let _ = self.device.poll(wgpu::PollType::Poll);
        for slot in 0..RING {
            self.take_readback(slot);
        }
        self.redraw
    }

    fn build(device: wgpu::Device, queue: wgpu::Queue, adapter: String, sums: Option<GradientSums>, sum_lanes: u32, dx12: bool, sort8: bool) -> Self {
        // Every kernel writes its workgroup memory before reading it: without wgpu's zero-fill (one thread clearing
        // whole arrays), D3D's FXC compiles the raster kernel in moments instead of 40 s.
        let options = wgpu::PipelineCompilationOptions { zero_initialize_workgroup_memory: false, ..Default::default() };
        let mut pipes: HashMap<(&'static str, &'static str), wgpu::ComputePipeline> = HashMap::new();
        // Workgroups of 1024 (raster_present.wgsl's long tiles): only where the device allows them.
        let big_groups = device.limits().max_compute_invocations_per_workgroup >= 1024 && device.limits().max_compute_workgroup_size_z >= 4;
        let compile = |k: KernelSource| -> Vec<((&'static str, &'static str), wgpu::ComputePipeline)> {
            // Without wgpu's injected bounds, loop and division checks the passes run 5–25 % faster (backward, sort and
            // duplicate least, projection most). Every kernel bounds its own indices (the duplicate pass caps its
            // writes at the keys' length), and every loop ends.
            let desc = wgpu::ShaderModuleDescriptor { label: Some(k.name), source: wgpu::ShaderSource::Wgsl(k.code.into()) };
            // SAFETY: as above, no kernel reads or writes outside its buffers or loops forever.
            let module = unsafe { device.create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked()) };
            k.entries
                .iter()
                .filter(|entry| big_groups || !entry.starts_with("forward_present_long"))
                .map(|&entry| {
                    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(entry),
                        layout: None,
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: options.clone(),
                        cache: None,
                    });
                    ((k.name, entry), pipeline)
                })
                .collect()
        };
        // The modules compile on every core (the driver turns each pipeline into machine code on its own): a training
        // device's 39 pipelines took 0.8 s on one.
        {
            use rayon::prelude::*;
            let built: Vec<_> = kernel_sources(sums, sum_lanes)
                .into_iter()
                .filter(|k| sort8 || k.name != "sort train")
                .map(|k| if dx12 { flattened_on_dx12(k) } else { k })
                .collect::<Vec<_>>()
                .into_par_iter()
                .map(compile)
                .collect();
            pipes.extend(built.into_iter().flatten());
        }
        let mut pipe = |module: &'static str, entry: &'static str| pipes.remove(&(module, entry)).expect("a kernel of kernel_sources");
        let training = sums.map(|sums| Training {
            sums,
            masked: None,
            sort_train: sort8.then(|| SortTrain {
                count: pipe("sort train", "count_blocks8"),
                scan_hist_digits: pipe("sort train", "scan_hist_digits"),
                scan_digits: pipe("sort train", "scan_digits"),
                scatter: pipe("sort train", "scatter_blocks8"),
            }),
            backward: pipe("raster backward", "backward"),
            backward_blocks: pipe("raster backward", "backward_blocks"),
            backward_blocks_color: pipe("raster backward", "backward_blocks_color"),
            backward8_color: pipe("raster backward 8", "backward_color"),
            backward8_depth: pipe("raster backward 8", "backward_depth"),
            backward8_depth_stats: pipe("raster backward 8", "backward_depth_stats"),
            loss_color: pipe("loss", "color"),
            ssim_partials: pipe("ssim", "ssim_partials"),
            ssim_gradient: pipe("ssim", "ssim_gradient"),
            robust_residual: pipe("robust", "residual"),
            robust_inliers: pipe("robust", "inliers"),
            depth_loss: pipe("depth_loss", "main"),
            project_backward: pipe("project_backward", "main"),
            project_backward_adam: pipe("project_backward adam", "main"),
            project_backward_adam_lazy: pipe("project_backward adam", "main_lazy"),
            adam_flush: pipe("project_backward adam", "adam_flush"),
            total_with_vis: pipe("scan", "total_with_vis"),
            relocate_classify: pipe("relocate", "classify"),
            relocate_adjust: pipe("relocate", "adjust"),
            relocate_copy: pipe("relocate", "copy"),
            relocate_spawn: pipe("relocate", "spawn"),
            reorder: pipe("reorder", "main"),
            squared_error: pipe("loss", "squared_error"),
            visibility: pipe("raster visibility", "visibility"),
            visibility_over: pipe("raster visibility", "visibility_over"),
            contribution: pipe("raster contribution", "contribution"),
            contribution_fold: pipe("contribution fold", "main"),
            filter_3d: pipe("filter3d", "main"),
            seen: pipe("seen", "main"),
            sky_gradient: pipe("sky gradient", "gradient"),
            sky_adam: pipe("sky adam", "adam"),
            sky_adam_dirty: pipe("sky adam", "adam_dirty"),
            project_cull: pipe("project cull", "project_cull"),
            project_cull_lazy: pipe("project cull", "project_cull_lazy"),
            prep_cand: pipe("project cull", "prep_cand"),
            project: pipe("project split", "project_split"),
            project_lazy: pipe("project split", "project_split_lazy"),
            duplicate_visible: pipe("duplicate split", "duplicate_visible"),
            duplicate_big: pipe("duplicate split", "duplicate_big"),
            project_cull8: pipe("project cull 8", "project_cull"),
            project_cull_lazy8: pipe("project cull 8", "project_cull_lazy"),
            project8: pipe("project split 8", "project_split"),
            project_lazy8: pipe("project split 8", "project_split_lazy"),
            project_big8: pipe("big tiles 8", "project_big"),
            duplicate_visible8: pipe("duplicate split 8", "duplicate_visible"),
            duplicate_big8: pipe("duplicate split 8", "duplicate_big"),
            forward8: pipe("raster forward 8", "forward"),
            backward8: pipe("raster backward 8", "backward"),
            forward_nested: pipe("raster forward nested", "forward_nested"),
            forward_nested8: pipe("raster forward nested 8", "forward_nested"),
            forward_nested_depth8: (!dx12).then(|| pipe("raster forward nested 8", "forward_nested_depth")),
            forward_scene: (!dx12).then(|| pipe("raster forward nested", "forward_nested_scene")),
            forward_scene8: (!dx12).then(|| pipe("raster forward nested 8", "forward_nested_scene")),
        });
        let k = Kernels {
            project: pipe("project", "main"),
            scan_blocks: pipe("scan", "scan_blocks"),
            add_sums: pipe("scan", "add_sums"),
            total: pipe("scan", "total"),
            ranges: pipe("ranges", "main"),
            forward: pipe("raster forward", "forward"),
            present: pipe("present", "main"),
            present_alpha: pipe("present alpha", "main"),
            sky_composite: pipe("sky composite", "composite"),
            sort_blocks_count: pipe("sort viewer", "count_blocks"),
            sort_blocks_scan: pipe("sort viewer", "scan_hist"),
            sort_blocks_scatter: pipe("sort viewer", "scatter_blocks"),
            big_count: pipe("big tiles", "project_big"),
            big_duplicate: pipe("big entries", "duplicate_split"),
            big_duplicate_rest: pipe("big entries", "duplicate_big"),
            forward_present: pipe("raster present", "forward_present"),
            forward_present_alpha: pipe("raster present", "forward_present_alpha"),
            forward_present_long: big_groups.then(|| pipe("raster present", "forward_present_long")),
            forward_present_long_alpha: big_groups.then(|| pipe("raster present", "forward_present_long_alpha")),
            training,
        };
        Self::with_kernels(device, queue, adapter, k)
    }

    /// Another renderer on this one's device with its pipelines: its own set and its own picture, for the cost of a few small buffers (a page
    /// of captures' cards, each a small view of its own, batch 1233). None of a training device's.
    pub fn sibling(&self) -> Self {
        let mut gpu = Self::with_kernels(self.device.clone(), self.queue.clone(), self.adapter.clone(), Kernels { training: None, ..self.k.clone() });
        gpu.guards = true;
        gpu
    }

    fn with_kernels(device: wgpu::Device, queue: wgpu::Queue, adapter: String, k: Kernels) -> Self {
        let no_sky = storage(&device, "no sky", 16);
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: std::mem::size_of::<Frame>() as u64,
            // COPY_SRC: Gpu::lab_raster_dump reads it back.
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let total_staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("total staging"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let total_out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("total"),
            size: 32,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let vis_meta = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("visible meta"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let cand_meta = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("candidate meta"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let adam_sched = AdamSchedule::new(&device);
        // A uniform: the projection's storage buffers are a plain device's most already (ViewerBuffers::marks).
        let cell_flags = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cell flags"),
            size: (16 + crate::cull::FLAG_WORDS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let probe_bytes = (crate::dof::BINS * 4) as u64;
        let probe_bins = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("focus probe"),
            size: probe_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let probes = (0..2)
            .map(|_| Probe {
                buffer: device.create_buffer(&wgpu::BufferDescriptor { label: Some("focus probe readback"), size: probe_bytes, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                state: Default::default(),
                seq: 0,
            })
            .collect();
        let ring = (0..RING)
            .map(|_| Readback {
                buffer: device.create_buffer(&wgpu::BufferDescriptor { label: Some("total readback"), size: 16, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                state: Default::default(),
                submission: None,
                size: (0, 0),
                cap: 0,
            })
            .collect();
        Self {
            adapter,
            device,
            queue,
            k,
            splats: None,
            image: None,
            image_room: (0, 0),
            sort: None,
            samples: None,
            scan_levels: Vec::new(),
            frame,
            total_staging,
            total_out,
            vis_meta,
            cand_meta,
            adam_sched,
            adam_lazy: std::cell::Cell::new(false),
            lazy_base: std::cell::Cell::new(0),
            #[cfg(test)]
            disable_lazy_adam: false,
            #[cfg(test)]
            forget_adam_flush: false,
            #[cfg(test)]
            disable_dirty_sky: false,
            ring,
            ring_next: 0,
            estimates: Vec::new(),
            count: 0,
            step: 0,
            opacity_reg: 0.0,
            scale_reg: 0.0,
            regularise_unseen: false,
            adam_restart: false,
            birth_stats: 0,
            noise: 0.0,
            noise_gate: false,
            noise_visible: false,
            guards: false,
            confidence: Confidence::default(),
            far: FarField::default(),
            dof: DepthOfField::default(),
            probe: None,
            cells: None,
            cell_flags,
            cull: true,
            culled: std::cell::Cell::new((0, 0)),
            probes,
            probe_bins,
            probe_seq: 0,
            probe_taken: 0,
            sky: None,
            sky_lr: 0.01,
            no_sky,
            filter_2d: [cpu::FILTER_2D as f32; 2],
            overflows: 0,
            redraw: false,
            profiler: None,
            governor: None,
            paced_before: Default::default(),
            memory_seen: Default::default(),
            paced: [std::time::Duration::from_millis(2); 3],
            wgpu_adapter: None,
            integrated: false,
            errors: Default::default(),
            visibility_over: 0.0,
            visibility_sum: false,
            clamp_colors: false,
            keyframes: Vec::new(),
            resident_target: None,
            resident_view: None,
            big: None,
            long_tiles: None,
            present_into: None,
            tile8_step: false,
            tile8_all: false,
            nested_forward: false,
            #[cfg(test)]
            forward_whole: false,
            reference_backward: false,
            masks: Vec::new(),
            step_mask: None,
            reserved: 0,
            uniforms: Default::default(),
            binds: Default::default(),
            pause: None,
        }
    }

    fn training(&self) -> anyhow::Result<&Training> {
        self.k.training.as_ref().with_context(|| tr("this GPU only renders"))
    }

    /// The GPU error a training device reported, if any (it stays: nothing after it can be trusted).
    fn check(&self) -> anyhow::Result<()> {
        match self.errors.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            Some(e) => bail!("{}", tr!("GPU error: {error}", error = e)),
            None => Ok(()),
        }
    }

    /// Runs `f` with the device's out-of-memory and validation errors caught and returned. Training devices already
    /// record uncaptured and device-lost errors in `self.errors`, avoiding per-step push/pop error-scope round-trips;
    /// viewer renderers on someone else's device keep error scopes so wgpu's default handler never panics.
    fn caught<T>(&mut self, f: impl FnOnce(&mut Self) -> anyhow::Result<T>) -> anyhow::Result<T> {
        if self.k.training.is_some() {
            let out = f(self);
            self.check()?;
            return out;
        }
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let invalid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let out = f(self);
        // Popped in reverse order, as scopes must be.
        let invalid = block_on(invalid.pop());
        let memory = block_on(memory.pop());
        match invalid.or(memory) {
            Some(e) => Err(anyhow!("{}", tr!("GPU error: {error}", error = e))),
            None => out,
        }
    }

    fn bind(&self, pipeline: &wgpu::ComputePipeline, entries: &[(u32, &wgpu::Buffer)]) -> wgpu::BindGroup {
        let layout = pipeline.get_bind_group_layout(0);
        let entries: Vec<wgpu::BindGroupEntry> = entries.iter().map(|(b, buf)| wgpu::BindGroupEntry { binding: *b, resource: buf.as_entire_binding() }).collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries: &entries })
    }

    /// [`Gpu::bind`] kept for the next steps (only for buffers that live across steps), zero-alloc on hits.
    fn bind_cached(&self, pipeline: &wgpu::ComputePipeline, entries: &[(u32, &wgpu::Buffer)]) -> wgpu::BindGroup {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        pipeline.hash(&mut h);
        entries.len().hash(&mut h);
        for &(slot, buf) in entries {
            slot.hash(&mut h);
            buf.hash(&mut h);
        }
        let hash = h.finish();
        if let Some(bucket) = self.binds.borrow().get(&hash) {
            for ((p, e), bg) in bucket {
                if p == pipeline && e.len() == entries.len() && e.iter().zip(entries).all(|((s1, b1), &(s2, b2))| *s1 == s2 && b1 == b2) {
                    return bg.clone();
                }
            }
        }
        let bg = self.bind(pipeline, entries);
        let key = (pipeline.clone(), entries.iter().map(|&(b, buf)| (b, buf.clone())).collect::<Vec<_>>());
        self.binds.borrow_mut().entry(hash).or_default().push((key, bg.clone()));
        bg
    }

    /// Drops the kept bind groups (and with them the buffers they hold): some buffer was just replaced.
    fn forget_binds(&self) {
        self.binds.borrow_mut().clear();
    }

    fn uniform<T: Pod>(&self, v: &T) -> wgpu::Buffer {
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(v), usage: wgpu::BufferUsages::UNIFORM })
    }

    /// A step's parameter block in the buffer kept for `key` (one per use within a submission: a buffer written twice
    /// before a submit holds only the second value). Skips `queue.write_buffer` when the bytes match the last upload.
    fn uniform_at<T: Pod>(&self, key: (&'static str, usize), v: &T) -> wgpu::Buffer {
        let bytes = bytemuck::bytes_of(v);
        let size = (bytes.len() as u64).next_multiple_of(16);
        let mut map = self.uniforms.borrow_mut();
        if let Some((b, last)) = map.get_mut(&key) {
            if b.size() == size {
                if last.as_slice() != bytes {
                    self.queue.write_buffer(b, 0, bytes);
                    last.clear();
                    last.extend_from_slice(bytes);
                }
                return b.clone();
            }
        }
        let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(key.0), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let replaced = map.insert(key, (b.clone(), bytes.to_vec())).is_some();
        drop(map);
        if replaced {
            self.forget_binds();
        }
        self.queue.write_buffer(&b, 0, bytes);
        b
    }

    /// Names the passes dispatched from now on (profiling).
    fn section(&self, label: &'static str) {
        if let Some(p) = &self.profiler {
            p.section.set(label);
        }
    }

    fn pass<'e>(&self, enc: &'e mut wgpu::CommandEncoder) -> wgpu::ComputePass<'e> {
        let writes = self.profiler.as_ref().and_then(|p| p.next().map(|i| (p, i)));
        enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: None,
            timestamp_writes: writes.map(|(p, i)| wgpu::ComputePassTimestampWrites { query_set: &p.set, beginning_of_pass_write_index: Some(i), end_of_pass_write_index: Some(i + 1) }),
        })
    }

    fn dispatch(&self, enc: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup, (x, y): (u32, u32)) {
        let mut pass = self.pass(enc);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups(x, y, 1);
    }

    /// A dispatch inside an open compute pass: a section's dispatches share one pass (batch 1229, kernels), wgpu still orders them.
    fn dispatch_in(&self, pass: &mut wgpu::ComputePass<'_>, pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup, (x, y): (u32, u32)) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups(x, y, 1);
    }

    /// [`Gpu::dispatch_in`] over the workgroups the `total` kernel wrote at byte `offset` of its output (8: 256 entries a workgroup, 20:
    /// 2048).
    fn dispatch_indirect_in(&self, pass: &mut wgpu::ComputePass<'_>, pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup, offset: u64) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups_indirect(&self.total_out, offset);
    }

    /// [`Gpu::dispatch_in`] over indirect workgroups in `buf` at byte `offset`.
    fn dispatch_indirect_buf_in(&self, pass: &mut wgpu::ComputePass<'_>, pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup, buf: &wgpu::Buffer, offset: u64) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups_indirect(buf, offset);
    }

    /// A dispatch over indirect workgroups in `buf` at byte `offset`.
    fn dispatch_indirect_buf(&self, enc: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup, buf: &wgpu::Buffer, offset: u64) {
        let mut pass = self.pass(enc);
        self.dispatch_indirect_buf_in(&mut pass, pipeline, bind, buf, offset);
    }

    /// A dispatch over the workgroups the `total` kernel wrote (256-wide, over the clamped count).
    fn dispatch_counted(&self, enc: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup) {
        self.dispatch_indirect_buf(enc, pipeline, bind, &self.total_out, 8);
    }

    /// Parameters for lazy Adam catch-up (`adam_catchup.wgsl`) up to `target_step`, including exact Cauchy-Schwarz
    /// pre-catchup drift margins for culling before reading `m1`/`m2`.
    fn lazy_info(&self, target_step: u32) -> LazyInfo {
        const B1: f64 = 0.9;
        const B2: f64 = 0.999;
        let q = B1 / B2.sqrt();
        let base = self.lazy_base.get();
        let span = target_step.saturating_sub(base);
        let (pos_pad, dead_logit, scale_mult2) = if span == 0 {
            (0.0f32, -5.545f32, 1.0f32)
        } else {
            let sum_q = (q * (1.0 - q.powi(span.min(256) as i32)) / (1.0 - q)) as f32;
            let factor = 8.0 * sum_q;
            // sqrt(3) bounds |dot(r, Δp)| for any unit camera axis r when each world coordinate drifts by <= factor * lr.
            let pos = 1.7321 * factor * self.adam_sched.span_max_lr[0];
            let scale2 = (2.0 * factor * self.adam_sched.span_max_lr[1]).min(8.0).exp();
            let dead = -5.545 - factor * self.adam_sched.span_max_lr[2];
            (pos, dead, scale2)
        };
        LazyInfo {
            steps: [base, target_step, 0, self.count as u32],
            beta: [B1 as f32, B2 as f32, 1e-15, 0.0],
            margin: [pos_pad, dead_logit, scale_mult2, 0.0],
        }
    }

    /// Starts a lazy Adam span at the current `self.step` (all `m1[4*i + 3].y` tags are currently 0).
    fn begin_lazy(&mut self) {
        let base = self.step;
        self.adam_lazy.set(true);
        self.lazy_base.set(base);
        self.adam_sched.span_max_lr = [0.0; 3];
        if self.adam_sched.ensure(&self.device, &self.queue, base + 1) {
            self.forget_binds();
        }
    }

    /// Appends step `step`'s learning rates and exact bias-correction factors to `adam_sched`.
    fn record_adam_lr(&mut self, step: u32, lr: LearningRates) {
        if self.adam_sched.ensure(&self.device, &self.queue, step) {
            self.forget_binds();
        }
        let c1 = 1.0 - 0.9f32.powf(step as f32);
        let c2 = 1.0 - 0.999f32.powf(step as f32);
        self.adam_sched.span_max_lr[0] = self.adam_sched.span_max_lr[0].max(lr.means);
        self.adam_sched.span_max_lr[1] = self.adam_sched.span_max_lr[1].max(lr.log_scales);
        self.adam_sched.span_max_lr[2] = self.adam_sched.span_max_lr[2].max(lr.opacity);
        let entry: [f32; 8] = [lr.means, lr.log_scales, lr.rotations, lr.opacity, lr.colors, c1, c2, 0.0];
        self.queue.write_buffer(&self.adam_sched.buf, u64::from(step) * 32, bytemuck::cast_slice(&entry));
    }

    /// Catches up every unseen Gaussian to `self.step` and clears all step tags in `m1[4*i + 3].y`, inside `enc`.
    fn flush_adam_into(&self, enc: &mut wgpu::CommandEncoder) {
        if !self.adam_lazy.get() {
            return;
        }
        #[cfg(test)]
        if self.forget_adam_flush {
            return;
        }
        self.adam_lazy.set(false);
        let (Some(t), Some(s)) = (self.k.training.as_ref(), self.splats.as_ref()) else {
            return;
        };
        if self.count == 0 {
            return;
        }
        let info = self.uniform_at(("lazy_flush", 0), &self.lazy_info(self.step));
        let bind = self.bind_cached(&t.adam_flush, &[(1, &s.params), (6, &s.m1), (7, &s.m2), (11, &self.adam_sched.buf), (12, &info)]);
        self.section("adam flush");
        self.dispatch(enc, &t.adam_flush, &bind, groups(self.count));
    }

    /// Standalone [`Self::flush_adam_into`] before CPU readbacks or mutations.
    fn flush_adam(&self) {
        if !self.adam_lazy.get() {
            return;
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.flush_adam_into(&mut enc);
        self.queue.submit([enc.finish()]);
    }

    /// Whether a pause was asked for, as the failure the rounds of renders stop with.
    pub fn stop_if_paused(&self) -> anyhow::Result<()> {
        if self.pause.as_ref().is_some_and(|p| p.asked()) {
            return Err(crate::checkpoint::Interrupted.into());
        }
        Ok(())
    }

    // Keep checkpoints and the CPU optimizer in f32. Expanded bfloat16 values round-trip exactly.
    fn read_moments(&self, buffer: &wgpu::Buffer, n: usize) -> anyhow::Result<Vec<f32>> {
        Ok(self.read::<u16>(buffer, n * PACKED)?.into_iter().map(|m| f32::from_bits(u32::from(m) << 16)).collect())
    }

    fn write_moments(&self, buffer: &wgpu::Buffer, values: &[f32]) {
        let packed: Vec<u16> = values.iter().map(|m| (m.to_bits().wrapping_add(0x8000) >> 16) as u16).collect();
        self.queue.write_buffer(buffer, 0, bytemuck::cast_slice(&packed));
    }

    /// Everything the steps carry from one to the next on the device, once all of them have run: the parameters as they
    /// are packed there, each Gaussian's own restart slot too (crate::gaussians::RESTART_SLOT, which an upload zeroes),
    /// the Adam moments and the statistics since the last relocation round. The gradient sums are not part of it: the
    /// backward pass clears them with each step.
    pub fn training_state(&self) -> anyhow::Result<crate::checkpoint::TrainingBuffers> {
        self.flush_adam();
        let s = self.splats.as_ref().with_context(|| tr("nothing uploaded"))?;
        let n = self.count;
        Ok(crate::checkpoint::TrainingBuffers {
            params: self.read(&s.params, n * PACKED)?,
            m1: self.read_moments(&s.m1, n)?,
            m2: self.read_moments(&s.m2, n)?,
            stats: self.read(&s.stats, n * 8)?,
        })
    }

    /// Puts back what [`Gpu::training_state`] read: the next step goes on as if the device had never gone.
    pub fn restore_training(&mut self, state: &crate::checkpoint::TrainingBuffers) {
        self.adam_lazy.set(false);
        self.forget_counts();
        if let Err(e) = self.caught(|gpu| {
            let n = state.params.len() / PACKED;
            if gpu.splats.as_ref().is_none_or(|s| s.cap < n) {
                gpu.splats = Some(gpu.splat_buffers(n));
                gpu.forget_binds();
            }
            gpu.ensure_viewer_buffers();
            let s = gpu.splats.as_ref().expect("allocated");
            gpu.queue.write_buffer(&s.params, 0, bytemuck::cast_slice(&state.params));
            gpu.write_moments(&s.m1, &state.m1);
            gpu.write_moments(&s.m2, &state.m2);
            gpu.queue.write_buffer(&s.stats, 0, bytemuck::cast_slice(&state.stats));
            if let Some(v) = &s.viewer {
                let unknown = Seen::UNKNOWN;
                let seen = vec![[unknown.weight, unknown.views as f32, unknown.sectors as f32, unknown.rate, unknown.beyond, 0.0, 0.0, 0.0]; n];
                gpu.queue.write_buffer(&v.seen, 0, bytemuck::cast_slice(&seen));
                gpu.queue.write_buffer(&v.marks, 0, &vec![0u8; n.div_ceil(4) * 4]);
            }
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            enc.clear_buffer(&s.grad2d, 0, None);
            enc.clear_buffer(&s.filter, 0, None);
            gpu.queue.submit([enc.finish()]);
            gpu.count = n;
            Ok(())
        }) {
            self.errors.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(|| format!("{e:#}"));
        }
    }

    /// The sky map's texels and Adam moments, or `None` without a map trained on this device.
    pub fn sky_learning(&self) -> anyhow::Result<Option<crate::checkpoint::SkyLearningState>> {
        let Some((s, l)) = self.sky.as_ref().and_then(|s| Some((s, s.learning.as_ref()?))) else { return Ok(None) };
        let n = s.width as usize * (s.width as usize / 2);
        Ok(Some(crate::checkpoint::SkyLearningState { width: s.width, texels: self.read(&s.texels, n)?, m1: self.read(&l.m1, n)?, m2: self.read(&l.m2, n)? }))
    }

    /// Puts back what [`Gpu::sky_learning`] read.
    pub fn restore_sky_learning(&mut self, state: Option<&crate::checkpoint::SkyLearningState>) -> anyhow::Result<()> {
        let Some(state) = state else { return Ok(()) };
        let rgb: Vec<[f32; 3]> = state.texels.iter().map(|t| [t[0], t[1], t[2]]).collect();
        self.set_sky(Some((state.width, &rgb)))?;
        let s = self.sky.as_ref().expect("just set");
        let l = s.learning.as_ref().with_context(|| tr("a sky map's learning on a device that does not train"))?;
        self.queue.write_buffer(&s.texels, 0, bytemuck::cast_slice(&state.texels));
        self.queue.write_buffer(&l.m1, 0, bytemuck::cast_slice(&state.m1));
        self.queue.write_buffer(&l.m2, 0, bytemuck::cast_slice(&state.m2));
        Ok(())
    }

    /// Uploads a new set of Gaussians (Adam moments and statistics start at zero).
    pub fn upload(&mut self, g: &Gaussians) {
        // Counts of the previous set say nothing about this one.
        self.forget_counts();
        if self.k.training.is_none() {
            // A viewer's new set (the overlay's 3D view loads every capture shown on one device): the room the sets before
            // it needed goes with them. Kept, the sort stayed the largest set's ever shown and every later frame sorted over
            // it (the histograms and their scans are laid out by the room, not the count: request 18, "my FPS gets lower
            // and lower" from capture to capture), and the set's buffers stayed the largest set's. This set's first frame
            // sizes its own sort (it waits for its count, as the first frame of a set always did).
            self.sort = None;
            if self.splats.as_ref().is_some_and(|s| s.cap > viewer_room(g.len())) {
                self.splats = None;
            }
            self.forget_binds();
        }
        self.upload_with_moments(g, None);
    }

    /// A viewer's marks of the Gaussians uploaded, one byte each in their order (crate::edit::Edit::view_marks): 0 as
    /// trained, 1 selected (tinted, project.wgsl's SELECTED), 2 to 127 left out (hidden or deleted; an edit only ever
    /// writes 2), 128 to 255 faded, as opaque as trained at 128 down to nothing at 255 (the edge of a capture the
    /// overlay shows small: its own renderer is the only writer of those). An upload clears them. A quarter of the
    /// bytes of one float per Gaussian: 0.75 MB for three million, written again whole with each change of a selection
    /// (a brush stroke's), which costs a frame nothing.
    pub fn set_marks(&mut self, marks: &[u8]) {
        let Some(v) = self.splats.as_ref().and_then(|s| s.viewer.as_ref()) else { return };
        let n = self.count.min(marks.len());
        let mut words = vec![0u8; self.count.div_ceil(4) * 4];
        words[..n].copy_from_slice(&marks[..n]);
        self.queue.write_buffer(&v.marks, 0, &words);
    }

    /// The buffer of the uploaded Gaussians' parameters ([`PACKED`] floats each, in their order) and how many there are: what
    /// crate::lights_gpu writes their colours into (slots 11 to 13).
    pub fn splats_buffer(&self) -> Option<(&wgpu::Buffer, usize)> {
        self.splats.as_ref().map(|s| (&s.params, self.count))
    }

    /// Makes what a viewer's projection reads for the set's buffers, on a device that shows as one and has none yet (a
    /// training device whose guards came on since its buffers were made).
    fn ensure_viewer_buffers(&mut self) {
        if !self.shows_as_a_viewer() {
            return;
        }
        if let Some(s) = self.splats.as_mut().filter(|s| s.viewer.is_none()) {
            s.viewer = Some(ViewerBuffers::new(&self.device, s.cap));
        }
    }

    /// Uploads Gaussians with their Adam moments (packed like the parameters): the same set after relocation. A set
    /// the device cannot hold fails the next step (and readback) instead of panicking here.
    pub fn upload_with_moments(&mut self, g: &Gaussians, moments: Option<(&[f32], &[f32])>) {
        let training = self.k.training.is_some();
        if !training {
            // A renderer's only errors are its own uploads': this one starts over.
            *self.errors.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
        if let Err(e) = self.caught(|gpu| {
            gpu.upload_inner(g, moments);
            Ok(())
        }) {
            self.errors.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(|| format!("{e:#}"));
        }
    }

    fn upload_inner(&mut self, g: &Gaussians, moments: Option<(&[f32], &[f32])>) {
        self.adam_lazy.set(false);
        let n = g.len();
        let training = self.k.training.is_some();
        let fresh = self.splats.as_ref().is_none_or(|s| s.cap < n);
        if fresh {
            self.splats = Some(self.splat_buffers(n));
            self.forget_binds();
        }
        self.ensure_viewer_buffers();
        let s = self.splats.as_ref().expect("allocated");
        self.queue.write_buffer(&s.params, 0, bytemuck::cast_slice(&g.pack()));
        let filter: Vec<f32> = (0..n).map(|i| g.filter(i)).collect();
        self.queue.write_buffer(&s.filter, 0, bytemuck::cast_slice(&filter));
        if let Some(v) = &s.viewer {
            let seen: Vec<[f32; 8]> = (0..n).map(|i| g.seen(i)).map(|s| [s.weight, s.views as f32, s.sectors as f32, s.rate, s.beyond, 0.0, 0.0, 0.0]).collect();
            self.queue.write_buffer(&v.seen, 0, bytemuck::cast_slice(&seen));
            // A new set: nothing marked.
            self.queue.write_buffer(&v.marks, 0, &vec![0u8; n.div_ceil(4) * 4]);
        }
        // A viewer's cells (crate::cull): a training device's steps move the Gaussians, and it culls nothing.
        self.cells = None;
        if let (Some(v), false) = (&s.viewer, training) {
            let (ids, cells) = crate::cull::build(g);
            self.queue.write_buffer(&v.marks, u64::from(v.cells_at) * 4, bytemuck::cast_slice(&ids));
            self.cells = Some(cells);
        }
        if training {
            let mut enc = self.device.create_command_encoder(&Default::default());
            match moments {
                Some((m1, m2)) => {
                    self.write_moments(&s.m1, m1);
                    self.write_moments(&s.m2, m2);
                }
                None => {
                    enc.clear_buffer(&s.m1, 0, None);
                    enc.clear_buffer(&s.m2, 0, None);
                }
            }
            enc.clear_buffer(&s.stats, 0, None);
            if !fresh {
                // The backward's sums start at zero (project_backward clears what it reads after each step).
                enc.clear_buffer(&s.grad2d, 0, None);
            }
            self.queue.submit([enc.finish()]);
        }
        self.count = n;
    }

    fn read<T: Pod>(&self, buffer: &wgpu::Buffer, count: usize) -> anyhow::Result<Vec<T>> {
        let bytes = (count * std::mem::size_of::<T>()) as u64;
        if bytes == 0 {
            return Ok(Vec::new());
        }
        self.check()?;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: bytes.next_multiple_of(4),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(buffer, 0, &staging, 0, bytes.next_multiple_of(4));
        self.queue.submit([enc.finish()]);
        // 0 waiting, 1 mapped, 2 failed.
        let state = Arc::new(AtomicU32::new(0));
        {
            let state = state.clone();
            staging.map_async(wgpu::MapMode::Read, .., move |r| state.store(if r.is_ok() { 1 } else { 2 }, Ordering::SeqCst));
        }
        wait_for_gpu(&self.device, "a buffer's read-back")?; // i18n: not shown (a detail of a GPU error)
        // An error since (out of memory, a lost device) means what came back is not the result.
        self.check()?;
        anyhow::ensure!(state.load(Ordering::SeqCst) == 1, "{}", tr("the GPU did not hand its results back (was the device lost?)"));
        let view = staging.get_mapped_range(..).map_err(|e| anyhow!("{}", tr!("reading back from the GPU: {error}", error = format!("{e:?}"))))?;
        let out = bytemuck::cast_slice::<u8, T>(&view[..bytes as usize]).to_vec();
        drop(view);
        staging.unmap();
        Ok(out)
    }

    /// The Gaussians, their Adam moments and densification statistics (packed).
    pub fn download(&self) -> anyhow::Result<Download> {
        self.flush_adam();
        let s = self.splats.as_ref().with_context(|| tr("nothing uploaded"))?;
        let n = self.count;
        let m1: Vec<f32> = self.read_moments(&s.m1, n)?;
        let m2: Vec<f32> = self.read_moments(&s.m2, n)?;
        let stats: Vec<[f32; 8]> = self.read(&s.stats, n)?;
        Ok((self.download_params()?, m1, m2, stats))
    }

    /// The Gaussians alone, with their 3D filters (a finished run's result: its Adam moments and statistics stay on the
    /// device).
    pub fn download_params(&self) -> anyhow::Result<Gaussians> {
        self.flush_adam();
        let s = self.splats.as_ref().with_context(|| tr("nothing uploaded"))?;
        let mut g = Gaussians::unpack(&self.read::<f32>(&s.params, self.count * PACKED)?);
        g.filter_3d = self.read(&s.filter, self.count)?;
        Ok(g)
    }

    /// Sets every Gaussian's 3D filter (cpu::filter_3d) from the cameras that train it: `scale` / ν̂², with ν̂ the
    /// highest focal / depth among those that see its centre; 0 for one none sees, and for every one with `scale` 0.
    pub fn update_filter_3d(&mut self, cams: &[Camera], scale: f32) -> anyhow::Result<()> {
        self.check()?;
        let t = self.training()?;
        let s = self.splats.as_ref().with_context(|| tr("no Gaussians"))?;
        let n = self.count;
        let mut enc = self.device.create_command_encoder(&Default::default());
        if scale <= 0.0 || cams.is_empty() {
            enc.clear_buffer(&s.filter, 0, None);
        } else if n > 0 {
            self.flush_adam_into(&mut enc);
            let views: Vec<[f32; 20]> = cams
                .iter()
                .map(|c| {
                    let mut v = [0f32; 20];
                    for r in 0..3 {
                        v[r * 4..r * 4 + 3].copy_from_slice(&c.r[r]);
                        v[r * 4 + 3] = c.t[r];
                    }
                    v[12..16].copy_from_slice(&[c.fx, c.fy, c.cx, c.cy]);
                    v[16..18].copy_from_slice(&[c.width as f32, c.height as f32]);
                    v
                })
                .collect();
            let views = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("filter cameras"), contents: bytemuck::cast_slice(&views), usage: wgpu::BufferUsages::STORAGE });
            let info = self.uniform(&[n as u32, cams.len() as u32, scale.to_bits(), (cpu::NEAR as f32).to_bits()]);
            let bind = self.bind(&t.filter_3d, &[(0, &info), (1, &s.params), (2, &views), (3, &s.filter)]);
            self.section("filter_3d");
            self.dispatch(&mut enc, &t.filter_3d, &bind, groups(n));
        }
        self.queue.submit([enc.finish()]);
        Ok(())
    }

    /// Makes the splat buffers of the next uploads hold at least `n` Gaussians: a run that knows its budget never
    /// grows them (growing copies the set, and holds two for a moment).
    pub fn reserve(&mut self, n: usize) {
        self.reserved = n;
    }

    /// Buffers for at least `n` Gaussians (or the room [`Gpu::reserve`] asked for), else half again. A renderer keeps
    /// no room to spare (a viewer loads once) and no training buffers; a training device none of a viewer's unless
    /// it shows as one, and no gradients until a step asks for them alone.
    /// A training device's buffers, or a viewer's for a set of `n` (exactly `n`: a new set larger than half of that
    /// reuses them, a smaller one gets its own, [`Gpu::upload`]).
    fn splat_buffers(&self, n: usize) -> SplatBuffers {
        let slot_bytes = self.k.training.as_ref().map(|t| t.sums.slot_bytes());
        let cap = match slot_bytes {
            Some(_) if self.reserved >= n => self.reserved.max(1024),
            Some(_) => (n + n / 2).max(1024),
            None => n.max(1),
        };
        let d = &self.device;
        let f = |count: usize| (count * 4) as u64;
        let t = |count: usize| if slot_bytes.is_some() { f(count) } else { 0 };
        SplatBuffers {
            cap,
            params: storage(d, "params", f(cap * PACKED)),
            grads: None,
            m1: storage(d, "moment1", t(cap * PACKED / 2)),
            m2: storage(d, "moment2", t(cap * PACKED / 2)),
            proj: storage(d, "projected", f(cap * 16)),
            counts: storage(d, "tile counts", f(cap)),
            offsets: storage(d, "tile offsets", f(cap)),
            visible_ids: storage(d, "visible ids", t(cap)),
            grad2d: storage(d, "grad2d", slot_bytes.unwrap_or(0) * (cap * GRAD2D) as u64),
            stats: storage(d, "stats", t(cap * 8)),
            filter: storage(d, "3D filter", f(cap)),
            viewer: self.shows_as_a_viewer().then(|| ViewerBuffers::new(d, cap)),
        }
    }

    /// Relocation on the device, first half (crate::train::plan_relocation decides from what it reads back): per
    /// Gaussian −1 if dead (faded, broken, or wider on screen than `max_radius` of its image's width since the last
    /// round), −2 − its opacity if alive on the sky shell, else its opacity.
    pub fn relocation_weights(&self, max_radius: f32) -> anyhow::Result<Vec<f32>> {
        let t = self.training()?;
        let s = self.splats.as_ref().with_context(|| tr("no Gaussians"))?;
        let n = self.count;
        let weights = storage(&self.device, "relocation weights", (n * 4) as u64);
        let info = self.uniform(&[n as u32, 0, max_radius.to_bits(), 0]);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.flush_adam_into(&mut enc);
        let bind = self.bind(&t.relocate_classify, &[(0, &info), (1, &s.params), (2, &s.stats), (3, &weights)]);
        self.dispatch(&mut enc, &t.relocate_classify, &bind, groups(n));
        self.queue.submit([enc.finish()]);
        self.read(&weights, n)
    }

    /// [`Gpu::relocation_weights`] without waiting: the classification is queued behind the steps, and its result comes
    /// back through [`PendingWeights::take`] once the GPU gets there (training plans the round meanwhile, on another
    /// thread, from weights a few steps old). With `scores`, the birth scores follow the weights (relocate.wgsl
    /// `classify`: four floats a Gaussian in all).
    pub fn request_relocation_weights(&self, max_radius: f32, scores: bool) -> anyhow::Result<PendingWeights> {
        let t = self.training()?;
        let s = self.splats.as_ref().with_context(|| tr("no Gaussians"))?;
        let n = self.count;
        let floats = if scores { 4 * n } else { n };
        let weights = storage(&self.device, "relocation weights", (floats * 4) as u64);
        let info = self.uniform(&[n as u32, u32::from(scores), max_radius.to_bits(), 0]);
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("relocation weights readback"), size: (floats * 4).max(4) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.flush_adam_into(&mut enc);
        let bind = self.bind(&t.relocate_classify, &[(0, &info), (1, &s.params), (2, &s.stats), (3, &weights)]);
        self.dispatch(&mut enc, &t.relocate_classify, &bind, groups(n));
        enc.copy_buffer_to_buffer(&weights, 0, &staging, 0, (floats * 4) as u64);
        self.queue.submit([enc.finish()]);
        let state = Arc::new(AtomicU32::new(0));
        {
            let state = state.clone();
            staging.map_async(wgpu::MapMode::Read, .., move |r| state.store(if r.is_ok() { 1 } else { 2 }, Ordering::SeqCst));
        }
        Ok(PendingWeights { staging, state, n: floats })
    }

    /// Relocation on the device, second half: applies the plan (sources first, then their copies, whose Adam moments
    /// restart at zero like the sources', counting their bias correction from this step with `adam_restart`, else from
    /// the run's first), clears the screen-size statistics and grows the set to `plan.len`.
    pub fn apply_relocation(&mut self, plan: &Relocation) -> anyhow::Result<()> {
        self.check()?;
        self.flush_adam();
        let n = self.count;
        if self.splats.as_ref().is_some_and(|s| s.cap < plan.len) {
            // Grow, keeping the parameters and moments of the current set.
            let grown = self.splat_buffers(plan.len);
            let old = self.splats.as_ref().expect("uploaded");
            let mut enc = self.device.create_command_encoder(&Default::default());
            let bytes = (n * PACKED * 4) as u64;
            enc.copy_buffer_to_buffer(&old.params, 0, &grown.params, 0, bytes);
            for (from, to) in [(&old.m1, &grown.m1), (&old.m2, &grown.m2)] {
                enc.copy_buffer_to_buffer(from, 0, to, 0, bytes / 2);
            }
            enc.copy_buffer_to_buffer(&old.filter, 0, &grown.filter, 0, (n * 4) as u64);
            self.queue.submit([enc.finish()]);
            self.splats = Some(grown);
            self.forget_binds();
        }
        let t = self.training()?;
        let s = self.splats.as_ref().with_context(|| tr("no Gaussians"))?;
        let mut enc = self.device.create_command_encoder(&Default::default());
        let passes: [(&wgpu::ComputePipeline, &[u8], usize); 3] = [
            (&t.relocate_adjust, bytemuck::cast_slice(&plan.adjust), plan.adjust.len()),
            (&t.relocate_copy, bytemuck::cast_slice(&plan.copies), plan.copies.len()),
            (&t.relocate_spawn, bytemuck::cast_slice(&plan.spawns), plan.spawns.len()),
        ];
        for (pipeline, contents, count) in passes {
            if count == 0 {
                continue;
            }
            let entries = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("relocation plan"), contents, usage: wgpu::BufferUsages::STORAGE });
            // The step a relocated Gaussian's bias correction counts from (adam.wgsl); 0 is the run's first.
            let restart = if self.adam_restart { self.step as f32 } else { 0.0 };
            let info = self.uniform(&[n as u32, count as u32, 0, restart.to_bits()]);
            let bind = self.bind(pipeline, &[(0, &info), (1, &s.params), (4, &entries), (5, &s.m1), (6, &s.m2)]);
            self.dispatch(&mut enc, pipeline, &bind, groups(count));
        }
        enc.clear_buffer(&s.stats, 0, None);
        self.queue.submit([enc.finish()]);
        self.count = plan.len;
        Ok(())
    }

    /// The parameter gradients (packed) of the last step taken without an Adam step, for tests.
    pub fn read_grads(&self) -> anyhow::Result<Vec<f32>> {
        let s = self.splats.as_ref().with_context(|| tr("nothing uploaded"))?;
        let grads = s.grads.as_ref().context("no step without an Adam step left its gradients")?; // i18n: not shown (tests and the lab read gradients: no window does)
        self.read(grads, self.count * PACKED)
    }

    /// Views up to `w × h` pixels are drawn in image buffers made once that large (a viewer's: never a training device's), so that a view's
    /// size may change from one to the next without new buffers, nor the binds made for them (batch 1229 budget: the overlay's density follows
    /// a GPU budget). `(0, 0)`: each size its own buffers again.
    pub fn keep_image_room(&mut self, w: u32, h: u32) {
        self.image_room = (w, h);
    }

    fn ensure_image(&mut self, w: u32, h: u32) {
        if self.image.as_ref().is_some_and(|i| i.width == w && i.height == h) {
            return;
        }
        let train = self.k.training.is_some();
        let (room_w, room_h) = if train { (0, 0) } else { self.image_room };
        let need_px = (w as u64) * (h as u64);
        let need_tiles = (w.div_ceil(8) as u64) * (h.div_ceil(8) as u64);
        let fits = |i: &ImageBuffers| need_px <= i.room_px && need_tiles <= i.room_tiles;
        if (train || room_w > 0) && self.image.as_ref().is_some_and(fits) {
            // The same high-water-mark buffers, a smaller view in them: the kernels read its size from the frame's uniforms.
            let i = self.image.as_mut().expect("tested above");
            (i.width, i.height) = (w, h);
            return;
        }
        let (prev_px, prev_tiles) = if train {
            self.image.take().map_or((0, 0), |old| (old.room_px, old.room_tiles))
        } else {
            let _ = self.image.take();
            (0, 0)
        };
        self.forget_binds();
        let d = &self.device;
        let (rw, rh) = (w.max(room_w), h.max(room_h));
        let px = ((rw as u64) * (rh as u64)).max(prev_px);
        // Room for 8×8 tiles: depth steps render their sample grid on them.
        let tiles = ((rw.div_ceil(8) as u64) * (rh.div_ceil(8) as u64)).max(prev_tiles);
        let t = if train { px } else { 0 };
        self.image = Some(ImageBuffers {
            width: w,
            height: h,
            room_px: px,
            room_tiles: tiles,
            out_color: storage(d, "out colour", px * 16),
            out_state: storage(d, "out state", px * 8),
            d_pixel: storage(d, "d pixel", t * 16),
            target: storage(d, "target", t * 4),
            ranges: storage(d, "tile ranges", tiles * 8),
            partials: None,
            robust: None,
        });
    }

    /// The loss mask (1 scene, 0 strip and band) for images of this size: colour steps, scores and visibility rounds
    /// at that size need one.
    pub fn set_mask(&mut self, w: u32, h: u32, mask: &[f32]) -> anyhow::Result<()> {
        self.write_mask((None, w, h), mask)
    }

    /// A loss mask for the colour steps that name `slot` ([`Gpu::step_mask`]) on images of this size, beside that
    /// size's own, which scores, visibility rounds and every other step go on reading: the sub-grid's phases (written
    /// once each, where three steps in four used to upload theirs over the last one's) and the tiles over faces.
    pub fn set_step_mask(&mut self, slot: u32, w: u32, h: u32, mask: &[f32]) -> anyhow::Result<()> {
        self.write_mask((Some(slot), w, h), mask)
    }

    fn write_mask(&mut self, key: MaskKey, mask: &[f32]) -> anyhow::Result<()> {
        let (_, w, h) = key;
        anyhow::ensure!(mask.len() == (w * h) as usize, "{}", tr!("a mask of {pixels} pixels for {width}×{height} images", pixels = mask.len(), width = w, height = h));
        let buffer = match self.masks.iter().find(|(k, _)| *k == key) {
            Some((_, b)) => b.clone(),
            None => {
                let b = storage(&self.device, "mask", (w * h) as u64 * 4);
                self.masks.push((key, b.clone()));
                b
            }
        };
        self.queue.write_buffer(&buffer, 0, bytemuck::cast_slice(mask));
        Ok(())
    }

    /// The loss mask set for images of this size: the one a step named by its `slot`, or the size's own.
    fn mask_for(&self, slot: Option<u32>, w: u32, h: u32) -> anyhow::Result<wgpu::Buffer> {
        self.masks.iter().find(|(k, _)| *k == (slot, w, h)).map(|(_, b)| b.clone()).with_context(|| tr!("no loss mask was set for {width}×{height} images", width = w, height = h))
    }

    fn ensure_sort(&mut self, n: usize) {
        if self.sort.as_ref().is_some_and(|s| s.cap >= n) {
            return;
        }
        let cap = (n + n / 2).max(1 << 16);
        // 256 counters/block (in-place scan + 256-word digit totals) for 8-bit training sort; 16/block for viewer sort.
        let blocks = cap.div_ceil(2048);
        let sort8 = self.k.training.as_ref().is_some_and(|t| t.sort_train.is_some());
        let (hist_bytes, off_bytes) = if sort8 {
            (blocks as u64 * 256 * 4, 256 * 4)
        } else {
            let b = blocks as u64 * 16 * 4;
            (b, b)
        };
        let d = &self.device;
        self.sort = Some(SortBuffers {
            cap,
            keys: [storage(d, "keys a", cap as u64 * 4), storage(d, "keys b", cap as u64 * 4)],
            values: [storage(d, "values a", cap as u64 * 4), storage(d, "values b", cap as u64 * 4)],
            hist: storage(d, "digit histograms", hist_bytes),
            hist_offsets: storage(d, "digit offsets", off_bytes),
        });
        self.forget_binds();
    }

    /// Dispatches the full radix sort (4-pass 8-bit WLMS subgroup sort on capable training GPUs, else 8-pass 4-bit
    /// viewer sort) inside an already-open compute pass. Output always lands in `keys[0]` / `values[0]`.
    #[allow(clippy::too_many_arguments)]
    fn dispatch_sort(
        &self,
        pass: &mut wgpu::ComputePass<'_>,
        total: u32,
        keys: &[wgpu::Buffer; 2],
        values: &[wgpu::Buffer; 2],
        hist: &wgpu::Buffer,
        hist_offsets: &wgpu::Buffer,
        total_out: &wgpu::Buffer,
    ) {
        if let Some(st) = self.k.training.as_ref().and_then(|t| t.sort_train.as_ref()) {
            for p in 0..4u32 {
                let (a, b) = ((p % 2) as usize, ((p + 1) % 2) as usize);
                let info = self.uniform_at(("sort8", p as usize), &SortInfo { n: total, blocks: 0, shift: p * 8, pad: 0 });
                let b_count = self.bind_cached(&st.count, &[(0, &info), (1, &keys[a]), (3, hist), (6, total_out)]);
                let b_scan = self.bind_cached(&st.scan_hist_digits, &[(0, &info), (3, hist), (6, total_out), (7, hist_offsets)]);
                let b_digits = self.bind_cached(&st.scan_digits, &[(7, hist_offsets)]);
                let b_scatter = self.bind_cached(&st.scatter, &[(0, &info), (1, &keys[a]), (2, &values[a]), (3, hist), (4, &keys[b]), (5, &values[b]), (6, total_out), (7, hist_offsets)]);
                self.dispatch_indirect_in(pass, &st.count, &b_count, 20);
                self.dispatch_in(pass, &st.scan_hist_digits, &b_scan, (256, 1));
                self.dispatch_in(pass, &st.scan_digits, &b_digits, (1, 1));
                self.dispatch_indirect_in(pass, &st.scatter, &b_scatter, 20);
            }
        } else {
            for p in 0..8u32 {
                let (a, b) = ((p % 2) as usize, ((p + 1) % 2) as usize);
                let info = self.uniform_at(("sort", p as usize), &SortInfo { n: total, blocks: 0, shift: p * 4, pad: 0 });
                let b_count = self.bind_cached(&self.k.sort_blocks_count, &[(0, &info), (1, &keys[a]), (3, hist), (6, total_out)]);
                let b_scan = self.bind_cached(&self.k.sort_blocks_scan, &[(0, &info), (3, hist), (6, total_out), (7, hist_offsets)]);
                let b_scatter = self.bind_cached(&self.k.sort_blocks_scatter, &[(0, &info), (1, &keys[a]), (2, &values[a]), (3, hist_offsets), (4, &keys[b]), (5, &values[b]), (6, total_out)]);
                self.dispatch_indirect_in(pass, &self.k.sort_blocks_count, &b_count, 20);
                self.dispatch_in(pass, &self.k.sort_blocks_scan, &b_scan, (1, 1));
                self.dispatch_indirect_in(pass, &self.k.sort_blocks_scatter, &b_scatter, 20);
            }
        }
    }

    /// Exclusive scan of `n` u32s from `src` into `dst` (levels of 512); `what` names the scan's parameter buffers.
    fn scan(&mut self, pass: &mut wgpu::ComputePass<'_>, src: &wgpu::Buffer, dst: &wgpu::Buffer, n: usize, level: usize, what: &'static str) {
        let blocks = n.div_ceil(512);
        if self.scan_levels.len() <= level || self.scan_levels[level].0 < blocks {
            let cap = blocks.max(64) * 2;
            let sums = storage(&self.device, "scan sums", cap as u64 * 4);
            let scanned = storage(&self.device, "scan sums scanned", cap as u64 * 4);
            if self.scan_levels.len() <= level {
                self.scan_levels.push((cap, sums, scanned));
            } else {
                self.scan_levels[level] = (cap, sums, scanned);
                self.forget_binds();
            }
        }
        let info = self.uniform_at((what, level), &[n as u32, 0, 0, 0]);
        let (sums, scanned) = (self.scan_levels[level].1.clone(), self.scan_levels[level].2.clone());
        let bind = self.bind_cached(&self.k.scan_blocks, &[(0, &info), (1, src), (2, dst), (3, &sums)]);
        self.dispatch_in(pass, &self.k.scan_blocks, &bind, groups_of(blocks));
        if blocks > 1 {
            self.scan(pass, &sums, &scanned, blocks, level + 1, what);
            let bind = self.bind_cached(&self.k.add_sums, &[(0, &info), (2, dst), (3, &scanned)]);
            self.dispatch_in(pass, &self.k.add_sums, &bind, groups(n));
        }
    }

    /// The frame's uniform for a step from `cam` on tiles of `tile` pixels a side.
    /// The flags of the cells this view can show (crate::cull::Cells::flags), for a viewer's projection: all of them
    /// without cells, with culling off, or with the depth of field on (its discs are not bounded there).
    fn write_cell_flags(&self, cam: &Camera, frame: &Frame) {
        if !self.shows_as_a_viewer() {
            return;
        }
        let cells_at = self.splats.as_ref().and_then(|s| s.viewer.as_ref()).map_or(0, |v| v.cells_at);
        let mut words = vec![0u32; 4 + crate::cull::FLAG_WORDS];
        words[0] = cells_at;
        let flags = &mut words[4..];
        match self.cells.as_ref().filter(|_| self.cull && frame.dof[0] <= 0.0) {
            Some(cells) => {
                let blur = if frame.confidence[0] > 0.0 && (0.5..1.5).contains(&frame.confidence[1]) { frame.confidence[0] * CONFIDENCE_BLUR } else { 0.0 };
                let widen = crate::cull::Widening { var_px: frame.reg[2].max(frame.reg[3]) + blur, clamp: [frame.limits[0], frame.limits[1]], near: frame.limits[2] };
                let shown = cells.flags(cam, &widen, flags);
                self.culled.set((shown, self.count));
            }
            None => {
                flags.fill(u32::MAX);
                self.culled.set((self.count, self.count));
            }
        }
        self.queue.write_buffer(&self.cell_flags, 0, bytemuck::cast_slice(&words));
    }

    fn frame_for(&self, cam: &Camera, background: [f32; 3], loss: [f32; 4], train: bool, tile: u32) -> Frame {
        let tiles_x = cam.width.div_ceil(tile);
        let tiles_y = cam.height.div_ceil(tile);
        let (opacity_reg, scale_reg) = if train { (self.opacity_reg, self.scale_reg) } else { (0.0, 0.0) };
        Frame {
            r0: [cam.r[0][0], cam.r[0][1], cam.r[0][2], cam.t[0]],
            r1: [cam.r[1][0], cam.r[1][1], cam.r[1][2], cam.t[1]],
            r2: [cam.r[2][0], cam.r[2][1], cam.r[2][2], cam.t[2]],
            focal: [cam.fx, cam.fy, cam.cx, cam.cy],
            limits: [
                (cpu::FRUSTUM_CLAMP * (0.5 * cam.width as f64 / cam.fx as f64)) as f32,
                (cpu::FRUSTUM_CLAMP * (0.5 * cam.height as f64 / cam.fy as f64)) as f32,
                cpu::NEAR as f32,
                FAR,
            ],
            background: [background[0], background[1], background[2], 0.0],
            size: [cam.width, cam.height, tiles_x, tiles_y],
            counts: [self.count as u32, u32::from(self.guards && !train), depth_bits_for(cam.width, cam.height, tile), u32::from(train && self.regularise_unseen)],
            loss,
            reg: [opacity_reg, scale_reg, self.filter_2d[0], self.filter_2d[1]],
            confidence: [
                self.confidence.amount.clamp(0.0, 1.0),
                match self.confidence.mode {
                    ConfidenceMode::Fade => 0.0,
                    ConfidenceMode::Blur => 1.0,
                    ConfidenceMode::Haze => 2.0,
                },
                0.0,
                0.0,
            ],
            far: [
                match self.far.mode {
                    FarMode::Shown => 0.0,
                    FarMode::Fog => 1.0,
                    FarMode::Crop => 2.0,
                },
                self.far.distance,
                if train { 0.0 } else { self.visibility_over },
                0.0,
            ],
            horizon: [self.far.horizon[0], self.far.horizon[1], self.far.horizon[2], self.sky.as_ref().map_or(0.0, |s| s.width as f32)],
            // The focus goes along for the focus plane's tint even with no aperture.
            dof: if train || self.dof.focus <= 0.0 {
                [0.0; 4]
            } else {
                [if self.dof.on() { self.dof.aperture } else { 0.0 }, self.dof.focus, self.dof.near.clamp(0.0, 1.0), self.dof.far.clamp(0.0, 1.0)]
            },
            probe: [
                self.probe.map_or(0.0, |p| p[0]),
                self.probe.map_or(0.0, |p| p[1]),
                if self.probe.is_some() && !train { 1.0 } else { 0.0 },
                if self.dof.show_plane && self.dof.focus > 0.0 && !train { 1.0 } else { 0.0 },
            ],
            lens: if train || !self.dof.on() { [0.0; 4] } else { self.dof.lens.uniform() },
        }
    }

    /// The focus distance (metres along the view) under the [`Gpu::probe`] pixel of the newest frame whose probe came
    /// back since the last call (crate::dof::focus_of), without waiting: `None` while none has.
    pub fn probed(&mut self) -> Option<f32> {
        let _ = self.device.poll(wgpu::PollType::Poll);
        let mut newest: Option<(u64, f32)> = None;
        for p in &mut self.probes {
            match p.state.load(Ordering::SeqCst) {
                2 => {
                    let bins = p.buffer.get_mapped_range(..).ok().map(|view| bytemuck::cast_slice::<u8, u32>(&view).to_vec());
                    p.buffer.unmap();
                    p.state.store(0, Ordering::SeqCst);
                    if let Some(bins) = bins {
                        if p.seq > self.probe_taken && newest.is_none_or(|(s, _)| p.seq > s) {
                            newest = Some((p.seq, crate::dof::focus_of(&bins)));
                        }
                    }
                }
                3 => p.state.store(0, Ordering::SeqCst),
                _ => {}
            }
        }
        let (seq, focus) = newest?;
        self.probe_taken = seq;
        Some(focus)
    }

    /// Whether a probe is on its way back ([`Gpu::probed`] has it after a poll or two).
    pub fn probing(&self) -> bool {
        self.probes.iter().any(|p| p.state.load(Ordering::SeqCst) != 0)
    }

    fn estimate(&self, size: (u32, u32)) -> Option<u32> {
        self.estimates.iter().find(|(s, _)| *s == size).map(|(_, e)| *e)
    }

    /// Folds an intersection count of an image size into its estimate (a maximum that decays by a 32nd a count).
    fn note_total(&mut self, size: (u32, u32), total: u32) {
        match self.estimates.iter_mut().find(|(s, _)| *s == size) {
            Some((_, e)) => *e = total.max(*e - *e / 32),
            None => self.estimates.push((size, total)),
        }
    }

    /// Takes the count of a readback slot that has arrived (frees the slot either way once it is no longer in flight; one
    /// still in flight keeps it).
    fn take_readback(&mut self, slot: usize) {
        let state = self.ring[slot].state.load(Ordering::SeqCst);
        let r = &self.ring[slot];
        let total = if state == 2 { r.buffer.get_mapped_range(..).ok().map(|view| bytemuck::cast_slice::<u8, u32>(&view)[0]) } else { None };
        if state == 2 {
            r.buffer.unmap();
        }
        if state >= 2 {
            match total {
                Some(total) => {
                    let (size, cap) = (r.size, r.cap);
                    if total > cap {
                        self.overflows += 1;
                        if self.k.training.is_none() {
                            // A viewer's frame missed entries: the next waits for its count, and it should be drawn again.
                            self.redraw = true;
                        }
                    }
                    self.note_total(size, total);
                }
                // A count that never came back: the device failed, and the next step says so.
                None => {
                    self.errors.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(|| "a step's tile count did not come back from the GPU".into());
                }
            }
            self.ring[slot].state.store(0, Ordering::SeqCst);
        }
    }

    /// Waits for a slot's readback if it is in flight, then takes it: the slot is free after it. One the wait did not bring
    /// back (a stalled or lost device) is an error, and its slot stays in flight: its buffer is the driver's until its
    /// callback runs, however late, and that callback's state is that slot's.
    fn wait_readback(&mut self, slot: usize) -> anyhow::Result<()> {
        if self.ring[slot].state.load(Ordering::SeqCst) == 1 {
            let index = self.ring[slot].submission.clone();
            let start = std::time::Instant::now();
            let waited = self.device.poll(wgpu::PollType::Wait { submission_index: index, timeout: Some(GPU_WAIT_LIMIT) });
            crate::timing::add("8 steps: waiting for the GPU", start.elapsed());
            let why = waited.err().map_or_else(String::new, |e| format!(": {e}"));
            anyhow::ensure!(self.ring[slot].state.load(Ordering::SeqCst) != 1, "{}", tr!("waiting for the GPU: {error}", error = format!("a step's tile count did not come back{why}"))); // i18n: not shown (a technical detail inside the translated sentence)
        }
        self.take_readback(slot);
        Ok(())
    }

    fn wait_readbacks(&mut self) -> anyhow::Result<()> {
        (0..RING).try_for_each(|slot| self.wait_readback(slot))
    }

    /// Waits for the counts of the set before this one, which say nothing of it, and forgets them. One that does not come
    /// back fails the next step.
    fn forget_counts(&mut self) {
        if let Err(e) = self.wait_readbacks() {
            self.errors.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(|| format!("{e:#}"));
        }
        self.estimates.clear();
    }

    /// `round` (one view or many, into images or buffers of its own) with every tile entry of every view: what a score, a
    /// tuning target, a picture or a fading decision is taken from. It runs once as steps run, without waiting for the
    /// views' counts where an estimate sizes their sort (`counted` false; a wait a view cost fading's 720 on VRChat Home
    /// about a second); then the counts of all its views come back, and if one had more entries than its sort had room for
    /// it runs again from the start, each view sorted over its own count (`counted` true).
    fn whole<T>(&mut self, mut round: impl FnMut(&mut Self, bool) -> anyhow::Result<T>) -> anyhow::Result<T> {
        // The counts of the steps before it are theirs.
        self.wait_readbacks()?;
        let before = self.overflows;
        let out = round(self, false)?;
        self.wait_readbacks()?;
        if self.overflows == before {
            return Ok(out);
        }
        // Nothing of the first run is kept: no step was left short.
        self.overflows = before;
        round(self, true)
    }

    /// Renders from `cam` with every tile entry ([`Gpu::whole`]): what is read back, presented or scored after it
    /// ([`Gpu::read_image`], [`Gpu::present`]) is the whole view. [`Gpu::step`] with [`Target::None`] may leave entries out
    /// of a view that shows more than the one before it at its size, for an interactive viewer to draw again.
    pub fn render(&mut self, cam: &Camera, background: [f32; 3]) -> anyhow::Result<()> {
        self.whole(|gpu, counted| gpu.caught(|gpu| gpu.run(cam, background, Target::None, None, None, counted).map(|_| ())))
    }

    /// Renders (and, with a target, takes one optimisation step with `lr`). Returns the number of tile intersections:
    /// on a training device the latest count read back for this image size (a few steps old, as steps do not wait).
    pub fn step(&mut self, cam: &Camera, background: [f32; 3], target: Target<'_>, lr: Option<LearningRates>) -> anyhow::Result<u32> {
        let start = std::time::Instant::now();
        let out = self.caught(|gpu| gpu.run(cam, background, target, lr, None, false));
        if lr.is_some() {
            crate::timing::add("8 steps: inside Gpu::step", start.elapsed());
        }
        out
    }

    /// The forward for a colour step that walks no pixel its mask leaves out, where the nested one runs.
    fn forward_scene(&self, tile8: bool) -> Option<&wgpu::ComputePipeline> {
        let t = self.k.training.as_ref().filter(|_| self.nested_forward)?;
        #[cfg(test)]
        if self.forward_whole {
            return None;
        }
        if tile8 { t.forward_scene8.as_ref() } else { t.forward_scene.as_ref() }
    }

    /// What [`Gpu::step`] does, or with `seen` one view of a visibility round (raster_visibility.wgsl) in place of the
    /// forward pass. `counted`: it waits for its tile count and sorts over all of it, whatever its size's estimate.
    fn run(&mut self, cam: &Camera, background: [f32; 3], target: Target<'_>, lr: Option<LearningRates>, seen: Option<&wgpu::Buffer>, counted: bool) -> anyhow::Result<u32> {
        // The mask and resident keyframe this step named, for this step only, whatever becomes of it.
        let step_mask = self.step_mask.take();
        let resident_target = self.resident_target.take();
        let resident_view = self.resident_view.take();
        let n = self.count;
        if n == 0 {
            return Ok(0);
        }
        if !matches!(target, Target::None) || seen.is_some() {
            self.training()?;
        }
        self.check()?;
        anyhow::ensure!(cam.width > 0 && cam.height > 0, "{}", tr!("a view of {width}×{height} pixels", width = cam.width, height = cam.height));
        // A colour target is a keyframe of the camera's size (or a validated resident sub-view of one), and like a
        // visibility round it needs the loss mask of that size; a colour step may name its own.
        let mut resolved_view: Option<(wgpu::Buffer, ResidentView)> = None;
        let mask = match &target {
            Target::Color { rgba, .. } => {
                if let Some(rv) = resident_view.filter(|rv| {
                    rv.stride >= 1
                        && rv.ox + (cam.width - 1) * rv.stride < rv.src_width
                        && rv.oy + (cam.height - 1) * rv.stride < rv.src_height
                }) {
                    if let Some(buf) = self.keyframes.get(rv.index).filter(|b| b.size() == (rv.src_width as u64 * rv.src_height as u64) * 4) {
                        resolved_view = Some((buf.clone(), rv));
                    }
                }
                if resolved_view.is_none() {
                    anyhow::ensure!(rgba.len() == (cam.width * cam.height) as usize, "{}", tr!("a keyframe of {pixels} pixels for a {width}×{height} camera", pixels = rgba.len(), width = cam.width, height = cam.height));
                }
                if let Some((_, rv)) = &resolved_view {
                    if rv.mask_full {
                        Some(self.mask_for(None, rv.src_width, rv.src_height)?)
                    } else {
                        Some(self.mask_for(step_mask, cam.width, cam.height)?)
                    }
                } else {
                    Some(self.mask_for(step_mask, cam.width, cam.height)?)
                }
            }
            _ if seen.is_some() => Some(self.mask_for(None, cam.width, cam.height)?),
            _ => None,
        };
        self.ensure_image(cam.width, cam.height);
        let size = (cam.width, cam.height);
        let (loss, ssim, robust) = match &target {
            // loss.y holds the robust threshold for colour steps, loss.z the D-SSIM weight.
            Target::Color { scene_pixels, weight, ssim, robust, .. } => ([*weight, *robust, *ssim, *scene_pixels], *ssim, *robust),
            // Each sample by its weight (at least 1: crate::train::depth_target), over the view's total.
            Target::Depth { samples, weight } => ([0.0, *weight, 0.0, samples.iter().filter(|s| s[2] > 0.0).map(|s| s[3].max(1.0)).sum::<f32>()], 0.0, 0.0),
            Target::None => ([0.0; 4], 0.0, 0.0),
        };
        let train = !matches!(target, Target::None);
        // Each sort copy (sized half again over the entries) must fit one storage binding.
        let max_entries = (self.device.limits().max_storage_buffer_binding_size / 4 * 2 / 3).min(u32::MAX as u64) as u32;
        // A training device renders depth steps' sample grids on 8×8 tiles (shaders/common.wgsl's TILE): the grid's
        // 66 tiles of 16×16 left the GPU half idle and every pixel thousands of entries to walk.
        // A rig view or a portrait tile has few workgroups and an especially long tail of tile lists.
        // Leave full frames, strided 960x540 steps, scoring and the viewer on their usual tiles.
        let small = matches!(target, Target::Color { .. }) && cam.width * cam.height <= 640 * 480 && !self.shows_as_a_viewer();
        let tile8 = self.k.training.is_some() && (matches!(target, Target::Depth { .. }) || small || self.tile8_all);
        let tile = if tile8 { 8 } else { cpu::TILE };
        self.tile8_step = tile8;
        let mut frame = self.frame_for(cam, background, loss, train, tile);
        // The birth statistics this step records (shaders/common.wgsl stats_mode), training steps only.
        frame.confidence[2] = match &target {
            Target::Color { .. } if self.birth_stats & BIRTH_STATS_COLOR != 0 => 1.0,
            Target::Depth { .. } if self.birth_stats & BIRTH_STATS_DEPTH != 0 => 2.0,
            _ => 0.0,
        };
        if let Some((_, rv)) = &resolved_view {
            // Training steps leave viewer-only dof and far[3] unused; pack sub-view addressing there.
            frame.dof = [rv.ox as f32, rv.oy as f32, rv.stride as f32, rv.src_width as f32];
            frame.far[3] = if rv.mask_full { 1.0 } else { 0.0 };
        }
        self.queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        self.write_cell_flags(cam, &frame);
        // A training device's own projection has no viewer's guards, confidence or far field: with them (a viewer on
        // a training device) it renders as viewers do.
        let split = !self.shows_as_a_viewer();
        // Lazy exact zero-gradient Adam runs when unseen Gaussians take zero gradient and no SGLD noise.
        let use_lazy = split && train && seen.is_none() && lr.is_some() && !self.regularise_unseen && !self.clamp_colors && (self.noise <= 0.0 || self.noise_visible);
        #[cfg(test)]
        let use_lazy = use_lazy && !self.disable_lazy_adam;
        let periodic_flush = use_lazy && self.adam_lazy.get() && self.step.saturating_sub(self.lazy_base.get()) >= 256;
        if use_lazy && !periodic_flush {
            if !self.adam_lazy.get() {
                self.begin_lazy();
            } else if self.adam_sched.ensure(&self.device, &self.queue, self.step + 1) {
                self.forget_binds();
            }
        }
        let (params, proj, counts, offsets, visible_ids, m1, m2, filter, viewer) = {
            let s = self.splats.as_ref().with_context(|| tr("no Gaussians"))?;
            let viewer = s.viewer.as_ref().map(|v| (v.seen.clone(), v.marks.clone()));
            (s.params.clone(), s.proj.clone(), s.counts.clone(), s.offsets.clone(), s.visible_ids.clone(), s.m1.clone(), s.m2.clone(), s.filter.clone(), viewer)
        };
        // An upload makes them on a device that shows as a viewer: only guards switched on after it leave none.
        anyhow::ensure!(split || viewer.is_some(), "a training device's guards came on after its set was uploaded: upload the set again"); // i18n: not shown (tests and the lab show a training device as a viewer: no window does)
        // A training device sizes the sort from the counts read back for this image size, without waiting: entries
        // past the end are dropped for this step and counted as an overflow when its count arrives, and the buffers
        // grow for the next steps. A viewer goes without waiting only while its sort holds half again the count it last
        // saw at this size (its camera moves a little a frame; waiting, it sizes the sort to twice the count); a frame
        // that overflowed anyway makes the next one wait, and [`Gpu::needs_redraw`] says to draw it. The first step at
        // a size waits, and so does one that asks to ([`Gpu::whole`]'s second run).
        let training = self.k.training.is_some();
        let _ = self.device.poll(wgpu::PollType::Poll);
        for slot in 0..RING {
            self.take_readback(slot);
        }
        let roomy = |gpu: &Self, est: u32| !gpu.redraw && gpu.sort.as_ref().is_some_and(|s| s.cap as u64 >= est as u64 + est as u64 / 2);
        let pipelined = self.estimate(size).filter(|&est| !counted && (training || roomy(self, est)));
        let cap = match pipelined {
            Some(est) if training => {
                let est = est as usize;
                self.ensure_sort((est + est / 4 + 4096).min(max_entries as usize));
                self.sort.as_ref().expect("sort").cap.min(max_entries as usize) as u32
            }
            Some(_) => self.sort.as_ref().expect("sort").cap.min(max_entries as usize) as u32,
            None => 0,
        };
        self.pace_wait(0);
        let mut enc = self.device.create_command_encoder(&Default::default());
        if (!use_lazy || periodic_flush) && self.adam_lazy.get() {
            self.flush_adam_into(&mut enc);
            if periodic_flush {
                // Flush finishes before this submit; reset the lazy span so span_max_lr follows decaying lr.means.
                self.queue.submit([enc.finish()]);
                self.note_submit();
                enc = self.device.create_command_encoder(&Default::default());
                self.begin_lazy();
            }
        }
        self.section("project");
        let training_split = split && self.k.training.is_some();
        // Both sorts finish in values[0]. The masked pair uses values[1] for 24-bit IDs
        // plus four quadrant bits. Keep stats, small tiles and viewer work unchanged.
        let masked = training_split && !tile8 && self.nested_forward && !self.reference_backward
            && matches!(target, Target::Color { .. }) && frame.confidence[2] == 0.0 && n <= 1 << 24
            && self.k.training.as_ref().is_some_and(|t| t.masked.is_some());
        #[cfg(test)]
        let masked = masked && !self.forward_whole;
        let single_pass = pipelined.is_some()
            && training_split
            && self.governor.is_none()
            && self.profiler.is_none()
            && seen.is_none()
            && self.present_into.is_none();
        if single_pass {
            let (big_pass, prep_pass) = {
                let t = self.k.training.as_ref().expect("training");
                (if tile8 { t.project_big8.clone() } else { self.k.big_count.clone() }, t.prep_cand.clone())
            };
            if self.big.is_none() {
                self.big = Some(storage(&self.device, "large Gaussians", 65536 * 4));
            }
            let big = self.big.clone().expect("made above");
            enc.clear_buffer(&big, 0, Some(4));
            enc.clear_buffer(&self.vis_meta, 0, Some(4));
            enc.clear_buffer(&self.cand_meta, 0, Some(4));
            let (keys, values, hist, hist_offsets) = {
                let s = self.sort.as_ref().expect("sort");
                (s.keys.clone(), s.values.clone(), s.hist.clone(), s.hist_offsets.clone())
            };
            let (out_color, out_state, d_pixel, target_buf, ranges) = {
                let i = self.image.as_ref().expect("image");
                (i.out_color.clone(), i.out_state.clone(), i.d_pixel.clone(), i.target.clone(), i.ranges.clone())
            };
            let tiles = (cam.width.div_ceil(tile), cam.height.div_ceil(tile));
            let loss_tiles = (cam.width.div_ceil(cpu::TILE), cam.height.div_ceil(cpu::TILE));
            enc.clear_buffer(&ranges, 0, Some((tiles.0 as u64 * tiles.1 as u64) * 8));
            let colour_step = matches!(target, Target::Color { .. });
            let depth_step = matches!(target, Target::Depth { .. });
            if train && lr.is_some() && colour_step {
                if let Some(l) = self.sky.as_ref().and_then(|s| s.learning.as_ref()) {
                    enc.clear_buffer(&l.dirty_meta, 0, Some(4));
                }
            }
            enum LossPrep {
                Color { target_buf: wgpu::Buffer, mask: wgpu::Buffer, partials: Option<wgpu::Buffer>, outliers: Option<(wgpu::Buffer, wgpu::Buffer)> },
                Depth { buf: wgpu::Buffer, over: (u32, u32) },
                None,
            }
            let loss_prep = match target {
                Target::Color { rgba, .. } => {
                    let mask = mask.expect("checked above");
                    let target_buf = if let Some((buf, _)) = resolved_view {
                        buf
                    } else if let Some(b) = resident_target.and_then(|k| self.keyframes.get(k)).filter(|b| b.size() == (rgba.len() * 4) as u64) {
                        b.clone()
                    } else {
                        self.queue.write_buffer(&target_buf, 0, bytemuck::cast_slice(rgba));
                        target_buf
                    };
                    let device = self.device.clone();
                    let i = self.image.as_mut().expect("image");
                    let room_px = i.room_px;
                    let partials = (ssim > 0.0).then(|| i.partials.get_or_insert_with(|| storage(&device, "ssim partials", room_px * 36)).clone());
                    let outliers = (robust > 0.0).then(|| i.robust.get_or_insert_with(|| (storage(&device, "residual", room_px * 4), storage(&device, "kept pixels", room_px * 4))).clone());
                    LossPrep::Color { target_buf, mask, partials, outliers }
                }
                Target::Depth { samples, .. } => {
                    if self.samples.as_ref().is_none_or(|(c, _)| *c < samples.len()) {
                        let cap = samples.len().next_power_of_two().max(1024);
                        self.samples = Some((cap, storage(&self.device, "depth samples", cap as u64 * 16)));
                        self.forget_binds();
                    }
                    let (room, buf) = self.samples.clone().expect("samples");
                    if !samples.is_empty() {
                        self.queue.write_buffer(&buf, 0, bytemuck::cast_slice(samples));
                    }
                    let over = groups(samples.len());
                    let reached = (over.0 as usize * over.1 as usize * 256).min(room);
                    if samples.len() < reached {
                        enc.clear_buffer(&buf, (samples.len() * 16) as u64, Some(((reached - samples.len()) * 16) as u64));
                    }
                    enc.clear_buffer(&d_pixel, 0, Some((cam.width as u64 * cam.height as u64) * 16));
                    LossPrep::Depth { buf, over }
                }
                Target::None => LossPrep::None,
            };
            let total_out = self.total_out.clone();
            let info = self.uniform_at(("total", 0), &[n as u32, cap, 0, 0]);
            let (cull_pass, cull_bind, proj_pass, proj_bind) = {
                let t = self.k.training.as_ref().expect("training");
                if use_lazy {
                    let c = if tile8 { t.project_cull_lazy8.clone() } else { t.project_cull_lazy.clone() };
                    let p = if tile8 { t.project_lazy8.clone() } else { t.project_lazy.clone() };
                    let lazy = self.uniform_at(("lazy", 0), &self.lazy_info(self.step));
                    let cb = self.bind_cached(&c, &[(0, &self.frame), (1, &params), (3, &counts), (4, &filter), (5, &offsets), (8, &self.cand_meta), (12, &lazy)]);
                    let pb = self.bind_cached(
                        &p,
                        &[
                            (0, &self.frame),
                            (1, &params),
                            (2, &proj),
                            (3, &counts),
                            (4, &filter),
                            (5, &offsets),
                            (6, &big),
                            (7, &visible_ids),
                            (8, &self.vis_meta),
                            (9, &m1),
                            (10, &m2),
                            (11, &self.adam_sched.buf),
                            (12, &lazy),
                            (13, &self.cand_meta),
                        ],
                    );
                    (c, cb, p, pb)
                } else {
                    let c = if tile8 { t.project_cull8.clone() } else { t.project_cull.clone() };
                    let p = if tile8 { t.project8.clone() } else { t.project.clone() };
                    let cb = self.bind_cached(&c, &[(0, &self.frame), (1, &params), (3, &counts), (4, &filter), (5, &offsets), (8, &self.cand_meta)]);
                    let pb = self.bind_cached(&p, &[(0, &self.frame), (1, &params), (2, &proj), (3, &counts), (4, &filter), (5, &offsets), (6, &big), (7, &visible_ids), (8, &self.vis_meta), (13, &self.cand_meta)]);
                    (c, cb, p, pb)
                }
            };
            let prep_bind = self.bind_cached(&prep_pass, &[(8, &self.cand_meta)]);
            let big_bind = self.bind_cached(&big_pass, &[(2, &proj), (3, &counts), (6, &big)]);
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            self.dispatch_in(&mut pass, &cull_pass, &cull_bind, groups(n));
            self.dispatch_in(&mut pass, &prep_pass, &prep_bind, (1, 1));
            self.dispatch_indirect_buf_in(&mut pass, &proj_pass, &proj_bind, &self.cand_meta, 4);
            self.dispatch_in(&mut pass, &big_pass, &big_bind, (512, 1));
            self.scan(&mut pass, &counts, &offsets, n, 0, "scan counts");
            {
                let total_vis = self.k.training.as_ref().expect("training").total_with_vis.clone();
                let bind = self.bind_cached(&total_vis, &[(0, &info), (1, &counts), (2, &offsets), (3, &total_out), (4, &self.vis_meta)]);
                self.dispatch_in(&mut pass, &total_vis, &bind, (1, 1));
            }
            if cap > 0 {
                let (dup_vis, dup_big) = {
                    let t = self.k.training.as_ref().expect("training");
                    if tile8 { (t.duplicate_visible8.clone(), t.duplicate_big8.clone()) } else { (t.duplicate_visible.clone(), t.duplicate_big.clone()) }
                };
                let bind = self.bind_cached(&dup_vis, &[(0, &self.frame), (1, &proj), (2, &offsets), (3, &keys[0]), (4, &values[0]), (5, &counts), (7, &visible_ids), (8, &self.vis_meta)]);
                self.dispatch_indirect_buf_in(&mut pass, &dup_vis, &bind, &self.vis_meta, 4);
                let bind = self.bind_cached(&dup_big, &[(0, &self.frame), (1, &proj), (2, &offsets), (3, &keys[0]), (4, &values[0]), (5, &counts), (6, &big)]);
                self.dispatch_in(&mut pass, &dup_big, &bind, (512, 1));
                self.dispatch_sort(&mut pass, cap, &keys, &values, &hist, &hist_offsets, &total_out);
                let bind = self.bind_cached(&self.k.ranges, &[(0, &self.frame), (1, &keys[0]), (2, &ranges), (3, &total_out)]);
                self.dispatch_indirect_in(&mut pass, &self.k.ranges, &bind, 8);
            }
            if let (true, LossPrep::Color { mask, .. }) = (masked, &loss_prep) {
                self.forward_masked(&mut pass, &proj, &values, &ranges, &out_color, &out_state, mask, tiles);
            } else {
                let t = self.k.training.as_ref().expect("training");
                let forward = match (tile8, self.nested_forward, depth_step) {
                    (true, true, true) => t.forward_nested_depth8.as_ref().unwrap_or(&t.forward_nested8),
                    (true, true, false) => &t.forward_nested8,
                    (true, false, _) => &t.forward8,
                    (false, true, _) => &t.forward_nested,
                    (false, false, _) => &self.k.forward,
                };
                let over = [(0, &self.frame), (1, &proj), (2, &values[0]), (3, &ranges), (4, &out_color), (5, &out_state)];
                match (self.forward_scene(tile8), &loss_prep) {
                    (Some(forward), LossPrep::Color { mask, .. }) => {
                        let bind = self.bind_cached(forward, &[over[0], over[1], over[2], over[3], over[4], over[5], (6, mask)]);
                        self.dispatch_in(&mut pass, forward, &bind, tiles);
                    }
                    _ => {
                        let bind = self.bind_cached(forward, &over);
                        self.dispatch_in(&mut pass, forward, &bind, tiles);
                    }
                }
            }
            if !depth_step {
                if let Some(texels) = self.sky.as_ref().map(|s| s.texels.clone()) {
                    let bind = self.bind_cached(&self.k.sky_composite, &[(0, &self.frame), (4, &out_color), (5, &out_state), (8, &texels)]);
                    self.dispatch_in(&mut pass, &self.k.sky_composite, &bind, groups((cam.width * cam.height) as usize));
                }
            }
            match loss_prep {
                LossPrep::Color { target_buf, mask, partials, outliers } => {
                    let t = self.k.training.as_ref().expect("training");
                    let mut used = mask.clone();
                    if let Some((resid, kept)) = &outliers {
                        let bind = self.bind_cached(&t.robust_residual, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &mask), (4, resid)]);
                        self.dispatch_in(&mut pass, &t.robust_residual, &bind, groups((cam.width * cam.height) as usize));
                        let bind = self.bind_cached(&t.robust_inliers, &[(0, &self.frame), (3, &mask), (4, resid), (5, kept)]);
                        self.dispatch_in(&mut pass, &t.robust_inliers, &bind, loss_tiles);
                        used = kept.clone();
                    }
                    if let Some(partials) = &partials {
                        let bind = self.bind_cached(&t.ssim_partials, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &used), (4, partials)]);
                        self.dispatch_in(&mut pass, &t.ssim_partials, &bind, loss_tiles);
                        let bind = self.bind_cached(&t.ssim_gradient, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &used), (4, partials), (5, &d_pixel)]);
                        self.dispatch_in(&mut pass, &t.ssim_gradient, &bind, loss_tiles);
                    } else {
                        let bind = self.bind_cached(&t.loss_color, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &used), (4, &d_pixel)]);
                        self.dispatch_in(&mut pass, &t.loss_color, &bind, groups((cam.width * cam.height) as usize));
                    }
                }
                LossPrep::Depth { buf, over } => {
                    let t = self.k.training.as_ref().expect("training");
                    let bind = self.bind_cached(&t.depth_loss, &[(0, &self.frame), (1, &out_color), (2, &buf), (3, &d_pixel)]);
                    self.dispatch_in(&mut pass, &t.depth_loss, &bind, over);
                }
                LossPrep::None => {}
            }
            if train {
                let kind = match (colour_step, frame.confidence[2] as u32) {
                    (true, 0) if masked => BackwardKind::MaskedColor,
                    (true, 0) => BackwardKind::Color,
                    (false, 0) => BackwardKind::Depth,
                    (false, 2) => BackwardKind::DepthStats,
                    _ => BackwardKind::Full,
                };
                self.backward_in_pass(&mut pass, &proj, &values[usize::from(masked)], &ranges, &out_state, &d_pixel, tiles, lr, kind, use_lazy);
                if lr.is_some() && colour_step {
                    self.sky_step_in_pass(&mut pass, &out_state, &d_pixel, (cam.width * cam.height) as usize);
                }
            }
            drop(pass);
            self.submit(enc, size, Some(cap))?;
            return Ok(self.estimate(size).unwrap_or(0));
        }
        match self.k.training.as_ref().filter(|_| split) {
            Some(t) => {
                // Two-stage projection: lightweight read-only cull over all N Gaussians (appending ~5-25% survivors
                // into `offsets` as scratch `cand_ids`), then indirect catch-up + covariance/tile projection over only
                // those candidates, then whole-workgroup counting for large Gaussians (project_cull.wgsl, project_split.wgsl).
                let big_pass = if tile8 { t.project_big8.clone() } else { self.k.big_count.clone() };
                let prep_pass = t.prep_cand.clone();
                if self.big.is_none() {
                    self.big = Some(storage(&self.device, "large Gaussians", 65536 * 4));
                }
                let big = self.big.clone().expect("made above");
                enc.clear_buffer(&big, 0, Some(4));
                enc.clear_buffer(&self.vis_meta, 0, Some(4));
                enc.clear_buffer(&self.cand_meta, 0, Some(4));
                let (cull_pass, cull_bind, proj_pass, proj_bind) = if use_lazy {
                    let c = if tile8 { t.project_cull_lazy8.clone() } else { t.project_cull_lazy.clone() };
                    let p = if tile8 { t.project_lazy8.clone() } else { t.project_lazy.clone() };
                    let lazy = self.uniform_at(("lazy", 0), &self.lazy_info(self.step));
                    let cb = self.bind_cached(&c, &[(0, &self.frame), (1, &params), (3, &counts), (4, &filter), (5, &offsets), (8, &self.cand_meta), (12, &lazy)]);
                    let pb = self.bind_cached(
                        &p,
                        &[
                            (0, &self.frame),
                            (1, &params),
                            (2, &proj),
                            (3, &counts),
                            (4, &filter),
                            (5, &offsets),
                            (6, &big),
                            (7, &visible_ids),
                            (8, &self.vis_meta),
                            (9, &m1),
                            (10, &m2),
                            (11, &self.adam_sched.buf),
                            (12, &lazy),
                            (13, &self.cand_meta),
                        ],
                    );
                    (c, cb, p, pb)
                } else {
                    let c = if tile8 { t.project_cull8.clone() } else { t.project_cull.clone() };
                    let p = if tile8 { t.project8.clone() } else { t.project.clone() };
                    let cb = self.bind_cached(&c, &[(0, &self.frame), (1, &params), (3, &counts), (4, &filter), (5, &offsets), (8, &self.cand_meta)]);
                    let pb = self.bind_cached(&p, &[(0, &self.frame), (1, &params), (2, &proj), (3, &counts), (4, &filter), (5, &offsets), (6, &big), (7, &visible_ids), (8, &self.vis_meta), (13, &self.cand_meta)]);
                    (c, cb, p, pb)
                };
                let prep_bind = self.bind_cached(&prep_pass, &[(8, &self.cand_meta)]);
                let big_bind = self.bind_cached(&big_pass, &[(2, &proj), (3, &counts), (6, &big)]);
                let mut pass = self.pass(&mut enc);
                self.dispatch_in(&mut pass, &cull_pass, &cull_bind, groups(n));
                self.dispatch_in(&mut pass, &prep_pass, &prep_bind, (1, 1));
                self.dispatch_indirect_buf_in(&mut pass, &proj_pass, &proj_bind, &self.cand_meta, 4);
                self.dispatch_in(&mut pass, &big_pass, &big_bind, (512, 1));
            }
            None => {
                if frame.probe[2] > 0.5 {
                    enc.clear_buffer(&self.probe_bins, 0, None);
                }
                // Large splats go on a list: their tiles are counted by whole workgroups after (shaders/project.wgsl).
                if self.big.is_none() {
                    self.big = Some(storage(&self.device, "large Gaussians", 65536 * 4));
                }
                let big = self.big.clone().expect("made above");
                enc.clear_buffer(&big, 0, Some(4));
                let bins = self.probe_bins.clone();
                let (seen_buf, marks) = viewer.as_ref().expect("checked above");
                let flags = self.cell_flags.clone();
                let bind = self.bind_cached(&self.k.project, &[(0, &self.frame), (1, &params), (2, &proj), (3, &counts), (4, &filter), (5, seen_buf), (6, &bins), (7, marks), (8, &big), (9, &flags)]);
                let big_bind = self.bind_cached(&self.k.big_count, &[(2, &proj), (3, &counts), (6, &big)]);
                let mut pass = self.pass(&mut enc);
                self.dispatch_in(&mut pass, &self.k.project, &bind, groups(n));
                self.dispatch_in(&mut pass, &self.k.big_count, &big_bind, (512, 1));
            }
        }
        self.section("scan");
        let mut pass = self.pass(&mut enc);
        self.scan(&mut pass, &counts, &offsets, n, 0, "scan counts");
        let info = self.uniform_at(("total", 0), &[n as u32, cap, 0, 0]);
        let total_out = self.total_out.clone();
        if training_split {
            let total_vis = self.k.training.as_ref().expect("training").total_with_vis.clone();
            let bind = self.bind_cached(&total_vis, &[(0, &info), (1, &counts), (2, &offsets), (3, &total_out), (4, &self.vis_meta)]);
            self.dispatch_in(&mut pass, &total_vis, &bind, (1, 1));
        } else {
            let bind = self.bind_cached(&self.k.total, &[(0, &info), (1, &counts), (2, &offsets), (3, &total_out)]);
            self.dispatch_in(&mut pass, &self.k.total, &bind, (1, 1));
        }
        drop(pass);
        // Pipelined: the sort's capacity (the kernels read the true, clamped count); else the count, waited for.
        let total = if pipelined.is_some() {
            cap
        } else {
            enc.copy_buffer_to_buffer(&total_out, 0, &self.total_staging, 0, 16);
            self.queue.submit([enc.finish()]);
            self.note_submit();
            enc = self.device.create_command_encoder(&Default::default());
            let state = Arc::new(AtomicU32::new(0));
            {
                let state = state.clone();
                self.total_staging.map_async(wgpu::MapMode::Read, .., move |r| state.store(if r.is_ok() { 1 } else { 2 }, Ordering::SeqCst));
            }
            wait_for_gpu(&self.device, "the tile count's read-back")?; // i18n: not shown (a detail of a GPU error)
            let total = match self.total_staging.get_mapped_range(..) {
                Ok(view) if state.load(Ordering::SeqCst) == 1 => bytemuck::cast_slice::<u8, u32>(&view)[0],
                _ => bail!("{}", tr("the GPU did not hand back a view's tile count (was the device lost?)")),
            };
            self.total_staging.unmap();
            anyhow::ensure!(total <= max_entries, "{}", tr!("{total} tile entries in one view: more than the GPU can sort ({max_entries})", total = total, max_entries = max_entries));
            self.note_total(size, total);
            // A viewer's next frames go without waiting while the sort has half again the estimate's room (`roomy`):
            // it gets that room now, or every frame would wait.
            let room = if training {
                total as usize
            } else {
                let est = self.estimate(size).unwrap_or(total) as usize;
                (est + est / 2).min(max_entries as usize)
            };
            self.ensure_sort(room);
            if seen.is_none() {
                self.redraw = false;
            }
            total
        };
        let (keys, values, hist, hist_offsets) = {
            let s = self.sort.as_ref().expect("sort");
            (s.keys.clone(), s.values.clone(), s.hist.clone(), s.hist_offsets.clone())
        };
        let (out_color, out_state, d_pixel, target_buf, ranges) = {
            let i = self.image.as_ref().expect("image");
            (i.out_color.clone(), i.out_state.clone(), i.d_pixel.clone(), i.target.clone(), i.ranges.clone())
        };
        let tiles = (cam.width.div_ceil(tile), cam.height.div_ceil(tile));
        enc.clear_buffer(&ranges, 0, Some((tiles.0 as u64 * tiles.1 as u64) * 8));
        if total > 0 {
            self.section("duplicate");
            match (self.k.training.as_ref().filter(|_| split), self.big.clone()) {
                (Some(t), Some(big)) => {
                    let (dup_vis, big_pass) = if tile8 { (t.duplicate_visible8.clone(), t.duplicate_big8.clone()) } else { (t.duplicate_visible.clone(), t.duplicate_big.clone()) };
                    let bind = self.bind_cached(&dup_vis, &[(0, &self.frame), (1, &proj), (2, &offsets), (3, &keys[0]), (4, &values[0]), (5, &counts), (7, &visible_ids), (8, &self.vis_meta)]);
                    let mut pass = self.pass(&mut enc);
                    self.dispatch_indirect_buf_in(&mut pass, &dup_vis, &bind, &self.vis_meta, 4);
                    let bind = self.bind_cached(&big_pass, &[(0, &self.frame), (1, &proj), (2, &offsets), (3, &keys[0]), (4, &values[0]), (5, &counts), (6, &big)]);
                    self.dispatch_in(&mut pass, &big_pass, &bind, (512, 1));
                }
                // A viewer's projection (shaders/project.wgsl) listed its large splats: theirs are written by whole workgroups.
                (_, big) => {
                    let big = big.expect("made by the projection");
                    let bind = self.bind_cached(&self.k.big_duplicate, &[(0, &self.frame), (1, &proj), (2, &offsets), (3, &keys[0]), (4, &values[0]), (5, &counts)]);
                    let rest = self.bind_cached(&self.k.big_duplicate_rest, &[(0, &self.frame), (1, &proj), (2, &offsets), (3, &keys[0]), (4, &values[0]), (5, &counts), (6, &big)]);
                    let mut pass = self.pass(&mut enc);
                    self.dispatch_in(&mut pass, &self.k.big_duplicate, &bind, groups(n));
                    self.dispatch_in(&mut pass, &self.k.big_duplicate_rest, &rest, (512, 1));
                }
            }
            self.section("sort");
            {
                let mut pass = self.pass(&mut enc);
                self.dispatch_sort(&mut pass, total, &keys, &values, &hist, &hist_offsets, &total_out);
            }
            self.section("ranges");
            let bind = self.bind_cached(&self.k.ranges, &[(0, &self.frame), (1, &keys[0]), (2, &ranges), (3, &total_out)]);
            if pipelined.is_some() {
                self.dispatch_counted(&mut enc, &self.k.ranges, &bind);
            } else {
                self.dispatch(&mut enc, &self.k.ranges, &bind, groups(total as usize));
            }
        }
        // The loss passes work on 16×16 blocks of pixels whatever the raster's tiles.
        let loss_tiles = (cam.width.div_ceil(cpu::TILE), cam.height.div_ceil(cpu::TILE));
        enc = self.pace(enc, 0)?;
        if let Some(seen) = seen {
            // A visibility round walks the entries as the forward pass would, recording what each Gaussian shows.
            self.section("visibility");
            let t = self.training()?;
            let mask = mask.as_ref().expect("checked above");
            if self.visibility_sum {
                let bind = self.bind(&t.contribution, &[(0, &self.frame), (1, &proj), (2, &values[0]), (3, &ranges), (8, mask), (9, seen)]);
                self.dispatch(&mut enc, &t.contribution, &bind, tiles);
            } else if self.visibility_over > 0.0 {
                let bind = self.bind(&t.visibility_over, &[(0, &self.frame), (1, &proj), (2, &values[0]), (3, &ranges), (8, mask), (10, seen)]);
                self.dispatch(&mut enc, &t.visibility_over, &bind, tiles);
            } else {
                let bind = self.bind(&t.visibility, &[(0, &self.frame), (1, &proj), (2, &values[0]), (3, &ranges), (8, mask), (9, seen)]);
                self.dispatch(&mut enc, &t.visibility, &bind, tiles);
            }
            // Governed, the round went to the GPU already (and this encoder is empty but for the count).
            let enc = self.pace(enc, 1)?;
            self.submit(enc, size, pipelined.map(|_| cap))?;
            return Ok(total);
        }
        self.section("forward");
        // A viewer's view drawn into its picture (Gpu::draw): one pass blends, lays the sky map under it and writes the texture.
        if let Some((view, alpha)) = self.present_into.take().filter(|_| !train && self.k.training.is_none() && frame.probe[2] <= 0.5) {
            let (pipeline, long) = if alpha {
                (&self.k.forward_present_alpha, self.k.forward_present_long_alpha.as_ref())
            } else {
                (&self.k.forward_present, self.k.forward_present_long.as_ref())
            };
            let sky = self.sky.as_ref().map_or_else(|| self.no_sky.clone(), |s| s.texels.clone());
            // The list of long tiles: [0] their count, cleared each view, [1] whether there is a kernel for them (written once), then room
            // for every tile of the view.
            let room = 4 * (2 + u64::from(tiles.0) * u64::from(tiles.1));
            if self.long_tiles.as_ref().is_none_or(|b| b.size() < room) {
                let list = storage(&self.device, "long tiles", room);
                self.queue.write_buffer(&list, 0, bytemuck::cast_slice(&[0u32, u32::from(self.k.forward_present_long.is_some())]));
                self.long_tiles = Some(list);
            }
            let long_tiles = self.long_tiles.clone().expect("made above");
            enc.clear_buffer(&long_tiles, 0, Some(4));
            let bind_for = |pipeline: &wgpu::ComputePipeline| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("forward present"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.frame.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: proj.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: values[0].as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: ranges.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 8, resource: sky.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry { binding: 10, resource: long_tiles.as_entire_binding() },
                    ],
                })
            };
            let bind = bind_for(pipeline);
            let long = long.map(|long| (long, bind_for(long)));
            {
                // Both in one compute pass: the long tiles' groups read only the list the first dispatch wrote, which a dispatch
                // boundary inside a pass orders.
                let mut pass = self.pass(&mut enc);
                self.dispatch_in(&mut pass, pipeline, &bind, tiles);
                if let Some((long, bind)) = &long {
                    // raster_present.wgsl LONG_GROUPS.
                    self.dispatch_in(&mut pass, long, bind, (128, 1));
                }
            }
            self.submit(enc, size, pipelined.map(|_| cap))?;
            self.paced_part(2)?;
            if let Some(p) = self.profiler.as_ref().filter(|p| !p.deferred) {
                p.collect(&self.device, &self.queue);
            }
            return Ok(if pipelined.is_some() { self.estimate(size).unwrap_or(0) } else { total });
        }
        let colour_step = matches!(target, Target::Color { .. });
        let depth_step = matches!(target, Target::Depth { .. });
        let scene_mask = mask.as_ref().filter(|_| colour_step);
        if let (true, Some(mask)) = (masked, scene_mask) {
            let mut pass = self.pass(&mut enc);
            self.forward_masked(&mut pass, &proj, &values, &ranges, &out_color, &out_state, mask, tiles);
        } else {
            let forward = match self.k.training.as_ref() {
                Some(t) if tile8 && self.nested_forward && depth_step => t.forward_nested_depth8.as_ref().unwrap_or(&t.forward_nested8),
                Some(t) if tile8 && self.nested_forward => &t.forward_nested8,
                Some(t) if tile8 => &t.forward8,
                Some(t) if self.nested_forward => &t.forward_nested,
                _ => &self.k.forward,
            };
            let over = [(0, &self.frame), (1, &proj), (2, &values[0]), (3, &ranges), (4, &out_color), (5, &out_state)];
            match (self.forward_scene(tile8), scene_mask) {
                (Some(forward), Some(mask)) => {
                    let bind = self.bind_cached(forward, &[over[0], over[1], over[2], over[3], over[4], over[5], (6, mask)]);
                    self.dispatch(&mut enc, forward, &bind, tiles);
                }
                _ => {
                    let bind = self.bind_cached(forward, &over);
                    self.dispatch(&mut enc, forward, &bind, tiles);
                }
            }
        }
        if !depth_step {
            if let Some(texels) = self.sky.as_ref().map(|s| s.texels.clone()) {
                self.section("sky composite");
                let bind = self.bind_cached(&self.k.sky_composite, &[(0, &self.frame), (4, &out_color), (5, &out_state), (8, &texels)]);
                self.dispatch(&mut enc, &self.k.sky_composite, &bind, groups((cam.width * cam.height) as usize));
            }
        }
        match target {
            Target::Color { rgba, .. } => {
                let mask = mask.expect("checked above");
                let target_buf = if let Some((buf, _)) = resolved_view {
                    buf
                } else if let Some(b) = resident_target.and_then(|k| self.keyframes.get(k)).filter(|b| b.size() == (rgba.len() * 4) as u64) {
                    b.clone()
                } else {
                    self.queue.write_buffer(&target_buf, 0, bytemuck::cast_slice(rgba));
                    target_buf
                };
                let device = self.device.clone();
                let i = self.image.as_mut().expect("image");
                let room_px = i.room_px;
                let partials = (ssim > 0.0).then(|| i.partials.get_or_insert_with(|| storage(&device, "ssim partials", room_px * 36)).clone());
                let outliers = (robust > 0.0).then(|| i.robust.get_or_insert_with(|| (storage(&device, "residual", room_px * 4), storage(&device, "kept pixels", room_px * 4))).clone());
                let t = self.training()?;
                self.section("loss");
                let mut pass = self.pass(&mut enc);
                // The pixels this step trains on: the scene mask, less the robust loss's outlier blobs.
                let mut used = mask.clone();
                if let Some((resid, kept)) = &outliers {
                    let bind = self.bind_cached(&t.robust_residual, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &mask), (4, resid)]);
                    self.dispatch_in(&mut pass, &t.robust_residual, &bind, groups((cam.width * cam.height) as usize));
                    let bind = self.bind_cached(&t.robust_inliers, &[(0, &self.frame), (3, &mask), (4, resid), (5, kept)]);
                    self.dispatch_in(&mut pass, &t.robust_inliers, &bind, loss_tiles);
                    used = kept.clone();
                }
                if let Some(partials) = &partials {
                    let bind = self.bind_cached(&t.ssim_partials, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &used), (4, partials)]);
                    self.dispatch_in(&mut pass, &t.ssim_partials, &bind, loss_tiles);
                    let bind = self.bind_cached(&t.ssim_gradient, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &used), (4, partials), (5, &d_pixel)]);
                    self.dispatch_in(&mut pass, &t.ssim_gradient, &bind, loss_tiles);
                } else {
                    let bind = self.bind_cached(&t.loss_color, &[(0, &self.frame), (1, &out_color), (2, &target_buf), (3, &used), (4, &d_pixel)]);
                    self.dispatch_in(&mut pass, &t.loss_color, &bind, groups((cam.width * cam.height) as usize));
                }
            }
            Target::Depth { samples, .. } => {
                if self.samples.as_ref().is_none_or(|(c, _)| *c < samples.len()) {
                    let cap = samples.len().next_power_of_two().max(1024);
                    self.samples = Some((cap, storage(&self.device, "depth samples", cap as u64 * 16)));
                    self.forget_binds();
                }
                let (room, buf) = self.samples.clone().expect("samples");
                // The samples, then zeros ("no sample") as far as the kernel's last workgroups reach. The queue's write lands
                // before the encoder's clear runs.
                if !samples.is_empty() {
                    self.queue.write_buffer(&buf, 0, bytemuck::cast_slice(samples));
                }
                let over = groups(samples.len());
                let reached = (over.0 as usize * over.1 as usize * 256).min(room);
                if samples.len() < reached {
                    enc.clear_buffer(&buf, (samples.len() * 16) as u64, Some(((reached - samples.len()) * 16) as u64));
                }
                enc.clear_buffer(&d_pixel, 0, Some((cam.width as u64 * cam.height as u64) * 16));
                let t = self.training()?;
                self.section("depth_loss");
                let bind = self.bind_cached(&t.depth_loss, &[(0, &self.frame), (1, &out_color), (2, &buf), (3, &d_pixel)]);
                self.dispatch(&mut enc, &t.depth_loss, &bind, over);
            }
            Target::None => {}
        }
        if train {
            enc = self.pace(enc, 1)?;
            let kind = match (colour_step, frame.confidence[2] as u32) {
                (true, 0) if masked => BackwardKind::MaskedColor,
                (true, 0) => BackwardKind::Color,
                (false, 0) => BackwardKind::Depth,
                (false, 2) => BackwardKind::DepthStats,
                _ => BackwardKind::Full,
            };
            self.backward_into(&mut enc, &proj, &values[usize::from(masked)], &ranges, &out_state, &d_pixel, tiles, lr, kind, use_lazy);
            if lr.is_some() && colour_step {
                self.sky_step(&mut enc, &out_state, &d_pixel, (cam.width * cam.height) as usize);
            }
        }
        // The auto focus's histogram, to a free readback (none free: this frame's is not read).
        let probe_slot = if frame.probe[2] > 0.5 && !split { self.probes.iter().position(|p| p.state.load(Ordering::SeqCst) == 0) } else { None };
        if let Some(i) = probe_slot {
            enc.copy_buffer_to_buffer(&self.probe_bins, 0, &self.probes[i].buffer, 0, (crate::dof::BINS * 4) as u64);
        }
        let probe_mapped = |gpu: &mut Self| {
            if let Some(i) = probe_slot {
                gpu.probe_seq += 1;
                let p = &mut gpu.probes[i];
                p.seq = gpu.probe_seq;
                p.state.store(1, Ordering::SeqCst);
                let state = p.state.clone();
                p.buffer.map_async(wgpu::MapMode::Read, .., move |res| state.store(if res.is_ok() { 2 } else { 3 }, Ordering::SeqCst));
            }
        };
        self.submit(enc, size, pipelined.map(|_| cap))?;
        probe_mapped(self);
        self.paced_part(2)?;
        if let Some(p) = self.profiler.as_ref().filter(|p| !p.deferred) {
            p.collect(&self.device, &self.queue);
        }
        Ok(if pipelined.is_some() { self.estimate(size).unwrap_or(0) } else { total })
    }

    /// Hands the last part of a view of `size` to the GPU. With `cap` (the sort's room it was given without waiting for its
    /// count) its true count comes back through the ring, whatever the view was for: a slot still in flight is waited for
    /// first.
    fn submit(&mut self, mut enc: wgpu::CommandEncoder, size: (u32, u32), cap: Option<u32>) -> anyhow::Result<()> {
        self.note_submit();
        let Some(cap) = cap else {
            self.queue.submit([enc.finish()]);
            return Ok(());
        };
        let slot = self.ring_next;
        self.wait_readback(slot)?;
        self.ring_next = (slot + 1) % RING;
        enc.copy_buffer_to_buffer(&self.total_out, 0, &self.ring[slot].buffer, 0, 16);
        let index = self.queue.submit([enc.finish()]);
        let r = &mut self.ring[slot];
        r.size = size;
        r.cap = cap;
        r.submission = Some(index);
        r.state.store(1, Ordering::SeqCst);
        let state = r.state.clone();
        r.buffer.map_async(wgpu::MapMode::Read, .., move |res| state.store(if res.is_ok() { 2 } else { 3 }, Ordering::SeqCst));
        Ok(())
    }

    /// Follows VRChat on this graphics card (as crate::priority::govern last saw it, so only in a process that governs
    /// itself): while it runs, SteamVR's frame timing paces the steps (crate::governor); once it closes, nothing does.
    /// Some(true) when the governor just joined, Some(false) when it just left.
    pub fn follow_vrchat(&mut self) -> Option<bool> {
        let beside = crate::priority::vrchat() && !self.integrated;
        if beside && self.governor.is_none() {
            self.governor = crate::governor::Governor::connect();
            self.governor.is_some().then_some(true)
        } else if !beside && self.governor.is_some() {
            self.drop_governor();
            Some(false)
        } else {
            None
        }
    }

    /// The governor goes (what it cost stays in [`Gpu::pacing`]).
    fn drop_governor(&mut self) {
        if let Some(g) = self.governor.take() {
            self.paced_before = self.paced_before.add(&g.tally);
        }
    }

    /// What pacing beside VRChat cost this device's work so far, the governors that left included (RECONSTRUCT-10).
    pub fn pacing(&self) -> crate::governor::Tally {
        self.governor.as_ref().map_or(self.paced_before, |g| self.paced_before.add(&g.tally))
    }

    /// While governed: waits until VRChat's frames leave part `part` of a step its GPU time idle (a governor that saw
    /// SteamVR quit is dropped).
    fn pace_wait(&mut self, part: usize) {
        let pause = self.pause.clone();
        let asked = move || pause.as_ref().is_some_and(|p| p.asked());
        if let Some(g) = self.governor.as_mut() {
            if !g.wait(self.paced[part], &asked) {
                self.drop_governor();
            }
        }
    }

    /// While governed: hands part `part` (what `enc` holds) to the GPU, times it to its end, and waits for the next part's
    /// turn; the encoder to go on with. Ungoverned, `enc` itself.
    fn pace(&mut self, enc: wgpu::CommandEncoder, part: usize) -> anyhow::Result<wgpu::CommandEncoder> {
        if self.governor.is_none() {
            return Ok(enc);
        }
        self.queue.submit([enc.finish()]);
        self.note_submit();
        self.paced_part(part)?;
        self.pace_wait(part + 1);
        Ok(self.device.create_command_encoder(&Default::default()))
    }

    /// While governed: waits for the GPU to finish what was submitted, part `part` of a step, and keeps its time.
    fn paced_part(&mut self, part: usize) -> anyhow::Result<()> {
        if self.governor.is_none() {
            return Ok(());
        }
        let start = std::time::Instant::now();
        wait_for_gpu(&self.device, "a paced part of a step")?; // i18n: not shown (a detail of a GPU error)
        // A moving average: one slow part (VRChat's work in between) moves it a quarter.
        let took = start.elapsed();
        self.paced[part] = (self.paced[part] * 3 + took) / 4;
        Ok(())
    }

    /// The backward pass: the rasteriser's (two pixels a thread on both 16×16 and 8×8 tiles, specialised for plain
    /// colour and depth steps), then the projection backward, with this step's Adam step (`lr`) in the same pass, or
    /// writing the parameter gradients alone (tests: [`Gpu::read_grads`]).
    #[allow(clippy::too_many_arguments)]
    fn backward_into(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        proj: &wgpu::Buffer,
        values: &wgpu::Buffer,
        ranges: &wgpu::Buffer,
        out_state: &wgpu::Buffer,
        d_pixel: &wgpu::Buffer,
        tiles: (u32, u32),
        lr: Option<LearningRates>,
        kind: BackwardKind,
        use_lazy: bool,
    ) {
        if let Some(lr) = lr {
            self.step += 1;
            if use_lazy {
                self.record_adam_lr(self.step, lr);
            }
        }
        // Gates (project_backward_adam.wgsl): bit 0 the noise spares the anchored, bit 1 only what this step shows, bit 2
        // colours stay within 0–1.
        let (noise, gate) = (self.noise, u32::from(self.noise_gate) | u32::from(self.noise_visible) << 1 | u32::from(self.clamp_colors) << 2);
        let info = lr.map(|lr| self.uniform_at(("adam", 0), &AdamInfo { lr: rates_of(lr), beta: [0.9, 0.999, 1e-15, noise * lr.means], n: [(self.count * PACKED) as u32, self.step, gate, 0x5eed] }));
        if info.is_none() {
            // The gradients alone: where they go, made by the first step that asks (the kernel writes every slot).
            let s = self.splats.as_mut().expect("splats");
            if s.grads.is_none() {
                s.grads = Some(storage(&self.device, "grads", (s.cap * PACKED * 4) as u64));
            }
        }
        let s = self.splats.as_ref().expect("splats");
        // No clear of grad2d: it is zero here, as the projection backward zeroes the sums it reads (new buffers start
        // zeroed).
        let t = self.k.training.as_ref().expect("a training GPU");
        self.section("backward");
        let sky = self.sky.as_ref().map_or(&self.no_sky, |s| &s.texels);
        let (backward, needs_sky) = match (self.tile8_step, self.reference_backward, kind) {
            (true, true, _) => (&t.backward8, true),
            (false, true, _) => (&t.backward, true),
            (true, false, BackwardKind::Depth) => (&t.backward8_depth, false),
            (true, false, BackwardKind::DepthStats) => (&t.backward8_depth_stats, false),
            (true, false, BackwardKind::Color) => (&t.backward8_color, true),
            (_, false, BackwardKind::MaskedColor) => (&t.masked.as_ref().expect("masked forward").backward, true),
            (true, false, BackwardKind::Full) => (&t.backward8, true),
            (false, false, BackwardKind::Color) => (&t.backward_blocks_color, true),
            (false, false, _) => (&t.backward_blocks, true),
        };
        let bind = if needs_sky {
            self.bind_cached(backward, &[(0, &self.frame), (1, proj), (2, values), (3, ranges), (5, out_state), (6, d_pixel), (7, &s.grad2d), (8, sky)])
        } else {
            self.bind_cached(backward, &[(0, &self.frame), (1, proj), (2, values), (3, ranges), (5, out_state), (6, d_pixel), (7, &s.grad2d)])
        };
        self.dispatch(enc, backward, &bind, tiles);
        match info {
            Some(info) if use_lazy => {
                self.section("project_backward + adam");
                let bind = self.bind_cached(
                    &t.project_backward_adam_lazy,
                    &[
                        (0, &self.frame),
                        (1, &s.params),
                        (2, proj),
                        (3, &s.grad2d),
                        (4, &s.filter),
                        (5, &s.stats),
                        (6, &s.m1),
                        (7, &s.m2),
                        (8, &info),
                        (9, &s.visible_ids),
                        (10, &self.vis_meta),
                    ],
                );
                self.dispatch_indirect_buf(enc, &t.project_backward_adam_lazy, &bind, &self.vis_meta, 4);
            }
            Some(info) => {
                self.section("project_backward + adam");
                let bind = self.bind_cached(&t.project_backward_adam, &[(0, &self.frame), (1, &s.params), (2, proj), (3, &s.grad2d), (4, &s.filter), (5, &s.stats), (6, &s.m1), (7, &s.m2), (8, &info), (13, &s.counts)]);
                self.dispatch(enc, &t.project_backward_adam, &bind, groups(self.count));
            }
            None => {
                self.section("project_backward");
                let grads = s.grads.as_ref().expect("made above");
                let bind = self.bind_cached(&t.project_backward, &[(0, &self.frame), (1, &s.params), (2, proj), (3, &s.grad2d), (4, grads), (5, &s.stats), (6, &s.filter), (7, &s.counts)]);
                self.dispatch(enc, &t.project_backward, &bind, groups(self.count));
            }
        }
    }

    /// [`Gpu::backward_into`] dispatched into an already-open compute pass (no per-stage timestamp passes).
    #[allow(clippy::too_many_arguments)]
    fn backward_in_pass(
        &mut self,
        pass: &mut wgpu::ComputePass<'_>,
        proj: &wgpu::Buffer,
        values: &wgpu::Buffer,
        ranges: &wgpu::Buffer,
        out_state: &wgpu::Buffer,
        d_pixel: &wgpu::Buffer,
        tiles: (u32, u32),
        lr: Option<LearningRates>,
        kind: BackwardKind,
        use_lazy: bool,
    ) {
        if let Some(lr) = lr {
            self.step += 1;
            if use_lazy {
                self.record_adam_lr(self.step, lr);
            }
        }
        let (noise, gate) = (self.noise, u32::from(self.noise_gate) | u32::from(self.noise_visible) << 1 | u32::from(self.clamp_colors) << 2);
        let info = lr.map(|lr| self.uniform_at(("adam", 0), &AdamInfo { lr: rates_of(lr), beta: [0.9, 0.999, 1e-15, noise * lr.means], n: [(self.count * PACKED) as u32, self.step, gate, 0x5eed] }));
        if info.is_none() {
            let s = self.splats.as_mut().expect("splats");
            if s.grads.is_none() {
                s.grads = Some(storage(&self.device, "grads", (s.cap * PACKED * 4) as u64));
            }
        }
        let s = self.splats.as_ref().expect("splats");
        let t = self.k.training.as_ref().expect("a training GPU");
        let sky = self.sky.as_ref().map_or(&self.no_sky, |s| &s.texels);
        let (backward, needs_sky) = match (self.tile8_step, self.reference_backward, kind) {
            (true, true, _) => (&t.backward8, true),
            (false, true, _) => (&t.backward, true),
            (true, false, BackwardKind::Depth) => (&t.backward8_depth, false),
            (true, false, BackwardKind::DepthStats) => (&t.backward8_depth_stats, false),
            (true, false, BackwardKind::Color) => (&t.backward8_color, true),
            (_, false, BackwardKind::MaskedColor) => (&t.masked.as_ref().expect("masked forward").backward, true),
            (true, false, BackwardKind::Full) => (&t.backward8, true),
            (false, false, BackwardKind::Color) => (&t.backward_blocks_color, true),
            (false, false, _) => (&t.backward_blocks, true),
        };
        let bind = if needs_sky {
            self.bind_cached(backward, &[(0, &self.frame), (1, proj), (2, values), (3, ranges), (5, out_state), (6, d_pixel), (7, &s.grad2d), (8, sky)])
        } else {
            self.bind_cached(backward, &[(0, &self.frame), (1, proj), (2, values), (3, ranges), (5, out_state), (6, d_pixel), (7, &s.grad2d)])
        };
        self.dispatch_in(pass, backward, &bind, tiles);
        match info {
            Some(info) if use_lazy => {
                let bind = self.bind_cached(
                    &t.project_backward_adam_lazy,
                    &[
                        (0, &self.frame),
                        (1, &s.params),
                        (2, proj),
                        (3, &s.grad2d),
                        (4, &s.filter),
                        (5, &s.stats),
                        (6, &s.m1),
                        (7, &s.m2),
                        (8, &info),
                        (9, &s.visible_ids),
                        (10, &self.vis_meta),
                    ],
                );
                self.dispatch_indirect_buf_in(pass, &t.project_backward_adam_lazy, &bind, &self.vis_meta, 4);
            }
            Some(info) => {
                let bind = self.bind_cached(&t.project_backward_adam, &[(0, &self.frame), (1, &s.params), (2, proj), (3, &s.grad2d), (4, &s.filter), (5, &s.stats), (6, &s.m1), (7, &s.m2), (8, &info), (13, &s.counts)]);
                self.dispatch_in(pass, &t.project_backward_adam, &bind, groups(self.count));
            }
            None => {
                let grads = s.grads.as_ref().expect("made above");
                let bind = self.bind_cached(&t.project_backward, &[(0, &self.frame), (1, &s.params), (2, proj), (3, &s.grad2d), (4, grads), (5, &s.stats), (6, &s.filter), (7, &s.counts)]);
                self.dispatch_in(pass, &t.project_backward, &bind, groups(self.count));
            }
        }
    }

    /// Uploads every keyframe once (packed RGBA, as the colour steps take them) for steps to name in
    /// [`Gpu::resident_target`] instead of uploading their pixels: 8.3 MB a step through `write_buffer`, about a
    /// millisecond of the CPU's time a step, which bounds small scenes' steps.
    pub fn set_keyframes(&mut self, images: &[&[u32]]) {
        use rayon::prelude::*;
        // The copies into the upload buffers on every core.
        let device = &self.device;
        self.keyframes = images
            .par_iter()
            .map(|img| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("keyframe"), contents: bytemuck::cast_slice(img), usage: wgpu::BufferUsages::STORAGE }))
            .collect();
    }

    /// Gives the keyframes' graphics memory back ([`Gpu::set_keyframes`]): the buffers, and the kept bind groups that hold
    /// them. Steps upload their pixels again.
    pub fn release_keyframes(&mut self) {
        self.keyframes = Vec::new();
        self.resident_target = None;
        self.resident_view = None;
        self.forget_binds();
    }

    /// The sky map's gradient from this colour step's pixel gradients, then its Adam step (at the splats' step) on the
    /// texels the step looked up (shaders/sky_adam.wgsl): Adam over all two million texels and a clear of their sums
    /// cost 5–10 % of a training run.
    fn sky_step(&mut self, enc: &mut wgpu::CommandEncoder, out_state: &wgpu::Buffer, d_pixel: &wgpu::Buffer, pixels: usize) {
        let Some((width, texels, l)) = self.sky.as_ref().and_then(|s| Some((s.width, s.texels.clone(), s.learning.as_ref()?))) else {
            return;
        };
        let (grads, m1, m2, dirty_bits, dirty_list, dirty_meta) = (
            l.grads.clone(),
            l.m1.clone(),
            l.m2.clone(),
            l.dirty_bits.clone(),
            l.dirty_list.clone(),
            l.dirty_meta.clone(),
        );
        let count = width as usize * (width as usize / 2);
        let info = self.uniform_at(("sky adam", 0), &SkyAdamInfo { rate: [self.sky_lr, 0.9, 0.999, 1e-15], n: [count as u32, self.step, 0, 0] });
        let t = self.k.training.as_ref().expect("a training GPU");
        if let Some(sp) = self.splats.as_ref().filter(|_| self.profiler.is_some()) {
            // Timed, it waits for the splats' own backward pass as it does in a step's one pass: nothing it writes is
            // theirs, so Metal would run it beside them. (The clear below takes back what this copies.)
            enc.copy_buffer_to_buffer(&sp.grad2d, 0, &dirty_meta, 0, 4);
        }
        enc.clear_buffer(&dirty_meta, 0, Some(4));
        self.section("sky gradient");
        let bind = self.bind_cached(&t.sky_gradient, &[(0, &self.frame), (5, out_state), (6, d_pixel), (7, &grads), (9, &dirty_bits), (10, &dirty_list), (11, &dirty_meta)]);
        self.dispatch(enc, &t.sky_gradient, &bind, groups(pixels));
        let use_dirty = count.div_ceil(256) <= 65_535;
        #[cfg(test)]
        let use_dirty = use_dirty && !self.disable_dirty_sky;
        self.section("sky adam");
        if use_dirty {
            let bind = self.bind_cached(&t.sky_adam_dirty, &[(0, &info), (1, &texels), (2, &m1), (3, &grads), (4, &m2), (5, &dirty_bits), (6, &dirty_list)]);
            self.dispatch_indirect_buf(enc, &t.sky_adam_dirty, &bind, &dirty_meta, 0);
        } else {
            let bind = self.bind_cached(&t.sky_adam, &[(0, &info), (1, &texels), (2, &m1), (3, &grads), (4, &m2)]);
            self.dispatch(enc, &t.sky_adam, &bind, groups(count));
        }
    }

    fn sky_step_in_pass(&mut self, pass: &mut wgpu::ComputePass<'_>, out_state: &wgpu::Buffer, d_pixel: &wgpu::Buffer, pixels: usize) {
        let Some((width, texels, l)) = self.sky.as_ref().and_then(|s| Some((s.width, s.texels.clone(), s.learning.as_ref()?))) else {
            return;
        };
        let (grads, m1, m2, dirty_bits, dirty_list, dirty_meta) = (
            l.grads.clone(),
            l.m1.clone(),
            l.m2.clone(),
            l.dirty_bits.clone(),
            l.dirty_list.clone(),
            l.dirty_meta.clone(),
        );
        let count = width as usize * (width as usize / 2);
        let info = self.uniform_at(("sky adam", 0), &SkyAdamInfo { rate: [self.sky_lr, 0.9, 0.999, 1e-15], n: [count as u32, self.step, 0, 0] });
        let t = self.k.training.as_ref().expect("a training GPU");
        let bind = self.bind_cached(&t.sky_gradient, &[(0, &self.frame), (5, out_state), (6, d_pixel), (7, &grads), (9, &dirty_bits), (10, &dirty_list), (11, &dirty_meta)]);
        self.dispatch_in(pass, &t.sky_gradient, &bind, groups(pixels));
        let use_dirty = count.div_ceil(256) <= 65_535;
        #[cfg(test)]
        let use_dirty = use_dirty && !self.disable_dirty_sky;
        if use_dirty {
            let bind = self.bind_cached(&t.sky_adam_dirty, &[(0, &info), (1, &texels), (2, &m1), (3, &grads), (4, &m2), (5, &dirty_bits), (6, &dirty_list)]);
            self.dispatch_indirect_buf_in(pass, &t.sky_adam_dirty, &bind, &dirty_meta, 0);
        } else {
            let bind = self.bind_cached(&t.sky_adam, &[(0, &info), (1, &texels), (2, &m1), (3, &grads), (4, &m2)]);
            self.dispatch_in(pass, &t.sky_adam, &bind, groups(count));
        }
    }

    /// A sky map of `width` × `width / 2` texels (rgb, crate::sky::SkyMap's layout) behind the splats from now on;
    /// `None` takes it away. A training device trains it with the colour steps.
    pub fn set_sky(&mut self, sky: Option<(u32, &[[f32; 3]])>) -> anyhow::Result<()> {
        let Some((width, rgb)) = sky else {
            self.sky = None;
            self.forget_binds();
            return Ok(());
        };
        anyhow::ensure!(width >= 4 && width % 4 == 0 && rgb.len() == (width as usize) * (width as usize / 2), "{}", tr!("a sky map of {texels} texels for {width} across", texels = rgb.len(), width = width));
        let texels: Vec<[f32; 4]> = rgb.iter().map(|c| [c[0], c[1], c[2], 0.0]).collect();
        let bytes = (texels.len() * 16) as u64;
        let t = storage(&self.device, "sky texels", bytes);
        self.queue.write_buffer(&t, 0, bytemuck::cast_slice(&texels));
        let blocks = texels.len().div_ceil(256).max(1);
        let learning = self.k.training.as_ref().map(|k| SkyLearning {
            grads: storage(&self.device, "sky grads", texels.len() as u64 * 4 * k.sums.slot_bytes()),
            m1: storage(&self.device, "sky m1", bytes),
            m2: storage(&self.device, "sky m2", bytes),
            dirty_bits: storage(&self.device, "sky dirty bits", (blocks.div_ceil(32).max(1) * 4) as u64),
            dirty_list: storage(&self.device, "sky dirty list", (blocks * 4) as u64),
            dirty_meta: self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sky dirty meta"),
                contents: bytemuck::cast_slice(&[0u32, 1, 1, 0]),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::INDIRECT,
            }),
        });
        self.sky = Some(SkyBuffers { width, texels: t, learning });
        self.forget_binds();
        Ok(())
    }

    /// Which texels of the sky map training moved (their Adam moments are no longer zero), or `None` without a map
    /// trained on this device.
    pub fn sky_trained(&self) -> anyhow::Result<Option<Vec<bool>>> {
        let Some((s, l)) = self.sky.as_ref().and_then(|s| Some((s, s.learning.as_ref()?))) else { return Ok(None) };
        let n = s.width as usize * (s.width as usize / 2);
        let m2: Vec<[f32; 4]> = self.read(&l.m2, n)?;
        Ok(Some(m2.iter().map(|m| m[0] != 0.0 || m[1] != 0.0 || m[2] != 0.0).collect()))
    }

    /// The sky map as it is now (rgb per texel), or `None` without one.
    pub fn sky(&self) -> anyhow::Result<Option<(u32, Vec<[f32; 3]>)>> {
        let Some(s) = self.sky.as_ref() else { return Ok(None) };
        let n = s.width as usize * (s.width as usize / 2);
        let texels: Vec<[f32; 4]> = self.read(&s.texels, n)?;
        Ok(Some((s.width, texels.iter().map(|t| [t[0], t[1], t[2]]).collect())))
    }

    /// Backward from given pixel gradients (r, g, b, depth per pixel) after a forward [`Gpu::step`] with
    /// [`Target::None`] on the same camera; leaves the parameter gradients in place (see [`Gpu::read_grads`]).
    pub fn backward_from(&mut self, cam: &Camera, d_pixel: &[[f32; 4]]) {
        let i = self.image.as_ref().expect("image");
        let s = self.sort.as_ref().expect("sort");
        let splats = self.splats.as_ref().expect("splats");
        self.queue.write_buffer(&i.d_pixel, 0, bytemuck::cast_slice(d_pixel));
        let mut enc = self.device.create_command_encoder(&Default::default());
        // On the tiles the last render used.
        let tile = if self.tile8_step { 8 } else { cpu::TILE };
        let tiles = (cam.width.div_ceil(tile), cam.height.div_ceil(tile));
        let (proj, values, ranges, out_state, d_pixel) = (splats.proj.clone(), s.values[0].clone(), i.ranges.clone(), i.out_state.clone(), i.d_pixel.clone());
        self.backward_into(&mut enc, &proj, &values, &ranges, &out_state, &d_pixel, tiles, None, BackwardKind::Full, false);
        self.queue.submit([enc.finish()]);
    }

    /// Lab (`examples/rasterdump.rs`, the gpu-stacks experiment): one colour step's rasteriser inputs and outputs, read
    /// back so ports of the forward and backward kernels to other GPU languages (Triton, CUDA C++) can be checked and
    /// timed on real data. Runs the step without an Adam step, then the forward alone again (its output before the sky
    /// composite) and the rasteriser's backward alone into zeroed sums (the projection backward would read and zero
    /// them). Float sums on 16×16 tiles only (the training colour steps' path on Vulkan with f32 atomics).
    pub fn lab_raster_dump(&mut self, cam: &Camera, target: Target<'_>) -> anyhow::Result<RasterDump> {
        anyhow::ensure!(matches!(target, Target::Color { .. }), "a colour step"); // i18n: not shown (the lab raster dump of examples/rasterdump.rs: no window starts it)
        self.step(cam, [0.0; 3], target, None)?;
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        anyhow::ensure!(!self.tile8_step, "16×16 tiles"); // i18n: not shown (the lab raster dump of examples/rasterdump.rs: no window starts it)
        let t = self.k.training.as_ref().context("a training device")?; // i18n: not shown (the lab raster dump of examples/rasterdump.rs: no window starts it)
        anyhow::ensure!(matches!(t.sums, GradientSums::Float), "float gradient sums (this device has {:?})", t.sums); // i18n: not shown (the lab raster dump of examples/rasterdump.rs: no window starts it)
        let backward = if self.reference_backward { t.backward.clone() } else { t.backward_blocks.clone() };
        let i = self.image.as_ref().context("image")?;
        let s = self.sort.as_ref().context("sort")?;
        let sp = self.splats.as_ref().context("splats")?;
        let (out_color, out_state, d_pixel, ranges) = (i.out_color.clone(), i.out_state.clone(), i.d_pixel.clone(), i.ranges.clone());
        let (proj, values, grad2d) = (sp.proj.clone(), s.values[0].clone(), sp.grad2d.clone());
        let tiles = (cam.width.div_ceil(cpu::TILE), cam.height.div_ceil(cpu::TILE));
        let ntiles = (tiles.0 * tiles.1) as usize;
        let px = (cam.width * cam.height) as usize;
        let ranges_v: Vec<u32> = self.read(&ranges, 2 * ntiles)?;
        let entries = ranges_v.chunks(2).map(|r| r[1]).max().unwrap_or(0) as usize;
        let sky = self.sky.as_ref().map(|s| s.texels.clone());
        let mut enc = self.device.create_command_encoder(&Default::default());
        let forward = if self.nested_forward { t.forward_nested.clone() } else { self.k.forward.clone() };
        let bind = self.bind_cached(&forward, &[(0, &self.frame), (1, &proj), (2, &values), (3, &ranges), (4, &out_color), (5, &out_state)]);
        self.dispatch(&mut enc, &forward, &bind, tiles);
        enc.clear_buffer(&grad2d, 0, None);
        let sky_buf = sky.clone().unwrap_or_else(|| self.no_sky.clone());
        let bind = self.bind_cached(&backward, &[(0, &self.frame), (1, &proj), (2, &values), (3, &ranges), (5, &out_state), (6, &d_pixel), (7, &grad2d), (8, &sky_buf)]);
        self.dispatch(&mut enc, &backward, &bind, tiles);
        self.queue.submit([enc.finish()]);
        let sky_texels = match (&sky, self.sky.as_ref()) {
            (Some(b), Some(m)) => self.read(b, m.width as usize * (m.width as usize / 2))?,
            _ => Vec::new(),
        };
        Ok(RasterDump {
            frame: self.read(&self.frame, std::mem::size_of::<Frame>() / 4)?,
            proj: self.read(&proj, self.count * 16)?,
            values: self.read(&values, entries)?,
            ranges: ranges_v,
            out_color: self.read(&out_color, px)?,
            out_state: self.read(&out_state, px)?,
            d_pixel: self.read(&d_pixel, px)?,
            grad2d: self.read(&grad2d, self.count * GRAD2D)?,
            sky: sky_texels,
            count: self.count,
            tiles,
        })
    }

    /// Lab (`examples/rasterdump.rs --time N`): after [`Gpu::lab_raster_dump`], the forward and the rasteriser's backward
    /// of that step again `reps` times, each in its own submission, timed with GPU timestamps (needs
    /// [`DeviceOptions::profile`]): (forward ms, backward ms) per repeat, the backward into sums cleared before it.
    pub fn lab_time_raster(&mut self, cam: &Camera, reps: usize) -> anyhow::Result<Vec<(f64, f64)>> {
        let t = self.k.training.as_ref().context("a training device")?; // i18n: not shown (the lab raster dump of examples/rasterdump.rs: no window starts it)
        let backward = if self.reference_backward { t.backward.clone() } else { t.backward_blocks.clone() };
        let i = self.image.as_ref().context("image")?;
        let s = self.sort.as_ref().context("sort")?;
        let sp = self.splats.as_ref().context("splats")?;
        let (out_color, out_state, d_pixel, ranges) = (i.out_color.clone(), i.out_state.clone(), i.d_pixel.clone(), i.ranges.clone());
        let (proj, values, grad2d) = (sp.proj.clone(), s.values[0].clone(), sp.grad2d.clone());
        let tiles = (cam.width.div_ceil(cpu::TILE), cam.height.div_ceil(cpu::TILE));
        let sky_buf = self.sky.as_ref().map_or_else(|| self.no_sky.clone(), |s| s.texels.clone());
        let forward = if self.nested_forward { t.forward_nested.clone() } else { self.k.forward.clone() };
        let fbind = self.bind_cached(&forward, &[(0, &self.frame), (1, &proj), (2, &values), (3, &ranges), (4, &out_color), (5, &out_state)]);
        let bbind = self.bind_cached(&backward, &[(0, &self.frame), (1, &proj), (2, &values), (3, &ranges), (5, &out_state), (6, &d_pixel), (7, &grad2d), (8, &sky_buf)]);
        anyhow::ensure!(self.profiler.is_some(), "a profiling device (DeviceOptions::profile)");
        let mut out = Vec::with_capacity(reps);
        for _ in 0..reps {
            self.profiler.as_ref().expect("profiler").reset();
            let mut enc = self.device.create_command_encoder(&Default::default());
            self.section("forward");
            self.dispatch(&mut enc, &forward, &fbind, tiles);
            enc.clear_buffer(&grad2d, 0, None);
            self.section("backward");
            self.dispatch(&mut enc, &backward, &bbind, tiles);
            self.queue.submit([enc.finish()]);
            let p = self.profiler.as_ref().expect("profiler");
            p.collect(&self.device, &self.queue);
            let totals = p.totals.borrow();
            out.push((totals.get("forward").map_or(0.0, |v| v.0), totals.get("backward").map_or(0.0, |v| v.0)));
        }
        Ok(out)
    }

    /// A viewer's view from `cam` drawn straight into `target` (an RGBA8 storage texture of the camera's size), opaque or, with `alpha`,
    /// with what the splats leave of the background as transparency: what [`Gpu::step`] then [`Gpu::present`] (or
    /// [`Gpu::present_alpha`]) show, texel for texel, in one forward pass and one submission instead of three passes and two (batch
    /// 1229, kernels). [`Gpu::read_image`] has nothing new after it. Elsewhere than on a viewer, or for a view with no splat, it is
    /// those two calls.
    pub fn draw(&mut self, cam: &Camera, background: [f32; 3], target: &wgpu::TextureView, alpha: bool) -> anyhow::Result<()> {
        self.present_into = Some((target.clone(), alpha));
        let out = self.caught(|gpu| gpu.run(cam, background, Target::None, None, None, false));
        let fused = self.present_into.take().is_none();
        out?;
        if !fused {
            if alpha {
                self.present_alpha(target);
            } else {
                self.present(target);
            }
        }
        Ok(())
    }

    /// Writes the last rendered image (colour over the background) into `target`, an RGBA8 storage texture of the
    /// camera's size: the image a viewer shows. An error (a texture of another size or format) is caught and logged,
    /// not handed to the device's handler.
    pub fn present(&self, target: &wgpu::TextureView) {
        let Some(i) = self.image.as_ref() else { return };
        let invalid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = self.k.present.get_bind_group_layout(0);
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: i.out_color.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(target) },
            ],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.section("present");
        self.dispatch(&mut enc, &self.k.present, &bind, (i.width.div_ceil(16), i.height.div_ceil(16)));
        self.queue.submit([enc.finish()]);
        self.note_submit();
        if let Some(e) = block_on(invalid.pop()) {
            eprintln!("splat view: {e}");
        }
    }

    /// [`Gpu::present`] with what the splats left of the background as transparency, in premultiplied colour: for a
    /// render over black with no sky map.
    pub fn present_alpha(&self, target: &wgpu::TextureView) {
        let Some(i) = self.image.as_ref() else { return };
        let invalid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = self.k.present_alpha.get_bind_group_layout(0);
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present alpha"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: i.out_color.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(target) },
                wgpu::BindGroupEntry { binding: 3, resource: i.out_state.as_entire_binding() },
            ],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.section("present");
        self.dispatch(&mut enc, &self.k.present_alpha, &bind, (i.width.div_ceil(16), i.height.div_ceil(16)));
        self.queue.submit([enc.finish()]);
        self.note_submit();
        if let Some(e) = block_on(invalid.pop()) {
            eprintln!("splat view: {e}");
        }
    }

    /// The last rendered image: (r, g, b, depth) per pixel.
    pub fn read_image(&self) -> anyhow::Result<Vec<[f32; 4]>> {
        let i = self.image.as_ref().with_context(|| tr("nothing rendered"))?;
        let px = (i.width * i.height) as usize;
        self.read(&i.out_color, px)
    }

    /// What the training keyframes `cams` see of each Gaussian ([`Seen`]): its largest blending weight in their scene
    /// pixels, and the keyframes where it reaches [`SEEN_IN`], the compass sectors they looked from and their finest
    /// sampling rate. One visibility round a keyframe, without a wait between them; one that dropped entries is done again
    /// whole ([`Gpu::whole`]).
    pub fn seen(&mut self, cams: &[Camera], background: [f32; 3]) -> anyhow::Result<Vec<Seen>> {
        let n = self.count;
        let out = self.whole(|gpu, counted| {
            // Zeroed: a run's own.
            let view = storage(&gpu.device, "seen in a view", (n * 4) as u64);
            let out = storage(&gpu.device, "seen", (n * 16) as u64);
            for cam in cams {
                gpu.stop_if_paused()?;
                gpu.caught(|gpu| gpu.run(cam, background, Target::None, None, Some(&view), counted))?;
                let t = gpu.training()?;
                let s = gpu.splats.as_ref().with_context(|| tr("no Gaussians"))?;
                let eye = cam.position();
                let info = gpu.uniform(&[
                    n as u32,
                    SEEN_IN.to_bits(),
                    cam.fx.max(cam.fy).to_bits(),
                    0,
                    eye[0].to_bits(),
                    eye[1].to_bits(),
                    eye[2].to_bits(),
                    0,
                    cam.r[2][0].to_bits(),
                    cam.r[2][1].to_bits(),
                    cam.r[2][2].to_bits(),
                    cam.t[2].to_bits(),
                ]);
                let bind = gpu.bind(&t.seen, &[(0, &info), (1, &s.params), (2, &view), (3, &out)]);
                let mut enc = gpu.device.create_command_encoder(&Default::default());
                gpu.section("seen");
                gpu.dispatch(&mut enc, &t.seen, &bind, groups(n));
                gpu.queue.submit([enc.finish()]);
            }
            Ok(out)
        })?;
        let raw: Vec<[u32; 4]> = self.read(&out, n)?;
        Ok(raw.into_iter().map(|[w, views, sectors, rate]| Seen { weight: f32::from_bits(w), views, sectors: sectors as u16, rate: f32::from_bits(rate), beyond: 0.0 }).collect())
    }

    /// Each Gaussian's contribution to the scene pixels (the mask set for each image size) of `cams`: the sum of the
    /// blending weights α·T it reaches over them (LightGaussian's global significance; raster_contribution.wgsl), in
    /// pixels. Each view waits for its count, so no entry is dropped.
    pub fn contribution(&mut self, cams: &[Camera], background: [f32; 3]) -> anyhow::Result<Vec<f32>> {
        let n = self.count;
        if n == 0 {
            return Ok(Vec::new());
        }
        let view = storage(&self.device, "contribution in a view", (n * 4) as u64);
        let total = storage(&self.device, "contribution", (n * 4) as u64);
        self.visibility_sum = true;
        let round = cams.iter().try_for_each(|cam| -> anyhow::Result<()> {
            self.caught(|gpu| gpu.run(cam, background, Target::None, None, Some(&view), true))?;
            let t = self.training()?;
            let info = self.uniform(&[n as u32, 0, 0, 0]);
            let bind = self.bind(&t.contribution_fold, &[(0, &info), (1, &view), (2, &total)]);
            let mut enc = self.device.create_command_encoder(&Default::default());
            self.dispatch(&mut enc, &t.contribution_fold, &bind, groups(n));
            self.queue.submit([enc.finish()]);
            Ok(())
        });
        self.visibility_sum = false;
        round?;
        self.read::<f32>(&total, n)
    }

    /// Each Gaussian's largest blending weight in a scene pixel of any of `cams` (`at_least` 0), or with `at_least` a
    /// weight of at least that where one reaches it and 0 elsewhere (fading: threshold stores instead of an atomic
    /// maximum at every blend). A round that dropped entries, which would leave their Gaussians unseen and fade them, is
    /// done again whole ([`Gpu::whole`]).
    pub fn visibility(&mut self, cams: &[Camera], background: [f32; 3], at_least: f32) -> anyhow::Result<Vec<f32>> {
        let n = self.count;
        self.visibility_over = at_least;
        let seen = self.whole(|gpu, counted| {
            // Zeroed: a run's own.
            let seen = storage(&gpu.device, "seen", (n * 4) as u64);
            for cam in cams {
                gpu.stop_if_paused()?;
                gpu.caught(|gpu| gpu.run(cam, background, Target::None, None, Some(&seen), counted))?;
            }
            Ok(seen)
        });
        self.visibility_over = 0.0;
        self.read(&seen?, n)
    }

    /// PSNR of a render from `cam` against a keyframe over the scene pixels (the mask set for its size), computed on
    /// the device: only one partial sum per 256 pixels crosses the bus.
    pub fn score(&mut self, cam: &Camera, background: [f32; 3], rgba: &[u32]) -> anyhow::Result<f32> {
        Ok(self.scores(&[(*cam, rgba)], background)?[0])
    }

    /// [`Gpu::score`] of every one of `views`, in their order, with one wait for all of them: the device renders one view
    /// while the next is prepared. A round that dropped entries is done again whole ([`Gpu::whole`]).
    pub fn scores(&mut self, views: &[(Camera, &[u32])], background: [f32; 3]) -> anyhow::Result<Vec<f32>> {
        self.training()?;
        // Each view's partial sums, one after another.
        let mut parts = Vec::with_capacity(views.len());
        let mut room = 0;
        for (cam, rgba) in views {
            anyhow::ensure!(rgba.len() == (cam.width * cam.height) as usize, "{}", tr!("a keyframe of {pixels} pixels for a {width}×{height} camera", pixels = rgba.len(), width = cam.width, height = cam.height));
            let (gx, gy) = groups((cam.width * cam.height) as usize);
            let sums = (gx * gy) as usize;
            parts.push(room..room + sums);
            room += sums;
        }
        let partials = self.whole(|gpu, counted| {
            let partials = storage(&gpu.device, "scores", (room * 16) as u64);
            for ((cam, rgba), part) in views.iter().zip(&parts) {
                let mask = gpu.mask_for(None, cam.width, cam.height)?;
                gpu.caught(|gpu| gpu.run(cam, background, Target::None, None, None, counted))?;
                let t = gpu.training()?;
                let i = gpu.image.as_ref().with_context(|| tr("nothing rendered"))?;
                gpu.queue.write_buffer(&i.target, 0, bytemuck::cast_slice(rgba));
                let mut enc = gpu.device.create_command_encoder(&Default::default());
                let bind = gpu.bind_cached(&t.squared_error, &[(0, &gpu.frame), (1, &i.out_color), (2, &i.target), (3, &mask), (4, &i.d_pixel)]);
                gpu.section("score");
                gpu.dispatch(&mut enc, &t.squared_error, &bind, groups((cam.width * cam.height) as usize));
                enc.copy_buffer_to_buffer(&i.d_pixel, 0, &partials, (part.start * 16) as u64, (part.len() * 16) as u64);
                gpu.queue.submit([enc.finish()]);
            }
            Ok(partials)
        })?;
        let sums: Vec<[f32; 4]> = self.read(&partials, room)?;
        views
            .iter()
            .zip(parts)
            .map(|((cam, _), part)| {
                let (se, count) = sums[part].iter().fold((0f64, 0f64), |(s, c), p| (s + p[0] as f64, c + p[1] as f64));
                // No scene pixel is no score (not a perfect one).
                anyhow::ensure!(count > 0.0, "{}", tr!("no scene pixel to score in a {width}×{height} view", width = cam.width, height = cam.height));
                let mse = (se / count).max(1e-10);
                Ok((10.0 * (1.0 / mse).log10()) as f32)
            })
            .collect()
    }

    /// The pixels the last robust colour step kept (1) or left out (0).
    pub fn read_kept(&self) -> anyhow::Result<Vec<f32>> {
        let i = self.image.as_ref().with_context(|| tr("nothing rendered"))?;
        let (_, kept) = i.robust.as_ref().with_context(|| tr("nothing rendered"))?;
        self.read::<f32>(kept, (i.width * i.height) as usize)
    }

    /// The last step's loss gradient per pixel (r, g, b, depth), for tests.
    pub fn read_d_pixel(&self) -> anyhow::Result<Vec<[f32; 4]>> {
        let i = self.image.as_ref().with_context(|| tr("nothing rendered"))?;
        let px = (i.width * i.height) as usize;
        self.read(&i.d_pixel, px)
    }

    /// The last rendered final transmittance per pixel.
    pub fn read_transmittance(&self) -> anyhow::Result<Vec<f32>> {
        let i = self.image.as_ref().with_context(|| tr("nothing rendered"))?;
        let px = (i.width * i.height) as usize;
        Ok(self.read::<[u32; 2]>(&i.out_state, px)?.iter().map(|c| f32::from_bits(c[0])).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many random Gaussians in front of a camera whose image is not a whole number of tiles.
    fn scene(count: usize, width: u32, height: u32, seed: u64) -> (Gaussians, Camera) {
        let pose = [0.96, 0.0, 0.28, 0.0, 0.0, 1.0, 0.0, 0.0, -0.28, 0.0, 0.96, 0.0];
        let cam = Camera::from_strip(&pose, &[1.2, 1.2 * width as f32 / height as f32, 0.0, 0.0], width, height, 1.0);
        let mut g = Gaussians::default();
        let mut rng = fastrand::Rng::with_seed(seed);
        for _ in 0..count {
            let z = 1.0 + rng.f32() * 5.0;
            let p = cam.unproject(-10.0 + rng.f32() * (width as f32 + 20.0), -10.0 + rng.f32() * (height as f32 + 20.0), z);
            g.push(
                p,
                [-3.4 + rng.f32() * 1.2, -3.4 + rng.f32() * 1.2, -4.0 + rng.f32() * 1.5],
                [0.5 + rng.f32(), rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5],
                -1.5 + rng.f32() * 3.0,
                [rng.f32(), rng.f32(), rng.f32()],
            );
        }
        (g, cam)
    }

    /// A training device for every kind of gradient sums this adapter can do (none without a suitable GPU).
    fn devices() -> Vec<Gpu> {
        devices_with(0)
    }

    /// [`devices`] whose backward adds its sums as a subgroup of `lanes` lanes would ([`DeviceOptions::sum_lanes`]).
    fn devices_with(lanes: u32) -> Vec<Gpu> {
        GradientSums::ALL
            .into_iter()
            .filter_map(|sums| match Gpu::with_options(DeviceOptions { sums: Some(sums), sum_lanes: lanes, ..Default::default() }) {
                Ok(gpu) => Some(gpu),
                Err(e) => {
                    eprintln!("skipped {sums:?}: {e:#}");
                    None
                }
            })
            .collect()
    }

    /// The kernels of depth steps are built on 8×8 tiles, every other one on 16×16. Theirs are the same sources with
    /// one line of common.wgsl replaced as text: reformat that line and the replace matches nothing, without a word,
    /// and the "8" kernels are built on 16×16 tiles while the host sizes their tiles for 8.
    #[test]
    fn the_depth_steps_kernels_are_built_on_their_own_tiles() {
        let (sixteen, eight) = ("const TILE: u32 = 16u;", "const TILE: u32 = 8u;");
        for sums in GradientSums::ALL {
            let sources = kernel_sources(Some(sums), 0);
            let on_eight: Vec<&KernelSource> = sources.iter().filter(|k| k.name.ends_with(" 8")).collect();
            assert_eq!(on_eight.len(), 7, "{:?}", on_eight.iter().map(|k| k.name).collect::<Vec<_>>());
            for k in &sources {
                let (has, lacks) = if k.name.ends_with(" 8") { (eight, sixteen) } else { (sixteen, eight) };
                assert!(!k.code.contains(lacks), "{}: {lacks}", k.name);
                // Not every module has tiles (the scan, the sort): those that do say their size once.
                assert!(k.code.matches(has).count() <= 1, "{}: {has} more than once", k.name);
                assert!(!k.name.ends_with(" 8") || k.code.contains(has), "{}: built on 16×16 tiles", k.name);
            }
        }
    }

    /// On D3D12 the nested forward's modules are the flattened forward under the nested entry name, and still validate.
    #[test]
    fn d3d12_builds_the_flattened_forward_under_the_nested_name() {
        let nested: Vec<_> = kernel_sources(Some(GradientSums::Float), 0).into_iter().filter(|k| k.name.starts_with("raster forward nested")).collect();
        assert_eq!(nested.len(), 2);
        for k in nested {
            assert!(k.code.contains("for (var b0"), "{}: the nested loop off D3D12", k.name);
            let f = flattened_on_dx12(k);
            assert!(f.code.contains("fn forward_nested(") && !f.code.contains("for (var b0") && f.code.contains("let slot = (e - first)"), "{}", f.name);
            let module = naga::front::wgsl::parse_str(&f.code).unwrap_or_else(|e| panic!("{}: {}", f.name, e.emit_to_string(&f.code)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{}: {e:?}", f.name));
        }
    }

    /// Every kernel module of every kind of device parses and validates, and translates for Vulkan (SPIR-V) and, but for
    /// the f32-atomic sums no D3D12 device offers, for Direct3D (HLSL, shader model 6.6). On the CPU: no GPU needed.
    #[test]
    fn every_kernel_validates_and_translates() {
        let mut sources = kernel_sources(None, 0);
        for sums in GradientSums::ALL {
            for lanes in [0, 4, 8] {
                sources.extend(kernel_sources(Some(sums), lanes).into_iter().map(|k| (sums, k)).filter(|(_, k)| lanes == 0 || k.name == "raster backward").map(|(sums, k)| KernelSource { name: k.name, code: format!("// {sums:?}\n{}", k.code), entries: k.entries }));
            }
        }
        for k in &sources {
            let module = naga::front::wgsl::parse_str(&k.code).unwrap_or_else(|e| panic!("{}: {}", k.name, e.emit_to_string(&k.code)));
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{}: {e:?}", k.name));
            for entry in k.entries {
                assert!(module.entry_points.iter().any(|e| e.name == *entry), "{} has no entry {entry}", k.name);
            }
            // Subgroup operations need SPIR-V 1.3.
            let spirv = naga::back::spv::write_vec(&module, &info, &naga::back::spv::Options { lang_version: (1, 3), ..Default::default() }, None);
            assert!(spirv.is_ok(), "{}: SPIR-V {:?}", k.name, spirv.err());
            if !k.code.starts_with("// Float") {
                for entry in k.entries {
                    let mut out = String::new();
                    let options = naga::back::hlsl::Options { shader_model: naga::back::hlsl::ShaderModel::V6_6, ..Default::default() };
                    let pipeline = naga::back::hlsl::PipelineOptions { entry_point: Some((naga::ShaderStage::Compute, (*entry).into())) };
                    let written = naga::back::hlsl::Writer::new(&mut out, &options, &pipeline).write(&module, &info, None);
                    assert!(written.is_ok(), "{}::{entry}: HLSL {:?}", k.name, written.err());
                }
            }
        }
    }

    /// Every kernel a Mac builds translates to Metal's language (the Mac itself compiles them in every test here that
    /// makes a device; this says so on any computer): no FixedPoint, Metal has no 64-bit atomic adds. MSL 3.0: f32
    /// atomics need it.
    #[test]
    fn every_kernel_translates_for_metal() {
        let mut sources: Vec<(String, KernelSource)> = kernel_sources(None, 0).into_iter().map(|k| ("viewer".to_string(), k)).collect();
        for sums in [GradientSums::Float, GradientSums::CompareAndSwap] {
            sources.extend(kernel_sources(Some(sums), 0).into_iter().map(|k| (format!("{sums:?}"), k)));
        }
        for (kind, k) in &sources {
            let module = naga::front::wgsl::parse_str(&k.code).unwrap_or_else(|e| panic!("{}: {}", k.name, e.emit_to_string(&k.code)));
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{}: {e:?}", k.name));
            for entry in k.entries {
                let options = naga::back::msl::Options { lang_version: (3, 0), fake_missing_bindings: true, ..Default::default() };
                let pipeline = naga::back::msl::PipelineOptions { entry_point: Some((naga::ShaderStage::Compute, (*entry).into())), ..Default::default() };
                let written = naga::back::msl::write_string(&module, &info, &options, &pipeline);
                assert!(written.is_ok(), "{kind} {}::{entry}: MSL {:?}", k.name, written.err());
            }
        }
    }

    /// Sort keys: never more depth bits than f32 holds exactly, and a splat beyond the far plane stays in its tile.
    #[test]
    fn depth_keys_never_spill_into_the_tile_id() {
        // The 1080p depth-sample grid (240 × 110: 105 tiles) left 25 depth bits.
        for (w, h) in [(240u32, 110u32), (40, 30), (16, 16), (1920, 1080), (3840, 2160)] {
            let bits = depth_bits(w, h);
            let tiles = w.div_ceil(cpu::TILE) * h.div_ceil(cpu::TILE);
            assert!(bits <= 24 && (tiles - 1) < (1u32 << (32 - bits)) - 1, "{w}×{h}: {bits} bits");
            for z in [0.01f32, cpu::NEAR as f32, 1.0, 999.0, FAR, 5000.0, f32::INFINITY] {
                assert!(depth_key(z, bits) < (1 << bits), "{w}×{h}, z {z}");
            }
            // Order holds up to the far plane.
            assert!(depth_key(1.0, bits) < depth_key(2.0, bits) && depth_key(999.0, bits) <= depth_key(FAR, bits));
        }
    }

    #[test]
    fn forward_and_backward_match_the_cpu_reference() {
        forward_and_backward_match(devices());
        let reference: Vec<Gpu> = devices()
            .into_iter()
            .map(|mut g| {
                g.reference_backward = true;
                g
            })
            .collect();
        forward_and_backward_match(reference);
    }

    /// Specialised two-pixel backward kernels (16×16 colour, 8×8 colour, 8×8 plain depth, 8×8 depth with birth stats,
    /// and 8×8 full) match the one-pixel reference and the f64 CPU reference across every gradient slot and statistic.
    #[test]
    fn specialized_backward_kernels_match_reference() {
        let mut all_devices = devices();
        all_devices.extend(devices_with(8).into_iter().filter(|g| g.sums() != Some(GradientSums::CompareAndSwap)));
        for mut gpu in all_devices {
            let (g, cam) = scene(3000, 150, 90, 51);
            let bg = [0.15f32, 0.25, 0.35];
            let n = (cam.width * cam.height) as usize;
            let mut rng = fastrand::Rng::with_seed(52);
            let mask: Vec<f32> = (0..n).map(|k| if k % 17 == 0 { 0.0 } else { 1.0 }).collect();
            let samples: Vec<[f32; 4]> = (0..n)
                .filter(|k| k % 3 != 0)
                .map(|k| [(k % cam.width as usize) as f32, (k / cam.width as usize) as f32, 1.5 + rng.f32() * 3.0, 1.0])
                .collect();
            gpu.set_mask(cam.width, cam.height, &mask).expect("mask");
            gpu.set_sky(Some((16, &vec![[0.2, 0.4, 0.7]; 128]))).expect("sky");

            // 1. Colour steps on both 16×16 (656×496 > 640×480) and 8×8 (150×90).
            for (w, h, want_tile8) in [(656u32, 496u32, false), (150u32, 90u32, true)] {
                let (cg, ccam) = scene(3000, w, h, 51);
                let cn = (w * h) as usize;
                let ct: Vec<u32> = (0..cn).map(|_| rng.u32(..) | 0xff00_0000).collect();
                let cm: Vec<f32> = (0..cn).map(|k| if k % 17 == 0 { 0.0 } else { 1.0 }).collect();
                gpu.set_mask(w, h, &cm).expect("mask");
                gpu.tile8_all = false;
                gpu.birth_stats = 0;
                gpu.upload(&cg);
                gpu.reference_backward = true;
                gpu.step(&ccam, bg, Target::Color { rgba: &ct, scene_pixels: cn as f32, weight: 1.0, ssim: 0.2, robust: 0.0 }, None).expect("ref");
                assert_eq!(gpu.tile8_step, want_tile8);
                let want = gpu.read_grads().expect("ref grads");

                gpu.upload(&cg);
                gpu.reference_backward = false;
                gpu.step(&ccam, bg, Target::Color { rgba: &ct, scene_pixels: cn as f32, weight: 1.0, ssim: 0.2, robust: 0.0 }, None).expect("fast");
                assert_eq!(gpu.tile8_step, want_tile8);
                let got = gpu.read_grads().expect("fast grads");
                let scale = want.iter().map(|v| v.abs()).fold(0.0f32, f32::max).max(1e-9);
                let worst = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max) / scale;
                assert!(worst < 5e-5, "color {w}x{h} tile8={want_tile8}: worst {worst:.2e} of {scale:.2e}");
            }

            // 2. Depth steps on 8×8 with birth_stats = 0 (sum7) and birth_stats = BIRTH_STATS_DEPTH (depth_stats).
            gpu.tile8_all = false;
            for birth in [0u32, BIRTH_STATS_DEPTH] {
                gpu.birth_stats = birth;
                gpu.upload(&g);
                gpu.reference_backward = true;
                gpu.step(&cam, bg, Target::Depth { samples: &samples, weight: 0.3 }, None).expect("ref depth");
                let want = gpu.read_grads().expect("ref depth grads");
                let (_, _, _, want_stats) = gpu.download().expect("ref stats");

                gpu.upload(&g);
                gpu.reference_backward = false;
                gpu.step(&cam, bg, Target::Depth { samples: &samples, weight: 0.3 }, None).expect("fast depth");
                let got = gpu.read_grads().expect("fast depth grads");
                let (_, _, _, got_stats) = gpu.download().expect("fast stats");
                let scale = want.iter().map(|v| v.abs()).fold(0.0f32, f32::max).max(1e-9);
                let worst = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max) / scale;
                assert!(worst < 5e-5, "depth birth={birth}: worst grad {worst:.2e} of {scale:.2e}");
                let s_scale = want_stats.iter().flat_map(|s| s.iter()).map(|v| v.abs()).fold(0.0f32, f32::max).max(1e-9);
                let s_worst = want_stats
                    .iter()
                    .zip(&got_stats)
                    .flat_map(|(a, b)| a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()))
                    .fold(0.0f32, f32::max)
                    / s_scale;
                assert!(s_worst < 5e-5, "depth birth={birth}: worst stats {s_worst:.2e} of {s_scale:.2e}");
            }
        }
    }

    /// A training step's fused projection backward and Adam step moves every Gaussian as the projection backward's
    /// gradients and a CPU Adam step do (those it shows and, with no gradient, those it does not).
    #[test]
    fn small_moments_keep_tiny_variances_through_a_checkpoint() {
        let Ok(mut gpu) = Gpu::new() else { return };
        let (g, _) = scene(17, 64, 32, 63);
        let mut m = vec![0.0; g.len() * PACKED];
        let mut v = m.clone();
        m[3] = -1.0 / 1024.0;
        v[16] = 2.0_f32.powi(-90);
        gpu.upload_with_moments(&g, Some((&m, &v)));
        let s = gpu.splats.as_ref().unwrap();
        assert_eq!(s.m1.size() + s.m2.size(), s.params.size());
        let state = gpu.training_state().unwrap();
        gpu.restore_training(&state);
        let (_, m1, m2, _) = gpu.download().unwrap();
        assert_eq!(m1, m);
        assert_eq!(m2, v);
    }

    #[test]
    fn fused_adam_steps_as_a_cpu_adam_step() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (g, cam) = scene(3000, 160, 90, 61);
        let mut zoomed = cam;
        zoomed.fx *= 2.5;
        zoomed.fy *= 2.5;
        let mut rng = fastrand::Rng::with_seed(62);
        let target: Vec<u32> = (0..cam.width * cam.height).map(|_| rng.u32(..) | 0xff00_0000).collect();
        gpu.set_mask(cam.width, cam.height, &vec![1.0; (cam.width * cam.height) as usize]).expect("mask");
        let lr = LearningRates { means: 1e-3, log_scales: 0.005, rotations: 0.001, opacity: 0.05, colors: 0.0025 };
        let px = (cam.width * cam.height) as f32;
        // Moments from a first step on the whole view, then a step on a zoomed view that leaves some Gaussians unshown.
        gpu.upload(&g);
        gpu.step(&cam, [0.0; 3], Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 }, Some(lr)).expect("step");
        let (before, m1, m2, _) = gpu.download().expect("download");
        gpu.step(&zoomed, [0.0; 3], Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 }, None).expect("gradients");
        let grads = gpu.read_grads().expect("gradients");
        gpu.upload_with_moments(&before, Some((&m1, &m2)));
        gpu.step = 1;
        gpu.step(&zoomed, [0.0; 3], Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 }, Some(lr)).expect("step");
        let (after, _, _, _) = gpu.download().expect("download");
        let rates = rates_of(lr);
        let (b1, b2, eps, t) = (0.9f64, 0.999f64, 1e-15f64, 2.0f64);
        let (p0, p1) = (before.pack(), after.pack());
        let (mut compared, mut off, mut unshown_moved) = (0usize, 0usize, 0usize);
        for k in 0..p0.len() {
            let slot = k % PACKED;
            if rates[slot] == 0.0 {
                continue;
            }
            let (g, m, v) = (grads[k] as f64, m1[k] as f64, m2[k] as f64);
            let m = b1 * m + (1.0 - b1) * g;
            let v = b2 * v + (1.0 - b2) * g * g;
            let expected = p0[k] as f64 - rates[slot] as f64 * (m / (1.0 - b1.powf(t))) / ((v / (1.0 - b2.powf(t))).sqrt() + eps);
            let moved = (p0[k] as f64 - expected).abs();
            if g == 0.0 && moved > 0.0 {
                unshown_moved += 1;
            }
            // Float atomics sum each gradient in any order: compare where the step moved the parameter.
            if moved > 1e-6 {
                compared += 1;
                if (p1[k] as f64 - expected).abs() > 0.01 * moved + 1e-7 {
                    off += 1;
                }
            }
        }
        eprintln!("fused Adam against a CPU Adam step: {off} of {compared} moved parameters off by over 1 %; {unshown_moved} moved by momentum alone");
        assert!(unshown_moved > 100, "the zoomed view showed every Gaussian");
        assert!(compared > 10_000 && off * 1000 < compared, "{off} of {compared}");
    }

    /// A paused run's state comes back whole on another device: parameters, each Gaussian's restart slot, moments,
    /// statistics, and the sky map's texels and moments; and the steps go on from it.
    #[test]
    fn a_devices_training_state_comes_back_on_another_device() {
        let (w, h) = (64, 48);
        let (g, cam) = scene(400, w, h, 7);
        let target = vec![0xff40_8040u32; (w * h) as usize];
        let lr = LearningRates { means: 1e-3, log_scales: 0.005, rotations: 0.001, opacity: 0.05, colors: 0.0025 };
        let color = || Target::Color { rgba: &target, scene_pixels: (w * h) as f32, weight: 1.0, ssim: 0.2, robust: 0.0 };
        let Some(mut a) = devices().into_iter().next() else { return };
        a.upload(&g);
        a.set_mask(w, h, &vec![1.0; (w * h) as usize]).unwrap();
        a.set_sky(Some((8, &vec![[0.25, 0.5, 0.75]; 32]))).unwrap();
        for _ in 0..20 {
            a.step(&cam, [0.0; 3], color(), Some(lr)).unwrap();
        }
        let state = a.training_state().unwrap();
        let sky = a.sky_learning().unwrap().expect("a sky map");
        let step = a.step;
        assert!(state.m2.iter().any(|v| *v != 0.0), "the steps left moments");
        drop(a);
        let Some(mut b) = devices().into_iter().next() else { return };
        b.restore_training(&state);
        b.restore_sky_learning(Some(&sky)).unwrap();
        b.step = step;
        b.set_mask(w, h, &vec![1.0; (w * h) as usize]).unwrap();
        let again = b.training_state().unwrap();
        assert_eq!((&again.params, &again.m1, &again.m2, &again.stats), (&state.params, &state.m1, &state.m2, &state.stats));
        let sky_again = b.sky_learning().unwrap().expect("a sky map");
        assert_eq!((sky_again.width, &sky_again.m1, &sky_again.m2), (sky.width, &sky.m1, &sky.m2));
        let before = b.score(&cam, [0.0; 3], &target).unwrap();
        for _ in 0..20 {
            b.step(&cam, [0.0; 3], color(), Some(lr)).unwrap();
        }
        assert!(b.score(&cam, [0.0; 3], &target).unwrap() > before, "and it goes on learning");
    }

    #[test]
    fn a_low_priority_device_trains_alike() {
        let Ok(gpu) = Gpu::with_options(DeviceOptions { low_priority: true, ..Default::default() }) else { return };
        eprintln!("adapter {}; free {:?} MB", gpu.adapter, gpu.free_memory().map(|b| b >> 20));
        if let Some(free) = gpu.free_memory() {
            assert!(free > 64 << 20 && free < 1 << 40, "{free}");
        }
        forward_and_backward_match(vec![gpu]);
    }

    /// The backward's generic sums as 4-, 8- and 16-lane subgroups add them (lanes adding slot k, k + lanes, …): on an
    /// 8-lane device slots 8 and 9 (blue and depth) were never added.
    #[test]
    fn narrow_subgroup_sums_match_the_cpu_reference() {
        for lanes in [4, 8, 16] {
            forward_and_backward_match(devices_with(lanes).into_iter().filter(|g| g.sums() != Some(GradientSums::CompareAndSwap)).collect());
        }
    }

    fn forward_and_backward_match(devices: Vec<Gpu>) {
        for mut gpu in devices {
            eprintln!("adapter {}", gpu.adapter);
            let bg = [0.1f32, 0.2, 0.3];
            for (count, w, h, seed, filtered) in [(7, 40, 30, 3, false), (3000, 150, 90, 5, false), (7, 40, 30, 3, true), (3000, 150, 90, 5, true)] {
                let (mut g, cam) = scene(count, w, h, seed);
                if filtered {
                    // 3D filters from none to about a typical Gaussian's width.
                    let mut rng = fastrand::Rng::with_seed(seed + 7);
                    for f in &mut g.filter_3d {
                        *f = (rng.f32() * 0.05).powi(2);
                    }
                }
                gpu.upload(&g);
                let total = gpu.step(&cam, bg, Target::None, None).expect("step");
                let img = gpu.read_image().expect("image");
                let tr = gpu.read_transmittance().expect("transmittance");
                let cpu = cpu::render(&g, &cam, bg.map(f64::from), cpu::Rules::GPU);
                let n = (w * h) as usize;
                let mut worst = [0f64; 3];
                for k in 0..n {
                    for (ch, v) in img[k][..3].iter().enumerate() {
                        worst[0] = worst[0].max((*v as f64 - cpu.color[k * 3 + ch]).abs());
                    }
                    worst[1] = worst[1].max((img[k][3] as f64 - cpu.depth[k]).abs() / cpu.depth[k].max(1.0));
                    worst[2] = worst[2].max((tr[k] as f64 - cpu.transmittance[k]).abs());
                }
                eprintln!("{count} Gaussians {w}×{h}{}: {total} intersections, worst colour {:.2e}, depth {:.2e}, T {:.2e}", if filtered { " filtered" } else { "" }, worst[0], worst[1], worst[2]);
                assert!(total > 0);
                assert!(worst[0] < 2e-3 && worst[1] < 2e-3 && worst[2] < 2e-3, "{worst:?}");

                let mut rng = fastrand::Rng::with_seed(seed + 100);
                let d_pixel: Vec<[f32; 4]> = (0..n).map(|_| [rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5, (rng.f32() - 0.5) * 0.2]).collect();
                gpu.backward_from(&cam, &d_pixel);
                let grads = gpu.read_grads().expect("gradients");
                let dc: Vec<f64> = d_pixel.iter().flat_map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]).collect();
                let dd: Vec<f64> = d_pixel.iter().map(|p| p[3] as f64).collect();
                let reference = cpu::backward(&g, &cam, bg.map(f64::from), cpu::Rules::GPU, &dc, &dd);
                // Compare each group against its largest magnitude (float atomics sum in any order).
                let groups: [(&str, Vec<(usize, f64)>); 5] = [
                    ("means", (0..g.len()).flat_map(|i| (0..3).map(move |k| (i, k))).map(|(i, k)| (i * PACKED + k, reference.means[i][k])).collect()),
                    ("log_scales", (0..g.len()).flat_map(|i| (0..3).map(move |k| (i, k))).map(|(i, k)| (i * PACKED + 3 + k, reference.log_scales[i][k])).collect()),
                    ("rotations", (0..g.len()).flat_map(|i| (0..4).map(move |k| (i, k))).map(|(i, k)| (i * PACKED + 6 + k, reference.rotations[i][k])).collect()),
                    ("opacity", (0..g.len()).map(|i| (i * PACKED + 10, reference.opacity_logits[i])).collect()),
                    ("colors", (0..g.len()).flat_map(|i| (0..3).map(move |k| (i, k))).map(|(i, k)| (i * PACKED + 11 + k, reference.colors[i][k])).collect()),
                ];
                for (name, values) in groups {
                    let scale = values.iter().map(|(_, r)| r.abs()).fold(0.0, f64::max).max(1e-9);
                    let worst = values.iter().map(|&(slot, r)| (grads[slot] as f64 - r).abs()).fold(0.0, f64::max) / scale;
                    eprintln!("  {name}: worst {worst:.2e} of {scale:.3e}");
                    assert!(worst < 1e-2, "{:?} {name}: {worst}", gpu.sums());
                }
            }
        }
    }

    /// The 3D filter kernel sets what cpu::filter_3d computes, keeps it through download, and clears it at scale 0.
    #[test]
    fn the_3d_filter_matches_the_cpu() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (mut g, cam) = scene(5000, 160, 90, 31);
        // Off to the side, where no camera looks.
        for k in 0..50 {
            g.push(cam.unproject(800.0 + k as f32, 45.0, 3.0), [-3.0; 3], [1.0, 0.0, 0.0, 0.0], 0.0, [0.5; 3]);
        }
        // Three more cameras: one nearer, one beside, one turned away.
        let near = Camera { t: [cam.t[0], cam.t[1], cam.t[2] - 1.5], ..cam };
        let beside = Camera { t: [cam.t[0] + 2.0, cam.t[1], cam.t[2]], ..cam };
        let away = Camera { r: [[-cam.r[0][0], -cam.r[0][1], -cam.r[0][2]], cam.r[1], [-cam.r[2][0], -cam.r[2][1], -cam.r[2][2]]], ..cam };
        let cams = [cam, near, beside, away];
        gpu.upload(&g);
        gpu.update_filter_3d(&cams, 0.2).expect("filter");
        let got = gpu.download_params().expect("download").filter_3d;
        let want = cpu::filter_3d(&g, &cams, 0.2);
        // A centre within a rounding of the 15 % margin may land on either side of it.
        let off = got.iter().zip(&want).filter(|(a, b)| (**a as f64 - **b).abs() > 1e-4 * b.abs().max(1e-12)).count();
        eprintln!("{off} of {} filters differ; {} unseen", g.len(), want.iter().filter(|f| **f == 0.0).count());
        assert!(off <= 2, "{off}");
        assert!(want.contains(&0.0) && want.iter().any(|f| *f > 0.0));
        // The nearer camera samples most finely what it sees: some filters come from it.
        let alone = cpu::filter_3d(&g, &[cam], 0.2);
        assert!(want.iter().zip(&alone).any(|(a, b)| *a > 0.0 && a < b));
        gpu.update_filter_3d(&cams, 0.0).expect("no filter");
        assert!(gpu.download_params().expect("download").filter_3d.iter().all(|f| *f == 0.0));
    }

    #[cfg(windows)]
    #[test]
    fn dx12_compiles_the_trainer_moment_and_sort_kernels() {
        let instance = open_instance(wgpu::InstanceDescriptor { backends: wgpu::Backends::DX12, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let Ok(adapter) = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })) else { return };
        eprintln!("shader adapter: {:?} {}", adapter.get_info().backend, adapter.get_info().name);
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Dx12);
        let (device, _queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features: adapter.features() & wgpu::Features::SUBGROUP, required_limits: adapter.limits(), ..Default::default() })).unwrap();
        for k in kernel_sources(Some(GradientSums::CompareAndSwap), 0) {
            if !matches!(k.name, "project_backward adam" | "relocate" | "sort viewer" | "project cull 8" | "project split 8" | "big tiles 8" | "duplicate split 8" | "raster forward 8" | "scan" | "ssim" | "robust" | "sky gradient" | "sky adam") {
                continue;
            }
            let desc = wgpu::ShaderModuleDescriptor { label: Some(k.name), source: wgpu::ShaderSource::Wgsl(k.code.into()) };
            // SAFETY: identical source and checks to Gpu::build. This test never dispatches.
            let module = unsafe { device.create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked()) };
            for &entry in k.entries {
                let _pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry), layout: None, module: &module, entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions { zero_initialize_workgroup_memory: false, ..Default::default() }, cache: None,
                });
                eprintln!("DX12 compiled {} {}", k.name, entry);
            }
        }
    }

    /// The graphics systems the app opens ([`Gpu::build`]), or the one `WGPU_BACKEND` names. Not wgpu's own choice, which opens OpenGL too:
    /// the driver's OpenGL part ends its helper threads while it holds the lock Windows needs to end any thread, and now and then stood
    /// still there when a test's thread ended, with the whole program (batch 1242: the stacks of every thread of such a run).
    fn as_the_app() -> wgpu::InstanceDescriptor {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle().with_env();
        if wgpu::Backends::from_env().is_none() {
            desc.backends = wgpu::Backends::PRIMARY;
        }
        desc
    }

    /// Every kernel a viewer draws with (the lens blur's shaped splats are in project, raster and the big splats' lists)
    /// compiles on the backend WGPU_BACKEND names: run in release with WGPU_DEBUG=0, on dx12 and on vulkan, the window's
    /// optimized compiles.
    #[test]
    fn every_viewer_kernel_compiles_on_the_windows_backend() {
        let instance = open_instance(as_the_app());
        let Ok(adapter) = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })) else { return };
        eprintln!("shader adapter: {:?} {}", adapter.get_info().backend, adapter.get_info().name);
        let (device, _queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })).unwrap();
        for k in kernel_sources(None, 0) {
            let desc = wgpu::ShaderModuleDescriptor { label: Some(k.name), source: wgpu::ShaderSource::Wgsl(k.code.into()) };
            // SAFETY: identical source and checks to Gpu::build. This test never dispatches.
            let module = unsafe { device.create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked()) };
            for &entry in k.entries {
                let _pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry), layout: None, module: &module, entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions { zero_initialize_workgroup_memory: false, ..Default::default() }, cache: None,
                });
                eprintln!("{:?} compiled {} {}", adapter.get_info().backend, k.name, entry);
            }
        }
    }

    /// A viewer on a device of its own draws the splats, and a sky map behind them, as training does, and keeps nothing that trains it.
    #[test]
    fn a_renderer_on_a_plain_device_draws_what_training_renders() {
        let Ok(mut trainer) = Gpu::new() else { return };
        // WGPU_BACKEND picks the viewer's backend (dx12 like the window on Windows).
        let instance = open_instance(as_the_app());
        let Ok(adapter) = block_on(instance.request_adapter(&Default::default())) else { return };
        eprintln!("viewer adapter: {:?}", adapter.get_info().backend);
        let (device, queue) = block_on(adapter.request_device(&Default::default())).expect("device");
        let mut viewer = Gpu::renderer(device.clone(), queue);
        // The guards change what a viewer shows near the eye and the order of overlaps (a_viewers_guards).
        viewer.guards = false;
        let (g, cam) = scene(3000, 150, 90, 5);
        let bg = [0.1, 0.2, 0.3];
        trainer.upload(&g);
        viewer.upload(&g);
        trainer.step(&cam, bg, Target::None, None).expect("trainer");
        viewer.step(&cam, bg, Target::None, None).expect("viewer");
        assert!(viewer.step(&cam, bg, Target::Depth { samples: &[], weight: 1.0 }, None).is_err());
        let worst = |a: &[[f32; 4]], b: &[[f32; 4]]| a.iter().zip(b).map(|(p, q)| (0..3).map(|c| (p[c] - q[c]).abs()).fold(0f32, f32::max)).fold(0f32, f32::max);
        let (a, b) = (trainer.read_image().expect("image"), viewer.read_image().expect("image"));
        assert!(worst(&a, &b) < 1e-4, "{}", worst(&a, &b));
        // Presented into an RGBA8 storage texture.
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: cam.width, height: cam.height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        viewer.present(&texture.create_view(&Default::default()));
        let row = (cam.width * 4).next_multiple_of(256);
        let staging = storage(&device, "present readback", (row * cam.height) as u64);
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: cam.width, height: cam.height, depth_or_array_layers: 1 },
        );
        viewer.queue.submit([enc.finish()]);
        let bytes: Vec<u8> = viewer.read(&staging, (row * cam.height) as usize).expect("present readback");
        let (x, y) = (70usize, 40usize);
        let px = &bytes[y * row as usize + x * 4..][..4];
        let want = b[y * cam.width as usize + x];
        for c in 0..3 {
            assert!((px[c] as f32 / 255.0 - want[c].clamp(0.0, 1.0)).abs() < 1.5 / 255.0, "{px:?} vs {want:?}");
        }
        // Few splats, and the sky map in the gaps between them.
        let (g, cam) = scene(200, 150, 90, 5);
        let width = 64u32;
        let sky: Vec<[f32; 3]> = (0..width * width / 2).map(|t| [(t % width) as f32 / width as f32, (t / width) as f32 / (width / 2) as f32, 0.6]).collect();
        viewer.upload(&g);
        viewer.step(&cam, [0.0; 3], Target::None, None).expect("viewer");
        let plain = viewer.read_image().expect("image");
        trainer.upload(&g);
        for gpu in [&mut trainer, &mut viewer] {
            gpu.set_sky(Some((width, &sky))).expect("sky");
            gpu.step(&cam, [0.0; 3], Target::None, None).expect("step");
        }
        assert!(viewer.sky.as_ref().is_some_and(|s| s.learning.is_none()), "a viewer keeps no gradients or moments");
        let (a, b) = (trainer.read_image().expect("image"), viewer.read_image().expect("image"));
        assert!(worst(&a, &b) < 1e-4, "with a sky map: {}", worst(&a, &b));
        assert!(plain.iter().zip(&b).any(|(p, q)| (q[2] - p[2]) > 0.3), "the sky shows through the gaps");
    }

    /// What keyframes see of each Gaussian: the largest weight, the keyframes where it shows, the sectors they looked from
    /// and their finest sampling rate; nothing of one no keyframe shows.
    #[test]
    fn seen_counts_keyframes_sectors_and_the_finest_rate() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (w, h) = (64u32, 48u32);
        // Two splats at the origin's side of +Z: one in the open, one far off to the side.
        let mut g = Gaussians::default();
        let opaque = crate::gaussians::logit(0.8);
        g.push([0.0, 0.0, 0.0], [(0.05f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.5; 3]);
        g.push([50.0, 0.0, 0.0], [(0.05f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.5; 3]);
        // Looking at the origin from 2 m towards -Z (sector 8), from 3 m towards +X (sector 4), and again from -Z at 4 m.
        let look = |eye: [f32; 3]| Camera::look(eye, [-eye[0], -eye[1], -eye[2]], [0.0, 1.0, 0.0], 1.0, w, h);
        let cams = [look([0.0, 0.0, -2.0]), look([3.0, 0.0, 0.0]), look([0.0, 0.0, -4.0])];
        gpu.upload(&g);
        gpu.set_mask(w, h, &vec![1.0; (w * h) as usize]).expect("mask");
        let seen = gpu.seen(&cams, [0.0; 3]).expect("seen");
        let focal = cams[0].fx.max(cams[0].fy);
        assert!(seen[0].weight > 0.5 && seen[0].weight <= 0.8, "{:?}", seen[0]);
        assert_eq!((seen[0].views, seen[0].sectors), (3, 1 << 8 | 1 << 4), "{:?}", seen[0]);
        assert!((seen[0].rate - focal / 2.0).abs() < 1e-3 * focal, "{:?}", seen[0]);
        assert_eq!(seen[1], Seen { weight: 0.0, views: 0, sectors: 0, rate: 0.0, beyond: 0.0 });
    }

    /// A viewer's confidence control fades, blurs or hazes a splat by how little the keyframes saw it, never one they saw
    /// well, one of the sky shell or one whose record is unknown.
    #[test]
    fn a_viewer_shows_poorly_seen_splats_as_asked() {
        let Ok(mut gpu) = Gpu::new() else { return };
        gpu.guards = true;
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 64, 48);
        let focal = cam.fx.max(cam.fy);
        // Seen well, from where the eye looks now (sector 8: from the splat towards -Z) among others.
        let well = Seen { weight: 0.9, views: 12, sectors: 0b1_1111_0000, rate: focal / 3.0, beyond: 0.0 };
        let poorly = Seen { weight: 0.0005, views: 1, sectors: 1, rate: focal / 3.0, beyond: 0.0 };
        let mut draw = |seen: Seen, sky: bool, confidence: Confidence| {
            let mut g = Gaussians::default();
            g.push([0.0, 0.0, 3.0], [(0.1f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.7), [1.0, 0.2, 0.2]);
            g.seen[0] = seen;
            g.sky[0] = sky;
            gpu.confidence = confidence;
            gpu.far.horizon = [0.0, 0.0, 1.0];
            gpu.upload(&g);
            crate::train::render(&mut gpu, &cam, [0.0, 0.0, 1.0]).expect("render")
        };
        let off = Confidence::default();
        let fade = Confidence { amount: 1.0, mode: ConfidenceMode::Fade };
        let centre = |img: &[[f32; 4]]| img[24 * 64 + 32];
        let plain = centre(&draw(poorly, false, off));
        // Seen poorly: faded out (only the background left), turned to the horizon's colour, blurred (fainter at the
        // centre, wider: brighter at the edge).
        assert!(centre(&draw(poorly, false, fade))[0] < 0.05 * plain[0], "{plain:?}");
        let hazed = centre(&draw(poorly, false, Confidence { amount: 1.0, mode: ConfidenceMode::Haze }));
        assert!(hazed[0] < 0.1 && hazed[2] > 0.9, "{hazed:?}");
        let blurred = draw(poorly, false, Confidence { amount: 1.0, mode: ConfidenceMode::Blur });
        let sharp = draw(poorly, false, off);
        assert!(centre(&blurred)[0] < centre(&sharp)[0] && blurred[24 * 64 + 26][0] > sharp[24 * 64 + 26][0] + 0.01);
        // Half the amount, about half the fade (the poorly seen splat's trust is about 0).
        let half = centre(&draw(poorly, false, Confidence { amount: 0.5, mode: ConfidenceMode::Fade }))[0];
        assert!(half > 0.4 * plain[0] && half < 0.8 * plain[0], "{half} of {}", plain[0]);
        // Seen well, on the sky shell, or unknown: as trained.
        for (seen, sky) in [(well, false), (poorly, true), (Seen::UNKNOWN, false)] {
            let shown = centre(&draw(seen, sky, fade));
            assert!((shown[0] - plain[0]).abs() < 1e-4, "{seen:?} {sky}: {shown:?} {plain:?}");
        }
        // Up close (ten times finer than the nearest keyframe saw it): even a well seen splat fades.
        let close = Seen { rate: focal / 30.0, ..well };
        assert!(centre(&draw(close, false, fade))[0] < 0.05 * plain[0]);
        // Seen well, but only from the other side (sectors 0 and 1): fades by the three sectors and more between.
        let behind = centre(&draw(Seen { sectors: 0b11, ..well }, false, fade))[0];
        assert!(behind > 0.25 * plain[0] && behind < 0.6 * plain[0], "{behind} of {}", plain[0]);
    }

    /// Box culling (crate::cull, batch 1229 stereo + cull): views that skip the cells they cannot show draw what views
    /// without draw, within 1/1024 a channel, from the cube's faces to a wide off-centre view, near and large splats,
    /// the confidence control's blur and a moving eye, while a 90° face skips most of a capture all around.
    #[test]
    fn culled_views_draw_what_whole_ones_do() {
        let Ok(gpu) = Gpu::new() else { return };
        let mut viewer = Gpu::renderer(gpu.device.clone(), gpu.queue.clone());
        let mut rng = fastrand::Rng::with_seed(1229);
        let mut g = Gaussians::default();
        for k in 0..40_000 {
            // All around the eye, 0.3 to 20 m away; one in fifty large, one in a hundred stretched.
            let d = [rng.f32() * 2.0 - 1.0, rng.f32() * 2.0 - 1.0, rng.f32() * 2.0 - 1.0];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-3);
            let r = 0.3 + 19.7 * rng.f32() * rng.f32();
            let at = d.map(|x| x / len * r);
            let base = if k % 50 == 0 { -0.5 } else { -3.5 };
            let mut ls = [base + rng.f32(), base + rng.f32(), base + rng.f32()];
            if k % 100 == 1 {
                ls[0] += 2.5;
            }
            let q = [0.5 + rng.f32(), rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5];
            g.push(at, ls, q, rng.f32() * 6.0 - 2.0, [rng.f32(), rng.f32(), rng.f32()]);
        }
        viewer.upload(&g);
        let cells = viewer.cells.as_ref().expect("a viewer cuts its set into cells");
        eprintln!("{} cells, {} always drawn", cells.len(), cells.always);
        let faces = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
        let mut views: Vec<Camera> = faces.iter().map(|&f| Camera::look([0.0; 3], f, if f[1] != 0.0 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] }, std::f32::consts::FRAC_PI_2, 96, 96)).collect();
        let mut wide = Camera::look([0.3, -0.2, 0.5], [0.4, 0.1, 1.0], [0.0, 1.0, 0.0], 1.6, 160, 90);
        wide.cx += 23.0;
        wide.cy -= 11.0;
        views.push(wide);
        for k in 0..6 {
            let t = k as f32 * 0.4;
            views.push(Camera::look([0.2 * t, 0.05 * t, -0.3 * t], [t.sin(), 0.2, t.cos()], [0.0, 1.0, 0.0], 1.4, 120, 80));
        }
        for blur in [false, true] {
            viewer.confidence = Confidence { amount: if blur { 0.8 } else { 0.0 }, mode: ConfidenceMode::Blur };
            for (v, cam) in views.iter().enumerate() {
                viewer.cull = false;
                let whole = crate::train::render(&mut viewer, cam, [0.1, 0.2, 0.3]).expect("render");
                viewer.cull = true;
                let culled = crate::train::render(&mut viewer, cam, [0.1, 0.2, 0.3]).expect("render");
                let (shown, all) = viewer.culled.get();
                let largest = whole.iter().zip(&culled).flat_map(|(a, b)| (0..4).map(move |c| (a[c] - b[c]).abs())).fold(0.0f32, f32::max);
                eprintln!("blur {blur}, view {v}: {shown} of {all} in the cells shown, largest difference {largest}");
                assert!(largest <= 1.0 / 1024.0, "blur {blur}, view {v}: {largest}");
                assert!(whole.iter().filter(|p| p[0] != 0.1).count() > 100, "it shows something");
                if v < 6 {
                    assert!(shown * 10 < all * 6, "a 90° face shows {shown} of {all}");
                }
            }
        }
    }

    /// A viewer's marks (crate::edit): a selected splat is tinted towards the selection's yellow, a hidden or deleted one
    /// is not drawn (the one behind shows through it), and a new upload starts with nothing marked. On the window's own
    /// renderer too ([`Gpu::renderer`]), which binds the marks as the training device's viewer does.
    #[test]
    fn a_viewer_tints_what_is_selected_and_leaves_out_what_is_hidden() {
        let Ok(gpu) = Gpu::new() else { return };
        let mut viewer = Gpu::renderer(gpu.device.clone(), gpu.queue.clone());
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 64, 48);
        let mut g = Gaussians::default();
        // Red in front, blue behind it.
        g.push([0.0, 0.0, 2.0], [(0.2f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.95), [1.0, 0.0, 0.0]);
        g.push([0.0, 0.0, 4.0], [(0.5f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.95), [0.0, 0.0, 1.0]);
        viewer.upload(&g);
        let centre = |gpu: &mut Gpu| crate::train::render(gpu, &cam, [0.0; 3]).expect("render")[24 * 64 + 32];
        let plain = centre(&mut viewer);
        assert!(plain[0] > 0.8 && plain[2] < 0.1, "red in front: {plain:?}");
        viewer.set_marks(&[1, 0]);
        let selected = centre(&mut viewer);
        assert!(selected[1] > 0.3 && selected[0] > 0.8 && selected[2] < 0.2, "tinted yellow: {selected:?}");
        for left_out in [2u8, 3] {
            viewer.set_marks(&[left_out, 0]);
            let through = centre(&mut viewer);
            assert!(through[0] < 0.05 && through[2] > 0.8, "the blue one through the {left_out}: {through:?}");
        }
        viewer.set_marks(&[2, 2]);
        assert!(centre(&mut viewer).iter().take(3).all(|c| *c < 0.01), "everything left out: the background");
        // Marks for fewer splats than uploaded mark only those; a new upload clears them.
        viewer.set_marks(&[2]);
        assert!(centre(&mut viewer)[2] > 0.8);
        viewer.upload(&g);
        assert!((centre(&mut viewer)[0] - plain[0]).abs() < 1e-4);
    }

    /// Request 18: a viewer that shows one set after another (the overlay's 3D view keeps one device for every capture) sorts a
    /// set's views in that set's room and holds that set's buffers, not the largest set's it ever showed; what it draws is the same.
    #[test]
    fn a_viewer_sizes_its_sort_and_buffers_by_the_set_it_shows() {
        let Ok(gpu) = Gpu::new() else { return };
        let mut viewer = Gpu::renderer(gpu.device.clone(), gpu.queue.clone());
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 128, 96);
        let set = |n: usize, size: f32| {
            let mut g = Gaussians::default();
            for i in 0..n {
                let a = i as f32 * 0.618;
                g.push([a.sin() * 1.5, (a * 1.7).cos(), 3.0 + (i % 7) as f32 * 0.1], [size.ln(); 3], [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.6), [0.5, 0.3, 0.2]);
            }
            g
        };
        let (small, large) = (set(2_000, 0.05), set(200_000, 0.2));
        let frames = |viewer: &mut Gpu| {
            // The first frame of a set waits for its count and sizes the sort; the next ones go without waiting.
            (0..3).map(|_| crate::train::render(viewer, &cam, [0.0; 3]).expect("render")).last().expect("drawn")
        };
        viewer.upload(&small);
        let first = frames(&mut viewer);
        let (sort_small, _) = viewer.capacities();
        viewer.upload(&large);
        frames(&mut viewer);
        let (sort_large, splats_large) = viewer.capacities();
        assert!(sort_large > 4 * sort_small && splats_large >= large.len(), "the large set's room: {sort_large} against {sort_small}");
        viewer.upload(&small);
        let again = frames(&mut viewer);
        let (sort_again, splats_again) = viewer.capacities();
        assert!(sort_again <= sort_small, "the small set sorted in the large one's room: {sort_again} against {sort_small}");
        assert!(splats_again <= viewer_room(small.len()), "the large set's buffers stayed: {splats_again}");
        let worst = first.iter().zip(&again).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max);
        assert!(worst < 1e-4, "the small set drew {worst} apart from its first showing");
    }

    /// A viewer's far field fogs a splat beyond the depth frames' reach towards the horizon's colour, or crops it,
    /// by how far beyond it lies; one within the reach, or on the sky shell, stays as trained.
    #[test]
    fn a_viewer_fogs_or_crops_the_far_field() {
        let Ok(mut gpu) = Gpu::new() else { return };
        gpu.guards = true;
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 64, 48);
        let mut draw = |beyond: f32, sky: bool, far: FarField| {
            let mut g = Gaussians::default();
            g.push([0.0, 0.0, 3.0], [(0.1f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.9), [1.0, 0.0, 0.0]);
            g.seen[0] = Seen { weight: 0.9, views: 12, sectors: 0b1111, rate: cam.fx / 3.0, beyond };
            g.sky[0] = sky;
            gpu.far = far;
            gpu.upload(&g);
            crate::train::render(&mut gpu, &cam, [0.0; 3]).expect("render")[24 * 64 + 32]
        };
        let horizon = [0.2, 0.4, 0.8];
        let fog = FarField { mode: FarMode::Fog, distance: 10.0, horizon };
        let crop = FarField { mode: FarMode::Crop, distance: 10.0, horizon };
        let plain = draw(20.0, false, FarField::default());
        // 20 m beyond at 10 m: 1 − e^−2 of the way to the horizon's colour.
        let fogged = draw(20.0, false, fog);
        let t = 1.0 - (-2.0f32).exp();
        assert!((fogged[2] / plain[0] - t * 0.8).abs() < 0.03 && (fogged[0] / plain[0] - (1.0 - t + t * 0.2)).abs() < 0.03, "{fogged:?} {plain:?}");
        // Cropped past the distance; half way, partly.
        assert!(draw(20.0, false, crop)[0] < 1e-3);
        let half = draw(5.0, false, crop)[0];
        assert!(half > 0.2 * plain[0] && half < 0.8 * plain[0], "{half}");
        // Within the reach, or the sky: as trained.
        for (beyond, sky) in [(0.0, false), (20.0, true)] {
            assert!((draw(beyond, sky, fog)[0] - plain[0]).abs() < 1e-4);
        }
    }

    /// A viewer's guards: a splat near the eye fades, one holding the eye is left out, one longer than the view is
    /// shrunk to it, and overlaps follow the distance from the eye rather than the depth along the view.
    #[test]
    fn a_viewers_guards() {
        let Ok(mut gpu) = Gpu::new() else { return };
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 64, 48);
        let splat = |g: &mut Gaussians, at: [f32; 3], scale: [f32; 3], opacity: f32, color: [f32; 3]| g.push(at, scale.map(f32::ln), [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(opacity), color);
        let mut draw = |g: &Gaussians, guards: bool| {
            gpu.guards = guards;
            gpu.upload(g);
            crate::train::render(&mut gpu, &cam, [0.0; 3]).expect("render")
        };
        let red = |img: &[[f32; 4]]| img.iter().map(|p| p[0] as f64).sum::<f64>();
        // 10 cm from the eye: smoothstep(5 cm, 20 cm) leaves about a quarter of its weight.
        let mut near = Gaussians::default();
        splat(&mut near, [0.0, 0.0, 0.1], [0.01; 3], 0.5, [1.0, 0.0, 0.0]);
        let ratio = red(&draw(&near, true)) / red(&draw(&near, false));
        assert!(ratio > 0.2 && ratio < 0.3, "{ratio}");
        // Half a metre wide around a point 30 cm ahead: the eye is inside.
        let mut around = Gaussians::default();
        splat(&mut around, [0.0, 0.0, 0.3], [0.5; 3], 0.5, [1.0, 0.0, 0.0]);
        assert!(red(&draw(&around, false)) > 100.0);
        assert_eq!(red(&draw(&around, true)), 0.0);
        // 5 m long, 4 m ahead: σ 55 px across a 48-px view, shrunk to reach no further than 48 px.
        let mut long = Gaussians::default();
        splat(&mut long, [0.0, 0.0, 4.0], [5.0, 0.05, 0.05], 0.5, [1.0, 0.0, 0.0]);
        let edge = |img: &[[f32; 4]]| img[24 * 64][0];
        let (open, guarded) = (edge(&draw(&long, false)), edge(&draw(&long, true)));
        assert!(open > 0.15 && guarded < 0.3 * open, "{open} {guarded}");
        // Red straight ahead 2 m away, green off to the side nearer along the view (1.9 m) but farther from the eye
        // (2.25 m): where they overlap, depth order puts green in front, distance order red.
        let mut pair = Gaussians::default();
        splat(&mut pair, [0.0, 0.0, 2.0], [0.5; 3], 0.9, [1.0, 0.0, 0.0]);
        splat(&mut pair, [1.2, 0.0, 1.9], [0.5; 3], 0.9, [0.0, 1.0, 0.0]);
        let at = |img: &[[f32; 4]]| img[24 * 64 + 46];
        let (by_depth, by_distance) = (at(&draw(&pair, false)), at(&draw(&pair, true)));
        assert!(by_depth[1] > by_depth[0] && by_distance[0] > by_distance[1], "{by_depth:?} {by_distance:?}");
    }

    /// A viewer's depth of field: the splat at the focus as it was, one away from it wider and fainter with its light
    /// kept, nothing changed without an aperture; the focus plane tinted while asked.
    #[test]
    fn a_viewer_blurs_splats_by_their_depth() {
        let Ok(mut gpu) = Gpu::new() else { return };
        gpu.guards = true;
        let (w, h) = (160u32, 120u32);
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.9, w, h);
        let mut g = Gaussians::default();
        let opaque = crate::gaussians::logit(0.95);
        // Red 2 m ahead on the left, green 12 m ahead on the right: about the same size on screen.
        g.push([-0.35, 0.0, 2.0], [(0.03f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], opaque, [1.0, 0.0, 0.0]);
        g.push([2.1, 0.0, 12.0], [(0.18f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.0, 1.0, 0.0]);
        gpu.upload(&g);
        let px = |p: [f32; 3]| cam.project(p).map(|(x, y, _)| (y.round() as u32 * w + x.round() as u32) as usize).expect("ahead");
        let (red_at, green_at) = (px([-0.35, 0.0, 2.0]), px([2.1, 0.0, 12.0]));
        let mut draw = |dof: DepthOfField| {
            gpu.dof = dof;
            crate::train::render(&mut gpu, &cam, [0.0; 3]).expect("render")
        };
        let sum = |img: &[[f32; 4]], c: usize| img.iter().map(|p| p[c] as f64).sum::<f64>();
        let sharp = draw(DepthOfField::default());
        let lens = |focus: f32| DepthOfField { aperture: crate::dof::APERTURE_MAX, focus, near: 1.0, far: 1.0, show_plane: false, lens: crate::dof::Lens::Gaussian };
        // No aperture: the same picture.
        assert_eq!(draw(DepthOfField { aperture: 0.0, ..lens(2.0) }), sharp);
        // Focused on red: red as it was, green spread out (its peak lower, its light about the same).
        let near = draw(lens(2.0));
        assert!((near[red_at][0] - sharp[red_at][0]).abs() < 1e-3, "{:?} {:?}", near[red_at], sharp[red_at]);
        assert!(near[green_at][1] < 0.6 * sharp[green_at][1], "{:?} {:?}", near[green_at], sharp[green_at]);
        let (lit_sharp, lit_near) = (sharp.iter().filter(|p| p[1] > 0.02).count(), near.iter().filter(|p| p[1] > 0.02).count());
        assert!(2 * lit_near > 3 * lit_sharp, "{lit_near} {lit_sharp}");
        let kept = sum(&near, 1) / sum(&sharp, 1);
        assert!(kept > 0.8 && kept < 1.2, "{kept}");
        // Focused on green: the other way round.
        let far = draw(lens(12.0));
        assert!((far[green_at][1] - sharp[green_at][1]).abs() < 1e-3);
        assert!(far[red_at][0] < 0.6 * sharp[red_at][0]);
        // Only the background blurred: red in front of a far focus stays sharp.
        let only_far = draw(DepthOfField { near: 0.0, ..lens(12.0) });
        assert!((only_far[red_at][0] - sharp[red_at][0]).abs() < 1e-3);
        // The focus plane, tinted while it is set.
        let plane = draw(DepthOfField { show_plane: true, ..lens(2.0) });
        assert!(plane[red_at][1] > 0.3 && plane[red_at][0] < near[red_at][0], "{:?}", plane[red_at]);
        // A frame without the depth of field after one with it: as before.
        assert_eq!(draw(DepthOfField::default()), sharp);
    }

    /// A lens of a shape (batch 1232): a small light far behind the focus drawn as the lens's opening, a flat-sided
    /// hexagon wider than tall, a round as wide as tall, its light kept; a gaussian lens as before, and what is at the focus
    /// as it was.
    #[test]
    fn a_shaped_lens_draws_far_lights_as_its_shape() {
        use crate::dof::Lens;
        let Ok(mut gpu) = Gpu::new() else { return };
        gpu.guards = true;
        let (w, h) = (320u32, 240u32);
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.9, w, h);
        let mut g = Gaussians::default();
        let opaque = crate::gaussians::logit(0.95);
        // A red splat at the focus (2 m) on the left, a green light 30 m behind on the right, a few pixels across there.
        g.push([-0.35, 0.0, 2.0], [(0.03f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], opaque, [1.0, 0.0, 0.0]);
        g.push([6.0, 0.0, 30.0], [(0.25f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.0, 1.0, 0.0]);
        gpu.upload(&g);
        let red_at = cam.project([-0.35, 0.0, 2.0]).map(|(x, y, _)| (y.round() as u32 * w + x.round() as u32) as usize).expect("ahead");
        let mut draw = |lens: Lens| {
            gpu.dof = DepthOfField { aperture: crate::dof::APERTURE_MAX, focus: 2.0, near: 1.0, far: 1.0, show_plane: false, lens };
            crate::train::render(&mut gpu, &cam, [0.0; 3]).expect("render")
        };
        // The lit pixels' extent across and down (green over a faint share of its flat level).
        let extent = |img: &[[f32; 4]]| {
            let peak = img.iter().map(|p| p[1]).fold(0.0f32, f32::max);
            let lit: Vec<(u32, u32)> = (0..w * h).filter(|i| img[*i as usize][1] > 0.3 * peak).map(|i| (i % w, i / w)).collect();
            let across = lit.iter().map(|p| p.0).max().unwrap() - lit.iter().map(|p| p.0).min().unwrap() + 1;
            let down = lit.iter().map(|p| p.1).max().unwrap() - lit.iter().map(|p| p.1).min().unwrap() + 1;
            (across as f32, down as f32, img.iter().map(|p| p[1] as f64).sum::<f64>())
        };
        let gaussian = draw(Lens::Gaussian);
        let round = draw(Lens::Round);
        let hexagon = draw(Lens::Hexagon);
        if let Some(dir) = std::env::var_os("ORBITERS_DUMP_LENS") {
            for (name, img) in [("gaussian", &gaussian), ("round", &round), ("hexagon", &hexagon)] {
                let mut bytes = format!("P6 {w} {h} 255\n").into_bytes();
                bytes.extend(img.iter().flat_map(|p| p.iter().take(3).map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)));
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), bytes).unwrap();
            }
            for (name, img) in [("gaussian", &gaussian), ("round", &round), ("hexagon", &hexagon)] {
                eprintln!("{name}: {:?}", extent(img));
            }
        }
        let (ra, rd, rl) = extent(&round);
        let (ha, hd, hl) = extent(&hexagon);
        let (_, _, gl) = extent(&gaussian);
        assert!(ra > 10.0 && (ra / rd - 1.0).abs() < 0.12, "round {ra}x{rd}");
        assert!(ha / hd > 1.08, "a hexagon with flat sides up and down is wider than tall: {ha}x{hd}");
        // Flat: most of the shape at its full level, where the Gaussian's light falls off from its middle.
        let level = |img: &[[f32; 4]]| {
            let peak = img.iter().map(|p| p[1]).fold(0.0f32, f32::max);
            img.iter().filter(|p| p[1] > 0.7 * peak).count() as f32 / img.iter().filter(|p| p[1] > 0.1 * peak).count().max(1) as f32
        };
        assert!(level(&round) > 0.6 && level(&gaussian) < 0.45, "{} {}", level(&round), level(&gaussian));
        // The light kept, the focus as it was.
        assert!((rl / gl - 1.0).abs() < 0.2 && (hl / gl - 1.0).abs() < 0.2, "{rl} {hl} {gl}");
        assert!((hexagon[red_at][0] - gaussian[red_at][0]).abs() < 1e-3);
        // The gaussian lens is the depth blur of before.
        gpu.dof = DepthOfField::default();
        let sharp = crate::train::render(&mut gpu, &cam, [0.0; 3]).expect("render");
        assert!(gaussian[red_at][0] > 0.5 * sharp[red_at][0]);
    }

    /// The auto focus's probe: the depth where what is under the pixel hides half of what is behind it, the faint veil
    /// in front of it passed, far away where nothing hides half; not changed by the blur it sets.
    #[test]
    fn the_focus_probe_finds_the_dominant_surface_under_a_pixel() {
        let Ok(mut gpu) = Gpu::new() else { return };
        gpu.guards = true;
        let (w, h) = (96u32, 72u32);
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.9, w, h);
        let mut g = Gaussians::default();
        // A wall of opaque splats 6 m ahead over the left half, a faint veil 1.5 m ahead over the middle, a small far
        // splat at 40 m on the right.
        for y in -12..=12 {
            for x in -24..=0 {
                g.push([x as f32 * 0.2, y as f32 * 0.2, 6.0], [(0.12f32).ln(), (0.12f32).ln(), (0.02f32).ln()], [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.9), [0.6; 3]);
            }
        }
        g.push([0.0, 0.0, 1.5], [0.3, 0.3, 0.01].map(f32::ln), [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.15), [0.9; 3]);
        g.push([8.0, 0.0, 40.0], [1.0, 1.0, 0.1].map(f32::ln), [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.95), [0.2, 0.3, 0.9]);
        gpu.upload(&g);
        let probe = |gpu: &mut Gpu, at: [f32; 3], dof: DepthOfField| {
            let (x, y, _) = cam.project(at).expect("ahead");
            gpu.probe = Some([x, y]);
            gpu.dof = dof;
            gpu.step(&cam, [0.0; 3], Target::None, None).expect("render");
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let f = gpu.probed().expect("a probe came back");
            assert!(gpu.probed().is_none(), "each probe is taken once");
            f
        };
        let step = (crate::dof::FARTHEST.ln() - crate::dof::NEAREST.ln()) / crate::dof::BINS as f32;
        let near = |f: f32, z: f32| (f.ln() - z.ln()).abs() <= 1.5 * step;
        // Through the veil at the wall (and in front of it, where there is only the wall).
        let f = probe(&mut gpu, [-0.05, 0.0, 6.0], DepthOfField::default());
        assert!(near(f, 6.0), "{f}");
        let f = probe(&mut gpu, [-2.0, 1.0, 6.0], DepthOfField::default());
        assert!(near(f, 6.0), "{f}");
        // The far splat, and nothing (the background): far away.
        let f = probe(&mut gpu, [8.0, 0.0, 40.0], DepthOfField::default());
        assert!(near(f, 40.0), "{f}");
        assert_eq!(probe(&mut gpu, [3.0, -2.5, 10.0], DepthOfField::default()), crate::dof::FAR_FOCUS);
        // The blur does not move it: a strong depth of field focused elsewhere still finds the wall.
        let blurred = DepthOfField { aperture: crate::dof::APERTURE_MAX, focus: 40.0, near: 1.0, far: 1.0, show_plane: false, lens: crate::dof::Lens::Gaussian };
        let f = probe(&mut gpu, [-0.05, 0.0, 6.0], blurred);
        assert!(near(f, 6.0), "{f}");
        gpu.probe = None;
    }

    /// The depth of field's cost on a real capture: `ORBITERS_DOF_PLY=<splats.ply> cargo test -p orbiters-reconstruct
    /// --lib gpu::tests::depth_of_field_frame_time -- --ignored --nocapture`. Frames of 1600×900 from the splats' median
    /// looking four ways, each waited for, without and with a depth of field and with the auto focus's probe.
    #[test]
    #[ignore]
    fn depth_of_field_frame_time() {
        let Ok(path) = std::env::var("ORBITERS_DOF_PLY") else { return };
        let g = crate::ply::read(std::path::Path::new(&path)).expect("ply");
        let mut gpu = Gpu::new().expect("gpu");
        gpu.guards = true;
        gpu.upload(&g);
        let median = |k: usize| {
            let mut v: Vec<f32> = (0..g.len()).map(|i| g.means[i][k]).collect();
            v.sort_by(f32::total_cmp);
            v[v.len() / 2]
        };
        let eye = [median(0), median(1), median(2)];
        println!("{} splats, eye {eye:?}", g.len());
        let modes = [
            ("off", DepthOfField::default(), None),
            ("aperture 40 %", DepthOfField { aperture: 0.4 * crate::dof::APERTURE_MAX, focus: 3.0, near: 1.0, far: 1.0, show_plane: false, lens: crate::dof::Lens::Gaussian }, None),
            ("aperture 100 %", DepthOfField { aperture: crate::dof::APERTURE_MAX, focus: 3.0, near: 1.0, far: 1.0, show_plane: false, lens: crate::dof::Lens::Gaussian }, None),
            ("aperture 100 %, near focus 0.8 m", DepthOfField { aperture: crate::dof::APERTURE_MAX, focus: 0.8, near: 1.0, far: 1.0, show_plane: false, lens: crate::dof::Lens::Gaussian }, None),
            ("aperture 40 % + probe", DepthOfField { aperture: 0.4 * crate::dof::APERTURE_MAX, focus: 3.0, near: 1.0, far: 1.0, show_plane: false, lens: crate::dof::Lens::Gaussian }, Some([800.0, 450.0])),
            // Again, after the first round warmed the GPU up.
            ("off", DepthOfField::default(), None),
        ];
        for (name, dof, probe) in modes {
            gpu.dof = dof;
            gpu.probe = probe;
            let mut total = std::time::Duration::ZERO;
            let mut entries = 0u64;
            for k in 0..4 {
                let a = k as f32 * std::f32::consts::FRAC_PI_2;
                let cam = Camera::look(eye, [a.sin(), 0.0, a.cos()], [0.0, 1.0, 0.0], 1.0, 1600, 900);
                for i in 0..23 {
                    let start = std::time::Instant::now();
                    let n = gpu.step(&cam, [0.0; 3], Target::None, None).expect("step");
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
                    if probe.is_some() {
                        let _ = gpu.probed();
                    }
                    if i >= 3 {
                        total += start.elapsed();
                        entries += n as u64;
                    }
                }
            }
            println!("{name}: {:.2} ms a frame, {} tile entries", total.as_secs_f64() * 1000.0 / 80.0, entries / 80);
        }
    }

    #[test]
    fn pipelined_steps_render_what_waiting_steps_render_at_every_size() {
        let Ok(mut gpu) = Gpu::new() else { return };
        let (g, full) = scene(20_000, 640, 360, 21);
        let half = crate::train::scaled(&full, 2);
        gpu.upload(&g);
        let bg = [0.0; 3];
        // The first step at a size waits for its count; later ones at that size do not.
        let mut images = Vec::new();
        for cam in [&full, &half, &half, &full, &half, &full] {
            gpu.step(cam, bg, Target::None, None).expect("step");
            images.push(gpu.read_image().expect("image"));
        }
        assert_eq!(images[1], images[2], "half resolution, pipelined");
        assert_eq!(images[0], images[3], "full resolution after a size change, pipelined");
        assert_eq!(images[1], images[4]);
        assert_eq!(images[0], images[5]);
        gpu.wait_readbacks().expect("the counts");
        assert_eq!(gpu.overflows, 0);
    }

    /// f64 reference of the colour loss (1 − λ)·mean|x − y| + λ·(1 − mean SSIM) over scene pixels and channels.
    fn ssim_loss(x: &[f64], y: &[f64], mask: &[f32], w: usize, h: usize, lambda: f64) -> f64 {
        let g: Vec<f64> = (0..11).map(|i| (-(((i as f64) - 5.0).powi(2)) / 4.5).exp()).collect();
        let gs: f64 = g.iter().sum();
        let g: Vec<f64> = g.iter().map(|v| v / gs).collect();
        let n = mask.iter().filter(|m| **m > 0.5).count() as f64 * 3.0;
        let at = |img: &[f64], px: i64, py: i64, ch: usize| -> f64 {
            if px < 0 || py < 0 || px >= w as i64 || py >= h as i64 || mask[py as usize * w + px as usize] < 0.5 {
                0.0
            } else {
                img[(py as usize * w + px as usize) * 3 + ch]
            }
        };
        let (mut l1, mut s) = (0.0, 0.0);
        for py in 0..h {
            for px in 0..w {
                if mask[py * w + px] < 0.5 {
                    continue;
                }
                for ch in 0..3 {
                    l1 += (x[(py * w + px) * 3 + ch] - y[(py * w + px) * 3 + ch]).abs();
                    let (mut mx, mut my, mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0, 0.0, 0.0);
                    for dy in 0..11 {
                        for dx in 0..11 {
                            let wgt = g[dy] * g[dx];
                            let (qx, qy) = (px as i64 + dx as i64 - 5, py as i64 + dy as i64 - 5);
                            let (a, b) = (at(x, qx, qy, ch), at(y, qx, qy, ch));
                            mx += wgt * a;
                            my += wgt * b;
                            xx += wgt * a * a;
                            yy += wgt * b * b;
                            xy += wgt * a * b;
                        }
                    }
                    let (c1, c2) = (0.0001, 0.0009);
                    s += (2.0 * mx * my + c1) * (2.0 * (xy - mx * my) + c2) / ((mx * mx + my * my + c1) * ((xx - mx * mx) + (yy - my * my) + c2));
                }
            }
        }
        (1.0 - lambda) * l1 / n + lambda * (1.0 - s / n)
    }

    #[test]
    fn ssim_gradient_matches_finite_differences() {
        for mut gpu in devices() {
            let (w, h) = (40u32, 30u32);
            let (g, cam) = scene(300, w, h, 11);
            let mut rng = fastrand::Rng::with_seed(12);
            let target: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
            // A masked band like the capture strip.
            let mask: Vec<f32> = (0..w * h).map(|p| if (5..9).contains(&(p / w)) && (8..30).contains(&(p % w)) { 0.0 } else { 1.0 }).collect();
            gpu.upload(&g);
            gpu.set_mask(w, h, &mask).expect("mask");
            let scene_pixels = mask.iter().filter(|m| **m > 0.5).count() as f32;
            let y: Vec<f64> = target.iter().flat_map(|t| (0..3).map(move |c| ((t >> (8 * c)) & 255) as f64 / 255.0)).collect();
            for lambda in [1.0f32, 0.2] {
                gpu.step(&cam, [0.1, 0.2, 0.3], Target::Color { rgba: &target, scene_pixels, weight: 1.0, ssim: lambda, robust: 0.0 }, None).expect("step");
                let img = gpu.read_image().expect("image");
                let dp = gpu.read_d_pixel().expect("gradient");
                let x: Vec<f64> = img.iter().flat_map(|p| (0..3).map(move |c| p[c] as f64)).collect();
                let mut worst = 0f64;
                let mut scale = 0f64;
                for k in 0..40 {
                    let p = (k * 397 + 13) % (w * h) as usize;
                    let ch = k % 3;
                    if mask[p] < 0.5 || (x[p * 3 + ch] - y[p * 3 + ch]).abs() < 1e-3 {
                        continue;
                    }
                    let e = 1e-4;
                    let mut xp = x.clone();
                    xp[p * 3 + ch] += e;
                    let mut xm = x.clone();
                    xm[p * 3 + ch] -= e;
                    let fd = (ssim_loss(&xp, &y, &mask, w as usize, h as usize, lambda as f64) - ssim_loss(&xm, &y, &mask, w as usize, h as usize, lambda as f64)) / (2.0 * e);
                    worst = worst.max((dp[p][ch] as f64 - fd).abs());
                    scale = scale.max(fd.abs());
                }
                eprintln!("{:?} λ {lambda}: worst {worst:.3e} of {scale:.3e}", gpu.sums());
                assert!(worst < 2e-3 * scale.max(1e-6), "λ {lambda}: {worst} of {scale}");
            }
        }
    }

    #[test]
    fn one_compute_pass_per_training_stage() {
        let Ok(mut gpu) = Gpu::with_options(DeviceOptions { profile: true, ..Default::default() }) else { return };
        if gpu.profiler.is_none() {
            return;
        }
        let (g, cam) = scene(32_000, 320, 180, 9);
        gpu.upload(&g);
        gpu.step(&cam, [0.0; 3], Target::None, None).expect("step");
        let totals = gpu.profiler.as_ref().unwrap().totals.borrow();
        for stage in ["sort", "scan", "project", "duplicate"] {
            assert_eq!(totals[stage].1, 1, "{stage}");
        }
    }

    /// Nothing checks the training device's indirect dispatches, and D3D12 then reports `num_workgroups` as zero: a kernel
    /// dispatched that way which stepped by it would never end.
    #[test]
    fn no_indirect_kernel_reads_num_workgroups() {
        let entries = ["project_split", "project_split_lazy", "duplicate_visible", "main_lazy", "adam_dirty", "count_blocks8", "scatter_blocks8", "count_blocks", "scatter_blocks"];
        let sources = kernel_sources(Some(GradientSums::Float), 0);
        let signature = |k: &KernelSource, entry: &str| {
            let at = k.code.find(&format!("fn {entry}(")).unwrap_or_else(|| panic!("{}: no {entry}", k.name));
            k.code[at..].split('{').next().unwrap_or_default().to_string()
        };
        for entry in entries {
            let mut found = 0;
            for k in sources.iter().filter(|k| k.entries.contains(&entry)) {
                assert!(!signature(k, entry).contains("num_workgroups"), "{}: {entry}", k.name);
                found += 1;
            }
            assert!(found > 0, "no kernel has {entry}");
        }
        for k in sources.iter().filter(|k| k.name.starts_with("ranges")) {
            assert!(!signature(k, "main").contains("num_workgroups"), "{}", k.name);
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn apple_mask_matches_plain_colour_and_gradients() {
        let mut gpu = Gpu::new().expect("Metal");
        assert!(gpu.k.training.as_ref().unwrap().masked.is_some(), "Apple raster not selected");
        gpu.nested_forward = true;
        let (g, cam) = scene(5000, 723, 437, 57);
        gpu.upload(&g);
        let rgba = vec![0xffaabbcc; (cam.width * cam.height) as usize];
        gpu.set_mask(cam.width, cam.height, &vec![1.0; rgba.len()]).unwrap();
        let run = |gpu: &mut Gpu| {
            let target = Target::Color { rgba: &rgba, scene_pixels: rgba.len() as f32, weight: 1.0, ssim: 0.2, robust: 0.0 };
            gpu.step(&cam, [0.1; 3], target, None).unwrap();
            let state = gpu.read::<[u32; 2]>(&gpu.image.as_ref().unwrap().out_state, rgba.len()).unwrap();
            (gpu.read_image().unwrap(), state, gpu.read_grads().unwrap())
        };
        let first = run(&mut gpu);
        let fast = run(&mut gpu);
        let n = gpu.read::<u32>(&gpu.total_out, 2).unwrap()[1] as usize;
        let sort = gpu.sort.as_ref().unwrap();
        let packed = gpu.read::<u32>(&sort.values[1], n).unwrap();
        assert!(packed.iter().any(|&v| (1..15).contains(&(v >> 24))), "no partial mask");
        gpu.k.training.as_mut().unwrap().masked = None;
        let plain = run(&mut gpu);
        for (color, state, grads) in [first, fast] {
            assert!(color == plain.0 && state == plain.1, "changed image, T or last entry");
            for (i, (&a, &b)) in grads.iter().zip(&plain.2).enumerate() {
                assert!((a - b).abs() <= 1e-6 + 1e-4 * b.abs(), "gradient {i}: {a} vs {b}");
            }
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn apple_sort_matches_fallback_order_and_image() {
        let mut gpu = Gpu::new().expect("Metal");
        assert!(gpu.k.training.as_ref().unwrap().sort_train.is_some(), "Apple radix not selected");
        let (mut g, cam) = scene(18_000, 723, 437, 85);
        // Equal depths crossing block boundaries, long tile lists and incomplete tiles.
        for _ in 0..2100 {
            g.push(cam.unproject(721.5, 433.0, 3.0), [-4.5; 3], [1.0, 0.0, 0.0, 0.0], -2.0, [0.5; 3]);
        }
        gpu.nested_forward = true;
        gpu.upload(&g);
        let run = |gpu: &mut Gpu| {
            gpu.step(&cam, [0.1; 3], Target::None, None).unwrap();
            let n = gpu.read::<u32>(&gpu.total_out, 2).unwrap()[1] as usize;
            let sort = gpu.sort.as_ref().unwrap();
            assert!(n > 2048 && n <= sort.cap);
            let keys = gpu.read::<u32>(&sort.keys[0], n).unwrap();
            let ids = gpu.read::<u32>(&sort.values[0], n).unwrap();
            assert!(keys.iter().zip(&ids).is_sorted());
            (keys, ids, gpu.read_image().unwrap(), gpu.read_transmittance().unwrap())
        };
        let fast = run(&mut gpu);
        gpu.k.training.as_mut().unwrap().sort_train = None;
        gpu.sort = None;
        let generic = run(&mut gpu);
        assert!(fast == generic, "changed keys, IDs, image or transmittance");
    }

    /// Another order of the set is the same set: every array moves as one, a step's optimiser state included, and the
    /// picture stays but for the last bits (and, between two Gaussians at one depth, which is in front).
    #[test]
    fn another_order_is_the_same_set() {
        for mut gpu in devices() {
            let (w, h) = (240u32, 150u32);
            let (g, cam) = scene(3000, w, h, 71);
            gpu.upload(&g);
            let mask = vec![1.0; (w * h) as usize];
            gpu.set_mask(w, h, &mask).expect("mask");
            let mut rng = fastrand::Rng::with_seed(72);
            let rgba: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
            let lr = LearningRates { means: 1e-4, log_scales: 5e-3, rotations: 1e-3, opacity: 5e-2, colors: 2.5e-3 };
            for _ in 0..5 {
                gpu.step(&cam, [0.1; 3], Target::Color { rgba: &rgba, scene_pixels: (w * h) as f32, weight: 1.0, ssim: 0.2, robust: 0.0 }, Some(lr)).expect("step");
            }
            gpu.update_filter_3d(&[cam], 0.2).expect("filter");
            let kept = |gpu: &Gpu| (gpu.training_state().expect("state"), gpu.read::<f32>(&gpu.splats.as_ref().unwrap().filter, gpu.count).expect("filter"));
            let picture = |gpu: &mut Gpu| {
                gpu.step(&cam, [0.1; 3], Target::None, None).expect("render");
                gpu.read_image().expect("image")
            };
            let (before, shown) = (kept(&gpu), picture(&mut gpu));
            let means: Vec<[f32; 3]> = before.0.params.chunks(PACKED).map(|p| [p[0], p[1], p[2]]).collect();
            let order = order::along_curve(&means);
            assert!(order.iter().enumerate().any(|(i, o)| i != *o as usize));
            gpu.order_by_place().expect("order");
            let after = kept(&gpu);
            let moved = |name: &str, was: &[f32], now: &[f32]| {
                let words = was.len() / means.len();
                assert!(was.iter().any(|v| *v != 0.0), "{name} says nothing");
                assert_eq!(was.len(), now.len(), "{name}");
                for (i, o) in order.iter().enumerate() {
                    let (a, b) = (&was[*o as usize * words..][..words], &now[i * words..][..words]);
                    assert!(a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits()), "{name} of {i}, before {o}");
                }
            };
            moved("parameters", &before.0.params, &after.0.params);
            moved("first moments", &before.0.m1, &after.0.m1);
            moved("second moments", &before.0.m2, &after.0.m2);
            moved("statistics", &before.0.stats, &after.0.stats);
            moved("3D filter", &before.1, &after.1);
            let worst = picture(&mut gpu).iter().flatten().zip(shown.iter().flatten()).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(worst < 1e-4, "{}: another picture by {worst}", gpu.adapter);
        }
    }

    #[test]
    fn the_curve_names_every_gaussian_once_and_keeps_neighbours_together() {
        let mut rng = fastrand::Rng::with_seed(73);
        let mut means: Vec<[f32; 3]> = (0..20_000).map(|_| std::array::from_fn(|_| rng.f32() * 20.0 - 10.0)).collect();
        means[7] = [f32::NAN, 1.0, f32::INFINITY];
        means[8] = [-5e3, 5e3, 0.0];
        let order = order::along_curve(&means);
        let mut all = order.clone();
        all.sort_unstable();
        assert!(all.into_iter().eq(0..means.len() as u32), "no permutation");
        let step = |order: &mut dyn Iterator<Item = usize>| {
            let at: Vec<[f32; 3]> = order.map(|i| means[i]).filter(|m| m.iter().all(|v| v.abs() <= 10.0)).collect();
            at.windows(2).map(|w| (0..3).map(|a| (w[0][a] - w[1][a]).powi(2)).sum::<f32>().sqrt()).sum::<f32>() / at.len() as f32
        };
        let (curve, random) = (step(&mut order.iter().map(|i| *i as usize)), step(&mut (0..means.len())));
        assert!(curve < random / 8.0, "{curve} m a step along the curve, {random} m before");
        assert!(order::along_curve(&[]).is_empty() && order::along_curve(&[[f32::NAN; 3]; 2]) == [0, 1]);
    }

    /// The two projection paths must still produce identical sorted entries.
    #[test]
    fn training_and_viewers_sort_alike() {
        let Ok(mut gpu) = Gpu::new() else { return };
        let mut viewer = Gpu::renderer(gpu.device.clone(), gpu.queue.clone());
        // Without its guards (they sort by distance from the eye, not depth along the view).
        viewer.guards = false;
        // (Some fifty entries a splat.)
        let (mut g, cam) = scene(40_000, 1280, 720, 9);
        // And some that fill much of the frame (large tile boxes: the training projection's list).
        let mut rng = fastrand::Rng::with_seed(10);
        for _ in 0..50 {
            let p = cam.unproject(rng.f32() * 1280.0, rng.f32() * 720.0, 1.0 + rng.f32() * 2.0);
            g.push(p, [-0.8 + rng.f32(), -0.8 + rng.f32(), -3.0], [1.0, rng.f32() - 0.5, rng.f32() - 0.5, 0.0], 1.0, [0.5; 3]);
        }
        let mut sorted = Vec::new();
        // The viewer twice: once waiting for its count, once pipelined (its sort sized on the GPU, batch 1229 kernels, in room for half again
        // the count before).
        for (device, steps) in [(&mut gpu, 1), (&mut viewer, 2)] {
            device.upload(&g);
            for _ in 0..steps {
                device.step(&cam, [0.0; 3], Target::None, None).expect("step");
                let total = device.read::<u32>(&device.total_out, 2).expect("total")[1] as usize;
                let s = device.sort.as_ref().expect("sort");
                let keys: Vec<u32> = device.read(&s.keys[0], total).expect("keys");
                let values: Vec<u32> = device.read(&s.values[0], total).expect("values");
                assert!(keys.iter().zip(&values).is_sorted(), "equal keys must keep the original Gaussian order");
                sorted.push((keys, values));
            }
        }
        assert!(sorted[0].0.len() > 1_000_000);
        // Metal compiles each kernel's arithmetic for itself: a box that ends on a tile's very edge may round to either side of it (one entry of
        // 21 million on an M3). Every other entry is the same, in the same order.
        let apart = |a: &(Vec<u32>, Vec<u32>), b: &(Vec<u32>, Vec<u32>)| {
            let (mut i, mut j, mut apart) = (0, 0, 0);
            while i < a.0.len() && j < b.0.len() {
                let (x, y) = ((a.0[i], a.1[i]), (b.0[j], b.1[j]));
                i += usize::from(x <= y);
                j += usize::from(y <= x);
                apart += usize::from(x != y);
            }
            apart + a.0.len() - i + b.0.len() - j
        };
        let may = if cfg!(target_os = "macos") { sorted[0].0.len() / 1_000_000 } else { 0 };
        assert!(apart(&sorted[0], &sorted[1]) <= may, "training and viewers sorted differently");
        assert!(apart(&sorted[0], &sorted[2]) <= may, "a viewer's pipelined frame sorted differently");
        viewer.wait_readbacks().expect("the counts");
        assert_eq!(viewer.overflows, 0);
    }

    /// An RGBA8 storage texture of `w` × `h` and its texels read back.
    fn picture(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn texels(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<u8> {
        let (w, h) = (texture.width(), texture.height());
        let row = (w * 4).next_multiple_of(256);
        let staging = storage(&gpu.device, "picture readback", (row * h) as u64);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([enc.finish()]);
        let bytes: Vec<u8> = gpu.read(&staging, (row * h) as usize).expect("readback");
        (0..h as usize).flat_map(|y| bytes[y * row as usize..y * row as usize + w as usize * 4].to_vec()).collect()
    }

    /// Channels that differ between two pictures, and by how much at most.
    fn alike(a: &[u8], b: &[u8]) -> (usize, u8) {
        a.iter().zip(b).filter(|(x, y)| x != y).fold((0, 0), |(n, m), (x, y)| (n + 1, m.max(x.abs_diff(*y))))
    }

    /// Batch 1229, kernels: a viewer's [`Gpu::draw`] (one forward pass that lays the sky map under the splats and writes the picture) shows
    /// what its [`Gpu::step`] then [`Gpu::present`] showed: opaque over a sky map, and with transparency over nothing. Its large splats are
    /// split off (the projection's list) and its sort sized on the GPU, so the scene has both, and is drawn twice (the second frame
    /// pipelined), then along a moving head; a far dense cluster gives it tiles long enough for the long-list kernel. The tolerance (E3 of
    /// batch 1229): no channel off by more than 2 of 255 and at most 1 in 100 off at all. Measured: 1 of 255 at most, on about 0.3 % of the
    /// channels, all in the long tiles, whose four parts are laid one over the other (the same sum in another order); elsewhere one
    /// channel in 100,000 at most (D3D12's compiler fuses the four-at-a-time loop's arithmetic where it does not fuse raster_forward.wgsl's).
    #[test]
    fn a_viewers_draw_is_its_step_and_present_within_rounding() {
        // As the 3D pictures' device has it (orbiters-desktop overlay::worlds::render::picture_flags): no check of indirect dispatches.
        let mut desc = as_the_app();
        desc.flags.remove(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
        let instance = open_instance(desc);
        let Ok(adapter) = block_on(instance.request_adapter(&Default::default())) else { return };
        // And its limits (workgroups of 1024 for the long tiles' kernel).
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })).expect("device");
        let mut viewer = Gpu::renderer(device.clone(), queue);
        let (mut g, cam) = scene(12_000, 333, 217, 12);
        let mut rng = fastrand::Rng::with_seed(13);
        for _ in 0..40 {
            let p = cam.unproject(rng.f32() * 333.0, rng.f32() * 217.0, 1.0 + rng.f32() * 2.0);
            g.push(p, [-0.8 + rng.f32(), -0.8 + rng.f32(), -3.0], [1.0, rng.f32() - 0.5, rng.f32() - 0.5, 0.0], 0.0, [0.4, 0.6, 0.2]);
        }
        // Needles seen at every angle, nearly opaque (past alpha_reach's cap): the draw's bands must keep each pixel they reach.
        for _ in 0..400 {
            let p = cam.unproject(rng.f32() * 333.0, rng.f32() * 217.0, 1.0 + rng.f32() * 4.0);
            let q = [rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5];
            g.push(p, [-2.5 + rng.f32() * 2.0, -7.0, -7.0 + rng.f32() * 3.0], q, 3.0 + rng.f32() * 5.0, [0.9, 0.3, 0.7]);
        }
        // A far, dense, faint cluster: a few tiles with thousands of entries each, which the draw hands to its long-list kernel.
        for _ in 0..30_000 {
            let p = cam.unproject(150.0 + rng.f32() * 40.0, 90.0 + rng.f32() * 40.0, 5.0 + rng.f32() * 3.0);
            let q = [0.5 + rng.f32(), rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5];
            g.push(p, [-4.6 + rng.f32() * 0.8, -4.6 + rng.f32() * 0.8, -5.0], q, -3.5 + rng.f32() * 2.0, [rng.f32(), rng.f32(), rng.f32()]);
        }
        viewer.upload(&g);
        let bg = [0.1, 0.2, 0.3];
        let sky: Vec<[f32; 3]> = (0..32 * 16).map(|k| [(k % 32) as f32 / 32.0, (k / 32) as f32 / 16.0, 0.5]).collect();
        for (alpha, with_sky) in [(false, true), (false, false), (true, false)] {
            viewer.set_sky(with_sky.then_some((32, sky.as_slice()))).expect("sky");
            for frame in 0..2 {
                let (a, b) = (picture(&device, cam.width, cam.height), picture(&device, cam.width, cam.height));
                viewer.step(&cam, bg, Target::None, None).expect("step");
                if alpha {
                    viewer.present_alpha(&a.create_view(&Default::default()));
                } else {
                    viewer.present(&a.create_view(&Default::default()));
                }
                viewer.draw(&cam, bg, &b.create_view(&Default::default()), alpha).expect("draw");
                let (a, b) = (texels(&viewer, &a), texels(&viewer, &b));
                let (differ, largest) = alike(&a, &b);
                eprintln!("alpha {alpha}, sky {with_sky}, frame {frame}: {differ} channels differ, by {largest} at most");
                assert!(largest <= 2 && differ * 100 <= a.len(), "alpha {alpha}, sky {with_sky}, frame {frame}: {differ} channels differ, by {largest} at most");
                assert!(a.chunks_exact(4).filter(|p| p[3] > 0 && p[0] > 0).count() > 1000, "it shows something");
            }
        }
        // Moving (E3 of batch 1229): eight frames of a head walking forward and swaying, each sorted over the count the frame before
        // wrote, over a sky map; the draw is still the step and present's, texel for texel.
        viewer.set_sky(Some((32, sky.as_slice()))).expect("sky");
        for frame in 0..8 {
            let k = frame as f32;
            let moved = Camera { t: [cam.t[0] + 0.04 * k, cam.t[1] - 0.015 * k, cam.t[2] - 0.08 * k], ..cam };
            let (a, b) = (picture(&device, cam.width, cam.height), picture(&device, cam.width, cam.height));
            viewer.step(&moved, bg, Target::None, None).expect("step");
            viewer.present(&a.create_view(&Default::default()));
            viewer.draw(&moved, bg, &b.create_view(&Default::default()), false).expect("draw");
            let (a, b) = (texels(&viewer, &a), texels(&viewer, &b));
            let (differ, largest) = alike(&a, &b);
            eprintln!("moving, frame {frame}: {differ} channels differ, by {largest} at most");
            assert!(largest <= 2 && differ * 100 <= a.len(), "moving, frame {frame}: {differ} channels differ, by {largest} at most");
        }
        let listed = viewer.read::<u32>(viewer.big.as_ref().expect("the list"), 1).expect("listed")[0];
        assert!(listed > 0, "no splat large enough to be split off");
        let long = viewer.read::<u32>(viewer.long_tiles.as_ref().expect("the long tiles"), 1).expect("long tiles")[0];
        let tiles = cam.width.div_ceil(cpu::TILE) * cam.height.div_ceil(cpu::TILE);
        eprintln!("{long} long tiles of {tiles}");
        assert!(long > 0 && long < tiles, "both kinds of tile: {long} long of {tiles}");
        viewer.wait_readbacks().expect("the counts");
        assert_eq!(viewer.overflows, 0);
    }

    #[test]
    fn large_scenes_sort_every_tile_entry() {
        let gpu = Gpu::new();
        let Ok(mut gpu) = gpu else {
            eprintln!("skipped: {}", gpu.err().expect("error"));
            return;
        };
        let (g, cam) = scene(400_000, 1280, 720, 9);
        gpu.upload(&g);
        // Once waiting for the count, once pipelined (sorted over the count the GPU wrote).
        for pass in 0..2 {
            gpu.step(&cam, [0.0; 3], Target::None, None).expect("step");
            let total = gpu.read::<u32>(&gpu.total_out, 2).expect("total")[1] as usize;
            assert!(total > 1_000_000, "pass {pass}: {total}");
            let s = gpu.sort.as_ref().expect("sort");
            let keys: Vec<u32> = gpu.read(&s.keys[0], total).expect("keys");
            let values: Vec<u32> = gpu.read(&s.values[0], total).expect("values");
            let proj: Vec<f32> = gpu.read(&gpu.splats.as_ref().expect("splats").proj, g.len() * 16).expect("projected");
            let tiles_x = cam.width.div_ceil(cpu::TILE);
            let depth_bits = depth_bits(cam.width, cam.height);
            let counted: Vec<u32> = gpu.read(&gpu.splats.as_ref().expect("splats").counts, g.len()).expect("counts");
            let mut per_gaussian = vec![0u32; g.len()];
            for j in 0..total {
                assert!(j == 0 || keys[j - 1] <= keys[j], "unsorted at {j}");
                assert_ne!(keys[j], u32::MAX, "sentinel at {j}: counting and emitting disagree");
                let i = values[j] as usize;
                let p = &proj[i * 16..i * 16 + 16];
                let tile = keys[j] >> depth_bits;
                let (tx, ty) = (tile % tiles_x, tile / tiles_x);
                assert!(tx >= p[11].to_bits() && tx < p[13].to_bits() && ty >= p[12].to_bits() && ty < p[14].to_bits(), "entry {j} outside its Gaussian's tiles");
                per_gaussian[i] += 1;
            }
            for (i, &c) in per_gaussian.iter().enumerate() {
                let p = &proj[i * 16..i * 16 + 16];
                let area = if p[15] == 0.0 { 0 } else { (p[13].to_bits() - p[11].to_bits()) * (p[14].to_bits() - p[12].to_bits()) };
                assert_eq!(c, counted[i], "Gaussian {i}");
                assert!(c <= area, "Gaussian {i}: {c} entries in a box of {area} tiles");
            }
        }
        gpu.wait_readbacks().expect("the counts");
        assert_eq!(gpu.overflows, 0);
    }

    /// Birth statistics (shaders/common.wgsl stats_mode) ride in loss slots a step does not use: a colour step's and a
    /// depth step's gradients are those of a step without them, and what they add up to is what the render says: over
    /// every Gaussian, the colour error each blended sums to Σ error × (1 − T) over the scene pixels, and the weight at
    /// depth samples to Σ (1 − T) over the samples' pixels.
    #[test]
    fn birth_statistics_leave_every_gradient_as_it_was_and_add_up() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (mut g, cam) = scene(3000, 96, 64, 71);
        // A third of the set on one plane at depth 3, whose samples measure it.
        for i in (0..g.len()).step_by(3) {
            g.means[i] = cam.unproject((i % 96) as f32, ((i / 96) % 64) as f32, 3.0);
        }
        let mut rng = fastrand::Rng::with_seed(72);
        let target: Vec<u32> = (0..cam.width * cam.height).map(|_| rng.u32(..) | 0xff00_0000).collect();
        let mask: Vec<f32> = (0..cam.width * cam.height).map(|p| if p % 7 == 0 { 0.0 } else { 1.0 }).collect();
        gpu.set_mask(cam.width, cam.height, &mask).expect("mask");
        let px = mask.iter().sum::<f32>();
        let samples: Vec<[f32; 4]> = (0..400).map(|k| [(k % 40) as f32 * 2.0 + 5.0, (k / 40) as f32 * 5.0 + 3.0, 3.0, 1.0]).collect();
        for ssim in [0.0, 0.2] {
            for depth in [false, true] {
                let mut grads = Vec::new();
                for stats in [0, BIRTH_STATS_COLOR | BIRTH_STATS_DEPTH] {
                    gpu.birth_stats = stats;
                    gpu.upload(&g);
                    let t = if depth { Target::Depth { samples: &samples, weight: 0.3 } } else { Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim, robust: 0.0 } };
                    gpu.step(&cam, [0.0; 3], t, None).expect("step");
                    grads.push(gpu.read_grads().expect("gradients"));
                }
                let worst = grads[0].iter().zip(&grads[1]).map(|(a, b)| (a - b).abs() / a.abs().max(1e-6)).fold(0.0f32, f32::max);
                assert!(worst < 1e-3, "depth {depth} (D-SSIM {ssim}): gradients off by {worst} with birth statistics");
                // What the render says: its colour and each pixel's transmittance after the last splat.
                let image = gpu.read_image().expect("image");
                let left = gpu.read_transmittance().expect("transmittance");
                let (_, _, _, stats) = gpu.download().expect("download");
                if !depth {
                    let expected: f64 = (0..image.len())
                        .filter(|&p| mask[p] > 0.5)
                        .map(|p| (0..3).map(|c| (image[p][c] as f64 - crate::dataset::channel(target[p], c) as f64).abs()).sum::<f64>() / 3.0 * (1.0 - left[p] as f64))
                        .sum();
                    let got: f64 = stats.iter().map(|s| s[3] as f64).sum();
                    assert!((got - expected).abs() < 2e-3 * expected, "colour error blended: {got} on the device, {expected} from the render");
                    assert!(stats.iter().filter(|s| s[1] == 1.0).count() > 1000 && stats.iter().all(|s| s[1] <= 1.0 && s[0] >= 0.0));
                    assert!(stats.iter().any(|s| s[0] > 0.0));
                } else {
                    let pixels: std::collections::BTreeSet<usize> = samples.iter().map(|s| (s[1] as u32 * cam.width + s[0] as u32) as usize).collect();
                    let expected: f64 = pixels.iter().map(|&p| 1.0 - left[p] as f64).sum();
                    let got: f64 = stats.iter().map(|s| s[5] as f64).sum();
                    assert!((got - expected).abs() < 2e-3 * expected, "weight at depth samples: {got} on the device, {expected} from the render");
                    // The plane's Gaussians sit on the measured depth; most others do not.
                    let on: Vec<f32> = (0..g.len()).step_by(3).filter(|&i| stats[i][5] > 0.01).map(|i| stats[i][4] / stats[i][5]).collect();
                    assert!(on.len() > 20 && on.iter().all(|r| *r < 1e-3), "{} on the plane, worst {:?}", on.len(), on.iter().cloned().fold(0.0f32, f32::max));
                    let off = (0..g.len()).filter(|i| i % 3 != 0 && stats[*i][5] > 0.01).filter(|&i| stats[i][4] / stats[i][5] > 0.05).count();
                    assert!(off > 20, "{off} off the plane");
                }
            }
        }
        gpu.birth_stats = 0;
    }

    /// The long-axis split and births at measured depth on the device: what the CPU reference makes of the same plan.
    #[test]
    fn long_axis_splits_and_births_on_the_device_match_the_cpu() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (mut g, _) = scene(3000, 64, 48, 13);
        for i in (0..g.len()).step_by(25) {
            g.opacity_logits[i] = crate::gaussians::logit(0.001);
        }
        let n = g.len();
        let ones = vec![1.0f32; n * PACKED];
        gpu.upload_with_moments(&g, Some((&ones, &ones)));
        let weights = gpu.relocation_weights(1e9).expect("weights");
        let spawns: Vec<[f32; 14]> = (0..200).map(|k| [k as f32 * 0.01, 1.0, 2.0, -4.0, -4.5, -6.0, 0.9, 0.1, -0.3, 0.2, -2.2, 0.1, 0.5, 0.9]).collect();
        let births = crate::train::Births { split: crate::train::Split::LongAxis, spawns: &spawns, spawn_share: 0.25, ..Default::default() };
        let plan = crate::train::plan_relocation_by(&weights, n + n / 20, false, &births, &mut fastrand::Rng::with_seed(14));
        let split = plan.copies.iter().filter(|c| c[5] == 1).count();
        assert!(split > 50 && !plan.spawns.is_empty(), "{split} split, {} born", plan.spawns.len());
        let mut expected = g.clone();
        let (mut m1, mut m2) = (ones.clone(), ones.clone());
        crate::train::apply_relocation(&mut expected, &mut m1, &mut m2, &plan);
        gpu.apply_relocation(&plan).expect("apply");
        let (got, got_m1, got_m2, _) = gpu.download().expect("download");
        assert_eq!(got.len(), expected.len());
        let (a, b) = (got.pack(), expected.pack());
        for (k, (x, y)) in a.iter().zip(&b).enumerate() {
            let same = x == y || (x - y).abs() <= 1e-5 * y.abs().max(1.0);
            assert!(same, "Gaussian {} float {}: {x} on the device, {y} on the CPU", k / PACKED, k % PACKED);
        }
        assert_eq!(got_m1, m1);
        assert_eq!(got_m2, m2);
    }

    /// SGLD noise (3DGS-MCMC) moves the nearly transparent Gaussians' means by about Σ·η times its scale, and the
    /// opaque ones' not at all.
    #[test]
    fn sgld_noise_moves_only_the_nearly_transparent() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (mut g, cam) = scene(2000, 96, 64, 81);
        for i in 0..g.len() {
            g.opacity_logits[i] = crate::gaussians::logit(if i % 2 == 0 { 0.002 } else { 0.6 });
            g.log_scales[i] = [-3.0; 3];
        }
        let target: Vec<u32> = vec![0xff40_8020; (cam.width * cam.height) as usize];
        gpu.set_mask(cam.width, cam.height, &vec![1.0; (cam.width * cam.height) as usize]).expect("mask");
        // Positions only (the other rates 0), so with the noise off the step is the same both times up to the order of
        // the gradient sums.
        let lr = LearningRates { means: 1e-4, log_scales: 0.0, rotations: 0.0, opacity: 0.0, colors: 0.0 };
        let px = (cam.width * cam.height) as f32;
        let mut after = Vec::new();
        for noise in [0.0, 5e5] {
            gpu.noise = noise;
            gpu.upload(&g);
            gpu.step = 0;
            gpu.step(&cam, [0.0; 3], Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim: 0.0, robust: 0.0 }, Some(lr)).expect("step");
            after.push(gpu.download_params().expect("download"));
        }
        gpu.noise = 0.0;
        let moved = |i: usize| (0..3).map(|k| (after[1].means[i][k] - after[0].means[i][k]).powi(2)).sum::<f32>().sqrt();
        // σ² = e^−6 ≈ 2.5e-3 m², the gate at opacity 0.002 is σ(0.3) ≈ 0.57 and the scale 1e-4 × 5e5 = 50: about
        // 0.07 m a standard normal, 0.11 m for the length of three.
        let transparent: Vec<f32> = (0..g.len()).step_by(2).map(moved).collect();
        let mean = transparent.iter().sum::<f32>() / transparent.len() as f32;
        assert!(mean > 0.07 && mean < 0.16, "the transparent ones moved {mean} m on average");
        let opaque = (1..g.len()).step_by(2).map(moved).fold(0.0f32, f32::max);
        assert!(opaque < 1e-5, "an opaque one moved {opaque} m");
        // With `noise_visible`, transparent Gaussians the step does not show (behind the camera) stay where they are.
        let mut behind = g.clone();
        let back = [-cam.r[2][0], -cam.r[2][1], -cam.r[2][2]];
        for i in (0..behind.len()).step_by(4) {
            let p = behind.means[i];
            behind.means[i] = [p[0] + 12.0 * back[0], p[1] + 12.0 * back[1], p[2] + 12.0 * back[2]];
        }
        let mut runs = Vec::new();
        for visible in [false, true] {
            gpu.noise = 5e5;
            gpu.noise_visible = visible;
            gpu.upload(&behind);
            gpu.step = 0;
            gpu.step(&cam, [0.0; 3], Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim: 0.0, robust: 0.0 }, Some(lr)).expect("step");
            runs.push(gpu.download_params().expect("download"));
        }
        gpu.noise = 0.0;
        gpu.noise_visible = false;
        let off = |r: &Gaussians, i: usize| (0..3).map(|k| (r.means[i][k] - behind.means[i][k]).powi(2)).sum::<f32>().sqrt();
        let unseen: Vec<usize> = (0..behind.len()).step_by(4).collect();
        assert!(unseen.iter().map(|&i| off(&runs[0], i)).sum::<f32>() / unseen.len() as f32 > 0.05, "all Gaussians take the noise by default");
        assert!(unseen.iter().all(|&i| off(&runs[1], i) == 0.0), "an unseen Gaussian moved with noise_visible");
    }

    #[test]
    fn relocation_on_the_device_matches_the_cpu() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (mut g, _) = scene(3000, 64, 48, 11);
        // Faded ones, broken ones (a mean, a colour) and opaque sky ones; growth to twice the set outgrows the buffers.
        for i in (0..g.len()).step_by(40) {
            g.opacity_logits[i] = crate::gaussians::logit(0.001);
        }
        g.means[7][0] = f32::NAN;
        g.colors[11][1] = f32::INFINITY;
        for i in (3..g.len()).step_by(13) {
            g.means[i] = [500.0, 1.0, 2.0];
            g.sky[i] = true;
        }
        let n = g.len();
        let ones = vec![1.0f32; n * PACKED];
        gpu.upload_with_moments(&g, Some((&ones, &ones)));
        let weights = gpu.relocation_weights(1e9).expect("weights");
        let expected_weights = crate::train::weights(&g, &vec![false; n]);
        assert!(expected_weights[7] == -1.0 && expected_weights[11] == -1.0);
        for (i, (a, b)) in weights.iter().zip(&expected_weights).enumerate() {
            assert!((a - b).abs() < 1e-5, "Gaussian {i}: weight {a} on the device, {b} on the CPU");
        }
        let plan = crate::train::plan_relocation(&weights, 2 * n, false, &mut fastrand::Rng::with_seed(3));
        assert!(!plan.adjust.is_empty() && plan.len == 2 * n, "{} adjusted, {} Gaussians", plan.adjust.len(), plan.len);
        let mut expected = g.clone();
        let (mut m1, mut m2) = (ones.clone(), ones.clone());
        crate::train::apply_relocation(&mut expected, &mut m1, &mut m2, &plan);
        gpu.apply_relocation(&plan).expect("apply");
        let (got, got_m1, got_m2, stats) = gpu.download().expect("download");
        assert_eq!(got.len(), expected.len());
        let (a, b) = (got.pack(), expected.pack());
        for (k, (x, y)) in a.iter().zip(&b).enumerate() {
            let same = x == y || (x.is_nan() && y.is_nan()) || (x - y).abs() <= 1e-5 * y.abs().max(1.0);
            assert!(same, "Gaussian {} float {}: {x} on the device, {y} on the CPU", k / PACKED, k % PACKED);
        }
        assert_eq!(got_m1, m1);
        assert_eq!(got_m2, m2);
        assert!(stats.iter().all(|s| *s == [0.0; 8]));
    }

    #[test]
    fn device_scores_match_the_cpu_psnr() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (w, h) = (150u32, 90u32);
        let (g, cam) = scene(3000, w, h, 21);
        gpu.upload(&g);
        let mut rng = fastrand::Rng::with_seed(22);
        let target: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
        // Part of the frame is not scene (a strip).
        let mask: Vec<f32> = (0..w * h).map(|p| if p / w < 10 { 0.0 } else { 1.0 }).collect();
        gpu.set_mask(w, h, &mask).expect("mask");
        let bg = [0.1, 0.2, 0.3];
        let img = crate::train::render(&mut gpu, &cam, bg).expect("render");
        let cpu = crate::train::psnr(&img, &target, &mask);
        let device = gpu.score(&cam, bg, &target).expect("score");
        assert!((cpu - device).abs() < 1e-3, "PSNR {cpu} on the CPU, {device} on the device");
        // No scene pixel is no score, not 100 dB; a size without a mask is an error, not an empty loss.
        gpu.set_mask(w, h, &vec![0.0; (w * h) as usize]).expect("mask");
        assert!(gpu.score(&cam, bg, &target).is_err());
        let small = cam.scaled(2);
        assert!(gpu.step(&small, bg, Target::Color { rgba: &target[..(small.width * small.height) as usize], scene_pixels: 1.0, weight: 1.0, ssim: 0.0, robust: 0.0 }, None).is_err());
        assert!(gpu.step(&cam, bg, Target::Color { rgba: &target[..10], scene_pixels: 1.0, weight: 1.0, ssim: 0.0, robust: 0.0 }, None).is_err());
    }

    /// On a small image (whose keys had 25 depth bits), a splat beyond the far plane stays behind a near one, in odd
    /// tiles too (where its key used to turn into its own tile's nearest entry).
    #[test]
    fn a_splat_beyond_the_far_plane_draws_behind() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (w, h) = (240u32, 110u32);
        let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, w, h);
        let opaque = crate::gaussians::logit(0.99);
        let mut g = Gaussians::default();
        // A red disc 2 km away filling the view, and a green one 3 m ahead.
        g.push(cam.unproject(120.0, 55.0, 2000.0), [6.5, 6.5, 0.0], [1.0, 0.0, 0.0, 0.0], opaque, [1.0, 0.0, 0.0]);
        g.push(cam.unproject(120.0, 55.0, 3.0), [0.0, 0.0, -3.0], [1.0, 0.0, 0.0, 0.0], opaque, [0.0, 1.0, 0.0]);
        gpu.upload(&g);
        gpu.step(&cam, [0.0; 3], Target::None, None).expect("step");
        let img = gpu.read_image().expect("image");
        // Pixel (136, 56) lies in tile 53 (odd).
        for (x, y) in [(120u32, 55u32), (136, 56)] {
            let p = img[(y * w + x) as usize];
            assert!(p[1] > 0.8 && p[0] < 0.2, "({x}, {y}): {p:?}");
        }
    }

    /// The sky map shows where the splats leave the view open, and colour steps teach it the colour seen there (each
    /// pixel's gradient goes to the texels it looked up), leaving the colour behind the splats alone: with every kind
    /// of gradient sums.
    #[test]
    fn the_sky_map_shows_behind_the_splats_and_learns() {
        for mut gpu in devices() {
            let sums = gpu.sums();
            let (w, h) = (64u32, 48u32);
            let cam = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, w, h);
            let mut g = Gaussians::default();
            // An opaque green disc in the middle; around it, the sky.
            g.push(cam.unproject(32.0, 24.0, 3.0), [-1.3, -1.3, -4.0], [1.0, 0.0, 0.0, 0.0], crate::gaussians::logit(0.99), [0.0, 1.0, 0.0]);
            gpu.upload(&g);
            gpu.set_mask(w, h, &vec![1.0; (w * h) as usize]).expect("mask");
            let width = 32u32;
            gpu.set_sky(Some((width, &vec![[0.2, 0.3, 0.9]; (width * width / 2) as usize]))).expect("sky");
            gpu.step(&cam, [0.0; 3], Target::None, None).expect("step");
            let img = gpu.read_image().expect("image");
            assert!((img[0][2] - 0.9).abs() < 1e-3 && (img[0][0] - 0.2).abs() < 1e-3, "{sums:?}: the sky behind an open pixel: {:?}", img[0]);
            assert!(img[(24 * w + 32) as usize][1] > 0.9, "{sums:?}: the disc in front: {:?}", img[(24 * w + 32) as usize]);
            // An orange sky to learn; the disc green as it is (colour steps with the splats' learning rates at 0).
            let orange = 0xff00_80ffu32;
            let target: Vec<u32> = img.iter().map(|p| if p[1] > 0.9 { 0xff00_ff00 } else { orange }).collect();
            let still = LearningRates { means: 0.0, log_scales: 0.0, rotations: 0.0, opacity: 0.0, colors: 0.0 };
            gpu.sky_lr = 0.02;
            for _ in 0..200 {
                gpu.step(&cam, [0.0; 3], Target::Color { rgba: &target, scene_pixels: (w * h) as f32, weight: 1.0, ssim: 0.0, robust: 0.0 }, Some(still)).expect("step");
            }
            gpu.step(&cam, [0.0; 3], Target::None, None).expect("step");
            let img = gpu.read_image().expect("image");
            let corner = img[0];
            assert!((corner[0] - 1.0).abs() < 0.05 && (corner[1] - 0.5).abs() < 0.05 && corner[2] < 0.05, "{sums:?}: learnt sky: {corner:?}");
            assert!(img[(24 * w + 32) as usize][1] > 0.9, "{sums:?}: the disc stays green");
            let (_, texels) = gpu.sky().expect("read").expect("a map");
            // Texels no pixel looked up (behind the camera) never move.
            let behind = crate::sky::texel([0.0, 0.0, -1.0], width as usize);
            assert_eq!(texels[behind], [0.2, 0.3, 0.9], "{sums:?}");
            let trained = gpu.sky_trained().expect("read").expect("a trained map");
            assert!(!trained[behind] && trained[crate::sky::texel([0.0, 0.3, 1.0], width as usize)], "{sums:?}: which texels moved");
        }
    }

    #[test]
    fn small_colour_steps_use_shorter_lists_without_changing_the_viewer() {
        let Ok(mut gpu) = Gpu::new() else { return };
        let (g, cam) = scene(20_000, 640, 420, 53);
        gpu.upload(&g);
        let px = (cam.width * cam.height) as usize;
        gpu.set_mask(cam.width, cam.height, &vec![1.0; px]).unwrap();
        let image = vec![0xff80_8080; px];
        let target = Target::Color { rgba: &image, scene_pixels: px as f32, weight: 1.0, ssim: 0.2, robust: 0.0 };
        gpu.step(&cam, [0.0; 3], target, None).unwrap();
        assert!(gpu.tile8_step);
        let (_, _, small) = gpu.last_view_tiles().unwrap();
        gpu.step(&cam, [0.0; 3], Target::None, None).unwrap();
        assert!(!gpu.tile8_step);
        let (_, _, big) = gpu.last_view_tiles().unwrap();
        eprintln!("p99 entries per tile: {big} at 16, {small} at 8");
        assert!(small < big, "p99: {small} vs {big}");
    }

    #[test]
    fn eight_pixel_tiles_render_the_same_image_and_gradients() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (g, cam) = scene(20_000, 168, 95, 51);
        gpu.upload(&g);
        let mut renders = Vec::new();
        for tile8 in [false, true] {
            gpu.tile8_all = tile8;
            // Twice: a size's pipelined sort is sized from the counts seen at that size, which 8×8 tiles raise.
            for _ in 0..2 {
                gpu.step(&cam, [0.1, 0.2, 0.3], Target::None, None).expect("step");
            }
            gpu.wait_readbacks().expect("the counts");
            let before = gpu.overflows;
            gpu.step(&cam, [0.1, 0.2, 0.3], Target::None, None).expect("step");
            renders.push(gpu.read_image().expect("image"));
            gpu.wait_readbacks().expect("the counts");
            assert_eq!(gpu.overflows, before, "the compared render dropped entries");
        }
        assert!(renders[0].iter().any(|p| p[3] > 0.0));
        assert!(renders[0] == renders[1], "8×8 tiles rendered differently");
        // And the backward on them against the CPU reference.
        gpu.tile8_all = true;
        forward_and_backward_match(vec![gpu]);
    }

    /// The nested forward (shaders/raster_forward_nested.wgsl) walks the same entries in the same order with the same
    /// arithmetic as `forward`: the same image bit for bit, on 16×16 and 8×8 tiles, with tiles of several batches (20k
    /// splats on a small image) and partial tiles; and the training path through it matches the CPU reference.
    #[test]
    fn nested_forward_renders_the_same_image_bit_for_bit() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (g, cam) = scene(20_000, 168, 95, 53);
        gpu.upload(&g);
        for tile8 in [false, true] {
            gpu.tile8_all = tile8;
            let mut renders = Vec::new();
            for nested in [false, true] {
                gpu.nested_forward = nested;
                for _ in 0..2 {
                    gpu.step(&cam, [0.1, 0.2, 0.3], Target::None, None).expect("step");
                }
                gpu.wait_readbacks().expect("the counts");
                let before = gpu.overflows;
                gpu.step(&cam, [0.1, 0.2, 0.3], Target::None, None).expect("step");
                renders.push(gpu.read_image().expect("image"));
                gpu.wait_readbacks().expect("the counts");
                assert_eq!(gpu.overflows, before, "the compared render dropped entries");
            }
            assert!(renders[0].iter().any(|p| p[3] > 0.0));
            let differ = renders[0].iter().zip(&renders[1]).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.to_bits() != y.to_bits())).count();
            assert_eq!(differ, 0, "{differ} pixels differ (8×8 tiles: {tile8})");
        }
        gpu.tile8_all = false;
        forward_and_backward_match(vec![gpu]);
    }

    #[test]
    fn threshold_visibility_fades_what_the_largest_weight_fades() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (g, cam) = scene(20_000, 320, 180, 43);
        gpu.upload(&g);
        let mask: Vec<f32> = (0..cam.width * cam.height).map(|p| if p / cam.width < 20 { 0.0 } else { 1.0 }).collect();
        gpu.set_mask(cam.width, cam.height, &mask).expect("mask");
        let mut zoomed = cam;
        zoomed.fx *= 2.0;
        zoomed.fy *= 2.0;
        let cams = [cam, zoomed];
        let largest = gpu.visibility(&cams, [0.0; 3], 0.0).expect("visibility");
        // A pixel stops walking once the light left is under the threshold: a high one stops early, a low one late.
        for least in [0.001f32, 0.02, 0.3] {
            let over = gpu.visibility(&cams, [0.0; 3], least).expect("visibility");
            let faded = largest.iter().filter(|w| **w < least).count();
            assert!(faded > 0 && faded < g.len(), "{faded} of {} under {least}", g.len());
            for (i, (a, b)) in largest.iter().zip(&over).enumerate() {
                assert_eq!(*a < least, *b < least, "Gaussian {i}: largest weight {a}, threshold store {b} at {least}");
            }
        }
    }

    /// A view that shows nothing, then one of the same size with several times the entries its count leaves room for: what
    /// a run that does not wait for its count sizes the second view's sort by.
    fn away_then_dense() -> (Gaussians, Camera, Camera) {
        let (g, dense) = scene(30_000, 640, 360, 91);
        let mut away = dense;
        // Turned round: everything behind.
        for r in [0, 2] {
            away.r[r] = away.r[r].map(|v| -v);
            away.t[r] = -away.t[r];
        }
        (g, away, dense)
    }

    /// REC-1: a round whose dense view has more entries than the view before it leaves room for still sees every Gaussian
    /// the dense view shows (its dropped entries would be faded: what a camera sees, erased).
    #[test]
    fn a_visibility_round_that_drops_entries_is_done_again_whole() {
        let mask = vec![1.0; 640 * 360];
        let round = |cams: &[Camera], g: &Gaussians| {
            let mut gpu = devices().into_iter().next()?;
            gpu.upload(g);
            gpu.set_mask(640, 360, &mask).expect("mask");
            Some(gpu.visibility(cams, [0.0; 3], 0.001).expect("visibility"))
        };
        let (mut g, away, dense) = away_then_dense();
        // Faint, so that a view shows most of what is in front of it, not only its first layer.
        g.opacity_logits.fill(crate::gaussians::logit(0.03));
        // Its first view waits for its count: nothing is dropped.
        let Some(alone) = round(&[dense], &g) else { return };
        // Dense in the middle, and views after it: the counts read back at the round's end are those of the last ones.
        let mixed = round(&[away, dense, away, away, away, away], &g).expect("a device");
        let shown = alone.iter().filter(|w| **w > 0.0).count();
        let lost = alone.iter().zip(&mixed).filter(|(a, m)| **a > 0.0 && **m <= 0.0).count();
        assert!(shown > 1000, "the dense view shows {shown}");
        assert_eq!(lost, 0, "{lost} of {shown} Gaussians a camera sees would be faded");
    }

    /// What the keyframes saw is counted without waiting for each: a dense view after an empty one, which leaves too little
    /// room for it, still counts whole, once.
    #[test]
    fn what_the_keyframes_saw_is_whole_and_counted_once_after_a_dropped_view() {
        let (mut g, away, dense) = away_then_dense();
        g.opacity_logits.fill(crate::gaussians::logit(0.03));
        let round = |cams: &[Camera]| {
            let mut gpu = devices().into_iter().next()?;
            gpu.upload(&g);
            gpu.set_mask(640, 360, &vec![1.0; 640 * 360]).expect("mask");
            let seen = gpu.seen(cams, [0.0; 3]).expect("seen");
            assert_eq!(gpu.overflows, 0, "no step was left short");
            Some(seen)
        };
        // Its first view waits for its count: nothing is dropped.
        let Some(alone) = round(&[dense]) else { return };
        assert!(alone.iter().filter(|s| s.views == 1).count() > 1000);
        assert_eq!(round(&[away, dense, away, away]).expect("a device"), alone);
    }

    /// Views scored in one round score what each does alone, their sizes and keyframes apart, a dense view after an empty
    /// one too.
    #[test]
    fn scores_of_a_round_are_the_scores_of_each_view() {
        let (g, away, dense) = away_then_dense();
        let Some(mut gpu) = devices().into_iter().next() else { return };
        gpu.upload(&g);
        let small = Camera { fx: dense.fx / 2.0, fy: dense.fy / 2.0, cx: dense.cx / 2.0, cy: dense.cy / 2.0, width: 320, height: 180, ..dense };
        gpu.set_mask(640, 360, &(0..640 * 360).map(|p| if p / 640 < 300 { 1.0 } else { 0.0 }).collect::<Vec<_>>()).expect("mask");
        gpu.set_mask(320, 180, &vec![1.0; 320 * 180]).expect("mask");
        let keyframe = |k: u32, px: u32| -> Vec<u32> { (0..px).map(|p| 0xff00_0000 | (p * k) & 0xff_ffff).collect() };
        let images = [keyframe(3, 640 * 360), keyframe(7, 640 * 360), keyframe(11, 320 * 180), keyframe(13, 640 * 360)];
        let views = [(away, images[0].as_slice()), (dense, images[1].as_slice()), (small, images[2].as_slice()), (dense, images[3].as_slice())];
        let together = gpu.scores(&views, [0.1; 3]).expect("scores");
        assert_eq!(gpu.overflows, 0);
        let alone: Vec<f32> = views
            .iter()
            .map(|view| {
                // A device of its own: nothing before it sized its sort.
                let mut gpu = devices().into_iter().next().expect("a device");
                gpu.upload(&g);
                gpu.set_mask(640, 360, &(0..640 * 360).map(|p| if p / 640 < 300 { 1.0 } else { 0.0 }).collect::<Vec<_>>()).expect("mask");
                gpu.set_mask(320, 180, &vec![1.0; 320 * 180]).expect("mask");
                gpu.score(&view.0, [0.1; 3], view.1).expect("score")
            })
            .collect();
        assert_eq!(together, alone);
        assert!(gpu.scores(&[], [0.0; 3]).expect("none").is_empty());
    }

    /// REC-5: what scores and tuning targets take of a view is that view whole, whatever was rendered before it at its size.
    #[test]
    fn references_are_whole_after_a_smaller_view() {
        let (g, away, dense) = away_then_dense();
        let Some(mut exact) = devices().into_iter().next() else { return };
        exact.upload(&g);
        let whole = crate::train::render(&mut exact, &dense, [0.0; 3]).expect("render");
        let target: Vec<u32> = whole.iter().map(|p| p[..3].iter().enumerate().fold(0xff00_0000u32, |t, (c, v)| t | ((v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32) << (8 * c))).collect();
        let Some(mut gpu) = devices().into_iter().next() else { return };
        gpu.upload(&g);
        gpu.set_mask(640, 360, &vec![1.0; 640 * 360]).expect("mask");
        // The estimate of this size is the empty view's.
        crate::train::render(&mut gpu, &away, [0.0; 3]).expect("render");
        let after = crate::train::render(&mut gpu, &dense, [0.0; 3]).expect("render");
        let worst = whole.iter().zip(&after).flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| (x - y).abs())).fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "a tuning target {worst} apart from the whole render");
        // And a score, on a device where the score is the first dense view.
        let Some(mut gpu) = devices().into_iter().next() else { return };
        gpu.upload(&g);
        gpu.set_mask(640, 360, &vec![1.0; 640 * 360]).expect("mask");
        crate::train::render(&mut gpu, &away, [0.0; 3]).expect("render");
        let score = gpu.score(&dense, [0.0; 3], &target).expect("score");
        assert!(score > 50.0, "a render scored against itself: {score} dB");
        // What it drew whole in the end is no dropped step.
        assert_eq!(gpu.overflows, 0);
    }

    /// REC-3: the keyframes' memory goes back whole, the bind groups that held it too, and the steps after it are the same.
    #[test]
    fn released_keyframes_give_their_memory_back_and_steps_go_on() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (g, cam) = scene(2000, 640, 360, 93);
        gpu.upload(&g);
        let px = 640 * 360;
        gpu.set_mask(640, 360, &vec![1.0; px]).expect("mask");
        let images: Vec<Vec<u32>> = (0..64).map(|k| vec![0xff00_0000 | k * 3; px]).collect();
        let color = |k: usize| Target::Color { rgba: &images[k], scene_pixels: px as f32, weight: 1.0, ssim: 0.2, robust: 0.0 };
        gpu.step(&cam, [0.0; 3], color(5), None).expect("step");
        let uploaded = gpu.read_d_pixel().expect("gradients");
        let held = |gpu: &Gpu| -> Option<u64> {
            #[cfg(target_vendor = "apple")]
            {
                use objc2_metal::MTLDevice as _;
                // SAFETY: read-only query of the Metal device's current allocation total.
                unsafe { gpu.device.as_hal::<wgpu::hal::api::Metal>().map(|hal| hal.raw_device().currentAllocatedSize() as u64) }
            }
            #[cfg(not(target_vendor = "apple"))]
            {
                gpu.device.generate_allocator_report().map(|r| r.total_allocated_bytes)
            }
        };
        for attempt in 1.. {
            let before = held(&gpu);
            gpu.set_keyframes(&images.iter().map(Vec::as_slice).collect::<Vec<_>>());
            for k in 0..64 {
                gpu.resident_target = Some(k);
                gpu.step(&cam, [0.0; 3], color(k), None).expect("step");
            }
            gpu.resident_target = Some(5);
            gpu.step(&cam, [0.0; 3], color(5), None).expect("step");
            assert_eq!(gpu.read_d_pixel().expect("gradients"), uploaded, "a resident keyframe trains as an uploaded one");
            gpu.wait_readbacks().expect("counts");
            let with = held(&gpu);
            gpu.release_keyframes();
            wait_for_gpu(&gpu.device, "the release").expect("poll");
            gpu.resident_target = Some(5);
            gpu.step(&cam, [0.0; 3], color(5), None).expect("step");
            assert_eq!(gpu.read_d_pixel().expect("gradients"), uploaded, "and so after the release");
            wait_for_gpu(&gpu.device, "the release").expect("poll");
            let (Some(before), Some(with), Some(after)) = (before, with, held(&gpu)) else { return };
            let keyframes = (64 * px * 4) as u64;
            // The count is the whole process's: the tests beside this one move it too, so that it is taken again when it says no.
            if with >= before + keyframes && after < with - keyframes * 9 / 10 {
                return;
            }
            assert!(attempt < 20, "{before}, then {with} with {keyframes} of keyframes, {after} after their release");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    /// REC-15: a count whose wait ended without it keeps its slot (its map is still the driver's): the step that needs the
    /// slot fails instead of copying into a mapped buffer.
    #[test]
    fn a_count_still_in_flight_is_never_copied_over() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (g, cam) = scene(500, 64, 48, 92);
        gpu.upload(&g);
        gpu.step(&cam, [0.0; 3], Target::None, None).expect("the first step waits for its count");
        // A map whose callback never comes, as a stalled device leaves it.
        let slot = gpu.ring_next;
        gpu.ring[slot].state.store(1, Ordering::SeqCst);
        assert!(gpu.step(&cam, [0.0; 3], Target::None, None).is_err(), "the slot's count was still on its way");
        // Its answer comes late, and its slot is free again.
        gpu.ring[slot].state.store(0, Ordering::SeqCst);
        gpu.step(&cam, [0.0; 3], Target::None, None).expect("the device goes on");
        gpu.wait_readbacks().expect("the counts");
        // A count that never came back fails the next step rather than the slot's next use.
        gpu.ring[slot].state.store(1, Ordering::SeqCst);
        gpu.upload(&g);
        assert!(gpu.step(&cam, [0.0; 3], Target::None, None).is_err());
        gpu.ring[slot].state.store(0, Ordering::SeqCst);
    }

    #[test]
    fn passes_beside_one_another_count_once() {
        // One after another, with a gap: each its whole length.
        assert_eq!(own_ticks(&[10, 20, 25, 30]), (vec![10, 5], 20));
        // The second began with the first and ended a little later: the little is its own. In either order.
        assert_eq!(own_ticks(&[10, 20, 11, 22]), (vec![10, 2], 12));
        assert_eq!(own_ticks(&[11, 22, 10, 20]), (vec![2, 10], 12));
        // No stamps: neither time nor a span from the clock's zero.
        assert_eq!(own_ticks(&[0, 0, 10, 20]), (vec![0, 10], 10));
        assert_eq!(own_ticks(&[]), (vec![], 0));
    }

    #[test]
    fn visibility_sees_only_what_scene_pixels_show() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (w, h) = (64u32, 48u32);
        let (mut g, cam) = scene(1, w, h, 41);
        g.means.clear();
        g.log_scales.clear();
        g.rotations.clear();
        g.opacity_logits.clear();
        g.colors.clear();
        g.sky.clear();
        g.filter_3d.clear();
        g.seen.clear();
        // In front, in the open: seen. Behind it, fully hidden: unseen. Off screen: unseen. Under the masked rows: unseen.
        let ahead = |x: f32, y: f32, z: f32| cam.unproject(x, y, z);
        let opaque = crate::gaussians::logit(0.99);
        g.push(ahead(32.0, 30.0, 3.0), [-1.0; 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.5; 3]);
        g.push(ahead(32.0, 30.0, 6.0), [-3.0; 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.5; 3]);
        g.push(ahead(500.0, 30.0, 3.0), [-3.0; 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.5; 3]);
        g.push(ahead(32.0, 3.0, 3.0), [-4.0; 3], [1.0, 0.0, 0.0, 0.0], opaque, [0.5; 3]);
        gpu.upload(&g);
        let mask: Vec<f32> = (0..w * h).map(|p| if p / w < 8 { 0.0 } else { 1.0 }).collect();
        gpu.set_mask(w, h, &mask).expect("mask");
        let seen = gpu.visibility(&[cam], [0.0; 3], 0.0).expect("visibility");
        assert!(seen[0] > 0.9, "front Gaussian: {}", seen[0]);
        // Behind an α = 0.99 splat: at most 1 % of the light reaches it.
        assert!(seen[1] < 0.011, "hidden Gaussian: {}", seen[1]);
        assert_eq!(seen[2], 0.0, "off-screen Gaussian");
        assert!(seen[3] < 1e-3, "Gaussian under the masked rows: {}", seen[3]);
    }

    /// The contributions of all Gaussians add up to what they cover of the scene pixels: with white splats over black,
    /// each pixel's colour is the sum of the blending weights α·T of its splats. Two views count twice; masked rows not.
    #[test]
    fn contributions_add_up_to_the_covered_scene_pixels() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        let (mut g, cam) = scene(20_000, 320, 180, 47);
        for c in &mut g.colors {
            *c = [1.0; 3];
        }
        gpu.upload(&g);
        let mask: Vec<f32> = (0..cam.width * cam.height).map(|p| if p / cam.width < 20 { 0.0 } else { 1.0 }).collect();
        gpu.set_mask(cam.width, cam.height, &mask).expect("mask");
        let covered: f64 = crate::train::render(&mut gpu, &cam, [0.0; 3]).expect("render").iter().zip(&mask).map(|(p, m)| (p[0] * m) as f64).sum();
        let sums = gpu.contribution(&[cam, cam], [0.0; 3]).expect("contribution");
        let total: f64 = sums.iter().map(|s| *s as f64).sum();
        assert!((total - 2.0 * covered).abs() < 2e-3 * covered, "contributions {total} for {covered} pixels covered twice");
        // The visibility round's largest weight is never more than the sum.
        let largest = gpu.visibility(&[cam], [0.0; 3], 0.0).expect("visibility");
        assert!(largest.iter().zip(&sums).all(|(l, s)| *l <= *s / 2.0 + 1e-3), "a largest weight above its sum");
    }

    /// A viewer's marks under 128 draw as they always did, whatever the marks from 128 up come to mean (they fade a
    /// splat, for the edge of a capture the overlay shows small, and only the overlay's own renderer writes them): 0 as
    /// trained, 1 tinted, each of 2 to 127 left out, bit for bit the picture of the set without those splats. The
    /// editor and the 3D views write 0, 1 and 2 alone (crate::edit::Edit::view_marks), and training reads no mark:
    /// its projection is project_split.wgsl, and a run holds no marks at all.
    #[test]
    fn a_viewers_marks_under_128_draw_as_they_always_did() {
        let Ok(gpu) = Gpu::new() else { return };
        eprintln!("adapter {} (a renderer on its device)", gpu.adapter);
        let mut viewer = Gpu::renderer(gpu.device.clone(), gpu.queue.clone());
        let (w, h) = (150u32, 90u32);
        let (g, cam) = scene(3000, w, h, 37);
        let bg = [0.1, 0.2, 0.3];
        let marked = |i: usize| i % 3 == 1;
        let picture = |gpu: &mut Gpu| -> Vec<u32> { crate::train::render(gpu, &cam, bg).expect("render").iter().flat_map(|p| p.map(f32::to_bits)).collect() };
        // The set without the marked splats, on its own.
        let mut without = g.clone();
        without.retain(&(0..g.len()).map(|i| !marked(i)).collect::<Vec<_>>());
        viewer.upload(&without);
        let left_out = picture(&mut viewer);
        viewer.upload(&g);
        let plain = picture(&mut viewer);
        assert!(plain != left_out, "the marked splats show");
        let mut draw = |mark: u8| {
            viewer.set_marks(&(0..g.len()).map(|i| if marked(i) { mark } else { 0 }).collect::<Vec<u8>>());
            picture(&mut viewer)
        };
        assert!(draw(0) == plain, "a mark of 0 changes the picture");
        let tinted = draw(1);
        assert!(tinted != plain && tinted != left_out, "selected splats are tinted, not left out");
        // The ends of the range, and each bit of a mark set and not.
        for mark in [2, 3, 4, 8, 16, 32, 64, 85, 126, 127] {
            assert!(draw(mark) == left_out, "a mark of {mark} draws something of its splat");
        }
        // And nothing of them stays: 0 again is the set as trained.
        assert!(draw(0) == plain);
    }

    /// The last colour step's loss gradients, a pixel's four floats as bits: what the loss kernels wrote, before any
    /// backward pass adds floats in an order of its own.
    fn pixel_gradients(gpu: &Gpu) -> Vec<u32> {
        let i = gpu.image.as_ref().expect("image");
        gpu.read::<u32>(&i.d_pixel, (i.width * i.height * 4) as usize).expect("pixel gradients")
    }

    /// A keyframe's pixels left out (alpha 0: crate::wearer) train and score as masked ones did. A session the wearer
    /// left used to clear them from a mask of its own for every colour step, a pass over the keyframe and an upload as
    /// large as it; the loss kernels now read them off the keyframe. Bit for bit the same pixel gradients, kept pixels
    /// and score, with L1 alone, with D-SSIM and with the robust loss, on every kind of device.
    #[test]
    fn a_keyframes_left_out_pixels_train_as_masked_ones() {
        for mut gpu in devices() {
            eprintln!("adapter {}", gpu.adapter);
            let (w, h) = (150u32, 90u32);
            let (g, cam) = scene(3000, w, h, 31);
            gpu.upload(&g);
            let mut rng = fastrand::Rng::with_seed(32);
            let whole: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
            // A strip that is no scene, and the wearer across it and across several tiles' borders.
            let strip = |p: u32| p / w < 10;
            let wearer = |p: u32| (40..75).contains(&(p % w)) && (5..60).contains(&(p / w));
            let scene_mask: Vec<f32> = (0..w * h).map(|p| if strip(p) { 0.0 } else { 1.0 }).collect();
            let cut_mask: Vec<f32> = (0..w * h).map(|p| if strip(p) || wearer(p) { 0.0 } else { 1.0 }).collect();
            let left_out: Vec<u32> = whole.iter().enumerate().map(|(p, c)| if wearer(p as u32) { c & 0x00ff_ffff } else { *c }).collect();
            let px = scene_mask.iter().sum::<f32>();
            let bg = [0.1, 0.2, 0.3];
            for (ssim, robust) in [(0.0, 0.0), (0.2, 0.0), (0.2, 0.3), (0.0, 0.3)] {
                let mut step = |mask: &[f32], target: &[u32]| {
                    gpu.set_mask(w, h, mask).expect("mask");
                    gpu.step(&cam, bg, Target::Color { rgba: target, scene_pixels: px, weight: 1.0, ssim, robust }, None).expect("step");
                    (pixel_gradients(&gpu), if robust > 0.0 { gpu.read_kept().expect("kept") } else { Vec::new() })
                };
                let masked = step(&cut_mask, &whole);
                let by_alpha = step(&scene_mask, &left_out);
                let with_the_wearer = step(&scene_mask, &whole);
                assert!(masked.0 == by_alpha.0, "{}: ssim {ssim}, robust {robust}: pixel gradients differ from the masked step's", gpu.adapter);
                assert!(masked.1 == by_alpha.1, "{}: ssim {ssim}, robust {robust}: the robust loss keeps other pixels", gpu.adapter);
                assert!(masked.0 != with_the_wearer.0, "{}: the wearer's pixels must weigh on the step they are left in", gpu.adapter);
                let out = (0..w * h).filter(|p| wearer(*p) && !strip(*p)).all(|p| by_alpha.0[p as usize * 4..p as usize * 4 + 3].iter().all(|bits| f32::from_bits(*bits) == 0.0));
                assert!(out, "{}: ssim {ssim}, robust {robust}: a pixel left out has a gradient", gpu.adapter);
            }
            gpu.set_mask(w, h, &cut_mask).expect("mask");
            let masked = gpu.score(&cam, bg, &whole).expect("score");
            gpu.set_mask(w, h, &scene_mask).expect("mask");
            let by_alpha = gpu.score(&cam, bg, &left_out).expect("score");
            assert_eq!(masked.to_bits(), by_alpha.to_bits(), "{}: the score counts other pixels", gpu.adapter);
            assert_ne!(masked.to_bits(), gpu.score(&cam, bg, &whole).expect("score").to_bits());
        }
    }

    /// A colour step that names a mask reads it, and leaves its size's own for everything else: the next step, the
    /// scores, the visibility rounds. Masks were kept by size alone, so a sub-grid phase's or a face tile's replaced
    /// any other mask as large (a rig face of a phase's size would have trained through the phase's mask).
    #[test]
    fn a_steps_named_mask_leaves_its_sizes_own() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        eprintln!("adapter {}", gpu.adapter);
        let (w, h) = (150u32, 90u32);
        let (g, cam) = scene(3000, w, h, 33);
        gpu.upload(&g);
        let mut rng = fastrand::Rng::with_seed(34);
        let target: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
        let own: Vec<f32> = (0..w * h).map(|p| if p / w < 10 { 0.0 } else { 1.0 }).collect();
        let named: Vec<f32> = (0..w * h).map(|p| if p % w < 60 { 0.0 } else { 1.0 }).collect();
        let bg = [0.1, 0.2, 0.3];
        let color = || Target::Color { rgba: &target, scene_pixels: 1000.0, weight: 1.0, ssim: 0.2, robust: 0.0 };
        // What each mask gives alone, as its size's own.
        gpu.set_mask(w, h, &named).expect("mask");
        gpu.step(&cam, bg, color(), None).expect("step");
        let by_named = pixel_gradients(&gpu);
        gpu.set_mask(w, h, &own).expect("mask");
        gpu.step(&cam, bg, color(), None).expect("step");
        let by_own = pixel_gradients(&gpu);
        let score = gpu.score(&cam, bg, &target).expect("score");
        assert!(by_named != by_own);
        // Named by a step, for that step only.
        gpu.set_step_mask(7, w, h, &named).expect("mask");
        gpu.step_mask = Some(7);
        gpu.step(&cam, bg, color(), None).expect("step");
        assert!(pixel_gradients(&gpu) == by_named, "the step did not read the mask it named");
        assert_eq!(gpu.step_mask, None);
        gpu.step(&cam, bg, color(), None).expect("step");
        assert!(pixel_gradients(&gpu) == by_own, "the size's own mask was written over");
        assert_eq!(gpu.score(&cam, bg, &target).expect("score").to_bits(), score.to_bits());
        // A slot nothing wrote at this size is an error, and names nothing for the step after it.
        gpu.step_mask = Some(8);
        assert!(gpu.step(&cam, bg, color(), None).is_err());
        gpu.step(&cam, bg, color(), None).expect("step");
        assert!(pixel_gradients(&gpu) == by_own);
    }

    /// A training run holds what its steps read, and its memory estimate counts just that: no gradients of steps
    /// without Adam (made by the first of those, for tests and the lab) and nothing of a viewer's projection unless the
    /// device shows as one. 97 bytes a Gaussian of the budget stayed allocated for nothing: 290 MB at three million.
    #[test]
    fn a_training_run_holds_only_what_its_steps_read() {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        eprintln!("adapter {}", gpu.adapter);
        let (w, h) = (150u32, 90u32);
        let (g, cam) = scene(3000, w, h, 35);
        let budget = 40_000usize;
        gpu.reserve(budget);
        gpu.upload(&g);
        gpu.set_mask(w, h, &vec![1.0; (w * h) as usize]).expect("mask");
        let target = vec![0xff40_8040u32; (w * h) as usize];
        let color = || Target::Color { rgba: &target, scene_pixels: (w * h) as f32, weight: 1.0, ssim: 0.2, robust: 0.0 };
        let lr = LearningRates { means: 1e-4, log_scales: 5e-3, rotations: 1e-3, opacity: 5e-2, colors: 2.5e-3 };
        gpu.step(&cam, [0.0; 3], color(), Some(lr)).expect("step");
        let per = gpu.training_bytes_per_gaussian() as u64;
        let held = |gpu: &Gpu| {
            let s = gpu.splats.as_ref().expect("splats");
            assert_eq!(s.cap, budget);
            (s.grads.is_some(), s.viewer.is_some(), s.bytes())
        };
        let (grads, viewer, bytes) = held(&gpu);
        assert!(!grads && !viewer, "a training step made gradients ({grads}) or a viewer's buffers ({viewer})");
        // Each of the ten buffers rounds up to 16 bytes.
        assert!(bytes >= budget as u64 * per && bytes <= budget as u64 * per + 10 * 16, "{bytes} bytes for {budget} Gaussians at {per} each");
        assert_eq!(gpu.training_memory(budget), (budget as u64 * per * 3 / 2) + (256 << 20));
        assert!(gpu.read_grads().is_err(), "gradients no step left");
        // The first step without Adam makes its gradients.
        gpu.step(&cam, [0.0; 3], color(), None).expect("gradients");
        assert_eq!(gpu.read_grads().expect("gradients").len(), g.len() * PACKED);
        assert_eq!(held(&gpu), (true, false, bytes + (budget * PACKED * 4) as u64));
        // A viewer on a training device: its buffers come with the upload that follows its guards.
        gpu.guards = true;
        assert!(crate::train::render(&mut gpu, &cam, [0.0; 3]).is_err(), "a viewer's projection without what it reads");
        gpu.upload(&g);
        crate::train::render(&mut gpu, &cam, [0.0; 3]).expect("render");
        assert!(held(&gpu).1);
        // The sort's histograms: 256 counters/block + 256 totals for the 8-bit training sort, else 16/block.
        let sort = gpu.sort.as_ref().expect("sort");
        if gpu.k.training.as_ref().is_some_and(|t| t.sort_train.is_some()) {
            assert_eq!(sort.hist.size(), (sort.cap.div_ceil(2048) * 256 * 4) as u64);
            assert_eq!(sort.hist_offsets.size(), 256 * 4);
        } else {
            assert_eq!(sort.hist.size(), (sort.cap.div_ceil(2048) * 16 * 4) as u64);
            assert_eq!(sort.hist_offsets.size(), sort.hist.size());
        }
    }

    /// Lazy exact zero-gradient Adam matches dense Adam across 40+ steps spanning a 32-step window boundary,
    /// varying learning rates, cameras that hide different subsets of Gaussians for varying step counts,
    /// dense/lazy transitions (mid-run render + dense SGLD step), restarted moments (`adam_restart`),
    /// tiny second moments (`v < 1e-20`), and checkpoint round-trips (no leaked step tags in `m1`).
    #[test]
    fn lazy_adam_matches_dense_adam_over_multiple_steps() {
        let Some(mut dense) = devices().into_iter().next() else { return };
        let Some(mut lazy) = devices().into_iter().next() else { return };
        dense.disable_lazy_adam = true;
        lazy.disable_lazy_adam = false;
        let (w, h) = (160u32, 90u32);
        let (g, cam0) = scene(3000, w, h, 77);
        // Four views seeing overlapping subsets so Gaussians go unseen for 1..38 steps.
        let mut cam_left = cam0;
        cam_left.fx *= 2.2;
        cam_left.fy *= 2.2;
        cam_left.cx -= 45.0;
        let mut cam_right = cam0;
        cam_right.fx *= 2.2;
        cam_right.fy *= 2.2;
        cam_right.cx += 45.0;
        let mut cam_away = cam0;
        for r in [0, 2] {
            cam_away.r[r] = cam_away.r[r].map(|v| -v);
            cam_away.t[r] = -cam_away.t[r];
        }
        let cams = [cam0, cam_left, cam_right, cam_away];
        let mut rng = fastrand::Rng::with_seed(78);
        let target: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
        let mask = vec![1.0f32; (w * h) as usize];
        let px = (w * h) as f32;
        let color = || Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 };

        // Start with non-zero moments including a physically consistent ultra-tiny second moment (triggers scalar fallback).
        let mut init_m1 = vec![0.0f32; g.len() * PACKED];
        let mut init_m2 = vec![0.0f32; g.len() * PACKED];
        for i in 0..g.len() {
            let o = i * PACKED;
            init_m1[o] = if i % 29 == 0 { (i as f32 * 0.13).sin() * 1e-13 } else { (i as f32 * 0.13).sin() * 1e-3 };
            init_m2[o] = if i % 29 == 0 { 1e-24 } else { 1e-6 };
            init_m1[o + 10] = (i as f32 * 0.27).cos() * 1e-2;
            init_m2[o + 10] = 1e-4;
        }
        for gpu in [&mut dense, &mut lazy] {
            gpu.set_mask(w, h, &mask).expect("mask");
            gpu.upload_with_moments(&g, Some((&init_m1, &init_m2)));
            gpu.step = 20; // Start mid-window (20 & 31 = 20) to exercise window-crossing at step 32!
        }

        // Run 42 steps with decaying learning rates across steps 21..=62, with a mid-run render at step 40
        // and an adam_restart relocation at step 45.
        for s in 0..42u32 {
            let decay = 0.96f32.powi(s as i32);
            let lr = LearningRates {
                means: 8e-4 * decay,
                log_scales: 4e-3 * decay,
                rotations: 1e-3 * decay,
                opacity: 3e-2 * decay,
                colors: 2e-3 * decay,
            };
            let cam = match s {
                0 => &cams[0],
                1..=15 => &cams[1],
                16..=30 => &cams[2],
                31..=36 => &cams[3], // Empty view: every Gaussian goes unseen!
                _ => &cams[(s as usize) % 3],
            };
            if s == 20 {
                // Mid-run render forces lazy flush and subsequent re-entry at a non-zero step.
                for gpu in [&mut dense, &mut lazy] {
                    gpu.render(&cams[0], [0.0; 3]).expect("render");
                }
            }
            if s == 25 {
                // Relocation with adam_restart exercises the p3.w > 0 scalar catch-up path.
                let weights = dense.relocation_weights(1e9).expect("weights");
                let lazy_weights = lazy.relocation_weights(1e9).expect("lazy weights");
                assert_eq!(weights.len(), lazy_weights.len());
                let plan = crate::train::plan_relocation(&weights, g.len() + 100, false, &mut fastrand::Rng::with_seed(79));
                for gpu in [&mut dense, &mut lazy] {
                    gpu.adam_restart = true;
                    gpu.apply_relocation(&plan).expect("relocate");
                }
            }
            for gpu in [&mut dense, &mut lazy] {
                gpu.step(cam, [0.0; 3], color(), Some(lr)).expect("step");
            }
        }

        // Verify training_state() zeroes all step tags in m1 slots 14..15.
        let state = lazy.training_state().expect("training_state");
        for i in 0..lazy.count {
            assert_eq!(state.m1[i * PACKED + 14], 0.0, "slot 14 tag leaked on Gaussian {i}");
            assert_eq!(state.m1[i * PACKED + 15], 0.0, "slot 15 tag leaked on Gaussian {i}");
        }

        // Compare final rendered pictures and parameters between dense and lazy Adam.
        let dense_img = crate::train::render(&mut dense, &cam0, [0.1, 0.2, 0.3]).expect("dense render");
        let lazy_img = crate::train::render(&mut lazy, &cam0, [0.1, 0.2, 0.3]).expect("lazy render");
        let mse: f64 = dense_img
            .iter()
            .zip(&lazy_img)
            .flat_map(|(a, b)| (0..3).map(move |c| (a[c] as f64 - b[c] as f64).powi(2)))
            .sum::<f64>()
            / (3 * dense_img.len()) as f64;
        let psnr = 10.0 * (1.0 / mse.max(1e-12)).log10();
        let (dp, _, _, _) = dense.download().expect("dense dl");
        let (lp, _, _, _) = lazy.download().expect("lazy dl");
        let (da, la) = (dp.pack(), lp.pack());
        let mean_diff: f64 = da.iter().zip(&la).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum::<f64>() / da.len() as f64;
        eprintln!("lazy vs dense Adam over 42 steps (incl. window crossing, empty views, relocation+restart): render PSNR {psnr:.2} dB, mean param diff {mean_diff:.3e}");
        assert!(psnr > 55.0, "lazy Adam diverged from dense Adam: render PSNR {psnr:.2} dB");
        assert!(mean_diff < 5e-4, "lazy Adam mean param diff {mean_diff:.3e}");
    }

    /// Stress-test 2-stage project_cull_lazy + project_split_lazy + adam_flush on large extent (116 m),
    /// low visibility (~5%), 4096->8192 schedule-growth boundary, and mid-run render flushes.
    /// Uses deterministic FixedPoint gradient sums so any discrepancy is strictly from lazy Adam / culling.
    #[test]
    fn lazy_adam_matches_dense_at_large_extent_and_schedule_growth() {
        let opts = DeviceOptions { sums: Some(GradientSums::FixedPoint), ..Default::default() };
        let Ok(mut dense) = Gpu::with_options(opts) else { return };
        let Ok(mut lazy) = Gpu::with_options(opts) else { return };
        dense.disable_lazy_adam = true;
        lazy.disable_lazy_adam = false;
        let (w, h) = (160u32, 90u32);
        let (mut g, cam0) = scene(12_000, w, h, 101);
        let mut rng = fastrand::Rng::with_seed(102);
        for i in 0..g.len() {
            for k in 0..3 {
                g.means[i][k] *= 20.0;
                g.log_scales[i][k] += 2.0f32.ln();
            }
            if i % 7 == 0 {
                g.opacity_logits[i] = -5.6 + rng.f32() * 0.4;
            }
        }
        let mut cam1 = cam0;
        cam1.t[0] -= 30.0;
        let mut cam2 = cam0;
        cam2.t[0] += 30.0;
        let mut cam3 = cam0;
        cam3.t[2] += 40.0;
        let cams = [cam0, cam1, cam2, cam3];
        let target: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
        let mask = vec![1.0f32; (w * h) as usize];
        let px = (w * h) as f32;
        let color = || Target::Color { rgba: &target, scene_pixels: px, weight: 1.0, ssim: 0.2, robust: 0.0 };
        for gpu in [&mut dense, &mut lazy] {
            gpu.set_mask(w, h, &mask).expect("mask");
            gpu.upload(&g);
            // Cross the 4096 -> 8192 schedule growth boundary mid-span.
            gpu.step = 4070;
        }
        for s in 0..36u32 {
            let decay = 0.995f32.powi(s as i32);
            let lr = LearningRates {
                means: 1.6e-4 * 116.0 * decay,
                log_scales: 0.005,
                rotations: 0.001,
                opacity: 0.05,
                colors: 0.0025,
            };
            if s == 20 {
                for gpu in [&mut dense, &mut lazy] {
                    gpu.render(&cam0, [0.0; 3]).expect("render flush");
                }
            }
            let cam = &cams[(s as usize / 12) % cams.len()];
            for gpu in [&mut dense, &mut lazy] {
                gpu.step(cam, [0.0; 3], color(), Some(lr)).expect("step");
            }
        }
        let d_img = crate::train::render(&mut dense, &cam0, [0.1, 0.2, 0.3]).expect("dense render");
        let l_img = crate::train::render(&mut lazy, &cam0, [0.1, 0.2, 0.3]).expect("lazy render");
        let mse: f64 = d_img.iter().zip(&l_img).flat_map(|(a, b)| (0..3).map(move |c| (a[c] as f64 - b[c] as f64).powi(2))).sum::<f64>() / (3 * d_img.len()) as f64;
        let psnr = 10.0 * (1.0 / mse.max(1e-12)).log10();
        let (dp, _, _, _) = dense.download().expect("dense dl");
        let (lp, _, _, _) = lazy.download().expect("lazy dl");
        let (da, la) = (dp.pack(), lp.pack());
        let mean_diff: f64 = da.iter().zip(&la).map(|(a, b)| (*a as f64 - *b as f64).abs()).sum::<f64>() / da.len() as f64;
        eprintln!("large-extent lazy vs dense: render PSNR {psnr:.2} dB, mean param diff {mean_diff:.3e}");
        assert!(psnr > 55.0, "large-extent lazy diverged: render PSNR {psnr:.2} dB");
        assert!(mean_diff < 5e-4, "large-extent lazy mean param diff {mean_diff:.3e}");
    }

    /// Exact 1-step projection parity: 2-stage project_cull + project_split must never miss or differ from
    /// project.wgsl (`guards = false`, `cull = false`) on a single Gaussian across large extent and extreme scales.
    #[test]
    fn project_cull_matches_full_project_without_false_culls() {
        let opts = DeviceOptions { sums: Some(GradientSums::FixedPoint), ..Default::default() };
        let Ok(full) = Gpu::with_options(opts) else { return };
        let Ok(mut cull) = Gpu::with_options(opts) else { return };
        let (w, h) = (320u32, 180u32);
        let (mut g, cam) = scene(20_000, w, h, 202);
        let mut rng = fastrand::Rng::with_seed(203);
        for i in 0..g.len() {
            for k in 0..3 {
                g.means[i][k] *= 25.0;
                g.log_scales[i][k] += rng.f32() * 4.0 - 1.0;
            }
            if i % 5 == 0 {
                g.opacity_logits[i] = -5.6 + rng.f32() * 0.5;
            }
        }
        let mask = vec![1.0f32; (w * h) as usize];
        cull.set_mask(w, h, &mask).expect("mask");
        cull.upload(&g);
        let mut viewer = Gpu::renderer(full.device.clone(), full.queue.clone());
        viewer.guards = false;
        viewer.cull = false;
        viewer.upload(&g);
        viewer.render(&cam, [0.1, 0.2, 0.3]).expect("viewer render");
        cull.render(&cam, [0.1, 0.2, 0.3]).expect("cull render");
        let v_img = viewer.read_image().expect("v_img");
        let c_img = cull.read_image().expect("c_img");
        let max_px = v_img.iter().zip(&c_img).flat_map(|(a, b)| (0..3).map(move |k| (a[k] - b[k]).abs())).fold(0.0f32, f32::max);
        let v_cnt: Vec<u32> = viewer.read(&viewer.splats.as_ref().unwrap().counts, g.len()).expect("v_cnt");
        let c_cnt: Vec<u32> = cull.read(&cull.splats.as_ref().unwrap().counts, g.len()).expect("c_cnt");
        let diffs = v_cnt.iter().zip(&c_cnt).filter(|(a, b)| a != b).count();
        assert_eq!(diffs, 0, "project_cull disagreed with project.wgsl on {diffs} Gaussians");
        assert!(max_px < 1e-4, "rendered image differed: {max_px}");
    }

    /// A colour step walks no pixel its mask or its keyframe leaves out, and its loss skips the tiles without a scene pixel:
    /// the loss's gradient is the same to the bit as when every pixel is walked, whatever the step before left behind.
    #[test]
    fn a_step_trains_the_same_without_walking_masked_pixels() {
        let Some(mut whole) = devices().into_iter().next() else { return };
        let Some(mut spared) = devices().into_iter().next() else { return };
        whole.forward_whole = true;
        let (w, h) = (200u32, 120u32);
        let (g, cam) = scene(4000, w, h, 311);
        let mut rng = fastrand::Rng::with_seed(312);
        // Whole tiles masked (a strip below, a column), and an edge through the middle of others; a square the keyframe leaves
        // out, as a wearer's.
        let mask: Vec<f32> = (0..w * h).map(|p| if p / w >= 75 || (32..64).contains(&(p % w)) || p % w == 100 { 0.0 } else { 1.0 }).collect();
        let target: Vec<u32> = (0..w * h).map(|p| rng.u32(..) & 0xff_ffff | if (112..150).contains(&(p % w)) && (16..50).contains(&(p / w)) { 0 } else { 0xff00_0000 }).collect();
        let open: Vec<u32> = target.iter().map(|t| t | 0xff00_0000).collect();
        for gpu in [&mut whole, &mut spared] {
            gpu.nested_forward = true;
            gpu.upload(&g);
        }
        for (tile8, ssim, robust) in [(false, 0.2, 0.0), (true, 0.2, 0.0), (false, 0.2, 0.3), (false, 0.0, 0.0)] {
            let mut left = Vec::new();
            for gpu in [&mut whole, &mut spared] {
                gpu.tile8_all = tile8;
                // A step over every pixel first: what it leaves in the loss's buffers must not reach the masked one.
                gpu.set_mask(w, h, &vec![1.0; (w * h) as usize]).expect("mask");
                gpu.step(&cam, [0.2; 3], Target::Color { rgba: &open, scene_pixels: 1e4, weight: 1.0, ssim, robust }, None).expect("open step");
                gpu.set_mask(w, h, &mask).expect("mask");
                gpu.step(&cam, [0.2; 3], Target::Color { rgba: &target, scene_pixels: 1e4, weight: 1.0, ssim, robust }, None).expect("masked step");
                left.push((gpu.read_d_pixel().expect("gradient"), gpu.read_grads().expect("gradients")));
                if !gpu.forward_whole {
                    // Whichever kernel ran (Apple's for plain steps on tiles of 16): a masked pixel blended nothing.
                    let state = gpu.read::<[u32; 2]>(&gpu.image.as_ref().expect("image").out_state, mask.len()).expect("state");
                    assert!(state.iter().zip(&mask).all(|(s, m)| *m > 0.0 || f32::from_bits(s[0]) == 1.0), "tiles of 8 {tile8}, ssim {ssim}: a masked pixel was walked");
                    assert!(state.iter().zip(&mask).any(|(s, m)| *m > 0.0 && f32::from_bits(s[0]) < 0.9));
                }
            }
            let (a, b) = (&left[0], &left[1]);
            assert!(a.0.iter().flatten().zip(b.0.iter().flatten()).all(|(a, b)| a == b), "tiles of 8 {tile8}, ssim {ssim}, robust {robust}");
            let trained = a.0.iter().enumerate().filter(|(p, d)| {
                let out = mask[*p] == 0.0 || target[*p] >> 24 == 0;
                assert!(!out || **d == [0.0; 4], "pixel {p} left out has a gradient");
                **d != [0.0; 4]
            });
            assert!(trained.count() > 3000);
            // Sums of floats in the order the threads came: the same but for their last bits.
            let most = a.1.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(most > 0.0 && a.1.iter().zip(&b.1).all(|(a, b)| (a - b).abs() <= 1e-5 * most), "tiles of 8 {tile8}, ssim {ssim}, robust {robust}");
        }
    }

    /// Nested colour forward (`MIN_POWER` gate), depth-only forward (`forward_nested_depth`, using `load_depth` &
    /// skipping RGB/sky_composite), and dirty-block indirect `sky_adam_dirty` must match flat forward + full
    /// `sky_adam` across colour, depth, occluded, and zero-lr steps (including exact `sky_trained` parity).
    #[test]
    fn fused_forward_and_dirty_sky_match_reference() {
        let opts = DeviceOptions { sums: Some(GradientSums::FixedPoint), ..Default::default() };
        let Ok(mut flat) = Gpu::with_options(opts) else { return };
        let Ok(mut fused) = Gpu::with_options(opts) else { return };
        flat.nested_forward = false;
        flat.disable_dirty_sky = true;
        fused.nested_forward = true;
        let (w, h) = (160u32, 90u32);
        let (g, cam) = scene(3000, w, h, 303);
        let bg = [0.1, 0.2, 0.3];
        let mut rng = fastrand::Rng::with_seed(304);
        let target: Vec<u32> = (0..w * h).map(|_| rng.u32(..) | 0xff00_0000).collect();
        let mask = vec![1.0f32; (w * h) as usize];
        let samples: Vec<[f32; 4]> = (0..(w * h) as usize)
            .filter(|k| k % 5 == 0)
            .map(|k| [(k % w as usize) as f32, (k / w as usize) as f32, 1.5 + rng.f32() * 3.0, 1.0])
            .collect();
        let sky_w = 128u32;
        let sky_init: Vec<[f32; 3]> = (0..(sky_w * sky_w / 2) as usize).map(|k| [(k % 17) as f32 / 16.0, 0.3, 0.7]).collect();
        for gpu in [&mut flat, &mut fused] {
            gpu.set_mask(w, h, &mask).expect("mask");
            gpu.set_sky(Some((sky_w, &sky_init))).expect("sky");
            gpu.upload(&g);
        }
        // 1. Colour step (with sky, 16x16 and 8x8 via tile8_all) without Adam: gradients must match flat + sky_composite.
        for tile8 in [false, true] {
            flat.tile8_all = tile8;
            fused.tile8_all = tile8;
            let color = || Target::Color { rgba: &target, scene_pixels: (w * h) as f32, weight: 1.0, ssim: 0.2, robust: 0.0 };
            flat.step(&cam, bg, color(), None).expect("flat color");
            fused.step(&cam, bg, color(), None).expect("fused color");
            let fg = flat.read_grads().expect("fg");
            let ng = fused.read_grads().expect("ng");
            let max_g = fg.iter().zip(&ng).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            let scale = fg.iter().map(|v| v.abs()).fold(0.0f32, f32::max).max(1e-6);
            assert!(max_g / scale < 1e-5, "tile8={tile8}: fused colour forward grads differed: max={max_g} scale={scale}");
        }
        // 2. Depth step (8x8): forward_nested_depth must match flat forward bit-for-bit on gradients.
        flat.tile8_all = false;
        fused.tile8_all = false;
        flat.step(&cam, bg, Target::Depth { samples: &samples, weight: 0.3 }, None).expect("flat depth");
        fused.step(&cam, bg, Target::Depth { samples: &samples, weight: 0.3 }, None).expect("fused depth");
        let fd = flat.read_grads().expect("fd");
        let nd = fused.read_grads().expect("nd");
        let max_d = fd.iter().zip(&nd).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(max_d < 1e-6, "fused depth forward grads differed: max={max_d}");

        // 3. Sky learning over multiple steps (incl. pipelined single_pass, looking down with 0 dirty blocks, and sky_lr = 0).
        let lr = LearningRates { means: 0.0, log_scales: 0.0, rotations: 0.0, opacity: 0.0, colors: 0.0 };
        let look_down = Camera::look([0.0, 2.0, 0.0], [0.0, -5.0, 0.01], [0.0, 0.0, 1.0], 1.0, w, h);
        for s in 0..8u32 {
            let c = if s == 4 { &look_down } else { &cam };
            let slr = if s == 5 { 0.0 } else { 0.02 };
            for gpu in [&mut flat, &mut fused] {
                gpu.sky_lr = slr;
                gpu.step(c, bg, Target::Color { rgba: &target, scene_pixels: (w * h) as f32, weight: 1.0, ssim: 0.0, robust: 0.0 }, Some(lr)).expect("sky step");
            }
        }
        let fs = flat.sky_learning().expect("flat sky").expect("sky");
        let ns = fused.sky_learning().expect("fused sky").expect("sky");
        let max_tex = fs.texels.iter().zip(&ns.texels).flat_map(|(a, b)| (0..3).map(move |k| (a[k] - b[k]).abs())).fold(0.0f32, f32::max);
        assert!(max_tex < 1e-5, "dirty sky adam diverged from flat: max_tex={max_tex}");
        assert_eq!(flat.sky_trained().expect("flat trained"), fused.sky_trained().expect("fused trained"), "sky_trained differed");
        // Verify dirty_bits returned completely to zero after adam_dirty.
        let l = fused.sky.as_ref().unwrap().learning.as_ref().unwrap();
        let blocks = (sky_w * sky_w / 2).div_ceil(256);
        let bits: Vec<u32> = fused.read(&l.dirty_bits, blocks.div_ceil(32) as usize).expect("bits");
        assert!(bits.iter().all(|&b| b == 0), "dirty_bits leaked non-zero bits: {bits:?}");
    }

    /// Resident sub-view addressing (`ResidentView`) for stride-2 sub-grids and cropped portrait tiles matches
    /// CPU-copied `sub_grid` / `tile_target` + `tile_mask` bit-for-bit across all `(ssim, robust)` loss modes.
    #[test]
    fn resident_target_view_matches_cpu_crop_and_stride() {
        // Nested as training runs it: its forward reads the same mask as the loss, at the same place.
        resident_views_match(false);
        resident_views_match(true);
    }

    fn resident_views_match(nested: bool) {
        let Some(mut gpu) = devices().into_iter().next() else { return };
        gpu.nested_forward = nested;
        let (fw, fh) = (128u32, 96u32);
        let (g, full_cam) = scene(1500, fw, fh, 606);
        gpu.upload(&g);
        let mut rng = fastrand::Rng::with_seed(607);
        let full_img: Vec<u32> = (0..(fw * fh) as usize)
            .map(|k| if k % 29 == 0 { rng.u32(..) & 0x00ff_ffff } else { rng.u32(..) | 0xff00_0000 })
            .collect();
        let full_mask: Vec<f32> = (0..(fw * fh) as usize).map(|k| if k % 11 == 0 { 0.0 } else { 1.0 }).collect();
        gpu.set_mask(fw, fh, &full_mask).expect("full mask");
        gpu.set_keyframes(&[full_img.as_slice()]);
        let bg = [0.2, 0.3, 0.4];

        // 1. Stride-2 sub-grid with per-phase step mask (mask_full = false).
        let (stride, ox, oy) = (2u32, 1u32, 1u32);
        let (sw, sh) = ((fw - ox).div_ceil(stride), (fh - oy).div_ceil(stride));
        let mut sub_img = Vec::with_capacity((sw * sh) as usize);
        let mut sub_mask = Vec::with_capacity((sw * sh) as usize);
        for j in 0..sh {
            let row = ((stride * j + oy) * fw) as usize;
            for i in 0..sw {
                let idx = row + (stride * i + ox) as usize;
                sub_img.push(full_img[idx]);
                sub_mask.push(full_mask[idx]);
            }
        }
        let scene_s = sub_mask.iter().filter(|m| **m > 0.5).count() as f32;
        gpu.set_step_mask(10, sw, sh, &sub_mask).expect("stride mask");
        let f = stride as f32;
        let stride_cam = Camera { r: full_cam.r, t: full_cam.t, fx: full_cam.fx / f, fy: full_cam.fy / f, cx: (full_cam.cx - ox as f32) / f, cy: (full_cam.cy - oy as f32) / f, width: sw, height: sh };
        for (ssim, robust) in [(0.0, 0.0), (0.2, 0.0), (0.2, 0.08), (0.0, 0.08)] {
            gpu.step_mask = Some(10);
            gpu.step(&stride_cam, bg, Target::Color { rgba: &sub_img, scene_pixels: scene_s, weight: 1.0, ssim, robust }, None).expect("cpu stride");
            let cpu_dp = gpu.read_d_pixel().expect("cpu dp");
            gpu.step_mask = Some(10);
            gpu.resident_view = Some(ResidentView { index: 0, ox, oy, stride, src_width: fw, src_height: fh, mask_full: false });
            gpu.step(&stride_cam, bg, Target::Color { rgba: &[], scene_pixels: scene_s, weight: 1.0, ssim, robust }, None).expect("res stride");
            let res_dp = gpu.read_d_pixel().expect("res dp");
            assert_eq!(res_dp, cpu_dp, "stride ResidentView differed for ssim={ssim} robust={robust} nested={nested}");
        }

        // 2. Portrait crop with full-frame mask (mask_full = true).
        let (tw, th, pox, poy) = (48u32, 48u32, 17u32, 23u32);
        let mut tile_img = Vec::with_capacity((tw * th) as usize);
        let mut tile_mask = Vec::with_capacity((tw * th) as usize);
        for j in 0..th {
            let row = ((poy + j) * fw + pox) as usize;
            tile_img.extend_from_slice(&full_img[row..row + tw as usize]);
            tile_mask.extend_from_slice(&full_mask[row..row + tw as usize]);
        }
        let scene_p = full_mask.iter().filter(|m| **m > 0.5).count() as f32;
        gpu.set_step_mask(11, tw, th, &tile_mask).expect("tile mask");
        let tile_cam = Camera { r: full_cam.r, t: full_cam.t, fx: full_cam.fx, fy: full_cam.fy, cx: full_cam.cx - pox as f32, cy: full_cam.cy - poy as f32, width: tw, height: th };
        for (ssim, robust) in [(0.0, 0.0), (0.2, 0.0), (0.2, 0.08), (0.0, 0.08)] {
            gpu.step_mask = Some(11);
            gpu.step(&tile_cam, bg, Target::Color { rgba: &tile_img, scene_pixels: scene_p, weight: 1.0, ssim, robust }, None).expect("cpu crop");
            let cpu_dp = gpu.read_d_pixel().expect("cpu dp");
            gpu.resident_view = Some(ResidentView { index: 0, ox: pox, oy: poy, stride: 1, src_width: fw, src_height: fh, mask_full: true });
            gpu.step(&tile_cam, bg, Target::Color { rgba: &[], scene_pixels: scene_p, weight: 1.0, ssim, robust }, None).expect("res crop");
            let res_dp = gpu.read_d_pixel().expect("res dp");
            assert_eq!(res_dp, cpu_dp, "crop ResidentView differed for ssim={ssim} robust={robust} nested={nested}");
        }
    }
}
