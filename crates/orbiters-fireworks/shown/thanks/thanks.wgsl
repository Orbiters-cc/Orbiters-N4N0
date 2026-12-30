//! name: Thanks
//! says: Halo Pulse's bursts gather into a beating heart, its sparks stream into the word, unfold into the lines, and a small heart takes them back
//! secs: 18.3
//! word: 4.9 6.4
//! lines: 8.1 16.9
//! orbs: 12
//! trail: 40
//! extra: 9000

// Five parts of four proposals, one spark all the way through. Where one part gives way to the next, a spark stands still or keeps its speed, and its
// colour and light are the ones it had: every part begins with what the one before ended with.

const ROSE = vec3f(1.0, 0.16, 0.3);
const CORAL = vec3f(3.0, 1.68, 1.48);
/// The heart's beats: twice, and once as it begins to give.
const FIRST = 2.88; const SECOND = 3.4;
/// The small heart at the end flies apart.
const LAST = 17.74;
const HEARTS = 9u;

fn halo(x: f32) -> vec3f {
  if (x < 0.34) { return vec3f(0.12, 0.98, 0.58); }
  if (x < 0.62) { return GOLD; }
  if (x < 0.84) { return vec3f(0.14, 0.88, 0.84); }
  return vec3f(0.56, 1.0, 0.40);
}
// Emerald, gold and jade while the shells burst; what lives beside the text has the text's coral, gold and turquoise.
fn palette(x: f32) -> vec3f {
  if (T < 4.7) { return halo(x); }
  if (x < 0.28) { return vec3f(1.0, 0.34, 0.36); }
  if (x < 0.56) { return vec3f(1.0, 0.64, 0.32); }
  if (x < 0.80) { return vec3f(0.16, 0.90, 0.84); }
  return GOLD;
}

// ------------------------------------------------------------------------------------------------ the shells: Halo Pulse, and three hearts after them
fn figure(o: Orb) -> u32 { return select(HEART, MARK, o.k == 0u); }
fn kind(o: Orb) -> u32 {
  if (o.k == 0u || o.k >= HEARTS) { return FIGURE; }
  switch (o.k % 5u) { case 0u: { return SATURN; } case 1u: { return PISTIL; } case 2u: { return CROWN; } case 3u: { return PEONY; } default: { return DAHLIA; } }
}
fn plan(o: Orb) -> Orb {
  if (o.k == 0u) {
    var q = placed(o, vec3f(0.0, 5.0, 16.0), 0.04, 0.50, 14.5);
    q.color = vec3f(0.16, 0.98, 0.62);
    return q;
  }
  if (o.k >= HEARTS) {
    let n = f32(o.k - HEARTS);
    let mid = o.k == HEARTS + 2u;
    var q = placed(o, select(vec3f(44.0 * n - 22.0, 9.0, 18.0), vec3f(0.0, 13.0, 11.0), mid), 0.92 + 0.12 * n, 0.46, select(10.5, 14.0, mid));
    q.color = mix(ROSE, vec3f(1.0, 0.36, 0.5), 0.5 * n);
    return q;
  }
  let pair_ = f32((o.k - 1u) / 2u) / 3.0;
  let side = select(-1.0, 1.0, (o.k & 1u) == 1u);
  let p = vec3f(side * mix(14.0, 38.0, pair_) + 3.0 * (o.r.x - 0.5), mix(15.0, 1.0, pair_) + 4.0 * (o.r.y - 0.5), mix(5.0, 29.0, fract(f32(o.k) * 0.618 + 0.1)));
  return placed(o, p, 0.14 + 0.94 * pair_ + 0.05 * f32(o.k & 1u), 0.46 + 0.1 * o.r.z, mix(13.0, 17.5, o.r.w));
}

// ------------------------------------------------------------------------------------------------ the heart
/// A beat, 0 to 1: up at once, down slowly.
fn beat(t: f32, at: f32) -> f32 { let e = t - at; if (e < 0.0) { return 0.0; } return exp(-e * 7.0) * ramp(0.0, 0.08, e); }
fn pulse(t: f32) -> f32 { return beat(t, FIRST) + 0.6 * beat(t, FIRST + 0.2) + 1.2 * beat(t, SECOND); }
/// A place in it (from -1 to 1), full and round; `w` 1 on its edge.
fn heart(i: u32) -> vec4f {
  let s = shape(HEART, mixed(i, 2u));
  return vec4f(s.xy + sgn4(i, 46u).xy * 0.025, sgn4(i, 47u).z * 0.42 * sqrt(max(1.0 - s.w, 0.02)), s.w);
}
fn in_heart(h: vec4f, t: f32) -> vec3f { return sheet(vec3f(0.0, 0.0, 9.0) + h.xyz * 14.0 * (1.0 + 0.14 * pulse(t))); }
fn heart_light(rosy: vec3f, h: vec4f, r: vec4f, t: f32) -> vec3f { return rosy * (0.4 + 0.45 * min(pulse(t), 1.2)) * (0.4 + 1.2 * r.w) * mix(0.5, 1.3, h.w * h.w); }

