//! Hardware D3D11 egui rasterizer for Windows overlay sheets (`Zone::Takeover` and `Zone::SheetBack`).
//!
//! Renders tessellated egui meshes directly on the GPU in premultiplied gamma-space RGBA (matching
//! `orbiters_ui::software::Software` blend equations) and applies the sheet post-pass (rounded bottom
//! corners matching `panels::on_the_sheet`, optional Retro phosphor colour ramp with preserved-colour
//! rectangles, and overall appear alpha) in a single fullscreen triangle.
//!
//! - Desktop: writes straight into [`super::dcomp::DCompWindow`]'s DXGI flip-model swap chain (no CPU
//!   rasterization, no DIB copy, no `UpdateLayeredWindow`).
//! - VR: renders `SheetBack` (cached while unchanged) and `Takeover` straight into SteamVR's double-buffered
//!   `ID3D11Texture2D` on `OverlayTextures`'s existing D3D11 device (no 6-thread CPU storm, no 5 MB PCIe upload).

use super::pacing::{frame_signature, hash_post, FrameSignature};
use super::{panels, retro, zones::Zone};
use crate::overlay::{Canvas, TessellatedFrame};
use egui::epaint::{ClippedPrimitive, ImageData, Primitive, TextureId, Vertex};
use egui::{Color32, ColorImage, Rect, TextureFilter, TextureWrapMode, TexturesDelta};
use orbiters_ui::software::PictureLook;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, OnceLock};
use windows::core::{w, BOOL, Error, HRESULT, Interface, PCSTR};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{
    ID3DBlob, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout,
    ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER,
    D3D11_BIND_INDEX_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BIND_VERTEX_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_DEST_ALPHA,
    D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BLEND_SRC_ALPHA,
    D3D11_BLEND_SRC_COLOR, D3D11_BLEND_ZERO, D3D11_BOX, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_READ,
    D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_VERTEX_DATA,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_MAP_WRITE_DISCARD, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC, D3D11_SUBRESOURCE_DATA,
    D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_MIRROR,
    D3D11_TEXTURE_ADDRESS_WRAP, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_USAGE_STAGING,
    D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R32_UINT,
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const _: () = assert!(std::mem::size_of::<Vertex>() == 20);

/// The environment variable that turns the GPU sheet off, on the desktop and in the headset: the sheet is drawn on the processor and shown as
/// before (a layered window, raw pixels to SteamVR). Any value but `0` or empty; read once per overlay process.
pub(crate) const SOFTWARE_SWITCH: &str = "ORBITERS_OVERLAY_SOFTWARE";

/// Whether [`SOFTWARE_SWITCH`] is on in this process.
pub(crate) fn switched_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    *OFF.get_or_init(|| switch_says_off(std::env::var_os(SOFTWARE_SWITCH).as_deref()))
}

fn switch_says_off(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}
const MAX_KEEP_RECTS: usize = 64;

// --------------------------------------------------------------------------------------------- HLSL shaders & d3dcompiler_47

const SHADER_SOURCE: &str = r#"
cbuffer EguiParams : register(b0) {
    float2 inv_size;
    float ppp;
    float _pad;
};

