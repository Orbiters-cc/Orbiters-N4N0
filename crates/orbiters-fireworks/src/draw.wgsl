// Draws what `work.wgsl` worked out, for one eye.

struct Packed { a: vec4f, b: vec3f, m: u32, c: vec4f };
struct SoftPacked { a: vec4f, c: vec4f, m: vec4f };
@group(1) @binding(0) var<uniform> E: Eye;
@group(1) @binding(1) var<storage, read> IN: array<Packed>;
@group(1) @binding(2) var<storage, read> SOFT: array<SoftPacked>;
@group(1) @binding(3) var<storage, read> LAMPS: array<Lamp>;
@group(1) @binding(4) var PICTURE: texture_2d<f32>;
@group(1) @binding(5) var SMOOTH: sampler;

/// The light that falls on a place, from every lamp.
fn lit(p: vec3f) -> vec3f {
  var sum = vec3f(0.0);
  for (var k = 0u; k < orbs(); k++) {
    let l = LAMPS[k];
    let d = l.at - p;
    sum += l.color / (l.reach * l.reach + dot(d, d));
  }
  return sum;
}

fn shown_by(k: u32, q: vec2f) -> vec3f { return vec3f(0.0); }

//VARIANT//

fn seen(p: vec3f) -> vec3f { let v = p - E.at; return vec3f(dot(v, E.right), dot(v, E.up), dot(v, E.ahead)); }
/// Pixels from the picture's lower left corner.
fn on_picture(v: vec3f) -> vec2f { return (v.xy / v.z - vec2f(E.left_edge, E.low_edge)) * E.per; }
fn clip(p: vec2f) -> vec4f { return vec4f(p / E.rect.zw * 2.0 - 1.0, 0.0, 1.0); }
fn nowhere() -> vec4f { return vec4f(-9.0, -9.0, 0.0, 1.0); }

