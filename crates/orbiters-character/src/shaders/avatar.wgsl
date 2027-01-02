// Nothing of the piece can be missing: it is of one that has no holes, and the body is whole. Without a `discard` the card knows what
// is hidden before it shades it.
override whole: bool = false;

@group(1) @binding(0) var<storage, read> palette: array<mat4x4<f32>>;
// Two for each corner a face moves, after two of nothing.
@group(1) @binding(1) var<storage, read> morph: array<vec4<f32>>;
@group(1) @binding(2) var<storage, read> skins: array<Skin>;

// Light along the edges, of the material's own shader (`format::Rim`).
struct Rim {
    // Its colour, linear; how much of it at most.
    color: vec4<f32>,
    // Whether the measure is 1 at the edge, its power; where the rim begins on it, and where it is whole.
    shape: vec4<f32>,
    // How it is laid (0 added, 1 in place of, 2 times, 3 both, 4 screen), how much it is of the surface's colour; how much takes the
    // light with it, how much glows.
    lay: vec4<f32>,
    // How much the key light counts, where it begins to and where it is whole; 1 an S and not a line, 2 more with a picture, and 4 more
    // with a ball.
    light: vec4<f32>,
};
struct Material {
    color: vec4<f32>,
    st: vec4<f32>,
    // Cutoff, alpha (0 opaque, 1 cut out, 2 blended, 3 added, 4 screen, 5 multiplied, 6 twice that), has a picture, shading (0 lit, 1 toon, 2 flat, 3 unlit).
    params: vec4<f32>,
    // Metallic, smoothness, the normal picture's strength, has a metallic and smoothness picture.
    look: vec4<f32>,
    // Has an emission picture.
    emission: vec4<f32>,
    // Toon: the shadowed band's tint; its border.
    shade: vec4<f32>,
    // The border's softness; has a normal picture; how many rims; how much of what is behind the body shows through.
    toon: vec4<f32>,
    rims: array<Rim, 2>,
};
@group(2) @binding(0) var<uniform> material: Material;
@group(2) @binding(1) var picture: texture_2d<f32>;
@group(2) @binding(2) var picture_samp: sampler;
@group(2) @binding(3) var normal_map: texture_2d<f32>;
@group(2) @binding(4) var surface_map: texture_2d<f32>;
@group(2) @binding(5) var emission_map: texture_2d<f32>;
@group(2) @binding(6) var tint_a: texture_2d<f32>;
@group(2) @binding(7) var tint_b: texture_2d<f32>;
@group(2) @binding(8) var ball: texture_2d<f32>;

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
    // (The same to the last bit whichever of these draws it: what was laid down first is met again.)
    @invariant @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    // Where it is on the body at rest, in hip heights.
    @location(4) rest: vec3<f32>,
    @location(5) @interpolate(flat) inst: u32,
    // What gets here of the light from behind: it changes slowly over a body.
    @location(6) passing: vec3<f32>,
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
    var o = place(i, inst);
    o.passing = vec3<f32>(passes(o.world, g.rim_l_dir.xyz), passes(o.world, g.rim_r_dir.xyz), passes(o.world, normalize(o.world - g.cam.xyz)));
    return o;
}
@vertex
fn vs_shadow(i: In, @builtin(instance_index) inst: u32) -> V {
    var o = place(i, inst);
    o.clip = g.light_vp * vec4<f32>(o.world, 1.0);
    return o;
}
// What has no holes, its depth alone: before it is shaded, or for a body one can see through.
@vertex
fn vs_first(i: In, @builtin(instance_index) inst: u32) -> @invariant @builtin(position) vec4<f32> {
    return place(i, inst).clip;
}
@fragment
fn fs_first() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}
// What throws a shadow and has no holes: its place alone.
@vertex
fn vs_shadow_whole(i: In, @builtin(instance_index) inst: u32) -> @builtin(position) vec4<f32> {
    return g.light_vp * vec4<f32>(place(i, inst).world, 1.0);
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
fn holes(a: f32, least: f32) -> bool {
    return material.params.y > 0.5 && a < least;
}

@fragment
fn fs_shadow(v: V) {
    let a = color_at(v.uv).a;
    // (Light that lies over something throws none.)
    if (material.params.y > 2.5 || left(skins[v.inst], v.rest) <= 0.0 || holes(a, select(material.params.x, 0.5, material.params.y > 1.5))) {
        discard;
    }
}

fn ramp(x: f32, begins: f32, whole: f32, least: f32) -> f32 {
    let wide = whole - begins;
    return saturate((x - begins) / (max(abs(wide), least) * select(1.0, -1.0, wide <= 0.0)));
}
// A matcap: the colour of a ball where its surface faces the way this one does, as one sees them.
fn ball_at(n: vec3<f32>, view: vec3<f32>) -> vec4<f32> {
    let up = normalize(vec3<f32>(0.0, 1.0, 1e-5) - view * view.y);
    return textureSample(ball, picture_samp, vec2<f32>(0.5 + 0.495 * dot(cross(view, up), n), 0.5 - 0.495 * dot(up, n)));
}
// Lays a rim on the surface: what of it glows, and how much of it is there. `nl`: 0 turned away from the key light, 1 towards it.
fn rimmed(r: Rim, tint: vec4<f32>, nv: f32, nl: f32, albedo: ptr<function, vec3<f32>>) -> vec4<f32> {
    let x = pow(max(abs(r.shape.x - nv), 1e-4), r.shape.y);
    // Never sharper than a pixel: in a headset such an edge would crawl.
    let k = ramp(x, r.shape.z, r.shape.w, max(fwidth(x), 1e-4));
    let there = mix(k, k * k * (3.0 - 2.0 * k), r.light.w % 2.0) * mix(1.0, ramp(nl, r.light.y, r.light.z, 1e-3), r.light.x) * r.color.a * tint.a;
    let base = *albedo;
    let c = r.color.rgb * tint.rgb * mix(vec3<f32>(1.0), base, r.lay.y);
    var to = base + c;
    if (r.lay.x > 3.5) {
        to = 1.0 - (1.0 - base) * (1.0 - c);
    } else if (r.lay.x > 2.5) {
        to = base + base * c;
    } else if (r.lay.x > 1.5) {
        to = base * c;
    } else if (r.lay.x > 0.5) {
        to = c;
    }
    *albedo = max(mix(base, to, there * r.lay.z), vec3<f32>(0.0));
    return vec4<f32>(c * (there * r.lay.w), there * saturate(max(r.lay.z, r.lay.w)));
}

// A broad window above, a darker strip along the horizon and the page
// reflected below it. The bands blur with roughness. Metal returns the
// colour of the surface in the reflection, with almost no diffuse light.
fn highlights(s: Surf, v: vec3<f32>, nv: f32, gloss: f32, refl: f32, spec: f32) -> vec3<f32> {
    let f0 = mix(vec3<f32>(0.04 * gloss), s.albedo, s.metal);
    let r = reflect(-v, s.n);
    let blur = s.rough * s.rough;
    let sky = smoothstep(0.06 - blur, 0.24 + blur, r.y);
    let floor_light = 1.0 - smoothstep(-0.45 - blur, -0.15 + blur, r.y);
    let panel = smoothstep(0.45 - blur, 0.66 + blur, abs(r.x));
    let env = g.above.rgb * (sky * 1.8) + g.below.rgb * floor_light + g.around.rgb * (0.18 + panel);
    let fresnel = mix(f0, vec3<f32>(max(s.metal, gloss)), pow(1.0 - nv, 5.0));
    let reflected = env * fresnel * refl * (1.0 - 0.65 * s.rough) * mix(0.25, 1.0, passing.z);
    return reflected + g.key.rgb * ggx(s.n, v, g.key_dir.xyz, max(0.23, s.rough), f0) * spec * max(gloss, s.metal);
}

fn avatar_light(s: Surf, world: vec3<f32>, geo: vec3<f32>, v: vec3<f32>, nv: f32, gloss: f32, refl: f32, spec: f32) -> vec3<f32> {
    let sh = mix(1.0, shadow_at(world, geo), g.key_dir.w);
    let wrap = saturate((dot(s.n, g.key_dir.xyz) + 0.18) / 1.18);
    let low = mix(0.62, 1.0, smoothstep(0.0, 0.45, world.y / g.root.w));
    let diffuse = (ambient(s.n) + g.around.rgb * 0.2 * nv) * low + g.key.rgb * (wrap * sh / 3.14159);
    let f0 = mix(vec3<f32>(0.04 * gloss), s.albedo, s.metal);
    let rim = edges(s, world, v, nv, f0 * spec);
    return diffuse * s.albedo * (1.0 - s.metal) + rim + highlights(s, v, nv, gloss, refl, spec) * sh;
}

// Light on a surface as film takes it: up to a middle grey as it is, above that less and less, so that white fur in full light
// still has its shape. What glows by itself is not in it.
fn exposed(c: vec3<f32>) -> vec3<f32> {
    let peak = max(c.r, max(c.g, c.b));
    let start = 0.48;
    if (peak <= start) {
        return c;
    }
    let d = 1.0 - start;
    return c * ((1.0 - d * d / (peak + d - start)) / peak);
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
    let flat = normalize(cross(dpdx(v.world), dpdy(v.world)) + vec3<f32>(0.0, 0.0, 1e-12));
    let by_uv = bumped(n0, v.world, v.uv, packed, material.look.z);
    if (!whole && (l <= 0.0 || holes(base.a, material.params.x))) {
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
    // Wet, it shines whatever it is made of.
    let smoothness = max(material.look.y * select(1.0, ms.g, with_ms), s.rim.w * 0.87);
    surf.rough = clamp(mix(0.88, 0.12, smoothness), 0.12, 1.0);
    surf.metal = saturate(material.look.x * select(1.0, ms.r, with_ms));
    let reflection = select(1.0, ms.b, with_ms);
    let specular = select(1.0, ms.a, with_ms);
    let nv = saturate(dot(surf.n, view));
    // (Light laid over something has no edges of its own.)
    passing = v.passing * select(1.0, 0.0, material.params.y > 2.5);
    card = smoothstep(0.22, 0.60, abs(dot(flat, view)) - nv);
    var shine = vec3<f32>(0.0);
    if (material.toon.z > 0.5) {
        let nl = dot(surf.n, g.key_dir.xyz) * 0.5 + 0.5;
        var color = surf.albedo;
        var tint = vec4<f32>(1.0);
        if (material.rims[0].light.w > 1.5) {
            tint = textureSample(tint_a, picture_samp, v.uv);
        }
        if (material.rims[0].light.w > 3.5) {
            tint *= ball_at(surf.n, view);
        }
        var own = rimmed(material.rims[0], tint, nv, nl, &color);
        // (A ball is all over the surface, and no edge.)
        own.a *= select(1.0, 0.0, material.rims[0].light.w > 3.5);
        if (material.toon.z > 1.5) {
            tint = vec4<f32>(1.0);
            if (material.rims[1].light.w > 1.5) {
                tint = textureSample(tint_b, picture_samp, v.uv);
            }
            if (material.rims[1].light.w > 3.5) {
                tint *= ball_at(surf.n, view);
            }
            let more = rimmed(material.rims[1], tint, nv, nl, &color);
            own = vec4<f32>(own.rgb + more.rgb, max(own.a, more.a * select(1.0, 0.0, material.rims[1].light.w > 3.5)));
        }
        surf.albedo = color;
        shine = own.rgb;
        // Where the avatar has a rim of its own, the page's does not wash it out.
        card = max(card, own.a);
    }
    let mode = material.params.w;
    var c: vec3<f32>;
    if (mode < 0.5) {
        c = exposed(avatar_light(surf, v.world, n0, view, nv, smoothness, reflection, specular));
    } else if (mode > 2.5) {
        c = surf.albedo;
    } else {
        // The page's light and the key together, as toon shaders add them; its two bands, or evenly.
        let mean = (g.above.rgb + g.around.rgb * 2.0 + g.below.rgb) * 0.25;
        let whole = mean + g.key.rgb / 3.14159;
        // (Its colours were chosen for a light of one.)
        var light = whole * min(1.0, 0.92 / max(whole.r, max(whole.g, whole.b)));
        if (mode < 1.5) {
            light *= mix(material.shade.rgb, vec3<f32>(1.0), toon_band(dot(surf.n, g.key_dir.xyz), material.shade.w, material.toon.x));
        }
        // As in a film: round toward the light, a little deeper away from it, and no brighter than its colours were chosen for.
        light *= mix(1.0, mix(0.74, 1.08, smoothstep(0.1, 0.9, dot(surf.n, g.key_dir.xyz) * 0.5 + 0.5)), g.above.w);
        c = surf.albedo * light;
        var matte = surf;
        matte.rough = 0.9;
        matte.metal = 0.0;
        c += edges(matte, v.world, view, nv, vec3<f32>(0.03)) * 0.85;
        c = c * (1.0 - surf.metal) + highlights(surf, view, nv, smoothness, reflection, specular);
    }
    c += material.emission.rgb * select(vec3<f32>(1.0), glow, material.emission.w > 0.5) + shine;
    c = mix(c, s.fill.rgb, s.fill.w);
    c += s.rim.rgb * pow(1.0 - nv, 2.2);
    if (!whole && s.how.x > 0.0) {
        let e = 1.0 - smoothstep(0.0, 0.055 * max(s.edge.w, 0.01), l);
        c = mix(c, s.edge.rgb, saturate(e * 1.6)) + s.edge.rgb * e * e;
    }
    let how = material.params.y;
    let a = s.how.z * select(1.0, base.a, how > 1.5) * (1.0 - material.toon.w);
    if (how > 4.5) {
        // (In one number, not for each colour: what is behind keeps its own.)
        return vec4<f32>(0.0, 0.0, 0.0, a * (1.0 - saturate(dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)) * (how - 4.0))));
    }
    if (how > 2.5) {
        return vec4<f32>(c * a, select(0.0, a * saturate(max(c.r, max(c.g, c.b))), how > 3.5));
    }
    return vec4<f32>(c * a, a);
}
