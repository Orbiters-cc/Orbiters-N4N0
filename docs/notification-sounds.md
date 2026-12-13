# Notification sounds

Batch 1201 C round 8 (Enzo, 2026-12-03: "add new sounds to improve the feedbacks for the user"). Four sounds he picked in
React Bits' Sound Lab (<https://reactbits.dev/tools/sound-lab>):

| When | Sound Lab link | In the code |
|---|---|---|
| A request or invite sent | `#sound=glide` | `orbiters_sound::sounds::SENT` |
| A message received | `#sound=clasp` | `orbiters_sound::sounds::MESSAGE` |
| A boop received | `#sound=wink` | `orbiters_sound::sounds::BOOP` |
| Any other notification | `#sound=notch&pitch=6.5&tone=-0.1&length=1.26&space=0.53&variation=1&volume=-2.5&echo=time:0.18,feedback:0.11,mix:0.58,tone:-1` | `orbiters_sound::sounds::OTHER` |
| A group photo announcement received | `#sound=confetti` | `orbiters_sound::sounds::GROUP_PHOTO` |
| A "Want to play with you" ping received | `#sound=stardust&pitch=-3&tone=1&echo=time:0.46&chorus=mix:0.75,rate:0.6,depth:0.87` | `orbiters_sound::sounds::WANT_TO_PLAY` |

## Where they come from

- The presets are React Bits' recipe files (repository `DavidHDev/react-bits`, `src/sounds/js/glide.js`, `clasp.js`,
  `wink.js`, `notch.js`, also served as `public/r/Sound<Name>-JS.json`), copied value for value into `sounds.rs`.
- Sound Lab renders a recipe with `renderSound` (`src/sounds/js/react-bits-sound.js`, Web Audio's `OfflineAudioContext`).
  The link's controls are that function's `tune` (`src/tools/sound-lab/sounds/controls.js`, read from the link by
  `sounds/share.js`): Pitch (semitones), Tone (−1 … 1: master shelves at 280 Hz and 3.6 kHz and the lowpass), Length
  (every time stretched), Space (the reverb's mix and decay), and the Echo effect (`applyEffects` → `addEcho`, then
  `settle` back to the dry sound's loudness). Volume and Variation are applied at each play, not in the render (`playSound`:
  the gain, and a random detune of up to ±80 cents × Variation).
- `orbiters-sound` already carried a Rust port of that renderer (its "Reveal" and "Rocker"); round 8 added what these four
  need: the tune controls, the shelves, the echo with its `settle`, and the play-time volume and detune
  (`Sound::louder`, `Sound::detuned`, `Notification::played`). As the app's other sounds, they are computed at start
  (rendered the first time one plays), not shipped as files.
- Licence: React Bits is "MIT + Commons Clause" (see `crates/orbiters-sound/NOTICE.md` and `THIRD_PARTY_NOTICES.md`): using
  the code and the sounds as part of an application is allowed with the notice; selling, sublicensing or redistributing the
  components, the tools or the sounds on their own (ported ones included) is not. The sounds made with the tool are "yours to
  use in any application".

## How they were checked

React Bits' own `renderSound` was run in Chromium (fetched from the repository at its `main`, 2026-12-03) with the same
recipes and tune, at 48 kHz stereo; its samples were compared with `cargo run -p orbiters-sound --example
notification_sounds -- <folder>` (WAV and raw f32 of each):

| Sound | Length (React Bits / ours) | Correlation | Difference vs signal |
|---|---|---|---|
| glide (sent) | 0.2790 / 0.2790 s | 0.999 | −27 dB (from the tone layer's start at 30 ms; the noise before it −66 dB) |
| clasp (message) | 0.2886 / 0.2886 s | 0.99999 | −47 dB |
| wink (boop) | 0.4043 / 0.4043 s | 1.0 | −76 dB |
| notch tuned (other) | 0.7569 / 0.7569 s | 1.0 | −84 dB |

Peaks and loudness (the loudest 50 ms, as Sound Lab normalises) match to 0.2 dB. One engine detail found that way: Web
Audio renders a cycle (the echo's feedback) one 128-frame block late, so each repeat after the first comes 128 frames
after the delay alone; the port does the same (`synth::QUANTUM`).

`orbiters_sound::sounds::tests::the_notification_sounds_are_what_they_were` pins each render's samples (a hash) and its
length to React Bits' (±2 ms): a change to a sound fails it until the hash is updated on purpose.

Not verified by ear here (no one listened in this session): the owner should play the four with Settings › Voice & assistant
› Sounds › Play, and can compare with the Sound Lab page itself.

## When they play

See `crates/orbiters-desktop/src/controller/notify_sounds.rs`: played by the service on Windows' default output (which
follows the headset while SteamVR runs), a request or invite sent (never a boop), a boop received, an invite, invite request
or friend alert received, an Orbiters message received (wired, nothing sends one yet). Silent under Windows' Do not disturb
or presentation mode, the VRChat status Do not disturb, for the conversation the window shows, for anything older than two
minutes when first seen, and never two within 1.5 s.
