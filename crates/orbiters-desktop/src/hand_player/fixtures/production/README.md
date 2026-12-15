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
