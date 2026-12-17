// React Bits, Copyright (c) 2026 David Haz. MIT + Commons Clause (assets/licenses/react-bits.txt).
// Aero Shards (react-bits' current `AeroShards.jsx`), its WGSL word for word: the shards, ray-traced glass prisms (solid, then their edges).

struct Frame {
  view: vec4f,
  eye: vec4f,
  forward: vec4f,
  right: vec4f,
  up: vec4f,
  shard: vec4f,
  accent: vec4f,
  marker: vec4f,
  surface: vec4f,
}

struct Layer {
  view: vec4f,
  look: vec4f,
}

struct VertexOut {
  @builtin(position) position: vec4f,
  @location(0) @interpolate(flat) center: vec4f,
  @location(1) @interpolate(flat) axis: vec4f,
  @location(2) @interpolate(flat) normal: vec4f,
  @location(3) @interpolate(flat) p01: vec4f,
  @location(4) @interpolate(flat) p23: vec4f,
  @location(5) @interpolate(flat) p4: vec4f,
  @location(6) @interpolate(flat) topA: vec4f,
  @location(7) @interpolate(flat) topB: vec4f,
  @location(8) @interpolate(flat) topC: vec4f,
  @location(9) @interpolate(flat) bottomA: vec4f,
  @location(10) @interpolate(flat) bottomB: vec4f,
  @location(11) @interpolate(flat) bottomC: vec4f,
}

@group(0) @binding(0) var<uniform> scene: Frame;
@group(0) @binding(1) var<uniform> layerInfo: Layer;

// One shard (react-bits' six vec4f of the storage buffer, in its order).
struct Shard {
  @location(0) a: vec4f,
  @location(1) b: vec4f,
  @location(2) c: vec4f,
  @location(3) d: vec4f,
  @location(4) e: vec4f,
  @location(5) f: vec4f,
}

fn project(world: vec3f) -> vec3f {
  let offset = world - scene.eye.xyz;
  let depth = max(dot(offset, scene.forward.xyz), 0.05);
  let x = dot(offset, scene.right.xyz);
  let y = dot(offset, scene.up.xyz);
  return vec3f(layerInfo.view.x * 0.5 + x * layerInfo.view.z / depth, layerInfo.view.y * 0.5 - y * layerInfo.view.z / depth, depth);
}

@vertex
fn vs_main(@builtin(vertex_index) vertexIndex: u32, shard: Shard) -> VertexOut {
  let a = shard.a;
  let b = shard.b;
  let c = shard.c;
  let d = shard.d;
  let e = shard.e;
  let f = shard.f;
  let center = a.xyz;
  let size = a.w;
  let axis = normalize(b.xyz);
  let normal = normalize(c.xyz);
  let side = normalize(cross(normal, axis));

  var out: VertexOut;
  let middle = project(center);
  if (middle.z < 0.35 || size <= 0.0) {
    out.position = vec4f(2.0, 2.0, 0.5, 1.0);
    return out;
  }

  let count = i32(f.z);
  let points = array<vec2f, 5>(d.xy, d.zw, e.xy, e.zw, f.xy);
  var low = vec2f(1e9);
  var high = vec2f(-1e9);
  var tops = array<vec2f, 5>(vec2f(0.0), vec2f(0.0), vec2f(0.0), vec2f(0.0), vec2f(0.0));
  var bottoms = array<vec2f, 5>(vec2f(0.0), vec2f(0.0), vec2f(0.0), vec2f(0.0), vec2f(0.0));
  for (var i = 0; i < 5; i += 1) {
    let corner = points[min(i, count - 1)];
    let onPlate = center + (axis * corner.x + side * corner.y) * size;
    let top = project(onPlate + normal * b.w * size);
    let bottom = project(onPlate - normal * b.w * size);
    tops[i] = top.xy;
    bottoms[i] = bottom.xy;
    low = min(low, min(top.xy, bottom.xy));
    high = max(high, max(top.xy, bottom.xy));
  }
  low -= vec2f(2.0);
  high += vec2f(2.0);
  let corners = array<vec2f, 6>(vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0), vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0));
  let pixel = mix(low, high, corners[vertexIndex]);
  out.position = vec4f(pixel.x / layerInfo.view.x * 2.0 - 1.0, 1.0 - pixel.y / layerInfo.view.y * 2.0, 0.5, 1.0);
  out.center = a;
  out.axis = vec4f(axis, b.w);
  out.normal = vec4f(normal, c.w);
  out.p01 = d;
  out.p23 = e;
  out.p4 = f;
  out.topA = vec4f(tops[0], tops[1]);
  out.topB = vec4f(tops[2], tops[3]);
  out.topC = vec4f(tops[4], 0.0, 0.0);
  out.bottomA = vec4f(bottoms[0], bottoms[1]);
  out.bottomB = vec4f(bottoms[2], bottoms[3]);
  out.bottomC = vec4f(bottoms[4], 0.0, 0.0);
  return out;
}

