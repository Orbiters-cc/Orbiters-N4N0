// Aero Shards 2: fused bloom prefilter + horizontal Gaussian blur into level 0's scratch target.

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
  var color = bright(uv) * 0.181862;
  color += (bright(uv + delta * 1.423135) + bright(uv - delta * 1.423135)) * 0.284316;
  color += (bright(uv + delta * 3.326702) + bright(uv - delta * 3.326702)) * 0.106598;
  color += (bright(uv + delta * 5.242989) + bright(uv - delta * 5.242989)) * 0.018156;
  return vec4f(color, 0.0);
}
