# Styles, new backgrounds, two themes, a see-through window (batch 1260): the design

Status on 2026-12-28: the styles, the six backgrounds, rain over one's own picture and their settings are built and tested.
The two themes are built and tested (a frame costs 0.03 ms more of the processor in Pixel art, 0.02 in ASCII, none more in all; `--gpu-bench frametime
--appearance pixel-art`). Letters below 17 points keep the chosen font: the pixel font's C and O are one blot there. The see-through window is designed here only.

## What the pages named show, and what ours does differently

No code of theirs was copied or kept. All were opened and watched moving; the pointer and a press were tried on the last six.

| Page | Seen | Ours |
| --- | --- | --- |
| Pixel Charts | Six looping charts of coarse pixels on dark violet cards: dithered fills under lines, a donut and a radar, stepped corners, cyan, pink and yellow | The Pixel art theme's fills and corners, in the app's own colours |
| Pixel Motion | Six tiles of coarse pixels: an activity grid, a selection box with a pixel cursor, controls that work themselves, a rainy town, an equaliser | The theme's controls and its small stepped movements |
| Elegy | A ringed planet in black and white, one side blown away in streaks and dust, still stars. No answer to the pointer | **Shedding Moon**: a moon without rings, in the theme's colours; the pointer turns the wind |
| Sword | A dithered moon behind a hill, a sword with a fluttering cloth, grass, specks. No answer to the pointer | **Lantern Hill**: a tree with a swinging lantern and petals; the grass bends away from the pointer |
| ASCII Saturn | A slowly turning ringed planet in coloured characters. No answer to the pointer | **Ringed Giant**: a planet with its shadow on the rings and a small moon, drawn normally; ASCII is one choice of style |
| Koi Pond | A pond from above: nets of light, koi, lilies. Moving leaves a wake, a press sends a ring | **Koi Pond**: the same two answers, own drawing, fish in the colour across the wheel from the water |
| Raindrop Shader | A blurred house behind misted glass, drops that merge, slide and refract. No answer to the pointer | **Rain on Glass**: street lights behind it, or one's own picture or video; the pointer wipes the mist |
| Halftone Nebula | Crimson gas in round dots, stars, three depths; the pointer lights it, a press sends a ring and leaves a star | **Dotted Nebula**: the same answers, own gas with a hollow in it, the theme's colours |

## The styles: passes over any background

`background::Finish { style, grain, rain }` belongs to the `Backdrop`; `finish.rs` runs it after the picture is drawn:
picture, then rain (a very small blur and the glass), then the style, then the composite there always was.

- **Pixel art**: one texel a cell of 3, 5 or 8 points, always whole screen pixels. A scene is drawn in eight colours made of
  its own three, mixed by a 4 by 4 ordered dither. One's own picture keeps its colours, in five steps a channel. The
  composite lays it with a nearest sampler.
