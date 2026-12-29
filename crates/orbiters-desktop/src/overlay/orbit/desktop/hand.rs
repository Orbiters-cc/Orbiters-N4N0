//! The hand player's video over the avatar's own screen, in VRChat's window on the desktop (batch 1292). The screen shows its owner a card; where its
//! marks are in the window's picture, the video of Orbiters' window is laid ([`super::super::desk_shared::hand`]). VRChat's window alone is captured, so
//! the card stays readable under the video. The mouse goes through it all.

use super::super::dcomp::{DCompDevice, DCompWindow};
use super::super::desk_shared::hand::{Card, Follow, Screen, Target};
use super::{hand_dxbc, Gpu};
use crate::hand_player::light::Lighting;
use crate::hand_player::picture_pipe::{Picture, Reader};
use egui::Vec2;
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};

// --------------------------------------------------------------------------------------------- where the card is

/// Reads the card's surroundings back from the graphics card, the window's picture first made smaller there: at least this many rows of it stay,
/// which is enough for marks of a card a third of the window wide.
const ROWS: u32 = 500;
/// Not found for longer than [`SEARCH_FAST`], the whole window is looked at this often only.
const SEARCH_EVERY: Duration = Duration::from_millis(100);
const SEARCH_FAST: Duration = Duration::from_secs(1);

/// Finds the card in the window's pictures, one after another, on the thread that looks at them.
#[derive(Default)]
pub(super) struct Eye {
    follow: Follow,
    small: Option<Small>,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    looked: Option<Instant>,
    seen: Option<Instant>,
}

/// The window's picture and its halves, on the graphics card.
struct Small {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    client: [u32; 2],
    level: u32,
}

/// How many times a picture of `rows` is halved.
fn halvings(rows: u32) -> u32 {
    (0..4).take_while(|n| rows >> (n + 1) >= ROWS).count() as u32
}

impl Small {
    fn new(device: &ID3D11Device, client: [u32; 2]) -> Option<Self> {
        let level = halvings(client[1]);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: client[0],
            Height: client[1],
            MipLevels: level + 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        };
        let (mut texture, mut view) = (None, None);
        // SAFETY: a valid description and out parameters.
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut texture)).ok()?;
            device.CreateShaderResourceView(texture.as_ref()?, None, Some(&mut view)).ok()?;
        }
        Some(Self { texture: texture?, view: view?, client, level })
    }

    fn size(&self) -> [usize; 2] {
        self.client.map(|v| (v >> self.level).max(1) as usize)
    }
}

