// The base every variant stands on. What a variant may write itself is marked HOOK: a function of that name in its file takes the place of the
// one in `defaults.wgsl`. +x right, +y up, the user looks along `ahead` (-z in the sandbox). A closing is written 20 times as large as it is: `M` units are a
// metre, so 20 units is as far as anything may be from the user. There is no floor: nobody knows where the game has its.

struct Scene {
  t: f32, secs: f32, orbs: f32, tiles: f32,
  // Between the eyes; the tangent of the picture's left edge (a window is wider or narrower, and as high as ever).
  eye: vec3f, edge: f32,
  // Where the menu was looked at, level; to its right.
  ahead: vec3f, seed: u32,
  right: vec3f, calm: f32,
  // How much the light is raised for a bright place (0 night, 1 day).
  // How much of it there is: it comes and goes.
  day: f32, share: f32, count: u32, puffs: u32,
  // Of a background: three clear colours of what it is laid over.
  tones: array<vec4f, 3>,
  // How much darker it is toward the lower edge, where the page has its words; how coarse the target is; the page's height in points.
  wash: vec4f,
  // Where the page has words right on the background: left, top, right, bottom in its points, and how quiet it is behind them (0 as elsewhere, 1 as
  // good as nothing).
  quiet: array<vec4f, 4>, hush: vec4f,
};
struct Eye {
  at: vec3f, per: f32,
  right: vec3f, left_edge: f32,
  up: vec3f, low_edge: f32,
  ahead: vec3f, pad: f32,
  // Where this eye's picture is in the target, in pixels, and one over the target's size.
  rect: vec4f, over: vec4f,
};
struct Tile {
  at: vec3f, wide: f32,
  right: vec3f, high: f32,
  up: vec3f, round: f32,
  color: vec3f, look: f32,
  uv: vec4f,
};
struct Lamp { at: vec3f, reach: f32, color: vec3f, pad: f32 };

@group(0) @binding(0) var<uniform> S: Scene;
@group(0) @binding(1) var<storage, read> TILES: array<Tile>;
@group(0) @binding(2) var<storage, read> POINTS: array<vec4f>;

const PI = 3.14159265;
const TAU = 6.2831853;
/// The moment that is drawn, seconds.
var<private> T: f32;

// ---------------------------------------------------------------------------------------------------------------- numbers by chance

fn pcg4(p: vec4u) -> vec4u {
  var v = p * 1664525u + 1013904223u;
  v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
  v ^= v >> vec4u(16u);
  v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
  return v;
}
/// Four numbers from 0 to 1 that belong to `i`; another `salt`, others. Another draw of the seed, all others.
fn rnd4(i: u32, salt: u32) -> vec4f { return vec4f(pcg4(vec4u(i, salt, S.seed, 77u)) >> vec4u(8u)) * (1.0 / 16777216.0); }
fn rnd(i: u32, salt: u32) -> f32 { return rnd4(i, salt).x; }
/// From -1 to 1.
fn sgn4(i: u32, salt: u32) -> vec4f { return rnd4(i, salt) * 2.0 - 1.0; }
/// A direction by chance.
fn any_way(i: u32, salt: u32) -> vec3f {
  let r = rnd4(i, salt);
  let y = r.x * 2.0 - 1.0;
  let a = r.y * TAU;
  let s = sqrt(max(0.0, 1.0 - y * y));
  return vec3f(cos(a) * s, y, sin(a) * s);
}
/// The `j`th of `n` directions that share a ball evenly.
fn ball(j: u32, n: u32) -> vec3f {
  let y = 1.0 - (f32(j) + 0.5) * 2.0 / f32(max(n, 1u));
  let a = f32(j) * 2.3999632;
  let s = sqrt(max(0.0, 1.0 - y * y));
  return vec3f(cos(a) * s, y, sin(a) * s);
}

// ---------------------------------------------------------------------------------------------------------------- smooth things

