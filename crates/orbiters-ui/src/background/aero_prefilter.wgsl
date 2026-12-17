// Aero Shards 2: single-pass bloom prefilter + 9-tap 2D Gaussian blur into level 0.

struct Bloom { texel: vec4f }
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linearSampler: sampler;
@group(0) @binding(2) var<uniform> bloom: Bloom;

fn bright(uv: vec2f) -> vec3f {
  let color = textureSampleLevel(source, linearSampler, uv, 0.0).rgb;
  let peak = max(max(color.r, color.g), color.b);
  return color * smoothstep(bloom.texel.z, bloom.texel.z + bloom.texel.w, peak);
}

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
  let t = bloom.texel.xy;
  let ax = vec2f(t.x * 1.85, 0.0);
  let ay = vec2f(0.0, t.y * 1.85);
  let d1 = vec2f(t.x * 1.65, t.y * 1.65);
  let d2 = vec2f(t.x * 1.65, -t.y * 1.65);
  var color = bright(uv) * 0.20;
  color += (bright(uv + ax) + bright(uv - ax) + bright(uv + ay) + bright(uv - ay)) * 0.11;
  color += (bright(uv + d1) + bright(uv - d1) + bright(uv + d2) + bright(uv - d2)) * 0.09;
  return vec4f(color, 0.0);
}
