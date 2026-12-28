# eframe 0.37.0, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the egui authors: https://github.com/emilk/egui), with two changes, in
`src/native/wgpu_integration.rs`, marked "Orbiters - N4N0":

- `init_run_state` (batch 1236): egui-winit's input state and its AccessKit adapter are made before the painter instead of after it. The app shows its window on its
  plain ground at the painter's first stage (`vendor/egui-wgpu/ORBITERS.md`, `on_stage`: `painter`), before the graphics driver starts,
  and AccessKit's adapter has to be made before its window is first shown (it panics otherwise). The largest texture side, which only the
  GPU says, is given to the input state once the painter has it.
- `create_window` (batch 1260): on Windows, a transparent window is made with `WS_EX_NOREDIRECTIONBITMAP`. The surface Windows keeps for GDI is
  white and lies under the window's pictures: with it, a see-through window shows that instead of the desktop
  (`crates/orbiters-desktop/src/see_through/behind.rs`).

To update egui: take the new version's crate from the registry, apply the same changes, and keep this file.
