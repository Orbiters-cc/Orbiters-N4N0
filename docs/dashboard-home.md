# SteamVR's dashboard tab is the window's Home

Batch 1130 P (2026-11-30). The owner: "replace all the UI / pages of Orbiters N4N0 in the steamVR app menu by a copy of
the Home tab in the Orbiters N4N0 desktop window." Code: `crates/orbiters-desktop/src/overlay/tab.rs` (and its tests),
the loop in `overlay/mod.rs`.

## What it is

The Orbiters tab of SteamVR's dashboard (opened from the dashboard's app bar) draws `pages::home::show`, the window's
Home, from the same code: its cards, Play and Options, the friends' list, Customize, Where, the groups, All tools, every
feature page Home opens and the way back. Nothing of Home is drawn by the tab itself, so the two cannot drift apart.
`pages::home::State::in_dashboard` is the tab's own Home state; its N4N0 menu holds the QR code scanner and the friends
list as `MenuHolder::Dashboard`, so the window's Home and the tab never stop each other's.

The old tab's own pages (the recorder and its streams, N4N0's Talk and "Hear yourself", the walk boost page, the T-pose
calibration with its mirror and hand targets in the play space, the Float button and the floating panel it opened) are
gone, with their strings and screenshot scenes. What other overlays use (the menus around VRChat's, the wheel, the camera,
the side tiles, the watch, the strip, the band) is unchanged.

## Only the tab's

- **Size.** 1280 × 800 pixels at 1.25 pixels a point: Home is laid out at 1024 × 640 points, the room it has in a window
  of 1256 × 680 beside the sidebar, 2 m wide in the dashboard as before. Text and controls are the window's sizes.
- **Painting.** On the CPU, as every surface of the overlay process (`orbiters_ui::software`, only what changed).
- **Background.** The window's glow, scene or picture, as one still picture (`appearance::still`): drawn once by the
  window's own `Wallpaper` on a GPU device made for that picture (`Offscreen::for_one_picture`, the high-performance
  GPU), read back and dropped, then painted under every frame. Made again when the look changes (after 400 ms of
  settling) or the glow's mood does (recording). Home's colours over it are the window's (`theme::in_tokens` with the
  ground's tokens, `theme::with_background`), on the tab's thread only: the menus around VRChat's keep theirs. The
  scenes do not move in the tab (as in the window while VRChat or SteamVR runs, unless "while playing" is on); without
  a GPU, the page's ink.
- **Laser.** SteamVR's laser mouse (`SetOverlayMouseScale` 1280 × 800, from the bottom left) is Home's pointer; its
  smooth scroll (`SEND_VR_SMOOTH_SCROLL_EVENTS`) is Home's wheel, in lines; a drag scrolls too (egui's drag to scroll).
  Hover, press and release are Home's own.
- **Keyboard.** A text field of Home's that takes the focus opens SteamVR's keyboard for the tab
  (`ShowKeyboardForOverlay`, minimal mode: each key reaches the field as typed). Backspace and Enter are keys; Done is
  Enter and lets the field go (a search searches, a multi-line field gets no line break); the keyboard closes when the
  field lets go, or the tab hides (only the keyboard it opened).
- **Other pages.** What Home sends to another page of the window (Settings, VRChat account, Unity projects, Photos &
  captures) opens that page in the window on the desktop (the service's ShowPage) and the tab says "Opened on your
  desktop: look at it in SteamVR's Desktop view". A web link opens in the desktop's browser, with the same words; a
  copied text goes to the desktop's clipboard.
- **No file dialog.** "Upload a new icon" (a group's icon) and "Choose a picture…" (the banner studio) are not offered in
  the tab (`pages::in_dashboard`): nobody in the headset sees a dialog on the desktop, and the overlay's loop would wait
  on it. The VRChat icons and gallery stay.
- **Toasts.** Home's toasts and the service's notices show in the tab while it is open.
- **Hidden.** When the dashboard closes or another tab is chosen, what Home's page holds lets go (the scanner, the
  friends a Share to … reads), as when the window leaves Home.

## As the first page of our own Quick Menu

Before VRChat has an instance, the Quick Menu of the worn avatar opens on this same Home (batch 1291): a `Tab` of its own
at the page's size (`overlay/orbit/launcher.rs`), painted on the CPU at the menus' pace and only when something of it
changed, given back 20 s after the menus close. Its pointer is the menus' laser, its scroll the stick, its keyboard the
menus' own. Home has no title and no VR settings tile (batch 1308): the VR settings are a button in the row under the Quick
Menu, and under All tools in the dashboard and the window. In both of SteamVR's Homes Play is in VR alone.

## Pictures

`orbiters-desktop --screenshot <dir> --only dashboard`: each scene as SteamVR gets the tab (`dashboard-*.png`, 1280 ×
800), the window's Home from the same scenario (`-window.png`) and both side by side (`-compare.png`).

## Not verified in a headset

Everything here ran without SteamVR: the tab's frames, the laser and keyboard events as SteamVR sends them (recorded
shapes from Valve's `openvr_capi.h`), the background's picture. Untried with a headset: the smooth scroll's step size
(SteamVR's deltas taken as wheel lines), SteamVR's keyboard in minimal mode for an overlay of a background application,
how readable 11–13 pt text is at the dashboard's distance, and the time the background's picture takes on the
person's GPU.
