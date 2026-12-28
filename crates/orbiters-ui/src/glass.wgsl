// The glass of `glass.rs`, after `backdrop.rs`' shader (`c`, `blurred`, `srgb_to_linear`). Positions are pixels of the area,
// y down. The optics are ported from rust-glass by Mohammad Amara (commit a78cf8ddbeeaf3081851a874dc2c3fa1b2b5f2d9), MIT
// licence: see the head of `glass.rs`.

struct G {
    // The area's size, pixels per point, how much of it there is.
    frame: vec4<f32>,
    // The panel's middle and half its size.
    body: vec4<f32>,
    // Its corners' radius, the width of its curved edge, how far that bends, how far red and blue part.
    lens: vec4<f32>,
    // The ring that bends outwards: how far, how wide; the blur (pixels of the copy); the share of it at the outline.
    outer: vec4<f32>,
    // What black and white turn into, how fast brightness rises, how strongly colours come through.
    tone: vec4<f32>,
    // The surface's own colour, how much of it.
    tint: vec4<f32>,
    // The rim's light, the share of it on every side, its width; the light gathered inside the far edge.
    rim: vec4<f32>,
    // Towards the light; the luminance nothing exceeds; how far inside the edge's light reaches.
    light: vec4<f32>,
    // The flat inside (corners); nowhere when empty.
    inside: vec4<f32>,
    // A part of it: its corners; where it fades in from and to (heights), or the radius of a disc; the shape of its corners
    // (squircle, rounded, bevel, rabbet, sharp).
    part: vec4<f32>,
    ramp: vec4<f32>,
    // What is there where the window has nothing (its desktop shows): a colour, how opaque; 1 where the window has a ground everywhere.
    veil: vec4<f32>,
};
@group(1) @binding(0) var<uniform> g: G;

struct B {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec2<f32>,
};

fn placed(p: vec2<f32>) -> B {
    let q = p / g.frame.xy;
    var o: B;
    o.pos = vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
    o.p = p;
    return o;
}

fn corner(i: u32) -> vec2<f32> {
    return vec2<f32>(f32(i & 1u), f32(i >> 1u));
}

// A strip around the flat inside, its corners in turn, each outside then inside, back to the first; without an inside, all.
@vertex
fn vs_edge(@builtin(vertex_index) i: u32) -> B {
    let lo = g.body.xy - g.body.zw - 1.5;
    let hi = g.body.xy + g.body.zw + 1.5;
    if (g.inside.z <= g.inside.x) {
        return placed(mix(lo, hi, corner(min(i, 3u))));
    }
    let k = (i / 2u) % 4u;
    let q = vec2<f32>(f32(k == 1u || k == 2u), f32(k >= 2u));
    if (i % 2u == 0u) {
        return placed(mix(lo, hi, q));
    }
    return placed(mix(g.inside.xy, g.inside.zw, q));
}

@vertex
fn vs_inside(@builtin(vertex_index) i: u32) -> B {
    return placed(mix(g.inside.xy, g.inside.zw, corner(i)));
}

@vertex
fn vs_part(@builtin(vertex_index) i: u32) -> B {
    return placed(mix(g.part.xy, g.part.zw, corner(i)));
}

// The distance to the outline (its corners as `looks.rs` draws them; a superellipse of exponent 4 as `paint.rs`' squircle) and
// its outward normal.
fn outline(p: vec2<f32>) -> vec3<f32> {
    let half = g.body.zw;
    let r = max(min(g.lens.x, min(half.x, half.y)), 0.001);
    let rel = p - g.body.xy;
    let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), rel >= vec2<f32>(0.0));
    let q = abs(rel) - (half - vec2<f32>(r));
    let shape = g.ramp.w;
    let in_corner = q.x > 0.0 && q.y > 0.0;
    if (shape > 2.5 && shape < 3.5) {
        // A notch: the two sides of it, or its inner corner.
        if (in_corner) {
            if (q.x < q.y) {
                return vec3<f32>(q.x, s.x, 0.0);
            }
            return vec3<f32>(q.y, 0.0, s.y);
        }
        let side = max(q.x - r, q.y - r);
        if (q.x > 0.0 && q.y > side) {
            return vec3<f32>(q.y, 0.0, s.y);
        }
        if (q.y > 0.0 && q.x > side) {
            return vec3<f32>(q.x, s.x, 0.0);
        }
        let away = length(q);
        if (q.x <= 0.0 && q.y <= 0.0 && -away > side) {
            return vec3<f32>(-away, s * -q / max(away, 1e-4));
        }
    } else if (shape > 1.5 && shape < 2.5) {
        let cut = (q.x + q.y - r) * 0.70710678;
        if (cut > max(q.x - r, q.y - r)) {
            return vec3<f32>(cut, s * 0.70710678);
        }
    } else if (shape > 0.5 && shape < 1.5 && in_corner) {
        let l = max(length(q), 1e-4);
        return vec3<f32>(l - r, s * q / l);
    } else if (shape < 0.5 && in_corner) {
        let u = q / r;
        let cube = u * u * u;
        let sum = max(dot(cube, u), 1e-9);
        let l = sqrt(sqrt(sum));
        let slope = cube * (l / sum) / r;
        let gl = max(length(slope), 1e-5);
        return vec3<f32>((l - 1.0) / gl, s * slope / gl);
    }
    let e = q - vec2<f32>(r);
    if (e.x > e.y) {
        return vec3<f32>(e.x, s.x, 0.0);
    }
    return vec3<f32>(e.y, 0.0, s.y);
}

