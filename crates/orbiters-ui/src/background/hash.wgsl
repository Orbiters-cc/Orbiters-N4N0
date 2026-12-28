// Numbers that look like chance, the same for the same cell on every GPU (whole numbers only). Orbiters' own.
fn hash1(p: vec2f) -> f32 {
  let q = vec2u(vec2i(floor(p)) + vec2i(32768));
  var h = (q.x * 1597334673u) ^ (q.y * 3812015801u);
  h = (h ^ (h >> 15u)) * 2246822519u;
  h = (h ^ (h >> 13u)) * 3266489917u;
  return f32((h ^ (h >> 16u)) & 0xffffffu) / 16777216.0;
}

fn hash2(p: vec2f) -> vec2f {
  return vec2f(hash1(p), hash1(p + vec2f(157.0, 311.0)));
}
