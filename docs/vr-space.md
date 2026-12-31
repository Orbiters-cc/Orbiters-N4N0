# The play space in VR

What *VR settings* does to SteamVR's spaces, and what it leaves alone. The code: `overlay/space_*.rs` and `vr_space/` in
`orbiters-desktop`, `lineup.rs`, `shake.rs` and `jump.rs` in `orbiters-smooth`, and the driver, `orbiters-smooth-driver`.

## Four things that move

| What | Where it is done | Kept |
| --- | --- | --- |
| The trackers' line-up with the headset | N4N0's SteamVR driver moves each pose of the second tracking system | `vr-space.json` in N4N0's configuration folder |
| Dragging and turning the space | SteamVR's play space, as a preview that is never saved | until SteamVR ends |
| Walking outside an instance of VRChat's | the same preview, counted apart | until an instance is joined, or SteamVR or N4N0 ends |
| A jump put right | the line-up is carried along; where the headset's own space jumped, the play space too, as the same kind of preview | the line-up only |

Whatever ends N4N0 ends all four: the driver passes poses on untouched once its owner is gone.

### What Fast walk leaves (batch 1315)

Fast walk moves the person through N4N0's driver, or through the play space (the same kind of preview) where that cannot be. The distance walked stays when
it is switched off: whoever walked somewhere stands there. It is given back

