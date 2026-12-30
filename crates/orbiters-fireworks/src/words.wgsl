// What a thanks message has besides `base.wgsl`: places in drawn text, and pieces of letters. The text stands on an upright plane 1 m before where the head
// was, which never moves. On it everything is said in centimetres: x to the right, y up, z off the plane toward the user, from the middle of the plane.

@group(0) @binding(3) var<storage, read> TEXT: array<vec4f>;
@group(0) @binding(4) var LETTERS: texture_2d<f32>;
@group(0) @binding(5) var EVENLY: sampler;

/// A centimetre, in the world's units: sizes of sparks and puffs are in those.
const CM = 0.2;
/// The two texts. Each has a place for every one of the N sparks: spark `i` belongs to the `i`th place of the word, and to one of the lines.
const WORD = 0u;
const LINES = 1u;
const N = SPARKS;
/// A piece of a letter.
const INK = 9u;

/// A place on the plane, in centimetres.
fn sheet(p: vec3f) -> vec3f { return S.eye + S.ahead * (20.0 - p.z * CM) + S.right * (p.x * CM) + vec3f(0.0, p.y * CM, 0.0); }
/// A direction there, in centimetres (a second).
fn along(v: vec3f) -> vec3f { return S.right * (v.x * CM) + vec3f(0.0, v.y * CM, 0.0) - S.ahead * (v.z * CM); }
/// Where a place of the world is on the plane, and before it, in centimetres.
fn on_sheet(w: vec3f) -> vec3f { let d = w - S.eye; return vec3f(dot(d, S.right), d.y, 20.0 - dot(d, S.ahead)) / CM; }

/// One place in a letter.
struct Spot {
  /// Where it is, where the middle of its letter is and how far that reaches to each side: centimetres.
  p: vec2f, mid: vec2f, reach: vec2f,
  /// 0 at the letter's edge, 1 deep in it.
  deep: f32,
  /// Which letter of how many, counted through all lines; which row of how many as they are wrapped; which of the three lines.
  letter: f32, letters: f32, row: f32, rows: f32, line: f32,
  /// 0 a letter, 1 the "<3", 2 the ":D".
  mark: f32,
  /// Where it stands among all places of its text, 0 to 1: as one reads, from the left, from below, from the middle out.
  read: f32, left: f32, low: f32, out_: f32,
  /// Which text, and the how manieth place in it.
  text: u32, j: u32,
};
fn head_of(text: u32, k: u32) -> vec4f { return TEXT[1u + text * 3u + k]; }
fn base_of(text: u32, j: u32) -> u32 { return 8u + (text * N + min(j, N - 1u)) * 5u; }
/// The `j`th place of a text, in the order one reads.
fn spot(text: u32, j: u32) -> Spot {
  let b = base_of(text, j);
  let a = TEXT[b]; let c = TEXT[b + 1u]; let d = TEXT[b + 2u]; let e = TEXT[b + 3u]; let h = head_of(text, 0u);
  return Spot(a.xy, a.zw, c.xy, c.z, d.x, h.x, d.y, h.y, d.z, d.w, e.x, e.y, e.z, e.w, text, min(j, N - 1u));
}
/// The `k`th place from the left, from below, from the middle out: for the `spot` of it.
fn from_left(text: u32, k: u32) -> u32 { return u32(TEXT[base_of(text, k) + 4u].x); }
fn from_below(text: u32, k: u32) -> u32 { return u32(TEXT[base_of(text, k) + 4u].y); }
fn from_middle(text: u32, k: u32) -> u32 { return u32(TEXT[base_of(text, k) + 4u].z); }
/// Places in another order that looks like chance: each of the N comes once. Another `salt` (0 to 7), another order.
fn mixed(i: u32, salt: u32) -> u32 { return (i * (7919u + 5040u * salt) + 101u * salt) % N; }
/// Left, right, lowest and highest edge of a text: x, y the lower left corner, z, w the upper right one, centimetres.
fn edges(text: u32) -> vec4f { return head_of(text, 1u); }
/// The word is said again in the first line: its letters there begin with this one (-1: they do not). Letter k of the word is letter `again() + k` there.
fn again() -> f32 { return head_of(LINES, 2u).x; }
/// The middle (xy) and the reach (zw) of a letter, centimetres.
fn letter_at(text: u32, k: u32) -> vec4f { return TEXT[8u + 2u * N * 5u + text * 256u + min(k, 255u)]; }
/// How large letters of the lines that say the word again are beside the word's.
fn again_size() -> f32 { return head_of(LINES, 2u).y; }