impl Eye {
    /// The card in this picture of the window, whose client area is `at` (left, top, right, bottom) of `frame`.
    pub(super) fn look(&mut self, gpu: (&ID3D11Device, &ID3D11DeviceContext), frame: &ID3D11Texture2D, at: [u32; 4], target: Target) -> Option<Card> {
        let now = Instant::now();
        let lately = |t: Option<Instant>, within| t.is_some_and(|t| now.duration_since(t) < within);
        if !self.follow.found() && !lately(self.seen, SEARCH_FAST) && lately(self.looked, SEARCH_EVERY) {
            return None;
        }
        self.looked = Some(now);
        let (device, context) = gpu;
        let client = [at[2] - at[0], at[3] - at[1]];
        if self.small.as_ref().is_none_or(|s| s.client != client) {
            self.small = Small::new(device, client);
        }
        let small = self.small.as_ref()?;
        let size = small.size();
        let part = self.follow.part(target, size);
        let [x, y, w, h] = part.map(|v| v as u32);
        if self.staging.as_ref().is_none_or(|(_, sw, sh)| *sw < w || *sh < h) {
            // (larger than asked: the card's surroundings change size a little at every step)
            self.staging = staging(device, w.next_multiple_of(128), h.next_multiple_of(128)).map(|t| (t, w.next_multiple_of(128), h.next_multiple_of(128)));
        }
        let (staging, ..) = self.staging.as_ref()?;
        // SAFETY: textures of one device and one format; the boxes are inside them: `at` was checked against the frame, the part against the small picture.
        unsafe {
            let whole = D3D11_BOX { left: at[0], top: at[1], front: 0, right: at[2], bottom: at[3], back: 1 };
            context.CopySubresourceRegion(&small.texture, 0, 0, 0, 0, frame, 0, Some(&whole));
            if small.level > 0 {
                context.GenerateMips(&small.view);
            }
            let some = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
            context.CopySubresourceRegion(staging, 0, 0, 0, 0, &small.texture, small.level, Some(&some));
            context.Flush();
        }
        let mapped = super::capture::map_staging_read(context, staging)?;
        // SAFETY: mapped for reading, `h` rows of at least `w` pixels, until it is unmapped below.
        let card = unsafe {
            let stride = mapped.RowPitch as usize;
            let bytes = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), stride * (h as usize - 1) + w as usize * 4);
            let card = self.follow.read(target, size, part, bytes, stride);
            context.Unmap(staging, 0);
            card
        };
        if card.is_some() {
            self.seen = Some(now);
        }
        card
    }

    /// The last picture looked at, all of it, small and grey (the recorder's).
    pub(super) fn whole(&self, (device, context): (&ID3D11Device, &ID3D11DeviceContext)) -> Option<crate::hand_player::quad5::Luma> {
        let small = self.small.as_ref()?;
        let [w, h] = small.size();
        let out = staging(device, w as u32, h as u32)?;
        // SAFETY: the whole of one level of the small picture into a texture of its size.
        unsafe { context.CopySubresourceRegion(&out, 0, 0, 0, 0, &small.texture, small.level, None) };
        let mapped = super::capture::map_staging_read(context, &out)?;
        let mut image = crate::hand_player::quad5::Luma::new(w, h);
        // SAFETY: mapped for reading, `h` rows of at least `w` pixels, until it is unmapped below.
        unsafe {
            for (y, row) in image.pixels.chunks_exact_mut(w).enumerate() {
                let bytes = std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize), w * 4);
                for (px, l) in bytes.chunks_exact(4).zip(row) {
                    *l = ((u32::from(px[0]) * 19 + u32::from(px[1]) * 183 + u32::from(px[2]) * 54) >> 8) as u8;
                }
            }
            context.Unmap(&out, 0);
        }
        Some(image)
    }
}

fn staging(device: &ID3D11Device, width: u32, height: u32) -> Option<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut out = None;
    // SAFETY: a valid description and out parameter.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut out)) }.ok()?;
    out
}

// --------------------------------------------------------------------------------------------- the video over it

/// The video lies this much wider than the card on every side (of the card's width), over the edge of the design's frame: a corner a pixel off shows no
/// light line of the card.
const RIM: f32 = 0.006;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Params {
    /// A pixel of the window to its place on the screen.
    rows: [[f32; 4]; 3],
    fit: [f32; 4],
}

impl Params {
    /// `picture` over `card`, whole and not stretched: black at its sides, or above and below it.
    fn of(card: &Card, picture: [u32; 2], alpha: u8) -> Option<Self> {
        let rows = card.from_window(RIM)?.map(|[a, b, c]| [a, b, c, 0.]);
        let wide = picture[0] as f32 / picture[1].max(1) as f32 / crate::hand_player::quad5::card::ASPECT;
        Some(Self { rows, fit: [(1. / wide).max(1.), wide.max(1.), f32::from(alpha) / 255., 0.] })
    }
}

/// Draws the video in perspective, on the graphics card.
struct Painter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    params: ID3D11Buffer,
    smooth: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
    video: Option<(ID3D11Texture2D, ID3D11ShaderResourceView, [u32; 2])>,
}

