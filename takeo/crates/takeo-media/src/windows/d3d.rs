//! The Direct3D 11 device, and conversion to NV12 on the card's video processor (crop, scale and bars included).

use super::pixels::PxRect;
use super::sys::*;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex, Weak};
use windows::core::Interface;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

#[derive(Clone)]
pub struct D3d {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    /// False on software adapters and some virtual machines: no video processor and no hardware codecs.
    pub video: bool,
}
// SAFETY: the device is free-threaded, and `new` turns on the multithread protection of the immediate context.
unsafe impl Send for D3d {}
unsafe impl Sync for D3d {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TexUse {
    /// Written by the card.
    Render,
    /// Copied to, then read by the processor.
    Readback,
}

impl D3d {
    /// On the default adapter, or on the one with this LUID.
    pub fn new(luid: Option<LUID>) -> Result<Self> {
        let adapter: Option<IDXGIAdapter> = match luid {
            // SAFETY: creates and queries objects that are owned by the returned smart pointers.
            Some(l) => unsafe {
                let f: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
                Some(f.EnumAdapterByLuid(l)?)
            },
            None => None,
        };
        let hw = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_HARDWARE
        };
        let plain = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let video = plain | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        let mut last = err("sem adaptador de vídeo");
        for (ty, flags) in [(hw, video), (hw, plain), (D3D_DRIVER_TYPE_WARP, plain)] {
            let (mut device, mut ctx) = (None, None);
            // SAFETY: the out parameters live until the call returns; a software driver takes no adapter.
            let r = unsafe {
                D3D11CreateDevice(
                    if ty == D3D_DRIVER_TYPE_WARP {
                        None
                    } else {
                        adapter.as_ref()
                    },
                    ty,
                    HMODULE::default(),
                    flags,
                    Some(&[
                        D3D_FEATURE_LEVEL_11_1,
                        D3D_FEATURE_LEVEL_11_0,
                        D3D_FEATURE_LEVEL_10_1,
                    ]),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut ctx),
                )
            };
            if let Err(e) = r.ctx("D3D11CreateDevice") {
                last = e;
                continue;
            }
            let (device, ctx) = (out(device, "D3D11CreateDevice")?, out(ctx, "D3D11CreateDevice")?);
            // Media Foundation uses the immediate context from threads of its own; without this it corrupts memory.
            let mt: ID3D10Multithread = ctx.cast()?;
            // SAFETY: a setter without pointers.
            let _ = unsafe { mt.SetMultithreadProtected(true) };
            let video = flags == video && device.cast::<ID3D11VideoDevice>().is_ok();
            return Ok(Self { device, ctx, video });
        }
        Err(last)
    }

    /// One device for every decoder of the process: each costs tens of megabytes. Freed with its last user and
    /// replaced when the driver was reset.
    pub fn shared() -> Result<Arc<Self>> {
        static ONE: Mutex<Weak<D3d>> = Mutex::new(Weak::new());
        let mut one = ONE.lock().unwrap_or_else(|p| p.into_inner());
        // SAFETY: a getter without pointers.
        if let Some(d) = one
            .upgrade()
            .filter(|d| unsafe { d.device.GetDeviceRemovedReason() }.is_ok())
        {
            return Ok(d);
        }
        let d = Arc::new(Self::new(None)?);
        *one = Arc::downgrade(&d);
        Ok(d)
    }

    /// Name and identity of the adapter, for the log and to remember what works on it.
    pub fn adapter(&self) -> (String, i64) {
        let get = || -> Result<_> {
            // SAFETY: getters that return owned objects and a plain struct.
            let d = unsafe { self.device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()? };
            let id = (d.AdapterLuid.HighPart as i64) << 32 | d.AdapterLuid.LowPart as i64;
            Ok((from_wide(&d.Description), id))
        };
        get().unwrap_or_default()
    }

    pub fn texture(&self, w: u32, h: u32, format: DXGI_FORMAT, usage: TexUse) -> Result<ID3D11Texture2D> {
        let target = D3D11_BIND_RENDER_TARGET.0 as u32;
        let (u, bind, cpu) = match usage {
            // NV12 is only ever written by the video processor; asking for more fails on some cards.
            TexUse::Render if format == DXGI_FORMAT_NV12 => (D3D11_USAGE_DEFAULT, target, 0),
            TexUse::Render => (
                D3D11_USAGE_DEFAULT,
                target | D3D11_BIND_SHADER_RESOURCE.0 as u32,
                0,
            ),
            TexUse::Readback => (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32),
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: u,
            BindFlags: bind,
            CPUAccessFlags: cpu,
            MiscFlags: 0,
        };
        let mut t = None;
        // SAFETY: `desc` and `t` outlive the call.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut t)) }.ctx("CreateTexture2D")?;
        out(t, "CreateTexture2D")
    }

    /// Copies one picture into `staging`, of the same size and format, and hands its bytes and row pitch to `f`.
    pub fn read_back<R>(
        &self,
        src: &ID3D11Texture2D,
        sub: u32,
        staging: &ID3D11Texture2D,
        f: impl FnOnce(&[u8], usize) -> R,
    ) -> Result<R> {
        struct Mapped<'a>(&'a ID3D11DeviceContext, &'a ID3D11Texture2D);
        impl Drop for Mapped<'_> {
            fn drop(&mut self) {
                // SAFETY: made only after a successful `Map` of subresource 0.
                unsafe { self.0.Unmap(self.1, 0) };
            }
        }
        let d = describe(staging);
        // NV12: the colour plane follows the luma rows with the same pitch.
        let rows = if d.Format == DXGI_FORMAT_NV12 {
            d.Height + d.Height / 2
        } else {
            d.Height
        };
        // SAFETY: mapped memory of a staging texture is readable for `RowPitch * rows` bytes until `Unmap`, and the
        // slice does not outlive `_mapped`.
        unsafe {
            self.ctx
                .CopySubresourceRegion(staging, 0, 0, 0, 0, src, sub, None);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .ctx("ID3D11DeviceContext::Map")?;
            let _mapped = Mapped(&self.ctx, staging);
            if m.pData.is_null() {
                return Err(err("textura sem memória"));
            }
            let bytes = std::slice::from_raw_parts(m.pData as *const u8, m.RowPitch as usize * rows as usize);
            Ok(f(bytes, m.RowPitch as usize))
        }
    }
}

