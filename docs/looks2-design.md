# Styles, new backgrounds, two themes, a see-through window (batch 1260): the design

Status on 2026-12-28: the styles, the six backgrounds, rain over one's own picture and their settings are built and tested.
The two themes are built and tested (a frame costs 0.03 ms more of the processor in Pixel art, 0.02 in ASCII, none more in all; `--gpu-bench frametime
--appearance pixel-art`). Letters below 17 points keep the chosen font: the pixel font's C and O are one blot there. The see-through window
is built for both. On Windows 11 it was seen in the real window over a white, a black and a busy picture. On a Mac it was tested
without a look at it on a real desktop yet: the blur the window server draws, and the window that opens again by itself, still have
to be seen there (`--only appearance-home-bg-see-through` draws its pages, their ground see-through in the picture).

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

## The two themes

Both are `looks::Theme::Cells(Art)`, beside Retro, and reuse its way: pages draw as ever, `cells::finish` goes over the boxes of a
frame when its pass ends, `retro::keep` says what must stay itself. Unlike Retro they keep the person's accent, surfaces and
background, whose style follows the theme unless one was chosen.

| | Pixel art | ASCII |
| --- | --- | --- |
| Corners | Stepped, in 3-point pixels; faces and dots too | None |
| Borders | A light side and a dark side, a pixel wide | `+`, `-` and `\|` round boxes of 24 points and more |
| Font | Pixelify Sans (OFL; Latin, Polish, Cyrillic) from weight 600 up: headings, buttons, numbers. Sentences stay in the chosen font | The app's fixed-width font everywhere (`retro::fit` keeps words whole) |
| Dithered fills | The end of a progress bar or a slider, a button's foot, a window's shadow, gradients that are opaque | The same bars and gradients in the background style's characters |
| Icons | On a grid of about 12, each pixel whole screen pixels | A character where one says it, the icon otherwise |

- **Contrast**: a dither is never put under words. Text lies on a flat colour, checked as in the usual looks.
- **Not done**: stepped movement (a switch's block goes in pixels, springs stay), and VRChat's menus. They would get the themes as
  values of `MenuLook`, with cells of at least 4 texture pixels: finer patterns shimmer in a headset.

## The see-through window

The background **See-through**, with *Blur behind the window* (0 to 100 %) and *Darkness over the desktop*. Words need a ground they
can rely on, so the ground laid over the cleared window is as opaque as AA needs over a **white** desktop (about 70 %), and
Darkness goes from there to the plain window. The setting's own line says so. Tests hold every palette over white, black and red.

`see_through::system::apply(on, blur, frame) -> Can { see_through, steps }` is the one function per system. It answers what the
system can really do; the settings offer that and no more (`steps` empty: any amount).

| System | How | The amount |
| --- | --- | --- |
| macOS | The window server's own blur by its radius, the call winit's `set_blur` makes. Private, so it is looked up at run time | Any, to a radius of 64 |
| macOS, should that call be gone | `NSVisualEffectView` behind the content | Any: how much of the material covers the sharp desktop |
| Windows | A composition tree under the window's own picture: one backdrop brush through our own Gaussian (`see_through/behind.rs`). Documented calls only | Any, to 48 points |
| Windows, should that be refused | Transparency alone | None, and the row says so |
| Linux, KDE | Its blur, through winit | Off or on; how strong is KDE's own setting |
| Linux, elsewhere | Transparency alone | None, and the row says so |

- **Turning it on**: a window is see-through from its making or never. An opaque one says in one line that it opens again, waits
  1.6 s and until nothing in it would be cut short (`App::may_rest`), keeps its page and place, and ends; the service starts the next
  one once it is gone. So the old one is not seen again, but there is no window for about a second. Turning it off paints it over whole.
- **Cost**: the system does the blur; the app draws one rectangle in the background's place. An opaque window stays the default.
- Retro and Optimized rendering have grounds of their own: the window is opaque in both.

### Windows' part

Measured on Windows 11 build 22631, as how wide a hard edge behind the window becomes:

| Way | Width of the edge |
| --- | --- |
| Backdrop brush and our Gaussian of 0 / 1 / 4 / 12 / 30 / 80 pixels | 0 / 2 / 10 / 30 / 76 / 194 pixels |
| The accent policy (undocumented), the host backdrop brush | One amount, 76 pixels or more |
| Mica, acrylic and tabbed backdrops of DWM | Flat grey while the window is not the active one |

Only the first gives a slider that means something, and it needs no undocumented call.

- **Nothing may lie between.** GDI's surface of a window is white and opaque under ours, so a see-through window is made without
  one (`WS_EX_NOREDIRECTIONBITMAP`, in the vendored eframe). That is only possible at its making.
- **Two trees on one window**: wgpu's is made the upper one (`leave_room_behind`, in the vendored wgpu-hal), the blur lies under it.
- **The start**: the tree starts with the ground's tint, before the first frame, and drops it at that frame. No white or black flash.
- **The blur is animated by the compositor**, on a thread that otherwise waits for a message. The app draws nothing for it.
- We never capture what is behind: the compositor blurs it and we cannot read it.

What it costs, in percent of the GPU, see-through off and on (short runs, 1272 x 814, dwm.exe with the other windows of the desktop):

| | Off | On |
| --- | --- | --- |
| RTX 4080: ours, at rest | 0 | 0 |
| RTX 4080: dwm, nothing moving behind | 1.0 | 1.7 |
| RTX 4080: dwm, a picture moving behind | 2.5 | 3.2 |
| UHD 770: dwm, nothing moving behind | 3.3 | 2.0 |
| UHD 770: dwm, a picture moving behind | 3.3 | 4.6 |

The two still numbers of the UHD 770 say how much such a run wavers. The app's own memory went from 201 to 166 MB.

Not proven: a lost graphics device with it on (it takes the same way as turning it on, a window made anew), Windows 10, and a window
going between screens of different scales. At a blur of 0 the words of other windows compete with the page's, though ours keep
their contrast.

### Glass and Translucent over it

`orbiters_ui::see_through::now() -> Option<Ground>`, set by the window each frame before anything is drawn. `None`: an opaque window,
as ever. The page's copy has nothing of the desktop in it: where the window was cleared, its alpha is the tint's. So a surface on the
page is its own colour over the ground (`glass::veil`), and a panel over the page takes the page away under it and lays itself there:
the blurred copy with its alpha, and the ground's colour as far as words need (`Through` in `glass.rs`).
`ground.brightest()` is the lightest its words may lie on (what a white desktop leaves), `ground.over(c)` the
same for any colour, and `theme::generation` changes when the ground does.

## Order of delivery

1. The styles, with the pointer's code. 2. The backgrounds, one by one: Shedding Moon, Ringed Giant, Lantern Hill, Dotted
Nebula, Koi Pond, Rain on Glass with rain over one's own media. 3. Pixel art, then ASCII. 4. The see-through window.

To hold a scene back, take it out of `BACKGROUNDS` and `Scene::ALL`; nothing else depends on it.
