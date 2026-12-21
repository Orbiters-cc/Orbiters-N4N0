// The macro lens: each pixel gathers a disc as wide as its circle of confusion.
@group(0) @binding(1) var tcol: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

@fragment
fn fs_main(@builtin(position) at: vec4f, @location(0) uv: vec2f) -> @location(0) vec4f {
  let res = k.frame.xy;
  let frag = uv * res;
  let c0 = textureLoad(tcol, vec2i(at.xy), 0);
  let r = abs(c0.a) * k.lens.w;
  if (r < 0.6) {
    return c0;
  }
  var acc = c0.rgb;
  var wsum = 1.0;
  let rot = hash(frag) * 6.2831;
  for (var i = 0; i < 40; i++) {
    let f = (f32(i) + 0.5) / 40.0;
    let rr = sqrt(f) * r;
    let a = rot + f32(i) * 2.39996;
    let s = textureSampleLevel(tcol, smp, gl_tex((frag + vec2f(cos(a), sin(a)) * rr) / res), 0.0);
    let sr = abs(s.a) * k.lens.w;
    var w = mix(0.25, 1.0, smoothstep(rr - 1.5, rr + 1.5, sr));
    let lum = dot(s.rgb, vec3f(0.3, 0.59, 0.11));
    w *= 1.0 + lum * lum * 1.5;
    acc += s.rgb * w;
    wsum += w;
  }
  return vec4f(acc / wsum, c0.a);
}