pub fn describe(t: &ID3D11Texture2D) -> D3D11_TEXTURE2D_DESC {
    let mut d = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: fills a struct that outlives the call.
    unsafe { t.GetDesc(&mut d) };
    d
}

/// Copies `r` of `src` to the top left corner of `dst`. Never `CopyResource`: when the sizes differ it silently does
/// nothing, and the video comes out black.
pub fn copy_region(d: &D3d, src: &ID3D11Texture2D, r: PxRect, dst: &ID3D11Texture2D) {
    let b = D3D11_BOX {
        left: r.x.max(0) as u32,
        top: r.y.max(0) as u32,
        front: 0,
        right: r.right().max(0) as u32,
        bottom: r.bottom().max(0) as u32,
        back: 1,
    };
    // SAFETY: both textures belong to this device; the runtime ignores a box outside of them.
    unsafe { d.ctx.CopySubresourceRegion(dst, 0, 0, 0, 0, src, 0, Some(&b)) };
}

fn rect(r: PxRect) -> RECT {
    RECT {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

/// What goes into a `Converter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// sRGB, full range.
    Bgra,
    /// Limited range; the colours pass through untouched.
    Nv12,
}

/// Draws one texture into an NV12 one, BT.709 limited range.
pub struct Converter {
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    en: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
    /// Made for this input size.
    pub src: (u32, u32),
    view: Option<(ID3D11Texture2D, u32, ID3D11VideoProcessorInputView)>,
}
// SAFETY: made of objects of a device with multithread protection; used through `&mut`.
unsafe impl Send for Converter {}

impl Converter {
    pub fn new(d3d: &D3d, input: Input, src: (u32, u32), dst: (u32, u32)) -> Result<Self> {
        if !d3d.video {
            return Err(err("o adaptador não tem processador de vídeo"));
        }
        let vdev: ID3D11VideoDevice = d3d.device.cast()?;
        let vctx: ID3D11VideoContext = d3d.ctx.cast()?;
        // Nominal: nothing here converts frame rates.
        let rate = DXGI_RATIONAL {
            Numerator: 60,
            Denominator: 1,
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: src.0,
            InputHeight: src.1,
            OutputFrameRate: rate,
            OutputWidth: dst.0,
            OutputHeight: dst.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: every struct passed by reference outlives its call, and the objects are owned by smart pointers.
        unsafe {
            let en = vdev
                .CreateVideoProcessorEnumerator(&desc)
                .ctx("CreateVideoProcessorEnumerator")?;
            let can = |f, bit: D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT| {
                en.CheckVideoProcessorFormat(f)
                    .is_ok_and(|v| v & bit.0 as u32 != 0)
            };
            let from = match input {
                Input::Bgra => DXGI_FORMAT_B8G8R8A8_UNORM,
                Input::Nv12 => DXGI_FORMAT_NV12,
            };
            if !can(from, D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_INPUT)
                || !can(DXGI_FORMAT_NV12, D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_OUTPUT)
            {
                return Err(err("o processador de vídeo não converte para NV12"));
            }
            let vp = vdev.CreateVideoProcessor(&en, 0).ctx("CreateVideoProcessor")?;
            vctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            // Otherwise the driver may sharpen, denoise or "enhance" the picture.
            vctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
            // The default of the drivers is BT.601: visibly wrong once the file says BT.709.
            match vctx.cast::<ID3D11VideoContext1>() {
                Ok(c) => {
                    let studio = DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709;
                    let space = match input {
                        Input::Bgra => DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                        Input::Nv12 => studio,
                    };
                    c.VideoProcessorSetStreamColorSpace1(&vp, 0, space);
                    c.VideoProcessorSetOutputColorSpace1(&vp, studio);
                }
                Err(_) => {
                    // Bits: 0 usage, 1 RGB range, 2 matrix (1 = BT.709), 3 xvYCC, 4 and 5 nominal range (1 = 16-235).
                    let studio = D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                        _bitfield: 1 << 2 | 1 << 4,
                    };
                    let space = match input {
                        Input::Bgra => D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 2 << 4 },
                        Input::Nv12 => studio,
                    };
                    vctx.VideoProcessorSetStreamColorSpace(&vp, 0, &space);
                    vctx.VideoProcessorSetOutputColorSpace(&vp, &studio);
                }
            }
            let black = D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 {
                    RGBA: D3D11_VIDEO_COLOR_RGBA {
                        R: 0.0,
                        G: 0.0,
                        B: 0.0,
                        A: 1.0,
                    },
                },
            };
            vctx.VideoProcessorSetOutputBackgroundColor(&vp, false, &black);
            Ok(Self {
                vdev,
                vctx,
                en,
                vp,
                src,
                view: None,
            })
        }
    }

    /// `src` is an ordinary texture of ours or a decoder's, never one of the screen capture. The subresources are
    /// the slices of texture arrays, 0 for plain textures.
    pub fn convert(
        &mut self,
        (src, src_sub): (&ID3D11Texture2D, u32),
        src_rect: PxRect,
        (dst, dst_sub): (&ID3D11Texture2D, u32),
        dst_rect: PxRect,
    ) -> Result<()> {
        let kept = self.view.take().filter(|v| v.0 == *src && v.1 == src_sub);
        let (_, _, input) = match kept {
            Some(v) => self.view.insert(v),
            None => {
                let d = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPIV {
                            MipSlice: 0,
                            ArraySlice: src_sub,
                        },
                    },
                };
                let mut v = None;
                // SAFETY: `d` and `v` outlive the call, and `src` belongs to the same device.
                unsafe {
                    self.vdev
                        .CreateVideoProcessorInputView(src, &self.en, &d, Some(&mut v))
                }
                .ctx("CreateVideoProcessorInputView")?;
                let v = out(v, "CreateVideoProcessorInputView")?;
                self.view.insert((src.clone(), src_sub, v))
            }
        };
        let td = describe(dst);
        let d = if td.ArraySize > 1 {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                        MipSlice: 0,
                        FirstArraySlice: dst_sub,
                        ArraySize: 1,
                    },
                },
            }
        } else {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            }
        };
        let (from, to) = (rect(src_rect), rect(dst_rect));
        let full = RECT {
            left: 0,
            top: 0,
            right: td.Width as i32,
            bottom: td.Height as i32,
        };
        // SAFETY: rectangles, descriptions and the stream array outlive the calls. The stream holds one reference to
        // the input view, which is given back right after the call: the struct never drops it by itself.
        unsafe {
            let mut view = None;
            self.vdev
                .CreateVideoProcessorOutputView(dst, &self.en, &d, Some(&mut view))
                .ctx("CreateVideoProcessorOutputView")?;
            let view = out(view, "CreateVideoProcessorOutputView")?;
            self.vctx
                .VideoProcessorSetStreamSourceRect(&self.vp, 0, true, Some(&from));
            self.vctx
                .VideoProcessorSetStreamDestRect(&self.vp, 0, true, Some(&to));
            self.vctx
                .VideoProcessorSetOutputTargetRect(&self.vp, true, Some(&full));
            let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(Some(input.clone())),
                ..Default::default()
            }];
            let r = self.vctx.VideoProcessorBlt(&self.vp, &view, 0, &streams);
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            r.ctx("VideoProcessorBlt")
        }
    }
}
