// D-SSIM colour loss, as 3DGS trains it: loss = (1 − λ)·L1 + λ·(1 − SSIM), means over scene pixels and channels,
// SSIM with an 11×11 Gaussian window (σ = 1.5), zero padding, C1 = 0.01², C2 = 0.03² (fused-ssim's formulation).
// Masked pixels count as black in both images and get no gradient, and so do the keyframe's pixels left out (alpha 0:
// crate::gpu::Target::Color). λ is frame.loss.z.
// Two passes over 16×16 tiles with a 5-pixel apron in workgroup memory:
//   partials: loads all three channels of the 26×26 apron once, then per channel writes contiguous SoA planes
//             a = ∂S/∂μx, b = ∂S/∂E[x²], c = ∂S/∂E[xy] (9 × pixels f32s, 36 B/px instead of 48 B/px);
//   gradient: reads coalesced SoA planes for each channel, applies symmetric unrolled 11-tap Gaussian weights,
//             and writes ∂ΣS/∂x = G∗a + 2x·G∗b + y·G∗c plus the L1 term into d_pixel.

// A tile without a scene pixel of its own (the capture's strip and band, a wearer's middle) has no partials and no
// gradient: both passes write its zeros and leave.

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> out_color: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> target_rgb: array<u32>;
@group(0) @binding(3) var<storage, read> mask: array<f32>;
@group(0) @binding(4) var<storage, read_write> partials: array<f32>;
@group(0) @binding(5) var<storage, read_write> d_pixel: array<vec4<f32>>;

const SIDE: u32 = 26u;
const APRON: u32 = 676u;
const ROWS: u32 = 416u;
const C1: f32 = 0.0001;
const C2: f32 = 0.0009;

// Symmetric 11-tap Gaussian weights (σ = 1.5): GW[t] == GW[10 - t], eliminating runtime indexing and 5/11 multiplies.
const GW0: f32 = 0.001028380;
const GW1: f32 = 0.007598758;
const GW2: f32 = 0.036000772;
const GW3: f32 = 0.109360690;
const GW4: f32 = 0.213005538;
const GW5: f32 = 0.266011725;

// 3 × 676 f32s each (8,112 B) + 416 vec4s (6,656 B) + 416 f32s (1,664 B) = 24,544 B <= 32 KB (Vulkan/DX12/Metal).
// ssim_partials holds all 3 channels of x in s_x and y in s_y; ssim_gradient reuses s_x for planes (a, b, c).
var<workgroup> s_x: array<f32, 2028>;
var<workgroup> s_y: array<f32, 2028>;
var<workgroup> s_h: array<vec4<f32>, 416>;
var<workgroup> s_h2: array<f32, 416>;
// Whether the tile holds a scene pixel.
var<workgroup> any_scene: atomic<u32>;

fn unpack_rgb(packed: u32) -> vec3<f32> {
    return vec3<f32>(f32(packed & 255u), f32((packed >> 8u) & 255u), f32((packed >> 16u) & 255u)) * (1.0 / 255.0);
}

fn target_src_index(x: u32, y: u32, p: u32) -> u32 {
    if (frame.dof.z > 0.5) {
        let stride = u32(frame.dof.z);
        return (u32(frame.dof.y) + y * stride) * u32(frame.dof.w) + (u32(frame.dof.x) + x * stride);
    }
    return p;
}

