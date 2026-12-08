# The overlay's design (batch 1208)

What the menus beside VRChat's look like and how they move: the pages beside the Quick Menu, its side tiles, All tools, the ring around
the wheel, the sheets, the camera's tools, the galleries. Not the window: its design is `docs/appearance.md` and `orbiters_ui::theme`.
This document is the design the code follows; where the code is not there yet, "Slices" at the end says so.

## What was asked

Enzo, 2026-12-08: "a complete overhaul of the overlay UI, give it a theme much closer to what we have with the desktop UI, with some
nice morphing animations, modern looking colorful buttons, use the appearance settings and background used in the desktop window in
the overlay, and make sure it is as lightweight and optimized as possible." In the same message Nunito, the "Pattern waves" background
and the green background colours became the default look.

Rulings that stand and outrank this document: Orbiters' own design, more modern than VRChat's, sitting well beside it, never a copy of
it; the capture never dominates; nothing floating has a frame; menus are colourful, never greyer; the side tiles stay with a page open;
one row of tabs in a sheet's head; never a scroll area inside another; All tools gives the accessories real room.

## Inventory: what there was (0.3.14-nightly.14)

Rendered by the real painter (`--screenshot <out> --only orbit`, 252 scenes; kept beside the mock-ups, see "Mock-ups").

| Surface | Where | What it was |
| --- | --- | --- |
| Side tiles ("the wing") | right of the Quick Menu | graphite tiles with a hairline and a light line on top, a thin coloured icon, an accent outline when pointed or open |
| A sheet (704 x 445.5 units, over the Quick Menu) | All tools, Worlds, YouTube, Instances, Pictures, Social, Settings, Tracking, Translation, microphones, FPS booster, status | a flat blue-black ground (14, 18, 21), a head band washed in the tool's colour with one row of tabs, a page of 1024 x 576 points |
| All tools | a sheet | large cards mixed toward their tool's colour (they came out muddy: amber read brown), small grey tiles under them |
| Lists | Instances, YouTube's results, video history, the gallery, avatars | rows and tiles on the flat ground, one scroll bar |
| Sliders and choices | Tracking, Settings, booster | a 30-unit bar, its set part a dulled accent, a white knob; choices as pills, the chosen one in the accent |
| The ring | around VRChat's wheel | six graphite cells with a gradient, coloured only when pointed; names bent along the edge |
| The camera's tools | around VRChat's camera | round coloured buttons with arcs (Timer, Quality), chips |
| Pills and captions | status, hints, Hide | nearly opaque blue-black pills |

Every colour of a surface was a constant in `panels::look` (PANEL, OPAQUE, HEADER, TILE, TILE_HOVER, TILE_DOWN, CELL_NEAR...): the
menus followed Settings, Appearance for the accent and the font only. Tint, background and background colours did nothing there.

The window, for comparison: a near-black page in the chosen tint (seven tints, OKLCH ramps `ink_950` to `ink_600`), the chosen
background behind it as dots or waves at low opacity under a wash and a veil that keep words at AA, cards of radius 18 with no line
round them, an icon in a tinted chip at each card's corner, quiet capitals over groups, pills for controls, Nunito.

## One design system for both

The menus read the same Settings, Appearance as the window, through the same code (`appearance::follow`): **tint, accent, font and
background**. Nothing is chosen twice. A menu-only accent (Settings in the menus) still wins where the person set one.

### Colour

| Role | Token | From |
| --- | --- | --- |
| A sheet's ground | `look::opaque()`, under the background's picture | `ink_950` of the tint |
| A floating pill or strip | `look::panel()` | `ink_900` at 97% |
| A band, a quiet card | `look::header()` | `ink_850` |
| A plain tile: rest, pointed, held | `look::tile()`, `tile_hover()`, `tile_down()` | `ink_800`, `ink_700`, `ink_600` |
| A surface in a tool's colour | `look::tonal(hue, tone)` | the hue at the tiles' depth: OKLCH lightness `ink_800` + 0.085 / 0.14 / 0.185, chroma up to 0.075 / 0.10 / 0.11 |
| A tool's colour itself | `look::solid(hue, tone)` | the hue; 16% toward white pointed, 20% toward black held |
| Words and icons on a solid colour | `look::on(hue)` | the look's dark ink in that hue, or white: whichever has more contrast |
| An icon on its own tonal surface | `look::bright(hue)` | the hue lifted to lightness 0.84 at least |
| Words | `look::label()`, `look::muted()` | `fg`, `fg_2` |

