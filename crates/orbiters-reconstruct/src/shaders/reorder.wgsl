// Puts a per-Gaussian array in another order (gpu/order.rs): Gaussian i takes the words that were Gaussian order[i]'s.

struct Info {
    // Gaussians, 32-bit words each has in this array.
    n: u32,
    words: u32,
}

@group(0) @binding(0) var<uniform> info: Info;
@group(0) @binding(1) var<storage, read> order: array<u32>;
@group(0) @binding(2) var<storage, read> was: array<u32>;
@group(0) @binding(3) var<storage, read_write> now: array<u32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = gid.x + gid.y * nwg.x * 256u;
    if (i >= info.n) {
        return;
    }
    let source = order[i] * info.words;
    for (var k = 0u; k < info.words; k++) {
        now[i * info.words + k] = was[source + k];
    }
}
