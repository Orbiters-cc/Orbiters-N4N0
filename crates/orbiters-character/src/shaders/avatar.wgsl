@group(1) @binding(0) var<storage, read> palette: array<mat4x4<f32>>;
// Two for each corner a face moves, after two of nothing.
@group(1) @binding(1) var<storage, read> morph: array<vec4<f32>>;
@group(1) @binding(2) var<storage, read> skins: array<Skin>;

struct Material {
    color: vec4<f32>,
    st: vec4<f32>,
    // Cutoff, alpha (0 opaque, 1 cut out, 2 blended), has a picture, shading (0 lit, 1 toon, 2 flat, 3 unlit).
    params: vec4<f32>,
    // Metallic, smoothness, the normal picture's strength, has a metallic and smoothness picture.
    look: vec4<f32>,
    // Has an emission picture.
    emission: vec4<f32>,
    // Toon: the shadowed band's tint; its border.
    shade: vec4<f32>,
    // The border's softness; has a normal picture.
    toon: vec4<f32>,
};
@group(2) @binding(0) var<uniform> material: Material;
@group(2) @binding(1) var picture: texture_2d<f32>;
@group(2) @binding(2) var picture_samp: sampler;
@group(2) @binding(3) var normal_map: texture_2d<f32>;
@group(2) @binding(4) var surface_map: texture_2d<f32>;
@group(2) @binding(5) var emission_map: texture_2d<f32>;

// (DX12 loses which body it is when that is in here.)
struct In {
    @location(0) pos: vec3<f32>,
    @location(1) slot: u32,
    @location(2) normal: vec4<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) joints: vec4<u32>,
    @location(6) weights: vec4<f32>,
};
struct V {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    // Where it is on the body at rest, in hip heights.
    @location(4) rest: vec3<f32>,
    @location(5) @interpolate(flat) inst: u32,
};

fn place(i: In, inst: u32) -> V {
    let s = skins[inst];
    let m0 = u32(s.smear.w);
    let m = palette[m0 + i.joints.x] * i.weights.x + palette[m0 + i.joints.y] * i.weights.y + palette[m0 + i.joints.z] * i.weights.z + palette[m0 + i.joints.w] * i.weights.w;
    let p = i.pos + morph[i.slot * 2u].xyz;
    let n = i.normal.xyz + morph[i.slot * 2u + 1u].xyz;
    let h = g.root.w;
    var w = (m * vec4<f32>(p, 1.0)).xyz;
    let nw = normalize((m * vec4<f32>(n, 0.0)).xyz + vec3<f32>(0.0, 1e-9, 0.0));
    let drag = length(s.smear.xyz);
    if (drag > 1e-4) {
        let back = saturate(dot(nw, s.smear.xyz / drag) * 1.3 - 0.1);
        w += s.smear.xyz * h * back * (0.35 + 0.65 * noise3(vec3<f32>(i.pos.xy * 34.0 / h, i.pos.z * 11.0 / h)));
    }
    if (s.how.w > 0.0) {
        let t = floor(g.cam.w * 14.0);
        let band = floor(w.y / h * 16.0 + hash1(vec3<f32>(t, 3.0, 1.0)) * 5.0);
        if (hash1(vec3<f32>(band, t, 7.0)) > 1.0 - 0.55 * s.how.w) {
            w += g.right.xyz * (hash1(vec3<f32>(band, t, 9.0)) - 0.5) * 0.32 * s.how.w * h;
        }
    }
    var o: V;
    o.world = w;
    o.normal = nw;
    o.tangent = vec4<f32>((m * vec4<f32>(i.tangent.xyz, 0.0)).xyz, i.tangent.w);
    o.uv = i.uv * material.st.xy + material.st.zw;
    o.rest = i.pos / h;
    o.inst = inst;
    o.clip = g.vp * vec4<f32>(w, 1.0);
    return o;
}

@vertex
fn vs(i: In, @builtin(instance_index) inst: u32) -> V {
    return place(i, inst);
}
@vertex
fn vs_shadow(i: In, @builtin(instance_index) inst: u32) -> V {
    var o = place(i, inst);
    o.clip = g.light_vp * vec4<f32>(o.world, 1.0);
    return o;
}

// How far a point is from being gone: below 0 it is.
fn left(s: Skin, p: vec3<f32>) -> f32 {
    if (s.how.x <= 0.0) {
        return 1.0;
    }
    let n = fbm(p / 0.05);
    let up = saturate(p.y / 1.85);
    let order = mix(n, select(1.0 - up, up, s.how.y > 0.0) * 0.84 + n * 0.16, min(abs(s.how.y), 1.0));
    return order - s.how.x * 1.02 + 0.001;
}

