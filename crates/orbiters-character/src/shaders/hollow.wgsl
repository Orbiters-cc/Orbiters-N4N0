// How closed in each place of what is drawn is by what is round it, from the depths alone, at half the picture's size: 1 open.
@group(1) @binding(0) var depths: texture_depth_multisampled_2d;

fn place(at: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    let q = clamp(at, vec2<i32>(0), size - 1);
    let z = textureLoad(depths, q, 0);
    let p = (vec2<f32>(q) + 0.5) / vec2<f32>(size) * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let w = g.back * vec4<f32>(p, z, 1.0);
    return vec4<f32>(w.xyz / w.w, z);
}

@vertex
fn vs_hollow(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn fs_hollow(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(depths));
    let at = vec2<i32>(clip.xy * 2.0);
    let here = place(at, size);
    if (here.w >= 1.0) {
        return vec4<f32>(1.0);
    }
    let p = here.xyz;
    // The surface's own plane, from the neighbours nearer to it: not across an edge.
    let l = place(at - vec2<i32>(1, 0), size).xyz - p;
    let r = place(at + vec2<i32>(1, 0), size).xyz - p;
    let t = place(at - vec2<i32>(0, 1), size).xyz - p;
    let b = place(at + vec2<i32>(0, 1), size).xyz - p;
    let dx = select(-l, r, dot(r, r) < dot(l, l));
    let dy = select(-t, b, dot(b, b) < dot(t, t));
    var n = cross(dx, dy);
    if (dot(n, n) < 1e-20) {
        return vec4<f32>(1.0);
    }
    n = normalize(n);
    n *= select(-1.0, 1.0, dot(n, g.cam.xyz - p) > 0.0);
    // How far it looks round: from under a chin to between an arm and the chest.
    let reach = g.rich.y * g.root.w;
    let q0 = g.vp * vec4<f32>(p, 1.0);
    let q1 = g.vp * vec4<f32>(p + g.up.xyz * reach, 1.0);
    let wide = length((q1.xy / q1.w - q0.xy / q0.w) * vec2<f32>(size)) * 0.5;
    if (wide < 2.0) {
        return vec4<f32>(1.0);
    }
    // Sixteen turns, each once in every four by four: what `fs_page` takes together.
    let c = vec2<i32>(clip.xy) & vec2<i32>(3);
    let turn = 6.2831853 * f32(c.x * 4 + ((c.y + c.x * 2) & 3)) / 16.0;
    var closed = 0.0;
    let count = 24;
    for (var i = 0; i < count; i++) {
        let a = turn + f32(i) * 2.3999632;
        // Closer together near by: what touches counts most.
        let t = (f32(i) + 0.5) / f32(count);
        let v = place(at + vec2<i32>(round(vec2<f32>(cos(a), sin(a)) * wide * t * sqrt(t))), size).xyz - p;
        let d = length(v);
        let up = dot(v, n) - 0.006 * reach - 0.10 * d;
        let near = saturate(1.0 - d * d / (reach * reach));
        // Most light comes from above: what hangs over a place keeps more of it away than what is beside it.
        let over = clamp(0.62 + 1.5 * v.y / max(d, 1e-5), 0.30, 1.7);
        closed += over * max(up, 0.0) / max(d, 0.03 * reach) * near;
    }
    // The ground is near the soles, and is not in the depths.
    let ground = exp(-max(p.y, 0.0) / (0.06 * g.root.w)) * (0.5 - 0.5 * n.y);
    // A face is read by its own features: only its underside is shaded as the rest.
    let face = (1.0 - smoothstep(0.8, 1.25, distance(p, g.face.xyz) / max(g.face.w, 1e-4))) * smoothstep(-0.65, -0.25, n.y);
    let deep = g.rich.z * (1.0 - 0.7 * face);
    let open = 0.22 + 0.78 * exp(-deep * max(closed / f32(count) - 0.012, 0.0) - 1.1 * ground);
    return vec4<f32>(open);
}
