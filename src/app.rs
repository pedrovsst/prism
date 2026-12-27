//! A ilha: forma, movimento, pílula compacta, abas, avisos e menu.
//!
//! A janela tem sempre o tamanho máximo e é transparente. O que muda é a forma desenhada e a região
//! que recebe cliques, então nada precisa redimensionar a janela.
use crate::config::{Idle, Look, Shape as Form};
use crate::core::{Core, Toast};
use crate::gfx::{Gpu, Source};
use crate::pages::{assistant, clips, focus, home, mixer, notes, search, settings, shelf, stats, themes, tools};
use crate::services::audio::Watch as Hear;
use crate::services::capture::LOUPE;
use crate::services::media::{Cmd, Track};
use crate::services::stats as stats_service;
use crate::services::system::{self, Region};
use crate::theme::{self, Rgb, Weight, accent, ink, rgba};
use crate::ui::anim::{Spring, ease_out};
use crate::ui::glass::{self, Anchor, Drop, Frame, SHADOW};
use crate::ui::widgets::*;
use egui::{Align, Color32, Context, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// Janela inteira: o maior painel mais o espaço da sombra.
const WIN: Vec2 = vec2(900.0, 560.0);
/// Largura do relógio com os ícones, ao lado da música
const STATUS: f32 = 178.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tab {
    Home,
    Search,
    Actions,
    Mixer,
    Clips,
    Shelf,
    Notes,
    Focus,
    Stats,
    Assistant,
    Settings,
    Themes,
}

/// Abas na ordem dos ícones: (aba, ícone, nome, identificador no config). As duas últimas não saem.
pub const TABS: [(Tab, Icon, &str, &str); 12] = [
    (Tab::Home, Icon::Music, "Música", "home"),
    (Tab::Search, Icon::Search, "Buscar", "search"),
    (Tab::Actions, Icon::LayoutGrid, "Ações", "actions"),
    (Tab::Mixer, Icon::SlidersHorizontal, "Volume", "mixer"),
    (Tab::Clips, Icon::ClipboardList, "Copiados", "clips"),
    (Tab::Shelf, Icon::Inbox, "Bandeja", "shelf"),
    (Tab::Notes, Icon::NotebookPen, "Notas", "notes"),
    (Tab::Focus, Icon::Timer, "Foco", "focus"),
    (Tab::Stats, Icon::Activity, "Sistema", "stats"),
    (Tab::Assistant, Icon::Sparkles, "Assistente", "assistant"),
    (Tab::Settings, Icon::Settings, "Ajustes", "settings"),
    (Tab::Themes, Icon::Palette, "Temas", "themes"),
];

/// O que a ilha está mostrando.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// Jogo em tela cheia: some de vez
    Gone,
    Idle,
    /// Parada, mas com um timer ou uma gravação em andamento
    Busy,
    Track,
    Volume,
    Toast,
    Picker,
    Hover,
    Open(Tab),
}

/// O que a janela precisa saber depois de cada quadro.
pub struct Output {
    pub region: Region,
    pub source: Source,
    pub blur: f32,
    /// Área coberta por vidro, em pontos
    pub area: Rect,
    pub frame: Frame,
    pub quit: bool,
    /// Tem vidro na tela: acompanha o que acontece atrás
    pub awake: bool,
}

/// Últimos valores vistos, para perceber mudanças.
#[derive(Default)]
struct Seen {
    track: Option<(String, String)>,
    outside: u32,
    copies: u32,
    hotkey: u32,
    display: u32,
    started: bool,
}

struct Menu {
    at: Pos2,
    born: Instant,
}

pub struct App {
    pub core: Core,
    hwnd: HWND,
    watch: Arc<system::Watch>,
    out: Output,
    pub open: bool,
    pub tab: Tab,
    pub hovered: bool,
    /// Quando o mouse saiu, para não fechar num esbarrão
    left_at: Option<Instant>,
    hover_since: Option<Instant>,
    focused: bool,
    mode: Mode,
    switched: Instant,
    w: Spring,
    h: Spring,
    y: Spring,
    /// Bolha ao lado da pílula: 0 dentro dela, 1 solta
    side: Spring,
    /// Gota que marca a aba escolhida
    drop_x: Spring,
    light: Spring,
    peek_track: Option<Instant>,
    peek_volume: Option<Instant>,
    ripples: Vec<(Pos2, Instant, f32)>,
    mouse: Pos2,
    mouse_on: f32,
    menu: Option<Menu>,
    /// Aberta porque um arquivo passou por cima
    by_drag: bool,
    dragging_out: bool,
    seen: Seen,
    browsing: Option<Receiver<Option<String>>>,
    shown: bool,
    hidden: Option<bool>,
    motion: bool,
    born: Instant,
    home: home::Page,
    search: search::Page,
    tools: tools::Page,
    clips: clips::Page,
    shelf: shelf::Page,
    notes: notes::Page,
    focus: focus::Page,
    assistant: assistant::Page,
    settings: settings::Page,
    themes: themes::Page,
    #[cfg(debug_assertions)]
    pub shots: Option<crate::shots::Shots>,
}

impl App {
    pub fn window_size(scale: f32) -> (u32, u32) {
        let k = scale * crate::config::Config::load().scale;
        ((WIN.x * k).round() as u32, (WIN.y * k).round() as u32)
    }

    pub fn new(ctx: &Context, hwnd: HWND) -> Self {
        theme::install_fonts(ctx);
        style(ctx);
        let core = Core::new(ctx);
        ctx.set_zoom_factor(core.cfg.scale);
        system::keep_awake(false);
        Self {
            watch: system::watch(ctx.clone(), hwnd, core.cfg.hotkey),
            hwnd,
            out: Output {
                region: Region::default(),
                source: Source::Off,
                blur: 0.0,
                area: Rect::ZERO,
                frame: Frame::default(),
                quit: false,
                awake: false,
            },
            open: false,
            tab: Tab::Home,
            hovered: false,
            left_at: None,
            hover_since: None,
            focused: false,
            mode: Mode::Idle,
            switched: Instant::now(),
            w: Spring::at(40.0),
            h: Spring::at(0.0),
            y: Spring::at(0.0),
            side: Spring::at(0.0),
            drop_x: Spring::at(WIN.x / 2.0),
            light: Spring::at(0.0),
            peek_track: None,
            peek_volume: None,
            ripples: vec![],
            mouse: Pos2::ZERO,
            mouse_on: 0.0,
            menu: None,
            by_drag: false,
            dragging_out: false,
            seen: Seen::default(),
            browsing: None,
            shown: false,
            hidden: None,
            motion: true,
            born: Instant::now(),
            home: Default::default(),
            search: Default::default(),
            tools: Default::default(),
            clips: Default::default(),
            shelf: Default::default(),
            notes: Default::default(),
            focus: Default::default(),
            assistant: Default::default(),
            settings: Default::default(),
            themes: themes::Page::new(&core.cfg),
            #[cfg(debug_assertions)]
            shots: crate::shots::Shots::from_env(),
            core,
        }
    }

    pub fn output(&self) -> &Output {
        &self.out
    }

    pub fn close(&mut self) {
        self.core.close();
    }

    pub fn settled(&self) -> bool {
        self.w.done() && self.h.done() && self.y.done() && self.side.done()
    }

    // ---------- forma ----------

    fn floating(&self) -> bool {
        self.core.cfg.shape == Form::Ilha
    }

