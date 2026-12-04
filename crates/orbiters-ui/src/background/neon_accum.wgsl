// The scene and its bloom, over what was drawn before (the glyphs' short trails).

struct Accum {
  // The bloom's weight, how much of the new frame, unused, unused.
  mix: vec4f,
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var bloom: texture_2d<f32>;
@group(0) @binding(2) var previous: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var<uniform> a: Accum;

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let current = textureSampleLevel(scene, linear_clamp, in.uv, 0.0).rgb + textureSampleLevel(bloom, linear_clamp, in.uv, 0.0).rgb * a.mix.x;
  let before = textureSampleLevel(previous, linear_clamp, in.uv, 0.0).rgb;
  return vec4f(mix(before, current, a.mix.y), 1.0);
}
