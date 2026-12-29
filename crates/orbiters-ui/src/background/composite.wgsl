// How orbiters.cc lays a creator's background behind a page (`personalization.css`, `.creator-background`): the scene over
// its palette's gradient, under a dark wash from a quarter at the top to three quarters at the bottom, the whole at the
// background's own opacity; then Orbiters - N4N0's veil, as dark as the words on the page need.
struct Over {
  // Size in points, the group's opacity, the veil's.
  frame: vec4f,
  // 1 when the target stores linear colour; pixels per point; how far the scene faded in; 1 for a picture of it alone,
  // which has no wash.
  extra: vec4f,
  a: vec4f,
  b: vec4f,
  c: vec4f,
  // The page's colour; the corners' radius in points.
  page: vec4f,
  // What share of the picture's cells the window shows, across and down (whole cells may go past its edge); 2 when the
  // picture is one of characters (`finish_cells.wgsl`: the ink, and which one); 1 when
  // there may be fireworks in it (how far it is faded in then).
  fit: vec4f,
  // A colour over it, and how much of that (what somebody chose over their own picture).
  tinted: vec4f,
}
@group(0) @binding(0) var<uniform> u: Over;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;

// How bright the ground between a character's strokes is, of its ink.
const BETWEEN: f32 = 0.18;

// The picture at `uv`. One of characters is given as its mean here: a copy to be blurred needs no letters.
fn laid(uv: vec2f) -> vec4f {
  let s = textureSampleLevel(scene, linear_clamp, uv * u.fit.xy, 0.0);
  if (u.fit.z > 1.5) {
    return vec4f(s.rgb * mix(BETWEEN, 1.0, 0.45 * s.a), 1.0);
  }
  return s;
}

// How much of the picture there is fireworks, from its alpha: they are laid as bright as they are, not as quiet as the background.
fn fired(alpha: f32) -> f32 {
  if (u.fit.w <= 0.0) {
    return 0.0;
  }
  return clamp(select(alpha, (fract(alpha * 16.0) - 0.1) * 1.25, u.fit.z > 1.5), 0.0, 1.0);
}

// The background's own opacity, or the fireworks'.
fn present(fire: f32) -> f32 {
  return mix(u.frame.z, max(u.frame.z, 0.9 * u.fit.w), fire);
}

// The page's wash, a quarter at the top to three quarters at the bottom; half of it over fireworks.
fn wash(col: vec3f, y: f32, fire: f32) -> vec3f {
  return mix(col, u.page.rgb, mix(0.25, 0.75, y) * (1.0 - 0.5 * fire));
}

// What lies over it all, the colour somebody chose over their own picture and then the veil: less of both over fireworks.
fn covered(c: vec4f, fire: f32) -> vec4f {
  let spared = 1.0 - 0.6 * fire;
  let tint = u.tinted.w * spared;
  let veil = u.frame.w * spared;
  let out = vec4f(mix(c.rgb, u.tinted.rgb, tint), c.a + tint * (1.0 - c.a));
  return vec4f(out.rgb * (1.0 - veil), out.a + veil * (1.0 - out.a));
}

fn srgb_to_linear(c: vec3f) -> vec3f {
  let lo = c / 12.92;
  let hi = pow((c + 0.055) / 1.055, vec3f(2.4));
  return select(hi, lo, c <= vec3f(0.04045));
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let uv = vec2f(in.uv.x, 1.0 - in.uv.y);
  let size = u.frame.xy;
  let p = uv * size;

  var s = vec4f(0.0);
  if (u.extra.w > 0.5) {
    // Painted smaller than it was drawn: 4-tap bilinear box filter (matches 9-tap mean at <half the texture fetches).
    let d = 0.25 / (size * u.extra.y);
    s = 0.25 * (
      laid(uv + vec2f(-d.x, -d.y)) +
      laid(uv + vec2f( d.x, -d.y)) +
      laid(uv + vec2f(-d.x,  d.y)) +
      laid(uv + vec2f( d.x,  d.y))
    );
  } else {
    s = laid(uv);
  }
  let fire = fired(s.a);
  if (u.fit.w > 0.0) {
    s.a = 1.0;
  }
  let sa = s.a * u.extra.z;
  var col = s.rgb * u.extra.z;
  if (sa < 0.999) {
    // linear-gradient(140deg, a, c)
    let dir = vec2f(0.64278761, 0.76604444);
    let len = abs(size.x * dir.x) + abs(size.y * dir.y);
    let along = clamp(dot(p - 0.5 * size, dir) / len + 0.5, 0.0, 1.0);
    var grad = mix(u.a.rgb, u.c.rgb, along);
    // radial-gradient(ellipse at 20% 20%, b, transparent 65%): to the farthest corner, in the farthest sides' ratio.
    let center = 0.2 * size;
    let radius = 0.8 * size * 1.41421356;
    let t = clamp(length((p - center) / radius) / 0.65, 0.0, 1.0);
    grad = mix(grad, u.b.rgb, 1.0 - t);
    col += grad * (1.0 - sa);
  }
  if (u.extra.w < 0.5) {
    col = wash(col, uv.y, fire);
  }
  let k = present(fire);
  // The veil lies over the group and what is behind it, as one layer of black.
  var out = covered(vec4f(col * k, k), fire);
  // Rounded corners (a picture of it in a card).
  let r = u.page.w;
  if (r > 0.5) {
    let d = abs(p - 0.5 * size) - (0.5 * size - r);
    out *= clamp(0.5 - (length(max(d, vec2f(0.0))) + min(max(d.x, d.y), 0.0) - r) * u.extra.y, 0.0, 1.0);
  }
  if (u.extra.x > 0.5) {
    out = vec4f(srgb_to_linear(out.rgb / max(out.a, 1e-4)) * out.a, out.a);
  }
  return out;
}

