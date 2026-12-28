// Koi Pond: clear water over stones from above, light woven by its waves, koi going their ways, lily pads at the edges. The
// pointer leaves a wake; a press is a stone thrown in. Nothing is simulated: every wave is worked out from the touches'
// ages, so a still pond costs nothing and a frame left out loses nothing. Orbiters' own.
const KOI: i32 = 7;

// The water's slope at `p`: its own swell, then the touches.
fn slope(p: vec2f, t: f32) -> vec2f {
  var s = 0.10 * vec2f(cos(p.x * 9.0 + p.y * 4.0 + t * 0.9), cos(p.y * 11.0 - p.x * 3.0 - t * 0.7));
  for (var i = 0; i < 16; i++) {
    let touch = u.touches[i];
    if (touch.z < 0.0) {
      continue;
    }
    let d = p - touch.xy;
    let far = length(d);
    let press = step(1.0, touch.w);
    let front = touch.z * mix(0.13, 0.24, press);
    let x = (far - front) * mix(85.0, 52.0, press);
    // A few crests around the front, dying as it widens.
    let wave = cos(x) * exp(-x * x * mix(0.10, 0.045, press)) * exp(-touch.z * mix(1.5, 1.0, press));
    s += (d / max(far, 1e-3)) * wave * mix(0.9 * touch.w, 1.7, press);
  }
  return s;
}

// Light gathered by the waves: the thin bright net on a pond's floor (the distance to the nearest two of a drifting set of points).
fn net(p: vec2f, t: f32) -> f32 {
  let i = floor(p);
  let f = p - i;
  var one = 9.0;
  var two = 9.0;
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let g = vec2f(f32(x), f32(y));
      let r = hash2(i + g);
      let d = g + 0.5 + 0.40 * sin(t * (0.5 + 0.4 * r.yx) + 6.2831 * r) - f;
      let l = dot(d, d);
      if (l < one) {
        two = one;
        one = l;
      } else if (l < two) {
        two = l;
      }
    }
  }
  return 1.0 - smoothstep(0.0, 0.16, sqrt(two) - sqrt(one));
}

// Where koi `k` is at `t`: a slow closed way of its own.
fn swim(k: f32, t: f32) -> vec2f {
  let r = hash2(vec2f(k, 5.0));
  let v = 0.055 + 0.035 * r.x;
  let w = t * v * select(-1.0, 1.0, r.y > 0.45) + k * 2.4;
  return vec2f(0.5 * u.hand.w + 0.40 * u.hand.w * sin(w + r.x * 6.0) * cos(w * 0.37 + k), 0.5 + 0.36 * sin(w * 1.31 + k * 1.7));
}

