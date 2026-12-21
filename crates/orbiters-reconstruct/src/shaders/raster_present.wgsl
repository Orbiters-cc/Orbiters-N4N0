// A viewer's forward pass that writes its picture itself (batch 1229, kernels; after common.wgsl, sky_lookup.wgsl and raster.wgsl):
// raster_forward.wgsl's blending, the sky map's composite (sky_composite.wgsl) and present.wgsl or present_alpha.wgsl in one
// kernel, with the same arithmetic in the same order, so the picture is theirs. No colour or state buffer is written or read
// back: a viewer that shows the picture needs neither, and three full-picture passes become one.

@group(0) @binding(9) var target_image: texture_storage_2d<rgba8unorm, write>;

var<workgroup> done_count: atomic<u32>;

// Long tiles (batch 1229, kernels): a tile whose list is longer than LONG is not drawn by forward_present's workgroup, which would walk
// it alone, one entry after another, while the rest of the GPU waits (a picture seen small puts thousands of splats in each of a few
// hundred tiles). It is listed here ([0] the count, [1] whether the device has forward_present_long, which takes workgroups of 1024,
// then the tiles) and drawn by forward_present_long: SPLIT_LANES groups of the tile's
// pixels, each walking its own consecutive part of the list, their parts then laid one over the other in list order.
@group(0) @binding(10) var<storage, read_write> long_tiles: array<atomic<u32>>;
const LONG: u32 = 1024u;
const SPLIT_LANES: u32 = 4u;
// Entries a lane holds in the workgroup's memory at a time: the batch arrays of raster.wgsl, shared by the lanes.
const LANE_BATCH: u32 = TILE_PIXELS / SPLIT_LANES;
// forward_present_long's workgroups; each takes every LONG_GROUPS-th listed tile.
const LONG_GROUPS: u32 = 128u;

var<workgroup> tile_is_long: u32;

