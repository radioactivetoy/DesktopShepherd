//! Draws egui's output (triangles + textures) with Direct3D 11 into a transparent swap chain
//! that Windows' composition system shows. One renderer (one GPU device) serves every box;
//! each box has its own swap chain. Colours are egui's premultiplied sRGB values, blended as
//! premultiplied alpha, so a box's contents look the same as with the previous renderer.
//! A box's edge (`edge::Edge`, a paint callback) has its own shader, drawn in its place in order.

#![cfg(windows)]

use egui::{self, epaint::Primitive, ClippedPrimitive, TextureId, TexturesDelta};
use std::collections::HashMap;
use windows::core::{s, Result};
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// The shaders, compiled ahead of time from `shaders/egui.hlsl` by `scripts\compile-shaders.ps1`
/// (shader model 4.0 bytecode: any graphics card or WARP turns it into its own code, so one
/// file serves every PC). Nothing is compiled at run time, so the shader compiler library
/// (`d3dcompiler_47.dll`, about 4 MB) is never loaded.
const VS_BYTECODE: &[u8] = include_bytes!("shaders/egui_vs.cso");
const PS_BYTECODE: &[u8] = include_bytes!("shaders/egui_ps.cso");
/// The box edge's own shaders, from `shaders/edge.hlsl`.
const EDGE_VS_BYTECODE: &[u8] = include_bytes!("shaders/edge_vs.cso");
const EDGE_PS_BYTECODE: &[u8] = include_bytes!("shaders/edge_ps.cso");
/// Size of the edge shader's constant buffer (see `edge::constants`).
const EDGE_CBUF_BYTES: usize = 28 * 4;

/// What drawing edges needs: made once; the one small buffer is filled again for each edge.
struct EdgeGpu {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cbuf: ID3D11Buffer,
}

impl EdgeGpu {
    unsafe fn new(device: &ID3D11Device) -> Result<Self> {
        let fail = || windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL);
        let mut vs = None;
        device.CreateVertexShader(EDGE_VS_BYTECODE, None, Some(&mut vs))?;
        let mut ps = None;
        device.CreatePixelShader(EDGE_PS_BYTECODE, None, Some(&mut ps))?;
        let mut cbuf = None;
        device.CreateBuffer(
            &D3D11_BUFFER_DESC {
                ByteWidth: EDGE_CBUF_BYTES as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut cbuf),
        )?;
        Ok(Self { vs: vs.ok_or_else(fail)?, ps: ps.ok_or_else(fail)?, cbuf: cbuf.ok_or_else(fail)? })
    }
}

struct Tex {
    tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    size: [usize; 2],
}

pub struct Renderer {
    pub device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    /// None when the edge shaders could not be made: plain outlines are drawn then (`edge.rs`).
    edge: Option<EdgeGpu>,
    layout: ID3D11InputLayout,
    cbuf: ID3D11Buffer,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    sampler: ID3D11SamplerState,
    textures: HashMap<TextureId, Tex>,
    vbuf: Option<(ID3D11Buffer, usize)>,
    ibuf: Option<(ID3D11Buffer, usize)>,
    /// How much of the vertex / index buffers the last frames used, so a buffer that one huge
    /// frame made big is given back (see `Fit`).
    vfit: Fit,
    ifit: Fit,
    /// Work vectors for one frame, kept between frames so a frame doesn't allocate and grow them
    /// again every time (given back when a huge frame made them big).
    scratch_verts: Vec<u8>,
    scratch_idx: Vec<u32>,
    scratch_draws: Vec<Draw>,
}

/// One draw call of a frame, in drawing order.
enum Draw {
    /// Texture, clip rectangle, first index, index count, base vertex.
    Mesh(TextureId, egui::Rect, u32, u32, i32),
    /// Clip rectangle and the edge shader's numbers.
    Edge(egui::Rect, [f32; EDGE_CBUF_BYTES / 4]),
}

