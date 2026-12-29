// The finish of a background (`finish.rs`): rain on the glass before it, pixels, characters. Orbiters' own.
struct Finish {
  // The size of what is made, in pixels; the window's shape; seconds moved.
  view: vec4f,
  // What of the picture shows ("cover"): the share of its width and height; the most a channel may be; how many characters
  // or steps there are.
  cover: vec4f,
  // Size of a cell in window heights, across and down; the colours of the palette (0: the picture keeps its own); 1 when
  // there may be fireworks in the picture: its alpha is how much of a pixel is theirs.
  cell: vec4f,
  a: vec4f,
  b: vec4f,
  c: vec4f,
  // The characters for an edge: | / - \, by their places in the row.
  edges: vec4f,
  palette: array<vec4f, 8>,
  touches: array<vec4f, 16>,
}
@group(0) @binding(0) var<uniform> u: Finish;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;

// The picture at `uv` of the window (y down), over the gradient every background lies on.
fn seen(uv: vec2f) -> vec3f {
  let s = textureSampleLevel(picture, linear_clamp, 0.5 + (uv - 0.5) * u.cover.xy, 0.0);
  if (u.cell.w > 0.5) {
    return s.rgb;
  }
  let ground = mix(mix(u.a.rgb, u.b.rgb, 0.35), u.a.rgb, clamp(uv.y, 0.0, 1.0));
  return s.rgb + ground * (1.0 - s.a);
}

// How much of the picture at `uv` is fireworks.
fn fired(uv: vec2f) -> f32 {
  if (u.cell.w < 0.5) {
    return 0.0;
  }
  return textureSampleLevel(picture, linear_clamp, 0.5 + (uv - 0.5) * u.cover.xy, 0.0).a;
}
