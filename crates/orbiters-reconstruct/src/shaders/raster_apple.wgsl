// Plain colour training on 16x16 tiles. Both directions use the same conservative
// four-bit mask per entry. It occupies the high byte of the spare sort IDs only.
@group(0) @binding(9) var<storage, read_write> packed_ids: array<u32>;
@group(0) @binding(4) var<storage, read_write> out_color: array<vec4<f32>>;
// The loss's mask, laid out as in raster_forward_nested.wgsl's forward_nested_scene.
@group(0) @binding(10) var<storage, read> scene_mask: array<f32>;

// As in tile_hit, minimise the conic on each edge unless its centre is inside.
// Widen the cutoff for rounding of log/exp and cancellation in thin ellipses.
fn quadrant_hit(lo: vec2<f32>, a: f32, b: f32, c: f32, tau: f32) -> bool {
    let hi = lo + vec2<f32>(7.0);
    if (all(lo <= vec2<f32>(0.0)) && all(hi >= vec2<f32>(0.0))) { return true; }
    let xx = vec2<f32>(lo.x, hi.x);
    let yy = vec2<f32>(lo.y, hi.y);
    let x = vec4<f32>(xx, clamp((-b / a) * yy, lo.xx, hi.xx));
    let y = vec4<f32>(clamp((-b / c) * xx, lo.yy, hi.yy), yy);
    let diag = a * x * x + c * y * y;
    return any(diag + 2.0 * b * x * y <= vec4<f32>(tau) + 0.00001 * diag);
}

@compute @workgroup_size(128)
fn mask_quadrants(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) i: u32) {
    let tile = wid.x + wid.y * frame.size.z;
    for (var j = ranges[2u * tile] + i; j < ranges[2u * tile + 1u]; j += 128u) {
        let id = values[j];
        let o = id * (PROJ / 4u);
        let a = proj[o];
        let b = proj[o + 1u];
        let tau = 2.0 * log(b.z * 255.0) + 0.0001;
        var bits = 0u;
        for (var q = 0u; q < 4u; q++) {
            let origin = wid.xy * TILE + vec2<u32>(q % 2u, q / 2u) * 8u;
            if (quadrant_hit(vec2<f32>(origin) - a.xy, a.z, a.w, b.x, tau)) {
                bits |= 1u << (24u + q);
            }
        }
        packed_ids[j] = id | bits;
    }
}

var<workgroup> words: array<u32, 16>;
var<workgroup> batch_a: array<vec4<f32>, 128>;
var<workgroup> batch_b: array<vec4<f32>, 128>;
var<workgroup> batch_c: array<vec3<f32>, 128>;
var<workgroup> done_count: atomic<u32>;

// One entry per lane, in traversal order. After the barrier, each quadrant has
// four words covering the batch. All tail bits are zero, so no stale slot is read.
fn stage_masked(entry: u32, count: u32, sg: u32, lane: u32) {
    let i = sg * 32u + lane;
    var packed = 0u;
    if (i < count) {
        packed = values[entry];
        let id = packed & 0x00ffffffu;
        let o = id * (PROJ / 4u);
        let b = proj[o + 1u];
        batch_a[i] = proj[o];
        batch_b[i] = vec4<f32>(b.x, b.z, b.y, bitcast<f32>(id));
        batch_c[i] = vec3<f32>(b.w, proj[o + 2u].xy);
    }
    for (var q = 0u; q < 4u; q++) {
        let bits = subgroupBallot((packed & (1u << (24u + q))) != 0u).x;
        if (lane == q) { words[q * 4u + sg] = bits; }
    }
    workgroupBarrier();
}