fn cross2(a: vec2f, b: vec2f) -> f32 {
  return a.x * b.y - a.y * b.x;
}

// Orbiters: a shard's outline walked with constant indices only. DX12's shader compiler, optimizing (a release build),
// refuses an array made of the fragment's inputs indexed by a variable (FXC X4576): the window then drew no picture of
// Aero Shards at all and showed black frames. The same values, in the same order, as react-bits' loops over `points[i]`
// and `points[(i + 1) % count]`: the corner after the last is the first.
fn edgeDistance(p: vec2f, a: vec2f, b: vec2f, orient: f32) -> f32 {
  let edge = b - a;
  let span = length(edge);
  if (span > 1e-4) {
    let n = vec2f(edge.y, -edge.x) * (orient / span);
    return dot(p - a, n);
  }
  return -1e9;
}

fn outlineCoverage(p: vec2f, points: array<vec2f, 5>, count: i32) -> f32 {
  let p0 = points[0];
  let p1 = points[1];
  let p2 = points[2];
  let p3 = points[3];
  let p4 = points[4];
  let n0 = select(p0, p1, count > 1);
  let n1 = select(p0, p2, count > 2);
  let n2 = select(p0, p3, count > 3);
  let n3 = select(p0, p4, count > 4);
  var area = 0.0;
  if (count > 0) { area += cross2(p0, n0); }
  if (count > 1) { area += cross2(p1, n1); }
  if (count > 2) { area += cross2(p2, n2); }
  if (count > 3) { area += cross2(p3, n3); }
  if (count > 4) { area += cross2(p4, p0); }
  let orient = select(-1.0, 1.0, area > 0.0);
  var distance = -1e9;
  if (count > 0) { distance = max(distance, edgeDistance(p, p0, n0, orient)); }
  if (count > 1) { distance = max(distance, edgeDistance(p, p1, n1, orient)); }
  if (count > 2) { distance = max(distance, edgeDistance(p, p2, n2, orient)); }
  if (count > 3) { distance = max(distance, edgeDistance(p, p3, n3, orient)); }
  if (count > 4) { distance = max(distance, edgeDistance(p, p4, p0, orient)); }
  return clamp(0.5 - distance, 0.0, 1.0);
}

struct Prism {
  points: array<vec2f, 5>,
  count: i32,
  half: f32,
  // Orbiters: its planes, made once per pixel with constant indices (see `outlineCoverage`): react-bits' `plane(prism, k)`.
  planes: array<vec4f, 7>,
}

struct Hit {
  near: f32,
  far: f32,
  normal: vec3f,
}

fn edgePlane(a: vec2f, b: vec2f) -> vec4f {
  let edge = b - a;
  let n = normalize(vec2f(edge.y, -edge.x));
  return vec4f(n, 0.0, dot(n, a));
}

// Its caps, then the side through corner k - 2 and the next corner; those past its corners are never read.
fn prismPlanes(points: array<vec2f, 5>, count: i32, half: f32) -> array<vec4f, 7> {
  let p0 = points[0];
  let n0 = select(p0, points[1], count > 1);
  let n1 = select(p0, points[2], count > 2);
  let n2 = select(p0, points[3], count > 3);
  let n3 = select(p0, points[4], count > 4);
  var p5 = vec4f(0.0, 0.0, 0.0, 0.0);
  var p6 = vec4f(0.0, 0.0, 0.0, 0.0);
  if (count > 3) {
    p5 = edgePlane(points[3], n3);
  }
  if (count > 4) {
    p6 = edgePlane(points[4], p0);
  }
  return array<vec4f, 7>(
    vec4f(0.0, 0.0, 1.0, half),
    vec4f(0.0, 0.0, -1.0, half),
    edgePlane(p0, n0),
    edgePlane(points[1], n1),
    edgePlane(points[2], n2),
    p5,
    p6,
  );
}

