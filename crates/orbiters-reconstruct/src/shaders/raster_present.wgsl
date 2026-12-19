// A viewer's forward pass that writes its picture itself (batch 1229, kernels; after common.wgsl, sky_lookup.wgsl and raster.wgsl):
// raster_forward.wgsl's blending, the sky map's composite (sky_composite.wgsl) and present.wgsl or present_alpha.wgsl in one
// kernel, with the same arithmetic in the same order, so the picture is theirs. No colour or state buffer is written or read
// back: a viewer that shows the picture needs neither, and three full-picture passes become one.

@group(0) @binding(9) var target_image: texture_storage_2d<rgba8unorm, write>;

var<workgroup> done_count: atomic<u32>;

// The tile's blending at this invocation's pixel: (colour over the background and the sky map, transmittance left).
fn blend_tile(wid: vec3<u32>, lid: vec3<u32>, li: u32) -> vec4<f32> {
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
    let pix = vec2<f32>(f32(px), f32(py));
    for (var e = first; e < end; e++) {
        let slot = (e - first) & (TILE_PIXELS - 1u);
        if (slot == 0u) {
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
            let alpha = min(MAX_ALPHA, bb.y * exp(min(power, 0.0)));
            if (power <= 0.0 && alpha >= MIN_ALPHA) {
                let next = t * (1.0 - alpha);
                if (next < MIN_T) {
                    done = true;
                    atomicAdd(&done_count, 1u);
                } else {
                    color += s_c[slot].xyz * alpha * t;
                    t = next;
                }
            }
        }
    }
    // As raster_forward.wgsl stores it, then as sky_composite.wgsl adds the sky map where there is one.
    var c = color + t * frame.background.xyz;
    if (u32(frame.horizon.w) != 0u) {
        let behind = background_at(f32(px), f32(py));
        c = c + t * (behind - frame.background.xyz);
    }
    return vec4<f32>(c, t);
}

@compute @workgroup_size(TILE, TILE)
fn forward_present(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let c = blend_tile(wid, lid, li);
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    if (px < frame.size.x && py < frame.size.y) {
        textureStore(target_image, vec2<i32>(i32(px), i32(py)), vec4<f32>(clamp(c.xyz, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0));
    }
}

@compute @workgroup_size(TILE, TILE)
fn forward_present_alpha(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let c = blend_tile(wid, lid, li);
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    if (px < frame.size.x && py < frame.size.y) {
        let alpha = clamp(1.0 - c.w, 0.0, 1.0);
        textureStore(target_image, vec2<i32>(i32(px), i32(py)), vec4<f32>(clamp(c.xyz, vec3<f32>(0.0), vec3<f32>(alpha)), alpha));
    }
}
