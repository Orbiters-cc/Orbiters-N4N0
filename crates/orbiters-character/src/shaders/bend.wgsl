// One blend shape at a weight, written into the avatar's own corners: 56 bytes each, the place first, the normal from the 16th.
struct Corner {
    at: vec3<f32>,
    corner: u32,
    by: vec3<f32>,
    a: f32,
    normal: vec3<f32>,
    b: f32,
    turn: vec3<f32>,
    c: f32,
}
@group(0) @binding(0) var<uniform> weight: vec4<f32>;
@group(0) @binding(1) var<storage, read> corners: array<Corner>;
@group(0) @binding(2) var<storage, read_write> all: array<u32>;

fn half(x: f32) -> u32 {
    return bitcast<u32>(i32(round(clamp(x, -1.0, 1.0) * 32767.0))) & 0xffffu;
}

@compute @workgroup_size(64)
fn bend(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= arrayLength(&corners)) {
        return;
    }
    let c = corners[id.x];
    let at = c.at + c.by * weight.x;
    let turned = c.normal + c.turn * weight.x;
    let long = length(turned);
    let n = select(vec3<f32>(0.0, 1.0, 0.0), turned / max(long, 1e-12), long > 1e-12);
    let to = c.corner * 14u;
    all[to] = bitcast<u32>(at.x);
    all[to + 1u] = bitcast<u32>(at.y);
    all[to + 2u] = bitcast<u32>(at.z);
    all[to + 4u] = half(n.x) | (half(n.y) << 16u);
    all[to + 5u] = half(n.z);
}
