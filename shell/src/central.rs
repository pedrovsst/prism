//! Prism Central: o app principal. Liga, desliga e configura as extensões.
//! Só ocupa memória com a janela aberta; as extensões seguem sozinhas depois que ela fecha.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use prism_shell::config::{BLUE, folder, hex, write};
use prism_shell::ext::{self, Extension, Kind, Opt};
use prism_shell::eye::{Eye, View};
use prism_shell::glass::{self, Canvas, Icon, Rect, Shape, Style};
use prism_shell::motion::{Feel, Spring};
use prism_shell::surface::{Font, Surface, Text, staged};
use prism_shell::{apps, sys};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("PrismCentral");
const TITLE: &str = "Prism Central";
const W: f32 = 880.0;
const H: f32 = 700.0;
/// Folga em volta do painel, para a sombra
const EDGE: f32 = 16.0;
const SIDE: f32 = 216.0;
/// Onde começam e quanto medem as opções
const LEFT: f32 = SIDE + 24.0;
const WIDE: f32 = W - LEFT - 24.0;
const TABS: f32 = 104.0;
const CARD: f32 = 150.0;
const FLOOR: f32 = H - 20.0;
/// Controle deslizante: comprimento e lugar do valor
const TRACK: f32 = 230.0;
const VALUE: f32 = 58.0;
/// Vidro mais coberto que o das peças do desktop: aqui há texto para ler
const PANEL: Style = Style { tint: [24.0, 24.0, 32.0], cover: 0.70, chroma: 0.14, saturation: 1.4, bend: 1.5, rim: 1.0 };
const GREEN: u32 = 0x30d158;
const FEEL: Feel = Feel { speed: 1.0, damp: 0.82 };

#[derive(Clone, Copy)]
enum Event {
    Move(i32, i32),
    Leave,
    Down(i32, i32),
    Up,
    Wheel(i32),
    Tick,
    Paint,
    Close,
}

thread_local!(static QUEUE: RefCell<Vec<Event>> = const { RefCell::new(vec![]) });

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let e = match msg {
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
            Event::Move(x, y)
        }
        WM_MOUSELEAVE => Event::Leave,
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            Event::Down(x, y)
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            Event::Up
        }
        WM_MOUSEWHEEL => Event::Wheel((wp.0 >> 16) as i16 as i32),
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => Event::Close,
        WM_TIMER => Event::Tick,
        WM_CLOSE => Event::Close,
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            QUEUE.with_borrow_mut(|q| q.push(Event::Paint));
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    };
    QUEUE.with_borrow_mut(|q| q.push(e));
    LRESULT(0)
}

#[derive(Clone, PartialEq, Debug)]
enum Hit {
    Close,
    Minimize,
    Select(usize),
    Power,
    Tab(usize),
    /// Opção e valor novo
    Set(usize, String),
    Slide(usize),
    Press(usize),
    Autostart,
    Folder,
}

struct Entry {
    ext: Extension,
    icon: Option<Icon>,
    on: bool,
    values: Vec<String>,
    /// Segundos em que ainda vale o que a pessoa pediu, enquanto o programa abre ou fecha
    wait: u32,
}

/// Uma opção no cartão: altura em que começa, tamanho e o lugar de cada botão de uma lista.
struct Line {
    opt: usize,
    y: f32,
    h: f32,
    chips: Vec<Rect>,
}

struct Central {
    s: Surface,
    text: Text,
    k: f32,
    list: Vec<Entry>,
    at: usize,
    tab: usize,
    autostart: bool,
    hits: Vec<(Hit, Rect)>,
    hover: Option<Hit>,
    drag: Option<(POINT, i32, i32)>,
    /// Controle deslizante na mão, e quando o último valor foi gravado
    slide: Option<(usize, Instant)>,
    scroll: f32,
    glide: Spring,
    /// Entrada da aba: 0 começando, 1 no lugar
    enter: Spring,
    /// Chaves e realces em movimento
    moves: HashMap<String, Spring>,
    eye: Eye,
    view: Option<View>,
    /// O painel de vidro sem o conteúdo
    glass: Vec<u32>,
    stale: bool,
    ticks: u32,
    dirty: bool,
    quit: bool,
}

/// Extensões que a pessoa deixou ligadas, para abrir junto com o Windows.
fn enabled() -> Vec<String> {
    let text = std::fs::read_to_string(folder().join("central.txt")).unwrap_or_default();
    text.lines().filter_map(|l| l.strip_prefix("ligada=")).map(String::from).collect()
}

fn save_enabled(ids: &[String]) {
    write(&folder().join("central.txt"), &ids.iter().map(|i| format!("ligada={i}\n")).collect::<String>());
}

