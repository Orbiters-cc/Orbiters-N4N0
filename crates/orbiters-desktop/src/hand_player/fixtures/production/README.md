# Production player optical replay

These are grayscale samples from a stand-in wearing the 1.0.29 player in the
15 December 2026 shared sandbox. They are test inputs, not headset results.
Numbers are frame indices from the corresponding round-four clip. The two
recorders sampled independently. They did not expose simultaneously.

* game is the 1280 by 720 client, captured separately from the live WGC queue.
* eye is the left compositor image saved by the film probe at 1584 by 1728.
  The driver's raw projection was -1.376, 0.839, -1.376, 0.900.
* The images keep the saved JPEG pixel grid. Luma uses (54R + 183G + 19B)/256.
  Background outside a small margin around the card was blanked for privacy.
  The playback QR area is obscured, including everything past x=879 in grab.
  No mark or tag was redrawn. The fixtures test geometry and recognition,
  not the full scene's false-positive rate, frame transport or colour conversion.

Start 13 and 16 are 745 ms apart with a clipped white margin. The calibration
test replays an intermediate stationary poll because 14 and 15 were not retained.
Start 18 is moving. Start 20 and 21 give an independent, more distant view.
Walk, back, turn and reverse follow the same broadcast. Grab 32 crosses release,
40 and 52 are 486 and 1351 ms later. The reference centres were measured on
connected bright discs inside dark rings. Coldside 16 is a different broadcast.
Its client shows a corner, while the full tag is visible in the eye.

Run the desktop tests filtered by production_frames and production_release.

## Round six

The two carry CSVs use frames 10 through 30 of the production (track) and
1.0.31-content (dev) right-hand lift. Time is copied QPC minus grip press,
in milliseconds. Hand Y comes from the right controller in the same film
sample. Grip Y is the midpoint of the largest blue handle component in the
left 550 columns of the full eye. Sky Y is the first row with more than 75%
bright pixels (each channel above 160) in columns 835 through 864 of the
paused movie. The exposed counts use BGR 168..186, 136..155, 101..121 in
x=120..1399, y=390..1279 and in the full native eye respectively. The old
region misses the lower band early in a lift. Keep both measures.

The replay compares two channels against the visible grip. Hand height
provides a normalized reach. The timed movie landmark includes the original
presentation latency and estimates the effect of an additional hand-pose
delay. Neither channel estimates a new pixel area or proves a headset result.

The carry PNGs are the independently recorded game frame 10, before lifting.
Only the upper left ring and interior ring are fully present. Rows above 280
and columns from 1000 on are blanked. The two far crops keep 128 by 64 pixels
from the garden walk with the bounds test avatar. Their origins in the
1584 by 1728 eye are (896,608) and (896,664). In each the left bright patch
is the displaced movie. The right patch is the card. They test rejection.
The separate range sweep resamples four full production window captures,
shifting each across four detector-grid phases. These are repeated views
of four scenes, not 16 independent live samples per width.

Run the desktop tests filtered by production_frames and hand_anchor.

## Peripheral vision, return and loaded reversals

The round-six samples use the same production avatar. The periphery and
reverse-drop images preserve the native compositor grid in nearflicker
frame 4 and retryreverse frame 9. They show the actual tag during a blank.
The approach image is the desktop window at frame 103 after the walk back.
Only pixels near the player are retained. The observed head did not move
within these clips.

visibility.csv is the elapsed capture clock in milliseconds, the stick
interval from the controller log, the closest OSCQuery X/Z and AngularY
sample, whole-card blanks by the round-six image masks, and the exposed
upper band at the sampled step in each return (frame 53). A zero band on
other frames means no landmark annotated. The visibility test transports a
measured room pose using the recorded yaw rates and varies the initial yaw.
It deliberately withholds subsequent reads while the movie covers its own
marks. The return test injects a decoded pose with the recorded p95 window
latency, during the measured step and again after stopping. This tests when
the video is allowed to return, not a reconstruction of terrain height,
the unknown live tracking matrix, or headset frame rate.

Round 8, production 1.0.29, missing inbound OSC. no-osc-grip.csv records
the elapsed compositor copy time, driver grip interval, right controller
pose (metres and yaw in degrees) and full native eye card-colour count.
The two grip images are the clean 1280 by 720 views at window frames 0
and 20. The latter was copied 1270 ms into the clip. Project the first
card using the observed upper corners and tag, then carry the orientation
using the controller yaw at 1262 ms. The shift comes from the picture.
The test checks the controller offset and release. It does not synthesize
an after-fix exposed area from a before-fix recording.

drop-before, drop-turn and drop-back are the same clean window at
retryreverse frames 0 and 20 and retryturn frame 20. The tag is clipped.
Use the sampled eye and the first frame's three ring centres, selecting
the pitched solution near the logged release pose. Check the actual lower
ring positions after each turn. The test never supplies angular velocity.
