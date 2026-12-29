//! name: Midnight strikes
//! says: The orbs make a clock in the air; its hand runs to twelve and every hour goes off as it is passed
//! secs: 3
//! pace: 2.17
//! sparks: 44000
//! puffs: 10
//! trail: 50

fn dial() -> vec3f { return S.eye + toward(0.0, 24.0) * 15.0; }
fn wide_() -> f32 { return 6.3; }
/// Which hour an orb is (0 to 11, twelve at the top); those beyond twelve wait at the sides for the end.
fn hour(k: u32) -> u32 { return (k * 5u) % 12u; }
fn begins() -> f32 { return 1.55; }
fn strikes(h: f32) -> f32 { return begins() + 2.05 * pow((h + 1.0) / 12.0, 0.8); }
fn plan(q: Orb) -> Orb {
  var o = q;
  o.wake *= 0.8; o.go = o.wake + 0.32;
  if (o.k < 12u) {
    let h = f32(hour(o.k)) + 1.0;
    let f = facing(dial());
    let a = h / 12.0 * TAU;
    o.at = dial() + (f[0] * sin(a) + f[1] * cos(a)) * wide_();
    o.far = distance(o.at, S.eye); o.wide = 2.4;
    o.burst = strikes(h - 1.0);
    if (h > 11.5) { o.wide = 7.5; }
  } else {
    let side = select(-1.0, 1.0, o.k % 2u == 0u);
    o.at = S.eye + toward(side * mix(42.0, 96.0, o.r.x), mix(12.0, 38.0, o.r.y)) * o.far;
    o.burst = strikes(11.0) + 0.05 + 0.5 * o.r.z;
  }
  return o;
}
fn fly(o: Orb, x: f32) -> vec3f {
  let t = x * (o.burst - o.go);
  return bow(o, sat(t / 0.85));
}
fn spark(i: u32) -> Spark {
  let hands = 2600u;
  let f = facing(dial());
  if (i < hands) {
    // The hand: a line of sparks that sheds some as it runs; and the ring with its sixty marks.
    let r = rnd4(i, 120u);
    let there = ramp(1.1, 1.5, T) * (1.0 - ramp(strikes(11.0), strikes(11.0) + 0.12, T));
    if (i < 600u) {
      if (there <= 0.0) { return none(); }
      let a = f32(i % 60u) / 60.0 * TAU;
      let on = ramp(0.0, 1.0, (T - 1.0) * 3.0 - f32(i % 60u) / 60.0);
      let at = dial() + (f[0] * sin(a) + f[1] * cos(a)) * (wide_() * 0.88 - f32(i / 60u) * 0.045);
      let big = i % 5u == 0u;
      if (i / 60u > select(2u, 7u, big)) { return none(); }
      return glow(at, 0.026, vec3f(1.0, 0.82, 0.55) * select(1.0, 2.0, big) * there * on);
    }
    let born = begins() + r.x * (strikes(11.0) - begins());
    let h = 12.0 * pow(sat((born - begins()) / 2.05), 1.25);
    let now_h = 12.0 * pow(sat((T - begins()) / 2.05), 1.25);
    let hand = i < 1300u;
    let a = select(h, now_h, hand) / 12.0 * TAU;
    let far = r.y * wide_() * 0.84;
    let along = f[0] * sin(a) + f[1] * cos(a);
    if (hand) { return streak(dial() + along * far, -along * 0.2, 0.03, vec3f(1.0, 0.9, 0.7) * 2.6 * there * ramp(1.3, 1.6, T)); }
    let age = T - born;
    if (age < 0.0 || age > 0.8) { return none(); }
    let v = (f[0] * cos(a) - f[1] * sin(a)) * far * 0.9 + any_way(i, 121u) * 0.5;
    return streak(thrown(dial() + along * far, v, age, 2.5, 2.0), -v * 0.05, 0.024, GOLD * 2.4 * pow(1.0 - age / 0.8, 1.5));
  }
  let j = i - hands;
  // Twelve (the orb whose hour it is, the eighth) gets a third of all sparks: the great one.
  let great = j % 3u == 0u;
  var k = 0u; var n = 0u; var m = 0u;
  if (great) { k = 7u; n = (SPARKS - hands) / 3u; m = j / 3u; }
  else { let q = share_of(j - j / 3u - 1u, (SPARKS - hands) * 2u / 3u); k = q.k; n = q.n; m = q.j; if (k < 12u && hour(k) == 11u) { return none(); } }
  if (k >= orbs()) { return none(); }
  let o = orb(k);
  let e = since(o);
  if (e < 0.0) { return none(); }
  let late = o.k >= 12u;
  let pieces = select(8u, 11u, great || late);
  let p = piece(m, n, pieces, 0.035);
  let r = rnd4(p.star + k * 911u, 122u);
  let life = select(select(1.0, 1.9, late), 2.6, great) * (0.8 + 0.3 * r.w);
  let x = e / life;
  if (x > 1.0) { return none(); }
  // The hours open as flat wheels on the dial, midnight as a ball.
  var d = norm(ball(p.star, p.stars) + (r.xyz - 0.5) * 0.15);
  if (!great && !late) { let a = f32(p.star) * 2.39996; d = (f[0] * cos(a) + f[1] * sin(a)) * (0.55 + 0.45 * f32(p.star % 2u)) + f[2] * 0.12 * (r.x - 0.5); }
  let v = d * o.wide * 2.0;
  let c = mix(o.color, vec3f(1.0, 0.85, 0.55), select(0.15, 0.6 * f32(p.star % 2u), great)) * 3.4;
  return drawn(o.at, v, e - p.back, 0.035, 2.0, 1.4, o.far * 0.0034, mix(c, GOLD * 1.6, ramp(0.5, 0.9, x)) * (1.0 - p.x) * pow(1.0 - x, 0.9) * thinly(e, select(4.0, 1.8, great)));
}
fn puff(i: u32) -> Puff {
  let e = T - strikes(11.0);
  if (e < 0.0) { return no_puff(); }
  let at = dial() + facing(dial())[1] * wide_() + any_way(i, 123u) * 3.0 * (0.5 + e);
  return smoke(at, 2.5 + e, lit(at) * 0.03 * ramp(0.0, 0.3, e) * exp(-e * 0.8), 0.04 * exp(-e), rnd(i, 124u) * TAU);
}
