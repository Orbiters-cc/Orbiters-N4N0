"""Batch 1213 tools: the shared preflight unchanged except for the demo avatar's wear: its tile sits at the end of a long
SDK Test Avatars list (10 scrolls down instead of 4) and its name is matched on '1MB' (the laser over the label broke
'The ... 1MB'). Same arguments as `preflight.py pre`. Run from the sandbox-preflight folder with miniconda's python."""
import functools
import re
import sys
sys.path.insert(0, r"C:\Users\Enzo\.orbiters-build\night-1119\batch-1207\sandbox-preflight")
import preflight as pf  # noqa: E402
import wear  # noqa: E402

_pattern = wear.tile_pattern
wear.tile_pattern = lambda name: (_pattern(name)[0], r"[1lI]\s*MB\b") if "1MB" in name else _pattern(name)
wear.wear = functools.partial(wear.wear, scrolls=10)
pf.WEAR_EXTRA_S = 900
if __name__ == "__main__":
    sys.exit(pf.main(sys.argv[1:]))
