// Works out every spark, puff and lamp of this moment, once for both eyes. Sparks that are not there are left out.

struct Packed { a: vec4f, b: vec3f, m: u32, c: vec4f };
struct SoftPacked { a: vec4f, c: vec4f, m: vec4f };
@group(1) @binding(0) var<storage, read_write> OUT: array<Packed>;
@group(1) @binding(1) var<storage, read_write> SOFT: array<SoftPacked>;
@group(1) @binding(2) var<storage, read_write> LAMPS_OUT: array<Lamp>;
@group(1) @binding(3) var<storage, read_write> ARGS: array<atomic<u32>, 8>;
@group(1) @binding(4) var PICTURE: texture_2d<f32>;
/// What orb `k`'s tile shows at a place of it, -1 to 1 (y up).
fn shown_by(k: u32, q: vec2f) -> vec3f {
  let uv = TILES[k].uv;
  let size = vec2f(textureDimensions(PICTURE));
  return textureLoad(PICTURE, vec2i((uv.xy + vec2f(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5) * uv.zw) * size), 0).rgb;
}

/// The light that falls on a place, from every lamp: for smoke that is lit from inside.
fn lit(p: vec3f) -> vec3f {
  var sum = vec3f(0.0);
  for (var k = 0u; k < orbs(); k++) {
    let l = LAMPS_OUT[k];
    let d = l.at - p;
    sum += l.color / (l.reach * l.reach + dot(d, d));
  }
  return sum;
}

//VARIANT//

/// A closing stays round the user: whatever is farther than 77 centimetres is drawn in, none beyond 98, and none nearer than 32, each in the
/// direction it has and as large as it looks. What it returns: how much nearer (below 1) or farther it is.
fn within(p: vec3f) -> f32 {
  if (THANKS) {
    // Never behind the plane of the text, never more than a metre away beside it, and not nearer than 36 centimetres.
    let d = p - S.eye;
    let far = max(length(d), 1e-3);
    let c = dot(d, S.ahead) / far;
    let most = select(20.0, mix(20.0, min(20.0 / max(c, 0.5), 22.0), ramp(0.8, 0.88, c)), c > 0.8);
    return clamp(far, 7.2, most) / far;
  }
  if (!CLOSING) { return 1.0; }
  let d = max(distance(p, S.eye), 1e-3);
  var to = d;
  if (d > 15.4) { to = 15.4 + 4.2 * (1.0 - exp((15.4 - d) / 4.2)); }
  if (d < 8.4) { to = 6.4 + 2.0 * exp((d - 8.4) / 2.0); }
  return to / d;
}
fn keep(s: Spark, i: u32) {
  let there = s.size > 0.0 && any(s.color != vec3f(0.0));
  if (!there && !SOLID) { return; }
  var at = i;
  if (SOLID) { atomicMax(&ARGS[1], i + 1u); } else { at = atomicAdd(&ARGS[1], 1u); }
  let turn = u32(fract(s.turn / TAU) * 16383.0) & 16383u;
  let thin = u32(clamp(s.thin, 0.0, 1.0) * 1023.0);
  let by = within(s.at);
  let put = S.eye + (s.at - S.eye) * by;
  let end = s.at + s.tail;
  var tail = S.eye + (end - S.eye) * within(end) - put;
  if (THANKS && s.shape == 9u) { tail = s.tail; }
  OUT[at] = Packed(vec4f(put, select(0.0, s.size * by, there)), tail, (s.shape & 255u) | (turn << 8u) | (thin << 22u), vec4f(max(s.color, vec3f(0.0)), s.cover));
}

@compute @workgroup_size(1) fn work_lamps() {
  T = S.t;
  for (var k = 0u; k < orbs(); k++) { LAMPS_OUT[k] = lamp(orb(k)); }
  // Nothing is drawn yet: four corners each, as many as are counted.
  atomicStore(&ARGS[0], 4u); atomicStore(&ARGS[1], 0u); atomicStore(&ARGS[2], 0u); atomicStore(&ARGS[3], 0u);
}
@compute @workgroup_size(64) fn work_sparks(@builtin(global_invocation_id) id: vec3u) {
  T = S.t;
  let i = id.x + id.y * 4096u;
  if (i >= S.count) { return; }
  let c = orbs();
  let heads = c * 2u;
  let trails = heads + c * TRAIL;
  let dusts = trails + c * DUST;
  var s: Spark;
  if (i < heads) { s = head(orb(i % c), i / c); }
  else if (i < trails) { let q = i - heads; s = trail(orb(q % c), q / c, TRAIL); }
  else if (i < dusts) { let q = i - trails; s = dust(orb(q % c), q / c, DUST); }
  else if (!THANKS) { s = spark(i - dusts); }
  keep(s, i);
}
// A message's own two are programs of their own: a compiler needs much longer for one large program than for three that are made side by side.
@compute @workgroup_size(64) fn work_text(@builtin(global_invocation_id) id: vec3u) {
  T = S.t;
  let i = id.x + id.y * 4096u;
  if (i >= SPARKS) { return; }
  keep(spark(i), i + orbs() * (2u + TRAIL));
}
@compute @workgroup_size(64) fn work_extra(@builtin(global_invocation_id) id: vec3u) {
  T = S.t;
  let i = id.x + id.y * 4096u;
  if (i >= EXTRA) { return; }
  keep(extra(i), i + orbs() * (2u + TRAIL) + SPARKS);
}
@compute @workgroup_size(16) fn work_puffs(@builtin(global_invocation_id) id: vec3u) {
  T = S.t;
  if (id.x >= S.puffs) { return; }
  var p: Puff;
  if (id.x < orbs()) { p = flash(orb(id.x)); } else { p = puff(id.x - orbs()); }
  let by = within(p.at);
  SOFT[id.x] = SoftPacked(vec4f(S.eye + (p.at - S.eye) * by, p.size * by), vec4f(max(p.color, vec3f(0.0)), p.cover), vec4f(p.torn, p.turn, 0.0, 0.0));
}
