// What a thanks message has where it writes nothing of its own: these before the usual ones. Every function begins at the beginning of a line.

fn extra(i: u32) -> Spark { return usual_extra(i); }
// How dark it is behind the word (x) and the lines (y).
fn breath() -> vec2f { return vec2f(hump(TIMES.x - 0.7, TIMES.x, TIMES.y, TIMES.y + 0.6, T), hump(TIMES.z - 0.7, TIMES.z, TIMES.w, TIMES.w + 0.8, T)); }
// And how much darker close to their letters (x, y as before): with the letters, or the words would stand there in black without them.
fn close_by() -> vec2f { return vec2f(hump(TIMES.x - 0.5, TIMES.x, TIMES.y + 0.1, TIMES.y + 0.6, T), hump(TIMES.z - 1.0, TIMES.z - 0.35, TIMES.w + 0.1, TIMES.w + 0.5, T)); }
// What kind of burst a shell is, and which drawing a FIGURE shows.
fn kind(o: Orb) -> u32 { return (o.k * 5u + 1u) % 9u; }
fn figure(o: Orb) -> u32 { return HEART; }
// The colours of the standing word (warm white above, gold below) and of the lines (gold the first, warm white the others, "<3" rose, ":D" yellow).
fn word_color(s: Spot) -> vec3f { return mix(GOLD * 2.7, vec3f(2.5, 2.1, 1.5), s.low); }
fn lines_color(s: Spot) -> vec3f { return marked(s, select(vec3f(2.4, 2.2, 1.9), GOLD * 2.8, s.line == 0.0)); }
