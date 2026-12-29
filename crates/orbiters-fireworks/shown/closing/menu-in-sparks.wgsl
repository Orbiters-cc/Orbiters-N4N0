//! name: The menu in sparks
//! says: Every burst is a picture of its own tile, icon and words, large in the air
//! secs: 3
//! pace: 1.80
//! sparks: 90000
//! puffs: 0
//! morph: crumble

fn plan(q: Orb) -> Orb {
  var o = q;
  // Side by side, so that each can be read.
  let n = (o.k * 7u + 3u) % orbs();
  let row = f32(n % 3u);
  let columns = ceil(S.orbs / 3.0);
  o.way = toward(((f32(n / 3u) + 0.5 + 0.3 * (row - 1.0)) / columns - 0.5) * 178.0, 10.0 + 13.5 * row);
  o.far = 14.0 + 2.0 * row;
  o.at = S.eye + o.way * o.far;
  o.burst = 1.5 + 1.0 * o.r.y;
  return o;
}
fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let e = since(o);
  if (e < 0.0 || e > 3.2) { return none(); }
  let tile = TILES[o.k];
  let r = rnd4(i, 110u);
  // As many columns and rows as the tile's shape asks for.
  let across = sqrt(f32(q.n) * tile.wide / tile.high);
  let cell = vec2f(floor(f32(q.j) % floor(across)), floor(f32(q.j) / floor(across)));
  let rows = floor(f32(q.n) / floor(across));
  if (cell.y >= rows) { return none(); }
  let p = (cell + 0.5) / vec2f(floor(across), rows) * 2.0 - 1.0;
  let picture_ = shown_by(o.k, p);
  let size = 2.55 / max(tile.wide, 1.6 * tile.high);
  let f = facing(o.at);
  // Out of one point onto its place, a moment of rest, then it rains off from below.
  let out_ = 1.0 - exp(-e * 7.0);
  let bulge = (1.0 - dot(p, p) * 0.35) * 0.5 * exp(-e * 2.5);
  let home = o.at + (f[0] * p.x * tile.wide + f[1] * p.y * tile.high) * size * out_ + f[2] * bulge * out_;
  let leave = 1.15 + 0.55 * (p.y * 0.5 + 0.5) + 0.35 * r.x;
  let age = max(e - leave, 0.0);
  let life = 0.5 + 0.7 * r.y;
  if (age > life) { return none(); }
  let v = (f[0] * (r.z - 0.5) + f[2] * (r.w - 0.3)) * 1.6;
  let at = thrown(home, v, age, 1.2, 4.0);
  let strong = max(max(picture_.r, picture_.g), picture_.b);
  let c = picture_ * 3.2 + o.color * (0.06 + 3.0 * exp(-e * 8.0)) + o.color * strong * 0.6;
  return streak(at, -speed(v, age, 1.2, 4.0) * 0.05 * step(0.001, age), size * tile.wide / across * 0.62, c * (1.0 - age / life) * (0.85 + 0.3 * sin(T * 20.0 + r.x * 60.0)));
}
