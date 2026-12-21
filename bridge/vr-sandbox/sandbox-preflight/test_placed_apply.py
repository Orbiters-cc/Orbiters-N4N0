"""Offline: the 2026-12-21 03:28 wear failure (OCR of wear-5-tile.jpg read the name 'arks' above Apply, not "Apply") now places
Apply where every live wear found it, (0.71, 0.47); nothing is placed without the avatar's name in Apply's column."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import wear

where = lambda u, v: wear.APPLY_X[0] < u < wear.APPLY_X[1] and 0.2 < v < 0.62   # as in wear_by_menu
names_it = lambda t: any(f in "marks edge" for f in [t.lower()]) and len(t) >= 3

read_0328 = [('arks', 0.76, 0.44), ('O', 0.68, 0.5), ('Shop', 0.7, 0.59), ('SDK Test Avatars', 0.24, 0.07)]
a, n = wear.placed_apply(read_0328, where, names_it)
assert n[0] == 'arks' and abs(a[1] - 0.71) < 0.01 and abs(a[2] - 0.47) < 0.01, (a, n)
a, n = wear.placed_apply([('Shop', 0.7, 0.59), ('arks', 0.25, 0.44)], where, names_it)
assert a is None and n is None
print("placed_apply PASSED", wear.placed_apply(read_0328, where, names_it)[0])
