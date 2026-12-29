//! name: The colour turns
//! says: Round shells whose colour sweeps through them from one side to the other, and back
//! orbs: 6
//! every: 11
//! sparks: 15000
//! trail: 40

fn spark(i: u32) -> Spark {
  let q = share(i); let o = orb(q.k); let e = since(o);
  let p = piece(q.j, q.n, 7u, 0.055);
  let r = rnd4(p.star + o.n * 977u, 660u + o.k);
  let life = 3.6 + 0.9 * r.w;
  if (e < 0.0 || e > life) { return none(); }
  let d = norm(ball(p.star, p.stars) + (r.xyz - 0.5) * 0.10);
  let v = d * (10.5 + 1.0 * o.r.z);
  let x = e / life;
  // The line between the two colours runs along its own way through the ball.
  let way = any_way(o.k + 13u * o.n, 661u);
  let sweep = ramp(-0.25, 0.25, dot(d, way) - 1.5 * cos(e * 1.9));
  let edge = exp(-pow((sweep - 0.5) * 4.5, 2.0));
  let c = mix(o.color, mix(tone(o.n + o.k + 1u), SILVER, 0.2), sweep) + vec3f(1.0, 0.95, 0.85) * edge * 0.7 * ramp(0.3, 0.8, e);
  return drawn(o.at, v, e - p.back, 0.055, 1.25, 0.8, 0.062, c * 1.7 * (1.0 - p.x) * pow(1.0 - x, 1.1) * thinly(e, 1.9));
}
