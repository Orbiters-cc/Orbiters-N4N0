// A training step's projection backward fused with dense Adam (after common.wgsl, a sums_read_*.wgsl variant and
// param_grads.wgsl): every Gaussian takes its Adam step here, one the step shows with its parameter gradients, one it
// does not with none (its moments decay and its momentum moves it, as dense Adam does), so the gradients never cross
// memory: 0.83 ms against 1.09 for the projection backward and Adam apart on VRChat Home's 823k splats. One rate a slot
// of the 16-float layout (padding slots 0: the sky flag, and slot 15, the step its moments last restarted at, from which
// its bias correction counts).

struct AdamInfo {
    lr: array<vec4<f32>, 4>,
    // β1, β2, ε, the SGLD noise's scale (crate::train::Settings::noise × the position learning rate; 0: none).
    beta: vec4<f32>,
    // Floats in the set, this step (bias correction), gates (bit 0: the noise spares the Gaussians anchored on measured
    // depth; bit 1: the noise only for the Gaussians this step shows; bit 2: colours stay within 0–1,
    // crate::gpu::Gpu::clamp_colors), the noise's seed.
    n: vec4<u32>,
}

// A Gaussian sits on the measured surface where depth steps see it: α·T-weighted, its centre within this share of the
// measured depth (crate::train::ANCHORED, stats[2i + 1] of param_grads.wgsl).
const ANCHORED: f32 = 0.02;