/// Garante a ficha das duas extensões que vêm com o Prism.
fn register_own() {
    let here = std::env::current_exe().unwrap_or_default();
    let shell = here.with_file_name("PrismShell.exe");
    if shell.exists() {
        ext::shell_card(shell.to_string_lossy().into_owned()).register();
    }
    // A ilha: na mesma pasta ou onde ela mesma disse ao Windows que está
    let known = sys::run_value(w!("Prism")).map(|c| c.trim_matches('"').to_string());
    let island = Some(here.with_file_name("Prism.exe").to_string_lossy().into_owned()).into_iter().chain(known);
    if let Some(p) = island.into_iter().find(|p| std::path::Path::new(p).exists()) {
        ext::island_card(p).register();
    }
}

/// Lugar de cada opção de uma aba, contado do alto do cartão. `width` mede um texto.
fn lay(options: &[Opt], tab: usize, width: impl Fn(&str) -> f32) -> (Vec<Line>, f32) {
    let mut y = 6.0;
    let mut out = vec![];
    for (i, o) in options.iter().enumerate().filter(|(_, o)| o.section == tab) {
        let label = width(&o.label) + 16.0;
        let sizes: Vec<f32> = match &o.kind {
            Kind::List(items) => items.iter().map(|t| width(&t.1) + 24.0).collect(),
            Kind::Color(all) => all.iter().map(|c| if c.is_empty() { width("Do tema") + 24.0 } else { 26.0 }).collect(),
            _ => vec![],
        };
        let all = sizes.iter().map(|w| w + 6.0).sum::<f32>() - 6.0;
        let (mut chips, mut h) = (vec![], 44.0);
        if !sizes.is_empty() {
            if label + 20.0 + all <= WIDE - 16.0 {
                // Cabe ao lado do nome
                let mut x = WIDE - 16.0 - all;
                for w in sizes {
                    chips.push(Rect { x, y: 8.0, w, h: 28.0 });
                    x += w + 6.0;
                }
            } else {
                let (mut x, mut top) = (16.0, 36.0);
                for w in sizes {
                    if x + w > WIDE - 16.0 {
                        (x, top) = (16.0, top + 34.0);
                    }
                    chips.push(Rect { x, y: top, w, h: 28.0 });
                    x += w + 6.0;
                }
                h = top + 38.0;
            }
        }
        out.push(Line { opt: i, y, h, chips });
        y += h;
    }
    (out, y + 6.0)
}

/// Valor de um controle deslizante na posição `x` da trilha, de 0 a 1.
fn value_at(min: i32, max: i32, x: f32) -> i32 {
    min + ((max - min) as f32 * x.clamp(0.0, 1.0)).round() as i32
}

impl Central {
    fn new() -> windows::core::Result<Self> {
        let k = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let mut s = Surface::with(CLASS, TITLE, WS_EX_APPWINDOW)?;
        let (w, h) = (((W + EDGE * 2.0) * k) as i32, ((H + EDGE * 2.0) * k) as i32);
        let (sw, sh) = sys::screen();
        s.place((sw - w) / 2, ((sh - h) / 2).max(0), w, h);
        let list = ext::all()
            .into_iter()
            .map(|e| Entry { icon: apps::icon_of(&e.program, (52.0 * k / 2.0) as i32 * 2), on: e.running(), values: e.values(), ext: e, wait: 0 })
            .collect();
        Ok(Central {
            s,
            text: Text::new(k),
            k,
            list,
            at: 0,
            tab: 0,
            autostart: sys::autostart(),
            hits: vec![],
            hover: None,
            drag: None,
            slide: None,
            scroll: 0.0,
            glide: Spring::at(0.0),
            enter: Spring::at(1.0),
            moves: HashMap::new(),
            eye: Eye::new(),
            view: None,
            glass: vec![],
            stale: true,
            ticks: 0,
            dirty: true,
            quit: false,
        })
    }

