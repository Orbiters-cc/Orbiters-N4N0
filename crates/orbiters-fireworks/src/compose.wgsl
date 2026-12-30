// The picture that is given away: sharp, soft and spilt light together, as a screen can show it, premultiplied.
@group(1) @binding(0) var<uniform> E: Eye;
@group(1) @binding(1) var SHARP: texture_2d<f32>;
@group(1) @binding(2) var SOFTLY: texture_2d<f32>;
@group(1) @binding(3) var SPILT: texture_2d<f32>;
@group(1) @binding(4) var SMOOTH: sampler;
@group(1) @binding(5) var WIDE: texture_2d<f32>;

//VARIANT//
/// How much of it shows at a place of the picture (0 to 1, from its top left corner): behind a page's words as good as nothing, so that they stand out
/// as they do without fireworks, and softly more and more round them. For the picture as the screen has it.
fn beside_words(uv: vec2f) -> f32 {
  if (dot(S.hush, vec4f(1.0)) <= 0.0) { return 1.0; }
  let p = uv * E.rect.zw * S.wash.z / E.rect.w;
  var k = 1.0;
  for (var i = 0; i < 4; i++) {
    let q = S.quiet[i];
    // (Sooner over and under them than beside: the strip the year burns in is no higher than the year.)
    let away = max(max(q.xy - p, p - q.zw), vec2f(0.0)) / vec2f(44.0, 20.0);
    k *= 1.0 - 0.95 * S.hush[i] * (1.0 - ramp(0.0, 1.0, length(away)));
  }
  // (Added up as light, half of what the screen has is a good deal less than half.)
  return select(k * k, k, ENCODE);
}
struct Full { @builtin(position) at: vec4f, @location(0) uv: vec2f };
@vertex fn vs_compose(@builtin(vertex_index) i: u32) -> Full {
  let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return Full(vec4f(p * 2.0 - 1.0, 0.0, 1.0), p);
}
fn encode(c: vec3f) -> vec3f { return select(1.055 * pow(max(c, vec3f(1e-6)), vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c < vec3f(0.0031308)); }
@fragment fn fs_compose(v: Full) -> @location(0) vec4f {
  T = S.t;
  // (y up here, down in the targets.)
  let px = E.rect.xy + vec2f(v.uv.x, 1.0 - v.uv.y) * E.rect.zw;
  let s = textureLoad(SHARP, vec2i(px), 0);
  // The quarter-fine pictures end with this eye's: nothing of the other's comes in.
  let q = clamp(px, E.rect.xy + 2.5, E.rect.xy + E.rect.zw - 2.5) * E.over.zw;
  let soft = textureSampleLevel(SOFTLY, SMOOTH, q, 0.0);
  let spilt = textureSampleLevel(SPILT, SMOOTH, q, 0.0).rgb * SPILL;
  var c = soft.rgb * (1.0 - s.a) + s.rgb + spilt;
  var hidden = 1.0 - (1.0 - soft.a) * (1.0 - s.a);
  // (Of a background: quieter toward the lower edge, where the page has most of its words.)
  let there = S.share * (1.0 - S.wash.x * (1.0 - ramp(0.0, 0.8, v.uv.y)));
  c *= there; hidden *= there;
  if (CLOSING) {
    // Whatever still glows then is gone as it ends.
    let left = 1.0 - ramp(S.secs - 0.6, S.secs, T);
    c *= left; hidden *= left;
  }
  if (THANKS) {
    let left = 1.0 - ramp(S.secs - 0.35, S.secs - 0.02, T);
    c *= left; hidden *= left;
  }
  let light = shown(c * mix(1.0, 1.5, S.day) * (1.0 - 0.45 * S.calm));
  // Light alone would be lost before a bright sky: where it is bright it hides a little of what is behind it.
  let most = max(max(light.r, light.g), light.b);
  // Over a background it takes the place of what is behind it: added to it, it would lose its colour there.
  let shown_ = finish(light);
  if (CLOSING) { hidden = max(hidden, most * mix(0.3, 0.75, S.day)); }
  // So with a message, whose world may be as bright; a little less where it is faint, or a headset that adds the two up as light had smoke round it.
  else {
    let full = max(max(shown_.r, shown_.g), shown_.b);
    hidden = max(hidden, 0.9 * select(full, mix(most, full, 0.88), THANKS));
  }
  return vec4f(shown_, hidden) * beside_words(vec2f(v.uv.x, 1.0 - v.uv.y));
}
/// By how much a burst brightens the background round it.
@fragment fn fs_light(v: Full) -> @location(0) vec4f {
  let px = E.rect.xy + vec2f(v.uv.x, 1.0 - v.uv.y) * E.rect.zw;
  // (The sixteenth-fine picture, between its pixels.)
  let size = vec2f(textureDimensions(WIDE));
  let q = px * E.over.xy * size;
  let i = floor(q - 0.5) + 0.5;
  let f = q - i;
  let w = f * f * (3.0 - 2.0 * f);
  let wide = textureSampleLevel(WIDE, SMOOTH, (i + w) / size, 0.0).rgb * S.share;
  let m = max(max(wide.r, wide.g), max(wide.b, 1e-5));
  return vec4f(wide / m * (1.0 - exp(-m * 5.0)) * 0.9 * beside_words(vec2f(v.uv.x, 1.0 - v.uv.y)), 0.0);
}
/// Light of any strength as a screen can show it: it keeps its colour, and only what is far too bright turns white.
fn shown(c: vec3f) -> vec3f {
  let m = max(max(c.r, c.g), max(c.b, 1e-5));
  let k = (1.0 - exp(-m)) / m;
  return mix(c * k, vec3f(1.0 - exp(-m)), (1.0 - exp(-max(m - 1.6, 0.0) * 0.1)) * 0.75);
}
fn finish(c: vec3f) -> vec3f { if (ENCODE) { return encode(c); } return c; }
