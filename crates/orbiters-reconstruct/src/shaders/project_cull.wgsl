// Lightweight read-only frustum/near-plane/opacity culling pass (after common.wgsl and adam_catchup.wgsl):
// runs at high SM occupancy (read-only params4, no catch-up or covariance algebra, 1 exp() and 0 sqrt() per
// front-of-near alive Gaussian) over all N Gaussians, zeroing only `counts[i]` (4 B) for culled splats and
// using workgroup compaction (1 global atomicAdd per 256 threads) to append surviving candidates into `cand_ids`
// (aliasing `offsets` before scan). `prep_cand` writes indirect workgroup dims into cand_meta[1..4].

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> params4: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> counts: array<u32>;
@group(0) @binding(4) var<storage, read> filter3d: array<f32>;
@group(0) @binding(5) var<storage, read_write> cand_ids: array<u32>;
// [0] = candidate count, [1..4] = indirect workgroups written by prep_cand.
@group(0) @binding(8) var<storage, read_write> cand_meta: array<atomic<u32>>;
@group(0) @binding(12) var<uniform> lazy_info: LazyInfo;

const DEAD_LOGIT: f32 = -5.545;
// (3.331)^2: upper bound on tau = 2 * ln(1 / MIN_ALPHA) = 11.0825.
const MAX_SIGMA2: f32 = 11.0956;

var<workgroup> wg_count: atomic<u32>;
var<workgroup> wg_base: u32;

@compute @workgroup_size(256)
fn project_cull(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (li == 0u) {
        atomicStore(&wg_count, 0u);
    }
    workgroupBarrier();
    let i = flat_index(gid, nwg);
    var keep = false;
    var local_off = 0u;
    if (i < frame.counts.x) {
        let o4 = 4u * i;
        let p0 = params4[o4];
        let pcz = dot(frame.r2.xyz, p0.xyz) + frame.r2.w;
        var culled = pcz < frame.limits.z;
        if (!culled) {
            // p2 shares the 64-byte cache line with p0; reject dead opacity before touching filter3d or SFU exp().
            let p2 = params4[o4 + 2u];
            culled = p2.z < DEAD_LOGIT;
        }
        if (!culled) {
            let p1 = params4[o4 + 1u];
            let fvar = filter3d[i];
            let max_s = exp(max(p0.w, max(p1.x, p1.y)));
            let max_sf2 = max_s * max_s + fvar;
            let inv_z = 1.0 / pcz;
            let pcx = dot(frame.r0.xyz, p0.xyz) + frame.r0.w;
            let pcy = dot(frame.r1.xyz, p0.xyz) + frame.r1.w;
            let ux = pcx * inv_z;
            let uy = pcy * inv_z;
            let u = clamp(ux, -frame.limits.x, frame.limits.x);
            let v = clamp(uy, -frame.limits.y, frame.limits.y);
            let mx = frame.focal.x * ux + frame.focal.z;
            let my = frame.focal.y * uy + frame.focal.w;
            let fx_z = frame.focal.x * inv_z;
            let fy_z = frame.focal.y * inv_z;
            let rx2 = MAX_SIGMA2 * ((fx_z * fx_z) * (1.0 + u * u) * max_sf2 + frame.reg.z);
            let ry2 = MAX_SIGMA2 * ((fy_z * fy_z) * (1.0 + v * v) * max_sf2 + frame.reg.w);
            let lim_x = f32(frame.size.z * TILE);
            let lim_y = f32(frame.size.w * TILE);
            let out_x = (mx < -1.0 && (-1.0 - mx) * (-1.0 - mx) > rx2) || (mx >= lim_x && (mx - lim_x) * (mx - lim_x) > rx2);
            let out_y = (my < -1.0 && (-1.0 - my) * (-1.0 - my) > ry2) || (my >= lim_y && (my - lim_y) * (my - lim_y) > ry2);
            culled = out_x || out_y;
        }
        if (culled) {
            counts[i] = 0u;
        } else {
            keep = true;
            local_off = atomicAdd(&wg_count, 1u);
        }
    }
    workgroupBarrier();
    if (li == 0u) {
        let tot = atomicLoad(&wg_count);
        if (tot > 0u) {
            wg_base = atomicAdd(&cand_meta[0], tot);
        }
    }
    workgroupBarrier();
    if (keep) {
        cand_ids[wg_base + local_off] = i;
    }
}

