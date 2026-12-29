//! name: Golden rain
//! says: Along the upper edge bursts open side by side; what is left falls through the window as fine gold rain
//! orbs: 14
//! every: 14
//! sparks: 28000
//! trail: 0

fn plan(q: Orb) -> Orb {
  var o = q;
  // Two rows of seven, half a turn apart: one goes from left to right, the other back.
  let row = o.k / 7u; let j = f32(o.k % 7u);
  let late = 0.55 * j + 0.5 * EVERY * f32(row);
  let turn = floor((T - late) / EVERY); o.n = u32(max(turn, 0.0));
  o.burst = turn * EVERY + late; o.go = o.burst - 0.01; o.wake = o.go;
  let side = select(1.0, -1.0, row == 1u);
  o.at = S.eye + vec3f(side * (j - 3.0) * 11.5, 28.0 + 2.5 * sin(j * 2.1 + f32(o.n + row)), -50.0);
  o.color = mix(GOLD, tone(o.k + o.n), 0.3);
  return o;
}
fn head(o: Orb, part: u32) -> Spark { return none(); }
fn spark(i: u32) -> Spark {
  let q = share(i); let o = orb(q.k); let e = since(o);
  let p = piece(q.j, q.n, 8u, 0.09);
  let r = rnd4(p.star + o.n * 977u, 630u + o.k);
  let life = 5.0 + 5.0 * r.w;
  let age = e - p.back;
  if (age < 0.0 || e > life) { return none(); }
  let x = e / life;
  let v = vec3f((r.x - 0.5) * 12.0, 1.0 + 3.0 * r.y, (r.z - 0.5) * 6.0);
  let c = mix(vec3f(1.0, 0.85, 0.6), o.color, ramp(0.0, 0.25, x));
  let glint = 0.45 + 1.1 * step(0.7, fract(r.z * 19.0 + T * 2.3 + p.back * 3.0));
  return drawn(o.at, v, age, 0.09, 0.9, 3.1, 0.04, c * 1.25 * glint * (1.0 - p.x) * pow(1.0 - x, 0.9) * ramp(0.0, 0.2, age));
}
