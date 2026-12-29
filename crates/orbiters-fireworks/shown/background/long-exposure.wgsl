//! name: Long exposure
//! says: As a camera sees it that keeps its eye open: whole threads of light stay and fade slowly
//! orbs: 5
//! every: 15
//! sparks: 26000
//! puffs: 0
//! trail: 0
//! dust: 0

fn plan(q: Orb) -> Orb { var o = q; o.burst = o.go + 2.2; return o; }
fn head(o: Orb, part: u32) -> Spark { return none(); }
fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let r = rnd4(q.j + o.n * 971u, 410u + o.k);
  let e = since(o);
  if (q.j < 420u) {
    // The way up: one thread that swings.
    let u = f32(q.j) / 420.0;
    let born = mix(o.go, o.burst, u);
    if (T < born) { return none(); }
    let age = T - born;
    let p = place(o, born); let b = place(o, born - 0.012);
    let on = exp(-age * 0.42) * (0.25 + 0.75 * u);
    return streak(p, b - p, 0.036, mix(GOLD, vec3f(1.0, 0.8, 0.6), 0.4) * 0.75 * on);
  }
  if (e < 0.0) { return none(); }
  // Then each star's whole way, from the middle to where it is now: threads, not points.
  let j = q.j - 420u; let n = q.n - 420u;
  let pieces = 56u;
  let stars = n / pieces;
  let star = j % stars; let k = f32(j / stars);
  let s = rnd4(star + o.n * 977u, 411u + o.k);
  let life = 2.5 + 0.9 * s.w;
  let born = k / f32(pieces) * life;
  if (e < born) { return none(); }
  let age = e - born;
  let step_ = life / f32(pieces);
  let kind = u32(o.r.x * 3.0);
  var d = norm(ball(star, stars) + (s.xyz - 0.5) * 0.22);
  var g = 1.8; var drag = 1.15; var fast = 13.0;
  if (kind == 1u) { d = norm(d + vec3f(0.0, 0.55, 0.0)); g = 3.2; fast = 12.0; drag = 0.8; }
  if (kind == 2u) { fast = select(15.0, 7.0, star % 3u == 0u); g = 1.1; drag = 1.5; }
  let p = thrown(o.at, d * fast, born, drag, g);
  let b = thrown(o.at, d * fast, max(born - step_, 0.0), drag, g);
  let x = born / life;
  let c = mix(o.color, tone(o.n + 1u), x);
  let on = exp(-age * 0.55) * (1.0 - 0.6 * x) * ramp(0.0, 0.10, x + 0.03);
  let fresh = 1.0 + 2.2 * exp(-age * 9.0);
  return streak(p, (b - p) * 1.05, 0.032, c * 0.62 * on * fresh);
}
fn flash(o: Orb) -> Puff { let e = since(o); if (e < 0.0) { return no_puff(); } return haze(o.at, 11.0, o.color * 0.05 * ramp(0.0, 0.8, e) * exp(-e * 0.4)); }