// Lazy pre-catchup cull: exact 3D Cauchy-Schwarz bounds (lazy_info.margin) without touching proj, m1, or m2.
// Writes only counts[i] = 0u (4 bytes) for culled Gaussians; downstream passes read visible_ids / counts.
@compute @workgroup_size(256)
fn project_cull_lazy(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (li == 0u) {
        atomicStore(&wg_count, 0u);
    }
    workgroupBarrier();
    let i = flat_index(gid, nwg);
    var keep = false;
    var local_off = 0u;
    if (i < frame.counts.x) {
        let o4 = 4u * i;
        let pos_pad = lazy_info.margin.x;
        let dead_logit = lazy_info.margin.y;
        let scale_mult2 = lazy_info.margin.z;
        let p0 = params4[o4];
        let pcz = dot(frame.r2.xyz, p0.xyz) + frame.r2.w;
        var culled = pcz < frame.limits.z - pos_pad;
        if (!culled) {
            let p2 = params4[o4 + 2u];
            culled = p2.z < dead_logit;
        }
        if (!culled && pcz > frame.limits.z + pos_pad) {
            let p1 = params4[o4 + 1u];
            let fvar = filter3d[i];
            let max_s = exp(max(p0.w, max(p1.x, p1.y)));
            let max_sf2 = (max_s * max_s + fvar) * scale_mult2;
            let pcz_lo = pcz - pos_pad;
            let pcz_hi = pcz + pos_pad;
            let inv_lo = 1.0 / pcz_lo;
            let inv_hi = 1.0 / pcz_hi;
            let pcx0 = dot(frame.r0.xyz, p0.xyz) + frame.r0.w;
            let pcy0 = dot(frame.r1.xyz, p0.xyz) + frame.r1.w;
            let ux_lo = min((pcx0 - pos_pad) * inv_lo, (pcx0 - pos_pad) * inv_hi);
            let ux_hi = max((pcx0 + pos_pad) * inv_lo, (pcx0 + pos_pad) * inv_hi);
            let uy_lo = min((pcy0 - pos_pad) * inv_lo, (pcy0 - pos_pad) * inv_hi);
            let uy_hi = max((pcy0 + pos_pad) * inv_lo, (pcy0 + pos_pad) * inv_hi);
            let mx_lo = frame.focal.x * ux_lo + frame.focal.z;
            let mx_hi = frame.focal.x * ux_hi + frame.focal.z;
            let my_lo = frame.focal.y * uy_lo + frame.focal.w;
            let my_hi = frame.focal.y * uy_hi + frame.focal.w;
            let u_hi = min(max(abs(ux_lo), abs(ux_hi)), frame.limits.x);
            let v_hi = min(max(abs(uy_lo), abs(uy_hi)), frame.limits.y);
            let fx_z0 = frame.focal.x * inv_lo;
            let fy_z0 = frame.focal.y * inv_lo;
            let rx2 = MAX_SIGMA2 * ((fx_z0 * fx_z0) * (1.0 + u_hi * u_hi) * max_sf2 + frame.reg.z);
            let ry2 = MAX_SIGMA2 * ((fy_z0 * fy_z0) * (1.0 + v_hi * v_hi) * max_sf2 + frame.reg.w);
            let lim_x = f32(frame.size.z * TILE);
            let lim_y = f32(frame.size.w * TILE);
            let out_x = (mx_hi < -1.0 && (-1.0 - mx_hi) * (-1.0 - mx_hi) > rx2) || (mx_lo >= lim_x && (mx_lo - lim_x) * (mx_lo - lim_x) > rx2);
            let out_y = (my_hi < -1.0 && (-1.0 - my_hi) * (-1.0 - my_hi) > ry2) || (my_lo >= lim_y && (my_lo - lim_y) * (my_lo - lim_y) > ry2);
            culled = out_x || out_y;
        }
        if (culled) {
            counts[i] = 0u;
        } else {
            keep = true;
            local_off = atomicAdd(&wg_count, 1u);
        }
    }
    workgroupBarrier();
    if (li == 0u) {
        let tot = atomicLoad(&wg_count);
        if (tot > 0u) {
            wg_base = atomicAdd(&cand_meta[0], tot);
        }
    }
    workgroupBarrier();
    if (keep) {
        cand_ids[wg_base + local_off] = i;
    }
}

@compute @workgroup_size(1)
fn prep_cand() {
    let c = atomicLoad(&cand_meta[0]);
    let wg = (c + 255u) / 256u;
    atomicStore(&cand_meta[1], min(wg, 65535u));
    atomicStore(&cand_meta[2], max((wg + 65534u) / 65535u, 1u));
    atomicStore(&cand_meta[3], 1u);
}
