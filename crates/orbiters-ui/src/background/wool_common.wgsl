// React Bits, Copyright (c) 2026 David Haz. MIT + Commons Clause (assets/licenses/react-bits.txt).
// Wool Stitches: the knitted-fabric background's mathematics in WGSL, its passes sharing this. No pointer: its focus stays
// where the reference rests it, and nothing under the pointer presses the stitches.
struct Wool {
  // Size in pixels, tan of half the field of view, tilt (radians).
  frame: vec4f,
  // Distance of the camera, stitch size (points), time, intro (0 to 1).
  cam: vec4f,
  // Travel offset, folds, fuzz.
  offset: vec4f,
  // Yarn (linear), pattern (0 snow, 1 stripes, 2 diamonds, 3 plain).
  base: vec4f,
  // Motif yarn (linear), day (1 for a light yarn).
  accent: vec4f,
  // Light direction, sheen.
  light: vec4f,
  // Focus (pixels, from the bottom), blur, largest circle of confusion (pixels).
  lens: vec4f,
  // Bloom, grain, exposure, 0.
  post: vec4f,
}

@group(0) @binding(0) var<uniform> k: Wool;

const PI: f32 = 3.14159265;

// GLSL's mod: the remainder toward minus infinity.
fn gmod(x: f32, y: f32) -> f32 {
  return x - y * floor(x / y);
}

fn hash(p0: vec2f) -> f32 {
  var p = fract(p0 * vec2f(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}

fn noise(p: vec2f) -> f32 {
  let i = floor(p);
  var f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2f(1.0, 0.0)), f.x), mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), f.x), f.y);
}

fn cam_up() -> vec3f {
  return vec3f(0.0, cos(k.frame.w), sin(k.frame.w));
}

fn cam_fwd() -> vec3f {
  return vec3f(0.0, sin(k.frame.w), -cos(k.frame.w));
}

fn cam_pos() -> vec3f {
  return -cam_fwd() * k.cam.x;
}

fn ray_at(frag: vec2f) -> vec3f {
  let r = k.frame.xy;
  let n = frag / r * 2.0 - 1.0;
  return normalize(vec3f(1.0, 0.0, 0.0) * n.x * k.frame.z * r.x / r.y + cam_up() * n.y * k.frame.z + cam_fwd());
}

struct Plane {
  p: vec3f,
  depth: f32,
}

fn plane_at(frag: vec2f) -> Plane {
  let d = ray_at(frag);
  let c = cam_pos();
  let t = -c.z / min(d.z, -1e-4);
  return Plane(c + d * t, t * dot(d, cam_fwd()));
}

fn uv_of(xy: vec2f) -> vec2f {
  let v = vec3f(xy, 0.0) - cam_pos();
  let z = dot(v, cam_fwd());
  let r = k.frame.xy;
  let n = vec2f(v.x / (z * k.frame.z * r.x / r.y), dot(v, cam_up()) / (z * k.frame.z));
  return n * 0.5 + 0.5;
}

// WebGL's texture coordinates (origin at the bottom left) as wgpu's.
fn gl_tex(uv: vec2f) -> vec2f {
  return vec2f(uv.x, 1.0 - uv.y);
}
