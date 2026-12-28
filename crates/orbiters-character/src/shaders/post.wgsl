// The glow round what is brighter than white, and the finished picture for the page.
@group(1) @binding(0) var src: texture_2d<f32>;
@group(1) @binding(1) var extra: texture_2d<f32>;
// How open each place is (hollow.wgsl).
@group(1) @binding(2) var open: texture_2d<f32>;
struct Q {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};
@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> Q {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: Q;
    o.clip = vec4<f32>(p * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    o.uv = p;
    return o;
}
@fragment
fn fs_bright(q: Q) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(src));
    // The glow's part of the picture is larger than the body's.
    let at = (q.uv * g.halo.zw + g.halo.xy - g.part.xy) * px;
    var c = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let s = textureSampleLevel(src, samp, at + vec2<f32>(f32(x), f32(y)) * px * 1.5, 0.0).rgb;
            let l = max(s.r, max(s.g, s.b));
            c += s * (smoothstep(0.95, 2.0, l) / (1.0 + l * 0.12));
        }
    }
    return vec4<f32>(c / 9.0, 0.0);
}
// The mean of nine looks one and a half pixels apart, in four: each level is half the one before to the pixel (the picture's sides are
// multiples of 32), so the four pixels of a row weigh 1, 1/2, 1/2 and 1, and one look takes two of them.
@fragment
fn fs_down(q: Q) -> @location(0) vec4<f32> {
    let o = 7.0 / 6.0 / vec2<f32>(textureDimensions(src));
    let c = textureSampleLevel(src, samp, q.uv - o, 0.0).rgb + textureSampleLevel(src, samp, q.uv + o, 0.0).rgb
        + textureSampleLevel(src, samp, q.uv + vec2<f32>(o.x, -o.y), 0.0).rgb + textureSampleLevel(src, samp, q.uv + vec2<f32>(-o.x, o.y), 0.0).rgb;
    return vec4<f32>(c * 0.25, 0.0);
}
// The mean of nine looks a pixel apart, in four: the four pixels of a row weigh 1 - f, 1, 1 and f.
@fragment
fn fs_up(q: Q) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(extra));
    let on = q.uv / px - 0.5;
    let f = fract(on);
    let a = 2.0 - f;
    let b = 1.0 + f;
    let lo = (floor(on) - 0.5 + 1.0 / a) * px;
    let hi = (floor(on) + 1.5 + f / b) * px;
    let c = (textureSampleLevel(extra, samp, lo, 0.0).rgb * a.x + textureSampleLevel(extra, samp, vec2<f32>(hi.x, lo.y), 0.0).rgb * b.x) * a.y
        + (textureSampleLevel(extra, samp, vec2<f32>(lo.x, hi.y), 0.0).rgb * a.x + textureSampleLevel(extra, samp, hi, 0.0).rgb * b.x) * b.y;
    return vec4<f32>(textureSampleLevel(src, samp, q.uv, 0.0).rgb + c / 9.0, 0.0);
}

fn coded(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(max(x, vec3<f32>(1e-6)), vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x < vec3<f32>(0.0031308));
}
// The interface is mixed in the screen's own values, light adds up in linear ones. So the picture says in the screen's
// values what the page behind it, about as `behind` tells it, turns into: exact where nothing shows through, where only
// shadow does, and where the page is as told.
@fragment
fn fs_page(q: Q) -> @location(0) vec4<f32> {
    let at = q.uv * g.size.xy;
    let here = at - g.part.xy;
    var s = vec4<f32>(0.0);
    if (all(here > vec2<f32>(0.0)) && all(here < g.part.zw)) {
        s = textureLoad(src, vec2<i32>(here), 0);
    }
    // The ground is under all there is, and not where all of the pixel is covered.
    if (g.ground[2].w > 0.5 && s.a < 1.0) {
        let p = g.ground[0].xyz * at.x + g.ground[1].xyz * at.y + g.ground[2].xyz;
        if (p.z > 0.0) {
            s.a += ground_at(p.xy / p.z) * (1.0 - s.a);
        }
    }
    var light = s.rgb;
    var a = saturate(s.a);
    if (g.rich.x > 0.0 && a > 0.0 && any(s.rgb > vec3<f32>(0.0))) {
        // Its dither goes in the mean of four by four places round this one, all alike: every turn of it once, in nine looks.
        let px = 1.0 / vec2<f32>(textureDimensions(open));
        let on = here * 0.5 - 0.5;
        let f = fract(on);
        let first = floor(on) - 1.0;
        var o = 0.0;
        for (var i = 0; i < 9; i++) {
            let k = vec2<i32>(i % 3, i / 3);
            let w = select(select(1.0 + f, vec2<f32>(1.0), k == vec2<i32>(1)), 2.0 - f, k == vec2<i32>(0));
            let at = select(select(3.5 + f / (1.0 + f), vec2<f32>(2.5), k == vec2<i32>(1)), 0.5 + 1.0 / (2.0 - f), k == vec2<i32>(0));
            o += textureSampleLevel(open, samp, (first + at) * px, 0.0).r * w.x * w.y / 16.0;
        }
        // Not what shines by itself; and light goes to and fro in a hollow of a light colour.
        let peak = max(s.r, max(s.g, s.b));
        o = mix(1.0, o, g.rich.x * (1.0 - smoothstep(0.95, 1.8, peak)));
        light *= o / (1.0 - saturate(s.rgb / max(s.a, 0.05)) * (1.0 - o) * 0.25);
    }
    let glow_at = (at - g.halo.xy) / g.halo.zw;
    if (g.behind[0].w > 0.0 && all(glow_at > vec2<f32>(0.0)) && all(glow_at < vec2<f32>(1.0))) {
        light += textureSampleLevel(extra, samp, glow_at, 0.0).rgb * g.behind[0].w;
    }
    // Most of the picture is empty. As little light as this over the page is less than half a step of the screen's darkest values,
    // and what the page's own light would turn into there ([`shoulder`]) only counts where it is very bright.
    let bright = max(max(g.behind[0].rgb, g.behind[1].rgb), max(g.behind[2].rgb, g.behind[3].rgb));
    if (a == 0.0 && g.flash.w == 0.0 && all(light < vec3<f32>(1.4e-4)) && all(bright < vec3<f32>(0.79))) {
        return vec4<f32>(0.0);
    }
    let off = (at - g.lens.xy) / g.lens.z * vec2<f32>(1.3, 0.9);
    light += g.flash.rgb * g.flash.w * 0.4 * exp(-dot(off, off) * 3.0);
    let e = max(g.edge, vec4<f32>(0.001));
    let m = smoothstep(0.0, e.x, at.x) * smoothstep(0.0, e.y, at.y) * smoothstep(0.0, e.z, g.size.x - at.x) * smoothstep(0.0, e.w, g.size.y - at.y);
    light *= m;
    a *= m;
    let page = mix(mix(g.behind[0].rgb, g.behind[1].rgb, q.uv.x), mix(g.behind[2].rgb, g.behind[3].rgb, q.uv.x), q.uv.y);
    let through = 1.0 - pow(1.0 - a, 1.0 / 2.2);
    let under = coded(page) * (1.0 - through);
    var c = coded(shoulder(light + page * (1.0 - a))) - under;
    let grain = (fract(52.9829189 * fract(dot(q.clip.xy, vec2<f32>(0.06711056, 0.00583715)))) - 0.5) / 255.0;
    c += grain * step(0.002, a + max(light.r, max(light.g, light.b)));
    return vec4<f32>(max(c, vec3<f32>(0.0)), through);
}