Tools keep the hues they had (`tool_tint`): Worlds and Ask N4N0 the accent, Instances and Tracking blue, YouTube red, music violet,
Pictures amber, Social indigo. What has no hue of its own (All tools, Settings) is neutral at rest and lit in the accent.

**Two fills, one rule.** *Tonal* (the hue, deep) is what can be opened or chosen: a tile, a card, a row. *Solid* (the hue itself) is
what acts now, and what is on: Pause, Search, Send, the open page's tile and its tab, a slider's set part, a switch that is on. Solid
colour used to be kept for the picture under way alone; the owner asked for colourful buttons, so it now means "this is on" everywhere,
and the capture's button is one such button among others (it does not dominate).

The retro look is untouched: it keeps the greys it was drawn for (`look::retro_ink`), since its one pass maps them to its own colour.

### States, as a laser finds them

| State | Tonal thing | Solid thing | Plain thing |
| --- | --- | --- | --- |
| Rest | tonal, rest | the hue | `tile` |
| Pointed | one step lighter, and a 2-unit ring of the bright hue | 16% lighter, a 2-unit ring toward white | `tile_hover`, a ring in the accent |
| Held | another step lighter, the ring stays | 20% deeper, the ring stays | `tile_down` |
| On | becomes solid, its words in `on(hue)` | (is) | the accent, solid |
| Off / not available | the neutral tile, words in `fg_4`, no ring when pointed | the neutral tile | the same |

Nothing changes size or place between states: a button held stays under the laser that found it. Pointed is always two signals (a
lighter fill and a ring), since a fill alone is lost on a bright world and a ring alone was what VRChat's wheel has.

### Type and shape

The chosen font (Nunito by default) through `look::font`. Sizes stay in the page's points as today, never under 8.5 on a tile; in a
headset a tile's name stays within 1.3 times VRChat's own labels beside it. Radii: a sheet 14 units, a card `TILE_RADIUS` + 4, a tile
`TILE_RADIUS` (11.2), controls are pills. No hairlines round surfaces and no light line along their tops any more: a surface is told
from the ground by its fill, as the window's cards are. That is also two shapes fewer a tile.

## The background on a floating panel

**What.** The window's background (any of the nine, or the person's own picture) with its colours, exactly as the window composes it
behind a page: the scene at its own opacity, the wash, the veil that keeps words at AA (`appearance::still`).

**Where.** Only on what is as large as a page: a sheet, one picture across its head and its page with no seam. Tiles, the ring's cells,
the camera's buttons, pills and captions take the look's surfaces and no picture: a tile would show a dozen dots of a wave, which reads
as dirt, and what floats has no frame that could hold a picture. Nothing gets a frame because of the background.

**How it reads in a headset.** The picture is made for the sheet's exact pixels at the scale that gives the window's own pitch per
unit: Pattern waves' dots come out about 8 units apart, which at a sheet's usual size and distance is roughly 0.6 degrees, some twelve
headset pixels on a Quest Pro. That is far from the one-to-two pixel pitch where a dot pattern shimmers. Texels map one to one onto the
overlay's pixels (nearest, no resampling on our side). The contrast is the window's: low, under the veil, and cards and rows lie on it
opaque, so words are never on bare dots except headings on the ground, which are `fg` and `fg_2`. These numbers are computed from the
sheet's size; **nobody has looked at it in a headset yet**.

**It never moves.** In the window the background drifts; on a sheet it is the still frame, always. A moving pattern would be a new
picture of the whole sheet for SteamVR at each step (1.25 megapixels a frame) for no information.

