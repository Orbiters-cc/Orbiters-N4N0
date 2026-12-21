// The stitches: each pixel's yarn colour, height, normal, fibre direction and cavity.
const CELL: f32 = 0.74;
const STAR = array<i32, 15>(0, 128, 128, 2184, 1712, 1712, 320, 16062, 320, 1712, 1712, 2184, 128, 128, 0);

fn fbm(p0: vec2f) -> f32 {
  var p = p0;
  var v = 0.0;
  var a = 0.5;
  for (var i = 0; i < 4; i++) {
    v += a * noise(p);
    p = p * 2.03 + vec2f(4.1, 1.7);
    a *= 0.5;
  }
  return v;
}

fn star(c: vec2f) -> f32 {
  let q = vec2i(c);
  if (q.x < 0 || q.y < 0 || q.x > 14 || q.y > 14) {
    return 0.0;
  }
  var rows = STAR;
  return f32((rows[q.y] >> u32(q.x)) & 1);
}

fn motif(cell: vec2f) -> f32 {
  let pattern = i32(round(k.base.w));
  if (pattern == 0) {
    let band = floor(cell.y / 22.0);
    let local = vec2f(gmod(cell.x + gmod(band, 2.0) * 10.0, 20.0), gmod(cell.y, 22.0));
    let s = star(local - vec2f(2.0, 3.0));
    let dots = select(0.0, 1.0, local.y == 20.0 && gmod(cell.x, 4.0) == 1.0);
    return max(s, dots);
  }
  if (pattern == 1) {
    let band = gmod(cell.y, 16.0);
    return select(0.0, 1.0, band < 3.0 || band == 5.0 || (band == 4.0 && gmod(cell.x, 2.0) == 0.0));
  }
  if (pattern == 2) {
    let q = abs(vec2f(gmod(cell.x, 14.0), gmod(cell.y, 14.0)) - 7.0);
    let d = q.x + q.y;
    return select(0.0, 1.0, abs(d - 5.0) < 0.6 || d < 1.6);
  }
  return 0.0;
}

fn zprof(t: f32) -> f32 {
  return 0.22 * sin(PI * t) - 1.0 * smoothstep(0.62, 1.0, t) - 0.4 * (1.0 - smoothstep(0.0, 0.16, t));
}

struct Hit {
  h: f32,
  g: vec2f,
  s: f32,
  u: f32,
  r: f32,
  dir: vec2f,
  perp: vec2f,
  cell: vec2f,
}

struct Halo {
  h: f32,
  ex: f32,
  out2: vec2f,
  cell: vec2f,
}

fn leg(l: vec2f, cell: vec2f, side: f32, grow: f32, thin: f32, best: ptr<function, Hit>, halo: ptr<function, Halo>) {
  let rnd = hash(cell * 1.31 + side * 7.3);
  let b0 = vec2f(0.5 + side * 0.09, 0.04);
  let t0 = vec2f(0.5 + side * (0.42 + (rnd - 0.5) * 0.04), CELL + 0.32);
  let axis = t0 - b0;
  let len = length(axis);
  let dir = axis / len;
  let perp = side * vec2f(dir.y, -dir.x);
  let t = dot(l - b0, dir) / len;
  let tc = clamp(t, 0.0, 1.0);
  let c = b0 + axis * tc + perp * 0.045 * sin(PI * tc);
  let big = 0.235 * mix(0.45, 1.0, grow) * thin;
  let slub = 0.93 + 0.14 * noise(vec2f(cell.x * 3.1 + side * 5.0, cell.y * 2.3 + tc * 3.0));
  let r = big * (0.8 + 0.2 * sin(PI * tc)) * slub;
  let d = l - c;
  let dist2 = dot(d, d);
  let zt = big * zprof(tc) - (1.0 - grow) * 0.3;
  if (dist2 >= r * r) {
    let ex = sqrt(dist2) - r;
    let hh = zt + r * 0.15 - ex * 0.6;
    if (ex < 0.11 && hh > (*halo).h) {
      (*halo).h = hh;
      (*halo).ex = ex;
      (*halo).out2 = d / max(sqrt(dist2), 1e-4);
      (*halo).cell = cell;
    }
    return;
  }
  let core = sqrt(r * r - dist2);
  let h = core + zt;
  if (h <= (*best).h) {
    return;
  }
  let dz = big * (zprof(min(tc + 0.01, 1.0)) - zprof(max(tc - 0.01, 0.0))) / 0.02;
  var g = -d / max(core, 0.05 * big + 0.004);
  if (t > 0.0 && t < 1.0) {
    g += dir * dz / len;
  }
  (*best).h = h;
  (*best).g = g;
  (*best).s = tc * len;
  (*best).u = dot(d, perp) / r;
  (*best).r = r;
  (*best).dir = dir;
  (*best).perp = perp;
  (*best).cell = cell;
}

fn macro_height(p: vec2f) -> f32 {
  let mp = p / (k.cam.y * 30.0);
  let t = k.cam.z * 0.035;
  return (fbm(mp + vec2f(t, -t * 0.7)) - 0.5) * 2.0 + (noise(mp * 0.4 - vec2f(t * 0.5, t * 0.2)) - 0.5) * 1.6;
}

fn yarn_color(cell: vec2f) -> vec3f {
  let y = mix(k.base.rgb, k.accent.rgb, motif(cell));
  return y * (0.92 + 0.16 * hash(cell * 1.7 + 0.31));
}

struct GOut {
  @location(0) a: vec4f,
  @location(1) b: vec4f,
}

