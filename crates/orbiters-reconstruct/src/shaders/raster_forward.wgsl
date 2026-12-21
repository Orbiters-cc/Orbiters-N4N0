// Forward: colour + depth per pixel (out_color: r, g, b, depth), the final transmittance and one past the last entry
// that contributed (out_state). Needs no subgroups, so viewers can run it on any device.

@group(0) @binding(4) var<storage, read_write> out_color: array<vec4<f32>>;

var<workgroup> done_count: atomic<u32>;

@compute @workgroup_size(TILE, TILE)
fn forward(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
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
    var color = vec3<f32>(0.0);
    var depth = 0.0;
    var last = first;
    let pix = vec2<f32>(f32(px), f32(py));
    // One loop over the tile's entries, a new batch every TILE_PIXELS (shaders compilers may unroll a loop with a known small
    // bound: D3D's FXC took 40 s over the nested form). No early exits but the uniform one at a batch start.
    for (var e = first; e < end; e++) {
        let slot = (e - first) & (TILE_PIXELS - 1u);
        if (slot == 0u) {
            // Every pixel done: stop. Else load the next batch (the uniform load is also the barrier that lets every
            // pixel finish the previous one).
            if (workgroupUniformLoad(&done_count) == TILE_PIXELS) {
                break;
            }
            if (e + li < end) {
                load(li, e + li);
            }
            workgroupBarrier();
        }
        if (!done) {
            let a = s_a[slot];
            let bb = s_b[slot];
            let d = pix - a.xy;
            let power = -0.5 * (a.z * d.x * d.x + bb.x * d.y * d.y) - a.w * d.x * d.y;
            var alpha = min(MAX_ALPHA, bb.y * exp(min(power, 0.0)));
            var shown = power <= 0.0 && alpha >= MIN_ALPHA;
            // A viewer's shaped splat (a lens of a shape: common.wgsl).
            if (bb.y < 0.0) {
                alpha = shaped_weight(a.z, bb.y, d);
                shown = alpha >= 0.0;
            }
            if (shown) {
                let next = t * (1.0 - alpha);
                if (next < MIN_T) {
                    done = true;
                    atomicAdd(&done_count, 1u);
                } else {
                    color += s_c[slot].xyz * alpha * t;
                    depth += bb.z * alpha * t;
                    t = next;
                    last = e + 1u;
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
