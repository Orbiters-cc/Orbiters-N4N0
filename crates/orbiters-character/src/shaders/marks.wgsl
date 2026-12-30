// The person's tracked points as they calibrate: balls that face whoever looks, and lines from them to the parts of the avatar.
struct Out {
    @builtin(position) at: vec4<f32>,
    // On the mark, in its own thickness: along it from its end, and across.
    @location(0) on: vec2<f32>,
    @location(1) @interpolate(flat) ink: vec4<f32>,
    @location(2) @interpolate(flat) kind: f32,
    // How long it is, in its own thickness.
    @location(3) @interpolate(flat) long: f32,
};

const ROOM: f32 = 1.35;

@vertex
fn vs(@builtin(vertex_index) i: u32, @location(0) from_r: vec4<f32>, @location(1) to_kind: vec4<f32>, @location(2) ink: vec4<f32>) -> Out {
    let r = from_r.w;
    let way = to_kind.xyz - from_r.xyz;
    let long = length(way);
    let to_eye = normalize(g.cam.xyz - (from_r.xyz + to_kind.xyz) * 0.5);
    var along = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), to_eye) + vec3<f32>(1e-5, 0.0, 0.0));
    if (long > 1e-4) {
        along = way / long;
    }
    // (A line that points at the eye is as wide as it is thick.)
    let c = cross(along, to_eye);
    let across = select(g.up.xyz, c / max(length(c), 1e-6), length(c) > 1e-4);
    let far = f32(i & 1u);
    let up = f32(i >> 1u) * 2.0 - 1.0;
    let x = far * long + (far * 2.0 - 1.0) * r * ROOM;
    var o: Out;
    o.at = g.vp * vec4<f32>(from_r.xyz + along * x + across * up * r * ROOM, 1.0);
    o.on = vec2<f32>(x / r, up * ROOM);
    o.ink = ink;
    o.kind = to_kind.w;
    o.long = long / r;
    return o;
}

fn linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

@fragment
fn fs(o: Out) -> @location(0) vec4<f32> {
    let p = vec2<f32>(o.on.x - clamp(o.on.x, 0.0, o.long), o.on.y);
    let d = length(p);
    let soft = max(fwidth(d), 1e-3);
    // Dark round it: it is seen on a white shirt too.
    let edge = 1.0 - smoothstep(1.3 - soft, 1.3, d);
    var ink = 1.0 - smoothstep(1.0 - soft, 1.0, d);
    var dark = edge * 0.6;
    var c = o.ink.rgb;
    if (o.kind < 0.5) {
        // A ball: its middle is light.
        c = mix(vec3<f32>(1.0), c, smoothstep(0.30, 0.30 + soft, d));
    } else if (o.kind < 2.5) {
        let hollow = smoothstep(0.55 - soft, 0.55, d);
        ink *= hollow;
        dark = (edge * 0.6) * smoothstep(0.35 - soft, 0.35, d);
        if (o.kind > 1.5) {
            let turn = atan2(p.y, p.x) / 6.2831853 + 0.5;
            let gap = step(0.38, fract(turn * 6.0));
            ink *= gap;
            dark *= gap;
        }
    }
    let a = ink + dark * (1.0 - ink);
    return vec4<f32>(linear(c) * ink, a) * o.ink.a;
}
