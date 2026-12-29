//! name: Paper planes
//! says: Every tile folds into a plane that loops through the air and bursts into a flock of little ones
//! secs: 3
//! pace: 2.13
//! sparks: 16000
//! puffs: 24
//! trail: 90
//! solid

const PLANE = 16u;
/// A folded plane from the side: nose to the right, one wing in the light, one in the shade, the keel below.
fn look(shape_: u32, q0: vec2f, color: vec3f, cover: f32, extra: vec2f) -> vec4f {
  let q = vec2f(q0.x, q0.y);
  let roll_ = extra.x;
  let t = (1.0 - q.x) * 0.5;                      // 0 at the nose, 1 at the tail
  if (t < 0.0 || t > 1.0) { return vec4f(0.0); }
  let top = t * mix(0.10, 0.85, roll_);
  let low = -t * mix(0.62, 0.30, roll_);
  let keel = -t * 0.24;
  let soft = 0.03;
  let on = (1.0 - ramp(top - soft, top + soft, q.y)) * ramp(low - soft, low + soft, q.y) * (1.0 - ramp(0.97, 1.0, t));
  let shade = select(0.40, 1.0, q.y > keel * 0.2);
  let fold_ = exp(-abs(q.y - keel * 0.2) * 40.0) * 0.7;
  let c = color * (shade + fold_);
  return vec4f(c * on, on * cover);
}
fn plan(q: Orb) -> Orb {
  var o = q;
  o.go = o.wake + 0.42;
  o.burst = 2.95 + 0.95 * o.r.z;
  o.far = 7.0 + 6.0 * o.r.y;
  o.at = S.eye + o.way * o.far;
  o.wide = o.far * 0.22;
  return o;
}
fn fly(o: Orb, x: f32) -> vec3f {
  // A long glide with one loop in it, in its own plane, and a slow turn.
  let a = lift(o);
  let s = x * x * (3.0 - 2.0 * x) * 0.6 + x * 0.4;
  let c = a + S.ahead * o.far * 0.35 + vec3f(0.0, 0.9, 0.0) + (o.at - a) * 0.2;
  let u = 1.0 - s;
  let p = a * u * u + c * 2.0 * u * s + o.at * s * s;
  let l = ramp(0.30 + 0.15 * o.r.x, 0.72 + 0.15 * o.r.x, x) * TAU;
  let size = o.far * (0.085 + 0.04 * o.r.w);
  let along = norm(o.at - a);
  let side = select(-1.0, 1.0, o.k % 2u == 0u);
  let flat_ = norm(cross(along, vec3f(0.0, 1.0, 0.0))) * side;
  return p + (vec3f(0.0, 1.0, 0.0) * (1.0 - cos(l)) + along * sin(l) * 0.9 + flat_ * (1.0 - cos(l)) * 0.5) * size;
}
fn plane(at: vec3f, v: vec3f, size: f32, color: vec3f, roll_: f32) -> Spark {
  let f = facing(at);
  let turn_ = atan2(dot(v, f[1]), dot(v, f[0]));
  return thing(PLANE, at, size, color, turn_, roll_, 0.95);
}
fn head(o: Orb, part: u32) -> Spark {
  if (T < o.wake + 0.18 || T > o.burst) { return none(); }
  let p = place(o, T);
  let v = place(o, T + 0.03) - place(o, T - 0.01) + S.ahead * 0.0001;
  if (part == 0u) { let far = distance(p, S.eye); return glow(p - norm(v) * 0.04 * far, far * 0.005, o.color * 1.8); }
  let grown = ramp(o.wake + 0.15, o.go, T);
  let far = distance(p, S.eye);
  let roll_ = 0.5 + 0.45 * sin(T * 2.6 + o.r.x * 9.0);
  return plane(p, v, 0.056 * far * grown, mix(o.color, vec3f(1.0), 0.35) * (1.1 + 1.2 * ramp(o.burst - 0.2, o.burst, T)), roll_);
}
fn trail(o: Orb, j: u32, n: u32) -> Spark {
  // A thin thread of light, dashed, as it is drawn behind planes.
  let u = f32(j) / f32(n);
  let born = T - u * 0.85;
  if (born < o.go || born > o.burst || T > o.burst + 0.85) { return none(); }
  let p = place(o, born);
  let b = place(o, born - 0.009);
  if (fract(born * 7.0) > 0.62) { return none(); }
  return streak(p, b - p, distance(p, S.eye) * 0.0013, mix(o.color, vec3f(1.0), 0.4) * 1.1 * (1.0 - u));
}
fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let e = since(o);
  if (e < 0.0) { return none(); }
  let small = 26u;
  if (q.j < small * 13u) {
    // Little planes go out on all sides, each in a bow, a dotted thread behind it.
    let n = q.j % small; let part = q.j / small;
    let h = rnd4(n + o.k * 61u, 360u);
    let life = 1.75 + 0.6 * h.x;
    if (e > life) { return none(); }
    let d = norm(ball(n, small) + (h.xyz - 0.5) * 0.3);
    let f = facing(o.at);
    let flat_ = norm(f[0] * d.x + f[1] * d.y + f[2] * d.z * 0.35);
    let bend = cross(flat_, f[2]) * (h.w - 0.5) * 1.8;
    let t = e - f32(part) * 0.035;
    if (t < 0.0) { return none(); }
    let s = 1.0 - exp(-t * 1.6);
    let p = o.at + (flat_ * s + bend * s * s) * o.wide * 1.25 - vec3f(0.0, 0.16 * t * t, 0.0);
    let x = e / life;
    let c = mix(o.color, tint(h.y, 0.25), 0.35);
    if (part == 0u) {
      let v = (flat_ + bend * 2.0 * s) * exp(-t * 1.6) * 1.6 * o.wide - vec3f(0.0, 0.32 * t, 0.0);
      return plane(p, v, o.far * 0.016 * (1.0 - ramp(0.75, 1.0, x)), mix(c, vec3f(1.0), 0.3) * 1.2, 0.5 + 0.4 * sin(T * 4.0 + h.z * 9.0));
    }
    return glow(p, o.far * 0.0013, c * 1.1 * (1.0 - f32(part) / 13.0) * (1.0 - x));
  }
  let r = rnd4(i, 361u);
  let life = 0.7 + 0.8 * r.x;
  if (e > life) { return none(); }
  let v = any_way(i, 362u) * o.wide * 2.6 * (0.5 + 0.5 * r.y);
  return streak(thrown(o.at, v, e, 2.3, 1.4), -speed(v, e, 2.3, 1.4) * 0.05, o.far * 0.0026, mix(o.color, GOLD, 0.4) * 2.4 * thinly(e, 5.0) * pow(1.0 - e / life, 1.3));
}
