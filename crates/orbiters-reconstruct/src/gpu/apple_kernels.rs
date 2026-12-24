//! Optional kernels for Apple silicon. The Metal backend reports subgroup sizes 4..64
//! and no PCI vendor. Check the actual SIMD width before using a u32 as a ballot.
use super::*;

pub(super) fn candidate(info: &wgpu::AdapterInfo, adapter: &wgpu::Adapter) -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
        && info.backend == wgpu::Backend::Metal
        && info.name.starts_with("Apple ")
        && adapter.features().contains(wgpu::Features::SUBGROUP_BARRIER)
        && adapter.limits().max_compute_workgroup_storage_size >= 28672
}

#[derive(Clone)]
pub(super) struct MaskedRaster {
    mask: wgpu::ComputePipeline,
    forward: wgpu::ComputePipeline,
    pub(super) backward: wgpu::ComputePipeline,
}

impl Gpu {
    // All pipelines in a module must compile. Keep the ordinary kernels on a driver
    // that rejects a shader or cannot fit its workgroup.
    fn optional_pipelines<const N: usize>(&self, code: &str, names: [&str; N]) -> Option<[wgpu::ComputePipeline; N]> {
        let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let invalid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let desc = wgpu::ShaderModuleDescriptor { label: Some(names[0]), source: wgpu::ShaderSource::Wgsl(code.into()) };
        // SAFETY: As in build(), the shaders guard tail loads and initialise their own shared memory.
        let module = unsafe { self.device.create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked()) };
        let pipes = names.map(|name| {
            self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module: &module,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions { zero_initialize_workgroup_memory: false, ..Default::default() },
                cache: None,
            })
        });
        let error = block_on(invalid.pop());
        if let Some(e) = block_on(internal.pop()).or(error) {
            eprintln!("{}: {e}", names[0]);
            return None;
        }
        Some(pipes)
    }

    fn apple_simd32(&self, size: usize) -> bool {
        let code = format!(
            r#"
            @group(0) @binding(0) var<storage, read_write> result: array<u32>;
            @compute @workgroup_size({size})
            fn probe(@builtin(local_invocation_index) i: u32, @builtin(subgroup_size) width: u32,
                     @builtin(subgroup_id) sg: u32, @builtin(subgroup_invocation_id) lane: u32) {{
                let peers = subgroupBallot(lane % 2u == 0u);
                result[i] = select(0u, 32u * sg + lane + 1u, width == 32u && peers.x == 0x55555555u);
            }}
        "#
        );
        let Some([pipe]) = self.optional_pipelines(&code, ["probe"]) else { return false };
        let buf = storage(&self.device, "SIMD lanes", size as u64 * 4);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.dispatch(&mut enc, &pipe, &self.bind(&pipe, &[(0, &buf)]), (1, 1));
        self.queue.submit([enc.finish()]);
        self.read::<u32>(&buf, size).is_ok_and(|mut ids| {
            ids.sort_unstable();
            ids.into_iter().eq(1..=size as u32)
        })
    }

    pub(super) fn enable_apple_kernels(&mut self, sum_lanes: u32) {
        if !self.apple_simd32(256) {
            return;
        }
        let names = ["count_blocks8", "scan_hist_digits", "scan_digits", "scatter_blocks8"];
        if let Some([count, scan_hist_digits, scan_digits, scatter]) = self.optional_pipelines(include_str!("../shaders/sort_apple.wgsl"), names) {
            self.k.training.as_mut().expect("training").sort_train = Some(SortTrain { count, scan_hist_digits, scan_digits, scatter });
        }
        if sum_lanes == 0 && self.apple_simd32(128) {
            let sums = self.k.training.as_ref().expect("training").sums;
            let source = [
                include_str!("../shaders/common.wgsl"),
                include_str!("../shaders/raster.wgsl"),
                sums.sources().0,
                "const SUM10: bool = true; const ADD_LANES: u32 = 0u;",
                include_str!("../shaders/sky_lookup.wgsl"),
                include_str!("../shaders/raster_backward.wgsl"),
                include_str!("../shaders/raster_backward_blocks.wgsl"),
                include_str!("../shaders/raster_apple.wgsl"),
            ]
            .join("\n");
            let names = ["mask_quadrants", "forward_masked", "backward_masked"];
            if let Some([mask, forward, backward]) = self.optional_pipelines(&source, names) {
                self.k.training.as_mut().expect("training").masked = Some(MaskedRaster { mask, forward, backward });
            }
        }
    }

    /// The colour forward of 16x16 tiles; a pixel whose loss mask (`scene`) is 0 blends nothing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn forward_masked(
        &self,
        pass: &mut wgpu::ComputePass<'_>,
        proj: &wgpu::Buffer,
        values: &[wgpu::Buffer; 2],
        ranges: &wgpu::Buffer,
        color: &wgpu::Buffer,
        state: &wgpu::Buffer,
        scene: &wgpu::Buffer,
        tiles: (u32, u32),
    ) {
        let pipes = self.k.training.as_ref().and_then(|t| t.masked.as_ref()).expect("masked raster");
        let mask = self.bind_cached(&pipes.mask, &[(0, &self.frame), (1, proj), (2, &values[0]), (3, ranges), (9, &values[1])]);
        self.dispatch_in(pass, &pipes.mask, &mask, tiles);
        let forward = self.bind_cached(&pipes.forward, &[(0, &self.frame), (1, proj), (2, &values[1]), (3, ranges), (4, color), (5, state), (10, scene)]);
        self.dispatch_in(pass, &pipes.forward, &forward, (2 * tiles.0, tiles.1));
    }
}