// Fast opaque full-window composite (fade == 1, no rounded corners, not a picker tile): composites directly over
// `u.page.rgb` with blend=None (zero framebuffer read-modify-write, no separate ink_950 fill pass needed).
@fragment
fn fs_opaque(in: Full) -> @location(0) vec4f {
  let uv = vec2f(in.uv.x, 1.0 - in.uv.y);
  var s = laid(uv);
  let fire = fired(s.a);
  if (u.fit.w > 0.0) {
    s.a = 1.0;
  }
  let sa = s.a * u.extra.z;
  var col = s.rgb * u.extra.z;
  if (sa < 0.999) {
    let size = u.frame.xy;
    let p = uv * size;
    let dir = vec2f(0.64278761, 0.76604444);
    let len = abs(size.x * dir.x) + abs(size.y * dir.y);
    let along = clamp(dot(p - 0.5 * size, dir) / len + 0.5, 0.0, 1.0);
    var grad = mix(u.a.rgb, u.c.rgb, along);
    let center = 0.2 * size;
    let radius = 0.8 * size * 1.41421356;
    let t = clamp(length((p - center) / radius) / 0.65, 0.0, 1.0);
    grad = mix(grad, u.b.rgb, 1.0 - t);
    col += grad * (1.0 - sa);
  }
  col = wash(col, uv.y, fire);
  let k = present(fire);
  var rgb = covered(vec4f(col * k + u.page.rgb * (1.0 - k), 1.0), fire).rgb;
  if (u.extra.x > 0.5) {
    rgb = srgb_to_linear(rgb);
  }
  return vec4f(rgb, 1.0);
}

// The same two for a picture of characters: each cell's own is drawn at the window's own pixels, so it is sharp at any size
// and the picture kept is one texel a character.
@group(0) @binding(3) var glyphs: texture_2d<f32>;

// (Its alpha: how much of it is fireworks.)
fn written(uv: vec2f) -> vec4f {
  let cells = vec2f(textureDimensions(scene));
  let at = uv * u.fit.xy * cells;
  let cell = clamp(floor(at), vec2f(0.0), cells - 1.0);
  let ink = textureLoad(scene, vec2i(cell), 0);
  let size = vec2f(textureDimensions(glyphs));
  let wide = size.x / 16.0;
  // The level of the letters nearest to the size they are drawn at, and never the next letter's edge.
  let tall = u.frame.y * u.extra.y / max(cells.y * u.fit.y, 1.0);
  let level = clamp(log2(size.y / max(tall, 1.0)), 0.0, 4.0);
  let half_ = 0.5 * exp2(ceil(level));
  let x = clamp((at.x - cell.x) * wide, half_, wide - half_);
  let y = clamp((at.y - cell.y) * size.y, half_, size.y - half_);
  let there = textureSampleLevel(glyphs, linear_clamp, vec2f(floor(ink.a * 16.0) * wide + x, y) / size, level).r;
  // (A thin stroke never quite fills a pixel: lifted, so that it reads.)
  // Between the strokes of a character that is fireworks, their light: strokes alone cover too little to be seen as light.
  let fire = fired(ink.a);
  return vec4f(ink.rgb * mix(mix(BETWEEN, 0.26, fire), 1.0, min(there * mix(1.35, 1.8, fire), 1.0)), fire);
}

fn washed(uv: vec2f) -> vec4f {
  let w = written(uv);
  return vec4f(wash(w.rgb, uv.y, w.a), w.a);
}

@fragment
fn fs_written(in: Full) -> @location(0) vec4f {
  let uv = vec2f(in.uv.x, 1.0 - in.uv.y);
  let col = washed(uv);
  let k = present(col.a);
  var out = covered(vec4f(col.rgb * k, k), col.a);
  if (u.extra.x > 0.5) {
    out = vec4f(srgb_to_linear(out.rgb / max(out.a, 1e-4)) * out.a, out.a);
  }
  return out;
}

@fragment
fn fs_written_opaque(in: Full) -> @location(0) vec4f {
  let uv = vec2f(in.uv.x, 1.0 - in.uv.y);
  let w = washed(uv);
  let k = present(w.a);
  var rgb = covered(vec4f(w.rgb * k + u.page.rgb * (1.0 - k), 1.0), w.a).rgb;
  if (u.extra.x > 0.5) {
    rgb = srgb_to_linear(rgb);
  }
  return vec4f(rgb, 1.0);
}
