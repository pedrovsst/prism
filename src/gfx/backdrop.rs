//! A imagem que está atrás da ilha, nítida e desfocada. Vem da duplicação de tela do Windows, que já
//! entrega tudo na placa de vídeo. A própria ilha fica de fora da captura (ver `system::set_hidden`).
use super::{pixel_shader, vertex_shader, Constants, Screen};
use egui::Rect;
use windows::core::{s, Interface, Result};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;

const LEVELS: usize = 6;

/// De onde vem o fundo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Source {
    /// Atualiza sempre que algo muda atrás da ilha
    Live,
    /// Uma foto tirada na hora de abrir
    Still,
    /// Tema sólido: não captura nada
    Off,
}

struct Target {
    tex: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    rtv: ID3D11RenderTargetView,
    size: (u32, u32),
}

impl Target {
    fn new(dev: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0.max(1),
            Height: size.1.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            ..Default::default()
        };
        let (mut tex, mut view, mut rtv) = (None, None, None);
        unsafe {
            dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
            let tex = tex.expect("criou");
            dev.CreateShaderResourceView(&tex, None, Some(&mut view))?;
            dev.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
            Ok(Self { tex, view: view.expect("criou"), rtv: rtv.expect("criou"), size: (desc.Width, desc.Height) })
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BlurData {
    texel: [f32; 2],
    mix: f32,
    pad: f32,
}

pub struct Backdrop {
    screen: Option<Screen>,
    dup: Option<IDXGIOutputDuplication>,
    /// Depois de uma falha, só tenta de novo a partir daqui
    retry_at: Option<std::time::Instant>,
    /// down[0] é a imagem nítida; cada nível seguinte tem metade do tamanho
    down: Vec<Target>,
    /// Volta dos níveis pequenos para o tamanho cheio, já desfocada
    up: Vec<Target>,
    vs: ID3D11VertexShader,
    ps_down: ID3D11PixelShader,
    ps_up: ID3D11PixelShader,
    data: Constants,
    ready: bool,
    blurred_with: f32,
    /// Cópia do menor nível na memória comum, para saber se o fundo é claro
    probe: Option<ID3D11Texture2D>,
    luma: f32,
    pub source: Source,
    /// Pede uma foto nova no modo `Still`
    pub refresh: bool,
}

impl Backdrop {
    pub fn new(dev: &ID3D11Device, screen: Option<Screen>, size: (u32, u32)) -> Result<Self> {
        let mut me = Self {
            screen,
            dup: None,
            retry_at: None,
            down: vec![],
            up: vec![],
            vs: vertex_shader(dev, s!("VsFull"))?.0,
            ps_down: pixel_shader(dev, s!("PsDown"))?,
            ps_up: pixel_shader(dev, s!("PsUp"))?,
            data: Constants::new::<BlurData>(dev)?,
            ready: false,
            blurred_with: -1.0,
            probe: None,
            luma: 0.3,
            source: Source::Live,
            refresh: true,
        };
        me.resize(dev, size)?;
        Ok(me)
    }

    pub fn resize(&mut self, dev: &ID3D11Device, size: (u32, u32)) -> Result<()> {
        let sizes: Vec<_> = (0..LEVELS).map(|i| ((size.0 >> i).max(1), (size.1 >> i).max(1))).collect();
        self.down = sizes.iter().map(|s| Target::new(dev, *s)).collect::<Result<_>>()?;
        self.up = sizes[..LEVELS - 1].iter().map(|s| Target::new(dev, *s)).collect::<Result<_>>()?;
        let small = self.down[LEVELS - 1].size;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: small.0,
            Height: small.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        unsafe { dev.CreateTexture2D(&desc, None, Some(&mut self.probe))? };
        self.ready = false;
        self.refresh = true;
        Ok(())
    }

    /// Nítido, desfocado e muito desfocado. None enquanto não houver imagem.
    pub fn views(&self) -> Option<[Option<ID3D11ShaderResourceView>; 3]> {
        (self.ready && self.source != Source::Off).then(|| {
            [
                Some(self.down[0].view.clone()),
                Some(self.up[0].view.clone()),
                Some(self.down[LEVELS - 1].view.clone()),
            ]
        })
    }

    /// Solta a duplicação de tela. Chamado quando a ilha está recolhida.
    pub fn sleep(&mut self) {
        self.dup = None;
        self.ready = false;
        self.refresh = true;
        self.retry_at = None;
    }

    pub fn poll(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        sampler: &ID3D11SamplerState,
        origin: (i32, i32),
        area: Rect,
        blur: f32,
    ) -> bool {
        let new = match self.source {
            Source::Off => false,
            Source::Still => self.refresh && self.grab_gdi(ctx, origin).is_ok(),
            Source::Live => {
                // A primeira imagem vem pelo caminho clássico, que nunca chega vazio
                let first = !self.ready && self.grab_gdi(ctx, origin).is_ok();
                self.grab_live(dev, ctx, origin, area) || first
            }
        };
        if new {
            self.refresh = false;
            self.ready = true;
        }
        if self.ready && (new || (blur - self.blurred_with).abs() > 0.001) {
            self.blurred_with = blur;
            if let Err(e) = self.blur(ctx, sampler, blur) {
                eprintln!("[vidro] desfoque falhou: {e}");
            }
            self.measure(ctx);
            return true;
        }
        false
    }

    /// Copia a parte da tela atrás da janela. Devolve true quando algo mudou dentro de `area`.
    fn grab_live(&mut self, dev: &ID3D11Device, ctx: &ID3D11DeviceContext, origin: (i32, i32), area: Rect) -> bool {
        let Some(screen) = self.screen.clone() else { return false };
        if self.retry_at.is_some_and(|t| t > std::time::Instant::now()) {
            return false;
        }
        let result = (|| -> Result<bool> {
            unsafe {
                if self.dup.is_none() {
                    self.dup = Some(screen.output.DuplicateOutput(dev)?);
                }
                let dup = self.dup.as_ref().expect("acabou de criar");
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res = None;
                match dup.AcquireNextFrame(0, &mut info, &mut res) {
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                    r => r?,
                }
                // LastPresentTime zero: só o cursor andou
                let mut changed = info.LastPresentTime != 0;
                let (x, y) = (origin.0 - screen.rect.left, origin.1 - screen.rect.top);
                if changed && self.ready {
                    changed = touches(dup, &info, area, (x, y)).unwrap_or(true);
                }
                if let (true, Some(res)) = (changed, res) {
                    let tex: ID3D11Texture2D = res.cast()?;
                    let (w, h) = self.down[0].size;
                    let full = (screen.rect.right - screen.rect.left, screen.rect.bottom - screen.rect.top);
                    let (l, t) = (x.clamp(0, full.0), y.clamp(0, full.1));
                    let part = D3D11_BOX {
                        left: l as u32,
                        top: t as u32,
                        right: (x + w as i32).clamp(l, full.0) as u32,
                        bottom: (y + h as i32).clamp(t, full.1) as u32,
                        front: 0,
                        back: 1,
                    };
                    ctx.CopySubresourceRegion(&self.down[0].tex, 0, (l - x) as u32, (t - y) as u32, 0, &tex, 0, Some(&part));
                }
                dup.ReleaseFrame()?;
                Ok(changed)
            }
        })();
        result.unwrap_or_else(|_| {
            // Troca de resolução, tela de bloqueio, jogo em tela cheia: larga e tenta mais tarde
            self.dup = None;
            self.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_millis(400));
            false
        })
    }

    /// Foto da tela pelo GDI. Mais lenta, mas funciona sempre.
    fn grab_gdi(&mut self, ctx: &ID3D11DeviceContext, origin: (i32, i32)) -> Result<()> {
        let (w, h) = self.down[0].size;
        #[cfg(debug_assertions)]
        let staged = crate::shots::backdrop(w, h);
        #[cfg(not(debug_assertions))]
        let staged = None;
        let data = match staged {
            Some(d) => d,
            None => screenshot(RECT {
                left: origin.0,
                top: origin.1,
                right: origin.0 + w as i32,
                bottom: origin.1 + h as i32,
            })?,
        };
        unsafe { ctx.UpdateSubresource(&self.down[0].tex, 0, None, data.as_ptr() as _, w * 4, 0) };
        Ok(())
    }

    /// Brilho médio do terço de cima, onde a ilha fica.
    pub fn luma(&self) -> f32 {
        self.luma
    }

    /// Lê a cópia feita no quadro anterior, sem parar a placa de vídeo, e pede a próxima.
    fn measure(&mut self, ctx: &ID3D11DeviceContext) {
        let Some(probe) = &self.probe else { return };
        let (w, h) = self.down[LEVELS - 1].size;
        unsafe {
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            if ctx.Map(probe, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut map)).is_ok() {
                let (mut sum, mut n) = (0.0, 0.0);
                for y in 0..(h / 2).max(1) {
                    let row = std::slice::from_raw_parts((map.pData as *const u8).add((y * map.RowPitch) as usize), w as usize * 4);
                    for p in row.chunks_exact(4).skip(w as usize / 5).take(w as usize * 3 / 5) {
                        sum += (p[2] as f32 * 0.299 + p[1] as f32 * 0.587 + p[0] as f32 * 0.114) / 255.0;
                        n += 1.0;
                    }
                }
                ctx.Unmap(probe, 0);
                if n > 0.0 {
                    self.luma = sum / n;
                }
            }
            ctx.CopyResource(probe, &self.down[LEVELS - 1].tex);
        }
    }

