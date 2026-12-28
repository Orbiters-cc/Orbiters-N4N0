// One texel a cell: the colour of a pixel, or the ink of a character and which one it is.
fn bayer(c: vec2u) -> f32 {
  // The 4 by 4 ordered matrix, from the bits of the place.
  let x = c.x & 3u;
  let y = c.y & 3u;
  let q = x ^ y;
  let v = ((q & 1u) << 3u) | ((y & 1u) << 2u) | (q & 2u) | ((y & 2u) >> 1u);
  return (f32(v) + 0.5) / 16.0;
}

fn light(c: vec3f) -> f32 {
  return dot(c, vec3f(0.299, 0.587, 0.114));
}

struct Cell {
  mean: vec3f,
  // How the light changes across it.
  slope: vec2f,
}

fn read(at: vec2f) -> Cell {
  let step_ = 1.0 / u.view.xy;
  var out: Cell;
  out.mean = vec3f(0.0);
  out.slope = vec2f(0.0);
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let o = vec2f(f32(x), f32(y));
      let c = seen((at + 0.5 + o * 0.34) * step_);
      out.mean += c / 9.0;
      out.slope += o * light(c) / 6.0;
    }
  }
  return out;
}

fn apart(a: vec3f, b: vec3f) -> f32 {
  let d = a - b;
  return dot(d * d, vec3f(0.30, 0.52, 0.18));
}

@fragment
fn fs_pixels(in: Full) -> @location(0) vec4f {
  let at = floor(in.position.xy);
  let c = read(at).mean;
  let threshold = bayer(vec2u(at));
  let count = i32(u.cell.z);
  if (count == 0) {
    // The picture's own colours, in few steps a channel.
    let steps = u.cover.w;
    return vec4f(min(floor(c * steps + threshold) / steps, vec3f(u.cover.z)), 1.0);
  }
  // The two of the palette it lies between, and how far.
  var one = 0;
  for (var i = 1; i < count; i++) {
    if (apart(c, u.palette[i].rgb) < apart(c, u.palette[one].rgb)) {
      one = i;
    }
  }
  let lower = u.palette[one].rgb;
  var to = lower;
  var share = 0.0;
  var least = apart(c, lower);
  for (var i = 0; i < count; i++) {
    let way = u.palette[i].rgb - lower;
    let long = dot(way, way);
    if (i == one || long < 1e-5) {
      continue;
    }
    let k = clamp(dot(c - lower, way) / long, 0.0, 1.0);
    // (Two far apart are a coarser grain: taken only where they are clearly nearer.)
    let miss = apart(c, lower + way * k) + 0.012 * long * k;
    if (miss < least) {
      least = miss;
      share = k;
      to = u.palette[i].rgb;
    }
  }
  return vec4f(select(lower, to, share > threshold), 1.0);
}

@fragment
fn fs_characters(in: Full) -> @location(0) vec4f {
  let at = floor(in.position.xy);
  let cell = read(at);
  let top = max(u.cover.z, 0.05);
  let most = max(max(cell.mean.r, cell.mean.g), max(cell.mean.b, 1e-3));
  let t = pow(clamp(most / top, 0.0, 1.0), 0.85);
  let count = u.cover.w;
  var index = floor(clamp(t * (count - 1.0) + bayer(vec2u(at)), 0.0, count - 1.0));
  // Along a clear edge, the stroke that follows it.
  let steep = length(cell.slope);
  if (steep > 0.13 && t > 0.12) {
    // (Along the edge, not across it; half a turn is the same stroke.)
    let across = atan2(cell.slope.y, cell.slope.x);
    let quarter = i32(round(across / 0.78539816) + 8.0) % 4;
    index = u.edges[quarter];
  }
  // (Strokes cover a third of their cell at most: the ink is what is seen brightened for it, never past the brightest.)
  let ink = cell.mean / most * top * mix(0.55, 1.0, smoothstep(0.0, 0.55, t));
  return vec4f(ink, (index + 0.5) / 16.0);
}
