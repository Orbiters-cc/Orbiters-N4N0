// React Bits, Copyright (c) 2026 David Haz. MIT + Commons Clause (assets/licenses/react-bits.txt).
// Neon Glyphs (react-bits `NeonGlyphs.jsx`, its scene shader) in WGSL: a slab of 12 3D cell layers is stepped
// plane-by-plane in exact Z-layer order so every lane in a GPU wavefront evaluates the same Z-layer and skips
// empty cells coherently (eliminating per-pixel Z-jitter divergence and cutting iterations from 28/56 to 12).

struct Neon {
  // The target's size in pixels, the cell's size (in units of the target's height), the focal length.
  frame: vec4f,
  // The plane's axes; w: the slab's depth in cells, the scene's time, the glyphs' time.
  u: vec4f,
  v: vec4f,
  n: vec4f,
  // How many cells hold a glyph, the chance of a flash, the brightness, the seed.
  look: vec4f,
  // The atlas's columns and rows, how many glyphs, how far the intro is (seconds).
  atlas: vec4f,
  // How many colours; how many of the website's pixels (1.5 a point) one of this picture's is; unused; unused.
  count: vec4f,
  c0: vec4f,
  c1: vec4f,
  c2: vec4f,
  c3: vec4f,
  c4: vec4f,
}
@group(0) @binding(0) var<uniform> u: Neon;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;

const LAYERS: i32 = 12;

fn h21(p: vec2f) -> f32 {
  var q = fract(vec3f(p.x, p.y, p.x) * vec3f(0.1031, 0.1030, 0.0973));
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}

fn h31(p0: vec3f) -> f32 {
  var p = fract(p0 * vec3f(0.1031, 0.1030, 0.0973));
  p += dot(p, p.yxz + 33.33);
  return fract((p.x + p.y) * p.z);
}

fn h33(p0: vec3f) -> vec3f {
  var p = fract(p0 * vec3f(0.1031, 0.1030, 0.0973));
  p += dot(p, p.yxz + 33.33);
  return fract((p.xxy + p.yxx) * p.zyx);
}

fn pick(h: f32) -> vec3f {
  let idx = i32(clamp(floor(h * 5.0), 0.0, 4.0));
  var c = u.c0.rgb;
  c = select(c, u.c1.rgb, idx == 1);
  c = select(c, u.c2.rgb, idx == 2);
  c = select(c, u.c3.rgb, idx == 3);
  c = select(c, u.c4.rgb, idx == 4);
  return c;
}

