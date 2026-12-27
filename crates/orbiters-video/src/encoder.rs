//! Windows Media Foundation H.264 + AAC Fragmented MP4 encoder with D3D11 GPU crop/scale/NV12 conversion.
//!
//! Uses only built-in Windows OS components via Microsoft's `windows` crate (MIT / Apache-2.0): no GPL or LGPL code.
//! Hardware encoding (NVENC, AMD AMF, Intel Quick Sync) is requested via `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS`
//! and `MF_SINK_WRITER_D3D_MANAGER`; if unavailable, Media Foundation falls back transparently to Windows' built-in
//! H.264 software encoder. Output defaults to Fragmented MP4 (`MFTranscodeContainerType_FMPEG4`) so recordings
//! interrupted mid-stream remain playable.

use crate::mixer::{CHANNELS, SAMPLE_RATE};
use anyhow::{anyhow, Context};
use orbiters_core::video::CropRect;
use std::mem::ManuallyDrop;
use std::path::Path;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8X8_TYPELESS, DXGI_FORMAT_B8G8R8X8_UNORM, DXGI_FORMAT_NV12,
    DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};


pub use crate::encoding::{EncodeStats, EncoderConfig};

/// RAII guard for `MFStartup` / `MFShutdown`.
pub(crate) struct MfGuard(std::marker::PhantomData<std::rc::Rc<()>>);

impl MfGuard {
    pub(crate) fn init() -> anyhow::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(e).context("MFStartup");
            } // i18n: not shown
        }
        Ok(Self(std::marker::PhantomData))
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

#[inline]
pub(crate) fn pack_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

/// Creates a D3D11 hardware device with BGRA + Video support and multithread protection enabled.
pub fn create_video_device() -> anyhow::Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels: [D3D_FEATURE_LEVEL; 2] = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    let mut device = None;
    let mut context = None;
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
    let res = unsafe {
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))
    };
    if res.is_err() {
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("D3D11CreateDevice")?; // i18n: not shown
        }
    }
    let device = device.ok_or_else(|| anyhow!("D3D11CreateDevice returned no device"))?; // i18n: not shown
    let context = context.ok_or_else(|| anyhow!("D3D11CreateDevice returned no context"))?; // i18n: not shown
    enable_multithread(&context);
    Ok((device, context))
}

