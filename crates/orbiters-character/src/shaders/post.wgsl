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
fn down(uv: vec2<f32>, first: bool) -> vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(src));
    var c = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            var s = textureSampleLevel(src, samp, uv + vec2<f32>(f32(x), f32(y)) * px * 1.5, 0.0).rgb;
            if (first) {
                let l = max(s.r, max(s.g, s.b));
                s *= smoothstep(0.95, 2.0, l) / (1.0 + l * 0.12);
            }
            c += s;
        }
    }
    return vec4<f32>(c / 9.0, 0.0);
}
@fragment
fn fs_bright(q: Q) -> @location(0) vec4<f32> {
    return down(q.uv, true);
}
@fragment
fn fs_down(q: Q) -> @location(0) vec4<f32> {
    return down(q.uv, false);
}
@fragment
fn fs_up(q: Q) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(extra));
    var c = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            c += textureSampleLevel(extra, samp, q.uv + vec2<f32>(f32(x), f32(y)) * px, 0.0).rgb;
        }
    }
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
    let s = textureSampleLevel(src, samp, q.uv, 0.0);
    var light = s.rgb;
    var a = saturate(s.a);
    if (g.rich.x > 0.0 && a > 0.0) {
        // Its dither goes in the mean of four by four places round this one, all alike: every turn of it once, in nine looks.
        let px = 1.0 / vec2<f32>(textureDimensions(open));
        let on = q.uv / px - 0.5;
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
    if (g.behind[0].w > 0.0) {
        light += textureSampleLevel(extra, samp, q.uv, 0.0).rgb * g.behind[0].w;
    }
    let at = q.uv * g.size.xy;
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
