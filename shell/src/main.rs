//! Prism Shell: Dock, menu Iniciar e pastas transparentes, em Win32 puro para gastar pouca memória.
//! O laço principal só reage e desenha, no ritmo do monitor. O que demora fica em outras linhas de execução:
//! copiar a tela (`eye`), carregar ícones (`apps::Loader`) e listar programas.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use prism_shell::bar::{self, Bar, Info, Spot};
use prism_shell::apps::Pick;
use prism_shell::chain;
use prism_shell::config::{self, Config, Pin};
use prism_shell::corner::Corner;
use prism_shell::desk::{Desk, Look};
use prism_shell::drop::{self, Notice};
use prism_shell::dock::{Dock, Kind, Release};
use prism_shell::eye::{Eye, View, WM_WAKE};
use prism_shell::folders::{self, Change, Folders};
use prism_shell::launcher::{self, Act, Hit, Launcher};
use prism_shell::popup::{self, Anchor, List, Popup, Reply};
use prism_shell::surface::{Surface, Text, nowhere, staged};
use prism_shell::switcher::{Switcher, Win};
use prism_shell::sys::Cover;
use prism_shell::{ACTION, RELOAD, WM_APPBAR, apps, class, ext, sys, testing, tiles, winkey};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

mod probe;
#[cfg(debug_assertions)]
mod shots;

const FAST: usize = 1;
const SLOW: usize = 2;
const HOST: &str = "Prism Shell";

/// Um passo do Alt+Tab.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Go {
    Next,
    Back,
    Done,
    Key(u16),
}

/// O que aconteceu. O primeiro número é a janela; os outros, o ponto dentro dela.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Event {
    Move(isize, i32, i32),
    Leave(isize),
    Down(isize, i32, i32),
    Up(isize, i32, i32),
    Right(isize, i32, i32),
    Middle(isize, i32, i32),
    Wheel(isize, i32),
    Char(char),
    Key(u16),
    /// Perdeu o foco
    Away(isize),
    /// Pediram para fechar só aquela janela (Alt+F4)
    Shut(isize),
    /// Tecla Windows
    Menu,
    /// Alt+Tab
    Tab(Go),
    /// O Iniciar do Windows abriu por um caminho que a escuta do teclado não pega
    OldStart,
    Folder(isize, Change),
    /// Algo arrastado do Windows passa pelo Dock, sai ou é solto
    Carry(Notice),
    /// Botão apertado no app principal
    Action(usize),
    Fast,
    Slow,
    Windows,
    Paint(isize),
    Place,
    Rebuild,
    Reload,
    Quit,
}

thread_local! {
    // As janelas só anotam o que houve; quem age é o laço principal. Assim uma ação nunca encontra
    // os dados pela metade.
    static QUEUE: RefCell<Vec<Event>> = const { RefCell::new(vec![]) };
    static EXPLORER_BACK: Cell<u32> = const { Cell::new(0) };
    static CONFIG_CHANGED: Cell<u32> = const { Cell::new(0) };
    static ACTION_ASKED: Cell<u32> = const { Cell::new(0) };
}