/// A row as it is wrapped: y of its middle, its left and its right edge (centimetres), and which of the three lines it belongs to.
fn row_at(r: u32) -> vec4f { return TEXT[8u + 2u * N * 5u + 256u + 240u + min(r, u32(head_of(LINES, 0u).y) - 1u)]; }
fn rows() -> u32 { return u32(head_of(LINES, 0u).y); }
/// Where a place of the plane is among the lines: how far one has read there (0 to 1), and which of the three lines it is; softly from row to row.
fn among_lines(p: vec2f) -> vec2f {
  var sum = vec3f(0.0); var before = 0.0;
  for (var r = 0u; r < rows(); r++) {
    let row = row_at(r);
    let long = row.z - row.y;
    let d = p.y - row.x;
    sum += vec3f(before + clamp(p.x - row.y, 0.0, long), row.w, 1.0) * exp(-0.8 * d * d);
    before += long;
  }
  return sum.xy / max(sum.z, 1e-9) / vec2f(max(before, 1.0), 1.0);
}
/// How far from a text's left edge to its right one, 0 to 1.
fn across(text: u32, x: f32) -> f32 { let e = edges(text); return sat((x - e.x) / max(e.z - e.x, 1.0)); }
fn letters_of(text: u32) -> u32 { return u32(head_of(text, 0u).x); }
/// The middle of the "<3" (1) or of the ":D" (2), centimetres.
fn mark_at(mark: u32) -> vec2f { let m = TEXT[7u]; return select(m.xy, m.zw, mark == 2u); }

/// Where it is when it has arrived.
fn home(s: Spot) -> vec3f { return sheet(vec3f(s.p, 0.0)); }

/// The piece of the letter that belongs to a place: N of them side by side are the text, as sharp as it can be. `at`: where it is now (`home(s)` when it
/// has arrived). `x`: 0 a glowing spark of this `size`, 1 a piece of the letter; between them it turns from one into the other. As a piece it has
/// `color` (1 soft, 2.5 full), and hides what is behind it.
fn ink(s: Spot, at: vec3f, x: f32, size: f32, color: vec3f) -> Spark {
  return Spark(at, max(size, 0.0001), color, 1.0, vec3f(f32(s.text * N + s.j), 1.0, 0.0), INK, 0.0, x);
}
/// The same, turned (radians, against the clock) and larger or smaller: for letters that turn, shrink or grow as a whole.
fn ink_turned(s: Spot, at: vec3f, x: f32, size: f32, color: vec3f, turn: f32, scale: f32) -> Spark {
  var k = ink(s, at, x, size, color);
  k.turn = turn; k.tail.y = scale;
  return k;
}

