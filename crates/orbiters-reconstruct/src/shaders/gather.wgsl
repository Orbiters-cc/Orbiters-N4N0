// Copy a strided grid or a face tile to this step's loss buffers, preserving the wearer alpha and mask.
struct Grid {
    size: vec2<u32>,
    start: u32,
    dx: u32,
    dy: u32,
}
@group(0) @binding(0) var<uniform> grid: Grid;
@group(0) @binding(1) var<storage, read> source: array<u32>;
@group(0) @binding(2) var<storage, read> source_mask: array<f32>;
@group(0) @binding(3) var<storage, read_write> rgba: array<u32>;
@group(0) @binding(4) var<storage, read_write> mask: array<f32>;

@compute @workgroup_size(256)
fn gather(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = gid.x + gid.y * nwg.x * 256u;
    if (i < grid.size.x * grid.size.y) {
        let j = grid.start + (i % grid.size.x) * grid.dx + (i / grid.size.x) * grid.dy;
        rgba[i] = source[j];
        mask[i] = source_mask[j];
    }
}
