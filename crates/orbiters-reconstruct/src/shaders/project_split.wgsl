// A training device's projection with large Gaussians split off (after common.wgsl and adam_catchup.wgsl):
// vectorised vec4 loads/stores, early near-plane / dead-opacity / exact frustum bounding-sphere culling before
// quaternion and covariance algebra, streamlined A = (J W M)(J W M)^T, 1×1 tile fast path, and compact visible_ids
// list for indirect duplicate and lazy Adam. `project_split_lazy` catches up surviving Gaussians in-place to
// target_step before projection so forward, backward, and Adam always see exact step-(t - 1) parameters.
// Viewers compile only `project_big` from this module (bindings 2, 3, 6 unchanged).

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read_write> params4: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> proj4: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> counts: array<u32>;
@group(0) @binding(4) var<storage, read> filter3d: array<f32>;
@group(0) @binding(5) var<storage, read> cand_ids: array<u32>;
// [0]: large Gaussians listed (may pass BIG_CAP: those past it were counted in place), then the list.
@group(0) @binding(6) var<storage, read_write> big: array<atomic<u32>>;
// Compact list of visible Gaussians (small and listed), and [0] = count, [1..4] = indirect workgroups (written by scan::total_with_vis).
@group(0) @binding(7) var<storage, read_write> visible_ids: array<u32>;
@group(0) @binding(8) var<storage, read_write> vis_meta: array<atomic<u32>>;
// Lazy Adam state (bound only by project_split_lazy).
@group(0) @binding(9) var<storage, read_write> m1: array<vec2<u32>>;
@group(0) @binding(10) var<storage, read_write> m2: array<vec2<u32>>;
@group(0) @binding(11) var<storage, read> adam_sched: array<vec4<f32>>;
@group(0) @binding(12) var<uniform> lazy_info: LazyInfo;
// Candidate count [0] (read-only so cand_meta can also be the indirect dispatch buffer).
@group(0) @binding(13) var<storage, read> cand_meta: array<u32>;

var<workgroup> vis_wg_count: atomic<u32>;
var<workgroup> vis_wg_base: u32;

const BIG_TILES: u32 = 256u;
const BIG_CAP: u32 = 65535u;
// sigmoid(-5.545) = 0.003891 < MIN_ALPHA = 0.003922; since c2 <= 1 and c3 <= 1, op < MIN_ALPHA is guaranteed.
const DEAD_LOGIT: f32 = -5.545;

