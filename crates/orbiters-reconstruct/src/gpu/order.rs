//! The order of the Gaussians in memory. A step reads and writes them by index, and those one view shows lie together in
//! space: along a curve that keeps neighbours in space neighbours in memory they share cache lines, in any other order each
//! is a line of its own (a relocated Gaussian lands in whichever slot was free, far from where it now is).
use super::*;
use rayon::prelude::*;

/// The indices of `means` along a Morton curve (65,536 cells a side of the cube that holds all but the outermost
/// hundredth each way; what lies outside, as the sky shell, counts to the outer cells). Equal cells keep their order.
pub(super) fn along_curve(means: &[[f32; 3]]) -> Vec<u32> {
    let bounds: [(f32, f32); 3] = std::array::from_fn(|a| {
        let mut v: Vec<f32> = means.iter().map(|m| m[a]).filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return (0.0, 0.0);
        }
        let cut = v.len() / 100;
        let last = v.len() - 1;
        let low = *v.select_nth_unstable_by(cut, f32::total_cmp).1;
        (low, *v.select_nth_unstable_by(last - cut, f32::total_cmp).1)
    });
    let side = bounds.iter().fold(1e-6f32, |s, (low, high)| s.max(high - low));
    let spread = |x: u32| {
        let mut x = u64::from(x);
        for (shift, keep) in [(16, 0x0000_ff00_00ff_u64), (8, 0x00f0_0f00_f00f), (4, 0x0c30_c30c_30c3), (2, 0x2492_4924_9249)] {
            x = (x | x << shift) & keep;
        }
        x
    };
    // As cast, a coordinate that is no number is 0.
    let cell = |m: &[f32; 3], a: usize| spread(((m[a] - bounds[a].0) / side * 65535.0).clamp(0.0, 65535.0) as u32);
    let mut keyed: Vec<(u64, u32)> = means.par_iter().enumerate().map(|(i, m)| (cell(m, 0) | cell(m, 1) << 1 | cell(m, 2) << 2, i as u32)).collect();
    keyed.par_sort_unstable();
    keyed.into_iter().map(|(_, i)| i).collect()
}

impl Gpu {
    /// Orders the set by place: only its order changes. No relocation may be on its way, whose plan names Gaussians by
    /// index. It waits for the steps in flight.
    pub fn order_by_place(&mut self) -> anyhow::Result<()> {
        self.flush_adam();
        let s = self.splats.as_ref().with_context(|| tr("no Gaussians"))?;
        let params = self.read::<f32>(&s.params, self.count * PACKED)?;
        let means: Vec<[f32; 3]> = params.as_chunks::<PACKED>().0.iter().map(|p| [p[0], p[1], p[2]]).collect();
        self.reorder(&along_curve(&means))
    }

    /// Gaussian i becomes the one that was `order[i]`, with all the device keeps of it between two steps.
    pub(super) fn reorder(&mut self, order: &[u32]) -> anyhow::Result<()> {
        anyhow::ensure!(order.len() == self.count, "an order of {} for {} Gaussians", order.len(), self.count); // i18n: not shown (a slip in this crate)
        self.caught(|gpu| {
            gpu.flush_adam();
            let n = order.len();
            let pipe = &gpu.training()?.reorder;
            let s = gpu.splats.as_ref().with_context(|| tr("no Gaussians"))?;
            let list = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("order"), contents: bytemuck::cast_slice(order), usage: wgpu::BufferUsages::STORAGE });
            let was = storage(&gpu.device, "reordered", (n * PACKED * 4) as u64);
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            // The rest of the buffers (projection, counts, sums) each step writes before it reads.
            for (buffer, words) in [(&s.params, PACKED), (&s.m1, PACKED / 2), (&s.m2, PACKED / 2), (&s.stats, 8), (&s.filter, 1)] {
                enc.copy_buffer_to_buffer(buffer, 0, &was, 0, (n * words * 4) as u64);
                let info = gpu.uniform(&[n as u32, words as u32, 0, 0]);
                let bind = gpu.bind(pipe, &[(0, &info), (1, &list), (2, &was), (3, buffer)]);
                gpu.dispatch(&mut enc, pipe, &bind, groups(n));
            }
            gpu.queue.submit([enc.finish()]);
            Ok(())
        })
    }
}
