# Hand-screen turn

N4N0's screen on the avatar, filmed while it fills (Home and the YouTube results, VRChat unloaded and held near 20 fps), then the hand
player's kept place; main against a branch.

- `turn.sh rehearse|turn <folder>`: the whole turn. Both apps are staged under the sandbox root, each with its commit in `HEAD.txt`.
- `hs_live.py`: the moves and films. In each app at each rate, after the results once unfilmed: three times the menu closed, Home
  reopened, and one page of results, the same in both apps, so that films make pairs. A film counts only when the app's log says it is of
  the page asked for (a press not taken is made again at most twice, then the film is void); films that VRChat was not held at 20 fps for are marked. The app's trace
  (`ORBITERS_SCREEN_TRACE`) holds its steps beside VRChat's frames; `signal` checks those against the avatar's own contacts. `prove` comes first: N4N0's menu must open on the avatar's screen in both apps, or the turn stops.
- `hs_score.py score --out <folder>`: numbers and sheets; `self-test` checks the scorer on made pictures.
- `film_probe_fast.cpp`, `build-film-fast.ps1`: the film probe with parallel encoding, into the sandbox root.
- `test_prove.py`, `test_cycle.py`: the turn against stand-ins, no sandbox.