// The vertices are copied to the graphics card as they are: this is the layout the shader's input
// declaration (position, uv, colour) expects. Fails to build if egui ever changes it.
const _: () = {
    use egui::epaint::Vertex;
    assert!(std::mem::size_of::<Vertex>() == 20);
    assert!(std::mem::offset_of!(Vertex, pos) == 0);
    assert!(std::mem::offset_of!(Vertex, uv) == 8);
    assert!(std::mem::offset_of!(Vertex, color) == 16);
};

/// Looks at the biggest need over a window of frames: when the buffer is more than 4 times that
/// (and over 256 KB), it is dropped and made again at the size really needed.
#[derive(Default)]
struct Fit {
    frames: u32,
    peak: usize,
}

impl Fit {
    const WINDOW: u32 = 600;
    /// Called once per frame with the bytes needed; true when the buffer should be made smaller.
    fn too_big(&mut self, need: usize, cap: usize) -> bool {
        self.peak = self.peak.max(need);
        self.frames += 1;
        if self.frames < Self::WINDOW {
            return false;
        }
        let shrink = cap > 256 * 1024 && cap > self.peak.saturating_mul(4);
        *self = Fit::default();
        shrink
    }
}

impl Renderer {
    pub fn new() -> Result<Self> {
        // The graphics card first; if it can't (old GPU, some Remote Desktop setups), Windows'
        // software DirectX ("WARP"): same pictures, drawn by the processor.
        Self::with_drivers(&[D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP])
    }

