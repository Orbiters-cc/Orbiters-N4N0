// Things an animation brings, and the ground that catches shadows.
struct Thing {
    m: mat4x4<f32>,
    // Opacity.
    color: vec4<f32>,
    // Lines of light every so far.
    glow: vec4<f32>,
    // Whole size; roughness.
    size: vec4<f32>,
    metal: vec4<f32>,
};
@group(1) @binding(0) var<storage, read> things: array<Thing>;
struct V {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) local: vec3<f32>,
    @location(3) @interpolate(flat) inst: u32,
};
fn place(p: vec3<f32>, n: vec3<f32>, inst: u32) -> V {
    let u = things[inst];
    let s = u.size.xyz;
    var o: V;
    o.world = (u.m * vec4<f32>(p, 1.0)).xyz;
    o.normal = normalize((u.m * vec4<f32>(n / (s * s), 0.0)).xyz);
    o.local = p * s;
    o.inst = inst;
    o.clip = g.vp * vec4<f32>(o.world, 1.0);
    return o;
}
@vertex
fn vs(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @builtin(instance_index) inst: u32) -> V {
    return place(p, n, inst);
}
@vertex
fn vs_shadow(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @builtin(instance_index) inst: u32) -> V {
    var o = place(p, n, inst);
    o.clip = g.light_vp * vec4<f32>(o.world, 1.0);
    return o;
}
@fragment
fn fs(v: V, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let u = things[v.inst];
    let every = max(u.glow.w, 1e-3);
    let d = abs(fract(v.local / every + 0.5) - 0.5) / fwidth(v.local / every + 1e-5);
    var s: Surf;
    s.albedo = u.color.rgb;
    s.n = normalize(v.normal) * select(-1.0, 1.0, front);
    s.rough = clamp(u.size.w, 0.05, 1.0);
    s.metal = u.metal.x;
    var c = lit(s, v.world, s.n);
    let nv = saturate(dot(s.n, normalize(g.cam.xyz - v.world)));
    c += u.glow.rgb * select(1.0, 0.4 + 1.6 * saturate(1.4 - min(d.x, d.y)), u.glow.w > 0.0);
    var a = u.color.w;
    if (a < 0.999) {
        a = saturate(a + (1.0 - a) * pow(1.0 - nv, 3.0) * 0.8);
    }
    return vec4<f32>(c * a, a);
}

struct G {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};
@vertex
fn vs_ground(@builtin(vertex_index) i: u32) -> G {
    let q = vec2<f32>(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    var o: G;
    o.world = vec3<f32>(g.root.x + q.x * 1.6 * g.root.w, 0.0, g.root.z + q.y * 1.6 * g.root.w);
    o.clip = g.vp * vec4<f32>(o.world, 1.0);
    return o;
}
@fragment
fn fs_ground(v: G) -> @location(0) vec4<f32> {
    let r = length(v.world.xz - g.root.xz) / g.root.w;
    if (r >= 1.3) {
        return vec4<f32>(0.0);
    }
    let fade = 1.0 - smoothstep(0.45, 1.3, r);
    // Where nothing is between it and the light there is nothing to look for.
    let p = g.light_vp * vec4<f32>(v.world, 1.0);
    var sh = 1.0;
    if (all(abs(p.xy - g.casters.xy) < g.casters.zw)) {
        sh = mix(1.0, shadow_at(v.world, vec3<f32>(0.0, 1.0, 0.0)), g.key_dir.w * 0.62);
    }
    let co = mix(1.0, contact_at(v.world.xz), g.key.w);
    return vec4<f32>(0.0, 0.0, 0.0, (1.0 - sh * co) * fade);
}