/// From rest to rest, `aside` (centimetres) out of the straight way in the middle of it: neither end has a jerk.
fn swing(a: vec3f, b: vec3f, aside: vec3f, secs: f32, x: f32) -> Flight {
  let f = glide(a, vec3f(0.0), b, vec3f(0.0), secs, x);
  let s = sin(f.x * PI);
  return Flight(f.at + along(aside) * s * s, f.v + along(aside) * (sin(f.x * TAU) * PI / secs), f.x);
}

// ------------------------------------------------------------------------------------------------ the letters' colours: Homecoming's, Origami's
fn word_ink(s: Spot) -> vec3f { return mix(GOLD * 2.7, vec3f(2.5, 2.1, 1.5), s.low) * shine(s); }
/// Every letter of a line alike, the "<3" and the ":D" as well.
fn line_ink(s: Spot) -> vec3f { return mix(CORAL, select(vec3f(2.75, 2.60, 2.42), vec3f(2.88, 2.18, 1.56), s.line == 0.0), ramp(0.0, 0.36, s.deep)) * shine(s); }

/// The dark behind each letter comes with it and is gone as it leaves: the same moments as in `spark`.
fn breath(p: vec2f) -> vec2f {
  let x = across(WORD, p.x);
  let word = ramp(-0.04, 0.26, T - (SECOND + 0.78 + 0.5 * x)) * (1.0 - ramp(-0.06, 0.16, T - (6.47 + 0.7 * abs(x - 0.5))));
  let l = among_lines(p);
  let there = 7.15 + 0.7 * abs(across(LINES, p.x) - 0.5) + 0.16 * l.y;
  return vec2f(word, ramp(0.0, 0.24, T - there) * (1.0 - ramp(-0.08, 0.1, T - (16.94 + 0.38 * (1.0 - l.x)))));
}