    /// The renderer on the first of `drivers` that works.
    fn with_drivers(drivers: &[D3D_DRIVER_TYPE]) -> Result<Self> {
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut ctx: Option<ID3D11DeviceContext> = None;
            let mut made = Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL));
            for (n, &driver) in drivers.iter().enumerate() {
                made = D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut ctx),
                );
                if made.is_ok() {
                    if driver == D3D_DRIVER_TYPE_WARP && n > 0 {
                        crate::storage::log_line("graphics card unavailable for DirectX; using software DirectX (WARP)");
                    }
                    break;
                }
            }
            made?;
            let fail = || windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL);
            let device = device.ok_or_else(fail)?;
            let ctx = ctx.ok_or_else(fail)?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;

            let (vs_code, ps_code) = (VS_BYTECODE, PS_BYTECODE);
            let mut vs = None;
            device.CreateVertexShader(vs_code, None, Some(&mut vs))?;
            let mut ps = None;
            device.CreatePixelShader(ps_code, None, Some(&mut ps))?;
            let elems = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("POSITION"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 0,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("TEXCOORD"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 8,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("COLOR"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    InputSlot: 0,
                    AlignedByteOffset: 16,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
            ];
            let mut layout = None;
            device.CreateInputLayout(&elems, vs_code, Some(&mut layout))?;
            let mut cbuf = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 16,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut cbuf),
            )?;
            // Premultiplied alpha: result = src + (1 - src.a) * dst.
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device.CreateBlendState(&bd, Some(&mut blend))?;
            let mut raster = None;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    ScissorEnable: true.into(),
                    DepthClipEnable: false.into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            let mut sampler = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let edge = match EdgeGpu::new(&device) {
                Ok(e) => Some(e),
                Err(e) => {
                    crate::storage::log_line(&format!("box edge shader unavailable, drawing plain borders: {e:?}"));
                    None
                }
            };
            crate::edge::set_shader_missing(edge.is_none());
            Ok(Self {
                edge,
                device,
                ctx,
                factory,
                vs: vs.ok_or_else(fail)?,
                ps: ps.ok_or_else(fail)?,
                layout: layout.ok_or_else(fail)?,
                cbuf: cbuf.ok_or_else(fail)?,
                blend: blend.ok_or_else(fail)?,
                raster: raster.ok_or_else(fail)?,
                sampler: sampler.ok_or_else(fail)?,
                textures: HashMap::new(),
                vbuf: None,
                ibuf: None,
                vfit: Fit::default(),
                ifit: Fit::default(),
                scratch_verts: Vec::new(),
                scratch_idx: Vec::new(),
                scratch_draws: Vec::new(),
            })
        }
    }

    /// A transparent swap chain for one box (shown by Windows' composition system).
    pub fn create_swapchain(&self, w: u32, h: u32) -> Result<IDXGISwapChain1> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            self.factory.CreateSwapChainForComposition(&self.device, &desc, None)
        }
    }

    /// An ordinary (not see-through) swap chain for a normal window: menus and settings.
    pub fn create_swapchain_for_hwnd(&self, hwnd: windows::Win32::Foundation::HWND, w: u32, h: u32) -> Result<IDXGISwapChain1> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                // While the person drags the window bigger, new areas stay empty instead of
                // showing a stretched picture; the next frame fills them.
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let sc = self.factory.CreateSwapChainForHwnd(&self.device, hwnd, &desc, None, None)?;
            // No Alt+Enter full-screen switching.
            let _ = self.factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
            Ok(sc)
        }
    }

    pub fn update_textures(&mut self, delta: &TexturesDelta) {
        for (id, d) in &delta.set {
            let (size, pixels): ([usize; 2], Vec<u8>) = match &d.image {
                egui::ImageData::Color(img) => (img.size, img.pixels.iter().flat_map(|c| c.to_array()).collect()),
                egui::ImageData::Font(f) => (f.size, f.srgba_pixels(None).flat_map(|c| c.to_array()).collect()),
            };
            // An image with no pixels can't be a texture (and would make the card read past the data).
            if size[0] == 0 || size[1] == 0 || pixels.len() < size[0] * size[1] * 4 {
                continue;
            }
            unsafe {
                match (d.pos, self.textures.get(id)) {
                    (Some(pos), Some(t)) if pos[0] + size[0] <= t.size[0] && pos[1] + size[1] <= t.size[1] => {
                        let b = D3D11_BOX {
                            left: pos[0] as u32,
                            top: pos[1] as u32,
                            front: 0,
                            right: (pos[0] + size[0]) as u32,
                            bottom: (pos[1] + size[1]) as u32,
                            back: 1,
                        };
                        self.ctx.UpdateSubresource(&t.tex, 0, Some(&b), pixels.as_ptr() as *const _, (size[0] * 4) as u32, 0);
                    }
                    _ => {
                        if let Some(t) = self.make_texture(size, &pixels) {
                            self.textures.insert(*id, t);
                        }
                    }
                }
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    unsafe fn make_texture(&self, size: [usize; 2], pixels: &[u8]) -> Option<Tex> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0].max(1) as u32,
            Height: size[1].max(1) as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let init = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const _, SysMemPitch: (size[0] * 4) as u32, SysMemSlicePitch: 0 };
        let mut tex = None;
        self.device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)).ok()?;
        let tex = tex?;
        let mut srv = None;
        self.device.CreateShaderResourceView(&tex, None, Some(&mut srv)).ok()?;
        Some(Tex { tex, srv: srv?, size })
    }

    unsafe fn ensure_buffer(&self, slot: &mut Option<(ID3D11Buffer, usize)>, bytes: usize, bind: D3D11_BIND_FLAG) -> Option<ID3D11Buffer> {
        if let Some((b, cap)) = slot {
            if *cap >= bytes {
                return Some(b.clone());
            }
        }
        let cap = bytes.next_power_of_two().max(4096);
        let mut buf = None;
        self.device
            .CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: cap as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: bind.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut buf),
            )
            .ok()?;
        let buf = buf?;
        *slot = Some((buf.clone(), cap));
        Some(buf)
    }

    /// Draws one box's frame into its swap chain and shows it.
    pub fn render(&mut self, swapchain: &IDXGISwapChain1, size_px: [u32; 2], ppp: f32, prims: &[ClippedPrimitive]) -> Result<()> {
        unsafe {
            let back: ID3D11Texture2D = swapchain.GetBuffer(0)?;
            self.draw(&back, size_px, ppp, prims)?;
            drop(back);
            swapchain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// Draws a frame into an off-screen picture and returns it as RGBA rows (opaque), for
    /// `--screenshot`.
    pub fn render_offscreen(&mut self, size_px: [u32; 2], ppp: f32, prims: &[ClippedPrimitive]) -> Result<Vec<u8>> {
        let mut out = self.draw_and_read(size_px, ppp, prims)?;
        for px in out.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Ok(out)
    }

    /// Draws a frame into an off-screen picture and reads it back as RGBA rows.
    fn draw_and_read(&mut self, size_px: [u32; 2], ppp: f32, prims: &[ClippedPrimitive]) -> Result<Vec<u8>> {
        unsafe {
            let fail = || windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL);
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: size_px[0].max(1),
                Height: size_px[1].max(1),
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let mut target = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut target))?;
            let target = target.ok_or_else(fail)?;
            self.draw(&target, size_px, ppp, prims)?;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.ok_or_else(fail)?;
            self.ctx.CopyResource(&staging, &target);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let (w, h) = (size_px[0] as usize, size_px[1] as usize);
            let mut out = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4);
                for px in row.chunks_exact(4) {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
            self.ctx.Unmap(&staging, 0);
            Ok(out)
        }
    }

    /// Draws egui's triangles into a texture (a swap chain's back buffer or an off-screen one).
    fn draw(&mut self, target: &ID3D11Texture2D, size_px: [u32; 2], ppp: f32, prims: &[ClippedPrimitive]) -> Result<()> {
        unsafe {
            let mut rtv = None;
            self.device.CreateRenderTargetView(target, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?;
            let ctx = &self.ctx;
            ctx.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 0.0]);
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: size_px[0] as f32,
                Height: size_px[1] as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            // Screen size in points (vertices come in points).
            let screen = [size_px[0] as f32 / ppp, size_px[1] as f32 / ppp, 0.0f32, 0.0f32];
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            if ctx.Map(&self.cbuf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                std::ptr::copy_nonoverlapping(screen.as_ptr() as *const u8, m.pData as *mut u8, 16);
                ctx.Unmap(&self.cbuf, 0);
            }
            ctx.IASetInputLayout(&self.layout);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cbuf.clone())]));
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.OMSetBlendState(&self.blend, Some(&[0.0; 4]), 0xffff_ffff);
            ctx.RSSetState(&self.raster);

            // All meshes into one vertex/index buffer (the work vectors are reused every frame).
            let mut verts = std::mem::take(&mut self.scratch_verts);
            let mut idx = std::mem::take(&mut self.scratch_idx);
            let mut draws = std::mem::take(&mut self.scratch_draws);
            verts.clear();
            idx.clear();
            draws.clear();
            let (mut vertex_count, mut index_count) = (0usize, 0usize);
            for cp in prims {
                if let Primitive::Mesh(mesh) = &cp.primitive {
                    vertex_count += mesh.vertices.len();
                    index_count += mesh.indices.len();
                }
            }
            verts.reserve(vertex_count * 20);
            idx.reserve(index_count);
            for cp in prims {
                match &cp.primitive {
                    Primitive::Mesh(mesh) => {
                        if mesh.indices.is_empty() {
                            continue;
                        }
                        let base = (verts.len() / 20) as i32;
                        // SAFETY: `Vertex` is plain data of exactly 20 bytes (checked above).
                        verts.extend_from_slice(std::slice::from_raw_parts(mesh.vertices.as_ptr() as *const u8, mesh.vertices.len() * 20));
                        let start = idx.len() as u32;
                        idx.extend_from_slice(&mesh.indices);
                        draws.push(Draw::Mesh(mesh.texture_id, cp.clip_rect, start, mesh.indices.len() as u32, base));
                    }
                    Primitive::Callback(cb) => {
                        if let Some(e) = cb.callback.downcast_ref::<crate::edge::Edge>() {
                            draws.push(Draw::Edge(cp.clip_rect, crate::edge::constants(e, cb.rect, ppp, size_px)));
                        }
                    }
                }
            }
            if !draws.is_empty() {
                let mut vslot = self.vbuf.take();
                let mut islot = self.ibuf.take();
                if vslot.as_ref().is_some_and(|(_, cap)| self.vfit.too_big(verts.len(), *cap)) {
                    vslot = None;
                }
                if islot.as_ref().is_some_and(|(_, cap)| self.ifit.too_big(idx.len() * 4, *cap)) {
                    islot = None;
                }
                let vb = self.ensure_buffer(&mut vslot, verts.len(), D3D11_BIND_VERTEX_BUFFER);
                let ib = self.ensure_buffer(&mut islot, idx.len() * 4, D3D11_BIND_INDEX_BUFFER);
                self.vbuf = vslot;
                self.ibuf = islot;
                let mut meshes_ready = false;
                if let (Some(vb), Some(ib)) = (vb, ib) {
                    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                    if ctx.Map(&vb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                        std::ptr::copy_nonoverlapping(verts.as_ptr(), m.pData as *mut u8, verts.len());
                        ctx.Unmap(&vb, 0);
                    }
                    if ctx.Map(&ib, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                        std::ptr::copy_nonoverlapping(idx.as_ptr() as *const u8, m.pData as *mut u8, idx.len() * 4);
                        ctx.Unmap(&ib, 0);
                    }
                    let stride = 20u32;
                    let offset = 0u32;
                    ctx.IASetVertexBuffers(0, 1, Some(&Some(vb.clone())), Some(&stride), Some(&offset));
                    ctx.IASetIndexBuffer(&ib, DXGI_FORMAT_R32_UINT, 0);
                    meshes_ready = true;
                }
                let scissor = |clip: egui::Rect| {
                    let r = RECT {
                        left: (clip.min.x * ppp).round().max(0.0) as i32,
                        top: (clip.min.y * ppp).round().max(0.0) as i32,
                        right: (clip.max.x * ppp).round().min(size_px[0] as f32) as i32,
                        bottom: (clip.max.y * ppp).round().min(size_px[1] as f32) as i32,
                    };
                    (r.right > r.left && r.bottom > r.top).then_some(r)
                };
                // Which shaders are set now: the ones for egui's triangles, or the edge's.
                let mut on_edge = false;
                for draw in &draws {
                    match draw {
                        &Draw::Mesh(tex, clip, start, count, base) => {
                            let (true, Some(t), Some(r)) = (meshes_ready, self.textures.get(&tex), scissor(clip)) else { continue };
                            if on_edge {
                                ctx.VSSetShader(&self.vs, None);
                                ctx.VSSetConstantBuffers(0, Some(&[Some(self.cbuf.clone())]));
                                ctx.PSSetShader(&self.ps, None);
                                on_edge = false;
                            }
                            ctx.RSSetScissorRects(Some(&[r]));
                            ctx.PSSetShaderResources(0, Some(&[Some(t.srv.clone())]));
                            ctx.DrawIndexed(count, start, base);
                        }
                        Draw::Edge(clip, numbers) => {
                            let (Some(e), Some(r)) = (&self.edge, scissor(*clip)) else { continue };
                            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                            if ctx.Map(&e.cbuf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_err() {
                                continue;
                            }
                            std::ptr::copy_nonoverlapping(numbers.as_ptr() as *const u8, m.pData as *mut u8, EDGE_CBUF_BYTES);
                            ctx.Unmap(&e.cbuf, 0);
                            if !on_edge {
                                ctx.VSSetShader(&e.vs, None);
                                ctx.VSSetConstantBuffers(0, Some(&[Some(e.cbuf.clone())]));
                                ctx.PSSetShader(&e.ps, None);
                                ctx.PSSetConstantBuffers(0, Some(&[Some(e.cbuf.clone())]));
                                on_edge = true;
                            }
                            ctx.RSSetScissorRects(Some(&[r]));
                            ctx.Draw(6, 0);
                        }
                    }
                }
            }
            ctx.OMSetRenderTargets(None, None);
            // Keep the work vectors for the next frame, unless one huge frame made them big.
            if verts.capacity() > (1 << 20) && verts.capacity() > verts.len().saturating_mul(8) {
                verts = Vec::new();
            }
            if idx.capacity() > (1 << 18) && idx.capacity() > idx.len().saturating_mul(8) {
                idx = Vec::new();
            }
            self.scratch_verts = verts;
            self.scratch_idx = idx;
            self.scratch_draws = draws;
            Ok(())
        }
    }

    pub fn resize(&self, swapchain: &IDXGISwapChain1, w: u32, h: u32) -> Result<()> {
        unsafe { swapchain.ResizeBuffers(2, w.max(1), h.max(1), DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0)) }
    }
}