fn finish_project(i: u32, p0: vec4<f32>, p1: vec4<f32>, p2: vec4<f32>, p3: vec4<f32>, fvar: f32, pcz: f32, raw_op: f32, s: vec3<f32>, sf: vec3<f32>, u: f32, v: f32, mx: f32, my: f32) -> bool {
    let q = vec4<f32>(p1.z, p1.w, p2.x, p2.y);
    let qlen = max(length(q), 1e-12);
    let qn = q / qlen;
    let rq = quat_rows(qn);
    let w = array<vec3<f32>, 3>(frame.r0.xyz, frame.r1.xyz, frame.r2.xyz);
    // Exact same covariance algebra as common.wgsl `proj_math` so training and viewer projection stay bit-for-bit identical.
    let mr = array<vec3<f32>, 3>(rq[0] * sf, rq[1] * sf, rq[2] * sf);
    var sw: array<vec3<f32>, 3>;
    for (var r = 0u; r < 3u; r++) {
        sw[r] = vec3<f32>(dot(mr[r], mr[0]), dot(mr[r], mr[1]), dot(mr[r], mr[2]));
    }
    var sigma_c: array<vec3<f32>, 3>;
    for (var r = 0u; r < 3u; r++) {
        var row: vec3<f32>;
        for (var c = 0u; c < 3u; c++) {
            let swc = vec3<f32>(dot(sw[0], w[c]), dot(sw[1], w[c]), dot(sw[2], w[c]));
            row[c] = dot(w[r], swc);
        }
        sigma_c[r] = row;
    }
    let j0 = vec3<f32>(frame.focal.x / pcz, 0.0, -frame.focal.x * u / pcz);
    let j1 = vec3<f32>(0.0, frame.focal.y / pcz, -frame.focal.y * v / pcz);
    let js0 = vec3<f32>(dot(j0, sigma_c[0]), dot(j0, sigma_c[1]), dot(j0, sigma_c[2]));
    let js1 = vec3<f32>(dot(j1, sigma_c[0]), dot(j1, sigma_c[1]), dot(j1, sigma_c[2]));
    let a_cov = vec3<f32>(dot(js0, j0), dot(js0, j1), dot(js1, j1));
    let cov = a_cov + vec3<f32>(frame.reg.z, 0.0, frame.reg.w);
    let a = cov.x;
    let bb = cov.y;
    let c = cov.z;
    let det = a * c - bb * bb;
    if (!(det > 0.0)) {
        counts[i] = 0u;
        return false;
    }
    let det_a = a_cov.x * a_cov.z - a_cov.y * a_cov.y;
    let c2 = sqrt(max(det_a, flat_det()) / det);
    let c3 = (s.x / sf.x) * (s.y / sf.y) * (s.z / sf.z);
    let op = raw_op * c3 * c2;
    let tau = alpha_reach(op);
    if (tau <= 0.0) {
        counts[i] = 0u;
        return false;
    }
    let sigmas = sqrt(tau);
    let mid = 0.5 * (a + c);
    let lambda = mid + sqrt(max(mid * mid - det, 0.1));
    let radius = ceil(sigmas * sqrt(lambda));
    let rx = sigmas * sqrt(a);
    let ry = sigmas * sqrt(c);
    let tx = f32(frame.size.z);
    let ty = f32(frame.size.w);
    let tf = f32(TILE);
    let x0 = clamp(floor((mx - rx) / tf), 0.0, tx);
    let y0 = clamp(floor((my - ry) / tf), 0.0, ty);
    let x1 = clamp(floor((mx + rx) / tf + 1.0), 0.0, tx);
    let y1 = clamp(floor((my + ry) / tf + 1.0), 0.0, ty);
    if (x1 <= x0 || y1 <= y0) {
        counts[i] = 0u;
        return false;
    }
    let conic = vec3<f32>(c / det, -bb / det, a / det);
    let ux0 = u32(x0);
    let uy0 = u32(y0);
    let ux1 = u32(x1);
    let uy1 = u32(y1);
    let box_w = ux1 - ux0;
    let box_h = uy1 - uy0;
    var hits = 0u;
    var listed = false;
    if (box_w == 1u && box_h == 1u) {
        let lx = f32(ux0 * TILE);
        let ly = f32(uy0 * TILE);
        if (mx >= lx && mx <= lx + f32(TILE - 1u) && my >= ly && my <= ly + f32(TILE - 1u)) {
            hits = 1u;
        } else if (tile_hit(vec2<f32>(mx, my), conic, tau, ux0, uy0)) {
            hits = 1u;
        } else {
            counts[i] = 0u;
            return false;
        }
    } else {
        if (box_w * box_h > BIG_TILES) {
            let slot = atomicAdd(&big[0], 1u);
            if (slot < BIG_CAP) {
                atomicStore(&big[1u + slot], i);
                listed = true;
            }
        }
        if (!listed) {
            for (var row = uy0; row < uy1; row++) {
                for (var col = ux0; col < ux1; col++) {
                    if (tile_hit(vec2<f32>(mx, my), conic, tau, col, row)) {
                        hits++;
                    }
                }
            }
            if (hits == 0u) {
                counts[i] = 0u;
                return false;
            }
        }
    }
    let o4 = 4u * i;
    proj4[o4] = vec4<f32>(mx, my, conic.x, conic.y);
    proj4[o4 + 1u] = vec4<f32>(conic.z, pcz, op, p2.w);
    proj4[o4 + 2u] = vec4<f32>(p3.x, p3.y, radius, bitcast<f32>(ux0));
    proj4[o4 + 3u] = vec4<f32>(bitcast<f32>(uy0), bitcast<f32>(ux1), bitcast<f32>(uy1), select(1.0, 2.0, listed));
    counts[i] = hits;
    return true;
}