fn spark(i: u32) -> Spark {
  let r = rnd4(i, 40u);
  let w = spot(WORD, i);
  let q = share(mixed(i, 1u));
  let o = orb(q.k);
  if (since(o) < 0.0) { return none(); }
  let h = heart(i);
  let rosy = mix(ROSE, vec3f(1.0, 0.55, 0.4), h.w * 0.6 + 0.3 * r.x);
  // The heart gives its sparks away from the word's left to its right, as they come home in Homecoming.
  let give = SECOND + 0.02 + 0.5 * w.left + 0.22 * r.x;
  let land = give + 0.58 + 0.14 * r.y;
  if (T < give) {
    let leave = max(o.burst + 0.5, 1.75 + 0.5 * r.x);
    let on = leave + 0.6;
    let light = heart_light(rosy, h, r, T);
    if (T >= on) { return streak(in_heart(h, T), vec3f(0.0), 0.13 * CM, light); }
    let t = tossed(q, o, min(T, leave) - o.burst);
    if (T < leave) { return flying(t); }
    let f = leaving(t, leave, on, in_heart(h, 0.0), vec3f(0.0));
    // Green to rose by way of gold, never through grey.
    let c = mix(mix(t.color, GOLD * 1.1, ramp(0.0, 0.5, f.x)), light, ramp(0.35, 1.0, f.x)) * (1.0 - 0.8 * hump(0.0, 0.45, 0.7, 1.0, f.x));
    return streak(f.at, -f.v * 0.035, mix(t.size, 0.13 * CM, f.x), c);
  }
  let go = 6.4 + 0.35 * abs(w.left - 0.5) * 2.0 + 0.14 * r.z;
  let l = spot(LINES, from_left(LINES, min(u32(w.left * f32(N)), N - 1u)));
  let go2 = go + l.line * 0.16;
  if (T < go2) {
    // It leaves with the speed the beat has there.
    let from_ = in_heart(h, give);
    let v = (from_ - in_heart(h, give - 0.01)) * 100.0;
    let x = (T - give) / (land - give);
    let f = glide(from_, v, home(w), vec3f(0.0), land - give, x);
    let s = sin(f.x * PI);
    let aside = along(vec3f(0.0, 7.0 * (r.z - 0.5), 5.0 * r.w)) * s * s;
    let fly = mix(heart_light(rosy, h, r, give), GOLD * 0.42, ramp(0.0, 0.7, f.x));
    let on = ramp(land - 0.02, land + 0.28, T);
    if (on <= 0.0) { return streak(f.at + aside, -(f.v + along(vec3f(0.0, 7.0 * (r.z - 0.5), 5.0 * r.w)) * (sin(f.x * TAU) * PI / (land - give))) * 0.035, mix(0.13, 0.16, f.x) * CM, fly); }
    return ink(w, home(w), on, 0.16 * CM, mix(fly, word_ink(w), ramp(0.0, 0.7, on)));
  }

  // Origami: the word's rows hinge out and unfold into the three lines, from the middle to both sides.
  let there = go2 + 0.6 + 0.16 * r.y;
  let fold_light = mix(CORAL * 0.4, GOLD * 1.1, 0.3 * l.line);
  let gone = select(16.9 + 0.38 * (1.0 - l.read) + 0.08 * r.x, 17.18 + 0.03 * r.x, l.mark == 1.0);
  if (T < gone) {
    let e = T - go2;
    if (T < there) {
      let hinge = select(-1.0, 1.0, l.line == 0.0);
      let f = swing(home(w), home(l), vec3f(0.0, hinge * 1.8, 3.4), there - go2, e / (there - go2));
      let still = 1.0 - ramp(0.0, 0.26, e);
      if (still > 0.0) { return ink(w, f.at, still, 0.16 * CM, mix(fold_light, word_ink(w), still)); }
      return streak(f.at, -f.v * 0.03 * ramp(0.26, 0.38, e), 0.15 * CM, fold_light);
    }
    let on = ramp(there, there + 0.24, T);
    return ink(l, home(l), on, 0.15 * CM, mix(fold_light, line_ink(l), ramp(0.0, 0.7, on)));
  }

  // Everything goes home into a small heart where the "<3" stands, which beats once more and flies apart.
  let c = vec3f(mark_at(1u), 0.0);
  let small = vec3f(h.xy, 0.4 + h.z) * 5.2;
  let last_light = rosy * 0.2;
  if (T < LAST) {
    let e = T - gone;
    let x = e / 0.42;
    if (x >= 1.0) { return streak(sheet(c + small * (1.0 + 0.25 * beat(T, LAST - 0.12))), vec3f(0.0), 0.11 * CM, last_light); }
    let f = swing(home(l), sheet(c + small), vec3f(0.0, 0.0, 4.0), 0.42, x);
    let still = 1.0 - ramp(0.0, 0.2, e);
    if (still > 0.0) { return ink(l, f.at, still, 0.15 * CM, mix(rosy * 0.4, line_ink(l), still)); }
    return streak(f.at, -f.v * 0.03 * ramp(0.2, 0.28, e), 0.11 * CM, mix(rosy * 0.4, last_light, ramp(0.5, 1.0, x)));
  }
  let a = T - LAST; let life = 0.32 + 0.24 * r.x;
  if (a > life) { return none(); }
  let v = along(vec3f(h.xy * 62.0, h.z * 50.0) * (0.6 + 0.6 * r.y));
  let from_ = sheet(c + small * (1.0 + 0.25 * beat(LAST, LAST - 0.12)));
  return streak(thrown(from_, v, a, 3.4, 1.6), -speed(v, a, 3.4, 1.6) * 0.04 * ramp(0.0, 0.06, a), 0.12 * CM, mix(rosy, GOLD, 0.3 * r.z * ramp(0.0, 0.1, a)) * 1.6 * (1.0 - a / life) * mix(0.125, 1.0, ramp(0.0, 0.15, a)));
}

fn extra(i: u32) -> Spark {
  if (i < 46u) {
    // Little hearts out of the last beat.
    let r = rnd4(i, 50u);
    let a = T - LAST; let life = 0.36 + 0.2 * r.x;
    if (a < 0.0 || a > life) { return none(); }
    let v = along(vec3f(cos(f32(i) * 2.4), sin(f32(i) * 2.4) + 0.25, 0.8 * r.y) * (28.0 + 44.0 * r.z));
    return thing(LOVE, thrown(sheet(vec3f(mark_at(1u) + (r.xy - 0.5) * 5.0, 1.0)), v, a, 3.0, 0.6), (0.6 + 0.8 * r.w) * CM, mix(ROSE, vec3f(1.0, 0.5, 0.45), r.y) * 2.2 * ramp(0.02, 0.16, a) * (1.0 - a / life), 0.5 * (r.x - 0.5), 1.0, 0.0);
  }
  if (i < 946u) { return alive(i - 46u, 900u); }
  return glitter(i - 946u, EXTRA - 946u);
}