fn plane(prism: Prism, k: i32) -> vec4f {
  return prism.planes[k];
}

fn trace(prism: Prism, ro: vec3f, rd: vec3f) -> Hit {
  var hit: Hit;
  hit.near = -1e9;
  hit.far = 1e9;
  hit.normal = vec3f(0.0, 0.0, 1.0);
  for (var k = 0; k < 7; k += 1) {
    if (k < prism.count + 2) {
      let p = plane(prism, k);
      let denom = dot(p.xyz, rd);
      let gap = p.w - dot(p.xyz, ro);
      if (abs(denom) < 1e-7) {
        if (gap < 0.0) { hit.far = -1e9; }
      } else {
        let t = gap / denom;
        if (denom < 0.0) {
          if (t > hit.near) {
            hit.near = t;
            hit.normal = p.xyz;
          }
        } else if (t < hit.far) {
          hit.far = t;
        }
      }
    }
  }
  return hit;
}

fn exitFrom(prism: Prism, ro: vec3f, rd: vec3f) -> vec4f {
  var best = 1e9;
  var normal = vec3f(0.0, 0.0, -1.0);
  for (var k = 0; k < 7; k += 1) {
    if (k < prism.count + 2) {
      let p = plane(prism, k);
      let denom = dot(p.xyz, rd);
      if (denom > 1e-6) {
        let t = (p.w - dot(p.xyz, ro)) / denom;
        if (t < best) {
          best = t;
          normal = p.xyz;
        }
      }
    }
  }
  return vec4f(normal, max(best, 0.0));
}

fn rectLight(r: vec3f, dir: vec3f, across: vec3f, up: vec3f, extent: vec2f, soft: f32) -> f32 {
  let facing = dot(r, dir);
  if (facing <= 0.0) { return 0.0; }
  let inv = 1.0 / facing;
  let u = dot(r, across) * inv;
  let v = dot(r, up) * inv;
  let a = 1.0 - smoothstep(extent.x - soft, extent.x + soft, abs(u));
  let b = 1.0 - smoothstep(extent.y - soft, extent.y + soft, abs(v));
  return a * b;
}

const KEY_DIR = vec3f(-0.28, 0.72, 0.64) / length(vec3f(-0.28, 0.72, 0.64));
const LEFT_DIR = vec3f(-0.86, 0.12, 0.5) / length(vec3f(-0.86, 0.12, 0.5));
const LEFT_ACROSS = vec3f(0.5, 0.0, 0.86) / length(vec3f(0.5, 0.0, 0.86));
const LEFT_UP = cross(LEFT_DIR, LEFT_ACROSS);
const RIM_DIR = vec3f(0.78, 0.22, -0.58) / length(vec3f(0.78, 0.22, -0.58));
const TOP_DIR = vec3f(0.05, 0.94, -0.33) / length(vec3f(0.05, 0.94, -0.33));
const TOP_ACROSS = vec3f(1.0, 0.0, 0.0);
const TOP_UP = cross(TOP_DIR, TOP_ACROSS);

fn lobe(r: vec3f, dir: vec3f, inv_w2: f32) -> f32 {
  return exp((dot(r, dir) - 1.0) * inv_w2);
}

fn studio(r: vec3f, soft: f32, accent: vec3f, ink: vec3f) -> vec3f {
  let sky = clamp(r.y * 0.5 + 0.5, 0.0, 1.0);
  var col = mix(ink * 0.03, ink * 0.12 + accent * 0.03, smoothstep(0.25, 0.95, sky));
  col += mix(ink, vec3f(1.0), 0.6) * lobe(r, KEY_DIR, 1.0 / (0.38 * 0.38)) * 3.6;
  col += mix(accent, vec3f(1.0), 0.2) * lobe(r, RIM_DIR, 1.0 / (0.34 * 0.34)) * 3.4;
  col += vec3f(1.0, 0.98, 1.0) * (
    rectLight(r, LEFT_DIR, LEFT_ACROSS, LEFT_UP, vec2f(0.12, 0.8), 0.08 + soft) * 3.2 +
    rectLight(r, TOP_DIR, TOP_ACROSS, TOP_UP, vec2f(0.9, 0.1), 0.08 + soft) * 2.6
  );
  return col;
}

