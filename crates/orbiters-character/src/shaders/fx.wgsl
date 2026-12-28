// Effects: pictures facing the viewer, marks on the ground, bands and what is behind the character.
// p: kind (100 marks, 200 bands, 300 behind), 1 light added to 0 paint, seed, life or time; q: a mark's line width.
struct FIn { @location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32>, @location(3) p: vec4<f32>, @location(4) q: f32 };
struct FV { @builtin(position) clip: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) color: vec4<f32>, @location(2) @interpolate(flat) p: vec4<f32>, @location(3) q: f32 };
@vertex fn vs_fx(i: FIn) -> FV {
  var o: FV; o.clip = g.vp * vec4<f32>(i.pos, 1.0); o.uv = i.uv; o.color = i.color; o.p = i.p; o.q = i.q; return o;
}
fn rot(p: vec2<f32>, a: f32) -> vec2<f32> { let c = cos(a); let s = sin(a); return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y); }
fn ln(d: f32, w: f32) -> f32 { let f = fwidth(d); return 1.0 - smoothstep(w - f, w + f, abs(d)); }
fn aa(d: f32) -> f32 { let f = fwidth(d) + 1e-5; return 1.0 - smoothstep(-f, f, d); }
const TAU = 6.2831853;
fn star(q: vec2<f32>, r: f32, rf: f32) -> f32 {
  let k1 = vec2<f32>(0.809016994, -0.587785252); let k2 = vec2<f32>(-k1.x, k1.y);
  var p = vec2<f32>(abs(q.x), q.y);
  p -= 2.0 * max(dot(k1, p), 0.0) * k1; p -= 2.0 * max(dot(k2, p), 0.0) * k2;
  p = vec2<f32>(abs(p.x), p.y - r);
  let ba = rf * vec2<f32>(-k1.y, k1.x) - vec2<f32>(0.0, 1.0);
  let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
  return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}