@compute @workgroup_size(256)
fn project_split(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (li == 0u) {
        atomicStore(&vis_wg_count, 0u);
    }
    workgroupBarrier();
    let k = counted_index(gid);
    var vis = false;
    var local_off = 0u;
    var i = 0u;
    if (k < cand_meta[0]) {
        i = cand_ids[k];
        let o4 = 4u * i;
        let p0 = params4[o4];
        let p1 = params4[o4 + 1u];
        let p2 = params4[o4 + 2u];
        let raw_op = sigmoid(p2.z);
        if (raw_op < MIN_ALPHA) {
            counts[i] = 0u;
        } else {
            let pcz = dot(frame.r2.xyz, p0.xyz) + frame.r2.w;
            let s = exp(vec3<f32>(p0.w, p1.x, p1.y));
            let fvar = filter3d[i];
            let sf = select(sqrt(s * s + vec3<f32>(fvar)), s, fvar == 0.0);
            let pcx = dot(frame.r0.xyz, p0.xyz) + frame.r0.w;
            let pcy = dot(frame.r1.xyz, p0.xyz) + frame.r1.w;
            let ux = pcx / pcz;
            let uy = pcy / pcz;
            let u = clamp(ux, -frame.limits.x, frame.limits.x);
            let v = clamp(uy, -frame.limits.y, frame.limits.y);
            let mx = frame.focal.x * pcx / pcz + frame.focal.z;
            let my = frame.focal.y * pcy / pcz + frame.focal.w;
            let p3 = params4[o4 + 3u];
            vis = finish_project(i, p0, p1, p2, p3, fvar, pcz, raw_op, s, sf, u, v, mx, my);
            if (vis) {
                local_off = atomicAdd(&vis_wg_count, 1u);
            }
        }
    }
    workgroupBarrier();
    if (li == 0u) {
        let tot = atomicLoad(&vis_wg_count);
        if (tot > 0u) {
            vis_wg_base = atomicAdd(&vis_meta[0], tot);
        }
    }
    workgroupBarrier();
    if (vis) {
        visible_ids[vis_wg_base + local_off] = i;
    }
}