// Two workgroups per tile. The two 8x4 SIMD groups in a quadrant share its mask.
@compute @workgroup_size(128)
fn forward_masked(@builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_id) sg: u32, @builtin(subgroup_invocation_id) lane: u32) {
    let i = sg * 32u + lane;
    let tile = wid.x / 2u + wid.y * frame.size.z;
    let q = (wid.x % 2u) * 2u + sg % 2u;
    let px = (wid.x / 2u) * TILE + (q % 2u) * 8u + lane % 8u;
    let py = wid.y * TILE + (q / 2u) * 8u + (sg / 2u) * 4u + lane / 8u;
    let inside = px < frame.size.x && py < frame.size.y;
    let first = ranges[2u * tile];
    let end = ranges[2u * tile + 1u];
    if (i == 0u) { atomicStore(&done_count, 0u); }
    workgroupBarrier();
    var done = !inside;
    if (inside) {
        // A pixel without a loss needs no blending. It still takes part in every barrier below.
        var m = py * frame.size.x + px;
        if (frame.far.w > 0.5 && frame.dof.z > 0.5) {
            let stride = u32(frame.dof.z);
            m = (u32(frame.dof.y) + py * stride) * u32(frame.dof.w) + u32(frame.dof.x) + px * stride;
        }
        done = !(scene_mask[m] > 0.0);
    }
    if (done) { atomicAdd(&done_count, 1u); }
    var t = 1.0;
    var color = vec3<f32>(0.0);
    var depth = 0.0;
    var last = first;
    let pix = vec2<f32>(f32(px), f32(py));
    for (var b0 = first; b0 < end; b0 += 128u) {
        if (workgroupUniformLoad(&done_count) == 128u) { break; }
        stage_masked(b0 + i, end - b0, sg, lane);
        for (var w = 0u; w < 4u && !done; w++) {
            var bits = words[q * 4u + w];
            while (bits != 0u && !done) {
                let j = w * 32u + countTrailingZeros(bits);
                bits &= bits - 1u;
                let a = batch_a[j];
                let bb = batch_b[j];
                let d = pix - a.xy;
                let power = -0.5 * (a.z * d.x * d.x + bb.x * d.y * d.y) - a.w * d.x * d.y;
                if (power <= 0.0 && power >= MIN_POWER) {
                    let alpha = min(MAX_ALPHA, bb.y * exp(power));
                    if (alpha >= MIN_ALPHA) {
                        let next = t * (1.0 - alpha);
                        if (next < MIN_T) {
                            done = true;
                            atomicAdd(&done_count, 1u);
                        } else {
                            color += batch_c[j] * alpha * t;
                            depth += bb.z * alpha * t;
                            t = next;
                            last = b0 + j + 1u;
                        }
                    }
                }
            }
        }
    }
    if (inside) {
        let p = py * frame.size.x + px;
        out_color[p] = vec4<f32>(color + t * frame.background.xyz, depth);
        out_state[p] = vec2<u32>(bitcast<u32>(t), last);
    }
}

