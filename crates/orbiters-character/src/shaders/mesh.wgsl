// Things that are meshes: with a picture, bent and pressed in.
struct Bend { at: vec4<f32>, out: vec4<f32>, turn: vec4<f32> };      // out.w soft
struct Dent { at: vec4<f32>, push: vec4<f32> };                  // at.w reach
struct MeshU { m: mat4x4<f32>, color: vec4<f32>, glow: vec4<f32>, params: vec4<f32>, bends: array<Bend, 4>, dents: array<Dent, 4> }; // params rough metal cut plush
@group(1) @binding(0) var<storage, read> meshes: array<MeshU>;
@group(2) @binding(0) var picture: texture_2d<f32>;
@group(2) @binding(1) var again: sampler;
struct MV { @builtin(position) clip: vec4<f32>, @location(0) world: vec3<f32>, @location(1) nrm: vec3<f32>, @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>, @location(4) @interpolate(flat) inst: u32 };

fn about(v: vec3<f32>, axis: vec3<f32>, a: f32) -> vec3<f32> { return v * cos(a) + cross(axis, v) * sin(a) + axis * dot(axis, v) * (1.0 - cos(a)); }
fn mplace(p0: vec3<f32>, n0: vec3<f32>, uv: vec2<f32>, color: vec4<f32>, inst: u32) -> MV {
  let u = &meshes[inst];
  var p = p0; var n = n0;
  for (var i = 0; i < 4; i++) {
    let b = (*u).bends[i];
    let a = length(b.turn.xyz);
    if (b.out.w <= 0.0 || a < 1e-5) { continue; }
    let k = saturate(dot(p - b.at.xyz, b.out.xyz) / b.out.w);
    let s = a * k * k * (3.0 - 2.0 * k);
    p = b.at.xyz + about(p - b.at.xyz, b.turn.xyz / a, s);
    n = about(n, b.turn.xyz / a, s);
  }
  let q = p; var pushed = n;
  for (var i = 0; i < 4; i++) {
    let d = (*u).dents[i];
    if (d.at.w <= 0.0) { continue; }
    let to = q - d.at.xyz; let r2 = d.at.w * d.at.w;
    let w = exp(-dot(to, to) / r2);
    p += d.push.xyz * w;
    pushed += to * (2.0 * w / r2) * dot(d.push.xyz, n);
  }
  var o: MV;
  o.world = ((*u).m * vec4<f32>(p, 1.0)).xyz;
  let m = (*u).m;
  // The sides' lengths squared undo an uneven size.
  let l = vec3<f32>(dot(m[0], m[0]), dot(m[1], m[1]), dot(m[2], m[2]));
  o.nrm = normalize((m * vec4<f32>(pushed / l, 0.0)).xyz);
  o.uv = uv; o.color = color; o.inst = inst;
  o.clip = g.vp * vec4<f32>(o.world, 1.0);
  return o;
}
@vertex fn vs_mesh(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) uv: vec2<f32>, @location(3) c: vec4<f32>, @builtin(instance_index) i: u32) -> MV { return mplace(p, n, uv, c, i); }
@vertex fn vs_mesh_shadow(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, @location(2) uv: vec2<f32>, @location(3) c: vec4<f32>, @builtin(instance_index) i: u32) -> MV { var o = mplace(p, n, uv, c, i); o.clip = g.light_vp * vec4<f32>(o.world, 1.0); return o; }
@fragment fn fs_mesh_shadow(v: MV) { if (textureSample(picture, again, v.uv).a * v.color.a < meshes[v.inst].params.z) { discard; } }
@fragment fn fs_mesh(v: MV) -> @location(0) vec4<f32> {
  let color = meshes[v.inst].color; let glow = meshes[v.inst].glow; let params = meshes[v.inst].params;
  let t = textureSample(picture, again, v.uv);
  // The surface as it is, turned to the eye: normals follow that, whichever way round the triangles are.
  let eye = normalize(g.cam.xyz - v.world);
  var flat_n = normalize(cross(dpdx(v.world), dpdy(v.world)));
  flat_n *= select(-1.0, 1.0, dot(flat_n, eye) >= 0.0);
  if (t.a * v.color.a < params.z) { discard; }
  var s: Surf;
  s.albedo = t.rgb * v.color.rgb * color.rgb;
  s.n = normalize(v.nrm); s.n *= select(-1.0, 1.0, dot(s.n, flat_n) >= 0.0);
  s.rough = clamp(params.x, 0.05, 1.0); s.metal = params.y;
  var c = lit(s, v.world, s.n);
  // Hair ends catch what comes from the side, and let light into the shade.
  let nv = saturate(dot(s.n, eye));
  c += params.w * s.albedo * (0.30 * pow(1.0 - nv, 2.0) * (g.around.rgb + 0.06 * g.key.rgb) + 0.05 * g.key.rgb * saturate(0.5 - 0.5 * dot(s.n, g.key_dir.xyz)));
  c += glow.rgb * t.rgb;
  let a = color.w;
  return vec4<f32>(c * a, a);
}
