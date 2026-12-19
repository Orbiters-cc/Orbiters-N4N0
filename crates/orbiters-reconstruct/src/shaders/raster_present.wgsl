// A viewer's forward pass that writes its picture itself (batch 1229, kernels; after common.wgsl, sky_lookup.wgsl and raster.wgsl):
// raster_forward.wgsl's blending, the sky map's composite (sky_composite.wgsl) and present.wgsl or present_alpha.wgsl in one
// kernel, with the same arithmetic in the same order, so the picture is theirs. No colour or state buffer is written or read
// back: a viewer that shows the picture needs neither, and three full-picture passes become one.

@group(0) @binding(9) var target_image: texture_storage_2d<rgba8unorm, write>;

var<workgroup> done_count: atomic<u32>;

// An entry's weight at a pixel as raster_forward.wgsl computes it, or -1 where it is not blended there (under 1/255, or past its edge).
fn entry_weight(slot: u32, pix: vec2<f32>) -> f32 {
    let a = s_a[slot];
    let bb = s_b[slot];
    let d = pix - a.xy;
    let power = -0.5 * (a.z * d.x * d.x + bb.x * d.y * d.y) - a.w * d.x * d.y;
    let alpha = min(MAX_ALPHA, bb.y * exp(min(power, 0.0)));
    return select(-1.0, alpha, power <= 0.0 && alpha >= MIN_ALPHA);
}

// raster_forward.wgsl's blending of one entry of weight `alpha` (-1: none) into the pixel's colour and transmittance.
fn blend_entry(slot: u32, alpha: f32, t: ptr<function, f32>, color: ptr<function, vec3<f32>>, done: ptr<function, bool>) {
    if (alpha < 0.0 || *done) {
        return;
    }
    let next = *t * (1.0 - alpha);
    if (next < MIN_T) {
        *done = true;
        atomicAdd(&done_count, 1u);
    } else {
        *color += s_c[slot].xyz * alpha * *t;
        *t = next;
    }
}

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
    // Four entries at a time: their weights first (independent loads and exponentials, which the GPU overlaps instead of waiting on
    // each in turn: a tile's list is walked one entry after another, so its length, not the work, sets the time), then blended one
    // after another in list order with raster_forward.wgsl's own tests, so every pixel is what it was. Batches hold a multiple of four.
    for (var e = first; e < end; e += 4u) {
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
            // Past the list's end a weight is -1: not shown. Written out four times, not as a loop over an array (D3D12's compiler
            // cannot unroll one that writes into an array by a variable index, memory of 0.3.11).
            let w0 = entry_weight(slot, pix);
            let w1 = select(-1.0, entry_weight(slot + 1u, pix), e + 1u < end);
            let w2 = select(-1.0, entry_weight(slot + 2u, pix), e + 2u < end);
            let w3 = select(-1.0, entry_weight(slot + 3u, pix), e + 3u < end);
            blend_entry(slot, w0, &t, &color, &done);
            blend_entry(slot + 1u, w1, &t, &color, &done);
            blend_entry(slot + 2u, w2, &t, &color, &done);
            blend_entry(slot + 3u, w3, &t, &color, &done);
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
