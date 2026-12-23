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

    fn apple_simd32(&self) -> bool {
        let code = r#"
            @group(0) @binding(0) var<storage, read_write> result: array<u32>;
            @compute @workgroup_size(256)
            fn probe(@builtin(local_invocation_index) i: u32, @builtin(subgroup_size) width: u32,
                     @builtin(subgroup_id) sg: u32, @builtin(subgroup_invocation_id) lane: u32) {
                let peers = subgroupBallot(lane % 2u == 0u);
                result[i] = select(0u, 32u * sg + lane + 1u, width == 32u && peers.x == 0x55555555u);
            }
        "#;
        let Some([pipe]) = self.optional_pipelines(code, ["probe"]) else { return false };
        let buf = storage(&self.device, "SIMD lanes", 256 * 4);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.dispatch(&mut enc, &pipe, &self.bind(&pipe, &[(0, &buf)]), (1, 1));
        self.queue.submit([enc.finish()]);
        self.read::<u32>(&buf, 256).is_ok_and(|mut ids| {
            ids.sort_unstable();
            ids.into_iter().eq(1..=256)
        })
    }

    pub(super) fn enable_apple_kernels(&mut self) {
        if !self.apple_simd32() {
            return;
        }
        let names = ["count_blocks8", "scan_hist_digits", "scan_digits", "scatter_blocks8"];
        if let Some([count, scan_hist_digits, scan_digits, scatter]) = self.optional_pipelines(include_str!("../shaders/sort_apple.wgsl"), names) {
            self.k.training.as_mut().expect("training").sort_train = Some(SortTrain { count, scan_hist_digits, scan_digits, scatter });
        }
    }
}
