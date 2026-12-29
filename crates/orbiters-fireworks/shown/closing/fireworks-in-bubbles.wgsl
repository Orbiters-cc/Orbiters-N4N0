//! name: Fireworks in bubbles
//! says: Soap bubbles float up with a small firework inside each; then they pop
//! secs: 3
//! pace: 2.07
//! sparks: 36000
//! puffs: 30
//! trail: 16

fn plan(q: Orb) -> Orb {
  var o = q;
  o.far = 6.5 + 8.5 * o.r.y;
  o.at = S.eye + o.way * o.far;
  o.burst = o.go + 0.85 + 0.35 * o.r.z;
  o.wide = o.far * mix(0.085, 0.135, o.r.w);
  return o;
}
fn pops(o: Orb) -> f32 { return max(3.35 + 1.35 * fract(f32(o.k) * 0.618034 + 0.3 * o.r.x), o.burst + 1.7); }
/// Where the bubble floats: it goes on up, slowly, and sways.
fn middle(o: Orb, t: f32) -> vec3f {
  let e = max(t - o.burst, 0.0);
  return o.at + vec3f(sin(e * 1.3 + o.r.x * 6.0) - sin(o.r.x * 6.0), 1.5 * e, 0.0) * vec3f(0.035, 0.022, 0.0) * o.far;
}
fn size_(o: Orb) -> f32 {
  // It is blown up while the orb flies, and wobbles when it is let go.
  let x = ramp(o.go + 0.1, o.burst, T);
  let e = since(o);
  return o.wide * (0.15 + 0.85 * x) * (1.0 + 0.05 * sin(e * 13.0) * exp(-max(e, 0.0) * 2.2) * f32(e > 0.0));
}
fn head(o: Orb, part: u32) -> Spark { var s = orb_spark(o, part); s.size *= 0.7; return s; }
fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  if (T < o.go + 0.1) { return none(); }
  let end = pops(o);
  let m = select(place(o, T), middle(o, T), T > o.burst);
  let e = since(o);
  if (q.j < 2u) {
    if (T > end) { return none(); }
    let shine = 0.55 + 0.4 * ramp(end - 0.25, end, T);
    let s = size_(o);
    if (q.j == 1u) { return thing(BUBBLE, m, s * 0.94, vec3f(0.6, 0.8, 1.0) * 0.22, 1.2 + 0.2 * T, 1.0, 0.0); }
    return thing(BUBBLE, m, s, mix(o.color, vec3f(0.9, 0.95, 1.0), 0.45) * shine, 0.25 * sin(T), 1.0, 0.0);
  }
  let r = rnd4(i, 260u);
  if (T < end) {
    // Inside: three small bursts, one after the other. They are stopped by the skin and slide along it.
    if (e < 0.0) { return none(); }
    let third = q.j % 3u;
    let a = e - 0.05 - f32(third) * 0.62;
    let life = 1.25;
    if (a < 0.0 || a > life || q.j % 2u == 0u) { return none(); }
    let x = a / life;
    let d = norm(ball(q.j / 6u, q.n / 6u) + (r.xyz - 0.5) * 0.2);
    let c0 = (vec3f(fract(o.r.x * 7.0 + f32(third) * 0.4), fract(o.r.y * 5.0 + f32(third) * 0.7), 0.5) - 0.5) * 0.7;
    var p = c0 + d * (1.0 - exp(-a * 3.2)) * 1.15 - vec3f(0.0, 0.35 * a * a, 0.0);
    let far = length(p);
    p = p / max(far, 1e-4) * min(far, 0.93);
    let c = tint(o.r.z + f32(third) * 0.31, 0.12);
    return glow(m + p * size_(o), o.far * 0.0017, mix(c, o.color, 0.4) * 2.6 * thinly(a, 5.0) * pow(1.0 - x, 1.2) * (1.0 + 0.8 * step(0.93, far)));
  }
  // The skin tears from one side to the other and flies as fine drops.
  let d = norm(ball(q.j, q.n) + (r.xyz - 0.5) * 0.05);
  let g = T - end - 0.10 * (d.x * 0.5 + 0.5);
  let life = 0.7 + 0.7 * r.w;
  if (g < 0.0 || g > life) { return none(); }
  let v = d * o.wide * (1.6 + 1.6 * r.x) + any_way(i, 261u) * 0.25 * o.wide;
  let x = g / life;
  let film = 0.55 + 0.45 * cos(vec3f(0.0, 2.1, 4.2) + d.y * 5.0 + d.x * 3.0);
  return streak(thrown(m + d * o.wide, v, g, 2.6, 2.4), -speed(v, g, 2.6, 2.4) * 0.04, o.far * 0.0021 * (0.6 + 0.8 * r.y), (mix(film, o.color, 0.45) * 2.0 + vec3f(1.6) * exp(-g * 12.0)) * pow(1.0 - x, 1.3));
}
fn flash(o: Orb) -> Puff {
  let e = T - pops(o);
  if (e > 0.0) { return haze(middle(o, T), o.wide * (1.3 + e), o.color * 0.25 * exp(-e * 7.0)); }
  let a = since(o);
  if (a < 0.0) { return no_puff(); }
  return haze(middle(o, T), o.wide * 0.95, o.color * 0.09 * ramp(0.0, 0.2, a));
}
fn lamp(o: Orb) -> Lamp {
  let a = since(o);
  if (a < 0.0) { return usual_lamp(o); }
  let e = T - pops(o);
  return Lamp(middle(o, T), 1.0, o.color * (0.7 * ramp(0.0, 0.2, a) + 2.0 * f32(e > 0.0) * exp(-max(e, 0.0) * 5.0)) * (1.0 - ramp(0.1, 0.8, e)), 0.0);
}
