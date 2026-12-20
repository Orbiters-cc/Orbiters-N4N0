# wgpu-hal 30.0.1, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the wgpu authors: https://github.com/gfx-rs/wgpu), with one
addition for the window's start (batch 1230), in `src/dx12/orbiters.rs` and three places marked "Orbiters - N4N0":
`src/dx12/mod.rs` (the module), `src/dx12/instance.rs` (`enumerate_adapters`) and `src/dx12/shader_compilation.rs`
(`compile_fxc`). Nothing changes for a process that asks for neither.

- `dx12::expose_only_once(filter)`: the next listing of DX12 adapters exposes only those the filter keeps (all of them
  when it keeps none). Exposing an adapter makes a D3D12 device on its GPU to read what it can do: the window, which draws
  on one GPU, made one on each of the computer's three adapters (graphics card, integrated GPU, WARP) at every start
  (`crates/orbiters-desktop/src/gpu.rs` says which it keeps, from what it saw at an earlier start).
- `dx12::keep_compiled_shaders(dir)`: what FXC compiles is kept in `dir` (one DXBC file per shader, the 256 used last) and
  read back when the same HLSL is compiled again with the same entry point, target and flags. Only a whole container is
  read back (its magic and its size); a missing or damaged file is compiled again. The window's start compiled the same
  dozen shaders at every start (egui's own and the interface's glow, blur, backdrop and backgrounds): measured 200 ms of
  a 560 ms start on this computer (`scripts/start-bench.py`).

To update wgpu: take the new version's crate from the registry, apply the same changes, and keep this file.