/// On its way: where it is, how fast (units a second), and how much of the way is done.
struct Flight { at: vec3f, v: vec3f, x: f32 };
/// A curve from `a`, left with the speed `va`, to `b`, reached with the speed `vb`, in `secs` seconds; `x` from 0 to 1.
fn glide(a: vec3f, va: vec3f, b: vec3f, vb: vec3f, secs: f32, x: f32) -> Flight {
  let u = sat(x); let u2 = u * u; let u3 = u2 * u;
  let at = a * (2.0 * u3 - 3.0 * u2 + 1.0) + va * secs * (u3 - 2.0 * u2 + u) + b * (3.0 * u2 - 2.0 * u3) + vb * secs * (u3 - u2);
  let v = (a - b) * (6.0 * u2 - 6.0 * u) / secs + va * (3.0 * u2 - 4.0 * u + 1.0) + vb * (3.0 * u2 - 2.0 * u);
  return Flight(at, v, u);
}
/// The usual one: thrown at `born` from `from_` with the speed `v`, as a burst's sparks are (`thrown`), and from `leave` to `land` drawn in one curve to `to`.
/// `x` is 0 until it leaves and 1 when it has landed.
fn homing(from_: vec3f, v: vec3f, drag: f32, g: f32, born: f32, leave: f32, land: f32, to: vec3f) -> Flight {
  if (T < leave) { return Flight(thrown(from_, v, T - born, drag, g), speed(v, T - born, drag, g), 0.0); }
  if (T >= land) { return Flight(to, vec3f(0.0), 1.0); }
  return glide(thrown(from_, v, leave - born, drag, g), speed(v, leave - born, drag, g), to, vec3f(0.0), land - leave, (T - leave) / (land - leave));
}
/// The colour of a burst's spark `e` seconds old: its shell's, then gold; dark while the ball is small.
fn young(o: Orb, e: f32, drag: f32) -> vec3f { return mix(o.color * 3.2, GOLD * 1.5, ramp(0.3, 1.4, e)) * thinly(e, drag); }
/// A spark that flies as `f` says in the colour `fly`, and from `land` on turns into its piece of the letter in the colour `text`.
fn arriving(s: Spot, f: Flight, land: f32, size: f32, fly: vec3f, text: vec3f) -> Spark {
  let x = ramp(land - 0.02, land + 0.28, T);
  if (x <= 0.0) { return streak(f.at, -f.v * 0.04, size, fly); }
  return ink(s, home(s), x, size, mix(text * 1.15, text, x));
}
/// A piece that came loose `e` seconds ago: it turns back into a spark, with less light, for many still lie close together.
fn loose(s: Spot, at: vec3f, e: f32, size: f32, color: vec3f) -> Spark {
  let x = 1.0 - ramp(0.0, 0.26, e);
  return ink(s, at, x, size, color * mix(0.3, 1.0, x));
}
/// Slow to fast, fast to slow, and both.
fn off(x: f32) -> f32 { let u = sat(x); return u * u; }
fn rest(x: f32) -> f32 { let u = 1.0 - sat(x); return 1.0 - u * u * u; }
fn ease(x: f32) -> f32 { let u = sat(x); return u * u * (3.0 - 2.0 * u); }
/// The rose of the "<3" and the yellow of the ":D", and `other` for all letters.
fn marked(s: Spot, other: vec3f) -> vec3f {
  if (s.mark == 1.0) { return vec3f(2.6, 0.42, 0.75); }
  if (s.mark == 2.0) { return vec3f(2.6, 1.7, 0.35); }
  return other;
}

// ---------------------------------------------------------------------------------------------------------------- the opening: shells and their bursts

const PEONY = 0u;      // a full ball that changes its colour
const PISTIL = 1u;     // a ball in a ball, two colours
const SATURN = 2u;     // a tilted ring round a small ball
const PALM = 3u;       // a dozen thick branches that bend down
const WILLOW = 4u;     // long gold threads that sink
const CROSSETTE = 5u;  // stars that each split into four
const DAHLIA = 6u;     // large stars with short tails
const SPIDER = 7u;     // many thin straight threads, very fast, that stand still
const CROWN = 8u;      // a gold ball that glitters as it falls
const FOUNTAIN = 9u;   // no shell: sparks that spout upward for a second from where the shell starts
const FIGURE = 10u;    // a drawn figure, `figure(o)`: HEART, STAR, MARK ...

