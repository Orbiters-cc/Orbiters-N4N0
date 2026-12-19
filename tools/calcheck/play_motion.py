"""Plays one of the calibration check's seven motions in the VR sandbox (batch 1227).

The keyframes come from the desktop crate's export (`calcheck::motions::sandbox_keyframes`):

    CALCHECK_EXPORT=<folder> cargo test -p orbiters-desktop --bin orbiters-desktop \
        calcheck::motions::tests::export_keyframes -- --ignored --exact

then, during a sandbox turn the orchestrator granted (never outside one):

    python tools/calcheck/play_motion.py <folder>/wrist-roll-fast.json --harness <harness folder>
    python tools/calcheck/play_motion.py <folder>/wrist-roll-fast.json --dry-run

Each device (head, left hand, right hand) walks its keyframes on its own thread through the harness's `pose` action; the stick of a
smooth turn goes through its `input` action. Label every figure from such a run: the sandbox's controllers report no velocity
(SteamVR predicts nothing there) and its `pose` action eases each segment (smoothstep), so a sandbox run is a check of the wiring and of
the recorder, never of a headset's lag. VRChat's own frame time cannot be set in the sandbox: the keyframes' `vrchat_frame_ms` is for
offline replay only.
"""
import argparse
import importlib.util
import json
import sys
import threading
import time
from pathlib import Path


def bench(harness):
    spec = importlib.util.spec_from_file_location('sandbox_client', Path(harness) / 'client.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.Bench()


def walk(call, device, frames, step, began, dry):
    for k, frame in enumerate(frames[1:], start=1):
        pose = frame[device]
        if dry:
            continue
        call(action='pose', device=device, position=pose['position'], rotation=pose['rotation'], duration_s=step)
        # Keep to the keyframes' clock: a late call does not push the rest later.
        behind = began + k * step - time.monotonic()
        if behind > 0:
            time.sleep(behind)


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument('keyframes')
    ask.add_argument('--harness', help='the sandbox harness folder (its client.py)')
    ask.add_argument('--dry-run', action='store_true', help='read and check the keyframes, move nothing')
    a = ask.parse_args()
    data = json.loads(Path(a.keyframes).read_text(encoding='utf-8'))
    frames, step = data['frames'], float(data['step_s'])
    print(f"{data['motion']} {'fast' if data['fast'] else 'slow'}: {len(frames)} keyframes every {step} s, peak {data['peak']}")
    print('note:', data['note'])
    if not a.dry_run and not a.harness:
        sys.exit('--harness is needed to move the sandbox (or --dry-run)')
    call = (lambda **_: None) if a.dry_run else bench(a.harness).call
    if not a.dry_run:
        # Everything to the first keyframe, at rest.
        for device in ('head', 'left', 'right'):
            first = frames[0][device]
            call(action='pose', device=device, position=first['position'], rotation=first['rotation'], duration_s=0.5)
    began = time.monotonic()
    threads = [threading.Thread(target=walk, args=(call, d, frames, step, began, a.dry_run)) for d in ('head', 'left', 'right')]
    sticks = [(k * step, f['stick_x']) for k, f in enumerate(frames)]
    for t in threads:
        t.start()
    if not a.dry_run:
        last = None
        for at, x in sticks:
            if x != last:
                call(action='input', device='right', input='stick_x', value=x, duration_s=0)
                last = x
            behind = began + at - time.monotonic()
            if behind > 0:
                time.sleep(behind)
        if last:
            call(action='input', device='right', input='stick_x', value=0, duration_s=0)
    for t in threads:
        t.join()
    print(f'done in {time.monotonic() - began:.1f} s')


if __name__ == '__main__':
    main()