fn color_at(uv: vec2<f32>) -> vec4<f32> {
    return material.color * select(vec4<f32>(1.0), textureSample(picture, picture_samp, uv), material.params.z > 0.5);
}
fn holes(a: f32, how: f32) -> bool {
    return material.params.y > 0.5 && a < select(material.params.x, how, material.params.y > 1.5);
}

@fragment
fn fs_shadow(v: V) {
    let a = color_at(v.uv).a;
    if (left(skins[v.inst], v.rest) <= 0.0 || holes(a, 0.5)) {
        discard;
    }
}

@fragment
fn fs(v: V, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let s = skins[v.inst];
    let l = left(s, v.rest);
    let base = color_at(v.uv);
    let packed = textureSample(normal_map, picture_samp, v.uv).xy;
    let ms = textureSample(surface_map, picture_samp, v.uv);
    let glow = textureSample(emission_map, picture_samp, v.uv).rgb;
    let n0 = normalize(v.normal) * select(-1.0, 1.0, front);
    let by_uv = bumped(n0, v.world, v.uv, packed, material.look.z);
    if (l <= 0.0 || holes(base.a, 0.004)) {
        discard;
    }
    let view = normalize(g.cam.xyz - v.world);
    var surf: Surf;
    surf.albedo = base.rgb;
    surf.n = n0;
    if (material.toon.y > 0.5) {
        let t = v.tangent.xyz - n0 * dot(n0, v.tangent.xyz);
        if (dot(t, t) > 1e-12) {
            let tn = unpacked(packed, material.look.z);
            let tt = normalize(t);
            surf.n = normalize(tt * tn.x + cross(n0, tt) * (v.tangent.w * tn.y) + n0 * tn.z);
        } else {
            surf.n = by_uv;
        }
    }
    let with_ms = material.look.w > 0.5;
    let smoothness = material.look.y * select(1.0, ms.g, with_ms);
    // Wet, it shines whatever it is made of.
    surf.rough = mix(clamp(mix(0.88, 0.12, smoothness), 0.12, 1.0), 0.22, s.rim.w);
    surf.metal = material.look.x * select(1.0, ms.r, with_ms) * 0.7;
    let nv = saturate(dot(surf.n, view));
    let mode = material.params.w;
    var c: vec3<f32>;
    if (mode < 0.5) {
        c = lit(surf, v.world, n0);
    } else if (mode > 2.5) {
        c = surf.albedo;
    } else {
        // The page's light and the key together, as toon shaders add them; its two bands, or evenly.
        let mean = (g.above.rgb + g.around.rgb * 2.0 + g.below.rgb) * 0.25;
        let whole = mean + g.key.rgb / 3.14159;
        // (Its colours were chosen for a light of one.)
        var light = whole * min(1.0, 1.08 / max(whole.r, max(whole.g, whole.b)));
        if (mode < 1.5) {
            light *= mix(material.shade.rgb, vec3<f32>(1.0), toon_band(dot(surf.n, g.key_dir.xyz), material.shade.w, material.toon.x));
        }
        c = surf.albedo * light;
        var matte = surf;
        matte.rough = 0.9;
        matte.metal = 0.0;
        c += edges(matte, v.world, view, nv, vec3<f32>(0.03)) * 0.7;
        if (s.rim.w > 0.001) {
            c += g.key.rgb * ggx(surf.n, view, g.key_dir.xyz, surf.rough, vec3<f32>(0.04)) * s.rim.w;
        }
        if (mode < 1.5 && smoothness > 0.001) {
            c += g.key.rgb * ggx(surf.n, view, g.key_dir.xyz, surf.rough, mix(vec3<f32>(0.04), surf.albedo, surf.metal)) * 0.6;
        }
    }
    c += material.emission.rgb * select(vec3<f32>(1.0), glow, material.emission.w > 0.5);
    c = mix(c, s.fill.rgb, s.fill.w);
    c += s.rim.rgb * pow(1.0 - nv, 2.2);
    if (s.how.x > 0.0) {
        let e = 1.0 - smoothstep(0.0, 0.055 * max(s.edge.w, 0.01), l);
        c = mix(c, s.edge.rgb, saturate(e * 1.6)) + s.edge.rgb * e * e;
    }
    let a = s.how.z * select(1.0, base.a, material.params.y > 1.5);
    return vec4<f32>(c * a, a);
}
