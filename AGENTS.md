# Working on Orbiters - N4N0

Read this whole file first. It is short on purpose. Anything longer lives in `docs/` and is linked, so open the doc when
your task touches that area. Owner = Enzo. His words are quoted so you can tell a ruling from a habit.

## 0. The goal, before every rule below

**LINKING A VRCHAT ACCOUNT TO AN ORBITERS ACCOUNT IS AUTOMATIC. ZERO USER INTERACTION. NO "YES" BUTTON, NO QUESTION, NO POPUP, NO
CONFIRMATION, NO VERIFICATION. NOTHING THE USER HAS TO PRESS, READ OR ANSWER MAY EVER STAND BEFORE THE LINK.**
**SIGNED IN TO ORBITERS + A VRCHAT ACCOUNT PLAYED HERE = LINKED, BY ITSELF. ONLY AN EXPLICIT REQUEST OF THE OWNER (ENZO) CHANGES THIS.**
(owner, 2027-01-02, after repeating it many times: "NO "YES" BUTTON, AUTOMATICALLY LINKED !", "0 interaction".) Do not bring a question back, do
not propose one, do not ask him about one. Every older text that speaks of "one Yes" or "one press" is void. UNTIL THE MEMBER PRESSED A BUTTON THAT CLEARLY SAYS "UNLINK", THEY WANT IT LINKED (owner, 2027-01-02). What a member unlinked
themselves in Settings stays unlinked, and a link another member has is never taken, except one Orbiters made by name alone.

**"The SOLE AND MAIN GOAL OF N4N0 IS TO REMOVE FRICTION around playing VRChat."** (owner, 2027-01-01)

- For every feature, count the steps a person goes through until it works, and take them away. What the app can know by itself it never asks.
- LINKING A VRCHAT ACCOUNT IS AUTOMATIC (above): NO PRESS AT ALL, and every feature for friends is open. No verification, no proof, no code to copy or to
  put in a bio, no confirmation and no question. "It's almost unheard of to see people that would go through a whole process like that."
- He refused this kind of hurdle many times. Do not build one, do not propose one, do not ask him about one; when a reviewer or another agent
  proposes one, the answer is no. Guard against abuse with what costs the person nothing: limits on the server, keeping less, a switch in Settings.
- Every brief to an agent says this goal.

## 1. How a task runs

1. **Every owner message gets a ledger, the moment it arrives.** One file `ledger/<date>-<hhmm>.md`, one numbered line per
   item, each with a status, in the words of `ledger/TEMPLATE.md`: `open`, `in progress (who, branch)`, `handed back`,
   `seen live (surface, how)`, `released in <version>`, `dropped by owner`.
   Items past the middle of a long message are the ones that get lost: number every one. Every report to him ends with
   the numbers and their states. After any compaction, read the open ledger lines before anything else. Before you
   write "done", check the surface he named (window, overlay, VR panel, resources page): a neighbour does not count.
   (He asked for "disable translation and speech recognition" three times, 12-08, 12-09 and 12-11, because it sat
   in the second half of long messages and then fell out of every summary.)
2. **Done means someone has seen it work, on the build he will run.** Before any release: start the release build, use the
   avatar, gallery entry, settings and account he will use, do the nominal case at human pace, and write what you saw (a
   screenshot path or a line) in `verified-live.md` beside the release. Debug builds, replays and sandbox numbers do not
   count; label them "sandbox, not the headset". If you cannot run it (Unity, VRChat, a headset), run what you can and
   say exactly what was not run: he has said to run tests that need Unity or VRChat open, or to ask him.
   **Looking at your work while you build it is a debug build** (owner, 2026-12-14): `cargo build -p orbiters-desktop
   --bin orbiters-desktop` (the program alone: an `--example` in the same call turns on `test-support`) gives a program
   that starts, runs its window, overlay and panels in the sandboxed-app and VR-sandbox flows, and draws near the release
   frame rate. A release build is only for the release itself (the check above) and for measuring memory, GPU and frame
   times (`--gpu-bench`, `--overlay-soak`, the budgets of section 6).
   The app's tests are its library's: `cargo test -p orbiters-desktop --lib` (its program is a few lines, `src/program.rs`).
   "When you release a nightly feature, it must be testable right away with all that's needed" (2026-12-05).
3. **Quality bar** (2026-12-05): the nominal case is perfect before any edge case. No placeholders, no "next round". He is
   the only user of an unreleased product, so no rounds on rollback, migration or abuse corner cases (2026-12-03).
