// Forward for training devices (lab switch crate::train::Settings::nested_forward, crate::gpu::Gpu::nested_forward):
// raster_forward.wgsl's `forward` with the same entries in the same order, the same math and the same outputs, but its
// loop nested as CUDA rasterisers write it (an outer loop over batches of TILE_PIXELS entries, stopping once every
// pixel of the tile is done, and an inner loop over the batch from which each pixel leaves as soon as it is done),
// plus an early MIN_POWER gate before SFU exp().
// `forward_nested_depth` (8×8 tiles, off D3D12) uses load_depth (no RGB load or s_c SMEM) and skips RGB accumulation.
// Not in the viewers' module: `forward` stays flattened there because D3D's FXC took 40 s to compile the nested form.

@group(0) @binding(4) var<storage, read_write> out_color: array<vec4<f32>>;

var<workgroup> done_count: atomic<u32>;

// A colour step's loss mask (crate::gpu::Gpu::set_mask), for `forward_nested_scene`.
@group(0) @binding(6) var<storage, read> mask: array<f32>;

@compute @workgroup_size(TILE, TILE)
fn forward_nested(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    walk(wid, lid, li, px < frame.size.x && py < frame.size.y);
}

// `forward_nested` for a colour step: a pixel outside the loss mask shows only the background, as no loss, gradient or
// statistic of the step reads it (the losses take a masked pixel as black, the backward passes skip one without gradient).
@compute @workgroup_size(TILE, TILE)
fn forward_nested_scene(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    var shows = px < frame.size.x && py < frame.size.y;
    if (shows) {
        // A resident sub-view under its keyframe's own mask (ssim.wgsl's target_src_index).
        var q = py * frame.size.x + px;
        if (frame.far.w > 0.5 && frame.dof.z > 0.5) {
            let stride = u32(frame.dof.z);
            q = (u32(frame.dof.y) + py * stride) * u32(frame.dof.w) + u32(frame.dof.x) + px * stride;
        }
        shows = mask[q] > 0.0;
    }
    walk(wid, lid, li, shows);
}

// The tile's walk; a pixel that does not show (`shows` false) blends nothing.
fn walk(wid: vec3<u32>, lid: vec3<u32>, li: u32, shows: bool) {
    let tile = wid.x + wid.y * frame.size.z;
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    let inside = px < frame.size.x && py < frame.size.y;
    let first = ranges[2u * tile];
    let end = ranges[2u * tile + 1u];
    if (li == 0u) {
        atomicStore(&done_count, 0u);
    }
    workgroupBarrier();
    var done = !shows;
    if (done) {
        atomicAdd(&done_count, 1u);
    }
    var t = 1.0;
    var color = vec3<f32>(0.0);
    var depth = 0.0;
    var last = first;
    let pix = vec2<f32>(f32(px), f32(py));
    for (var b0 = first; b0 < end; b0 += TILE_PIXELS) {
        // Every pixel done: stop. The uniform load is also the barrier after which the previous batch may be replaced.
        if (workgroupUniformLoad(&done_count) == TILE_PIXELS) {
            break;
        }
        if (b0 + li < end) {
            load(li, b0 + li);
        }
        workgroupBarrier();
        let count = min(end - b0, TILE_PIXELS);
        for (var j = 0u; j < count; j++) {
            if (done) {
                break;
            }
            let a = s_a[j];
            let bb = s_b[j];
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
                        color += s_c[j].xyz * alpha * t;
                        depth += bb.z * alpha * t;
                        t = next;
                        last = b0 + j + 1u;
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

// Depth-only training forward (8×8 tiles): loads only conic/opacity/depth via load_depth (saving 1/3 projected
// bandwidth and 1/3 shared memory), skips RGB blending, and writes depth into out_color[p].w.
@compute @workgroup_size(TILE, TILE)
fn forward_nested_depth(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let tile = wid.x + wid.y * frame.size.z;
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    let inside = px < frame.size.x && py < frame.size.y;
    let first = ranges[2u * tile];
    let end = ranges[2u * tile + 1u];
    if (li == 0u) {
        atomicStore(&done_count, 0u);
    }
    workgroupBarrier();
    var done = !inside;
    if (done) {
        atomicAdd(&done_count, 1u);
    }
    var t = 1.0;
    var depth = 0.0;
    var last = first;
    let pix = vec2<f32>(f32(px), f32(py));
    for (var b0 = first; b0 < end; b0 += TILE_PIXELS) {
        if (workgroupUniformLoad(&done_count) == TILE_PIXELS) {
            break;
        }
        if (b0 + li < end) {
            load_depth(li, b0 + li);
        }
        workgroupBarrier();
        let count = min(end - b0, TILE_PIXELS);
        for (var j = 0u; j < count; j++) {
            if (done) {
                break;
            }
            let a = s_a[j];
            let bb = s_b[j];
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
                        depth += bb.z * alpha * t;
                        t = next;
                        last = b0 + j + 1u;
                    }
                }
            }
        }
    }
    if (inside) {
        let p = py * frame.size.x + px;
        out_color[p] = vec4<f32>(0.0, 0.0, 0.0, depth);
        out_state[p] = vec2<u32>(bitcast<u32>(t), last);
    }
}
