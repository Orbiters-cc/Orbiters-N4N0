//! Draws a closing menu's pictures (`effect.hlsl`) with Direct3D 11: on the overlay's own device into the textures SteamVR shows, and on a small
//! device of its own for the pictures of the settings.

use super::dxbc;
use super::layout::{flames, Plane};
use super::moves::{Flow, MOMENTS};
use orbiters_core::settings::ClosingEffect;
use windows::core::BOOL;
use windows::Win32::Graphics::Direct3D::{D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA,
    D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_WRITE_DISCARD, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_QUERY_DESC, D3D11_QUERY_EVENT, D3D11_RESOURCE_MISC_SHARED, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11Query,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};

/// A grain of dust, in units; and how many embers a fire has at most.
pub const GRAIN: f32 = 2.6;
/// The last hundred only as the hand's movement fans the fire (`effect.hlsl`).
const EMBERS: u32 = 230;

/// `Params` of the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct Params {
    size: [f32; 4],
    place: [f32; 4],
    field: [f32; 4],
    time: [f32; 4],
    color: [f32; 4],
    lean: [f32; 4],
    moved: [[f32; 4]; 2 * MOMENTS],
}

impl Default for Params {
    fn default() -> Self {
        let Flow { moved, lean } = Flow::default();
        Self { size: [0.0; 4], place: [0.0; 4], field: [0.0; 4], time: [0.0; 4], color: [0.0; 4], lean, moved }
    }
}

/// One frame of an effect: how far it is, and how it looks.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub effect: ClosingEffect,
    pub color: [u8; 3],
    /// Seconds since it closed, and how long it takes in all.
    pub at: f32,
    pub length: f32,
    /// No two closings are alike.
    pub seed: f32,
    /// How the hand moves the menu.
    pub flow: Flow,
}

/// A picture the shaders read.
#[derive(Clone)]
pub struct Picture {
    view: ID3D11ShaderResourceView,
    size: [u32; 2],
}

impl Picture {
    pub fn of(device: &ID3D11Device, texture: &ID3D11Texture2D) -> Result<Self, String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut view = None;
        // SAFETY: a live texture of this device made to be read by shaders, and valid out parameters.
        unsafe {
            texture.GetDesc(&mut desc);
            device.CreateShaderResourceView(texture, None, Some(&mut view)).map_err(|e| format!("CreateShaderResourceView: {e}"))?;
        }
        Ok(Self { view: view.ok_or("no view")?, size: [desc.Width, desc.Height] })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }
}

/// A copy of a picture, on its way ([`Renderer::copy`]).
pub struct Copied {
    pub texture: ID3D11Texture2D,
    context: ID3D11DeviceContext,
    made: ID3D11Query,
}

impl Copied {
    /// The card has made it: another device may read it. (One that does not answer is lost: nobody waits for it.)
    pub fn there(&self) -> bool {
        let mut done = 0u32;
        // SAFETY: an event query's answer is a BOOL; one still under way leaves it as it is.
        unsafe { self.context.GetData(&self.made, Some(std::ptr::from_mut(&mut done).cast()), 4, 0) }.is_err() || done != 0
    }
}

/// How large a copy no more than `most` pixels long is, and the sizes on the way to it: never less than half of the one before, so that every pixel
/// of the first has its say (a page's thin lines would come and go).
fn steps(size: [u32; 2], most: u32) -> Vec<[u32; 2]> {
    let long = size[0].max(size[1]).max(1);
    let to = most.clamp(1, long);
    let last = size.map(|v| ((u64::from(v) * u64::from(to) + u64::from(long) / 2) / u64::from(long)).max(1) as u32);
    let (mut all, mut at) = (Vec::new(), size);
    while at[0] > 2 * last[0] || at[1] > 2 * last[1] {
        at = [0, 1].map(|k| at[k].div_ceil(2).max(last[k]));
        all.push(at);
    }
    all.push(last);
    all
}