- at the next world change, on or off,
- at once when VRChat has been gone for three seconds, when the headset or its play space changes (SteamVR's universe), and when N4N0 ends,
- ten seconds after N4N0's overlay stopped answering, by the driver itself (`walk_writer_gone_ms`),
- when asked: *Back to my place*, beside the switch in the window and on Fast walk's tile in the headset, there while a distance is held,
- at once when the controllers were moved and the headset was not (a driver whose headset poses do not pass where ours moves them): hands metres from the
  head reach no menu.

**A recenter saves what it finds.** SteamVR's `IVRChaperone::ResetZeroPose` "overrides the user's previously saved zero pose" (Valve's `openvr.h`), and what it
finds is the headset as our driver tells it, walked distance included: a restart would not take that back. SteamVR tells of a recenter only afterwards, and
with the same event when another program moves the play space. So a jump of the play space by 0.3 m or more with the head at its centre, looking ahead, is
taken for one: the distance is given back, and the recenter asked again once the headset's poses show it. In the VR sandbox (31 December 2026) a
driver's offset of 1000 / -500 mm became a centre of 997 / -498 mm in SteamVR's setup. Its chaperone file had not been written three seconds later.

**Hiding a preview reads that file again** (batch 1316), so a recenter of this session is lost with it. Through the play space, *Back to my place* left the
person 354 mm beside where the walk began, and a recenter made in a walk did not count (the head 503 mm from the centre). It also hides late: what is
read at once is still the walk's, what is shown at once is lost. So once the poses show it hidden (a second at most), the play space SteamVR
gives is compared with where the walk began, and that is shown when they differ (`WalkBoost::settle`), and a reset told of meanwhile is taken for our own; a recenter under our preview is asked again once
the preview is gone. **Known limit:** when N4N0 ends, SteamVR drops our preview and goes by its
file, which we never write: after a recenter that is not in it yet, the person stands where the centre was before that recenter, until they recenter again.

## Walking and turning before there is a world

*Walk and turn outside VRChat*, on by default. The stick that walks in VRChat (fast walk's: the same hand, the same dead zone, ahead by the head
or the hand as set there) walks through SteamVR's play space at VRChat's running speed while no instance is there: SteamVR's home, no
game, VRChat starting or loading. `overlay/home_walk.rs` says when and how fast, `SpaceDrag::go` moves the space: everybody sees one
play space, so everything of ours that moves it has one owner.

The other stick turns the person about where their head is, as VRChat does (`TurnStick`, shared with what follows VRChat's own turning):
smoothly, nothing up to half a push and 200 degrees a second at the end, as VRChat was measured; or 30 degrees a push, the stick back at rest
between two, where VRChat's comfort turning is on. That setting is read from VRChat's registry. Neither the speed nor the angle of a step is
among VRChat's settings, so both are ours. Which hand walks and which one turns is VRChat's own binding, read from where SteamVR keeps it
(`home_walk/sticks.rs`), and only where it names one hand for each; otherwise fast walk's hand walks and the other one turns, which is what
VRChat ships for every controller. Nothing of VRChat's or SteamVR's is written.

- It ends as VRChat's log says *Joining*, before anybody is placed in the world, and the way walked is taken back at once; so it is when
  the switch goes off, another game has the scene, the headset comes off, or N4N0 or SteamVR ends. A drag of the space, and a jump put right,
  stay where they are; *Put my space back* takes both the drag and the walk.
- What comes back is not worked out from the steps: the play space as it would be had nobody walked is kept beside the one that is shown, a drag
  and a jump move both, and arriving shows the kept one, to the bit.
- The room's walls stay on the room's walls: only where the world is under them changes.
- Each stick does nothing while a menu of ours, SteamVR's dashboard, a capture or a calibration has it, and until it was at rest once after
  that: the hand that scrolls turns nobody while the other one walks.
- SteamVR's home environment turns the person with the sticks by itself (its own bindings), so there the turning is left to it. A Vive wand has a pad and no
  stick: VRChat turns by a click on it, only its touch is read here, so with wands one walks and does not turn.
- While another application moves the play space (OVR Advanced Settings' drag) it lets go, waits until that was quiet for 0.4 s, and goes on
  from where that left it. What it showed is what comes back.
- Steps are whole frames long and go with the compositor's frames. What is drawn for a place in the standing universe on a thread of its
  own (the avatar) corrects its placing by how far the space went meanwhile: `home_walk::stands` and `as_it_stands`.

## Two ways to calibrate, one engine

They stand side by side wherever one can be begun (`vr_space::ways`): on the VR settings of the menus and of the window, and on the page that
*Calibrate trackers* under our own Quick Menu opens. That page has a third thing first, *Fit my avatar*, which fits the avatar that is worn to
the trackers and moves nothing of the play space. A card guides either way once the menu is closed, says how far it is, and at the end that it
worked and how well, or why not, with both ways to go on.

*8 movements*: a controller and a tracker in one hand, slow figure eights. *Shake a tracker*: each is taken in the hand
with a controller and shaken for a few seconds; every further one makes the result more exact. Both compare how the two
devices turned and moved, find how much later one is than the other, and solve for where the second system lies in the first.
A line-up that is there already is replaced only by one that fits the new shake better.

A streamed headset tells where a controller is some milliseconds early or late, predicted ahead and smoothed: at the speed of a
shake that is centimetres. So `shake.rs` fits the delay as it wanders and what the prediction adds, lets every reading be late by
an amount of its own, and measures how rough the readings are from the shake itself. How sure the room is decides when a shake is
enough, never how far fast readings are off, and what was measured stays while the shake goes on: it is refused only when the two
are not in one hand, are not seen, or hardly turn. `lineup/tests/streamed.rs` plays such headsets.

Each shake leaves one line in the log, and the poses of the last five are kept in `vr-shakes.json` beside the line-up, without
serials or dates; nothing sends that file. `ORBITERS_SHAKES=<file> cargo test -p orbiters-smooth played_again -- --nocapture`
plays it again.

*Quick calibration*, offered after a jump, is one such shake.

### Seen live

While something is measured, each tracker is drawn where it is thought to be (`overlay/space_live.rs`): at first where it was, then as much of
the way to what the measure says as that is sure (`LineUp::guess`), the one in the hand going straight. The controller it is held with has a
ring, a line goes from it to the tracker, and the tracker's own ring fills with the measure; the card before the person says within how many
centimetres its place is known and what to do next.

Only that is shown: the driver moves nothing until a line-up is taken, and then once the marks stand where it has them, half a second later (a
second at most). What a body in VRChat has on its trackers so moves once, as before, and not with every correction on the way. The marks stay a
moment, then all of it is gone. SteamVR takes some frames to show the new places; until it does, each mark goes by whichever of the two is no
leap. Beside another calibrator there are no marks: what that one adds is known only at the end.

## Jumps

Watched for only with two tracking systems, with *Correct sudden jumps* on, with no other calibrator, and with nothing being
measured. A jump is every device of one system going by the same rigid motion between two readings, faster than people move,
while the other system's do not. A streamed headset's hands may be told of it up to 0.2 s after the headset or before it, so its leap
is kept that long for theirs; what fast motion may explain, a moment without readings included, does not count, and one that goes
back is none. It is measured once the headset stays where it went: a pose foretold from the last step goes too far at first. A recentre that SteamVR itself takes into its play space is what the person asked for: the
trackers are carried along with it, the play space is left where SteamVR put it. What happens while the headset is off cannot be measured: it is said,
and quick calibration is offered.

## Beside Space Calibrator

Space Calibrator's driver, and its forks', moves poses too, after ours. Two corrections must never add up, so while it is on
N4N0 decides whose the trackers are (`space_beside.rs`), by what is written down of its calibration and by what it really adds:

| Space Calibrator | N4N0 has no line-up of its own | N4N0 has one |
| --- | --- | --- |
| nothing calibrated for this headset and these trackers, and nothing seen to be added | as if it were not there: the avatar lines them up roughly by itself | ours is on |
| calibrated, and it is used | its own: nothing of ours is on, and the avatar takes the trackers where SteamVR has them | ours is on if it was made after that calibration, else its own |
| calibrated, and nothing is added for a minute | as if it were not there | ours is on |
| corrects all the time (continuous) | its own, and the sheet says so | its own, and the sheet says so |
| cannot be read, or adds something nobody wrote down | its own | its own; one made now holds until SteamVR restarts |

With one tracking system there is nothing to decide, and nothing is read or measured.

**What is read.** Its own calibration, twice a second while its driver is on: the value `Config` under
`HKCU\Software\Classes\Local Settings\Software\OpenVR-SpaceCalibrator`, and Nova's `%APPDATA%\space-calibrator\config.json`
(`space_profile.rs`). Nothing of it is ever written, and it is not kept or logged: only which pair of systems it is for, whether it
is continuous, and a number that tells one calibration from another (`over` in `vr-space.json`: the one ours was made after).

**What it adds** is measured at moments the trackers are still, from what our driver saw and what SteamVR shows. Ours goes on with
its inverse, so only N4N0's is left. That inverse is as it was when ours went on: it does not follow a correction that changes all
the time.

**It is calibrated anew while ours is on.** It measures the trackers as SteamVR shows them, through ours. So ours stays just as it
is, during and after, and what the two come to is kept as ours from then on: the person sees what they just made in Space
Calibrator, and does after a restart too. Made while N4N0 was not running, it is simply the newer one, and has the trackers.

*Undo* lets go of ours, and its correction is there again.

### Disable Space Calibrator

Only on that press. What is changed:

1. SteamVR's settings (`steamvr.vrsettings`, through SteamVR's own interface): `enable` in the section `driver_<name>` becomes
   `false` for each driver whose name contains `spacecal` or `calibrat` and is on. SteamVR does not load it at its next start.
2. SteamVR's list of applications: *start with SteamVR* is turned off for the applications whose key contains the same.
3. Such an application that runs is asked to close, and ended if it has not within four seconds.
4. Until SteamVR restarts its driver may go on adding what it last added: that is held aside as above.

Nothing is uninstalled, and none of its own files, registry values or profiles are written.

What 1 and 2 were before is written to `vr-space-other.json` in N4N0's configuration folder first; if it cannot be written, or
SteamVR refuses the first change, nothing is changed. *Turn Space Calibrator on again* puts both back as they were (a switch that was not there is
removed again), removes the file, and starts the application if it ran and its driver is still loaded; otherwise it is back at
SteamVR's next start. Turned on in SteamVR itself, it is on: the file is dropped.