// Its body at `p`: how much of it is there, and where along (0 its nose, 1 its tail) and across it that is.
fn koi(p: vec2f, k: f32, t: f32) -> vec3f {
  let at = swim(k, t);
  let long = 0.060 + 0.030 * hash1(vec2f(k, 9.0));
  if (dot(p - at, p - at) > long * long * 4.0) {
    return vec3f(0.0);
  }
  let way = normalize(swim(k, t + 0.25) - at + vec2f(1e-5, 0.0));
  let d = (p - at) / long;
  var q = vec2f(-dot(d, way), dot(d, vec2f(-way.y, way.x)));
  let along = q.x * 0.5 + 0.5;
  q.y += 0.16 * along * along * sin(along * 5.0 - t * 5.0 - k * 3.0);
  // Broad behind the head, thin at the root of the tail, then the tail's veil and two fins.
  let body = 0.22 * sqrt(clamp(along * 3.2, 0.0, 1.0)) * (1.0 - smoothstep(0.25, 0.92, along) * 0.86);
  let edge = pixel() / long * 1.4;
  var there = smoothstep(edge, -edge, abs(q.y) - body) * step(0.0, along) * step(along, 1.0);
  let tail = smoothstep(0.85, 1.0, along) * step(along, 1.36);
  let veil = tail * smoothstep(edge, -edge, abs(abs(q.y) - 0.10 * (along - 0.8) * 3.0) - 0.20 * (along - 0.82));
  let fin = smoothstep(0.17, 0.10, length((vec2f(along - 0.40, abs(q.y) - 0.24)) * vec2f(1.6, 1.0)));
  there = max(there, 0.6 * max(veil, fin));
  return vec3f(there, along, q.y);
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let p = place(in);
  let t = u.view.z;
  let s = slope(p, t);
  // What lies in the water is seen through its slope.
  let q = p + s * 0.012;

  // The floor: stones.
  let stones = fbm(q * 5.0 + 2.0);
  let pebbles = noise(q * 26.0);
  let deep = mix(u.a.rgb, u.b.rgb, 0.45);
  var col = mix(deep, u.b.rgb, 0.25 + 0.55 * smoothstep(0.35, 0.7, stones) * (0.7 + 0.3 * pebbles));
  let edge = min(min(p.x, u.hand.w - p.x), min(p.y, 1.0 - p.y));
  col = mix(mix(u.a.rgb, u.b.rgb, 0.25), col, smoothstep(-0.05, 0.28, edge));

  // The koi over their shadows.
  let pale = mix(u.c.rgb, vec3f(1.0), 0.62);
  for (var i = 0; i < KOI; i++) {
    let k = f32(i);
    let shadow = koi(q - vec2f(0.012, 0.020), k, t);
    col = mix(col, u.a.rgb, 0.45 * shadow.x);
  }
  for (var i = 0; i < KOI; i++) {
    let k = f32(i);
    let fish = koi(q, k, t);
    if (fish.x > 0.0) {
      let patches = smoothstep(0.50, 0.58, noise(vec2f(fish.y * 4.5 + k * 13.0, fish.z * 5.0 + k * 7.0)));
      let round = 1.0 - 0.45 * smoothstep(0.05, 0.24, abs(fish.z));
      let coat = select(mix(pale, u.c.rgb, patches), mix(u.a.rgb, pale, patches), i % 3 == 2);
      col = mix(col, coat * round, fish.x * 0.92);
    }
  }

  // The net of light, and the glint of the slopes.
  let web = net(q * 7.0 + s * 0.55, t) * 0.65 + net(q * 11.0 + 7.0 - s * 0.4, t * 1.2) * 0.35;
  // (The water's own colour made pale: the koi's would speckle it where the picture is one of few colours.)
  let light = mix(mix(u.b.rgb, u.c.rgb, 0.12), vec3f(1.0), 0.45);
  col += light * 0.24 * web * web;
  col += light * 0.20 * clamp(dot(s, vec2f(-0.6, -0.8)) - 0.10, 0.0, 1.0);

  // Lily pads at the corners, over everything, rocked by the waves.
  for (var i = 0; i < 9; i++) {
    let k = f32(i);
    let r = hash2(vec2f(k, 21.0));
    let corner = vec2f(select(0.0, u.hand.w, i % 2 == 1), select(0.0, 1.0, (i / 2) % 2 == 1));
    let toward = vec2f(0.5 * u.hand.w, 0.5) - corner;
    let c = corner + vec2f(sign(toward.x) * (0.02 + 0.26 * r.x), sign(toward.y) * (0.02 + 0.15 * r.y)) + s * 0.006;
    let size = 0.045 + 0.030 * hash1(vec2f(k, 33.0));
    let d = turn(p - c, 6.0 * r.x + 0.04 * sin(t * 0.4 + k));
    let far = length(d);
    let a = atan2(d.y, d.x);
    let leaf = smoothstep(pixel() * 1.5, -pixel() * 1.5, far - size) * smoothstep(0.10, 0.16, abs(a));
    let shade = smoothstep(0.02, -0.01, length(p - c - vec2f(0.010, 0.016)) - size);
    col = mix(col, u.a.rgb, 0.35 * shade * (1.0 - leaf));
    let veins = 0.80 + 0.20 * smoothstep(0.0, 0.25, abs(fract(a * 2.4) - 0.5));
    col = mix(col, mix(u.a.rgb, u.b.rgb, 0.62 + 0.30 * r.y) * veins * (0.75 + 0.35 * far / size), leaf);
  }
  return vec4f(mix(u.a.rgb, clamp(col, vec3f(0.0), vec3f(1.0)), u.view.w), 1.0);
}