fn sat(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }
fn ramp(a: f32, b: f32, x: f32) -> f32 { return smoothstep(a, b, x); }
/// Up within a..b and gone again within c..d.
fn hump(a: f32, b: f32, c: f32, d: f32, x: f32) -> f32 { return smoothstep(a, b, x) * (1.0 - smoothstep(c, d, x)); }
fn turn2(p: vec2f, a: f32) -> vec2f { let c = cos(a); let s = sin(a); return vec2f(p.x * c - p.y * s, p.x * s + p.y * c); }
/// Turned about an axis (length 1).
fn turn3(p: vec3f, axis: vec3f, a: f32) -> vec3f { return mix(axis * dot(axis, p), p, cos(a)) + cross(axis, p) * sin(a); }
fn norm(v: vec3f) -> vec3f { return v / max(length(v), 1e-6); }
/// A smooth wind that turns with place and time, about 1 strong. Cheap: sines.
fn wind(p: vec3f, t: f32) -> vec3f {
  let a = sin(p.yzx * 1.7 + vec3f(t * 0.9, t * 1.1 + 2.0, t * 0.7 + 4.0));
  let b = cos(p.zxy * 2.9 + a * 1.4 + vec3f(1.0 - t * 1.3, t * 0.8, 3.0 + t));
  return (a + b * 0.6) * 0.75;
}
fn hash2(p: vec2f) -> f32 { let q = fract(p * vec2f(0.1031, 0.1130)); let d = q + dot(q, q.yx + 33.33); return fract((d.x + d.y) * (d.x + 0.71)); }
fn vnoise(p: vec2f) -> f32 {
  let i = floor(p); let f = fract(p); let u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash2(i), hash2(i + vec2f(1.0, 0.0)), u.x), mix(hash2(i + vec2f(0.0, 1.0)), hash2(i + vec2f(1.0, 1.0)), u.x), u.y);
}
fn fbm(p: vec2f) -> f32 { return vnoise(p) * 0.5 + vnoise(p * 2.03 + 7.1) * 0.27 + vnoise(p * 4.1 + 3.7) * 0.15 + vnoise(p * 8.3 + 1.3) * 0.08; }

// ---------------------------------------------------------------------------------------------------------------- how things fly

/// Where something is `age` seconds after it left `from` with the speed `v`: the air slows it (`drag`, 0.5 heavy, 3 light) and it falls
/// (`g`, 9.8 is the earth's; sparks look right with 1 to 4).
fn thrown(sp: vec3f, v: vec3f, age: f32, drag: f32, g: f32) -> vec3f {
  let k = max(drag, 1e-3);
  let e = (1.0 - exp(-k * age)) / k;
  return sp + v * e - vec3f(0.0, g / k * (age - e), 0.0);
}
/// Its speed then.
fn speed(v: vec3f, age: f32, drag: f32, g: f32) -> vec3f {
  let k = max(drag, 1e-3);
  let e = exp(-k * age);
  return v * e - vec3f(0.0, g / k * (1.0 - e), 0.0);
}

// ---------------------------------------------------------------------------------------------------------------- colours (linear light)

/// A clear colour: 0 red, 0.33 green, 0.66 blue, round again at 1.
fn hue(h: f32) -> vec3f { let k = clamp(abs(fract(h + vec3f(0.0, 0.6667, 0.3333)) * 6.0 - 3.0) - 1.0, vec3f(0.0), vec3f(1.0)); return k * k * (3.0 - 2.0 * k); }
/// The same, paler.
fn tint(h: f32, pale: f32) -> vec3f { return mix(hue(h), vec3f(1.0), pale); }
const GOLD = vec3f(1.0, 0.56, 0.16);
const EMBER = vec3f(1.0, 0.23, 0.035);
const SILVER = vec3f(0.82, 0.9, 1.0);
/// A colour of the background the fireworks are laid over (0 the theme's own, 1 and 2 the background's, and round again): clear and bright, whatever it
/// is there.
fn tone(k: u32) -> vec3f { return S.tones[k % 3u].rgb; }
/// A clear colour of a New Year's night, for x from 0 to 1: more than half gold and warm white, the others rose, violet, turquoise and green.
fn festive(x: f32) -> vec3f {
  if (x < 0.34) { return GOLD; }
  if (x < 0.5) { return vec3f(1.0, 0.8, 0.52); }
  if (x < 0.66) { return vec3f(1.0, 0.2, 0.36); }
  if (x < 0.78) { return vec3f(0.62, 0.28, 1.0); }
  if (x < 0.9) { return vec3f(0.12, 0.78, 0.95); }
  return vec3f(0.2, 1.0, 0.48);
}
/// A colour that sits well over the user's background, for `x` from 0 to 1: more than half are its own, the others gold, silver and a neighbour.
fn fitting(x: f32) -> vec3f {
  if (x < 0.26) { return tone(0u); }
  if (x < 0.42) { return tone(1u); }
  if (x < 0.56) { return tone(2u); }
  if (x < 0.76) { return GOLD; }
  if (x < 0.88) { return mix(SILVER, tone(0u), 0.25); }
  return mix(tone(1u), tone(2u).brg, 0.45);
}
/// Hot to cold as metal does: 1 white, 0.6 yellow, 0.3 orange, 0 nearly out.
fn heat(x: f32) -> vec3f { let h = sat(x); return vec3f(ramp(-0.02, 0.35, h), ramp(0.12, 0.75, h) * 0.92, ramp(0.45, 1.0, h) * 0.85) * (0.15 + 1.6 * h); }

