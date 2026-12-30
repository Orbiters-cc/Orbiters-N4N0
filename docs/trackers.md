# Body trackers

Two crates, not used by the app yet. `orbiters-trackers` is pure: the model, the synced records, what the game gets. `orbiters-slimevr` runs
SlimeVR's server (`MADE_FOR`, v22.0.0-rc.7) without a window and turns what it says into that model. Another kind (base stations on a Mac)
gets a crate of its own beside it.

## Synced records

Items of kind `trackers` in the member's sync (`orbiters-sync`, rule Register: the order is the server's, written with `put_if`). The body of
each, version `v` = 1; all but `v`, `serial` and `source` may be missing, which means "as the program has it".

| Item (`source`) | Field | Is |
|---|---|---|
| `tracker:<serial>` | `serial` | SlimeVR: `udp:<address>:<sensor>` or `hid:<address>`; a base station tracker: its own |
| | `source` | `slime`, `base_stations`, `steam_vr`, `other_computer` |
| | `part` | where it is worn: a name of `Part` (`hip`, `left_upper_leg`, `left_foot`...); missing: nowhere yet |
| | `name` | the person's own name for it |
| | `accepted` | `true`: theirs, answered on each of their computers |
| | `mounting` | `turn` [x, y, z, w] chosen by hand; `by_hand`: it holds whatever a reset finds; `found` [x, y, z, w] by the last mounting reset |
| | `compass` | whether it uses its magnetometer |
| `body` | `eyes` | metres from the floor to the eyes |
| | `bones` | metres by SlimeVR's names in small letters: `neck`, `upper_leg`, `foot_shift`... |
| `choices` | `automatic` | the computer that plays in VR takes the trackers by itself |
| | `taps`, `stay_aligned` | on or off |
| | `smoothing`, `prediction` | 0 to 1 |
| each | `changed` | ms by that computer's clock: to be shown, never compared |

- Change one only with `record::change(stored, fresh, |r| ...)`: it keeps every field it does not know, also inside `mounting`, and refuses a
  record whose `v` is higher. Adding a field does not raise `v`; giving one another meaning does. `record::read` still uses such a record,
  without its `mounting` and `bones`: with another meaning those would put a leg wrong.
- A tracker taken away is the sync's own `deleted`; pass its serial to `folder::put` as `gone`.
- Never in one: a position, a movement, a port, an address on the network, a network's name or password, where the game listens.

## Using them

1. Before the game starts, `game::choose` picks the way in. For `OpenVr`, make `block::Block` in the overlay's memory **before** its `magic`.
2. `folder::put` what the sync has, then `Server::start`, then `Server::connect` once. Any `Ended` or `runs()` false: stop it, start another.
3. The engine's poses go into `Link::place`; each `Event::Body` goes through `game::out` into the block, or as one OSC bundle.
4. `Server::stop`, then `folder::take` with the records of step 2: what differs from them goes to the sync. Nothing of them is ever missing in
   what comes back: a tracker is only taken away by the person, in N4N0. A file that was cut off says nothing, and `put` begins it anew.

`NoStart::AlreadyOpen`: the person's own SlimeVR runs. Its messages carry no version, so nothing is said to it.

The server has no message to save or to end. It writes a change down within two seconds, as a whole file that is then put in place, so
`stop` waits that long after the last change; on Windows, where it is ended at once, that is all it needs.

It starts no program of its own when it starts (read in its source and its jar, v22.0.0-rc.7), so the moment between its start and the
Windows job that holds it loses none. Later it would start one for a driver that calls itself `SteamVR`, and SteamVR itself when asked to switch
its driver on: we do neither.

## Checks

- `cargo test -p orbiters-trackers -p orbiters-slimevr`: quick, nothing is needed.
- `tests/real_server.rs` (macOS, ignored): the real server with a made-up person, in a cage on 127.0.0.1. Each new version has to pass it.
- `tests/engine.rs` (macOS, ignored): the block through the engine's own code.
