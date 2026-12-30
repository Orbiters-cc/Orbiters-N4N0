struct Globals {
    vp: mat4x4<f32>,
    light_vp: mat4x4<f32>,
    // Position; the animation's time.
    cam: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    // Towards the key light; how much its shadows count. Its colour; how much contact shadows count.
    key_dir: vec4<f32>,
    key: vec4<f32>,
    // From behind, on the character's left and right.
    rim_l_dir: vec4<f32>,
    rim_l: vec4<f32>,
    rim_r_dir: vec4<f32>,
    rim_r: vec4<f32>,
    // What comes from everywhere: above, around, below. The first's w: how much what is drawn evenly darkens away from the key.
    above: vec4<f32>,
    around: vec4<f32>,
    below: vec4<f32>,
    // A light an animation brings; w 1 where there is one.
    lamp: vec4<f32>,
    lamp_color: vec4<f32>,
    // What keeps light from the ground: x, z, radius, strength; its direction and how much longer it is that way.
    blobs: array<vec4<f32>, 8>,
    axes: array<vec4<f32>, 8>,
    // Of the picture: pixels, one over pixels.
    size: vec4<f32>,
    // Pixels over which it vanishes: left, top, right, bottom.
    edge: vec4<f32>,
    flash: vec4<f32>,
    // The flash's middle and reach, pixels.
    lens: vec4<f32>,
    // The ground under the character; hip height in metres.
    root: vec4<f32>,
    // The page behind the picture's corners, linear: top left, top right, bottom left, bottom right. The first's w: how much of
    // the glow round bright things is added.
    behind: array<vec4<f32>, 4>,
    // From the picture's clip space to metres.
    back: mat4x4<f32>,
    // How dark what is closed in gets; how far round it is looked, in hip heights; how fast it closes.
    rich: vec4<f32>,
    // The middle between the eyes, and how far the face goes round it.
    face: vec4<f32>,
    // The skull, and the trunk from the chest down: middles, and how far each goes round it.
    bulk: array<vec4<f32>, 4>,
    // Where the key light's picture has anything in it, in its clip space: middle, half size.
    casters: vec4<f32>,
    // The part of the picture the body and what it brings are drawn in, and the part its glow reaches: left, top, width, height, pixels.
    part: vec4<f32>,
    halo: vec4<f32>,
    // From the picture's pixels (x, y, 1) to the ground, in hip heights from its middle: x, z, and what both are over. The last w: 1
    // where the finished picture brings the ground.
    ground: array<vec4<f32>, 3>,
};
struct Skin {
    // How wet it is.
    rim: vec4<f32>,
    fill: vec4<f32>,
    edge: vec4<f32>,
    // How much is gone, which way it goes, opacity, glitch.
    how: vec4<f32>,
    // Where its bones begin in the palette.
    smear: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var shadow_map: texture_depth_2d;
@group(0) @binding(3) var shadow_samp: sampler_comparison;

fn hash1(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(mix(hash1(i), hash1(i + vec3<f32>(1.0, 0.0, 0.0)), u.x), mix(hash1(i + vec3<f32>(0.0, 1.0, 0.0)), hash1(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y),
               mix(mix(hash1(i + vec3<f32>(0.0, 0.0, 1.0)), hash1(i + vec3<f32>(1.0, 0.0, 1.0)), u.x), mix(hash1(i + vec3<f32>(0.0, 1.0, 1.0)), hash1(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y), u.z);
}
fn fbm(p: vec3<f32>) -> f32 {
    return 0.55 * noise3(p) + 0.29 * noise3(p * 2.03 + 11.0) + 0.16 * noise3(p * 4.1 + 27.0);
}

// One row of the shadow's soft edge: five looks, each weighing exp(-0.3 * steps * steps).
fn shadow_row(at: vec2<f32>, px: f32, z: f32) -> f32 {
    return textureSampleCompareLevel(shadow_map, shadow_samp, at, z)
        + 0.74081822 * (textureSampleCompareLevel(shadow_map, shadow_samp, at - vec2<f32>(px, 0.0), z) + textureSampleCompareLevel(shadow_map, shadow_samp, at + vec2<f32>(px, 0.0), z))
        + 0.30119421 * (textureSampleCompareLevel(shadow_map, shadow_samp, at - vec2<f32>(2.0 * px, 0.0), z) + textureSampleCompareLevel(shadow_map, shadow_samp, at + vec2<f32>(2.0 * px, 0.0), z));
}
fn shadow_at(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let p = g.light_vp * vec4<f32>(world + n * 0.012 * g.root.w, 1.0);
    let uv = p.xy * vec2<f32>(0.5, -0.5) + 0.5;
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || p.z > 1.0) {
        return 1.0;
    }
    let px = 1.9 / f32(textureDimensions(shadow_map).x);
    let z = p.z - 0.0015;
    // (Written out: as a loop it stays one on the card, with an exp for each look.)
    let s = shadow_row(uv, px, z)
        + 0.74081822 * (shadow_row(uv - vec2<f32>(0.0, px), px, z) + shadow_row(uv + vec2<f32>(0.0, px), px, z))
        + 0.30119421 * (shadow_row(uv - vec2<f32>(0.0, 2.0 * px), px, z) + shadow_row(uv + vec2<f32>(0.0, 2.0 * px), px, z));
    // (All the weights together: 3.08402486 of a row, times as much of the rows.)
    return s * 0.10513910;
}
// The feet and a body close to the ground keep light from it.
fn contact_at(xz: vec2<f32>) -> f32 {
    var k = 1.0;
    for (var i = 0; i < 8; i++) {
        let b = g.blobs[i];
        let a = g.axes[i];
        let d = xz - b.xy;
        let r = length(vec2<f32>(dot(d, a.xy) / a.z, dot(d, vec2<f32>(a.y, -a.x)))) / max(b.z, 1e-4);
        k *= 1.0 - b.w * exp(-r * r * 2.2);
    }
    return k;
}

// How much light is kept from the ground at `xz`, hip heights from its middle.
fn ground_at(xz: vec2<f32>) -> f32 {
    let r = length(xz);
    if (r >= 1.3) {
        return 0.0;
    }
    let world = g.root.xyz + vec3<f32>(xz.x, 0.0, xz.y) * g.root.w;
    let fade = 1.0 - smoothstep(0.45, 1.3, r);
    // Where nothing is between it and the light there is nothing to look for.
    let p = g.light_vp * vec4<f32>(world, 1.0);
    var sh = 1.0;
    if (all(abs(p.xy - g.casters.xy) < g.casters.zw)) {
        sh = mix(1.0, shadow_at(world, vec3<f32>(0.0, 1.0, 0.0)), g.key_dir.w * 0.62);
    }
    let co = mix(1.0, contact_at(world.xz), g.key.w);
    return (1.0 - sh * co) * fade;
}

struct Surf {
    albedo: vec3<f32>,
    n: vec3<f32>,
    rough: f32,
    metal: f32,
};
fn ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let h = normalize(v + l);
    let nh = max(dot(n, h), 0.0);
    let nv = max(dot(n, v), 0.02);
    let nl = max(dot(n, l), 0.0);
    let vh = max(dot(v, h), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let vis = 1.0 / ((nv * (1.0 - k) + k) * (nl * (1.0 - k) + k) * 4.0);
    return (a2 / (3.14159 * d * d)) * vis * (f0 + (1.0 - f0) * pow(1.0 - vh, 5.0)) * nl;
}
fn ambient(n: vec3<f32>) -> vec3<f32> {
    let y = clamp(n.y, -1.0, 1.0);
    return select(mix(g.around.rgb, g.below.rgb, -y), mix(g.around.rgb, g.above.rgb, y), y >= 0.0);
}
// How much what is drawn here is a flat card shaded as if it were something round, as the hairs of a tail are: seen from ahead, it
// says of itself that it is an edge everywhere. Set by who draws such.
var<private> card: f32 = 0.0;
// How much of the light from behind on its left, on its right and from straight behind gets here. Set by who has it.
var<private> passing: vec3<f32> = vec3<f32>(1.0);
// How much of what comes from there passes the skull and the trunk: the side of a muzzle has the head behind it, an arm before the
// chest has the chest. On themselves they keep nothing away.
fn passes(p: vec3<f32>, to: vec3<f32>) -> f32 {
    var k = 1.0;
    for (var i = 0; i < 4; i++) {
        let b = g.bulk[i];
        let v = b.xyz - p;
        let t = dot(v, to);
        let off = length(v - to * t);
        k *= 1.0 - smoothstep(0.10, 0.45, t / b.w) * (1.0 - smoothstep(0.65, 1.0, off / b.w));
    }
    return k;
}
// Edges lit from behind, and a lamp of the animation's: on every kind of material.
fn edges(s: Surf, world: vec3<f32>, v: vec3<f32>, nv: f32, f0: vec3<f32>) -> vec3<f32> {
    let edge = 1.0 - 0.88 * card;
    let graze = pow(1.0 - nv, 2.5) * edge;
    let diff = s.albedo * (1.0 - 0.6 * s.metal) / 3.14159;
    let rough = max(s.rough, 0.35);
    let left = saturate(dot(s.n, g.rim_l_dir.xyz));
    let right = saturate(dot(s.n, g.rim_r_dir.xyz));
    // Strong at the very edge alone: a broad side turned to the light, such as a tail's, keeps its own color.
    let sharp = pow(1.0 - nv, 5.0) * edge;
    let broad = mix(0.70, 1.0, graze) * mix(0.35, 1.0, edge);
    // Light from behind glances off what is smooth; fur takes it in.
    let glance = mix(1.0, 0.22, smoothstep(0.45, 0.85, s.rough));
    let thin = graze * (0.09 + 0.38 * s.albedo) + sharp * (0.30 + 0.40 * s.albedo);
    var c = g.rim_l.rgb * passing.x * (broad * (diff * left * 0.9 + glance * ggx(s.n, v, g.rim_l_dir.xyz, rough, f0)) + left * thin);
    c += g.rim_r.rgb * passing.y * (broad * (diff * right * 0.9 + glance * ggx(s.n, v, g.rim_r_dir.xyz, rough, f0)) + right * thin);
    // What is behind it shines round its edges.
    let q = g.vp * vec4<f32>(world, 1.0);
    let at = saturate(((q.xy / q.w * vec2<f32>(0.5, -0.5) + 0.5) * g.part.zw + g.part.xy) * g.size.zw);
    let page = mix(mix(g.behind[0].rgb, g.behind[1].rgb, at.x), mix(g.behind[2].rgb, g.behind[3].rgb, at.x), at.y);
    c += page * (pow(1.0 - nv, 4.0) * edge * passing.z * (0.30 + 0.70 * s.albedo));
    if (g.lamp.w > 0.5) {
        let to = (g.lamp.xyz - world) / g.root.w;
        let far = length(to);
        let l = to / max(far, 1e-3);
        c += g.lamp_color.rgb * s.albedo * saturate((dot(s.n, l) + 0.25) / 1.25) / (0.04 + far * far);
    }
    return c;
}
fn lit(s: Surf, world: vec3<f32>, geo_n: vec3<f32>) -> vec3<f32> {
    let v = normalize(g.cam.xyz - world);
    let f0 = mix(vec3<f32>(0.04), s.albedo, s.metal);
    let diff = s.albedo * (1.0 - 0.6 * s.metal) / 3.14159;
    let nv = saturate(dot(s.n, v));
    // The key, wrapped a little, reddish where it turns to shade.
    let l = g.key_dir.xyz;
    let sh = mix(1.0, shadow_at(world, geo_n), g.key_dir.w);
    let wrap = saturate((dot(s.n, l) + 0.18) / 1.18);
    let term = smoothstep(0.0, 0.35, wrap) * (1.0 - smoothstep(0.35, 0.8, wrap));
    var c = g.key.rgb * (diff * wrap * mix(vec3<f32>(1.0), vec3<f32>(1.12, 0.98, 0.93), term) + ggx(s.n, v, l, s.rough, f0)) * sh;
    c += edges(s, world, v, nv, f0);
    // The page all around, a little more from ahead; less of it near the ground, between the legs.
    let low = mix(0.62, 1.0, smoothstep(0.0, 0.45, world.y / g.root.w));
    c += (ambient(s.n) + g.around.rgb * 0.2 * nv) * s.albedo * low * (1.0 - 0.4 * s.metal);
    let r = reflect(-v, s.n);
    let env = mix(g.below.rgb * 0.6, g.above.rgb * 1.4, smoothstep(-0.3, 0.7, r.y));
    c += env * (f0 + (max(vec3<f32>(1.0 - s.rough), f0) - f0) * pow(1.0 - nv, 5.0)) * (1.0 - s.rough) * (1.0 - s.rough) * 0.8;
    return c;
}
