// Shedding Moon: a moon whose far side the wind takes grain by grain. The pointer turns the wind. Orbiters' own.
fn relief(q: vec2f) -> f32 {
  return fbm(q * 3.1 + 4.0) * 0.7 + fbm(q * 9.0) * 0.3;
}

// The moon's light at `q` (its radius 1), and whether it is there.
fn moon(q: vec2f) -> vec2f {
  let r = dot(q, q);
  if (r >= 1.0) {
    return vec2f(0.0);
  }
  let n = vec3f(q, sqrt(1.0 - r));
  let ground = relief(q * (1.0 + 0.25 * r));
  let lit = clamp(dot(n, normalize(vec3f(-0.62, -0.38, 0.68))), 0.0, 1.0);
  let seas = smoothstep(0.42, 0.62, ground);
  return vec2f(lit * mix(1.0, 0.5, seas) * (0.82 + 0.36 * ground), 1.0);
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let p = place(in);
  let t = u.view.z;
  let radius = 0.31;
  let center = vec2f(0.5 * u.hand.w - 0.08, 0.5) + u.lean.xy * vec2f(0.02);
  let q = (p - center) / radius;

  // The wind blows to the right and turns a little with the pointer.
  let wind = -0.16 + 0.9 * u.lean.y * u.hand.z;
  let w = turn(q, -wind);
  // How far down the wind: nothing is taken before the edge, which breathes.
  let edge = -0.12 + 0.16 * (noise(vec2f(w.y * 2.4, t * 0.13)) - 0.5) + 0.05 * sin(t * 0.21);
  let far = max(w.x - edge, 0.0);

  var light = moon(q);
  var solid = light.y * smoothstep(0.24, 0.0, far - 0.10 * hash1(floor(w * vec2f(26.0, 64.0))));

  // What was taken, looked for up the wind: three depths of grains, each slower and rounder than the one before.
  var dust = 0.0;
  if (far > 0.0 && far < 2.9 && abs(w.y) < 1.7) {
    for (var i = 0; i < 3; i++) {
      let k = f32(i);
      let swirl = vec2f(noise(w * 1.7 + vec2f(-t * 0.22, k * 9.0)), noise(w * 1.7 + vec2f(-t * 0.22, 40.0 + k * 9.0))) - 0.5;
      let upwind = w - vec2f(far * (0.62 + 0.12 * k), 0.0) + swirl * vec2f(0.35, 0.95) * min(far * 0.75, 1.0);
      let source = moon(turn(upwind, wind));
      let fine = 58.0 - 13.0 * k;
      let grid = vec2f(w.x - t * (0.10 - 0.02 * k), w.y) * vec2f(fine * 0.5, fine) + swirl * 5.0;
      let cell = floor(grid);
      let keep = 0.85 * exp(-far * (1.25 - 0.18 * k)) * source.y;
      let inside = grid - cell - 0.5;
      let grain = smoothstep(0.5, 0.28, max(abs(inside.x) * 0.9, abs(inside.y)));
      dust = max(dust, step(hash1(cell + k * 53.0), keep) * grain * (0.35 + 0.65 * source.x));
    }
  }

  let sky = star(p, 9.0, 0.5) + star(p + 3.0, 17.0, 0.3);
  let halo = exp(-2.6 * max(length(q) - 1.0, 0.0)) * smoothstep(1.4, -1.0, q.x);
  var col = u.a.rgb * (0.75 + 0.25 * (1.0 - in.uv.y)) + u.b.rgb * 0.16 * halo;
  col = mix(col, u.c.rgb, clamp(sky * 0.7, 0.0, 1.0) * (1.0 - light.y));
  let stone = mix(mix(u.a.rgb, u.b.rgb, smoothstep(0.02, 0.45, light.x)), u.c.rgb, smoothstep(0.35, 0.85, light.x));
  col = mix(col, stone, solid * smoothstep(1.0, 1.0 - 3.0 * pixel() / radius, length(q)));
  col = mix(col, mix(u.b.rgb, u.c.rgb, dust), dust * (1.0 - solid));
  return vec4f(mix(u.a.rgb, col, u.view.w), 1.0);
}
