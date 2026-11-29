// React Bits, Copyright (c) 2026 David Haz. MIT + Commons Clause (assets/licenses/react-bits.txt).
// Neon Glyphs (react-bits `NeonGlyphs.jsx`, its scene shader) in WGSL: a slab of 3D cells is ray-marched, a cell lights a
// glyph of the atlas now and then, which drifts, changes and flickers. Without the pointer's hover and clicks (a page's
// background is not played with). `in.uv * res` is WebGL's `gl_FragCoord.xy` (the origin at the bottom left).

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
  // How many colours; how many of the website's pixels (1.5 a point) one of this picture's is.
  count: vec4f,
  colors: array<vec4f, 8>,
}
@group(0) @binding(0) var<uniform> u: Neon;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;

const MAX_STEPS: i32 = 56;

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

fn pick(h: f32) -> vec3f {
  let n = u.count.x;
  return u.colors[i32(min(floor(h * n), n - 1.0))].rgb;
}

fn glyph(id: f32, local: vec2f, lod: f32) -> f32 {
  let q = (floor(clamp(local, vec2f(0.0), vec2f(0.999)) * 14.0) + 0.5) / 14.0;
  let index = min(floor(id * u.atlas.z), u.atlas.z - 1.0);
  let column = index - u.atlas.x * floor(index / u.atlas.x);
  let row = floor(index / u.atlas.x);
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
  let half_ = 0.5 * depth * cell_size;
  let dn = dot(rd, N);
  let cn = dot(C, N);
  var t_near = 0.0;
  var t_far = 40.0 * focal;
  if (abs(dn) > 1e-5) {
    let ta = (cn - half_) / dn;
    let tb = (cn + half_) / dn;
    t_near = max(min(ta, tb), 0.0);
    t_far = max(ta, tb);
  } else if (abs(cn) > half_) {
    return vec4f(0.0, 0.0, 0.0, 1.0);
  }
  if (t_far <= t_near) {
    return vec4f(0.0, 0.0, 0.0, 1.0);
  }
  let step_len = 0.5 * cell_size;
  let count = min(ceil((t_far - t_near) / step_len), f32(MAX_STEPS));
  let right = normalize(cross(rd, vec3f(0.0, 1.0, 0.0)));
  let up = cross(right, rd);
  let jitter = fract(52.9829189 * fract(dot(frag, vec2f(0.06711056, 0.00583715))));
  let t = t_near + step_len * jitter;
  let p0 = rd * t - C;
  var L = vec3f(dot(p0, U), dot(p0, V), dot(p0, N)) / cell_size;
  let dL = vec3f(dot(rd, U), dot(rd, V), dot(rd, N)) * 0.5;
  let depth_scale = focal * res.y * cell_size / max(-rd.z, 0.05);
  let flow = vec3f(0.9 * sin(time * 0.05), time * 0.22, 0.6 * sin(time * 0.037));
  let seed = u.look.w;
  var accum = vec3f(0.0);
  // A layer's offset, kept while the march stays in it (react-bits works it out at every step: the same numbers).
  var layer = floor(L.z) - 1.0;
  var shift = vec3f(0.0);

  for (var i = 0; i < MAX_STEPS; i++) {
    if (f32(i) >= count) {
      break;
    }
    let tt = t + f32(i) * step_len;
    if (floor(L.z) != layer) {
      layer = floor(L.z);
      shift = vec3f(h21(vec2f(layer, 5.3) + seed), h21(vec2f(layer, 8.1) + seed), 0.0);
    }
    let lp = L + shift - flow;
    let cell = floor(lp);
    // Most cells hold no glyph now: told first, and nothing else is worked out for them (the same result as react-bits').
    let cycle = time * (0.06 + 0.07 * h31(cell + seed + 2.7)) + h31(cell + seed + 4.9);
    let slot = floor(cycle);
    let phase = cycle - slot;
    let id = cell + slot * 31.0;
    let present = h31(id + seed + 13.7) < u.look.x;
    var appear = 0.0;
    if (present) {
      appear = clamp((u.atlas.w - abs(cell.x) * 0.012 - abs(cell.y) * 0.016 - h31(cell + seed + 19.0) * 0.7) / 0.35, 0.0, 1.0);
    }
    if (appear > 0.0) {
      var power = (1.0 + 1.6 * h31(id + seed + 9.0)) * smoothstep(0.0, 0.2, phase) * (1.0 - smoothstep(0.7, 1.0, phase));
      var color = pick(h31(id + seed + 3.0));
      let rate = 4.0;
      if (power > 0.001) {
        let bob = 0.1 * sin(time * (0.4 + 0.5 * vec3f(h31(id + 1.1), h31(id + 2.2), h31(id + 3.3))) + 6.2831 * vec3f(h31(id + 4.4), h31(id + 5.5), h31(id + 6.6)));
        let offset = (lp - cell - 0.5 - bob) / 0.8;
        let world = U * offset.x + V * offset.y + N * offset.z;
        let local = vec2f(dot(world, right), dot(world, up)) + 0.5;
        if (local.x > 0.0 && local.x < 1.0 && local.y > 0.0 && local.y < 1.0) {
          // A glyph's size in the website's pixels: its detail and its fade as there, whatever this picture's size.
          let pixels = depth_scale / tt * 0.8 * u.count.y;
          let lod = clamp(log2(64.0 / max(pixels, 1.0)), 2.0, 6.0);
          let seed_hash = h31(id + seed + 11.0);
          let char_id = h31(id * 1.31 + floor(glyph_time * rate + seed_hash * 9.0) * 17.17 + seed);
          let ink = glyph(char_id, local, lod);
          let cover = smoothstep(0.25, 0.45, ink) * ink;
          if (cover > 0.0) {
            let beat = floor(time * 3.5 + seed_hash * 3.0);
            if (h31(id * 0.73 + beat * 9.13 + seed) > 1.0 - u.look.y) {
              power *= 5.5;
              color = mix(color, vec3f(1.0), 0.4);
            }
            color = mix(color, pick(fract(seed_hash + 0.37 + time * 0.05 + lp.y * 0.012)), 0.25);
            let fog = exp(-tt / cell_size * 0.0086);
            accum += color * cover * power * appear * fog * smoothstep(1.5, 4.0, pixels);
          }
        }
      }
    }
    L += dL;
  }

  return vec4f(accum * 0.3 * u.look.z, 1.0);
}
