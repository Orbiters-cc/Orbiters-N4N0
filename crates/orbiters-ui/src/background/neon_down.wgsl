// A level of the bloom: single-pass clamped downsample + 9-tap 2D Gaussian blur directly into the mip target.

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
  let t = blur.direction.xy;
  let ax = vec2f(t.x * 1.6, 0.0);
  let ay = vec2f(0.0, t.y * 1.6);
  let d1 = vec2f(t.x * 1.4, t.y * 1.4);
  let d2 = vec2f(t.x * 1.4, -t.y * 1.4);
  var color = tap(in.uv) * 0.22;
  color += (tap(in.uv + ax) + tap(in.uv - ax) + tap(in.uv + ay) + tap(in.uv - ay)) * 0.115;
  color += (tap(in.uv + d1) + tap(in.uv - d1) + tap(in.uv + d2) + tap(in.uv - d2)) * 0.08;
  return vec4f(color, 1.0);
}