/// Where, when and how large: `x, y, z` centimetres on the plane (z toward the user), launched at `go`, `rise` seconds on its way, a burst `wide` centimetres.
fn placed(o: Orb, p: vec3f, go: f32, rise: f32, wide: f32) -> Orb {
  var q = o;
  q.at = sheet(p);
  q.home = sheet(p + vec3f(9.0 * (o.r.x - 0.5), -24.0 - 8.0 * o.r.y, 2.0));
  q.go = go; q.wake = go - 0.12; q.burst = go + rise;
  // All the palette's colours, evenly.
  q.color = palette(fract(f32(o.k) * 0.618034 + 0.08));
  q.wide = wide * CM; q.far = distance(q.at, S.eye);
  return q;
}

/// A spark of a burst: where, how fast, how bright, how large.
struct Toss { at: vec3f, v: vec3f, color: vec3f, size: f32 };
/// How long the threads of a kind are (parts of its age), how many stars it has (0: every spark is one).
fn threads(kind_: u32) -> vec2f {
  switch (kind_) {
    case 3u: { return vec2f(0.5, 13.0); }
    case 4u: { return vec2f(0.72, 62.0); }
    case 5u: { return vec2f(0.34, 56.0); }
    case 6u: { return vec2f(0.24, 74.0); }
    case 7u: { return vec2f(0.6, 120.0); }
    default: { return vec2f(0.0, 0.0); }
  }
}
/// Where a spark is `e` seconds after its shell's burst, and how fast.
struct Thrown { at: vec3f, v: vec3f };
fn tossed_at(q: Share, o: Orb, kind_: u32, e: f32) -> Thrown {
  let r = rnd4(q.j + o.k * 7919u, 41u);
  let hair = sgn4(q.j + o.k * 7919u, 42u).xyz * 0.03;
  let th = threads(kind_);
  let stars = max(u32(th.y), 1u);
  let star = q.j % stars;
  let sr = rnd4(star + o.k * 131u, 43u);
  let back = f32(q.j / stars) / max(f32(q.n / stars), 1.0);
  // No two burst from quite the same side.
  let turn = o.r.z * TAU;
  let own = turn3(select(ball(star / select(1u, 4u, kind_ == CROSSETTE), stars / select(1u, 4u, kind_ == CROSSETTE)), ball(q.j, q.n), th.y == 0.0), norm(vec3f(o.r.x - 0.5, 1.2, o.r.y - 0.5)), turn);
  // Each kind says how it leaves the middle: which way and how fast, how the air holds it, how it falls, how wide its thread is.
  var from_ = o.at; var v = own * 2.45 * (0.74 + 0.36 * r.z); var drag = 2.4; var g = 1.2; var thick = 0.0;
  var age = max(e, 0.0) * (1.0 - th.x * back);
  switch (kind_) {
    case 1u: { v = own * select(2.5 * (0.86 + 0.2 * r.z), 1.15 * (0.8 + 0.4 * r.z), q.j % 3u == 0u); }
    case 2u: {
      let a = r.x * TAU;
      let n = norm(S.ahead + S.right * (o.r.x * 2.0 - 1.0) * 1.3 + vec3f(0.0, 0.8, 0.0));
      let side = norm(cross(n, vec3f(0.1, 1.0, 0.0)));
      v = select((side * cos(a) + cross(n, side) * sin(a)) * 2.8 * (0.95 + 0.1 * r.z), own * (0.8 + 0.4 * r.z), q.j % 4u == 0u); g = 1.0;
    }
    case 3u: {
      let a = (f32(star) + 0.5 * sr.x) / th.y * TAU + turn;
      v = norm(vec3f(cos(a), 0.35 + 0.75 * sr.y, sin(a))) * 2.5 * (0.85 + 0.3 * sr.z); drag = 1.7; g = 5.2; thick = 0.6 + 1.8 * back * min(e, 1.0);
    }
    case 4u: { v = own * 2.15 * (0.75 + 0.45 * sr.z); drag = 1.9; g = 3.6; thick = 0.25 + 1.2 * back * min(e, 1.4); }
    case 5u: { v = own * 2.3; drag = 2.0; g = 1.0; thick = 0.3; }
    case 6u: { v = own * 2.45 * (0.9 + 0.2 * sr.z); drag = 2.3; g = 1.6; thick = 0.9 - 0.6 * back; }
    case 7u: { v = own * 4.6 * (0.6 + 0.5 * sr.z); drag = 4.4; g = 0.8; thick = 0.18; }
    case 8u: { v = own * 2.2 * (0.55 + 0.6 * sqrt(r.z)); drag = 2.2; g = 2.6; }
    case 9u: {
      age = max(e - r.x, 0.0); from_ = o.home; drag = 1.3; g = 6.5;
      let d = vec3f(0.0, 1.0, 0.0) + (S.right * (r.y - 0.5) + S.ahead * (r.z - 0.5) * 0.6) * 0.5 * (0.7 + 0.6 * sin(e * 3.0 + o.r.x * 6.0));
      v = d * distance(o.at, o.home) / o.wide * 2.1 * (0.75 + 0.35 * r.w);
    }
    case 10u: { let s = shape(figure(o), q.j * 13u + o.k); v = (S.right * s.x + vec3f(0.0, s.y, 0.0)) * 2.7; drag = 2.5; g = 0.9; thick = 1.0; }
    default: {}
  }
  v *= o.wide;
  if (kind_ == CROSSETTE && age > 0.42) {
    // One star until then, and four from there, crosswise.
    let side = norm(cross(own, vec3f(0.2, 0.9, 0.38)));
    let a = f32(star % 4u) * TAU / 4.0 + 0.5;
    from_ += v * 0.284 - vec3f(0.0, 0.068, 0.0);
    v = v * 0.216 + (side * cos(a) + cross(own, side) * sin(a)) * o.wide * 1.75;
    age -= 0.42; drag = 2.6; g = 1.3;
  }
  return Thrown(thrown(from_, v, age, drag, g) + hair * o.wide * thick, speed(v, age, drag, g));
}
/// The spark `q` (`share`) of shell `o`, `e` seconds after its burst, as the shell's `kind` throws it. Use it for every spark until it leaves for its letter.
fn tossed(q: Share, o: Orb, e: f32) -> Toss {
  let kind_ = kind(o);
  let r = rnd4(q.j + o.k * 7919u, 44u);
  let th = threads(kind_);
  let now = tossed_at(q, o, kind_, e);
  let stars = max(u32(th.y), 1u);
  let back = f32(q.j / stars) / max(f32(q.n / stars), 1.0);
  let other = palette(fract(o.r.w * 7.0 + 0.37));
  var c = o.color * 3.0;
  var size = 0.16;
  var open = thinly(e, 2.6);
  let x = sat(e / 1.5);
  switch (kind_) {
    case 0u: { c = mix(c, other * 2.6, ramp(0.35, 0.9, e)); }
    case 1u: { c = select(c, other * 3.2, q.j % 3u == 0u); }
    case 2u: { c = select(c, mix(other, vec3f(1.0), 0.4) * 3.0, q.j % 4u == 0u); }
    case 3u: { c = mix(mix(o.color, vec3f(1.0), 0.35) * 2.6, GOLD * 1.1, ramp(0.0, 0.5, back)) * (1.0 - 0.75 * back); open = ramp(0.0, 0.3, e) * 0.6 + 0.08; size = 0.15; }
    case 4u: { c = mix(vec3f(1.0, 0.8, 0.5) * 2.6, GOLD * 1.3, ramp(0.0, 0.25, back)) * (1.0 - 0.8 * back); open = 0.1 + 0.9 * ramp(0.05, 0.5, e); size = 0.13; }
    case 5u: { c = mix(mix(o.color, vec3f(1.0), 0.25) * 2.6, other * 2.6, ramp(0.4, 0.5, e)) * (1.0 - 0.8 * back); open = 0.1 + 0.8 * ramp(0.05, 0.4, e); size = 0.14; }
    case 6u: { c = mix(mix(o.color, vec3f(1.0), 0.3) * 2.4, o.color * 1.6, back) * (1.0 - 0.7 * back); open = 0.1 + 0.8 * ramp(0.05, 0.4, e); size = 0.17; }
    case 7u: { c = mix(mix(o.color, vec3f(1.0), 0.5) * 2.4, o.color * 1.6, back) * (1.0 - 0.7 * back); open = 0.06 + 0.7 * ramp(0.05, 0.3, e); size = 0.11; }
    case 8u: { c = mix(c, vec3f(1.0, 0.76, 0.42) * 2.4, ramp(0.1, 0.5, e)) * mix(1.0, 0.25 + 1.3 * step(0.55, fract(e * (4.0 + 4.0 * r.x) + r.y)), ramp(0.45, 0.9, e)); }
    case 9u: { let a = e - rnd4(q.j + o.k * 7919u, 41u).x; c = mix(vec3f(1.0, 0.85, 0.6) * 2.2, o.color * 1.8, ramp(0.0, 0.5, a)); open = f32(a > 0.0) * 0.55; size = 0.12; }
    default: {}
  }
  // It cools a little, and no two alike.
  c *= open * mix(1.0, 0.5, x) * (0.65 + 0.7 * r.z);
  return Toss(now.at, now.v, c, size * (0.8 + 0.5 * r.w) * CM);
}
/// Drawn as it flies.
fn flying(t: Toss) -> Spark { return streak(t.at, -t.v * 0.035, t.size, t.color); }
/// From where `tossed` had it at `leave` in one curve to `to`, reached at `land` with the speed `vb`. So: `let t = tossed(q, o, min(T, leave) - o.burst);` once,
/// `flying(t)` until `leave`, and this after it.
fn leaving(t: Toss, leave: f32, land: f32, to: vec3f, vb: vec3f) -> Flight {
  if (T >= land) { return Flight(to, vb, 1.0); }
  return glide(t.at, t.v, to, vb, land - leave, (T - leave) / (land - leave));
}
/// How much light it may have on its way, x from 0 to 1, so that many who come together are no white cloud.
fn dimmer(x: f32) -> f32 { return mix(1.0, 0.16, ramp(0.0, 0.6, x)) * (1.0 + 1.2 * ramp(0.85, 1.0, x)); }

