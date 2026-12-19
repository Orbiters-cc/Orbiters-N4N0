# Translation turn (translate_turn.py)

What the first turn (2026-12-19) taught:

- The stand-in settings must have `keep_english: false`, or the board's English lines are read and none is shown.
- `pre --respawn` refuses right after the single launch (no spawn reference yet, the view did not change); acquire
  again with `--no-launch` on the same VRChat instead of respawning.
- The walk to the board is sensitive: 0.7 s of full stick walked into it, 0.45 s back off was right.
- The sandbox VRChat turns smoothly ("turning in steps false"): the `snap` motion is short full pushes, not steps.
- Frame captures land ~0.3-0.5 s after asked: the "before" frame often falls at the push's start. Judge same-phase
  frames only (back-early, after), never one frame's offset as a model's error.
- `walk-past` can carry the head past the anchor's reach: the anchor drops anew and the lines are hidden and read again
  (the registration rule). Start the walk where the anchor was dropped to compare models on the same footing.
- `translate --model before|new` restarts the app with `translate-model.txt` in the sandbox logs folder; the log's
  "the model before batch 1227" line confirms the switch.
- Sheets: new left, before right, one row a frame, band 0.30-0.62 of the height.