/// Enables D3D11 immediate-context multithread protection (required when sharing a device with Media Foundation).
pub(crate) fn enable_multithread(context: &ID3D11DeviceContext) {
    if let Ok(mt) = context.cast::<ID3D11Multithread>() {
        unsafe {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
}

/// GPU video processor: crops, resizes, and converts BGRA/RGBA `ID3D11Texture2D` directly to NV12 on the GPU.
struct GpuConverter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    src_w: u32,
    src_h: u32,
    out_w: u32,
    out_h: u32,
    /// Optional typed copy texture when the input texture has a typeless format (e.g. Spout `R8G8B8A8_TYPELESS`).
    typed_copy: Option<(ID3D11Texture2D, DXGI_FORMAT, u32, u32)>,
    frame_index: u32,
}

impl GpuConverter {
    fn new(device: ID3D11Device, context: ID3D11DeviceContext, src_w: u32, src_h: u32, out_w: u32, out_h: u32) -> anyhow::Result<Self> {
        let video_device: ID3D11VideoDevice = device.cast().context("ID3D11VideoDevice")?; // i18n: not shown
        let video_context: ID3D11VideoContext = context.cast().context("ID3D11VideoContext")?; // i18n: not shown
        let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            InputWidth: src_w,
            InputHeight: src_h,
            OutputFrameRate: windows::Win32::Graphics::Dxgi::Common::DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
            OutputWidth: out_w,
            OutputHeight: out_h,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let enumerator = unsafe { video_device.CreateVideoProcessorEnumerator(&content_desc) }.context("CreateVideoProcessorEnumerator")?; // i18n: not shown
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0) }.context("CreateVideoProcessor")?; // i18n: not shown

        let colors: ID3D11VideoContext1 = video_context.cast()?;
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709};
        let black = D3D11_VIDEO_COLOR {
            Anonymous: D3D11_VIDEO_COLOR_0 {
                RGBA: D3D11_VIDEO_COLOR_RGBA { R: 0.0, G: 0.0, B: 0.0, A: 1.0 },
            },
        };
        unsafe {
            colors.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            colors.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            video_context.VideoProcessorSetOutputBackgroundColor(&processor, false, &black);
        }

        Ok(Self {
            device,
            context,
            video_device,
            video_context,
            enumerator,
            processor,
            src_w,
            src_h,
            out_w,
            out_h,
            typed_copy: None,
            frame_index: 0,
        })
    }

    // WriteSample can return while the encoder still owns the surface. Its COM reference
    // controls the lifetime of each submitted picture.
    fn output_surface(&self) -> anyhow::Result<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)> {
        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: self.out_w,
            Height: self.out_h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex = None;
        unsafe { self.device.CreateTexture2D(&tex_desc, None, Some(&mut tex)) }.context("CreateTexture2D NV12")?; // i18n: not shown
        let tex = tex.ok_or_else(|| anyhow!("CreateTexture2D NV12 returned None"))?; // i18n: not shown
        let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut view = None;
        unsafe { self.video_device.CreateVideoProcessorOutputView(&tex, &self.enumerator, &view_desc, Some(&mut view)) }.context("CreateVideoProcessorOutputView")?; // i18n: not shown
        let view = view.ok_or_else(|| anyhow!("CreateVideoProcessorOutputView returned None"))?; // i18n: not shown
        Ok((tex, view))

    }

    fn ensure_typed(&mut self, src: &ID3D11Texture2D, desc: &D3D11_TEXTURE2D_DESC) -> anyhow::Result<ID3D11Texture2D> {
        let typed_fmt = match desc.Format {
            DXGI_FORMAT_R8G8B8A8_TYPELESS => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
            DXGI_FORMAT_B8G8R8A8_TYPELESS => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
            DXGI_FORMAT_B8G8R8X8_TYPELESS => Some(DXGI_FORMAT_B8G8R8X8_UNORM),
            _ => None,
        };
        let Some(fmt) = typed_fmt else {
            return Ok(src.clone());
        };
        let need_new = self.typed_copy.as_ref().is_none_or(|(_, f, w, h)| *f != fmt || *w != desc.Width || *h != desc.Height);
        if need_new {
            let td = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: fmt,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex = None;
            unsafe { self.device.CreateTexture2D(&td, None, Some(&mut tex)) }.context("CreateTexture2D typed")?; // i18n: not shown
            let tex = tex.ok_or_else(|| anyhow!("CreateTexture2D typed returned None"))?; // i18n: not shown
            self.typed_copy = Some((tex, fmt, desc.Width, desc.Height));
        }
        let dst = self.typed_copy.as_ref().unwrap().0.clone();
        unsafe {
            self.context.CopySubresourceRegion(&dst, 0, 0, 0, 0, src, 0, None);
        }
        Ok(dst)
    }

    fn convert_to(&mut self, src: &ID3D11Texture2D, crop: CropRect, dest: CropRect) -> anyhow::Result<ID3D11Texture2D> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { src.GetDesc(&mut desc) };
        let typed = self.ensure_typed(src, &desc)?;
        let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
            },
        };
        let mut in_view = None;
        unsafe { self.video_device.CreateVideoProcessorInputView(&typed, &self.enumerator, &in_desc, Some(&mut in_view)) }.context("CreateVideoProcessorInputView")?; // i18n: not shown
        let in_view = in_view.ok_or_else(|| anyhow!("CreateVideoProcessorInputView returned None"))?; // i18n: not shown

        let src_rect = RECT {
            left: crop.x as i32,
            top: crop.y as i32,
            right: (crop.x + crop.width).min(desc.Width) as i32,
            bottom: (crop.y + crop.height).min(desc.Height) as i32,
        };
        let dst_rect = RECT {
            left: dest.x.min(self.out_w) as i32,
            top: dest.y.min(self.out_h) as i32,
            right: (dest.x + dest.width).min(self.out_w) as i32,
            bottom: (dest.y + dest.height).min(self.out_h) as i32,
        };
        let target_rect = RECT { left: 0, top: 0, right: self.out_w as i32, bottom: self.out_h as i32 };

        let (out_tex, out_view) = self.output_surface()?;

        unsafe {
            self.video_context.VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&src_rect));
            self.video_context.VideoProcessorSetStreamDestRect(&self.processor, 0, true, Some(&dst_rect));
            self.video_context.VideoProcessorSetOutputTargetRect(&self.processor, true, Some(&target_rect));
            let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                OutputIndex: 0,
                InputFrameOrField: 0,
                PastFrames: 0,
                FutureFrames: 0,
                ppPastSurfaces: std::ptr::null_mut(),
                pInputSurface: ManuallyDrop::new(Some(in_view)),
                ppFutureSurfaces: std::ptr::null_mut(),
                ppPastSurfacesRight: std::ptr::null_mut(),
                pInputSurfaceRight: ManuallyDrop::new(None),
                ppFutureSurfacesRight: std::ptr::null_mut(),
            }];
            let blt = self.video_context.VideoProcessorBlt(&self.processor, &out_view, self.frame_index, &streams);
            // Release our owned input view COM reference inside ManuallyDrop.
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            ManuallyDrop::drop(&mut streams[0].pInputSurfaceRight);
            blt.context("VideoProcessorBlt")?; // i18n: not shown
            self.context.Flush();
        }
        self.frame_index = self.frame_index.wrapping_add(1);
        Ok(out_tex)
    }
}

