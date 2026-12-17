// Aero Shards 2: fused bloom prefilter + 5-tap horizontal Gaussian blur into level 0's scratch target.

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
  let delta = bloom.texel.xy;
  var color = bright(uv) * 0.2270270270;
  color += (bright(uv + delta * 1.3846153846) + bright(uv - delta * 1.3846153846)) * 0.3162162162;
  color += (bright(uv + delta * 3.2307692308) + bright(uv - delta * 3.2307692308)) * 0.0702702703;
  return vec4f(color, 0.0);
}