fn glyph(id: f32, local: vec2f, lod: f32) -> f32 {
  let q = (floor(clamp(local, vec2f(0.0), vec2f(0.999)) * 14.0) + 0.5) / 14.0;
  let index = min(floor(id * u.atlas.z), u.atlas.z - 1.0);
  let row = floor(index / u.atlas.x);
  let column = index - u.atlas.x * row;
  // The atlas's first row is its top, as a canvas's.
  let uv = vec2f((column + q.x) / u.atlas.x, (row + 1.0 - q.y) / u.atlas.y);
  return textureSampleLevel(atlas, linear_clamp, uv, lod).r;
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let res = u.frame.xy;
  let frag = in.uv * res;
  let cell_size = u.frame.z;
  let focal = u.frame.w;
  let depth = u.u.w;
  let time = u.v.w;
  let glyph_time = u.n.w;
  let p = (frag - 0.5 * res) / res.y;
  let rd = normalize(vec3f(p, -focal));
  let U = u.u.xyz;
  let V = u.v.xyz;
  let N = u.n.xyz;
  let C = vec3f(0.0, 0.0, -focal);
  let dn = dot(rd, N);
  if (abs(dn) <= 1e-4) {
    return vec4f(0.0, 0.0, 0.0, 1.0);
  }
  let cn = dot(C, N);
  let inv_dn = 1.0 / dn;
  let flow = vec3f(0.9 * sin(time * 0.05), time * 0.22, 0.6 * sin(time * 0.037));
  let seed = u.look.w;

  // All 12 integer Z-cells whose midplanes lie inside the slab [-depth/2, +depth/2].
  // Because every lane steps the exact same Z-layer `k` together, adjacent pixels share the same cell
  // and skip empty cells (~90%) as whole GPU wavefronts without branch divergence.
  let cz0 = floor(-0.5 * depth - flow.z + 0.5);
  let lz0 = cz0 + 0.5 + flow.z;
  let t0 = (lz0 * cell_size + cn) * inv_dn;
  let dt = cell_size * inv_dn;
  let p0 = rd * t0 - C;
  let inv_cell_size = 1.0 / cell_size;
  var L_xy = vec2f(dot(p0, U), dot(p0, V)) * inv_cell_size;
  let dL_xy = vec2f(dot(rd, U), dot(rd, V)) * inv_dn;

  let right = normalize(cross(rd, vec3f(0.0, 1.0, 0.0)));
  let up = cross(right, rd);
  let proj_x = vec3f(dot(U, right), dot(V, right), dot(N, right));
  let proj_y = vec3f(dot(U, up), dot(V, up), dot(N, up));
  let depth_scale = focal * res.y * cell_size / max(-rd.z, 0.05);

  var accum = vec3f(0.0);
  var tt = t0;
  var cz = cz0;
  var lz_mid = lz0;

  for (var k = 0; k < LAYERS; k++) {
    if (tt > 0.0) {
      let layer = floor(lz_mid);
      let shift = vec2f(h21(vec2f(layer, 5.3) + seed), h21(vec2f(layer, 8.1) + seed));
      let lp_xy = L_xy + shift - flow.xy;
      let cell_xy = floor(lp_xy);
      let cell = vec3f(cell_xy, cz);
      let cr = h33(cell + seed + 2.7);
      let cycle = time * (0.06 + 0.07 * cr.x) + cr.y;
      let slot = floor(cycle);
      let id = cell + slot * 31.0;
      let ir = h33(id + seed + 13.7);
      if (ir.x < u.look.x) {
        let base_appear = u.atlas.w - abs(cell.x) * 0.012 - abs(cell.y) * 0.016;
        let appear = select(
          clamp((base_appear - cr.z * 0.7) / 0.35, 0.0, 1.0),
          1.0,
          base_appear >= 1.05,
        );
        let phase = cycle - slot;
        var power = (1.0 + 1.6 * ir.y) * smoothstep(0.0, 0.2, phase) * (1.0 - smoothstep(0.7, 1.0, phase));
        if (appear > 0.0 && power > 0.001) {
          let br = h33(id + 1.1);
          let bob = 0.1 * sin(time * (0.4 + 0.5 * br) + 6.2831 * br.yzx);
          let offset = vec3f(lp_xy - cell_xy - 0.5 - bob.xy, -bob.z) * 1.25;
          let local = vec2f(dot(offset, proj_x), dot(offset, proj_y)) + 0.5;
          if (local.x > 0.0 && local.x < 1.0 && local.y > 0.0 && local.y < 1.0) {
            let pixels = depth_scale / tt * 0.8 * u.count.y;
            let lod = clamp(log2(64.0 / max(pixels, 1.0)), 2.0, 6.0);
            let seed_hash = h31(id + seed + 11.0);
            let char_id = h31(id * 1.31 + floor(glyph_time * 4.0 + seed_hash * 9.0) * 17.17 + seed);
            let ink = glyph(char_id, local, lod);
            let cover = smoothstep(0.25, 0.45, ink) * ink;
            if (cover > 0.0) {
              var color = pick(ir.z);
              let beat = floor(time * 3.5 + seed_hash * 3.0);
              if (h31(id * 0.73 + beat * 9.13 + seed) > 1.0 - u.look.y) {
                power *= 5.5;
                color = mix(color, vec3f(1.0), 0.4);
              }
              color = mix(color, pick(fract(seed_hash + 0.37 + time * 0.05 + lp_xy.y * 0.012)), 0.25);
              let fog = exp(-tt * inv_cell_size * 0.0086);
              accum += color * cover * power * appear * fog * smoothstep(1.5, 4.0, pixels);
            }
          }
        }
      }
    }
    L_xy += dL_xy;
    tt += dt;
    cz += 1.0;
    lz_mid += 1.0;
  }

  return vec4f(accum * 0.72 * u.look.z, 1.0);
}