/// Media Foundation H.264 + AAC writer.
pub struct MfEncoder {
    writer: IMFSinkWriter,
    video_stream: u32,
    audio_stream: Option<u32>,
    device: Option<(ID3D11Device, ID3D11DeviceContext)>,
    _dxgi_manager: Option<IMFDXGIDeviceManager>,
    converter: Option<GpuConverter>,
    cpu_nv12: Vec<u8>,
    config: EncoderConfig,
    video_frames: u64,
    audio_samples: u64,
    hardware_encoder: bool,
    fragmented: bool,
    finalized: bool,
    _mf: MfGuard, // Drop after the writer and its D3D objects.
}

impl MfEncoder {
    /// Opens an MP4 sink writer at `config.path`, preferring GPU hardware H.264 + Fragmented MP4.
    /// If `d3d` is supplied, Media Foundation shares that D3D11 device for zero-copy GPU encoding.
    pub fn open(config: EncoderConfig, d3d: Option<(ID3D11Device, ID3D11DeviceContext)>) -> anyhow::Result<Self> {
        anyhow::ensure!(config.out_width >= 2 && config.out_height >= 2 && config.out_width % 2 == 0 && config.out_height % 2 == 0
            && u64::from(config.out_width) * u64::from(config.out_height) <= 7680 * 4320 && config.fps > 0, "{}", orbiters_i18n::tr("Unsupported video size or frame rate."));
        let mf = MfGuard::init()?;
        if let Some(parent) = config.path.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("create folder {}", parent.display()))?; // i18n: not shown
        }
        let d3d = match d3d {
            Some((dev, ctx)) => {
                enable_multithread(&ctx);
                Some((dev, ctx))
            }
            None => create_video_device().ok(),
        };

        // Try (D3D + fragmented), then (CPU + fragmented), then (D3D + standard MP4), then (CPU + standard MP4): a fragmented
        // file still plays after an interruption, a standard one does not (REC-06).
        let attempts: Vec<(bool, bool)> = if config.fragmented {
            vec![(d3d.is_some(), true), (false, true), (d3d.is_some(), false), (false, false)]
        } else {
            vec![(d3d.is_some(), false), (false, false)]
        };
        let mut last_err = None;
        for (use_d3d, frag) in attempts {
            match Self::try_open(&config, if use_d3d { d3d.as_ref() } else { None }, frag) {
                Ok((writer, video_stream, audio_stream, dxgi_manager, hardware_encoder)) => {
                    return Ok(Self {
                        _mf: mf,
                        writer,
                        video_stream,
                        audio_stream,
                        device: if use_d3d { d3d } else { None },
                        _dxgi_manager: dxgi_manager,
                        converter: None,
                        cpu_nv12: Vec::new(),
                        config,
                        video_frames: 0,
                        audio_samples: 0,
                        hardware_encoder,
                        fragmented: frag,
                        finalized: false,
                    });
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow!("could not open Media Foundation encoder"))) // i18n: not shown
    }

    fn try_open(
        config: &EncoderConfig,
        d3d: Option<&(ID3D11Device, ID3D11DeviceContext)>,
        fragmented: bool,
    ) -> anyhow::Result<(IMFSinkWriter, u32, Option<u32>, Option<IMFDXGIDeviceManager>, bool)> {
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 8).context("MFCreateAttributes")?; // i18n: not shown
            let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, card_may_encode())?;
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
            if fragmented {
                attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_FMPEG4)?;
            } else {
                attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            }

            let mut dxgi_manager = None;
            if let Some((dev, _)) = d3d {
                let mut token = 0u32;
                let mut mgr = None;
                if MFCreateDXGIDeviceManager(&mut token, &mut mgr).is_ok() {
                    if let Some(mgr) = mgr {
                        if mgr.ResetDevice(dev, token).is_ok() {
                            attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &mgr)?;
                            dxgi_manager = Some(mgr);
                        }
                    }
                }
            }

            let url = HSTRING::from(config.path.as_os_str());
            let writer = MFCreateSinkWriterFromURL(&url, None, Some(&attrs)).context("MFCreateSinkWriterFromURL")?; // i18n: not shown

            // Output H.264 stream
            let video_out = MFCreateMediaType()?;
            video_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            video_out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            video_out.SetUINT32(&MF_MT_AVG_BITRATE, config.bitrate_bps)?;
            video_out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            video_out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            video_out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            video_out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            video_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            video_out.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(config.out_width, config.out_height))?;
            video_out.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(config.fps, 1))?;
            video_out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;
            video_out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)?;
            let video_stream = writer.AddStream(&video_out).context("AddStream H.264")?; // i18n: not shown

            // Input NV12 stream
            let video_in = MFCreateMediaType()?;
            video_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            video_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            video_in.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            video_in.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            video_in.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            video_in.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            video_in.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            video_in.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(config.out_width, config.out_height))?;
            video_in.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(config.fps, 1))?;
            video_in.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;
            video_in.SetUINT32(&MF_MT_DEFAULT_STRIDE, config.out_width)?;
            writer.SetInputMediaType(video_stream, &video_in, None).context("SetInputMediaType NV12")?; // i18n: not shown

            let audio_stream = if config.with_audio { Some(add_aac(&writer)?) } else { None };

            writer.BeginWriting().context("BeginWriting")?; // i18n: not shown

            // Detect whether Media Foundation instantiated a hardware H.264 MFT.
            let hardware_encoder = detect_hardware_mft(&writer, video_stream);
            Ok((writer, video_stream, audio_stream, dxgi_manager, hardware_encoder))
        }
    }

    pub fn hardware_encoder(&self) -> bool {
        self.hardware_encoder
    }

    pub fn fragmented(&self) -> bool {
        self.fragmented
    }

    /// Where its sound goes, for one that writes it beside the pictures.
    pub(crate) fn sound_stream(&self) -> Option<(IMFSinkWriter, u32)> {
        self.audio_stream.map(|stream| (self.writer.clone(), stream))
    }

    pub fn video_frames(&self) -> u64 {
        self.video_frames
    }

    /// Encodes a GPU `ID3D11Texture2D` (BGRA or RGBA) directly on the GPU via `ID3D11VideoProcessor` -> NV12 -> MF.
    pub fn write_gpu_frame(&mut self, texture: &ID3D11Texture2D, crop: CropRect, pts_100ns: i64, duration_100ns: i64) -> anyhow::Result<()> {
        let dest = CropRect { x: 0, y: 0, width: self.config.out_width, height: self.config.out_height };
        self.write_gpu_frame_letterboxed(texture, crop, dest, pts_100ns, duration_100ns)
    }

    /// Encodes a GPU `ID3D11Texture2D` into `dest` inside the fixed output frame, letterboxing the remainder with black.
    pub fn write_gpu_frame_letterboxed(
        &mut self,
        texture: &ID3D11Texture2D,
        crop: CropRect,
        dest: CropRect,
        pts_100ns: i64,
        duration_100ns: i64,
    ) -> anyhow::Result<()> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        let need_new = self.converter.as_ref().is_none_or(|c| c.src_w != desc.Width || c.src_h != desc.Height);
        if need_new {
            if let Some((dev, ctx)) = &self.device {
                self.converter = GpuConverter::new(dev.clone(), ctx.clone(), desc.Width, desc.Height, self.config.out_width, self.config.out_height).ok();
            }
        }
        let Some(conv) = self.converter.as_mut() else {
            return Err(anyhow!("GPU video processor unavailable")); // i18n: not shown
        };
        let nv12 = conv.convert_to(texture, crop, dest)?;
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &nv12, 0, false).context("MFCreateDXGISurfaceBuffer")?; // i18n: not shown
            let len = buffer.cast::<IMF2DBuffer>().and_then(|b2| b2.GetContiguousLength()).unwrap_or(self.config.out_width * self.config.out_height * 3 / 2);
            buffer.SetCurrentLength(len)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts_100ns)?;
            sample.SetSampleDuration(duration_100ns)?;
            self.writer.WriteSample(self.video_stream, &sample).context("WriteSample video (GPU)")?; // i18n: not shown
        }
        self.video_frames += 1;
        Ok(())
    }

    /// Writes a solid limited-range BT.709 black frame (e.g. while a minimized window has no previous image).
    pub fn write_black_frame(&mut self, pts_100ns: i64, duration_100ns: i64) -> anyhow::Result<()> {
        let (ow, oh) = (self.config.out_width as usize, self.config.out_height as usize);
        let y_len = ow * oh;
        let nv12_len = y_len * 3 / 2;
        if self.cpu_nv12.len() != nv12_len {
            self.cpu_nv12.resize(nv12_len, 128);
        }
        self.cpu_nv12[..y_len].fill(16);
        self.cpu_nv12[y_len..].fill(128);
        unsafe {
            let buffer = MFCreateMemoryBuffer(nv12_len as u32).context("MFCreateMemoryBuffer black")?; // i18n: not shown
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(self.cpu_nv12.as_ptr(), ptr, nv12_len);
            buffer.Unlock()?;
            buffer.SetCurrentLength(nv12_len as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts_100ns)?;
            sample.SetSampleDuration(duration_100ns)?;
            self.writer.WriteSample(self.video_stream, &sample).context("WriteSample video (black)")?; // i18n: not shown
        }
        self.video_frames += 1;
        Ok(())
    }

    /// Encodes CPU RGBA or BGRA pixels (cropped to `crop`, scaled to output size, converted to NV12 BT.709).
    #[allow(clippy::too_many_arguments)]
    pub fn write_rgba_frame(
        &mut self,
        pixels: &[u8],
        src_w: u32,
        src_h: u32,
        stride: usize,
        bgra: bool,
        crop: CropRect,
        pts_100ns: i64,
        duration_100ns: i64,
    ) -> anyhow::Result<()> {
        let dest = CropRect { x: 0, y: 0, width: self.config.out_width, height: self.config.out_height };
        self.write_rgba_frame_letterboxed(pixels, src_w, src_h, stride, bgra, crop, dest, pts_100ns, duration_100ns)
    }

    /// Encodes CPU RGBA or BGRA pixels cropped to `crop` and letterboxed into `dest` on a black BT.709 canvas.
    #[allow(clippy::too_many_arguments)]
    pub fn write_rgba_frame_letterboxed(
        &mut self,
        pixels: &[u8],
        src_w: u32,
        src_h: u32,
        stride: usize,
        bgra: bool,
        crop: CropRect,
        dest: CropRect,
        pts_100ns: i64,
        duration_100ns: i64,
    ) -> anyhow::Result<()> {
        let (ow, oh) = (self.config.out_width as usize, self.config.out_height as usize);
        let nv12_len = ow * oh * 3 / 2;
        if self.cpu_nv12.len() != nv12_len {
            self.cpu_nv12.resize(nv12_len, 128);
        }
        rgba_crop_scale_to_nv12_rect(pixels, src_w, src_h, stride, bgra, crop, dest, ow as u32, oh as u32, &mut self.cpu_nv12);
        unsafe {
            let buffer = MFCreateMemoryBuffer(nv12_len as u32).context("MFCreateMemoryBuffer video")?; // i18n: not shown
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(self.cpu_nv12.as_ptr(), ptr, nv12_len);
            buffer.Unlock()?;
            buffer.SetCurrentLength(nv12_len as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts_100ns)?;
            sample.SetSampleDuration(duration_100ns)?;
            self.writer.WriteSample(self.video_stream, &sample).context("WriteSample video (CPU)")?; // i18n: not shown
        }
        self.video_frames += 1;
        Ok(())
    }

    /// Writes one chunk of interleaved 48 kHz stereo 16-bit signed LE PCM audio.
    pub fn write_audio_pcm(&mut self, pcm_bytes: &[u8], pts_100ns: i64, duration_100ns: i64) -> anyhow::Result<()> {
        let Some(stream) = self.audio_stream else { return Ok(()) };
        if pcm_bytes.is_empty() {
            return Ok(());
        }
        unsafe {
            let buffer = MFCreateMemoryBuffer(pcm_bytes.len() as u32).context("MFCreateMemoryBuffer audio")?; // i18n: not shown
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(pcm_bytes.as_ptr(), ptr, pcm_bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(pcm_bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts_100ns)?;
            sample.SetSampleDuration(duration_100ns)?;
            self.writer.WriteSample(stream, &sample).context("WriteSample audio")?; // i18n: not shown
        }
        self.audio_samples += (pcm_bytes.len() / 4) as u64;
        Ok(())
    }

    /// Flushes and finalizes the MP4 file cleanly into a progressive faststart MP4 (`moov` before `mdat`, zero fragments).
    pub(crate) fn finish_recording(self) -> anyhow::Result<EncodeStats> {
        let mut stats = self.finalize()?;
        if stats.fragmented && !stats.seek_degraded {
            match crate::edit::index_recording(&stats) {
                Ok(()) => stats.fragmented = false,
                Err(reason) => orbiters_core::log_warn!("video kept recoverable fragments: {reason}", reason = reason), // i18n: not shown (log)
            }
        } else if !stats.fragmented && !crate::mp4_edit::is_faststart(&stats.path).unwrap_or(false) {
            let fast = stats.path.with_extension("mp4.faststart");
            if crate::mp4_edit::rewrite_faststart_with_edits(&stats.path, &fast, crate::mp4_edit::TrackEdits::default()).is_ok() {
                if crate::edit::rename_with_retry(&fast, &stats.path).is_err() {
                    let _ = std::fs::remove_file(&fast);
                }
            } else {
                let _ = std::fs::remove_file(&fast);
            }
        }
        Ok(stats)
    }

    /// Finalize the native sink, retaining timed fragments for recovery and editing.
    pub fn finalize(mut self) -> anyhow::Result<EncodeStats> {
        self.finalized = true;
        unsafe {
            self.writer.Finalize().context("IMFSinkWriter::Finalize")?; // i18n: not shown
        }
        let seek_degraded = !self.add_fragment_start_times();
        Ok(EncodeStats {
            path: self.config.path.clone(),
            video_frames: self.video_frames,
            audio_samples: self.audio_samples,
            out_width: self.config.out_width,
            out_height: self.config.out_height,
            hardware_encoder: self.hardware_encoder,
            fragmented: self.fragmented,
            seek_degraded,
        })
    }

    /// Media Foundation's own reader mis-times fragments that lack a start time (`crate::fmp4`): written once the
    /// file is complete, every fragment (REC-12). False when some could not be: the recording stays as Media Foundation
    /// wrote it, which other players read right.
    fn add_fragment_start_times(&self) -> bool {
        if !self.fragmented {
            return true;
        }
        crate::fmp4::time_every_fragment(&self.config.path).is_ok_and(|t| t.left == 0)
    }

    /// Test-only helper: drops the sink writer WITHOUT calling `Finalize()` to simulate a sudden crash / kill.
    #[cfg(test)]
    pub(crate) fn abort_without_finalize(mut self) {
        self.finalized = true;
    }
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        if !self.finalized {
            self.finalized = true;
            unsafe {
                let _ = self.writer.Finalize();
            }
            self.add_fragment_start_times();
        }
    }
}

