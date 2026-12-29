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

**Squircles** (Enzo, 2026-12-08: "use squircles on the overlay tiles, like on the desktop window"). A tile, a card, a row and a picture's
frame have the window's corner: the outline `orbiters_ui::paint::squircle_points_corners` gives (a superellipse of exponent 4), reaching
`theme::squircle(radius)` along each side, which is the very shape `widgets::frame` fills for the window's cards. Nothing here draws a
second likeness of it: `panels::look::Tiles` (`tile_filled`, `tile_stroke`) calls the window's `fill_squircle` and `stroke_squircle`, and
every tile-shaped surface of the panels and their sheets is painted through it, so what follows a tile's outline follows the squircle by
construction: its tonal and solid fills, the pointed ring, the pressed wash, a selection's ring, a row's foot with two corners only.
Pictures in a tile were already cut to that outline (`squircle_texture`). One named radius per size, in `panels::look`: `TILE_RADIUS`
(11.2, the window's 14 at the panels' scale), `ROW_RADIUS` (+2), `CARD_RADIUS` (+4); they scale with the part as the window's do with its
zoom. What keeps a round corner, as in the window: pills (a control's ends are half circles), tracks, knobs, and marks under 7 units
(`look::TILE_FROM`). The retro look keeps its hard corners. The Quick Menu's back follows its corner tiles (`wing_backing`).

Not squircles: a sheet's own outline (its head's top corners, its foot, the page cut to it, the ground's picture) is the sheet's silhouette
and stays the one radius every sheet has; Worlds in 3D's own page and N4N0's menu pages keep their corners until they move onto the look's
calls (slice 3's note). What a laser reaches on a tile is its rectangle, as before: no hit area was ever shaped by a corner.

Cost, release builds run one after the other twice (`squircle\bench-5`, `-6`, `-5b`, `-6b`): a side tile's paint 0.015 ms before and after; a
ring cell's 0.016 / 0.015; All tools painted again for a pointed tile: tessellation 0.20 and 0.19 ms before, 0.17 and 0.13 after (the fill
arrives as a ready mesh instead of a path for egui to round), raster 1.94 and 2.06 ms before, 2.17 and 1.73 after, which is this busy
machine's noise in both directions. Pictures handed over and megapixels are the same. Nothing is cached for it: there is nothing to save.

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
there: a moment of the last waves, not a flash of ink. A sheet at rest paints once for a new look, inside those 400 ms: what it asked
for too early is kept as a time (`ground::Due`), and `ground::generation`, which the panels read every turn, counts a change once when
that time has come, so the sheet paints again and the picture is made. No thread waits and no timer runs for it.

**Under the tabs.** The picture runs under a sheet's head too, but there its pattern is taken to 35 % of itself, toward its own mean
colour, in the one shape that already washes the head in the tool's colour (`look::HEAD_PATTERN`, `look::over`): the tabs' small names
are read on something calm, and the head is still the page's ground going on. Nothing more is painted for it.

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
- **Head**: washed in the tool's colour over the ground's picture, whose pattern is soft there ("Under the tabs"), a 2-unit line of
  the hue under it.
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
| Tile to page | the sheet grows out of the tile pressed: the overlay's own place and width (0.86 to 1 about the tile's middle) and alpha. Its page, its back and the pills over it are on one spring: one thing. Each part's rectangle is made once a turn (`vr::lies_now`) and both the room's quad and the hand's come from it, so the picture and what a laser reaches on it stay one thing on the hand-mounted Quick Menu too | the sheet's windows slide 26 units from the tile's side, all the same way, and fade in (`SourceConstantAlpha`); a layered window is not scaled. The pointer is read where the window is seen, not where it is going (`desk_shared::off_its_place`) | all but there in 170 ms, at rest within 19 frames at 72 Hz |
| Tab to tab | the lit pill slides along the head to the new tab, its colour going from the one tool's to the other's; a tab is written in the pill's ink while it lies under it. The head alone is painted for it; the page changes once, as soon as it is painted. Another tab pressed before it is home turns it from where it is, in the colour it has there | a cut: the head is painted once with its page (`Panels::in_windows`). A screen's window is given to it whole for any strip that changed, so the slide waits there for a window that can be shown in part | 180 ms in a headset |
| Button to sheet | the same morph as a tile's: whatever is pressed and opens a sheet is what the sheet comes out of (a card of All tools, a cell of the ring). A sheet nothing was pressed for (a request of the service's, a view taken back) comes as parts did before | the same | the same |
| A part appearing with others | as today: a spring (320, 24) from 26 units, 22 ms apart | the same | under 300 ms |

Easing: decelerating (a critically damped spring for the sheet, stiffness 1936 and damping 88; cubic out for the pill); never a bounce on
something to read: the sheet never goes past its place (tests `a_sheet_comes_out_of_what_opened_it_without_a_bounce_within_the_budget`,
`a_sheet_comes_out_of_the_tile_pressed_as_one_thing`, `the_lit_tab_slides_along_the_head_and_only_the_head_is_painted_for_it`). **What never animates:** a
button held holds still; pointing changes colours at once, with no fade; text never moves while it is read; the ground never moves.
With Reduce motion everything above is a cut.

