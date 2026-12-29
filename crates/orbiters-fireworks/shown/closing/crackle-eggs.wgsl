//! name: Crackle dragon eggs
//! says: Zigzagging orbs pause in dim ember spheres before erupting into staggered micro-pops
//! secs: 3
//! pace: 1.83
//! sparks: 36000
//! puffs: 44
//! spill: 0.4

// Erratic jittery zigzag climb gives each rising orb a playful electric fizz.
fn fly(o: Orb, x: f32) -> vec3f {
  let base = bow(o, x);
  let env = sin(x * PI);
  let zig = sin(x * 34.0 + o.r.x * TAU) * o.far * 0.018 * env;
  let zag = cos(x * 29.0 + o.r.y * TAU) * o.far * 0.014 * env;
  return base + S.right * zig + vec3f(0.0, zag, 0.0);
}

// Subdued initial flash so the quiet dark pause before the crackle feels suspenseful.
fn flash(o: Orb) -> Puff {
  var f = usual_flash(o);
  f.color *= 0.3;
  return f;
}

fn spark(i: u32) -> Spark {
  let q = share(i);
  let o = orb(q.k);
  let e = since(o);
  let r = rnd4(i, 161u);
  if (e < 0.0 || e > 2.9) { return none(); }

  // Divide sparks into ~42 "dragon egg" pods per orb that drift out dim, pause, then pop independently.
  let pods = 42u;
  let pod = q.j % pods;
  let sub = q.j / pods;
  let rp = rnd4(pod + o.k * 617u, 162u);
  let dir = norm(ball(pod, pods) + (rp.xyz - 0.5) * 0.4);
  let pod_v = dir * o.wide * mix(0.85, 1.45, rp.w);
  // Staggered pop delay (0.55 to 1.45 s) turns each burst into a 3D cloud of rippling micro-crackles.
  let pop_t = 0.55 + 0.9 * fract(rp.x * 3.7 + o.r.z * 0.5);

  if (e < pop_t) {
    // Glowing ruby-amber dragon eggs drift outward with faint wispy ember trails during the quiet suspense beat.
    if (sub > 2u) { return none(); }
    let pos = thrown(o.at, pod_v, e, 1.65, 1.45);
    let vel = speed(pod_v, e, 1.65, 1.45);
    let dim_pulse = 0.6 + 0.55 * ramp(pop_t - 0.18, pop_t, e);
    let col = mix(EMBER * 1.5, o.color * 1.3, 0.4) * dim_pulse * ramp(0.0, 0.06, e);
    if (sub == 0u) {
      return glow(pos, o.far * 0.0034 * (0.85 + 0.35 * dim_pulse), col * 1.4);
    }
    return streak(pos, -vel * 0.045, o.far * 0.0018, col * 0.75);
  }

  let e2 = e - pop_t;
  let life2 = 0.34 + 0.28 * r.x;
  if (e2 > life2) { return none(); }

  let origin = thrown(o.at, pod_v, pop_t, 1.65, 1.45);
  let vel_base = speed(pod_v, pop_t, 1.65, 1.45);
  // Sharp 8-spoke starburst crackle pattern per egg pod for electric geometric pop!
  let micro_dir = norm(ball(sub, 40u) + (r.yzw - 0.5) * 0.35);
  let micro_v = vel_base * 0.22 + micro_dir * o.wide * mix(0.32, 0.72, r.y);
  let pos = thrown(origin, micro_v, e2, 2.9, 1.6);
  let vel = speed(micro_v, e2, 2.9, 1.6);
  let x = e2 / life2;

  // Crisp titanium-white crackle flash with sizzling gold-and-cyan electric scatter.
  if (sub == 0u) {
    let snap = hump(0.0, 0.02, 0.06, 0.18, e2);
    return thing(GLINT, origin, o.far * 0.0058 * snap, mix(vec3f(1.0, 0.98, 0.94), o.color, 0.2) * 4.5 * snap, r.z * TAU, 1.0, 0.0);
  }
  let crack_c = select(GOLD, vec3f(0.65, 0.92, 1.0), (pod % 3u) == 0u);
  let col = mix(vec3f(1.0, 0.96, 0.88), mix(crack_c, o.color, 0.35), ramp(0.08, 0.65, x)) * 3.1 * pow(1.0 - x, 1.15);
  return streak(pos, -vel * 0.042, o.far * 0.0024 * (1.0 - 0.4 * x), col);
}

fn puff(i: u32) -> Puff {
  let q = share_puffs(i);
  let o = orb(q.k);
  let e = since(o);
  if (e < 0.55 || e > 2.4) { return no_puff(); }
  let r = rnd4(i, 164u);
  let at = o.at + any_way(i, 165u) * o.wide * (0.4 + 0.25 * e);
  let on = ramp(0.55, 1.0, e) * exp(-(e - 0.55) * 1.35);
  return smoke(at, o.wide * 0.36, (lit(at) * 0.02 + SILVER * 0.03) * on, 0.045 * on, r.x * TAU);
}