/// Tells the writer, twice a second, that the sound has ended before the pictures: it waits a whole second at every picture that is more than
/// two seconds ahead of the sound it knows of. (Should it refuse to be told, the clip is as right, only slow.)
pub(crate) fn tell_no_sound(writer: &IMFSinkWriter, stream: u32, known: &mut i64, until: i64) {
    if until - *known > 5_000_000 && unsafe { writer.SendStreamTick(stream, until) }.is_ok() {
        *known = until;
    }
}

/// Whether the graphics card's own encoder is asked for. A test can take Windows' on its thread, which is what a person gets once the card's
/// are all taken.
pub(crate) fn card_may_encode() -> u32 {
    #[cfg(test)]
    if WINDOWS_ENCODER.get() {
        return 0;
    }
    1
}

#[cfg(test)]
pub(crate) fn note_lead(ahead: i64) {
    LEAD.set(LEAD.get().max(ahead));
}

#[cfg(test)]
thread_local! {
    pub(crate) static WINDOWS_ENCODER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A trim's beginning came from another encoder than its clip.
    pub(crate) static OTHER_ENCODER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How far the pictures were ahead of what the writer knew of the sound, at most (100 ns).
    pub(crate) static LEAD: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// An AAC sound stream on `writer` (48 kHz stereo, 192 kbps), given 16-bit PCM.
unsafe fn add_aac(writer: &IMFSinkWriter) -> anyhow::Result<u32> {
    unsafe {
        let audio_out = MFCreateMediaType()?;
        audio_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        audio_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
        audio_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
        audio_out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        audio_out.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
        let idx = writer.AddStream(&audio_out).context("AddStream AAC")?; // i18n: not shown

        let audio_in = MFCreateMediaType()?;
        audio_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        audio_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, CHANNELS as u32 * 2)?;
        audio_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, SAMPLE_RATE * CHANNELS as u32 * 2)?;
        audio_in.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        writer.SetInputMediaType(idx, &audio_in, None).context("SetInputMediaType PCM")?; // i18n: not shown
        Ok(idx)
    }
}