impl Painter {
    fn new(device: ID3D11Device, context: ID3D11DeviceContext) -> Result<Self, String> {
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<Params>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let smooth = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            ..Default::default()
        };
        // Only where the card is: the rest of the window is cleared, and no shader runs there.
        let raster = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: BOOL(1), ScissorEnable: BOOL(1), ..Default::default() };
        let (mut v, mut p, mut b, mut s, mut r) = (None, None, None, None, None);
        // SAFETY: compiled shaders, valid descriptions and out parameters.
        unsafe {
            device.CreateVertexShader(hand_dxbc::VS_HAND, None, Some(&mut v)).map_err(|e| format!("CreateVertexShader: {e}"))?;
            device.CreatePixelShader(hand_dxbc::PS_HAND, None, Some(&mut p)).map_err(|e| format!("CreatePixelShader: {e}"))?;
            device.CreateBuffer(&buffer, None, Some(&mut b)).map_err(|e| format!("CreateBuffer: {e}"))?;
            device.CreateSamplerState(&smooth, Some(&mut s)).map_err(|e| format!("CreateSamplerState: {e}"))?;
            device.CreateRasterizerState(&raster, Some(&mut r)).map_err(|e| format!("CreateRasterizerState: {e}"))?;
        }
        Ok(Self {
            vertex: v.ok_or("no vertex shader")?,
            pixel: p.ok_or("no pixel shader")?,
            params: b.ok_or("no buffer")?,
            smooth: s.ok_or("no sampler")?,
            raster: r.ok_or("no rasterizer state")?,
            video: None,
            device,
            context,
        })
    }

    /// The picture to draw from now on (RGBA, rows without room between them).
    fn picture(&mut self, size: [u32; 2], rgba: &[u8]) -> Result<(), String> {
        if size[0] == 0 || size[1] == 0 || rgba.len() != size[0] as usize * size[1] as usize * 4 {
            return Err("not a picture".into());
        }
        if self.video.as_ref().is_none_or(|(_, _, s)| *s != size) {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: size[0],
                Height: size[1],
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let (mut texture, mut view) = (None, None);
            // SAFETY: a valid description and out parameters.
            unsafe {
                self.device.CreateTexture2D(&desc, None, Some(&mut texture)).map_err(|e| format!("CreateTexture2D: {e}"))?;
                self.device.CreateShaderResourceView(texture.as_ref().ok_or("no texture")?, None, Some(&mut view)).map_err(|e| format!("CreateShaderResourceView: {e}"))?;
            }
            self.video = Some((texture.ok_or("no texture")?, view.ok_or("no view")?, size));
        }
        if let Some((texture, ..)) = &self.video {
            // SAFETY: as many bytes as the texture has (checked above), read before this returns.
            unsafe { self.context.UpdateSubresource(texture, 0, None, rgba.as_ptr().cast(), size[0] * 4, 0) };
        }
        Ok(())
    }

    /// The picture over `card` in a target of `size` pixels, clear everywhere else.
    fn paint(&self, target: &ID3D11Texture2D, size: [u32; 2], card: &Card, alpha: u8) -> Result<(), String> {
        let (_, video, picture) = self.video.as_ref().ok_or("no picture")?;
        let params = Params::of(card, *picture, alpha).ok_or("no card")?;
        let [w, h] = size.map(|v| v as f32);
        // The card with its rim, and a pixel more for its soft edge.
        let more = 2. + RIM * 2. * card.bounds(egui::vec2(f32::MAX, f32::MAX)).map_or(0., |r| r.width().max(r.height()));
        let at = card.bounds(egui::vec2(w, h)).ok_or("outside the window")?.expand(more);
        let scissor = RECT { left: at.left().max(0.) as i32, top: at.top().max(0.) as i32, right: at.right().min(w) as i32, bottom: at.bottom().min(h) as i32 };
        let c = &self.context;
        let mut view = None;
        // SAFETY: a target of this device made to be drawn into; live states and views; the buffer is of `Params`' size and written whole while mapped.
        unsafe {
            self.device.CreateRenderTargetView(target, None, Some(&mut view)).map_err(|e| format!("CreateRenderTargetView: {e}"))?;
            let view = view.ok_or("no target view")?;
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(&self.params, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)).map_err(|e| format!("Map: {e}"))?;
            mapped.pData.cast::<Params>().write(params);
            c.Unmap(&self.params, 0);
            c.ClearRenderTargetView(&view, &[0.; 4]);
            c.OMSetRenderTargets(Some(&[Some(view)]), None);
            c.OMSetBlendState(None, None, u32::MAX);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0., TopLeftY: 0., Width: w, Height: h, MinDepth: 0., MaxDepth: 1. }]));
            c.RSSetState(&self.raster);
            c.RSSetScissorRects(Some(&[scissor]));
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vertex, None);
            c.PSSetShader(&self.pixel, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.params.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(video.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.smooth.clone())]));
            c.Draw(3, 0);
            // Nothing of it stays bound: the sheet's renderer draws with the same context.
            c.OMSetRenderTargets(None, None);
            c.PSSetShaderResources(0, Some(&[None]));
            c.RSSetState(None);
        }
        Ok(())
    }
}

