# The VRChat bridge (experimental)

An add-on of Orbiters - N4N0, a program of its own whose tools an MCP client finds behind the app's front door, that lets an agent such as Claude Code start VRChat in desktop mode, go from world to world in
private instances, look at the screen, walk around, take 3D pictures, see them finish, and close the game. The code is in
`bridge/orbiters-bridge/src/`, with its real game in `orbiters-bridge/src/real_game.rs` (what it asks of the app: `orbiters-addon`'s `host`, done by
`controller/addon_host/`; the app's side, `docs/addon.md` of the public repository) and Settings' section is the app's, in
`pages/experimental.rs` (its own card: `pages/experimental/integrated.rs`).

## What VRChat's rules say about this

VRChat's [Terms of Service](https://hello.vrchat.com/legal) (Effective Date: October 23, 2026), section 13.2, say that you agree not to:

> i. bypass any security or other features of the Platform designed to control how the Platform is used, harvest, or mine User
> Content from the Platform, or otherwise access or use the Platform in a manner inconsistent with individual human usage;
>
> j. use any engine, software tool, agent, device, or mechanism (including any robot, spambot, spider, crawler, scraper, or other
> automated means or interface) not provided by us to access, search, or otherwise use any portion of the Platform or to extract data;

An agent driving the game is "an agent" and "automated means", it uses the game "in a manner inconsistent with individual human
usage", and capturing other creators' worlds in bulk can be read as harvesting User Content. **This feature is against those clauses as
written, and running it puts the VRChat account at risk**: "If you violate any provision of these Terms, your permission from us to use the
Platform will terminate automatically", VRChat "may in its sole discretion terminate your User Account [...] at any time for any reason or no
reason, with or without notice", and section 13.4 "reserves the right to monitor your use of the Platform (whether or not you are in a
private world, location or setting within the Platform)". Private instances reduce the harm to other people to about nothing; they do not
make it allowed. OSC and launch options being documented features does not change what automating the client with them is.

The bridge does nothing to hide from VRChat: no evasion, no humanised timing, nothing around Easy Anti-Cheat, no touching of the game's
memory, no injection. Settings says the same where it is turned on.

## Who has it

The server decides: `GET /features/mine?names=n4n0-vrchat-bridge`, on the server the build talks to (`Server::current()`), with the signed-in
Orbiters account. The backend's `checkFeatureAccessBatch` gives owners every feature and everybody else only what a `Feature` row
grants; no row names this one, so it is owners only, on production and on development, with no server change. A row would widen it.

The app asks every 5 minutes, and says so in its word (`Authority`): a no, or a credential the server refuses, ends it at once; no
answer ends it once the last yes is 30 minutes old; signing out or changing server ends it at once; and without a yes nothing starts.
The keeper (`orbiters-bridge/src/keeper.rs`) follows that word, and the app ends the program as well. The answer is in the
process's memory only: `experimental.vrchat_bridge` in the settings file can only turn it off for someone who has it. For everybody else
Settings shows no section, and nothing listens.

## Turning it on

Settings, Experimental, VRChat bridge. It then shows Stop, whether a client is connected, a row per agent, the address and token for any other client, and the recent actions.

**One click per agent.** Claude Code and Codex each have a row showing what that client itself answers, from `orbiters-addon`'s `front_door/clients.rs`: not installed on this computer (nothing offered), not added (**Add to Claude Code**, **Add to Codex**), added (Remove), added with an old address or token (**Update**, Remove), added and it says it cannot connect, with its words. A new session of that client has the bridge with nothing else to do; one already open has to be restarted, and the row says so.

- **Claude Code:** `claude mcp add --scope user --transport http orbiters-vrchat <address> --header "Authorization: Bearer <token>"`, read back with `claude mcp get`, whose status comes from really connecting.
- **Codex:** one block at the end of `~/.codex/config.toml`, read back with `codex mcp get --json`: `[mcp_servers.orbiters-vrchat]`, `url`, and `http_headers = { Authorization = "Bearer <token>" }`. The exception to using a client's own command, for two measured reasons: `codex mcp add` has no flag for a header, only `--bearer-token-env-var`, and an environment variable never reaches a terminal or editor already open, so the server would fail in those with nothing to say why; and on Enzo's file (Codex 0.166.0) `codex mcp add` rewrote all of its servers, dropping a marker comment another tool keeps there, every `enabled = true` and `args = []`, and reordering environment variables. Remove takes the block away, byte for byte, and any `codex mcp` command of the person's own may rewrite the file as it pleases: the entry survives that, in the form Codex writes it.
- **The token** lands only in those two files of this user's profile, where each client keeps its other servers' credentials (`icacls`: this user, administrators, system; Codex's also its own sandbox's group). No shell runs, so it is in no history; it is on `claude mcp add`'s command line for the half second that runs, visible only to this user's programs and administrators.
- **New token, moved port:** every time the bridge opens and after New token, an entry with old values is rewritten by the client's own commands, and Settings and the log say so. A session already open keeps what it read until it restarts.

Needed as well: signed in to VRChat in Settings (private instances are made with that session); the same account in the game; OSC on in VRChat's Action Menu, Options, OSC; **an avatar with N4N0's capture kit** (else a recording has no keyframes: `get_state`'s `avatar.capture_kit` says so as soon as the game has arrived, and `take_3d_picture` refuses).

## What the app allows it

The bridge acts through one seam (`orbiters-addon`'s `host`), and the app's side of it is `controller/addon_host/`, over the wire of `docs/addon.md`.

**Against what it holds.** The bridge is the app's own program: built from the private repository, signed with the add-on's own key,
verified by the app before every start, and talking over a channel only the app opened. The host does not have to defeat a bridge made
to harm, nor another program of the same user that edits that user's files (the permissions and records beside the settings are as safe
as the settings are; what this run of the app recorded is held in its own memory, and what comes from a file is checked again at every
use). What it guarantees, against mistakes, stale state and timing in either program: nothing of the person's (their VRChat, recording,
captures, uploads, labels, account) is affected but by a consent that is theirs; every effect is authorised as it happens, for the
identity and the session that asked; the product's rules (private instances only, the person first, Pause) hold whatever is asked.

- **Handles.** A VRChat, a reserved start, a private instance, a picture, a world's media: each is named by a handle the app issued for
  something it did or found itself (122 random bits, for one session of the add-on, under one Orbiters identity). Nothing takes a
  process id, a path, a port, a recording number or a capture's name. Anything else is refused and nothing happens
  (`every_request_of_the_host_is_in_the_table`, `a_handle_that_is_not_the_caller_s_does_nothing_whatever_is_asked_with_it`).
- **Leave for each effect** (`permit.rs`). What does anything (a start, a loan of the camera, a camera pose, a recording and each split
  of it, a publication and each request of it, a deletion, a label and its sending, a switch, a share) is judged whole right as it is
  done: session, identity, the server's and the person's switch, Pause, the person's word for exactly this, whose every object named is,
  and the rules on what is seen then (a camera is lent, and a picture taken, only while its game is arrived in a private instance made
  for it or of its own account). `outside.rs` has all there is to do, and nothing of it can be called without that leave. What is done
  here is done under it (`Permit`: a Pause, a session's end or another sign-in waits for it, and finds nothing added after). What is sent
  (a private instance, an upload and each request of a publication, a label) is judged as its first byte goes
  (`orbiters_core::handoff`), after its turn came, its payload was prepared and the connection was made, as the account it was asked for;
  what has gone by then runs to its end. Undoing something of it on Orbiters has a leave of its own: the same account, and that very
  item at the revision it was put there at. What is queued, tried again or done in steps keeps what and for whom, and asks at every
  step. The test `an_effect_does_not_happen_once_anything_it_stands_on_is_gone` takes each of those away at the last moment there is,
  for every effect, and looks at the very end of it: VRChat's transport, a stand-in Orbiters, a game's OSC port, the worker, the files.
- **A recording's segments.** Each start the worker is sent (the first, and each split) has a number of its own, which the worker says
  back when it begins. The host judges it right before it is sent, and again as the worker answers, and only a folder that was still
  allowed then is written down as the bridge's (`Core::segment_may_start`, `Core::began`). One refused is stopped, and is a picture of
  nobody's but the person's. So is the folder being written when its game is seen to have left its private instance: what was recorded
  until then is in it (`Core::withhold`).
- **The camera.** A pose is sent by the app itself (`place_camera`): on its own route while it follows that game, else to the port that
  game's own start has, and it is known to be there once it was sent. What a picture changes of a camera (flight, zoom, smoothing, rig,
  kit, the avatar hidden) is put back on that camera alone: not once the person took the camera back or chose another VRChat.
- **One Pause.** Settings and `Ctrl+Alt+F12` are the same Pause: the app's (`Host::pause_pressed`), which tells the bridge. Paused is
  shown as the person's own pause only while the app refuses every effect.
- **Three orders are part of the interface** (`orbiters-addon`'s `host`), because what crosses it can arrive late, twice or the other way round:
  - *The app's word.* Who is signed in, the server's and the person's yes, Pause: any change has the next `Authority::revision`, made and
    numbered under one lock (`Core::word`), and a press of the pause key is decided in that same step. Every way the word comes (asked
    for, answered, told with a command) carries its number; the bridge goes by the latest number it has (`Bridge::stand`), not by the last
    to arrive. An answer of the server's counts for the identity it was asked for, or not at all.
  - *Input.* Each session has one turn to send (`orbiters-bridge/src/input.rs`, `Held::order`). In it: whoever took over meanwhile is looked for
    (`Bridge::its_turn`), the hold is written down, the guard is told, the press goes out. A release takes the same turn. So a takeover comes
    before the press, which is refused, or after it, and brings it up; a Pause is answered only when nothing is down.
  - *The camera.* A lease has a number that is never another's and goes through lent, followed, recording, over (`CameraLease`). The app
    follows that game, in the world that game is in (`Core::followed`): waited for, and looked at again as the picture is asked for, as it is
    accepted, before anything of the camera or the avatar changes, and right before the worker's start, for the main session's game too. Not
    so at one of them: nothing is sent to the worker and the camera goes back (`picture_did_not_start`).
- **The app sees for itself.** It composes the command line, starts VRChat, and pairs the process, its log and its ports with that
  start (`games.rs`), on a Mac by the log whose arguments list that launch's own link; it reads the camera's state from that game's own
  OSCQuery service; it records whose picture is whose: in its table before the worker is told to start, bound to the folder (its
  identity on its disk and a marker in it, `addon.json`) as the worker begins each session of it, or the recording stops (`receipts.rs`,
  `addon-records.json`). A VRChat left running is taken up again only as the very process and log that start became. What has no record
  is the person's: pictures and worlds from before this record, one moved elsewhere, a file that cannot be read.
- **The person's word** (`consent.rs`, `addon-permissions.json`, per member). Settings, Experimental, What agents may do:

  | What | Off | On |
  | --- | --- | --- |
  | Make private instances (on the app's VRChat account) | refused (`needs_permission`) | done |
  | Label worlds | refused (`needs_permission`) | done |
  | Publish to Orbiters (pictures it took, also as a Unity world's 3D view) | each one asks (`waiting_for_person`) | done |
  | Delete its own pictures' files | each one asks | done |
  | Share the person's VRChat pictures of a Unity world (at most 40 at once: `too_many_pictures`) | each one asks, showing every file | cannot be allowed once and for all |
  | Switch Orbiters' environment | each one asks | cannot be allowed once and for all |

  A question shows in a card of the window and in Settings for ten minutes, and names exactly what (the picture by its world and when
  it was taken, where it goes, for whom, what it replaces), with every file: its name, folder, size and date (a card of the window with
  no room for all of them has See all, which opens Settings, instead of Allow once). A yes is to what those files held then: one changed
  since is asked about anew, and what is sent is a copy that holds it, or nothing. The same call made again after a yes does it, once (made too late:
  `answer_too_late`, and the next call asks anew; more than three waiting: `too_many_questions`, and nothing was asked). What was done
  with a permission is listed there, with what came of that very label or upload. Settings' Pause refuses every effect, ends the bridge's own recording and
  gives the camera back; Stop also forgets what was asked and allowed. Both are there whatever the bridge says of itself. After Stop the
  main session's VRChat is the person's at once; a side session's is still the bridge's, to be closed.
- **Leases end.** A reserved start (120 s), a mark of a start that never came up (10 min), the camera (130 s, and the person's when they choose
  a VRChat, or press Record while nothing records: while the agent does, that press starts nothing), reconstructions held (while a start is reserved, or a game is on its way to the instance it was
  started into, or between two of those; never for a profile's own start, and not while paused): all of it ends with the session, the
  identity or the grant. A publication waiting in the queue is dropped when any of them changes.

## The tools

| Tool | What for |
| --- | --- |
| `get_state` | Everything readable, and `next`: what to do now. |
| `find_worlds` | World ids: search, visited, favorites, trending (VRChat's `sort=heat`, its "Hot" row), popular, active, and what VRChat highlights: `spotlight_pc` and `spotlight_cross_platform`, its two Spotlight rows (`tag=admin_spotlight_pc` / `admin_spotlight_xplat`, `sort=updated`, as VRChat's own `GET /config` `dynamicWorldRows` name them, read 2026-11-15); the other rows of its Worlds menu from the same list: `community_labs` (`sort=labs`), `random` (`shuffle`), `avatar_worlds` (`heat`, `tag=author_tag_avatar`), `games` (`heat`, `tag=author_tag_game`), `updated_recently` (`updated`), `new` (`publication`), `classics` (`trending`); and `playlists`, the world favourite groups of the VRChat account signed in in the app (`GET /favorite/groups?type=world`, then `/worlds/favorites?tag=<group>`). 24 worlds a page, `more` and `next_page`; VRChat's lists are read 21 pages deep (504 worlds), past that `bad_arguments`. |
| `go_to_world` | A new private instance of a world. A side session's running VRChat travels there in the game (its link pipe is handed the instance's link; VRChat shows the world's page and the agent clicks Join): one start of VRChat for a whole tour. The main session, a side session with nothing running, a pipe served by another VRChat, or `relaunch: true` start VRChat in it (closing the last one). |
| `close_vrchat` | Closes the game the bridge started. Reconstructions then run. |
| `wait_for` | Waits for arrival, closing, a saved picture, reconstructions, the end of a pause. |
| `screenshot` | VRChat's window as a JPEG, with timestamp, sizes and scale. |
| `walk` | Over OSC, at most 10 s a call. Says the speed VRChat reported. |
| `turn` | Over OSC, about so many degrees at 165°/s (measured), and says it is approximate. |
| `press` | One input for a short time: `jump`, `quick_menu`, axes over OSC; a short list of keys (movement, `esc`, `r`, and for worlds' own screens and games `tab`, `e`, `f`, `q`, `0` to `9`). |
| `mouse` | Moves the pointer or clicks in the window, or looks (relative). Coordinates are for the size the window started with: a window someone resized is put back first (never activated, never brought to the front) and the click refused with `window_resized`, so that the agent looks again. `screenshot` puts it back too (`window_restored`), while the person is away. |
| `focus_game` | Asks Windows to bring the game forward: Windows may say no. |
| `wear_avatar` | Changes to an avatar by its `avtr_` id, over OSC, and waits for the change. Only when the person asked. Says `changed` false when VRChat did not take it, and `avatar.capture_kit`. |
| `take_3d_picture` | 1, 4 or 8 seconds, then the session and its reconstruction's state. |
| `aim_camera` | Moves VRChat's open camera itself over `/usercamera/Pose` (forward, right, up from where it is and the way it looks, turn, pitch; at most 25 m a call), taken as the pose the next picture starts from. Vantage without walking or menus. |
| `map_plan` | This world's finished 3D pictures (bridge pictures whose reconstruction is done; kept per picture in `bridge-maps/` of the app folder from the first read, so `free_picture_files everything` does not lose them) as a plan from above: voxels of 0.25 m solid where two splats or more fell, open where rays from the flight to what it saw crossed, unknown elsewhere; per 0.5 m cell the ground grown from where the avatar stood, and blocked/floor/open/unknown. Answers the size, a verdict on how many pictures the world needs (one for a very simple world), the earlier centres, the camera and the avatar (from the last picture's `skeleton.bin`, then the bridge's own walks and turns), up to three suggestions 10 m or more from every centre with `aim_camera` calls and a walk plan, and a PNG of the plan. Pictures over 150 m from the newest are another part of the world (teleports) and left out. Frame and its proof: `orbiters-bridge/src/map.rs`. |
| `map_check` | The same map on a camera point, an `aim` from the camera, a `walk` from the avatar or a `walk_to`: free, near_solid, solid, unknown or outside; how far a walk is clear and what stops it. `aim_camera` and `walk` add this as a `map` note (a warning, never a refusal). |
| `orbiters_environment` | Reads or switches the app's Orbiters environment (Settings' Development environment switch: account, labels, publishing, update feed, links), saying what changes; refused while labels wait; logged. `get_state.orbiters` always says it. |
| `publish_3d_picture` | Publishes a reconstructed picture the bridge took to the active environment, as Photos & captures' share does (public, or private: an upload kept on the account and listed nowhere; the same upload records), answering the item's id and link. One at a time in the order asked; a 429 from Orbiters holds the queue for its `Retry-After` (answered `rate_limited` with `retry_after_s`) and it goes on by itself, never sending again what Orbiters accepted. One public capture per account and world: a world's others go private, the best public last. |
| `pictures` | Every picture the bridge took, kept across restarts in `bridge-journal.json` (one that cannot be made out is kept as it was beside it, and one that cannot be read is not written over), with size on disk, reconstruction and publishing. |
| `free_picture_files` | `capture_files`: keyframes, depth and leftover runs once reconstructed (`cleanup::drop_recording`: what a share reads stays); `everything`: the whole folder once published (or nothing can be). `get_state.disks` and `disk_warning` say the room left. |
| `world_labels` | N4N0's world labels (the fixed list of contracts `Schemas/world-feedback-labels.json`, with the reason `ai-world` needs), a world's labels with their counts and the account's own, and the Orbiters account and server labels go under. Default: the session's world. |
| `label_world` | Gives (`add`) or takes back (`remove`) labels on a world a bridge session arrived in (kept across restarts), through the very queue a person's Label it on the worlds page uses (`Controller::world_feedback_ask`): same rules, account and limits (120 changes an hour, one per world). Anything outside the list is refused and nothing is sent; no Orbiters account, `orbiters_not_signed_in`. The descriptions say labels are a published, person-facing judgement, given only for what the agent saw. |
| `open_session` | A VRChat of its own in a profile (`--profile=N`, N ≥ 1), beside any other VRChat: its `session` id, its account or `needs_sign_in`. |
| `list_sessions` | The sessions, their profiles, accounts, worlds, who drives each and how long it has been idle (ids shortened). |
| `close_session` | Closes a session's VRChat and ends the session. |

Every VRChat tool takes `session`; without it, it acts on the main session as before.

### Sessions: several VRChats at once (2026-11-15)

A **session** is one VRChat the bridge started, bound to a VRChat profile, driven by one agent. `orbiters-bridge/src/sessions.rs` holds the rules,
`orbiters-bridge/src/real_side.rs` the real side sessions, `lab.rs`'s `LabOpener` the fake ones the tests drive.

- **main**: what the bridge always had, and what tools without `session` act on. The VRChat the app itself follows (default OSC ports
  9000/9001, the newest log, the capture), so only while the person runs no VRChat.
- **side sessions** (`open_session`): started by VRChat's own `launch.exe` with `--no-vr --profile=N --osc=<9000+10N>:127.0.0.1:<9001+10N>`
  (Steam's `-applaunch` starts a game once). Each has its own OSC ports, its own log (the one whose arguments name its `--osc`), its own
  process (the one VRChat that appeared after its launch: launches are one at a time) and window, its account (from its log:
  `post login checks for <name> (usr_…)`, or `needs_sign_in` from `No cached credentials found`), its own pause and held inputs, and a lease.

What is one per computer, and what became of it:

| Shared thing | Now |
| --- | --- |
| The app's VRChat (process, log, OSC, OSCQuery) | Follows the person's VRChat (or main), never a side session: the process watcher skips side sessions' pids, the log watcher their logs, OSCQuery discovery takes only a `VRChat-Client` whose OSC port is 9000, and their datagrams to the app's OSC port (they find it over mDNS like any VRChat) are dropped by the owning process of their source port (`GetExtendedUdpTable`). |
| OSC ports | Per session (`--osc`); main and the person keep 9000/9001. |
| Keyboard and mouse focus | One window at a time: keys, clicks and `focus_game` take **turns** (`FocusTurn`, first asked first served, a turn kept while used and passed on 8 s after its last use: `focus_busy` with `retry_after_s`). A session brings its own window forward on its turn, only with the person away from the computer, and never when the foreground is a VRChat the bridge did not start (`person_vrchat_has_focus`). OSC (walk, turn, OSC inputs) and screenshots (Windows Graphics Capture of the window) need no focus and run in parallel. |
| Window capture | Per window. |
| VRChat's log | Per session (its own `output_log`, found by its `--osc` argument). |
| The person wins | Their input in a side session's window pauses that session only; their input anywhere pauses every key and click (and main, as before); the hotkey and Settings' Pause hold everything. |
| 3D pictures (camera, Spout `VRCSender1`, capture worker, OSC camera flight) | The app's, **lent** to one side session for its recording (`Controller::lend_vrchat`: process and log watchers, OSC target, OSCQuery, datagrams and the session's last camera pose all point at it), then given back. One picture at a time on the computer (`picture_busy`), and none while a VRChat the bridge does not run as a side session is the app's (`app_in_use`: the person's own, or main). |
| Pictures and account | In Orbiters - N4N0's sessions folder like every capture, published under the Orbiters account signed in in the app; each session's `get_state` lists its own. |
| Instances | Main: made through VRChat's API by the VRChat account signed in in the app, as before. A side session: VRChat refuses another account in that one (`Failed to join instance … due to 'You are not allowed to travel to that location'`, measured 2026-11-15), so the session names a new strict private instance of its own account, as VRChat's client does (`<n>~private(<its usr>)~region(<r>)~nonce(<uuid>)`, `sessions::own_private_instance`), joined at once in the same test. |
| Easy Anti-Cheat | Shared by all VRChats (one service process, one driver). A launch waits until it may (`Eac::may_launch`, read every 2 s): beside a running VRChat at once; with none, until service and driver are stopped (else `eac_busy`). Never while the driver service's registry key has `DeleteFlag` 1 (`eac_stuck`: marked for deletion, no VRChat can start until Windows restarts; 2026-11-14 22:13 and 2026-11-15 07:04). Easy Anti-Cheat's `anticheatlauncher.log` outcome is read by its code (171 logs on the owner's PC, 2026-11-09 to 15): `301, 'Easy Anti-Cheat successfully loaded in-game'` is the game starting (it comes about 1.5 s before VRChat.exe; taken for a failure on 2026-11-15 12:25, it disowned the VRChat just started), `206` a failure (`CreateService failed with 1072`, `EAC unload timeout`), any other code no failure by itself. A start waits for its VRChat 30 s, and 30 s more unless the launcher said 206. With none, its launcher (`start_protected_game.exe`/`launch.exe` with the session's `--osc`) is ended, the VRChat is looked for once more, and only then `start_failed` comes, with the launcher's words, what was checked and `retry_after_s` 90; a failed `open_session` releases its OSC listener. A VRChat of a start given up on that comes up within 5 minutes is adopted by its session (`Game::adopt`: its log's command line has the session's `--profile` and `--osc`, it was created after the launch, and exactly one VRChat that no other session or main has started in the minute before that log). `open_session` on a profile whose VRChat runs adopts it by the same rule (a start answered failed, or one left by an earlier run of the app) instead of answering `profile_in_use`; a VRChat of the default profile, or without the session's ports, is never adopted. A side VRChat that never signed in is not closed before 90 s (`too_young_to_close`). |
| VRChat's link pipe (`VRChatURLLaunchPipe`) | Only the first VRChat started gets it (`All pipe instances are busy` in the others). A `vrchat://` link the person clicks goes to whichever VRChat has it: if a side session started first, its world page opens there, not in theirs. |
| Which VRChat the app follows (2026-11-15, `controller/vrchats.rs`) | The app knows every VRChat on the computer (the roster): each process with its own log (made as it started), that log's `--profile`/`--osc`, account, world, desktop or VR, OSCQuery port and camera. One is its **target**: the person's own by default (the one on VRChat's default ports first), or the one the person picks on the Capture page (one click; the status column at the bottom left counts them). The process and log watchers, OSC (input port, tree, the datagrams taken: only the target's process's) and the capture follow the target; what another VRChat says of its camera is kept for it. A VRChat the bridge started for a side session (its `--profile` ≥ 1 and that profile's `--osc`) that no session holds is never the person's. `list_sessions` and `get_state` say the same as the Capture page (`vrchats`: profile, account, world, mode, camera, `driven_by`, `pictures_taken_here`, `chosen_by_person`). When the person chose a session's VRChat, that session's `take_3d_picture` answers `app_in_use` and its input waits (`paused_by_person`) while they record there. Before a recording, every other VRChat whose camera streams over Spout has its Spout Stream switched off until it ends: all of VRChat's stream cameras are named `VRCSender1`, and its Spout plug-in (KlakSpout, an older Spout SDK) keeps one info block per name, the last writer's. |
| Limit | `experimental.vrchat_bridge_sessions` in the settings (default 2, at most 4: main and side sessions together), and 4 GB of free memory for a new one: `too_many_sessions`, `low_memory`. |

Ownership: `open_session` returns an id with an unguessable part; every call with it renews its lease; `list_sessions` never shows whole ids;
a session without a call for 10 minutes may be taken over (`open_session` with `take_over`: same VRChat, new id, the old id refused with
`session_taken_over`). The person's own VRChat, and any VRChat the bridge did not start, is never driven, focused away from, or closed.

### VR sessions: the tour goes on while the person works (2026-11-15)

Measured on profile 1's desktop VRChat with the owner at the computer (report `vr-feedback-1111/done7-nofocus.md`): VRChat in desktop
mode takes keys and clicks only from raw input of the foreground window. Window messages, even with a faked activation, do nothing.
Its camera cannot be opened over OSC: `/usercamera/Mode` is not even stored while the camera is closed, and `/dolly/Play` does nothing.
The camera also closes at every world change, and the Join of a world page needs a click. So a desktop session needs the person away
for every world. Window captures and OSC movement work in the background.

`open_session {profile, vr: true}` makes a **VR session**:

- It takes a turn on the developer VR sandbox (`bridge/vr-sandbox`, `sandbox.py acquire --keep-app`): SteamVR with the emulated headset
  and controllers, the person's installed app left running. It only exists where `experimental.vrchat_bridge_vr_sandbox` names that
  folder; otherwise `vr_unavailable`. The person's own VR refuses it (`vr_busy`): their headset on Virtual Desktop, their SteamVR, or
  their VRChat.
- Then VRChat starts as for any side session, without `--no-vr`, so it takes SteamVR.
- `screenshot` is the left eye (`sandbox.py call capture`).
- `mouse move|click` aims the right controller's laser through a pixel of that picture (sandbox action `point`: VRChat's laser is
  64.5° below the controller's -Z) and pulls the trigger.
- `open_camera` is the Action Menu route (`camera`) plus OSC Stream.
- `press` of keys and `focus_game` answer `vr_session`.
- None of this is the person's keyboard or mouse, so `paused_by_person` does not apply. The hotkey and Pause still do.
- The turn is renewed every 2 minutes while the session lives. `close_session` gives it back.

The app leaves the sandbox's SteamVR alone (`steamvr_start::sandbox_runs`: the external driver named `orbiters_sandbox` in
`openvrpaths.vrpath`): no overlay, no sound devices, no SteamVR start choice. Measured cost of a VR VRChat (1080x1200 eyes, 72 Hz) beside
the desktop one: GPU 35-41 %, 6.2 GB of graphics memory and 82 W in all, against 38 %, 2.9 GB and 37 W before.

The resource `bridge://guide` and the prompt `world_tour` explain the loop to an agent, including when to give up on a world. Every refusal has a
`code`, a `message` and a `next` (and `retry_after_s` when that is the answer).

### The Unity projects tools

The same server, behind the same gate, address and token, also does what the **Unity projects** tab does
(`bridge/orbiters-bridge/src/projects.rs`). They run in the add-on and call what the tab's buttons call
(`orbiters_projects`: vrc-get in Orbiters' own environment, VCC's and ALCOM's files read and never written, the projects found on the disks, Unity's editors, the Library
move, the templates), so they work with the window closed and behave as the tab does; each change bumps the snapshot's
`projects_changed`, and the tab looks again. Their guide is the resource `bridge://unity-projects`.

| Tool | What for |
| --- | --- |
| `unity_list_projects` | The projects on this computer: name, path, Unity version, kind, listed or only found, listed by VCC or ALCOM (`in_creator_companion`), hidden, avatars and worlds (blueprint ids), Unity open, size. `refresh` looks again (a job). |
| `unity_get_project` | One project: installed packages and versions, updates and held updates with why, Update all's plan, Unity's editor, disk health, Git, Blender files, previews, worlds' captures and uploads, missing packages. |
| `unity_find_packages` | What the enabled repositories offer, with versions (pre-releases on request) and the installed one. |
| `unity_change_packages` | `install` (a version or the newest; also changes a version), `remove`, `update`, `update_all`, `restore` (Resolve), `apply_plan` (a conflict's plan), `solve` (a plan, nothing applied). A job. |
| `unity_missing_packages` | After `packages_not_listed`: `lookup` finds the repositories that have them, `add` adds them and runs the change again. |
| `unity_repositories` | `list`, `add` (URL, headers), `remove`, `enable`, `disable`, `refresh` (download again), `suggest` (Orbiters' catalog). |
| `unity_editor` | `status`, `open` (Open in Unity), `show`, `save_and_exit`, `kill` (needs `confirm`). |
| `unity_manage_project` | `add` to the tab's list, `remove_from_list` (exact listed path and `confirm`; files stay), `hide`, `unhide`, `reveal`, `open_hub`, `open_blender`. |
| `unity_list_templates` | Templates, their Unity version and whether it is installed, the default folder. |
| `unity_create_project` | A project from a template, on the tab's list. A job. |
| `unity_duplicate_project` | Duplicate with exact packages, Library optional; `check_only` gives bytes needed and free. A job. |
| `unity_storage` | `check` the disk, `plan` and `repair` the Library move, `measure` the size. Jobs. |
| `unity_add_orbiters` | `mixer`, `toolkit` (and open in Unity), `my_avatar`, `n4n0` on one of the project's avatars. A job. |
| `unity_world` | A world project's world: `status`, `add_pictures`, `set_preview` (a capture recorded there). |
| `unity_get_job`, `unity_cancel_job` | Follow a job (`wait_s`), stop a copy, a Library move before its switch, a scan or a size. |

Rules: one package or project change at a time (as the tab), the Library move, a scan and a size each in a lane of their
own; a pause held from the hotkey or Settings refuses every change (reading goes on), the person's own input refuses only
what opens a window (`open`, `show`, `reveal`, `open_hub`, `open_blender`); Stop cancels what can be cancelled. Nothing
deletes a project's files: the tab has no such action, and neither do the tools. Not covered: the 3D preview's own view
(drawn on the window's GPU; the tools list the previews), and "Change the picture on VRChat" of a row's menu (a write to
the VRChat account, which the bridge does not make).

## On a Mac (2026-11-22)

VRChat runs on an Apple-silicon Mac under Obelisk's engine (`obelisk-cli`, `orbiters_core::obelisk`), and the bridge there
**observes and travels**: `go_to_world` starts VRChat in a new private instance of the account's own, `screenshot` looks at its
window, `wait_for`, `get_state`, `find_worlds`, the label, picture and Unity tools work as on Windows, and `close_vrchat` asks the
game to quit. What a computer can do is one set of capabilities (`orbiters-bridge/src/caps.rs`): Windows has every one, so nothing changed there;
on a Mac the tool list (`tools/list`), the guide (`bridge://guide`, `tools::GUIDE_MAC`), the prompt and the server's instructions
leave out what cannot work, and a call to it anyway answers `not_on_this_computer` before anything is done (no instance made, no
game started or closed). Settings shows the bridge's section on a Mac too, with its own sentence and a **Screen recording** row.

| Not on a Mac yet | Why | What it would take |
| --- | --- | --- |
| `walk`, `turn`, `press`, `mouse`, `focus_game`, `wear_avatar`, `aim_camera` | Person first: no synthetic input until a guard can release it after a crash and the engine has an input interface with targets, units and releases. OSC reaches the game (Phase 0 below), but nothing proves a datagram to port 9000 is this session's game rather than a headset's on the network. | Phase 2: OSC bound to the verified session's own `--osc` ports; clicks and keys through `wsd` (below). |
| `take_3d_picture`, `open_camera` | No Spout under the engine: the capture kit's strip lives in the stream camera's render target, and the window shows a scaled viewfinder. | Phase 3: an engine-side export of the stream camera's render target. |
| `open_session`, `close_session`, profiles, VR sessions, travel by link | One Steam game per engine library; no SteamVR; no link pipe into a running game. The bridge's own start is the default profile's (Home's Play takes another, below): it would have to verify whose account and private destination a profile's are. | Out of scope. |

**VRChat's profiles on a Mac are Home's** (2026-11-23): its Play has the profile choice of Windows' Home (0 to 15,
`vrchat_launch::main_profile`), for one game at a time (`vrchat_launch::SEVERAL_HERE`). A nonzero one adds exactly `--profile=N` to
the game's arguments, before the destination's link (`obelisk::game_arguments`, which lets nothing else of a PC's through), on every
start of Home's: Play, Where's destination, an invite, a friend's Join, the first start after the set-up, and a restart after a lost
picture, which is of the very arguments of the launch it is shown for. The launch keeps its profile (`obelisk_cli::Launch::profile`);
what runs is on the profile its launcher's own command line says (whoever started it), else its launch's, else unknown. Who is signed
in on it comes only from the log of that launch (`incident::SignedIn`: the one made since its launcher was born that begins with its
launcher's very arguments, held open; none of two that say the same), and the bridge is told none of it: without one the profile's
last known account is shown, or none. While a game starts or runs, whoever started it, no other profile starts: the one start refuses it
as before, Home says why first, and no destination pressed for another profile waits for that game or is sent to its account.
`get_state`'s `vrchats` says the profile of the VRChat that runs, `null` while it is not known.

**A private place rides with no start where VRChat has several profiles** (2026-11-24; AGENTS.md, "Several VRChat accounts on one
computer"), by one rule for every computer and every way there is (`vrchat_launch::way`). Private is anything but a public
instance (`is_public_instance`: public, a group's public; a kind not known here is private), an invite whatever its instance, an
instance made here for an account (`InstancePermits::owners`: that account's for as long as N4N0 runs, whatever a listing says
since and whoever signs in).
- **One profile**: the link goes with the start and to the game that runs, as it did before there were profiles: nothing is asked of
  a log, and one that cannot be read changes nothing. A computer has several only by plain evidence (`vrchat_launch::several`): a
  nonzero profile on Home's choice (`LaunchSettings::profiles`), or one that runs or starts now, Home's or the bridge's. Taken off the
  choice (the × of its chip, when it is the one chosen and does not run; `Action::ForgetProfile`), the last one leaves one profile
  again. What 0.3.9-dev.46 and dev.47 kept for good (`profiles_seen`, `profiles_lost`, `profile_ids`) is not read.
- **Several**: VRChat starts on the profile chosen without any place, and the place waits (`Pending`) for **this** VRChat (on a Mac
  the very launch, on a PC the process that came on that profile since) to prove, by the user id its own log says, that the account
  signed in on it is the one it is for. Then it is delivered: by the link pipe on a PC (asked again of the process that takes it;
  else an invite to oneself), as an invite to oneself on a Mac, sent as the account, which can arrive in no other's game. Another
  account, no word within 5 minutes of its coming up, a VRChat that closed, a log that cannot be read (`log_trouble`: no folder, not
  allowed, none written): nothing is delivered, Home says which in one line (`LauncherState::joining`), and the place is kept
  (**Try again**; where whose it is could not be told, **Invite me**: the account's own invite to itself). Another start in its
  place, or a VRChat on another profile, keeps it too. An invite's card comes back.
- **To a VRChat that runs**, with several profiles: its link only while its own log proves the account at that moment (read anew, to
  its end, once the pipe is open and its process known), and only to the process it was proven for; else the account's own invite.
  A VRChat that cannot be told from the assistant's (`travel::Side::Unknown`) takes that invite too. On a Mac, whose only way to a
  game is that invite, nothing is sent into one whose own log says another account (the invite would reach no game here): Home says so
  and the place is kept (**Try again**); where whose it is is not known, the invite goes.
- A restart after a lost picture, Go there, the first start after the set-up and a start beside the assistant's are the same rule.
  Join into a game that runs (`JoinRunning`, `AcceptInviteRunning`) starts none and claims none.

**Evidence** is a log made at or after its process's start (both as precisely as the system keeps them: a log of the same second may
be from before) and no other's, of those that run or were seen here to run beside it (`vrchats::Seen`: a log in doubt between two
stays so when one of them ends), read to its end: none of two that could be, one from before, one cut shorter, one that cannot be
read, a later sign-in line that names nobody or that VRChat did not write itself, a look that is over 15 s old, are "not known".
(What is only shown of a VRChat, its account's name and its world, may come from a log made up to five seconds before it.) **Not
kept apart by account** (deliberately; widening it is the owner's decision): the visit history and every list of it, captures and
their places, whether a capture's instance is still open, the background presence, uploads, and Orbiters' own account's invites are
as they were before profiles. A place taken from them goes to VRChat by the rule above, for the account that presses it.

**On a Mac every start is made with exactly its own arguments** (`steam play --no-saved-arguments`, obelisk-cli 0.1.13): a
`--profile` saved in the engine's launch settings reaches no game of N4N0's. **The bridge's start on a Mac** carries its private
instance, so it needs a Mac with one profile (`several_profiles` is its refusal otherwise, before anything is made: the second step
would be an invite a person takes in the game). Otherwise it is as it was before profiles, as the bridge on Windows is.

**Known limit, the bridge on Windows.** Its main session is as it was, a standing decision: `go_to_world` makes the private
instance with the app's VRChat account and starts VRChat on the profile asked for (the default one when none is) with the
instance's link among its arguments, whatever account is signed in there, so on a computer with several profiles the link of an
instance of X can reach a VRChat signed in as Y (its arguments, its log); the owner of the instance is checked against the app's
account, never against the one of the VRChat that takes it, and the rules above hold Home, not it. A side session makes an instance
of its own account, and travels only from it.

How it is one verified game (`orbiters-bridge/src/real_mac.rs`):

- **Start.** Through the very start Home's Play uses (`obelisk_cli::Play` in `MacMachine`): one start at a time, and **none within
  80 s of a start that ended early** (`start_wait` with `retry_after_s`; Home says the same). An early end is told by its evidence,
  never by its time alone (`obelisk_cli::early_end`, 2026-11-30): a game that showed its picture, exited with 0 and whose own VRChat
  log says it was asked to quit (`HandleApplicationQuit`), with no crash in its engine's log or VRChat's, was quit: no failure, and
  the wait (Easy Anti-Cheat's, which an early quit needs as much as a crash, `docs/vr-sandbox.md`) is said as its closing
  (`Refused::Settling`, the gate file's `calm`); one whose logs could not be read is "closed", no crash claimed, the wait kept; no
  picture, another exit code, a crash said, or its log read without the quit is a failed start as before. The wait is the longest of three: the
  exit this run saw (a monotonic clock, at once), a deadline kept on the boot clock (`obelisk-start-gate.json` in the settings
  folder, version 2: `kern.bootsessionuuid` and the seconds since that boot, sleep counted; a restart of N4N0 keeps it, a wall clock
  set either way does not move it, a reboot ends it; read once per run and written through; a deadline further than 81 s ahead is
  taken as one written now, once; a file that cannot be read or is not one holds starts 80 s from first sight, once, then is
  written again), and the engine's own session records (`SteamSessions/<id>.v2.json`: ended under 150 s, or with 0 frames shown
  within 10 minutes; on the boot clock when the record says `played.ended`, obelisk-cli 0.1.6, else by when it was written).
  **A record that cannot be read** (`obelisk::scan_records`: unreadable, not JSON, `{}`, another id than its name, open to others,
  another owner) is never "nothing" and never a lock for ever: it holds starts 80 s from when it was first seen unchanged (by
  device, inode, length, change time; kept in the gate file per boot), after which it is history and holds nothing, unless it is
  the pointer to the current session or the record it names, which the engine itself stops at. Home names the file under its Play
  button (the whole path on hover) and offers **Set aside** once it is history: `Play::set_aside` moves it into `<library>/Set
  aside/` (never deletes it), only with no game of N4N0's attached, no engine process running from the library, the engine's own
  `owner.lock` held for the move, and the file unchanged since it was judged. A records folder that cannot be listed holds starts
  and Home names it. A program that ends without saying how the game did is asked of the engine's record of its session; a record
  still running then is read again at each look until it ends (`Play::reconcile`); without one the start failed, with the
  program's exit status.
  **One owner per launch** (`Play::own`): the program's output read through a reader it can end (poll, a quarter second), the
  program waited for, and the launch over only once the program is gone (its output closing while it lives ends nothing; a child
  that keeps the output and speaks later changes nothing of the next launch: only the current launch sets what runs, or the wait).
  Untold failures are kept apart from the launches (32), so later starts never push Home's out, and Home keeps every start of its
  own until told.
  `go_to_world` **reserves** the start before VRChat's API is asked for an instance (`Game::admit_start`, `Play::reserve`: Home's
  Play is `Busy` meanwhile, at most 150 s; the program's version is checked there too), gives it back on any failure
  (`Game::release_start`), and right before it closes its own game for the next world checks again for the person, a Stop and
  the client. It then waits in the same call at most 20 s for that end to be finalized and any wait after it; past that it answers
  `start_wait` with `retry_after_s`, and the instance already made is **kept** (`Run::kept`, 15 minutes) with any failure before
  the launch (a `close_timeout`, a refused start): the next `go_to_world` to the same world and region resumes it instead of making
  another. Each start has a launch id; its outcome is kept by that id for whoever made it. The bridge starts nothing with an
  obelisk-cli older than 0.1.14 (`obelisk::LEAST`; it needs the record's `shown`, below, from 0.1.5, a game that starts on one
  complete set of engine files from 0.1.9, from 0.1.10 no file of them replaced while anything of the engine runs and `steam
  play --steam-id`, from 0.1.11 one lock for the whole library and a repair compared with its archive, from 0.1.12 a lock file that cannot be
  written held like any other and a release that lost its Wine named, from 0.1.13 `--no-saved-arguments`, and from 0.1.14 the fix of the crashes under heavy loading); Home's Play neither, after trying to get the newest. A reservation is the computer's, not the process's: the
  slot is a lock beside the gate's file, held from before a start is decided (the gate read again from its file, added to what this
  run knows) until how its game ended is known and kept there, so that two N4N0s (a cold start of both) never both reserve, neither
  creates an instance for a start the other makes, and neither decides on a gate the other has since closed. A launch whose program
  was lost keeps it until its record says how it ended, or until neither its supervisor nor its game is there (an early end then):
  this N4N0 starts nothing either meanwhile, and reserves only to close that very game, for as long as the slot is held for it: a
  launch that has ended since it was looked at admits nothing. A wait after an early end that cannot be
  written keeps it too, until it is written at a later look or is over. The lock's own file says a start from before it is made
  (its boot and time, then the program that makes it, its session as soon as `starting` names it, and the end of a wait that could not
  be written): a holder that dies leaves it there, and the next to take the slot reads it. Over by its session's record, it is what
  the record says; while that session, or the program that makes it, or (where no session was said) any VRChat session of the engine's
  records lives, by its supervisor or its game, nothing is reserved or started over it, whatever any wait says; else it counts as an
  early end from when it was found, once. A slot file that cannot be written refuses the start with its path and what ends it.
- **Arguments:** `--no-vr -screen-fullscreen 0 -screen-width 1280 -screen-height 720 vrchat://launch?ref=orbiters.cc&id=<world>:<instance>`,
  after Steam's own `--no-vr`, exactly as given (measured).
- **Ownership.** A game is the bridge's only when it is its own launch's: the Game session the program names in `running`, whose
  record names the launcher's process **with its birth to the microsecond** (`game.birth_seconds`, `birth_microseconds`, as
  `proc_pidinfo` gives it: a reused process number is not it), the launcher's own child `wsd` with its birth, and the VRChat log made
  after the launch whose own `Arg:` lines hold the instance's launch link. Any of them changing ends the association; a window is
  checked again to be that `wsd`'s right before it is captured. A VRChat started from Home, or found after a
  restart of the service, is the person's: `get_state` says it runs, and nothing of it is read, looked at or closed.
- **Its log** (held to be the same file, by device and inode, never shorter, and the follower itself holds the file it opened
  first, `LogWatcher::held`, which must be the one whose arguments were verified: replaced, cut, unreadable or gone, the follower is
  lost for good, what it said is forgotten, the place with it, and a screenshot is refused): VRChat's own folder in the engine's Wine prefix (`…/cc.orbiters.obelisk-cli/Prefixes/steam-438100-windows-linux/prefix/drive_c/users/crossover/AppData/LocalLow/VRChat/VRChat`,
  `obelisk::vrchat_log_dir`), the one file of this start, followed by its own `LogWatcher`. The app's other VRChat features on a
  Mac still follow the VRChat on the network (Home's profile choice alone reads this log, only for who is signed in): they are not
  changed by this.
- **Arrival** is the local player in this launch's own destination (the world and instance of its launch link exactly) after the
  last `Joining` line (`WorldState::arrived`: never between the join and VRChat's "is local" line, the loading and spawning of
  01:06:33 to 01:07:02), in its own held log, **while the game draws** (renderer evidence): its window on screen **and its frames
  growing** from one count of this launch to a larger one (a first count, even 0, or a backlog's, proves nothing): the frames
  shown, from its own Game session's record (`shown`, obelisk-cli 0.1.5), or the presents its window server logs
  (`neptune unixlib wsi (wsd): <n> presents`, about every 3 s). Each arrival is numbered (`Seen::arrival`); a screenshot is taken
  only under one and given only if the same one, instance and game still hold when the picture is back. Frames that stop (a
  covered window, a locked screen, a long load) only withhold the arrival: that is no loss. `renderer_lost` is the one decision
  of *A lost picture* below, of this very session. The engine's log of
  this start (`~/Library/Logs/Obelisk/Steam/wine-438100.log`, a new file at each start) is held open once found and read whole, in
  order, for its presents, its swapchain and its windows' own title bars (the crop of a screenshot:
  `mac::EngineWindows`, what its window server says of each window's style, size and full screen, whatever size the game renders
  and however macOS stretches it; since the fifth verification; since the sixth the crop is that of the window of the captured
  frame's own size, never another window's, and a window nothing is said of and macOS gives no title is not cropped). Before arrival a loss ends the
  start with `start_crashed`, as does a start the program says ended early (also after its launcher was seen).
- **Window:** the engine's window server (`wsd`, the launcher's own child) owns the game's window; the largest shown one is the game's
  (never its 400 x 225 splash or the crash box), and only that exact window is ever captured or counted in front. The session's
  record is read again at most every 0.7 s while the game is followed (an ended session owns nothing). Coordinates: the game
  renders 1280 x 720 backing pixels, 640 x 360 points at scale 2, under a 32-point title bar (none when the window covers its
  whole display, borderless or full screen; the display is the one the window covers most of); `window_width`/`window_height` are the content's pixels (the scale is the display mode's of the display
  the window is on: pixel width over point width, 2940 / 1470 here; `CGDisplayPixelsWide` counts points), the screenshot is that
  content alone (title bar cut), and `scale` maps the JPEG to it. In front means that exact window is the frontmost one. The bridge never resizes the window or brings it forward on a Mac (no input needs it).
- **Screenshots** are the window alone through macOS's `screencapture -l <window id>` (ScreenCaptureKit's single-window capture: the
  window even when covered, never the desktop), into a folder of each call's own (removed however the call ends), refused unless
  the tool succeeded, ended after 10 s (a kill that fails never waits without end), and kept only if the window is still that
  game's when it is back; only once the game arrived in its private instance (`not_in_world` between worlds, `caps.screenshot_needs_arrival`). macOS asks **Screen Recording** of the process that captures, the tray service of
  Orbiters - N4N0: without it `screenshot` answers `screen_recording_not_allowed`, and Settings' bridge section shows **Allow screen
  recording**, which asks macOS from that process and opens System Settings, Privacy & Security, Screen Recording, where the person
  switches Orbiters - N4N0 on and reopens it. While the Mac's screen is locked macOS shows no frame of the game (the window counts
  as covered: 0 shown events, measured 22:00), so `screenshot` answers `screen_locked` with `retry_after_s`, and `get_state`'s
  `this_computer` says `screen_recording_allowed` and `screen_locked`.
- **Close** is the game's own Quit through the engine, for that Game session only (`obelisk-cli steam quit 438100 --session <uuid>`,
  0.1.3 and later; an older program is not asked at all, `close_failed`: its quit names no session). Never forced: a game that does
  not go is `close_timeout`, and the person decides. A short command of the program (`run_for`) is held to its time after its output
  ends too, and only its success is one.
- **The person:** any keyboard, mouse or trackpad event (the HID system's idle time, `CGEventSourceSecondsSinceLastEventType`, no
  permission needed; the bridge sends no input on a Mac, so all of it is theirs) pauses the agent for 30 s. Each sample places the
  last event at `now - idle` (`person::IdleClock`): a mouse that never stops is heard at every sample, and a listener started while
  the person is at the computer hears them at once. No hotkey on a Mac:
  Settings' Pause and Stop.
- **Arguments** are held to the computer's own tool list before anything else, **on Windows too** (`tools::schema_refusal`, one
  validator over the schema: type, enum, least and most, length, pattern, items and their own properties, unique items; a null
  only where the schema says null; `"arguments": null` is refused and no arguments at all is `{}`; every keyword any schema uses is
  one it checks, `tools::CHECKED_KEYWORDS`, tested on both computers' lists, walking into `anyOf`/`oneOf` and schema-valued
  `additionalProperties`): any other is `bad_arguments`. Shared with Windows' Unity tools (the third verification's finding 4): a
  schema-valued `additionalProperties` checks each further key's value (a repository's `headers`, a map of strings, was refused
  whole); `unity_change_packages`' `install` takes each package as `{name, version}` or as `[name, version]`, the form a
  conflict's plan gives back for `apply_plan` (round trip tested: `plan_pairs`); `orbiters_environment`'s omitted `action` reaches
  its default `read` again; `go_to_world.profile` is the main session's: Home's own bound (0 to 15, `vrchat_launch::main_profile`, one policy for Home, the
  arguments and the bridge since the sixth verification; a side session's goes to 99, its OSC ports) and read without truncation; `unity_repositories` (list) and
  `unity_editor` (status) take an omitted `action` again; what one action needs beside the schema (`mouse` move and click: x and y,
  look: dx or dy; a package's name, a repository's URL or id) is refused before anything is done (`tools::action_refusal`), and so
  is a point outside the size the window started with, before the window is focused or put back; `wait_for` waits only for what a Mac's game reports (not
  `signed_in`, not `picture_saved`); a Unity tool's `session` (a capture's folder) stays. The resource and prompt metadata promise
  no 3D pictures. `list_sessions` reads the engine's roster (`MacOpener`: one VRChat, no Easy Anti-Cheat service, no side session).
- **Keys:** a keys file that cannot be read is not "no keys": no new token replaces it by itself, the bridge stays closed until it
  can be read, and agents are registered with the open listener's own token (also on Windows, where DPAPI may refuse). Settings
  then offers **Reset the token** (`Command::ResetToken`, shared code): the unreadable file kept aside
  (`vrchat-bridge.dat.unreadable-<s>`), new keys saved, the registered agents repaired. Every first creation of the keys is made
  under one lock, so the listener's start and an agent's registration never make two tokens.
- **Agents:** Claude Code and Codex are found on the person's own search path (asked once of their login shell, at most 5 s for all
  of it, a process its profile leaves holding the output never waited for, which also says `CODEX_HOME`, the same one for the file
  edited and every `codex` run; then the usual places of Homebrew, npm and the installers), and run with it (their scripts need `node`). Codex's settings file is written readable
  by this user only from its first byte.
- **Disks** in `get_state` are grouped by real volume (a mount point), and the Unity tools take only folders on volumes macOS calls
  local (`MNT_LOCAL`, and not `smbfs`, `nfs`, `afpfs`, `webdav`, `autofs`, `ftp`, `cifs`), never a network share: the mount table is
  read into each call's own buffer (`getfsstat`, thread-safe, without waiting), and the path is resolved part by part, links
  followed, each part checked against that table before it is looked at (`projects::resolve_locally`), so a share that stopped
  answering, or a local link into one, holds nothing.
- **Incidents** (`controller/incident.rs`): while N4N0 runs it follows whatever session the engine runs (its pointer and record,
  every 5 s), Home's, the bridge's or one started from a terminal. When frames, the engine's log and VRChat's log all stop for 30 s
  while the game's process lives (a stall), when VRChat said `HandleApplicationQuit` and the session still runs 45 s later (a quit
  that does not finish), or when the engine's log says the graphics went, it captures once per incident (three per session at most),
  touching nothing of the game: `incident.json` (kind, session, launcher, time and boot clock, the look, the busiest process and its
  executable, what was sampled, the wrapper's `obelisk-wait:` lines), `processes.txt` (the launcher's tree and the processes whose
  executable is the engine's, by `ps -o comm=`: never a process that only names the library in its arguments, and never anyone's
  arguments), `memory.txt` (pressure level, `memory_pressure -Q`, `vm_stat`), the end of the engine's and VRChat's logs (24 MiB
  each; a line that holds what could be a credential, a `vrchat://` link, a place, an instance's `~private(...)`, `~nonce(...)` and
  the like, or a `usr_`/`grp_` id is replaced whole, keeping only its time, its level and the frame counts it says: since the seventh
  verification nothing before the field stays either, and since the eighth no count from inside quotes, since the ninth curly ones and their encodings too). VRChat's own log is the one that begins with the command line this launch's
  launcher starts the game with (`Launching with args: <n>` and its `Arg:` lines, compared one by one, kept nowhere); of two that say
  the same none is held, nor (since the eighth) any while that command line cannot be read. The engine's ring (`LKD_EVENT_RING`) has one path per game, not one
  per session: the shipped engine makes none (voile-lkd `bf0af9b` is held back), and a path per session would change the game's
  environment, so it stays told by its launcher's birth and life. Also two 2-second `/usr/bin/sample`s, 3 s apart, of the game's process
  (the largest in memory), the render server, `wsd` and the busiest, each process's birth checked before each round (a pid used
  again is not sampled) and each sample redacted the same way once written. Into `<logs>/incidents/<date>_<time>-<kind>-<session>/`,
  six kept and 200 MiB in all, the oldest going first; Settings' Log says where (a `warning`). Since 0.3.9-dev.30 (the third
  verification's findings 5 and 6): a stall told is told again only after the game itself moved (a frame, a line of VRChat's: the
  engine's log also grows around a parked game, from a client of its window server or a quit asked of it), two stalls per session
  at most, and a quit and a lost renderer are told whatever stalls came first; the engine accepting a quit (`wsd: quit requested` in
  its log) arms the stuck-quit detection, which a parked game, that cannot log `HandleApplicationQuit`, needs; a pointer or record
  that cannot be read for a moment keeps the session followed.
  Since the fourth verification (findings 7 to 9; obelisk-cli 0.1.8): **only the game's own progress** counts (a frame shown, the
  guest's presents, `neptune unixlib wsi (wsd): <n> presents`, which grow behind a lock screen, a line of VRChat's): the engine's
  log growing alone never postpones a stall; a reading that failed keeps the last valid one (651 again after a gap is no
  progress); a shorter log or a smaller count (a log replaced, a new swapchain) is a new base, never progress. The stuck-quit
  timer starts from the record's `quit_accepted` (when the supervisor accepted the Quit, on the boot clock), whatever the game or
  a dead window server can log. **Which processes are the session's**: the launcher's descendants, and the processes whose own
  arguments or environment name this launch (`obelisk-engine-<launcher>`, `FEXDARWIN_SUPERVISOR_PID=<launcher>`, read from
  `ps -axwwE` to decide and never kept) with their descendants: another session's engine or an editor is never chosen. Each
  process to sample is chosen at once with its **pid, birth and executable** read together, before memory and logs are
  collected, and checked again before each round. **Redaction** takes out a location whole (`wrld_…` and every instance part
  after it, closed, cut short or percent-encoded, singly or doubly), any `vrchat:` link in any case or encoded, an instance part on
  its own, a nonce given as a value, `usr_` and `grp_` ids (tested with each form). **No raw sample is ever on disk**: `sample`
  writes to its standard output (`-file /dev/stdout`), which is redacted in memory and only then written. The engine's
  recent-event ring (`wine-438100.lkd-events`, voile-lkd's last 8192 ptrace and signal events, from an engine with voile-lkd
  `bf0af9b`, which obelisk-cli 0.1.8 holds back) is copied sorted and redacted (`lkd-events.txt`) when it is there.
  Since the fifth verification (findings 7, 9 and 10): **a process is read whole as one occupant of its number**
  (`mac_process::processes`: parent, birth, executable, with its birth the same before and after; no `ps`), a child is one only of a
  parent born before it, and a helper left alone is the session's only as one of the engine's four programs at its own place, with
  the exact marker that program is started with (`--dir obelisk-engine-<launcher>` for `wsd` and `obelisk-input`,
  `--socket-path obelisk-engine-<launcher>/vtest.sock` for `virgl_test_server`, `FEXDARWIN_SUPERVISOR_PID=<launcher>` in
  `fexdarwin-run`'s environment), born since the launcher: a `tail` that names the folder is nothing of it. A sample whose process
  number changed hands meanwhile is thrown away. **The logs are the files held** from when they were found to be this launch's (the
  engine's log made as the launcher was born, VRChat's first one after it): what is put at their paths later is never read as this
  session's, also while it is captured; a line cut between two reads is kept for the next. **A lost renderer** is told once the
  loss is confirmed (below), never on the log's marker alone. **Redaction** reads every character under its encodings (percent, up
  to four over one another, in part or whole, and JSON's escapes) before anything is looked for, and takes a nonce, a `secureName`
  or a `shortName` given as a value with whatever separator and white space is between them.
  Since the sixth: the engine's log, VRChat's and the ring are all held at one moment, only those made since the launcher was born and
  before that moment, with that launcher alive and its session still the current one before and after (else nothing is held); a
  sample is kept only when its process is certain to be the one chosen after it too. **Redaction** decodes every layer the same way
  (percent or JSON, five at most, mixed); whatever follows a private field's name (`nonce`, `secureName`, `shortName`) or the first
  word that names a credential, in any encoding, goes to the end of the line; what is inside an instance part's or a location's
  parentheses goes whole (tested over every name, separator and encoding, with spaces, quotes and other alphabets).
