# wgpu-core 30.0.1, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the wgpu authors: https://github.com/gfx-rs/wgpu), with one change, marked
"Orbiters - N4N0" (batch 1325): a graphics card that is lost is an error, never a panic. 30.0.2 and upstream's trunk of 2027-01-01 still have the first of these.

- `src/device/queue.rs` (`PendingWrites::activate`, and everything that calls it, in `src/resource.rs` too): what is written to a texture or a
  buffer goes into a list of commands that is begun when the first write needs one. Upstream unwraps that. A card the driver suspended, reset or
  took away refuses it, and it is often the first thing asked of the card since: no check before it can know. The window ended there (production,
  2027-01-01: "Create command list failed", then a panic at `queue.rs:503`). Now the device is lost there as it is anywhere else: whoever
  watches it is told, and the write is an error.
- `src/device/queue.rs` (`PendingWrites::pre_submit`): a list that could not be ended is not written into any more.
- `src/device/queue.rs` (`Drop for Queue`): an idle wait that fails is a lost device, whatever the code.
- `src/device/life.rs` (`WaitIdleError::to_poll_error`): a wait on a device lost meanwhile ends as one that timed out. `wgpu` panics where this has no
  word for it ("Error in Device::poll").

What watches for the loss, and makes the window and the headset's pictures anew: `crates/orbiters-desktop/src/gpu.rs` (`Loss`) and
`crates/orbiters-desktop/src/overlay/worn/card.rs`. The test that takes a device away: `gpu.rs`, `a_card_taken_away_ends_nothing`.

To update wgpu: take the new version's crate from the registry, apply the same changes, and keep this file.