struct EguiVsIn {
    float2 pos : POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

struct EguiVsOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

EguiVsOut vs_egui(EguiVsIn i) {
    EguiVsOut o;
    float2 px = i.pos * ppp;
    o.pos = float4(px.x * inv_size.x * 2.0 - 1.0, 1.0 - px.y * inv_size.y * 2.0, 0.0, 1.0);
    o.uv = i.uv;
    o.col = i.col;
    return o;
}

Texture2D egui_tex : register(t0);
SamplerState egui_samp : register(s0);

float4 ps_egui(EguiVsOut i) : SV_TARGET {
    return i.col * egui_tex.Sample(egui_samp, i.uv);
}

cbuffer PostParams : register(b0) {
    float4 size_zoom_alpha; // (width_px, height_px, zoom, alpha)
    float4 sheet_geom;      // (foot_u, corner_radius_u, retro_cut_u, flags)
    uint4  counts;          // (keep_rect_count, 0, 0, 0)
    float4 keep_rects[64];  // (min_x_px, min_y_px, max_x_px, max_y_px)
};

struct PostVsOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

PostVsOut vs_post(uint id : SV_VertexID) {
    PostVsOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv;
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

Texture2D post_src : register(t0);
Texture2D post_ramp : register(t1);
SamplerState post_samp : register(s0);

float4 ps_post(PostVsOut i) : SV_TARGET {
    float2 px = i.uv * size_zoom_alpha.xy;
    float4 c = post_src.Sample(post_samp, i.uv);
    uint flags = (uint)(sheet_geom.w + 0.5);
    if ((flags & 4u) != 0u && c.a > 0.0) {
        bool keep = false;
        uint n = min(counts.x, 64u);
        [loop]
        for (uint k = 0u; k < n; ++k) {
            float4 r = keep_rects[k];
            if (px.x >= r.x && px.x < r.z && px.y >= r.y && px.y < r.w) {
                keep = true;
                break;
            }
        }
        if (!keep) {
            float luma = (54.0 * c.r + 183.0 * c.g + 19.0 * c.b) / 256.0;
            float idx = saturate(luma / max(c.a, 1e-5));
            float3 shade = post_ramp.Sample(post_samp, float2((idx * 255.0 + 0.5) / 256.0, 0.5)).rgb;
            c.rgb = shade * c.a;
        }
    }
    if ((flags & 1u) != 0u) {
        float zoom = size_zoom_alpha.z;
        float u = px.x / zoom;
        float v = px.y / zoom;
        float foot = sheet_geom.x;
        float m = 1.0;
        if ((flags & 2u) != 0u) {
            float cut = sheet_geom.z;
            float along = min(u, 1024.0 - u) + (foot - v);
            m = min(saturate(((along - cut) * 0.70710678) * zoom - 0.25), v <= foot ? 1.0 : 0.0);
        } else {
            float radius = sheet_geom.y;
            float cx = clamp(u, radius, 1024.0 - radius);
            float cy = min(v, foot - radius);
            if (v <= foot - radius || abs(cx - u) < 1e-6) {
                m = v <= foot ? 1.0 : 0.0;
            } else {
                float off = length(float2(u - cx, v - cy));
                m = saturate((radius - off) * zoom - 0.25);
            }
        }
        c *= m;
    }
    return c * size_zoom_alpha.w;
}

float4 ps_corner(PostVsOut i) : SV_TARGET {
    float2 px = i.uv * size_zoom_alpha.xy;
    float zoom = size_zoom_alpha.z;
    float u = px.x / zoom;
    float v = px.y / zoom;
    float foot = sheet_geom.x;
    float m = 1.0;
    uint flags = (uint)(sheet_geom.w + 0.5);
    if ((flags & 2u) != 0u) {
        float cut = sheet_geom.z;
        float along = min(u, 1024.0 - u) + (foot - v);
        m = min(saturate(((along - cut) * 0.70710678) * zoom - 0.25), v <= foot ? 1.0 : 0.0);
    } else {
        float radius = sheet_geom.y;
        float cx = clamp(u, radius, 1024.0 - radius);
        float cy = min(v, foot - radius);
        if (v <= foot - radius || abs(cx - u) < 1e-6) {
            m = v <= foot ? 1.0 : 0.0;
        } else {
            float off = length(float2(u - cx, v - cy));
            m = saturate((radius - off) * zoom - 0.25);
        }
    }
    return float4(m, m, m, m);
}

float4 ps_under_back(PostVsOut i) : SV_TARGET {
    float2 px = i.uv * size_zoom_alpha.xy;
    return post_src.Load(int3((int)px.x, (int)px.y + (int)counts.y, 0));
}
"#;

type D3DCompileFn = unsafe extern "system" fn(
    *const c_void,
    usize,
    PCSTR,
    *const c_void,
    *mut c_void,
    PCSTR,
    PCSTR,
    u32,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HRESULT;

fn d3d_compile_fn() -> Option<D3DCompileFn> {
    static FN: OnceLock<Option<D3DCompileFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let module: HMODULE = LoadLibraryW(w!("d3dcompiler_47.dll")).ok()?;
        let proc = GetProcAddress(module, PCSTR(c"D3DCompile".as_ptr().cast()))?;
        Some(std::mem::transmute::<_, D3DCompileFn>(proc))
    })
}

fn compile_hlsl(entry: &std::ffi::CStr, target: &std::ffi::CStr) -> Result<Vec<u8>, String> {
    let compile = d3d_compile_fn().ok_or_else(|| "d3dcompiler_47.dll unavailable".to_string())?;
    let mut code: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    // D3DCOMPILE_OPTIMIZATION_LEVEL3 = (1 << 15).
    const OPT3: u32 = 1 << 15;
    // SAFETY: valid pointers; `code` and `err` receive COM blobs if non-null.
    let hr = unsafe {
        compile(
            SHADER_SOURCE.as_ptr().cast(),
            SHADER_SOURCE.len(),
            PCSTR(c"orbit_gpu_sheet.hlsl".as_ptr().cast()),
            std::ptr::null(),
            std::ptr::null_mut(),
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            OPT3,
            0,
            std::ptr::from_mut(&mut code).cast(),
            std::ptr::from_mut(&mut err).cast(),
        )
    };
    if hr.is_err() {
        let msg = err
            .map(|b| unsafe {
                let ptr = b.GetBufferPointer() as *const u8;
                let len = b.GetBufferSize();
                String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
            })
            .unwrap_or_else(|| format!("{}", Error::from(hr)));
        return Err(format!("D3DCompile({entry:?}): {msg}"));
    }
    let blob = code.ok_or_else(|| "D3DCompile returned null blob".to_string())?;
    // SAFETY: valid ID3DBlob returned by D3DCompile.
    let bytes = unsafe {
        let ptr = blob.GetBufferPointer() as *const u8;
        let len = blob.GetBufferSize();
        std::slice::from_raw_parts(ptr, len).to_vec()
    };
    Ok(bytes)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EguiParams {
    inv_size: [f32; 2],
    ppp: f32,
    pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PostParams {
    size_zoom_alpha: [f32; 4],
    sheet_geom: [f32; 4],
    counts: [u32; 4],
    keep_rects: [[f32; 4]; MAX_KEEP_RECTS],
}

/// Post-pass options for finishing a rendered sheet onto its destination target.
#[derive(Clone)]
pub(crate) struct PostSpec {
    pub cut_corners: bool,
    pub retro_cut: bool,
    pub ramp: Option<Arc<Vec<[u8; 3]>>>,
    pub retro_color: Option<[u8; 3]>,
    pub keep_rects: Vec<Rect>,
    pub zoom: f32,
    pub alpha: u8,
    /// When true, caller already knows the frame moved (e.g. active scroll/fling tick) so
    /// per-vertex `frame_signature` hashing can be skipped and `last_page_sig` invalidated.
    pub skip_sig: bool,
}

impl PostSpec {
    pub(crate) fn for_takeover(zoom: f32, alpha: u8, retro_color: [u8; 3]) -> Self {
        let finish = panels::take_finish_for_gpu();
        let retro_on = panels::look::retro();
        let (ramp, keep_rects, color) = match finish {
            Some((ramp, rects)) => (Some(ramp), rects, Some(retro_color)),
            None => (None, Vec::new(), None),
        };
        Self {
            cut_corners: true,
            retro_cut: retro_on,
            ramp,
            retro_color: color,
            keep_rects,
            zoom,
            alpha,
            skip_sig: false,
        }
    }

    pub(crate) fn plain(zoom: f32, alpha: u8, retro_color: [u8; 3]) -> Self {
        let finish = panels::take_finish_for_gpu();
        let retro_on = panels::look::retro();
        let (ramp, keep_rects, color) = match finish {
            Some((ramp, rects)) => (Some(ramp), rects, Some(retro_color)),
            None => (None, Vec::new(), None),
        };
        Self {
            cut_corners: false,
            retro_cut: retro_on,
            ramp,
            retro_color: color,
            keep_rects,
            zoom,
            alpha,
            skip_sig: false,
        }
    }

    pub(crate) fn hash(&self) -> u64 {
        hash_post(self.cut_corners, self.retro_cut, self.retro_color, &self.keep_rects, self.alpha)
    }
}

// --------------------------------------------------------------------------------------------- GPU texture bank per Canvas

struct GpuTexture {
    texture: ID3D11Texture2D,
    srv: Option<ID3D11ShaderResourceView>,
    size: [u32; 2],
    version: u64,
    sampler_idx: usize,
    opaque: bool,
    plain: Option<Arc<ColorImage>>,
}

#[derive(Default)]
struct GpuTexBank {
    canvas_id: u64,
    textures: HashMap<TextureId, GpuTexture>,
    next_version: u64,
    picture_look: Option<PictureLook>,
}

impl GpuTexBank {
    fn classify_alpha(id: TextureId, image: &ColorImage) -> (bool, bool) {
        if id == TextureId::default() {
            return (false, false);
        }
        let pic_size = image.size[0].min(image.size[1]) >= 32;
        let mut all_255 = true;
        let mut all_ge_250 = pic_size;
        for c in &image.pixels {
            let a = c.a();
            if a != 255 {
                all_255 = false;
                if a < 250 {
                    all_ge_250 = false;
                    break;
                }
            }
        }
        (all_ge_250, all_255)
    }

    fn sampler_index(options: egui::TextureOptions) -> usize {
        let nearest = usize::from(options.magnification == TextureFilter::Nearest && options.minification == TextureFilter::Nearest);
        let wrap = match options.wrap_mode {
            TextureWrapMode::ClampToEdge => 0,
            TextureWrapMode::Repeat => 1,
            TextureWrapMode::MirroredRepeat => 2,
        };
        nearest * 3 + wrap
    }

    /// The bank is `canvas`'s from now on. egui hands each picture over once: a bank that holds nothing of this canvas (cleared while the
    /// menus rested, a device made again, another canvas before) takes every picture the canvas has with this frame. Without them they drew
    /// as nothing for the rest of the session (batch 1233: world pictures gone after the menu had been closed for 20 s).
    fn bind_canvas(&mut self, canvas: &Canvas, delta: &mut TexturesDelta) {
        if self.canvas_id != canvas.id() {
            self.canvas_id = canvas.id();
            self.textures.clear();
            self.picture_look = None;
            for (id, image, options) in canvas.pictures_held() {
                // Whole and as they are after this frame's changes, which they take the place of.
                delta.set.insert(id, [egui::epaint::ImageDelta::full(ImageData::Color(image), options)].into_iter().collect());
            }
        }
    }

    fn set_picture_look(&mut self, device: &ID3D11Device, look: Option<PictureLook>) -> Result<(), String> {
        if self.picture_look.is_some() == look.is_some() {
            return Ok(());
        }
        self.picture_look = look;
        let ids: Vec<TextureId> = self.textures.keys().copied().collect();
        for id in ids {
            let Some(entry) = self.textures.get_mut(&id) else { continue };
            match look {
                None => {
                    if let Some(plain) = entry.plain.take() {
                        self.next_version = self.next_version.wrapping_add(1).max(1);
                        let (tex, srv) = upload_full_texture(device, &plain)?;
                        entry.texture = tex;
                        entry.srv = Some(srv);
                        entry.size = [plain.size[0] as u32, plain.size[1] as u32];
                        entry.version = self.next_version;
                        entry.opaque = plain.pixels.iter().all(|c| c.a() == 255);
                    }
                }
                Some(look_fn) => {
                    if let Some(plain) = entry.plain.clone() {
                        let styled = look_fn(&plain);
                        self.next_version = self.next_version.wrapping_add(1).max(1);
                        let (tex, srv) = upload_full_texture(device, &styled)?;
                        entry.texture = tex;
                        entry.srv = Some(srv);
                        entry.size = [styled.size[0] as u32, styled.size[1] as u32];
                        entry.version = self.next_version;
                        entry.opaque = styled.pixels.iter().all(|c| c.a() == 255);
                    }
                }
            }
        }
        Ok(())
    }

    fn apply_deltas(&mut self, device: &ID3D11Device, context: &ID3D11DeviceContext, delta: &mut TexturesDelta) -> Result<(), String> {
        for (id, deltas) in delta.set.drain() {
            for d in deltas {
                let ImageData::Color(image) = &d.image;
                if image.size[0] == 0 || image.size[1] == 0 {
                    continue;
                }
                self.next_version = self.next_version.wrapping_add(1).max(1);
                let version = self.next_version;
                match d.pos {
                    None => {
                        let (is_pic, img_opaque) = Self::classify_alpha(id, image);
                        let (upload_img, plain, opaque) = if is_pic {
                            match self.picture_look {
                                Some(look_fn) => {
                                    let styled = Arc::new(look_fn(image));
                                    let op = styled.pixels.iter().all(|c| c.a() == 255);
                                    (styled, Some(image.clone()), op)
                                }
                                None => (image.clone(), Some(image.clone()), img_opaque),
                            }
                        } else {
                            (image.clone(), None, img_opaque)
                        };
                        let (texture, srv) = upload_full_texture(device, &upload_img)?;
                        self.textures.insert(
                            id,
                            GpuTexture {
                                texture,
                                srv: Some(srv),
                                size: [upload_img.size[0] as u32, upload_img.size[1] as u32],
                                version,
                                sampler_idx: Self::sampler_index(d.options),
                                opaque,
                                plain,
                            },
                        );
                    }
                    Some([px, py]) => {
                        if let Some(entry) = self.textures.get_mut(&id) {
                            let (px, py) = (px as u32, py as u32);
                            if px < entry.size[0] && py < entry.size[1] {
                                let w = (image.size[0] as u32).min(entry.size[0] - px);
                                let h = (image.size[1] as u32).min(entry.size[1] - py);
                                if w > 0 && h > 0 {
                                    let region = D3D11_BOX { left: px, top: py, front: 0, right: px + w, bottom: py + h, back: 1 };
                                    // SAFETY: `image.pixels` holds `image.size[0] * image.size[1]` `Color32` (4 bytes each).
                                    unsafe {
                                        context.UpdateSubresource(
                                            &entry.texture,
                                            0,
                                            Some(&region),
                                            image.pixels.as_ptr().cast(),
                                            (image.size[0] * 4) as u32,
                                            0,
                                        );
                                    }
                                    entry.version = version;
                                    entry.opaque = entry.opaque && image.pixels.iter().all(|c| c.a() == 255);
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn ensure_font_atlas(&mut self, device: &ID3D11Device, ctx: &egui::Context) -> Result<(), String> {
        if self.textures.contains_key(&TextureId::default()) {
            return Ok(());
        }
        let atlas = ctx.fonts(|f| f.image());
        if atlas.size[0] == 0 || atlas.size[1] == 0 {
            return Ok(());
        }
        self.next_version = self.next_version.wrapping_add(1).max(1);
        let (texture, srv) = upload_full_texture(device, &atlas)?;
        self.textures.insert(
            TextureId::default(),
            GpuTexture {
                texture,
                srv: Some(srv),
                size: [atlas.size[0] as u32, atlas.size[1] as u32],
                version: self.next_version,
                sampler_idx: Self::sampler_index(egui::TextureOptions::LINEAR),
                opaque: false,
                plain: None,
            },
        );
        Ok(())
    }

    fn free_textures(&mut self, delta: &mut TexturesDelta) {
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    fn version_of(&self, id: TextureId) -> u64 {
        self.textures.get(&id).map_or(0, |t| t.version)
    }

    #[cfg(all(windows, feature = "ram-study"))]
    fn ram_stats(&self) -> (usize, usize, usize) {
        let count = self.textures.len();
        let gpu_bytes: usize = self.textures.values().map(|t| (t.size[0] as usize) * (t.size[1] as usize) * 4).sum();
        let plain_bytes: usize = self.textures.values().filter_map(|t| t.plain.as_ref()).map(|img| img.pixels.len() * 4).sum();
        (count, gpu_bytes, plain_bytes)
    }
}

fn upload_full_texture(device: &ID3D11Device, image: &ColorImage) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView), String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: image.size[0] as u32,
        Height: image.size[1] as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: image.pixels.as_ptr().cast(),
        SysMemPitch: (image.size[0] * 4) as u32,
        SysMemSlicePitch: 0,
    };
    let mut tex = None;
    // SAFETY: valid descriptor and initialized slice data matching row pitch and height.
    unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)) }.map_err(|e| format!("CreateTexture2D: {e}"))?;
    let tex = tex.ok_or_else(|| "CreateTexture2D returned null".to_string())?;
    let mut srv = None;
    unsafe { device.CreateShaderResourceView(&tex, None, Some(&mut srv)) }.map_err(|e| format!("CreateShaderResourceView: {e}"))?;
    let srv = srv.ok_or_else(|| "CreateShaderResourceView returned null".to_string())?;
    Ok((tex, srv))
}

struct RenderTarget {
    texture: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    size: [u32; 2],
}

impl RenderTarget {
    fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self, String> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width.max(1),
            Height: height.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }.map_err(|e| format!("RT CreateTexture2D: {e}"))?;
        let texture = texture.ok_or_else(|| "RT CreateTexture2D returned null".to_string())?;
        let mut rtv = None;
        unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut rtv)) }.map_err(|e| format!("CreateRenderTargetView: {e}"))?;
        let rtv = rtv.ok_or_else(|| "CreateRenderTargetView returned null".to_string())?;
        let mut srv = None;
        unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv)) }.map_err(|e| format!("CreateShaderResourceView: {e}"))?;
        let srv = srv.ok_or_else(|| "CreateShaderResourceView returned null".to_string())?;
        Ok(Self { texture, rtv, srv, size: [width.max(1), height.max(1)] })
    }
}

struct DrawCmd {
    prim_idx: usize,
    tex: TextureId,
    scissor: RECT,
    index_offset: u32,
    index_count: u32,
    base_vertex: i32,
}

/// Deferred VR Modern-look page geometry drawn directly into SteamVR's `dst_tex` inside
/// `compose_vr_sheet` (eliminates intermediate `page_rt` clear + full-screen `ps_post` copy).
struct PendingVrPage {
    px: [u32; 2],
    ppp: f32,
    primitives: Vec<ClippedPrimitive>,
    post: PostSpec,
}