**Budget.** Every animation is over within 22 frames at 72 Hz (300 ms). At rest no part is painted or handed to SteamVR: the springs
report settled and the loop does nothing (tests `calm_turns`; the bench's "at rest" steps hand over nothing).

**A closing effect** (batch 1235, off by default: Closing effect in the headset's Settings and under Overlay & VR) is the one thing that shows past
that budget (0.65 to 0.8 s), because nothing waits for it: the menu is closed at once (presses, lasers, state), and what plays is a picture of it on
overlays of its own that nothing points at, gone the moment a menu opens. It goes by time, never by frame. It is drawn on the GPU from the textures
SteamVR was showing (`overlay/closing.rs`, `closing_look/`); a first picture not there within 70 ms, or a later one that takes 150 ms, and the menu
just disappears. None with Reduce motion, as SteamVR's dashboard opens, or when the headset comes off. The shader is `closing_look/effect.hlsl`,
compiled ahead into `dxbc.rs`; both settings pages show it with the same renderer (`closing_look/preview.rs`).

This computer's screen closes with it too, its bar and buttons with it (batch 1291, `floating/screen/leaving.rs`), from the wrist's button and from
its own. Its pictures are not the presenter's, so it hands over the last one (`Closing::begin_given`), which is copied once on the graphics card, 1920
pixels long at most, whatever the monitor has. The effect is bent as the screen was, a thousand units across (larger flames, not more of them), rides
the hand the screen hung on, and goes at once where the screen would: a menu, SteamVR's dashboard, a first-person video, the headset taken off.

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

**Measured after slices 1 and 2** (the release build of commit 2ed5ba4c's sources, same bench, three runs, in the default look with the
background on; the baseline was taken hours earlier on the same busy machine, so times within a few tenths are noise; counts and megapixels
are exact):

| Step | In a headset, before / after | On a desktop, before / after |
| --- | --- | --- |
| Open the Quick Menu's parts | 10 / 10 pictures, 0.37 / 0.37 MP | 10 / 10, 0.19 / 0.19 MP |
| Point at each side tile | 34 / 34 pictures, 1.40 / 1.34 MP | 33 / 33, 0.75 / 0.67 MP |
| Open All tools | 10 / 9 pictures, 1.94 / 1.87 MP; worker p50 3.11 / 5.28, p95 42.7 / 21.6 | 11 / 11, 2.15 / 2.15 MP; p50 3.36 / 3.26 |
| Point at each tile of All tools | 44 / 44, 15.73 / 15.22 MP; p50 2.79 / 2.69, p95 7.67 / 4.74 | 37 / 38, 12.45 / 12.49 MP; p50 1.36 / 1.14 |
| Scroll the gallery | 80.1 / 82.8 MP; p50 10.19 / 10.31, p95 27.3 / 12.0 | 80.1 / 80.9 MP; p50 7.15 / 6.36 |
| Switch to Settings | p50 12.15 / 10.09 | p50 8.40 / 7.44 |
| Switch to Instances | p50 5.41 / 5.21 | p50 5.15 / 3.36 |
| Open the ring | 13 / 13 pictures, 0.94 / 0.94 MP | 12 / 12, 0.51 / 0.51 MP |
| Every step of the script | worker 9773 / 8459 ms (-13.4 %), 797.5 / 804.8 MP (+0.9 %) | worker 8074 / 7341 ms (-9.1 %), 935.1 / 945.5 MP (+1.1 %) |
| Pictures kept (27 parts) | 63.9 / 63.9 MB, plus the ground's 5.0 MB | 38.6 / 38.6 MB, plus the ground's 2.8 MB |

One step is over its budget: All tools' first paint in a headset takes about 2 ms more on the worker (a page's first paint hands its
context the ground's picture, 5 MB), off the loop, once an opening. Pointing, scrolling and switching are level or lower.

**Measured after slices 3 and 4** (the release build of their sources, same bench and look, three runs; "before" is slices 1 and 2. In a
headset both come from whole runs hours apart; on a desktop the two builds were run one after the other under the same load, since the
machine was busy enough to move a whole run's times by a third):

| Step | In a headset, before / after | On a desktop, before / after |
| --- | --- | --- |
| Open All tools (now out of its tile) | 9 / 10 pictures, 1.87 / 1.93 MP; worker p50 5.28 / 3.67 | 11 / 11, 2.15 / 2.15 MP; p50 3.81 / 3.45 |
| Point at each tile of All tools | 44 / 44, 15.22 / 15.22 MP; p50 2.69 / 2.61 | 38 / 37, 12.49 / 12.47 MP; p50 1.51 / 1.31 |
| Switch to Settings (the pill slides) | 2 / 9 pictures, 1.26 / 1.45 MP; slowest paint 12.3 / 9.2, a step of the pill 0.57 | 4 / 25, 1.37 / 15.33 MP; slowest 22.4 / 17.5, a step 0.42 |
| Switch to Instances | 2 / 10, 1.26 / 1.46 MP; slowest 7.0 / 5.3 | 4 / 25, 1.37 / 15.32 MP |
| Switch to Pictures (its pictures come in meanwhile) | 13 / 19, 4.13 / 7.14 MP | 18 / 41, 6.86 / 22.35 MP |
| A page of N4N0's menu (Search), now on the ground | 2 / 2, 1.26 / 1.26 MP; p50 6.95 / 6.19 | 4 / 4, 1.36 / 1.36 MP; p50 10.74 / 8.93 |
| Worlds in 3D's first page, now on the ground | 2 / 10, 1.26 / 1.51 MP; slowest 49.9 / 9.5 | 4 / 26, 1.37 / 16.03 MP |
| Every step of the script | worker 8459 / 8172 ms (-3.4 %; -16.4 % from the baseline), 804.8 / 843.4 MP (+4.8 %) | worker 10838 / 9500 ms (-12.3 %), 879.6 / 1141.6 MP (+29.8 %) |
| The loop, a tab switch, all its turns together | not higher: a turn's most 0.78 / 0.52 | 3.54 / 4.52 ms |

The budget's "switch a page: one picture" is given up on purpose, for the pill's slide, and what it costs is this: in a headset seven or
eight more hand-overs of the head's changed rows (about 0.03 MP each, the page's picture kept: `TabSlide::alone`); on a desktop, since
the review's fixes, the same strip of the head to the back's window at each step and nothing to the page's (table below; slices 3 and 4
handed the sheet's two windows whole at each step, 14 MP a switch). The bench counts those megapixels and the loop's own time but has no
real window: what Windows takes to show a layered window whose strip changed is not measured. The sheet coming out of its tile paints
nothing: it moves and sizes pictures that exist. No picture more is kept by either.

**Measured after the review's fixes** (a sheet's two desktop windows are handed only what they lack of its one picture:
`Panels::rows_to_hand_on`, on `Change::to_hand_on` as SteamVR's texture already was; a strip's last painter tile reaches a few rows into
the page, and those rows are compared with what the page shows and not handed over when they are the same. The bench on a desktop,
three runs, a debug build on a busy machine: pictures and megapixels are exact counts, times are not given. "Before" is slices 3 and 4,
"first" is 0.3.14-nightly.14):

| Step on a desktop | Pictures first / before / now | Megapixels first / before / now |
| --- | --- | --- |
| Switch to Settings | 4 / 25 / 13 | 1.37 / 15.33 / 1.50 |
| Switch to Instances | 4 / 25 / 13 | 1.37 / 15.32 / 1.50 |
| Switch to Social | 3 / 24 / 12 | 1.36 / 15.32 / 1.45 |
| Switch to Pictures (its pictures come in meanwhile) | 33 / 56 / 27 | 17.20 / 33.27 / 7.19 |
| Worlds in 3D's first page | 4 / 26 / 13 | 1.37 / 16.03 / 1.51 |
| Point at each tile of All tools | 38 / 37 / 37 | 12.49 / 12.47 / 2.32 |
| Every step of the script | | 879.6 / 1141.6 / 366.4 (-58 % from the first) |

A tab switch is nine pictures more than it first was, each a strip of the head (about 0.014 MP), for the same megapixels within a
tenth. Pointing and the pictures' coming in fell as well: a part that changed in one place no longer hands its window whole. In a
headset nothing changed by these fixes (SteamVR's one texture was already handed its changed rows); its bench was not run again.

**Since the re-check of 9fd6c694 the pill does not slide on a desktop.** Those megapixels count what is copied into a window's
picture, but Windows is then given the layered window whole (`desktop.rs`, `UpdateLayeredWindow`) and a Mac's panel is copied whole,
13 times a switch. So where the parts are windows a tab switch is a cut, one paint of the head as before the overhaul; the nine strips
of the table's "now" column are gone (not measured again). The slide comes back there with a window that can be shown in part.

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
3. Pages: the lists, N4N0's menu pages (`menu_ui`: the window's inks through `page_skin`, the sheet's ground through
   `panels::menu_page`; the avatar's screen and the floating N4N0 menu keep their theme) and Worlds in 3D's page on the sheet's ground
   (`Panel::ground`, three lines). The Worlds page's own cards still use the base inks: they follow once the gallery's scrolling work of
   the same batch has landed (both change `worlds/panel.rs`).
4. Motion: the morphs above.
5. What is left: the camera's tools, pills, captions, the dashboard tab's leftovers. The camera's round buttons are left as they are on
   purpose for now: they already are mid-tone discs in each tool's colour with a white glyph, which reads over any world behind them;
   as solids with dark ink they would be the loudest thing in the view, beside VRChat's own camera.
6. Squircles on every tile-shaped surface (its own commit, releasable ahead of the rest): "Type and shape" above. Pictures:
   `overhaul\squircle\` (`after-default`, `after-aurora` against `after\default`, `after\aurora`; `before-parts` and `after-parts` at the
   overlay's real texture size; `corner-compare.png`, a card's corner enlarged beside the window's card, with the three outlines on one
   drawing: the overlay's fits a squircle to 0.14 px and the window's to 0.17 px, where the round corner it had fitted a circle to 0.11).