// A quarter circle's profile: 1 at the outline, falling steeply to 0 where the edge ends.
fn bevel(t: f32) -> f32 {
    let u = 1.0 - clamp(t, 0.0, 1.0);
    return 1.0 - sqrt(max(1.0 - u * u, 0.0));
}

fn luma(x: vec3<f32>) -> f32 {
    return dot(x, vec3<f32>(0.299, 0.587, 0.114));
}

// Rises from `lo` at `slope` and flattens out towards `hi`.
fn toned(l: f32, lo: f32, hi: f32, slope: f32) -> f32 {
    let range = max(hi - lo, 0.001);
    if (slope < range) {
        return lo + slope * l + (range - slope) * l * l;
    }
    let r = slope / range;
    return lo + slope * l / pow(1.0 + (r * r * r - 1.0) * l * l * l, 1.0 / 3.0);
}

fn behind(p: vec2<f32>, sigma: f32) -> vec3<f32> {
    let x = blurred(p / g.frame.xy, sigma);
    return x.rgb + g.veil.rgb * (1.0 - x.a);
}

// How opaque the body is at `p`: what the window itself has there hides the desktop, its page's ground no more than the body does.
fn solid(p: vec2<f32>) -> f32 {
    if (g.veil.a >= 1.0) {
        return 1.0;
    }
    return max(g.veil.a, blurred(p / g.frame.xy, g.outer.z).a);
}

// `x` at the opacity `a`, no brighter over a white desktop than `held` leaves it over the window's own.
fn over_desktop(x: vec3<f32>, a: f32) -> vec3<f32> {
    if (a >= 1.0) {
        return x;
    }
    let most = max(pow(g.light.z, 1.0 / 2.2) - (1.0 - a), 0.0) / a;
    return x * min(most / max(max(x.r, max(x.g, x.b)), 1e-4), 1.0);
}

// What comes through the body: brightness is mapped, and colours keep most of their strength against it (all of it would
// leave a bright green a dark, thick one); then the surface's own colour, which follows it.
fn face(x: vec3<f32>) -> vec3<f32> {
    let l = luma(x);
    let t = toned(l, g.tone.x, g.tone.y, g.tone.z);
    let kept = g.tone.w * mix(1.0, min(t / max(l, 0.02), 1.5), 0.7);
    let through = clamp(vec3<f32>(t) + (x - vec3<f32>(l)) * kept, vec3<f32>(0.0), vec3<f32>(1.0));
    return mix(through, g.tint.rgb * (0.86 + 0.26 * l) + 0.05 * l, g.tint.a);
}

// Words are read on it: no part of it is brighter (WCAG's luminance) than they allow. Its hue stays.
fn held(x: vec3<f32>) -> vec3<f32> {
    let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
    // (Most of a dark page is far under it: the usual cubic for sRGB's curve tells, the curve itself only near it.)
    if (dot(x * (x * (x * 0.305306011 + 0.682171111) + 0.012522878), weights) < 0.9 * g.light.z) {
        return x;
    }
    let lin = srgb_to_linear(x);
    let dimmed = lin * min(g.light.z / max(dot(lin, weights), 1e-5), 1.0);
    return select(1.055 * pow(dimmed, vec3<f32>(1.0 / 2.4)) - 0.055, dimmed * 12.92, dimmed <= vec3<f32>(0.0031308));
}

// Half a step of grain: a blur this wide would show its steps on a dark ground.
fn out(x: vec3<f32>, a: f32, p: vec2<f32>) -> vec4<f32> {
    let n = fract(52.9829189 * fract(dot(floor(p), vec2<f32>(0.06711056, 0.00583715)))) - 0.5;
    var rgb = clamp(x + n / 255.0, vec3<f32>(0.0), vec3<f32>(1.0));
    if (c.extra.x > 0.5) {
        rgb = srgb_to_linear(rgb);
    }
    return vec4<f32>(rgb * a, a);
}

