//! Native Direct3D 11 / DXGI flip-model swapchain renderer with HLSL NV12→RGB shader
//! and GPU-rendered Chrome DevTools–style circular touch cursor overlay.

use std::ptr;

use shunt_core::AspectMode;
use shunt_core::tokens::Rgba;
use windows::Win32::Foundation::{E_FAIL, HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC,
    D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, D3D11CreateDevice, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, IDXGISwapChain2,
};
use windows::core::{Error, Interface, Result, s};

/// Returns `true` when the GPU driver was reset/removed and the renderer must be recreated.
pub fn is_device_lost(err: &Error) -> bool {
    err.code() == DXGI_ERROR_DEVICE_REMOVED || err.code() == DXGI_ERROR_DEVICE_RESET
}

use crate::compute_viewport;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CursorParams {
    /// Cursor position in viewport pixel coordinates (`-1000` when hidden).
    cursor_px: [f32; 2],
    /// Viewport size in pixels (kept so the SDF circle is always 1:1 round).
    vp_size: [f32; 2],
    /// Outer radius in pixels.
    radius: f32,
    /// `1.0` when left mouse button is pressed, `0.0` otherwise.
    pressed: f32,
    /// Active (unpadded) UV max to crop away NV12 macroblock padding (eliminates green edges).
    uv_max: [f32; 2],
    /// Source texture pixel size (`tex_w`, `tex_h`) for accurate supersampled filtering.
    tex_size: [f32; 2],
    _pad: [f32; 2],
}

const NV12_SHADER_HLSL: &str = r#"
cbuffer CursorCB : register(b0) {
    float2 cursor_px;
    float2 vp_size;
    float  cursor_radius;
    float  cursor_pressed;
    float2 uv_max;
    float2 tex_size;
    float2 _pad;
};

struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

VSOut vs_main(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id & 1), (id >> 1));
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}

Texture2D<float>  tex_y  : register(t0);
Texture2D<float2> tex_uv : register(t1);
SamplerState      samp   : register(s0);

float3 sample_nv12_rgb(float2 uv) {
    float  y  = tex_y.Sample(samp, uv);
    float2 c  = tex_uv.Sample(samp, uv) - 0.5;
    float yn = (y - (16.0 / 255.0)) * (255.0 / 219.0);
    return saturate(float3(
        yn + 1.5748 * c.y,
        yn - 0.1873 * c.x - 0.4681 * c.y,
        yn + 1.8556 * c.x
    ));
}

float4 ps_main(VSOut input) : SV_TARGET {
    // Remap [0..1] into active unpadded video region [0..uv_max] to remove green macroblock borders.
    float2 tsize = max(tex_size, float2(1.0, 1.0));
    float2 inv_tex = 1.0 / tsize;
    float2 max_uv = max(uv_max, float2(0.5, 0.5));
    float2 uv_min = inv_tex * 0.5;
    float2 uv_hi  = max_uv - inv_tex * 1.5;

    float2 base_uv = clamp(input.uv * max_uv, uv_min, uv_hi);

    // Ratio between displayed pixels and source pixels (in active area).
    float2 active_tex_px = tsize * max_uv;
    float2 downscale = active_tex_px / max(vp_size, float2(1.0, 1.0));
    float  max_down = max(downscale.x, downscale.y);

    float3 rgb;
    if (max_down > 1.15) {
        // Supersampled 4-tap Rotated Grid (RGSS) box filter eliminates jagged edges
        // and shimmering text when downscaling 1080p into a compact laptop window.
        float2 dx = (downscale * inv_tex) * float2(0.375,  0.125);
        float2 dy = (downscale * inv_tex) * float2(-0.125, 0.375);
        float3 c0 = sample_nv12_rgb(clamp(base_uv + dx, uv_min, uv_hi));
        float3 c1 = sample_nv12_rgb(clamp(base_uv - dx, uv_min, uv_hi));
        float3 c2 = sample_nv12_rgb(clamp(base_uv + dy, uv_min, uv_hi));
        float3 c3 = sample_nv12_rgb(clamp(base_uv - dy, uv_min, uv_hi));
        rgb = (c0 + c1 + c2 + c3) * 0.25;
    } else {
        // Near 1:1 or upscaling: clean bilinear + very gentle native-texel sharpening (no halos).
        float3 c = sample_nv12_rgb(base_uv);
        float3 n = sample_nv12_rgb(clamp(base_uv + float2(0.0, -inv_tex.y), uv_min, uv_hi));
        float3 s = sample_nv12_rgb(clamp(base_uv + float2(0.0,  inv_tex.y), uv_min, uv_hi));
        float3 w = sample_nv12_rgb(clamp(base_uv + float2(-inv_tex.x, 0.0), uv_min, uv_hi));
        float3 e = sample_nv12_rgb(clamp(base_uv + float2( inv_tex.x, 0.0), uv_min, uv_hi));
        float3 blur = (n + s + w + e) * 0.25;
        rgb = saturate(c + (c - blur) * 0.16);
    }

    // Chrome DevTools-style circular touch cursor (anti-aliased SDF)
    if (cursor_radius > 0.0 && cursor_px.x >= -100.0) {
        float2 px = input.uv * vp_size;
        float dist = length(px - cursor_px);
        float r = cursor_radius;

        // Subtle dark outer shadow for visibility on pure white apps
        float shadow = smoothstep(r + 2.4, r + 0.6, dist) * 0.28;
        rgb = lerp(rgb, float3(0.0, 0.0, 0.0), shadow);

        // Translucent inner fill
        float fill_alpha = lerp(0.18, 0.30, cursor_pressed);
        float3 fill_col = lerp(float3(1.0, 1.0, 1.0), float3(0.37, 0.42, 0.82), cursor_pressed);
        float fill = smoothstep(r, r - 1.2, dist) * fill_alpha;
        rgb = lerp(rgb, fill_col, fill);

        // Crisp outer ring
        float ring = smoothstep(1.55, 0.35, abs(dist - (r - 0.5)));
        float3 ring_col = lerp(float3(1.0, 1.0, 1.0), float3(0.55, 0.60, 0.96), cursor_pressed);
        rgb = lerp(rgb, ring_col, ring * 0.82);
    }

    return float4(rgb, 1.0);
}
"#;