fn viewport(x: f32, y: f32, w: f32, h: f32) -> D3D11_VIEWPORT {
    D3D11_VIEWPORT { TopLeftX: x, TopLeftY: y, Width: w, Height: h, MinDepth: 0.0, MaxDepth: 1.0 }
}

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vs_picture: ID3D11VertexShader,
    ps_picture: ID3D11PixelShader,
    vs_grain: ID3D11VertexShader,
    ps_grain: ID3D11PixelShader,
    vs_part: ID3D11VertexShader,
    ps_part: ID3D11PixelShader,
    params: ID3D11Buffer,
    over: ID3D11BlendState,
    raster: ID3D11RasterizerState,
}

impl Renderer {
    pub fn new(device: ID3D11Device, context: ID3D11DeviceContext) -> Result<Self, String> {
        let vertex = |code: &[u8]| {
            let mut out = None;
            // SAFETY: compiled shader code, and a valid out parameter (as for each call below).
            unsafe { device.CreateVertexShader(code, None, Some(&mut out)) }.map_err(|e| format!("CreateVertexShader: {e}"))?;
            out.ok_or_else(|| "no vertex shader".to_string())
        };
        let pixel = |code: &[u8]| {
            let mut out = None;
            // SAFETY: as above.
            unsafe { device.CreatePixelShader(code, None, Some(&mut out)) }.map_err(|e| format!("CreatePixelShader: {e}"))?;
            out.ok_or_else(|| "no pixel shader".to_string())
        };
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<Params>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut over = D3D11_BLEND_DESC::default();
        over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: BOOL(1),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let raster = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: BOOL(1), ..Default::default() };
        let (mut b, mut o, mut r) = (None, None, None);
        // SAFETY: valid descriptions and out parameters.
        unsafe {
            device.CreateBuffer(&buffer, None, Some(&mut b)).map_err(|e| format!("CreateBuffer: {e}"))?;
            device.CreateBlendState(&over, Some(&mut o)).map_err(|e| format!("CreateBlendState: {e}"))?;
            device.CreateRasterizerState(&raster, Some(&mut r)).map_err(|e| format!("CreateRasterizerState: {e}"))?;
        }
        Ok(Self {
            vs_picture: vertex(dxbc::VS_PICTURE)?,
            ps_picture: pixel(dxbc::PS_PICTURE)?,
            vs_grain: vertex(dxbc::VS_GRAIN)?,
            ps_grain: pixel(dxbc::PS_GRAIN)?,
            vs_part: vertex(dxbc::VS_PART)?,
            ps_part: pixel(dxbc::PS_PART)?,
            params: b.ok_or("no buffer")?,
            over: o.ok_or("no blend state")?,
            raster: r.ok_or("no rasterizer state")?,
            device,
            context,
        })
    }

    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    /// A texture that is drawn into and read, of this size; with these pixels (RGBA, premultiplied) when there are any.
    pub fn texture(&self, size: [u32; 2], rgba: Option<&[u8]>) -> Result<ID3D11Texture2D, String> {
        self.texture_for(size, rgba, false)
    }

    /// [`Renderer::texture`]; `shared`: other devices may open it, as those SteamVR is given.
    fn texture_for(&self, size: [u32; 2], rgba: Option<&[u8]>, shared: bool) -> Result<ID3D11Texture2D, String> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: if shared { D3D11_RESOURCE_MISC_SHARED.0 as u32 } else { 0 },
        };
        let data = rgba.map(|rgba| {
            assert_eq!(rgba.len(), size[0] as usize * size[1] as usize * 4);
            D3D11_SUBRESOURCE_DATA { pSysMem: rgba.as_ptr().cast(), SysMemPitch: size[0] * 4, SysMemSlicePitch: 0 }
        });
        let mut out = None;
        // SAFETY: a valid description; the pixels, if any, are as many as it says (above) and live through the call.
        unsafe { self.device.CreateTexture2D(&desc, data.as_ref().map(std::ptr::from_ref), Some(&mut out)) }.map_err(|e| format!("CreateTexture2D: {e}"))?;
        out.ok_or_else(|| "no texture".into())
    }

    /// A copy of `from`, of this device and any order of its colours, `most` pixels long at most: as the overlays' own textures are, so that all that
    /// is made of those is made of it too.
    pub fn copy(&self, from: &ID3D11Texture2D, most: u32) -> Result<Copied, String> {
        let mut picture = Picture::of(&self.device, from)?;
        let steps = steps(picture.size, most);
        let mut texture = None;
        for (n, size) in steps.iter().copied().enumerate() {
            let to = self.texture_for(size, None, n + 1 == steps.len())?;
            let target = self.begin(&to, size)?;
            let [w, h] = size.map(|v| v as f32);
            let params = Params { size: [w, h, picture.size[0] as f32, picture.size[1] as f32], place: [0.0, 0.0, w, h], time: [1.0, 0.0, 0.0, 0.0], ..Params::default() };
            self.bind(&params, &picture, &self.vs_part, &self.ps_part, false)?;
            // SAFETY: a live context, with all it draws with bound by `begin` and `bind`.
            unsafe {
                self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                self.context.Draw(4, 0);
            }
            self.end();
            drop(target);
            picture = Picture::of(&self.device, &to)?;
            texture = Some(to);
        }
        let mut made = None;
        // SAFETY: a valid description and out parameter; a live context, flushed so that the card gets to it.
        unsafe {
            self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut made)).map_err(|e| format!("CreateQuery: {e}"))?;
            if let Some(made) = &made {
                self.context.End(made);
            }
            self.context.Flush();
        }
        Ok(Copied { texture: texture.ok_or("no texture")?, context: self.context.clone(), made: made.ok_or("no query")? })
    }

    /// `parts` of `plane` as one picture. One part that is all of it, at its own sharpness, is read as it is: nothing is drawn.
    pub fn flat(&self, plane: &Plane, parts: &[(Picture, f32)]) -> Result<Picture, String> {
        if let [(only, _)] = plane.parts.as_slice() {
            if let Some((picture, alpha)) = parts.get(*only).filter(|(picture, _)| picture.size == plane.picture) {
                if *alpha >= 1.0 {
                    return Ok(picture.clone());
                }
            }
        }
        let texture = self.texture(plane.picture, None)?;
        let target = self.begin(&texture, plane.picture)?;
        let [w, h] = plane.picture.map(|v| v as f32);
        for (i, at) in &plane.parts {
            let Some((picture, alpha)) = parts.get(*i) else { continue };
            let params = Params { size: [w, h, picture.size[0] as f32, picture.size[1] as f32], place: *at, time: [*alpha, 0.0, 0.0, 0.0], ..Params::default() };
            self.bind(&params, picture, &self.vs_part, &self.ps_part, true)?;
            // SAFETY: a live context, with all it draws with bound by `begin` and `bind`.
            unsafe {
                self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                self.context.Draw(4, 0);
            }
        }
        self.end();
        drop(target);
        Picture::of(&self.device, &texture)
    }

    /// One frame of the effect on `plane`'s picture, into `target` (of `plane.target`'s size).
    pub fn draw(&self, plane: &Plane, menu: [f32; 2], picture: &Picture, moment: &Moment, target: &ID3D11Texture2D) -> Result<(), String> {
        let grain = GRAIN * plane.sharp;
        let [across, down] = plane.picture.map(|v| (v as f32 / grain).ceil().max(1.0) as u32);
        let (kind, flying) = match moment.effect {
            ClosingEffect::None => return Err("nothing to draw".into()),
            ClosingEffect::Fire => (1.0, EMBERS),
            ClosingEffect::Dust => (2.0, across * down),
            ClosingEffect::Cells => (3.0, 0),
        };
        let [r, g, b] = moment.color.map(|c| f32::from(c) / 255.0);
        let params = Params {
            size: [plane.target[0] as f32, plane.target[1] as f32, plane.picture[0] as f32, plane.picture[1] as f32],
            place: [plane.offset[0] as f32, plane.offset[1] as f32, plane.sharp, moment.seed],
            field: [plane.corner[0], plane.corner[1], menu[0], menu[1]],
            time: [moment.at, moment.length, kind, across as f32],
            color: [r, g, b, GRAIN],
            lean: moment.flow.lean,
            moved: moment.flow.moved,
        };
        let view = self.begin(target, plane.target)?;
        self.bind(&params, picture, &self.vs_picture, &self.ps_picture, false)?;
        // SAFETY: a live context, with all it draws with bound by `begin` and `bind`.
        unsafe {
            // Only where the menu and its flames are.
            let [l, t, r, b] = flames(moment.effect, [moment.flow.lean[0], moment.flow.lean[1]]).map(|v| (v * plane.sharp).ceil());
            let [x, y] = plane.offset.map(|v| v as f32);
            let [w, h] = plane.target.map(|v| v as f32);
            let (left, top) = ((x - l).max(0.0), (y - t).max(0.0));
            let (right, bottom) = ((x + plane.picture[0] as f32 + r).min(w), (y + plane.picture[1] as f32 + b).min(h));
            self.context.RSSetViewports(Some(&[viewport(left, top, right - left, bottom - top)]));
            self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.Draw(3, 0);
            if flying > 0 {
                self.context.RSSetViewports(Some(&[viewport(0.0, 0.0, w, h)]));
                self.context.VSSetShader(&self.vs_grain, None);
                self.context.PSSetShader(&self.ps_grain, None);
                self.context.OMSetBlendState(&self.over, None, u32::MAX);
                self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                self.context.DrawInstanced(4, flying, 0, 0);
            }
        }
        self.end();
        drop(view);
        Ok(())
    }

    fn begin(&self, target: &ID3D11Texture2D, size: [u32; 2]) -> Result<ID3D11RenderTargetView, String> {
        let mut view = None;
        // SAFETY: a texture of this device made to be drawn into; a live context.
        unsafe {
            self.device.CreateRenderTargetView(target, None, Some(&mut view)).map_err(|e| format!("CreateRenderTargetView: {e}"))?;
            let view = view.ok_or("no target view")?;
            self.context.ClearRenderTargetView(&view, &[0.0; 4]);
            self.context.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            self.context.RSSetViewports(Some(&[viewport(0.0, 0.0, size[0] as f32, size[1] as f32)]));
            self.context.RSSetState(&self.raster);
            self.context.IASetInputLayout(None);
            Ok(view)
        }
    }

    fn bind(&self, params: &Params, picture: &Picture, vs: &ID3D11VertexShader, ps: &ID3D11PixelShader, over: bool) -> Result<(), String> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a dynamic buffer of `Params`' size, written whole while mapped; live shaders, states and views.
        unsafe {
            self.context.Map(&self.params, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)).map_err(|e| format!("Map: {e}"))?;
            mapped.pData.cast::<Params>().write(*params);
            self.context.Unmap(&self.params, 0);
            let (buffers, views) = ([Some(self.params.clone())], [Some(picture.view.clone())]);
            self.context.VSSetShader(vs, None);
            self.context.PSSetShader(ps, None);
            self.context.VSSetConstantBuffers(0, Some(&buffers));
            self.context.PSSetConstantBuffers(0, Some(&buffers));
            self.context.VSSetShaderResources(0, Some(&views));
            self.context.PSSetShaderResources(0, Some(&views));
            self.context.OMSetBlendState(over.then_some(&self.over), None, u32::MAX);
        }
        Ok(())
    }

    /// Nothing of it stays bound: the sheet's renderer draws with the same context.
    fn end(&self) {
        // SAFETY: a live context.
        unsafe {
            self.context.OMSetRenderTargets(None, None);
            self.context.VSSetShaderResources(0, Some(&[None]));
            self.context.PSSetShaderResources(0, Some(&[None]));
            self.context.OMSetBlendState(None, None, u32::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::{margin, Plane};
    use super::super::length;
    use super::super::moves::tests::{moved, UNIT};
    use super::*;
    use orbiters_openvr::Matrix34;
    use windows::core::{s, w, HRESULT, PCSTR};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    /// The shaders compiled ahead are what `effect.hlsl` compiles to today, byte for byte. When this fails the source changed: what it prints goes
    /// into `dxbc.rs`.
    #[test]
    fn the_shaders_compiled_ahead_are_the_source_s() {
        type Compile = unsafe extern "system" fn(
            *const std::ffi::c_void, usize, PCSTR, *const std::ffi::c_void, *mut std::ffi::c_void, PCSTR, PCSTR, u32, u32, *mut Option<ID3DBlob>, *mut Option<ID3DBlob>,
        ) -> HRESULT;
        // However git writes the file's lines.
        let source = include_str!("effect.hlsl").replace("\r\n", "\n");
        // SAFETY: the system's compiler, called as it is declared, with a source that lives through each call; its blobs are read whole.
        let compile = unsafe {
            let library = LoadLibraryW(w!("d3dcompiler_47.dll")).expect("on every Windows this runs on");
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Compile>(GetProcAddress(library, s!("D3DCompile")).unwrap())
        };
        let bytes = |blob: &ID3DBlob| unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec() };
        let mut changed = Vec::new();
        for (name, target, ahead) in [
            (c"vs_picture", c"vs_4_0", dxbc::VS_PICTURE),
            (c"ps_picture", c"ps_4_0", dxbc::PS_PICTURE),
            (c"vs_grain", c"vs_4_0", dxbc::VS_GRAIN),
            (c"ps_grain", c"ps_4_0", dxbc::PS_GRAIN),
            (c"vs_part", c"vs_4_0", dxbc::VS_PART),
            (c"ps_part", c"ps_4_0", dxbc::PS_PART),
        ] {
            let (mut code, mut said) = (None, None);
            const LEVEL_3: u32 = 1 << 15;
            // SAFETY: as above.
            let done = unsafe {
                compile(source.as_ptr().cast(), source.len(), PCSTR::null(), std::ptr::null(), std::ptr::null_mut(), PCSTR(name.as_ptr().cast()), PCSTR(target.as_ptr().cast()), LEVEL_3, 0, &mut code, &mut said)
            };
            let words = said.as_ref().map(|b| String::from_utf8_lossy(&bytes(b)).into_owned()).unwrap_or_default();
            assert!(done.is_ok() && words.is_empty(), "{name:?}: {words}");
            let now = bytes(&code.unwrap());
            if now != ahead {
                eprintln!("{name:?} changed; now: {now:#04x?}");
                changed.push(name);
            }
        }
        assert!(changed.is_empty(), "compile effect.hlsl ahead again: {changed:?}");
    }

    /// The card asked for by a part of its name (`ORBITERS_CLOSING_GPU`), this computer's first otherwise, Windows' own without any.
    fn device() -> (ID3D11Device, ID3D11DeviceContext, String) {
        let asked = std::env::var("ORBITERS_CLOSING_GPU").ok().map(|n| n.to_lowercase());
        // SAFETY: valid out parameters throughout.
        unsafe {
            let mut ways: Vec<(Option<IDXGIAdapter>, _, String)> = Vec::new();
            if let Some(asked) = asked {
                let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
                for n in 0.. {
                    let Ok(adapter) = factory.EnumAdapters(n) else { break };
                    let desc = adapter.GetDesc().unwrap();
                    let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_string();
                    if name.to_lowercase().contains(&asked) {
                        ways.push((Some(adapter), D3D_DRIVER_TYPE_UNKNOWN, name));
                    }
                }
            } else {
                ways.push((None, D3D_DRIVER_TYPE_HARDWARE, "the first card".into()));
                ways.push((None, D3D_DRIVER_TYPE_WARP, "software".into()));
            }
            for (adapter, driver, name) in ways {
                let (mut device, mut context) = (None, None);
                if D3D11CreateDevice(adapter.as_ref(), driver, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).is_ok() {
                    return (device.unwrap(), context.unwrap(), name);
                }
            }
        }
        panic!("no device")
    }

    fn read(r: &Renderer, texture: &ID3D11Texture2D) -> ([u32; 2], Vec<u8>) {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut staging = None;
        // SAFETY: a copy of a live texture made to be read, its rows read while it is mapped.
        unsafe {
            texture.GetDesc(&mut desc);
            (desc.Usage, desc.BindFlags, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            r.device().CreateTexture2D(&desc, None, Some(&mut staging)).unwrap();
            let staging = staging.unwrap();
            r.context().CopyResource(&staging, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            r.context().Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).unwrap();
            let rows = (0..desc.Height as usize).flat_map(|y| std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize), desc.Width as usize * 4).to_vec()).collect();
            r.context().Unmap(&staging, 0);
            ([desc.Width, desc.Height], rows)
        }
    }

    fn plane_for(effect: ClosingEffect, picture: [u32; 2], sharp: f32, carried: bool) -> Plane {
        let [l, t, r, b] = margin(effect, carried).map(|v| (v * sharp).ceil() as u32);
        Plane {
            parts: vec![(0, [0.0, 0.0, picture[0] as f32, picture[1] as f32])],
            picture,
            target: [picture[0] + l + r, picture[1] + t + b],
            offset: [l, t],
            lead: 0,
            sharp,
            corner: [0.0; 2],
            at: [[0.0; 4]; 3],
            width_m: 0.0,
            device: None,
        }
    }

    /// Each effect begins with the menu as it was and ends with nothing of it, whatever its colour.
    #[test]
    fn each_begins_whole_and_ends_with_nothing() {
        let (device, context, _) = device();
        let r = Renderer::new(device, context).unwrap();
        let size = [320u32, 200];
        let menu: Vec<u8> = (0..size[0] * size[1]).flat_map(|i| [(i % 200) as u8, 90, 160, 255]).collect();
        let picture = Picture::of(r.device(), &r.texture(size, Some(&menu)).unwrap()).unwrap();
        for effect in [ClosingEffect::Fire, ClosingEffect::Dust, ClosingEffect::Cells] {
            let plane = plane_for(effect, size, 1.0, false);
            let target = r.texture(plane.target, None).unwrap();
            let at = |at: f32| {
                let moment = Moment { effect, color: [255, 110, 28], at, length: length(effect), seed: 3.0, flow: Flow::default() };
                r.draw(&plane, [size[0] as f32, size[1] as f32], &picture, &moment, &target).unwrap();
                read(&r, &target)
            };
            let ([w, _], first) = at(0.0);
            let mut off = 0usize;
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let there = ((y + plane.offset[1]) * w + x + plane.offset[0]) as usize * 4;
                    let was = ((y * size[0] + x) * 4) as usize;
                    off += usize::from((0..4).any(|c| first[there + c].abs_diff(menu[was + c]) > 2));
                }
            }
            assert!(off * 100 < (size[0] * size[1]) as usize, "{effect:?} begins as the menu: {off} pixels are not");
            let (_, half) = at(length(effect) * 0.5);
            assert!(half != first, "{effect:?} does something");
            let (_, last) = at(length(effect));
            let left = last.chunks_exact(4).map(|p| p[3]).max().unwrap();
            assert!(left <= 8, "{effect:?} ends with nothing: {left}");
        }
    }

    /// A copy is as long as asked at most, keeps its proportions and its colours whatever their order, and every pixel has its say in it.
    #[test]
    fn a_copy_of_a_large_picture_has_all_of_it() {
        assert_eq!(steps([5120, 2880], 1920), [[2560, 1440], [1920, 1080]]);
        assert_eq!(steps([1920, 1080], 1920), [[1920, 1080]]);
        assert_eq!(steps([1080, 7680], 1920), [[540, 3840], [270, 1920]]);
        assert_eq!((steps([300, 200], 1920), steps([1, 5], 0)), (vec![[300, 200]], vec![[1, 3], [1, 2], [1, 1]]));
        let (device, context, _) = device();
        let r = Renderer::new(device, context).unwrap();
        let (w, h) = (640u32, 320u32);
        // Red with every fourth line black, as Windows gives it: blue first.
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let pixels: Vec<u8> = (0..w * h).flat_map(|k| if (k / w) % 4 == 0 { [0, 0, 0, 255] } else { [0, 0, 240, 255] }).collect();
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 };
        let mut from = None;
        // SAFETY: a valid description, and as many pixels as it says.
        unsafe { r.device().CreateTexture2D(&desc, Some(&data), Some(&mut from)) }.unwrap();
        let copy = r.copy(&from.unwrap(), 160).unwrap();
        let ([cw, ch], got) = read(&r, &copy.texture);
        assert!([cw, ch] == [160, 80] && copy.there());
        assert!(got.chunks_exact(4).all(|p| p[0].abs_diff(180) <= 2 && p[1] == 0 && p[2] == 0 && p[3] == 255), "{:?}", &got[..8]);
    }

    /// A menu's middle `t` seconds after it closed, on a hand that does each of these, and what it does.
    const HANDS: [(&str, fn(f32) -> Matrix34); 6] = [
        ("still", |_| pose(0.0, 0.0, 0.0)),
        ("left", |t| pose(-0.7 * t, 0.0, 0.0)),
        ("right", |t| pose(0.7 * t, 0.0, 0.0)),
        ("up", |t| pose(0.0, 0.6 * t, 0.0)),
        ("turning", |t| pose(-0.35 * (1.0 - (2.0 * t).cos()), 0.35 * (2.0 * t).sin(), 2.0 * t)),
        // There and back within half a second, three metres a second at most.
        ("swung", |t| pose(0.24 * (12.6 * t).sin(), 0.0, 0.0)),
    ];

    fn pose(x: f32, y: f32, turned: f32) -> Matrix34 {
        let (s, c) = turned.sin_cos();
        Matrix34 { m: [[c, -s, 0.0, x], [s, c, 0.0, y], [0.0, 0.0, 1.0, 0.0]] }
    }

    /// On a hand that is still an effect is what it is in the room; on one that moves, what flies off streams away against the movement, and
    /// whatever the swing nothing reaches the picture's edge.
    #[test]
    fn what_flies_off_streams_against_the_hand_and_stays_in_the_picture() {
        let (device, context, _) = device();
        let r = Renderer::new(device, context).unwrap();
        let size = [360u32, 240];
        let menu: Vec<u8> = (0..size[0] * size[1]).flat_map(|i| [(i % 200) as u8, 90, 160, 255]).collect();
        let picture = Picture::of(r.device(), &r.texture(size, Some(&menu)).unwrap()).unwrap();
        for effect in [ClosingEffect::Fire, ClosingEffect::Dust, ClosingEffect::Cells] {
            let plane = plane_for(effect, size, 1.0, true);
            let target = r.texture(plane.target, None).unwrap();
            let draw = |at: f32, flow: Flow| {
                r.draw(&plane, [size[0] as f32, size[1] as f32], &picture, &Moment { effect, color: [255, 110, 28], at, length: length(effect), seed: 3.0, flow }, &target).unwrap();
                read(&r, &target).1
            };
            let [w, h] = plane.target;
            // Under way, further on, and near the end, when what flies off is furthest out. The cells never look at the hand: one moment.
            let moments: &[u32] = if effect == ClosingEffect::Cells { &[4] } else { &[1, 3, 5, 7] };
            for &n in moments {
                let at = length(effect) * n as f32 / 8.0;
                // The middle of all there is, right and down.
                let middle = |rgba: &[u8]| {
                    let (mut x, mut y, mut all) = (0.0f64, 0.0f64, 0.0f64);
                    for (i, p) in rgba.chunks_exact(4).enumerate() {
                        let a = f64::from(p[3]);
                        (x, y, all) = (x + a * (i as u32 % w) as f64, y + a * (i as u32 / w) as f64, all + a);
                    }
                    [x / all.max(1.0), y / all.max(1.0)]
                };
                let room = draw(at, Flow::default());
                // How much there is left of the menu, right of it and below it, in whole pixels.
                let beside = |rgba: &[u8]| {
                    let mut of = [0.0f64; 3];
                    for (i, p) in rgba.chunks_exact(4).enumerate() {
                        let (x, y, a) = (i as u32 % w, i as u32 / w, f64::from(p[3]) / 255.0);
                        of[0] += if x < plane.offset[0] { a } else { 0.0 };
                        of[1] += if x >= plane.offset[0] + size[0] { a } else { 0.0 };
                        of[2] += if y >= plane.offset[1] + size[1] { a } else { 0.0 };
                    }
                    of
                };
                let (mut middles, mut outside) = (std::collections::HashMap::new(), std::collections::HashMap::new());
                for (hand, path) in HANDS.into_iter().filter(|(hand, _)| effect != ClosingEffect::Cells || ["still", "swung"].contains(hand)) {
                    let flow = moved(path, 72.0, at).flow(effect, 0.0, UNIT);
                    let rgba = draw(at, flow);
                    if hand == "still" || effect == ClosingEffect::Cells {
                        assert!(rgba == room, "{effect:?} on a hand that is {hand}, at {at}: as in the room");
                    }
                    let edge = (0..w * h).filter(|i| [0, w - 1].contains(&(i % w)) || [0, h - 1].contains(&(i / w))).map(|i| rgba[i as usize * 4 + 3]).max().unwrap();
                    assert!(edge <= 2, "{effect:?} {hand} at {at}: cut at the edge, {edge}");
                    // What does not burn yet in the room does not on any hand either, but for the flames' own reach over it.
                    if effect == ClosingEffect::Fire && hand != "still" {
                        let whole = |rgba: &[u8]| {
                            let lies = |x: u32, y: u32| ((y + plane.offset[1]) * w + x + plane.offset[0]) as usize * 4;
                            (0..size[0] * size[1]).filter(|i| (0..4).all(|c| rgba[lies(i % size[0], i / size[0]) + c].abs_diff(menu[*i as usize * 4 + c]) <= 2)).count()
                        };
                        let (still, moving) = (whole(&room), whole(&rgba));
                        assert!(moving * 10 >= still * 7, "{hand} at {at}: {moving} of {still} pixels are the menu still");
                    }
                    middles.insert(hand, middle(&rgba));
                    outside.insert(hand, beside(&rgba));
                }
                if effect == ClosingEffect::Dust && (3..7).contains(&n) {
                    let m = |hand: &str| middles[hand];
                    assert!(m("left")[0] > m("still")[0] + 1.0 && m("right")[0] < m("still")[0] - 1.0 && m("up")[1] > m("still")[1] + 1.0, "at {at}: {middles:?}");
                }
                // What burns out over the menu's side the hand leaves behind: the middle tells little while most of the menu is whole.
                if effect == ClosingEffect::Fire && (3..7).contains(&n) {
                    let o = |hand: &str| outside[hand];
                    for (hand, against, side) in [("left", "right", 1), ("right", "left", 0), ("up", "still", 2)] {
                        let (much, still, other) = (o(hand)[side], o("still")[side], o(against)[side]);
                        assert!(much > still * 1.5 && much > other * 1.5, "{hand} at {at}: {outside:?}");
                    }
                }
            }
        }
    }
}