fn dot_mask(kind: i32, p: vec2<f32>, seed: f32, life: f32) -> f32 {
  let r = length(p);
  switch kind {
    case 0: { let k = saturate(1.0 - r); return k * k * (0.55 + 0.9 * k * k); }
    case 1: { let q = abs(p); let c = saturate(1.0 - r); return saturate(0.028 / (q.x * q.y * 9.0 + 0.012) * c * c * 0.55 + pow(c, 5.0)); }
    case 2: { let n = fbm(vec3<f32>(p * 1.7 + seed * 17.0, seed * 5.0 + life * 0.6)); return saturate((1.0 - r) * 1.5) * smoothstep(0.22, 0.75, n + (1.0 - r) * 0.42); }
    case 3: { return aa(max(abs(p.x), abs(p.y)) - 0.8); }
    case 4: { let rim = ln(r - 0.86, 0.05); return rim + 0.12 * aa(r - 0.86) + 0.8 * aa(length(p - vec2<f32>(-0.36, 0.42)) - 0.12); }
    case 5: { let y = p.y * 0.5 + 0.5; let n = noise3(vec3<f32>(p.x * 2.5, y * 2.5 - life * 3.0, seed * 9.0)) - 0.5; let w = max(0.93 * sqrt(saturate(y * 1.6)) * (1.0 - y), 1e-3); return (1.0 - smoothstep(w * 0.3, w, abs(p.x + n * 0.5 * y))) * smoothstep(0.0, 0.12, y) * smoothstep(1.0, 0.93, y); }
    case 6: { let head = length(rot(p - vec2<f32>(-0.3, -0.55), 0.4) * vec2<f32>(1.0, 1.45)) - 0.32; let stem = max(abs(p.x - 0.0) - 0.06, abs(p.y - 0.12) - 0.68); let flag = max(abs(p.y - 0.68 + (p.x) * 0.5) - 0.12, abs(p.x - 0.22) - 0.26); return max(aa(head), max(aa(stem), aa(flag))); }
    case 7: { let s6 = abs(fract(atan2(p.y, p.x) / TAU * 6.0) - 0.5) * TAU / 6.0; let d = r * sin(s6); let b = min(abs(r * cos(s6) - 0.5 - d), 1.0); return saturate((1.0 - smoothstep(0.03, 0.09, r * sin(TAU / 12.0 - s6))) + (1.0 - smoothstep(0.03, 0.1, b)) * step(d, 0.25)) * aa(r - 0.95); }
    case 8: { return ln(r - 0.8, 0.09); }
    case 9: { return saturate(1.0 - abs(p.y)) * saturate(1.0 - abs(p.x)) * saturate(1.0 - abs(p.y)); }
    case 10: { let q = vec2<f32>(abs(p.x), p.y + 0.15); let d = length(q - vec2<f32>(0.38, 0.28)) - 0.42; let e = max(q.x + -q.y * 0.86 - 0.63, q.y - 0.3); return max(aa(d), aa(e) * aa(-q.y - 0.9)); }
    default: { return aa(star(p, 0.92, 0.45)); }
  }
}
fn ring_grow(a: f32, grow: f32) -> f32 { return step(fract(a / TAU + 0.25), grow); }
fn mark_mask(kind: i32, p: vec2<f32>, grow: f32, line: f32, seed: f32) -> f32 {
  let r = length(p); let a = atan2(p.y, p.x); let w = 0.012 * line;
  switch kind {
    case 0: { return ln(r - 0.93 * grow, w * 2.0) + 0.35 * saturate(1.0 - abs(r - 0.93 * grow) * 9.0); }
    case 1: {
      let o = ln(r - 0.97, w) * ring_grow(a, grow * 1.4) + ln(r - 0.86, w * 0.7) * ring_grow(-a, grow * 1.2);
      let i = ln(r - 0.56, w) * ring_grow(-a, grow * 1.1) + ln(r - 0.5, w * 0.6);
      let k = step(0.55, hash1(vec3<f32>(floor(a / TAU * 72.0), floor((r - 0.88) * 38.0), seed + 1.0))) * step(0.885, r) * step(r, 0.955) * step(0.2, fract(a / TAU * 72.0));
      var tri = 0.0;
      for (var j = 0; j < 2; j++) {
        let q = rot(p, f32(j) * TAU / 6.0);
        let d = max(max(dot(q, vec2<f32>(0.0, -1.0)), dot(q, vec2<f32>(0.866, 0.5))), dot(q, vec2<f32>(-0.866, 0.5))) - 0.43;
        tri = max(tri, ln(d, w * 0.8));
      }
      let dots = ln(length(rot(p, floor(a / TAU * 6.0 + 0.5) * -TAU / 6.0) - vec2<f32>(0.71, 0.0)) - 0.075, w * 0.8);
      let glow = 0.10 * saturate(1.0 - abs(r - 0.7) * 2.2);
      return saturate(o + i + k * step(fract(a / TAU + 0.25), grow) + tri * smoothstep(0.35, 0.75, grow) + dots * smoothstep(0.5, 0.9, grow)) + glow * grow;
    }
    case 2: { var m = 0.0; for (var j = 0; j < 3; j++) { let rr = grow * 1.0 - f32(j) * 0.2; m += ln(r - rr, w * (2.6 - f32(j) * 0.6)) * step(0.02, rr) * (1.0 - f32(j) * 0.28); } return m * (1.0 - grow * 0.6) * step(r, 1.0); }
    case 3: {
      let seg = step(0.12, fract(a / TAU * 24.0)); let big = step(0.3, fract(a / TAU * 3.0 + 0.1));
      return saturate(ln(r - 0.95 * grow, w * 0.8) + ln(r - 0.84 * grow, w * 3.2) * seg * 0.8 + ln(r - 0.72 * grow, w * 1.6) * big + ln(r - 0.4 * grow, w * 0.7) * 0.7
        + ln(p.x, w * 0.5) * step(0.4 * grow, r) * step(r, 0.52 * grow) + ln(p.y, w * 0.5) * step(0.4 * grow, r) * step(r, 0.52 * grow));
    }
    default: { let k = saturate(1.0 - r / max(grow, 1e-3)); return k * k; }
  }
}
fn back_mask(kind: i32, p: vec2<f32>, t: f32) -> f32 {
  let r = length(p); let soft = 1.0 - smoothstep(0.0, 1.0, r);
  switch kind {
    case 0: { let d = abs(r - 0.72); return ln(r - 0.72, 0.012) * 1.6 + saturate(1.0 - d * 5.0) * saturate(1.0 - d * 5.0) * 0.55; }
    default: { let q = p.x * 26.0; let k = floor(q); let h = hash1(vec3<f32>(k, 1.0, 2.0)); let y = fract(p.y * (0.5 + 0.25 * h) + t * (1.0 + floor(h * 2.0)) + h * 9.0); let w = abs(fract(q) - 0.5); return smoothstep(0.35, 0.1, w) * pow(1.0 - y, 5.0) * soft * 1.6; }
  }
}
fn weave_mask(kind: i32, uv: vec2<f32>, t: f32) -> f32 { // uv.x along in widths, uv.y -1..1
  let y = abs(uv.y);
  switch kind {
    case 0: { let k = saturate(1.0 - y); return k * k * (3.0 - 2.0 * k); }
    case 1: { let k = saturate(1.0 - y); return k * k * 0.45 + smoothstep(0.32, 0.12, y) * 1.1; }
    case 2: { return 1.0 - smoothstep(0.86, 1.0, y); }
    case 3: { let k = saturate(1.0 - y); let n = noise3(vec3<f32>(uv.x * 0.8 - t * 5.0, uv.y * 4.0, 2.0)); return k * smoothstep(0.35, 0.8, n) * 1.6; }
    default: { let k = floor(t * 20.0); let c = (noise3(vec3<f32>(uv.x * 0.7, k, 1.0)) - 0.5) * 1.1 + (noise3(vec3<f32>(uv.x * 2.7, k, 4.0)) - 0.5) * 0.5; let d = abs(uv.y - c); return 0.035 / (d + 0.03) * saturate(1.0 - y); }
  }
}
@fragment fn fs_fx(v: FV) -> @location(0) vec4<f32> {
  let kind = i32(v.p.x);
  var m = 0.0;
  // (The edge's own pixels are read a little outside of it.)
  if (kind < 100) { m = dot_mask(kind, clamp(v.uv, vec2<f32>(-1.0), vec2<f32>(1.0)), v.p.z, v.p.w); }
  else if (kind < 200) { m = mark_mask(kind - 100, v.uv, v.p.w, v.q, v.p.z); }
  else if (kind < 300) { m = weave_mask(kind - 200, v.uv, v.p.w); }
  else { m = back_mask(kind - 300, v.uv, v.p.w); }
  // (Light's faint skirts would show where a picture ends.)
  let a = m * v.color.a * saturate(1.06 * m / (m + 0.06));
  if (a <= 0.0005) { discard; }
  return vec4<f32>(v.color.rgb * a, saturate(a) * (1.0 - v.p.y));
}
