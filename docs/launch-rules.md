# Launch rules (owner decisions: Rule 1 and Rule 2)

Moved verbatim from AGENTS.md on 2026-12-12. These are Enzo's standing rulings: do not undo them without his new explicit word.

- **Rule 1, the game starts IN the place** (Enzo, 2026-12-03, "take as RIGID RULES"). Home's Where, an invite, Join, Previous instances,
  Worlds, 3D worlds, events, the assistant, the overlay: when VRChat is not running, it is started with the instance's
  `vrchat://launch` link on its command line (Steam's `-applaunch`, or VRChat's `launch.exe` with the link first), a new non-public
  instance first made through VRChat's API with the app's own session. Never the home world first and a hand-off later. A profile known
  to be another account is said before the start (choose that account's profile, or a Public instance); not signed in to VRChat in the
  app: a new instance is a Public one (which needs no API), said on the card. Measured 2026-12-03 in the sandbox (profile 1, test
  account): a cold start with the link joined the new private instance directly, every time.
- **Rule 2, in game: Join public directly, Create an instance with an automatic invite to oneself; never restart-and-join** (Enzo,
  2026-12-03: "I don't want to have a 'restart and join' feature, it's way too much friction"). While VRChat runs, a **public** place goes
  as its `vrchat://launch` link into the running game (the route of 0.3.4-dev.4's Go to world, which he remembers jumping with no click;
  measured only for private instances, where VRChat opens the world's page instead: the arrival check says which happened). Any
  **other** place (a new Friends+, Friends, Invite+, Invite instance made through the API with the app's session, a friend's, a previous
  one) goes as the account's **invite to itself**, sent the moment it is made (`travel::invite_in_game`, `Detour::InGame`): Home says
  "Invite to X sent to you: accept it in VRChat's notifications", waits for the join in his log, and offers **Send it again** if it is not
  accepted. Where the invite cannot be sent (not signed in, refused), the link goes and VRChat shows the world's page with its Join.
  Home's Where is useful in game: with VRChat running on the chosen profile, its main button reads "Invite me there" (or "Join there"
  for a public place) and does the above. No route ever restarts VRChat to change worlds.
- **A start Easy Anti-Cheat stops is said, and made again when that is all it takes** (batch 1260). Each start is followed for three
  minutes: VRChat's process, its launcher's own log (`anticheatlauncher.log`: "Launcher finished with: 206, 'EAC unload timeout'."; 301
  is a success) and the code in the error window's title. The common failure is a VRChat quit moments ago whose driver Windows is still
  unloading (about 80 s): Home counts down and starts once more by itself, with Cancel beside it; a second failure is the person's to
  decide. A start asked right after a VRChat ended here waits for that driver first, instead of failing. Everything else is named with
  what to do (restart Windows, quit the other game, check the connection, Repair: VRChat's own Easy Anti-Cheat installer, opened on a
  click only). The app never stops, closes or changes anything of Easy Anti-Cheat. Windows only.