/// The window over VRChat's, as large as its client area: the video moves inside it, so that its place and its picture always change together.
struct Layer {
    dcomp: DCompDevice,
    window: DCompWindow,
    painter: Painter,
}

impl Layer {
    fn new(size: [u32; 2]) -> Result<Self, String> {
        let gpu = Gpu::new()?;
        let dcomp = DCompDevice::new(&gpu.device)?;
        let window = DCompWindow::new(&dcomp, &gpu.device, size[0], size[1], false)?;
        window.let_the_mouse_through();
        Ok(Self { dcomp, window, painter: Painter::new(gpu.device.clone(), gpu.context.clone())? })
    }

    fn show(&mut self, size: [u32; 2], picture: Option<&Picture>, card: &Card, alpha: u8) -> Result<(), String> {
        self.window.resize(&self.dcomp, size[0], size[1])?;
        if let Some(picture) = picture {
            let (w, h, rgba) = picture.pixels();
            self.painter.picture([w, h], rgba)?;
        }
        self.painter.paint(&self.window.backbuffer()?, size, card, alpha)?;
        self.window.present(&self.dcomp)
    }
}

/// The video over the avatar's screen, from the hand player's opening to its close.
#[derive(Default)]
pub(super) struct Surface {
    reader: Option<Reader>,
    target: Option<Target>,
    screen: Screen,
    layer: Option<Layer>,
    /// What the layer shows: the picture, the corners, how opaque, how large.
    drawn: Option<(Picture, [[f32; 2]; 4], u8, [u32; 2])>,
    /// The layer could not be made or drawn: said once, tried again after a while.
    failed: Option<Instant>,
    light: Lighting,
}

/// A graphics card that refused is asked again after this long.
const AGAIN_AFTER: Duration = Duration::from_secs(5);

impl Surface {
    /// What to look for in VRChat's window, whose video comes from Orbiters' window.
    pub(super) fn follow(&mut self, window: HWND, client: Vec2, game: u32, video: &str, session: u64, tag: Option<u8>) -> Target {
        // (a window's number fits 32 bits on every Windows)
        let target = Target { session, window: window.0 as usize as u32, client, tag, recording: false };
        if self.reader.as_ref().is_none_or(|r| r.game != game || r.video != video || r.session != session) {
            *self = Self { reader: Reader::new(game, video, session).ok(), ..Self::default() };
        }
        if self.target != Some(target) {
            self.cover();
            self.target = Some(target);
        }
        target
    }

    pub(super) fn observe(&mut self, at: Instant, seen: Option<(Target, Card)>) {
        if let Some((_, card)) = seen.filter(|(target, _)| Some(*target) == self.target) {
            self.screen.seen(card, at);
        }
    }

    pub(super) fn stop(&mut self) {
        if self.target.is_some() {
            *self = Self::default();
        }
    }

    /// Gone at once, and seen anew when it comes back: a menu or a page has the window.
    pub(super) fn cover(&mut self) {
        self.screen = Screen::default();
        self.hide();
    }

    fn hide(&mut self) {
        if let Some(layer) = &mut self.layer {
            layer.window.hide();
        }
    }

    /// The layer's window, while it shows.
    pub(super) fn window(&self) -> Option<&DCompWindow> {
        self.layer.as_ref().map(|l| &l.window).filter(|w| w.shown())
    }

    pub(super) fn colour(&mut self, now: Instant, enabled: bool, strength: u8) -> Option<[u8; 3]> {
        let shown = self.window().is_some();
        self.light.emit(now, enabled && shown, strength)
    }

