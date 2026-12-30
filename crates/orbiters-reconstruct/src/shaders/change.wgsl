// One set of splats becomes another behind a wave of light that runs outward from a point (crate::change_gpu). The buffer holds both, the
// ones that go first. `keep` puts by what every splat is, once; `change` writes what each one is now: before the wave the old ones as they
// are, behind it the new ones, and in its band both, small, bright and a little lifted. What lies low does not move: the ground stays still.

struct Change {
    // Where the wave starts (the feet), and how far its front has come: this, its band and its end are in the logarithm of the distance (1 m added).
    center: vec3<f32>,
    front: f32,
    // Its light's colour, and how wide its band is.
    light: vec3<f32>,
    band: f32,
    // How far up a splat goes in the band, and how strong the light is there.
    lift: f32,
    glow: f32,
    // The splats that go come first: that many. All of them.
    split: u32,
    splats: u32,
    // The sky map's width (0: none), and how far the new sky has come from the horizon (0 to 1).
    sky_width: u32,
    sky: f32,
    // Where it ends: what is further goes with the end.
    end: f32,
    pad: f32,
}

@group(0) @binding(0) var<uniform> change: Change;
// crate::gaussians::Gaussians::pack: centre, log scales, rotation, opacity, colour (11 to 13), two more.
@group(0) @binding(1) var<storage, read_write> params: array<f32>;
// What each splat is, six words: its centre, its opacity and first scale, its other scales, its colour.
@group(0) @binding(2) var<storage, read_write> kept: array<u32>;
// The old sky's texels, then the new one's; and the map drawn.
@group(0) @binding(3) var<storage, read> skies: array<u32>;
@group(0) @binding(4) var<storage, read_write> sky: array<vec4<f32>>;

const PARAM: u32 = 16u;
const KEPT: u32 = 6u;
// An opacity nothing draws.
const GONE: f32 = -20.0;

fn splat_of(id: vec3<u32>, groups: vec3<u32>) -> u32 {
    return id.x + id.y * groups.x * 256u;
}

@compute @workgroup_size(256)
fn keep(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = splat_of(id, groups);
    if (i >= change.splats) {
        return;
    }
    let p = i * PARAM;
    let k = i * KEPT;
    kept[k] = bitcast<u32>(params[p]);
    kept[k + 1u] = bitcast<u32>(params[p + 1u]);
    kept[k + 2u] = bitcast<u32>(params[p + 2u]);
    kept[k + 3u] = pack2x16float(vec2(params[p + 10u], params[p + 3u]));
    kept[k + 4u] = pack2x16float(vec2(params[p + 4u], params[p + 5u]));
    kept[k + 5u] = pack4x8unorm(vec4(params[p + 11u], params[p + 12u], params[p + 13u], 0.0));
}

// A number of its own for each splat, 0 to 1.
fn own(i: u32) -> f32 {
    var x = i * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return f32((x >> 22u) ^ x) / 4294967295.0;
}

@compute @workgroup_size(256)
fn change_splats(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = splat_of(id, groups);
    if (i >= change.splats) {
        return;
    }
    let p = i * PARAM;
    let k = i * KEPT;
    let mean = vec3(bitcast<f32>(kept[k]), bitcast<f32>(kept[k + 1u]), bitcast<f32>(kept[k + 2u]));
    let first = unpack2x16float(kept[k + 3u]);
    let scales = vec3(first.y, unpack2x16float(kept[k + 4u]));
    let color = unpack4x8unorm(kept[k + 5u]).xyz;
    let away = mean - change.center;
    // Along the floor first, then up what stands: a height counts for less than a distance.
    let far = min(log(1.0 + length(vec3(away.x, away.y * 0.7, away.z))), change.end);
    // 0 before the wave, 1 behind it. Its edge is not a line: each splat a little sooner or later than its neighbours.
    let mine = own(i);
    let through = clamp((change.front - far) / change.band - mine * 0.35, 0.0, 0.65) / 0.65;
    let new_one = i >= change.split;
    // (Both are there where the light is brightest: it is what is seen of the wave.)
    let here = select(1.0 - smoothstep(0.35, 0.75, through), smoothstep(0.25, 0.65, through), new_one);
    // (Multiplied out: `pow` of what is under 0 is no number on Direct3D.)
    let middle = (through - 0.5) / 0.2;
    // A third of them carry the light, the others a breath of it: an edge of sparks, not a white wall.
    let lit = exp(-middle * middle) * step(0.0001, through) * step(through, 0.9999) * select(0.15, 1.0, fract(mine * 7.3) < 0.35);
    let opacity = clamp(1.0 / (1.0 + exp(-first.x)) * here, 0.0, 0.9999);
    params[p + 10u] = select(log(opacity / (1.0 - opacity)), GONE, opacity < 0.004);
    let small = log(mix(0.35, 1.0, here));
    params[p + 3u] = scales.x + small;
    params[p + 4u] = scales.y + small;
    params[p + 5u] = scales.z + small;
    // What is low stays where it is.
    let up = lit * change.lift * smoothstep(0.25, 1.2, away.y);
    params[p] = mean.x;
    params[p + 1u] = mean.y + up;
    params[p + 2u] = mean.z;
    let bright = mix(color, change.light, clamp(lit * change.glow, 0.0, 1.0));
    params[p + 11u] = bright.x;
    params[p + 12u] = bright.y;
    params[p + 13u] = bright.z;
}

@compute @workgroup_size(256)
fn change_sky(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = splat_of(id, groups);
    let height = change.sky_width / 2u;
    let texels = change.sky_width * height;
    if (i >= texels) {
        return;
    }
    // How far from the horizon, 0 to 1.
    let row = (f32(i / change.sky_width) + 0.5) / f32(height);
    let away = abs(row - 0.5) * 2.0;
    let t = clamp((change.sky * 1.3 - away) / 0.3, 0.0, 1.0);
    let old = unpack4x8unorm(skies[i]).xyz;
    let new_one = unpack4x8unorm(skies[texels + i]).xyz;
    let lit = 4.0 * t * (1.0 - t) * 0.4 * change.glow;
    sky[i] = vec4(mix(mix(old, new_one, smoothstep(0.0, 1.0, t)), change.light, lit), 0.0);
}
