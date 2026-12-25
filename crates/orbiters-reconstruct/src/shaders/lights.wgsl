// A capture's lights on the GPU (crate::lights_gpu): what crate::lights does on the processor, line for line, for a view
// that shows a light while it is dragged. `shadow` finds the nearest splat in each direction from each lamp that moved,
// `shade` writes every splat's colour.

struct Spot {
    at: vec3<f32>,
    reach: f32,
    // Its colour, linear and encoded.
    linear: vec3<f32>,
    power: f32,
    encoded: vec3<f32>,
    flare: f32,
    size: f32,
    // 1: casts shadows; 1: its map is made again.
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

struct Skin {
    base: vec3<f32>,
    around: f32,
    normal: u32,
    sure: u32,
    flags: u32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> lights: Lights;
// crate::gaussians::Gaussians::pack: centre, log scales, rotation, opacity, colour (11 to 13), two more.
@group(0) @binding(1) var<storage, read_write> params: array<f32>;
@group(0) @binding(2) var<storage, read> skins: array<Skin>;
// For each lamp SHADOW² texels: 1 / the distance of the nearest splat there, as bits (they order as the numbers do); 0
// where nothing stands.
@group(0) @binding(3) var<storage, read_write> maps: array<atomic<u32>>;
// A bit for each splat hidden or deleted: it is not drawn, and stands in no light's way.
@group(0) @binding(4) var<storage, read> gone: array<u32>;

const PARAM: u32 = 16u;
const SHADOW: u32 = 512u;
const FAR: u32 = 1u;
const BOTH: u32 = 2u;
const OPAQUE: f32 = 0.06;
// What stands further from a lamp than this hides it from nobody.
const FURTHEST: f32 = 200.0;
const BLOCKERS: u32 = 8u;
const TAPS: u32 = 24u;
const TAU: f32 = 6.283185307;

fn linear_of(c: vec3<f32>) -> vec3<f32> {
    return select(pow((max(c, vec3(0.04045)) + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

fn encoded_of(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(c, vec3(0.0031308)), vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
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

fn direction_at(at: vec2<f32>) -> vec3<f32> {
    var p = at * 2.0 - 1.0;
    let z = 1.0 - abs(p.x) - abs(p.y);
    if (z < 0.0) {
        p = (1.0 - abs(p.yx)) * signs(p);
    }
    return normalize(vec3(p, z));
}

fn splat_of(gid: vec3<u32>, nwg: vec3<u32>) -> u32 {
    return gid.x + gid.y * nwg.x * 256u;
}

struct Axes {
    a0: vec3<f32>,
    a1: vec3<f32>,
    a2: vec3<f32>,
    // The shortest first.
    lengths: vec3<f32>,
}

fn axes_of(b: u32) -> Axes {
    let q = normalize(vec4(params[b + 6u], params[b + 7u], params[b + 8u], params[b + 9u]));
    let w = q.x;
    let x = q.y;
    let y = q.z;
    let z = q.w;
    var a: Axes;
    a.a0 = vec3(1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y));
    a.a1 = vec3(2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x));
    a.a2 = vec3(2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y));
    a.lengths = exp(vec3(params[b + 3u], params[b + 4u], params[b + 5u]));
    if (a.lengths.y < a.lengths.x) {
        let t = a.a0;
        a.a0 = a.a1;
        a.a1 = t;
        a.lengths = a.lengths.yxz;
    }
    if (a.lengths.z < a.lengths.y) {
        let t = a.a1;
        a.a1 = a.a2;
        a.a2 = t;
        a.lengths = a.lengths.xzy;
    }
    if (a.lengths.y < a.lengths.x) {
        let t = a.a0;
        a.a0 = a.a1;
        a.a1 = t;
        a.lengths = a.lengths.yxz;
    }
    return a;
}

@compute @workgroup_size(256)
fn shadow(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = splat_of(gid, nwg);
    if (i >= lights.splats) {
        return;
    }
    let b = i * PARAM;
    let alpha = 1.0 / (1.0 + exp(-params[b + 10u]));
    if ((skins[i].flags & FAR) != 0u || alpha < OPAQUE || ((gone[i >> 5u] >> (i & 31u)) & 1u) != 0u) {
        return;
    }
    let a = axes_of(b);
    let centre = vec3(params[b], params[b + 1u], params[b + 2u]);
    let res = f32(SHADOW);
    let w1 = 1.0 / (a.lengths.y * a.lengths.y + 1e-8);
    let w2 = 1.0 / (a.lengths.z * a.lengths.z + 1e-8);
    for (var k = 0u; k < lights.count; k++) {
        if (lights.spots[k].moved == 0u) {
            continue;
        }
        let to = centre - lights.spots[k].at;
        let d = length(to);
        if (d < 0.05 || d > FURTHEST) {
            continue;
        }
        let p = octahedron(to) * res;
        let r = min(2.2 * a.lengths.z / d * res * 0.36 + 1.0, 40.0);
        let across = dot(a.a0, to);
        let first = vec2<u32>(max(floor(p - r), vec2(0.0)));
        let last = vec2<u32>(clamp(floor(p + r) + 1.0, vec2(0.0), vec2(res)));
        for (var y = first.y; y < last.y; y++) {
            for (var x = first.x; x < last.x; x++) {
                let e = direction_at((vec2(f32(x), f32(y)) + 0.5) / res);
                let slope = dot(a.a0, e);
                var q = dot(e, to);
                if (abs(slope) > 0.08 && across / slope > 0.0) {
                    q = across / slope;
                }
                if (q <= 0.0) {
                    continue;
                }
                let h = e * q - to;
                let u = dot(a.a1, h);
                let v = dot(a.a2, h);
                let m = u * u * w1 + v * v * w2;
                if (m > 9.0) {
                    continue;
                }
                let chance = ((i * 73856093u) ^ (x * 19349663u) ^ (y * 83492791u)) & 1023u;
                if (alpha * exp(-0.5 * m) * 1024.0 > f32(chance)) {
                    atomicMax(&maps[(lights.spots[k].map * SHADOW + y) * SHADOW + x], bitcast<u32>(1.0 / q));
                }
            }
        }
    }
}

fn nearest(k: u32, d: vec3<f32>) -> f32 {
    let p = min(vec2<u32>(octahedron(d) * f32(SHADOW)), vec2(SHADOW - 1u));
    let near = atomicLoad(&maps[(lights.spots[k].map * SHADOW + p.y) * SHADOW + p.x]);
    return select(1.0 / bitcast<f32>(max(near, 1u)), 1e30, near == 0u);
}

// How much of lamp `k` splat `i` sees, `a` away from the lamp at distance `d` (crate::lights::seen_share).
fn seen_share(k: u32, a: vec3<f32>, d: f32, longest: f32, i: u32) -> f32 {
    let size = lights.spots[k].size;
    let t = normalize(select(vec3(0.0, -a.z, a.y), vec3(a.z, 0.0, -a.x), abs(a.y) < 0.9));
    let b = cross(a, t);
    let turn = f32(i * 2654435769u) / 4294967296.0 * TAU;
    let front = d - (0.03 + 0.012 * d + 0.6 * min(longest, 0.15));
    let wide = min(size / max(d, 0.3) * 1.2 + 0.006, 0.12);
    var sum = 0.0;
    var found = 0.0;
    for (var n = 0u; n < BLOCKERS; n++) {
        let r = wide * sqrt((f32(n) + 0.5) / f32(BLOCKERS));
        let at = turn + f32(n) * 2.399963;
        let z = nearest(k, a + (t * cos(at) + b * sin(at)) * r);
        if (z < front) {
            sum += z;
            found += 1.0;
        }
    }
    if (found == 0.0) {
        return 1.0;
    }
    let z = sum / found;
    let soft = clamp(size * (d - z) / max(z, 0.05) / d, 0.006, 0.12);
    let edge = 0.03 + 0.01 * d;
    var lit = 0.0;
    for (var n = 0u; n < TAPS; n++) {
        let r = soft * sqrt((f32(n) + 0.5) / f32(TAPS));
        let at = turn + f32(n) * 2.399963;
        lit += clamp(1.0 + (nearest(k, a + (t * cos(at) + b * sin(at)) * r) - front) / edge, 0.0, 1.0);
    }
    return lit / f32(TAPS);
}

@compute @workgroup_size(256)
fn shade(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = splat_of(gid, nwg);
    if (i >= lights.splats) {
        return;
    }
    let b = i * PARAM;
    let skin = skins[i];
    let base = linear_of(skin.base);
    var add = vec3(0.0);
    if ((skin.flags & FAR) == 0u) {
        let centre = vec3(params[b], params[b + 1u], params[b + 2u]);
        let longest = exp(max(params[b + 3u], max(params[b + 4u], params[b + 5u])));
        let shares = unpack2x16unorm(skin.sure);
        let normal = direction_at(unpack2x16snorm(skin.normal) * 0.5 + 0.5);
        let wrap = 0.12 + 0.38 * (1.0 - shares.x);
        let albedo = min(max(base, vec3(0.0)) / max(skin.around, 0.004) * 0.32, vec3(0.9));
        for (var k = 0u; k < lights.count; k++) {
            let s = lights.spots[k];
            let to = s.at - centre;
            let d = length(to);
            if (d >= s.reach) {
                continue;
            }
            var facing = dot(normal, to) / max(d, 1e-4);
            if ((skin.flags & BOTH) != 0u) {
                facing = abs(facing);
            }
            let x = d / s.reach;
            let end = 1.0 - x * x * x * x;
            var e = s.power * end * end / (d * d + 0.04 + s.size * s.size) * max((facing + wrap) / (1.0 + wrap), 0.0) * shares.y;
            if (e < 1e-4) {
                continue;
            }
            if (s.shadows != 0u) {
                e *= seen_share(k, -to / max(d, 1e-6), d, longest, i);
            }
            add += e * s.linear * albedo;
        }
    }
    var color = skin.base;
    if (lights.own < 1.0 || any(add > vec3(0.0))) {
        let own = base * lights.own;
        color = encoded_of(own + max(1.0 - own, vec3(0.0)) * (1.0 - exp(-add)));
    }
    params[b + 11u] = color.x;
    params[b + 12u] = color.y;
    params[b + 13u] = color.z;
}
