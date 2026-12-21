// Light on the stitches: their shadows, how enclosed each point is, the yarn's sheen and fuzz; the circle of confusion
// for the lens in alpha.
@group(0) @binding(1) var ta: texture_2d<f32>;
@group(0) @binding(2) var tb: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;

fn height_at(xy: vec2f) -> f32 {
  return (textureSampleLevel(ta, smp, gl_tex(uv_of(xy)), 0.0).a - 0.5) / 0.9;
}

fn hairs(p: vec2f, cell_size: f32, wpp: f32) -> f32 {
  let c = floor(p / cell_size);
  var cover = 0.0;
  for (var j = -1; j <= 1; j++) {
    for (var i = -1; i <= 1; i++) {
      let id = c + vec2f(f32(i), f32(j));
      if (hash(id * 1.37 + 3.1) > 0.4) {
        continue;
      }
      let o = (id + vec2f(hash(id + 1.7), hash(id + 9.2))) * cell_size;
      let ang = hash(id + 4.4) * PI * 2.0;
      let dir = vec2f(cos(ang), sin(ang));
      let nrm = vec2f(-dir.y, dir.x);
      let len = cell_size * (0.55 + hash(id + 2.2) * 0.9);
      let d = p - o;
      let t = dot(d, dir) / len;
      if (t < -0.5 || t > 0.5) {
        continue;
      }
      let bend = (hash(id + 6.6) - 0.5) * 0.7 * len;
      let off = dot(d, nrm) - bend * (1.0 - 4.0 * t * t) - sin(t * 9.0 + hash(id) * 6.0) * 0.5;
      let line = 1.0 - smoothstep(0.3, 1.0, abs(off) / wpp);
      cover = max(cover, line * (1.0 - smoothstep(0.3, 0.5, abs(t))) * (0.5 + 0.5 * hash(id + 8.1)));
    }
  }
  return cover;
}

@fragment
fn fs_main(@builtin(position) at: vec4f, @location(0) uv: vec2f) -> @location(0) vec4f {
  let stitch = k.cam.y;
  let frag = uv * k.frame.xy;
  let px = vec2i(at.xy);
  let ga = textureLoad(ta, px, 0);
  let gb = textureLoad(tb, px, 0);
  let albedo = ga.rgb * ga.rgb;
  let h0 = (ga.a - 0.5) / 0.9;
  let nxy = gb.xy * 2.0 - 1.0;
  let n = vec3f(nxy, sqrt(max(0.0, 1.0 - dot(nxy, nxy))));
  let ang = gb.z * PI;
  let ft = vec3f(cos(ang), sin(ang), 0.0);
  let cavity = gb.w;

  let here = plane_at(frag);
  let p = here.p;
  let wpp = max(length(fwidth(p.xy)), 1e-3);
  let v = normalize(cam_pos() - p);
  let l = normalize(k.light.xyz);
  let l2 = normalize(l.xy);
  let tan_e = l.z / max(length(l.xy), 1e-3);

  var shadow = 1.0;
  var s = stitch * 0.035;
  for (var i = 0; i < 14; i++) {
    let hs = height_at(p.xy + l2 * s);
    let ray_h = h0 + s * tan_e / stitch;
    let diff = (ray_h - hs) * stitch;
    shadow = min(shadow, clamp(0.5 + diff / (0.32 * s + 0.08 * stitch), 0.0, 1.0));
    s += stitch * (0.03 + 0.011 * f32(i));
  }
  shadow = shadow * shadow * (3.0 - 2.0 * shadow);

  let rot = hash(frag) * PI * 2.0;
  var occ = 0.0;
  for (var i = 0; i < 12; i++) {
    let a = rot + f32(i) * 2.39996;
    let rad = (0.05 + 0.4 * f32(i) / 11.0) * stitch;
    let hs = height_at(p.xy + vec2f(cos(a), sin(a)) * rad);
    occ += clamp((hs - h0) * stitch / (rad * 0.6 + 0.02 * stitch), 0.0, 1.0) * mix(1.0, 0.55, f32(i) / 11.0);
  }
  let ao = clamp(1.0 - occ / 12.0 * 1.05, 0.0, 1.0);

  let ndl = dot(n, l);
  let wrap = clamp((ndl + 0.5) / 1.5, 0.0, 1.0);
  let diffuse = pow(wrap, 1.3);
  let sss = pow(albedo, vec3f(1.4)) * clamp(0.6 - ndl, 0.0, 1.0) * 0.22;
  let tt = normalize(ft - n * dot(n, ft) + vec3f(0.0, 0.0, 1e-4));
  let hv = normalize(l + v);
  let th = dot(tt, hv);
  let aniso = pow(sqrt(max(0.0, 1.0 - th * th)), 12.0);
  let lit = smoothstep(-0.2, 0.4, ndl);
  let sheen = k.light.w;
  let spec = (albedo * 0.6 + 0.06) * aniso * 0.4 * sheen * lit;
  let rim = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 3.0);
  let sheen_rim = mix(albedo, vec3f(1.0), 0.4) * rim * 0.7 * sheen * clamp(ndl + 0.6, 0.0, 1.0);

  let sky = mix(vec3f(0.1, 0.1, 0.115), vec3f(0.2, 0.2, 0.215), n.z * 0.5 + 0.5) * mix(1.0, 1.6, k.accent.w);
  var col = albedo * sky * ao * cavity;
  col += albedo * diffuse * shadow * 1.2 * mix(0.65, 1.0, ao) * cavity;
  col += sss * mix(0.5, 1.0, ao);
  col += (spec + sheen_rim) * shadow * ao;

  let fuzz = k.offset.w;
  let hair = hairs(p.xy + k.offset.xy + vec2f(sin(k.cam.z * 0.4) * 0.3, 0.0), stitch * 0.5, wpp) * fuzz;
  let hair_col = mix(albedo, vec3f(1.0), 0.1) * (0.5 + 0.9 * clamp(l.z * 0.7 + 0.4, 0.0, 1.0)) * mix(0.6, 1.0, shadow);
  col = mix(col, hair_col * 1.1, hair * 0.4);

  let focus = plane_at(k.lens.xy);
  let coc = clamp(k.lens.z * 3.4 * (1.0 - focus.depth / here.depth), -1.0, 1.0);
  return vec4f(col, coc);
}
