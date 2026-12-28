# Appearance (Settings, Appearance)

How the app looks: colours, font, size and background. Kept with the other settings, per computer
(`orbiters_core::appearance::AppearanceSettings`, read tolerantly; `version` is raised only when a field changes meaning).

## Colours

- A look is two choices: the surfaces' tint and the accent. `orbiters_ui::look` derives every other colour by rule (OKLCH):
  the ink and text ramps keep Orbiters' own lightness and take the tint's hue; `fg`, `fg_2`, `fg_3` and the accent are at
  WCAG AA on every surface up to `ink_750`, and what is written on the accent is at AA on it and on its hover. An accent too
  dark is lightened just enough, its hue kept; the page says so.
- Orbiters' own look is not derived: it is the constants of `theme::base`, exactly.
- Draw with the tokens (`theme::fg_3()`, `theme::accent()`), never with a literal. What means something is a constant and is
  not themable: `theme::OK`, `WARN`, `DANGER`, `REC` (a success, "online", a saved thing is `OK`, not the accent), and the colours
  that tell kinds apart (`CYAN`, `VIOLET`, `BLUE`, `INDIGO`, `PURPLE`).
- N4N0's menu pages and pictures on avatars keep the contracts' themes: they use `theme::base`.
- `scripts/theme_tokens.py` moves a branch made before the tokens (`theme::FG_3`); run it on the branch, commit, then merge.

