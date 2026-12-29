//! name: Paw print parade
//! says: Bouncy orbs burst into tilted pastel paw prints that hold a beat and scatter in confetti
//! secs: 3
//! pace: 1.83
//! sparks: 34000
//! puffs: 44
//! spill: 0.4

// Space paw print bursts nicely across elevation tiers around the viewer so each pastel paw silhouette stands out clearly.
fn plan(o: Orb) -> Orb {
  var p = o;
  let rank = (f32(o.k) + 0.5) / max(f32(orbs()), 1.0);
  let az = mix(-92.0, 92.0, fract(rank * 1.0 + o.r.x * 0.05));
  let el = mix(-4.0, 28.0, fract(f32(o.k) * 0.618034 + o.r.y * 0.15));
  p.way = toward(az, el);
  p.far = mix(10.0, 15.6, fract(f32(o.k) * 0.4397 + o.r.z * 0.25));
  p.at = S.eye + p.way * p.far;
  p.wide = p.far * mix(0.21, 0.27, o.r.w);
  return p;
}

// Jaunty bouncy arc with a playful hop mid-climb!
fn fly(o: Orb, x: f32) -> vec3f {
  let base = bow(o, x);
  let hop = abs(sin(x * PI * 2.0)) * o.far * 0.038 * sin(x * PI);
  return base + vec3f(0.0, hop, 0.0);
}

fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let e = since(o);
  let r = rnd4(i, 281u);
  let life = 2.4 + 0.65 * r.x;
  if (e < 0.0 || e > life) { return none(); }

  let pt = shape(PAW, q.j);
  let basis = facing(o.at);
  let roll = (o.r.x - 0.5) * 0.72;
  let open = 1.0 - exp(-e * 8.0);
  let x = e / life;

  // Hold the playful paw silhouette crisp for 0.72 s, then scatter outward into joyful twinkling confetti!
  let scatter_t = max(e - 0.72 - 0.18 * r.y, 0.0);
  let turned = turn2(pt.xy, roll);
  let local = basis[0] * turned.x + basis[1] * turned.y + basis[2] * ((r.z - 0.5) * 0.12);
  let base_p = o.at + local * o.wide * 0.62 * (0.18 + 0.82 * open);
  let scatter_v = norm(local + (r.yzw - 0.5) * 0.7) * o.wide * mix(0.6, 1.3, r.w);
  let pos = select(base_p, thrown(base_p, scatter_v, scatter_t, 2.3, 1.55), scatter_t > 0.0);

  // Warm peach pad, pastel mint & gold toes blended gently with tile color.
  let peach = vec3f(1.0, 0.62, 0.52);
  let mint = vec3f(0.42, 0.98, 0.76);
  let warm_gold = vec3f(1.0, 0.86, 0.36);
  var pcol = peach;
  if (pt.z > 0.5 && pt.z < 2.5) { pcol = mint; }
  else if (pt.z >= 2.5) { pcol = warm_gold; }
  pcol = mix(pcol, o.color, 0.28);

  // Crisp warm-gold rim outline makes every toe and pad read unmistakably from near and far.
  let rim_c = mix(pcol, vec3f(1.0, 0.94, 0.78), 0.55 * pt.w);
  let fade = ramp(0.0, 0.06, e) * pow(1.0 - x, 1.05);
  let edge = mix(0.8, 1.85, pt.w);

  if (scatter_t > 0.08 && (q.j % 3u) == 0u) {
    let spin = r.w * TAU + scatter_t * 5.0;
    let thin = 0.25 + 0.75 * abs(sin(scatter_t * 5.0 + r.z * TAU));
    return thing(PAPER, pos, o.far * 0.006, rim_c * 1.5 * fade, spin, thin, 0.35);
  }
  let tw = mix(1.0, 0.5 + 1.15 * step(0.5, fract(e * 10.0 + r.w * 15.0)), ramp(0.45, 0.72, x));
  return glow(pos, o.far * mix(0.0021, 0.003, pt.w) * (1.0 - 0.3 * x), rim_c * edge * 1.6 * fade * tw);
}

fn puff(i: u32) -> Puff {
  let q = share_puffs(i);
  let o = orb(q.k);
  let e = since(o);
  if (e < 0.04 || e > 1.7) { return no_puff(); }
  let on = ramp(0.04, 0.22, e) * exp(-e * 1.7);
  return haze(o.at, o.wide * (0.38 + 0.2 * e), mix(vec3f(1.0, 0.72, 0.58), o.color, 0.4) * 0.11 * on);
}