    /// Algo acontecendo agora que merece ficar à vista.
    fn busy(&self) -> bool {
        self.core.recorder.is_some() || self.core.pomodoro.running()
    }

    /// Diâmetro da bolha lateral.
    fn bubble_size(&self) -> f32 {
        self.h.x.min(42.0)
    }

    /// Retângulo atual da ilha, sem a bolha.
    fn body(&self) -> Rect {
        let shift = (self.bubble_size() + 9.0) / 2.0 * self.side.x.max(0.0);
        rect(WIN.x / 2.0 - self.w.x / 2.0 - shift, self.y.x.max(0.0), self.w.x.max(1.0), self.h.x.max(0.0))
    }

    fn bubble(&self) -> Option<(Rect, f32)> {
        let k = self.side.x;
        (k > 0.02).then(|| {
            let (b, d) = (self.body(), self.bubble_size() * (0.55 + 0.45 * k.min(1.0)));
            let c = pos2(b.right() - self.bubble_size() / 2.0 + (self.bubble_size() + 9.0) * k, b.center().y);
            (Rect::from_center_size(c, Vec2::splat(d)), d / 2.0)
        })
    }

    fn radius(&self) -> f32 {
        let half = self.h.x / 2.0;
        match self.mode {
            Mode::Open(_) => half.min(32.0),
            _ if self.floating() => half.min(26.0),
            _ => half.min(19.0),
        }
    }

    fn mode(&self) -> Mode {
        let peek = |at: Option<Instant>, secs: f32| at.is_some_and(|t| t.elapsed().as_secs_f32() < secs);
        if self.watch.fullscreen.load(Ordering::Relaxed) && self.core.cfg.hide_fullscreen && !self.open {
            Mode::Gone
        } else if self.open {
            Mode::Open(self.tab)
        } else if self.core.picking {
            Mode::Picker
        } else if self.core.toast.as_ref().is_some_and(|t| t.left() > 0.0) {
            Mode::Toast
        } else if peek(self.peek_volume, 1.7) {
            Mode::Volume
        } else if self.hovered {
            Mode::Hover
        } else if peek(self.peek_track, 3.2) && self.core.track.is_some() {
            Mode::Track
        } else if self.busy() {
            Mode::Busy
        } else {
            Mode::Idle
        }
    }

    /// Tamanho que cada estado pede.
    fn target(&self, ui: &Ui, mode: Mode) -> Vec2 {
        let core = &self.core;
        match mode {
            Mode::Gone => vec2(40.0, 0.0),
            Mode::Idle => match core.cfg.idle {
                Idle::Filete => vec2(96.0, 5.0),
                Idle::Pilula => vec2(if core.track.is_some() { 196.0 } else { 150.0 }, 32.0),
                Idle::Escondida => vec2(60.0, 0.0),
                Idle::Relogio => vec2(if stats_service::battery().is_some() { 268.0 } else { 216.0 }, 28.0),
            },
            Mode::Busy => vec2(if core.recorder.is_some() && core.pomodoro.running() { 176.0 } else { 104.0 }, 32.0),
            Mode::Track => vec2(320.0, 46.0),
            Mode::Hover if core.cfg.idle == Idle::Relogio => vec2(if core.track.is_some() { 366.0 + STATUS } else { 340.0 }, 48.0),
            Mode::Hover => vec2(if core.track.is_some() { 366.0 } else { 236.0 }, 48.0),
            Mode::Volume => vec2(286.0, 42.0),
            Mode::Toast => {
                let t = core.toast.as_ref().map_or("", |t| t.text.as_str());
                vec2((text_width(ui, t, 13.0, Weight::Semi) + 66.0).clamp(170.0, 470.0), 44.0)
            }
            Mode::Picker => vec2(262.0, 132.0),
            Mode::Open(tab) => match tab {
                Tab::Home => self.home.size(core),
                Tab::Search => self.search.size(core),
                Tab::Actions => self.tools.size(core),
                Tab::Mixer => mixer::size(core),
                Tab::Clips => vec2(620.0, 420.0),
                Tab::Shelf => self.shelf.size(core),
                Tab::Notes => vec2(660.0, 400.0),
                Tab::Focus => vec2(560.0, 300.0),
                Tab::Stats => vec2(640.0, 400.0),
                Tab::Assistant => vec2(680.0, 470.0),
                Tab::Settings => vec2(740.0, 470.0),
                Tab::Themes => vec2(800.0, 474.0),
            },
        }
    }

    // ---------- acontecimentos ----------

    /// Abre numa aba. Também serve para trocar de aba.
    pub fn show(&mut self, tab: Tab) {
        self.open = true;
        self.tab = tab;
        self.menu = None;
        match tab {
            Tab::Search => self.search.focus(),
            Tab::Assistant => self.assistant.focus(),
            _ => {}
        }
    }

    fn visible_tabs(&self) -> Vec<(Tab, Icon, &'static str)> {
        let off = &self.core.cfg.tabs_off;
        TABS.iter().filter(|t| !off.iter().any(|o| o == t.3)).map(|t| (t.0, t.1, t.2)).collect()
    }

    fn events(&mut self, ctx: &Context) {
        let now = Instant::now();
        let (focused, mouse, pressed, right, wheel, files, dropped) = ctx.input(|i| {
            (
                i.focused,
                i.pointer.hover_pos(),
                // Onde o botão desceu, mesmo que o mouse já tenha saído no mesmo quadro
                i.events.iter().find_map(|e| match e {
                    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => Some(*pos),
                    _ => None,
                }),
                i.pointer.secondary_clicked(),
                i.smooth_scroll_delta().y,
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.iter().map(|f| f.path().to_string_lossy().into_owned()).collect::<Vec<_>>(),
            )
        });

        // Mouse em cima: vale o desenho atual, mais a bolha
        let body = self.body().expand(if self.mode == Mode::Idle { 4.0 } else { 1.0 });
        let on_bubble = mouse.is_some_and(|p| self.bubble().is_some_and(|b| b.0.contains(p)));
        let on = mouse.is_some_and(|p| body.contains(p)) || on_bubble;
        let press_in = pressed.is_some_and(|p| body.contains(p) || self.bubble().is_some_and(|b| b.0.contains(p)));
        let pressed = pressed.is_some();
        if on {
            self.hover_since.get_or_insert(now);
            self.left_at = None;
            self.hovered = true;
        } else {
            self.hover_since = None;
            let left = *self.left_at.get_or_insert(now);
            if left.elapsed() > Duration::from_millis(140) || !self.hovered {
                self.hovered = false;
            } else {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
        if let Some(p) = mouse {
            self.mouse = p;
        }

        // Fechar: Esc, clique fora ou outra janela na frente
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if esc {
            if self.menu.is_some() {
                self.menu = None;
            } else if !(self.open && self.tab == Tab::Search && self.search.clear()) {
                self.open = false;
            }
        }
        let outside = pressed && !press_in && self.menu.is_none();
        if self.browsing.is_none() && !self.dragging_out && ((self.focused && !focused) || (outside && self.open)) {
            self.open = false;
            self.menu = None;
        }
        self.focused = focused;

        // Arquivos arrastados do Windows abrem a bandeja
        if files && !self.dragging_out && !(self.open && self.tab == Tab::Shelf) {
            self.by_drag = !self.open;
            self.show(Tab::Shelf);
        }
        if !dropped.is_empty() && !self.dragging_out {
            dropped.iter().rev().for_each(|f| self.core.shelf.add(f));
            self.ripple(ctx, self.body().center(), 1.2);
            self.by_drag = false;
        } else if self.by_drag && !files && !self.hovered {
            self.by_drag = false;
            self.open = false;
        }

        // Teclado
        if self.open {
            let step = ctx.input_mut(|i| {
                i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) as i32 * -1 + i.consume_key(Modifiers::CTRL, Key::Tab) as i32
            });
            if step != 0 {
                let tabs = self.visible_tabs();
                let at = tabs.iter().position(|t| t.0 == self.tab).unwrap_or(0) as i32;
                self.show(tabs[(at + step).rem_euclid(tabs.len() as i32) as usize].0);
            }
            if self.tab == Tab::Home && !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::Space)) {
                self.core.media.send(Cmd::Toggle);
            }
        }
        let hot = self.watch.hotkey.load(Ordering::Relaxed);
        if hot != self.seen.hotkey {
            self.seen.hotkey = hot;
            if self.open { self.open = false } else { self.show(Tab::Search) }
        }

