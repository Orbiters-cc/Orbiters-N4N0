// Projection: each Gaussian's 2D mean, conic, depth, opacity, colour, radius and tile rectangle, and how many
// tiles it touches. A viewer's guards (frame.counts.y) fade splats in over the first GUARD_FADE metres from the eye
// instead of cutting them at the near plane, drop the ones whose visible extent holds the eye (they would fill the
// view), shrink the rest to GUARD_RADIUS pixels at most, and sort by distance from the eye, which stays put as the
// view turns, instead of by depth along the view (the depth they render is that distance too). With frame.confidence
// a viewer also fades, blurs or hazes the splats the keyframes saw weakly, rarely, from one side or from much farther
// than the eye is now (common.wgsl `trust`), and fogs towards the horizon's colour, or crops, what lies beyond the reach
// of the depth frames (frame.far), the sky shell aside. With frame.dof a viewer blurs each splat by its circle of
// confusion (crate::dof: a thin lens's disc for its depth along the view, its weight kept), and with frame.probe.z adds
// each splat's optical depth at the probe's pixel, unblurred, into the auto focus's depth histogram.

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> params: array<f32>;
@group(0) @binding(2) var<storage, read_write> proj: array<f32>;
@group(0) @binding(3) var<storage, read_write> counts: array<u32>;
@group(0) @binding(4) var<storage, read> filter3d: array<f32>;
// What the keyframes saw of each Gaussian, two vec4s each (crate::gaussians::Seen: weight, keyframes, sector bits, rate
// with a negative weight where unknown; metres beyond what the depth frames reached), for a viewer's confidence control
// and far field.
@group(0) @binding(5) var<storage, read> seen: array<vec4<f32>>;
// The auto focus's histogram (crate::dof: BINS bins of optical depth × SCALE, from NEAREST to FARTHEST metres in the
// log of the depth).
@group(0) @binding(6) var<storage, read_write> probe_bins: array<atomic<u32>>;
// A viewer's mark of each Gaussian, a byte each, four to a word (crate::gpu::Gpu::set_marks): 0 as trained, 1 selected
// in the 3D view (tinted towards SELECTED), 2 to 127 hidden or deleted there (not drawn), 128 to 255 faded: as
// opaque as trained at 128, down to nothing at 255 (the edge of a capture shown small).
@group(0) @binding(7) var<storage, read> marks: array<u32>;
// Splats whose tile box holds more than BIG_TILES tiles (batch 1229, kernels): [0] how many were listed (may pass BIG_CAP: those
// past it are counted here), then the list. project_split.wgsl's `project_big` counts their tiles with a workgroup each and
// duplicate_split.wgsl writes their entries: one thread walking a near splat's thousands of tiles held up the whole pass.
@group(0) @binding(8) var<storage, read_write> big: array<atomic<u32>>;
// A bit for each cell this view can show (batch 1229, stereo + cull), and where the cells start in `marks` (each
// Gaussian's cell, two to a word, crate::cull): those of the others reach none of its pixels and are skipped before
// their parameters are read. A uniform, as eight storage buffers are a plain device's most.
struct Cull {
    cells_at: vec4<u32>,
    flags: array<vec4<u32>, 512>,
};
@group(0) @binding(9) var<uniform> cull: Cull;

const BIG_TILES: u32 = 256u;
const BIG_CAP: u32 = 65535u;