#[cfg(test)]
mod shader_tests {
    #[test]
    fn the_embedded_shaders_are_compiled_bytecode() {
        // Compiled Direct3D shaders start with "DXBC".
        assert!(super::VS_BYTECODE.starts_with(b"DXBC") && super::VS_BYTECODE.len() > 100);
        assert!(super::PS_BYTECODE.starts_with(b"DXBC") && super::PS_BYTECODE.len() > 100);
        assert!(super::EDGE_VS_BYTECODE.starts_with(b"DXBC") && super::EDGE_VS_BYTECODE.len() > 100);
        assert!(super::EDGE_PS_BYTECODE.starts_with(b"DXBC") && super::EDGE_PS_BYTECODE.len() > 100);
    }
}

#[cfg(test)]
mod fit_tests {
    use super::Fit;

    #[test]
    fn a_buffer_made_big_by_one_frame_is_given_back() {
        let mut f = Fit::default();
        // 599 small frames in a 2 MB buffer: not yet.
        for _ in 0..Fit::WINDOW - 1 {
            assert!(!f.too_big(10_000, 2 << 20));
        }
        assert!(f.too_big(10_000, 2 << 20));
    }

    #[test]
    fn a_buffer_that_is_used_stays() {
        let mut f = Fit::default();
        for i in 0..Fit::WINDOW {
            let need = if i == 5 { 1 << 20 } else { 1000 };
            assert!(!f.too_big(need, 2 << 20));
        }
        // Small buffers are never worth remaking.
        let mut f = Fit::default();
        for _ in 0..Fit::WINDOW {
            assert!(!f.too_big(10, 64 * 1024));
        }
    }
}

