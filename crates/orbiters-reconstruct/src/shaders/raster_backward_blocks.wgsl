// Backward on 16×16 tiles with two pixels a thread (after raster_backward.wgsl, whose bindings and emit_* helpers it
// shares): 128 threads = 4 warps of 8×8 blocks, two consecutive vertical rows per thread so dx and horizontal conic
// terms are shared, SFU exp() is gated by power >= MIN_POWER, each warp skips batches/entries past its own warp_last,
// and plain colour steps use `backward_blocks_color` (no acc_d, no stats_mode branch, 9 atomic slots).

const HALF_TILE: u32 = TILE_PIXELS / 2u;

struct Pixel {
    t: f32,
    acc_c: vec3<f32>,
    acc_d: f32,
}

struct ColorPixel {
    t: f32,
    acc_c: vec3<f32>,
}

struct SharedX {
    dx: f32,
    ax_dx: f32,
    aw_dx: f32,
    base_x: f32,
    half_dx2: f32,
    half_c: f32,
}

fn shared_x(px_f: f32, a: vec4<f32>, bb_x: f32) -> SharedX {
    let dx = px_f - a.x;
    let ax_dx = a.z * dx;
    let aw_dx = a.w * dx;
    return SharedX(dx, ax_dx, aw_dx, -0.5 * ax_dx * dx, -0.5 * dx * dx, 0.5 * bb_x);
}

var<workgroup> tile_last_blocks: atomic<u32>;

// Generic two-pixel-per-thread backward on 16×16 tiles (handles arbitrary d_pixel and STATS_COLOR/STATS_DEPTH).
@diagnostic(off, subgroup_uniformity)
@compute @workgroup_size(HALF_TILE)
fn backward_blocks(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32, @builtin(subgroup_invocation_id) lane: u32, @builtin(subgroup_size) lanes: u32) {
    let tile = wid.x + wid.y * frame.size.z;
    let block = li / 32u;
    let lb = li % 32u;
    let px = wid.x * TILE + (block % 2u) * 8u + lb % 8u;
    let py0 = wid.y * TILE + (block / 2u) * 8u + 2u * (lb / 8u);
    let py1 = py0 + 1u;
    let in0 = px < frame.size.x && py0 < frame.size.y;
    let in1 = px < frame.size.x && py1 < frame.size.y;
    let first = ranges[2u * tile];
    var p0 = Pixel(1.0, vec3<f32>(0.0), 0.0);
    var p1 = Pixel(1.0, vec3<f32>(0.0), 0.0);
    var last0 = first;
    var last1 = first;
    var dp0 = vec4<f32>(0.0);
    var dp1 = vec4<f32>(0.0);
    if (in0) {
        let p = py0 * frame.size.x + px;
        let state = out_state[p];
        p0.t = bitcast<f32>(state.x);
        last0 = state.y;
        dp0 = d_pixel[p];
    }
    if (in1) {
        let p = py1 * frame.size.x + px;
        let state = out_state[p];
        p1.t = bitcast<f32>(state.x);
        last1 = state.y;
        dp1 = d_pixel[p];
    }
    let live0 = in0 && any(dp0 != vec4<f32>(0.0));
    let live1 = in1 && any(dp1 != vec4<f32>(0.0));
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
    let batches = (used_end - first + TILE_PIXELS - 1u) / TILE_PIXELS;
    for (var b = 0u; b < batches; b++) {
        let stop = used_end - b * TILE_PIXELS;
        let start = max(first, select(0u, stop - TILE_PIXELS, stop >= TILE_PIXELS));
        let count = stop - start;
        workgroupBarrier();
        if (li < count) {
            load(li, stop - 1u - li);
        }
        if (li + HALF_TILE < count) {
            load(li + HALF_TILE, stop - 1u - (li + HALF_TILE));
        }
        workgroupBarrier();
        if (warp_last > start) {
            let j0 = select(0u, stop - warp_last, warp_last < stop);
            for (var j = j0; j < count; j++) {
                let entry = stop - 1u - j;
                let a = s_a[j];
                let bb = s_b[j];
                let sx = shared_x(px_f, a, bb.x);
                let dy0 = py0_f - a.y;
                let dy1 = dy0 + 1.0;
                var g0 = vec4<f32>(0.0);
                var g1 = vec2<f32>(0.0);
                var g2 = vec4<f32>(0.0);
                var hit = false;
                if (live0 && entry < last0) {
                    let power = sx.base_x - dy0 * (sx.half_c * dy0 + sx.aw_dx);
                    if (power <= 0.0 && power >= MIN_POWER) {
                        let gauss = exp(power);
                        let raw = bb.y * gauss;
                        if (raw >= MIN_ALPHA) {
                            hit = true;
                            let alpha = min(MAX_ALPHA, raw);
                            let col = s_c[j].xyz;
                            let tb = p0.t / (1.0 - alpha);
                            let w = alpha * tb;
                            let st = stat_grads(dp0, w, bb.z);
                            g2 = st.g2;
                            let d_alpha = dot(st.dc, col - p0.acc_c) * tb + st.dz * (bb.z - p0.acc_d) * tb;
                            p0.acc_c = alpha * col + (1.0 - alpha) * p0.acc_c;
                            p0.acc_d = alpha * bb.z + (1.0 - alpha) * p0.acc_d;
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
                            let col = s_c[j].xyz;
                            let tb = p1.t / (1.0 - alpha);
                            let w = alpha * tb;
                            let st = stat_grads(dp1, w, bb.z);
                            g2 += st.g2;
                            let d_alpha = dot(st.dc, col - p1.acc_c) * tb + st.dz * (bb.z - p1.acc_d) * tb;
                            p1.acc_c = alpha * col + (1.0 - alpha) * p1.acc_c;
                            p1.acc_d = alpha * bb.z + (1.0 - alpha) * p1.acc_d;
                            p1.t = tb;
                            if (raw <= MAX_ALPHA) {
                                let d_power = d_alpha * raw;
                                g0 += d_power * vec4<f32>(sx.ax_dx + a.w * dy1, bb.x * dy1 + sx.aw_dx, sx.half_dx2, -sx.dx * dy1);
                                g1 += vec2<f32>(d_power * (-0.5 * dy1 * dy1), d_alpha * gauss);
                            }
                        }
                    }
                }
                emit_grad10(g0, g1, g2, hit, bb.w, lane, lanes);
            }
        }
    }
}

