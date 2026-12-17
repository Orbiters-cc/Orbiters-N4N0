// The scene and its four bloom levels (summed directly with energy-matched cascade weights), over what was drawn before
// (the glyphs' short trails).

struct Accum {
  // The bloom's weight, how much of the new frame, unused, unused.
  mix: vec4f,
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var bloom0: texture_2d<f32>;
@group(0) @binding(2) var bloom1: texture_2d<f32>;
@group(0) @binding(3) var bloom2: texture_2d<f32>;
@group(0) @binding(4) var bloom3: texture_2d<f32>;
@group(0) @binding(5) var previous: texture_2d<f32>;
@group(0) @binding(6) var linear_clamp: sampler;
@group(0) @binding(7) var<uniform> a: Accum;

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let bloom = textureSampleLevel(bloom0, linear_clamp, in.uv, 0.0).rgb
    + textureSampleLevel(bloom1, linear_clamp, in.uv, 0.0).rgb * 0.85
    + textureSampleLevel(bloom2, linear_clamp, in.uv, 0.0).rgb * 0.72
    + textureSampleLevel(bloom3, linear_clamp, in.uv, 0.0).rgb * 0.65;
  let current = textureSampleLevel(scene, linear_clamp, in.uv, 0.0).rgb + bloom * a.mix.x;
  let before = textureSampleLevel(previous, linear_clamp, in.uv, 0.0).rgb;
  return vec4f(mix(before, current, a.mix.y), 1.0);
}