// An entry's weight at a pixel as raster_forward.wgsl computes it, or -1 where it is not blended there (under 1/255, or past its edge).
fn entry_weight(slot: u32, pix: vec2<f32>) -> f32 {
    let a = s_a[slot];
    let bb = s_b[slot];
    let d = pix - a.xy;
    if (bb.y < 0.0) {
        return shaped_weight(a.z, bb.y, d);
    }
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

// forward_present's invocations: two pixels each, rows y and y + TILE / 2 of a column, so an entry read from the workgroup's memory serves
// two pixels and each invocation has two chains of blending to overlap. Batches are HALF entries, one loaded by each invocation.
const HALF: u32 = TILE_PIXELS / 2u;

// An entry's weights at two pixels, each as entry_weight computes it.
fn entry_weights(slot: u32, upper: vec2<f32>, lower: vec2<f32>) -> vec2<f32> {
    let a = s_a[slot];
    let bb = s_b[slot];
    let d = upper - a.xy;
    let e = lower - a.xy;
    if (bb.y < 0.0) {
        return vec2<f32>(shaped_weight(a.z, bb.y, d), shaped_weight(a.z, bb.y, e));
    }
    let power = -0.5 * (a.z * d.x * d.x + bb.x * d.y * d.y) - a.w * d.x * d.y;
    let alpha = min(MAX_ALPHA, bb.y * exp(min(power, 0.0)));
    let power_e = -0.5 * (a.z * e.x * e.x + bb.x * e.y * e.y) - a.w * e.x * e.y;
    let alpha_e = min(MAX_ALPHA, bb.y * exp(min(power_e, 0.0)));
    return vec2<f32>(select(-1.0, alpha, power <= 0.0 && alpha >= MIN_ALPHA), select(-1.0, alpha_e, power_e <= 0.0 && alpha_e >= MIN_ALPHA));
}

struct TwoPixels {
    upper: vec4<f32>,
    lower: vec4<f32>,
}

// As sky_composite.wgsl adds the sky map where there is one, over what raster_forward.wgsl would have stored.
fn finished(px: u32, py: u32, color: vec3<f32>, t: f32) -> vec4<f32> {
    var c = color + t * frame.background.xyz;
    if (u32(frame.horizon.w) != 0u) {
        let behind = background_at(f32(px), f32(py));
        c = c + t * (behind - frame.background.xyz);
    }
    return vec4<f32>(c, t);
}

// The tile's blending at this invocation's two pixels: (colour over the background and the sky map, transmittance left) of each.
fn blend_tile(wid: vec3<u32>, lid: vec3<u32>, li: u32) -> TwoPixels {
    let tile = wid.x + wid.y * frame.size.z;
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    let qy = py + TILE / 2u;
    let inside = px < frame.size.x && py < frame.size.y;
    let inside_q = px < frame.size.x && qy < frame.size.y;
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
    var done_q = !inside_q;
    if (done_q) {
        atomicAdd(&done_count, 1u);
    }
    var t = 1.0;
    var t_q = 1.0;
    var color = vec3<f32>(0.0);
    var color_q = vec3<f32>(0.0);
    let pix = vec2<f32>(f32(px), f32(py));
    let pix_q = vec2<f32>(f32(px), f32(qy));
    // Four entries at a time: their weights first (independent loads and exponentials, which the GPU overlaps instead of waiting on
    // each in turn: a tile's list is walked one entry after another, so its length, not the work, sets the time), then blended one
    // after another in list order with raster_forward.wgsl's own tests, so every pixel is what it was. Batches hold a multiple of four.
    for (var e = first; e < end; e += 4u) {
        let slot = (e - first) & (HALF - 1u);
        if (slot == 0u) {
            if (workgroupUniformLoad(&done_count) == TILE_PIXELS) {
                break;
            }
            if (e + li < end) {
                load(li, e + li);
            }
            workgroupBarrier();
        }
        if (!done || !done_q) {
            // Past the list's end a weight is -1: not shown. Written out four times, not as a loop over an array (D3D12's compiler
            // cannot unroll one that writes into an array by a variable index, memory of 0.3.11).
            let w0 = entry_weights(slot, pix, pix_q);
            let w1 = select(vec2<f32>(-1.0), entry_weights(slot + 1u, pix, pix_q), e + 1u < end);
            let w2 = select(vec2<f32>(-1.0), entry_weights(slot + 2u, pix, pix_q), e + 2u < end);
            let w3 = select(vec2<f32>(-1.0), entry_weights(slot + 3u, pix, pix_q), e + 3u < end);
            blend_entry(slot, w0.x, &t, &color, &done);
            blend_entry(slot, w0.y, &t_q, &color_q, &done_q);
            blend_entry(slot + 1u, w1.x, &t, &color, &done);
            blend_entry(slot + 1u, w1.y, &t_q, &color_q, &done_q);
            blend_entry(slot + 2u, w2.x, &t, &color, &done);
            blend_entry(slot + 2u, w2.y, &t_q, &color_q, &done_q);
            blend_entry(slot + 3u, w3.x, &t, &color, &done);
            blend_entry(slot + 3u, w3.y, &t_q, &color_q, &done_q);
        }
    }
    return TwoPixels(finished(px, py, color, t), finished(px, qy, color_q, t_q));
}

// forward_present's texel: opaque, clamped as present.wgsl clamps.
fn opaque(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(c.xyz, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// forward_present_alpha's: with transparency, as present_alpha.wgsl writes it.
fn see_through(c: vec4<f32>) -> vec4<f32> {
    let alpha = clamp(1.0 - c.w, 0.0, 1.0);
    return vec4<f32>(clamp(c.xyz, vec3<f32>(0.0), vec3<f32>(alpha)), alpha);
}

// Whether this workgroup's tile is long: then listed for forward_present_long, and nothing more here (the same answer in every invocation).
fn hand_over_long(wid: vec3<u32>, li: u32) -> bool {
    if (li == 0u) {
        let tile = wid.x + wid.y * frame.size.z;
        let first = ranges[2u * tile];
        let end = ranges[2u * tile + 1u];
        var is_long = 0u;
        if (end > first && end - first > LONG && atomicLoad(&long_tiles[1]) != 0u) {
            is_long = 1u;
            let at = atomicAdd(&long_tiles[0], 1u);
            atomicStore(&long_tiles[2u + at], tile);
        }
        tile_is_long = is_long;
    }
    return workgroupUniformLoad(&tile_is_long) != 0u;
}

@compute @workgroup_size(TILE, TILE / 2u)
fn forward_present(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (hand_over_long(wid, li)) {
        return;
    }
    let c = blend_tile(wid, lid, li);
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    if (px < frame.size.x && py < frame.size.y) {
        textureStore(target_image, vec2<i32>(i32(px), i32(py)), opaque(c.upper));
    }
    if (px < frame.size.x && py + TILE / 2u < frame.size.y) {
        textureStore(target_image, vec2<i32>(i32(px), i32(py + TILE / 2u)), opaque(c.lower));
    }
}

@compute @workgroup_size(TILE, TILE / 2u)
fn forward_present_alpha(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (hand_over_long(wid, li)) {
        return;
    }
    let c = blend_tile(wid, lid, li);
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    if (px < frame.size.x && py < frame.size.y) {
        textureStore(target_image, vec2<i32>(i32(px), i32(py)), see_through(c.upper));
    }
    if (px < frame.size.x && py + TILE / 2u < frame.size.y) {
        textureStore(target_image, vec2<i32>(i32(px), i32(py + TILE / 2u)), see_through(c.lower));
    }
}

// Each lane's part of a long tile at each pixel: (colour, transmittance left), lane by lane.
var<workgroup> lane_parts: array<vec4<f32>, 1024>;
var<workgroup> long_tile: u32;
var<workgroup> long_count: u32;

// A long tile's blending at a pixel, as blend_tile's: lane `lid.z` walks entries [lo, hi) of the tile's list (a quarter of it, four at a
// time), then lane 0's invocations lay the parts one over the other in list order and write the pixel as forward_present (or its alpha
// version) does. Each lane stops where its own part covers the pixel;
// a pixel the parts before already covered (transmittance under MIN_T, 1e-4) takes less than 1e-4 of the parts after it, where the
// walk of one list would have stopped: under a thousandth of a step of 255.
fn blend_long(k: u32, lid: vec3<u32>, li: u32, alpha_out: bool) {
    if (li == 0u) {
        long_tile = atomicLoad(&long_tiles[2u + k]);
        atomicStore(&done_count, 0u);
    }
    let tile = workgroupUniformLoad(&long_tile);
    let tx = tile % frame.size.z;
    let ty = tile / frame.size.z;
    let px = tx * TILE + lid.x;
    let py = ty * TILE + lid.y;
    let inside = px < frame.size.x && py < frame.size.y;
    let first = ranges[2u * tile];
    let n = ranges[2u * tile + 1u] - first;
    // A multiple of four: the lanes' batches hold LANE_BATCH entries and are walked four at a time.
    let part = ((n + SPLIT_LANES - 1u) / SPLIT_LANES + 3u) & ~3u;
    let lane = lid.z;
    let pixel = lid.x + lid.y * TILE;
    let lo = first + min(lane * part, n);
    let hi = first + min((lane + 1u) * part, n);
    var done = !inside;
    if (done) {
        atomicAdd(&done_count, 1u);
    }
    var t = 1.0;
    var color = vec3<f32>(0.0);
    let pix = vec2<f32>(f32(px), f32(py));
    for (var s = 0u; s < part; s += 4u) {
        let slot = lane * LANE_BATCH + (s & (LANE_BATCH - 1u));
        if ((s & (LANE_BATCH - 1u)) == 0u) {
            if (workgroupUniformLoad(&done_count) == TILE_PIXELS * SPLIT_LANES) {
                break;
            }
            if (pixel < LANE_BATCH && lo + s + pixel < hi) {
                load(lane * LANE_BATCH + pixel, lo + s + pixel);
            }
            workgroupBarrier();
        }
        if (!done) {
            let e = lo + s;
            let w0 = select(-1.0, entry_weight(slot, pix), e < hi);
            let w1 = select(-1.0, entry_weight(slot + 1u, pix), e + 1u < hi);
            let w2 = select(-1.0, entry_weight(slot + 2u, pix), e + 2u < hi);
            let w3 = select(-1.0, entry_weight(slot + 3u, pix), e + 3u < hi);
            blend_entry(slot, w0, &t, &color, &done);
            blend_entry(slot + 1u, w1, &t, &color, &done);
            blend_entry(slot + 2u, w2, &t, &color, &done);
            blend_entry(slot + 3u, w3, &t, &color, &done);
        }
    }
    workgroupBarrier();
    lane_parts[li] = vec4<f32>(color, t);
    workgroupBarrier();
    var c = vec3<f32>(0.0);
    var left = 1.0;
    if (lane == 0u) {
        for (var z = 0u; z < SPLIT_LANES; z++) {
            let p = lane_parts[z * TILE_PIXELS + pixel];
            c += left * p.xyz;
            left *= p.w;
        }
        let whole = finished(px, py, c, left);
        if (inside) {
            textureStore(target_image, vec2<i32>(i32(px), i32(py)), select(opaque(whole), see_through(whole), alpha_out));
        }
    }
    // Before the next tile's first invocation writes the next tile and count.
    workgroupBarrier();
}

fn long_tiles_listed(li: u32) -> u32 {
    if (li == 0u) {
        long_count = atomicLoad(&long_tiles[0]);
    }
    return workgroupUniformLoad(&long_count);
}

@compute @workgroup_size(TILE, TILE, SPLIT_LANES)
fn forward_present_long(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let count = long_tiles_listed(li);
    for (var k = wid.x; k < count; k += LONG_GROUPS) {
        blend_long(k, lid, li, false);
    }
}

@compute @workgroup_size(TILE, TILE, SPLIT_LANES)
fn forward_present_long_alpha(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let count = long_tiles_listed(li);
    for (var k = wid.x; k < count; k += LONG_GROUPS) {
        blend_long(k, lid, li, true);
    }
}
