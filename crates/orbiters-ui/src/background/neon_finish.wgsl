// The light, feathered at the edges with a little colour split, its brightest tones rolled off toward white; laid over the
// background's first colour (the website lays the canvas over its page the same way).

struct Finish {
  // The target's size, the edges' feather, the colour split.
  frame: vec4f,
  // What it lies on.
  ground: vec4f,
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var<uniform> f: Finish;

fn feather(x: f32, w: f32) -> f32 {
  if (w <= 0.0) {
    return 1.0;
  }
  let t = clamp(min(x, 1.0 - x) / w, 0.0, 1.0);
  return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn edge_mask(uv: vec2f) -> f32 {
  return feather(uv.x, f.frame.z * 0.34) * feather(uv.y, f.frame.z * 0.44);
}

fn light_at(uv: vec2f) -> vec3f {
  return textureSampleLevel(scene, linear_clamp, uv, 0.0).rgb;
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let uv = in.uv;
  let res = f.frame.xy;
  let m = edge_mask(uv);
  let aspect = vec2f(res.x / res.y, 1.0);
  let dir = (uv - 0.5) * aspect;
  let edge = 1.0 - m;
  let shift = dir * f.frame.w * (0.004 + 0.05 * edge * edge) / aspect;
  let ur = uv + shift;
  let ub = uv - shift;
  let c = vec3f(light_at(ur).r * edge_mask(ur), light_at(uv).g * m, light_at(ub).b * edge_mask(ub));
  let peak = max(max(c.r, c.g), c.b);
  if (peak <= 0.0005) {
    return vec4f(f.ground.rgb, 1.0);
  }
  var mapped = peak;
  if (peak >= 0.75) {
    mapped = 0.75 + 0.25 * (1.0 - exp(-(peak - 0.75) / 0.25));
  }
  var col = c * (mapped / peak);
  col = mix(col, vec3f(mapped), smoothstep(0.9, 2.6, peak) * 0.55);
  let alpha = clamp(max(max(col.r, col.g), col.b), 0.0, 1.0);
  // Premultiplied light over the ground.
  return vec4f(min(col, vec3f(1.0)) + f.ground.rgb * (1.0 - alpha), 1.0);
}
