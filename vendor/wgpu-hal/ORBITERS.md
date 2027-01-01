# wgpu-hal 30.0.1, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the wgpu authors: https://github.com/gfx-rs/wgpu), with additions
for the window's start (batch 1230) and one for Linux (batch 1237), in `src/dx12/orbiters.rs` and three places marked "Orbiters - N4N0":
`src/dx12/mod.rs` (the module), `src/dx12/instance.rs` (`enumerate_adapters`) and `src/dx12/shader_compilation.rs`
(`compile_fxc`). Nothing changes for a process that asks for neither.

- `dx12::expose_only_once(filter)`: the next listing of DX12 adapters exposes only those the filter keeps (all of them
  when it keeps none). Exposing an adapter makes a D3D12 device on its GPU to read what it can do: the window, which draws
  on one GPU, made one on each of the computer's three adapters (graphics card, integrated GPU, WARP) at every start
  (`crates/orbiters-desktop/src/gpu.rs` says which it keeps, from what it saw at an earlier start).
- `dx12::next_queue_first()` (batch 1291, one place in `src/dx12/adapter.rs`): the next device the calling thread opens has a command queue of
  high priority. The avatar worn in the headset has one: its pictures waited behind every other program's on the graphics card.
- `dx12::keep_compiled_shaders(dir)`: what FXC compiles is kept in `dir` (one DXBC file per shader, the 256 used last) and
  read back when the same HLSL is compiled again with the same entry point, target and flags. Only a whole container is
  read back (its magic and its size); a missing or damaged file is compiled again. The window's start compiled the same
  dozen shaders at every start (egui's own and the interface's glow, blur, backdrop and backgrounds): measured 200 ms of
  a 560 ms start on this computer (`scripts/start-bench.py`).
  A file that is not read within half a second (an antivirus looks at it) is compiled again, and the folder is left alone until it
  answers (batch 1323): one file held kept the window from opening.

- `dx12::make_device_early(filter)` / `dx12::let_go_early_device()` (batch 1230 round 2): the D3D12 device of the first
  hardware adapter the filter keeps, made on a thread of its own and held until let go. D3D12 keeps one device per adapter
  in a process and gives it again to whoever asks while it lives (`D3D12CreateDevice`, the legacy path wgpu takes): the
  window starts it as its process starts, and its instance's listing then finds it made, ~100 ms earlier than it would
  have made it. Only for an instance without the debug layer (enabled after a device is made, it removes it).
  `instance.rs`'s filter and this share `orbiters::describe`.

- `dx12::leave_room_behind()` (batch 1260, one line in `src/dx12/dcomp.rs`): the window's pictures go to the upper of the two trees
  DirectComposition has for a window (`CreateTargetForHwnd`'s `topmost`), so that the process can have one of its own under them: what is
  behind a see-through window (`crates/orbiters-desktop/src/see_through/behind.rs`).

- `src/dx12/mod.rs` (`Surface::configure`), marked "Orbiters - N4N0" (batch 1305): where the swap chain of a window's composition is refused, and not
  for want of memory, the window's own (`CreateSwapChainForHwnd`, opaque) is tried at once. Production 60098 to 60104: a null swap chain with
  S_OK, and codes that are no codes, at every try for 90 s: a program that hooks DXGI. A refusal for want of memory is told with its code
  (`orbiters::refused`), so that the app's log knows it for what it is.
- `dx12::compiled_anew()` (batch 1305): how many shaders this process compiled that `keep_compiled_shaders` had not kept.

- `src/auxil/dxgi/result.rs` and `src/dx12/mod.rs` (`get_timestamp_period`), marked "Orbiters - N4N0" (batch 1325): `DEVICE_HUNG` and
  `DRIVER_INTERNAL_ERROR` are a lost device too, and the clock of a card lost while its device is made is no panic.

- `src/dx12/mod.rs` (`DynLib::new`), marked "Orbiters" (batch 1329): `dxgi.dll`, `d3d12.dll` and the others asked for by name are Windows' own, not
  files of those names beside the program.

- `src/vulkan` (Linux on a Raspberry Pi 4): `Workarounds::ONE_COMMAND_BUFFER_PER_SUBMISSION`, set for Broadcom's GPUs alone. Mesa's driver
  (V3DV 24.2.8, seen 2026-12-25) drew before what an earlier command buffer of the same submission had copied was there: triangles
  from old vertices, letters missing, kept on screen by whatever was drawn once. `Queue::submit` gives each command buffer a submission of
  its own there, ordered by the semaphores it already had. Nothing changes for any other GPU.

To update wgpu: take the new version's crate from the registry, apply the same changes, and keep this file.
