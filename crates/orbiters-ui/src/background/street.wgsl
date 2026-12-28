// What the rain runs down in front of when it is a background of its own: a street's lights at night, out of focus.
// Orbiters' own.
@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let p = place(in) - u.lean.xy * 0.02;
  let t = u.view.z;
  var col = mix(u.a.rgb * 0.7, mix(u.a.rgb, u.b.rgb, 0.42), smoothstep(0.15, 0.75, p.y));
  col = mix(col, u.a.rgb * 0.6, smoothstep(0.72, 1.0, p.y));
  for (var i = 0; i < 22; i++) {
    let k = f32(i);
    let r = hash2(vec2f(k, 3.0));
    let depth = hash1(vec2f(k, 8.0));
    // The far ones stand on a line; a few pass by.
    let goes = select(0.0, t * (0.012 + 0.02 * r.y) * select(-1.0, 1.0, i % 2 == 0), i % 5 == 0);
    let x = fract(r.x + goes) * (u.hand.w + 0.3) - 0.15;
    let y = mix(0.60, 0.26 + 0.40 * r.y, depth);
    let size = mix(0.022, 0.085, depth * depth);
    let d = length(p - vec2f(x, y));
    let disc = smoothstep(size, size * 0.84, d) * (0.55 + 0.45 * smoothstep(size * 0.5, size, d));
    let breath = 0.85 + 0.15 * sin(t * (0.3 + r.x) + k);
    let hue = mix(u.b.rgb, u.c.rgb, hash1(vec2f(k, 14.0)));
    col += hue * disc * breath * mix(1.05, 0.55, depth);
    // Its light on the wet street.
    let below = vec2f((p.x - x) / (size * 0.8), (p.y - 0.80) / 0.20);
    col += hue * 0.22 * exp(-dot(below, below) * 1.6) * breath;
  }
  return vec4f(mix(u.a.rgb, clamp(col, vec3f(0.0), vec3f(1.0)), u.view.w), 1.0);
}
