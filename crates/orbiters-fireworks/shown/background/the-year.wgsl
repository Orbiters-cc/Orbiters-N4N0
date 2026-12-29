//! name: The year
//! says: Now and then a burst comes together as 2027, holds for a breath and falls; small ones go up round it
//! orbs: 9
//! every: 14
//! sparks: 21000
//! trail: 40

/// The first writes the year, upper left or right; the others keep away from the middle.
fn plan(q: Orb) -> Orb {
  var o = q;
  if (o.k == 0u) { o.at = S.eye + vec3f(select(-17.0, 17.0, (o.n & 1u) == 1u), 20.0, -50.0); o.burst = o.go + 1.6; o.color = GOLD; }
  return o;
}
fn spark(i: u32) -> Spark {
  if (i < 7000u) {
    let o = orb(0u); let e = since(o);
    let j = i % 3500u; let ghost = i / 3500u; let r = rnd4(j + o.n * 977u, 680u);
    let life = 6.4 + 1.2 * r.w; let age = e - 0.05 * f32(ghost);
    if (age < 0.0 || e > life) { return none(); }
    let s = shape(YEAR, j % 2048u);
    let there = o.at + vec3f(s.x * 11.5, s.y * 11.5, 0.0) + (r.xyz - 0.5) * 0.35;
    let out_ = o.at + norm(ball(j, 3500u) + (r.xyz - 0.5) * 0.3) * 9.0 * (1.0 - exp(-age * 2.0));
    let come = ramp(0.35, 1.7, age + 0.35 * r.x);
    let fall = max(age - 4.0 - 0.9 * r.y, 0.0);
    let p = mix(out_, there, come) - vec3f((r.z - 0.5) * 1.0 * fall, 1.1 * fall * fall, 0.0);
    let c = mix(mix(tone(0u), vec3f(1.0), 0.15), mix(GOLD, vec3f(1.0), 0.2), s.w);
    let glint = 0.75 + 0.6 * pow(0.5 + 0.5 * sin(T * 4.0 + r.x * 60.0), 6.0);
    return glow(p, 0.06, c * 0.62 * glint * thinly(age, 3.0) * (1.0 - ramp(life - 2.0, life, e)) * select(1.0, 0.4, ghost == 1u));
  }
  let q = share_of(i - 7000u, 14000u); let o = orb(q.k); let e = since(o);
  let r = rnd4(q.j + o.n * 977u, 681u + o.k); let life = 1.9 + 1.3 * r.w;
  if (o.k == 0u || e < 0.0 || e > life) { return none(); }
  let v = norm(ball(q.j, q.n) + (r.xyz - 0.5) * 0.2) * (6.0 + 2.5 * o.r.z);
  return streak(thrown(o.at, v, e, 1.6, 1.0), -speed(v, e, 1.6, 1.0) * 0.09, 0.055, mix(o.color, vec3f(1.0), 0.12) * 1.7 * thinly(e, 2.5) * pow(1.0 - e / life, 1.3));
}
