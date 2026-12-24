//! Desenho com Direct3D 11 e DirectComposition: transparência de verdade por pixel, que o OpenGL
//! não entrega em todo driver, e o fundo da tela capturado direto na placa de vídeo.
mod backdrop;
mod ui;

pub use backdrop::{Source, screenshot};

use crate::ui::glass::{Frame, Pane};
use egui::Rect;
use egui::epaint::{ClippedPrimitive, Primitive};
use windows::core::{s, Interface, Result, PCSTR};
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObject;

const SHADERS: &str = include_str!("shaders.hlsl");

pub fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    unsafe {
        let (mut blob, mut err) = (None, None);
        let done = D3DCompile(
            SHADERS.as_ptr() as _,
            SHADERS.len(),
            s!("shaders.hlsl"),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut err),
        );
        if let (Err(e), Some(b)) = (&done, &err) {
            let text = std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize());
            eprintln!("[vídeo] shader não compilou ({e}): {}", String::from_utf8_lossy(text));
        }
        done?;
        let b = blob.expect("compilou");
        Ok(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
    }
}

/// Buffer de constantes regravado a cada uso.
pub struct Constants(ID3D11Buffer);

impl Constants {
    pub fn new<T>(dev: &ID3D11Device) -> Result<Self> {
        let size = (std::mem::size_of::<T>() as u32).next_multiple_of(16);
        Ok(Self(buffer(dev, size, D3D11_BIND_CONSTANT_BUFFER)?))
    }

    pub fn set<T: Copy>(&self, ctx: &ID3D11DeviceContext, value: &T) -> Result<()> {
        write(ctx, &self.0, std::slice::from_ref(value))
    }
}

pub fn buffer(dev: &ID3D11Device, bytes: u32, bind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut buf = None;
    unsafe { dev.CreateBuffer(&desc, None, Some(&mut buf))? };
    Ok(buf.expect("criou"))
}

/// Copia `data` para o começo do buffer, descartando o conteúdo antigo.
pub fn write<T: Copy>(ctx: &ID3D11DeviceContext, buf: &ID3D11Buffer, data: &[T]) -> Result<()> {
    unsafe {
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), map.pData as *mut T, data.len());
        ctx.Unmap(buf, 0);
    }
    Ok(())
}

pub fn vertex_shader(dev: &ID3D11Device, entry: PCSTR) -> Result<(ID3D11VertexShader, Vec<u8>)> {
    let code = compile(entry, s!("vs_5_0"))?;
    let mut vs = None;
    unsafe { dev.CreateVertexShader(&code, None, Some(&mut vs))? };
    Ok((vs.expect("criou"), code))
}

pub fn pixel_shader(dev: &ID3D11Device, entry: PCSTR) -> Result<ID3D11PixelShader> {
    let code = compile(entry, s!("ps_5_0"))?;
    let mut ps = None;
    unsafe { dev.CreatePixelShader(&code, None, Some(&mut ps))? };
    Ok(ps.expect("criou"))
}

/// Constantes do quadro, no mesmo formato do shader.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FrameData {
    screen: [f32; 2],
    time: f32,
    ppp: f32,
    mouse: [f32; 2],
    mouse_on: f32,
    back: f32,
    ripples: [[f32; 4]; 4],
}

struct Panes {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    frame: Constants,
    pane: Constants,
}

/// Saída de vídeo onde a ilha fica.
#[derive(Clone)]
pub struct Screen {
    pub output: IDXGIOutput1,
    pub adapter: IDXGIAdapter1,
    pub rect: RECT,
}

/// Procura a saída que mostra o ponto (x, y) da área de trabalho.
fn screen_at(factory: &IDXGIFactory2, x: i32, y: i32) -> Option<Screen> {
    unsafe {
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                let Ok(desc) = output.GetDesc() else { continue };
                let r = desc.DesktopCoordinates;
                let inside = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                if desc.AttachedToDesktop.as_bool() && inside && desc.Rotation.0 <= 1 {
                    if let Ok(output) = output.cast() {
                        return Some(Screen { output, adapter, rect: r });
                    }
                }
            }
        }
    }
    None
}