const DOF_BINS: f32 = 256.0;
const DOF_NEAREST: f32 = 0.05;
const DOF_FARTHEST: f32 = 2000.0;
const DOF_SCALE: f32 = 4096.0;
const DOF_MAX_COC: f32 = 0.12;
// The tint of the splats at the focus while it is set (the interface's accent green).
const DOF_PLANE: vec3<f32> = vec3<f32>(0.0, 0.855, 0.427);
// The tint of selected splats (a warm yellow no capture's colour is mistaken for, as in other splat editors), and how
// far towards it.
const SELECTED: vec3<f32> = vec3<f32>(1.0, 0.78, 0.16);
const SELECTED_TINT: f32 = 0.6;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = flat_index(gid, nwg);
    if (i >= frame.counts.x) {
        return;
    }
    let o = i * PROJ;
    proj[o + 15u] = 0.0;
    counts[i] = 0u;
    let mark = (marks[i >> 2u] >> ((i & 3u) * 8u)) & 0xFFu;
    if (mark >= 2u && mark < 128u) {
        return;
    }
    let cell = (marks[cull.cells_at.x + (i >> 1u)] >> ((i & 1u) * 16u)) & 0xFFFFu;
    if (((cull.flags[cell >> 7u][(cell >> 5u) & 3u] >> (cell & 31u)) & 1u) == 0u) {
        return;
    }
    let b = i * PARAM;
    let mean = vec3<f32>(params[b], params[b + 1u], params[b + 2u]);
    let log_scale = vec3<f32>(params[b + 3u], params[b + 4u], params[b + 5u]);
    let q = vec4<f32>(params[b + 6u], params[b + 7u], params[b + 8u], params[b + 9u]);
    let m = proj_math(mean, log_scale, q, filter3d[i]);
    if (!m.ok) {
        return;
    }
    var a = m.cov.x;
    var bb = m.cov.y;
    var c = m.cov.z;
    let mx = frame.focal.x * m.pc.x / m.pc.z + frame.focal.z;
    let my = frame.focal.y * m.pc.y / m.pc.z + frame.focal.w;
    // The opacity the pixels see: both filters' compensations keep the Gaussian's weight.
    var op = sigmoid(params[b + 10u]) * m.c3 * m.c2;
    if (mark >= 128u) {
        op *= f32(255u - mark) / 127.0;
    }
    var depth = m.pc.z;
    var shaped = false;
    var color = vec3<f32>(params[b + 11u], params[b + 12u], params[b + 13u]);
    if (frame.counts.y != 0u) {
        // From the splat to the eye, in the world.
        let w = array<vec3<f32>, 3>(frame.r0.xyz, frame.r1.xyz, frame.r2.xyz);
        let eye = -(w[0] * m.pc.x + w[1] * m.pc.y + w[2] * m.pc.z);
        // The eye inside what the splat draws: its Mahalanobis distance within the splat's reach at this opacity.
        let local = vec3<f32>(dot(column(m.rq, 0u), eye), dot(column(m.rq, 1u), eye), dot(column(m.rq, 2u), eye)) / m.sf;
        if (dot(local, local) < alpha_reach(op)) {
            return;
        }
        depth = length(m.pc);
        op *= smoothstep(frame.limits.z, GUARD_FADE, depth);
        let s = seen[2u * i];
        let sky = params[b + 14u] > 0.5;
        if (frame.far.x > 0.5 && s.x >= 0.0 && !sky) {
            let past = seen[2u * i + 1u].x / max(frame.far.y, 1e-3);
            if (frame.far.x < 1.5) {
                color = mix(color, frame.horizon.rgb, 1.0 - exp(-past));
            } else {
                op *= 1.0 - smoothstep(0.0, 1.0, past);
            }
        }
        if (frame.confidence.x > 0.0 && s.x >= 0.0 && !sky) {
            let k = frame.confidence.x * (1.0 - trust(s, eye));
            if (frame.confidence.y < 0.5) {
                op *= 1.0 - k;
            } else if (frame.confidence.y < 1.5) {
                // Wider, by a Gaussian of k · CONFIDENCE_BLUR, its weight kept as the 2D filter keeps it.
                let before = a * c - bb * bb;
                a += k * CONFIDENCE_BLUR;
                c += k * CONFIDENCE_BLUR;
                op *= sqrt(before / (a * c - bb * bb));
            } else {
                color = mix(color, frame.horizon.rgb, k);
            }
        }
        if (frame.probe.z > 0.5) {
            // The probe pixel's optical depth from this splat as the raster would blend it, before any depth of field.
            let det0 = a * c - bb * bb;
            if (det0 > 0.0) {
                let d = frame.probe.xy - vec2<f32>(mx, my);
                let power = -0.5 * (c * d.x * d.x + a * d.y * d.y) / det0 + bb * d.x * d.y / det0;
                let alpha = min(MAX_ALPHA, op * exp(min(power, 0.0)));
                if (power <= 0.0 && alpha >= MIN_ALPHA) {
                    let t = (log(max(m.pc.z, 1e-6)) - log(DOF_NEAREST)) / (log(DOF_FARTHEST) - log(DOF_NEAREST));
                    let bin = u32(clamp(floor(t * DOF_BINS), 0.0, DOF_BINS - 1.0));
                    atomicAdd(&probe_bins[bin], u32(round(-log(1.0 - alpha) * DOF_SCALE)));
                }
            }
        }
        if (frame.dof.x > 0.0) {
            // The thin lens's disc for this depth along the view, fy · aperture · |1/focus − 1/z| pixels across (its
            // side's share of it), at most a share of the height; a disc of radius r spreads r²/4 along each axis.
            let z = max(m.pc.z, 1e-3);
            let inv = 1.0 / frame.dof.y - 1.0 / z;
            let side = select(frame.dof.z, frame.dof.w, inv > 0.0);
            let coc = min(frame.focal.y * frame.dof.x * abs(inv) * side, DOF_MAX_COC * f32(frame.size.y));
            let v = 0.0625 * coc * coc;
            // A lens of a shape (crate::dof::DepthOfField::shaped): a disc that far outgrows the splat draws it as the
            // lens's opening, R = 2√(v + its mean variance) across its radius, its weight kept over the shape's area.
            let mid0 = 0.5 * (a + c);
            let det0 = a * c - bb * bb;
            let largest = mid0 + sqrt(max(mid0 * mid0 - det0, 0.0));
            let r = 2.0 * sqrt(v + mid0);
            if (frame.lens.w > 0.0 && v > 0.0 && v >= SHAPED_OVER * largest && r >= SHAPED_RADIUS) {
                shaped = true;
                op = op * 6.2831853 * sqrt(max(det0, 0.0)) / (frame.lens.w * r * r);
                a = r * r;
                c = r * r;
                bb = 0.0;
            } else if (v > 0.0) {
                let before = a * c - bb * bb;
                a += v;
                c += v;
                op *= sqrt(max(before, 0.0) / (a * c - bb * bb));
            }
        }
        if (frame.probe.w > 0.5) {
            // While the focus is set: the splats at it tinted (within about 4 % of its distance).
            let off = abs(1.0 - frame.dof.y / max(m.pc.z, 1e-3));
            color = mix(color, DOF_PLANE, 0.7 * (1.0 - smoothstep(0.015, 0.05, off)));
        }
    }
    if (mark == 1u) {
        color = mix(color, SELECTED, SELECTED_TINT);
    }
    // Out to α = 1/255 at this opacity (cpu::extent_sigmas); a Gaussian that never gets there draws nothing.
    // A shaped splat reaches its soft edge (common.wgsl `shaped_tau`; its conic 1/R²), when it shows at all.
    var tau = alpha_reach(op);
    if (shaped) {
        tau = select(0.0, shaped_tau(1.0 / a), min(op, MAX_ALPHA) >= MIN_ALPHA);
    }
    if (tau <= 0.0) {
        return;
    }
    let sigmas = sqrt(tau);
    if (frame.counts.y != 0u) {
        // No axis reaches further than the guard's radius: larger eigenvalues of the 2D covariance shrink to it.
        let cap = pow(min(GUARD_RADIUS, f32(min(frame.size.x, frame.size.y))) / sigmas, 2.0);
        let half = 0.5 * (a - c);
        let r = sqrt(half * half + bb * bb);
        let l1 = 0.5 * (a + c) + r;
        if (l1 > cap) {
            let l2 = 0.5 * (a + c) - r;
            var e = vec2<f32>(select(0.0, 1.0, a >= c), select(1.0, 0.0, a >= c));
            if (abs(bb) > 1e-6 * l1) {
                e = normalize(vec2<f32>(bb, l1 - a));
            }
            let n1 = min(l1, cap);
            let n2 = min(l2, cap);
            a = n1 * e.x * e.x + n2 * e.y * e.y;
            c = n1 * e.y * e.y + n2 * e.x * e.x;
            bb = (n1 - n2) * e.x * e.y;
        }
    }
    let det = a * c - bb * bb;
    let mid = 0.5 * (a + c);
    let lambda = mid + sqrt(max(mid * mid - det, 0.1));
    let radius = ceil(sigmas * sqrt(lambda));
    // The ellipse's own bounding box (per-axis extents), then only the tiles it reaches (tile_hit): flat discs seen at
    // grazing angles would otherwise fill the square of their largest axis.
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
        return;
    }
    let conic = vec3<f32>(c / det, -bb / det, a / det);
    var hits = 0u;
    var listed = false;
    if (u32(x1 - x0) * u32(y1 - y0) > BIG_TILES) {
        let slot = atomicAdd(&big[0], 1u);
        if (slot < BIG_CAP) {
            atomicStore(&big[1u + slot], i);
            listed = true;
        }
    }
    if (!listed) {
        for (var row = u32(y0); row < u32(y1); row++) {
            for (var col = u32(x0); col < u32(x1); col++) {
                if (tile_hit(vec2<f32>(mx, my), conic, tau, col, row)) {
                    hits++;
                }
            }
        }
        if (hits == 0u) {
            return;
        }
    }
    proj[o] = mx;
    proj[o + 1u] = my;
    proj[o + 2u] = conic.x;
    proj[o + 3u] = conic.y;
    proj[o + 4u] = conic.z;
    proj[o + 5u] = depth;
    // Stored negative for a shaped splat (raster.wgsl `shaped_weight`).
    proj[o + 6u] = select(op, -op, shaped);
    proj[o + 7u] = color.x;
    proj[o + 8u] = color.y;
    proj[o + 9u] = color.z;
    proj[o + 10u] = radius;
    proj[o + 11u] = bitcast<f32>(u32(x0));
    proj[o + 12u] = bitcast<f32>(u32(y0));
    proj[o + 13u] = bitcast<f32>(u32(x1));
    proj[o + 14u] = bitcast<f32>(u32(y1));
    proj[o + 15u] = select(1.0, 2.0, listed);
    counts[i] = hits;
}