fn hash(x: u32) -> u32 {
    // PCG's output permutation of an LCG step.
    let state = x * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// Three standard normals for Gaussian i at this step (Box–Muller on four hashed uniforms).
fn normals(i: u32) -> vec3<f32> {
    var h = hash(i ^ hash(adam.n.y ^ hash(adam.n.w)));
    var u: vec4<f32>;
    for (var k = 0u; k < 4u; k++) {
        h = hash(h);
        u[k] = (f32(h >> 8u) + 0.5) / 16777216.0;
    }
    let r0 = sqrt(-2.0 * log(u.x));
    let r1 = sqrt(-2.0 * log(u.z));
    return vec3<f32>(r0 * cos(6.283185307 * u.y), r0 * sin(6.283185307 * u.y), r1 * cos(6.283185307 * u.w));
}

fn rotate_by(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let u = q.yzw;
    return v + 2.0 * cross(u, cross(u, v) + q.x * v);
}

// 3DGS-MCMC's exploration term (Kheradmand et al. 2024, eq. 7 as gsplat implements it): Σ·η × the scale × a gate that
// opens only for nearly transparent Gaussians, σ(100·((1 − opacity) − 0.995)): one at opacity 0.005 has half the
// noise, one at 0.05 a hundredth, an opaque one none.
fn sgld(i: u32, log_scale: vec3<f32>, q: vec4<f32>, opacity_logit: f32) -> vec3<f32> {
    let op = sigmoid(opacity_logit);
    let gate = 1.0 / (1.0 + exp(-100.0 * ((1.0 - op) - 0.995)));
    if (gate < 1e-6) {
        return vec3<f32>(0.0);
    }
    if ((adam.n.z & 1u) != 0u) {
        let sd = stats[2u * i + 1u];
        if (sd.y > 0.0 && sd.x < ANCHORED * sd.y) {
            return vec3<f32>(0.0);
        }
    }
    let qn = q / max(length(q), 1e-12);
    let s2 = exp(2.0 * log_scale);
    // Σ η = R S² Rᵀ η.
    let local = rotate_by(vec4<f32>(qn.x, -qn.yzw), normals(i));
    return rotate_by(qn, s2 * local) * gate * adam.beta.w;
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read_write> params4: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> proj: array<f32>;
@group(0) @binding(4) var<storage, read> filter3d: array<f32>;
@group(0) @binding(5) var<storage, read_write> stats: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> m1: array<vec2<u32>>;
@group(0) @binding(7) var<storage, read_write> m2: array<vec2<u32>>;
@group(0) @binding(8) var<uniform> adam: AdamInfo;
// Compact visible list for main_lazy, and schedule + LazyInfo for adam_flush (after adam_catchup.wgsl).
@group(0) @binding(9) var<storage, read> visible_ids: array<u32>;
@group(0) @binding(10) var<storage, read> vis_meta: array<u32>;
@group(0) @binding(11) var<storage, read> adam_sched: array<vec4<f32>>;
@group(0) @binding(12) var<uniform> lazy_info: LazyInfo;
@group(0) @binding(13) var<storage, read> counts: array<u32>;

// Keep the full exponent for tiny second moments. Stochastic rounding lets a 0.999 decay
// survive quantisation even when it changes the value by less than one bfloat16 step.
fn expand_moment(p: vec2<u32>) -> vec4<f32> {
    return bitcast<vec4<f32>>(vec4<u32>(p.x << 16u, p.x & 0xffff0000u, p.y << 16u, p.y & 0xffff0000u));
}

fn pack_moment(value: vec4<f32>, seed: u32) -> vec2<u32> {
    let a = hash(seed);
    let b = hash(seed ^ 0x9e3779b9u);
    let r = vec4<u32>(a & 65535u, a >> 16u, b & 65535u, b >> 16u);
    let bits = bitcast<vec4<u32>>(value) + r;
    return (bits.xz >> vec2<u32>(16u)) | (bits.yw & vec2<u32>(0xffff0000u));
}

struct Slots {
    p: vec4<f32>,
    m: vec4<f32>,
    v: vec4<f32>,
}

// Adam on four slots: moments m and v, gradient g, rates lr, bias corrections c1 and c2. A gradient that is no number
// (from the bits: WGSL may assume there are none) leaves its slot as it was.
fn adam4(p: vec4<f32>, m: vec4<f32>, v: vec4<f32>, g: vec4<f32>, lr: vec4<f32>, c1: f32, c2: f32) -> Slots {
    let b1 = adam.beta.x;
    let b2 = adam.beta.y;
    let ok = (bitcast<vec4<u32>>(g) & vec4<u32>(0x7f800000u)) != vec4<u32>(0x7f800000u);
    let m_new = b1 * m + (1.0 - b1) * g;
    let v_new = b2 * v + (1.0 - b2) * g * g;
    let p_new = p - lr * (m_new / c1) / (sqrt(v_new / c2) + adam.beta.z);
    var out: Slots;
    out.p = select(p, p_new, ok);
    out.m = select(m, m_new, ok);
    out.v = select(v, v_new, ok);
    return out;
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = flat_index(gid, nwg);
    if (i >= frame.counts.x) {
        return;
    }
    let o = 4u * i;
    let p0 = params4[o];
    let p1 = params4[o + 1u];
    let p2 = params4[o + 2u];
    let p3 = params4[o + 3u];
    // Gradients in the parameters' layout (slots 14 and 15 have no rate and move nothing).
    var g0 = vec4<f32>(0.0);
    var g1 = vec4<f32>(0.0);
    var g2 = vec4<f32>(0.0);
    var g3 = vec4<f32>(0.0);
    let visible = counts[i] != 0u;
    if (visible) {
        let g = param_grads(i, p0.xyz, vec3<f32>(p0.w, p1.x, p1.y), vec4<f32>(p1.z, p1.w, p2.x, p2.y), p2.z, filter3d[i]);
        g0 = vec4<f32>(g.mean, g.scale.x);
        g1 = vec4<f32>(g.scale.y, g.scale.z, g.rotation.x, g.rotation.y);
        g2 = vec4<f32>(g.rotation.z, g.rotation.w, g.opacity, g.color.x);
        g3 = vec4<f32>(g.color.y, g.color.z, 0.0, 0.0);
    } else if (frame.counts.w != 0u) {
        // The regularisers on every Gaussian (crate::train::Settings::regularise_unseen), as project_backward.wgsl.
        let op = sigmoid(p2.z);
        let s = exp(vec3<f32>(p0.w, p1.x, p1.y));
        g0.w = frame.reg.y * s.x;
        g1.x = frame.reg.y * s.y;
        g1.y = frame.reg.y * s.z;
        g2.z = frame.reg.x * op * (1.0 - op);
    }
    let te = max(f32(adam.n.y) - p3.w, 1.0);
    let c1 = 1.0 - pow(adam.beta.x, te);
    let c2 = 1.0 - pow(adam.beta.y, te);
    var s0 = adam4(p0, expand_moment(m1[o]), expand_moment(m2[o]), g0, adam.lr[0], c1, c2);
    // The sky shell (its flag in slot 14) stays where it is; with gate bit 1, so does what this step does not show.
    let shown = visible || (adam.n.z & 2u) == 0u;
    if (adam.beta.w > 0.0 && p3.z < 0.5 && shown) {
        s0.p = vec4<f32>(s0.p.xyz + sgld(i, vec3<f32>(p0.w, p1.x, p1.y), vec4<f32>(p1.z, p1.w, p2.x, p2.y), p2.z), s0.p.w);
    }
    let s1 = adam4(p1, expand_moment(m1[o + 1u]), expand_moment(m2[o + 1u]), g1, adam.lr[1], c1, c2);
    let s2 = adam4(p2, expand_moment(m1[o + 2u]), expand_moment(m2[o + 2u]), g2, adam.lr[2], c1, c2);
    let s3 = adam4(p3, expand_moment(m1[o + 3u]), expand_moment(m2[o + 3u]), g3, adam.lr[3], c1, c2);
    var q2 = s2.p;
    var q3 = s3.p;
    if ((adam.n.z & 4u) != 0u) {
        q2.w = clamp(q2.w, 0.0, 1.0);
        q3 = vec4<f32>(clamp(q3.xy, vec2<f32>(0.0), vec2<f32>(1.0)), q3.zw);
    }
    params4[o] = s0.p;
    params4[o + 1u] = s1.p;
    params4[o + 2u] = q2;
    // The sky flag and the restart step are no parameters: kept as they were.
    params4[o + 3u] = vec4<f32>(q3.xy, p3.zw);
    let seed = (i * 8u) ^ hash(adam.n.y);
    m1[o] = pack_moment(s0.m, seed ^ 0u);
    m1[o + 1u] = pack_moment(s1.m, seed ^ 1u);
    m1[o + 2u] = pack_moment(s2.m, seed ^ 2u);
    m1[o + 3u] = pack_moment(vec4<f32>(s3.m.xy, 0.0, 0.0), seed ^ 3u);
    m2[o] = pack_moment(s0.v, seed ^ 4u);
    m2[o + 1u] = pack_moment(s1.v, seed ^ 5u);
    m2[o + 2u] = pack_moment(s2.v, seed ^ 6u);
    m2[o + 3u] = pack_moment(vec4<f32>(s3.v.xy, 0.0, 0.0), seed ^ 7u);
}

// Indirect visible-only projection backward + Adam step: dispatches only over visible_ids[0..vis_meta[0]].
// Surviving Gaussians were already caught up to step - 1 in project_split_lazy, so this takes step `adam.n.y`
// and tags m1[o + 3].y = adam.n.y. Used when !regularise_unseen && !clamp_colors && (noise == 0 || noise_visible).
@compute @workgroup_size(256)
fn main_lazy(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = counted_index(gid);
    if (k >= vis_meta[0]) {
        return;
    }
    let i = visible_ids[k];
    if (proj[i * PROJ + 15u] == 0.0) {
        return;
    }
    let o = 4u * i;
    let p0 = params4[o];
    let p1 = params4[o + 1u];
    let p2 = params4[o + 2u];
    let p3 = params4[o + 3u];
    let g = param_grads(i, p0.xyz, vec3<f32>(p0.w, p1.x, p1.y), vec4<f32>(p1.z, p1.w, p2.x, p2.y), p2.z, filter3d[i]);
    let g0 = vec4<f32>(g.mean, g.scale.x);
    let g1 = vec4<f32>(g.scale.y, g.scale.z, g.rotation.x, g.rotation.y);
    let g2 = vec4<f32>(g.rotation.z, g.rotation.w, g.opacity, g.color.x);
    let g3 = vec4<f32>(g.color.y, g.color.z, 0.0, 0.0);
    let te = max(f32(adam.n.y) - p3.w, 1.0);
    let c1 = 1.0 - pow(adam.beta.x, te);
    let c2 = 1.0 - pow(adam.beta.y, te);
    var s0 = adam4(p0, expand_moment(m1[o]), expand_moment(m2[o]), g0, adam.lr[0], c1, c2);
    if (adam.beta.w > 0.0 && p3.z < 0.5) {
        s0.p = vec4<f32>(s0.p.xyz + sgld(i, vec3<f32>(p0.w, p1.x, p1.y), vec4<f32>(p1.z, p1.w, p2.x, p2.y), p2.z), s0.p.w);
    }
    let s1 = adam4(p1, expand_moment(m1[o + 1u]), expand_moment(m2[o + 1u]), g1, adam.lr[1], c1, c2);
    let s2 = adam4(p2, expand_moment(m1[o + 2u]), expand_moment(m2[o + 2u]), g2, adam.lr[2], c1, c2);
    // Mask off the step tag in m1[o + 3].y before expanding slots 12-13.
    let s3 = adam4(p3, expand_moment(vec2<u32>(m1[o + 3u].x, 0u)), expand_moment(m2[o + 3u]), g3, adam.lr[3], c1, c2);
    params4[o] = s0.p;
    params4[o + 1u] = s1.p;
    params4[o + 2u] = s2.p;
    params4[o + 3u] = vec4<f32>(s3.p.xy, p3.zw);
    let seed = (i * 8u) ^ hash(adam.n.y);
    m1[o] = pack_moment(s0.m, seed ^ 0u);
    m1[o + 1u] = pack_moment(s1.m, seed ^ 1u);
    m1[o + 2u] = pack_moment(s2.m, seed ^ 2u);
    m1[o + 3u] = vec2<u32>(pack_moment(vec4<f32>(s3.m.xy, 0.0, 0.0), seed ^ 3u).x, adam.n.y);
    m2[o] = pack_moment(s0.v, seed ^ 4u);
    m2[o + 1u] = pack_moment(s1.v, seed ^ 5u);
    m2[o + 2u] = pack_moment(s2.v, seed ^ 6u);
    m2[o + 3u] = pack_moment(vec4<f32>(s3.v.xy, 0.0, 0.0), seed ^ 7u);
}

// Catches up every Gaussian from its last-updated step to lazy_info.meta.y and clears all m1[o + 3].y tags to 0,
// leaving params, m1, m2 identical to dense Adam before readbacks, checkpoints, relocation, renders, or dense steps.
@compute @workgroup_size(256)
fn adam_flush(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = flat_index(gid, nwg);
    if (i >= lazy_info.steps.w) {
        return;
    }
    let o = 4u * i;
    let m1_3 = m1[o + 3u];
    let t0 = select(m1_3.y, lazy_info.steps.x, m1_3.y == 0u);
    let t1 = lazy_info.steps.y;
    if (t0 >= t1) {
        if (m1_3.y != 0u) {
            m1[o + 3u] = vec2<u32>(m1_3.x, 0u);
        }
        return;
    }
    var mv0 = lazy_expand_moment(m1[o]);
    var mv1 = lazy_expand_moment(m1[o + 1u]);
    var mv2 = lazy_expand_moment(m1[o + 2u]);
    var mv3 = vec4<f32>(lazy_expand_moment(vec2<u32>(m1_3.x, 0u)).xy, 0.0, 0.0);
    var vv0 = lazy_expand_moment(m2[o]);
    var vv1 = lazy_expand_moment(m2[o + 1u]);
    var vv2 = lazy_expand_moment(m2[o + 2u]);
    var vv3 = vec4<f32>(lazy_expand_moment(m2[o + 3u]).xy, 0.0, 0.0);
    let any_v = any(vv0 > vec4<f32>(0.0)) || any(vv1 > vec4<f32>(0.0)) || any(vv2 > vec4<f32>(0.0)) || vv3.x > 0.0 || vv3.y > 0.0;
    let any_m = any(mv0 != vec4<f32>(0.0)) || any(mv1 != vec4<f32>(0.0)) || any(mv2 != vec4<f32>(0.0)) || mv3.x != 0.0 || mv3.y != 0.0;
    if (!any_v && !any_m) {
        if (m1_3.y != 0u) {
            m1[o + 3u] = vec2<u32>(m1_3.x, 0u);
        }
        return;
    }
    var p0 = params4[o];
    var p1 = params4[o + 1u];
    var p2 = params4[o + 2u];
    var p3 = params4[o + 3u];
    let b1 = lazy_info.beta.x;
    let b2 = lazy_info.beta.y;
    let eps = lazy_info.beta.z;
    var pm1_0 = vec2<u32>(0u);
    var pm1_1 = vec2<u32>(0u);
    var pm1_2 = vec2<u32>(0u);
    var pm1_3x = 0u;
    var pm2_0 = vec2<u32>(0u);
    var pm2_1 = vec2<u32>(0u);
    var pm2_2 = vec2<u32>(0u);
    var pm2_3 = vec2<u32>(0u);
    for (var k = t0 + 1u; k <= t1; k++) {
        mv0 *= b1;
        mv1 *= b1;
        mv2 *= b1;
        mv3 *= b1;
        vv0 *= b2;
        vv1 *= b2;
        vv2 *= b2;
        vv3 *= b2;
        let r0 = adam_sched[2u * k];
        let r1 = adam_sched[2u * k + 1u];
        var c1 = r1.y;
        var c2 = r1.z;
        if (p3.w > 0.0) {
            let te = max(f32(k) - p3.w, 1.0);
            c1 = 1.0 - pow(b1, te);
            c2 = 1.0 - pow(b2, te);
        }
        let rc = r1.x;
        p0 = step_zero4(p0, mv0, vv0, vec4<f32>(r0.x, r0.x, r0.x, r0.y), c1, c2, eps);
        p1 = step_zero4(p1, mv1, vv1, vec4<f32>(r0.y, r0.y, r0.z, r0.z), c1, c2, eps);
        p2 = step_zero4(p2, mv2, vv2, vec4<f32>(r0.z, r0.z, r0.w, rc), c1, c2, eps);
        p3 = vec4<f32>(step_zero4(p3, mv3, vv3, vec4<f32>(rc, rc, 0.0, 0.0), c1, c2, eps).xy, p3.zw);
        let sd = (i * 8u) ^ lazy_hash(k);
        pm1_0 = lazy_pack_moment(mv0, sd ^ 0u);
        pm1_1 = lazy_pack_moment(mv1, sd ^ 1u);
        pm1_2 = lazy_pack_moment(mv2, sd ^ 2u);
        pm1_3x = lazy_pack_moment(vec4<f32>(mv3.xy, 0.0, 0.0), sd ^ 3u).x;
        pm2_0 = lazy_pack_moment(vv0, sd ^ 4u);
        pm2_1 = lazy_pack_moment(vv1, sd ^ 5u);
        pm2_2 = lazy_pack_moment(vv2, sd ^ 6u);
        pm2_3 = lazy_pack_moment(vec4<f32>(vv3.xy, 0.0, 0.0), sd ^ 7u);
        mv0 = lazy_expand_moment(pm1_0);
        mv1 = lazy_expand_moment(pm1_1);
        mv2 = lazy_expand_moment(pm1_2);
        mv3 = vec4<f32>(lazy_expand_moment(vec2<u32>(pm1_3x, 0u)).xy, 0.0, 0.0);
        vv0 = lazy_expand_moment(pm2_0);
        vv1 = lazy_expand_moment(pm2_1);
        vv2 = lazy_expand_moment(pm2_2);
        vv3 = vec4<f32>(lazy_expand_moment(pm2_3).xy, 0.0, 0.0);
    }
    params4[o] = p0;
    params4[o + 1u] = p1;
    params4[o + 2u] = p2;
    params4[o + 3u] = p3;
    m1[o] = pm1_0;
    m1[o + 1u] = pm1_1;
    m1[o + 2u] = pm1_2;
    m1[o + 3u] = vec2<u32>(pm1_3x, 0u);
    m2[o] = pm2_0;
    m2[o + 1u] = pm2_1;
    m2[o + 2u] = pm2_2;
    m2[o + 3u] = pm2_3;
}
