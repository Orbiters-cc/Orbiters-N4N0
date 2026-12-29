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
  // How much of it is fireworks.
  fire: f32,
}

fn read(at: vec2f) -> Cell {
  let step_ = 1.0 / u.view.xy;
  var out: Cell;
  out.mean = vec3f(0.0);
  out.slope = vec2f(0.0);
  out.fire = 0.0;
  var brightest = vec4f(0.0);
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let o = vec2f(f32(x), f32(y));
      let c = seen((at + 0.5 + o * 0.34) * step_);
      if (u.cell.w > 0.5) {
        let f = fired((at + 0.5 + o * 0.34) * step_);
        out.fire += f / 9.0;
        if (f > brightest.a) {
          brightest = vec4f(c, f);
        }
      }
      out.mean += c / 9.0;
      out.slope += o * light(c) / 6.0;
    }
  }
  // A spark is smaller than its cell: the cell is as bright as the spark, or it would be lost among the background's.
  if (u.cell.w > 0.5) {
    let k = 0.75 * smoothstep(0.08, 0.5, brightest.a);
    out.mean = mix(out.mean, brightest.rgb, k);
    out.fire = mix(out.fire, brightest.a, k);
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
  let cell = read(at);
  let c = cell.mean;
  let threshold = bayer(vec2u(at));
  let count = i32(u.cell.z);
  // Fireworks keep their own colours, in as few steps: the background's have none of theirs.
  let fires = u.cell.w > 0.5 && cell.fire > 0.05 + 0.12 * threshold;
  let kept = select(1.0, select(0.0, cell.fire, fires), u.cell.w > 0.5);
  if (fires) {
    // (A cell that holds one bright spark is as clear as the spark.)
    let steps = u.cover.w;
    let bright = min(c * (1.0 + 0.5 * cell.fire), vec3f(1.0));
    return vec4f(min(floor(bright * steps + threshold) / steps, vec3f(1.0)), kept);
  }
  if (count == 0) {
    // The picture's own colours, in few steps a channel.
    let steps = u.cover.w;
    return vec4f(min(floor(c * steps + threshold) / steps, vec3f(u.cover.z)), kept);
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
  return vec4f(select(lower, to, share > threshold), kept);
}

@fragment
fn fs_characters(in: Full) -> @location(0) vec4f {
  let at = floor(in.position.xy);
  let cell = read(at);
  // (Fireworks may be brighter than the background ever is.)
  let top = mix(max(u.cover.z, 0.05), 1.0, clamp(cell.fire * 1.6, 0.0, 1.0));
  let most = max(max(cell.mean.r, cell.mean.g), max(cell.mean.b, 1e-3));
  // (A spark is a full character, not a thin one on a bright cell.)
  let t = pow(clamp(most / top, 0.0, 1.0), mix(0.85, 0.4, clamp(cell.fire * 1.6, 0.0, 1.0)));
  let count = u.cover.w;
  var index = floor(clamp(t * (count - 1.0) + bayer(vec2u(at)), 0.0, count - 1.0));
  // Along a clear edge, the stroke that follows it.
  let steep = length(cell.slope);
  if (steep > 0.13 && t > 0.12 && cell.fire < 0.2) {
    // (Along the edge, not across it; half a turn is the same stroke.)
    let across = atan2(cell.slope.y, cell.slope.x);
    let quarter = i32(round(across / 0.78539816) + 8.0) % 4;
    index = u.edges[quarter];
  }
  // (Strokes cover a third of their cell at most: the ink is what is seen brightened for it, never past the brightest.)
  let ink = cell.mean / most * top * mix(0.55, 1.0, smoothstep(0.0, 0.55, t));
  // Which character it is, and between two of them how much of it is fireworks: away from both ends, or the picture's 256 steps would tip it
  // over to the next.
  return vec4f(ink, (index + select(0.5, mix(0.06, 0.94, clamp(cell.fire, 0.0, 1.0)), u.cell.w > 0.5)) / 16.0);
}
