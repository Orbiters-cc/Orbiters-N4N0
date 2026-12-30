# The launching show

What is seen from the press on Play until VRChat shows its own picture: in the headset all around the person, in N4N0's window over Home.

| Moment | What happens | Where |
| --- | --- | --- |
| Play is pressed | The process that made the press notes it and shows the dark at its next frame; the others follow the service's `LauncherState::last_start`, said right before VRChat is started | `launching::pressed`, `controller/launcher/launch.rs::launcher_start_begins` |
| The dark is there | A night with points of light, then the first 3D picture grows out of it, and each gives way to the next behind a wave of light from the feet | `overlay/worlds/show.rs`, `orbiters-reconstruct/src/change_gpu.rs` |
| VRChat shows its picture for 0.4 s | All of it fades in 0.6 s and is let go of. In the headset: VRChat has SteamVR's scene and SteamVR is not loading. In the window: VRChat's own window is on the screen, or, for a start in VR, the overlay is in the headset | `launching::Facts::shows` |
| VRChat is there, but that is never said | It goes all the same: VRChat has had SteamVR's scene for 5 s, whatever is seen of it, or its own log says it is in a world | `Facts::has_it`, `Facts::in_world` |
| The start fails | The pictures go at once; the card stays 30 s with the service's reason, Try again and Close. VRChat gone without a reason from the service is said after 2 s: the launcher's word, or its process, which counts for more once it was seen | `launching::Show` |
| It is given up, hidden, or everything is being closed | All of it goes and nothing is said | the same |
| The press starts nothing | The page's own answer is not covered: a new reason, Easy Anti-Cheat's wait or a set-up ends the show at once, and 5 s without a word from the service do too | `launching::Instead` |

Nobody is kept in it for more than 90 s, whatever is said.

The card is in reach with a menu of ours open too: it then stands over the menu (`launching::VR_OVER_MENU`). Only SteamVR's dashboard, which takes the
controllers, hides it.

*Launch screen* in VR settings (`vr_space.launching`), on by default, turns all of it off, in the headset and in the window: one that is up goes at once,
and a start that fails is then said where it was before, on the page.

## Which pictures

Only light copies (`overlay/worlds/light.rs`): at most 12, of at most 300,000 splats, about 10 MB each, made when a public picture of Worlds in 3D is
downloaded or later while VRChat does not run. Nothing is downloaded for the show.

- A picture shared with some players only has no copy (`light::for_everyone`), nor has a capture of the person's own library.
- Turned off, none is made of the pictures kept from before; one downloaded meanwhile still gets its copy, so that there are some when it is turned on.
- The public list is read once a session where there are copies: one whose picture is not in it for everyone any more is deleted.
- With none there is the night alone; with one, it takes turns with the night.
- Reduced motion: no wave and no lean, each picture fades through the dark.
- In the window with the interface on Optimized, or without a graphics card: painted points of light.

## Looking at it

- `orbiters-desktop --screenshot <folder> --only b1308-cards`: the card, in both places and every language.
- `orbiters-desktop --screenshot <folder> --only b1308-launching` (`ORBITERS_SHOT_GPU=card`): the window through seven starts, with made-up places.
- `orbiters-desktop --world-bench <folder> --waves <folder> --kept <copy of the cache's folder> --listing <the list's JSON>`: the wave as an eye in the
  headset sees it, and what each frame takes.