    fn at(&self, x: i32, y: i32) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.1.has(x as f32, y as f32)).map(|h| h.0.clone())
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Paint => self.dirty = true,
            Event::Close => self.quit = true,
            Event::Up => {
                self.drag = None;
                if let Some((i, _)) = self.slide.take() {
                    self.save(i);
                }
            }
            Event::Leave => {
                self.dirty |= self.hover.take().is_some();
            }
            Event::Move(x, y) => {
                if let Some((from, wx, wy)) = self.drag {
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    let (w, h) = (self.s.out.w, self.s.out.h);
                    // A janela anda já; o vidro alcança em seguida, sem segurar o movimento
                    self.s.place(wx + p.x - from.x, wy + p.y - from.y, w, h);
                    self.s.settle();
                    return;
                }
                if self.slide.is_some() {
                    return self.slid(x as f32);
                }
                let h = self.at(x, y);
                self.dirty |= h != self.hover;
                self.hover = h;
            }
            Event::Down(x, y) => match self.at(x, y) {
                Some(Hit::Slide(i)) => {
                    self.slide = Some((i, Instant::now()));
                    self.slid(x as f32);
                }
                Some(h) => self.click(h),
                None => {
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    self.drag = Some((p, self.s.x, self.s.y));
                }
            },
            Event::Wheel(by) => {
                let max = (self.lines().1 - (FLOOR - CARD)).max(0.0);
                self.scroll = (self.scroll - by as f32 / 120.0 * 70.0).clamp(0.0, max);
                self.dirty = true;
            }
            Event::Tick => {
                self.ticks += 1;
                if self.ticks % 4 == 0 && self.slide.is_none() {
                    self.sync();
                }
            }
        }
    }

    /// Opções da aba atual e a altura do cartão.
    fn lines(&self) -> (Vec<Line>, f32) {
        let Some(e) = self.list.get(self.at) else { return (vec![], 0.0) };
        lay(&e.ext.options, self.tab, |s| self.text.width(Font::Normal, s) / self.k)
    }

    /// Leva o controle até o ponteiro.
    fn slid(&mut self, x: f32) {
        let Some((i, last)) = self.slide else { return };
        let Some(e) = self.list.get_mut(self.at) else { return };
        let Kind::Range(min, max, _) = e.ext.options[i].kind else { return };
        let start = LEFT + WIDE - 16.0 - VALUE - TRACK;
        let v = value_at(min, max, (x / self.k - EDGE - start) / TRACK).to_string();
        if e.values[i] != v {
            e.values[i] = v;
            self.dirty = true;
            // Vale na hora, mas sem gravar o arquivo a cada ponto
            if last.elapsed().as_millis() >= 45 {
                self.slide = Some((i, Instant::now()));
                self.save(i);
            }
        }
    }

    fn save(&self, i: usize) {
        if let Some(e) = self.list.get(self.at) {
            e.ext.set(&e.ext.options[i].key, &e.values[i]);
        }
    }

    /// Confere o que mudou por fora: um tema que trouxe os ajustes dele, uma extensão fechada por ela mesma.
    fn sync(&mut self) {
        for e in &mut self.list {
            let (on, values) = (e.ext.running(), e.ext.values());
            if e.wait > 0 && on != e.on {
                e.wait -= 1;
            } else {
                e.wait = 0;
                self.dirty |= on != e.on;
                e.on = on;
            }
            self.dirty |= values != e.values;
            e.values = values;
        }
    }

    fn turn(&mut self, tab: usize) {
        (self.tab, self.scroll, self.glide) = (tab, 0.0, Spring::at(0.0));
        self.enter = Spring::from(0.0, 1.0);
    }

    fn click(&mut self, h: Hit) {
        self.dirty = true;
        match h {
            Hit::Close => self.quit = true,
            Hit::Minimize => unsafe {
                let _ = ShowWindow(self.s.hwnd, SW_MINIMIZE);
            },
            Hit::Select(i) => {
                self.at = i;
                self.turn(0);
            }
            Hit::Tab(i) => self.turn(i),
            Hit::Power => {
                let Some(e) = self.list.get_mut(self.at) else { return };
                e.on = !e.on;
                e.wait = 16;
                if e.on { e.ext.start() } else { e.ext.stop() }
                let (id, on) = (e.ext.id.clone(), e.on);
                // Parte do que está rodando, para a primeira escolha não desligar as outras
                let mut ids = enabled();
                ids.extend(self.list.iter().filter(|e| e.on).map(|e| e.ext.id.clone()));
                ids.retain(|i| *i != id);
                if on {
                    ids.push(id);
                }
                ids.sort();
                ids.dedup();
                save_enabled(&ids);
            }
            Hit::Set(i, v) => {
                let Some(e) = self.list.get_mut(self.at) else { return };
                e.values[i] = v;
                self.save(i);
            }
            Hit::Press(i) => {
                let Some(e) = self.list.get(self.at) else { return };
                e.ext.ask(&e.ext.options[i].default);
            }
            Hit::Slide(_) => {}
            Hit::Autostart => {
                if !self.autostart {
                    let mut ids = enabled();
                    ids.extend(self.list.iter().filter(|e| e.on).map(|e| e.ext.id.clone()));
                    ids.sort();
                    ids.dedup();
                    save_enabled(&ids);
                }
                sys::set_autostart(!self.autostart);
                self.autostart = sys::autostart();
            }
            Hit::Folder => apps::open(&ext::cards().to_string_lossy()),
        }
    }

    /// Recebe a imagem do fundo e pede a do lugar novo, se a janela andou.
    fn news(&mut self) {
        for (_, back) in self.eye.news() {
            if self.s.accept(back) {
                (self.stale, self.dirty) = (true, true);
            }
        }
        let small = unsafe { IsIconic(self.s.hwnd).as_bool() };
        let want = if small { None } else { self.s.view(0..self.s.out.h, 5) };
        if want != self.view {
            match &want {
                Some(v) => self.eye.watch(v.clone()),
                None => self.eye.forget(self.s.hwnd.0 as isize),
            }
            self.view = want;
        }
    }

    /// Um valor animado, criado já no alvo na primeira vez.
    fn go(&mut self, key: String, to: f32) -> f32 {
        let s = self.moves.entry(key).or_insert(Spring::at(to));
        s.to = to;
        s.x
    }

    fn step(&mut self, dt: f32) -> bool {
        self.glide.to = self.scroll;
        let mut moving = self.glide.step(dt, 22.0, FEEL.calm());
        moving |= self.enter.step(dt, 20.0, FEEL.calm());
        for s in self.moves.values_mut() {
            moving |= s.step(dt, 26.0, FEEL);
        }
        moving
    }

    fn draw(&mut self) {
        let k = self.k;
        let mut hits = vec![];
        let hover = self.hover.clone();
        let (lines, total) = self.lines();
        // Alvos das animações, antes de emprestar o quadro para desenhar
        let on = self.list.get(self.at).is_some_and(|e| e.on);
        let power = self.go("ligada".into(), on as i32 as f32);
        let auto = self.go("inicio".into(), self.autostart as i32 as f32);
        let select = self.go("extensao".into(), self.at as f32);
        let values: Vec<f32> = lines
            .iter()
            .map(|l| {
                let e = &self.list[self.at];
                let (o, v) = (&e.ext.options[l.opt], &e.values[l.opt]);
                let to = match &o.kind {
                    Kind::Toggle => (v == "sim") as i32 as f32,
                    Kind::Range(min, max, _) => (v.parse::<i32>().unwrap_or(*min) - min) as f32 / (max - min) as f32,
                    Kind::List(items) => items.iter().position(|i| i.0 == *v).map_or(-1.0, |p| p as f32),
                    _ => 0.0,
                };
                let key = format!("{}.{}", e.ext.id, o.key);
                // O controle na mão segue o ponteiro sem atraso
                if matches!(o.kind, Kind::Range(..)) && self.slide.is_some() { to } else { self.go(key, to) }
            })
            .collect();
        let (enter, glide) = (self.enter.x.clamp(0.0, 1.0), self.glide.x);

        let r = |x: f32, y: f32, w: f32, h: f32| Rect { x: (EDGE + x) * k, y: (EDGE + y) * k, w: w * k, h: h * k };
        let mut c = self.s.out.canvas();
        let t = &mut self.text;
        if self.stale || self.glass.len() != c.px.len() {
            self.stale = false;
            c.px.fill(0);
            glass::pane(&mut c, &self.s.back, &PANEL, &Shape { r: r(0.0, 0.0, W, H), radius: 20.0 * k, bezel: 20.0 * k, scale: k, shadow: 0.34 });
            // Coluna da esquerda, um pouco mais escura
            glass::fill(&mut c, r(8.0, 8.0, SIDE - 8.0, H - 16.0), 14.0 * k, 0x000000, 0.20);
            self.glass.clear();
            self.glass.extend_from_slice(c.px);
        } else {
            c.px.copy_from_slice(&self.glass);
        }
        let wide_of: Vec<f32> = self.list.get(self.at).map_or(vec![], |e| e.ext.sections.iter().map(|s| t.width(Font::Normal, s) / k + 30.0).collect());
        let mut write = |c: &mut Canvas, f: Font, s: &str, x: f32, cy: f32, max: f32, rgb: u32, a: f32| {
            t.draw(c, f, s, (EDGE + x) * k, (EDGE + cy) * k, max * k, rgb, a);
        };
        // Minimizar e fechar no lugar e com a cara dos do Windows
        for (hit, sign, x, over) in [(Hit::Minimize, "\u{E921}", W - 96.0, (0xffffff, 0.14)), (Hit::Close, "\u{E8BB}", W - 52.0, (0xe81123, 1.0))] {
            let b = r(x, 7.0, 44.0, 28.0);
            if hover.as_ref() == Some(&hit) {
                glass::fill(&mut c, b, 8.0 * k, over.0, over.1);
            }
            write(&mut c, Font::Chrome, sign, x + 17.0, 21.0, 14.0, 0xffffff, 0.95);
            hits.push((hit, b));
        }

        // Coluna das extensões
        write(&mut c, Font::Bold, "Extensões", 26.0, 34.0, 160.0, 0xffffff, 0.55);
        if !self.list.is_empty() {
            glass::fill(&mut c, r(16.0, 50.0 + select * 48.0, SIDE - 24.0, 44.0), 11.0 * k, BLUE, 0.85);
        }
        for (i, e) in self.list.iter().enumerate() {
            let y = 50.0 + i as f32 * 48.0;
            let b = r(16.0, y, SIDE - 24.0, 44.0);
            let hit = Hit::Select(i);
            if i != self.at && hover.as_ref() == Some(&hit) {
                glass::fill(&mut c, b, 11.0 * k, 0xffffff, 0.09);
            }
            if let Some(ic) = &e.icon {
                ic.draw(&mut c, b.x + 9.0 * k, b.y + 8.0 * k, 28.0 * k, 1.0);
            }
            write(&mut c, Font::Normal, &e.ext.name, 60.0, y + 22.0, SIDE - 92.0, 0xffffff, 1.0);
            let dot = r(SIDE - 28.0, y + 18.5, 7.0, 7.0);
            glass::fill(&mut c, dot, 3.5 * k, if e.on { GREEN } else { 0xffffff }, if e.on { 1.0 } else { 0.25 });
            hits.push((hit, b));
        }
        let b = r(16.0, H - 92.0, SIDE - 24.0, 34.0);
        if hover == Some(Hit::Folder) {
            glass::fill(&mut c, b, 9.0 * k, 0xffffff, 0.09);
        }
        write(&mut c, Font::Symbol, "\u{E8B7}", 26.0, H - 75.0, 20.0, 0xffffff, 0.8);
        write(&mut c, Font::Normal, "Pasta de extensões", 50.0, H - 75.0, 140.0, 0xffffff, 0.85);
        hits.push((Hit::Folder, b));
        write(&mut c, Font::Normal, "Abrir com o Windows", 26.0, H - 36.0, 130.0, 0xffffff, 0.85);
        switch(&mut c, r(SIDE - 54.0, H - 46.0, 34.0, 20.0), auto, k);
        hits.push((Hit::Autostart, r(16.0, H - 53.0, SIDE - 24.0, 34.0)));

        let Some(e) = self.list.get(self.at) else {
            write(&mut c, Font::Title, "Nenhuma extensão ainda", LEFT, 60.0, WIDE, 0xffffff, 1.0);
            self.hits = hits;
            return self.s.present();
        };
        if let Some(ic) = &e.icon {
            ic.draw(&mut c, (EDGE + LEFT) * k, (EDGE + 32.0) * k, 52.0 * k, 1.0);
        }
        write(&mut c, Font::Title, &e.ext.name, LEFT + 66.0, 47.0, WIDE - 130.0, 0xffffff, 1.0);
        write(&mut c, Font::Normal, &e.ext.about, LEFT + 66.0, 71.0, WIDE - 126.0, 0xffffff, 0.62);
        switch(&mut c, r(W - 24.0 - 44.0, 48.0, 44.0, 26.0), power, k);
        hits.push((Hit::Power, r(W - 24.0 - 52.0, 40.0, 60.0, 42.0)));

        // Abas
        let mut x = LEFT;
        for (i, (name, w)) in e.ext.sections.iter().zip(&wide_of).enumerate() {
            let b = r(x, TABS, *w, 32.0);
            let hit = Hit::Tab(i);
            if i == self.tab {
                glass::fill(&mut c, b, 16.0 * k, 0xffffff, 0.20);
            } else if hover.as_ref() == Some(&hit) {
                glass::fill(&mut c, b, 16.0 * k, 0xffffff, 0.08);
            }
            write(&mut c, if i == self.tab { Font::Bold } else { Font::Normal }, name, x + 15.0, TABS + 16.0, w - 20.0, 0xffffff, if i == self.tab { 1.0 } else { 0.75 });
            hits.push((hit, b));
            x += w + 6.0;
        }
        let top = if e.ext.sections.is_empty() { TABS + 8.0 } else { CARD };
        if e.ext.options.is_empty() {
            glass::fill(&mut c, r(LEFT, top, WIDE, 52.0), 13.0 * k, 0xffffff, 0.07);
            write(&mut c, Font::Normal, "As opções desta extensão ficam dentro dela.", LEFT + 16.0, top + 26.0, WIDE - 32.0, 0xffffff, 0.75);
            self.hits = hits;
            return self.s.present();
        }

        // Cartão com as opções. O que passa da altura rola por baixo do corte
        let view = total.min(FLOOR - top);
        glass::fill(&mut c, r(LEFT, top, WIDE, view), 13.0 * k, 0xffffff, 0.07);
        let (first, last) = (EDGE + top, EDGE + top + view);
        c.clip = Some(((first * k) as i32, (last * k) as i32));
        let base = top - glide + (1.0 - enter) * 14.0;
        for (n, (line, now)) in lines.iter().zip(&values).enumerate() {
            let (o, v) = (&e.ext.options[line.opt], &e.values[line.opt]);
            let y = base + line.y;
            if y + line.h < top || y > top + view {
                continue;
            }
            let row = r(LEFT, y, WIDE, line.h);
            // Só a parte à vista recebe cliques
            let cut = |b: Rect| {
                let (a, z) = (b.y.max(first * k), (b.y + b.h).min(last * k));
                Rect { y: a, h: (z - a).max(0.0), ..b }
            };
            if n > 0 {
                glass::fill(&mut c, r(LEFT + 16.0, y, WIDE - 32.0, 1.0), 0.0, 0xffffff, 0.09 * enter);
            }
            let two = line.h > 50.0;
            let mid = y + if two { 20.0 } else { line.h / 2.0 };
            let free = line.chips.first().filter(|_| !two).map_or(WIDE - 90.0, |b| b.x - 24.0);
            write(&mut c, Font::Normal, &o.label, LEFT + 16.0, mid, free, 0xffffff, 0.95 * enter);
            match &o.kind {
                Kind::Toggle => {
                    switch(&mut c, r(LEFT + WIDE - 50.0, y + line.h / 2.0 - 10.0, 34.0, 20.0), *now, k);
                    hits.push((Hit::Set(line.opt, if v == "sim" { "nao" } else { "sim" }.into()), cut(row)));
                }
                Kind::Button => {
                    let hit = Hit::Press(line.opt);
                    if hover.as_ref() == Some(&hit) {
                        glass::fill(&mut c, r(LEFT + 6.0, y + 4.0, WIDE - 12.0, line.h - 8.0), 9.0 * k, 0xffffff, 0.10);
                    }
                    write(&mut c, Font::Symbol, "\u{E76C}", LEFT + WIDE - 32.0, mid, 20.0, 0xffffff, 0.8 * enter);
                    hits.push((hit, cut(row)));
                }
                Kind::Range(min, max, unit) => {
                    let x = LEFT + WIDE - 16.0 - VALUE - TRACK;
                    let b = r(x, mid - 2.5, TRACK, 5.0);
                    glass::fill(&mut c, b, 2.5 * k, 0xffffff, 0.20);
                    glass::fill(&mut c, Rect { w: b.w * now.clamp(0.0, 1.0), ..b }, 2.5 * k, BLUE, 1.0);
                    let grip = if hover == Some(Hit::Slide(line.opt)) || self.slide.is_some_and(|s| s.0 == line.opt) { 9.0 } else { 7.5 } * k;
                    let cx = b.x + b.w * now.clamp(0.0, 1.0);
                    glass::fill(&mut c, Rect { x: cx - grip, y: b.y + b.h / 2.0 - grip, w: grip * 2.0, h: grip * 2.0 }, grip, 0xffffff, 1.0);
                    let shown = value_at(*min, *max, *now);
                    write(&mut c, Font::Normal, &format!("{shown}{unit}"), LEFT + WIDE - 16.0 - VALUE + 14.0, mid, VALUE - 10.0, 0xffffff, 0.75 * enter);
                    hits.push((Hit::Slide(line.opt), cut(r(x - 12.0, y, TRACK + 24.0, line.h))));
                }
                Kind::List(items) => {
                    // O realce desliza de um botão para o outro
                    if *now >= 0.0 && !line.chips.is_empty() {
                        let (a, f) = ((now.floor() as usize).min(line.chips.len() - 1), now.fract());
                        let (p, q) = (line.chips[a], line.chips[(a + 1).min(line.chips.len() - 1)]);
                        // De uma linha para outra não há caminho reto: vai direto
                        let f = if p.y == q.y { f } else { f.round() };
                        let mix = |u: f32, v: f32| u + (v - u) * f;
                        glass::fill(&mut c, r(LEFT + mix(p.x, q.x), y + mix(p.y, q.y), mix(p.w, q.w), p.h), 14.0 * k, BLUE, enter);
                    }
                    for ((value, name), b) in items.iter().zip(&line.chips) {
                        let hit = Hit::Set(line.opt, value.clone());
                        let b2 = r(LEFT + b.x, y + b.y, b.w, b.h);
                        if value != v {
                            glass::fill(&mut c, b2, 14.0 * k, 0xffffff, if hover.as_ref() == Some(&hit) { 0.20 } else { 0.10 } * enter);
                        }
                        write(&mut c, Font::Normal, name, LEFT + b.x + 12.0, y + b.y + 14.0, b.w - 20.0, 0xffffff, enter);
                        hits.push((hit, cut(b2)));
                    }
                }
                Kind::Color(all) => {
                    for (color, b) in all.iter().zip(&line.chips) {
                        let hit = Hit::Set(line.opt, color.clone());
                        let b2 = r(LEFT + b.x, y + b.y, b.w, b.h);
                        let chosen = color.eq_ignore_ascii_case(v);
                        match hex(color) {
                            Some(rgb) => {
                                let (cx, cy) = (b2.x + b2.w / 2.0, b2.y + b2.h / 2.0);
                                let circle = |r: f32| Rect { x: cx - r * k, y: cy - r * k, w: r * 2.0 * k, h: r * 2.0 * k };
                                if chosen {
                                    glass::fill(&mut c, circle(13.0), 13.0 * k, 0xffffff, enter);
                                    glass::fill(&mut c, circle(11.2), 11.2 * k, 0x20202a, enter);
                                } else if hover.as_ref() == Some(&hit) {
                                    glass::fill(&mut c, circle(12.0), 12.0 * k, 0xffffff, 0.30);
                                }
                                glass::fill(&mut c, circle(9.5), 9.5 * k, rgb, enter);
                            }
                            None => {
                                let (rgb, a) = if chosen { (BLUE, 1.0) } else { (0xffffff, if hover.as_ref() == Some(&hit) { 0.20 } else { 0.10 }) };
                                glass::fill(&mut c, b2, 14.0 * k, rgb, a * enter);
                                write(&mut c, Font::Normal, "Do tema", LEFT + b.x + 12.0, y + b.y + 14.0, b.w - 20.0, 0xffffff, enter);
                            }
                        }
                        hits.push((hit, cut(b2)));
                    }
                }
            }
        }
        c.clip = None;
        if total > view + 1.0 {
            let bar = (view * view / total).max(30.0);
            glass::fill(&mut c, r(W - 18.0, top + (view - bar) * glide / (total - view), 4.0, bar), 2.0 * k, 0xffffff, 0.28);
        }
        self.hits = hits;
        self.s.present();
    }
}

