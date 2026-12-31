# egui-wgpu 0.37.0, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the egui authors: https://github.com/emilk/egui), with four changes. The first,
in `src/lib.rs` (`RenderState::create`), marked "Orbiters - N4N0":

- `RenderState::available_adapters` keeps only the adapter in use. Upstream keeps every adapter it enumerated for the
  window's whole life, and with DX12 each one holds a D3D12 device on its GPU (wgpu-hal's `Adapter` owns one): the window
  held an idle device on every GPU of the computer. Measured on the RTX 4080 + UHD 770 here (batch 1130 stream O,
  `C:\Users\Enzo\.orbiters-build\night-1119\batch-1130\O.md`): an idle D3D12 device costs about 7 MB of private working
  set and 30 MB of commit on the integrated GPU, 18 MB and 65 MB plus graphics memory on the graphics card.
  Orbiters reads whether the computer has both kinds of GPU from its own adapter selector instead
  (`crates/orbiters-desktop/src/gpu.rs`). The other adapters are let go on a thread of their own: ending a D3D12 device
  inside `RenderState::create` added about 30 ms to the window's start. That thread holds them until the first frame was presented, or a
  frame was skipped as the window cannot be seen (`RenderState::started`, called in `src/winit.rs`), and 60 s at most: six computers' windows stood still between `device` and `renderer`
  (production 60151), which is when it ran before. That it was the cause is a guess.

A second change, in `src/renderer.rs` (`Renderer::update_buffers`), also marked "Orbiters - N4N0" (batch 1209):

- When `queue.write_buffer_with` gives no staging buffer for the indices or the vertices (wgpu does so on a lost
  device), upstream panics ("Failed to create staging buffer for index data"); here the slices are laid out as
  always, nothing is copied, and `Renderer::staging_failed` says so. Field report: the window crashed after
  DXGI_ERROR_DEVICE_REMOVED; the window now starts again on its page instead (`crates/orbiters-desktop/src/gpu.rs`,
  `Loss`).

A third change, in `src/lib.rs` (`WgpuConfiguration::should_present`) and `src/winit.rs` (`Painter::paint_and_update_textures`), also marked "Orbiters - N4N0" (batch 1210):

- An optional `should_present` predicate checked before draining texture deltas, acquiring a swap chain texture, or
  calling `Present` (skipped when a screenshot capture is requested). On Windows, `winit` never emits
  `WindowEvent::Occluded`, so this lets the desktop window (`crates/orbiters-desktop/src/win_cover.rs`) avoid presenting
  while fully occluded or minimized without losing pending texture updates.

A fourth change, in `src/lib.rs` (`WgpuConfiguration::on_device_created`, `WgpuError::RendererInitError`, and `RenderState::create`), also marked "Orbiters - N4N0" (N21):

- Invokes `on_device_created(&device)` immediately after `request_device` (before `Renderer::new` and surface configuration)
  so the window installs its uncaptured error handler before pipeline creation, and wraps `Renderer::new` in `OutOfMemory`,
  `Internal`, and `Validation` error scopes so DX12 `E_OUTOFMEMORY` / shader translation failures return
  `Err(WgpuError::RendererInitError(_))` instead of panicking the main thread.

A seventh change, in `src/renderer.rs` (`buffer_init`, `Renderer::new`) and `src/lib.rs` (`RenderState::create`), also marked
"Orbiters - N4N0" (batch 1238):

- `wgpu::util`'s `create_buffer_init` panics on a lost device ("Failed to get mapped range for buffer created with
  mapped_at_creation"): the window closed whenever something was first drawn between the driver's reset and the window's own
  start again (production 57358, 57376). `buffer_init` gives a buffer with nothing in it then; the app's drawing uses it too.

An eighth change, in `src/renderer.rs` (`pipeline`, `Renderer::new`, `Renderer::update_buffers`, `Renderer::render`) with `src/mono.rs` and
`src/mono.wgsl` (ours), also marked "Orbiters - N4N0" (batch 1247):

- Pictures can be drawn in one colour (the window's retro theme): every textured mesh but the letters' atlas and the textures named
  goes through a second pipeline, made when that is first asked for and dropped when it no longer is. `egui.wgsl` and what is drawn
  without it are as upstream has them.
  It is made under error scopes: where the GPU refuses it (no memory), pictures keep their colours and it is asked for again after a
  pause that grows (not where memory was not the reason), instead of the window losing every frame it is in.

A ninth change, in `src/winit.rs` (`configure_surface`, `recreate_surface`, `Painter::paint_and_update_textures`), also marked "Orbiters -
N4N0" (batch 1263):

- A surface the system refuses to configure (production 59375, 59441: no memory for its pictures) is made anew after 50 ms, then up to
  a second apart. Upstream goes on asking the refused one for a picture: an error each frame, with the window standing still until it is
  resized. Tried with a wgpu-hal that refuses on purpose, at the start and at a resize: it comes back; upstream does not at a resize.

  (Batch 1305: `on_stage` is told `refused` at every further refusal of the window's surface.)

A tenth change, in `src/winit.rs` (`Painter::paint_and_update_textures`), also marked "Orbiters - N4N0" (batch 1277):

- `on_stage` is told `shown` after every frame handed to the screen: a window asked for says by it whether it is really there
  (`crates/orbiters-desktop/src/window_up.rs`).

To update egui: take the new version's crate from the registry, apply the same changes, and keep this file.

A sixth change, in `src/renderer.rs` (`Texture::native`, `native_options`), also marked "Orbiters - N4N0" (batch 1234):

- A texture registered with `register_native_texture` keeps its view and its filters, so that the blur under a page's head, which
  draws the page's shapes a second time with a renderer of its own, can draw it too. Upstream keeps only the bind group, which
  belongs to the first renderer: the blur left those pictures out and showed what is under them.

A fifth change, in `src/lib.rs` (`WgpuConfiguration::on_stage`, `RenderState::create`) and `src/winit.rs` (`Painter::new`, `Painter::set_window`,
`Painter::add_surface`, `Painter::paint_and_update_textures`), also marked "Orbiters - N4N0" (batch 1230):

- An optional `on_stage` callback told each stage of the window's GPU start as it is reached (`painter`: the window exists and nothing
  of the GPU does, where the app shows the window's ground, batch 1236; `instance`, `window`, `surface made`,
  `adapters`, `device`, `renderer`, `surface`, and `presented` once, after the first frame's `Present`), for the app's start trace
  (`crates/orbiters-core/src/start_trace.rs`).
