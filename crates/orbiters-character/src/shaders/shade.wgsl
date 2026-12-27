// How an avatar's materials take light: shared by a project's preview and the character on Home.

// A normal picture's normal in the frame the UVs make on screen (no tangents needed): Schüler's cotangent frame. `packed` is
// Unity's, of which only x and y count; the picture's rows run against Unity's v.
fn bumped(n: vec3<f32>, world: vec3<f32>, uv: vec2<f32>, packed: vec2<f32>, scale: f32) -> vec3<f32> {
    let dp1 = dpdx(world);
    let dp2 = dpdy(world);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let p2 = cross(dp2, n);
    let p1 = cross(n, dp1);
    // The gradients of u and of the picture's row, whatever way the triangle faces.
    let sgn = select(1.0, -1.0, dot(n, cross(dp1, dp2)) < 0.0);
    let t = (p2 * duv1.x + p1 * duv2.x) * sgn;
    let b = (p2 * duv1.y + p1 * duv2.y) * sgn;
    let inv = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
    let xyz = unpacked(packed, scale);
    return normalize(t * inv * xyz.x - b * inv * xyz.y + n * xyz.z);
}

// Unity's UnpackScaleNormal.
fn unpacked(packed: vec2<f32>, scale: f32) -> vec3<f32> {
    let xy = (packed * 2.0 - 1.0) * scale;
    return vec3<f32>(xy, max(sqrt(max(1.0 - dot(xy, xy), 0.0)), 0.05));
}

// Unity's output below the highlights (its Scene view has no tone mapping), then Khronos PBR Neutral's shoulder so
// that what Unity would clip rolls off instead.
fn shoulder(c: vec3<f32>) -> vec3<f32> {
    let start = 0.8;
    let desaturation = 0.15;
    let peak = max(c.r, max(c.g, c.b));
    if (peak < start) {
        return c;
    }
    let d = 1.0 - start;
    let new_peak = 1.0 - d * d / (peak + d - start);
    let g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return mix(c * (new_peak / peak), vec3<f32>(new_peak), g);
}

// A toon shader's two bands on the half-Lambert term: 0 the shadowed one, 1 the lit one.
fn toon_band(nl: f32, border: f32, blur: f32) -> f32 {
    let half_blur = max(blur, 0.002) * 0.5;
    return smoothstep(border - half_blur, border + half_blur, nl * 0.5 + 0.5);
}
