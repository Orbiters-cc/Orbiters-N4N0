// A background's picture as its finish sees it, whole, for fireworks to be laid over: its alpha says how much of a pixel is theirs.
@fragment
fn fs_main(in: Full) -> @location(0) vec4f {
  return vec4f(seen(vec2f(in.uv.x, 1.0 - in.uv.y)), 0.0);
}