/// Keeps `reader` from reading any sound but the first (batch 1246): a video's second one is the microphone, which nothing here plays or
/// decodes, and a stream that is read by nobody would be kept in memory whole.
pub(crate) fn first_sound_only(reader: &IMFSourceReader) {
    let mut sounds = 0;
    for stream in 0..64 {
        let Ok(kind) = (unsafe { reader.GetNativeMediaType(stream, 0) }) else { break };
        if unsafe { kind.GetGUID(&MF_MT_MAJOR_TYPE) }.is_ok_and(|major| major == MFMediaType_Audio) {
            sounds += 1;
            if sounds > 1 {
                let _ = unsafe { reader.SetStreamSelection(stream, false) };
            }
        }
    }
}

/// The microphone of a video, in a file of its own beside it until the video is saved: Windows' MP4 writer takes one sound track only. AAC as it
/// is streamed (ADTS), whole to its last packet when the recording is interrupted.
pub(crate) struct VoiceFile {
    writer: IMFSinkWriter,
    stream: u32,
    path: std::path::PathBuf,
    /// Written so far, in samples: the file has no times, so what is missing is written as silence.
    written: u64,
    _mf: MfGuard, // Drop after the writer.
}

impl VoiceFile {
    pub(crate) fn beside(video: &Path) -> std::path::PathBuf {
        video.with_extension("aac")
    }

