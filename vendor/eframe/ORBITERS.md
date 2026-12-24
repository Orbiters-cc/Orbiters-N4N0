# eframe 0.37.0, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the egui authors: https://github.com/emilk/egui), with one change, in
`src/native/wgpu_integration.rs` (`WgpuWinitApp::init_run_state`), marked "Orbiters - N4N0" (batch 1236):

- egui-winit's input state and its AccessKit adapter are made before the painter instead of after it. The app shows its window on its
  plain ground at the painter's first stage (`vendor/egui-wgpu/ORBITERS.md`, `on_stage`: `painter`), before the graphics driver starts,
  and AccessKit's adapter has to be made before its window is first shown (it panics otherwise). The largest texture side, which only the
  GPU says, is given to the input state once the painter has it.

To update egui: take the new version's crate from the registry, apply the same change, and keep this file.
