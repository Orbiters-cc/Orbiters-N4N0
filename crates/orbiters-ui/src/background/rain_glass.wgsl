// Rain on a pane: small drops that come and dry, big ones that run in fits and starts and leave a clear way with beads in it,
// and the pointer, which wipes the mist where it goes. A drop is a small lens: what is behind it shows whole, upside down.
@group(0) @binding(3) var mist: texture_2d<f32>;

// Where in the drop we are, from its middle (-1 to 1), and how surely we are in it.
struct Drop {
  at: vec2f,
  there: f32,
}

fn better(a: Drop, b: Drop) -> Drop {
  if (b.there > a.there) {
    return b;
  }
  return a;
}

fn round_drop(d: vec2f, r: f32) -> Drop {
  let q = d / max(r, 1e-5);
  let soft = 1.5 / (u.view.y * max(r, 1e-5));
  var out: Drop;
  out.at = q;
  out.there = smoothstep(1.0, 1.0 - soft, length(q)) * step(1e-4, r);
  return out;
}

// Drops that settle, stay and dry, `side` cells to a height.
fn settled(p: vec2f, t: f32, side: f32, share: f32, seed: f32) -> Drop {
  let q = p * side;
  let cell = floor(q);
  let r = hash2(cell + seed);
  let life = t * (0.035 + 0.05 * r.y) + r.x * 7.0;
  let turn_ = floor(life);
  let age = life - turn_;
  let where_ = hash2(cell + seed + turn_ * 3.0);
  let size = 0.10 + 0.20 * where_.x * where_.x;
  let grown = smoothstep(0.0, 0.06, age) * smoothstep(1.0, 0.75, age) * step(hash1(cell + seed + 9.0 + turn_), share);
  // (A little taller than wide.)
  let d = (q - cell - 0.32 - 0.36 * where_) * vec2f(1.08, 0.94);
  return round_drop(d / side, size * grown / side);
}

// How far down a runner is after `x` turns: it waits, then slides.
fn run(x: f32, seed: f32) -> f32 {
  let i = floor(x);
  let f = x - i;
  let hold = 0.25 + 0.5 * hash1(vec2f(i, seed));
  return i + smoothstep(hold, 1.0, f);
}

@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  let uv = vec2f(in.uv.x, 1.0 - in.uv.y);
  let shape = u.view.z;
  let t = u.view.w;
  let p = vec2f(uv.x * shape, uv.y);

  var drop = settled(p, t, 13.0, 0.55, 3.0);
  drop = better(drop, settled(p + 0.37, t, 27.0, 0.65, 31.0));
  drop = better(drop, settled(p + 0.71, t, 52.0, 0.45, 77.0));

  // The runners: one to a column, two sets of columns.
  var clear = 0.0;
  for (var i = 0; i < 2; i++) {
    let k = f32(i);
    let across = 6.0 + 4.0 * k;
    let x = p.x * across + 0.5 * k;
    let column = floor(x);
    let r = hash2(vec2f(column, 40.0 + k));
    let tall = 1.5;
    // Turns since the start; each brings it a step down the pane.
    let went = run(t * (0.16 + 0.14 * r.x) + r.y * 17.0, column + 100.0 * k) * 0.16;
    let y = (went - floor(went / tall) * tall) - 0.2;
    let pass_ = floor(went / tall);
    let place_ = 0.30 + 0.40 * hash1(vec2f(column + pass_ * 7.0, 60.0 + k));
    let sway = 0.07 * sin(p.y * 19.0 + r.x * 6.0) + 0.05 * sin(p.y * 43.0 + r.y * 6.0);
    let dx = (x - column - place_ - sway) / across;
    let size = (0.0105 - 0.003 * k) * (0.8 + 0.5 * r.y);
    let dy = p.y - y;
    // Rounder in front than behind.
    let stretch = select(1.0, 0.62, dy < 0.0);
    drop = better(drop, round_drop(vec2f(dx, dy * stretch), size));
    // Its way, misting over again behind it, and the beads left on it.
    let behind = clamp(-dy / 0.55, 0.0, 1.0) * step(dy, 0.0);
    if (dy < 0.0 && behind < 1.0) {
      let fresh = 1.0 - behind;
      clear = max(clear, fresh * smoothstep(size * 0.85, size * 0.45, abs(dx)));
      let bead = vec2f(column + pass_ * 5.0, floor(p.y * 46.0));
      let br = hash1(bead + 13.0);
      let by = (bead.y + 0.5) / 46.0;
      if (by < y - size) {
        drop = better(drop, round_drop(vec2f(dx + 0.002 * (br - 0.5), p.y - by), 0.0042 * br * fresh * step(0.35, br)));
      }
    }
  }

  // The pointer's way through the mist.
  for (var i = 0; i < 16; i++) {
    let touch = u.touches[i];
    if (touch.z >= 0.0) {
      let far = length(p - touch.xy);
      clear = max(clear, smoothstep(0.045, 0.018, far) * smoothstep(4.0, 0.5, touch.z));
    }
  }

  let fogged = textureSampleLevel(mist, linear_clamp, uv, 0.0).rgb;
  let grey = dot(fogged, vec3f(0.299, 0.587, 0.114));
  // Mist is paler and greyer than what is behind it.
  let misted = min(mix(fogged, vec3f(grey), 0.18) * 0.92 + 0.02 * u.cover.z, vec3f(u.cover.z));
  var col = misted;
  // Fireworks are bright enough to be seen through the mist.
  let burst = fired(uv);
  var fire = mix(0.45, 0.85, clear) * burst;
  col = mix(col, seen(uv), 0.45 * burst);
  if (clear > 0.0) {
    col = mix(col, seen(uv), 0.85 * clear);
  }
  if (drop.there > 0.0) {
    let r2 = min(dot(drop.at, drop.at), 1.0);
    let lens = drop.at * (0.05 + 0.13 * r2);
    let through = clamp(uv - lens * vec2f(1.0 / shape, 1.0), vec2f(0.0), vec2f(1.0));
    fire = mix(fire, fired(through), drop.there);
    var inside = seen(through);
    // Dark at its upper edge, lit at its lower one, and a glint.
    inside *= 0.72 + 0.40 * smoothstep(-0.9, 0.9, drop.at.y) - 0.35 * smoothstep(0.65, 1.0, r2) * step(drop.at.y, 0.2);
    let glint = smoothstep(0.30, 0.08, length(drop.at - vec2f(-0.34, -0.42)));
    inside = inside + (0.10 + 0.45 * grey) * glint;
    col = mix(col, min(inside, vec3f(max(u.cover.z, fire))), drop.there);
  }
  if (u.cell.w > 0.5) {
    return vec4f(clamp(col, vec3f(0.0), vec3f(1.0)), min(max(fire, 1.6 * textureSampleLevel(mist, linear_clamp, uv, 0.0).a), 1.0));
  }
  return vec4f(clamp(col, vec3f(0.0), vec3f(1.0)), 1.0);
}