// ---------------------------------------------------------------------------------------------------------------- the orbs

struct Orb {
  k: u32,
  /// Of a background: the how manieth time this one goes up.
  n: u32,
  /// Four numbers by chance of its own.
  r: vec4f,
  color: vec3f,
  /// The middle of its tile.
  home: vec3f,
  /// How large the orb is, metres.
  size: f32,
  /// When the tile begins to turn into light, when the orb is launched, when it bursts: seconds.
  wake: f32, go: f32, burst: f32,
  /// Where it bursts, how far that is from the user, and which way.
  at: vec3f, far: f32, way: vec3f,
  /// How far a burst usually reaches from there, metres: as large in the eye whether near or far.
  wide: f32,
};

/// Where a direction is, from straight ahead: degrees to the right, degrees up.
fn toward(az: f32, el: f32) -> vec3f {
  let a = radians(az); let e = radians(el);
  return norm(S.ahead * (cos(a) * cos(e)) + S.right * (sin(a) * cos(e)) + vec3f(0.0, sin(e), 0.0));
}
fn orbs() -> u32 { return u32(S.orbs); }

fn drawn_orb(k: u32) -> Orb {
  var o: Orb;
  o.k = k;
  let f = f32(k);
  let s = rnd4(9001u, 5u);
  if (CLOSING) {
    o.r = rnd4(k, 11u);
    let tile = TILES[k];
    o.home = tile.at;
    o.color = tile.color;
    o.size = clamp(sqrt(tile.wide * tile.high) * 0.42, 0.012 * M, 0.034 * M);
    o.wake = 0.04 + 0.42 * fract(f * 0.618034 + s.x);
    o.go = o.wake + 0.38 + 0.16 * o.r.x;
    // Shared evenly over the 200 degrees, a little more of them where the user looks.
    let q = rnd4(k, 12u);
    // (Their height and distance go by their place among the others from left to right: neighbours are never level.)
    let place_ = fract((f32((k * 7u) % u32(S.orbs)) + 0.15 + 0.7 * q.x) / S.orbs + s.y);
    let nth = floor(place_ * S.orbs);
    let x = 2.0 * place_ - 1.0;
    let az = sign(x) * pow(abs(x), 1.15) * 98.0;
    let el = mix(-6.0, 40.0, fract(nth * 0.618034 + s.z + 0.16 * q.y)) * (1.0 - 0.15 * abs(x));
    // 47 to 80 centimetres away.
    o.far = mix(9.5, 16.0, fract(nth * 0.4397 + s.w + 0.13 * o.r.y));
    o.way = toward(az, el);
    o.at = S.eye + o.way * o.far;
    o.burst = o.go + 0.78 + 0.85 * o.r.z;
    o.wide = o.far * mix(0.2, 0.32, o.r.w);
  } else if (THANKS) {
    // The shells a thanks message begins with: one after the other from the first tenths on, before the plane its text will stand on.
    o.r = rnd4(k, 11u);
    let q = rnd4(k, 12u);
    let nth = floor(fract((f + 0.5) * 0.618034 + s.x) * S.orbs);
    let x = 2.0 * (nth + 0.2 + 0.6 * q.x) / S.orbs - 1.0;
    o.color = palette(q.w);
    o.size = 0.16;
    o.far = mix(15.0, 18.6, fract(f * 0.4397 + s.w));
    o.way = toward(x * 27.0, mix(-3.0, 15.0, fract(f * 0.618034 + s.z + 0.15 * q.y)));
    o.at = S.eye + o.way * o.far;
    o.home = o.at + S.right * (q.z - 0.5) * 2.6 - vec3f(0.0, mix(4.6, 6.4, o.r.x), 0.0);
    o.go = 0.1 + 1.5 * (f + 0.4 * o.r.y) / S.orbs;
    o.wake = o.go - 0.12;
    o.burst = o.go + 0.5 + 0.2 * o.r.z;
    o.wide = mix(2.4, 3.6, o.r.w);
  } else {
    // One goes up every EVERY seconds and has until then to burn out.
    let round = (S.t + EVERY * (f + 0.6 * s.x) / S.orbs) / EVERY + 1.0;
    o.n = u32(max(round, 0.0));
    let start = (f32(o.n) - 1.0 - (f + 0.6 * s.x) / S.orbs) * EVERY;
    o.r = rnd4(k + 131u * o.n, 11u);
    let q = rnd4(k + 131u * o.n, 12u);
    o.color = fitting(q.x);
    o.size = 0.16;
    o.wake = start; o.go = start + 0.15 * EVERY * o.r.x / S.orbs;
    o.far = mix(34.0, 70.0, o.r.y);
    let x = fract((f + 0.5 * o.r.z) * 0.618034 + f32(o.n) * 0.38) * 2.0 - 1.0;
    o.way = toward(x * 40.0, mix(9.0, 27.0, o.r.w));
    o.at = S.eye + o.way * o.far;
    // From under the picture's lower edge.
    o.home = vec3f(o.at.x, S.eye.y - o.far * 0.3, o.at.z) + S.right * (q.y - 0.5) * 6.0;
    o.burst = o.go + 1.5 + 0.5 * q.z;
    o.wide = mix(9.0, 14.0, q.w);
  }
  return o;
}
fn orb(k: u32) -> Orb { return plan(drawn_orb(min(k, orbs() - 1u))); }

