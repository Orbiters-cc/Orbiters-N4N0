// React Bits, Copyright (c) 2026 David Haz. MIT + Commons Clause (assets/licenses/react-bits.txt).
// Aero Shards (react-bits' current `AeroShards.jsx`): the bloom's 5-tap vertical Gaussian blur.

struct Bloom { texel: vec4f }
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linearSampler: sampler;
@group(0) @binding(2) var<uniform> bloom: Bloom;

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
  let delta = bloom.texel.xy;
  var color = textureSampleLevel(source, linearSampler, uv, 0.0) * 0.2270270270;
  color += (textureSampleLevel(source, linearSampler, uv + delta * 1.3846153846, 0.0) + textureSampleLevel(source, linearSampler, uv - delta * 1.3846153846, 0.0)) * 0.3162162162;
  color += (textureSampleLevel(source, linearSampler, uv + delta * 3.2307692308, 0.0) + textureSampleLevel(source, linearSampler, uv - delta * 3.2307692308, 0.0)) * 0.0702702703;
  return color;
}
