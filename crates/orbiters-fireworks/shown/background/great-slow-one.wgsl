//! name: The great slow one
//! says: One single firework as wide as the window, so slow that every spark can be followed
//! orbs: 2
//! every: 36
//! sparks: 24000
//! puffs: 0
//! trail: 0

fn plan(q: Orb) -> Orb {
  var o = q;
  o.at = S.eye + vec3f(select(-7.0, 9.0, o.k == 1u) + 6.0 * (o.r.x - 0.5), 15.0 + 3.0 * o.r.y, -44.0);
  return o;
}
fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let e = since(o);
  let p = piece(q.j, q.n, 20u, 0.23);
  let r = rnd4(p.star + o.n * 977u, 80u + o.k);
  let life = 19.0 + 7.0 * r.w;
  if (e < 0.0 || e > life) { return none(); }
  let x = e / life;
  let shell = p.star % 5u;
  // Everything ten times slower than it is: it opens, stands, and leans down.
  let v = norm(ball(p.star, p.stars) + (r.xyz - 0.5) * 0.10) * select(6.6, 3.2, shell == 0u) * (0.97 + 0.06 * r.x);
  let hot = mix(tone(o.n + o.k), vec3f(1.0, 0.85, 0.65), 0.35);
  var c = mix(hot, mix(tone(o.n + o.k + 1u), GOLD, 0.25), ramp(0.25, 0.6, x));
  c = mix(c, EMBER, ramp(0.6, 1.0, x));
  if (shell == 0u) { c = mix(vec3f(0.7, 0.85, 1.0), c, ramp(0.2, 0.8, x)); }
  let glitter = 0.6 + 0.8 * pow(sat(sin(T * (1.0 + 1.6 * r.y) + r.z * 50.0 + p.back * 4.0)), 3.0);
  return drawn(o.at, v, e - p.back, 0.23, 0.26, 0.09, 0.05, c * 1.5 * glitter * pow(1.0 - p.x, 1.3) * pow(1.0 - x, 0.8) * thinly(e, 0.35));
}
fn flash(o: Orb) -> Puff { let e = since(o); if (e < 0.0) { return no_puff(); } return haze(o.at, 9.0 + e, mix(o.color, vec3f(1.0, 0.8, 0.6), 0.5) * 0.10 * ramp(0.0, 1.5, e) * exp(-e * 0.25)); }
fn lamp(o: Orb) -> Lamp { let e = since(o); if (e < 0.0) { return no_lamp(); } return Lamp(o.at, 6.0, o.color * 20.0 * ramp(0.0, 1.5, e) * exp(-e * 0.15), 0.0); }
