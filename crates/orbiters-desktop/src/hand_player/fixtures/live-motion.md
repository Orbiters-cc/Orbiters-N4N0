# Recorded player cases, 15 December 2026

These are measurements from a stand-in avatar with the development 1.0.31 player in the VR sandbox. They are not headset measurements.

## Time series

The CSV retains the original clip name, frame number and the difference in milliseconds between the left-eye copy timestamp and clip start on the monotonic performance counter. The gaps are real. Use the timestamps, not the nominal movie frame rate.

The next two fields are the centre of the cyan grip bounding box in the 1584 by 1728 left eye. The return clip uses the right grip. The other clips use the left one. The final fields are the longest visible card strips along the two axes, in pixels. A zero strip does not prove alignment, especially if video covers a grip.

The anchor test feeds the change in grip position in the image plane as an observation, leaving incoming motion silent. It uses a 600 mm card and the approximate projected width in that clip, 550 to 730 pixels. This measures correction in isolation. It does not reconstruct 3D motion, depth or rotation. The delayed test interpolates between the same samples to expose the error while waiting for the next measurement. It reports hidden time separately. The source recordings were sampled much less often than the display, with only selected frames retained.

## Image tests

The images contain client luminance at native resolution, with the background suppressed and QR payload removed. The tag and the visible ring locations come from the captures. The source of start and stop was oscwalk frames 0 and 24, turn was oscturn frame 24, drop was oscgrabmove frame 24, covered was both-game and side was oscwall frame 15. The paired images are the same stationary screen in the game client and the compositor before the movie covered it, from oscstart.

The replay estimates the eye projection because the recording did not include the headset's raw projection. Fitting the five disc centres in the three unobstructed client views as a 16 by 9 rectangle with zero lens distortion gave pixel focal lengths 823 and 874 and principal point (860, 151). Mapping through the paired discs gives eye focal lengths about 713 and 757 and centre (982, 683). Only the test uses these estimates. Runtime uses the eye projection supplied by SteamVR. Replaying a stationary pair three times tests the fit and its time gate, not the likelihood of receiving three usable pairs live.

The clipped drop has no readable header. Its two lower rings are at about (357, 210.5) and (1130, 210.5). The test seeds an existing front-facing plane at a range of offsets from those measurements. Two rings can correct a translation on that plane. They cannot establish a new screen or measure its depth.