    /// Lays the newest picture over the card as it was last seen; `true` when it just came up, over everything of ours.
    pub(super) fn show(&mut self, now: Instant, origin: egui::Pos2, client: Vec2) -> bool {
        let size = [client.x as u32, client.y as u32];
        let waits = self.failed.is_some_and(|t| now.duration_since(t) < AGAIN_AFTER);
        let shown = self.screen.visible(now).filter(|(card, _)| !waits && card.bounds(client).is_some()).zip(self.reader.as_ref().and_then(Reader::latest));
        let Some(((card, alpha), frame)) = shown else {
            self.hide();
            return false;
        };
        self.light.adapt(now, card.room, false);
        let same = self.drawn.as_ref().is_some_and(|(old, ..)| old.same(&frame));
        if !same && matches!(frame, Picture::Movie(_)) {
            let (w, h, p) = frame.pixels();
            self.light.picture(now, p, w as usize, h as usize);
        }
        if !same || self.drawn.as_ref().is_none_or(|(_, corners, a, s)| *corners != card.corners || *a != alpha || *s != size) {
            if let Err(e) = self.draw(size, (!same).then_some(&frame), &card, alpha) {
                orbiters_core::log_warn!("the video on the avatar's screen could not be drawn: {e}", e = e);
                (self.layer, self.drawn, self.failed) = (None, None, Some(now));
                return false;
            }
            self.drawn = Some((frame, card.corners, alpha, size));
        }
        self.layer.as_mut().is_some_and(|l| l.window.place(POINT { x: origin.x as i32, y: origin.y as i32 }, 255))
    }

