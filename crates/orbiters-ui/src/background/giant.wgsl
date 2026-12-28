// Ringed Giant: a banded world and its rings, with one small moon going round. The pointer tips the rings. Orbiters' own.
const TILT_MIN: f32 = 0.16;

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let p = place(in);
  let t = u.view.z;
  let px = pixel();
  let radius = 0.27;
  let center = vec2f(0.5 * u.hand.w, 0.5) + u.lean.xy * -0.02;
  let q = turn(p - center, 0.36 + 0.10 * u.lean.x * u.hand.z) / radius;
  let open = max(0.30 + 0.05 * sin(t * 0.11) + 0.22 * u.lean.y * u.hand.z, TILT_MIN);
  let sun = normalize(vec3f(-0.72, -0.34, 0.60));

  var col = u.a.rgb * (0.7 + 0.3 * fbm(p * 2.0 + 3.0));
  col = mix(col, u.c.rgb, 0.8 * (star(p, 8.0, 0.55) + star(p + 9.0, 18.0, 0.35)));

  // The world.
  let r2 = dot(q, q);
  if (r2 < 1.0) {
    let n = vec3f(q, sqrt(1.0 - r2));
    // Its latitude, seen from as far above as the rings are.
    let lat = n.y * sqrt(1.0 - open * open) + n.z * open * 0.9;
    let lon = atan2(n.x, n.z) + t * 0.05;
    let stir = 0.07 * (fbm(vec2f(lon * 2.2, lat * 9.0)) - 0.5) + 0.02 * sin(lon * 5.0 + lat * 30.0);
    let band = 0.5 + 0.5 * sin((lat + stir) * 17.0) * (0.55 + 0.45 * sin((lat + stir) * 6.1 + 1.0));
    let lit = pow(clamp(dot(n, sun) * 0.92 + 0.10, 0.0, 1.0), 0.8);
    // The rings' shadow lies across it.
    let shade = smoothstep(0.035, 0.0, abs(lat - 0.16 - 0.10 * n.x) - 0.045);
    let skin = mix(u.b.rgb, u.c.rgb, band);
    let world = mix(u.a.rgb * 0.45, skin, lit * (1.0 - 0.55 * shade));
    let rim = pow(1.0 - n.z, 3.0) * clamp(dot(n, sun) + 0.35, 0.0, 1.0);
    col = mix(col, world + u.b.rgb * 0.35 * rim, smoothstep(1.0, 1.0 - 3.0 * px / radius, sqrt(r2)));
  }

  // The rings: in front of the world where they come toward us, behind it above.
  let ring = vec2f(q.x, q.y / open);
  let d = length(ring);
  if (d > 1.22 && d < 2.34 && (q.y > 0.0 || r2 > 1.0)) {
    let grooves = 0.55 + 0.45 * noise(vec2f(d * 46.0, 2.0));
    let gap = 1.0 - smoothstep(0.035, 0.02, abs(d - 1.93));
    let ends = smoothstep(1.22, 1.30, d) * smoothstep(2.34, 2.27, d);
    let knots = 0.88 + 0.12 * noise(vec2f(atan2(ring.y, ring.x) * 22.0 - t * 0.6, d * 20.0));
    // The world's shadow on them, away from the sun.
    let behind = dot(ring, normalize(-sun.xy));
    let across = abs(dot(ring, normalize(vec2f(-sun.y, sun.x))));
    let dark = smoothstep(0.0, 0.3, behind) * smoothstep(1.02, 0.90, across);
    let bright = grooves * knots * (1.0 - 0.85 * dark);
    col = mix(col, mix(u.a.rgb, mix(u.b.rgb, u.c.rgb, 0.25 + 0.6 * grooves), bright), gap * ends * (0.45 + 0.5 * grooves));
  }

  // Its moon.
  let way = t * 0.12 + 0.7;
  let at = vec2f(cos(way) * 2.75, sin(way) * 2.75 * open);
  let s = (q - at) / 0.085;
  if (dot(s, s) < 1.0 && (at.y > 0.0 || r2 > 1.0)) {
    let n = vec3f(s, sqrt(1.0 - dot(s, s)));
    col = mix(u.a.rgb * 0.5, u.c.rgb, clamp(dot(n, sun) + 0.08, 0.0, 1.0));
  }
  return vec4f(mix(u.a.rgb, clamp(col, vec3f(0.0), vec3f(1.0)), u.view.w), 1.0);
}