    pub(crate) fn open(video: &Path) -> anyhow::Result<Self> {
        let mf = MfGuard::init()?;
        let path = Self::beside(video);
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_ADTS)?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, Some(&attrs)).context("MFCreateSinkWriterFromURL ADTS")?; // i18n: not shown
            let stream = add_aac(&writer)?;
            writer.BeginWriting().context("BeginWriting ADTS")?; // i18n: not shown
            Ok(Self { writer, stream, path, written: 0, _mf: mf })
        }
    }

    pub(crate) fn write(&mut self, pcm: &[u8], pts_100ns: i64) -> anyhow::Result<()> {
        let at = pts_100ns.max(0) as u64 * u64::from(SAMPLE_RATE) / 10_000_000;
        while at > self.written {
            let missing = (at - self.written).min(u64::from(SAMPLE_RATE));
            self.append(&vec![0; missing as usize * 4])?;
        }
        self.append(pcm)
    }

    fn append(&mut self, pcm: &[u8]) -> anyhow::Result<()> {
        let time = |samples: u64| (samples * 10_000_000 / u64::from(SAMPLE_RATE)) as i64;
        let samples = pcm.len() as u64 / 4;
        unsafe {
            let buffer = MFCreateMemoryBuffer(pcm.len() as u32)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr(), ptr, pcm.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(pcm.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time(self.written))?;
            sample.SetSampleDuration(time(samples))?;
            self.writer.WriteSample(self.stream, &sample).context("WriteSample ADTS")?; // i18n: not shown
        }
        self.written += samples;
        Ok(())
    }

    pub(crate) fn finish(self) -> anyhow::Result<std::path::PathBuf> {
        unsafe { self.writer.Finalize() }.context("Finalize ADTS")?; // i18n: not shown
        Ok(self.path)
    }
}