**Drawn once.** `overlay/orbit/ground.rs`: one picture per look and sheet size, made on a thread of its own on a GPU device that is
given back after it (as the dashboard tab's is), 400 ms after the look or the size last changed, kept as shared pixels (5.0 MB at a
headset's two pixels a unit). A page and its sheet's back paint their parts of it as one textured shape. In the CPU painter such a
shape is a row copy (`software.rs`: an opaque picture laid a texel a pixel is copied, nothing worked out per pixel), so a ground with a
picture costs what the flat fill cost, and only where a tile changed. While it is being made, with no background chosen, with the
retro look, or where no GPU could make it, the ground is `ink_950`. Changing the look keeps the last picture until the new one is
there: a moment of the last waves, not a flash of ink.

## Components

Sizes in the Quick Menu's units (a sheet is 704 wide, as VRChat's Quick Menu is; the page inside it is 1024 points across, 0.6875 unit
a point).

- **Side tile** (two columns, about 78 x 56 units): tonal in its tool's hue, its icon in the bright hue over its name. Pointed: ring.
  Its page open: solid, icon and name in `on(hue)`. The wing's order, sizes and the tiles that stay with a page open are unchanged.
- **Card** (All tools' large tools): tonal, radius `TILE_RADIUS` + 4. Its icon on a 46-point **solid chip** of the hue, the one
  saturated thing on the card, found before the name is read; its name 25 points bold; under it what it holds (real pictures, places).
- **Small tool tile** (All tools' accessories, each with real room): tonal in its own hue at rest, not grey; icon in the bright hue.
- **Buttons.** Three kinds, one height per row, always pills. *Solid* for a card's or a page's one action (Pause, Search YouTube, Send,
  See it in 3D). *Tonal* for the others beside it, and for an action that every row of a list has (Invite me): the accent itself down a
  whole list would shout. *Plain* (`tile`) for navigation and dismissal (Back, Close). Never two solid buttons side by side.
- **Tabs** (one row, in the head): the open page's tab is a solid pill in its tool's colour with its name; the others are their icon
  (and name, where they fit) on the head's band, tonal when pointed.
- **Head**: washed in the tool's colour over the ground's picture, a 2-unit line of the hue under it.
- **Slider**: a 30-unit bar to land a laser on; the set part solid accent; a white knob ringed in the dark ink; the value in words at
  its right in a column of its own. Pointed: the bar a step lighter.
- **List row**: plain tile, pointed a step lighter with the ring; its picture at its left with the row's radius; its one action solid.
  One list scrolls, with one bar (never a scroll area inside another).
- **The ring's cells**: quietly in their tool's colour at rest (they were graphite until pointed), fully in it when pointed, with the
  rim. The capture's cell is one of six.
- **The camera's tools**: the same roles: a round solid button for what acts, tonal for what opens, their arcs unchanged.

## Motion

Animations are transforms of pictures that already exist. Nothing is painted again for an animation unless a small part of a picture
truly changes (a tab's pill), and then only that part.

| Morph | In a headset | On a desktop | Time |
| --- | --- | --- | --- |
| Tile to page | the sheet grows out of the tile pressed: the overlay's own transform (scale 0.86 to 1 about the tile's centre) and alpha | the sheet's window slides 26 units from the tile's side and fades in (`SourceConstantAlpha`); a layered window is not scaled | 220 ms |
| Tab to tab | the lit pill slides along the head to the new tab (the head band alone is painted, about a tenth of a megapixel a step); the page changes once, with the pill's arrival | the same | 180 ms |
| Button to sheet, chip to panel | the child part comes out of the button that opened it: transform and alpha from the button's centre | slide and fade from the button | 200 ms |
| A part appearing with others | as today: a spring (320, 24) from 26 units, 22 ms apart | the same | under 300 ms |

Easing: decelerating (a critically damped spring, or cubic out); never a bounce on something to read. **What never animates:** a
button held holds still; pointing changes colours at once, with no fade; text never moves while it is read; the ground never moves.
With Reduce motion everything above is a cut.

**Budget.** Every animation is over within 22 frames at 72 Hz (300 ms). At rest no part is painted or handed to SteamVR: the springs
report settled and the loop does nothing (tests `calm_turns`; the bench's "at rest" steps hand over nothing).

What is decided against: fading a page into the next (a headset's sheet is one overlay, head and page: fading the page alone means
blending two megapixel pictures on the CPU and handing the sheet over at each step), and scaling a desktop part (a new bitmap a step).

## Performance budget

Measured on the release build of 0.3.14-nightly.14 with `orbiters-desktop --orbit-paint-bench --runs 3` (the worker paints pages off
the loop; times in ms, megapixels are what was handed to SteamVR):

| Step | Baseline | Budget |
| --- | --- | --- |
| Loop turn, anything | at most 0.8 | not higher |
| Open the Quick Menu's parts | 10 pictures, 0.37 MP, pictured within 3 turns | not higher |
| Open All tools | 10 pictures, 1.69 MP; worker 3.3 | not higher |
| Point at each tile of All tools | 44 pictures, 15.73 MP; worker p95 3.6 | lower (fewer shapes a tile) |
| Scroll the gallery | 1 MP a step; worker p50 9.6, p95 11.1 | not higher: the ground is a row copy |
| Switch a page | 1 picture, 0.8 to 1.3 MP; worker 4.8 to 12.1 | not higher |
| Open the ring | 13 pictures, 0.94 MP | lower (flat cells) |
| Pictures kept (27 parts) | 63.9 MB | at most +5.0 MB, the one shared ground |
| At rest | nothing painted, nothing handed over | the same |

How it is proved: the same bench, same script, before and after each slice, in the default look with the background on
(`--appearance orbiters:nunito:pattern-waves:accent`); the numbers go in each slice's commit message. Uploads to the GPU are timed with
`--upload` under the GPU lock. What a bench cannot prove (the pattern at a headset's resolution, a morph's feel at 72 Hz over Virtual
Desktop) is said as unproven until Enzo has looked.

## Mock-ups

By the real painter, from `--screenshot`, before and after, in the default look (Orbiters green, Nunito, Pattern waves in the accent's
colours) and in Aurora with Aero shards. Folder: `C:\Users\Enzo\.orbiters-build\night-1119\batch-1208\overhaul\` (`before\orbit`,
`after\default`, `after\aurora`). The six asked for: `orbit-qm-point` (Quick Menu's side tiles), `orbit-sheet-all` (All tools),
`orbit-sheet-instances` and `orbit-sheet-results` (lists), `orbit-sheet-tracking` (sliders), `orbit-camera-b1206-idle` (camera's
tools), `orbit-wheel-idle` and `orbit-wheel-point-worlds` (the ring).

My own reading of them, on the five criteria of the judges' brief (readability and simplicity, wow, sitting beside VRChat's menus,
fit to the platform, understanding with low friction), out of 10:

| Mock-up | Read | Wow | Beside VRChat | Platform | Friction | What holds it back |
| --- | --- | --- | --- | --- | --- | --- |
| Side tiles | 8.5 | 8 | 8 | 8 | 8.5 | the caption panel over them and the now-playing tile are still the plain ink |
| All tools | 8.5 | 8.5 | 8 | 8 | 8.5 | amber, deep, is brown whatever is done (its chip carries the amber) |
| Lists (Instances, YouTube) | 8.5 | 8 | 8 | 8 | 8.5 | a world's row with no picture is a grey row |
| Sliders (Tracking) | 9 | 8 | 8 | 8.5 | 8.5 | none found |
| The ring | 8 | 8 | 8 | 8 | 8 | its cells keep a gradient (a slower fill than a flat one) |
| Camera's tools | 8 | 7 | 8 | 8 | 8 | **not restyled yet**: they take the look's tint and nothing else; slice 5 |

What changed between the first render and these: the accessories were grey beside the cards (Public Avatars and Translation got hues,
Settings stays neutral by design), Ask N4N0's tile was the plain ink, and the list's "Invite me" was an outline on black.

One thing the pictures show that is the harness's and not the app's: a scene that builds settings of its own (Tracking, Settings)
keeps Orbiters' green accent under `--appearance aurora`, since only the scene's first settings carry the look asked for. In the app
there is one settings file and one look.

## Slices

1. Tokens from the app's look, and the background under the sheets (this document, `ground.rs`, the row copy).
2. Buttons and tiles: tonal and solid everywhere, the states above.
3. Pages: the lists, N4N0's menu pages (`menu_ui`) and the Worlds panel on the same ground and tokens.
4. Motion: the morphs above.
5. What is left: the camera's tools, pills, captions, the dashboard tab's leftovers.
