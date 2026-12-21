// Its bloom: down a chain of halves (the first keeping only what is bright), then back up, each level added to the one above.
struct Step {
  // Texel of what is read, first (1) or not.
  texel: vec4f,
}
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> step: Step;

fn at(uv: vec2f, o: vec2f) -> vec3f {
  return textureSampleLevel(src, smp, vec2f(uv.x, 1.0 - uv.y) + o * step.texel.xy * vec2f(1.0, -1.0), 0.0).rgb;
}

@fragment
fn fs_down(@location(0) uv: vec2f) -> @location(0) vec4f {
  let a = at(uv, vec2f(-1.0, -1.0));
  let b = at(uv, vec2f(1.0, -1.0));
  let c = at(uv, vec2f(-1.0, 1.0));
  let d = at(uv, vec2f(1.0, 1.0));
  let e = at(uv, vec2f(0.0));
  var col = (a + b + c + d) * 0.125 + e * 0.5;
  if (step.texel.z > 0.5) {
    let br = max(col.r, max(col.g, col.b));
    var soft = clamp(br - 0.35, 0.0, 0.6);
    soft = soft * soft / 2.4;
    col *= max(soft, br - 0.65) / max(br, 1e-4);
  }
  return vec4f(col, 1.0);
}

@fragment
fn fs_up(@location(0) uv: vec2f) -> @location(0) vec4f {
  var col = at(uv, vec2f(0.0)) * 4.0;
  col += (at(uv, vec2f(-1.0, 0.0)) + at(uv, vec2f(1.0, 0.0)) + at(uv, vec2f(0.0, -1.0)) + at(uv, vec2f(0.0, 1.0))) * 2.0;
  col += at(uv, vec2f(-1.0, -1.0)) + at(uv, vec2f(1.0, -1.0)) + at(uv, vec2f(-1.0, 1.0)) + at(uv, vec2f(1.0, 1.0));
  return vec4f(col / 16.0, 1.0);
}
