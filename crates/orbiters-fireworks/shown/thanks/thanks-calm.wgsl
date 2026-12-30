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

/// One colour for the word, one for the lines, the same all over: as in `thanks.wgsl`.
const WORD_INK = vec3f(2.3, 1.5, 0.55);
const LINE_INK = vec3f(2.75, 2.60, 2.42);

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
  var k = ink(s, home(s), 1.0, 0.15 * CM, select(LINE_INK, WORD_INK, word) * much);
  k.cover = much;
  return k;
}
