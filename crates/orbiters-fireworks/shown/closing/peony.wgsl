//! name: Peony
//! says: Full round balls whose sparks turn from their tile's colour to gold
//! secs: 3
//! pace: 1.67
//! sparks: 26000
//! puffs: 60

fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let r = rnd4(i, 40u);
  let e = since(o);
  let life = 1.5 + 0.7 * r.x;
  if (e < 0.0 || e > life) { return none(); }
  // A full ball: most of its stars on the shell, a heart of paler ones inside.
  let inner = q.j % 4u == 0u;
  let v = norm(ball(q.j, q.n) + (r.yzw - 0.5) * 0.16) * o.wide * 2.1 * select(1.0, 0.5, inner) * (0.92 + 0.16 * r.x);
  let x = e / life;
  let vel = speed(v, e, 2.1, 1.7);
  let a = select(o.color, mix(o.color, vec3f(1.0), 0.75), inner);
  let c = mix(a * 4.0, GOLD * 1.7, ramp(0.35, 0.75, x)) * pow(1.0 - x, 0.9);
  // At its end every star twinkles on its own.
  let blink = mix(1.0, step(0.45, fract(e * (9.0 + 5.0 * r.y) + r.z)) * 1.6, ramp(0.6, 0.8, x));
  return streak(thrown(o.at, v, e, 2.1, 1.7), -vel * 0.055, o.far * 0.0032, c * blink * thinly(e, 3.0));
}

fn puff(i: u32) -> Puff {
  let q = share_puffs(i);
  let o = orb(q.k);
  let e = since(o);
  if (e < 0.05) { return no_puff(); }
  let r = rnd4(i, 41u);
  let at = o.at + any_way(i, 42u) * o.wide * 0.4 * (1.0 + e) + vec3f(0.1, -0.1, 0.0) * e;
  let on = ramp(0.05, 0.5, e) * exp(-e * 0.8);
  return smoke(at, o.wide * (0.4 + 0.2 * e), lit(at) * 0.02 * on, 0.05 * on, r.x * TAU + e * 0.1);
}
