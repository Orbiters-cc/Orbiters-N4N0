"""client.py for `tools/calcheck/play_motion.py --harness <this folder>` (batch 1227).

The bridge's own vr-sandbox/client.py goes through the bridge MCP and looks for scripts/bridge-live.py two folders up, which
does not exist in the bridge-private worktree's layout (it lives in bridge/scripts). This one sends play_motion's `pose` and
`input` requests through the shared sandbox's own request path (sandbox.remote, the preflight's `call`) with the lease of the
turn you hold. It refuses to start unless CALCHECK_OWNER (or ORBITERS_VR_SANDBOX_OWNER) holds the sandbox turn now: it never
acquires, launches or releases anything.
"""
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'sandbox-preflight'))
import preflight  # noqa: E402  imports sandbox.py from the bridge-private worktree, like every turn script


class Bench:
    def __init__(self, owner=None):
        self.owner = owner or os.environ.get('CALCHECK_OWNER') or os.environ.get('ORBITERS_VR_SANDBOX_OWNER')
        if not self.owner:
            raise SystemExit('set CALCHECK_OWNER to the lease owner of the turn you hold (the --owner of preflight.py pre)')
        holder = (((preflight.status() or {}).get('lease') or {}).get('holder') or {}).get('owner')
        if holder != self.owner:
            raise SystemExit(f'{self.owner} holds no sandbox turn now (holder: {holder}); play_motion runs only inside your turn')

    def call(self, **args):
        return preflight.call(self.owner, args)