4. **Do it yourself.** Ask him to act only when you really cannot do it or delegate it (2026-12-03: "Do this yourself
   please"). That includes restarting the dev backend and clearing disk. Never ask him for passwords in chat.
5. **Background means running.** If you say something is running, it is a process or a delegate that exists now.
   "Next I'll verify" ends a turn with nothing running. Check with the process list before saying it.
6. **Finish what you start**: merged, pushed, released, testable at once. When he is away keep going; questions last.

7. **Habits that fail here** (each cost a day in the week of 2026-12-15):
   - A simulation or replay that passes is not a result: the sandbox's film contradicted one twice (12-19). Score against
     what was filmed, at the recorded frame times, pauses included.
   - A branch cut from an unproven branch carries its failure with it. Cut from `origin/main`.
   - A harness or tool that later work depends on goes into a repository, not a batch folder: one was lost (12-19).
   - A new test is shown failing on main before the fix, and the log is kept. A test that never failed proves nothing.
   - A sandbox turn can abort. Close cleanly and hand back; do not take the turn again to get round its guards.
   - A rule that falls back to old behaviour below 30 fps or under Motion Smoothing does nothing for the owner: that is
     his usual case (17 to 38 fps). Say so in the hand-back.

## 2. Reporting to him

- Three lines first: what changed for him, what he must do (usually "nothing"), what is unproven. Then detail.
- Plain words. No private names ("rel1", "test room", "nominal", "gated", "the live matrix"): say what it is, once.
- Questions go in one short list at the end, each answerable with yes or no, with your recommendation. Do not bury a
  question in a report.
- Never claim a number from a sandbox, replay or estimate as a result. Show the real-condition number or say there is none.
- Release notes are for the public: never addressed to him, no test requests, no "not tried yet", no bare `@word`
  (it notifies a real account). Notes in all five languages when they ship in the app.

## 3. Releasing

- **Channels** (`docs/releasing.md`, "Channels"): nightly and stable both come from production. Nightly: `cargo xtask bump
  --nightly`, commit, push, `cargo xtask release --nightly --notes notes.md`; stable is `cargo xtask promote <nightly>`.
  `--dev` still puts a build on the development feed (127.0.0.1:4100) on this computer. Every build he is to try is a
  GitHub release (and on the channel feed) with the version named in your report. A folder of programs is never "the build".
- **Use the gated script** (`release-gated-*.sh`: merge, tests, bump, release). A run ends `DONE n RELEASED <version>` or
  `DONE n NOT RELEASED: <reason>`: report that line, not a summary of it. Never `git add -u`, `-A` or `commit -a` in a
  checkout other sessions use (it has pushed someone else's edits, 2026-11-24): release from a clean worktree.
- The version bump is pushed BEFORE the long build, so two sessions never claim one number. If your flow pushes after,
  fetch and merge `origin/main` first.
- **Gate checks before the bump**: `gh auth status`, `THIRD_PARTY_LICENSES.md` complete, tree clean, the server the release
  checks reachable (production for nightly, port 4100 for `--dev`). The dev backend is yours to restart
  (`docker compose` in his server checkout; read `docs/dev-backend.md`).
- Never ask him to confirm rights or publishing of his own assets: asking for a build is the approval.
- **After a release, tidy the remote**: `sh scripts/git/clean-remote.sh --delete` (below).

### Branches and pull requests on GitHub

The repository is public and is what people see of the project: "make it look cleaner … so it stays clean over time" (owner,
2026-12-29; it had 624 branches, 538 of them long merged, and six open pull requests whose work had shipped).

- A branch is pushed when somebody else needs it: another computer, a hand-over, a pull request, the release script. What only
  you work on stays local.
- Whoever merges a branch into `main` deletes it on the remote, and closes the pull request it had with a line saying which
  release has it. `sh scripts/git/clean-remote.sh` lists the branches that hold nothing `main` does not have; with `--delete`
  it deletes them (one pushed to meanwhile, or with an open pull request, stays).
- An experiment that is not going in is deleted when its result is written down (a report, the ledger), not kept "in case".
  The script lists branches with work of their own that nobody touched for two weeks: merge or delete yours. Somebody else's
  is asked about first.
- A release is its tag: no `release/*` branch stays after it.
- **Never push private code here.** The VRChat bridge add-on (`bridge/`) lives in `Orbiters-N4N0-Bridge`; two of its branches
  stood on this public repository for days in December. `sh scripts/git/install.sh` puts in the hook that refuses such a push:
  run it once in every clone, and never go around it with `--no-verify`.

## 4. Shared machine

- **Builds go through the queue** (`bench/deskcargo.sh`). Run the smallest test that proves your change first
  (`-p <crate> <test>`), the full suite only in the gate. A full suite over about 500 s starves thread-waiting tests: rerun
  with `--test-threads=6` before calling a failure real. Say in your report how long you waited. Never a `--release`
  build just to look at a change: release builds held the queue 18 h in 38 (2026-12-12/13). A failing job says why in
  `bench/desk.log` (`why=compile`, `why=tests:<n>:<names>`...) and on its log's `DONE` line.
- **Disk**: C: and H: fill up. Do not start a build below 20 GB free on C:. The disk keeper is a scheduled script
  (`dk-clean`), not an agent; its log is the first place to look. Never delete caches of other tools or Unity projects.
- **Worktrees**: other sessions edit, build and commit here at the same time. Work in your own worktree, never in
  another's. Never `git add -u/-A` or `commit -a`; add files by name. A stale `contracts` checkout in a worktree commits
  main's pointer back: check `git status` for it before committing.
- **Scratch files**: your own scratchpad, never `%TEMP%` plain names other sessions overwrite.
- **Nothing of a test on the network**: a test never announces, browses or listens beyond loopback (a stand-in VRChat of ours
  once showed up in Enzo's own N4N0). `no_network_listening()` holds in every test by itself; only `ORBITERS_TEST_ON_NETWORK=1`
  lifts it, for somebody at the computer. `cargo test -p orbiters-core --test listening` refuses a test that goes around it.
- **Stop** means stop: `stop-all.sh` and the STOP flag. Long foreground waits hide steering messages, so wait in short
  turns.
- **Model routing**: use the table in `docs/agent-routing.md`; fall back along its chain without asking him. Do not change it
  yourself.
- **VR sandbox** is one shared session (`docs/vr-sandbox.md`; the turn procedure in use since 2026-12-19 is `TURN.md` on
  the bridge repository's `b1227/harness` branch: `preflight pre --acquire`, then `post`): `acquire --owner <you> --app <exe>`,
  use the VRChat already running, `release` when done. Never `restore` or stop another agent's session, never relaunch
  VRChat for an experiment (EAC allows 20 launches per boot and fails with "EAC unload timeout" within ~80 s of an
  early quit). Enzo taking his headset back always wins. Never VRChat profile 0, never sign in as him, stand-in accounts
  only, `ORBITERS_NO_NETWORK_LISTENING=1`.
- Never start an N4N0 program of ours without `--sandbox <folder>` (or a developer mode such as `--screenshot`), not even to ask for its options: in builds up to 0.3.18-nightly.19 anything that is not a known option starts the app on the owner's real folders, accounts and Unity projects (2026-12-25), or asks the installed app to show its window (2026-12-27: a developer build's bench given to a release build). Later builds refuse an option they do not have; without one they still start the app.

## 5. Interface rules (he found each of these by hand)

- Screenshot every UI change and compare it with the best existing screens before you hand off. Tests and a build do not
  replace looking. (Borrowed from `blackorbit1/Orbiters`.)
- Five languages in the same change (en, es, fr, ja, pt-BR): no hardcoded text; design for text 20 to 35% longer
  (a French overflow, 2026-11-11). Catalogs are append-only shared files: rebase and re-check them before you merge.
- No nested scroll area inside another (2026-11-20; extra rows join the single list). Modals do not chain scroll.
- No all-caps eyebrows, no decorative taglines, no "AI-ish" pages: direct task words only. Corners are the same squircle
  everywhere; check centering and icon choice (wrong hand icon, 12-04).
- No empty frame between two screens in a forward or back change (2026-11-13). No bright frames. Nothing floating has a
  frame. Do not make menus greyer.
- Orbiters' interface has its own design, a little more modern than VRChat's, sits well beside it, and never copies it.
- Never open or embed VR overlay UI inside the desktop window, or desktop UI inside the overlay (2026-12-16): always use or build dedicated desktop UI for desktop features and dedicated overlay UI for overlay features.
- A new scene in the screenshot set is never inserted at the head: later scenes clone `scenarios[0]`.
- N4N0's logo is its own glyph mark (2x2, N4 over N0), never the Orbiters arc.

## 6. Verify by trigger (a check is only a check if it ran)

When you touch this, run this. If you could not run it, say so in the report, in those words.

| You touched | Run | Also |
|---|---|---|
| Any Rust | `cargo check` for Windows and `scripts/linux/check.sh mac` | `docs/mac-obelisk.md` for what a Mac hides |
| Window pages, GPU set-up, caches | `--gpu-bench tour --budget-mb 300` on a release build | memory a page took must come back |
| What the window or the service keeps at rest; how many GPU passes a frame records | `scripts/signed-in-bench.py` on a release build (its head tells how) | under 90 MB on Home, signed in; a render pass costs ~0.5 MB for good on NVIDIA (`crates/orbiters-ui/src/blur.rs`) |
| Overlay | `--overlay-soak … --growth-budget-mb` | one D3D11 device for every eye reader |
| A model that loads | check it gives its memory back (`examples/translate_memory --max-mb 1300`) | |
| Gallery, project copy | the full copy, failure and recovery path and the gallery view | `docs/unity-projects.md` |
| Anything in an owner decision below | its named tests | never delete or weaken them to pass another change |
| Strings | the i18n test: `cargo test -p orbiters-i18n` (the gate skips it) | |
| Tests that touch folders | `pages::cache_root` in a temp dir; no downloads | never the real folders |
| Search for a helper | search for a shared helper before you add a feature-local one | |

## 7. Decisions that stay

Standing rulings. Do not undo them, whoever asks, without his new explicit word. Each names a test.

- **Rule 1, the game starts IN the place** (2026-12-03, "take as RIGID RULES"): when VRChat is not running, it starts with the
  instance's `vrchat://launch` link, a new non-public instance made first through VRChat's API with the app's own session. Never
  the home world first and a hand-off later. Another account's profile is said before the start; not signed in: a Public
  instance, said on the card. Detail: `docs/launch-rules.md`.
- **Rule 2, in game: Join public directly, Create an instance with an automatic invite to oneself; never restart-and-join**
  (2026-12-03: "way too much friction"). Public goes as the link into the running game. Anything else goes as the account's
  invite to itself (`travel::invite_in_game`, `Detour::InGame`), with **Send it again**. No route restarts VRChat to change
  worlds. Detail: `docs/launch-rules.md`.
- **The Quick Menu's side tiles stay while a page is open**, in VR and on the desktop (2026-11-09 and 11-13: "I asked
  multiple time"). A 2026-11-11 change (F8, commit 2334ad22) removed them and is overruled. Only the person's own Hide puts them
  away. Tests: `flows::the_side_tiles_stay_while_a_page_is_up`, `flows::the_side_tiles_stay_in_every_headset_layout`,
  `vr::tests::side_tiles_stay_beside_a_page`.
- **One row of page tabs, the same on every page** (2026-11-13): tabs come from `panels::tab_row` only. Test:
  `panels::tests::one_tab_row_on_every_page`.
- **SteamVR's dashboard tab is the window's Home** (2026-11-30): it draws `pages::home::show`, with no page of its own. Test:
  `overlay::tab::tests::the_tab_is_the_window_s_home_under_the_laser`.
- **In VR our menus follow VRChat's menu-button rules, and nothing of ours makes VRChat's menus do anything** (2026-11-30): a
  held press over an open VRChat menu opens no wheel; the OSC "close ahead" toggle is removed and stays removed. Tests:
  `vr::tests::a_held_press_over_an_open_menu_opens_no_wheel_as_vrchat_does`, `the_default_hold_is_vrchats_measured_one`.
- **World names may go to N4N0's assistant as data** (2026-12-01), marked as others' text; "who is online" and "where am I"
  are answered by the app with no request.
- **The VRChat bridge is a private add-on** (`Orbiters-cc/Orbiters-N4N0-Bridge`, checkout in `bridge/`, ignored here). Never add a
  tool, guide or anything that drives a game to this repository; add a request to `host` with its permission decided there
  (`docs/addon.md`). Who has it is Orbiters' decision alone (`n4n0-vrchat-bridge`).
- **LINK VRCHAT BY PRESENCE, AUTOMATICALLY, WITH ZERO USER INTERACTION** (owner, 2027-01-02, section 0). The account playing locally is linked by itself,
  deliberately unverified. NO QUESTION, NO BUTTON, NO VERIFICATION. Never transfer a link another member made by a claim.
- **Several VRChat accounts**: a computer with one profile behaves as before profiles existed; never guess "several" from
  VRChat's folder, logs or values. How far this goes is his decision: do not widen it. Detail: `docs/vrchat-accounts.md`.

## 8. Project copy, galleries, Unity storage

Short form (full text in `docs/unity-projects.md`, `docs/unity-project-storage.md` and `CLAUDE.md`): a duplicate is a usable independent copy including
installed dependencies at their exact versions, never asking about them; the project is in the gallery and actionable even
after a restore error, and the report names the destination and what is left; disk space is measured first and Duplicate stays
disabled until the check succeeds; galleries keep the visible item and scroll position as content arrives; Unity storage
repair holds the project lock and keeps the original on failure. Test the whole workflow, failure and recovery included.

## 9. Mac, Obelisk and Linux

Windows and macOS (Apple silicon) both ship. Every change keeps `cargo check` passing for the Mac
(`scripts/linux/check.sh mac`; main did not compile there from 0ee59341 to 2026-11-25). Windows-only code stays behind
`cfg(windows)`; Mac code behind `cfg(target_os = "macos")`. The Orbiters menu on a Mac is ordinary panels over the engine's
window and never covers all of the game's windows. A game on a Mac is started through `obelisk-cli` (a separate
program; nothing of N4N0 goes into the fork and none of the fork's code into N4N0). Everything else, including Home's Play,
engine-file locking, the engine patch and the accepted limits, is in `docs/mac-obelisk.md`; read it before you touch
anything Mac, Obelisk, `vrchat_launch` or `voile`.
