// A viewer's forward pass that writes its picture itself (batch 1229, kernels; after common.wgsl, sky_lookup.wgsl and raster.wgsl):
// raster_forward.wgsl's blending, the sky map's composite (sky_composite.wgsl) and present.wgsl or present_alpha.wgsl in one
// kernel, with the same arithmetic in the same order, so the picture is theirs. No colour or state buffer is written or read
// back: a viewer that shows the picture needs neither, and three full-picture passes become one.
//
// Bands: a tile's rows go two by two (BAND_ROWS), and each entry loaded says which bands it can reach at all (the projection's own
// test, `tile_hit`, over the band's pixel centres, with a margin above the float errors of both): the pixels of a band it cannot reach
// skip it, where raster_forward.wgsl would have found its weight under 1/255 and left them as they were. A splat a few pixels across
// is evaluated by the rows it covers instead of all sixteen.

@group(0) @binding(9) var target_image: texture_storage_2d<rgba8unorm, write>;

const BAND_ROWS: u32 = 2u;
const BANDS: u32 = TILE / BAND_ROWS;

var<workgroup> done_count: atomic<u32>;
// Per batch entry: the bands of the tile it can reach (bit k: rows BAND_ROWS·k to BAND_ROWS·k + BAND_ROWS − 1).
var<workgroup> s_bands: array<u32, TILE_PIXELS>;

// The smallest q = dᵀ·conic·d over the pixel centres of rows `y0`..`y0 + rows − 1` and every column of the tile, d from the mean
// (`lo` the first pixel's offset from it): common.wgsl's `tile_hit` minimum over that rectangle.
fn least_q(lo: vec2<f32>, size: vec2<f32>, conic: vec3<f32>) -> f32 {
    let hi = lo + size;
    if (lo.x <= 0.0 && hi.x >= 0.0 && lo.y <= 0.0 && hi.y >= 0.0) {
        return 0.0;
    }
    var best = 3.4e38;
    for (var k = 0u; k < 2u; k++) {
        let dx = select(lo.x, hi.x, k == 1u);
        let dy = clamp(-conic.y * dx / conic.z, lo.y, hi.y);
        best = min(best, conic.x * dx * dx + 2.0 * conic.y * dx * dy + conic.z * dy * dy);
        let ey = select(lo.y, hi.y, k == 1u);
        let ex = clamp(-conic.y * ey / conic.x, lo.x, hi.x);
        best = min(best, conic.x * ex * ex + 2.0 * conic.y * ex * ey + conic.z * ey * ey);
    }
    return best;
}

// raster.wgsl's `load`, and the bands of tile (tx, ty) the entry reaches.
fn load_bands(slot: u32, entry: u32, tx: u32, ty: u32) {
    load(slot, entry);
    let a = s_a[slot];
    let b = s_b[slot];
    let m = a.xy;
    let conic = vec3<f32>(a.z, a.w, b.x);
    // The forward blends it where opacity·exp(−q/2) ≥ MIN_ALPHA, so within q ≤ tau (alpha_reach without its 3.33 σ cap: the tile list
    // already stops there, inside a tile the pixels keep it as far as their own test does). The margin keeps every pixel the forward
    // would blend it into, rounding of either computation included: a few units in the last place of the largest term of q, which for
    // a long thin splat seen edge on are far larger than q itself (they cancel), hence the bound from the terms' own sizes over the band.
    let tau = 2.0 * log(max(b.y / MIN_ALPHA, 1.0));
    let corner = vec2<f32>(f32(tx * TILE), f32(ty * TILE)) - m;
    let size = vec2<f32>(f32(TILE - 1u), f32(BAND_ROWS - 1u));
    var bands = 0u;
    for (var k = 0u; k < BANDS; k++) {
        let lo = corner + vec2<f32>(0.0, f32(k * BAND_ROWS));
        let far = max(abs(lo), abs(lo + size));
        let terms = abs(conic.x) * far.x * far.x + 2.0 * abs(conic.y) * far.x * far.y + abs(conic.z) * far.y * far.y;
        let reach = tau + 1e-3 * (1.0 + tau) + 4e-6 * terms;
        if (least_q(lo, size, conic) <= reach) {
            bands |= 1u << k;
        }
    }
    s_bands[slot] = bands;
}

// The tile's blending at this invocation's pixel: (colour over the background and the sky map, transmittance left).
fn blend_tile(wid: vec3<u32>, lid: vec3<u32>, li: u32) -> vec4<f32> {
    let tile = wid.x + wid.y * frame.size.z;
    let px = wid.x * TILE + lid.x;
    let py = wid.y * TILE + lid.y;
    let inside = px < frame.size.x && py < frame.size.y;
    let band = 1u << (lid.y / BAND_ROWS);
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
                load_bands(li, e + li, wid.x, wid.y);
            }
            workgroupBarrier();
        }
        if (!done && (s_bands[slot] & band) != 0u) {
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
