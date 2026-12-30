//! name: New Year's evening
//! says: Fans from both corners, shells whose colour turns, and now and then halos, the year or the N4N0 mark; then a calm
//! orbs: 15
//! every: 36
//! sparks: 36400
//! trail: 36

// One evening made of four that were chosen: from both corners, the colour turns, the year, the N4N0 halos. It goes on in passages of EVERY
// seconds, each one the same way: fans from the corners open it, shells follow, one high point rises as the last of them fade, and then it is
// calm until the next fans (from 35.2 to 36.1 there is nothing at all). The high points take turns: halos, the year, the mark; so the year comes once in three passages. Nothing of a
// passage is over at its end or begins at its start all at once, and chance is another in each: it has no seam and never comes back the same.
const PASSAGES = 3u;
// Who is who among the orbs.
const SHELL = 0u;    // 0 to 5: the shells
const FAN = 6u;      // 6 to 11: three comets from each corner
const HALO = 12u;    // 12 and 13: halos or the mark
const WRITES = 14u;  // the year
// And their sparks.
const FANS_AT = 14400u;
const HALOS_AT = 25200u;
const YEAR_AT = 30400u;

/// How large a point of the page is, 50 before the eye.
fn point() -> f32 { return 46.63 / S.wash.z; }
/// Where on the page something is that is to be read: so many points from its left edge and over its lower one, 50 before the eye.
/// The year and the mark burn in the one strip that is always free, between the side menu's last entry and what it says at the bottom (both
/// are as large in every window), and beside whoever stands on Home.
fn on_page(x: f32, y: f32) -> vec3f {
  let across = S.edge + x / S.wash.z * 0.9326; let up = (y / S.wash.z - 0.5) * 0.9326;
  return S.eye + 50.0 * vec3f(across, 0.2079 + 0.9781 * up, 0.2079 * up - 0.9781);
}
/// How much there is of what rises or bursts at `p`: over the side menu as good as nothing, from its first word to its last. Its words are quiet anyway
/// (`compose.wgsl`), but the strip between them is not, for the year and the mark: a rocket behind the menu was cut off at the strip's edges. (As light.)
fn beside_the_menu(p: vec3f) -> f32 {
  let much = min(S.hush.x, S.hush.y);
  let d = p - S.eye;
  let deep = dot(d, vec3f(0.0, 0.2079, -0.9781));
  if (much <= 0.0 || deep <= 0.0) { return 1.0; }
  // `on_page` backwards, from the page's upper edge.
  let at = vec2f((d.x / deep - S.edge) / 0.9326, 0.5 - dot(d, vec3f(0.0, 0.9781, 0.2079)) / deep / 0.9326) * S.wash.z;
  let away = length(max(max(S.quiet[0].xy - at, at - S.quiet[1].zw), vec2f(0.0)));
  let k = 1.0 - 0.95 * much * (1.0 - ramp(0.0, 44.0, away));
  return k * k;
}
fn aside(q: Spark) -> Spark { var s = q; s.color *= beside_the_menu(s.at); return s; }
/// When in its passage an orb goes up, and how the evening's two sides take turns.
fn plan(q: Orb) -> Orb {
  var o = q;
  let k = o.k;
  // Two of the shells go up a second time, small and far away, into the calm.
  var at = 0.0; var again = 1e6;
  if (k < FAN) {
    at = array<f32, 6>(5.2, 7.6, 10.4, 14.2, 15.1, 18.4)[k];
    if (k < 2u) { again = array<f32, 2>(26.0, 29.2)[k]; }
  } else if (k < HALO) { at = 0.2 + 1.35 * f32((k - FAN) / 2u); }
  else if (k < WRITES) { at = 20.4 + 1.9 * f32(k - HALO); }
  else { at = 20.6; }
  let passage = floor((T - at) / EVERY);
  let second = T - passage * EVERY >= again;
  let nth = u32(max(passage, 0.0));
  o.n = nth * 2u + select(0u, 1u, second);
  let kind = nth % PASSAGES;
  let round_ = nth / PASSAGES;
  o.r = rnd4(k + 131u * o.n, 11u);
  let c = rnd4(k + 131u * o.n, 12u);
  // The side of the high point, and the shells before it leave that one free. What is read has the left: the page is open there.
  let side = select(-1.0, 1.0, kind == 0u && (round_ & 1u) == 0u);
  o.go = passage * EVERY + select(at, again, second) + select(0.0, 0.5 * o.r.x, k < FAN);
  o.wake = o.go;
  if (passage < 0.0) { o.go = 1e6; o.wake = 1e6; }
  if (k < FAN) {
    var az = array<f32, 6>(-24.0, 27.0, 5.0, -33.0, -15.0, -28.0)[k];
    if (k > 2u) { az *= side; }
    var el = mix(13.0, 25.0, o.r.w);
    o.far = mix(44.0, 66.0, o.r.y);
    if (second) { az = select(-1.0, 1.0, k == 1u) * mix(21.0, 31.0, c.y); el = mix(10.0, 18.0, o.r.w); o.far = 92.0; }
    o.color = tone(k + nth);
    o.way = toward(az + 9.0 * (c.x - 0.5), el);
    o.at = S.eye + o.way * o.far;
    o.home = vec3f(o.at.x, S.eye.y - o.far * 0.3, o.at.z) + S.right * (c.y - 0.5) * 6.0;
    o.burst = o.go + 1.6 + 0.4 * c.z;
  } else if (k < HALO) {
    let pair = f32((k - FAN) / 2u);
    let from_ = select(-1.0, 1.0, (k & 1u) == 1u);
    o.home = S.eye + vec3f(from_ * 34.0, -13.0, -50.0);
    // They cross in the middle and leave a gate; before the year each side opens a fan of its own.
    let crossing = vec3f(-from_ * (8.0 + 7.0 * pair), 21.0 - 4.0 * pair, -50.0);
    let opening = vec3f(from_ * (30.0 - 9.0 * pair), 15.0 + 3.5 * pair, -50.0);
    o.at = S.eye + select(crossing, opening, kind == 1u);
    o.color = tone((k - FAN) / 2u + nth);
    o.burst = o.go + 2.6;
  } else {
    let other = select(side, -side, k == HALO + 1u);
    o.far = 54.0;
    o.at = S.eye + vec3f(other * mix(23.0, 28.0, o.r.x), mix(14.0, 19.0, o.r.z), -50.0);
    if (k == WRITES) { o.at = on_page(132.0, 318.0); }
    if (k == HALO && kind == 2u) { o.at = on_page(127.0, 318.0); }
    o.way = norm(o.at - S.eye);
    o.home = vec3f(o.at.x, S.eye.y - 16.0, o.at.z);
    o.wide = 8.4;
    o.color = select(tone(0u), GOLD, k == WRITES);
    o.burst = o.go + 1.7;
    // The year alone, or the other two.
    if ((k == WRITES) != (kind == 1u)) { o.go = 1e6; o.wake = 1e6; o.burst = 1e6; }
  }
  if (passage < 0.0) { o.burst = 1e6; }
  return o;
}
fn fly(o: Orb, x: f32) -> vec3f {
  if (o.k < FAN || o.k >= HALO) { return bow(o, x); }
  let s = 1.0 - pow(1.0 - x, 1.5);
  return mix(o.home, o.at, s) + vec3f(0.0, 9.0 * sin(s * PI) * (0.7 + 0.2 * f32((o.k - FAN) / 2u)), 0.0);
}
fn head(o: Orb, part: u32) -> Spark { return aside(orb_spark(o, part)); }
fn trail(o: Orb, j: u32, n: u32) -> Spark {
  // (The comets have their own.)
  if (o.k >= FAN && o.k < HALO) { return none(); }
  var s = trail_spark(o, j, n);
  if (o.k >= HALO) { s.color *= 0.5; }
  return aside(s);
}
fn flash(o: Orb) -> Puff {
  var f = usual_flash(o);
  if (o.k >= HALO) { f.color *= 0.3; }
  f.color *= beside_the_menu(f.at);
  return f;
}

