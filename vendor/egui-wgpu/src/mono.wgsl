// Orbiters - N4N0: pictures in the one colour of the retro theme (`mono.rs`). Put after `egui.wgsl` in a module of its own, so
// that what is drawn without the theme is compiled and drawn as it always was.

/// The colour (gamma, 0-1).
@group(2) @binding(0) var<uniform> r_mono: vec4<f32>;

/// As the menus around VRChat's do it (`retro_ramp`): from nearly black through the colour to nearly white, a dim picture's
/// shadows opened up a little first.
fn in_mono(c: vec4<f32>) -> vec4<f32> {
    let light = pow(clamp(dot(c.rgb / max(c.a, 0.001), vec3<f32>(0.299, 0.587, 0.114)), 0.0, 1.0), 0.8);
    let full = r_mono.rgb;
    let low = mix(full * 0.06, full, pow(min(light / 0.55, 1.0), 1.7));
    let shade = mix(low, full + (vec3<f32>(1.0) - full) * 0.72, max((light - 0.55) / 0.45, 0.0));
    return vec4<f32>(shade * c.a, c.a);
}

@fragment
fn fs_mono_linear_framebuffer(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = in_mono(in.color * sample_texture(in));
    return vec4<f32>(linear_from_gamma_rgb(dither_interleaved(c.rgb, 256.0, in.position)), c.a);
}

@fragment
fn fs_mono_gamma_framebuffer(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = in_mono(in.color * sample_texture(in));
    return vec4<f32>(dither_interleaved(c.rgb, 256.0, in.position), c.a);
}
