// The bloom's levels back up: a level with the smaller one over it.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var base: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  return vec4f(textureSampleLevel(base, linear_clamp, in.uv, 0.0).rgb + textureSampleLevel(source, linear_clamp, in.uv, 0.0).rgb * 0.8, 1.0);
}