/// The edge shader drawn for real, on Windows' software DirectX.
#[cfg(test)]
mod edge_tests {
    use super::*;
    use crate::edge::{Edge, Kind};
    use egui::{Pos2, Rect};

    /// Draws `edges` on the box `rect` (points) into a 64x64 picture; None without a WARP device.
    fn draw(ppp: f32, rect: Rect, edges: &[Edge]) -> Option<Vec<u8>> {
        let mut r = Renderer::with_drivers(&[D3D_DRIVER_TYPE_WARP]).ok()?;
        assert!(r.edge.is_some(), "the edge shader did not load");
        let clip_rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(64.0 / ppp, 64.0 / ppp));
        let prims: Vec<ClippedPrimitive> = edges
            .iter()
            .map(|e| ClippedPrimitive { clip_rect, primitive: Primitive::Callback(egui::PaintCallback { rect, callback: std::sync::Arc::new(*e) }) })
            .collect();
        Some(r.draw_and_read([64, 64], ppp, &prims).expect("drawing failed"))
    }

    fn pixel(picture: &[u8], x: usize, y: usize) -> [u8; 4] {
        let i = (y * 64 + x) * 4;
        [picture[i], picture[i + 1], picture[i + 2], picture[i + 3]]
    }

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const CLEAR: [u8; 4] = [0, 0, 0, 0];

    #[test]
    fn a_border_lies_on_the_outline_only() {
        let e = Edge { kind: Kind::Border { width: 2.0 }, radii: [16.0, 0.0, 16.0, 16.0], color: RED, color2: RED };
        let Some(p) = draw(1.0, Rect::from_min_max(Pos2::new(4.0, 4.0), Pos2::new(60.0, 60.0)), &[e]) else { return };
        assert_eq!(pixel(&p, 32, 32), CLEAR, "centre");
        assert_eq!(pixel(&p, 32, 4), [255, 0, 0, 255], "top side");
        assert_eq!(pixel(&p, 32, 5), [255, 0, 0, 255], "top side, second pixel");
        assert_eq!(pixel(&p, 32, 6), CLEAR, "inside the border");
        assert_eq!(pixel(&p, 4, 32), [255, 0, 0, 255], "left side");
        assert_eq!(pixel(&p, 4, 4), CLEAR, "outside the round corner");
        assert_eq!(pixel(&p, 59, 4), [255, 0, 0, 255], "the square corner");
        assert_eq!(pixel(&p, 2, 32), CLEAR, "outside the box");
    }

    #[test]
    fn the_mouse_light_is_on_the_outline_near_the_mouse_only() {
        let kind = Kind::Light { width: 2.0, at: Pos2::new(32.0, 4.0), radius: 30.0 };
        let e = Edge { kind, radii: [8.0; 4], color: RED, color2: RED };
        let Some(p) = draw(1.0, Rect::from_min_max(Pos2::new(4.0, 4.0), Pos2::new(60.0, 60.0)), &[e]) else { return };
        assert!(pixel(&p, 32, 4)[3] > 240, "under the mouse");
        assert_eq!(pixel(&p, 32, 6), CLEAR, "inside the border");
        assert_eq!(pixel(&p, 32, 59), CLEAR, "the far side");
        assert_eq!(pixel(&p, 32, 32), CLEAR, "centre");
    }

    #[test]
    fn a_one_point_border_is_one_pixel_at_125_percent() {
        let e = Edge { kind: Kind::Border { width: 1.0 }, radii: [8.0; 4], color: RED, color2: RED };
        let Some(p) = draw(1.25, Rect::from_min_max(Pos2::new(4.0, 4.0), Pos2::new(40.0, 40.0)), &[e]) else { return };
        assert_eq!(pixel(&p, 25, 5), [255, 0, 0, 255]);
        assert_eq!(pixel(&p, 25, 4), CLEAR);
        assert_eq!(pixel(&p, 25, 6), CLEAR);
    }

    #[test]
    fn the_glass_edge_and_the_glows_stay_inside_the_box() {
        let glass = Edge { kind: Kind::Glass { hair: 1.3, rim: 1.2, band: 4.0 }, radii: [12.0; 4], color: [1.0; 4], color2: [0.0; 4] };
        let glow = Edge { kind: Kind::Glow { width: 12.0 }, radii: [12.0; 4], color: [1.0, 1.0, 1.0, 0.6], color2: [0.0; 4] };
        let rect = Rect::from_min_max(Pos2::new(4.0, 4.0), Pos2::new(60.0, 60.0));
        let inner = Edge { kind: Kind::Inner { width: 12.0 }, ..glow };
        for e in [glass, glow, inner] {
            let Some(p) = draw(1.0, rect, &[e]) else { return };
            assert!(pixel(&p, 32, if e.kind == glass.kind { 6 } else { 4 })[3] > 60, "{:?} is not seen", e.kind);
            assert_eq!(pixel(&p, 32, 32), CLEAR, "{:?} reaches the centre", e.kind);
            assert_eq!(pixel(&p, 4, 4), CLEAR, "{:?} outside the corner", e.kind);
        }
    }

    #[test]
    fn a_border_in_a_round_corner_is_drawn_as_worked_out() {
        let rect = Rect::from_min_max(Pos2::new(2.0, 2.0), Pos2::new(62.0, 58.0));
        let radii = [10.0, 0.0, 20.0, 4.0];
        let e = Edge { kind: Kind::Border { width: 1.0 }, radii, color: RED, color2: RED };
        let Some(p) = draw(1.0, rect, &[e]) else { return };
        for y in 0..64 {
            for x in 0..64 {
                let want = 255.0 * crate::edge::coverage(Pos2::new(x as f32 + 0.5, y as f32 + 0.5), rect, radii, 1.0).1;
                let got = pixel(&p, x, y)[3] as f32;
                assert!((got - want).abs() <= 2.5, "{x},{y}: {got}, not {want}");
            }
        }
    }

    #[test]
    fn the_inner_light_is_drawn_as_worked_out() {
        let rect = Rect::from_min_max(Pos2::new(2.0, 2.0), Pos2::new(62.0, 58.0));
        let radii = [10.0, 0.0, 20.0, 4.0];
        let e = Edge { kind: Kind::Inner { width: 14.0 }, radii, color: [1.0, 0.0, 0.0, 0.8], color2: [0.0, 0.0, 1.0, 0.0] };
        let Some(p) = draw(1.0, rect, &[e]) else { return };
        for y in 0..64 {
            for x in 0..64 {
                let at = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                let inside = crate::edge::coverage(at, rect, radii, 1.0).0;
                let want = 0.8 * 255.0 * inside * crate::edge::inner_fade(at, rect, radii, 14.0);
                let [r, _, b, a] = pixel(&p, x, y);
                assert!((a as f32 - want).abs() <= 2.5, "{x},{y}: {a}, not {want}");
                // Red at the top left, blue at the bottom right.
                let t = ((at.x - 2.0) / 60.0 + (at.y - 2.0) / 56.0).clamp(0.0, 2.0) / 2.0;
                assert!((r as f32 - want * (1.0 - t)).abs() <= 2.5 && (b as f32 - want * t).abs() <= 2.5, "{x},{y}: colour");
            }
        }
    }
}