fn push(e: Event) {
    let again = QUEUE.with_borrow_mut(|q| {
        // Um arrasto manda dezenas de avisos iguais: basta um na fila
        let again = matches!(e, Event::Folder(..) | Event::Windows | Event::Place | Event::Rebuild | Event::Reload) && q.contains(&e);
        if !again {
            q.push(e);
        }
        again
    });
    // Avisos chegam sem acordar o laço sozinhos
    let quiet = matches!(
        e,
        Event::Windows | Event::Place | Event::Rebuild | Event::Reload | Event::Quit | Event::Away(_) | Event::Folder(..) | Event::OldStart | Event::Action(_) | Event::Carry(_)
    );
    if quiet && !again {
        unsafe {
            let _ = PostThreadMessageW(GetCurrentThreadId(), WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let id = hwnd.0 as isize;
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match msg {
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
            push(Event::Move(id, x, y));
        }
        WM_MOUSELEAVE => push(Event::Leave(id)),
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            push(Event::Down(id, x, y));
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            push(Event::Up(id, x, y));
        }
        WM_RBUTTONUP => push(Event::Right(id, x, y)),
        WM_MBUTTONUP => push(Event::Middle(id, x, y)),
        WM_CHAR => push(Event::Char(char::from_u32(wp.0 as u32).unwrap_or('\0'))),
        WM_KEYDOWN => push(Event::Key(wp.0 as u16)),
        WM_ACTIVATE if wp.0 & 0xffff == 0 => push(Event::Away(id)),
        WM_HOTKEY => match wp.0 as i32 {
            winkey::HOTKEY => push(Event::Menu),
            winkey::NEXT => push(Event::Tab(Go::Next)),
            winkey::BACK => push(Event::Tab(Go::Back)),
            winkey::DONE | winkey::DONE_TOO => push(Event::Tab(Go::Done)),
            _ => {}
        },
        winkey::WM_KEY => push(Event::Tab(Go::Key(wp.0 as u16))),
        WM_MOUSEWHEEL => push(Event::Wheel(id, (wp.0 >> 16) as i16 as i32)),
        // Só os menus aceitam o foco, para receber o que se digita
        WM_MOUSEACTIVATE if ![launcher::TITLE, popup::TITLE].contains(&&*apps::title_of(hwnd)) => return LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => push(if wp.0 == FAST { Event::Fast } else { Event::Slow }),
        WM_APPBAR => {
            if wp.0 as u32 == ABN_POSCHANGED {
                push(Event::Place);
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            push(Event::Paint(id));
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        // O aviso chega a cada janela nossa; basta o de uma
        WM_DISPLAYCHANGE if apps::title_of(hwnd) == HOST => push(Event::Rebuild),
        // Só a janela principal encerra o programa: Alt+F4 com um menu aberto fecha o menu
        WM_CLOSE => push(if apps::title_of(hwnd) == HOST { Event::Quit } else { Event::Shut(id) }),
        // O Windows está desligando: não haverá outra chance de devolver a barra
        WM_ENDSESSION if wp.0 != 0 => sys::restore_taskbar(),
        _ if msg != 0 && msg == CONFIG_CHANGED.get() => push(Event::Reload),
        _ if msg != 0 && msg == ACTION_ASKED.get() => push(Event::Action(wp.0)),
        _ if msg != 0 && msg == EXPLORER_BACK.get() => push(Event::Rebuild),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

fn carried(_: HWND, n: Notice) {
    push(Event::Carry(n));
}

unsafe extern "system" fn hook(_: HWINEVENTHOOK, event: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    if event == EVENT_SYSTEM_FOREGROUND && sys::may_be_old_start(h) {
        push(Event::OldStart);
    }
    push(Event::Windows);
}

/// Só escuta o processo do Explorador: o que acontece com as janelas de pasta.
unsafe extern "system" fn folder_hook(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
        return;
    }
    let change = |c| push(Event::Folder(h.0 as isize, c));
    match event {
        _ if !folders::known(h) => {
            if event == EVENT_OBJECT_SHOW && folders::is_folder(h) {
                push(Event::Windows);
            }
        }
        EVENT_SYSTEM_MOVESIZESTART => change(Change::Drag),
        EVENT_SYSTEM_MOVESIZEEND => change(Change::Drop),
        EVENT_OBJECT_LOCATIONCHANGE => change(Change::Moved),
        EVENT_OBJECT_DESTROY | EVENT_OBJECT_HIDE | EVENT_OBJECT_CLOAKED => change(Change::Gone),
        EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED => push(Event::Windows),
        _ => {}
    }
}

/// De quem é uma janela nossa.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Who {
    Dock,
    Bar,
    Corner,
    Menu,
    Popup,
    Switch,
    Nobody,
}

/// Sobre o que é o menu de botão direito aberto.
#[derive(Clone, Debug)]
enum About {
    Prism,
    Power,
    /// Um programa do menu Iniciar
    Program(String),
    /// Um ícone do Dock: identificador e janelas na hora do clique
    Icon(String, Vec<HWND>),
    /// Nome novo para um ícone do Dock
    Rename(String),
    /// O que acrescentar ao Dock
    Add,
}

/// Para que serve o arquivo que a pessoa está escolhendo.
#[derive(Clone, Debug)]
enum Want {
    Pin,
    Image(String),
}

struct Shell {
    cfg: Config,
    /// Janela invisível que recebe os relógios e os pedidos de fora
    host: HWND,
    dock: Option<Dock>,
    bar: Option<Bar>,
    corner: Option<Corner>,
    menu: Option<Launcher>,
    switcher: Option<Switcher>,
    /// Quando o menu fechou por um clique fora: se foi no Dock, esse clique não pode reabrir
    menu_away: Option<Instant>,
    popup: Option<(Popup, About)>,
    popup_away: Option<Instant>,
    /// Programa do menu Iniciar que está em cima do Dock
    guest: Option<(String, Pin)>,
    desk: Desk,
    /// O Iniciar do Windows abriu e espera ser trocado pelo nosso
    swap: Option<Instant>,
    /// Já mandamos o antigo fechar
    closing: bool,
    /// Última vez que a troca aconteceu
    swapped: Option<Instant>,
    /// Janela em uso antes de mostrar a área de trabalho
    working: Option<HWND>,
    /// As janelas estão voltando: a que estava em uso recebe o foco assim que aparecer
    returning: Option<(HWND, Instant)>,
    /// Peça em que o botão do mouse desceu
    pressed: Who,
    folders: Option<Folders>,
    /// Um grupo por processo do Explorador: cada pasta pode estar num diferente
    folder_hooks: Vec<(u32, Vec<HWINEVENTHOOK>)>,
    text: Text,
    scale: f32,
    watcher: apps::Watcher,
    volume: sys::Volume,
    names: HashMap<String, String>,
    front: Option<(HWND, String)>,
    title: String,
    /// O que está tomando a tela inteira
    cover: Cover,
    /// Última janela em uso que não é nossa
    last: HWND,
    /// A tela mudou durante um jogo: falta montar tudo de novo
    stale: bool,
    /// Segundos restantes com a barra do Windows à mostra
    tray: u32,
    trash_full: Option<bool>,
    ticks: u32,
    pace: u32,
    /// Quem copia a tela atrás das peças, e o que está acompanhando
    eye: Eye,
    views: Vec<View>,
    /// Janela de escolher arquivo aberta
    asking: Option<(Receiver<Option<String>>, Want)>,
    quit: bool,
}

fn destroy(h: HWND) {
    if !staged() {
        drop::refuse(h);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Fecha uma peça: primeiro ela solta o que usa, e só depois a janela some.
fn gone<T>(h: HWND, part: T) {
    drop(part);
    destroy(h);
}

fn look_of(c: &Config) -> Look {
    Look { labels: c.on.labels, size: config::DESK[c.n.desk_size as usize].1 }
}

fn recent(t: Option<Instant>, ms: u64) -> bool {
    t.is_some_and(|t| t.elapsed() < Duration::from_millis(ms))
}

/// A janela em uso é do Prism?
fn focused() -> bool {
    apps::pid_of(unsafe { GetForegroundWindow() }) == std::process::id()
}

impl Shell {
    fn new() -> windows::core::Result<Self> {
        let mut cfg = Config::load();
        if cfg.pins.is_none() {
            cfg.pins = Some(apps::taskbar_pins());
        }
        let own = central();
        if let Some(pins) = cfg.pins.as_mut().filter(|_| own.exists()) {
            apps::own_central(pins, &own.to_string_lossy());
        }
        // Deixa o arquivo completo: o app principal muda uma linha de cada vez
        cfg.save();
        let host = if staged() {
            nowhere()
        } else {
            unsafe {
                let module = GetModuleHandleW(None)?;
                CreateWindowExW(WS_EX_TOOLWINDOW, class(), w!("Prism Shell"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None)?
            }
        };
        let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
        // Vale o que está no Windows: a troca pode ter sido recusada, ou desfeita por outro programa
        if !testing() {
            cfg.on.arrows = tiles::arrows();
        }
        let desk = Desk::new(look_of(&cfg));
        let mut s = Shell {
            cfg,
            host,
            dock: None,
            bar: None,
            corner: None,
            menu: None,
            switcher: None,
            menu_away: None,
            popup: None,
            popup_away: None,
            guest: None,
            desk,
            swap: None,
            closing: false,
            swapped: None,
            working: None,
            returning: None,
            pressed: Who::Nobody,
            folders: None,
            folder_hooks: vec![],
            text: Text::new(scale),
            scale,
            watcher: Default::default(),
            volume: Default::default(),
            names: HashMap::new(),
            front: None,
            title: String::new(),
            cover: Cover::Nothing,
            last: HWND::default(),
            stale: false,
            tray: 0,
            trash_full: None,
            ticks: 0,
            pace: 0,
            eye: Eye::new(),
            views: vec![],
            asking: None,
            quit: false,
        };
        // Primeiro vê se há um jogo na tela, para nem começar a escutar o teclado
        s.refresh();
        s.rebuild();
        if !staged() {
            unsafe { SetTimer(Some(host), SLOW, 1000, None) };
        }
        Ok(s)
    }

    /// Monta tudo de novo: a tela mudou de tamanho ou o Explorador reiniciou.
    fn rebuild(&mut self) {
        self.close();
        self.stale = false;
        self.parts();
    }

    /// Com um jogo na tela, nada do Prism aparece nem trabalha. Quem abre o menu saiu do jogo por um instante,
    /// e o Dock vem junto.
    fn gaming(&self) -> bool {
        self.cover == Cover::Game && !self.menu_open()
    }

    fn menu_open(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| m.open)
    }

    /// O Dock e o menu Iniciar aparecem e somem juntos.
    fn pair(&mut self) {
        let open = self.menu_open();
        if self.dock.as_ref().is_some_and(|d| d.with_menu != open) {
            let d = self.dock.as_mut().unwrap();
            (d.with_menu, d.dirty) = (open, true);
            if self.guest.take().is_some() {
                d.visit_over();
            }
            if open {
                self.snap();
            }
            self.show();
        }
    }

    /// Confere se a janela em uso toma a tela inteira.
    fn cover_by(&mut self, fg: HWND) {
        // Ao trocar a resolução, por um instante nenhuma janela está em uso: vale quem estava
        let still = |h: HWND| unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() };
        if fg.is_invalid() && still(self.last) {
            return;
        }
        self.last = fg;
        self.cover(sys::cover(fg));
    }

    /// Algo tomou a tela inteira, ou saiu dela.
    fn cover(&mut self, now: Cover) {
        let was = std::mem::replace(&mut self.cover, now);
        if was == now {
            if now == Cover::Game && !staged() {
                self.hush();
            }
            return;
        }
        config::diary(&format!("tela: {was:?} -> {now:?}"));
        self.desk.pause(now == Cover::Game);
        if now != Cover::Nothing {
            self.edit(false);
        }
        if now == Cover::Game {
            // Num jogo o Prism sai do caminho: não escuta o teclado nem manda teclas. A tecla Windows
            // continua funcionando, pelo Iniciar antigo, que é trocado assim que o jogo sai da frente
            self.hush();
        } else if was == Cover::Game {
            if self.stale {
                return self.rebuild();
            }
            self.listen();
            self.snap();
        }
        if let Some(d) = &mut self.dock {
            d.step_aside(now != Cover::Nothing);
        }
        self.show();
    }

    /// Mostra as peças, ou esconde as que não cabem com o que está na tela.
    fn show(&self) {
        let free = self.cover == Cover::Nothing;
        if let Some(b) = &self.bar {
            b.s.show(free);
        }
        if let Some(d) = &self.dock {
            d.s.show(!self.gaming());
        }
        if let Some(c) = &self.corner {
            c.s.show(free);
        }
    }

    /// Abre as peças que estão ligadas e fecha as desligadas, sem tocar nas que continuam como estão.
    fn parts(&mut self) {
        // Uma peça que não abre não derruba as outras, mas fica anotada
        fn part<T>(name: &str, r: windows::core::Result<T>) -> Option<T> {
            r.inspect_err(|e| config::note(&format!("{name} não abriu: {e}"))).ok()
        }
        let (class, k, on) = (class(), self.scale, self.cfg.on.clone());
        self.apply_taskbar();
        if on.bar != self.bar.is_some() {
            match self.bar.take() {
                Some(b) => gone(b.s.hwnd, b),
                None => self.bar = part("Barra do topo", Bar::new(k)),
            }
        }
        if on.dock != self.dock.is_some() {
            match self.dock.take() {
                Some(d) => gone(d.s.hwnd, d),
                None => {
                    self.dock = part("Dock", Dock::new(&self.cfg, k));
                    if let Some(d) = &mut self.dock {
                        d.step_aside(self.cover != Cover::Nothing);
                        if !staged() {
                            if let Err(e) = drop::accept(d.s.hwnd, carried) {
                                config::note(&format!("O Dock não aceita coisas arrastadas: {e}"));
                            }
                        }
                    }
                }
            }
        }
        // Com a barra do Windows à vista, ela já tem o próprio botão nesse canto
        if (on.corner && (on.hide_taskbar || staged())) != self.corner.is_some() {
            match self.corner.take() {
                Some(c) => gone(c.s.hwnd, c),
                None => self.corner = part("Canto da área de trabalho", Corner::new(class, k, self.roomy(), self.cfg.feel())),
            }
        }
        if on.menu != self.menu.is_some() {
            match self.menu.take() {
                Some(m) => {
                    winkey::stop(self.host);
                    gone(m.s.hwnd, m);
                }
                None => self.menu = part("Menu Iniciar", Launcher::new(class, k, &self.cfg)),
            }
        }
        if on.switch != self.switcher.is_some() {
            match self.switcher.take() {
                Some(mut w) => {
                    w.close();
                    gone(w.s.hwnd, w);
                }
                None => self.switcher = part("Alt+Tab", Switcher::new(class, k, &self.cfg)),
            }
        }
        if self.cover != Cover::Game {
            self.listen();
        }
        if (self.cfg.n.folders > 0) != self.folders.is_some() {
            match self.folders.take() {
                Some(_) => self.unwatch_folders(),
                None => self.folders = Some(Folders::new(class, self.cfg.n.folders)),
            }
        }
        self.eye.pace(self.flow());
        self.trash_full = None;
        self.refresh();
        self.slow();
        // Fotografa o fundo e já aparece com o vidro pronto
        self.snap();
        self.frame(0.0);
        self.show();
        if let Some(b) = &self.bar {
            sys::raise_island(b.s.hwnd);
        }
        self.pulse();
    }

    /// Há uma faixa reservada embaixo da tela, onde o canto não cobre nenhuma janela?
    fn roomy(&self) -> bool {
        self.dock.is_some() && !self.cfg.on.autohide
    }

    /// Intervalo entre cópias da tela, em milésimos de segundo.
    fn flow(&self) -> u64 {
        [80, 33, 10][self.cfg.n.flow as usize]
    }

    /// Fotografa na hora o que está atrás das peças fixas.
    fn snap(&mut self) {
        if self.gaming() {
            return;
        }
        let blur = self.cfg.glass.blur;
        // Quem já recebe imagens ao vivo não precisa desta
        let fresh = |s: &Surface| s.back.w == 0;
        if let Some(d) = self.dock.as_mut().filter(|d| fresh(&d.s)) {
            let rows = d.rows();
            d.s.back.radius = blur;
            d.dirty |= d.s.capture(rows);
        }
        if let Some(b) = self.bar.as_mut().filter(|b| fresh(&b.s)) {
            b.s.back.radius = blur;
            b.dirty |= b.capture();
        }
    }

    /// Usa as opções novas nas peças que já estão abertas.
    fn apply(&mut self) {
        let (roomy, flow) = (self.roomy(), self.flow());
        let c = &self.cfg;
        self.desk.look(look_of(c));
        if let Some(d) = &mut self.dock {
            d.apply(c);
        }
        if let Some(m) = &mut self.menu {
            m.apply(c);
        }
        if let Some(w) = &mut self.switcher {
            w.apply(c);
        }
        if let Some(x) = &mut self.corner {
            x.apply(roomy, c.feel());
        }
        if let Some(f) = &mut self.folders {
            f.set_level(c.n.folders);
        }
        if let Some(b) = &mut self.bar {
            b.dirty = true;
        }
        self.eye.pace(flow);
        self.refresh();
    }

    /// Peças que precisam de imagens novas do que está atrás delas: só as que estão à vista.
    fn seen(&self) -> Vec<Who> {
        let mut all = vec![];
        if !self.gaming() && self.dock.as_ref().is_some_and(|d| !d.hidden()) {
            all.push(Who::Dock);
        }
        if self.cover == Cover::Nothing && self.bar.is_some() {
            all.push(Who::Bar);
        }
        if self.menu.as_ref().is_some_and(|m| m.open) {
            all.push(Who::Menu);
        }
        if self.popup.as_ref().is_some_and(|p| p.0.waiting()) {
            all.push(Who::Popup);
        }
        if self.switcher.as_ref().is_some_and(|w| w.open) {
            all.push(Who::Switch);
        }
        all
    }

    /// Diz a quem copia a tela o que acompanhar.
    fn look(&mut self) {
        let blur = self.cfg.glass.blur;
        let view = |who| match who {
            Who::Dock => self.dock.as_ref().and_then(|d| d.s.view(d.rows(), blur)),
            Who::Bar => self.bar.as_ref().and_then(|b| b.s.view(0..b.s.out.h, blur)),
            Who::Menu => self.menu.as_ref().and_then(|m| m.s.view(0..m.s.out.h, blur)),
            Who::Popup => self.popup.as_ref().and_then(|p| p.0.s.view(0..p.0.s.out.h, blur)),
            Who::Switch => self.switcher.as_ref().and_then(|w| w.s.view(0..w.s.out.h, blur)),
            Who::Corner | Who::Nobody => None,
        };
        let want: Vec<View> = self.seen().into_iter().filter_map(view).collect();
        if want == self.views {
            return;
        }
        for v in self.views.iter().filter(|v| !want.iter().any(|w| w.id == v.id)) {
            self.eye.forget(v.id);
        }
        for v in want.iter().filter(|v| !self.views.contains(v)) {
            self.eye.watch(v.clone());
        }
        self.views = want;
    }

    /// Recebe o que as outras linhas terminaram.
    fn news(&mut self) {
        for (id, back) in self.eye.news() {
            match self.who(id) {
                Who::Dock => {
                    let d = self.dock.as_mut().unwrap();
                    d.dirty |= d.s.accept(back);
                }
                Who::Menu => self.menu.as_mut().unwrap().accept(back),
                Who::Popup => self.popup.as_mut().unwrap().0.accept(back),
                Who::Switch => self.switcher.as_mut().unwrap().accept(back),
                Who::Bar => {
                    let b = self.bar.as_mut().unwrap();
                    b.dirty |= b.s.accept(back);
                }
                _ => {}
            }
        }
        if self.dock.as_mut().is_some_and(|d| d.tend()) {
            self.save_pins();
        }
        if let Some(m) = &mut self.menu {
            m.tend();
        }
        if let Some(answer) = self.asking.as_ref().and_then(|a| a.0.try_recv().ok()) {
            let (_, want) = self.asking.take().unwrap();
            if let (Some(path), Some(d)) = (answer, &mut self.dock) {
                match want {
                    Want::Pin => d.add(apps::pin_from(&path), None),
                    Want::Image(id) => d.customize(&id, None, Some(path)),
                }
                self.save_pins();
            }
        }
    }

    /// Liga a escuta da tecla Windows. Nos testes ela continua sendo da pessoa.
    fn listen(&self) {
        if testing() {
            return;
        }
        let r = winkey::start(self.host, self.menu.is_some(), self.switcher.is_some());
        config::diary(&format!("escuta do teclado: {r:?}"));
        if let Err(e) = r {
            config::note(&format!("Tecla Windows: {e}"));
        }
    }

    /// As peças que ficam sempre na tela.
    fn surfaces(&self) -> impl Iterator<Item = &Surface> {
        self.bar.iter().map(|b| &b.s).chain(self.dock.iter().map(|d| &d.s)).chain(self.corner.iter().map(|c| &c.s))
    }

    fn close(&mut self) {
        self.close_popup();
        let old: Vec<HWND> = self.surfaces().map(|s| s.hwnd).chain(self.menu.iter().map(|m| m.s.hwnd)).chain(self.switcher.iter().map(|w| w.s.hwnd)).collect();
        winkey::stop(self.host);
        self.menu = None;
        if let Some(mut w) = self.switcher.take() {
            w.close();
        }
        self.corner = None;
        self.folders = None;
        self.unwatch_folders();
        // Primeiro solta o espaço reservado, que precisa da janela viva
        self.dock = None;
        self.bar = None;
        old.into_iter().for_each(destroy);
    }

    fn unwatch_folders(&mut self) {
        self.watch_folders(&[]);
    }

    /// Escuta só estes processos: liga os que faltam e solta os que não têm mais nenhuma pasta.
    fn watch_folders(&mut self, pids: &[u32]) {
        self.folder_hooks.retain(|(pid, hooks)| {
            let keep = pids.contains(pid);
            if !keep {
                for h in hooks {
                    unsafe {
                        let _ = UnhookWinEvent(*h);
                    }
                }
            }
            keep
        });
        for pid in pids {
            if *pid == 0 || staged() || self.folder_hooks.iter().any(|f| f.0 == *pid) {
                continue;
            }
            let ranges = [
                (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
                (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), // destruída, mostrada e escondida
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
                (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ];
            let hooks = ranges.map(|(a, b)| unsafe { SetWinEventHook(a, b, None, Some(folder_hook), *pid, 0, WINEVENT_OUTOFCONTEXT) });
            self.folder_hooks.push((*pid, hooks.to_vec()));
        }
    }

    fn apply_taskbar(&mut self) {
        let before = self.cfg.taskbar_before;
        if self.cfg.on.hide_taskbar {
            self.cfg.taskbar_before = Some(sys::hide_taskbar(before));
        } else {
            sys::restore_taskbar();
            if let Some(b) = self.cfg.taskbar_before.take() {
                sys::force_taskbar(b);
            }
        }
        if before != self.cfg.taskbar_before {
            self.cfg.save();
        }
    }

    /// Ritmo do relógio rápido, conforme o que está pendente.
    fn pulse(&mut self) {
        let soon = self.folders.as_ref().is_some_and(|f| f.waiting()) || self.swap.is_some() || self.returning.is_some() || self.popup.is_some();
        let soon = soon || self.menu.as_ref().is_some_and(|m| m.waiting()) || self.switcher.as_ref().is_some_and(|w| w.waiting() || w.shutting());
        self.pace(if self.gaming() && !soon {
            1000
        } else if soon {
            30
        } else if (self.cfg.on.autohide || self.cover != Cover::Nothing) && self.dock.is_some() {
            40 // o ponteiro encostado embaixo chama o Dock
        } else {
            500
        });
    }

    fn pace(&mut self, ms: u32) {
        if self.pace != ms && !staged() {
            self.pace = ms;
            unsafe { SetTimer(Some(self.host), FAST, ms, None) };
        }
    }

    /// Janelas abertas e a que está em uso.
    fn refresh(&mut self) {
        let open = self.watcher.list();
        let fg = unsafe { GetForegroundWindow() };
        if apps::pid_of(fg) != std::process::id() {
            let own = open.iter().find(|w| w.0 == fg).map(|w| w.1.clone());
            let desktop = matches!(apps::class_of(fg).as_str(), "Progman" | "WorkerW");
            if let Some(o) = own {
                self.names.entry(o.id.clone()).or_insert_with(|| apps::name_of(&o.launch));
                self.title = apps::title_of(fg);
                if self.front.as_ref().is_none_or(|f| f.1 != o.id) {
                    self.dirty();
                }
                self.front = Some((fg, o.id));
            } else if desktop || self.front.as_ref().is_some_and(|f| !unsafe { IsWindowVisible(f.0).as_bool() }) {
                self.front = None;
                self.title.clear();
                self.dirty();
            }
            if !staged() {
                self.cover_by(fg);
            }
        }
        if let Some(d) = &mut self.dock {
            d.sync(&open, self.front.as_ref().map_or("", |f| &f.1));
        }
        if let Some(f) = &mut self.folders {
            // Os testes só mexem na pasta deles
            let ours = |h: &HWND| folders::is_folder(*h) && (!testing() || apps::title_of(*h) == "PastaTeste");
            let all: Vec<HWND> = open.iter().map(|w| w.0).filter(ours).collect();
            f.sync(&all);
            // O da barra avisa das pastas novas dele; os outros entram quando a pasta aparece
            let mut pids: Vec<u32> = all.iter().map(|h| apps::pid_of(*h)).chain(sys::taskbar().map(apps::pid_of)).collect();
            pids.sort();
            pids.dedup();
            self.watch_folders(&pids);
        }
        self.fill_bar();
        self.pulse();
    }

    /// O app principal mudou o arquivo.
    fn reload(&mut self) {
        let mut new = Config::load();
        // Estes dois só o Dock muda
        new.taskbar_before = self.cfg.taskbar_before;
        new.pins = self.cfg.pins.clone();
        if new == self.cfg {
            return;
        }
        let (same, theme) = (new.on == self.cfg.on && (new.n.folders > 0) == (self.cfg.n.folders > 0), self.cfg.theme);
        self.cfg = new;
        self.ask_arrows();
        // Tema novo traz os ajustes dele. Fora isso não grava: poderia desfazer o próximo passo de um controle
        if theme != self.cfg.theme {
            self.cfg.save();
        }
        self.apply();
        if !same {
            self.parts();
        }
    }

    /// A setinha dos atalhos vale para o PC inteiro, e o Windows só deixa trocar com permissão. Quem pergunta é
    /// ele, uma vez; se a pessoa recusar, a opção volta a como estava.
    fn ask_arrows(&self) {
        let on = self.cfg.on.arrows;
        if testing() || on == tiles::arrows() {
            return;
        }
        let host = self.host.0 as isize;
        std::thread::spawn(move || {
            apps::with_com(|| {
                let image = tiles::blank().to_string_lossy().into_owned();
                let done = apps::as_admin(&format!("--setinha {} \"{image}\"", if on { "sim" } else { "nao" }));
                if done && on == tiles::arrows() {
                    sys::refresh_icons();
                    return;
                }
                config::note("A setinha dos atalhos ficou como estava: o Windows não deu permissão");
                let path = config::folder().join("shell.txt");
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                config::write(&path, &ext::with_line(&text, "setinha", if on { "nao" } else { "sim" }));
                unsafe {
                    let _ = PostMessageW(Some(HWND(host as _)), RegisterWindowMessageW(RELOAD), WPARAM(0), LPARAM(0));
                }
            })
        });
    }

    fn dirty(&mut self) {
        if let Some(d) = &mut self.dock {
            d.dirty = true;
        }
    }

    fn fill_bar(&mut self) {
        let Some(b) = &mut self.bar else { return };
        let app = self.front.as_ref().and_then(|f| self.names.get(&f.1)).cloned().unwrap_or_else(|| "Área de trabalho".into());
        b.set(Info { app, title: self.title.clone(), clock: bar::clock(), ..b.info.clone() });
    }

    /// Uma vez por segundo.
    fn slow(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.cfg.on.hide_taskbar {
            if self.tray > 0 {
                self.tray = if self.near_taskbar() { 3 } else { self.tray - 1 };
                if self.tray == 0 {
                    sys::show_taskbar(false);
                }
            } else if sys::taskbar_visible() {
                // O Explorer às vezes a traz de volta sozinho
                sys::show_taskbar(false);
            }
        }
        if let Some(b) = &mut self.bar {
            let net = if self.ticks % 5 == 1 || b.info.net.is_none() { Some(sys::network()) } else { b.info.net };
            let info = Info { volume: self.volume.get(), battery: sys::battery(), net, ..b.info.clone() };
            b.set(info);
            if self.ticks % 3 == 0 {
                sys::raise_island(b.s.hwnd);
            }
        }
        // Num jogo a Lixeira pode esperar
        if !self.gaming() && (self.dock.is_some() && self.ticks % 4 == 1 || self.trash_full.is_none()) {
            let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
            let full = unsafe { SHQueryRecycleBinW(None, &mut q) }.is_ok() && q.i64NumItems > 0;
            if self.trash_full.replace(full).is_some_and(|was| was != full) {
                if let Some(d) = &mut self.dock {
                    d.reload_trash();
                }
            }
        }
        // Programas desinstalados, atualizados ou que mudaram de pasta
        if self.ticks % 10 == 2 && !self.gaming() && !staged() {
            if let Some(d) = &mut self.dock {
                d.look_over();
            }
        }
        self.refresh();
    }

    fn near_taskbar(&self) -> bool {
        let (mut p, mut r) = (POINT::default(), RECT::default());
        unsafe {
            let _ = GetCursorPos(&mut p);
            sys::taskbar().is_some_and(|h| GetWindowRect(h, &mut r).is_ok())
                // Folga para o painel de ícones e os menus que abrem acima dela
                && p.y >= r.top - (320.0 * self.scale) as i32
                && p.x >= sys::screen().0 / 2
        }
    }

    /// O que precisa ser conferido de tempos em tempos.
    fn fast(&mut self) {
        if self.popup.as_ref().is_some_and(|p| p.0.abandoned()) {
            self.close_popup();
        }
        self.replace_start();
        self.refocus();
        let gaming = self.gaming();
        if let Some(d) = self.dock.as_mut().filter(|_| !gaming && !staged()) {
            let mut p = POINT::default();
            let over = unsafe {
                let _ = GetCursorPos(&mut p);
                WindowFromPoint(p) == d.s.hwnd
            };
            d.peek(p.x, p.y);
            d.check(over);
        }
        self.pulse();
    }

    fn who(&self, id: isize) -> Who {
        let is = |s: Option<&Surface>| s.is_some_and(|s| s.hwnd.0 as isize == id);
        if is(self.popup.as_ref().map(|p| &p.0.s)) {
            Who::Popup
        } else if is(self.menu.as_ref().map(|m| &m.s)) {
            Who::Menu
        } else if is(self.switcher.as_ref().map(|w| &w.s)) {
            Who::Switch
        } else if is(self.dock.as_ref().map(|d| &d.s)) {
            Who::Dock
        } else if is(self.bar.as_ref().map(|b| &b.s)) {
            Who::Bar
        } else if is(self.corner.as_ref().map(|c| &c.s)) {
            Who::Corner
        } else {
            Who::Nobody
        }
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Move(id, x, y) => self.mouse(id, Some((x, y))),
            Event::Leave(id) => self.mouse(id, None),
            Event::Down(id, x, y) => self.down(self.who(id), x, y),
            Event::Up(id, x, y) => self.up(self.who(id), x, y),
            Event::Right(id, x, y) => self.right(self.who(id), x, y),
            Event::Middle(id, x, y) => {
                if self.who(id) == Who::Dock {
                    if let Some(at) = self.dock.as_ref().and_then(|d| d.at(x as f32, y as f32)) {
                        self.launch(at);
                    }
                }
            }
            Event::Wheel(id, by) => self.wheel(self.who(id), by),
            Event::Char(c) => {
                if let Some((p, _)) = &mut self.popup {
                    p.typed(c);
                } else if let Some(m) = self.menu.as_mut().filter(|m| m.open) {
                    m.typed(c);
                }
            }
            Event::Key(k) => {
                if let Some((p, _)) = &mut self.popup {
                    let r = p.key(k);
                    self.reply(r);
                } else if let Some(m) = self.menu.as_mut().filter(|m| m.open) {
                    let act = m.key(k);
                    self.act(act);
                }
            }
            Event::Away(id) => {
                let (who, ours) = (self.who(id), focused());
                if who == Who::Popup {
                    self.close_popup();
                    self.popup_away = Some(Instant::now());
                }
                // Passar de um menu do Prism para outro não conta como sair
                if matches!(who, Who::Popup | Who::Menu) && !ours {
                    self.close_menu();
                }
            }
            Event::Shut(id) => match self.who(id) {
                Who::Popup => drop(self.close_popup()),
                Who::Menu => self.close_menu(),
                _ => {}
            },
            Event::Menu => {
                config::diary(&format!("pediram o menu; aberto={}", self.menu_open()));
                self.close_popup();
                self.toggle_menu();
            }
            Event::Tab(g) => self.tab(g),
            Event::OldStart => {
                config::diary("o Iniciar do Windows pode ter aberto");
                (self.swap, self.closing) = (Some(Instant::now()), false);
                self.replace_start();
                self.pulse();
            }
            Event::Folder(h, what) => {
                if let Some(f) = &mut self.folders {
                    f.change(HWND(h as _), what);
                    self.pulse();
                }
            }
            Event::Carry(n) => self.carried(n),
            Event::Action(ext::EDIT) => self.edit(true),
            Event::Action(_) => {}
            Event::Fast => self.fast(),
            Event::Slow => self.slow(),
            Event::Windows => self.refresh(),
            Event::Paint(id) => match self.who(id) {
                Who::Popup => self.popup.as_mut().unwrap().0.dirty = true,
                Who::Menu => self.menu.as_mut().unwrap().dirty = true,
                Who::Dock => self.dirty(),
                Who::Bar => self.bar.as_mut().unwrap().dirty = true,
                Who::Corner => self.corner.as_mut().unwrap().dirty = true,
                Who::Switch => self.switcher.as_mut().unwrap().dirty = true,
                Who::Nobody => {}
            },
            // Um jogo que troca a resolução da tela passa por aqui: arruma tudo de uma vez quando ele sair
            Event::Place if self.cover == Cover::Game => self.stale = true,
            Event::Place => {
                if let Some(b) = &mut self.bar {
                    b.place();
                }
                if let Some(d) = &mut self.dock {
                    d.place();
                }
                if let Some(c) = &mut self.corner {
                    c.place();
                }
            }
            Event::Rebuild => {
                self.refresh();
                if self.cover == Cover::Game {
                    self.stale = true;
                } else {
                    self.rebuild();
                }
            }
            Event::Reload => self.reload(),
            Event::Quit => self.quit = true,
        }
    }

    // ---------- mouse ----------

    fn mouse(&mut self, id: isize, at: Option<(i32, i32)>) {
        let point = at.map(|(x, y)| (x as f32, y as f32));
        match self.who(id) {
            Who::Popup => self.popup.as_mut().unwrap().0.moved(point),
            Who::Switch => {
                if let Some(w) = &mut self.switcher {
                    match point {
                        Some((x, y)) => w.hover(x, y, false),
                        None => w.hover(-1.0, -1.0, true),
                    };
                }
            }
            Who::Menu => {
                self.menu.as_mut().unwrap().moved(point);
                if let Some((x, y)) = at {
                    self.drag_from_menu(x, y);
                }
            }
            Who::Corner => self.corner.as_mut().unwrap().hover(at),
            Who::Bar => self.bar.as_mut().unwrap().hover(point.map(|p| p.0)),
            Who::Dock => {
                let d = self.dock.as_mut().unwrap();
                match point {
                    // Com um menu aberto o Dock fica quieto, para não crescer por trás dele
                    Some((x, y)) if self.popup.is_none() => d.moved(x, y),
                    Some(_) => {}
                    None => d.left(),
                }
            }
            Who::Nobody => {}
        }
    }

    fn down(&mut self, who: Who, x: i32, y: i32) {
        self.pressed = Who::Nobody;
        // Com um menu de botão direito aberto, o clique em outra peça só o fecha
        if who != Who::Popup && (self.popup.is_some() || recent(self.popup_away, 200)) {
            self.popup_away = None;
            self.close_popup();
            return;
        }
        self.pressed = who;
        match who {
            Who::Dock => self.dock.as_mut().unwrap().press(x as f32, y as f32),
            Who::Menu => self.menu.as_mut().unwrap().press(x as f32, y as f32),
            Who::Switch => {
                let w = self.switcher.as_mut().unwrap();
                if w.hover(x as f32, y as f32, true) {
                    if w.on_cross() {
                        w.shut();
                        self.pulse();
                    } else {
                        self.tab(Go::Done);
                    }
                }
            }
            _ => {}
        }
    }

    fn up(&mut self, who: Who, x: i32, y: i32) {
        // Só vale o clique que começou e terminou na mesma peça
        if std::mem::replace(&mut self.pressed, Who::Nobody) != who {
            if let Some(d) = &mut self.dock {
                d.cancel();
            }
            return;
        }
        match who {
            Who::Popup => {
                let r = self.popup.as_mut().unwrap().0.click(x as f32, y as f32);
                self.reply(r);
            }
            Who::Dock => match self.dock.as_mut().unwrap().release() {
                Release::Click(at) => self.dock_click(at),
                Release::Moved => self.save_pins(),
                Release::Remove(at) | Release::Thrown(at) => {
                    self.dock.as_mut().unwrap().set_pinned(at, false);
                    self.save_pins();
                }
                Release::None => {}
            },
            Who::Menu => {
                let m = self.menu.as_mut().unwrap();
                let at = m.s.x + x;
                let act = m.release(x as f32, y as f32);
                if let (Some((_, pin)), Some(d)) = (self.guest.take(), &mut self.dock) {
                    d.welcome(&[pin], at);
                    self.save_pins();
                }
                self.act(act);
            }
            Who::Corner if self.corner.as_ref().unwrap().has(x, y) => self.toggle_desktop(),
            Who::Bar => self.bar_click(x as f32),
            _ => {}
        }
    }

    fn right(&mut self, who: Who, x: i32, y: i32) {
        match who {
            Who::Dock => match self.dock.as_ref().unwrap().at(x as f32, y as f32) {
                Some(at) => self.icon_menu(at),
                None => self.prism_menu(),
            },
            Who::Bar | Who::Corner => self.prism_menu(),
            Who::Menu => {
                if let Some(Hit::App(t)) = self.menu.as_ref().unwrap().at(x as f32, y as f32) {
                    let mut l = List::default();
                    l.add(1, "\u{E8A7}", "Abrir");
                    l.item(2, "\u{E718}", "Fixar no menu", self.menu.as_ref().unwrap().pinned(&t), true);
                    l.item(3, "\u{E840}", "Fixar no Dock", false, self.dock.is_some());
                    self.open_popup(About::Program(t), l, None);
                }
            }
            Who::Popup | Who::Switch | Who::Nobody => {}
        }
    }

    fn wheel(&mut self, who: Who, by: i32) {
        if let (Who::Menu, Some(m)) = (who, &mut self.menu) {
            return m.wheel(by);
        }
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        let over = |b: &Bar| p.y < b.s.y + b.s.out.h && b.at(p.x as f32).is_some_and(|s| s.0 == Spot::Volume);
        if self.bar.as_ref().is_some_and(over) {
            self.volume.step(by.signum() * 2);
            self.show_volume();
        }
    }

    // ---------- Alt+Tab ----------

    fn tab(&mut self, g: Go) {
        if self.switcher.as_ref().is_some_and(|w| !w.open) && matches!(g, Go::Next | Go::Back) {
            self.close_popup();
            self.close_menu();
            let fg = unsafe { GetForegroundWindow() };
            let hidden = |h: HWND| unsafe { IsIconic(h).as_bool() };
            let mut wins: Vec<Win> = self.watcher.list().into_iter().map(|(h, o)| Win { hwnd: h, id: o.id, launch: o.launch, title: apps::title_of(h), hidden: hidden(h) }).collect();
            // As minimizadas vão para o fim, como no Windows
            wins.sort_by_key(|w| w.hidden);
            let first = wins.first().is_some_and(|w| w.hwnd == fg) as usize;
            let at = if g == Go::Next { first } else { wins.len().saturating_sub(1) };
            self.switcher.as_mut().unwrap().show(wins, at);
            return self.pulse();
        }
        let Some(w) = self.switcher.as_mut().filter(|w| w.open) else { return };
        match g {
            Go::Next => w.go(1),
            Go::Back => w.go(-1),
            Go::Key(k) => match VIRTUAL_KEY(k) {
                VK_LEFT => w.go(-1),
                VK_RIGHT => w.go(1),
                VK_UP => w.row(false),
                VK_DOWN => w.row(true),
                VK_RETURN => self.tab(Go::Done),
                VK_DELETE => {
                    w.shut();
                    self.pulse();
                }
                _ => w.close(),
            },
            Go::Done => {
                let to = w.choice();
                w.close();
                if let Some(h) = to {
                    apps::focus(h);
                }
            }
        }
    }

    // ---------- menu Iniciar ----------

    fn close_menu(&mut self) {
        if let Some(m) = self.menu.as_mut().filter(|m| m.open) {
            m.close();
            self.menu_away = Some(Instant::now());
        }
    }

    fn toggle_menu(&mut self) {
        // O Dock que se esconde não reserva lugar na tela: o menu precisa saber onde ele começa
        let floor = self.dock.as_ref().filter(|_| self.cfg.on.autohide).map(|d| d.top());
        if let Some(m) = &mut self.menu {
            m.toggle(floor);
        }
        self.pulse();
    }

    /// Ctrl+Esc, ou a tecla Windows com um programa de administrador na frente, abrem o Iniciar antigo
    /// sem passar pela escuta. O nosso entra no lugar, assim que as teclas forem soltas: com o Ctrl ainda
    /// apertado, o atalho interno viraria outro.
    fn replace_start(&mut self) {
        let Some(since) = self.swap else { return };
        let ready = self.menu.as_ref().is_some_and(|m| !m.open) && !testing() && !recent(self.swapped, 1000);
        if !ready || since.elapsed() > Duration::from_secs(3) {
            self.swap = None;
            return;
        }
        let held = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
        let open = sys::old_start_open();
        if !open && !self.closing && since.elapsed() > Duration::from_millis(600) {
            // Era só a Pesquisa do Windows
            self.swap = None;
            return;
        }
        if held || open == self.closing {
            return; // confere de novo na próxima batida do relógio rápido
        }
        if open {
            // Primeiro ele fecha: com os dois abertos, o foco ficaria com o antigo
            config::diary("fechando o Iniciar do Windows");
            self.closing = true;
            sys::press(&[VK_ESCAPE]);
            return;
        }
        config::diary("abrindo o nosso no lugar");
        self.swap = None;
        self.swapped = Some(Instant::now());
        // Se foi a tecla Windows, a escuta caiu: o Windows a desliga, sem avisar, quando acha que demorou
        winkey::stop(self.host);
        self.listen();
        winkey::summon();
    }

    /// Com um jogo na frente ninguém escuta o teclado. Logo depois de uma troca espera um pouco: o pedido de
    /// abrir o menu ainda está a caminho.
    fn hush(&self) {
        if !recent(self.swapped, 1000) {
            winkey::stop(self.host);
        }
    }

    /// Mostra a área de trabalho ou traz as janelas de volta, com o foco em quem estava com ele.
    fn toggle_desktop(&mut self) {
        let fg = unsafe { GetForegroundWindow() };
        let away = matches!(apps::class_of(fg).as_str(), "Progman" | "WorkerW");
        sys::toggle_desktop();
        if away {
            self.returning = self.working.take().map(|h| (h, Instant::now()));
        } else {
            (self.working, self.returning) = ((!fg.is_invalid()).then_some(fg), None);
        }
        self.pulse();
    }

    /// O Windows traz as janelas de volta, mas às vezes não põe nenhuma em uso.
    fn refocus(&mut self) {
        let Some((h, since)) = self.returning else { return };
        let fg = unsafe { GetForegroundWindow() };
        let nobody = fg.is_invalid() || matches!(apps::class_of(fg).as_str(), "Progman" | "WorkerW");
        let back = unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() };
        // Espera um pouco para o Windows terminar; se ele mesmo já escolheu uma janela, vale a dele
        if since.elapsed() > Duration::from_millis(250) && nobody && back {
            apps::focus(h);
            self.returning = None;
        } else if since.elapsed() > Duration::from_secs(2) || (!nobody && back) {
            self.returning = None;
        }
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::None => {}
            Act::Close => self.close_menu(),
            Act::Open(t) => {
                apps::open(&t);
                self.close_menu();
            }
            Act::Foot(Hit::Power) => {
                let mut l = List::default();
                l.add(1, "\u{E72E}", "Bloquear a tela");
                l.add(2, "\u{E7E8}", "Desligar ou reiniciar…");
                self.open_popup(About::Power, l, None);
            }
            Act::Foot(h) => {
                match h {
                    Hit::Files => apps::open("shell:MyComputerFolder"),
                    Hit::Pictures => apps::open("shell:My Pictures"),
                    Hit::Settings => apps::open("ms-settings:"),
                    _ => {}
                }
                self.close_menu();
                // Por último: ela precisa ficar com o foco
                if h == Hit::Tray {
                    self.show_tray();
                }
            }
        }
    }

    /// Mostra a barra do Windows por uns segundos, para usar os ícones perto do relógio.
    fn show_tray(&mut self) {
        if staged() {
            return; // teste sem tela: não mexe em nada da pessoa
        }
        if self.cfg.on.hide_taskbar {
            self.tray = 4;
            sys::show_taskbar(true);
        }
        // Com o foco nela, a barra automática sobe
        if let Some(h) = sys::taskbar() {
            unsafe {
                let _ = SetForegroundWindow(h);
            }
        }
    }

    fn show_volume(&mut self) {
        let volume = self.volume.get();
        if let Some(b) = &mut self.bar {
            b.set(Info { volume, ..b.info.clone() });
        }
    }

    // ---------- Dock e barra ----------

    fn save_pins(&mut self) {
        if let Some(d) = &self.dock {
            self.cfg.pins = Some(d.pins());
            self.cfg.save();
        }
    }

    fn launch(&mut self, at: usize) {
        let Some(d) = &mut self.dock else { return };
        let Some(item) = d.items.get(at).filter(|i| !i.pin.launch.is_empty()) else { return };
        apps::open(&item.pin.launch);
        if item.kind == Kind::App {
            d.bounce(at);
        }
        self.close_menu();
    }

    fn dock_click(&mut self, at: usize) {
        let Some((d, item)) = self.dock.as_ref().and_then(|d| Some((d, d.items.get(at)?))) else { return };
        match item.kind {
            Kind::Add => return self.add_menu(at),
            Kind::Done => return self.edit(false),
            // Editando, o clique num ícone mostra o que dá para mudar nele
            Kind::App | Kind::Line if d.editing => return self.icon_menu(at),
            Kind::Line => return,
            Kind::Trash | Kind::Start if d.editing => return,
            _ => {}
        }
        if item.kind == Kind::Start {
            return if self.menu.is_none() {
                sys::press(&[VK_LWIN]);
            } else if !recent(self.menu_away, 250) {
                self.toggle_menu();
            };
        }
        let Some(&top) = item.windows.first() else { return self.launch(at) };
        if staged() {
            return; // teste sem tela: não mexe em nada da pessoa
        }
        let fg = unsafe { GetForegroundWindow() };
        // Logo depois de minimizar, o Windows ainda responde que ela é a janela em uso
        if !item.windows.contains(&fg) || unsafe { IsIconic(fg).as_bool() } {
            apps::focus(top);
        } else if item.windows.len() > 1 {
            // A última da fila: cliques seguidos passam por todas
            apps::focus(*item.windows.last().unwrap());
        } else {
            unsafe {
                let _ = ShowWindowAsync(fg, SW_MINIMIZE);
            }
        }
    }

    fn bar_click(&mut self, x: f32) {
        match self.bar.as_ref().and_then(|b| b.at(x)).map(|s| s.0) {
            Some(Spot::Menu) => self.prism_menu(),
            Some(Spot::App) => {
                let id = self.front.as_ref().map(|f| f.1.clone());
                if let Some(at) = self.dock.as_ref().and_then(|d| d.items.iter().position(|i| Some(&i.pin.id) == id.as_ref())) {
                    self.icon_menu(at);
                }
            }
            Some(Spot::Tray) => self.show_tray(),
            Some(Spot::Net) => apps::open("ms-availablenetworks:"),
            Some(Spot::Volume) => {
                self.volume.toggle_mute();
                self.show_volume();
            }
            Some(Spot::Battery) => apps::open("ms-settings:batterysaver"),
            Some(Spot::Clock) => drop(sys::press(&[VK_LWIN, VIRTUAL_KEY(b'A' as u16)])),
            None => {}
        }
    }

    // ---------- menus de botão direito ----------

    /// Abre um menu; sem `at`, ele nasce no ponteiro.
    fn open_popup(&mut self, about: About, list: List, at: Option<Anchor>) {
        self.close_popup();
        if let Some(d) = &mut self.dock {
            d.left();
            d.hold = !matches!(about, About::Program(_) | About::Power);
        }
        let at = at.unwrap_or_else(|| {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            Anchor { x: p.x, y: p.y, up: p.y > sys::screen().1 / 2, center: false }
        });
        match Popup::open(class(), self.scale, &self.cfg, list, at, &self.text) {
            Ok(p) => {
                self.popup = Some((p, about));
                self.popup_away = None;
                self.pulse();
            }
            Err(e) => config::note(&format!("Menu de botão direito não abriu: {e}")),
        }
    }

    fn close_popup(&mut self) -> Option<About> {
        let (p, about) = self.popup.take()?;
        p.close();
        if let Some(d) = &mut self.dock {
            d.hold = false;
            d.dirty = true;
        }
        Some(about)
    }

    fn reply(&mut self, r: Reply) {
        match r {
            Reply::None => {}
            Reply::Close => drop(self.close_popup()),
            Reply::Text(t) => {
                if let Some(About::Rename(app)) = self.close_popup() {
                    self.rename(&app, &t);
                }
            }
            Reply::Pick(id) => match self.close_popup() {
                Some(About::Prism) => self.prism_pick(id),
                Some(About::Icon(app, windows)) => self.icon_pick(&app, &windows, id),
                Some(About::Add) => self.add_pick(id),
                Some(About::Rename(app)) => {
                    // "Voltar ao nome original"
                    self.rename(&app, "");
                }
                Some(About::Program(t)) => match id {
                    1 => self.act(Act::Open(t)),
                    3 => {
                        if let Some(d) = &mut self.dock {
                            d.add(apps::pin_of_app(&t), None);
                            self.save_pins();
                        }
                    }
                    _ => {
                        if let Some(m) = &mut self.menu {
                            m.pin(&t);
                        }
                    }
                },
                Some(About::Power) => {
                    self.close_menu();
                    if id == 1 { lock() } else { shutdown_window() }
                }
                None => {}
            },
        }
    }

    fn icon_menu(&mut self, at: usize) {
        let Some((d, item)) = self.dock.as_ref().and_then(|d| Some((d, d.items.get(at)?))) else { return };
        let mut l = List::default();
        match item.kind {
            Kind::Start | Kind::Add | Kind::Done => return self.prism_menu(),
            Kind::Trash => {
                l.add(1, "\u{E838}", "Abrir");
                l.item(2, "\u{E74D}", "Esvaziar a Lixeira…", false, self.trash_full == Some(true));
            }
            Kind::Line => l.add(3, "\u{E74D}", "Remover a divisória"),
            Kind::App => {
                for (n, h) in item.windows.iter().take(20).enumerate() {
                    let front = self.front.as_ref().is_some_and(|f| f.0 == *h);
                    l.item(100 + n, "\u{E737}", &apps::title_of(*h), front, true);
                }
                l.line();
                l.add(1, "\u{E8A7}", if item.windows.is_empty() { "Abrir" } else { "Abrir de novo" });
                l.item(3, "\u{E718}", "Manter no Dock", item.pinned, true);
                if item.pinned {
                    l.line();
                    l.add(5, "\u{E8AC}", "Renomear…");
                    l.add(6, "\u{EB9F}", "Trocar o ícone…");
                    if !item.pin.icon.is_empty() {
                        l.add(7, "\u{E7A7}", "Voltar ao ícone original");
                    }
                }
                if !item.windows.is_empty() {
                    l.line();
                    l.add(4, "\u{E711}", if item.windows.len() > 1 { "Fechar todas as janelas" } else { "Fechar" });
                }
            }
        }
        if !d.editing {
            l.line();
            l.add(8, "\u{E70F}", "Editar o Dock");
        }
        let (x, y) = d.anchor(at);
        let about = About::Icon(item.pin.id.clone(), item.windows.clone());
        self.open_popup(about, l, Some(Anchor { x, y, up: true, center: true }));
    }

    fn icon_pick(&mut self, id: &str, windows: &[HWND], pick: usize) {
        // Com o menu aberto a lista pode ter mudado: procura o mesmo programa de novo
        let Some(at) = self.dock.as_ref().and_then(|d| d.items.iter().position(|i| i.pin.id == id)) else { return };
        match pick {
            1 => self.launch(at),
            // O Windows pergunta antes de apagar
            2 if !staged() => {
                // Noutra linha: a pergunta e a limpeza podem demorar, e o Dock não espera
                std::thread::spawn(|| {
                    apps::with_com(|| unsafe {
                        let _ = SHEmptyRecycleBinW(None, None, 0);
                    })
                });
            }
            3 => {
                let d = self.dock.as_mut().unwrap();
                let on = !d.items[at].pinned;
                d.set_pinned(at, on);
                self.save_pins();
            }
            4 if !staged() => {
                for h in windows {
                    unsafe {
                        let _ = PostMessageW(Some(*h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            5 => {
                let d = self.dock.as_ref().unwrap();
                let (mut l, item) = (List::default(), &d.items[at]);
                l.field("Nome no Dock", &item.name);
                if !item.pin.name.is_empty() {
                    l.line();
                    l.add(1, "\u{E7A7}", "Voltar ao nome original");
                }
                let (x, y) = d.anchor(at);
                self.open_popup(About::Rename(id.into()), l, Some(Anchor { x, y, up: true, center: true }));
            }
            6 => self.asking = Some((apps::pick(Pick::Image), Want::Image(id.into()))),
            7 => {
                self.dock.as_mut().unwrap().customize(id, None, Some(String::new()));
                self.save_pins();
            }
            8 => self.edit(true),
            n => {
                if let Some(h) = n.checked_sub(100).and_then(|n| windows.get(n)) {
                    apps::focus(*h);
                }
            }
        }
    }

    // ---------- edição do Dock ----------

    fn edit(&mut self, on: bool) {
        if let Some(d) = self.dock.as_mut().filter(|d| d.editing != on) {
            d.edit(on);
        }
    }

    fn rename(&mut self, id: &str, name: &str) {
        if let Some(d) = &mut self.dock {
            d.customize(id, Some(name.into()), None);
            self.save_pins();
        }
    }

    /// O "mais" do modo de edição.
    fn add_menu(&mut self, at: usize) {
        let Some((x, y)) = self.dock.as_ref().map(|d| d.anchor(at)) else { return };
        let mut l = List::default();
        l.add(1, "\u{ECAA}", "Programa ou arquivo…");
        l.add(2, "\u{E8B7}", "Pasta…");
        l.add(3, "\u{E784}", "Divisória");
        self.open_popup(About::Add, l, Some(Anchor { x, y, up: true, center: true }));
    }

    fn add_pick(&mut self, pick: usize) {
        match pick {
            1 => self.asking = Some((apps::pick(Pick::File), Want::Pin)),
            2 => self.asking = Some((apps::pick(Pick::Folder), Want::Pin)),
            _ => {
                if let Some(d) = &mut self.dock {
                    d.add_line();
                    self.save_pins();
                }
            }
        }
    }

    /// Algo arrastado do Windows por cima do Dock.
    fn carried(&mut self, n: Notice) {
        let Some(d) = &mut self.dock else { return };
        let Some(c) = drop::carry().filter(|_| n != Notice::Gone) else { return d.visit_over() };
        d.visit(c.pins.first(), c.x, c.into.as_deref());
        if n == Notice::Landed {
            d.welcome(&c.pins, c.x);
            if c.into.is_none() {
                self.save_pins();
            }
        }
    }

    /// Um programa arrastado do menu Iniciar: em cima do Dock ele já aparece no lugar em que ficaria.
    fn drag_from_menu(&mut self, x: i32, y: i32) {
        let Some(m) = &mut self.menu else { return };
        let Some(target) = m.dragging().map(String::from) else { return };
        let Some(d) = &mut self.dock else { return };
        let (x, y) = (m.s.x + x, m.s.y + y);
        if d.covers(x, y) {
            if self.guest.as_ref().is_none_or(|g| g.0 != target) {
                self.guest = Some((target.clone(), apps::pin_of_app(&target)));
            }
            m.send_away(true);
            d.visit(self.guest.as_ref().map(|g| &g.1), x, None);
        } else if self.guest.take().is_some() {
            m.send_away(false);
            d.visit_over();
        }
    }

    /// Menu do próprio Prism: botão direito no quadrado colorido ou no vidro do Dock.
    fn prism_menu(&mut self) {
        let mut l = List::default();
        l.item(1, "\u{E771}", "Abrir o Prism Central", false, central().exists());
        l.add(2, "\u{E7F4}", "Mostrar a área de trabalho");
        l.item(9, "\u{E70F}", "Editar o Dock", false, self.dock.as_ref().is_some_and(|d| !d.editing));
        l.item(3, "\u{E70E}", "Ícones perto do relógio", false, self.cfg.on.hide_taskbar);
        l.line();
        l.add(4, "\u{E713}", "Configurações do Windows");
        l.add(5, "\u{E9D9}", "Gerenciador de Tarefas");
        l.line();
        l.add(6, "\u{E72E}", "Bloquear a tela");
        l.add(7, "\u{E7E8}", "Desligar ou reiniciar…");
        l.line();
        l.add(8, "\u{E711}", "Sair do Prism Shell");
        self.open_popup(About::Prism, l, None);
    }

    fn prism_pick(&mut self, pick: usize) {
        match pick {
            1 => apps::open(&central().to_string_lossy()),
            2 => self.toggle_desktop(),
            3 => self.show_tray(),
            4 => apps::open("ms-settings:"),
            5 => apps::open("taskmgr.exe"),
            6 => lock(),
            7 => shutdown_window(),
            8 => self.quit = true,
            9 => self.edit(true),
            _ => {}
        }
    }

    /// Um quadro. Devolve se algo foi desenhado ou se mexeu.
    fn frame(&mut self, dt: f32) -> bool {
        self.pair();
        let mut drew = false;
        let (gaming, free) = (self.gaming(), self.cover == Cover::Nothing);
        if let Some(b) = self.bar.as_mut().filter(|b| b.dirty && free) {
            b.dirty = false;
            b.draw(&mut self.text, &self.cfg.style());
            drew = true;
        }
        if let Some(m) = self.menu.as_mut().filter(|m| m.open) {
            if m.step(dt) || (m.dirty && !m.waiting()) {
                m.show_frame(&mut self.text);
                drew = true;
            }
        }
        if let Some(w) = self.switcher.as_mut().filter(|w| w.open) {
            if w.step(dt) || (w.dirty && !w.waiting()) {
                w.show_frame(&mut self.text);
                drew = true;
            }
        }
        if let Some((p, _)) = self.popup.as_mut().filter(|p| !p.0.waiting()) {
            if p.step(dt) || p.dirty {
                p.show_frame(&mut self.text);
                drew = true;
            }
        }
        if let Some(d) = self.dock.as_mut().filter(|_| !gaming) {
            if d.step(dt) || d.dirty {
                d.dirty = false;
                d.draw(&mut self.text);
                drop::set_zones(d.zones());
                if let Some(h) = d.spring.take() {
                    apps::reveal(h);
                }
                drew = true;
            }
        }
        if let Some(c) = self.corner.as_mut().filter(|_| free) {
            if c.step(dt) || c.dirty {
                c.dirty = false;
                c.draw(&mut self.text);
                drew = true;
            }
        }
        if let Some(f) = &mut self.folders {
            drew |= f.step(dt);
        }
        drew
    }
}

/// A janela de sempre do Windows, que ainda pede confirmação.
fn shutdown_window() {
    if staged() {
        return;
    }
    unsafe {
        if let Ok(sh) = CoCreateInstance::<_, IShellDispatch>(&windows::Win32::UI::Shell::Shell, None, CLSCTX_ALL) {
            let _ = sh.ShutdownWindows();
        }
    }
}

fn lock() {
    if staged() {
        return;
    }
    unsafe {
        let _ = LockWorkStation();
    }
}

/// O app principal, na mesma pasta deste programa.
fn central() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name("PrismCentral.exe")
}

/// Pede para a cópia já aberta sair e espera, para a barra do Windows voltar antes de ser escondida de novo.
fn close_running() {
    for _ in 0..50 {
        let Ok(h) = (unsafe { FindWindowW(class(), w!("Prism Shell")) }) else { return };
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn main() -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let arg = std::env::args().nth(1);
        // Aberto com permissão de administrador só para isto, e sai
        if arg.as_deref() == Some("--setinha") {
            let on = std::env::args().nth(2).as_deref() == Some("sim");
            return tiles::set_arrows(on, &std::env::args().nth(3).unwrap_or_default());
        }
        if let Ok(exe) = std::env::current_exe() {
            ext::shell_card(exe.to_string_lossy().into_owned()).register();
        }
        if arg.as_deref() == Some("--registrar") {
            return Ok(());
        }
        close_running();
        // Saída de emergência, se o programa tiver sido derrubado com a barra escondida
        if matches!(arg.as_deref(), Some("--restaurar" | "--sair")) {
            let mut c = Config::load();
            let before = c.taskbar_before.take();
            if before.is_some() || arg.as_deref() == Some("--restaurar") {
                sys::force_taskbar(before.unwrap_or(ABS_ALWAYSONTOP));
                c.save();
            }
            folders::undress_all();
            return Ok(());
        }
        std::panic::set_hook(Box::new(|info| {
            sys::restore_taskbar();
            config::note(&format!("O Prism Shell parou: {info}"));
            eprintln!("{info}");
        }));
        CONFIG_CHANGED.set(RegisterWindowMessageW(RELOAD));
        ACTION_ASKED.set(RegisterWindowMessageW(ACTION));
        EXPLORER_BACK.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window),
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class(),
            ..Default::default()
        });
        let mut shell = Shell::new()?;
        #[cfg(debug_assertions)]
        if let (true, Ok(dir)) = (staged(), std::env::var("PRISM_SHELL_FOTO")) {
            shots::take(&mut shell, &dir);
            return Ok(());
        }
        for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND)] {
            SetWinEventHook(a, b, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        run(&mut shell);
        shell.close();
        sys::restore_taskbar();
        if shell.cfg.taskbar_before.take().is_some() {
            // Relê: só a marca da barra muda aqui
            let mut c = Config::load();
            c.taskbar_before = None;
            c.save();
        }
        drop(shell);
        chain::exit()
    }
}

fn run(shell: &mut Shell) {
    let mut msg = MSG::default();
    let mut moving = false;
    let (mut streak, mut busy) = (0u32, false);
    let mut last = Instant::now();
    let mut probe = probe::Probe::new();
    while !shell.quit {
        unsafe {
            // Parado, dorme até algo acontecer
            if !moving {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let start = Instant::now();
        for e in QUEUE.take() {
            shell.handle(e);
        }
        shell.news();
        // O primeiro quadro de uma animação não conta o tempo que passou parado
        let dt = if moving { last.elapsed().as_secs_f32().min(0.05) } else { 0.008 };
        last = Instant::now();
        moving = shell.frame(dt);
        // O vidro se atualizando sozinho dura um quadro só: isso não é movimento
        streak = if moving { streak + 1 } else { 0 };
        if busy != (streak > 3) && (streak > 3 || !moving) {
            busy = streak > 3;
            shell.eye.busy(busy);
        }
        shell.look();
        if let Some(p) = &mut probe {
            p.tick(moving, start, || shell.dock.as_ref().map(|d| d.spots()).unwrap_or_default());
        }
        let waited = chain::waited();
        if moving && !waited {
            // Espera o monitor: um quadro nosso para cada um dele. A entrega em fila já faz isso
            unsafe {
                let _ = DwmFlush();
            }
        }
    }
}