struct SparkOut {
  @builtin(position) at: vec4f,
  // Pixels from the spark, along its streak and across; the streak's length and the core's radius.
  @location(0) q: vec2f,
  @location(1) @interpolate(flat) line: vec2f,
  @location(2) @interpolate(flat) color: vec4f,
  @location(3) @interpolate(flat) shape: u32,
  @location(4) @interpolate(flat) extra: vec2f,
  //PIECE//
};
//INK//
@vertex fn vs_spark(@builtin(vertex_index) corner: u32, @builtin(instance_index) i: u32) -> SparkOut {
  T = S.t;
  var out: SparkOut;
  out.at = nowhere();
  let s = IN[i];
  let p = s.a.xyz;
  let tail = s.b;
  let color = s.c;
  let a = seen(p);
  if (s.a.w <= 0.0 || a.z < 0.12 * M) { return out; }
  var b = seen(p + tail);
  if (b.z < 0.1 * M) { b = mix(a, b, (a.z - 0.1 * M) / max(a.z - b.z, 1e-4)); }
  let shape = s.m & 255u;
  //CORNER//
  var r = s.a.w * E.per / a.z;
  // Smaller than a pixel it would come and go as it moves: it is as large as one then, and darker.
  let least = 0.8;
  var gain = min(1.0, (r * r) / (least * least));
  gain = mix(gain, sqrt(gain), 0.35);
  // (In cells much larger than a spark it lights the whole of its cell.)
  gain = mix(gain, max(gain, 1.0), S.wash.y);
  r *= 1.0 + 0.35 * S.wash.y;
  r = clamp(r, least, 0.16 * E.per);
  // What comes near the face goes out.
  gain *= ramp(NEAR, NEAR * 1.45, a.z);
  let pa = on_picture(a);
  let pb = on_picture(b);
  let d = pb - pa;
  var long = length(d);
  var axis = vec2f(1.0, 0.0);
  if (long > 0.01) { axis = d / long; }
  var reach = r * 3.4;
  if (shape == GLINT) { reach = r * 7.0; long = 0.0; }
  else if (shape != GLOW) { reach = r * 1.25; long = 0.0; }
  if (shape != GLOW) { let t = f32((s.m >> 8u) & 16383u) / 16383.0 * TAU; axis = vec2f(cos(t), sin(t)); }
  let side = vec2f(-axis.y, axis.x);
  let x = select(-reach, long + reach, (corner & 1u) == 1u);
  let y = select(-reach, reach, corner > 1u);
  out.at = clip(pa + axis * x + side * y);
  out.q = vec2f(x, y);
  out.line = vec2f(long, r);
  out.color = vec4f(color.rgb * gain, color.a * min(gain * 2.0, 1.0));
  out.shape = shape;
  out.extra = vec2f(f32(s.m >> 22u) / 1023.0, a.z);
  return out;
}
fn over(rgb: vec3f, a: f32) -> vec4f { return vec4f(rgb * a, a); }
@fragment fn fs_spark(v: SparkOut) -> @location(0) vec4f {
  T = S.t;
  //LETTER//
  let r = v.line.y;
  let c = v.color.rgb;
  let q = v.q / r;
  if (v.shape == GLOW) {
    let long = v.line.x / r;
    let h = select(0.0, clamp(q.x / long, 0.0, 1.0), long > 0.05);
    let d = length(vec2f(q.x - h * long, q.y)) / (1.0 - 0.55 * h);
    let core = exp(-d * d * 1.5);
    let halo = 0.055 * max(0.0, 1.0 - length(vec2f(q.x - h * long, q.y)) / 3.4) / (0.35 + d * d);
    let on = pow(1.0 - h, 1.4);
    let light = max(max(c.r, c.g), c.b);
    return vec4f((c * (core + halo) + vec3f(light) * core * core * 0.28) * on, 0.0);
  }
  if (v.shape == GLINT) {
    let a = abs(q);
    let edge = max(0.0, 1.0 - max(a.x, a.y) / 7.0);
    let rays = exp(-a.y * 3.2) / (1.0 + a.x * 0.9) + exp(-a.x * 3.2) / (1.0 + a.y * 0.9);
    let core = exp(-dot(q, q) * 1.3);
    return vec4f((c * (rays * 0.55 + core) + vec3f(max(max(c.r, c.g), c.b)) * core * 0.4) * edge * edge, 0.0);
  }
  let thin = max(v.extra.x, 0.04);
  let soft = 1.3 / r;
  if (v.shape == BUBBLE) {
    let d = length(q);
    let ring = exp(-pow((d - 0.92) / max(0.07, soft * 0.7), 2.0));
    let inside = ramp(1.0, 0.2, d) * 0.03 + ramp(0.55, 0.98, d) * step(d, 0.98) * 0.14;
    let shine = exp(-dot(q - vec2f(-0.38, 0.45), q - vec2f(-0.38, 0.45)) * 26.0) * 0.9;
    let film = 0.6 + 0.4 * cos(vec3f(0.0, 2.1, 4.2) + q.y * 4.0 + q.x * 2.0 + v.extra.y);
    return vec4f(c * film * (ring + inside) + vec3f(max(max(c.r, c.g), c.b)) * shine, 0.0);
  }
  if (v.shape == PETAL) {
    let p = vec2f(q.x, q.y / thin);
    let w = 0.62 * sqrt(max(0.0, 1.0 - p.x * p.x)) * (1.0 - 0.35 * p.x);
    let on = ramp(soft / thin, -soft / thin, abs(p.y) - w);
    let vein = 0.75 + 0.25 * ramp(0.0, 0.25, abs(p.y)) + 0.2 * p.x;
    return over(c * vein, on * v.color.a) + vec4f(c * on * (1.0 - v.color.a), 0.0);
  }
  if (v.shape == PAPER) {
    let p = abs(vec2f(q.x, q.y / thin)) - vec2f(0.85, 0.55);
    let on = ramp(soft, -soft, p.x) * ramp(soft / thin, -soft / thin, p.y);
    // Its face catches the light as it turns.
    let face = 0.45 + 0.75 * thin * thin;
    return over(c * face, on * v.color.a) + vec4f(c * face * on * (1.0 - v.color.a), 0.0);
  }
  if (v.shape == FLAKE) {
    let d = length(q);
    let a = abs(fract(atan2(q.y, q.x) / TAU * 6.0) - 0.5) * TAU / 6.0;
    let p = vec2f(cos(a), sin(a)) * d;
    let line_ = ramp(0.075 + soft, 0.03, p.y);
    let twig = ramp(0.06 + soft, 0.02, abs(p.y - max(0.0, (p.x - 0.42)) * 1.4 + max(0.0, p.x - 0.62) * 9.0 * step(0.62, p.x)));
    return vec4f(c * (max(line_, twig * step(0.42, p.x)) * step(d, 1.0) + 0.25 * exp(-d * d * 9.0)), 0.0);
  }
  if (v.shape == SHARD) {
    let p = abs(vec2f(q.x, q.y / thin));
    let d = p.x + p.y * 1.7 - 0.98;
    let on = ramp(soft, -soft, d);
    let side = select(0.35, 0.95, q.y > 0.0) * select(0.8, 1.1, q.x > 0.0);
    let edge = ramp(-0.22, -0.02, d);
    return over(c * (side * 0.8 + edge * 1.4), on * v.color.a) + vec4f(c * (side * 0.6 + edge * 1.2) * on * (1.0 - v.color.a), 0.0);
  }
  if (v.shape == DISC) {
    let on = ramp(1.0, 1.0 - max(0.12, soft), length(vec2f(q.x, q.y / thin)));
    return over(c, on * v.color.a) + vec4f(c * on * (1.0 - v.color.a), 0.0);
  }
  if (v.shape == LOVE) {
    let p = vec2f(abs(q.x), q.y + 0.35) * 1.05;
    let d = length(vec2f(p.x, p.y - sqrt(p.x) * 0.62) ) - 0.86;
    let on = ramp(soft, -soft, d);
    return over(c * (0.8 + 0.5 * exp(-dot(q - vec2f(-0.35, 0.3), q - vec2f(-0.35, 0.3)) * 9.0)), on * v.color.a) + vec4f(c * on * (1.0 - v.color.a), 0.0);
  }
  return look(v.shape, q, c, v.color.a, v.extra);
}