fn detect_hardware_mft(writer: &IMFSinkWriter, stream: u32) -> bool {
    // MFT_ENUM_HARDWARE_URL_Attribute: {2FB866AC-B078-4942-AB6C-003D05CDA674}
    const MFT_ENUM_HARDWARE_URL: GUID = GUID::from_u128(0x2fb866ac_b078_4942_ab6c_003d05cda674);
    unsafe {
        let mut raw: *mut std::ffi::c_void = std::ptr::null_mut();
        if writer.GetServiceForStream(stream, &GUID::zeroed(), &IMFTransform::IID, &mut raw).is_ok() && !raw.is_null() {
            let mft = IMFTransform::from_raw(raw);
            if let Ok(attrs) = mft.GetAttributes() {
                if attrs.GetStringLength(&MFT_ENUM_HARDWARE_URL).is_ok_and(|n| n > 0) {
                    return true;
                }

            }
        }
    }
    false
}

/// Fast crop + nearest/box-filtered scale + BT.709 RGB->NV12 conversion for CPU frames and tests.
pub fn rgba_crop_scale_to_nv12(
    pixels: &[u8],
    src_w: u32,
    src_h: u32,
    stride: usize,
    bgra: bool,
    crop: CropRect,
    out_w: u32,
    out_h: u32,
    nv12: &mut [u8],
) {
    rgba_crop_scale_to_nv12_rect(pixels, src_w, src_h, stride, bgra, crop, CropRect { x: 0, y: 0, width: out_w, height: out_h }, out_w, out_h, nv12);
}