fn schlick(cosine: f32, f0: f32) -> f32 {
  let x = 1.0 - clamp(cosine, 0.0, 1.0);
  let x2 = x * x;
  return f0 + (1.0 - f0) * (x2 * x2 * x);
}

fn rayFor(pixel: vec2f) -> vec3f {
  let x = pixel.x - layerInfo.view.x * 0.5;
  let y = layerInfo.view.y * 0.5 - pixel.y;
  return normalize(scene.forward.xyz * layerInfo.view.z + scene.right.xyz * x + scene.up.xyz * y);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4f {
  let pixel = in.position.xy;
  let center = in.center.xyz;
  let size = in.center.w;
  let axis = in.axis.xyz;
  let plateNormal = in.normal.xyz;
  let side = normalize(cross(plateNormal, axis));
  let count = i32(in.p4.z);

  let eye = scene.eye.xyz;
  let toLocal = mat3x3f(axis.x, side.x, plateNormal.x, axis.y, side.y, plateNormal.y, axis.z, side.z, plateNormal.z);
  let origin = toLocal * (eye - center) / size;

  let rd = rayFor(pixel);
  let ray = toLocal * rd;
  let denom = ray.z;
  let flatT = -origin.z / select(denom, 1e-4, abs(denom) < 1e-4);
  let flatPoint = origin.xy + ray.xy * flatT;
  let footprint = max(length(fwidth(flatPoint)) * 0.7, 1e-4);
  let softBase = clamp(length(fwidth(reflect(rd, plateNormal))) * 0.5, 0.0, 0.5);

  let tops = array<vec2f, 5>(in.topA.xy, in.topA.zw, in.topB.xy, in.topB.zw, in.topC.xy);
  let bottoms = array<vec2f, 5>(in.bottomA.xy, in.bottomA.zw, in.bottomB.xy, in.bottomB.zw, in.bottomC.xy);
  let coverage = max(outlineCoverage(pixel, tops, count), outlineCoverage(pixel, bottoms, count));
  if (coverage <= 0.001) { discard; }

  var prism: Prism;
  prism.points = array<vec2f, 5>(in.p01.xy, in.p01.zw, in.p23.xy, in.p23.zw, in.p4.xy);
  prism.count = count;
  prism.half = in.axis.w;
  prism.planes = prismPlanes(prism.points, count, prism.half);

  let primary = trace(prism, origin, ray);
  let facing = select(-1.0, 1.0, origin.z > 0.0);
  let capT = (facing * prism.half - origin.z) / select(ray.z, -1e-4 * facing, abs(ray.z) < 1e-4);
  let missed = primary.near > primary.far;
  let hitT = select(primary.near, capT, missed);
  let hitNormal = select(primary.normal, vec3f(0.0, 0.0, facing), missed);
  if (hitT <= 0.0) { discard; }

  let fromLocal = mat3x3f(axis, side, plateNormal);
  let local = origin + ray * hitT;
  let worldRay = fromLocal * ray;
  let viewDepth = max(hitT * size * dot(worldRay, scene.forward.xyz), 0.05);

  let radius = max(prism.half * 1.15, footprint * 2.5);
  var n = hitNormal;
  var bevel = 0.0;
  if (abs(n.z) > 0.5) {
    var gap = 1e9;
    for (var k = 2; k < 7; k += 1) {
      if (k < prism.count + 2) {
        let p = plane(prism, k);
        gap = min(gap, p.w - dot(p.xy, local.xy));
      }
    }
    if (gap < radius) {
      var toward = vec2f(0.0);
      let inv_r = -1.0 / (radius * 0.35);
      for (var k = 2; k < 7; k += 1) {
        if (k < prism.count + 2) {
          let p = plane(prism, k);
          let g = p.w - dot(p.xy, local.xy);
          toward += p.xy * exp((g - gap) * inv_r);
        }
      }
      toward = normalize(toward);
      bevel = clamp(1.0 - gap / radius, 0.0, 1.0);
      let angle = bevel * bevel * 0.7853982;
      n = normalize(n * cos(angle) + vec3f(toward, 0.0) * sin(angle));
    }
  } else {
    let gap = prism.half - abs(local.z);
    if (gap < radius) {
      bevel = clamp(1.0 - gap / radius, 0.0, 1.0);
      let angle = bevel * bevel * 0.7853982;
      n = normalize(n * cos(angle) + vec3f(0.0, 0.0, sign(local.z)) * sin(angle));
    }
  }
  let bendRate = 1.8 / max(radius / footprint, 1.0);
  let normal = normalize(fromLocal * n);
  let view = -worldRay;
  let reflected = reflect(worldRay, normal);
  let soft = softBase + bendRate * smoothstep(0.0, 0.25, bevel) * 1.2 + clamp(footprint * 0.6, 0.0, 0.5);
  let ndv = clamp(dot(normal, view), 0.0, 1.0);

  let accent = scene.accent.rgb;
  let base = scene.shard.rgb;
  let world = center + fromLocal * local * size;
  let height = clamp(0.5 + world.y * 0.45, 0.0, 1.0);
  let tone = mix(accent, base, height);
  let body = mix(tone, mix(base, accent, 0.5), in.normal.w * 0.3);
  let wrap = clamp(dot(normal, KEY_DIR) * 0.5 + 0.5, 0.0, 1.0);

  let fresnel = schlick(ndv, 0.04);
  let env = studio(reflected, soft, accent, body);
  var light = vec3f(0.0);
  var cursor = local;
  var direction = toLocal * refract(worldRay, normal, 1.0 / 1.5);
  var travelled = 0.0;
  var carry = 1.0 - fresnel;
  var through = 0.0;
  let absorb_coeff = -(vec3f(1.0) - body) * (size * 22.0);
  let soft_in = soft * 2.0 + 0.04;
  let max_bounces = select(2, 1, layerInfo.look.y > 0.5);
  for (var bounce = 0; bounce < 2; bounce += 1) {
    if (bounce >= max_bounces || carry < 0.015) { break; }
    let outlet = exitFrom(prism, cursor, direction);
    travelled += outlet.w;
    cursor = cursor + direction * outlet.w;
    let outward = outlet.xyz;
    let escaped = refract(direction, -outward, 1.5);
    if (dot(escaped, escaped) > 0.0) {
      let leave = schlick(dot(direction, outward), 0.04);
      let worldOut = normalize(fromLocal * escaped);
      let absorb = exp(absorb_coeff * travelled);
      let straight = smoothstep(0.97, 0.999, dot(worldOut, worldRay));
      let energy = carry * (1.0 - leave);
      if (straight < 0.999) {
        light += studio(worldOut, soft_in, accent, body) * absorb * energy * (1.0 - straight) * 2.0;
      }
      through += energy * straight * (absorb.r + absorb.g + absorb.b) * (1.0 / 3.0);
      carry *= leave;
    }
    direction = reflect(direction, outward);
  }
  let omz = clamp(1.0 - abs(n.z), 0.0, 1.0);
  let edge = max(omz * sqrt(sqrt(omz)), bevel * bevel * 0.85);
  let glow = mix(mix(body, accent, 0.35), vec3f(1.0), 0.28) * edge * (0.35 + 0.45 * wrap);
  var color = (env * fresnel * 0.85 + light * (1.0 - smoothstep(0.0, 0.6, bevel)) + body * 0.02 + glow) * 1.3;
  var alpha = clamp(1.0 - through + edge * 0.25, 0.0, 1.0);

  let haze = smoothstep(3.5, 12.0, viewDepth) * layerInfo.look.x;
  let hazeColor = mix(base, accent, 0.5) * 0.3;
  color = mix(color, hazeColor * alpha + color * 0.3, haze);
  let flash = in.p4.w;
  if (flash > 0.0) {
    color += mix(accent, vec3f(1.0), 0.35) * flash * 0.5 * max(alpha, 0.35);
    alpha = max(alpha, flash * 0.45);
  }
  return vec4f(color, alpha) * (coverage * layerInfo.look.z);
}
