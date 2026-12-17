// Aero Shards 2: single-pass bloom downsample + 9-tap 2D Gaussian blur.

struct Bloom { texel: vec4f }
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linearSampler: sampler;
@group(0) @binding(2) var<uniform> bloom: Bloom;

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
  let t = bloom.texel.xy;
  let ax = vec2f(t.x * 1.85, 0.0);
  let ay = vec2f(0.0, t.y * 1.85);
  let d1 = vec2f(t.x * 1.65, t.y * 1.65);
  let d2 = vec2f(t.x * 1.65, -t.y * 1.65);
  var color = textureSampleLevel(source, linearSampler, uv, 0.0) * 0.20;
  color += (
    textureSampleLevel(source, linearSampler, uv + ax, 0.0) +
    textureSampleLevel(source, linearSampler, uv - ax, 0.0) +
    textureSampleLevel(source, linearSampler, uv + ay, 0.0) +
    textureSampleLevel(source, linearSampler, uv - ay, 0.0)
  ) * 0.11;
  color += (
    textureSampleLevel(source, linearSampler, uv + d1, 0.0) +
    textureSampleLevel(source, linearSampler, uv - d1, 0.0) +
    textureSampleLevel(source, linearSampler, uv + d2, 0.0) +
    textureSampleLevel(source, linearSampler, uv - d2, 0.0)
  ) * 0.09;
  return color;
}
