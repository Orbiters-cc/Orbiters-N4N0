// A level of the bloom: the one before at half its size, each pixel the mean of the four under it (one filtered read at
// their meeting point), held under 2.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_clamp: sampler;

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  return vec4f(min(textureSampleLevel(source, linear_clamp, in.uv, 0.0).rgb, vec3f(2.0)), 1.0);
}
