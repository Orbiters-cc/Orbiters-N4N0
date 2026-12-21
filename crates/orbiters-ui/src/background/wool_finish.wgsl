// The picture: the lens's, its bloom, the film's response and a little grain.
@group(0) @binding(1) var tcol: texture_2d<f32>;
@group(0) @binding(2) var tbloom: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;

fn aces(x: vec3f) -> vec3f {
  return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs_main(@builtin(position) at: vec4f, @location(0) uv: vec2f) -> @location(0) vec4f {
  let frag = uv * k.frame.xy;
  let t = gl_tex(uv);
  var col = textureLoad(tcol, vec2i(at.xy), 0).rgb + textureSampleLevel(tbloom, smp, t, 0.0).rgb * k.post.x;
  col = aces(col * k.post.z);
  col = pow(col, vec3f(1.0 / 2.2));
  let lum = dot(col, vec3f(0.3, 0.59, 0.11));
  let time = k.cam.z;
  let g = hash(frag + fract(time * 7.13) * vec2f(311.0, 157.0)) + hash(frag * 1.7 + fract(time * 3.7) * 91.0) - 1.0;
  col += g * k.post.y * mix(1.0, 0.45, lum);
  return vec4f(clamp(col, vec3f(0.0), vec3f(1.0)), 1.0);
}
