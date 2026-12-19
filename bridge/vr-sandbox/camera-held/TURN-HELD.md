# Held-camera turn, round 4 (`b1227/camera-held`)

This replaces steps 3-5 of TURN.md (a) for the held camera. Build, keyframes, collect and post stay as written there.

Offline first, with no VR:
```
python camera-held/held_turn.py dry --kf <keyframes> --shots turns/1219-0529-camera-held/shots --log turns/1219-0529-camera-held/vr-test.log
```
It must print `dry check PASSED`. It checks:
- the 14 motions, in the guide's order, and the schedule (8 s ready, 14 slots of 8 s);
- the written speed: on a virtual clock at 2, 4 and 8 ms a call, and on the real clock at 3 ms a call, it must reach 60 Hz;
- the menu check: the 05:29 turn's `frame-wrist-roll-slow-mid.jpg` is refused (a menu over the panel), and `camera-open.jpg` is
  accepted and judged "not held";
- the held judgement from the log;
- the take point.

In the turn (the orchestrator's grant, one VRChat launch, profile 1):
1. Check that the owner's SteamVR, VRChat and installed N4N0 are closed, then copy `steamvr.vrsettings` to `$T`.
   Write the START line in the turn ledger.
2. `preflight.py pre ... --camera`. Do NOT pass `--held right`: it grips at `CAMERA_RIGHT`, 34 cm from where VRChat
   opens the panel, so VRChat never took the panel; only our reckon believed it.
3. Run the openings. Each one releases the camera, closes it, opens it again while filming the mirror for 3 s, then takes
   it in the right hand. The take puts the right controller on the panel, grips, moves 5 cm, and waits until N4N0's marks
   measure the panel in that hand.
   ```
   python camera-held/held_turn.py opening --logs <exe>/logs --out $T --name marks-1
   python camera-held/held_turn.py opening --logs <exe>/logs --out $T --name marks-2              # laid by the fit marks-1 kept
   python camera-held/held_turn.py opening --logs <exe>/logs --out $T --name window --no-marks    # the marks not read
   ```
4. Run the carries:
   ```
   python camera-held/held_turn.py turn --kf <keyframes> --exe <exe> --logs <exe>/logs --out $T
   ```
   This plays the carries device, frame and turn. Each carry has two recordings, one for the slow slots and one for the fast
   slots. For each recording:
   - the recorder is re-armed;
   - the app is started with `camera-carry.txt`;
   - the right grip stays at 1, and the marks must confirm the hold, else one take;
   - before each motion: its first pose, then a mirror frame with no menu (one press if a menu is seen; still seen: the
     motion is skipped);
   - the motion is played at its written timing, with a mid-motion frame from `probe.exe`, which does not stall the poses.

   After all six recordings, each motion with 0 looks is repeated once while the budget allows.
   The results go to `$T/held-turn.json` and the frames to `$T/shots/`.
5. Collect the logs, then run post and shutdown as TURN.md says. Check the vrsettings hash and that no VR process is left.
   Write the FINISHED line in the ledger.

Motion Smoothing cannot be shown in this sandbox: its null driver reports smoothing off, and VRChat runs at the display's
rate. Making frames miss would take a VRChat launch option, which means a second launch, or SteamVR's own settings, which
are the owner's. It is left for the owner's headset.

## Learnt in the 06:44 turn (fixed in held_turn.py)

- **Paused overlay.** The headset reads "taken off" about 10 s after its pose last changed (the 06:44 recordings: placements stop ~10 s after the head's last change), and the overlay then pauses: no reading,
  no tools. An opening pressed in that state is only seen later. Snap-turn and sideways keyframes hold the head still, so they
  got 0 looks in every carry. Since round 5, `play` sways the head 1 mm (0.7 Hz) to keep it worn. `covered_marks.py <turn folder>` counts, per motion, the looks lost and the marks the card as it lay before covered.
- **The take.** A right grip on VRChat's panel does take it. Our reckon believes it once our keeper keeps measures with the
  panel in that hand. Proven: the headset kept awake, the right controller at the marks' measured middle (+2.6 cm up,
  +1.5 cm toward the eyes), the left grip released, 1.5 s to settle before moving.
- **Menu gate.** `wear.menu_seen` takes our guide card and tools for a menu (four presses on a clear view). The gate is now
  the app's own reading (`app_menu`: its Quick Menu tabs reading and `main=` from VRChat's log). The frame is kept as
  evidence only.
- **Slot 0 and 1 (wrist roll).** The take after each app start takes about 12-18 s, which is past wrist-roll's slots. Next
  time: do the take before the recorder is armed, or let the guide's ready time cover it.