// Colour-only two-pixel-per-thread backward on 16×16 tiles (stats_mode == 0: no acc_d, no stats branch, 9 atomics).
@diagnostic(off, subgroup_uniformity)
@compute @workgroup_size(HALF_TILE)
fn backward_blocks_color(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32, @builtin(subgroup_invocation_id) lane: u32, @builtin(subgroup_size) lanes: u32) {
    let tile = wid.x + wid.y * frame.size.z;
    let block = li / 32u;
    let lb = li % 32u;
    let px = wid.x * TILE + (block % 2u) * 8u + lb % 8u;
    let py0 = wid.y * TILE + (block / 2u) * 8u + 2u * (lb / 8u);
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
    let batches = (used_end - first + TILE_PIXELS - 1u) / TILE_PIXELS;
    for (var b = 0u; b < batches; b++) {
        let stop = used_end - b * TILE_PIXELS;
        let start = max(first, select(0u, stop - TILE_PIXELS, stop >= TILE_PIXELS));
        let count = stop - start;
        workgroupBarrier();
        if (li < count) {
            load(li, stop - 1u - li);
        }
        if (li + HALF_TILE < count) {
            load(li + HALF_TILE, stop - 1u - (li + HALF_TILE));
        }
        workgroupBarrier();
        if (warp_last > start) {
            let j0 = select(0u, stop - warp_last, warp_last < stop);
            for (var j = j0; j < count; j++) {
                let entry = stop - 1u - j;
                let a = s_a[j];
                let bb = s_b[j];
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
                            let col = s_c[j].xyz;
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
                            let col = s_c[j].xyz;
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