    fn draw(&mut self, size: [u32; 2], picture: Option<&Picture>, card: &Card, alpha: u8) -> Result<(), String> {
        if self.layer.is_none() {
            self.layer = Some(Layer::new(size)?);
        }
        self.layer.as_mut().ok_or("no layer")?.show(size, picture, card, alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{s, w, HRESULT, PCSTR};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D_DRIVER_TYPE_WARP};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    /// The shaders compiled ahead are what `hand.hlsl` compiles to today, byte for byte. When this fails the source changed: what it prints goes into
    /// `hand_dxbc.rs`.
    #[test]
    fn the_shaders_compiled_ahead_are_the_source_s() {
        type Compile = unsafe extern "system" fn(
            *const std::ffi::c_void, usize, PCSTR, *const std::ffi::c_void, *mut std::ffi::c_void, PCSTR, PCSTR, u32, u32, *mut Option<ID3DBlob>, *mut Option<ID3DBlob>,
        ) -> HRESULT;
        let source = include_str!("hand.hlsl").replace("\r\n", "\n");
        // SAFETY: the system's compiler, called as it is declared, with a source that lives through each call; its blobs are read whole.
        let compile = unsafe {
            let library = LoadLibraryW(w!("d3dcompiler_47.dll")).expect("on every Windows this runs on");
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Compile>(GetProcAddress(library, s!("D3DCompile")).unwrap())
        };
        for (name, target, ahead) in [(c"vs_hand", c"vs_4_0", hand_dxbc::VS_HAND), (c"ps_hand", c"ps_4_0", hand_dxbc::PS_HAND)] {
            let (mut code, mut said) = (None, None);
            // SAFETY: as above; the blob is read whole while it lives.
            let now = unsafe {
                let done = compile(source.as_ptr().cast(), source.len(), s!("hand.hlsl"), std::ptr::null(), std::ptr::null_mut(), PCSTR(name.as_ptr().cast()), PCSTR(target.as_ptr().cast()), 1 << 15, 0, &mut code, &mut said);
                assert!(done.is_ok() && said.is_none(), "{name:?}: {done:?}");
                let blob = code.unwrap();
                std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
            };
            assert!(now == ahead, "{name:?} changed; now: {now:#04x?}");
        }
    }

    /// A graphics device in software: the same on every computer.
    fn device() -> (ID3D11Device, ID3D11DeviceContext) {
        let (mut device, mut context) = (None, None);
        // SAFETY: valid out parameters.
        unsafe { D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)) }.unwrap();
        (device.unwrap(), context.unwrap())
    }

    fn texture(device: &ID3D11Device, size: [u32; 2], bgra: Option<&[u8]>) -> ID3D11Texture2D {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let data = bgra.map(|b| {
            assert_eq!(b.len(), (size[0] * size[1] * 4) as usize);
            D3D11_SUBRESOURCE_DATA { pSysMem: b.as_ptr().cast(), SysMemPitch: size[0] * 4, SysMemSlicePitch: 0 }
        });
        let mut out = None;
        // SAFETY: a valid description; the bytes are as many as it says.
        unsafe { device.CreateTexture2D(&desc, data.as_ref().map(std::ptr::from_ref), Some(&mut out)) }.unwrap();
        out.unwrap()
    }

    /// The video as it lies in the window: turned as the card is, the right way up, opaque inside, clear outside, black where a tall picture leaves room.
    #[test]
    fn the_video_lies_on_the_card_and_nowhere_else() {
        let (device, context) = device();
        let size = [640, 400];
        let target = texture(&device, size, None);
        let mut painter = Painter::new(device.clone(), context.clone()).unwrap();
        let card = Card { corners: [[100., 60.], [500., 110.], [480., 330.], [130., 290.]], room: None };
        let read = |painter: &Painter, alpha| {
            painter.paint(&target, size, &card, alpha).unwrap();
            let out = staging(&device, size[0], size[1]).unwrap();
            // SAFETY: two textures of one size, format and device, read while mapped.
            unsafe {
                context.CopyResource(&out, &target);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&out, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
                let rows: Vec<Vec<u8>> = (0..size[1] as usize).map(|y| std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize), size[0] as usize * 4).to_vec()).collect();
                context.Unmap(&out, 0);
                move |x: usize, y: usize| <[u8; 4]>::try_from(&rows[y][x * 4..][..4]).unwrap()
            }
        };
        // Red above, blue below (the window's bytes are blue first).
        let mut rgba = [255, 0, 0, 255].repeat(160 * 45);
        rgba.extend([0, 0, 255, 255].repeat(160 * 45));
        painter.picture([160, 90], &rgba).unwrap();
        let at = read(&painter, 255);
        assert_eq!((at(300, 110), at(300, 280)), ([0, 0, 255, 255], [255, 0, 0, 255]));
        for outside in [(5, 5), (90, 60), (300, 60), (520, 200), (300, 330), (635, 395)] {
            assert_eq!(at(outside.0, outside.1), [0; 4], "{outside:?}");
        }
        // Over the card's own corners too: no light line of it at the edge.
        for [x, y] in [[102., 62.], [497., 112.], [477., 326.], [132., 287.]] {
            assert_eq!(at(x as usize, y as usize)[3], 255, "{x} {y}");
        }
        assert_eq!(read(&painter, 128)(300, 110), [0, 0, 128, 128]);
        // A phone's picture: black at both sides, not stretched.
        painter.picture([90, 160], &[255; 90 * 160 * 4]).unwrap();
        let at = read(&painter, 255);
        assert_eq!((at(150, 180), at(300, 200), at(460, 220)), ([0, 0, 0, 255], [255; 4], [0, 0, 0, 255]));
        assert!(painter.picture([90, 160], &[0; 8]).is_err());
    }

    /// The card is found through the graphics card as it is in the memory: in a window inside a larger frame, halved, then from its surroundings alone.
    #[test]
    fn the_eye_finds_the_card_in_the_window_s_part_of_a_frame() {
        use crate::hand_player::quad5::{draw_card, Homography, Luma};
        assert_eq!([600, 999, 1000, 1080, 1440, 2160].map(halvings), [0, 0, 1, 1, 1, 2]);
        let (device, context) = device();
        let place = Homography([900., 20., 520., -14., 500., 420., 0.03, 0.02, 1.]);
        let mut image = Luma::new(2100, 1200);
        image.pixels.fill(70);
        draw_card(&mut image, &place, Some(72), None);
        let bgra: Vec<u8> = image.pixels.iter().flat_map(|l| [*l, *l, *l, 255]).collect();
        let frame = texture(&device, [2100, 1200], Some(&bgra));
        let at = [8, 31, 2056, 1183];
        let target = Target { session: 1, window: 1, tag: Some(72), client: egui::vec2(2048., 1152.), recording: false };
        let mut eye = Eye::default();
        for _ in 0..3 {
            let card = eye.look((&device, &context), &frame, at, target).expect("the card");
            for (corner, uv) in card.corners.into_iter().zip([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]) {
                let [x, y] = place.apply(uv);
                assert!((f64::from(corner[0]) + 8. - x).hypot(f64::from(corner[1]) + 31. - y) < 2.5, "{corner:?}, {x} {y}");
            }
        }
        // Another's card: none, and not looked for at every picture.
        assert!(eye.look((&device, &context), &frame, at, Target { tag: Some(9), ..target }).is_none());
    }
}