fn device(adapter: Option<&IDXGIAdapter1>) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let try_one = |adapter: Option<&IDXGIAdapter1>, kind| -> Result<_> {
        let (mut dev, mut ctx) = (None, None);
        let adapter: Option<IDXGIAdapter> = adapter.and_then(|a| a.cast().ok());
        unsafe {
            D3D11CreateDevice(
                adapter.as_ref(),
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
        }
        Ok((dev.expect("criou"), ctx.expect("criou")))
    };
    adapter
        .ok_or_else(windows::core::Error::empty)
        .and_then(|a| try_one(Some(a), D3D_DRIVER_TYPE_UNKNOWN))
        .or_else(|_| try_one(None, D3D_DRIVER_TYPE_HARDWARE))
        .or_else(|_| try_one(None, D3D_DRIVER_TYPE_WARP))
}

pub struct Gpu {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    swap: IDXGISwapChain2,
    ready: HANDLE,
    // A janela só mostra a imagem enquanto estes três existirem
    _comp: (IDCompositionDevice, IDCompositionTarget, IDCompositionVisual),
    target: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
    raster: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    linear: ID3D11SamplerState,
    ui: ui::Painter,
    panes: Panes,
    pub backdrop: backdrop::Backdrop,
}

impl Gpu {
    /// `at` é um ponto da tela onde a janela fica, para escolher a placa de vídeo certa.
    pub fn new(hwnd: HWND, size: (u32, u32), at: (i32, i32)) -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            let screen = screen_at(&factory, at.0, at.1);
            let (dev, ctx) = device(screen.as_ref().map(|s| &s.adapter))?;
            let dxgi: IDXGIDevice = dev.cast()?;

            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0,
                Height: size.1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let swap: IDXGISwapChain2 = factory.CreateSwapChainForComposition(&dev, &desc, None)?.cast()?;
            swap.SetMaximumFrameLatency(1)?;
            let ready = swap.GetFrameLatencyWaitableObject();

            let comp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = comp.CreateTargetForHwnd(hwnd, true)?;
            let visual = comp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            comp.Commit()?;