/// Cursor overlay state passed from `shunt-app` each frame.
#[derive(Clone, Copy, Debug)]
pub struct TouchCursorState {
    pub enabled: bool,
    pub visible: bool,
    /// Window client X coordinate in pixels.
    pub client_x: f32,
    /// Window client Y coordinate in pixels.
    pub client_y: f32,
    pub pressed: bool,
}

impl Default for TouchCursorState {
    fn default() -> Self {
        Self {
            enabled: true,
            visible: false,
            client_x: -1000.0,
            client_y: -1000.0,
            pressed: false,
        }
    }
}

/// Zero-copy-ready Direct3D 11 renderer with GPU NV12→RGB shader conversion and touch cursor.
pub struct D3d11Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swapchain: IDXGISwapChain1,
    rtv: Option<ID3D11RenderTargetView>,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    cursor_cb: ID3D11Buffer,
    tex_y: Option<ID3D11Texture2D>,
    tex_uv: Option<ID3D11Texture2D>,
    srv_y: Option<ID3D11ShaderResourceView>,
    srv_uv: Option<ID3D11ShaderResourceView>,
    tex_w: u32,
    tex_h: u32,
    width: u32,
    height: u32,
}

impl D3d11Renderer {
    pub fn new(hwnd: HWND, width: u32, height: u32) -> Result<Self> {
        let width = width.max(1);
        let height = height.max(1);

        let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;

        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }

        let device = device.ok_or_else(|| Error::from_hresult(E_FAIL))?;
        let context = context.ok_or_else(|| Error::from_hresult(E_FAIL))?;