/// `extra`s, the `i`th of `n`: glitter that falls off the stars of every burst, twinkles and sinks. It stays behind when the sparks leave.
fn glitter(i: u32, n: u32) -> Spark {
  let q = share_of(i, n);
  let o = orb(q.k);
  let r = rnd4(i, 80u);
  let born = 0.12 + 0.85 * r.x;
  let e = since(o) - born;
  let life = 0.6 + 1.3 * r.y;
  if (e < 0.0 || e > life) { return none(); }
  let from_ = Share(q.k, u32(r.z * 4000.0), 4000u);
  let k = kind(o);
  let p = tossed_at(from_, o, k, born);
  let v = p.v * 0.25 + any_way(i, 81u) * 0.7;
  let x = e / life;
  let blink = 0.15 + 1.25 * step(0.5, fract(e * (5.0 + 5.0 * r.w) + r.z * 9.0));
  let c = mix(mix(o.color, vec3f(1.0), 0.5), vec3f(1.0, 0.8, 0.5), 0.6) * 2.6 * (1.0 - x) * blink;
  return streak(thrown(p.at, v, e, 1.6, 1.9), -speed(v, e, 1.6, 1.9) * 0.03, (0.09 + 0.09 * r.w) * CM, c);
}

/// While a text is read: how much it is there, 0 to 1. x the word, y the lines.
fn read_now() -> vec2f { return vec2f(hump(TIMES.x - 0.1, TIMES.x + 0.3, TIMES.y - 0.3, TIMES.y, T), hump(TIMES.z, TIMES.z + 0.5, TIMES.w - 0.5, TIMES.w, T)); }
/// Light that runs softly over a standing text now and then, as over polished gold: multiply a letter's colour by it.
fn shine(s: Spot) -> f32 {
  let at = fract(T / 3.4) * 1.9 - 0.45;
  let d = (s.left + 0.12 * s.low - at) / 0.07;
  return 1.0 + 0.5 * exp(-d * d) * (read_now().x + read_now().y);
}
/// `extra`s, the `i`th of `n` (600 to 1200): what lives while a text stands. A third are glints on the letters' edges, that come and go slowly; the others are
/// small dim bursts far off round the text, about one a second, in the palette's colours.
const GLINTS = 34u;
fn alive(i: u32, n: u32) -> Spark {
  let there = read_now();
  let much = there.x + there.y;
  if (much <= 0.0) { return none(); }
  let text = select(LINES, WORD, there.x > there.y);
  if (i < GLINTS) {
    let r = rnd4(i, 82u);
    let turn = T / (1.7 + 1.4 * r.x) + r.y;
    let x = fract(turn);
    let s = spot(text, pcg4(vec4u(i, u32(turn), S.seed, 5u)).x % N);
    let up = sin(sat(x / 0.45) * PI);
    if (up <= 0.0) { return none(); }
    return thing(GLINT, sheet(vec3f(s.p, 0.35)), (0.10 + 0.16 * r.z) * CM * (0.5 + 0.5 * up), mix(vec3f(1.0, 0.92, 0.78), palette(r.w), 0.25) * 3.0 * up * up * much, 0.0, 1.0, 0.0);
  }
  let slots = 4u;
  let k = i % slots;
  let every = 3.8;
  let turn = T / every + f32(k) / f32(slots);
  let nth = u32(turn) * slots + k;
  let own = u32(dot(palette(0.3), vec3f(977.0, 313.0, 541.0)) + dot(palette(0.9), vec3f(271.0, 733.0, 97.0)) + TIMES.w * 90.0);
  let e = fract(turn) * every;
  let life = 1.9;
  if (e > life) { return none(); }
  let q = rnd4(nth + own * 64u, 83u);
  let box = edges(text);
  let half = vec2f(max(box.z - box.x, 40.0), box.w - box.y) * 0.5;
  let mid = vec2f(box.x + box.z, box.y + box.w) * 0.5;
  // Round it, left and right in turn; above rather than below; over a letter only where it is well above or below all of them.
  let side = select(-1.0, 1.0, (nth + own) % 2u == 0u);
  let y = mix(-0.7, 1.0, q.x);
  let p = mid + vec2f(side * (half.x * mix(1.0, 0.45, ramp(half.y / (half.y + 9.0), 1.0, abs(y))) + 9.0 + 3.0 * q.y), y * (half.y + 9.0));
  let r = rnd4(i, 84u);
  let v = any_way(i, 85u) * (0.55 + 0.45 * r.x) * (13.0 + 8.0 * q.z) * CM;
  let c = mix(palette(q.w), vec3f(1.0), 0.15) * 1.0 * pow(1.0 - e / life, 1.6) * ramp(0.0, 0.3, e) * mix(1.0, step(0.45, fract(e * (3.0 + 3.0 * r.y) + r.z)), ramp(0.5, 0.9, e));
  return streak(thrown(sheet(vec3f(p, 4.0 + 9.0 * q.z)), v, e, 2.6, 0.9), -speed(v, e, 2.6, 0.9) * 0.04, 0.11 * CM, c * much);
}
/// The usual `extra`: `alive`, and glitter with the rest.
fn usual_extra(i: u32) -> Spark {
  if (i < 900u) { return alive(i, 900u); }
  return glitter(i - 900u, max(EXTRA, 901u) - 900u);
}
