// What the scenes that answer the pointer share (`alive.rs`): one uniform, a little noise, the touches. Orbiters' own.
// Places are in heights of the window: x from 0 to its shape, y from 0 at the top to 1.
struct Alive {
  // Size in pixels, seconds moved, how far the scene has come in (0 to 1).
  view: vec4f,
  // The pointer's place, how much it is there (0 to 1, eased), and the shape of the window (its width over its height).
  hand: vec4f,
  a: vec4f,
  b: vec4f,
  c: vec4f,
  // Where the pointer leans the view (-0.5 to 0.5); 1 when a style of its own grid is laid over it; unused.
  lean: vec4f,
  // Each a place, an age in seconds (negative: none) and a strength: under 1 the pointer went by, 1 a press.
  touches: array<vec4f, 16>,
}
@group(0) @binding(0) var<uniform> u: Alive;

fn noise(p: vec2f) -> f32 {
  let i = floor(p);
  let f = p - i;
  let k = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash1(i), hash1(i + vec2f(1.0, 0.0)), k.x), mix(hash1(i + vec2f(0.0, 1.0)), hash1(i + vec2f(1.0, 1.0)), k.x), k.y);
}

fn fbm(p: vec2f) -> f32 {
  var q = p;
  var sum = 0.0;
  var amp = 0.5;
  for (var i = 0; i < 4; i++) {
    sum += amp * noise(q);
    q = vec2f(q.x * 1.6 - q.y * 1.2, q.x * 1.2 + q.y * 1.6) + 11.3;
    amp *= 0.5;
  }
  return sum / 0.9375;
}

fn place(in: Full) -> vec2f {
  return vec2f(in.uv.x * u.hand.w, 1.0 - in.uv.y);
}

// One pixel, in heights.
fn pixel() -> f32 {
  return 1.0 / max(u.view.y, 1.0);
}

fn turn(p: vec2f, a: f32) -> vec2f {
  let s = sin(a);
  let c = cos(a);
  return vec2f(c * p.x - s * p.y, s * p.x + c * p.y);
}

// Small lights of three sizes that breathe: how bright one is at `p`, `side` cells to a height.
fn star(p: vec2f, side: f32, share: f32) -> f32 {
  let q = p * side;
  let cell = floor(q);
  let r = hash2(cell);
  if (hash1(cell + 71.0) > share) {
    return 0.0;
  }
  let d = length(q - cell - 0.2 - 0.6 * r) / side;
  let size = max(pixel() * 0.8, 0.0009 + 0.0011 * r.x * r.x);
  let breath = 0.7 + 0.3 * sin(u.view.z * (0.4 + r.y) + 40.0 * r.x);
  return breath * (0.35 + 0.65 * r.y) * smoothstep(size * 1.8, size * 0.5, d);
}
