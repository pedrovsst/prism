//! Janela, eventos e ritmo dos quadros. Só redesenha quando há motivo: parada, a ilha não gasta CPU.
use crate::app::App;
use crate::gfx::{Gpu, Source};
use crate::services::system;
use egui::ViewportId;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId, WindowLevel};

/// Pedido para redesenhar a partir de um instante. Pode vir de qualquer thread.
pub struct Wake(pub Instant);

struct Live {
    // A ordem importa: a placa de vídeo sai antes da janela
    gpu: Gpu,
    app: App,
    input: egui_winit::State,
    window: Window,
    hwnd: HWND,
}

struct Shell {
    ctx: egui::Context,
    live: Option<Live>,
    /// Próximo quadro pedido
    next: Option<Instant>,
    failures: u32,
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoop::<Wake>::with_user_event().build()?;
    let ctx = egui::Context::default();
    let proxy = events.create_proxy();
    wake_on_repaint(&ctx, proxy);
    let mut shell = Shell { ctx, live: None, next: None, failures: 0 };
    events.run_app(&mut shell)?;
    Ok(())
}

fn wake_on_repaint(ctx: &egui::Context, proxy: EventLoopProxy<Wake>) {
    ctx.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(Wake(Instant::now() + info.delay.min(Duration::from_secs(3600))));
    });
}

impl Live {
    fn new(events: &ActiveEventLoop, ctx: &egui::Context) -> Result<Self, Box<dyn std::error::Error>> {
        let scale = events.primary_monitor().map_or(1.0, |m| m.scale_factor());
        let size = App::window_size(scale as f32);
        let (x, y) = system::top_center(size.0 as i32);
        let attrs = Window::default_attributes()
            .with_title(system::window_title())
            .with_inner_size(winit::dpi::PhysicalSize::new(size.0, size.1))
            .with_position(winit::dpi::PhysicalPosition::new(x, y))
            .with_decorations(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_no_redirection_bitmap(true)
            .with_undecorated_shadow(false)
            .with_skip_taskbar(true);
        let window = events.create_window(attrs)?;
        let hwnd = match window.window_handle()?.as_raw() {
            RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as _),
            _ => return Err("o Prism só roda no Windows".into()),
        };
        let gpu = Gpu::new(hwnd, size, (x + size.0 as i32 / 2, y))?;
        let mut input = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(8192),
        );
        input.set_max_texture_side(8192);
        let app = App::new(ctx, hwnd);
        Ok(Self { gpu, app, input, window, hwnd })
    }

    /// Um quadro inteiro: interface, vidro e tela.
    fn paint(&mut self, events: &ActiveEventLoop, ctx: &egui::Context) -> windows::core::Result<Duration> {
        let raw = self.input.take_egui_input(&self.window);
        let mut out = ctx.run_ui(raw, |ui| self.app.ui(ui));
        self.input.handle_platform_output_with_event_loop(&self.window, events, std::mem::take(&mut out.platform_output));
        let ppp = out.pixels_per_point;
        let shapes = ctx.tessellate(std::mem::take(&mut out.shapes), ppp);
        self.gpu.set_textures(&out.textures_delta)?;

        self.gpu.backdrop.source = self.app.output().source;
        if self.app.output().awake {
            self.poll_backdrop();
        } else {
            self.gpu.backdrop.sleep();
        }
        let want = self.app.output();
        self.gpu.draw(&shapes, &want.frame, ppp)?;
        // Ao crescer, a área útil da janela abre antes da imagem; ao encolher, fecha depois
        let growing = system::apply_region(self.hwnd, &want.region, true);
        self.gpu.present()?;
        if !growing {
            system::apply_region(self.hwnd, &want.region, false);
        }
        self.gpu.free_textures(&out.textures_delta);
        out.textures_delta.clear();
        self.app.after_frame(ctx, &mut self.gpu, &self.window);
        Ok(out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay))
    }

    /// Confere o fundo e diz se a ilha precisa ser redesenhada por causa dele.
    fn poll_backdrop(&mut self) -> bool {
        let want = self.app.output();
        let ppp = self.window.scale_factor() as f32;
        let at = self.window.outer_position().map_or((0, 0), |p| (p.x, p.y));
        // Na foto parada a ilha some por um instante, senão sairia dentro do próprio vidro
        let photo = self.gpu.backdrop.source == Source::Still && self.gpu.backdrop.refresh;
        if photo {
            system::set_hidden_from_capture(self.hwnd, true);
            system::wait_for_screen();
        }
        let new = self.gpu.poll_backdrop(at, want.area * ppp, want.blur);
        if photo {
            system::set_hidden_from_capture(self.hwnd, false);
        }
        new
    }
}

impl Shell {
    fn wake_at(&mut self, at: Instant) {
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }
}

impl ApplicationHandler<Wake> for Shell {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        match Live::new(events, &self.ctx) {
            Ok(live) => {
                self.live = Some(live);
                self.next = Some(Instant::now());
            }
            Err(e) => {
                system::error_box(&format!("Não consegui abrir o Prism.\n\n{e}"));
                events.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, wake: Wake) {
        self.wake_at(wake.0);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(live) = &mut self.live else { return };
        match &event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                live.app.close();
                events.exit();
                return;
            }
            WindowEvent::Resized(size) => {
                if let Err(e) = live.gpu.resize((size.width, size.height)) {
                    eprintln!("[vídeo] {e}");
                }
                self.next = Some(Instant::now());
                return;
            }
            WindowEvent::RedrawRequested => {
                self.next = Some(Instant::now());
                return;
            }
            _ => {}
        }
        if live.input.on_window_event(&live.window, &event).repaint {
            self.next = Some(Instant::now());
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {}

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(live) = &mut self.live else { return };
        let now = Instant::now();
        let mut due = self.next.is_some_and(|t| t <= now);
        if !due && live.app.output().awake {
            due = live.poll_backdrop();
        }
        if due {
            self.next = None;
            match live.paint(events, &self.ctx) {
                Ok(delay) => {
                    self.failures = 0;
                    if let Some(at) = Instant::now().checked_add(delay).filter(|_| delay < Duration::from_secs(3600)) {
                        self.wake_at(at);
                    }
                }
                Err(e) => {
                    // Um quadro perdido acontece. Vários seguidos: a placa de vídeo reiniciou ou o
                    // driver foi trocado, e aí o mais seguro é abrir a ilha de novo
                    eprintln!("[vídeo] quadro perdido: {e}");
                    self.failures += 1;
                    if self.failures > 3 {
                        live.app.close();
                        system::restart();
                        events.exit();
                        return;
                    }
                    self.wake_at(now + Duration::from_millis(500));
                }
            }
        }
        let Some(live) = &mut self.live else { return };
        if live.app.output().quit {
            live.app.close();
            events.exit();
            return;
        }
        let mut wait = self.next;
        if live.app.output().awake {
            // Com a ilha aberta, confere o fundo no ritmo da tela
            let poll = now + Duration::from_millis(8);
            wait = Some(wait.map_or(poll, |n| n.min(poll)));
        }
        events.set_control_flow(wait.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.live = None;
    }
}