// Same paired pixel derivatives and reductions as backward_blocks_color.
@diagnostic(off, subgroup_uniformity)
@compute @workgroup_size(HALF_TILE)
fn backward_masked(@builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_id) block: u32, @builtin(subgroup_invocation_id) lane: u32, @builtin(subgroup_size) lanes: u32) {
    let tile = wid.x + wid.y * frame.size.z;
    let li = block * 32u + lane;
    let px = wid.x * TILE + (block % 2u) * 8u + lane % 8u;
    let py0 = wid.y * TILE + (block / 2u) * 8u + 2u * (lane / 8u);
    let py1 = py0 + 1u;
    let in0 = px < frame.size.x && py0 < frame.size.y;
    let in1 = px < frame.size.x && py1 < frame.size.y;
    let first = ranges[2u * tile];
    var p0 = ColorPixel(1.0, vec3<f32>(0.0));
    var p1 = ColorPixel(1.0, vec3<f32>(0.0));
    var last0 = first;
    var last1 = first;
    var dp0 = vec3<f32>(0.0);
    var dp1 = vec3<f32>(0.0);
    if (in0) {
        let p = py0 * frame.size.x + px;
        let state = out_state[p];
        p0.t = bitcast<f32>(state.x);
        last0 = state.y;
        dp0 = d_pixel[p].xyz;
    }
    if (in1) {
        let p = py1 * frame.size.x + px;
        let state = out_state[p];
        p1.t = bitcast<f32>(state.x);
        last1 = state.y;
        dp1 = d_pixel[p].xyz;
    }
    let live0 = in0 && any(dp0 != vec3<f32>(0.0));
    let live1 = in1 && any(dp1 != vec3<f32>(0.0));
    let my_last = max(select(first, last0, live0), select(first, last1, live1));
    if (li == 0u) {
        atomicStore(&tile_last_blocks, first);
    }
    workgroupBarrier();
    atomicMax(&tile_last_blocks, my_last);
    let used_end = workgroupUniformLoad(&tile_last_blocks);
    if (used_end == first) {
        return;
    }
    let warp_last = subgroupMax(my_last);
    if (live0) {
        p0.acc_c = background_at(f32(px), f32(py0));
    }
    if (live1) {
        p1.acc_c = background_at(f32(px), f32(py1));
    }
    let px_f = f32(px);
    let py0_f = f32(py0);
    for (var stop = used_end; stop > first; stop -= min(stop - first, HALF_TILE)) {
        let count = min(stop - first, HALF_TILE);
        workgroupBarrier();
        stage_masked(stop - 1u - li, count, block, lane);
        // Above the last contributing entry of this quadrant the suffix is empty.
        let skip = stop - min(stop, warp_last);
        for (var w = skip / 32u; w < 4u; w++) {
            var bits = words[block * 4u + w];
            if (w == skip / 32u) { bits &= 0xffffffffu << (skip % 32u); }
            while (bits != 0u) {
                let j = w * 32u + countTrailingZeros(bits);
                bits &= bits - 1u;
                let entry = stop - 1u - j;
                let a = batch_a[j];
                let bb = batch_b[j];
                let sx = shared_x(px_f, a, bb.x);
                let dy0 = py0_f - a.y;
                let dy1 = dy0 + 1.0;
                var g0 = vec4<f32>(0.0);
                var g1 = vec2<f32>(0.0);
                var g2 = vec3<f32>(0.0);
                var hit = false;
                if (live0 && entry < last0) {
                    let power = sx.base_x - dy0 * (sx.half_c * dy0 + sx.aw_dx);
                    if (power <= 0.0 && power >= MIN_POWER) {
                        let gauss = exp(power);
                        let raw = bb.y * gauss;
                        if (raw >= MIN_ALPHA) {
                            hit = true;
                            let alpha = min(MAX_ALPHA, raw);
                            let col = batch_c[j];
                            let tb = p0.t / (1.0 - alpha);
                            let w = alpha * tb;
                            g2 = dp0 * w;
                            let d_alpha = dot(dp0, col - p0.acc_c) * tb;
                            p0.acc_c = alpha * col + (1.0 - alpha) * p0.acc_c;
                            p0.t = tb;
                            if (raw <= MAX_ALPHA) {
                                let d_power = d_alpha * raw;
                                g0 = d_power * vec4<f32>(sx.ax_dx + a.w * dy0, bb.x * dy0 + sx.aw_dx, sx.half_dx2, -sx.dx * dy0);
                                g1 = vec2<f32>(d_power * (-0.5 * dy0 * dy0), d_alpha * gauss);
                            }
                        }
                    }
                }
                if (live1 && entry < last1) {
                    let power = sx.base_x - dy1 * (sx.half_c * dy1 + sx.aw_dx);
                    if (power <= 0.0 && power >= MIN_POWER) {
                        let gauss = exp(power);
                        let raw = bb.y * gauss;
                        if (raw >= MIN_ALPHA) {
                            hit = true;
                            let alpha = min(MAX_ALPHA, raw);
                            let col = batch_c[j];
                            let tb = p1.t / (1.0 - alpha);
                            let w = alpha * tb;
                            g2 += dp1 * w;
                            let d_alpha = dot(dp1, col - p1.acc_c) * tb;
                            p1.acc_c = alpha * col + (1.0 - alpha) * p1.acc_c;
                            p1.t = tb;
                            if (raw <= MAX_ALPHA) {
                                let d_power = d_alpha * raw;
                                g0 += d_power * vec4<f32>(sx.ax_dx + a.w * dy1, bb.x * dy1 + sx.aw_dx, sx.half_dx2, -sx.dx * dy1);
                                g1 += vec2<f32>(d_power * (-0.5 * dy1 * dy1), d_alpha * gauss);
                            }
                        }
                    }
                }
                emit_grad9(g0, g1, g2, hit, bb.w, lane, lanes);
            }
        }
    }
}
