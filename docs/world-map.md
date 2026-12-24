# The live map of a world, and what moves by it

`crates/orbiters-world-map`. One map for whatever moves on its own in a VRChat world: the camera of a 3D picture of the world, the camera of
a scan, and the avatar an agent walks. It says of every 20 cm around the player whether it is free, solid or unknown, from the depth frames of
the recording under way and the poses they were taken from.

## What it believes

- **Depth** opens what it looks through, up to 14 m, and makes solid what it hits twice. It is what the world's shaders write: a sign or a
  poster without a shadow pass is missing from it, and every frame from every side agrees on the wall behind. No rule over depth alone finds
  such a sign; the map can be told of it by something better (`Map::solid`, which then wins), and nothing tells it so today.
- **"Nothing there"** is sky only over the horizon, and opens no space past the surfaces around it: a door or a window without depth is no way
  out. A way that reads nothing under the horizon either is past the edge of the place: nothing there opens anything, and the camera flies by all
  the other ways. Where that is so for more than three quarters of the ways looked at, and for one bin in twenty of all, the world writes
  no depth.
- **Where the player stands is free** and inside, whatever depth says. Only the free space joined to them is reachable, so the outside of a
  closed room is never a goal. A camera left on the other side of a wall goes in to the player once, first, and stays.

## The camera's flight (`explore.rs`)

After its opening turn the camera plans a third of a second at a time, 0.15 s before the last piece ends, with every depth frame that has come by
then (`controller/world_map.rs`). For places all over the free space it weighs what each view from there would add: unknown space, surfaces seen
from few sides or not from this one, larger where the ray ends farther, less far from the player. It goes to the best for its way, looks at the best for
where it will be, and plans to keep a voxel's width from anything solid; it may brake inside that width for a wall that shows up late. Speed and
turn carry over between pieces and are limited, so neighbouring pictures overlap. A view that was taken is worth a fifth from then on, whatever
the map still misses of it: nothing can hold the camera in one place. It ends when its time is up or no view adds much. The camera goes back to
where it was.

A world that its opening turn shows to be without depth has no map: a picture flies there as it did before the map (`around.rs`). Were it flown by
the map, the camera would go around the player's head, 30 cm away, and over to where it stood and back, the only space known to be free: pictures
too near together for a reconstruction to measure anything by.

A picture of the world and a scan differ in their limits alone (`Limits::picture`, `Limits::scan`). A scan is slow and takes 45 s at most, and
stays with each goal until its view is taken (`whole_views`): it left places before its gaze had come round otherwise, and came back for ever. A
picture is fast enough to see its goals on the way, and covers less when it waits for them.
A picture of people goes around its people as before (`controller/around.rs`).

## Checked in simulated worlds

`sim.rs` has worlds of boxes (a closed room, its corner, rooms joined by doors, behind a sign, signs without depth, the open, a camera left outside, a
world without depth, rooms made up from a number), draws the depth frames a flight would get, with their rate and delay, and scores the flight:
the share of the reachable surface seen, the share held (5 pictures or more, two of them 10° apart), both within 5 m of the player and
everywhere, poses in walls or outside, overlap between neighbouring pictures, speed, acceleration, turn. `cargo test -p orbiters-world-map table --
--ignored --nocapture` prints them. They check the logic of a flight, not VRChat.
The planner's constants came from a search over rooms 1 to 12, and were judged on rooms 13 to 24.

Two switches in `controller/world_map.rs`: `BY_THE_MAP` off, pictures of the world fly as before the map (`around.rs`); `SCANS_BY_THE_MAP` off, as it
is until a scan by the map was seen in VRChat, scans fly their rings (`scan/rings.rs`).