In the headset and beside VRChat's menus: the accent, the text steps and the font apply. Those panels keep their own ink
(they lie on VRChat's menus) and have no background. Their accent follows the app's until one is picked for them
(`OrbitSettings::accent_own`; one picked before this existed counts).

## Font

`orbiters_ui::faces`: the default (Segoe UI, Orbiters Sans), six bundled variable fonts (Latin), or a family installed on the
computer (found by a thread, from the fonts' own tables). Pages are laid out for Segoe UI, so a chosen font is fitted to it:
scaled to its lower case's height and its words' width, with its line heights, in the copy drawn with. A letter it does not
have comes from the default font, then the system's for its script, glyph by glyph. *Size* is egui's zoom (90, 100, 115 %).

## Background

`orbiters_ui::background`: orbiters.cc's profile backgrounds (`frontend/src/components/personalization`) in WGSL with the
website's parameters and colours, laid behind the pages as the website lays them (its opacity and its wash), then words a step lighter where needed and, only where that is not enough, a veil:
as little black as brings the second text step to AA over the brightest the scene can be. One rule, whatever the colours.

The contract on cost (`crate::appearance::Motion`, `Wallpaper`; tests beside them):

- Nothing is compiled until a background is chosen, and then on a thread of its own.
- A scene is drawn into its own texture, only when its time moves on: Aero Shards 1 30 times a second at most, Neon Glyphs
  15, the others 20 (react-bits draws 60; their motion is slow). Two Aero Shards are offered: Aero Shards 1 (`aero-shards`,
  the first one) and Aero Shards 2 (`aero-shards-2`, react-bits' current one, its look fixed as Enzo chose it: parallax
  0.44, spread 2, count 450, speed 0.69, glow 1.5, vignette 0), which leans toward the pointer while the window is in
  front, never with reduced motion.
  Soft scenes are drawn within 0.4 Mpx and scaled up, Neon Glyphs within 0.5 Mpx and Aero Shards 2 within 0.75 Mpx (both
  trace each pixel), the others within 2.1 Mpx. Wool Stitches (`wool-stitches`, batch 1232: knitted wool through a macro
  lens, React Bits' maths, no pointer) draws five passes 12 times a second within 0.2 Mpx: 0.14 ms a picture on an RTX
  4080, 5.2 ms on a UHD 770 (`--gpu-bench backgrounds`), the dearest scene on an integrated GPU.
- A scene the GPU refuses (a pipeline its shader compiler will not take, or a picture of it) is left out and never drawn
  again by that renderer: each picture is recorded in a command buffer of its own and submitted only when nothing in it
  was refused, so the window's frame is always whole. The log says `background left out, the GPU refused it: <id>`.
  `every_scene_compiles_and_every_frame_holds_the_page_on_every_window_gpu` compiles every scene as a release build does,
  on every GPU of the window's backend (public 0.3.11's black flicker: DX12's optimizing compiler refused Aero Shards 2).
- It moves only while the window is in front and was used in the last half minute, and while neither VRChat nor SteamVR runs
  (unless *Move while playing* is on). Reduce motion, the app's or Windows', shows its still frame. At rest it asks for no frame.
- Under a background the glow is not drawn and its drift asks for no frames.
- egui draws the whole window for a frame: while a scene moves, the window is drawn at the scene's rate. That is why the
  rates are low, share one clock with the other decorations, and stop so soon.

- **Orbiters' own scenes** (batch 1260, `background/alive.rs`): Shedding Moon, Lantern Hill, Ringed Giant, Koi Pond, Rain on
  Glass and Dotted Nebula, one pass each (Rain on Glass three), 15 pictures a second. They answer the pointer: `touch.rs`
  keeps where it is, ten places it went by and six presses, only while the background moves. A press on a button is the
  button's alone.
- **Style** (batch 1260, `background/finish.rs`): Normal, Pixel art or ASCII over whichever background shows, one's own
  picture or video too, in three sizes. A pass makes one texel a pixel or a character after the scene is drawn, itself drawn
  at three pixels a cell or less; the composite draws the letters. Never brighter than the scene's `peak`, so the veil holds.
  The why and the figures: `docs/looks2-design.md`.

## A picture or a video of one's own

`crate::wallpaper_picture`, `crate::wallpaper_video` (batch 1232 for videos, the filter and the blur):

- Pictures (PNG, JPEG, WebP) are kept as a JPEG of ours at a large screen's size; videos (MP4, M4V, MOV, WebM, MKV, WMV, up
  to 2 GB) are kept as they are, once their first picture decodes here (Media Foundation on Windows, AVFoundation on a Mac:
  the app's video path, `orbiters_video::player`). A video that cannot play is refused with a message and nothing is kept.
  The copy is named by its bytes in `paths::backgrounds_dir`, so moving or deleting the file chosen changes nothing.
- A video plays looped and muted on a thread of its own, at most 30 pictures a second, only while the window may move
  (`Motion::moves`): the window beats at each frame it draws; without a beat for 400 ms the video pauses and its last
  picture stays. Its first picture shows before it plays. Tests: `a_video_background_plays_while_the_window_moves_and_stops_at_rest`,
  `a_video_plays_only_while_the_window_moves_and_pauses_when_it_rests`.
- Batch 1235: the last picture shown is kept on every pause (`wallpaper_picture::keep_last`), so the window shows the same place
  of the same video while VRChat runs, behind another window or after a restart, and goes on from there. Five seconds into a
  pause the decoder is closed: a video at rest costs its one picture and no decoder memory. Its card in Settings shows the first
  picture with something to see, not a black opening frame. Tests: `a_paused_video_keeps_its_last_picture_gives_its_decoder_back_and_goes_on_from_there`,
  `a_video_that_begins_on_black_is_shown_by_a_picture_that_shows_something`.
- **Video speed** (`CustomLook::speed`, 0.25 to 2): the player's clock, changed as it plays. Slowed under 20 pictures a second,
  neighbouring pictures are blended, so slow is not jerky.
- With **Best look** it also plays behind the pages around VRChat's menus (`appearance::Opening`), painted by the ground helper
  as the moving backgrounds are. Normal and Optimized show its still picture or a plain one.
- The filter (`CustomLook`): a colour (the page's own dark unless another is chosen) over the picture at 0 to 95 %. Its
  default, the page's dark at 30 %, is the picture's look of before. Readable by design: the veil is worked out over what
  the filter leaves (`background::under_filtered`), and a video's brightest only ever goes up.
- The blur: Gaussian, Lens (round, hexagon, pentagon, octagon or star: `photo::blur::lens_shaped`, round is the photo
  editor's lens blur unchanged) or Directional, 5 to 100 %. Drawn on the CPU at a small working size (where the blur reaches
  about eight pixels; a video's at most 720 px tall), once for a picture, per picture for a video.

- Under a style, or with *Rain on it*, it is read small (480 or 960 pixels) and handed to the GPU as it is
  (`background::paint_media`); until that is drawn, and if the GPU refuses it, the picture shows plain. Rain moves over a
  still picture by the rules every background has.

## A capture as background

`pages::set_background`, `pages::capture_background` (batch 1232): **Set as background** on a picture's, a video's or a
3D capture's card menu (right click), in its open window (the picture button beside the folder) and in the video viewer.

- A picture or a video goes the custom background's way above (`wallpaper_picture::keep_any`, on a thread): kept in
  Orbiters' folder, so moving or deleting the capture changes nothing; the settings become Your picture with it, the
  filter and blur as they were. A message says it is the background now, with **Show**, which opens Settings,
  Appearance, Background on it. Nothing is uploaded. Test: `a_capture_set_as_background_is_kept_and_is_the_custom_background`.
- A 3D capture opens a step first (stops: batch 1233). Its picture is the capture itself: **a slider goes through every view it
  was captured from**, a drag, the wheel and WASD move it as the 3D view, a click focuses there. **Camera** Moves slowly or
  Still; **Depth blur** on or off, Gaussian or Lens with its shape, and its strength (aperture `strength · 0.2 m`; the focus is
  the point clicked, else what is in the middle, found on the GPU as the auto focus of Edit in 3D finds it).
  - **Stops** (`capture_background/path.rs`): each view kept (Keep this view) and each point clicked is a stop of one list, put in
    order by dragging, removed by its cross. The camera rests 3 s at each and goes on with an eased move of its place, its look and
    its focus (0.5 m/s and 8° a second on average, 3.5 to 20 s), from the last back to the first. It goes by the places the
    capture was recorded from (the shortest way from one to the next, smoothed), not straight through what stands between; from
    one view to a point off its middle it turns at most 9° towards it. A turn of under a degree goes on throughout. Play shows
    the loop in the step; the line below says how long it is and about how long it takes to make.
  - Without a stop: a loop of 16 s around the view shown, turning about what it looks at by at most 0.8 of the nearest captured
    view's bearing on either side, between 1.5° and 7°, a fifth as much up and down at twice the rate, at most 1.5 % away, never nearer.
  - Still: a picture of the view shown.
  - **Set as background** makes it once and keeps it as above: the still, or the loop at 24 pictures a second, H.264
    (`MfEncoder` on Windows, `AvEncoder` on a Mac, on a thread of its own while the next picture is drawn), at the window's shape within 1920 px.
  Tests: `pages::capture_background` (`the_loop_has_no_cut_and_goes_slowly`, `it_goes_where_the_capture_was_taken_from`, ...).
- **Never a live 3D view behind the pages.** A picture of a capture at the background's size costs the GPU (timestamps,
  `--screenshot <out> --only capture-background --sessions <dir>`, the test capture, hexagon lens 60 %):

  | | 1280×820 | 1920×1080 |
  |---|---|---|
  | RTX 4080, gaussian / lens | 5.2–7.9 / 4.6–7.3 ms | 8.0–13.4 / 6.9–11.4 ms |
  | RTX 4080, no blur | 0.6 ms read, unexplained | 6.2–9.9 ms |
  | UHD 770, no blur / gaussian / lens | 27 / 31 / 31 ms | 45 / 53 / 53 ms |

  Two runs; the 4080 is shared with other work, so its readings move between runs, the UHD 770's do not.

  At the 24 pictures a second of a moving background that is up to a third of the 4080 while VRChat plays, and more
  than the UHD 770 has. The loop is made once instead (release build, 1280×820, four stops: 1060 pictures of a
  44 s loop in 21 s on the RTX 4080, 1078 of a 45 s loop in 105 s on the UHD 770), then plays as the custom video background: decoded only while the window is in use, nothing at
  rest (`--idle-frames --seconds 30 --warmup 35 [--focused] --video`: 0 frames in 30 s on Home and Settings, behind
  another window and focused), still while VRChat plays with "Not while playing".
- Screenshots: `--only capture-background --sessions <dir>` (`capture-background-menu`, `-window`, `-step`,
  `-lens-hexagon`, `-lens-star`, `-still`, `-making`, `-home`, `-settings`, `camera-move-0` to `-7`), and prints the
  table's times.

Measure with `orbiters-desktop --gpu-bench backgrounds [--gpu integrated|graphics-card]` (each scene's passes, timestamps), and
`--gpu-bench live --backdrop <id>` for the window. `--gpu-bench backgrounds --pictures <folder>` saves each scene alone and as it
lies behind a page. Screenshots: `--only appearance`, and `--appearance <palette>[:<font>[:<background>[:<its colours>]]]` on any scene
(`orbiters:nunito:pattern-waves:accent`); the custom background's scenes are `appearance-custom-*` and
`appearance-home-custom-*`. Frames at rest: `--idle-frames [--focused] --appearance <look>` or `--video`.

## Theme, corners, elements, frames

`orbiters_ui::looks` (batch 1247) says how things are drawn now, apart from their colours: the window's theme (Normal, or Retro
with its colour and whether pictures keep theirs), the corners, and what elements and frames are made of. The window alone sets
it, each frame, from the settings (`crate::appearance::follow_looks`); what draws elsewhere (the menus around VRChat's, N4N0's
pages, the setup) keeps `Looks::ORBITERS`. `looks::with` says it for a thread, for a while: a choice drawn as what it gives.

- In the settings each is `None` until the person chooses (`AppearanceSettings::frames()` and the like give what holds). What
  an update makes the usual one then reaches who never chose, and nobody else.
- **Corners** are the website's five (`CornerStylePicker.jsx`), by its ids and in its geometry. The window has drawn the
  website's *squircles* all along (radii doubled, `theme::squircle`), so that is the usual choice and changes nothing;
  *rounded* is the quarter circle. Draw with `paint`'s and `widgets`' helpers, or with egui's `rect_filled(…, theme::radius(…), …)`:
  the first ask for the corners themselves, the second get them when the pass ends, before the glass copies the page. Never
  build an outline by hand.
- A circle stays one (a face, a dot, a knob), and so does a round mark up to 20 points tall (a count, a slider's track, a
  label), as the website leaves its small things round. A larger pill is a control and takes the corner: in *sharp* it is a rectangle.
- With Retro, corners and surfaces are the theme's own: `looks::now()` gives cut corners and today's fills whatever was chosen
  for Normal, which stays kept.

## The Retro theme

`orbiters_ui::retro` (batch 1247) draws the whole window as N4N0's retro menu, at a desk's size: one colour in lightness steps,
fixed-width letters, cut corners, whole-pixel lines. It is the window's alone: the menus in VRChat have their own retro look
(`overlay::menu_retro`), and the setup and SteamVR's tab stay as they are.

- **Colours** come from `retro::tokens(colour)`, set once as the theme's own (`theme::set_retro`), so a page that draws with
  `theme::` is right without knowing. A colour too dark to read is lifted. Words are at 4.5:1 on every surface; a test holds it
  for sixteen colours.
- **The pass.** `retro::finish` goes over the shapes when a frame ends and turns what is left into the theme: a colour of its own
  becomes a step of the one hue, shadows go, corners are cut, a small round mark becomes a sign. It runs only in frames egui
  draws anyway and asks for none.
- **Meaning is a form.** Amber gets dashes and red gets tape and teeth from the pass, since both would come out in the one hue.
  A new state told apart by its colour alone needs a form, a glyph or a word of its own.
- **Pictures** are put in the one colour by the painter (`mono`, in `vendor/egui-wgpu`), unless they keep theirs. Whatever must
  keep its colours always (a colour being chosen, a QR code) says `retro::keep(painter, rect)`.
- **Normal's colors, font and background stay in Settings** while the window is in Retro, wherever panels show beside VRChat's menus
  (`looks::needs_look`): those panels, and the headset's tab, are still drawn in them. Only the corners, the frames and the elements,
  which the window alone has, wait for Normal. A color to choose is shown in its own color (`retro::keep`), here and in the editor.
- **Wider letters**: `retro::fit` makes words a little smaller rather than cut. A space between measured words is measured too.
- **Capitals** (`retro::caps`) for controls, tabs, badges and headings, by one rule: the headings of a page, of a section and of
  a card are in capitals on every page; a window or a menu over the page, a row and a tile say theirs as it is written, and so
  does what is empty or went wrong. Never for names, messages or sentences. What is measured to make room for a word is the word
  in capitals too, and a measure that is kept is kept with `faces::generation()`: the letters change with the theme.
- **Words on something bright** are made dark by the pass, by all that lies under them there: a veil over a bright plate, or a
  picture on it, takes light words again. A picture counts as dark, so a page keeps a veil of its own under words on one.
- **What the pass cannot know** a page says: `retro::chosen` for what lies under the one chosen among several, `retro::kind` for a
  colour that says what a thing is and not how it is (a brand, a paid badge: it would be drawn as a warning), `retro::face` for a
  face in a round frame. What is live is no danger and has a disc, no tape.

`--appearance retro[:<#rrggbb>[:pictures]]` draws any screenshot scene in it; the last word keeps the pictures' colours.

## Frames and elements

A **frame** is a window that dims the page, the friends list, Automation's elements, a card of a Unity project's panel. An
**element** is a card, a row, a button, a field, a chip on a page or in a frame. Each is *transparent* (as the window was
drawn at first), *plain* (nothing shines through), *translucent* (what is behind it, blurred: the usual for both since batch
1260) or *glass* (bent at the edge too, and lit along the rim). What opens beside a button (a menu, a list, a small card, a tip)
is made of what elements are, over what lies under it. The picture in a viewer stays as it was.

| What | Draw it with |
|---|---|
| a window over the page | `glass::page(...)` for the page around it, then `Page::panel` or `Page::window`; `Dialog` and `viewer` do it for you |
| a frame that is part of a page | `surface::pane`, or `surface::pane_at` in a place kept for it before its content |
| a frame other things of its page pass under | `glass::pane_over` |
| an element | nothing: `widgets::card`, `widgets::frame`, `rect_filled`, `circle_filled` with the theme's inks; it is found when the pass ends |
| what opens beside its control | `widgets::panel` in the layer it opens in |
| a band or a fade that hides what scrolls in a window | `glass::of_layer(painter)`, then `hiding` or `fade`: never a colour of one's own |
| a drawing of cards that are none (a palette's tile) | `surface::drawing` before it |

What lies in a frame is drawn in its colours: `let _words = theme::wear(&pane.tokens());` (`surface::words` where the frame is
drawn after its content). They pass 4.5:1 on the brightest its surface can be; the faintest step (`fg_4`) carries no words.
`Pane::row`, `ring`, `hiding`, `fade` and `disc` give a row, a ring around a face, and what hides or fades in it: the surface
itself again, never a grey.

- **One copy for a whole page.** The window's background, all that is drawn before `surface::ground`, is copied once at a quarter
  of the size and blurred twice; every frame and element of the page is a few triangles of that picture. Ten cost what one does.
  It is made again only when the background changed, so a still window copies nothing, and it is given back three passes after
  the last use and when the window is put away. A window over the page has a copy of its own, since the page is behind it.
- **A page's fixed head is a second background.** What scrolls under it is blurred by `blur::under`; an element on it (a search
  field, a round button) shows that blurred picture instead of the window's background, in the same frame. It is toned once for
  all of a page's heads (`glass::tone_head`), only while something on a head asks for it.
- **A tint is a surface too.** A notice in the warning's colour, a chosen chip, an error: the background blurred, with the colour
  over it. What is dimmed because it cannot be used dims what lies on the surface, not the blur.
- **The line goes around everything in a card,** a picture that fills one end of it included.
- **One level shines through.** An element in a frame or on another element is a faint white step: glass on glass is mud, and
  the page is already behind it. On a picture everything stays as it is.
- Without a GPU, in Optimized, and where the copy and its blurs take the GPU longer than `glass::SLOW` (its own clock),
  translucent and glass are drawn as plain, and the Theme card says so (`surface::shines_through`).
- The glass is made on a thread of its own from the window's first frame on. A window that opens before it is there is the plain
  one, and comes to glass over a quarter of a second once it is (`glass::Is::Waits`).
- GPU content of its own (a 3D view) is not in a copy: the page under it is.

Its look is a `Material` (`PANEL`, `CLEAR`, `FROSTED`, `TRANSLUCENT`); `brightest` is the grey nothing in the body passes. The
person tunes it while something is made of Glass (Settings, Appearance, "Glass"; `AppearanceSettings::glass`, in percent of what it
is by itself, to `glass::tune`): blur, refraction, edge light, tint and saturation. `brightest` is not theirs to choose, so words
pass on every tuning. What is translucent shows the same copy, so it has the same blur and colours.

**A window the desktop is seen through** (`see_through::now()`, a `Ground`): we cannot read what lies behind the window, only the system
blurs it. A surface **on** the page is its own colour (`surface_strong`) over the page's ground, as much of it as its words need over a
white desktop (`glass::veil`), with the edge light, the line and the shadow. A panel **over** the page is laid in its place: what the
page has there is taken away and drawn again blurred and bent, with the ground's colour, so the desktop shows through once and
nothing of the page shows sharp. How the window is made, per system, and what it costs: `looks2-design.md`.

### A sweep of the pages

`--screenshot` with `--looks squircle:translucent:translucent` prints, for each scene, `left as it is: <where> <colour>` for every
surface of the page that lets something through and is not one of the elements. None is what a page should print; what it does
print is a drawing of a surface's own that should use one of the helpers above.

`--screenshot ... --looks <corners>:<elements>:<frames>` draws any scene in them (`sharp:glass:plain`), `--glass
solid|clear|panel|frosted` another material. `--gpu-bench frametime --surfaces glass:transparent/transparent:transparent` measures
Home with its friends list (frames, then elements; `retro` among them: the retro theme; `glass:glass+notice`: the first start's
notice open over it); `--glass solid/panel` a person's window.
