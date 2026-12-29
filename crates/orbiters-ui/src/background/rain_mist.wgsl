// The picture far out of focus, very small: what is seen through misted glass.
@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let uv = vec2f(in.uv.x, 1.0 - in.uv.y);
  var sum = vec3f(0.0);
  var fire = 0.0;
  var all = 0.0;
  // Twenty places on a sunflower's spiral.
  for (var i = 0; i < 20; i++) {
    let k = f32(i) + 0.5;
    let r = sqrt(k / 20.0);
    let a = k * 2.39996323;
    let w = 1.0 - 0.6 * r * r;
    let at = uv + 0.045 * r * vec2f(cos(a) / u.view.z, sin(a));
    let f = fired(at);
    // (Light that is blurred this far would be gone: a pane glows with it.)
    sum += w * seen(at) * (1.0 + 2.5 * f);
    fire += w * f;
    all += w;
  }
  if (u.cell.w > 0.5) {
    return vec4f(sum / all, fire / all);
  }
  return vec4f(sum / all, 1.0);
}