/// A shell whose two colours sweep through it, and back.
fn shell(o: Orb, j: u32, n: u32) -> Spark {
  let e = since(o);
  if (e < 0.0 || e > 4.6) { return none(); }
  let little = o.far > 80.0;
  let p = piece(j, n, 6u, 0.06);
  let r = rnd4(p.star + o.n * 977u, 660u + o.k);
  let life = select(3.6 + 0.9 * r.w, 2.6 + 0.6 * r.w, little);
  if (e > life) { return none(); }
  let d = norm(ball(p.star, p.stars) + (r.xyz - 0.5) * 0.10);
  let x = e / life;
  let way = any_way(o.k + 13u * o.n, 661u);
  let sweep = ramp(-0.25, 0.25, dot(d, way) - 1.5 * cos(e * 1.9));
  let edge = exp(-pow((sweep - 0.5) * 4.5, 2.0));
  let c = mix(o.color, mix(tone(o.n / 2u + o.k + 1u), SILVER, 0.2), sweep) + vec3f(1.0, 0.95, 0.85) * edge * 0.7 * ramp(0.3, 0.8, e);
  let strong = select(1.7, 1.0, little);
  return drawn(o.at, d * (10.2 + 1.2 * o.r.z), e - p.back, 0.06, 1.25, 0.8, select(0.062, 0.09, little), c * strong * (1.0 - p.x) * pow(1.0 - x, 1.1) * thinly(e, 1.9));
}
/// What a comet leaves, and the small burst it ends in.
fn comet(o: Orb, j: u32, n: u32) -> Spark {
  let r = rnd4(j + o.n * 971u, 610u + o.k);
  let left = n * 3u / 5u;
  if (j < left) {
    let born = mix(o.go, o.burst, (f32(j) + r.x) / f32(left));
    let age = T - born; let life = 1.0 + 2.6 * r.y;
    if (age < 0.0 || age > life) { return none(); }
    let x = age / life;
    let p = place(o, born) + any_way(j, 611u) * (0.12 + 0.35 * age * r.z) - vec3f(0.0, 0.35 * age * age, 0.0);
    let on = step(0.3, fract(r.w * 13.0 + T * 3.0));
    return glow(p, 0.058 * (1.0 - 0.5 * x), mix(vec3f(1.0, 0.9, 0.7) * 2.0, mix(o.color, GOLD, 0.35), ramp(0.0, 0.2, x)) * pow(1.0 - x, 1.5) * (0.35 + 1.0 * on));
  }
  let e = since(o); let life = 1.8 + 1.4 * r.x;
  if (e < 0.0 || e > life) { return none(); }
  let v = any_way(j, 612u) * (6.5 + 2.0 * r.y);
  return streak(thrown(o.at, v, e, 1.6, 1.2), -speed(v, e, 1.6, 1.2) * 0.08, 0.064, mix(o.color, vec3f(1.0), 0.15) * 2.2 * thinly(e, 2.6) * pow(1.0 - e / life, 1.3));
}
/// Two rings, one in the other, or the mark; both fall as fine rain.
fn halo(o: Orb, j: u32, n: u32) -> Spark {
  let e = since(o); let life = 5.8;
  if (e < 0.0 || e > life) { return none(); }
  let r = rnd4(j + o.n * 571u + o.k * 7001u, 551u);
  let x = e / life;
  let basis = facing(o.at);
  let accent = tone(0u);
  let soft = mix(GOLD, tone(1u), 0.35);
  // In the passage of the halos both are; in the mark's, the first is the mark and the second its halo, on the other side.
  if ((o.n / 2u) % PASSAGES == 2u && o.k == HALO) {
    let pt = shape(MARK, j);
    let open = 1.0 - exp(-e * 2.4);
    let away = max(e - 2.6 - 0.5 * r.y, 0.0);
    let local = basis[0] * pt.x + basis[1] * pt.y + basis[2] * (r.z - 0.5) * 0.15;
    let at = o.at + local * (59.0 * point() * (0.2 + 0.8 * open)) + vec3f(0.25 * away, -0.45 * away * away, 0.0);
    return glow(at, 0.81 * point(), select(accent, soft, pt.z > 1.5) * 0.9 * mix(0.68, 1.4, pt.w) * ramp(0.0, 0.35, e) * pow(1.0 - x, 1.3) * thinly(e, 1.8));
  }
  let outer = (j % 2u) == 0u;
  let ang = f32(j) * 2.3999632 + e * select(0.25, -0.2, outer);
  let d = basis[0] * cos(ang) + basis[1] * sin(ang) + basis[2] * (r.y - 0.5) * 0.15;
  let at = thrown(o.at, norm(d) * o.wide * select(0.88, 1.32, outer), e, 1.55, 0.85);
  return glow(at, 0.058, select(accent, soft, outer) * 1.35 * ramp(0.0, 0.25, e) * pow(1.0 - x, 1.45) * thinly(e, 1.8));
}
/// A burst that comes together as the year, holds for a breath and falls.
fn year(o: Orb, i: u32) -> Spark {
  let e = since(o);
  let j = i % 3000u; let ghost = i / 3000u; let r = rnd4(j + o.n * 977u, 680u);
  let life = 6.6 + 1.2 * r.w; let age = e - 0.05 * f32(ghost);
  if (age < 0.0 || e > life) { return none(); }
  let s = shape(YEAR, j % 2048u);
  let there = o.at + (vec3f(s.x, s.y, 0.0) * 118.0 + (r.xyz - 0.5) * select(3.9, 0.7, S.wash.y > 0.0)) * point();
  let out_ = o.at + norm(ball(j, 3000u) + (r.xyz - 0.5) * 0.3) * 116.0 * point() * (1.0 - exp(-age * 2.0));
  let come = ramp(0.35, 1.7, age + 0.35 * r.x);
  let fall = max(age - 4.2 - 0.9 * r.y, 0.0);
  let p = mix(out_, there, come) - vec3f((r.z - 0.5) * 1.0 * fall, 1.1 * fall * fall, 0.0);
  let c = mix(mix(tone(0u), vec3f(1.0), 0.15), mix(GOLD, vec3f(1.0), 0.2), s.w);
  let glint = 0.75 + 0.6 * pow(0.5 + 0.5 * sin(T * 4.0 + r.x * 60.0), 6.0);
  // (In characters and big pixels it is only a few of them high: thin and without a haze, or its digits close.)
  if (S.wash.y > 0.0 && ghost == 1u) { return none(); }
  return glow(p, select(0.88, 0.35, S.wash.y > 0.0) * point(), c * 0.46 * glint * thinly(age, 3.0) * (1.0 - ramp(life - 2.0, life, e)) * select(1.0, 0.4, ghost == 1u));
}

fn spark(i: u32) -> Spark {
  if (i < FANS_AT) { return aside(shell(orb(i % 6u), i / 6u, FANS_AT / 6u)); }
  if (i < HALOS_AT) { let j = i - FANS_AT; return aside(comet(orb(FAN + j % 6u), j / 6u, (HALOS_AT - FANS_AT) / 6u)); }
  if (i < YEAR_AT) {
    let j = i - HALOS_AT; let o = orb(HALO + j % 2u);
    let s = halo(o, j / 2u, (YEAR_AT - HALOS_AT) / 2u);
    // (The mark burns in the menu's strip, as the year does.)
    if ((o.n / 2u) % PASSAGES == 2u && o.k == HALO) { return s; }
    return aside(s);
  }
  return year(orb(WRITES), i - YEAR_AT);
}
