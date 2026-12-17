// A level of the bloom: fused downsample (clamped under 2) + horizontal 5-tap Gaussian blur into the scratch target.

struct BlurParams {
  direction: vec4f,
}
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var<uniform> blur: BlurParams;

fn tap(uv: vec2f) -> vec3f {
  return min(textureSampleLevel(source, linear_clamp, uv, 0.0).rgb, vec3f(2.0));
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let nearOffset = blur.direction.xy * 1.3846153846;
  let farOffset = blur.direction.xy * 3.2307692308;
  var color = tap(in.uv) * 0.2270270270;
  color += (tap(in.uv + nearOffset) + tap(in.uv - nearOffset)) * 0.3162162162;
  color += (tap(in.uv + farOffset) + tap(in.uv - farOffset)) * 0.0702702703;
  return vec4f(color, 1.0);
}