@fragment
fn fs_main(@location(0) uv: vec2f) -> GOut {
  let stitch = k.cam.y;
  let frag = uv * k.frame.xy;
  let here = plane_at(frag);
  let pl = here.p;
  let center_p = plane_at(k.frame.xy * vec2f(0.5, 0.45)).p.xy;
  var p = pl.xy + k.offset.xy;

  let e = stitch * 3.0;
  let m0 = macro_height(p);
  let slope = vec2f(macro_height(p + vec2f(e, 0.0)) - m0, macro_height(p + vec2f(0.0, e)) - m0) / 3.0 * k.offset.z * 0.5;
  p -= slope * stitch * 1.5;

  let q = p / stitch;
  let fw = fwidth(q);
  let detail = 1.0 - smoothstep(0.03, 0.09, max(fw.x, fw.y));
  let cell0 = vec2f(floor(q.x), floor(q.y / CELL));
  let wave = length(pl.xy - center_p) / (stitch * 34.0);
  var best = Hit(-1e3, vec2f(0.0), 0.0, 0.0, 0.2, vec2f(0.0, 1.0), vec2f(1.0, 0.0), cell0);
  var halo = Halo(-1e3, 1.0, vec2f(0.0), cell0);
  for (var j = 1; j >= -1; j--) {
    for (var i = -1; i <= 1; i++) {
      let cell = cell0 + vec2f(f32(i), f32(j));
      let l = vec2f(q.x - cell.x, q.y - cell.y * CELL);
      let delay = wave * 0.55 + hash(cell * 0.73) * 0.16;
      var grow = clamp((k.cam.w * 1.45 - delay) / 0.55, 0.0, 1.0);
      grow = 1.0 - pow(1.0 - grow, 3.0);
      leg(l, cell, -1.0, grow, 1.0, &best, &halo);
      leg(l, cell, 1.0, grow, 1.0, &best, &halo);
    }
  }

  let floor_h = -0.34;
  var albedo: vec3f;
  var grad: vec2f;
  var height: f32;
  var cavity = 1.0;
  var fiber_dir = vec2f(0.0, 1.0);
  let owner = select(cell0, best.cell, best.h > floor_h);
  let yarn = yarn_color(owner);

  if (best.h > floor_h) {
    let uu = clamp(best.u, -0.97, 0.97);
    let plies = 3.0;
    let pitch = 0.62;
    let phi = (best.s / pitch + asin(uu) / (2.0 * PI)) * plies;
    let v = fract(phi) * 2.0 - 1.0;
    let bulge = sqrt(max(1.0 - v * v, 0.0));
    let dphi = plies * (best.dir / pitch + best.perp / (2.0 * PI * best.r * sqrt(1.0 - uu * uu)));
    let dl = length(dphi);
    let across = dphi / max(dl, 1e-4);
    let ply_amp = 0.02 * detail;
    let ply_slope = -v / sqrt(max(1.0 - v * v, 0.1)) * 2.0 * ply_amp * min(dl, 12.0);
    height = best.h + ply_amp * (bulge - 0.7);
    grad = best.g + across * ply_slope;
    cavity = mix(1.0, mix(0.72, 1.0, smoothstep(0.0, 0.7, bulge)), detail);
    var strand = vec2f(-across.y, across.x);
    if (dot(strand, best.dir) < 0.0) {
      strand = -strand;
    }
    fiber_dir = normalize(mix(strand, best.dir, 0.4));
    let fnrm = vec2f(-fiber_dir.y, fiber_dir.x);
    let a = dot(q, fiber_dir);
    let b = dot(q, fnrm) * stitch;
    let fib = noise(vec2f(a * 4.0, b * 0.45)) * 0.6 + noise(vec2f(a * 9.0, b * 0.9) + 13.0) * 0.4;
    let fleck = smoothstep(0.78, 0.94, noise(vec2f(a * 2.2, b * 0.3) + 41.0 + owner * 3.0));
    albedo = yarn * mix(1.0, 0.84 + 0.32 * fib, detail);
    albedo = mix(albedo, albedo * 1.3 + 0.02, fleck * 0.4 * detail);
    grad += fnrm * (fib - 0.5) * 0.3 * detail;
  } else {
    height = floor_h + 0.02 * noise(q * 6.0);
    grad = vec2f(noise(q * 5.0) - 0.5, noise(q * 5.0 + 7.0) - 0.5) * 0.3;
    albedo = yarn * 0.5 * (0.85 + 0.3 * noise(q * 9.0));
    cavity = 0.7;
  }

  if (halo.h > height) {
    let tang = vec2f(-halo.out2.y, halo.out2.x);
    let streak = noise(vec2f(dot(q, tang) * stitch * 0.5, halo.ex * 30.0));
    let cover = pow(1.0 - halo.ex / 0.11, 1.6) * smoothstep(0.35, 0.75, streak) * k.offset.w;
    let fuzz_col = yarn_color(halo.cell) * 1.08;
    albedo = mix(albedo, fuzz_col, cover * 0.85);
    height = mix(height, halo.h, cover * 0.55);
    grad = mix(grad, -halo.out2 * 0.9, cover * 0.6);
    cavity = mix(cavity, 1.0, cover * 0.5);
  }

  grad += slope;
  let n = normalize(vec3f(-grad, 1.0));
  let angle = fract(atan2(fiber_dir.y, fiber_dir.x) / PI + 1.0);
  var out: GOut;
  out.a = vec4f(sqrt(clamp(albedo, vec3f(0.0), vec3f(1.0))), clamp(height * 0.9 + 0.5, 0.0, 1.0));
  out.b = vec4f(n.xy * 0.5 + 0.5, angle, cavity);
  return out;
}