// Indirect lazy projection over only the ~5-25% candidates surviving `project_cull_lazy`: catches each candidate up
// in-place from last_step to lazy_info.steps.y before projecting so forward/backward/Adam see exact step-(t - 1) params.
@compute @workgroup_size(256)
fn project_split_lazy(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (li == 0u) {
        atomicStore(&vis_wg_count, 0u);
    }
    workgroupBarrier();
    let k = counted_index(gid);
    var vis = false;
    var local_off = 0u;
    var i = 0u;
    if (k < cand_meta[0]) {
        i = cand_ids[k];
        let o4 = 4u * i;
        var p0 = params4[o4];
        var p1 = params4[o4 + 1u];
        var p2 = params4[o4 + 2u];
        var p3 = params4[o4 + 3u];
        let fvar = filter3d[i];
        let t1 = lazy_info.steps.y;
        let m1_3 = m1[o4 + 3u];
        let t0 = select(m1_3.y, lazy_info.steps.x, m1_3.y == 0u);
        if (t0 < t1) {
            let b1 = lazy_info.beta.x;
            let b2 = lazy_info.beta.y;
            let eps = lazy_info.beta.z;
            var mv0 = lazy_expand_moment(m1[o4]);
            var mv1 = lazy_expand_moment(m1[o4 + 1u]);
            var mv2 = lazy_expand_moment(m1[o4 + 2u]);
            var mv3 = vec4<f32>(lazy_expand_moment(vec2<u32>(m1_3.x, 0u)).xy, 0.0, 0.0);
            var vv0 = lazy_expand_moment(m2[o4]);
            var vv1 = lazy_expand_moment(m2[o4 + 1u]);
            var vv2 = lazy_expand_moment(m2[o4 + 2u]);
            var vv3 = vec4<f32>(lazy_expand_moment(m2[o4 + 3u]).xy, 0.0, 0.0);
            let any_v = any(vv0 > vec4<f32>(0.0)) || any(vv1 > vec4<f32>(0.0)) || any(vv2 > vec4<f32>(0.0)) || vv3.x > 0.0 || vv3.y > 0.0;
            let any_m = any(mv0 != vec4<f32>(0.0)) || any(mv1 != vec4<f32>(0.0)) || any(mv2 != vec4<f32>(0.0)) || mv3.x != 0.0 || mv3.y != 0.0;
            if (any_v || any_m) {
                var pm1_0 = vec2<u32>(0u);
                var pm1_1 = vec2<u32>(0u);
                var pm1_2 = vec2<u32>(0u);
                var pm1_3x = 0u;
                var pm2_0 = vec2<u32>(0u);
                var pm2_1 = vec2<u32>(0u);
                var pm2_2 = vec2<u32>(0u);
                var pm2_3 = vec2<u32>(0u);
                for (var s_k = t0 + 1u; s_k <= t1; s_k++) {
                    mv0 *= b1;
                    mv1 *= b1;
                    mv2 *= b1;
                    mv3 *= b1;
                    vv0 *= b2;
                    vv1 *= b2;
                    vv2 *= b2;
                    vv3 *= b2;
                    let r0 = adam_sched[2u * s_k];
                    let r1 = adam_sched[2u * s_k + 1u];
                    var c1 = r1.y;
                    var c2 = r1.z;
                    if (p3.w > 0.0) {
                        let te = max(f32(s_k) - p3.w, 1.0);
                        c1 = 1.0 - pow(b1, te);
                        c2 = 1.0 - pow(b2, te);
                    }
                    let rc = r1.x;
                    p0 = step_zero4(p0, mv0, vv0, vec4<f32>(r0.x, r0.x, r0.x, r0.y), c1, c2, eps);
                    p1 = step_zero4(p1, mv1, vv1, vec4<f32>(r0.y, r0.y, r0.z, r0.z), c1, c2, eps);
                    p2 = step_zero4(p2, mv2, vv2, vec4<f32>(r0.z, r0.z, r0.w, rc), c1, c2, eps);
                    p3 = vec4<f32>(step_zero4(p3, mv3, vv3, vec4<f32>(rc, rc, 0.0, 0.0), c1, c2, eps).xy, p3.zw);
                    let sd = (i * 8u) ^ lazy_hash(s_k);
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
                params4[o4] = p0;
                params4[o4 + 1u] = p1;
                params4[o4 + 2u] = p2;
                params4[o4 + 3u] = p3;
                m1[o4] = pm1_0;
                m1[o4 + 1u] = pm1_1;
                m1[o4 + 2u] = pm1_2;
                m1[o4 + 3u] = vec2<u32>(pm1_3x, t1);
                m2[o4] = pm2_0;
                m2[o4 + 1u] = pm2_1;
                m2[o4 + 2u] = pm2_2;
                m2[o4 + 3u] = pm2_3;
            } else {
                m1[o4 + 3u] = vec2<u32>(m1_3.x, t1);
            }
        }
        let pcz = dot(frame.r2.xyz, p0.xyz) + frame.r2.w;
        let raw_op = select(0.0, sigmoid(p2.z), pcz >= frame.limits.z && p2.z >= DEAD_LOGIT);
        if (raw_op < MIN_ALPHA) {
            counts[i] = 0u;
        } else {
            let s = exp(vec3<f32>(p0.w, p1.x, p1.y));
            let sf = select(sqrt(s * s + vec3<f32>(fvar)), s, fvar == 0.0);
            let pcx = dot(frame.r0.xyz, p0.xyz) + frame.r0.w;
            let pcy = dot(frame.r1.xyz, p0.xyz) + frame.r1.w;
            let ux = pcx / pcz;
            let uy = pcy / pcz;
            let u = clamp(ux, -frame.limits.x, frame.limits.x);
            let v = clamp(uy, -frame.limits.y, frame.limits.y);
            let mx = frame.focal.x * pcx / pcz + frame.focal.z;
            let my = frame.focal.y * pcy / pcz + frame.focal.w;
            let max_sf = max(sf.x, max(sf.y, sf.z));
            let jw0 = (frame.focal.x / pcz) * (frame.r0.xyz - u * frame.r2.xyz);
            let jw1 = (frame.focal.y / pcz) * (frame.r1.xyz - v * frame.r2.xyz);
            let rx_max = 3.331 * sqrt(dot(jw0, jw0) * max_sf * max_sf + frame.reg.z);
            let ry_max = 3.331 * sqrt(dot(jw1, jw1) * max_sf * max_sf + frame.reg.w);
            if (mx + rx_max < -1.0 || mx - rx_max >= f32(frame.size.z * TILE) || my + ry_max < -1.0 || my - ry_max >= f32(frame.size.w * TILE)) {
                counts[i] = 0u;
            } else {
                vis = finish_project(i, p0, p1, p2, p3, fvar, pcz, raw_op, s, sf, u, v, mx, my);
                if (vis) {
                    local_off = atomicAdd(&vis_wg_count, 1u);
                }
            }
        }
    }
    workgroupBarrier();
    if (li == 0u) {
        let tot = atomicLoad(&vis_wg_count);
        if (tot > 0u) {
            vis_wg_base = atomicAdd(&vis_meta[0], tot);
        }
    }
    workgroupBarrier();
    if (vis) {
        visible_ids[vis_wg_base + local_off] = i;
    }
}