/// Like [`rgba_crop_scale_to_nv12`], placing the scaled image inside `dest` and filling the outside with BT.709 black.
#[allow(clippy::too_many_arguments)]
pub fn rgba_crop_scale_to_nv12_rect(
    pixels: &[u8],
    src_w: u32,
    src_h: u32,
    stride: usize,
    bgra: bool,
    crop: CropRect,
    dest: CropRect,
    out_w: u32,
    out_h: u32,
    nv12: &mut [u8],
) {
    let (ow, oh) = (out_w as usize, out_h as usize);
    let (y_plane, uv_plane) = nv12.split_at_mut(ow * oh);
    let cw = crop.width.min(src_w.saturating_sub(crop.x)).max(1) as f64;
    let ch = crop.height.min(src_h.saturating_sub(crop.y)).max(1) as f64;
    let max_x = src_w.saturating_sub(1) as usize;
    let max_y = src_h.saturating_sub(1) as usize;
    let (dx0, dy0) = (dest.x.min(out_w) as usize, dest.y.min(out_h) as usize);
    let (dw, dh) = (dest.width.min(out_w.saturating_sub(dest.x)).max(1) as usize, dest.height.min(out_h.saturating_sub(dest.y)).max(1) as usize);
    let (dx1, dy1) = (dx0 + dw, dy0 + dh);

    let sample_rgb = |ox: usize, oy: usize| -> (i32, i32, i32) {
        if ox < dx0 || ox >= dx1 || oy < dy0 || oy >= dy1 {
            return (0, 0, 0);
        }
        let sx = (crop.x as f64 + ((ox - dx0) as f64 + 0.5) * cw / dw as f64).floor().clamp(0.0, max_x as f64) as usize;
        let sy = (crop.y as f64 + ((oy - dy0) as f64 + 0.5) * ch / dh as f64).floor().clamp(0.0, max_y as f64) as usize;
        let idx = sy * stride + sx * 4;
        if idx + 2 < pixels.len() {
            if bgra {
                (pixels[idx + 2] as i32, pixels[idx + 1] as i32, pixels[idx] as i32)
            } else {
                (pixels[idx] as i32, pixels[idx + 1] as i32, pixels[idx + 2] as i32)
            }
        } else {
            (0, 0, 0)
        }
    };

    // BT.709 limited-range YUV (matching standard H.264 / NV12):
    // Y = (( 47*R + 157*G +  16*B + 128) >> 8) + 16
    // U = ((-26*R -  87*G + 112*B + 128) >> 8) + 128
    // V = ((112*R - 102*G -  10*B + 128) >> 8) + 128
    for y in (0..oh).step_by(2) {
        let row0 = y * ow;
        let row1 = (y + 1) * ow;
        let uv_row = (y / 2) * ow;
        for x in (0..ow).step_by(2) {
            let (r00, g00, b00) = sample_rgb(x, y);
            let (r10, g10, b10) = sample_rgb(x + 1, y);
            let (r01, g01, b01) = sample_rgb(x, y + 1);
            let (r11, g11, b11) = sample_rgb(x + 1, y + 1);
            y_plane[row0 + x] = (((47 * r00 + 157 * g00 + 16 * b00 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[row0 + x + 1] = (((47 * r10 + 157 * g10 + 16 * b10 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[row1 + x] = (((47 * r01 + 157 * g01 + 16 * b01 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[row1 + x + 1] = (((47 * r11 + 157 * g11 + 16 * b11 + 128) >> 8) + 16).clamp(16, 235) as u8;
            let r = (r00 + r10 + r01 + r11 + 2) >> 2;
            let g = (g00 + g10 + g01 + g11 + 2) >> 2;
            let b = (b00 + b10 + b01 + b11 + 2) >> 2;
            uv_plane[uv_row + x] = (((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
            uv_plane[uv_row + x + 1] = (((112 * r - 102 * g - 10 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
        }
    }
}

/// Helper to create a synthetic BGRA D3D11 texture on `device` for tests and benchmarks.
pub fn create_synthetic_bgra_texture(device: &ID3D11Device, width: u32, height: u32, bgra: &[u8]) -> anyhow::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32 | D3D11_BIND_RENDER_TARGET.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    anyhow::ensure!(width > 0 && height > 0 && u64::from(width) * u64::from(height) <= bgra.len() as u64 / 4, "incomplete BGRA frame"); // i18n: not shown (synthetic encoder fixture only)
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: bgra.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    };
    let mut tex = None;
    unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)) }.context("CreateTexture2D synthetic")?; // i18n: not shown
    tex.ok_or_else(|| anyhow!("CreateTexture2D synthetic returned None")) // i18n: not shown
}

/// Checks if a file exists and starts with a valid ISO BMFF (`ftyp`) box.
pub fn has_mp4_signature(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp"
}
