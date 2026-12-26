// The lamps themselves over a finished view (crate::lights_gpu): each one's body and glow, and its lens flare. How much of
// a lamp the eye sees is read from the lamp's own shadow map: it hides behind a thing as its light does. Added as a screen
// does (one more light never makes white whiter), one instance a lamp.

struct Spot {
    at: vec3<f32>,
    reach: f32,
    linear: vec3<f32>,
    power: f32,
    encoded: vec3<f32>,
    flare: f32,
    size: f32,
    shadows: u32,
    moved: u32,
    // Which of the maps is its own.
    map: u32,
}

struct Lights {
    own: f32,
    count: u32,
    splats: u32,
    pad: u32,
    spots: array<Spot, 8>,
}

struct View {
    // World to camera.
    r0: vec4<f32>,
    r1: vec4<f32>,
    r2: vec4<f32>,
    // fx, fy, cx, cy in pixels.
    focal: vec4<f32>,
    // The eye (world).
    eye: vec4<f32>,
    // Width, height.
    size: vec4<f32>,
}

@group(0) @binding(0) var<uniform> lights: Lights;
@group(0) @binding(1) var<uniform> view: View;
@group(0) @binding(2) var<storage, read> maps: array<u32>;

const SHADOW: u32 = 512u;

struct Out {
    @builtin(position) pos: vec4<f32>,
    // The picture's place: y from -1 (top) to 1, x by the same measure.
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) lamp: vec2<f32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
    // One metre at the lamp, a pixel, how much of it is seen, and its flare's strength.
    @location(3) @interpolate(flat) amounts: vec4<f32>,
}

fn signs(v: vec2<f32>) -> vec2<f32> {
    return select(vec2(-1.0), vec2(1.0), v >= vec2(0.0));
}

fn octahedron(d: vec3<f32>) -> vec2<f32> {
    var p = d.xy / max(abs(d.x) + abs(d.y) + abs(d.z), 1e-12);
    if (d.z < 0.0) {
        p = (1.0 - abs(p.yx)) * signs(p);
    }
    return p * 0.5 + 0.5;
}

// How much of lamp `k` the eye sees: a small disc towards it, through the lamp's map.
fn seen(k: u32, at: vec3<f32>) -> f32 {
    let v = view.eye.xyz - at;
    let d = max(length(v), 1e-4);
    let a = v / d;
    let t = normalize(select(vec3(0.0, -a.z, a.y), vec3(a.z, 0.0, -a.x), abs(a.y) < 0.9));
    let b = cross(a, t);
    var n = 0.0;
    for (var i = 0u; i < 64u; i++) {
        let r = 0.02 * sqrt((f32(i) + 0.5) / 64.0);
        let w = f32(i) * 2.399963;
        let p = min(vec2<u32>(octahedron(a + (t * cos(w) + b * sin(w)) * r) * f32(SHADOW)), vec2(SHADOW - 1u));
        let near = maps[(lights.spots[k].map * SHADOW + p.y) * SHADOW + p.x];
        if (near == 0u || 1.0 / bitcast<f32>(near) > d - 0.12) {
            n += 1.0;
        }
    }
    return n / 64.0;
}

@vertex
fn vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) k: u32) -> Out {
    var o: Out;
    let s = lights.spots[k];
    let c = vec3(dot(view.r0.xyz, s.at) + view.r0.w, dot(view.r1.xyz, s.at) + view.r1.w, dot(view.r2.xyz, s.at) + view.r2.w);
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    o.pos = vec4(2.0, 2.0, 0.0, 1.0);
    if (c.z < 0.05) {
        return o;
    }
    let shape = view.size.x / view.size.y;
    let p = (vec2(c.x, c.y) / c.z * view.focal.xy + view.focal.zw + 0.5) / view.size.xy * 2.0 - 1.0;
    let share = seen(k, s.at);
    if (share <= 0.0 || max(abs(p.x), abs(p.y)) > 1.6) {
        return o;
    }
    let edge = clamp((1.15 - max(abs(p.x), abs(p.y))) / 0.3, 0.0, 1.0);
    let strength = clamp(s.power * 0.4 / pow(max(c.z, 0.5), 0.7), 0.15, 1.2) * 1.5 * s.flare * share * edge;
    o.pos = vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.at = (uv * 2.0 - 1.0) * vec2(shape, 1.0);
    o.lamp = p * vec2(shape, 1.0);
    o.color = s.encoded;
    o.amounts = vec4(view.focal.y / c.z * 2.0 / view.size.y, 2.0 / view.size.y, share, strength);
    return o;
}

fn encoded_of(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(c, vec3(0.0031308)), vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
}

@fragment
fn fragment(o: Out) -> @location(0) vec4<f32> {
    let v = o.at - o.lamp;
    let d = length(v);
    let c = o.color;
    // The body and its glow, as wide as they are there (crate::lights::GLOW): what is left of the picture behind them.
    var glow = array<vec3<f32>, 4>(vec3(0.028, 0.98, 0.85), vec3(0.07, 0.35, 0.45), vec3(0.2, 0.10, 0.2), vec3(0.5, 0.035, 0.1));
    var left = vec3(1.0);
    for (var i = 0u; i < 4u; i++) {
        let g = glow[i];
        let x = d / max(g.x * o.amounts.x, 0.6 * o.amounts.y);
        left *= 1.0 - mix(c, vec3(1.0), g.z) * g.y * exp(-0.5 * x * x) * o.amounts.z;
    }
    let k = o.amounts.w;
    if (k > 0.0) {
        let pale = c * 0.45 + 0.55;
        // A bright middle and its halo, the streak across, the star.
        var f = pale * (0.55 * exp(-pow(d / 0.035, 1.2)) + 0.10 * exp(-d / 0.16));
        f += (c * 0.7 + 0.3) * 0.22 * exp(-abs(v.y) / 0.006) * exp(-abs(v.x) / 0.55);
        f += pale * 0.10 * pow(abs(cos(3.0 * atan2(v.y, v.x + 1e-9) + 0.4)), 60.0) * exp(-d / 0.13);
        // The ghosts, through the picture's middle to its other side: where, how wide, how strong; their tints.
        var ghosts = array<vec3<f32>, 5>(vec3(-0.35, 0.05, 0.05), vec3(-0.62, 0.10, 0.030), vec3(0.45, 0.035, 0.05), vec3(-1.05, 0.17, 0.022), vec3(-1.4, 0.07, 0.035));
        var tints = array<vec3<f32>, 5>(vec3(1.0, 0.8, 0.5), vec3(0.6, 1.0, 0.7), vec3(0.7, 0.8, 1.0), vec3(1.0, 0.6, 0.9), vec3(0.6, 0.8, 1.0));
        for (var i = 0u; i < 5u; i++) {
            let g = ghosts[i];
            let e = length(o.at - o.lamp * g.x) / g.y;
            let rim = min(e, 1.0);
            f += (c * 0.7 + 0.3) * tints[i] * g.z * clamp((1.0 - e) / 0.12, 0.0, 1.0) * (0.45 + 0.55 * rim * rim * rim);
        }
        let ring = (length(o.at + o.lamp * 0.2) - 0.62) / 0.02;
        f += pale * 0.012 * exp(-ring * ring);
        left *= 1.0 - min(encoded_of(f * k), vec3(1.0));
    }
    return vec4(1.0 - left, 0.0);
}