            let mut raster = None;
            dev.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    ScissorEnable: true.into(),
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            // Cores já multiplicadas pela transparência
            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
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
            dev.CreateBlendState(&blend_desc, Some(&mut blend))?;
            let mut linear = None;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut linear),
            )?;

            let panes = Panes {
                vs: vertex_shader(&dev, s!("VsPane"))?.0,
                ps: pixel_shader(&dev, s!("PsPane"))?,
                frame: Constants::new::<FrameData>(&dev)?,
                pane: Constants::new::<Pane>(&dev)?,
            };
            let ui = ui::Painter::new(&dev)?;
            let backdrop = backdrop::Backdrop::new(&dev, screen, size)?;
            Ok(Self {
                dev,
                ctx,
                swap,
                ready,
                _comp: (comp, target, visual),
                target: None,
                size,
                raster: raster.expect("criou"),
                blend: blend.expect("criou"),
                linear: linear.expect("criou"),
                ui,
                panes,
                backdrop,
            })
        }
    }

    pub fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if size == self.size || size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        self.size = size;
        self.target = None;
        unsafe {
            self.ctx.OMSetRenderTargets(None, None);
            self.swap.ResizeBuffers(
                0,
                size.0,
                size.1,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )?;
        }
        self.backdrop.resize(&self.dev, size)
    }

    pub fn set_textures(&mut self, delta: &egui::TexturesDelta) -> Result<()> {
        self.ui.set_textures(&self.dev, &self.ctx, delta)
    }

    pub fn free_textures(&mut self, delta: &egui::TexturesDelta) {
        self.ui.free_textures(delta);
    }

    /// Atualiza a imagem do fundo. Devolve true quando algo mudou atrás da ilha.
    pub fn poll_backdrop(&mut self, origin: (i32, i32), area: Rect, blur: f32) -> bool {
        self.backdrop.poll(&self.dev, &self.ctx, &self.linear, origin, area, blur)
    }

    pub fn draw(&mut self, shapes: &[ClippedPrimitive], frame: &Frame, ppp: f32) -> Result<()> {
        unsafe {
            // Espera a tela terminar o quadro anterior: menos atraso entre o mouse e a imagem
            WaitForSingleObject(self.ready, 100);
            if self.target.is_none() {
                let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                self.dev.CreateRenderTargetView(&back, None, Some(&mut self.target))?;
            }
            let ctx = &self.ctx;
            let target = self.target.as_ref().expect("acabou de criar");
            ctx.ClearRenderTargetView(target, &[0.0; 4]);
            ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
            ctx.RSSetState(&self.raster);
            let (w, h) = (self.size.0 as f32, self.size.1 as f32);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]));
            ctx.PSSetSamplers(0, Some(&[Some(self.linear.clone())]));

            let views = self.backdrop.views();
            self.panes.frame.set(
                ctx,
                &FrameData {
                    screen: [w, h],
                    time: frame.time,
                    ppp,
                    mouse: [frame.mouse.x * ppp, frame.mouse.y * ppp],
                    mouse_on: frame.mouse_on,
                    back: views.is_some() as u8 as f32,
                    ripples: frame.ripples.map(|r| [r[0] * ppp, r[1] * ppp, r[2], r[3]]),
                },
            )?;

            self.ui.upload(&self.dev, ctx, shapes, (w / ppp, h / ppp))?;
            let mut on_ui = false;
            for (i, shape) in shapes.iter().enumerate() {
                let c = shape.clip_rect;
                let clip = RECT {
                    left: (c.min.x * ppp).round().clamp(0.0, w) as i32,
                    top: (c.min.y * ppp).round().clamp(0.0, h) as i32,
                    right: (c.max.x * ppp).round().clamp(0.0, w) as i32,
                    bottom: (c.max.y * ppp).round().clamp(0.0, h) as i32,
                };
                if clip.right <= clip.left || clip.bottom <= clip.top {
                    continue;
                }
                ctx.RSSetScissorRects(Some(&[clip]));
                match &shape.primitive {
                    Primitive::Mesh(mesh) => {
                        if !on_ui {
                            self.ui.bind(ctx);
                            on_ui = true;
                        }
                        self.ui.draw(ctx, i, mesh);
                    }
                    Primitive::Callback(cb) => {
                        let Some(pane) = cb.callback.downcast_ref::<crate::ui::glass::Draw>() else { continue };
                        on_ui = false;
                        self.panes.pane.set(ctx, &pane.resolve(cb.rect, ppp))?;
                        ctx.IASetInputLayout(None);
                        ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                        ctx.VSSetShader(&self.panes.vs, None);
                        ctx.PSSetShader(&self.panes.ps, None);
                        let consts = [Some(self.panes.frame.0.clone()), Some(self.panes.pane.0.clone())];
                        ctx.VSSetConstantBuffers(0, Some(&consts));
                        ctx.PSSetConstantBuffers(0, Some(&consts));
                        if let Some(v) = &views {
                            ctx.PSSetShaderResources(0, Some(v));
                        }
                        ctx.Draw(4, 0);
                    }
                    _ => {}
                }
            }
            ctx.PSSetShaderResources(0, Some(&[None, None, None]));
            Ok(())
        }
    }

    pub fn present(&mut self) -> Result<()> {
        unsafe { self.swap.Present(1, DXGI_PRESENT(0)).ok() }
    }

    /// Lê de volta o quadro desenhado (BGRA com alfa), para as fotos de teste.
    #[cfg(debug_assertions)]
    pub fn read_frame(&self) -> Result<(u32, u32, Vec<u8>)> {
        unsafe {
            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            read_texture(&self.dev, &self.ctx, &back)
        }
    }

    /// A imagem que está atrás da ilha, para compor as fotos de teste.
    #[cfg(debug_assertions)]
    pub fn read_backdrop(&self) -> Option<Vec<u8>> {
        self.backdrop.views()?;
        read_texture(&self.dev, &self.ctx, self.backdrop.sharp()).ok().map(|t| t.2)
    }
}

/// Copia uma textura BGRA para a memória, sem espaços entre as linhas.
#[cfg(debug_assertions)]
pub fn read_texture(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
) -> Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        tex.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut copy = None;
        dev.CreateTexture2D(&desc, None, Some(&mut copy))?;
        let copy = copy.expect("criou");
        ctx.CopyResource(&copy, tex);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let row = desc.Width as usize * 4;
        let mut out = Vec::with_capacity(row * desc.Height as usize);
        for y in 0..desc.Height as usize {
            let line = (map.pData as *const u8).add(y * map.RowPitch as usize);
            out.extend_from_slice(std::slice::from_raw_parts(line, row));
        }
        ctx.Unmap(&copy, 0);
        Ok((desc.Width, desc.Height, out))
    }
}