fn has_full_opaque_backdrop(primitives: &[ClippedPrimitive], px: [u32; 2], ppp: f32, bank: &GpuTexBank) -> bool {
    let Some(first) = primitives.iter().find(|p| matches!(&p.primitive, Primitive::Mesh(m) if !m.indices.is_empty())) else {
        return false;
    };
    let Primitive::Mesh(mesh) = &first.primitive else { return false };
    let opaque_tex = mesh.texture_id != TextureId::default() && bank.textures.get(&mesh.texture_id).is_some_and(|t| t.opaque);
    if (mesh.texture_id != TextureId::default() && !opaque_tex) || mesh.indices.len() < 6 {
        return false;
    }
    let (w, h) = (px[0] as f32, px[1] as f32);
    if first.clip_rect.min.x * ppp > 0.01
        || first.clip_rect.min.y * ppp > 0.01
        || first.clip_rect.max.x * ppp < w - 0.01
        || first.clip_rect.max.y * ppp < h - 0.01
    {
        return false;
    }
    // Collect the first 2 opaque triangles (scanning past egui's 8-triangle 0.5px feathering fringe if present).
    let mut pts = [[0.0f32; 2]; 6];
    let mut found = 0usize;
    for tri in mesh.indices.chunks_exact(3).take(16) {
        let mut tri_pts = [[0.0f32; 2]; 3];
        let mut ok = true;
        for (j, &idx) in tri.iter().enumerate() {
            let Some(v) = mesh.vertices.get(idx as usize) else {
                ok = false;
                break;
            };
            if v.color.a() != 255 || (!opaque_tex && v.uv != egui::epaint::WHITE_UV) {
                ok = false;
                break;
            }
            let (x, y) = (v.pos.x * ppp, v.pos.y * ppp);
            if !x.is_finite() || !y.is_finite() {
                ok = false;
                break;
            }
            tri_pts[j] = [x, y];
        }
        if ok {
            let base = found * 3;
            pts[base..base + 3].copy_from_slice(&tri_pts);
            found += 1;
            if found == 2 {
                break;
            }
        }
    }
    if found < 2 {
        return false;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for &[x, y] in &pts {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    // Allow egui's 0.5px feathering inset (pixel centers are at 0.5..w-0.5, and outer fringe interpolates to alpha=1 at 0.5).
    if min_x > 0.55 || min_y > 0.55 || max_x < w - 0.55 || max_y < h - 0.55 {
        return false;
    }
    for &[x, y] in &pts {
        let on_x = (x - min_x).abs() < 0.02 || (x - max_x).abs() < 0.02;
        let on_y = (y - min_y).abs() < 0.02 || (y - max_y).abs() < 0.02;
        if !on_x || !on_y {
            return false;
        }
    }
    let tri_area = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
    let area = tri_area(pts[0], pts[1], pts[2]) + tri_area(pts[3], pts[4], pts[5]);
    let expected = (max_x - min_x) * (max_y - min_y);
    area >= expected * 0.999
}

// --------------------------------------------------------------------------------------------- GpuSheetRenderer

/// Hardware D3D11 renderer for overlay sheets (`Takeover` and optionally `SheetBack` in VR).
pub(crate) struct GpuSheetRenderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    egui_vs: ID3D11VertexShader,
    egui_ps: ID3D11PixelShader,
    egui_layout: ID3D11InputLayout,
    post_vs: ID3D11VertexShader,
    post_ps: ID3D11PixelShader,
    corner_ps: ID3D11PixelShader,
    under_back_ps: ID3D11PixelShader,
    egui_cb: ID3D11Buffer,
    post_cb: ID3D11Buffer,
    blend_premul: ID3D11BlendState,
    blend_replace: ID3D11BlendState,
    blend_mul: ID3D11BlendState,
    blend_under: ID3D11BlendState,
    rasterizer: ID3D11RasterizerState,
    samplers: [Option<ID3D11SamplerState>; 6],
    vb: Option<(ID3D11Buffer, usize)>,
    ib: Option<(ID3D11Buffer, usize)>,
    ramp_tex: (ID3D11Texture2D, ID3D11ShaderResourceView),
    ramp_color: Option<[u8; 3]>,
    page_rt: Option<RenderTarget>,
    page_rt_fresh: bool,
    back_rt: Option<RenderTarget>,
    page_bank: GpuTexBank,
    back_bank: GpuTexBank,
    last_page_sig: Option<FrameSignature>,
    last_back_sig: Option<FrameSignature>,
    last_page_post: Option<PostSpec>,
    pending_vr_page: Option<PendingVrPage>,
    pending_vr_free: Vec<TextureId>,
    dst_rtvs: Vec<(ID3D11Texture2D, ID3D11RenderTargetView, Option<(u64, u32, [u32; 2])>)>,
    back_gen: u64,
    last_egui_cb: Option<([u32; 2], u32)>,
    last_corner_cb: Option<([u32; 2], u32, u32, u32)>,
    scratch_cmds: Vec<DrawCmd>,
}

impl GpuSheetRenderer {
    pub(crate) fn new(device: ID3D11Device, context: ID3D11DeviceContext) -> Result<Self, String> {
        // Compiled ahead (gpu_sheet_dxbc, the same bytes, a test says so): d3dcompiler_47 is never loaded. Compiled here only to measure what that saves.
        use super::gpu_sheet_dxbc::{
            PS_CORNER_DXBC, PS_EGUI_DXBC, PS_POST_DXBC, PS_UNDER_BACK_DXBC, VS_EGUI_DXBC,
            VS_POST_DXBC,
        };
        let shader = |entry: &std::ffi::CStr, target: &std::ffi::CStr, ahead: &'static [u8]| -> Result<std::borrow::Cow<'static, [u8]>, String> {
            if crate::overlay::ram_before() || ahead.is_empty() { compile_hlsl(entry, target).map(std::borrow::Cow::Owned) } else { Ok(std::borrow::Cow::Borrowed(ahead)) }
        };
        let egui_vs_bc = shader(c"vs_egui", c"vs_4_0", VS_EGUI_DXBC)?;
        let egui_ps_bc = shader(c"ps_egui", c"ps_4_0", PS_EGUI_DXBC)?;
        let post_vs_bc = shader(c"vs_post", c"vs_4_0", VS_POST_DXBC)?;
        let post_ps_bc = shader(c"ps_post", c"ps_4_0", PS_POST_DXBC)?;
        let corner_ps_bc = shader(c"ps_corner", c"ps_4_0", PS_CORNER_DXBC)?;
        let under_back_ps_bc = shader(c"ps_under_back", c"ps_4_0", PS_UNDER_BACK_DXBC)?;

        let mut egui_vs = None;
        let mut egui_ps = None;
        let mut post_vs = None;
        let mut post_ps = None;
        let mut corner_ps = None;
        let mut under_back_ps = None;
        // SAFETY: valid compiled DXBC bytecode buffers.
        unsafe {
            device.CreateVertexShader(&egui_vs_bc, None, Some(&mut egui_vs)).map_err(|e| format!("CreateVertexShader(egui): {e}"))?;
            device.CreatePixelShader(&egui_ps_bc, None, Some(&mut egui_ps)).map_err(|e| format!("CreatePixelShader(egui): {e}"))?;
            device.CreateVertexShader(&post_vs_bc, None, Some(&mut post_vs)).map_err(|e| format!("CreateVertexShader(post): {e}"))?;
            device.CreatePixelShader(&post_ps_bc, None, Some(&mut post_ps)).map_err(|e| format!("CreatePixelShader(post): {e}"))?;
            device.CreatePixelShader(&corner_ps_bc, None, Some(&mut corner_ps)).map_err(|e| format!("CreatePixelShader(corner): {e}"))?;
            device.CreatePixelShader(&under_back_ps_bc, None, Some(&mut under_back_ps)).map_err(|e| format!("CreatePixelShader(under_back): {e}"))?;
        }
        let (egui_vs, egui_ps, post_vs, post_ps, corner_ps, under_back_ps) = (
            egui_vs.ok_or("null egui_vs")?,
            egui_ps.ok_or("null egui_ps")?,
            post_vs.ok_or("null post_vs")?,
            post_ps.ok_or("null post_ps")?,
            corner_ps.ok_or("null corner_ps")?,
            under_back_ps.ok_or("null under_back_ps")?,
        );

        let elems = [
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(c"POSITION".as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 0,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(c"TEXCOORD".as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 8,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(c"COLOR".as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                InputSlot: 0,
                AlignedByteOffset: 16,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
        ];
        let mut egui_layout = None;
        unsafe { device.CreateInputLayout(&elems, &egui_vs_bc, Some(&mut egui_layout)) }.map_err(|e| format!("CreateInputLayout: {e}"))?;
        let egui_layout = egui_layout.ok_or("null egui_layout")?;

        let make_cb = |size: usize| -> Result<ID3D11Buffer, String> {
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: size as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut buf = None;
            unsafe { device.CreateBuffer(&desc, None, Some(&mut buf)) }.map_err(|e| format!("CreateBuffer(cb): {e}"))?;
            buf.ok_or_else(|| "null cb".to_string())
        };
        let egui_cb = make_cb(std::mem::size_of::<EguiParams>())?;
        let post_cb = make_cb(std::mem::size_of::<PostParams>())?;

        // Premultiplied alpha blend state (exact match to Software::blend).
        let mut premul_desc = D3D11_BLEND_DESC::default();
        premul_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: BOOL(1),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend_premul = None;
        unsafe { device.CreateBlendState(&premul_desc, Some(&mut blend_premul)) }.map_err(|e| format!("CreateBlendState(premul): {e}"))?;
        let blend_premul = blend_premul.ok_or("null blend_premul")?;

        let mut replace_desc = D3D11_BLEND_DESC::default();
        replace_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: BOOL(0),
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut blend_replace = None;
        unsafe { device.CreateBlendState(&replace_desc, Some(&mut blend_replace)) }.map_err(|e| format!("CreateBlendState(replace): {e}"))?;
        let blend_replace = blend_replace.ok_or("null blend_replace")?;

        // Multiplicative mask blend (`dst *= src`): cuts rounded bottom corners in place without a full-frame copy.
        let mut mul_desc = D3D11_BLEND_DESC::default();
        mul_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: BOOL(1),
            SrcBlend: D3D11_BLEND_ZERO,
            DestBlend: D3D11_BLEND_SRC_COLOR,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ZERO,
            DestBlendAlpha: D3D11_BLEND_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend_mul = None;
        unsafe { device.CreateBlendState(&mul_desc, Some(&mut blend_mul)) }.map_err(|e| format!("CreateBlendState(mul): {e}"))?;
        let blend_mul = blend_mul.ok_or("null blend_mul")?;

        // Under-blend (`out = src * (1 - dst.a) + dst`): puts `SheetBack` behind the cut bottom corners in VR.
        let mut under_desc = D3D11_BLEND_DESC::default();
        under_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: BOOL(1),
            SrcBlend: D3D11_BLEND_INV_DEST_ALPHA,
            DestBlend: D3D11_BLEND_ONE,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_INV_DEST_ALPHA,
            DestBlendAlpha: D3D11_BLEND_ONE,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend_under = None;
        unsafe { device.CreateBlendState(&under_desc, Some(&mut blend_under)) }.map_err(|e| format!("CreateBlendState(under): {e}"))?;
        let blend_under = blend_under.ok_or("null blend_under")?;

        let rast_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            ScissorEnable: BOOL(1),
            DepthClipEnable: BOOL(0),
            ..Default::default()
        };
        let mut rasterizer = None;
        unsafe { device.CreateRasterizerState(&rast_desc, Some(&mut rasterizer)) }.map_err(|e| format!("CreateRasterizerState: {e}"))?;
        let rasterizer = rasterizer.ok_or("null rasterizer")?;

        let filters = [D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FILTER_MIN_MAG_MIP_POINT];
        let wraps = [D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_WRAP, D3D11_TEXTURE_ADDRESS_MIRROR];
        let mut samplers_vec = Vec::with_capacity(6);
        for filter in filters {
            for wrap in wraps {
                let sdesc = D3D11_SAMPLER_DESC {
                    Filter: filter,
                    AddressU: wrap,
                    AddressV: wrap,
                    AddressW: wrap,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                };
                let mut s = None;
                unsafe { device.CreateSamplerState(&sdesc, Some(&mut s)) }.map_err(|e| format!("CreateSamplerState: {e}"))?;
                samplers_vec.push(Some(s.ok_or("null sampler")?));
            }
        }
        let samplers: [Option<ID3D11SamplerState>; 6] = samplers_vec.try_into().map_err(|_| "samplers len")?;

        // Default 256x1 identity ramp texture (updated only when retro colour changes).
        let ident = ColorImage::new([256, 1], (0..256).map(|i| Color32::from_gray(i as u8)).collect());
        let ramp_tex = upload_full_texture(&device, &ident)?;

        Ok(Self {
            device,
            context,
            egui_vs,
            egui_ps,
            egui_layout,
            post_vs,
            post_ps,
            corner_ps,
            under_back_ps,
            egui_cb,
            post_cb,
            blend_premul,
            blend_replace,
            blend_mul,
            blend_under,
            rasterizer,
            samplers,
            vb: None,
            ib: None,
            ramp_tex,
            ramp_color: None,
            page_rt: None,
            page_rt_fresh: false,
            back_rt: None,
            page_bank: GpuTexBank::default(),
            back_bank: GpuTexBank::default(),
            last_page_sig: None,
            last_back_sig: None,
            last_page_post: None,
            pending_vr_page: None,
            pending_vr_free: Vec::new(),
            dst_rtvs: Vec::with_capacity(4),
            back_gen: 0,
            last_egui_cb: None,
            last_corner_cb: None,
            scratch_cmds: Vec::new(),
        })
    }

    /// Forces the next rendered frame to redraw even if signatures match (e.g. after resize or swapchain recreation).
    pub(crate) fn invalidate_page(&mut self) {
        self.last_page_sig = None;
    }

    /// Releases cached render target views for destination swap-chain/VR textures (MUST be called before DXGI `ResizeBuffers`).
    pub(crate) fn clear_dst_rtvs(&mut self) {
        self.dst_rtvs.clear();
        self.last_egui_cb = None;
        self.last_corner_cb = None;
    }

    fn dst_rtv(&mut self, dst_tex: &ID3D11Texture2D) -> Result<(ID3D11RenderTargetView, usize), String> {
        let key = dst_tex.as_raw();
        if let Some((idx, (_, rtv, _))) = self.dst_rtvs.iter().enumerate().find(|(_, (t, _, _))| t.as_raw() == key) {
            return Ok((rtv.clone(), idx));
        }
        let mut rtv = None;
        unsafe { self.device.CreateRenderTargetView(dst_tex, None, Some(&mut rtv)) }.map_err(|e| format!("dst RTV: {e}"))?;
        let rtv = rtv.ok_or("null dst RTV")?;
        if self.dst_rtvs.len() >= 4 {
            self.dst_rtvs.remove(0);
        }
        let idx = self.dst_rtvs.len();
        self.dst_rtvs.push((dst_tex.clone(), rtv.clone(), None));
        Ok((rtv, idx))
    }

    pub(crate) fn has_back(&self, px: [u32; 2]) -> bool {
        self.back_rt.as_ref().is_some_and(|rt| rt.size == px)
    }

    pub(crate) fn has_page(&self, px: [u32; 2]) -> bool {
        self.page_rt.as_ref().is_some_and(|rt| rt.size == px)
            || self.pending_vr_page.as_ref().is_some_and(|p| p.px == px)
    }

    /// Releases cached render targets when the sheet closes so idle VRAM stays minimal,
    /// while preserving texture banks for live egui contexts (egui only sends full textures once per context).
    pub(crate) fn clear_caches(&mut self) {
        self.page_rt = None;
        self.page_rt_fresh = false;
        self.back_rt = None;
        self.last_page_sig = None;
        self.last_back_sig = None;
        self.last_page_post = None;
        self.pending_vr_page = None;
        for id in self.pending_vr_free.drain(..) {
            self.page_bank.textures.remove(&id);
        }
        self.dst_rtvs.clear();
        self.last_egui_cb = None;
        self.last_corner_cb = None;
    }

    fn ensure_buffer_capacities(&mut self, v_count: usize, i_count: usize) -> Result<(), String> {
        let v_bytes = (v_count * std::mem::size_of::<Vertex>()).max(20);
        if self.vb.as_ref().is_none_or(|(_, cap)| *cap < v_bytes) {
            let cap = (v_bytes * 2).max(64 * 1024);
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: cap as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut buf = None;
            unsafe { self.device.CreateBuffer(&desc, None, Some(&mut buf)) }.map_err(|e| format!("CreateBuffer(vb): {e}"))?;
            self.vb = Some((buf.ok_or("null vb")?, cap));
        }
        let i_bytes = (i_count * std::mem::size_of::<u32>()).max(4);
        if self.ib.as_ref().is_none_or(|(_, cap)| *cap < i_bytes) {
            let cap = (i_bytes * 2).max(32 * 1024);
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: cap as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut buf = None;
            unsafe { self.device.CreateBuffer(&desc, None, Some(&mut buf)) }.map_err(|e| format!("CreateBuffer(ib): {e}"))?;
            self.ib = Some((buf.ok_or("null ib")?, cap));
        }
        Ok(())
    }

    fn upload_cb<T: Copy>(&self, cb: &ID3D11Buffer, value: &T) -> Result<(), String> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `cb` was created with `ByteWidth == size_of::<T>()` and `D3D11_USAGE_DYNAMIC`.
        unsafe {
            self.context.Map(cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)).map_err(|e| format!("Map(cb): {e}"))?;
            std::ptr::copy_nonoverlapping(std::ptr::from_ref(value).cast::<u8>(), mapped.pData.cast(), std::mem::size_of::<T>());
            self.context.Unmap(cb, 0);
        }
        Ok(())
    }

    fn ensure_ramp(&mut self, post: &PostSpec) -> Result<(), String> {
        if let (Some(color), Some(ramp)) = (post.retro_color, &post.ramp) {
            if self.ramp_color != Some(color) {
                let pixels: Vec<Color32> = ramp.iter().map(|&[r, g, b]| Color32::from_rgb(r, g, b)).collect();
                let img = ColorImage::new([256, 1], pixels);
                // SAFETY: 256x1 RGBA8 matches `ramp_tex`.
                unsafe {
                    self.context.UpdateSubresource(&self.ramp_tex.0, 0, None, img.pixels.as_ptr().cast(), 256 * 4, 0);
                }
                self.ramp_color = Some(color);
            }
        }
        Ok(())
    }

    /// Renders `primitives` into `rtv` at `(0, vp_top)` of size `px` using textures from `bank`.
    /// When `clear` is `Some(c)`, clears `rtv` first; when `None`, caller guarantees an opaque full-rect backdrop.
    fn draw_egui(
        &mut self,
        rtv: &ID3D11RenderTargetView,
        px: [u32; 2],
        vp_top: u32,
        ppp: f32,
        clear: Option<Color32>,
        primitives: &[ClippedPrimitive],
        is_back: bool,
    ) -> Result<(), String> {
        let mut cmds = std::mem::take(&mut self.scratch_cmds);
        cmds.clear();
        let vp_top_i = vp_top as i32;
        let (mut total_verts, mut total_indices) = (0usize, 0usize);
        for (prim_idx, p) in primitives.iter().enumerate() {
            let Primitive::Mesh(mesh) = &p.primitive else { continue };
            if mesh.indices.is_empty() || mesh.vertices.is_empty() {
                continue;
            }
            let left = ((p.clip_rect.min.x * ppp).round().max(0.0) as i32).min(px[0] as i32);
            let top = ((p.clip_rect.min.y * ppp).round().max(0.0) as i32).min(px[1] as i32);
            let right = ((p.clip_rect.max.x * ppp).round().max(0.0) as i32).min(px[0] as i32);
            let bottom = ((p.clip_rect.max.y * ppp).round().max(0.0) as i32).min(px[1] as i32);
            if left >= right || top >= bottom {
                continue;
            }
            let scissor = RECT { left, top: top + vp_top_i, right, bottom: bottom + vp_top_i };
            let index_offset = total_indices as u32;
            let count = mesh.indices.len() as u32;
            let base_vertex = total_verts as i32;
            total_verts += mesh.vertices.len();
            total_indices += mesh.indices.len();
            cmds.push(DrawCmd { prim_idx, tex: mesh.texture_id, scissor, index_offset, index_count: count, base_vertex });
        }

        if let Some(clear) = clear {
            let clear_rgba = [clear.r() as f32 / 255.0, clear.g() as f32 / 255.0, clear.b() as f32 / 255.0, clear.a() as f32 / 255.0];
            // SAFETY: valid D3D11 render target view.
            unsafe {
                self.context.ClearRenderTargetView(rtv, &clear_rgba);
            }
        }
        if cmds.is_empty() {
            self.scratch_cmds = cmds;
            return Ok(());
        }

        let res = (|| -> Result<(), String> {
            self.ensure_buffer_capacities(total_verts, total_indices)?;
            // Zero-copy staging: memcpy raw vertices and raw indices straight into mapped dynamic D3D11 buffers,
            // using `DrawIndexed`'s `BaseVertexLocation` so CPU never rewrites indices.
            {
                let vb = &self.vb.as_ref().unwrap().0;
                let ib = &self.ib.as_ref().unwrap().0;
                // SAFETY: `vb` and `ib` capacities >= `total_verts * 20` and `total_indices * 4`.
                unsafe {
                    let mut mv = D3D11_MAPPED_SUBRESOURCE::default();
                    let mut mi = D3D11_MAPPED_SUBRESOURCE::default();
                    self.context.Map(vb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mv)).map_err(|e| format!("Map(vb): {e}"))?;
                    if let Err(e) = self.context.Map(ib, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mi)) {
                        self.context.Unmap(vb, 0);
                        return Err(format!("Map(ib): {e}"));
                    }
                    let mut v_dst = mv.pData.cast::<Vertex>();
                    let mut i_dst = mi.pData.cast::<u32>();
                    for cmd in &cmds {
                        let Primitive::Mesh(mesh) = &primitives[cmd.prim_idx].primitive else { continue };
                        let vn = mesh.vertices.len();
                        let in_len = mesh.indices.len();
                        std::ptr::copy_nonoverlapping(mesh.vertices.as_ptr(), v_dst, vn);
                        std::ptr::copy_nonoverlapping(mesh.indices.as_ptr(), i_dst, in_len);
                        v_dst = v_dst.add(vn);
                        i_dst = i_dst.add(in_len);
                    }
                    self.context.Unmap(ib, 0);
                    self.context.Unmap(vb, 0);
                }
            }
            let cb_key = (px, ppp.to_bits());
            if self.last_egui_cb != Some(cb_key) {
                self.upload_cb(&self.egui_cb, &EguiParams { inv_size: [1.0 / px[0].max(1) as f32, 1.0 / px[1].max(1) as f32], ppp, pad: 0.0 })?;
                self.last_egui_cb = Some(cb_key);
            }

            let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: vp_top as f32, Width: px[0] as f32, Height: px[1] as f32, MinDepth: 0.0, MaxDepth: 1.0 };
            let stride = std::mem::size_of::<Vertex>() as u32;
            let offset = 0u32;
            let vb = self.vb.as_ref().unwrap().0.clone();
            let ib = self.ib.as_ref().unwrap().0.clone();
            let bank = if is_back { &self.back_bank } else { &self.page_bank };

            // SAFETY: all pipeline objects belong to `self.device` and stay alive through the draws.
            unsafe {
                self.context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                self.context.OMSetBlendState(&self.blend_premul, None, 0xffff_ffff);
                self.context.RSSetState(&self.rasterizer);
                self.context.RSSetViewports(Some(&[vp]));
                self.context.IASetInputLayout(&self.egui_layout);
                self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                self.context.IASetVertexBuffers(0, 1, Some(&Some(vb)), Some(&stride), Some(&offset));
                self.context.IASetIndexBuffer(&ib, DXGI_FORMAT_R32_UINT, 0);
                self.context.VSSetShader(&self.egui_vs, None);
                self.context.VSSetConstantBuffers(0, Some(&[Some(self.egui_cb.clone())]));
                self.context.PSSetShader(&self.egui_ps, None);

                let mut last_scissor: Option<RECT> = None;
                let mut last_tex: Option<TextureId> = None;
                let mut last_sampler: Option<usize> = None;
                for cmd in &cmds {
                    let Some(tex) = bank.textures.get(&cmd.tex) else { continue };
                    if last_scissor != Some(cmd.scissor) {
                        self.context.RSSetScissorRects(Some(&[cmd.scissor]));
                        last_scissor = Some(cmd.scissor);
                    }
                    if last_tex != Some(cmd.tex) {
                        self.context.PSSetShaderResources(0, Some(std::slice::from_ref(&tex.srv)));
                        last_tex = Some(cmd.tex);
                    }
                    if last_sampler != Some(tex.sampler_idx) {
                        self.context.PSSetSamplers(0, Some(&self.samplers[tex.sampler_idx..tex.sampler_idx + 1]));
                        last_sampler = Some(tex.sampler_idx);
                    }
                    self.context.DrawIndexed(cmd.index_count, cmd.index_offset, cmd.base_vertex);
                }
                // Unbind SRV so the same RT can be bound later without D3D11 hazard warnings.
                self.context.PSSetShaderResources(0, Some(&[None]));
            }
            Ok(())
        })();
        self.scratch_cmds = cmds;
        res
    }

    /// Clips the two bottom corners of a directly-rendered sheet in place (~33x33 px each) using
    /// `ps_corner` + multiplicative blending, and optionally composites `back_srv` underneath those
    /// two corners in VR so antialiased edges match `(page * m) over back` exactly.
    fn run_corner_pass(
        &mut self,
        dst_rtv: &ID3D11RenderTargetView,
        page_px: [u32; 2],
        top_y: u32,
        post: &PostSpec,
        under_back_srv: Option<&ID3D11ShaderResourceView>,
    ) -> Result<(), String> {
        let foot = 576.0 + (Zone::SheetBack.units().max.y - Zone::Takeover.units().max.y) / panels::PAGE_TO_SHEET;
        let radius = panels::look::sheet_radius() / panels::PAGE_TO_SHEET;
        let cut = retro::SHEET_CUT / panels::PAGE_TO_SHEET;
        let flags = 1u32 | if post.retro_cut { 2 } else { 0 };
        let cb_key = (page_px, post.zoom.max(0.01).to_bits(), flags, top_y);
        if self.last_corner_cb != Some(cb_key) {
            let params = PostParams {
                size_zoom_alpha: [page_px[0] as f32, page_px[1] as f32, post.zoom.max(0.01), 1.0],
                sheet_geom: [foot, radius, cut, flags as f32],
                counts: [0, top_y, 0, 0],
                keep_rects: [[0.0; 4]; MAX_KEEP_RECTS],
            };
            self.upload_cb(&self.post_cb, &params)?;
            self.last_corner_cb = Some(cb_key);
        }

        let reach = ((panels::look::sheet_radius().max(retro::SHEET_CUT) / panels::PAGE_TO_SHEET) * post.zoom).ceil() as i32 + 2;
        let (w, h, ty) = (page_px[0] as i32, page_px[1] as i32, top_y as i32);
        let y0 = (ty + h - reach).max(ty);
        let y1 = ty + h;
        let left_scissor = RECT { left: 0, top: y0, right: reach.min(w), bottom: y1 };
        let right_scissor = RECT { left: (w - reach).max(0), top: y0, right: w, bottom: y1 };
        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: top_y as f32,
            Width: page_px[0] as f32,
            Height: page_px[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        // SAFETY: valid D3D11 pipeline resources owned by `self.device`.
        unsafe {
            self.context.OMSetRenderTargets(Some(&[Some(dst_rtv.clone())]), None);
            self.context.OMSetBlendState(&self.blend_mul, None, 0xffff_ffff);
            self.context.RSSetState(&self.rasterizer);
            self.context.RSSetViewports(Some(&[vp]));
            self.context.IASetInputLayout(None);
            self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.post_vs, None);
            self.context.PSSetShader(&self.corner_ps, None);
            self.context.PSSetConstantBuffers(0, Some(&[Some(self.post_cb.clone())]));
            if left_scissor.left < left_scissor.right && left_scissor.top < left_scissor.bottom {
                self.context.RSSetScissorRects(Some(&[left_scissor]));
                self.context.Draw(3, 0);
            }
            if right_scissor.left < right_scissor.right && right_scissor.top < right_scissor.bottom {
                self.context.RSSetScissorRects(Some(&[right_scissor]));
                self.context.Draw(3, 0);
            }
            if let Some(back_srv) = under_back_srv {
                self.context.OMSetBlendState(&self.blend_under, None, 0xffff_ffff);
                self.context.PSSetShader(&self.under_back_ps, None);
                self.context.PSSetShaderResources(0, Some(&[Some(back_srv.clone())]));
                if left_scissor.left < left_scissor.right && left_scissor.top < left_scissor.bottom {
                    self.context.RSSetScissorRects(Some(&[left_scissor]));
                    self.context.Draw(3, 0);
                }
                if right_scissor.left < right_scissor.right && right_scissor.top < right_scissor.bottom {
                    self.context.RSSetScissorRects(Some(&[right_scissor]));
                    self.context.Draw(3, 0);
                }
                self.context.PSSetShaderResources(0, Some(&[None]));
            }
            self.context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    fn run_post_pass(
        &mut self,
        dst_rtv: &ID3D11RenderTargetView,
        src_srv: &ID3D11ShaderResourceView,
        src_px: [u32; 2],
        dst_vp: D3D11_VIEWPORT,
        blend: bool,
        post: &PostSpec,
    ) -> Result<(), String> {
        self.last_corner_cb = None;
        let foot = 576.0 + (Zone::SheetBack.units().max.y - Zone::Takeover.units().max.y) / panels::PAGE_TO_SHEET;
        let radius = panels::look::sheet_radius() / panels::PAGE_TO_SHEET;
        let cut = retro::SHEET_CUT / panels::PAGE_TO_SHEET;
        let mut flags = 0u32;
        if post.cut_corners {
            flags |= 1;
        }
        if post.retro_cut {
            flags |= 2;
        }
        if post.ramp.is_some() {
            flags |= 4;
        }
        let mut keep_rects = [[0.0f32; 4]; MAX_KEEP_RECTS];
        let count = post.keep_rects.len().min(MAX_KEEP_RECTS);
        for (dst, r) in keep_rects.iter_mut().zip(post.keep_rects.iter().take(count)) {
            *dst = [r.left() * post.zoom, r.top() * post.zoom, r.right() * post.zoom, r.bottom() * post.zoom];
        }
        let params = PostParams {
            size_zoom_alpha: [src_px[0] as f32, src_px[1] as f32, post.zoom.max(0.01), post.alpha as f32 / 255.0],
            sheet_geom: [foot, radius, cut, flags as f32],
            counts: [count as u32, 0, 0, 0],
            keep_rects,
        };
        self.upload_cb(&self.post_cb, &params)?;

        let scissor = RECT {
            left: dst_vp.TopLeftX as i32,
            top: dst_vp.TopLeftY as i32,
            right: (dst_vp.TopLeftX + dst_vp.Width) as i32,
            bottom: (dst_vp.TopLeftY + dst_vp.Height) as i32,
        };
        let blend_state = if blend { &self.blend_premul } else { &self.blend_replace };
        // SAFETY: valid D3D11 pipeline resources owned by `self.device`.
        unsafe {
            self.context.OMSetRenderTargets(Some(&[Some(dst_rtv.clone())]), None);
            self.context.OMSetBlendState(blend_state, None, 0xffff_ffff);
            self.context.RSSetState(&self.rasterizer);
            self.context.RSSetViewports(Some(&[dst_vp]));
            self.context.RSSetScissorRects(Some(&[scissor]));
            self.context.IASetInputLayout(None);
            self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.post_vs, None);
            self.context.PSSetShader(&self.post_ps, None);
            self.context.PSSetConstantBuffers(0, Some(&[Some(self.post_cb.clone())]));
            self.context.PSSetShaderResources(0, Some(&[Some(src_srv.clone()), Some(self.ramp_tex.1.clone())]));
            // Point-clamp sampler (index 3 = nearest + clamp).
            self.context.PSSetSamplers(0, Some(&self.samplers[3..4]));
            self.context.Draw(3, 0);
            self.context.PSSetShaderResources(0, Some(&[None, None]));
            self.context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Renders a tessellated `Takeover` frame onto a Desktop swap-chain back buffer (`dst_tex`, BGRA8 premultiplied).
    /// Returns `Ok(true)` if the frame differed from the last rendered signature (caller should `Present`), or `Ok(false)` if unchanged.
    pub(crate) fn render_desktop_sheet(
        &mut self,
        canvas: &Canvas,
        mut frame: TessellatedFrame,
        post: &PostSpec,
        dst_tex: &ID3D11Texture2D,
        force: bool,
    ) -> Result<bool, String> {
        let px = canvas.pixel_size();
        self.page_bank.bind_canvas(canvas, &mut frame.textures_delta);
        self.page_bank.set_picture_look(&self.device, frame.picture_look)?;
        self.page_bank.apply_deltas(&self.device, &self.context, &mut frame.textures_delta)?;
        self.page_bank.ensure_font_atlas(&self.device, canvas.ctx())?;

        let sig = if force || post.skip_sig {
            None
        } else {
            let s = frame_signature(px, frame.pixels_per_point, Color32::TRANSPARENT, &frame.primitives, |id| self.page_bank.version_of(id), post.hash());
            if self.last_page_sig.as_ref() == Some(&s) {
                self.page_bank.free_textures(&mut frame.textures_delta);
                return Ok(false);
            }
            Some(s)
        };

        let (dst_rtv, _) = self.dst_rtv(dst_tex)?;
        if post.ramp.is_none() && post.alpha == 255 {
            // Single-pass Modern look at full opacity: render straight into the swap-chain back buffer
            // and mask only the two ~33x33 bottom corners (saves intermediate RT + 1.1M-pixel post pass).
            let clear = if has_full_opaque_backdrop(&frame.primitives, px, frame.pixels_per_point, &self.page_bank) { None } else { Some(Color32::TRANSPARENT) };
            self.draw_egui(&dst_rtv, px, 0, frame.pixels_per_point, clear, &frame.primitives, false)?;
            self.page_bank.free_textures(&mut frame.textures_delta);
            if post.cut_corners {
                self.run_corner_pass(&dst_rtv, px, 0, post, None)?;
            } else {
                unsafe { self.context.OMSetRenderTargets(None, None); }
            }
            self.page_rt_fresh = false;
            self.last_page_sig = sig;
            self.last_page_post = Some(post.clone());
            return Ok(true);
        }

        if self.page_rt.as_ref().is_none_or(|rt| rt.size != px) {
            self.page_rt = Some(RenderTarget::new(&self.device, px[0], px[1])?);
        }
        self.ensure_ramp(post)?;

        let rtv = self.page_rt.as_ref().unwrap().rtv.clone();
        let clear = if has_full_opaque_backdrop(&frame.primitives, px, frame.pixels_per_point, &self.page_bank) { None } else { Some(Color32::TRANSPARENT) };
        self.draw_egui(&rtv, px, 0, frame.pixels_per_point, clear, &frame.primitives, false)?;
        self.page_bank.free_textures(&mut frame.textures_delta);

        let src_srv = self.page_rt.as_ref().unwrap().srv.clone();
        let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: px[0] as f32, Height: px[1] as f32, MinDepth: 0.0, MaxDepth: 1.0 };
        self.run_post_pass(&dst_rtv, &src_srv, px, vp, false, post)?;
        self.page_rt_fresh = true;
        self.last_page_sig = sig;
        self.last_page_post = Some(post.clone());
        Ok(true)
    }

    /// Re-runs only the lightweight post-pass from the cached `page_rt` into `dst_tex` (e.g. during window appear alpha fade
    /// when sheet content hasn't changed).
    pub(crate) fn re_post_desktop_sheet(&mut self, post: &PostSpec, dst_tex: &ID3D11Texture2D) -> Result<bool, String> {
        if !self.page_rt_fresh {
            return Ok(false);
        }
        let Some(rt) = self.page_rt.as_ref() else { return Ok(false) };
        let px = rt.size;
        let src_srv = rt.srv.clone();
        self.ensure_ramp(post)?;
        let (dst_rtv, _) = self.dst_rtv(dst_tex)?;
        let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: px[0] as f32, Height: px[1] as f32, MinDepth: 0.0, MaxDepth: 1.0 };
        self.run_post_pass(&dst_rtv, &src_srv, px, vp, false, post)?;
        if let Some(sig) = self.last_page_sig.as_mut() {
            sig.post_hash = post.hash();
        }
        self.last_page_post = Some(post.clone());
        Ok(true)
    }

    /// Re-runs the cached desktop sheet post-pass with a new appear `alpha` (preserving `keep_rects` and `ramp`).
    pub(crate) fn re_post_desktop_alpha(&mut self, alpha: u8, dst_tex: &ID3D11Texture2D) -> Result<bool, String> {
        let Some(mut post) = self.last_page_post.clone() else { return Ok(false) };
        if post.alpha == alpha {
            return Ok(false);
        }
        post.alpha = alpha;
        self.re_post_desktop_sheet(&post, dst_tex)
    }

    /// Reads back the last rendered desktop sheet at `alpha` as premultiplied BGRA8 (on-demand for mismatch reports).
    pub(crate) fn readback_last_desktop_bgra(&mut self, alpha: u8) -> Option<([u32; 2], Vec<u8>)> {
        if !self.page_rt_fresh {
            return None;
        }
        let mut post = self.last_page_post.clone()?;
        post.alpha = alpha;
        self.readback_desktop_bgra(&post)
    }

    /// Updates the cached GPU `SheetBack` render target (VR) only when `SheetBack` changes.
    /// Returns `Ok(true)` if `SheetBack` was redrawn.
    pub(crate) fn update_vr_back(
        &mut self,
        canvas: &Canvas,
        mut frame: TessellatedFrame,
        post: &PostSpec,
    ) -> Result<bool, String> {
        let px = canvas.pixel_size();
        self.back_bank.bind_canvas(canvas, &mut frame.textures_delta);
        self.back_bank.set_picture_look(&self.device, frame.picture_look)?;
        self.back_bank.apply_deltas(&self.device, &self.context, &mut frame.textures_delta)?;
        self.back_bank.ensure_font_atlas(&self.device, canvas.ctx())?;

        let sig = frame_signature(px, frame.pixels_per_point, Color32::TRANSPARENT, &frame.primitives, |id| self.back_bank.version_of(id), post.hash());
        if self.last_back_sig.as_ref() == Some(&sig) && self.back_rt.as_ref().is_some_and(|rt| rt.size == px) {
            self.back_bank.free_textures(&mut frame.textures_delta);
            return Ok(false);
        }

        // Draw into a temp RT if Retro ramp is active, else straight into `back_rt`.
        let temp = if post.ramp.is_some() { Some(RenderTarget::new(&self.device, px[0], px[1])?) } else { None };
        if self.back_rt.as_ref().is_none_or(|rt| rt.size != px) {
            self.back_rt = Some(RenderTarget::new(&self.device, px[0], px[1])?);
            self.dst_rtvs.clear();
        }
        if let Some(temp) = temp {
            self.ensure_ramp(post)?;
            self.draw_egui(&temp.rtv, px, 0, frame.pixels_per_point, Some(Color32::TRANSPARENT), &frame.primitives, true)?;
            self.back_bank.free_textures(&mut frame.textures_delta);
            let dst_rtv = self.back_rt.as_ref().unwrap().rtv.clone();
            let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: px[0] as f32, Height: px[1] as f32, MinDepth: 0.0, MaxDepth: 1.0 };
            self.run_post_pass(&dst_rtv, &temp.srv, px, vp, false, post)?;
        } else {
            let rtv = self.back_rt.as_ref().unwrap().rtv.clone();
            self.draw_egui(&rtv, px, 0, frame.pixels_per_point, Some(Color32::TRANSPARENT), &frame.primitives, true)?;
            self.back_bank.free_textures(&mut frame.textures_delta);
        }
        self.last_back_sig = Some(sig);
        self.back_gen = self.back_gen.wrapping_add(1).max(1);
        Ok(true)
    }

    /// Updates the cached GPU `Takeover` page state (VR) only when `Takeover` changes.
    /// In Modern look with an opaque full-page backdrop, stashes the primitives for direct single-pass
    /// rendering inside [`Self::compose_vr_sheet`] (zero intermediate `page_rt` pass).
    /// Returns `Ok(true)` if `Takeover` changed.
    pub(crate) fn update_vr_page(
        &mut self,
        canvas: &Canvas,
        mut frame: TessellatedFrame,
        post: &PostSpec,
    ) -> Result<bool, String> {
        let px = canvas.pixel_size();
        for id in self.pending_vr_free.drain(..) {
            self.page_bank.textures.remove(&id);
        }
        self.page_bank.bind_canvas(canvas, &mut frame.textures_delta);
        self.page_bank.set_picture_look(&self.device, frame.picture_look)?;
        self.page_bank.apply_deltas(&self.device, &self.context, &mut frame.textures_delta)?;
        self.page_bank.ensure_font_atlas(&self.device, canvas.ctx())?;

        let sig = if post.skip_sig || !self.has_page(px) {
            None
        } else {
            let s = frame_signature(px, frame.pixels_per_point, Color32::TRANSPARENT, &frame.primitives, |id| self.page_bank.version_of(id), post.hash());
            if self.last_page_sig.as_ref() == Some(&s) {
                self.page_bank.free_textures(&mut frame.textures_delta);
                return Ok(false);
            }
            Some(s)
        };

        if post.ramp.is_none() && post.alpha == 255 && has_full_opaque_backdrop(&frame.primitives, px, frame.pixels_per_point, &self.page_bank) {
            self.pending_vr_free.extend(frame.textures_delta.free.drain());
            self.pending_vr_page = Some(PendingVrPage {
                px,
                ppp: frame.pixels_per_point,
                primitives: frame.primitives,
                post: post.clone(),
            });
            self.page_rt_fresh = false;
            self.last_page_sig = sig;
            self.last_page_post = Some(post.clone());
            return Ok(true);
        }

        self.pending_vr_page = None;
        if self.page_rt.as_ref().is_none_or(|rt| rt.size != px) {
            self.page_rt = Some(RenderTarget::new(&self.device, px[0], px[1])?);
        }
        let rtv = self.page_rt.as_ref().unwrap().rtv.clone();
        let clear = if has_full_opaque_backdrop(&frame.primitives, px, frame.pixels_per_point, &self.page_bank) { None } else { Some(Color32::TRANSPARENT) };
        self.draw_egui(&rtv, px, 0, frame.pixels_per_point, clear, &frame.primitives, false)?;
        self.page_bank.free_textures(&mut frame.textures_delta);
        self.page_rt_fresh = true;
        self.last_page_sig = sig;
        self.last_page_post = Some(post.clone());
        Ok(true)
    }

    /// Composes cached `SheetBack` + `Takeover` (at `y = top`) directly into SteamVR's
    /// double-buffered `dst_tex` on the GPU with zero CPU pixel copies.
    pub(crate) fn compose_vr_sheet(&mut self, dst_tex: &ID3D11Texture2D, top: u32) -> Result<(), String> {
        let back_rt = self.back_rt.as_ref().ok_or("no cached back_rt")?;
        let back_tex = back_rt.texture.clone();
        let back_srv = back_rt.srv.clone();
        let back_px = back_rt.size;
        let (dst_rtv, dst_idx) = self.dst_rtv(dst_tex)?;

        if self.pending_vr_page.is_some() {
            // Direct single-pass VR sheet composition: copy ONLY header (0..top) and footer
            // (top+page_h..back_h) from `back_tex` (and skip even those once this double-buffer
            // slot already holds the current `SheetBack` generation), draw egui straight into
            // `dst_tex` at y=top, and mask + under-blend ONLY the two ~33x33 bottom corners!
            let pending = self.pending_vr_page.take().unwrap();
            let page_px = pending.px;
            let sync_key = (self.back_gen, top, page_px);
            let need_copy = self.dst_rtvs.get(dst_idx).is_none_or(|e| e.2 != Some(sync_key));
            let res = (|| -> Result<(), String> {
                if need_copy {
                    // SAFETY: `back_tex` and `dst_tex` share identical dimensions and `R8G8B8A8_UNORM` format.
                    unsafe {
                        if top > 0 {
                            let head_box = D3D11_BOX { left: 0, top: 0, front: 0, right: back_px[0], bottom: top.min(back_px[1]), back: 1 };
                            self.context.CopySubresourceRegion(dst_tex, 0, 0, 0, 0, &back_tex, 0, Some(&head_box));
                        }
                        let bot_start = top + page_px[1];
                        if bot_start < back_px[1] {
                            let foot_box = D3D11_BOX { left: 0, top: bot_start, front: 0, right: back_px[0], bottom: back_px[1], back: 1 };
                            self.context.CopySubresourceRegion(dst_tex, 0, 0, bot_start, 0, &back_tex, 0, Some(&foot_box));
                        }
                    }
                    if let Some(entry) = self.dst_rtvs.get_mut(dst_idx) {
                        entry.2 = Some(sync_key);
                    }
                }
                self.draw_egui(&dst_rtv, page_px, top, pending.ppp, None, &pending.primitives, false)?;
                if pending.post.cut_corners {
                    self.run_corner_pass(&dst_rtv, page_px, top, &pending.post, Some(&back_srv))?;
                } else {
                    unsafe { self.context.OMSetRenderTargets(None, None); }
                }
                Ok(())
            })();
            self.pending_vr_page = Some(pending);
            return res;
        }

        let page_post = self.last_page_post.clone().ok_or("no cached page_post")?;
        let page_rt = self.page_rt.as_ref().ok_or("no cached page_rt")?;
        let page_px = page_rt.size;
        let page_srv = page_rt.srv.clone();
        self.ensure_ramp(&page_post)?;

        // SAFETY: `back_tex` and `dst_tex` share identical dimensions and `R8G8B8A8_UNORM` format.
        unsafe {
            self.context.CopyResource(dst_tex, &back_tex);
        }
        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: top as f32,
            Width: page_px[0] as f32,
            Height: page_px[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        self.run_post_pass(&dst_rtv, &page_srv, page_px, vp, true, &page_post)
    }

    /// Releases all GPU textures, render targets, and dynamic buffers when menus stay closed so idle VRAM drops near zero.
    pub(crate) fn clear_all_textures(&mut self) {
        self.page_bank.textures.clear();
        self.page_bank.canvas_id = 0;
        self.back_bank.textures.clear();
        self.back_bank.canvas_id = 0;
        self.vb = None;
        self.ib = None;
        self.scratch_cmds = Vec::new();
        self.clear_caches();
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(crate) fn ram_stats(&self) -> serde_json::Value {
        let (pb_n, pb_gpu, pb_plain) = self.page_bank.ram_stats();
        let (bb_n, bb_gpu, bb_plain) = self.back_bank.ram_stats();
        let page_rt_bytes = self.page_rt.as_ref().map_or(0usize, |rt| (rt.size[0] as usize) * (rt.size[1] as usize) * 4);
        let back_rt_bytes = self.back_rt.as_ref().map_or(0usize, |rt| (rt.size[0] as usize) * (rt.size[1] as usize) * 4);
        let vb_bytes = self.vb.as_ref().map_or(0usize, |(_, cap)| *cap * std::mem::size_of::<Vertex>());
        let ib_bytes = self.ib.as_ref().map_or(0usize, |(_, cap)| *cap * std::mem::size_of::<u32>());
        serde_json::json!({
            "page_bank_count": pb_n,
            "page_bank_gpu_bytes": pb_gpu,
            "page_bank_plain_cpu_bytes": pb_plain,
            "back_bank_count": bb_n,
            "back_bank_gpu_bytes": bb_gpu,
            "back_bank_plain_cpu_bytes": bb_plain,
            "page_rt_bytes": page_rt_bytes,
            "back_rt_bytes": back_rt_bytes,
            "vb_ib_bytes": vb_bytes + ib_bytes,
        })
    }

    /// On-demand readback of the cached desktop sheet as premultiplied BGRA8 (used ONLY for menu mismatch screenshots
    /// or test screenshot dumps, never during normal rendering).
    pub(crate) fn readback_desktop_bgra(&mut self, post: &PostSpec) -> Option<([u32; 2], Vec<u8>)> {
        let rt = self.page_rt.as_ref()?;
        let [w, h] = rt.size;
        let src_srv = rt.srv.clone();
        self.ensure_ramp(post).ok()?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut bgra_tex: Option<ID3D11Texture2D> = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut bgra_tex)) }.ok()?;
        let bgra_tex = bgra_tex?;
        let mut rtv = None;
        unsafe { self.device.CreateRenderTargetView(&bgra_tex, None, Some(&mut rtv)) }.ok()?;
        let rtv = rtv?;
        let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 };
        self.run_post_pass(&rtv, &src_srv, [w, h], vp, false, post).ok()?;
        self.readback_bgra(&bgra_tex, [w, h]).map(|bytes| ([w, h], bytes))
    }

    /// On-demand readback of a BGRA8 texture (used ONLY when the user presses a Menu Mismatch report button).
    pub(crate) fn readback_bgra(&self, tex: &ID3D11Texture2D, size: [u32; 2]) -> Option<Vec<u8>> {
        let [w, h] = size;
        if w == 0 || h == 0 {
            return None;
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut staging)) }.ok()?;
        let staging = staging?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: staging matches `tex` dimensions/format; unmapped before return.
        unsafe {
            self.context.CopyResource(&staging, tex);
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
            let pitch = mapped.RowPitch as usize;
            let row_bytes = w as usize * 4;
            let mut out = vec![0u8; row_bytes * h as usize];
            let src = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * h as usize);
            for y in 0..h as usize {
                out[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(&src[y * pitch..y * pitch + row_bytes]);
            }
            self.context.Unmap(&staging, 0);
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    /// The shaders compiled ahead are what the source compiles to today, byte for byte. When this fails the source changed: the bytes it prints go
    /// into `gpu_sheet_dxbc.rs`.
    #[test]
    fn the_shaders_compiled_ahead_are_the_source_s() {
        use super::super::gpu_sheet_dxbc::*;
        let mut mismatched = Vec::new();
        for (entry, target, ahead) in [
            (c"vs_egui", c"vs_4_0", VS_EGUI_DXBC),
            (c"ps_egui", c"ps_4_0", PS_EGUI_DXBC),
            (c"vs_post", c"vs_4_0", VS_POST_DXBC),
            (c"ps_post", c"ps_4_0", PS_POST_DXBC),
            (c"ps_corner", c"ps_4_0", PS_CORNER_DXBC),
            (c"ps_under_back", c"ps_4_0", PS_UNDER_BACK_DXBC),
        ] {
            let compiled = super::compile_hlsl(entry, target).expect("d3dcompiler_47 is on every Windows this runs on");
            if compiled != ahead {
                eprintln!("{entry:?} changed; now: {compiled:#04x?}");
                mismatched.push(entry);
            }
        }
        assert!(mismatched.is_empty(), "mismatched DXBC: {mismatched:?}");
    }

    use super::*;

    #[test]
    fn the_software_switch_reads_any_value_but_zero_or_empty_as_on() {
        use std::ffi::OsStr;
        assert!(!switch_says_off(None));
        assert!(!switch_says_off(Some(OsStr::new(""))));
        assert!(!switch_says_off(Some(OsStr::new("0"))));
        assert!(switch_says_off(Some(OsStr::new("1"))));
        assert!(switch_says_off(Some(OsStr::new("yes"))));
    }
    use egui::{pos2, vec2};
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
    use windows::Win32::Graphics::Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION};

    fn test_device() -> Option<(ID3D11Device, ID3D11DeviceContext)> {
        for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            let (mut dev, mut ctx) = (None, None);
            let ok = unsafe {
                D3D11CreateDevice(None, driver, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))
            };
            if ok.is_ok() {
                if let (Some(d), Some(c)) = (dev, ctx) {
                    return Some((d, c));
                }
            }
        }
        None
    }

    fn bgra_rt(device: &ID3D11Device, w: u32, h: u32) -> ID3D11Texture2D {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }.unwrap();
        tex.unwrap()
    }

    #[test]
    fn d3d11_sheet_renderer_compiles_renders_cuts_corners_and_skips_unchanged() {
        let Some((dev, ctx)) = test_device() else { return };
        let mut gpu = GpuSheetRenderer::new(dev.clone(), ctx).expect("D3D11 shader compile & pipeline init");
        let mut canvas = Canvas::zoomed(512, 288, 0.5);
        let dst = bgra_rt(&dev, 512, 288);
        let draw_solid = |color: Color32| {
            move |p: &egui::Painter| {
                p.rect_filled(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0)), 0.0, color);
            }
        };
        let post = PostSpec { cut_corners: true, retro_cut: false, ramp: None, retro_color: None, keep_rects: Vec::new(), zoom: 0.5, alpha: 255, skip_sig: false };

        let f1 = canvas.tessellate_frame(0.0, draw_solid(Color32::from_rgb(200, 80, 40)));
        assert!(gpu.render_desktop_sheet(&canvas, f1, &post, &dst, false).unwrap(), "first frame must render");

        let bgra = gpu.readback_bgra(&dst, [512, 288]).expect("readback");
        // Centre pixel must match BGRA = (40, 80, 200, 255).
        let mid = ((144 * 512 + 256) * 4) as usize;
        assert_eq!(&bgra[mid..mid + 4], &[40, 80, 200, 255], "centre pixel colour");
        // Very bottom-left corner (0, 287) is cut outside the sheet's rounded foot -> alpha 0.
        let corner = ((287 * 512) * 4) as usize;
        assert_eq!(bgra[corner + 3], 0, "bottom-left corner must be clipped transparent");

        // Identical second frame must skip GPU redraw completely.
        let f2 = canvas.tessellate_frame(0.016, draw_solid(Color32::from_rgb(200, 80, 40)));
        assert!(!gpu.render_desktop_sheet(&canvas, f2, &post, &dst, false).unwrap(), "identical frame must skip redraw");

        // Content change invalidates cache and re-renders.
        let f3 = canvas.tessellate_frame(0.032, draw_solid(Color32::from_rgb(30, 180, 90)));
        assert!(gpu.render_desktop_sheet(&canvas, f3, &post, &dst, false).unwrap(), "changed frame must re-render");
        let bgra2 = gpu.readback_bgra(&dst, [512, 288]).expect("readback 2");
        assert_eq!(&bgra2[mid..mid + 4], &[90, 180, 30, 255]);

        // Retro colour ramp invalidates cache even with unchanged content.
        let ramp = Arc::new(panels::retro_ramp([0, 255, 120]));
        let post_retro = PostSpec { cut_corners: true, retro_cut: true, ramp: Some(ramp), retro_color: Some([0, 255, 120]), keep_rects: Vec::new(), zoom: 0.5, alpha: 255, skip_sig: false };
        let f4 = canvas.tessellate_frame(0.048, draw_solid(Color32::from_rgb(30, 180, 90)));
        assert!(gpu.render_desktop_sheet(&canvas, f4, &post_retro, &dst, false).unwrap(), "look/retro change must re-render");
    }

    /// The sheet's shaders are compiled when the overlay starts, optimized (`D3DCOMPILE_OPTIMIZATION_LEVEL3`) in every build, so a debug test
    /// compiles exactly what a release build runs (0.3.11's black frames were FXC refusing only an optimized compile). Here on every adapter
    /// of this computer (the graphics card and the integrated one): the pipeline is made and a frame drawn and read back with its colour.
    #[test]
    fn the_sheet_pipeline_compiles_optimized_and_draws_on_every_adapter() {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
        // SAFETY: plain DXGI enumeration.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.expect("DXGI");
        use windows::core::Interface;
        let mut drew = 0;
        for i in 0.. {
            // SAFETY: as above; the loop ends at the first index without an adapter.
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else { break };
            let adapter: IDXGIAdapter1 = adapter;
            // SAFETY: a plain query.
            let desc = unsafe { adapter.GetDesc1() }.expect("its description");
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_string();
            let (mut dev, mut ctx) = (None, None);
            // SAFETY: a device on that adapter; out parameters valid.
            let made = unsafe { D3D11CreateDevice(&adapter.cast::<windows::Win32::Graphics::Dxgi::IDXGIAdapter>().expect("an adapter"), D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)) };
            let (Ok(()), Some(dev), Some(ctx)) = (made, dev, ctx) else {
                eprintln!("{name}: no D3D11 device here");
                continue;
            };
            let mut gpu = GpuSheetRenderer::new(dev.clone(), ctx).unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut canvas = Canvas::zoomed(256, 144, 0.25);
            let ramp = Arc::new(panels::retro_ramp([0, 255, 120]));
            for post in [
                PostSpec { cut_corners: true, retro_cut: false, ramp: None, retro_color: None, keep_rects: Vec::new(), zoom: 0.25, alpha: 255, skip_sig: false },
                PostSpec { cut_corners: true, retro_cut: true, ramp: Some(ramp), retro_color: Some([0, 255, 120]), keep_rects: vec![Rect::from_min_size(pos2(0.0, 0.0), vec2(8.0, 8.0))], zoom: 0.25, alpha: 200, skip_sig: false },
            ] {
                let dst = bgra_rt(&dev, 256, 144);
                let frame = canvas_frame_again(&mut canvas);
                gpu.render_desktop_sheet(&canvas, frame, &post, &dst, true).unwrap_or_else(|e| panic!("{name}: {e}"));
                let bgra = gpu.readback_bgra(&dst, [256, 144]).unwrap_or_else(|| panic!("{name}: read back"));
                let mid = (72 * 256 + 128) * 4;
                assert!(bgra[mid + 3] > 0 && bgra[mid..mid + 3].iter().any(|c| *c > 0), "{name}: the sheet drew nothing ({:?})", &bgra[mid..mid + 4]);
            }
            eprintln!("{name}: compiled and drew");
            drew += 1;
        }
        assert!(drew > 0 || std::env::var_os("CI").is_some(), "no hardware adapter drew the sheet");
    }

    /// Batch 1233: the menus closed for a while clear the bank (`vr::maybe_evict_idle`) and the page's canvas stays; egui sends a picture once,
    /// so the page opened again drew its pictures as nothing until the app started again. The same for a renderer made again on a new device.
    #[test]
    fn a_page_s_pictures_are_back_after_the_bank_was_cleared() {
        let Some((dev, ctx)) = test_device() else { return };
        let mut gpu = GpuSheetRenderer::new(dev.clone(), ctx.clone()).expect("the pipeline");
        let mut canvas = Canvas::zoomed(256, 144, 0.25);
        let red = Color32::from_rgb(220, 30, 20);
        let picture = canvas.ctx().load_texture("a world", ColorImage::filled([64, 36], red), egui::TextureOptions::LINEAR); // i18n: not shown (a test)
        let id = picture.id();
        let post = PostSpec { cut_corners: false, retro_cut: false, ramp: None, retro_color: None, keep_rects: Vec::new(), zoom: 0.25, alpha: 255, skip_sig: false };
        let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0));
        let frame = |canvas: &mut Canvas, time: f64| {
            canvas.tessellate_frame(time, |p: &egui::Painter| {
                p.rect_filled(whole, 0.0, Color32::BLACK);
                p.image(id, whole, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            })
        };
        let dst = bgra_rt(&dev, 256, 144);
        let mid = (72 * 256 + 128) * 4;
        let shown = |gpu: &mut GpuSheetRenderer, canvas: &Canvas, f: TessellatedFrame| {
            gpu.render_desktop_sheet(canvas, f, &post, &dst, true).expect("drawn");
            let bgra = gpu.readback_bgra(&dst, [256, 144]).expect("read back");
            [bgra[mid + 2], bgra[mid + 1], bgra[mid]]
        };
        let f = frame(&mut canvas, 0.0);
        assert_eq!(shown(&mut gpu, &canvas, f), [220, 30, 20], "the first time");
        gpu.clear_all_textures();
        let f = frame(&mut canvas, 1.0);
        assert_eq!(shown(&mut gpu, &canvas, f), [220, 30, 20], "after the bank was cleared");
        // The headset's page, the same bank.
        gpu.clear_all_textures();
        let f = frame(&mut canvas, 2.0);
        gpu.update_vr_page(&canvas, f, &post).expect("the page");
        assert!(gpu.page_bank.textures.contains_key(&id), "the headset's page has its picture");
        // A device made again: a renderer that never saw this canvas.
        let mut other = GpuSheetRenderer::new(dev.clone(), ctx).expect("the pipeline");
        let f = frame(&mut canvas, 3.0);
        assert_eq!(shown(&mut other, &canvas, f), [220, 30, 20], "on a renderer made again");
        // A picture let go of does not come back.
        drop(picture);
        let f = canvas_frame_again(&mut canvas);
        gpu.render_desktop_sheet(&canvas, f, &post, &dst, true).expect("drawn");
        gpu.clear_all_textures();
        let f = canvas_frame_again(&mut canvas);
        gpu.render_desktop_sheet(&canvas, f, &post, &dst, true).expect("drawn");
        assert!(!gpu.page_bank.textures.contains_key(&id), "freed");
    }

    fn canvas_frame_again(canvas: &mut Canvas) -> TessellatedFrame {
        canvas.tessellate_frame(0.0, |p: &egui::Painter| {
            p.rect_filled(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 576.0)), 0.0, Color32::from_rgb(200, 80, 40));
        })
    }

    /// What the two ways draw of one real sheet: the processor's (the layered window and SteamVR's raw pixels before) and the GPU's.
    fn both_ways(panels: &mut super::super::Panels, snap: &crate::state::Snapshot, gpu: &mut GpuSheetRenderer, dev: &ID3D11Device) -> ([u32; 2], Vec<u8>, Vec<u8>) {
        let time = 5.0;
        panels.clock = Some(time);
        if let Some(p) = panels.takeover.as_mut() {
            p.dirty = true;
            p.again = true;
        }
        panels.paint(snap, |_, _| {});
        let page = panels.takeover.as_ref().expect("a page");
        let px = page.px;
        let software = page.pixels().to_vec();
        if let Some(p) = panels.takeover.as_mut() {
            p.dirty = true;
        }
        let (frame, post) = panels.tessellate_takeover_gpu(snap, time, 255, true).expect("a GPU frame");
        let dst = bgra_rt(dev, px[0], px[1]);
        gpu.render_desktop_sheet(&panels.stage.canvas, frame, &post, &dst, true).expect("drawn");
        let mut rgba = gpu.readback_bgra(&dst, px).expect("read back");
        for c in rgba.chunks_exact_mut(4) {
            c.swap(0, 2);
        }
        (px, software, rgba)
    }

    /// The GPU sheet draws what the processor drew, to the level of a few pixels' edges, on real pages at several scroll offsets, in either look:
    /// text and its gamma, translucent grounds (premultiplied), pictures, the cut corners, rows clipped at the list's edges. With
    /// `ORBITERS_PARITY_OUT` set, both pictures and their difference are written there (premultiplied RGBA, the difference x8).
    #[test]
    fn the_gpu_sheet_draws_what_the_processor_drew() {
        use super::super::{zones, Panels, Sheet};
        use crate::overlay::orbit::zones::Around;
        let Some((dev, ctx)) = test_device() else { return };
        let mut gpu = GpuSheetRenderer::new(dev.clone(), ctx).expect("the pipeline");
        let out = std::env::var_os("ORBITERS_PARITY_OUT").map(std::path::PathBuf::from);
        let mut report = Vec::new();
        for retro in [false, true] {
            for (sheet, title) in [(Sheet::VideoHistory, "Video history"), (Sheet::Social, "Social"), (Sheet::All, "All tools"), (Sheet::Settings, "Settings"), (Sheet::Menu, "Avatar state")] {
                let mut settings = orbiters_core::settings::Settings::default();
                if retro {
                    settings.orbit.theme = orbiters_core::settings::MenuLook::Retro;
                }
                panels::set_style(&settings.orbit);
                let snap = crate::screenshot::idle_snapshot(&settings, &[]);
                let mut p = Panels::new(Arc::new(crate::screenshot::Still), 1.0, true).in_windows();
                p.history.stand_in(panels::history_sheet::sample(240, 1_800_000_000));
                for i in 0..40 {
                    p.stage.host.put_picture(&format!("sample{i:05}"), ColorImage::new([64, 36], vec![Color32::from_rgb((i * 6) as u8, 120, 255 - (i * 5) as u8); 64 * 36]));
                }
                let client = vec2(2560.0, 1440.0);
                (p.takeover_place, p.back_place) = zones::sheet_places(client, snap.settings.orbit.page_size(true));
                p.set_open(Some(Around::QuickMenu), zones::layout_as(Around::QuickMenu, client, false), &snap);
                if sheet == Sheet::Menu {
                    p.open_page(orbiters_n4n0_core::menu::Target::States, &snap);
                } else {
                    p.open_sheet(sheet, title, &snap);
                }
                for _ in 0..30 {
                    p.follow(&snap, 0);
                    p.menu_turn(&snap);
                    p.step_springs(0.05);
                    p.paint(&snap, |_, _| {});
                }
                for scroll in [0.0f32, 37.5, 410.0] {
                    p.gallery_to = scroll;
                    p.facts.gallery_scroll = scroll;
                    if sheet == Sheet::Menu {
                        assert_eq!(p.stage.host.menu.page, orbiters_n4n0_core::menu::Page::States);
                        p.facts.keep_pose = scroll != 0.0;
                        p.stage.host.dirty = true;
                    }
                    let ([w, h], soft, hard) = both_ways(&mut p, &snap, &mut gpu, &dev);
                    let (mut off, mut worst, mut sum) = (0usize, 0u8, 0u64);
                    let mut diff = vec![0u8; soft.len()];
                    for (k, (a, b)) in soft.iter().zip(&hard).enumerate() {
                        let d = a.abs_diff(*b);
                        worst = worst.max(d);
                        sum += u64::from(d);
                        diff[k] = if k % 4 == 3 { 255 } else { d.saturating_mul(8) };
                    }
                    for (a, b) in soft.chunks_exact(4).zip(hard.chunks_exact(4)) {
                        if a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 24) {
                            off += 1;
                        }
                    }
                    let n = (w * h) as usize;
                    let mean = sum as f64 / soft.len() as f64;
                    let line = format!("{sheet:?} retro {retro} scroll {scroll}: {w}x{h}, mean {mean:.3}, worst {worst}, {off} of {n} pixels off by more than 24 ({:.3}%)", off as f64 * 100.0 / n as f64);
                    eprintln!("{line}");
                    if let Some(dir) = &out {
                        let _ = std::fs::create_dir_all(dir);
                        let name = format!("{sheet:?}-{}-{scroll}", if retro { "retro" } else { "modern" });
                        for (what, px) in [("cpu", &soft), ("gpu", &hard), ("diff", &diff)] {
                            let _ = image::save_buffer(dir.join(format!("{name}-{what}.png")), px, w, h, image::ExtendedColorType::Rgba8);
                        }
                    }
                    report.push((line, mean, off as f64 / n as f64));
                }
                panels::set_style(&orbiters_core::settings::Settings::default().orbit);
            }
        }
        if let Some(dir) = &out {
            let _ = std::fs::write(dir.join("report.txt"), report.iter().map(|r| r.0.clone()).collect::<Vec<_>>().join("\n"));
        }
        for (line, mean, off) in &report {
            assert!(*mean < 1.5 && *off < 0.005, "the GPU sheet differs from the processor's: {line}");
        }
    }
}