- **2026-11-23 08:01 to 08:26, the soak of a 0.1.8 candidate with voile-lkd `bf0af9b`** (five starts, private instances of the
  owner's home world, the screen locked, each quit by session): four arrived (42 to 46 s) and quit cleanly, no group stop; in one
  (08:06), Easy Anti-Cheat logged `Client Violation with Type: 15 Message: Forbidden system configuration (Debugger detected.)` at
  08:07:03, 26 s in, VRChat then failed to create its instance and was told the anti-cheat could not verify the installation; the
  session ran on until quit by session at 604 s. That line is in none of the 26 earlier VRChat logs here. The new ptrace code's
  attach windows measured as short as the old (p99 1 ms), its engine log shows no failed attach and no group stop, and the
  event ring had wrapped (8192 lines hold about three minutes of Wine's attaches) before it could show the start-up; the cause
  is unknown. obelisk-cli 0.1.8 therefore ships `fexdarwin-run` from 0.1.7's sources, and `bf0af9b` waits for an explanation
  (what Easy Anti-Cheat's Linux client checks to call a debugger: `TracerPid`, an attach of its own refused): do not ship it
  before. The first start of that candidate also showed the bounded log writer printing to the launcher's discarded standard
  output (no guest line in the log): fixed in 0.1.8 before release.
- **A lost picture** (requirement R1; `controller/picture.rs`): three states. *Presenting*: the guest's presents or the shown
  frames grew within 15 s. *Unobservable*: nothing seen lately: a covered window, another Space, the lock screen, a stall, loading;
  nothing is said or offered. *Lost*: the engine's log said the graphics server dropped this session's game (`destroying Neptune
  context`, `VTEST_CLIENT_ERROR_CONTEXT_LOST`), not during a quit, and no frame was **seen to be missing** for 10 s since (a context
  dropped and made again, which presents again, is none). Since the fifth verification: the log's lines count in the order they are
  in (frames before the drop and after it in one look are told apart; one line of the same swapchain right after it may have been
  on its way and proves nothing); a reading that failed confirms nothing, however long; a count of shown frames taken before the
  drop and read after it ends no loss, nor confirms one (since the sixth: a confirmation is the log read then, or a count taken that
  long after the drop; a log its supervisor does not write says nothing); a count repeated is no frame: only one that grew in its own
  swapchain ends a loss, and once a loss is confirmed (since the seventh) the first count of a new swapchain is only where its
  counting begins: an increase after it is the frame (since the eighth, as the log says a swapchain made: a first count above another
  swapchain's last is no increase; since the ninth, the lines naming none, as many counts as there are swapchains not known to have
  begun are taken for firsts); a game that says its presents more slowly is given twice its own pace (60 s at most); a
  loss the driver repeats without end is one, from its first word. It is **one decision per session** (`picture::of`, published by
  the follower every 5 s, stale after 30 s), which Home, the bridge's `renderer_lost` (before, its own rule, blind to an accepted
  quit) and the incident capture all use. Home offers **Restart VRChat** under its running line only for a confirmed loss
  of a session Home itself started that still runs (`MacMachine::picture_lost`); the press names the session it was shown for
  (`Action::RestartLostGame { session }`), and all of it is checked again: that session, still lost, with the arguments that very
  launch was started with (kept per launch, `HomeLaunch`), the VRChat account its destination was of and the Steam account it ran
  on still the ones signed in, asked before the quit and again before the start (minutes later) (`restart_lost`), and the Steam
  account said to the program (`steam play --steam-id`), which checks it against the very session it starts with. It asks that very session to quit (`steam quit --session --wait 60`, never forced), waits for it to end, then
  starts VRChat as Home started it through the one start (its 80 s after an early end and one start at a time hold; a wait up to
  100 s is waited once). The bridge's `renderer_lost` is the same confirmed loss (it used to be the log's marker alone), and its
  presents count per swapchain generation (the largest count seen used to hide a new swapchain's growth). The flood after a loss
  (420 MB in five minutes from the guest driver's retries) is bounded by obelisk-cli: from 0.1.9 its supervisor reads the guest's
  output from a pipe (from 0.1.10 a blocking one, as the game had until 0.1.8, always read, drained beside the supervisor when it is
  gone; nothing of the log refuses or disturbs a start) and filters it into the log (a line repeated
  without end is kept 200 times, then counted; every kind of line, and all together, capped; the frame counters' lines never
  starved; what is dropped counted and said): the guest driver inside the game's
  process is left unchanged (it loads in the game's process; Easy Anti-Cheat; a change there needs its own soak).

- **The engine's files** (fifth verification, findings 1 to 5; obelisk-cli 0.1.9): VRChat starts on one complete released set of
  them or not at all, held by one lock from its preparation to its exit, which an install and a repair wait for too (the fork's
  `docs/CLI.md`, Keyboard layout). A refusal is its own error (`engine_files`, with `engine`: the paths, the reason, what ends it),
  which N4N0 reads (`obelisk::EngineProblem`), keeps whoever the start was for (`Play::engine_problem`) and shows under Home's Play:
  **Repair** (`obelisk-cli engine repair`: the release downloaded, checked and exchanged for the one in place in one step, nothing
  in place going before), with how far it is, or what else ends it (quit the game that runs on them; the folder's permissions or
  disk). From 0.1.10 whatever notices that a file is gone says it so, and a repair is refused while anything of the engine runs or
  on a disk that is not APFS (with its path). From 0.1.11 every file the chosen graphics backend starts from is looked at before a
  start (a render server's broker gone was found only by the launch script), with the same error and Repair. The paths are on hover and in Settings' Log. Nobody is told to delete a file.

### Live run, 0.3.9-dev.27 with obelisk-cli 0.1.6 (2026-11-23, 03:42 to 04:07)

Five starts, private instances only. 1. `go_to_world` VRChat Home, 03:42: VRChat joined and logged
`[GC] Ensuring the heap is at least 512MB by allocating 346MB` at 03:43:19, then nothing more: frames and both logs stopped,
every engine process near 0 % CPU (the M15 hang). The bridge kept waiting (a stall is no loss), and the incident capture kept it at
03:43:52 (`incidents/2026-11-23_03-43-52-stall-28579cae`). Its stack samples show **every guest thread of the game parked in
voile-lkd's `lkd_signal_next` (`poll`, the group-stop park loop)** and wineserver idle in `epoll_pwait`: the game's process was in a
job-control stop nobody continued. The same engine log shows wineserver ptrace-attaching the game (`lkd: ptrace: POKEUSER DR7`):
the likely cause is an attach's SIGSTOP dequeued before the tracee's flags knew it was traced (Orbiters-cc/voile-lkd branch
`fix/attach-stop-resync`, not shipped: `fexdarwin-run` is not among obelisk-cli's engine files). `close_vrchat` answered
`close_timeout` (a stopped process takes no Quit); the session was ended with `steam quit --session --force`. 2. VRChat Home
again, 03:52: arrived at 03:53:22 (the local player in its own private instance), screenshot of the owner's avatar. 3. travel to
"1's Optimized Box": `start_wait` (59 s: the previous game ran 70 s, an early end), then the same call again started it, arrived
03:56:07, screenshot. 4. travel to "The Black Cat", arrived 03:58:50, screenshot; `close_vrchat` closed it in 6 s, the wrapper's
`obelisk-wait:` lines 50 ms apart. 5. `obelisk-cli steam play 438100` directly: home world, the owner's avatar loaded at 04:01:41
and the game drew on (`shown` 1,771 to 6,527 frames) for 355 s; `steam quit --session` closed it in 5 s.

### The hang of 03:43, diagnosed and fixed (obelisk-cli 0.1.7, 2026-11-23)

The capture held: every guest thread of the game sat in park()'s **untraced** group-stop loop (the shipped binary's
`lkd_signal_next+656` is that loop's `poll`, past the `traced` branch). No `famsvc ... timed out` line was in the log, so the first
diagnosis (the tracer's wake not arrived before its SIGSTOP) was not what happened; what was reproduced instead, without a game
(voile-lkd `lkd/tests/test_ptrace_reattach.c`, Wine's attach, wait, `PEEKUSER`, detach loop between two processes): the tracee,
leaving the previous stop, read "no link" from the shared table just before the next attach linked it, and wrote that over the
`TRACED` flag the tracer's wake had just set, so the next SIGSTOP stopped the whole process (4 of 4 long runs on the release's code,
at rounds 7,533 to 172,804; 0 of 1.2 million rounds on the fix). The verifier's second ordering (the tracer ends between queuing the
SIGSTOP and the tracee taking it) is reproduced too (`test_ptrace_transport.c`), and fails on `0766ab7`, which was never shipped.
voile-lkd `9bf6dfa` binds the attach's SIGSTOP to its link (reported to that tracer, dropped with the link), makes the flag sync
re-read the table until it agrees, keeps ordinary stops as they are, and logs attaches, group stops (signal, sender, ptrace state)
and SIGCONTs. obelisk-cli 0.1.7 ships it as `engine/fexdarwin-run`. Measured on its first start: wineserver attached the game's
threads more than 4,096 times in 5 minutes (`lkd: ptrace: attach 4096:`), one every 70 ms or so: the race had many chances.

### Render scale and Low Power Mode (0.3.9-dev.30)

Home's Play on a Mac starts VRChat at Settings' **Picture detail** (VRChat, Play VRChat), 25 to 100 % per side of the display's
drawing resolution, 45 by default (a fifth of the pixels; the owner, 2026-11-23: about 39 frames a second in VRChat Home on his M3 Air,
31 at 58 %, 19 at 100 %; until 0.3.9-dev.44 it was 58, ruling 1, which every settings file said whether it was chosen or not: a saved 58
becomes 45 once, `settings::migrated`, and any other value stays), "100 %" being the panel's own pixels (this Mac: 2558 x 1663,
the engine's 87 %), never more; the size is shown beside it. It goes to the CLI as `steam play --render-percent <engine percent>`
for that launch only (0.1.7 and later: an older program would refuse the whole start, so it is given none), never written into the
engine's settings (R7). The size shown is the engine's own result: capped at the panel (87 to 100 all say 87 % and one size on this
Mac) and never under the 640 x 480 the window server keeps (25 % of a 1920 x 1080 display is 853 x 480). **The bridge's starts say
`--render-percent 100`** (from the fourth verification, finding 10: without it the engine applied a percentage saved for the
installation while the bridge measured at 100 %; `start_reserved`, tested), and `GameWindow` is the size the game renders now,
read from this start's own engine log (its last `guest swapchain: created WxH`), else the content's backing pixels at 100 %; the
window's title bar comes from that size and the frame (none for a borderless window, whatever its size); where neither tells,
nothing is cut. A capture is always the window's backing pixels; at 58 % Home's full-screen game draws 1705 x 1109 in a 2940 x 1912 capture (tested at both scales). When Low Power
Mode is on while the Mac is on power, Home says so under Play with a **Battery settings** button (`mac_display.rs`); N4N0 never
changes it (ruling 3).

### Phase 0 on this Mac (2026-11-22: VRChat under Voile `v26.3.0-27.beta1`, obelisk-cli 0.1.1, Apple M3, macOS 27)

Three starts, each into a new private instance of the owner's own home world (`wrld_7281543e…:<n>~private(usr_1339e525…)~region(eu)~nonce(<uuid>)`,
built as VRChat's client builds one), with `-screen-fullscreen 0 -screen-width 1280 -screen-height 720 --osc=9010:127.0.0.1:9011` and the link.

| Start | What happened |
| --- | --- |
| 20:44:50 | Up, in the exact instance (`Joining …~nonce(742cce87…)`), local player 53 s after the start (20:45:43). **Graphics lost at 20:45:49**: `neptune: ring fatal error`, `virgl_render_server … destroying Neptune context`, `VTEST_CLIENT_ERROR_CONTEXT_LOST`; the game ran on without a frame (527 frames in all). Graceful `steam quit --wait 60`: gone in 6 s. |
| 20:48:10 | **Hung 11 s in** (last frame and last log line at 20:48:32, every process at 0 % CPU, 96 frames). `steam quit --wait 60` was not taken in 60 s (`still_running`); ended with `--force` by the experimenter (not by the bridge, which never forces). |
| 20:52:35 | Up, local player at 20:53:28. **Graphics lost at 20:53:33**, 5 s after arrival. Graceful quit in 6 s. |
| 22:00:43 | Started while the Mac's screen was locked (by the previous run's agent, into `wrld_4cf554b4…`): 1,489 frames presented and **0 shown** (`neptune unixlib wsi (wsd): … 0 shown events`: macOS treats the window of a locked screen as covered), then `VTEST_CLIENT_ERROR_CONTEXT_LOST`. Record `7e65e1ed`: `Finished`, 92 s, 0 frames. Hence `screenshot`'s `screen_locked` and `get_state`'s `this_computer.screen_locked`. |
| 22:16:19 | Screen unlocked, obelisk-cli 0.1.3, home world, `--osc=9010:127.0.0.1:9011`. Window shown, frames shown (874 by arrival), local player at 22:17:12, a picture of the world at 22:17:15. **Graphics lost at 22:17:16**: `virgl_render_server: npt: resource_update: byte_size 70744960 exceeds cap 67108864`, `ring_submit_cmd: dispatch failed`, then `neptune: ring fatal error` and `VTEST_CLIENT_ERROR_CONTEXT_LOST`. 1,134 frames, 170 s. `steam quit --session <uuid> --wait 60`: `exited` 6 s later, `ended_by_request` true. |
| 22:19:45 | Same, to act during the loading screen. **Graphics lost at 22:20:36** with exactly the same line (`byte_size 70744960 exceeds cap 67108864`), 5 s after the local avatar began loading (`Starting download of Avatar @ 64 MB`, 22:20:31). 1,074 frames, 323 s; graceful quit by session in 7 s. |

**Fixed in obelisk-cli 0.1.4 (2026-11-22 23:50):** the cap is in Neptune's render server (`virglrenderer/src/neptune/npt_resource.h`,
`NPT_MAX_RESOURCE_UPDATE_BYTES`, imported from UTM's virglrenderer), checked by `npt_dispatch_resource_update` in the statically linked
`virgl_render_server`. It sized no buffer: an update's bytes are read in place from the command stream, which for a large one is the
guest's upload buffer (grown to fit) behind `EXECUTE_COMMAND_STREAM`'s range check; it only kept `byte_size + 7` from wrapping. It is
1 GiB in Orbiters-cc/neptune (branch `orbiters`), and obelisk-cli puts that render server over Voile's (its `docs/CLI.md`, Graphics).
The owner's own start from Home at 23:22 (full screen, home world) had died the same way at 23:23:04 (`byte_size 70744960 exceeds cap
67108864`). With the fix, at 23:50: the avatar loaded at 23:50:56 and the game drew for 3 min 50 s, 4,594 frames, until the Mac's
screen locked (frames presented on, none shown); no cap line, no lost context; quit by session in 7 s.

**The bridge's real flow on 0.3.9-dev.23 with obelisk-cli 0.1.5 (2026-11-23 01:02 to 01:15, the owner's account, screen unlocked):**

| Start | What happened |
| --- | --- |
| 01:02 `go_to_world` home world | Hung about 50 s in (01:02:58: VRChat's log, the engine's log and the frame count stopped together, every engine process at 0 % CPU, VRChat's last line a GC heap allocation): no cap line, no lost context. The bridge said `start_crashed` (frames stalled) at 01:03:15; `close_vrchat` was `close_timeout` (not forced); ended by the experimenter with `steam quit --session --force` (146 s, 829 frames). The same hang as Phase 0's 20:48 start: an engine fault of its own, not the cap. |
| 01:05 `go_to_world` | `start_wait`, `retry_after_s` 40, no instance made (the gate before the API). |
| 01:06 Autumn fragrance | Arrived in its private instance (`~private(<me>)`), the 64 MB avatar loaded at 01:07:08, still drawing at 01:09 with the avatar on screen; screenshots 1280 x 720 with `scale` 1.0. |
| 01:09 `go_to_world` Sky Dream | Its first game was asked to quit (01:09:13), began closing (`OnDestroy`, "finished" at 01:09:15), then an `install.exe` failed to load (`mscoree.dll not found`) and one engine process spun at 100 % CPU for over 2 minutes: `close_timeout`, nothing started (no instance lost: made only once the start could go). Ended by the experimenter by session with `--force` (321 s, 1,991 frames). |
| 01:11 Sky Dream again | Arrived, avatar loaded 01:13:22, drawing at 01:14:40, screenshot of its welcome screen; `close_vrchat` closed it gracefully in 18 s. |

Not one cap line in these starts. What remains of the engine on this Mac: an occasional hang a minute in, and an occasional quit that
does not finish; the bridge reports both and never forces.

**Why the graphics went (2026-11-22 22:17 and 22:20, the same bytes both times):** one texture or buffer upload of 70,744,960 bytes
is refused by the render server's D3D path, whose cap is 64 MiB (`resource_update: byte_size %u exceeds cap %u` in Voile's
`linux/graphics/lib/libvirglrenderer.1.dylib`); the guest's command ring then fails for good. Both times it came seconds after the
local avatar (64 MB bundle, the owner's current one) loaded, in the same world, so which asset it is (avatar or world) is not yet
told apart. It is deterministic, so it is fixable in the engine: raise that cap in the render server's `resource_update` (it is not
in our forks voile-lkd or voile-wine: it is Voile's virglrenderer build, MIT, and would need a fork of its own delivered beside the
engine patch), or have the guest side (`npt_dispatch_resource_update` in Voile's `d3d11.dll`) split an update larger than the cap
into several by subresource or by rows. Either is engine work, out of the bridge's scope.

The engine's graphics drop is the engine's (out of this work's scope); it is what `renderer_lost` and `start_crashed` report.

**(a) OSC transports.** VRChat's OSC setting was off (`UI.Settings.Osc` 0 in the prefix's `user.reg`; `VRC_INPUT_OSC` is another
key): set to 1 before the second start, after which VRChat logged `Advertising Service VRChat-Client-… of type OSCQuery on <port>`
and `… of type OSC on 9010`. Every socket is the Mac's own (the engine's `lkd` maps them onto host sockets): `lsof` showed
`UDP *:9010` for the game's input, `UDP 127.0.0.1:<n>->127.0.0.1:9011` for its output, `TCP 127.0.0.1:<port> (LISTEN)` for OSCQuery.
- *Game to host, UDP:* **works.** 16,523 datagrams to 127.0.0.1:9011 in 300 s from 43 addresses (`/avatar/parameters/…`), also after
  the graphics went.
- *OSCQuery `HOST_INFO`:* **works** from the host: `{"NAME":"VRChat-Client-7A8B59",…,"OSC_IP":"127.0.0.1","OSC_PORT":9010,"OSC_TRANSPORT":"UDP"}`.
- *mDNS advertisement:* **does not reach the Mac**: `dns-sd -B _oscjson._tcp` and `_osc._udp` listed no `VRChat-Client` while it
  advertised. To make it work: the port must be read another way (VRChat's log line names it, and so does `lsof` of the session's
  processes), or the engine forwards the game's mDNS to `mDNSResponder` (`DNSServiceRegister` in `lkd`'s network layer for the
  multicast group 224.0.0.251:5353 the game joins).
- *Host to game, UDP:* **works** (22:18, start of 22:16:19). One datagram `/avatar/parameters/EyeBig ,T` to `127.0.0.1:9010` changed
  the avatar's parameter, read back through OSCQuery (`/avatar/parameters/EyeBig` `VALUE` `[False]`, then `[True]` 0.6 s after,
  `[False]` again after `,F`). The game's logic runs on after its graphics go, so this holds then too. Not shown in a picture: the
  graphics had gone 1 s before `/input/LookRight` was sent (the two pictures around it differ by 0.85/255 on average, 0 % of
  pixels: a frozen frame). The socket is shared by two of the engine's processes (`fexdarwin`, both `UDP *:9010`).
- *Game to host* again in that start: 5,039 datagrams from 44 addresses in its first minute.

**(b) Windowed arguments.** VRChat's log listed all ten arguments in order (`Launching with args: 10`: the exe, Steam's `--no-vr`, then
ours). The engine made a window of `1280x720 px` (`wsd: client …: window 1 1280x720 px style 0xf`), which macOS lists as 640 x 392
points (content 640 x 360 at scale 2 under a 32-point title bar). `screencapture -l` gave 1280 x 784 pixels: 64 rows of title bar,
then 1280 x 720 of the game (a picture of the world while frames came; identical frames after the graphics went). The splash before it
is a 400 x 225 point window, and four 1470 x 33 windows stay off screen.

**(c) Hover and click.** `wsdctl <socket> hover 320 180` and `tap 53` (Escape) were taken by the window server
(`wsd: debug input kind 5 a 320 b 180 -> window 1: view 640x360 pt, frame shown 0x0 px, pointer scale 2.0000 x 2.0000`, so its
coordinates are content **points**, scaled by 2 to the game's pixels), without the window having the focus. Whether VRChat acted on
them is **not known**: in every start the graphics had gone first (`frame shown 0x0`; 22:17:19 and :20 again, 3 s after the drop),
and VRChat logs nothing for a key or a click. The click on a menu control and the resize were therefore **not done**: they need
frames for some seconds after a `tap 53` (Escape opens the menu), that is, the graphics fix above, or the loading screen before
the avatar loads (tried at 22:19: the experiment's own script took the 400 x 225 splash for the game's window and missed it). What Phase 2 needs from the engine either way: `wsdctl`'s `click X Y` and `hover` exist, but
not button down and up, right or middle buttons, signed relative motion, or an answer saying the event reached a shown frame; those
belong in `wsd`'s control socket (Orbiters-cc/voile-lkd, branch `orbiters`), shipped through the CLI's engine patch.

**(d) Stream camera decode.** **Not done**: it needs the camera opened through the menu (clicks, (c)) and frames shown for several
seconds, and no start kept its graphics that long (every start lost them within 6 s of the avatar loading). Not measured either (an assumption of the first write-up): whether the
window then shows only the desktop view with the camera's small viewfinder. VRChat's camera has a Stream mode meant to show the
camera's view in the desktop window; if it does under the engine, at the window's 1280 x 720, the strip could be read from a lossless
window capture (`screencapture -l` gives PNG) and that is what to try first once frames last. Otherwise the strip's pixels would be scaled and lost: an export of the stream camera's render
target from the engine (DXMT's present of that texture) is what Phase 3 would need.

## The protocol

Streamable HTTP on `127.0.0.1`, one POST endpoint answering JSON, revision `2026-07-28` (stateless, `server/discover`, the `Mcp-Method` and `Mcp-Name`
headers, `resultType`) and, for clients that start with `initialize`, `2025-11-25`, `2025-06-18` and `2025-03-26` (no session is minted; `GET` and
`DELETE` get 405). Hand-written on the standard library's sockets, as the tray service's other listeners: the official Rust SDK, rmcp, is
sound and Apache-2.0, but brings tokio, hyper and axum into a process that has none of them, for one route that answers JSON, and
the part that must be this service's own (the checks before anything else) is most of the route. No new crate came with this.

## The rules, and where they live

- **Only loopback, a token, and its own name.** `127.0.0.1` only. A random token per install, kept sealed (`vrchat-bridge.dat`: DPAPI on Windows, a key of the login keychain on a Mac). `Host` must be
  this listener's, against DNS rebinding; an `Origin` other than its own gets 403; `application/json` only; no CORS header ever. `orbiters-addon`'s `front_door/mod.rs`.
- **Nothing listens unless both allow.** `orbiters-bridge/src/keeper.rs`. It also stays closed when the person cannot be heard or the guard cannot start.
- **Only the game it started.** A VRChat the person started is theirs: not moved, not looked at, not closed. `tools.rs`, `ours`.
- **Only private instances of the signed-in account.** `go_to_world` takes a world id and a region, nothing that names an instance. The answer of VRChat's
  API is checked, and so is what the game's log says: `private_instance_of` accepts `~private(<me>)` only, not invite+, friends, friends+, group, public or
  anyone else's. Anywhere else, movement, input, pictures and screenshots are refused and the agent is told. A start that joins any other instance than the
  one made for it, and a VRChat that moves on from its private instance to one that is not its own private one, is closed by the bridge at once
  (`landed_elsewhere`, with the instance, its kind and how many people were there): it never stays. `tools.rs`, `follow_game`.
- **Keyboard and mouse only into the foreground game window.** Checked right before `SendInput`, and during a held key. Mouse positions must be inside the
  window. OSC needs no focus, and is the first choice. The bridge asks Windows to bring the game forward on arrival and through `focus_game`, only while the person is not paused-for (no
  input of theirs for 30 s): an unattended run cannot open the camera otherwise.
- **Screenshots are of that window only.** Windows Graphics Capture for that handle in a short-lived process (the service loads no GPU driver), `PrintWindow` for
  the same handle if that fails. Never the desktop.
- **Nothing types or speaks.** The inputs are an allow-list without `Y`, `V`, Enter, Backspace, the F keys, Ctrl, Alt, `/input/Voice` or `/chatbox/*`; its letters and digits (movement, `e`, `f`, `q`, `0` to `9`, `tab` for worlds' own screens) type only into a text field already open, and nothing on the list opens one. A click can reach anything on the game's
  menus, invites and avatars included: the guide and the tool's description forbid those, and nothing can enforce it. An avatar the person named goes through `wear_avatar`, never the menus.
- **The person always wins.** Any real key or mouse movement (Raw Input, whichever window has the focus, told from our own by having a device;
  `GetLastInputInfo` as a second opinion) pauses the agent and releases input; it goes on 30 s after the last of it. `Ctrl+Alt+F12` or Pause pause it until resumed. Stop
  turns the bridge off, ends what runs (a recording too), closes the port, and leaves the game as it is, no longer the bridge's. `orbiters-bridge/src/person.rs`.
- **Nothing stays down.** A press lives in one call, at most 10 s, and comes up at its end, when the client disconnects, the person takes over, the instance stops
  being private or the focus goes. A sweep brings up anything past its time. If the app itself dies, `--bridge-guard`, told what is down on its standard input,
  brings it up when that input ends. Nothing is pressed unless it runs and took the line that says so: one that ended has another in its place,
  told of all that is down then, and without one what is down comes up and presses answer `input_guard_gone`. `orbiters-bridge/src/input.rs`, `orbiters-bridge/src/guard.rs`.
- **Restraint with VRChat's API.** The session's own limiter (one request a second per family, 429 backoff across accounts), and at most one world every 30 s.
- **The GPU rules stand.** Reconstructions follow Settings' "Reconstruct while VRChat runs" as ever (the default, Graphics card, trains beside the game and gives way to its frames). Set to wait for VRChat, they do not slip into the moments the game is closed between two worlds.

What it uses: startup arguments, OSC, ordinary window input, window capture, the game's log, and VRChat's API with the session the app already holds.

## How it starts VRChat

`steam.exe -applaunch 438100 --no-vr -screen-fullscreen 0 -screen-width 1280 -screen-height 720 [--profile=N] vrchat://launch?ref=orbiters.cc&id=<world>:<instance>`, else, without Steam, VRChat's own
`launch.exe` (from the `vrchat://` link it registers) with the same arguments. Never `VRChat.exe` itself: that goes around the launcher Easy Anti-Cheat starts from. `-applaunch`
because, unlike a `steam://` link, it asks nothing. No `--osc`: VRChat's defaults are what the app's OSC finds through OSCQuery. In the main session changing worlds restarts the
game. A side session travels in its running game instead: the instance's `vrchat://launch` link written to VRChat's link pipe (`\\.\pipe\VRChatURLLaunchPipe`,
what `launch.exe` does for a running game), only when that session's VRChat is the pipe's server (`GetNamedPipeServerProcessId`; the first VRChat started
serves it), never to the person's. VRChat then shows the world's page with a Join button (measured 2026-11-13 in the sandbox), which the agent clicks.
Each start of VRChat makes Easy Anti-Cheat delete and install its driver service again (System log event 7045 about 40 times in two hours on the
2026-11-15 tour), and twice a long run of such starts ended with the driver service stuck "marked for deletion" until Windows restarted.

## Testing

Nothing here may touch the person playing on the computer. `orbiters-bridge/src/lab.rs` is a fake VRChat: a real window off every screen and never activated, found, captured and closed through the
real calls; a real UDP listener for OSC; a log in VRChat's format read back by the real `LogWatcher`; and a stand-in for `features/mine`, asked through the real `Api`. It records keyboard
and mouse input instead of sending it, and "having the foreground" is a switch for the same reason (off, the real check on the real window says no).

- `cargo test --manifest-path bridge/Cargo.toml`: the rules and the whole loop over the real transport (`bridge/e2e.rs`).
- `node bridge/scripts/bridge-lab.mjs <orbiters-bridge.exe> <folder with @modelcontextprotocol/sdk>`: the same from MCP's official client against `--bridge-lab`, including killing the
  process mid-walk and hearing the guard release it.

## Running it live

For an agent that has to look at the real game (its brief must allow it). VRChat's folder lock first, as the shared rules say: `mkdir C:/Users/Enzo/.orbiters-build/sota/bench/vrchat.lock`, name and time in `info`, `rm -rf` it at the end. If `tasklist` shows VRChat and you hold no lock, it is Enzo's: wait.

```bash
# 1. Your build as the tray service, beside the install's helpers. Same settings, same account, same port and token.
R=C:/Users/Enzo/.orbiters-build/sota/bridge-live-run; I="C:/Users/Enzo/AppData/Local/Programs/Orbiters - N4N0"
mkdir -p $R; for f in "$I"/*; do b=$(basename "$f"); [ "$b" = install.json ] || cp -n "$f" $R/; done
cp C:/Users/Enzo/.orbiters-build/sota/target-desktop/release/orbiters-desktop.exe $R/   # after deskcargo.sh build --release
"$I/orbiters-desktop.exe" --quit                # a clean stop of Enzo's service: only one instance runs
(cd $R && nohup ./orbiters-desktop.exe --hidden > service.log 2>&1 &)   # this folder: Windows' firewall already allows the program at this path

# 2. Drive it. By hand, over the real transport; the token is read from the app's file and never printed:
python scripts/bridge-live.py get_state
python scripts/bridge-live.py find_worlds '{"source":"trending"}'
python scripts/bridge-live.py go_to_world '{"world_id":"wrld_..."}'     # arrives when the world has loaded: 33 s from the cache
python scripts/bridge-live.py screenshot '{}' shot.jpg                  # LOOK at it, every time
python scripts/bridge-live.py press '{"input":"esc"}'
python scripts/bridge-live.py mouse '{"action":"click","x":640,"y":620}'
python scripts/bridge-live.py close_vrchat
#    Or as an agent would: Settings' row adds it for every new session.
claude -p "Use the orbiters-vrchat MCP server. Read bridge://guide. ..." --allowedTools "mcp__orbiters-vrchat" --model sonnet

# 3. Put it back.
$R/orbiters-desktop.exe --quit
"$I/orbiters-desktop.exe" --hidden &    # and without --hidden if the window was open
rm -rf C:/Users/Enzo/.orbiters-build/sota/bench/vrchat.lock
tasklist | grep -iE 'vrchat|orbiters'   # nothing of yours left
```

Keep the service in that folder, and **do not run it with `ORBITERS_NO_NETWORK_LISTENING`:** that switch is for test programs, and it turns off the mDNS that finds VRChat's OSCQuery. Tried on 2026-11-06: `osc_answers` false, camera and capture kit unknown, so no picture. A program at a new path makes Windows' firewall ask, in a prompt that takes the foreground from the game until a person answers it (`focus_game` then says Windows refused). A build that needs this checks with the `screenshot`'s `foreground`, and `Get-NetFirewallApplicationFilter` lists the rules.

The agents have no tool that changes avatars, on purpose. `get_state` says `avatar.capture_kit`; a test with an avatar that has no kit needs the person to change it, or their word that the test side may, over VRChat's `/avatar/change`, and put it back.

`cargo test replay_a_session -- --ignored --nocapture` (`SESSION`, `AT`, `HIPS`, `EYE`) prints what a real session's depth frames said along a line, frame by frame: how to ask why a flight went somewhere.

A screenshot takes 0.3 to 0.5 s with the game at 60 to 80 frames a second, so it is fine to look often. For an overlay or a menu of the app's own in VRChat: a picture shows the game's window only, and what a desktop VRChat draws. Anything of yours that injects input or moves the mouse counts as the person and pauses the agent for 30 s. **Look before every click:** see the shop below.

## What the real game showed (2026-11-06, Windows, VRChat in desktop mode, Easy Anti-Cheat running)

- **Steam passes everything.** `steam.exe -applaunch 438100` gives the game `--no-vr -screen-fullscreen 0 -screen-width 1280 -screen-height 720` and the `vrchat://launch` link, and asks nothing. Enzo's own launch option comes after them. A window of exactly 1280 × 720 client pixels, into the private instance, not Home.
- **`POST /instances`** answers as the specification says: `~private(<me>)~region(eu)`, and the log's join matches. 15 s from start to `Joining`, 33 s to a loaded world in the cache.
- **Foreground:** yes on arrival, each time.
- **`WM_CLOSE`:** 3.2 to 3.6 s, asks nothing. Easy Anti-Cheat's service stays a moment.
- **Screenshots:** Windows Graphics Capture works on the game, 0.3 to 0.5 s each, and shows the present. No yellow border in the picture.
- **`SendInput` works:** Esc by scan code, pointer exact to the pixel. **Menu clicks need the pointer to rest first:** a press 80 ms after arriving was usually ignored, one after about 500 ms held each time, so `click` rests that long.
- **Windows reports our own input without a device** (`hDevice` null), as assumed, but the person's listener woke on it before the sender had said it was ours: every click paused the agent for 30 s. It says so before sending now.
- **Walking over OSC works without the focus, only with no menu and no camera open:** `speed_seen` 2.0 m/s, about 4 m in 2 s. With the camera or a menu open `/input/*` and the keyboard do nothing at all (`speed_seen` 0). So: walk first, open the camera last. Esc closes the camera too.
- **Turning:** about 165°/s by holding `LookRight`, not 90.
- **The camera opens in desktop mode:** Esc, the camera icon in the menu's bottom row, Stream Camera. The panel stays on the screen.
- **The flight flies in desktop mode:** VRChat takes `/usercamera/Pose` at 90 Hz, its viewfinder went with it, Spout streamed at 41 frames a second (`VRCSender1`, 1920 × 1080) and the app turned Spout on and off by itself.
- **The menu has a shop.** A banner on the first page opens a page with a Purchase button, and a click that landed on the wrong page went there. No purchase happened, and Esc closed it. Nothing but the agent's own looking can guard this: the guide and the tool's description say so.

**With a kit avatar on** (three more runs that day, from `claude -p`; Toolkit 0.4.11, so no hide layer):

- **The whole loop works:** a trending world, a private instance, 8 s of World picture, 1,104 frames, 561 keyframes (75 colour, 486 rig faces), 97 depth frames, and 852,000 splats in 37 s beside the game at 38.3 dB on views it never saw, in "everyone is asleep except you". Turned views hold up. The recording takes about 9 s.
- **Software removal works** on the real avatar: 15 % of the pixels of 246 of 561 views left out, 16 Gaussians left in the volume. Small dark marks stay on the floor at the feet.
- **The person's items are in the picture.** VRChat's items follow their owner (`[VRCItems] Item prop_… spawned by usr_…`): Enzo's Ghost Companion floated 0.7 m from the hips. What floats free inside the wearer's envelope now goes with them (`orbiters_reconstruct::wearer`). One following further away than that stays.
- **Closed doors and glass can write no depth,** so depth reads sky through them. A flight left the building through one, 7 m away, and the frames trained the city and a blue-lit door into the corridor. Sky now vouches only up to the surfaces around it. That fix is proved by replaying that flight's depth and by a later run elsewhere that stayed inside, not by flying at that door again.
- **A wearer in the depth closed a corridor behind the camera.** One who leaves the picture afterwards is no obstacle now, and the camera may pass through them: such a view has no pixel left, and is not held out, as it once ended the whole reconstruction.
- **In a narrow place** the rings find no way (`no ring 0 m up: depth shows no way`), and the flight spends its time on hops.
- **Reconstructions run beside the game with the default setting,** at low priority, and may be done before the game closes. One that fails says `failed` and why in `get_state`.
- **The person's own input pauses a running game's agent:** seen once, and it went on 30 s later. The hotkey and Stop have not been tried on the real game.

## Trying it on the real game

With VRChat closed, signed in to VRChat in Settings, an avatar with the capture kit on, turn the bridge on in Settings, press Add to Claude Code, start a new Claude Code session and paste:

> Use the orbiters-vrchat MCP server. Read bridge://guide. Then go to two worlds of your choice from my favorites, take one 4 second 3D picture in each, close VRChat, wait for the
> reconstructions, and tell me what happened at each step, including what you had to try twice.

What should happen: VRChat opens in a window at 1280 × 720, in a private instance (the instance's name shows `~private(` in Settings' log and in `get_state`). The agent walks somewhere, opens the camera through Esc and the menu, the camera flies, and N4N0 records. The game restarts into the second world. At the end it closes, and the reconstructions finish (with "After VRChat" in Settings, they start then).

What to look at: did it stay out of your way until you touched something? Touch the mouse: it should pause at once, and go on 30 s later. Press `Ctrl+Alt+F12`: paused until pressed again. Press Stop: the
avatar stops at once and the port closes. If a step fails, the agent's text and Settings' Recent actions say which: send those.