/// Chave de liga e desliga; `on` vai de 0 a 1 enquanto ela se move.
fn switch(c: &mut Canvas, r: Rect, on: f32, k: f32) {
    let a = on.clamp(0.0, 1.0);
    glass::fill(c, r, r.h / 2.0, 0xffffff, 0.22 * (1.0 - a));
    glass::fill(c, r, r.h / 2.0, GREEN, a);
    let d = r.h - 4.0 * k;
    let x = r.x + 2.0 * k + (r.w - d - 4.0 * k) * on.clamp(-0.06, 1.06);
    glass::fill(c, Rect { x, y: r.y + 2.0 * k, w: d, h: d }, d / 2.0, 0xffffff, 1.0);
}

fn main() -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        register_own();
        if std::env::args().any(|a| a == "--iniciar") {
            let ids = enabled();
            for e in ext::all().iter().filter(|e| ids.contains(&e.id)) {
                e.start();
            }
            // Os pedidos saem por outra linha de execução: espera antes de sair
            std::thread::sleep(std::time::Duration::from_secs(4));
            return Ok(());
        }
        // Depois de trocar os programas por versões novas: fecha e abre as extensões ligadas
        if std::env::args().any(|a| a == "--reabrir") {
            if let Ok(h) = FindWindowW(CLASS, None) {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let ids = enabled();
            let all: Vec<Extension> = ext::all().into_iter().filter(|e| ids.contains(&e.id)).collect();
            all.iter().for_each(|e| e.stop());
            for _ in 0..100 {
                if !all.iter().any(|e| e.running()) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            all.iter().for_each(|e| e.start());
            std::thread::sleep(std::time::Duration::from_secs(4));
            return Ok(());
        }
        if !staged() {
            if let Ok(h) = FindWindowW(CLASS, None) {
                apps::focus(h);
                return Ok(());
            }
        }
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window),
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(GetModuleHandleW(None)?.into()), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        });
        let mut app = Central::new()?;
        app.s.back.radius = 5;
        let h = app.s.out.h;
        app.s.capture(0..h);
        app.draw();
        #[cfg(debug_assertions)]
        if let Ok(dir) = std::env::var("PRISM_CENTRAL_FOTO") {
            shots(&mut app, &dir);
            return Ok(());
        }
        let _ = ShowWindow(app.s.hwnd, SW_SHOW);
        let _ = SetForegroundWindow(app.s.hwnd);
        SetTimer(Some(app.s.hwnd), 1, 120, None);
        run(&mut app);
        drop(app);
        prism_shell::chain::exit()
    }
}

