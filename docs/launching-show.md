# The launching show

What is seen in the headset from the press on Play until VRChat shows its own picture: 3D pictures all around the person, and before them a card that says
VRChat is starting, with Hide. N4N0's window shows none of it, whatever is started.

| Moment | What happens | Where |
| --- | --- | --- |
| Play is pressed | The process that made the press notes it and shows the dark at its next frame; the others follow the service's `LauncherState::last_start`, said right before VRChat is started | `launching::pressed`, `controller/launcher/launch.rs::launcher_start_begins` |
| The dark is there | A night with points of light, then the first 3D picture grows out of it, and each gives way to the next behind a wave of light from the feet | `overlay/worlds/show.rs`, `orbiters-reconstruct/src/change_gpu.rs` |
| VRChat is there | VRChat's log of this start has the person in the world (written as it lifts its black picture), and SteamVR has its picture for 0.4 s: all of it fades in 0.6 s and is let go of. 3 s later without SteamVR's word. The log read at the moment its process comes is still the one of the time before | `Facts::arrived`, `Facts::log` |
| It waits for its person (a sign-in), or has no log | It has had the picture for 20 s and goes to no world | `launching::ASKS` |
| The start fails | The pictures go at once; the card stays 30 s with the service's reason, Try again and Close. VRChat gone without a reason from the service is said after 2 s: the launcher's word, or its process, which counts for more once it was seen | `launching::Show` |
| It is given up, hidden, or everything is being closed | All of it goes and nothing is said | the same |
| It was pressed in a menu of ours | The menu closes once the service made it a start (what it answers instead is said in that menu), and the card comes | `Show::starts_here`, `OrbitVr::make_room` |
| The press starts nothing | The menu's own answer is not covered: a new reason, Easy Anti-Cheat's wait or a set-up ends the show at once, and 5 s without a word from the service do too | `launching::Instead` |

Nobody is kept in it for more than 120 s, whatever is said.

The light copies are made before SteamVR starts: by the service, 15 s after it started, while neither a game nor SteamVR runs. Where fewer than three can be made of the
pictures kept here, up to three small public ones are fetched (14 MB each at most, not over a paid line). While a menu of ours is open in the headset and no game runs, and
for a minute after, the show's graphics device stands ready with its first picture read; that picture comes in 1.1 s.

The card stands 1.5 m straight ahead, a little under the eyes, still in the room; who turns more than 60° away from it, or walks 3 m off, has it before them
again. It is in reach with a menu of ours opened meanwhile too: it then stands over the menu (`launching::VR_OVER_MENU`). Only SteamVR's dashboard, which takes the
controllers, hides it.

*Launch screen* in VR settings (`vr_space.launching`), on by default, turns all of it off: one that is up goes at once, and a start that fails is
then said where it was before.

## Which pictures

Only light copies (`overlay/worlds/light.rs`): at most 12, of at most 300,000 splats, about 10 MB each, made when a public picture of Worlds in 3D is
downloaded or later while VRChat does not run. Nothing is downloaded for the show.

- A picture shared with some players only has no copy (`light::for_everyone`), nor has a capture of the person's own library.
- Turned off, none is made of the pictures kept from before; one downloaded meanwhile still gets its copy, so that there are some when it is turned on.
- The public list is read once a session where there are copies: one whose picture is not in it for everyone any more is deleted.
- With none there is the night alone; with one, it takes turns with the night.
- The wave takes 3 s, from the feet to where 98 % of the splats are (400 m at most). It runs in the logarithm of the distance, so that every place takes as long to change, and
  slower where more is seen (`Pace`): a room fills the same time as open ground. No step of 1/30 s changes more than 12 % of the whole difference.
- It gives way to VRChat's start: a batch of over 13 ms on the graphics card is less fine from then on, and after one of over 16 ms nothing is drawn for twice as long; the wave
  waits meanwhile (`Budget::beside_a_start`).
- Reduced motion: no wave and no lean, each picture fades through the dark.

## Looking at it

- `orbiters-desktop --screenshot <folder> --only b1308-cards`: the card, in every language.
- `orbiters-desktop --world-bench <folder> --waves <folder> --kept <copy of the cache's folder> --listing <the list's JSON>`: the wave as an eye in the
  headset sees it, and what each frame takes.
