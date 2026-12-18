// React Bits, Copyright (c) 2026 David Haz. MIT + Commons Clause (assets/licenses/react-bits.txt).
// Aero Shards (react-bits' current `AeroShards.jsx`), its WGSL word for word: a ribbon's depth of field, one direction.

struct Spread { texel: vec4f }
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linearSampler: sampler;
@group(0) @binding(2) var<uniform> spreadInfo: Spread;

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
  let sigma = max(spreadInfo.texel.z, 0.3);
  let reach = min(i32(ceil(sigma * 2.6)), 20);
  let inv = -0.5 / (sigma * sigma);
  var total = textureSampleLevel(source, linearSampler, uv, 0.0);
  var weight = 1.0;
  // Hardware bilinear tap pairing: pairs (i, i+1) into one filtered fetch with mathematically identical Gaussian weights.
  var i = 1;
  loop {
    if (i > reach) { break; }
    let f1 = f32(i);
    let w1 = exp(f1 * f1 * inv);
    if (i + 1 <= reach) {
      let f2 = f32(i + 1);
      let w2 = exp(f2 * f2 * inv);
      let w = w1 + w2;
      let o = spreadInfo.texel.xy * ((f1 * w1 + f2 * w2) / w);
      total += (textureSampleLevel(source, linearSampler, uv + o, 0.0) + textureSampleLevel(source, linearSampler, uv - o, 0.0)) * w;
      weight += 2.0 * w;
      i += 2;
    } else {
      let o = spreadInfo.texel.xy * f1;
      total += (textureSampleLevel(source, linearSampler, uv + o, 0.0) + textureSampleLevel(source, linearSampler, uv - o, 0.0)) * w1;
      weight += 2.0 * w1;
      i += 1;
    }
  }
  return total / weight;
}