    /// `amount` de 0 (nítido) a 5 (só manchas de cor).
    fn blur(&self, ctx: &ID3D11DeviceContext, sampler: &ID3D11SamplerState, amount: f32) -> Result<()> {
        unsafe {
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.RSSetState(None);
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetSamplers(0, Some(&[Some(sampler.clone())]));
            ctx.PSSetShader(&self.ps_down, None);
            for i in 1..LEVELS {
                self.pass(ctx, &self.down[i - 1], None, &self.down[i], 0.0)?;
            }
            ctx.PSSetShader(&self.ps_up, None);
            for i in (0..LEVELS - 1).rev() {
                let small = self.up.get(i + 1).unwrap_or(&self.down[LEVELS - 1]);
                self.pass(ctx, small, Some(&self.down[i]), &self.up[i], (amount - i as f32).clamp(0.0, 1.0))?;
            }
        }
        Ok(())
    }

    unsafe fn pass(&self, ctx: &ID3D11DeviceContext, a: &Target, b: Option<&Target>, to: &Target, mix: f32) -> Result<()> {
        unsafe {
            self.data.set(
                ctx,
                &BlurData { texel: [1.0 / a.size.0 as f32, 1.0 / a.size.1 as f32], mix, pad: 0.0 },
            )?;
            ctx.PSSetShaderResources(0, Some(&[None, None]));
            ctx.OMSetRenderTargets(Some(&[Some(to.rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: to.size.0 as f32,
                Height: to.size.1 as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            ctx.PSSetConstantBuffers(2, Some(&[Some(self.data.0.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(a.view.clone()), b.map(|b| b.view.clone())]));
            ctx.Draw(3, 0);
        }
        Ok(())
    }

    /// A imagem nítida atual, para as fotos de teste.
    #[cfg(debug_assertions)]
    pub fn sharp(&self) -> &ID3D11Texture2D {
        &self.down[0].tex
    }
}

/// Algum pedaço que mudou encosta em `area` (px da janela, que começa em `at` na tela)?
unsafe fn touches(dup: &IDXGIOutputDuplication, info: &DXGI_OUTDUPL_FRAME_INFO, area: Rect, at: (i32, i32)) -> Option<bool> {
    let hit = |r: &RECT| {
        let (l, t, rr, b) = (r.left - at.0, r.top - at.1, r.right - at.0, r.bottom - at.1);
        (l as f32) < area.right() && rr as f32 > area.left() && (t as f32) < area.bottom() && b as f32 > area.top()
    };
    let size = info.TotalMetadataBufferSize;
    if size == 0 {
        return Some(true);
    }
    unsafe {
        let mut used = 0;
        let mut dirty = vec![RECT::default(); size as usize / std::mem::size_of::<RECT>() + 1];
        let bytes = (dirty.len() * std::mem::size_of::<RECT>()) as u32;
        dup.GetFrameDirtyRects(bytes, dirty.as_mut_ptr(), &mut used).ok()?;
        dirty.truncate(used as usize / std::mem::size_of::<RECT>());
        if dirty.iter().any(hit) {
            return Some(true);
        }
        let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT { SourcePoint: POINT::default(), DestinationRect: RECT::default() }; size as usize / std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>() + 1];
        let bytes = (moves.len() * std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>()) as u32;
        dup.GetFrameMoveRects(bytes, moves.as_mut_ptr(), &mut used).ok()?;
        moves.truncate(used as usize / std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>());
        Some(moves.iter().any(|m| hit(&m.DestinationRect)))
    }
}

/// Copia um retângulo da tela para a memória, em BGRA.
pub fn screenshot(r: RECT) -> Result<Vec<u8>> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // negativo: primeira linha em cima
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let result = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0).and_then(|bmp| {
            let old = SelectObject(mem, bmp.into());
            let copied = BitBlt(mem, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY);
            let _ = GdiFlush();
            let data = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            copied.map(|_| data)
        });
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        // O GDI deixa o alfa zerado
        result.map(|mut d| {
            d.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
            d
        })
    }
}
