//! name: The cat that winks
//! says: A great cat of sparks looks round, winks at you, and is gone; small ones sit all about
//! secs: 3
//! pace: 2.00
//! sparks: 44000
//! puffs: 0

fn plan(q: Orb) -> Orb {
  var o = q;
  if (o.k == 0u) { o.at = S.eye + toward(0.0, 24.0) * 14.0; o.burst = 1.45; o.wide = 4.3; }
  else {
    // The small ones: at both sides and over it, never in front of it.
    let n = (f32(o.k) - 0.5) / (S.orbs - 1.0);
    let side = select(-1.0, 1.0, o.k % 2u == 0u);
    o.far = 11.0 + 6.0 * o.r.y;
    o.at = S.eye + toward(side * (27.0 + 70.0 * n), 9.0 + 32.0 * fract(f32(o.k) * 0.618 + o.r.x * 0.2)) * o.far;
    o.burst = 1.7 + 1.1 * o.r.z;
    o.wide = o.far * 0.088;
  }
  o.way = norm(o.at - S.eye); o.far = distance(o.at, S.eye);
  return o;
}
fn fly(o: Orb, x: f32) -> vec3f { return bow(o, sat(x * 1.1)); }
fn when_(o: Orb) -> f32 { return select(1.0 + 1.1 * o.r.w, 1.35, o.k == 0u); }
fn spark(i: u32) -> Spark {
  let great = 17000u;
  var k = 0u; var j = i; var n = great;
  if (i >= great) { let m = i - great; k = 1u + m % (orbs() - 1u); j = m / (orbs() - 1u); n = (SPARKS - great) / (orbs() - 1u); }
  let o = orb(k);
  let e = since(o);
  let end = select(2.0 + when_(o) * 0.5, 2.9, k == 0u);
  if (e < 0.0 || e > end + 1.4) { return none(); }
  let r = rnd4(i, 320u);
  // They look to one side, to the other, then at the user, and wink.
  let w = when_(o);
  let gaze = 0.17 * (ramp(0.25, 0.5, e) - 2.0 * ramp(0.65, 0.9, e) + ramp(w - 0.15, w + 0.05, e));
  let wink = hump(w + 0.12, w + 0.24, w + 0.52, w + 0.70, e);
  let nod = 0.10 * wink;
  let part = r.x;
  let a = r.y * TAU;
  var p = vec2f(0.0); var z = 0.0; var c = o.color; var bright = 1.0;
  let fur = mix(o.color, vec3f(1.0, 0.72, 0.42), select(0.25, 0.75, k == 0u));
  if (part < 0.36) {
    // Its outline: a wide face with cheeks, and two ears.
    let s = select(-1.0, 1.0, r.z > 0.5);
    if (r.w < 0.42) {
      let u = r.y * 2.0;
      let base_in = vec2f(0.30, 0.68); let tip = vec2f(0.74, 1.12); let base_out = vec2f(0.90, 0.36);
      p = select(mix(tip, base_out, u - 1.0), mix(base_in, tip, u), u < 1.0);
      p.x *= s;
    } else {
      // The face without where the ears stand.
      let b = r.y * PI * 1.16 - PI * 0.58 + PI * 1.5;
      p = vec2f(cos(b) * 1.0, sin(b) * 0.80);
      if (r.w > 0.93) { p = vec2f((r.y - 0.5) * 0.6, 0.69 + 0.02 * cos(r.y * TAU)); }
    }
    c = fur; bright = 1.25;
    p += (rnd4(i, 321u).xy - 0.5) * 0.035;
  } else if (part < 0.62) {
    // Eyes: an almond, lit; its pupil a slit that follows the gaze. The right one winks.
    let s = select(-1.0, 1.0, r.z > 0.5);
    let shut = select(0.0, wink, s > 0.0);
    let u = sqrt(r.w);
    let q = vec2f(cos(a) * u, sin(a) * u * 0.92);
    let pupil = length((q - vec2f(gaze * 1.9, 0.0)) / vec2f(0.20 + 0.10 * ramp(0.0, 0.5, e), 0.72));
    if (pupil < 1.0 && shut < 0.5) { return none(); }
    p = vec2f(s * 0.42, 0.10) + vec2f(q.x * 0.225, q.y * 0.225 * (1.0 - shut) - shut * 0.09 * (1.0 - q.x * q.x) + shut * 0.045);
    c = select(vec3f(0.45, 1.0, 0.45), vec3f(0.3, 0.85, 1.0), k % 2u == 1u);
    bright = 0.75 + 0.9 * u * u + shut * 0.6;
  } else if (part < 0.72) {
    // Nose and mouth.
    if (r.w < 0.45) { let u = sqrt(r.z); p = vec2f((r.y - 0.5) * 0.19 * u, -0.27 + 0.09 * u - 0.03); c = vec3f(1.0, 0.35, 0.45); bright = 1.3; }
    else { let s = select(-1.0, 1.0, r.z > 0.5); let b = r.y * PI; p = vec2f(s * (0.115 - 0.115 * cos(b)), -0.36 - 0.115 * sin(b) - 0.02 * nod * 10.0 * 0.5); c = vec3f(1.0, 0.75, 0.6); }
  } else if (part < 0.86) {
    // Whiskers, that tremble a little.
    let s = select(-1.0, 1.0, r.z > 0.5);
    let h = floor(r.w * 3.0) - 1.0;
    let u = r.y;
    p = vec2f(s * (0.34 + 0.95 * u), -0.27 + h * (0.03 + 0.17 * u) - 0.05 * u * u + 0.015 * u * sin(T * 9.0 + h));
    c = vec3f(0.95, 0.95, 1.0); bright = 0.85 * (1.0 - 0.6 * u);
  } else {
    // Fur: short strokes on cheeks and brow.
    let u = sqrt(r.z);
    p = vec2f(cos(a) * u * 0.96, sin(a) * u * 0.76);
    if (length((p - vec2f(sign(p.x) * 0.42, 0.10)) / vec2f(0.27, 0.26)) < 1.0) { return none(); }
    c = fur; bright = 0.32;
  }
  z = 0.35 * (1.0 - dot(p, p) * 0.7);
  let f = facing(o.at);
  // The head turns with its gaze.
  let turn_ = gaze * 2.2 + 0.25 * (o.r.x - 0.5) * f32(k > 0u);
  p = turn2(p, (o.r.y - 0.5) * 0.35 * f32(k > 0u) - nod * 1.2);
  let x3 = p.x * cos(turn_) + z * sin(turn_);
  let z3 = z * cos(turn_) - p.x * sin(turn_);
  let open = 1.0 - exp(-e * 6.0) * (1.0 + 2.0 * e);
  let goal = o.at + (f[0] * x3 + f[1] * p.y + f[2] * z3) * o.wide;
  var at = mix(o.at + any_way(i, 322u) * o.wide * 0.9 * sin(open * PI), goal, open);
  var on = 1.0; var tail = vec3f(0.0);
  let g = e - end - 0.25 * r.w;
  if (g > 0.0) {
    let v = (goal - o.at) * 1.7 + any_way(i, 323u) * o.wide * 0.6;
    at = thrown(goal, v, g, 1.8, 1.6);
    tail = -speed(v, g, 1.8, 1.6) * 0.05;
    on = pow(sat(1.0 - g / (0.75 + 0.4 * r.x)), 1.2);
    bright = max(bright, 0.8) * 1.3;
  }
  return streak(at, tail, o.far * 0.0021, c * bright * (0.85 + 0.35 * sin(T * 7.0 + r.w * 60.0)) * on * (1.0 + 2.0 * exp(-e * 5.0)));
}
fn lamp(o: Orb) -> Lamp { let e = since(o); if (e < 0.0) { return usual_lamp(o); } return Lamp(o.at, 2.0, mix(o.color, vec3f(1.0, 0.8, 0.5), 0.5) * o.wide * 0.8 * ramp(0.0, 0.3, e) * exp(-max(e - 2.5, 0.0) * 2.2), 0.0); }