/// Tinted icons (`fence_view::TINT_UV`) drawn for real, on Windows' software DirectX.
#[cfg(test)]
mod tint_tests {
    use super::*;
    use egui::{Color32, Pos2, Rect};

    /// An 8x8 texture of one colour drawn over an 8x8 picture; None without a WARP device.
    fn draw(texel: Color32, shift: f32, vertex: Color32) -> Option<[u8; 4]> {
        let mut r = Renderer::with_drivers(&[D3D_DRIVER_TYPE_WARP]).ok()?;
        let id = TextureId::Managed(7);
        let image = egui::ImageData::Color(std::sync::Arc::new(egui::ColorImage::new([8, 8], texel)));
        r.update_textures(&TexturesDelta { set: vec![(id, egui::epaint::ImageDelta::full(image, egui::TextureOptions::LINEAR))], free: vec![] });
        let full = Rect::from_min_size(Pos2::ZERO, egui::vec2(8.0, 8.0));
        let mut mesh = egui::Mesh::with_texture(id);
        mesh.add_rect_with_uv(full, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)).translate(egui::vec2(shift, 0.0)), vertex);
        let prims = [ClippedPrimitive { clip_rect: full, primitive: Primitive::Mesh(mesh) }];
        let p = r.draw_and_read([8, 8], 1.0, &prims).expect("drawing failed");
        let i = (4 * 8 + 4) * 4;
        Some([p[i], p[i + 1], p[i + 2], p[i + 3]])
    }

    fn close(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1)
    }

    #[test]
    fn a_tinted_picture_is_its_brightness_in_the_tone() {
        let tint = crate::fence_view::TINT_UV;
        let red = Color32::from_rgb(255, 0, 0);
        let Some(plain) = draw(red, 0.0, Color32::WHITE) else { return };
        assert_eq!(plain, [255, 0, 0, 255], "untinted is unchanged");
        let grey = draw(red, tint, Color32::WHITE).expect("WARP");
        assert!(close(grey, [54, 54, 54, 255]), "{grey:?}");
        let blue = draw(Color32::WHITE, tint, Color32::from_rgb(0, 100, 200)).expect("WARP");
        assert!(close(blue, [0, 100, 200, 255]), "{blue:?}");
        // See-through parts stay see-through.
        let half = draw(Color32::from_rgba_premultiplied(128, 128, 128, 128), tint, Color32::WHITE).expect("WARP");
        assert!(close(half, [128, 128, 128, 128]), "{half:?}");
    }
}