// ---------------------------------------------------------------------------------------------------------------- the soft layer, a quarter fine

struct PuffOut { @builtin(position) at: vec4f, @location(0) q: vec2f, @location(1) @interpolate(flat) color: vec4f, @location(2) @interpolate(flat) more: vec2f };
@vertex fn vs_puff(@builtin(vertex_index) corner: u32, @builtin(instance_index) i: u32) -> PuffOut {
  T = S.t;
  var out: PuffOut;
  out.at = nowhere();
  let s = SOFT[i];
  let a = seen(s.a.xyz);
  if (s.a.w <= 0.0 || a.z < NEAR * 0.8) { return out; }
  let r = min(s.a.w * E.per / a.z, 0.9 * E.per);
  let q = vec2f(select(-1.0, 1.0, (corner & 1u) == 1u), select(-1.0, 1.0, corner > 1u));
  out.at = clip(on_picture(a) + q * r);
  out.q = q;
  out.color = s.c * ramp(NEAR * 0.8, NEAR * 1.6, a.z);
  out.more = s.m.xy;
  return out;
}
@fragment fn fs_puff(v: PuffOut) -> @location(0) vec4f {
  T = S.t;
  let d = dot(v.q, v.q);
  if (d >= 1.0) { discard; }
  var on = (1.0 - d) * (1.0 - d);
  if (v.more.x > 0.0) {
    let p = turn2(v.q, v.more.y) * 1.7 + v.more.y * 7.3;
    let n = vnoise(p * 1.6 + S.t * 0.05) * 0.6 + vnoise(p * 3.7 - S.t * 0.08) * 0.4;
    on *= mix(1.0, ramp(0.22, 0.85, n) * 1.7, v.more.x);
  }
  return vec4f(v.color.rgb * on, min(v.color.a * on, 1.0));
}

// ---------------------------------------------------------------------------------------------------------------- the menu's tiles