fn run(app: &mut Central) {
    let mut msg = MSG::default();
    let (mut moving, mut last) = (false, Instant::now());
    while !app.quit {
        unsafe {
            if !moving {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    return;
                }
                DispatchMessageW(&msg);
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                DispatchMessageW(&msg);
            }
        }
        for e in QUEUE.take() {
            app.handle(e);
        }
        app.news();
        let dt = if moving { last.elapsed().as_secs_f32().min(0.05) } else { 0.008 };
        last = Instant::now();
        moving = app.step(dt) | std::mem::take(&mut app.dirty);
        if moving {
            app.draw();
            // Um quadro nosso para cada um do monitor; a entrega em fila já espera por ele
            if !prism_shell::chain::waited() {
                unsafe {
                    let _ = DwmFlush();
                }
            }
        }
    }
}

/// Só nos testes: passa por todas as telas sem mostrar nada, e confere se tudo cabe.
#[cfg(debug_assertions)]
fn shots(app: &mut Central, dir: &str) {
    assert!(staged(), "as fotos precisam de PRISM_SHELL_FUNDO");
    let settle = |app: &mut Central| {
        for _ in 0..600 {
            app.draw();
            if !app.step(0.01) {
                return;
            }
        }
        panic!("a animação não termina");
    };
    for at in 0..app.list.len() {
        app.click(Hit::Select(at));
        for tab in 0..app.list[at].ext.sections.len().max(1) {
            app.click(Hit::Tab(tab));
            settle(app);
            app.s.photo(&format!("{dir}/central-{at}-{tab}.bmp"));
            let (lines, total) = app.lines();
            for l in &lines {
                assert!(l.chips.iter().all(|b| b.x >= 0.0 && b.x + b.w <= WIDE - 15.0), "passou da largura: {}", app.list[at].ext.options[l.opt].label);
            }
            println!("{} / aba {tab}: {} opções, {total} de altura (cabem {})", app.list[at].ext.name, lines.len(), FLOOR - CARD);
        }
    }
    // Usa cada opção pela tela, como uma pessoa
    let Some(at) = app.list.iter().position(|e| e.ext.id == "shell") else { return };
    app.click(Hit::Select(at));
    for tab in 0..app.list[at].ext.sections.len() {
        app.click(Hit::Tab(tab));
        settle(app);
        let hits: Vec<(Hit, Rect)> = app.hits.iter().filter(|h| matches!(h.0, Hit::Set(..) | Hit::Slide(_))).cloned().collect();
        assert!(!hits.is_empty());
        for (hit, r) in hits {
            let (x, y) = ((r.x + r.w * 0.7) as i32, (r.y + r.h / 2.0) as i32);
            let opt = match &hit {
                Hit::Set(o, _) | Hit::Slide(o) => *o,
                _ => unreachable!(),
            };
            app.handle(Event::Down(x, y));
            app.handle(Event::Up);
            let e = &app.list[at];
            assert_eq!(e.ext.values()[opt], e.values[opt], "{} não foi gravada", e.ext.options[opt].key);
            if let Hit::Set(_, v) = &hit {
                assert_eq!(e.values[opt], *v, "{}", e.ext.options[opt].key);
            }
        }
        settle(app);
        app.s.photo(&format!("{dir}/central-usada-{tab}.bmp"));
    }
    let t = Instant::now();
    (0..60).for_each(|_| app.draw());
    println!("um quadro: {:.2} ms", t.elapsed().as_secs_f32() * 1000.0 / 60.0);
    app.stale = true;
    println!("tudo certo");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opcoes_cabem_no_cartao() {
        let e = ext::shell_card("x".into());
        for tab in 0..e.sections.len() {
            let (lines, _) = lay(&e.options, tab, |s| s.chars().count() as f32 * 7.4);
            assert!(!lines.is_empty());
            for p in lines.windows(2) {
                assert!(p[0].y + p[0].h <= p[1].y + 0.01, "linhas por cima uma da outra");
            }
            for l in &lines {
                for b in &l.chips {
                    assert!(b.x >= 16.0 && b.x + b.w <= WIDE - 15.9 && b.y + b.h <= l.h, "{}", e.options[l.opt].label);
                }
            }
        }
    }

    #[test]
    fn controle_vai_de_ponta_a_ponta() {
        assert_eq!((value_at(28, 84, -1.0), value_at(28, 84, 0.0), value_at(28, 84, 0.5), value_at(28, 84, 9.0)), (28, 28, 56, 84));
    }
}