@compute @workgroup_size(16, 16)
fn ssim_partials(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let ox = i32(wid.x * 16u) - 5;
    let oy = i32(wid.y * 16u) - 5;
    let px = i32(wid.x * 16u + lid.x);
    let py = i32(wid.y * 16u + lid.y);
    let w = i32(frame.size.x);
    let h = i32(frame.size.y);

    let full_mask = frame.far.w > 0.5 && frame.loss.y <= 0.0;
    let plane = frame.size.x * frame.size.y;
    let inside = px < w && py < h;
    var p = 0u;
    var is_scene = false;
    if (inside) {
        p = u32(py) * frame.size.x + u32(px);
        let sp = target_src_index(u32(px), u32(py), p);
        let mp = select(p, sp, full_mask);
        is_scene = mask[mp] >= 0.5 && (target_rgb[sp] >> 24u) != 0u;
    }
    if (li == 0u) {
        atomicStore(&any_scene, 0u);
    }
    workgroupBarrier();
    if (is_scene) {
        atomicStore(&any_scene, 1u);
    }
    if (workgroupUniformLoad(&any_scene) == 0u) {
        if (inside) {
            for (var k = 0u; k < 9u; k++) {
                partials[k * plane + p] = 0.0;
            }
        }
        return;
    }

    // Load all 3 channels of the 26×26 apron once (1× global memory traffic instead of 3×).
    for (var k = li; k < APRON; k += 256u) {
        let x = ox + i32(k % SIDE);
        let y = oy + i32(k / SIDE);
        var xv = vec3<f32>(0.0);
        var yv = vec3<f32>(0.0);
        if (x >= 0 && y >= 0 && x < w && y < h) {
            let q = u32(y) * frame.size.x + u32(x);
            let sq = target_src_index(u32(x), u32(y), q);
            let mq = select(q, sq, full_mask);
            if (mask[mq] >= 0.5) {
                let packed = target_rgb[sq];
                if ((packed >> 24u) != 0u) {
                    xv = out_color[q].xyz;
                    yv = unpack_rgb(packed);
                }
            }
        }
        s_x[k] = xv.x;
        s_x[APRON + k] = xv.y;
        s_x[2u * APRON + k] = xv.z;
        s_y[k] = yv.x;
        s_y[APRON + k] = yv.y;
        s_y[2u * APRON + k] = yv.z;
    }
    workgroupBarrier();

    var pa = vec3<f32>(0.0);
    var pb = vec3<f32>(0.0);
    var pc = vec3<f32>(0.0);
    let r0 = lid.y * 16u + lid.x;
    for (var ch = 0u; ch < 3u; ch++) {
        if (ch > 0u) {
            workgroupBarrier();
        }
        let off = ch * APRON;
        for (var k = li; k < ROWS; k += 256u) {
            let b = off + (k / 16u) * SIDE + (k % 16u);
            let x0 = s_x[b];       let x10 = s_x[b + 10u];
            let y0 = s_y[b];       let y10 = s_y[b + 10u];
            let x1 = s_x[b + 1u];  let x9  = s_x[b + 9u];
            let y1 = s_y[b + 1u];  let y9  = s_y[b + 9u];
            let x2 = s_x[b + 2u];  let x8  = s_x[b + 8u];
            let y2 = s_y[b + 2u];  let y8  = s_y[b + 8u];
            let x3 = s_x[b + 3u];  let x7  = s_x[b + 7u];
            let y3 = s_y[b + 3u];  let y7  = s_y[b + 7u];
            let x4 = s_x[b + 4u];  let x6  = s_x[b + 6u];
            let y4 = s_y[b + 4u];  let y6  = s_y[b + 6u];
            let x5 = s_x[b + 5u];  let y5  = s_y[b + 5u];

            let acc = GW0 * vec4<f32>(x0 + x10, y0 + y10, x0 * x0 + x10 * x10, y0 * y0 + y10 * y10)
                    + GW1 * vec4<f32>(x1 + x9,  y1 + y9,  x1 * x1 + x9 * x9,   y1 * y1 + y9 * y9)
                    + GW2 * vec4<f32>(x2 + x8,  y2 + y8,  x2 * x2 + x8 * x8,   y2 * y2 + y8 * y8)
                    + GW3 * vec4<f32>(x3 + x7,  y3 + y7,  x3 * x3 + x7 * x7,   y3 * y3 + y7 * y7)
                    + GW4 * vec4<f32>(x4 + x6,  y4 + y6,  x4 * x4 + x6 * x6,   y4 * y4 + y6 * y6)
                    + GW5 * vec4<f32>(x5,       y5,       x5 * x5,             y5 * y5);
            let axy = GW0 * (x0 * y0 + x10 * y10)
                    + GW1 * (x1 * y1 + x9 * y9)
                    + GW2 * (x2 * y2 + x8 * y8)
                    + GW3 * (x3 * y3 + x7 * y7)
                    + GW4 * (x4 * y4 + x6 * y6)
                    + GW5 * (x5 * y5);
            s_h[k] = acc;
            s_h2[k] = axy;
        }
        workgroupBarrier();
        let st = GW0 * (s_h[r0] + s_h[r0 + 160u])
               + GW1 * (s_h[r0 + 16u] + s_h[r0 + 144u])
               + GW2 * (s_h[r0 + 32u] + s_h[r0 + 128u])
               + GW3 * (s_h[r0 + 48u] + s_h[r0 + 112u])
               + GW4 * (s_h[r0 + 64u] + s_h[r0 + 96u])
               + GW5 * s_h[r0 + 80u];
        let exy = GW0 * (s_h2[r0] + s_h2[r0 + 160u])
                + GW1 * (s_h2[r0 + 16u] + s_h2[r0 + 144u])
                + GW2 * (s_h2[r0 + 32u] + s_h2[r0 + 128u])
                + GW3 * (s_h2[r0 + 48u] + s_h2[r0 + 112u])
                + GW4 * (s_h2[r0 + 64u] + s_h2[r0 + 96u])
                + GW5 * s_h2[r0 + 80u];
        let mx = st.x;
        let my = st.y;
        let a = 2.0 * mx * my + C1;
        let b = 2.0 * (exy - mx * my) + C2;
        let c = mx * mx + my * my + C1;
        let d = (st.z - mx * mx) + (st.w - my * my) + C2;
        let cd = c * d;
        let s = a * b / cd;
        // Divided only by c ≥ C1 and d ≳ C2 (fused-ssim's algebra, cpu::ssim_partials): a and b cross zero in
        // anti-correlated windows and with negative rendered colour, where S/a and S/b were 0/0.
        pa[ch] = 2.0 * my * (b - a) / cd - 2.0 * mx * s * (1.0 / c - 1.0 / d);
        pb[ch] = -s / d;
        pc[ch] = 2.0 * a / cd;
    }

    if (inside) {
        if (!is_scene) {
            pa = vec3<f32>(0.0);
            pb = vec3<f32>(0.0);
            pc = vec3<f32>(0.0);
        }
        partials[p] = pa.x;
        partials[plane + p] = pb.x;
        partials[2u * plane + p] = pc.x;
        partials[3u * plane + p] = pa.y;
        partials[4u * plane + p] = pb.y;
        partials[5u * plane + p] = pc.y;
        partials[6u * plane + p] = pa.z;
        partials[7u * plane + p] = pb.z;
        partials[8u * plane + p] = pc.z;
    }
}

