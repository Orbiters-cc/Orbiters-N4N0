# Several VRChat accounts on one computer

Moved verbatim from AGENTS.md on 2026-12-12.


What is kept apart, and what is not (the architect's ruling, 2026-11-24, after the thirteenth verification). **How far this goes is
Enzo's decision, not taken yet: do not widen it without his word**; three rounds that did took working ways away from ordinary players.
- **A computer of one profile behaves as before VRChat's profiles existed** (0.3.9-dev.42), on Windows and on a Mac: a private place
  goes with the start, or straight into the game that runs; no game log is asked, and nothing is hidden, refused or withheld.
- **Several profiles** is plain evidence that can be taken back, and nothing else: a nonzero profile on Home's choice
  (`LaunchSettings::profiles`; its × takes it off), or one that runs or starts now, Home's or the bridge's
  (`vrchat_launch::several`, `Controller::launcher_several`). Never guess it from VRChat's folder, its logs or its saved values, nor
  from settings that could not be read, and never remember it for good.
- **A start carries its place, private or not, on any profile** (owner's rule 1, 2026-12-03, overruling the 2026-11-24 "no cold start
  carries a private place where there are several profiles": that rule existed because which account a profile is signed in to is
  not known before its game runs). Instead: the place is made or chosen with the app's own VRChat session (the account it is for), and
  a profile whose last sign-in (its own log, remembered on Home's profile choice) is another account is said **before** the start,
  with what to do (`Controller::launcher_profile_mismatch`); an unknown one starts. **Into a game that runs**, a private place still
  goes only to a VRChat whose own log proves its account (`vrchat_launch::way`, `To::Running`). The Mac's bridge refuses its own starts
  where there are several profiles (`several_profiles`), as before.
- **Deliberately not kept apart today**: what this computer stores (the visit history and every list of it, captures and their
  places), whether a capture's instance is still open, the background presence and uploads to Orbiters, Orbiters' own account's invites,
  and the Windows bridge's main session. They act as the app's accounts did before profiles.
