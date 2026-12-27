//! Entrega dos quadros em fila, como fazem os jogos. No jeito antigo (GDI) a janela tem uma imagem só: se o
//! Windows a recolhe um pouco antes ou depois, repete uma e pula a seguinte. Na fila, cada quadro espera a vez.
//! Quem prepara é o processador (WARP): o driver da placa de vídeo sozinho ocuparia uns 60 MB.
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess, WaitForSingleObject};
use windows::core::{Interface, Result};

struct Gpu {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    comp: IDCompositionDevice,
}

thread_local! {
    /// Um só para todas as janelas desta linha de execução
    static GPU: RefCell<Option<Gpu>> = const { RefCell::new(None) };
    static WAITED: Cell<bool> = const { Cell::new(false) };
}

/// Alguma fila já esperou o monitor desde a última pergunta? Quem desenha não precisa esperar de novo.
pub fn waited() -> bool {
    WAITED.take()
}

/// Encerra o programa depois de tudo fechado. As linhas de execução do WARP não gostam de ser desmontadas junto com
/// o resto: sair do jeito comum terminava em erro, que ninguém via, mas ficava no registro do Windows.
pub fn exit() -> ! {
    GPU.with_borrow_mut(|g| *g = None);
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0)
}

fn device() -> Result<Gpu> {
    // Nos testes dá para comparar com a placa de vídeo
    #[cfg(debug_assertions)]
    let kind = if std::env::var("PRISM_ENTREGA").is_ok_and(|v| v == "placa") { D3D_DRIVER_TYPE_HARDWARE } else { D3D_DRIVER_TYPE_WARP };
    #[cfg(not(debug_assertions))]
    let kind = D3D_DRIVER_TYPE_WARP;
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
    let (mut dev, mut ctx) = (None, None);
    unsafe {
        D3D11CreateDevice(None, kind, HMODULE::default(), flags, Some(&[D3D_FEATURE_LEVEL_10_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
        let (dev, ctx) = (dev.ok_or(E_FAIL)?, ctx.ok_or(E_FAIL)?);
        let dxgi: IDXGIDevice = dev.cast()?;
        Ok(Gpu { factory: dxgi.GetAdapter()?.GetParent()?, comp: DCompositionCreateDevice(&dxgi)?, dev, ctx })
    }
}

fn with<T>(f: impl FnOnce(&Gpu) -> Result<T>) -> Result<T> {
    GPU.with_borrow_mut(|g| {
        if g.is_none() {
            *g = Some(device()?);
        }
        f(g.as_ref().unwrap())
    })
}

/// A fila de uma janela, criada com `WS_EX_NOREDIRECTIONBITMAP`.
pub struct Chain {
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    queue: Option<Queue>,
}

struct Queue {
    sc: IDXGISwapChain1,
    /// O Windows sinaliza quando há lugar para mais um quadro
    room: HANDLE,
    size: (i32, i32),
}

impl Drop for Queue {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.room);
        }
    }
}

impl Chain {
    /// O aparelho pode ser preparado? Decide antes de criar a janela, que é diferente em cada jeito.
    pub fn possible() -> bool {
        with(|_| Ok(())).is_ok()
    }

    pub fn new(hwnd: HWND) -> Result<Self> {
        with(|g| unsafe {
            let target = g.comp.CreateTargetForHwnd(hwnd, true)?;
            let visual = g.comp.CreateVisual()?;
            target.SetRoot(&visual)?;
            g.comp.Commit()?;
            Ok(Chain { _target: target, visual, queue: None })
        })
    }

    /// Põe um quadro na fila, com alfa pré-multiplicado. Espera se ela estiver cheia: é o que dá o ritmo.
    pub fn put(&mut self, px: &[u32], w: i32, h: i32) -> Result<()> {
        with(|g| unsafe {
            let fresh = self.queue.as_ref().is_none_or(|q| q.size != (w, h));
            if fresh {
                self.queue = Some(queue(g, w, h)?);
            }
            let q = self.queue.as_ref().unwrap();
            WaitForSingleObject(q.room, 60);
            WAITED.set(true);
            let to: ID3D11Texture2D = q.sc.GetBuffer(0)?;
            g.ctx.UpdateSubresource(&to, 0, None, px.as_ptr() as _, w as u32 * 4, 0);
            q.sc.Present(1, DXGI_PRESENT(0)).ok()?;
            if fresh {
                // Só troca depois de haver o que mostrar
                self.visual.SetContent(&q.sc)?;
                g.comp.Commit()?;
            }
            Ok(())
        })
    }

    /// Solta as imagens de uma janela escondida.
    pub fn release(&mut self) {
        if self.queue.take().is_some() {
            let _ = with(|g| unsafe {
                self.visual.SetContent(None)?;
                g.comp.Commit()
            });
        }
    }
}

fn queue(g: &Gpu, w: i32, h: i32) -> Result<Queue> {
    let d = DXGI_SWAP_CHAIN_DESC1 {
        Width: w as u32,
        Height: h as u32,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 3,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
        ..Default::default()
    };
    unsafe {
        let sc = g.factory.CreateSwapChainForComposition(&g.dev, &d, None)?;
        let two: IDXGISwapChain2 = sc.cast()?;
        // Um quadro na espera basta: medido na tela, nenhum repetido e 0,6% pulados, contra 31% no jeito antigo
        two.SetMaximumFrameLatency(1)?;
        Ok(Queue { room: two.GetFrameLatencyWaitableObject(), sc, size: (w, h) })
    }
}
