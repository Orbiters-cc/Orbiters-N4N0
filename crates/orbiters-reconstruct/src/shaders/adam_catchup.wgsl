// Exact zero-gradient Adam catch-up shared by `project_split_lazy` and `adam_flush` (after common.wgsl).
// Stores each Gaussian's last-updated step in the unused 32-bit padding `m1[4*i + 3].y` (slots 14 and 15 have
// lr = 0 and are never parameters), costing zero extra VRAM. Replays the exact dense zero-gradient Adam step
// including per-step bfloat16 stochastic rounding with identical hash seeds `(i * 8) ^ hash(step)` so unseen
// Gaussians stay bit-for-bit identical to dense Adam when they become visible or on flush, reading only
// 32 bytes/step of precomputed learning rates and bias-correction factors from `adam_sched`.

struct LazyInfo {
    // base_step (stored tag 0 means base_step), target_step, unused, count (used by adam_flush).
    steps: vec4<u32>,
    // beta1, beta2, eps, unused.
    beta: vec4<f32>,
    // Exact Cauchy-Schwarz pre-catchup bounds: pos_pad (m), dead_logit, scale_mult2, unused.
    margin: vec4<f32>,
}

fn lazy_hash(x: u32) -> u32 {
    let state = x * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn lazy_expand_moment(p: vec2<u32>) -> vec4<f32> {
    return bitcast<vec4<f32>>(vec4<u32>(p.x << 16u, p.x & 0xffff0000u, p.y << 16u, p.y & 0xffff0000u));
}

fn lazy_pack_moment(value: vec4<f32>, seed: u32) -> vec2<u32> {
    let a = lazy_hash(seed);
    let b = lazy_hash(seed ^ 0x9e3779b9u);
    let r = vec4<u32>(a & 65535u, a >> 16u, b & 65535u, b >> 16u);
    let bits = bitcast<vec4<u32>>(value) + r;
    return (bits.xz >> vec2<u32>(16u)) | (bits.yw & vec2<u32>(0xffff0000u));
}

fn step_zero4(p: vec4<f32>, m: vec4<f32>, v: vec4<f32>, lr: vec4<f32>, c1: f32, c2: f32, eps: f32) -> vec4<f32> {
    return p - lr * (m / c1) / (sqrt(v / c2) + eps);
}
