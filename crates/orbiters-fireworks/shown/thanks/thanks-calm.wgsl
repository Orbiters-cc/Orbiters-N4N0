//! name: Thanks, calm
//! says: The word fades in and out, and the lines after it; nothing flies and nothing flashes
//! secs: 16.6
//! word: 1.0 4.2
//! lines: 5.4 15.6
//! orbs: 1
//! trail: 0
//! extra: 0

// For whoever asked for less motion: the text alone.
fn head(o: Orb, part: u32) -> Spark { return none(); }
fn trail(o: Orb, j: u32, n: u32) -> Spark { return none(); }
fn extra(i: u32) -> Spark { return none(); }
fn flash(o: Orb) -> Puff { return no_puff(); }
fn lamp(o: Orb) -> Lamp { return no_lamp(); }

fn word_ink(s: Spot) -> vec3f { return mix(GOLD * 2.7, vec3f(2.5, 2.1, 1.5), s.low); }
fn line_ink(s: Spot) -> vec3f { return mix(vec3f(3.0, 1.68, 1.48), select(vec3f(2.75, 2.60, 2.42), vec3f(2.88, 2.18, 1.56), s.line == 0.0), ramp(0.0, 0.36, s.deep)); }

/// How much of the word and of the lines is there.
fn there() -> vec2f { return vec2f(hump(0.45, 1.0, 4.2, 4.65, T), hump(4.85, 5.4, 15.6, 16.05, T)); }
/// The dark behind them comes and goes with them, always a little ahead of what is there of them: they stand out from a bright world as they fade, too, and
/// no dark is left where they were.
fn breath(p: vec2f) -> vec2f { let less = 1.0 - there(); return 1.0 - less * less * less; }

fn spark(i: u32) -> Spark {
  let there = there();
  let word = T < 4.75;
  let much = select(there.y, there.x, word);
  if (much <= 0.0) { return none(); }
  let s = spot(select(LINES, WORD, word), i);
  var k = ink(s, home(s), 1.0, 0.15 * CM, select(line_ink(s), word_ink(s), word) * much);
  k.cover = much;
  return k;
}
