# Hand-screen turn

N4N0's screen on the avatar, filmed while it fills (Home and the YouTube results, VRChat unloaded and held near 20 fps), then the hand
player's kept place; main against a branch.

- `turn.sh rehearse|turn <folder>`: the whole turn. Both apps are staged under the sandbox root, each with its commit in `HEAD.txt`.
- `hs_live.py`: the moves and films. `prove` comes first: N4N0's menu must open on the avatar's screen in both apps, or the turn stops.
- `hs_score.py score --out <folder>`: numbers and sheets; `self-test` checks the scorer on made pictures.
- `film_probe_fast.cpp`, `build-film-fast.ps1`: the film probe with parallel encoding, into the sandbox root.