        let dxgi_device: IDXGIDevice = device.cast()?;
        let adapter = unsafe { dxgi_device.GetAdapter()? };
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };

        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..Default::default()
        };

        let swapchain = unsafe { factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)? };

        if let Ok(sc2) = swapchain.cast::<IDXGISwapChain2>() {
            unsafe {
                let _ = sc2.SetMaximumFrameLatency(1);
            }
        }

        let (vs, ps, sampler) = compile_nv12_pipeline(&device)?;

        let cb_desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<CursorParams>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let mut cursor_cb = None;
        unsafe {
            device.CreateBuffer(&cb_desc, None, Some(&mut cursor_cb))?;
        }
        let cursor_cb = cursor_cb.ok_or_else(|| Error::from_hresult(E_FAIL))?;

        let mut renderer = Self {
            device,
            context,
            swapchain,
            rtv: None,
            vs,
            ps,
            sampler,
            cursor_cb,
            tex_y: None,
            tex_uv: None,
            srv_y: None,
            srv_uv: None,
            tex_w: 0,
            tex_h: 0,
            width,
            height,
        };
        renderer.create_rtv()?;
        Ok(renderer)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Exposes the underlying Direct3D 11 device for Media Foundation D3D11VA binding.
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return Ok(());
        }

        self.rtv = None;
        unsafe {
            self.context.ClearState();
            self.swapchain.ResizeBuffers(
                2,
                width,
                height,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )?;
        }
        self.width = width;
        self.height = height;
        self.create_rtv()
    }

    pub fn upload_nv12(&mut self, width: u32, height: u32, stride: u32, data: &[u8]) -> Result<()> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let stride_usize = stride as usize;
        let y_bytes = match stride_usize.checked_mul(height as usize) {
            Some(n) if n <= data.len() => n,
            _ => return Ok(()),
        };
        if width != self.tex_w || height != self.tex_h {
            self.recreate_nv12_textures(width, height)?;
        }

        let y_plane = &data[..y_bytes];
        let uv_plane = &data[y_bytes..];

        if let Some(tex_y) = &self.tex_y {
            upload_plane(&self.context, tex_y, y_plane, stride_usize, width as usize, height as usize)?;
        }
        if let Some(tex_uv) = &self.tex_uv {
            upload_plane(
                &self.context,
                tex_uv,
                uv_plane,
                stride_usize,
                width as usize,
                (height as usize) / 2,
            )?;
        }
        Ok(())
    }

    pub fn render_frame(
        &self,
        bg: Rgba,
        aspect_mode: AspectMode,
        cursor: TouchCursorState,
        active_size: (u32, u32),
        vsync: bool,
    ) -> Result<()> {
        if let Some(rtv) = &self.rtv {
            let rgba = bg.to_f32();
            unsafe {
                self.context.ClearRenderTargetView(rtv, &rgba);

                if let (Some(srv_y), Some(srv_uv)) = (&self.srv_y, &self.srv_uv) {
                    if self.tex_w > 0 && self.tex_h > 0 {
                        // Compute exact active UV max (trim NV12 macroblock padding, min 2px safety margin).
                        let active_w = active_size.0.min(self.tex_w).max(1) as f32;
                        let active_h = active_size.1.min(self.tex_h).max(1) as f32;
                        let uv_max_x = ((active_w - 2.0) / self.tex_w as f32).clamp(0.5, 1.0);
                        let uv_max_y = ((active_h - 2.0) / self.tex_h as f32).clamp(0.5, 1.0);

                        let vp = compute_viewport(
                            self.width as f32,
                            self.height as f32,
                            active_w,
                            active_h,
                            aspect_mode,
                        );

                        let params = if cursor.enabled && cursor.visible {
                            CursorParams {
                                cursor_px: [cursor.client_x - vp.x, cursor.client_y - vp.y],
                                vp_size: [vp.width.max(1.0), vp.height.max(1.0)],
                                radius: if cursor.pressed { 11.0 } else { 14.0 },
                                pressed: if cursor.pressed { 1.0 } else { 0.0 },
                                uv_max: [uv_max_x, uv_max_y],
                                tex_size: [self.tex_w as f32, self.tex_h as f32],
                                _pad: [0.0, 0.0],
                            }
                        } else {
                            CursorParams {
                                cursor_px: [-1000.0, -1000.0],
                                vp_size: [vp.width.max(1.0), vp.height.max(1.0)],
                                radius: 0.0,
                                pressed: 0.0,
                                uv_max: [uv_max_x, uv_max_y],
                                tex_size: [self.tex_w as f32, self.tex_h as f32],
                                _pad: [0.0, 0.0],
                            }
                        };
                        self.upload_cursor_params(params)?;

                        let d3d_vp = D3D11_VIEWPORT {
                            TopLeftX: vp.x,
                            TopLeftY: vp.y,
                            Width: vp.width,
                            Height: vp.height,
                            MinDepth: 0.0,
                            MaxDepth: 1.0,
                        };
                        self.context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                        self.context.RSSetViewports(Some(&[d3d_vp]));
                        self.context
                            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                        self.context.VSSetShader(&self.vs, None);
                        self.context.PSSetShader(&self.ps, None);
                        self.context
                            .PSSetConstantBuffers(0, Some(&[Some(self.cursor_cb.clone())]));
                        self.context
                            .PSSetShaderResources(0, Some(&[Some(srv_y.clone()), Some(srv_uv.clone())]));
                        self.context
                            .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
                        self.context.Draw(4, 0);
                    }
                }

                self.swapchain
                    .Present(u32::from(vsync), DXGI_PRESENT(0))
                    .ok()?;
            }
        }
        Ok(())
    }

    pub fn render_clear(&self, color: Rgba, vsync: bool) -> Result<()> {
        self.render_frame(
            color,
            AspectMode::Fit,
            TouchCursorState::default(),
            (self.tex_w.max(1), self.tex_h.max(1)),
            vsync,
        )
    }

    fn upload_cursor_params(&self, params: CursorParams) -> Result<()> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(&self.cursor_cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            ptr::copy_nonoverlapping(
                &params as *const CursorParams,
                mapped.pData as *mut CursorParams,
                1,
            );
            self.context.Unmap(&self.cursor_cb, 0);
        }
        Ok(())
    }

    fn recreate_nv12_textures(&mut self, width: u32, height: u32) -> Result<()> {
        let y_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let uv_desc = D3D11_TEXTURE2D_DESC {
            Width: (width / 2).max(1),
            Height: (height / 2).max(1),
            Format: DXGI_FORMAT_R8G8_UNORM,
            ..y_desc
        };

        let mut tex_y = None;
        let mut tex_uv = None;
        let mut srv_y = None;
        let mut srv_uv = None;

        unsafe {
            self.device.CreateTexture2D(&y_desc, None, Some(&mut tex_y))?;
            self.device.CreateTexture2D(&uv_desc, None, Some(&mut tex_uv))?;
            if let Some(ty) = &tex_y {
                self.device.CreateShaderResourceView(ty, None, Some(&mut srv_y))?;
            }
            if let Some(tuv) = &tex_uv {
                self.device.CreateShaderResourceView(tuv, None, Some(&mut srv_uv))?;
            }
        }

        self.tex_y = tex_y;
        self.tex_uv = tex_uv;
        self.srv_y = srv_y;
        self.srv_uv = srv_uv;
        self.tex_w = width;
        self.tex_h = height;
        Ok(())
    }

    fn create_rtv(&mut self) -> Result<()> {
        let backbuffer: ID3D11Texture2D = unsafe { self.swapchain.GetBuffer(0)? };
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe {
            self.device
                .CreateRenderTargetView(&backbuffer, None, Some(&mut rtv))?;
        }
        self.rtv = rtv;
        Ok(())
    }
}

