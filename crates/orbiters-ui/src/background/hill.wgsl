// Lantern Hill: a leaning tree on a hill before a low moon, a paper lantern swinging from it, petals in the wind. The
// grass bows away from the pointer, and the pointer's side is where the wind comes from. Orbiters' own.
fn segment(p: vec2f, a: vec2f, b: vec2f, ra: f32, rb: f32) -> f32 {
  let ab = b - a;
  let h = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
  return length(p - a - ab * h) - mix(ra, rb, h);
}

fn ground(x: f32) -> f32 {
  let k = x - 0.5 * u.hand.w;
  return 0.80 + 0.17 * k * k + 0.012 * sin(k * 7.0) + 0.006 * sin(k * 19.0 + 2.0);
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let p = place(in);
  let t = u.view.z;
  let px = pixel();
  let mid = 0.5 * u.hand.w;
  let gust = 0.55 + 0.45 * sin(t * 0.37) * sin(t * 0.23 + 1.0);
  // From the left, unless the pointer is at the right.
  let blow = gust * mix(1.0, -1.0, smoothstep(-0.15, 0.15, u.lean.x) * u.hand.z);

  var col = mix(u.a.rgb, mix(u.a.rgb, u.b.rgb, 0.42), smoothstep(0.1, 0.95, p.y + 0.08 * fbm(vec2f(p.x * 1.5 - t * 0.02, p.y * 5.0))));
  col = mix(col, u.c.rgb, 0.65 * (star(p, 10.0, 0.45) + star(p + 5.0, 19.0, 0.25)) * smoothstep(0.75, 0.2, p.y));

  let m = (p - vec2f(mid + 0.10, 0.55) - u.lean.xy * 0.018) / 0.30;
  let disc = length(m);
  let seas = smoothstep(0.45, 0.66, fbm(m * 1.9 + 7.0));
  let face = 0.82 * mix(u.c.rgb, mix(u.b.rgb, u.c.rgb, 0.45), seas * 0.75);
  col += u.b.rgb * 0.22 * exp(-3.0 * max(disc - 1.0, 0.0));
  col = mix(col, face, smoothstep(1.0, 1.0 - 4.0 * px, disc));
  // A veil of cloud across it.
  let cloud = smoothstep(0.55, 0.8, fbm(vec2f(p.x * 2.0 - t * 0.03, p.y * 9.0)));
  col = mix(col, mix(u.a.rgb, u.b.rgb, 0.5), cloud * 0.45 * smoothstep(0.35, 0.6, p.y));

  // The tree: a bent trunk, four boughs, and crowns of leaves that shiver.
  let foot = vec2f(mid - 0.05, ground(mid - 0.05) + 0.01);
  let sway = vec2f(0.006 * blow * sin(t * 1.3), 0.0);
  let k1 = foot + vec2f(0.035, -0.16) + sway * 0.4;
  let k2 = foot + vec2f(-0.01, -0.30) + sway;
  let bough = foot + vec2f(0.20, -0.335) + sway * 1.6;
  let left = foot + vec2f(-0.15, -0.36) + sway * 1.4;
  let top = foot + vec2f(0.05, -0.43) + sway * 1.8;
  var tree = segment(p, foot, k1, 0.020, 0.013);
  tree = min(tree, segment(p, k1, k2, 0.013, 0.009));
  tree = min(tree, segment(p, k1 + vec2f(-0.012, -0.05), bough, 0.008, 0.003));
  tree = min(tree, segment(p, k2, left, 0.007, 0.003));
  tree = min(tree, segment(p, k2, top, 0.007, 0.003));
  let shiver = 0.05 * (noise(p * 34.0 + vec2f(-t * blow * 1.1, 0.0)) - 0.35);
  let e = vec2f(1.0, 1.9);
  var crown = min(length((p - left - vec2f(-0.01, -0.01)) * e) - 0.075, length((p - top) * e) - 0.085);
  crown = min(crown, length((p - bough - vec2f(-0.02, -0.02)) * e) - 0.062);
  tree = min(tree, crown + shiver);

  // The grass: blades along the ridge that lie down with the wind and away from the pointer.
  let away = (p.x - u.hand.x) / 0.12;
  let push = u.hand.z * away * exp(-away * away) * smoothstep(0.35, 0.0, abs(u.hand.y - ground(u.hand.x)));
  let tall = 0.034 * (0.35 + 0.65 * noise(vec2f(p.x * 6.0, 3.0)));
  let up = clamp((ground(p.x) - p.y) / max(tall, 1e-3), 0.0, 1.0);
  let bend = (0.010 * blow * (0.6 + 0.4 * sin(t * 2.1 - p.x * 14.0)) + 0.030 * push) * up * up;
  let blade = (p.x - bend) * 150.0;
  let height = tall * (0.3 + 0.7 * hash1(vec2f(blade, 2.0)));
  let grass = (ground(p.x) - height * (1.0 - 1.6 * abs(fract(blade) - 0.5))) - p.y;
  let dark = u.a.rgb * 0.55;
  let shape = min(tree, grass);
  col = mix(col, dark, smoothstep(px, -px, shape));
  // The ridge catches the moon.
  let rim = smoothstep(0.012, 0.0, abs(p.y - ground(p.x))) * smoothstep(0.45, 0.0, abs(p.x - mid - 0.1));
  col += u.b.rgb * 0.22 * rim;

  // The lantern.
  let hang = bough + vec2f(-0.015, 0.0);
  let angle = 0.22 * blow * sin(t * 1.15) + 0.10 * blow;
  let l = turn(p - hang, angle);
  let string = max(abs(l.x) - 0.0012, max(-l.y, l.y - 0.055));
  col = mix(col, dark, smoothstep(px, -px, string));
  let body = length(vec2f(l.x, (l.y - 0.082) * 0.86)) - 0.024;
  let flame = 0.86 + 0.14 * noise(vec2f(t * 3.0, 1.0));
  let ribs = 0.93 + 0.07 * cos((l.y - 0.082) * 520.0);
  let warm = mix(u.c.rgb, vec3f(1.0), 0.35);
  col = mix(col, warm, 0.62 * flame * exp(-max(body, 0.0) * 22.0));
  col = mix(col, warm * flame * ribs, smoothstep(px, -px, body));

  // Petals, near and far.
  for (var i = 0; i < 2; i++) {
    let k = f32(i);
    let side = 7.0 + 4.0 * k;
    // (They drift one way whatever the wind: one that turns would throw them across the window.)
    let q = (p + vec2f(-t * (0.055 - 0.015 * k) + 0.02 * blow, -t * 0.022 + 0.012 * sin(t * 0.8 + p.x * 5.0))) * side;
    let cell = floor(q);
    let r = hash2(cell + k * 19.0);
    if (r.x < 0.42) {
      let d = turn(q - cell - 0.25 - 0.5 * hash2(cell + 7.0), t * (0.6 + r.y) + r.y * 6.0) * vec2f(1.0, 2.2);
      let petal = smoothstep(0.10, 0.06, length(d));
      col = mix(col, mix(u.b.rgb, u.c.rgb, 0.35 + 0.5 * r.y), petal * (0.85 - 0.3 * k));
    }
  }
  return vec4f(mix(u.a.rgb, clamp(col, vec3f(0.0), vec3f(1.0)), u.view.w), 1.0);
}