- **ASCII**: one texel a character (10, 15 or 20 points tall) holds its ink and which one it is; the composite draws the
  letter at the screen's own pixels. Twelve characters in the order of the ink they have in the app's fixed-width font, and
  `| / - \` along clear edges.
- **Over media**: the loading threads shrink the picture to 480 pixels (960 with rain) and the GPU does the rest.
- **Words stay readable**: a style is never brighter than the scene's `peak`, which the veil reckons with.
- One setting for all backgrounds. Crossfades, the still frame and the rests are the present ones.

## Cost

A background at rest, unfocused, with a game or with reduced motion draws nothing, as now: the new code asks for frames only
through `Motion::moves`, and the pointer is noted only then. The styles add one pass of at most a few hundred thousand texels
and draw the scene itself at three pixels a cell or less.

`--gpu-bench backgrounds --size 1280x820` on an Apple M3, the lower of the medians of five runs (the computer was building at
the same time, so single runs vary by up to twice):

| | ms a picture | share of the GPU at its pace |
| --- | --- | --- |
| Wool Stitches (present, the dearest) | 3.4 | 4.1 % at 12 a second |
| Koi Pond | 2.5 | 3.7 % at 15 a second |
| Koi Pond in Pixel art / ASCII | 2.7 / 2.4 | 4.1 % / 3.6 % |
| Rain on Glass | 2.0 | 3.0 % |
| Shedding Moon | 3.0 | 4.5 % |
| Dotted Nebula | 2.1 | 3.2 % |
| Lantern Hill | 1.6 | 2.4 % |
| Ringed Giant | 0.9 | 1.3 % |
| Gradient Waves / in Pixel art / in ASCII | 1.0 / 0.7 / 0.7 | |

Not measured yet: an integrated GPU of a PC.

The most a scene may cost is the present dearest one: Wool Stitches, 5.2 ms a picture on a UHD 770 at 12 a second. Rain on
Glass, Koi Pond and Dotted Nebula are the ones to watch; their pixel budgets in `density` are what to lower.

## The two themes (not written)

Both are `looks::Theme` values beside Retro, and reuse its way: tokens set once, a pass over the frame's shapes, `keep` for
what must stay itself. Unlike Retro they keep the person's accent, surfaces and background, whose style follows the theme
unless one was chosen.

| | Pixel art | ASCII |
| --- | --- | --- |
| Corners | Stepped, in 3-point pixels | None: `+` at the corners of frames |
| Borders | 3 points, a light side and a dark side | `-` and `\|` for frames and cards, whole-pixel lines for small elements |
| Font | A bundled pixel font for headings, badges and numbers; the chosen font for running text | The app's fixed-width font everywhere (`retro::fit` keeps words whole) |
| Dithered fills | Progress, sliders, chart areas, the primary button's shade, a frame's shadow | The same places in ` .:-=+*#%@` |
| Icons | Drawn on a 12 by 12 grid by the pass | A character where one says it, the icon otherwise |
| Movement | In steps of a pixel, 12 a second | Characters appear in order, once |

- **Contrast**: a dither is never put under words. Text lies on a flat tone, checked by `look::contrast` as now.
- **VRChat's menus**: they get the theme as a value of `MenuLook` after the window has it, with cells of at least 4 texture
  pixels and no movement in the dither: finer patterns shimmer in a headset.
- **Font**: a pixel font with Latin, Cyrillic and Polish letters under the OFL is to be chosen; Japanese, Korean and Chinese
  keep the system's.

## The see-through window (not written)

One setting: the background **See-through**, with *Blur* from 0 to 100 % and *Darkness*. Words need a ground they can rely
on, so the veil assumes white behind the window; at AA that is a strong darkening, stronger still with no blur.

| System | What can be done by public means | The amount |
| --- | --- | --- |
| macOS | `NSVisualEffectView` behind the content (macOS 26 also has `NSGlassEffectView`) | No radius in either. Publicly the amount is only how much of the blurred view shows over the sharp desktop |
| macOS, private | `CGSSetWindowBackgroundBlurRadius`, which winit's own `set_blur` already calls with a fixed radius | A true radius. Private: Apple may change it |
| Windows | The system's backdrop materials; made by the PC's builder on this setting | Fixed by the system; the same mix as on macOS |
| Linux, KDE on Wayland | `org_kde_kwin_blur`, through winit | On or off; the amount is KDE's own setting |
| Linux, elsewhere | Transparency alone | None: the row says that this desktop has no blur, and Darkness stays |

- The window must be made transparent when it is created (`with_transparent`), so turning this on asks for a restart of the
  window. An opaque window stays the default: a transparent one is composed by the system at each frame.
- The system does the blur: it costs the app no pass, and nothing when the window is hidden.
- **Needed from the glass code**: its copy of the page has no picture of the desktop. Glass and translucent frames must use
  the assumed ground there, or be drawn Plain while the window is see-through.

## Order of delivery

1. The styles, with the pointer's code. 2. The backgrounds, one by one: Shedding Moon, Ringed Giant, Lantern Hill, Dotted
Nebula, Koi Pond, Rain on Glass with rain over one's own media. 3. Pixel art, then ASCII. 4. The see-through window.

To hold a scene back, take it out of `BACKGROUNDS` and `Scene::ALL`; nothing else depends on it.
