// Dotted Nebula: gas printed in round dots, bigger where it is denser, in three depths. The pointer lights the gas round
// it; a press sends a ring through it and leaves a star that fades. Orbiters' own.
fn gas(p: vec2f, t: f32) -> f32 {
  let warp = vec2f(fbm(p * 1.4 + vec2f(t * 0.020, 0.0)), fbm(p * 1.4 + vec2f(5.2, -t * 0.016)));
  let body = fbm(p * 1.9 + 1.7 * warp + vec2f(0.0, t * 0.012));
  return smoothstep(0.40, 0.86, body + 0.12 * (warp.x - 0.5));
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let t = u.view.z;
  let at = place(in);
  let p = at - u.lean.xy * 0.02;
  let side = 92.0;
  let cell = floor(p * side);
  let middle = (cell + 0.5) / side;
  let inside = (p * side - cell - 0.5);

  var dense = gas(middle, t);
  // The pointer lights what gas there is, and a little where there is none.
  let near = length(middle - u.hand.xy);
  dense = dense * (0.72 + 0.75 * u.hand.z * exp(-near * near * 22.0)) + 0.14 * u.hand.z * exp(-near * near * 46.0);
  // Presses: a ring that widens and thins, and the star it leaves.
  var born = 0.0;
  for (var i = 0; i < 16; i++) {
    let touch = u.touches[i];
    if (touch.z < 0.0 || touch.w < 1.0) {
      continue;
    }
    let far = length(middle - touch.xy);
    let front = 0.42 * (1.0 - exp(-touch.z * 1.5));
    dense += 0.9 * exp(-touch.z * 1.3) * exp(-pow((far - front) / 0.032, 2.0));
    let d = abs(at - touch.xy);
    let life = smoothstep(0.0, 0.25, touch.z) * smoothstep(9.0, 6.0, touch.z);
    let twinkle = 0.8 + 0.2 * sin(t * 3.0 + f32(i));
    born += life * twinkle * (exp(-dot(d, d) * 26000.0) + 0.55 * exp(-d.x * 420.0 - d.y * 34.0) + 0.55 * exp(-d.y * 420.0 - d.x * 34.0));
  }
  dense = clamp(dense, 0.0, 1.15);

  // Under a style of its own grid (pixels, characters) the gas is laid whole: dots on dots would only beat.
  let whole = u.lean.z > 0.5;
  let size = 0.62 * sqrt(dense);
  let soft = side * pixel();
  let dot_ = select(smoothstep(size + soft * 0.6, size - soft * 0.6, length(inside)) * step(0.05, dense), clamp(dense * 1.1, 0.0, 1.0), whole);
  let faint = select(smoothstep(0.10 + soft * 0.6, 0.10 - soft * 0.6, length(inside)) * 0.22, 0.0, whole);
  var col = u.a.rgb * (0.62 + 0.38 * fbm(p * 1.3 + 8.0));
  col = mix(col, u.b.rgb, faint);
  let hue = mix(mix(u.a.rgb, u.b.rgb, 0.85), u.c.rgb, smoothstep(0.25, 0.85, dense));
  col = mix(col, hue, dot_);

  // Stars at two depths, moving more with the pointer the nearer they are.
  let light = mix(u.c.rgb, vec3f(1.0), 0.35);
  col = mix(col, light, clamp(0.75 * star(at - u.lean.xy * 0.035, 9.0, 0.6) + 0.95 * star(at - u.lean.xy * 0.07 + 4.0, 5.0, 0.5), 0.0, 1.0));
  col = mix(col, light, clamp(born, 0.0, 1.0));
  return vec4f(mix(u.a.rgb, col, u.view.w), 1.0);
}