/// Where the orb hovers before it is launched.
fn lift(o: Orb) -> vec3f {
  if (!CLOSING) { return o.home; }
  let tile = TILES[o.k];
  return o.home + norm(S.eye - o.home) * 0.04 * M + vec3f(0.0, 0.03 * M, 0.0);
}
/// Where the orb is at `t`: in its tile, hovering, on its way, and where it burst after that.
fn place(o: Orb, t: f32) -> vec3f {
  if (t < o.go) {
    let up = ramp(o.wake, o.go, t);
    // Drawn back a little before it goes, as a spring is.
    let back = hump(o.go - 0.22, o.go - 0.06, o.go - 0.05, o.go, t);
    return mix(o.home, lift(o), up) - vec3f(0.0, 0.025 * M, 0.0) * back;
  }
  return fly(o, sat((t - o.go) / max(o.burst - o.go, 0.01)));
}
/// The usual way: off fast, slower as it climbs, in a bow that never comes near the face.
fn bow(o: Orb, x: f32) -> vec3f {
  let a = lift(o);
  let s = 1.0 - pow(1.0 - x, 1.9);
  var c = a + S.ahead * o.far * 0.22 + vec3f(0.0, o.far * 0.12, 0.0) + (o.at - a) * 0.25;
  if (!CLOSING) { c = mix(a, o.at, 0.5) + S.right * (o.r.x - 0.5) * 3.0; }
  let u = 1.0 - s;
  return a * u * u + c * 2.0 * u * s + o.at * s * s;
}
/// Seconds since it burst; below 0 before.
fn since(o: Orb) -> f32 { return T - o.burst; }

/// A part of the sparks for each orb: `k` which orb, `j` the how manieth of its `n`.
struct Share { k: u32, j: u32, n: u32 };
fn share(i: u32) -> Share { let c = orbs(); return Share(i % c, i / c, SPARKS / c); }
/// The same of only `all` of the sparks, where the others are for something else.
fn share_of(i: u32, all: u32) -> Share { let c = orbs(); return Share(i % c, i / c, (all + c - 1u) / c); }
fn share_puffs(i: u32) -> Share { let c = orbs(); return Share(i % c, i / c, PUFFS / c); }

/// How much light a spark of a ball may have so that the ball is not a white blob while it is small: a twentieth at first, all once it is open.
fn thinly(e: f32, drag: f32) -> f32 { let s = 1.0 - exp(-drag * max(e, 0.0)); return mix(0.05, 1.0, s * s * sqrt(s)); }

/// What stands upright at `p` and faces the user: to its right, up, toward the user.
fn facing(p: vec3f) -> mat3x3f {
  let z = norm(S.eye - p);
  let x = norm(cross(vec3f(0.0, 1.0, 0.0), z));
  return mat3x3f(x, cross(z, x), z);
}