fn compile_nv12_pipeline(
    device: &ID3D11Device,
) -> Result<(ID3D11VertexShader, ID3D11PixelShader, ID3D11SamplerState)> {
    let vs_blob = compile_hlsl(NV12_SHADER_HLSL, s!("vs_main"), s!("vs_5_0"))?;
    let ps_blob = compile_hlsl(NV12_SHADER_HLSL, s!("ps_main"), s!("ps_5_0"))?;

    let mut vs = None;
    let mut ps = None;
    let mut sampler = None;

    let samp_desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        ..Default::default()
    };

    unsafe {
        let vs_bytes =
            std::slice::from_raw_parts(vs_blob.GetBufferPointer() as *const u8, vs_blob.GetBufferSize());
        let ps_bytes =
            std::slice::from_raw_parts(ps_blob.GetBufferPointer() as *const u8, ps_blob.GetBufferSize());

        device.CreateVertexShader(vs_bytes, None, Some(&mut vs))?;
        device.CreatePixelShader(ps_bytes, None, Some(&mut ps))?;
        device.CreateSamplerState(&samp_desc, Some(&mut sampler))?;
    }

    Ok((
        vs.ok_or_else(|| Error::from_hresult(E_FAIL))?,
        ps.ok_or_else(|| Error::from_hresult(E_FAIL))?,
        sampler.ok_or_else(|| Error::from_hresult(E_FAIL))?,
    ))
}

fn compile_hlsl(
    src: &str,
    entry: windows::core::PCSTR,
    target: windows::core::PCSTR,
) -> Result<ID3DBlob> {
    let mut blob: Option<ID3DBlob> = None;
    let mut err_blob: Option<ID3DBlob> = None;
    unsafe {
        D3DCompile(
            src.as_ptr() as *const _,
            src.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut blob,
            Some(&mut err_blob),
        )?;
    }
    blob.ok_or_else(|| Error::from_hresult(E_FAIL))
}

fn upload_plane(
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    src: &[u8],
    src_stride: usize,
    row_bytes: usize,
    rows: usize,
) -> Result<()> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        context.Map(tex, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        let dst = mapped.pData as *mut u8;
        let dst_pitch = mapped.RowPitch as usize;
        for row in 0..rows {
            let src_off = row * src_stride;
            if src_off + row_bytes > src.len() {
                break;
            }
            ptr::copy_nonoverlapping(
                src.as_ptr().add(src_off),
                dst.add(row * dst_pitch),
                row_bytes,
            );
        }
        context.Unmap(tex, 0);
    }
    Ok(())
}
