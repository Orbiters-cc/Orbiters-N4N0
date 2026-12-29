// The light that spills round what is bright, and the picture that is given away.
struct Pass { to: vec4f, from_: vec4f, over: vec4f, how: vec4f };
@group(0) @binding(0) var<uniform> P: Pass;
@group(0) @binding(1) var A: texture_2d<f32>;
@group(0) @binding(2) var B: texture_2d<f32>;
@group(0) @binding(3) var SM: sampler;
struct Full { @builtin(position) at: vec4f, @location(0) uv: vec2f };
@vertex fn vs(@builtin(vertex_index) i: u32) -> Full {
  let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return Full(vec4f(p * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), p);
}
// A place of A, which stays within this eye's part of it.
fn a(uv: vec2f, off: vec2f) -> vec4f {
  let p = clamp(P.from_.xy + uv * P.from_.zw + off, P.from_.xy + 0.5, P.from_.xy + P.from_.zw - 0.5);
  return textureSampleLevel(A, SM, p * P.over.xy, 0.0);
}
// Things (the menu's tiles, confetti) do not shine; only light does. None of it is so bright that a single spark lights up all round it.
fn lit(off: vec2f, uv: vec2f) -> vec3f { let c = a(uv, off); return min(c.rgb * (1.0 - min(c.a, 1.0)), vec3f(12.0)); }
// The sharp picture to a quarter: every pixel of it counts once.
@fragment fn fs_quarter(v: Full) -> @location(0) vec4f {
  let c = lit(vec2f(-1.0, -1.0), v.uv) + lit(vec2f(1.0, -1.0), v.uv) + lit(vec2f(-1.0, 1.0), v.uv) + lit(vec2f(1.0, 1.0), v.uv);
  return vec4f(c * 0.25, 0.0);
}
@fragment fn fs_down(v: Full) -> @location(0) vec4f {
  let c = a(v.uv, vec2f(0.0)).rgb * 0.4 + (a(v.uv, vec2f(-1.5, -1.5)).rgb + a(v.uv, vec2f(1.5, -1.5)).rgb + a(v.uv, vec2f(-1.5, 1.5)).rgb + a(v.uv, vec2f(1.5, 1.5)).rgb) * 0.15;
  return vec4f(c, 0.0);
}
@fragment fn fs_up(v: Full) -> @location(0) vec4f {
  let c = a(v.uv, vec2f(0.0)).rgb * 0.28 + (a(v.uv, vec2f(-1.0, 0.0)).rgb + a(v.uv, vec2f(1.0, 0.0)).rgb + a(v.uv, vec2f(0.0, 1.0)).rgb + a(v.uv, vec2f(0.0, -1.0)).rgb) * 0.12
    + (a(v.uv, vec2f(-1.0, -1.0)).rgb + a(v.uv, vec2f(1.0, -1.0)).rgb + a(v.uv, vec2f(-1.0, 1.0)).rgb + a(v.uv, vec2f(1.0, 1.0)).rgb) * 0.06;
  return vec4f(c * P.how.x, 0.0);
}