/// The `j`th of the points of a shape, from -1 to 1 (`xy`, y up); `z` which part of it (the digits of 2027: 0 to 3), `w` 1 on its edge, 0 deep
/// inside. The first n points of a shape fill it evenly, for any n up to 2048.
fn shape(which: u32, j: u32) -> vec4f { return POINTS[which * 2048u + (j & 2047u)]; }
const YEAR = 0u;
const MARK = 1u;
const HEART = 2u;
const STAR = 3u;
const PAW = 4u;
const HEADSET = 5u;
const BIRD = 6u;
const BUTTERFLY = 7u;
const CAT = 8u;
const HAPPY = 9u;
/// Each alone, and large.
const THREE = 10u;
const TWO = 11u;
const ONE = 12u;
/// 2027 as a line: its points are in the order a hand writes them; `w` 0 where the pen is up.
const WRITING = 13u;

// ---------------------------------------------------------------------------------------------------------------- what is drawn

struct Spark {
  at: vec3f,
  /// The radius of its core, metres.
  size: f32,
  /// Light: 1 is a soft spark, 5 a bright one, 20 blinding for a moment.
  color: vec3f,
  /// How much it hides what is behind it: 0 light, 1 a thing (confetti).
  cover: f32,
  /// From it to where its streak ends.
  tail: vec3f,
  /// GLOW and the others below, or 16 and more: your own, drawn by HOOK `look`.
  shape: u32,
  /// Its turn in the picture, radians, and how narrow it is seen (1 round, 0.1 a line).
  turn: f32, thin: f32,
};
const GLOW = 0u;       // a point of light, or a streak with `tail`
const GLINT = 1u;      // one with four rays
const BUBBLE = 2u;     // a thin ring that shines
const PETAL = 3u;      // a leaf, a petal
const PAPER = 4u;      // a piece of confetti
const FLAKE = 5u;      // six arms
const SHARD = 6u;      // a cut crystal
const DISC = 7u;       // a soft-edged full disc
const LOVE = 8u;       // a heart

fn none() -> Spark { return Spark(vec3f(0.0), 0.0, vec3f(0.0), 0.0, vec3f(0.0), GLOW, 0.0, 1.0); }
fn glow(at: vec3f, size: f32, color: vec3f) -> Spark { return Spark(at, size, color, 0.0, vec3f(0.0), GLOW, 0.0, 1.0); }
fn streak(at: vec3f, tail: vec3f, size: f32, color: vec3f) -> Spark { return Spark(at, size, color, 0.0, tail, GLOW, 0.0, 1.0); }
fn thing(kind: u32, at: vec3f, size: f32, color: vec3f, turn: f32, thin: f32, cover: f32) -> Spark { return Spark(at, size, color, cover, vec3f(0.0), kind, turn, thin); }

struct Puff {
  at: vec3f, size: f32,
  /// The light it gives, and how much it hides (0 pure light, 0.3 thick smoke).
  color: vec3f, cover: f32,
  /// 0 a soft ball of light, 1 torn like smoke; which piece of smoke it is.
  torn: f32, turn: f32,
};
fn no_puff() -> Puff { return Puff(vec3f(0.0), 0.0, vec3f(0.0), 0.0, 0.0, 0.0); }
fn haze(at: vec3f, size: f32, color: vec3f) -> Puff { return Puff(at, size, color, 0.0, 0.0, 0.0); }
fn smoke(at: vec3f, size: f32, color: vec3f, cover: f32, turn: f32) -> Puff { return Puff(at, size, color, cover, 1.0, turn); }

fn no_lamp() -> Lamp { return Lamp(vec3f(0.0), 1.0, vec3f(0.0), 0.0); }

// ---------------------------------------------------------------------------------------------------------------- ready-made pieces

