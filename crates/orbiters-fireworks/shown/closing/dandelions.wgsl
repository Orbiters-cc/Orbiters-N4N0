//! name: Dandelions
//! says: Round heads of seeds open, each with its own little parachute; a breeze comes and carries them off
//! secs: 3
//! pace: 2.17
//! sparks: 62000
//! puffs: 24

fn plan(q: Orb) -> Orb { var o = q; o.burst = o.go + 0.6 + 0.6 * o.r.z; o.wide = o.far * mix(0.13, 0.19, o.r.w); o.at.y -= 0.05 * o.far; return o; }
const PARTS = 26u;
fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let e = since(o);
  if (e < 0.0) { return none(); }
  let seeds = q.n / PARTS;
  let seed_ = q.j / PARTS;
  if (seed_ >= seeds) { return none(); }
  let part = q.j % PARTS;
  let h = rnd4(seed_ + o.k * 401u, 330u);
  let d = norm(ball(seed_, seeds) + (h.xyz - 0.5) * 0.16);
  // It opens: a bud, then the whole ball.
  let open = 1.0 - pow(1.0 - sat((e - 0.12 * h.x) / 0.9), 3.0);
  let long = o.wide * 0.80;
  var root = o.at + d * o.wide * 0.10;
  var way_ = d;
  // The breeze comes from the left and takes them one after the other, first those it meets first.
  let f = facing(o.at);
  let g = T - 2.55 - 0.055 * (dot(o.at - S.eye, S.right) + 16.0) - 0.85 * h.w - 0.22 * dot(d, S.right);
  var on = 1.0;
  if (g > 0.0) {
    let blow = g * g / (g + 0.45);
    let sway = vec3f(0.0, sin(g * 2.6 + h.x * 9.0) * 0.16, cos(g * 2.1 + h.y * 9.0) * 0.22) * min(g, 1.0) * o.far * 0.08;
    root += (S.right * (1.7 + 0.9 * h.x) + vec3f(0.0, 0.55 + 0.75 * h.y, 0.0) - S.ahead * (h.z - 0.5) * 0.9) * blow * o.far * 0.115 + sway;
    // The parachute goes first, the seed hangs under it.
    let hang = norm(vec3f(0.0, 1.0, 0.0) + S.right * (0.35 + 0.25 * sin(g * 2.6 + h.x * 9.0)));
    way_ = norm(mix(d, hang, ramp(0.0, 0.9, g)));
    on = 1.0 - ramp(1.4 + 0.7 * h.x, 2.5 + 0.7 * h.x, g);
  }
  let top = root + way_ * long * open;
  let white = mix(o.color, vec3f(1.0, 0.97, 0.9), 0.35);
  let start = 2.2 * exp(-e * 4.0);
  if (part == 0u) { return glow(root, o.far * 0.0026, mix(vec3f(1.0, 0.55, 0.2), o.color, 0.3) * (1.2 + start) * on); }
  if (part < 4u) {
    let u = f32(part) / 4.0;
    return streak(root + way_ * long * open * u, way_ * long * open * 0.27, o.far * 0.0009, white * 0.55 * on);
  }
  // Its parachute: eleven rays, each of two pieces, that spread as it opens.
  let ray = f32((part - 4u) / 2u) / 11.0 * TAU + h.y * TAU;
  let outer = f32((part - 4u) % 2u);
  let side = norm(cross(way_, vec3f(0.31, 0.9, 0.2)));
  let up_ = cross(side, way_);
  let spread = (side * cos(ray) + up_ * sin(ray)) * long * 0.27 * ramp(0.45, 1.0, open);
  let rise = way_ * long * 0.11;
  let a = spread * (0.5 * outer) + rise * (0.5 * outer) * outer;
  let b = spread * (0.5 + 0.5 * outer) + rise * (0.25 + 0.75 * outer);
  let tip = outer * 0.6;
  let glint_ = 0.8 + 0.7 * pow(sat(sin(T * 2.2 + h.z * 40.0)), 6.0);
  return streak(top + b, a - b, o.far * (0.0010 + 0.0006 * tip), white * (0.55 + tip + start) * glint_ * on);
}
fn lamp(o: Orb) -> Lamp { let e = since(o); if (e < 0.0) { return usual_lamp(o); } return Lamp(o.at, 2.0, o.color * 2.4 * ramp(0.0, 0.5, e) * (1.0 - ramp(2.2, 3.6, e)), 0.0); }
fn puff(i: u32) -> Puff {
  if (i >= orbs()) { return no_puff(); }
  let o = orb(i); let e = since(o);
  if (e < 0.0) { return no_puff(); }
  return haze(o.at, o.wide * 1.4, o.color * 0.05 * ramp(0.0, 0.6, e) * (1.0 - ramp(1.6, 2.8, e)));
}