        // Roda do mouse na pílula muda o volume
        if wheel != 0.0 && self.hovered && !self.open {
            if let Some(v) = self.core.levels.master {
                let v = (v + wheel * 0.0009).clamp(0.0, 1.0);
                self.core.audio.set_master(v);
                self.core.levels.master = Some(v);
                self.peek_volume = Some(now);
            }
        }
        if pressed && press_in {
            self.ripple(ctx, self.mouse, if self.open { 0.55 } else { 1.0 });
        }
        if right && on {
            self.menu = Some(Menu { at: self.mouse, born: now });
        } else if pressed && self.menu.is_some() && !press_in {
            // Clique no próprio menu é tratado quando ele é desenhado
            ctx.request_repaint();
        }
        if self.core.cfg.open_on_hover
            && !self.open
            && self.mode == Mode::Hover
            && self.hover_since.is_some_and(|t| t.elapsed() > Duration::from_millis(280))
        {
            self.show(self.tab);
        }
        if self.core.cfg.open_on_hover && self.open && !self.focused && !self.hovered && !self.by_drag && self.browsing.is_none() {
            self.open = false;
        }
    }

    /// Mudanças de fora que viram avisos na pílula.
    fn notices(&mut self) {
        let now = Instant::now();
        let key = self.core.track.as_ref().map(|t| (t.title.clone(), t.artist.clone()));
        if key != self.seen.track {
            // Nos primeiros segundos é só a música que já tocava antes de a ilha abrir
            let fresh = self.born.elapsed() < Duration::from_secs(4) || self.seen.track.is_none();
            if !fresh && key.is_some() && self.core.cfg.show_track && self.core.playing() {
                self.peek_track = Some(now);
            }
            self.seen.track = key;
        }
        if self.core.levels.outside != self.seen.outside {
            if self.seen.started && self.core.cfg.show_volume {
                self.peek_volume = Some(now);
            }
            self.seen.outside = self.core.levels.outside;
        }
        let copies = self.core.clips.copies();
        if copies != self.seen.copies {
            if self.seen.started && self.core.cfg.show_copied && !self.open && self.core.toast.is_none() {
                self.core.say(Icon::Copy, "Copiado");
            }
            self.seen.copies = copies;
        }
        if !self.seen.started && crate::config::first_time() {
            // Parada ela é só um risquinho no topo: na primeira vez, diz onde está
            let text = "Oi! Eu fico aqui em cima. Passe o mouse e clique".into();
            self.core.toast(Toast { icon: Icon::MousePointerClick, text, color: None, open: None, born: now, secs: 10.0 });
            self.core.cfg.save();
        }
        self.seen.started = true;
        if self.core.toast.as_ref().is_some_and(|t| t.left() <= 0.0) {
            self.core.toast = None;
        }

        let today = system::today();
        if self.core.pomodoro.just_finished(&today) {
            let done = self.core.pomodoro.phase;
            let next = self.core.pomodoro.next_phase();
            let cfg = self.core.cfg.clone();
            if cfg.sounds {
                system::chime();
            }
            self.core.pomodoro.go(next, &cfg);
            if cfg.auto_cycle && done != crate::services::pomodoro::Phase::Timer {
                self.core.pomodoro.toggle();
            }
            let text = match done {
                crate::services::pomodoro::Phase::Focus => format!("Foco completo! Agora: {}", next.name().to_lowercase()),
                crate::services::pomodoro::Phase::Timer => "O tempo acabou".into(),
                _ => "Pausa encerrada. De volta ao foco".into(),
            };
            self.core.toast(Toast { icon: Icon::BellRing, text, color: None, open: None, born: now, secs: 6.0 });
        }
    }

    fn ripple(&mut self, ctx: &Context, at: Pos2, force: f32) {
        if self.motion && self.core.cfg.glass {
            self.ripples.retain(|r| r.1.elapsed().as_secs_f32() < 1.4);
            if self.ripples.len() >= 4 {
                self.ripples.remove(0);
            }
            self.ripples.push((at, Instant::now(), force));
            ctx.request_repaint();
        }
    }

    // ---------- quadro ----------

    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        #[cfg(debug_assertions)]
        crate::shots::before(self, &ctx);
        self.core.refresh(&ctx);
        self.core.collect();
        self.motion = self.core.cfg.motion;
        set_motion(&ctx, self.motion);
        self.events(&ctx);
        self.notices();
        if let Some(tab) = self.core.go.take() {
            self.show(tab);
        }
        if std::mem::take(&mut self.core.ask_collapse) {
            self.open = false;
        }
        #[cfg(debug_assertions)]
        crate::shots::force(self);

        // Estado, alvo e molas
        let mode = self.mode();
        if mode != self.mode {
            self.mode = mode;
            self.switched = Instant::now();
        }
        self.step(ui);
        self.look(&ctx);
        self.hear();

        ui.set_opacity(self.core.cfg.alpha as f32);
        self.draw(ui);
        self.finish(&ctx);
    }

    fn step(&mut self, ui: &Ui) {
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        let size = self.target(ui, self.mode);
        let max = vec2(WIN.x - 2.0 * SHADOW - 10.0, WIN.y - SHADOW - 20.0);
        (self.w.to, self.h.to) = (size.x.min(max.x), size.y.min(max.y));
        let filete = self.mode == Mode::Idle && !self.core.cfg.idle.pill() || self.mode == Mode::Gone;
        self.y.to = if self.floating() && !filete { 8.0 } else { 0.0 };
        let pill = matches!(self.mode, Mode::Hover | Mode::Track | Mode::Volume) || (self.mode == Mode::Idle && self.core.cfg.idle.pill());
        self.side.to = (pill && self.busy()) as u8 as f32;
        if !self.motion {
            for s in [&mut self.w, &mut self.h, &mut self.y, &mut self.side] {
                s.jump(s.to);
            }
            return;
        }
        // Abrir balança de leve; fechar é seco. A largura vai na frente da altura, como um líquido
        let growing = self.w.to * self.h.to > self.w.x * self.h.x;
        let (time, damp) = if growing { (0.40, 0.74) } else { (0.33, 0.92) };
        self.w.step(dt, time * 0.92, damp);
        self.h.step(dt, time, damp);
        self.y.step(dt, 0.36, 0.7);
        self.side.step(dt, 0.46, 0.66);
        self.h.x = self.h.x.max(0.0);
        self.w.x = self.w.x.max(8.0);
    }

    /// Material do vidro, claro ou escuro, e a cor de destaque deste quadro.
    fn look(&mut self, ctx: &Context) {
        let (cfg, dt) = (&self.core.cfg, ctx.input(|i| i.stable_dt).min(0.05));
        let light = match cfg.glass_theme.look {
            Look::Claro => true,
            Look::Escuro => false,
            // Com folga entre os dois limites, para não ficar trocando
            Look::Auto => self.out.awake && cfg.glass && self.out.blur >= 0.0 && self.backdrop_light(),
        };
        self.light.to = light as u8 as f32;
        if self.motion { self.light.step(dt, 0.35, 1.0) } else { self.light.jump(self.light.to) }
        let own = theme::accent_of(&cfg.accent);
        let palette = self.core.track.as_ref().map_or(&[][..], |t| &t.palette);
        let tint = palette.first().copied();
        let accent = if cfg.accent == theme::ACCENT_COVER { tint.unwrap_or(own) } else { own };
        let glow = std::array::from_fn(|i| match palette.len() {
            0 => theme::mix(accent, [40, 60, 200], i as f32 * 0.35),
            n => palette[i % n],
        });
        let light = self.light.x > 0.5;
        theme::set_now(theme::material(&cfg.glass_theme, !cfg.glass, light, glow), self.light.x.clamp(0.0, 1.0), accent);
    }

    fn backdrop_light(&self) -> bool {
        let l = self.out.frame.luma;
        if self.light.to > 0.5 { l > 0.46 } else { l > 0.58 }
    }

    /// Diz ao serviço de som quanto medir.
    fn hear(&self) {
        let level = match self.mode {
            Mode::Open(Tab::Mixer) => Hear::Meters,
            Mode::Open(_) | Mode::Hover | Mode::Volume => Hear::Levels,
            _ => Hear::Off,
        };
        let bars = matches!(self.mode, Mode::Open(Tab::Home) | Mode::Hover | Mode::Track) || (self.mode == Mode::Idle && self.core.cfg.idle == Idle::Pilula);
        self.core.audio.watch(level, bars && self.core.playing());
        self.core.stats.watch(self.mode == Mode::Open(Tab::Stats));
    }

    fn draw(&mut self, ui: &mut Ui) {
        let (body, radius, mat) = (self.body(), self.radius(), theme::current());
        let opacity = self.core.cfg.alpha as f32;
        let thin = self.h.x < 9.0;
        if thin {
            // Filete parado: uma linha clara com um contorno escuro, visível em qualquer fundo
            if self.h.x > 0.6 {
                let r = Rect::from_min_max(pos2(body.left(), -8.0), body.max);
                ui.painter().rect_filled(r.expand(1.0), 4.0, Color32::from_black_alpha(70));
                ui.painter().rect_filled(r, 3.5, Color32::from_white_alpha(178));
            }
        } else {
            let anchor = if self.floating() && self.y.x > 0.4 { Anchor::Near } else { Anchor::Top };
            let fade = ((self.h.x - 9.0) / 12.0).clamp(0.0, 1.0);
            let bubble = self.bubble();
            ui.painter().add(glass::island(body, radius, anchor, bubble.as_slice(), &mat, fade, opacity));
        }

        let pill = ui.interact(body, ui.scope_id().with("pílula"), Sense::click());
        if !self.open && pill.clicked() && !self.core.picking {
            match self.core.toast.take() {
                Some(t) => {
                    if let Some(target) = t.open {
                        self.core.open(&target);
                    }
                }
                None => self.show(self.tab),
            }
            return;
        }
        if thin || self.mode == Mode::Gone {
            return;
        }

        // O conteúdo novo surge enquanto a forma ainda se ajusta, recortado por ela
        let t = if self.motion { ((self.switched.elapsed().as_secs_f32() - 0.03) / 0.20).clamp(0.0, 1.0) } else { 1.0 };
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
        let t = ease_out(t);
        let clip = Rect::from_min_max(pos2(body.left(), 0.0), body.max).shrink2(vec2(1.0, 0.0));
        if let Mode::Open(tab) = self.mode {
            self.tab_bar(ui, body);
            let full = Rect::from_center_size(pos2(WIN.x / 2.0, 0.0), vec2(self.w.to, 0.0));
            let panel = rect(full.left(), self.y.to, self.w.to, self.h.to);
            let r = Rect::from_min_max(panel.min + vec2(22.0, 54.0), panel.max - vec2(22.0, 20.0)).translate(vec2(0.0, 9.0 * (1.0 - t)));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(tab));
            child.set_clip_rect(Rect::from_min_max(pos2(clip.left(), body.top() + 46.0), clip.max));
            child.set_opacity(opacity * t);
            self.page(&mut child, tab, r);
            self.open_toast(ui, body);
        } else {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("compacto"));
            child.set_clip_rect(clip);
            child.set_opacity(opacity * t);
            let c = Rect::from_center_size(body.center(), vec2(self.w.to, self.h.to));
            self.compact(&child, c);
        }
        if let Some((b, _)) = self.bubble().filter(|_| self.side.x > 0.5) {
            self.bubble_content(ui, b);
        }
        self.draw_menu(ui);
        draw_tooltip(ui, body);
    }

    fn page(&mut self, ui: &mut Ui, tab: Tab, r: Rect) {
        let core = &mut self.core;
        match tab {
            Tab::Home => self.home.show(ui, r, core),
            Tab::Search => self.search.show(ui, r, core),
            Tab::Actions => self.tools.show(ui, r, core),
            Tab::Mixer => mixer::show(ui, r, core),
            Tab::Clips => self.clips.show(ui, r, core),
            Tab::Shelf => {
                let hot = ui.input(|i| !i.raw.hovered_files.is_empty());
                self.shelf.show(ui, r, core, hot);
            }
            Tab::Notes => self.notes.show(ui, r, core),
            Tab::Focus => self.focus.show(ui, r, core),
            Tab::Stats => stats::show(ui, r, core),
            Tab::Assistant => self.assistant.show(ui, r, core),
            Tab::Settings => self.settings.show(ui, r, core, &self.watch),
            Tab::Themes => self.themes.show(ui, r, core),
        }
    }

    // ---------- abas ----------

    /// Fileira de ícones no topo. Uma gota de vidro desliza até a aba escolhida.
    fn tab_bar(&mut self, ui: &Ui, body: Rect) {
        const STEP: f32 = 35.0;
        let y = body.top() + 26.0;
        let tabs = self.visible_tabs();
        let (themes, row) = tabs.split_last().expect("Temas nunca sai");
        let gap = 11.0;
        let x0 = WIN.x / 2.0 - (row.len() as f32 * STEP + gap) / 2.0 + STEP / 2.0;
        // O último do grupo (Ajustes) fica depois de um traço
        let center = |i: usize| x0 + i as f32 * STEP + if i + 1 == row.len() { gap } else { 0.0 };
        let palette = pos2(body.right() - 32.0, y);
        let chosen = row.iter().position(|t| t.0 == self.tab).map_or(palette.x, center);

        let dt = ui.input(|i| i.stable_dt).min(0.05);
        self.drop_x.to = chosen;
        if self.motion && self.settled_once() { self.drop_x.step(dt, 0.34, 0.72) } else { self.drop_x.jump(chosen) }
        if !self.drop_x.done() {
            ui.ctx().request_repaint();
        }
        // A bandeja estreita no começo da abertura: só desenha o que já cabe
        let fits = |x: f32| x > body.left() + 16.0 && x < body.right() - 16.0;
        if body.height() < 48.0 {
            return;
        }
        let stretch = (self.drop_x.v.abs() * 0.022).min(20.0);
        let r = Rect::from_center_size(pos2(self.drop_x.x, y), vec2(33.0 + stretch, 31.0 - stretch * 0.22));
        if fits(self.drop_x.x) {
            drop(ui, r, r.height() / 2.0, Drop { veil: 0.17, see: 0.75, shine: 1.25, fill: None, opacity: 1.0 });
        }
        let mut go = None;
        for (i, (tab, icon_, name)) in row.iter().enumerate() {
            let c = pos2(center(i), y);
            if fits(c.x) && self.tab_icon(ui, c, *tab, *icon_, name) {
                go = Some(*tab);
            }
        }
        let line = center(row.len() - 1) - STEP / 2.0 - gap / 2.0;
        if fits(line) {
            ui.painter().line_segment([pos2(line, y - 6.0), pos2(line, y + 6.0)], Stroke::new(1.0, ink(0.16)));
        }
        if self.tab_icon(ui, palette, themes.0, themes.1, themes.2) {
            go = Some(themes.0);
        }
        if let Some(tab) = go {
            self.show(tab);
        }
    }

    /// A gota só anima depois que a ilha já abriu uma vez no lugar.
    fn settled_once(&self) -> bool {
        self.switched.elapsed().as_millis() > 0 && (self.drop_x.x - WIN.x / 2.0).abs() > 0.01
    }

    fn tab_icon(&self, ui: &Ui, c: Pos2, tab: Tab, i: Icon, name: &str) -> bool {
        let resp = hit(ui, Rect::from_center_size(c, vec2(35.0, 34.0)), ("aba", tab), true);
        let on = ease(ui, resp.id.with("on"), self.tab == tab, 0.18);
        let hot = ease(ui, resp.id.with("hot"), resp.hovered(), 0.14);
        let down = ease(ui, resp.id.with("down"), resp.is_pointer_button_down_on(), 0.08);
        let a = 0.55 + 0.45 * on.max(hot * 0.8);
        icon(ui, i, c - vec2(0.0, 1.0 * hot * (1.0 - on)), 17.0 * (1.0 + 0.04 * on - 0.08 * down), ink(a));
        if self.tab != tab {
            tooltip(ui, &resp, name);
        }
        resp.clicked()
    }

    // ---------- pílula ----------

    fn compact(&mut self, ui: &Ui, r: Rect) {
        match self.mode {
            Mode::Picker => self.picker(ui, r),
            Mode::Volume => self.volume(ui, r),
            Mode::Toast => {
                if let Some(t) = self.core.toast.clone() {
                    toast_row(ui, r, &t);
                }
            }
            Mode::Busy => self.busy_row(ui, r),
            Mode::Idle if self.core.cfg.idle == Idle::Relogio => self.status_row(ui, r),
            Mode::Hover if self.core.cfg.idle == Idle::Relogio => match self.core.track.clone() {
                Some(t) => {
                    let (music, status) = r.split_left_right_at_x(r.right() - STATUS);
                    self.track_row(ui, music, &t);
                    self.status_row(ui, status);
                }
                None => self.status_row(ui, r),
            },
            Mode::Hover | Mode::Track | Mode::Idle => match self.core.track.clone() {
                Some(t) => self.track_row(ui, r, &t),
                None => self.clock_row(ui, r),
            },
            _ => {}
        }
    }

    fn track_row(&self, ui: &Ui, r: Rect, t: &Track) {
        let (y, tint) = (r.center().y, home::tint(&self.core));
        let small = self.mode == Mode::Idle;
        let side = r.height() - if small { 10.0 } else { 14.0 };
        home::cover(ui, Rect::from_center_size(pos2(r.left() + side / 2.0 + 9.0, y), Vec2::splat(side)), side * 0.26, self.core.cover());
        let (x, bars_w) = (r.left() + side + 20.0, 19.0);
        let hover = self.mode == Mode::Hover;
        let right = r.right() - if hover { 118.0 } else { 40.0 };
        if small {
            text(ui, rect(x, r.top(), right - x, r.height()), Align::LEFT, &t.title, 12.0, Weight::Semi, ink(0.95));
        } else {
            marquee(ui, rect(x, y - 17.0, right - x, 17.0), &t.title, 13.0, Weight::Semi, ink(1.0));
            text(ui, rect(x, y + 1.0, right - x, 15.0), Align::LEFT, &t.artist, 11.5, Weight::Normal, ink(0.62));
        }
        let b = Rect::from_center_size(pos2(right + 8.0 + bars_w / 2.0, y), vec2(bars_w, 16.0));
        let levels = if t.playing { self.core.bands } else { [0.0; 5] };
        bars(ui, b, &levels, tint);
        if hover {
            let s = if t.playing { Solid::Pause } else { Solid::Play };
            if solid_button(ui, pos2(r.right() - 62.0, y), 17.0, "tocar", s, 0.95) {
                self.core.media.send(Cmd::Toggle);
            }
            if solid_button(ui, pos2(r.right() - 27.0, y), 16.0, "próxima", Solid::Next, 0.7) {
                self.core.media.send(Cmd::Next);
            }
        }
    }

    /// O canto do relógio do Windows: rede, volume, bateria, data e hora. Com o mouse em cima, dá para clicar.
    fn status_row(&mut self, ui: &Ui, r: Rect) {
        let (hour, day) = system::clock();
        let (big, y) = (r.height() > 40.0, r.center().y);
        let tight = r.width() < STATUS + 1.0;
        let net = stats_service::network();
        let (muted, volume) = (self.core.levels.muted, self.core.levels.master);
        let mut x = r.left() + if big { 24.0 } else { 18.0 };
        let gap = if big { 30.0 } else { 22.0 };
        let size = if big { 18.0 } else { 14.0 };
        let mut spot = |i: Icon, tip: &str| {
            let c = pos2(x, y);
            x += gap;
            if big { icon_button(ui, c, size, tip, i, tip, 0.85) } else {
                icon(ui, i, c, size, ink(0.85));
                false
            }
        };
        let (i, tip) = match net {
            stats_service::Net::Wifi => (Icon::Wifi, "Redes Wi-Fi"),
            stats_service::Net::Cable => (Icon::EthernetPort, "Conectado por cabo"),
            stats_service::Net::Off => (Icon::WifiOff, "Sem rede"),
        };
        if spot(i, tip) {
            self.core.open("ms-availablenetworks:");
        }
        let mixer = volume.is_some_and(|v| spot(speaker(v, muted), "Volume"));
        if let Some((v, plugged)) = stats_service::battery() {
            let i = match v {
                _ if plugged => Icon::BatteryCharging,
                v if v < 0.2 => Icon::BatteryLow,
                v if v < 0.7 => Icon::BatteryMedium,
                _ => Icon::BatteryFull,
            };
            spot(i, "Bateria");
            text(ui, rect(x - gap / 2.0, r.top(), 34.0, r.height()), Align::LEFT, &format!("{:.0}%", v * 100.0), 11.0, Weight::Semi, ink(0.8));
        }
        if mixer {
            self.show(Tab::Mixer);
        }
        let row = Rect::from_min_max(r.min, pos2(r.right() - if big { 18.0 } else { 14.0 }, r.bottom()));
        let hour_size = if big { 17.0 } else { 12.5 };
        if big && tight {
            text(ui, rect(row.left(), y - 18.0, row.width(), 20.0), Align::RIGHT, &hour, 15.0, Weight::Semi, ink(1.0));
            text(ui, rect(row.left(), y + 2.0, row.width(), 14.0), Align::RIGHT, &day, 10.5, Weight::Normal, ink(0.62));
        } else {
            text(ui, row, Align::RIGHT, &hour, hour_size, Weight::Semi, ink(1.0));
            let w = text_width(ui, &hour, hour_size, Weight::Semi) + 9.0;
            text(ui, Rect::from_min_max(row.min, pos2(row.right() - w, row.bottom())), Align::RIGHT, &day, if big { 12.5 } else { 11.5 }, Weight::Normal, ink(0.7));
        }
        // A rede não avisa quando muda: confere de vez em quando
        ui.ctx().request_repaint_after(Duration::from_secs(system::secs_to_next_minute().min(15)));
    }

    fn clock_row(&self, ui: &Ui, r: Rect) {
        let (hour, day) = system::clock();
        let big = r.height() > 40.0;
        let row = r.shrink2(vec2(if big { 20.0 } else { 15.0 }, 0.0));
        text(ui, row, Align::LEFT, &hour, if big { 18.0 } else { 13.0 }, Weight::Semi, ink(1.0));
        text(ui, row, Align::RIGHT, &day, if big { 12.5 } else { 11.0 }, Weight::Normal, ink(0.62));
        ui.ctx().request_repaint_after(Duration::from_secs(system::secs_to_next_minute()));
    }

    /// Timer e gravação em andamento, com a ilha parada.
    fn busy_row(&self, ui: &Ui, r: Rect) {
        let y = r.center().y;
        let mut x = r.left() + 17.0;
        if let Some(rec) = &self.core.recorder {
            rec_dot(ui, pos2(x, y), 4.5);
            text_font(ui, rect(x + 12.0, r.top(), 60.0, r.height()), Align::LEFT, &mmss(rec.since.elapsed().as_secs()), theme::mono(12.5), ink(1.0));
            x += 74.0;
        }
        if self.core.pomodoro.running() {
            ring(ui, pos2(x + 1.0, y), 7.0, 2.4, 1.0 - self.core.pomodoro.progress(), accent(1.0), ink(0.18));
            text_font(ui, rect(x + 15.0, r.top(), 60.0, r.height()), Align::LEFT, &self.core.pomodoro.text(), theme::mono(12.5), ink(1.0));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }

    fn bubble_content(&mut self, ui: &Ui, b: Rect) {
        let resp = hit(ui, b, "bolha", true);
        let c = b.center();
        if self.core.recorder.is_some() {
            rec_dot(ui, c, 6.0 + resp.hovered() as u8 as f32);
            tooltip(ui, &resp, "Parar gravação");
            if resp.clicked() {
                self.core.run("record");
            }
        } else {
            ring(ui, c, b.width() / 2.0 - 7.0, 2.8, 1.0 - self.core.pomodoro.progress(), accent(1.0), ink(0.16));
            let mins = self.core.pomodoro.left().as_secs().div_ceil(60).to_string();
            text(ui, b, Align::Center, &mins, 11.0, Weight::Semi, ink(1.0));
            if resp.clicked() {
                self.show(Tab::Focus);
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }

    fn volume(&mut self, ui: &Ui, r: Rect) {
        let v = self.core.levels.master.unwrap_or(0.0);
        let muted = self.core.levels.muted;
        let y = r.center().y;
        icon(ui, speaker(v, muted), pos2(r.left() + 24.0, y), 17.0, ink(0.95));
        let mut shown = ui.ctx().animate_value_with_time(ui.scope_id().with("volume"), if muted { 0.0 } else { v }, 0.09);
        let bar = Rect::from_min_max(pos2(r.left() + 42.0, y - 9.0), pos2(r.right() - 52.0, y + 9.0));
        let d = fader(ui, bar, "volume", &mut shown, 0.0, muted, true);
        if d.changed && d.held {
            self.core.audio.set_master(shown);
            self.peek_volume = Some(Instant::now());
        } else if d.hot {
            self.peek_volume = Some(Instant::now() - Duration::from_millis(500));
        }
        let pct = rect(r.right() - 50.0, r.top(), 36.0, r.height());
        text(ui, pct, Align::RIGHT, &format!("{}%", (v * 100.0).round()), 12.0, Weight::Semi, ink(0.85));
    }

    /// Lente da pipeta: os pixels em volta do cursor, bem ampliados.
    fn picker(&mut self, ui: &Ui, r: Rect) {
        let Some(l) = self.core.loupe.lock().unwrap().clone() else { return };
        let cell = 9.4;
        let side = cell * LOUPE as f32;
        let o = pos2(r.left() + 15.0, r.center().y - side / 2.0);
        for (i, c) in l.px.iter().enumerate() {
            let at = o + vec2((i % LOUPE) as f32, (i / LOUPE) as f32) * cell;
            ui.painter().rect_filled(Rect::from_min_size(at, Vec2::splat(cell + 0.5)), 0.0, theme::solid(*c));
        }
        let mid = Rect::from_min_size(o + Vec2::splat(cell * (LOUPE / 2) as f32), Vec2::splat(cell));
        ui.painter().rect_stroke(mid, 1.5, Stroke::new(3.0, Color32::from_black_alpha(150)), StrokeKind::Outside);
        ui.painter().rect_stroke(mid, 1.5, Stroke::new(1.5, Color32::WHITE), StrokeKind::Outside);
        ui.painter().rect_stroke(Rect::from_min_size(o, Vec2::splat(side)), 3.0, Stroke::new(1.0, ink(0.25)), StrokeKind::Outside);
        let (x, c) = (o.x + side + 16.0, l.center());
        ui.painter().rect_filled(rect(x, r.top() + 19.0, 34.0, 34.0), 10.0, theme::solid(c));
        text(ui, rect(x, r.top() + 58.0, 110.0, 20.0), Align::LEFT, &theme::to_hex(c).to_uppercase(), 15.0, Weight::Semi, ink(1.0));
        hint(ui, rect(x, r.top() + 78.0, 120.0, 16.0), &format!("{}, {}, {}", c[0], c[1], c[2]));
        text(ui, rect(x, r.top() + 98.0, 124.0, 15.0), Align::LEFT, "Clique copia, Esc sai", 11.0, Weight::Normal, ink(0.5));
    }

    /// Aviso com a ilha aberta: uma cápsula na parte de baixo do painel.
    fn open_toast(&mut self, ui: &Ui, body: Rect) {
        let Some(t) = self.core.toast.clone() else { return };
        let age = t.born.elapsed().as_secs_f32();
        let k = ease_out(age / 0.2) * (t.left() / 0.2).clamp(0.0, 1.0);
        let w = (text_width(ui, &t.text, 13.0, Weight::Semi) + 62.0).min(body.width() - 60.0);
        let c = pos2(body.center().x, body.bottom() - 36.0 + 14.0 * (1.0 - k));
        let r = Rect::from_center_size(c, vec2(w, 36.0));
        let m = theme::current();
        let back = theme::mix(m.tint, if m.light { [255; 3] } else { [52; 3] }, 0.6);
        ui.painter().rect_filled(r.expand(3.0).translate(vec2(0.0, 3.0)), 21.0, Color32::from_black_alpha((50.0 * k) as u8));
        ui.painter().rect(r, 18.0, rgba(back, 0.98 * k), Stroke::new(1.0, ink(0.16 * k)), StrokeKind::Inside);
        let mut p = ui.new_child_painter(k);
        p.set_clip_rect(r);
        toast_row(&p, r, &t);
        let resp = hit(ui, r, "aviso", true);
        if resp.clicked() {
            self.core.toast = None;
            if let Some(target) = t.open {
                self.core.open(&target);
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(if k < 1.0 { 16 } else { 100 }));
    }

    // ---------- menu ----------

    fn menu_rect(&self) -> Option<Rect> {
        let m = self.menu.as_ref()?;
        let size = vec2(196.0, 14.0 + 34.0 * self.menu_items().len() as f32);
        let x = (m.at.x + 4.0).min(WIN.x - size.x - 44.0);
        let y = (m.at.y + 6.0).clamp(10.0, WIN.y - size.y - 44.0);
        Some(Rect::from_min_size(pos2(x, y), size))
    }

    fn menu_items(&self) -> Vec<(Icon, &'static str, u8)> {
        let mut v = vec![(Icon::Search, "Buscar", 1), (Icon::Palette, "Temas", 2), (Icon::Settings, "Ajustes", 3)];
        if self.open {
            v.push((Icon::ChevronUp, "Recolher", 4));
        }
        v.push((Icon::LogOut, "Sair do Prism", 5));
        v
    }

    fn draw_menu(&mut self, ui: &Ui) {
        let (Some(r), Some(born)) = (self.menu_rect(), self.menu.as_ref().map(|m| m.born)) else { return };
        let k = if self.motion { ease_out(born.elapsed().as_secs_f32() / 0.16) } else { 1.0 };
        if k < 1.0 {
            ui.ctx().request_repaint();
        }
        let mut mat = theme::current();
        // Lista de palavras em cima do painel: o vidro precisa cobrir mais
        mat.cover = mat.cover.max(0.8);
        let shown = Rect::from_min_size(r.min, r.size() * (0.9 + 0.1 * k));
        ui.painter().add(glass::island(shown, 17.0, Anchor::Free, &[], &mat, k, k));
        let mut chosen = None;
        for (i, (ic, name, id)) in self.menu_items().into_iter().enumerate() {
            let row = rect(r.left() + 7.0, r.top() + 7.0 + 34.0 * i as f32, r.width() - 14.0, 34.0);
            let resp = hit(ui, row, ("menu", id), true);
            let hot = ease(ui, resp.id, resp.hovered(), 0.1);
            ui.painter().rect_filled(row, 11.0, ink(0.12 * hot * k));
            let color = if id == 5 { rgba(theme::RED, k) } else { ink(0.95 * k) };
            icon(ui, ic, pos2(row.left() + 18.0, row.center().y), 15.0, color);
            text(ui, Rect::from_min_max(pos2(row.left() + 36.0, row.top()), row.max), Align::LEFT, name, 13.0, Weight::Normal, color);
            if resp.clicked() {
                chosen = Some(id);
            }
        }
        let outside = ui.input(|i| i.pointer.primary_pressed() && !i.pointer.latest_pos().is_some_and(|p| r.contains(p)));
        if chosen.is_some() || outside {
            self.menu = None;
        }
        match chosen {
            Some(1) => self.show(Tab::Search),
            Some(2) => self.show(Tab::Themes),
            Some(3) => self.show(Tab::Settings),
            Some(4) => self.open = false,
            Some(5) => self.core.ask_quit = true,
            _ => {}
        }
    }

    // ---------- saída ----------

    fn finish(&mut self, ctx: &Context) {
        self.core.save_if_due(false);
        let glassy = self.h.x >= 9.0 && self.mode != Mode::Gone;
        let cfg = &self.core.cfg;
        let (time, dt) = ctx.input(|i| (i.time as f32, i.stable_dt.min(0.05)));
        let want = self.hovered as u8 as f32;
        self.mouse_on += (want - self.mouse_on) * (dt * 9.0).min(1.0);
        if (want - self.mouse_on).abs() < 0.01 {
            self.mouse_on = want;
        }
        self.ripples.retain(|r| r.1.elapsed().as_secs_f32() < 1.4);

        let out = &mut self.out;
        out.quit = self.core.ask_quit;
        out.awake = glassy;
        // Um pouco além do escolhido: texto atrás da ilha não pode competir com o dela
        out.blur = cfg.glass_theme.blur + 0.55 * cfg.glass_theme.blur.min(1.0);
        out.source = match (cfg.glass, cfg.in_captures) {
            (false, _) => Source::Off,
            (_, true) => Source::Still,
            _ => Source::Live,
        };
        let luma = out.frame.luma;
        out.frame = Frame { time, mouse: self.mouse, mouse_on: self.mouse_on, ripples: Default::default(), luma };
        for (i, (at, born, force)) in self.ripples.iter().enumerate().take(4) {
            out.frame.ripples[i] = [at.x, at.y, born.elapsed().as_secs_f32(), *force];
        }

        // Área que existe para o mouse. Durante o movimento cobre a forma atual e a final
        let ppp = ctx.pixels_per_point();
        let now = self.body();
        let end = Rect::from_center_size(pos2(WIN.x / 2.0, self.y.to + self.h.to / 2.0), vec2(self.w.to, self.h.to));
        let menu = self.menu_rect();
        let settled = self.settled();
        let mut parts: Vec<(Rect, f32)> = vec![];
        if self.mode == Mode::Gone && settled {
            parts.push((rect(0.0, 0.0, 0.0, 0.0), 0.0));
        } else if !glassy && settled {
            // Parada: só o filete, com uma folga para acertar o mouse
            let w = if self.core.cfg.idle == Idle::Escondida { 220.0 } else { self.w.to + 8.0 };
            parts.push((Rect::from_min_max(pos2(WIN.x / 2.0 - w / 2.0, 0.0), pos2(WIN.x / 2.0 + w / 2.0, self.h.to.max(1.0) + 3.0)), 3.0));
        } else {
            let room = glass::shadow_reach(if settled { now.height() } else { now.height().max(end.height()) });
            let all = if settled { now } else { now.union(end) };
            parts.push((all.expand(room), room));
            if let Some((b, _)) = self.bubble() {
                parts.push((b.expand(room), room));
            }
            if let Some(m) = menu {
                parts.push((m.expand(SHADOW * 0.8), 30.0));
            }
        }
        let px = |v: f32| (v * ppp).round() as i32;
        self.out.region = Region(parts.iter().map(|(r, c)| (px(r.left()), px(r.top()).max(-60), px(r.right()), px(r.bottom()), px(*c))).collect());
        let mut area = now;
        if let Some((b, _)) = self.bubble() {
            area = area.union(b);
        }
        if let Some(m) = menu {
            area = area.union(m);
        }
        self.out.area = area.expand(30.0);

        // Só redesenha quando há motivo: parada no topo, a ilha não gasta nada
        let moving = !settled || !self.light.done() || !self.ripples.is_empty() || self.mouse_on != want;
        let theme = &self.core.cfg.glass_theme;
        let living = self.core.cfg.glass && glassy && self.motion && (theme.flow > 0.0 || theme.film > 0.0 || theme.aurora > 0.0);
        let dancing = self.core.playing() && glassy && (matches!(self.mode, Mode::Hover | Mode::Track | Mode::Open(Tab::Home)) || self.mode == Mode::Idle);
        if moving {
            ctx.request_repaint();
        } else if dancing && self.mode != Mode::Idle {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if living || dancing || self.mode == Mode::Open(Tab::Mixer) {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if let Some(t) = &self.core.toast {
            ctx.request_repaint_after(Duration::from_secs_f32(t.left().max(0.01)));
        }
        for (at, secs) in [(self.peek_track, 3.2), (self.peek_volume, 1.7)] {
            if let Some(left) = at.and_then(|t| Duration::from_secs_f32(secs).checked_sub(t.elapsed())) {
                ctx.request_repaint_after(left + Duration::from_millis(5));
            }
        }
        if self.core.pomodoro.running() {
            ctx.request_repaint_after(self.core.pomodoro.left().min(Duration::from_secs(1)));
        }
        if self.hover_since.is_some() && self.core.cfg.open_on_hover && !self.open {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        if self.open && !glassy {
            ctx.request_repaint();
        }
    }

    /// Depois de mostrar o quadro: coisas que mexem na janela ou bloqueiam.
    pub fn after_frame(&mut self, ctx: &Context, gpu: &mut Gpu, window: &winit::window::Window) {
        self.out.frame.luma = gpu.backdrop.luma();
        let hide = self.out.source == Source::Live;
        if self.hidden != Some(hide) {
            self.hidden = Some(hide);
            if !system::set_hidden_from_capture(self.hwnd, hide) && hide {
                // Sem isso a ilha fotografaria a si mesma: usa a foto parada
                self.core.cfg.in_captures = true;
            }
        }
        if !self.shown {
            self.shown = true;
            window.set_visible(true);
            ctx.request_repaint();
        }
        system::hide_from_switcher(self.hwnd);
        let display = self.watch.display.load(Ordering::Relaxed);
        if display != self.seen.display {
            self.seen.display = display;
            let at = system::top_center(window.outer_size().width as i32);
            window.set_outer_position(winit::dpi::PhysicalPosition::new(at.0, at.1));
        }
        let zoom = self.core.cfg.scale;
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
            let k = window.scale_factor() as f32 * zoom;
            let (w, h) = ((WIN.x * k).round() as u32, (WIN.y * k).round() as u32);
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
            let at = system::top_center(w as i32);
            window.set_outer_position(winit::dpi::PhysicalPosition::new(at.0, at.1));
        }
        if let Some(files) = self.core.drag_out.take() {
            self.dragging_out = true;
            crate::services::shelf::drag_out(self.hwnd, &files);
            self.dragging_out = false;
            ctx.request_repaint();
        }
        self.browse(ctx, window);
        #[cfg(debug_assertions)]
        crate::shots::after(self, ctx, gpu);
    }

    fn browse(&mut self, ctx: &Context, window: &winit::window::Window) {
        if std::mem::take(&mut self.core.ask_browse) && self.browsing.is_none() {
            let dialog = rfd::FileDialog::new()
                .set_parent(window)
                .set_title("Escolher app")
                .add_filter("Programas e atalhos", &["exe", "lnk", "bat", "ahk", "url"])
                .add_filter("Todos os arquivos", &["*"]);
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(dialog.pick_file().map(|p| p.to_string_lossy().into_owned()));
                ctx.request_repaint();
            });
            self.browsing = Some(rx);
        }
        if let Some(Ok(path)) = self.browsing.as_ref().map(|rx| rx.try_recv()) {
            self.browsing = None;
            system::focus(self.hwnd);
            if let Some(path) = path {
                self.core.add_app(&path);
            }
        }
    }
}

/// Ícone de alto-falante conforme o volume.
pub fn speaker(v: f32, muted: bool) -> Icon {
    match v {
        _ if muted => Icon::VolumeX,
        v if v < 0.01 => Icon::Volume,
        v if v < 0.5 => Icon::Volume1,
        _ => Icon::Volume2,
    }
}

pub fn mmss(s: u64) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

fn rec_dot(ui: &Ui, c: Pos2, radius: f32) {
    let t = ui.input(|i| i.time) as f32;
    let k = 0.55 + 0.45 * (t * 3.0).sin().abs();
    ui.painter().circle_filled(c, radius + 2.5, rgba(theme::RED, 0.22 * k));
    ui.painter().circle_filled(c, radius, rgba(theme::RED, 0.7 + 0.3 * k));
}

fn toast_row(ui: &Ui, r: Rect, t: &Toast) {
    let c = pos2(r.left() + 25.0, r.center().y);
    let dot: Option<Rgb> = t.color;
    match dot {
        Some(color) => {
            ui.painter().circle_filled(c, 10.0, theme::solid(color));
            ui.painter().circle_stroke(c, 10.0, Stroke::new(1.0, ink(0.3)));
        }
        None => icon(ui, t.icon, c, 17.0, theme::accent_ink()),
    }
    text(ui, Rect::from_min_max(pos2(r.left() + 44.0, r.top()), pos2(r.right() - 16.0, r.bottom())), Align::LEFT, &t.text, 13.0, Weight::Semi, ink(1.0));
}

/// Cópia da tela atual com outra opacidade, só para pintar.
trait Faded {
    fn new_child_painter(&self, k: f32) -> Ui;
}

impl Faded for Ui {
    fn new_child_painter(&self, k: f32) -> Ui {
        let mut ui = Ui::new(self.ctx().clone(), self.scope_id().with("pintura"), egui::UiBuilder::new().layer_id(self.layer_id()).max_rect(self.max_rect()));
        ui.set_opacity(self.opacity() * k);
        ui
    }
}

#[cfg(debug_assertions)]
impl App {
    /// Estados extras das fotos de teste: letra, notas de texto e QR.
    pub fn demo(&mut self, extra: Option<usize>) {
        self.assistant_demo();
        match extra {
            Some(0) => {
                self.tab = Tab::Home;
                self.home.demo_lyrics();
            }
            Some(1) => {
                self.tab = Tab::Notes;
                self.notes.demo(1);
            }
            Some(2) => {
                self.tab = Tab::Clips;
                self.clips.demo_qr();
            }
            _ => {}
        }
        if self.tab == Tab::Search {
            self.search.demo("12*8 + 4");
        }
    }

    fn assistant_demo(&mut self) {
        if self.tab == Tab::Assistant && self.switched.elapsed().as_millis() < 30 {
            self.assistant.demo();
        }
    }
}

fn style(ctx: &Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        o.reduce_texture_memory = true;
    });
    ctx.global_style_mut(|s| {
        s.interaction.selectable_labels = true;
        s.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(10, 132, 255, 120);
        let bar = &mut s.spacing.scroll;
        *bar = egui::style::ScrollStyle::floating();
        bar.bar_width = 5.0;
        bar.floating_width = 3.0;
        bar.floating_allocated_width = 0.0;
        bar.bar_outer_margin = 0.0;
        bar.dormant_background_opacity = 0.0;
        bar.active_background_opacity = 0.0;
        bar.interact_background_opacity = 0.0;
        bar.dormant_handle_opacity = 0.0;
        bar.active_handle_opacity = 0.35;
        bar.interact_handle_opacity = 0.6;
    });
}
