// The pieces of letters (`words.wgsl`), and the dark breath behind the text. Goes into `draw.wgsl` for a thanks message.

/// How far from a letter's edge, centimetres, below 0 outside; x of the word, y of the lines; z, w how much of a breath each has there.
fn letters_at(p: vec2f) -> vec4f {
  let t = textureSampleLevel(LETTERS, EVENLY, vec2f(p.x, -p.y) / SHEET + 0.5, 0.0);
  return vec4f((t.xy - 0.5) * 2.0 * RANGE, t.zw);
}
fn ink_corner(s: Packed, corner: u32) -> SparkOut {
  var out: SparkOut;
  out.at = nowhere();
  let a = seen(s.a.xyz);
  if (a.z < 0.12 * M) { return out; }
  let id = u32(s.b.x);
  let scale = max(s.b.y, 0.01);
  let amount = f32(s.m >> 22u) / 1023.0;
  let text = id / N;
  let place_ = TEXT[8u + id * 5u];
  let own = TEXT[8u + id * 5u + 1u].w;
  // Centimetres of a pixel there, in the letter's own size.
  let fine = a.z / E.per / CM / scale;
  // How far a piece reaches: past its neighbours', and never less than a pixel.
  let even = head_of(text, 0u).z * 0.7;
  let wide = max(even, fine * 0.65);
  let glow_ = max(s.a.w, 0.8 * a.z / E.per) / CM / scale;
  let reach = max(wide * 2.6 * f32(amount > 0.0), glow_ * 3.4 * f32(amount < 1.0));
  let q = vec2f(select(-reach, reach, (corner & 1u) == 1u), select(-reach, reach, corner > 1u));
  let turn = f32((s.m >> 8u) & 16383u) / 16383.0 * TAU;
  let d = turn2(q, turn) * scale * CM;
  let v = seen(s.a.xyz + S.right * d.x + vec3f(0.0, d.y, 0.0));
  if (v.z < 0.1 * M) { return out; }
  out.at = clip(on_picture(v));
  out.q = q;
  out.line = vec2f(wide, glow_);
  let less = min(1.0, s.a.w * E.per / a.z / 0.8);
  out.color = vec4f(s.c.rgb, s.c.a);
  out.shape = INK;
  out.extra = vec2f(amount, less * less * ramp(NEAR, NEAR * 1.45, a.z));
  out.piece = vec4f(place_.xy, own * (even * even) / (wide * wide), fine * select(1.0, -1.0, text == 1u));
  return out;
}
fn ink_piece(v: SparkOut) -> vec4f {
  let c = v.color.rgb;
  let x = v.extra.x;
  let d2 = dot(v.q, v.q);
  var out = vec4f(0.0);
  if (x < 1.0) {
    let d = d2 / (v.line.y * v.line.y);
    let core = exp(-d * 1.5);
    let halo = 0.055 * max(0.0, 1.0 - sqrt(d) / 3.4) / (0.35 + d);
    let light = max(max(c.r, c.g), c.b);
    out += vec4f((c * (core + halo) + vec3f(light) * core * core * 0.28) * (1.0 - x) * v.extra.y, 0.0);
  }
  if (x > 0.0) {
    let e = letters_at(v.piece.xy + v.q);
    let in_ = select(e.x, e.y, v.piece.w < 0.0);
    let on = sat(in_ / abs(v.piece.w) + 0.5);
    let k = exp(-d2 / (2.0 * v.line.x * v.line.x)) * v.piece.z;
    let a = (1.0 - exp(-4.5 * k * x)) * on;
    out = vec4f(c * a + out.rgb * (1.0 - a), a * v.color.a);
  }
  return out;
}

struct BreathOut { @builtin(position) at: vec4f, @location(0) p: vec2f, @location(1) @interpolate(flat) much: vec2f, @location(2) @interpolate(flat) close: vec2f };
@vertex fn vs_breath(@builtin(vertex_index) corner: u32) -> BreathOut {
  T = S.t;
  let p = vec2f(select(-0.5, 0.5, (corner & 1u) == 1u), select(-0.5, 0.5, corner > 1u)) * SHEET;
  let v = seen(sheet(vec3f(p, 0.0)));
  if (v.z < 0.05 * M) { return BreathOut(nowhere(), p, vec2f(0.0), vec2f(0.0)); }
  let c = clip(on_picture(v));
  return BreathOut(vec4f(c.xy * v.z, 0.0, v.z), p, clamp(breath(), vec2f(0.0), vec2f(1.0)), clamp(close_by(), vec2f(0.0), vec2f(1.0)));
}
@fragment fn fs_breath(v: BreathOut) -> @location(0) vec4f {
  // Wide and soft, and closer to the letters darker: what is read stands out from a bright sky, too.
  let e = letters_at(v.p);
  let b = (1.0 - (1.0 - e.zw) * (1.0 - e.zw)) * v.much;
  let near = ramp(-RANGE, -0.3 * RANGE, e.x) * v.close.x + ramp(-RANGE, -0.3 * RANGE, e.y) * v.close.y;
  return vec4f(0.0, 0.0, 0.0, 1.0 - (1.0 - 0.84 * max(b.x, b.y)) * (1.0 - 0.8 * sat(near)));
}