// The body at `p`, its edge too, and how much of the pixel it covers.
fn shade(p: vec2<f32>) -> vec4<f32> {
    let o = outline(p);
    let n = o.yz;
    let depth = max(-o.x, 0.0);
    let covered = smoothstep(0.72, -0.72, o.x);
    let ppp = g.frame.z;

    let facing = dot(n, g.light.xy);
    let near = max(facing, 0.0);
    let far = max(-facing, 0.0);

    // The lens: near the outline the page is seen from further inside, right at it from outside.
    let shift = g.outer.x * bevel(depth / max(g.outer.y, 0.5)) - g.lens.z * bevel(depth / max(g.lens.y, 0.5));
    let sigma = g.outer.z * mix(g.outer.w, 1.0, smoothstep(0.0, max(g.lens.y, 1.0), depth));
    // Red and blue part; on the side away from the light they change places, where it leaves the body.
    let parted = g.lens.w * mix(1.0, -0.55, smoothstep(0.0, 0.5, far));
    var x = behind(p + n * shift, sigma);
    if (abs(shift * parted) > 0.35) {
        x.r = behind(p + n * shift * (1.0 + parted), sigma).r;
        x.b = behind(p + n * shift * (1.0 - parted), sigma).b;
    }
    x = face(x);

    // Light gathers inside the far edge, a soft shade inside the near one.
    let e = 1.0 - smoothstep(0.0, max(g.light.w, 1.0), depth);
    x = x * (1.0 - 0.16 * e * e * near);
    x = mix(x, vec3<f32>(1.0), g.rim.w * e * e * far);
    x = held(x);
    let opaque = solid(p);
    x = over_desktop(x, opaque);

    // The rim: a fine line on the outline, brightest towards the light and opposite it, in the colour of what it bends.
    let t = depth / max(g.rim.z, 0.9);
    let line = exp(-t * t);
    let halo = exp(-depth / max(2.0 * ppp, 0.8)) * min(g.rim.w * 2.4, 0.6) * smoothstep(0.0, 0.5, far);
    let way = min(pow(near, 1.6) + pow(far, 1.2), 1.0);
    let lit = (g.rim.y + (1.0 - g.rim.y) * way) * line + way * halo;
    let l = luma(x);
    let colour = min(max(mix(vec3<f32>(l), x, 1.4), vec3<f32>(0.0)) * 1.5 + 0.15, vec3<f32>(1.0));
    x = mix(x, mix(vec3<f32>(1.0), colour, 0.25), clamp(g.rim.x * lit, 0.0, 1.0));
    return vec4<f32>(x, covered * opaque);
}

@fragment
fn fs_edge(in: B) -> @location(0) vec4<f32> {
    let s = shade(in.p);
    return out(s.rgb, s.a * g.frame.w, in.p);
}

@fragment
fn fs_inside(in: B) -> @location(0) vec4<f32> {
    let a = solid(in.p);
    return out(over_desktop(held(face(behind(in.p, g.outer.z))), a), a * g.frame.w, in.p);
}

fn part_at(p: vec2<f32>) -> f32 {
    if (g.ramp.z > 0.0) {
        return clamp(g.ramp.z + 0.5 - length(p - 0.5 * (g.part.xy + g.part.zw)), 0.0, 1.0);
    }
    return clamp((p.y - g.ramp.x) / (g.ramp.y - g.ramp.x), 0.0, 1.0);
}

// The body again over what lies in it: fading in along the height, or a disc of it.
@fragment
fn fs_part(in: B) -> @location(0) vec4<f32> {
    let s = shade(in.p);
    return out(s.rgb, s.a * part_at(in.p) * g.frame.w, in.p);
}

// Where the body is laid in the place of what is there: how much of that goes.
@fragment
fn fs_edge_away(in: B) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, smoothstep(0.72, -0.72, outline(in.p).x) * g.frame.w);
}

@fragment
fn fs_inside_away(in: B) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, g.frame.w);
}

@fragment
fn fs_part_away(in: B) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, smoothstep(0.72, -0.72, outline(in.p).x) * part_at(in.p) * g.frame.w);
}

// What surfaces on the page are drawn with: the background as it comes through, over the whole of a small picture (a fine grain,
// so that its steps do not show enlarged).
@fragment
fn fs_tone(in: V) -> @location(0) vec4<f32> {
    let n = fract(52.9829189 * fract(dot(floor(in.pos.xy), vec2<f32>(0.06711056, 0.00583715)))) - 0.5;
    let x = held(face(blurred(in.uv, g.outer.z).rgb));
    return vec4<f32>(clamp(x + n / 255.0, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// The same with what passes under a page's fixed head over the background, where the head is (`part`): its widest blur for a body
// (`ramp.x` 0), its smallest for an edge, which there is from the head's bar down (`ramp.z` points under its top, of `ramp.y`).
@group(2) @binding(0) var passing_samp: sampler;
@group(2) @binding(1) var passing_wide: texture_2d<f32>;
@group(2) @binding(2) var passing_clear: texture_2d<f32>;
@fragment
fn fs_head(in: V) -> @location(0) vec4<f32> {
    let n = fract(52.9829189 * fract(dot(floor(in.pos.xy), vec2<f32>(0.06711056, 0.00583715)))) - 0.5;
    let q = clamp((in.uv * g.frame.xy - g.part.xy) / max(g.part.zw - g.part.xy, vec2<f32>(0.001)), vec2<f32>(0.0), vec2<f32>(1.0));
    var over = textureSampleLevel(passing_wide, passing_samp, q, 0.0);
    if (g.ramp.x > 0.5) {
        over = mix(over, textureSampleLevel(passing_clear, passing_samp, q, 0.0), smoothstep(4.0, 16.0, q.y * g.ramp.y - g.ramp.z));
    }
    let x = held(face(blurred(in.uv, g.outer.z).rgb * (1.0 - over.a) + over.rgb));
    return vec4<f32>(clamp(x + n / 255.0, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
