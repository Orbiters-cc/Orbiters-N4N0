//! name: Paw print blooms
//! says: Playful pastel paw prints open gently along the margins and scatter into twinkling dust
//! orbs: 5
//! every: 12
//! sparks: 15000
//! puffs: 0
//! spill: 0.34

// Frame playful tilted four-toe paw print shells cleanly along the outer left and right thirds.
fn plan(o: Orb) -> Orb {
  var p = o;
  let side = select(-1.0, 1.0, (o.k % 2u) == 0u);
  p.far = mix(42.0, 64.0, o.r.y);
  p.way = toward(side * mix(16.0, 35.0, o.r.x), mix(11.0, 27.0, o.r.z));
  p.at = S.eye + p.way * p.far;
  p.home = vec3f(p.at.x, S.eye.y - p.far * 0.3, p.at.z);
  p.wide = mix(6.0, 9.2, o.r.w);
  return p;
}

fn trail(o: Orb, j: u32, n: u32) -> Spark {
  var s = trail_spark(o, j, n);
  s.color *= 0.35;
  return s;
}

fn flash(o: Orb) -> Puff {
  var f = usual_flash(o);
  f.color *= 0.2;
  return f;
}

fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let e = since(o);
  let r = rnd4(i + o.n * 467u, 531u);
  let life = 6.2;
  if (e < 0.0 || e > life) { return none(); }

  let pt = shape(PAW, q.j);
  let basis = facing(o.at);
  let roll = (o.r.x - 0.5) * 0.65;
  let open = 1.0 - exp(-e * 2.4);
  let x = e / life;

  // Hold the paw silhouette gently for 2 s, then scatter smoothly into twinkling pastel sparks.
  let scatter_t = max(e - 2.0 - 0.45 * r.y, 0.0);
  let turned = turn2(pt.xy, roll);
  let local = basis[0] * turned.x + basis[1] * turned.y + basis[2] * ((r.z - 0.5) * 0.14);
  let base_p = o.at + local * (o.wide * 0.72 * (0.2 + 0.8 * open));
  let scatter_v = norm(local + (r.yzw - 0.5) * 0.7) * o.wide * mix(0.35, 0.75, r.w);
  let pos = select(base_p, thrown(base_p, scatter_v, scatter_t, 1.85, 0.65), scatter_t > 0.0);

  let pad_c = tone(0u);
  let toe_c = tone(1u);
  let gold_c = mix(GOLD, tone(2u), 0.38);
  var pcol = pad_c;
  if (pt.z > 0.5 && pt.z < 2.5) { pcol = toe_c; }
  else if (pt.z >= 2.5) { pcol = gold_c; }
  let rim_c = mix(pcol, vec3f(1.0), 0.3 * pt.w);
  let edge = mix(0.75, 1.5, pt.w);
  let tw = mix(1.0, 0.45 + 1.15 * step(0.58, fract(e * 3.5 + r.w * 15.0)), ramp(0.45, 0.75, x));
  let fade = ramp(0.0, 0.3, e) * pow(1.0 - x, 1.4) * thinly(e, 1.8);
  return glow(pos, mix(0.048, 0.068, pt.w), rim_c * edge * 1.1 * fade * tw);
}
