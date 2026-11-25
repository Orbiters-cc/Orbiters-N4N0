# Notes for agents: the bridge on a Mac

Moved from the public AGENTS.md as it was (2026-11-25); `bridge/…rs` is `orbiters-bridge/src/…rs` here, `addon/shown.rs` is `orbiters-addon`'s.

- **The VRChat bridge on a Mac observes and travels only** (`bridge/docs/vrchat-bridge.md`, "On a Mac"). What a computer's bridge can
  do is `orbiters-bridge/src/caps.rs` (its data: `addon/shown.rs`), never `cfg` in shared logic: Windows has every capability (keep it so: its tools, guide and tests are
  unchanged), and a Mac's tool list, guide, prompt and Settings come from its set. A tool it lacks is refused there before any side
  effect. The Mac's game is `orbiters-bridge/src/real_mac.rs`: only its own launch (launch id, Game session UUID, launcher birth, the log
  whose `Arg:` lines name its link) is ever read, looked at or closed; Home's VRChat is the person's. It starts through the start
  Home's Play shares (`obelisk_cli::Play`: one at a time, reserved by the bridge before it makes an instance, none within 80 s
  of an early end, by this run's exit, a deadline on the boot clock (`kern.bootsessionuuid`) and the engine's records; a record
  that cannot be read holds starts 80 s from first sight, then is history, except the current session's, which Home names with a
  **Set aside** button: never a lock for ever, never "nothing"; one slot for the computer, a lock beside the gate's file, held from
  before the gate is read again and the start decided until how its game ended is known and kept, also against this very N4N0, and
  while the wait after an early end cannot be written, until that wait is over; the lock's own file says a start from before it is
  made, so that an N4N0 that dies leaves it as an early end to whoever takes the slot next), only with obelisk-cli 0.1.14 or later (the record's `shown` frames
  are its renderer evidence, `--no-saved-arguments` what every start is made with, and before 0.1.14 VRChat could crash under heavy loading,
  `docs/mac-performance.md`; Home's Play holds to the same `obelisk::LEAST`), arrives only once the local player is in its own destination in its own held log, closes with
  `steam quit --session` and never `--force`. A stall, a quit that does not finish or a lost renderer of any session the engine
  runs is captured once (`controller/incident.rs`, `<logs>/incidents/`, Settings' Log says where): look there before guessing. VRChat's freeze about 5 s after the
  avatar loaded was Neptune's render server refusing an upload over 64 MiB: fixed in Orbiters-cc/neptune (branch `orbiters`) and
  shipped by obelisk-cli 0.1.4's engine patch (the fork's `docs/CLI.md`, Graphics); `renderer_lost`/`start_crashed` still report
  any other loss. Screenshots need macOS's Screen Recording for the tray service,
  which only the person can allow. A real game on this Mac: at most a few starts, never one within 80 s of an early quit, close it
  when done (`obelisk-cli steam quit 438100 --wait 60`), and know each start signs the owner's Steam in here and out on his PC.