struct TileOut { @builtin(position) at: vec4f, @location(0) q: vec2f, @location(1) uv: vec2f, @location(2) @interpolate(flat) n: u32, @location(3) world: vec3f };
@vertex fn vs_tile(@builtin(vertex_index) corner: u32, @builtin(instance_index) i: u32) -> TileOut {
  T = S.t;
  var out: TileOut;
  out.at = nowhere();
  // The sheets under the tiles come first.
  let sheets = u32(S.tiles) - orbs();
  let n = select(i - sheets, i + orbs(), i < sheets);
  let tile = TILES[n];
  let q = vec2f(select(-1.0, 1.0, (corner & 1u) == 1u), select(-1.0, 1.0, corner > 1u));
  var at = tile.at;
  var k = 1.0;
  if (n < orbs()) {
    let o = orb(n);
    let x = ramp(o.wake, o.wake + 0.34, T);
    if (T > o.wake + 0.4) { return out; }
    at = mix(at, place(o, T), x);
    k = morph_scale(x);
  } else if (T > 0.6) { return out; }
  // A little room round it, for its light.
  let grow = vec2f(tile.wide, tile.high) * k + vec2f(0.012 * M);
  let p = at + tile.right * q.x * grow.x + tile.up * q.y * grow.y;
  let v = seen(p);
  if (v.z < 0.05 * M) { return out; }
  let px = on_picture(v);
  let c = clip(px);
  out.at = vec4f(c.xy * v.z, 0.0, v.z);
  out.q = q * grow / max(k, 0.01);
  out.uv = vec2f(tile.uv.x + (out.q.x / tile.wide * 0.5 + 0.5) * tile.uv.z, tile.uv.y + (0.5 - out.q.y / tile.high * 0.5) * tile.uv.w);
  out.n = n;
  out.world = p;
  return out;
}
fn morph_scale(x: f32) -> f32 {
  if (MORPH == 1) { return 1.0 + 0.06 * sin(x * PI); }          // crumble: stays where it is
  if (MORPH == 2) { return 1.0 + 0.12 * x; }                    // burn: from its edge
  return mix(1.0, 0.16, x * x) * (1.0 + 0.08 * sin(x * PI));    // melt
}
fn boxed(p: vec2f, half_: vec2f, r: f32) -> f32 { let d = abs(p) - half_ + r; return length(max(d, vec2f(0.0))) + min(max(d.x, d.y), 0.0) - r; }
/// The light that is shown as this colour in the end (`compose.wgsl`): a tile looks as it did until something happens to it.
fn back(c: vec3f) -> vec3f {
  let m = clamp(max(c.r, max(c.g, c.b)), 1e-4, 0.93);
  return c * (-log(1.0 - m) / m) / (mix(1.0, 1.5, S.day) * (1.0 - 0.45 * S.calm));
}
/// A tile lies on this place of a sheet: under it the sheet is empty.
fn under_a_tile(p: vec3f) -> bool {
  for (var k = 0u; k < orbs(); k++) {
    let t = TILES[k];
    let d = p - t.at;
    if (boxed(vec2f(dot(d, t.right), dot(d, t.up)), vec2f(t.wide, t.high), t.round) < 0.0005 * M && abs(dot(d, cross(t.right, t.up))) < 0.02 * M) { return true; }
  }
  return false;
}
/// What a tile shows there, and how much of it there is: one of a menu that has its own shape (`look` 1) comes with its light already
/// lessened by that, in the screen's own values.
fn shows(tile: Tile, uv: vec2f) -> vec4f {
  let p = textureSampleLevel(PICTURE, SMOOTH, uv, 0.0);
  if (tile.look < 0.5) { return vec4f(p.rgb, 1.0); }
  return vec4f(p.rgb / pow(max(p.a, 0.05), 2.2), p.a);
}
@fragment fn fs_tile(v: TileOut) -> @location(0) vec4f {
  T = S.t;
  let tile = TILES[v.n];
  let fine = max(fwidth(v.q.x), 1e-5);
  let there = shows(tile, v.uv);
  let picture = back(there.rgb);
  let light = lit(v.world) * 0.5;
  if (v.n >= orbs()) {
    // A sheet: it falls apart into small squares, from below.
    let d = boxed(v.q, vec2f(tile.wide, tile.high), tile.round);
    let cell = hash2(floor(v.q / M * 190.0) + 3.0);
    let gone = ramp(0.03, 0.42, T);
    let left = step(gone * 1.25, cell * 0.8 + 0.25 * (v.q.y / tile.high * 0.5 + 0.5) + 0.02);
    let under = under_a_tile(v.world);
    // (What has its own shape may have nothing round its tiles: nothing is under them either.)
    let on = ramp(fine, -fine, d) * left * (1.0 - ramp(0.3, 0.5, T)) * there.a * f32(tile.look < 0.5 || !under);
    let c = select(picture, vec3f(0.0035, 0.004, 0.005), under);
    return vec4f((c * (1.0 + light) + light * 0.02 + vec3f(0.3, 0.45, 0.6) * hump(0.0, 0.1, 0.1, 0.25, gone * 1.25 - cell * 0.8) * 0.6 * gone) * on, on);
  }
  let o = orb(v.n);
  let x = ramp(o.wake, o.wake + 0.34, T);
  var d = boxed(v.q, vec2f(tile.wide, tile.high), tile.round);
  var left = 1.0;
  var rim = 0.0;
  if (MORPH == 1) {
    let h = vnoise(v.q / M * 300.0) * 0.55 + hash2(floor(v.q / M * 420.0)) * 0.45;
    left = step(x * 1.05, h);
    rim = ramp(0.16, 0.0, h - x * 1.05) * left;
  } else if (MORPH == 2) {
    let edge = -d / min(tile.wide, tile.high) + vnoise(v.q / M * 120.0) * 0.45;
    left = step(x * 1.5, edge + 0.02);
    rim = ramp(0.28, 0.0, edge - x * 1.5) * left;
  } else {
    // The rectangle draws itself together into a ball.
    let ball_ = length(v.q / vec2f(tile.wide, tile.high)) - 1.0;
    d = mix(d, ball_ * min(tile.wide, tile.high), x);
    rim = ramp(0.006 * M, 0.0, abs(d)) * x;
  }
  let on = ramp(fine, -fine, d) * left * (1.0 - ramp(0.8, 1.0, x)) * mix(there.a, 1.0, ramp(0.0, 0.3, x));
  let hot = mix(o.color, vec3f(1.0), 0.45);
  let c = mix(picture * (1.0 + light) + light * 0.02, hot * (1.0 + 4.0 * x), ramp(0.1, 0.75, x)) + hot * rim * 5.0 * ramp(0.0, 0.1, x);
  let glow_ = exp(-max(d, 0.0) / M * 260.0) * x * (1.0 - ramp(0.85, 1.0, x)) * 0.8 * (1.0 - on) * f32(MORPH != 1);
  // Hot, it is light and hides nothing: then its light spills too.
  return vec4f(c * on + o.color * glow_, on * (1.0 - ramp(0.25, 0.8, x)));
}