@compute @workgroup_size(16, 16)
fn ssim_gradient(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let ox = i32(wid.x * 16u) - 5;
    let oy = i32(wid.y * 16u) - 5;
    let px = i32(wid.x * 16u + lid.x);
    let py = i32(wid.y * 16u + lid.y);
    let w = i32(frame.size.x);
    let h = i32(frame.size.y);
    let plane = frame.size.x * frame.size.y;

    var is_scene = false;
    var p_self = 0u;
    var oc = vec3<f32>(0.0);
    var tc = vec3<f32>(0.0);
    if (px < w && py < h) {
        p_self = u32(py) * frame.size.x + u32(px);
        let sp = target_src_index(u32(px), u32(py), p_self);
        let mp = select(p_self, sp, frame.far.w > 0.5 && frame.loss.y <= 0.0);
        if (mask[mp] >= 0.5) {
            let packed = target_rgb[sp];
            if ((packed >> 24u) != 0u) {
                is_scene = true;
                oc = out_color[p_self].xyz;
                tc = unpack_rgb(packed);
            }
        }
    }

    if (li == 0u) {
        atomicStore(&any_scene, 0u);
    }
    workgroupBarrier();
    if (is_scene) {
        atomicStore(&any_scene, 1u);
    }
    if (workgroupUniformLoad(&any_scene) == 0u) {
        if (px < w && py < h) {
            d_pixel[p_self] = vec4<f32>(0.0);
        }
        return;
    }

    var dssim = vec3<f32>(0.0);
    let r0 = lid.y * 16u + lid.x;
    for (var ch = 0u; ch < 3u; ch++) {
        if (ch > 0u) {
            workgroupBarrier();
        }
        let pa_off = (3u * ch) * plane;
        let pb_off = pa_off + plane;
        let pc_off = pb_off + plane;
        for (var k = li; k < APRON; k += 256u) {
            let x = ox + i32(k % SIDE);
            let y = oy + i32(k / SIDE);
            var va = 0.0;
            var vb = 0.0;
            var vc = 0.0;
            if (x >= 0 && y >= 0 && x < w && y < h) {
                let p = u32(y) * frame.size.x + u32(x);
                va = partials[pa_off + p];
                vb = partials[pb_off + p];
                vc = partials[pc_off + p];
            }
            s_x[k] = va;
            s_x[APRON + k] = vb;
            s_x[2u * APRON + k] = vc;
        }
        workgroupBarrier();
        for (var k = li; k < ROWS; k += 256u) {
            let ba = (k / 16u) * SIDE + (k % 16u);
            let bb = APRON + ba;
            let bc = 2u * APRON + ba;
            let acc = GW0 * vec4<f32>(s_x[ba] + s_x[ba + 10u], s_x[bb] + s_x[bb + 10u], s_x[bc] + s_x[bc + 10u], 0.0)
                    + GW1 * vec4<f32>(s_x[ba + 1u] + s_x[ba + 9u], s_x[bb + 1u] + s_x[bb + 9u], s_x[bc + 1u] + s_x[bc + 9u], 0.0)
                    + GW2 * vec4<f32>(s_x[ba + 2u] + s_x[ba + 8u], s_x[bb + 2u] + s_x[bb + 8u], s_x[bc + 2u] + s_x[bc + 8u], 0.0)
                    + GW3 * vec4<f32>(s_x[ba + 3u] + s_x[ba + 7u], s_x[bb + 3u] + s_x[bb + 7u], s_x[bc + 3u] + s_x[bc + 7u], 0.0)
                    + GW4 * vec4<f32>(s_x[ba + 4u] + s_x[ba + 6u], s_x[bb + 4u] + s_x[bb + 6u], s_x[bc + 4u] + s_x[bc + 6u], 0.0)
                    + GW5 * vec4<f32>(s_x[ba + 5u], s_x[bb + 5u], s_x[bc + 5u], 0.0);
            s_h[k] = acc;
        }
        workgroupBarrier();
        let g = GW0 * (s_h[r0] + s_h[r0 + 160u])
              + GW1 * (s_h[r0 + 16u] + s_h[r0 + 144u])
              + GW2 * (s_h[r0 + 32u] + s_h[r0 + 128u])
              + GW3 * (s_h[r0 + 48u] + s_h[r0 + 112u])
              + GW4 * (s_h[r0 + 64u] + s_h[r0 + 96u])
              + GW5 * s_h[r0 + 80u];
        dssim[ch] = g.x + 2.0 * oc[ch] * g.y + tc[ch] * g.z;
    }

    if (is_scene) {
        let diff = oc - tc;
        let lambda = frame.loss.z;
        let k = frame.loss.x / (3.0 * max(frame.loss.w, 1.0));
        // With birth statistics, the pixel's colour error rides in the depth slot (common.wgsl stats_mode).
        let error = select(0.0, dot(abs(diff), vec3<f32>(1.0 / 3.0)), stats_mode() == STATS_COLOR);
        d_pixel[p_self] = vec4<f32>(k * ((1.0 - lambda) * sign(diff) - lambda * dssim), error);
    } else if (px < w && py < h) {
        d_pixel[p_self] = vec4<f32>(0.0);
    }
}