/// The orb itself: a hot core in its own light.
fn orb_spark(o: Orb, part: u32) -> Spark {
  if (T < o.wake || T > o.burst) { return none(); }
  let at = place(o, T);
  let grown = ramp(o.wake + 0.05, o.go - 0.05, T);
  let far = distance(at, S.eye);
  let beat = 1.0 + 0.12 * sin(T * 31.0 + o.r.x * 9.0);
  let near_end = 1.0 + 1.2 * ramp(o.burst - 0.12, o.burst, T);
  // It draws itself together on its way.
  let less = mix(1.0, 0.55, ramp(o.go, o.burst, T));
  let size = (o.size * 0.42 * less + far * 0.0035) * grown * beat * near_end;
  if (part == 0u) { return glow(at, size, mix(o.color, vec3f(1.0), 0.6) * 9.0 * grown); }
  var g = thing(GLINT, at, size * 1.6, o.color * 3.0 * grown, 0.35 * sin(T * 3.0 + o.r.y * 6.0), 1.0, 0.0);
  return g;
}
/// The `j`th of `n` sparks that fall off the orb on its way.
fn trail_spark(o: Orb, j: u32, n: u32) -> Spark {
  let r = rnd4(j * 97u + o.k * 7919u + o.n * 31u, 21u);
  let born = mix(o.go, o.burst, (f32(j) + r.x) / f32(n));
  let age = T - born;
  let life = 0.35 + 0.6 * r.y;
  if (age < 0.0 || age > life) { return none(); }
  let p = place(o, born);
  let v = (place(o, born + 0.02) - p) * 50.0;
  let far = distance(p, S.eye);
  let side = (any_way(j + o.k * 777u, 22u)) * (0.12 + 0.035 * far);
  let x = age / life;
  let at = thrown(p, v * 0.12 + side, age, 2.0, 1.6);
  let vel = speed(v * 0.12 + side, age, 2.0, 1.6);
  let c = mix(mix(o.color, vec3f(1.0), 0.45) * 3.0, mix(EMBER, o.color, 0.45), ramp(0.0, 0.6, x));
  return streak(at, -vel * 0.05, (0.0035 + 0.0011 * far) * (1.0 - 0.6 * x), c * pow(1.0 - x, 1.5) * (0.6 + r.z));
}
/// The `j`th of `n` grains of the tile that are drawn into the orb.
fn dust_spark(o: Orb, j: u32, n: u32) -> Spark {
  let tile = TILES[o.k];
  let r = rnd4(j * 53u + o.k * 4513u, 23u);
  let from_ = tile.at + tile.right * tile.wide * (r.x * 2.0 - 1.0) + tile.up * tile.high * (r.y * 2.0 - 1.0);
  let start = o.wake + 0.22 * r.z;
  let x = (T - start) / (0.2 + 0.18 * r.w);
  if (x < 0.0 || x > 1.0) { return none(); }
  let to = place(o, T);
  let d = from_ - to;
  let out_ = norm(S.eye - tile.at);
  let s = x * x * (3.0 - 2.0 * x);
  let round = turn3(d, out_, s * s * 2.6) * (1.0 - s) + out_ * 0.05 * M * sin(x * PI) * r.w;
  let next = turn3(d, out_, s * s * 2.6 + 0.12) * (1.0 - min(s + 0.07, 1.0));
  return streak(to + round, (round - next) * 0.8, (0.0011 + 0.0012 * r.w) * M, mix(o.color, vec3f(1.0), 0.35) * (1.2 + 3.0 * s) * ramp(0.0, 0.15, x));
}
/// The light on menu and smoke that an orb usually gives: its own on its way, then the burst's.
fn usual_lamp(o: Orb) -> Lamp {
  if (T < o.wake) { return no_lamp(); }
  let e = since(o);
  let own = ramp(o.wake, o.go, T) * 0.4;
  if (e < 0.0) { return Lamp(place(o, T), 3.0, o.color * own, 0.0); }
  return Lamp(o.at, 2.5, o.color * 9.0 * exp(-e * 2.4) * ramp(0.0, 0.05, e), 0.0);
}
/// The glow in the air for a moment as it bursts. Soft: it never lights the whole view.
fn usual_flash(o: Orb) -> Puff {
  let e = since(o);
  if (e < 0.0 || e > 0.7) { return no_puff(); }
  let up = ramp(0.0, 0.05, e) * exp(-e * 6.5);
  return haze(o.at, o.wide * (0.45 + e), mix(o.color, vec3f(1.0), 0.3) * 0.4 * up);
}

// ---------------------------------------------------------------------------------------------------------------- long trails

/// A share of `n` sparks as stars that each draw a trail of `pieces`: which star, how long ago this piece was drawn, and how many stars there are.
struct Piece { star: u32, back: f32, stars: u32, x: f32 };
fn piece(j: u32, n: u32, pieces: u32, gap: f32) -> Piece {
  let stars = max(n / pieces, 1u);
  let q = j / stars;
  return Piece(j % stars, f32(q) * gap, stars, f32(q) / f32(pieces));
}
/// The piece of a thrown star's trail that lies where the star was at `age`, as long as the way it made in `gap` seconds.
fn drawn(sp: vec3f, v: vec3f, age: f32, gap: f32, drag: f32, g: f32, size: f32, color: vec3f) -> Spark {
  if (age <= 0.0) { return none(); }
  let p = thrown(sp, v, age, drag, g);
  return streak(p, thrown(sp, v, max(age - gap, 0.0), drag, g) - p, size, color);
}
