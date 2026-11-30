# egui-wgpu 0.37.0, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the egui authors: https://github.com/emilk/egui), with one change,
in `src/lib.rs` (`RenderState::create`), marked "Orbiters - N4N0":

- `RenderState::available_adapters` keeps only the adapter in use. Upstream keeps every adapter it enumerated for the
  window's whole life, and with DX12 each one holds a D3D12 device on its GPU (wgpu-hal's `Adapter` owns one): the window
  held an idle device on every GPU of the computer. Measured on the RTX 4080 + UHD 770 here (batch 1130 stream O,
  `C:\Users\Enzo\.orbiters-build\night-1119\batch-1130\O.md`): an idle D3D12 device costs about 7 MB of private working
  set and 30 MB of commit on the integrated GPU, 18 MB and 65 MB plus graphics memory on the graphics card.
  Orbiters reads whether the computer has both kinds of GPU from its own adapter selector instead
  (`crates/orbiters-desktop/src/gpu.rs`). The other adapters are let go on a thread of their own: ending a D3D12 device
  inside `RenderState::create` added about 30 ms to the window's start.

To update egui: take the new version's crate from the registry, apply the same change, and keep this file.
