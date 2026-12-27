//! O menu Iniciar: busca, fixados e todos os programas, num painel de vidro acima do Dock.
use crate::apps::{self, Job, Loader};
use crate::config::{Config, folder, write};
use crate::glass::{self, Icon, Rect, Shape, Style};
use crate::motion::{Feel, Spring};
use crate::surface::{Font, Surface, Text};
use crate::sys::screen;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: &str = "Prism Shell Menu";
/// Folga em volta do painel, para a sombra
const EDGE: f32 = 16.0;
const CELL_W: f32 = 104.0;
const CELL_H: f32 = 108.0;
const ICON: f32 = 48.0;
const TOP: f32 = 76.0;
const FOOT: f32 = 58.0;
const PAD: f32 = 28.0;
/// Quanto esperar pela primeira imagem do fundo antes de abrir sem ela
pub const FIRST: Duration = Duration::from_millis(90);
/// Ícones guardados com o menu fechado. Cada um ocupa uns 20 KB
const KEEP: usize = 240;
/// Na cascata, atraso de um ícone para o seguinte e duração de cada um, em segundos
const CASCADE: (f32, f32) = (0.011, 0.24);

/// Medidas do painel, conforme o tamanho escolhido.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Size {
    cols: usize,
    w: f32,
    h: f32,
}

impl Size {
    fn new(choice: i32) -> Self {
        let (cols, h) = [(5, 500.0), (6, 600.0), (8, 720.0)][choice.clamp(0, 2) as usize];
        Size { cols, w: cols as f32 * CELL_W + PAD * 2.0, h }
    }

    /// Altura da grade à vista
    fn view(&self) -> f32 {
        self.h - TOP - FOOT
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct App {
    pub name: String,
    pub target: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    App(String),
    Files,
    Pictures,
    Settings,
    Tray,
    Power,
}

/// O que fazer depois de uma tecla ou clique.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    None,
    Close,
    Open(String),
    Foot(Hit),
}

enum Piece {
    Label(&'static str, f32),
    Cell(usize, f32, f32),
}

/// Um programa que a pessoa segurou.
struct Hold {
    hit: Hit,
    from: (f32, f32),
    at: (f32, f32),
    moving: bool,
    /// Está em cima do Dock, que mostra o ícone no lugar dele
    away: bool,
    /// Fixados antes de começar
    before: Vec<String>,
}

pub struct Launcher {
    pub s: Surface,
    k: f32,
    apps: Vec<App>,
    pins: Vec<String>,
    query: String,
    scroll: f32,
    /// Rolagem mostrada, que persegue a pedida
    glide: Spring,
    /// Programa marcado pela busca ou pelas setas
    picked: Option<usize>,
    hover: Option<Hit>,
    hits: Vec<(Hit, Rect)>,
    hold: Option<Hold>,
    /// Fixados deslizando para o lugar novo
    slips: HashMap<String, (Spring, Spring)>,
    icons: HashMap<String, (Option<Icon>, Spring)>,
    asked: HashSet<String>,
    loader: Loader,
    list: Option<Receiver<Vec<App>>>,
    /// Última leitura dos programas instalados
    read_at: Option<Instant>,
    user: String,
    pub open: bool,
    size: Size,
    style: Style,
    accent: u32,
    feel: Feel,
    entry: i32,
    cascade: bool,
    blur: i32,
    /// 0 fechado, 1 aberto
    grow: Spring,
    /// Tempo desde que abriu, para a cascata
    age: f32,
    /// Acabou de abrir e espera a primeira imagem do fundo, que vem de outra linha
    born: Option<Instant>,
    /// O painel de vidro sem o conteúdo: só é refeito quando o fundo muda
    glass: Vec<u32>,
    stale: bool,
    /// O painel com o conteúdo, reaproveitado enquanto ele entra em cena
    page: Vec<u32>,
    pub dirty: bool,
    /// Janela que estava em uso, para devolver o foco
    prev: HWND,
}

/// Sem acento e em minúsculas, para a busca não depender disso.
pub fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' | 'ë' => 'e',
            'í' | 'î' | 'ì' | 'ï' => 'i',
            'ó' | 'ô' | 'õ' | 'ò' | 'ö' => 'o',
            'ú' | 'û' | 'ù' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Quanto um nome combina com a busca; menor é melhor. `None` não combina.
pub fn score(name: &str, query: &str) -> Option<u32> {
    let (n, q) = (plain(name), plain(query.trim()));
    if q.is_empty() {
        return None;
    }
    let words: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if n.starts_with(&q) {
        Some(0)
    } else if words.iter().any(|w| w.starts_with(&q)) {
        Some(1)
    } else if q.len() > 1 && initials.starts_with(&q) {
        Some(2)
    } else {
        n.contains(&q).then_some(3)
    }
}

/// Programas que combinam com a busca, do melhor para o pior. Entre iguais, o nome mais curto é o mais
/// provável: "conf" quer dizer Configurações, não Configuração do Sistema.
fn rank(apps: &[App], query: &str) -> Vec<usize> {
    let mut v: Vec<(u32, usize, usize)> =
        apps.iter().enumerate().filter_map(|(i, a)| Some((score(&a.name, query)?, a.name.chars().count(), i))).collect();
    v.sort();
    v.into_iter().map(|x| x.2).collect()
}

/// Divide um nome em até duas linhas, sem partir palavras. O que sobrar na segunda vira reticências ao desenhar.
fn wrap(name: &str, fits: impl Fn(&str) -> bool) -> (String, Option<String>) {
    if fits(name) {
        return (name.into(), None);
    }
    let cut = name.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i).take_while(|i| fits(&name[..*i])).last();
    match cut {
        Some(i) => (name[..i].into(), Some(name[i + 1..].trim_start().into())),
        None => (name.into(), None),
    }
}

/// Atalhos que só atrapalham: desinstaladores e manuais.
fn useful(name: &str) -> bool {
    let n = plain(name);
    !["uninstall", "desinstalar", "readme", "release notes", "leia-me"].iter().any(|b| n.contains(b))
}

fn pins_file() -> std::path::PathBuf {
    folder().join("menu.txt")
}

impl Launcher {
    pub fn new(class: windows::core::PCWSTR, k: f32, cfg: &Config) -> windows::core::Result<Self> {
        let s = Surface::with(class, TITLE, WS_EX_TOOLWINDOW | WS_EX_TOPMOST)?;
        let pins = std::fs::read_to_string(pins_file()).unwrap_or_default();
        let mut l = Launcher {
            s,
            k,
            apps: vec![],
            pins: pins.lines().filter_map(|l| l.strip_prefix("fixo=")).map(String::from).collect(),
            query: String::new(),
            scroll: 0.0,
            glide: Spring::at(0.0),
            picked: None,
            hover: None,
            hits: vec![],
            hold: None,
            slips: HashMap::new(),
            icons: HashMap::new(),
            asked: HashSet::new(),
            loader: Loader::new(),
            list: None,
            read_at: None,
            user: std::env::var("USERNAME").unwrap_or_default(),
            open: false,
            size: Size::new(cfg.n.menu_size),
            style: glass::panel(&cfg.style()),
            accent: cfg.accent,
            feel: cfg.feel(),
            entry: cfg.n.entry,
            cascade: cfg.on.cascade,
            blur: cfg.glass.blur,
            grow: Spring::at(0.0),
            age: 0.0,
            born: None,
            glass: vec![],
            stale: true,
            page: vec![],
            dirty: true,
            prev: HWND::default(),
        };
        l.reload();
        Ok(l)
    }

    /// Usa opções novas, mesmo aberto.
    pub fn apply(&mut self, cfg: &Config) {
        (self.style, self.accent, self.feel) = (glass::panel(&cfg.style()), cfg.accent, cfg.feel());
        (self.entry, self.cascade, self.blur) = (cfg.n.entry, cfg.on.cascade, cfg.glass.blur);
        (self.stale, self.dirty) = (true, true);
        let size = Size::new(cfg.n.menu_size);
        if size != self.size {
            self.size = size;
            if self.open {
                self.close();
            }
        }
    }

    /// Lê de novo os programas instalados, sem travar. Logo depois de uma leitura não vale repetir.
    fn reload(&mut self) {
        if self.list.is_some() || self.read_at.is_some_and(|t| t.elapsed().as_secs() < 20) {
            return;
        }
        self.read_at = Some(Instant::now());
        let (tx, rx) = channel();
        self.list = Some(rx);
        std::thread::spawn(move || {
            let mut v: Vec<App> = apps::with_com(apps::installed).into_iter().filter(|a| useful(&a.name)).collect();
            v.sort_by_key(|a| plain(&a.name));
            v.dedup_by(|a, b| a.target == b.target || a.name == b.name);
            let _ = tx.send(v);
        });
    }

    /// Recebe o que as outras linhas terminaram: a lista de programas e os ícones.
    pub fn tend(&mut self) {
        if let Some(v) = self.list.as_ref().and_then(|l| l.try_recv().ok()) {
            self.receive(v);
        }
        for l in self.loader.take() {
            // Chegou com o menu fechado: já aparece pronto
            let fade = if self.open { Spring::from(0.0, 1.0) } else { Spring::at(1.0) };
            self.icons.insert(l.key, (l.icon, fade));
            self.dirty = true;
        }
    }

    fn receive(&mut self, v: Vec<App>) {
        self.list = None;
        let first = self.apps.is_empty();
        self.dirty |= v != self.apps;
        self.apps = v;
        if first {
            // O que aparece ao abrir já fica pronto antes da primeira vez
            let view: Vec<String> = self.cells().iter().take(self.size.cols * 6).map(|c| self.apps[c.0].target.clone()).collect();
            view.into_iter().for_each(|t| self.ask(t));
        }
    }

    fn ask(&mut self, target: String) {
        if self.asked.insert(target.clone()) {
            let px = (ICON * self.k / 2.0).round() as i32 * 2;
            self.loader.ask(Job { key: target.clone(), target, image: String::new(), size: px, rest: px, named: false });
        }
    }

    /// Abre ou fecha. `floor` é até onde ele pode descer na tela, se for menos que a área livre.
    pub fn toggle(&mut self, floor: Option<i32>) {
        if self.open { self.close() } else { self.show(floor) }
    }

    fn show(&mut self, floor: Option<i32>) {
        let k = self.k;
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe {
            if !crate::surface::staged() {
                let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            }
            self.prev = GetForegroundWindow();
        }
        let free = if r.bottom > 0 { r.bottom } else { screen().1 };
        let bottom = floor.map_or(free, |f| f.min(free));
        let (w, h) = (((self.size.w + EDGE * 2.0) * k) as i32, ((self.size.h + EDGE * 2.0) * k) as i32);
        self.s.place((screen().0 - w) / 2, (bottom - h + (4.0 * k) as i32).max(0), w, h);
        self.query.clear();
        (self.scroll, self.glide, self.age) = (0.0, Spring::at(0.0), 0.0);
        self.grow = if self.entry == 3 { Spring::at(1.0) } else { Spring::from(0.0, 1.0) };
        (self.picked, self.hover) = (None, None);
        (self.open, self.stale, self.dirty) = (true, true, true);
        self.s.back.radius = self.blur;
        // A foto do fundo leva uns 16 ms: se der, ela vem de outra linha, sem travar o que estiver se mexendo
        self.born = self.s.view(0..1, self.blur).map(|_| Instant::now());
        if self.born.is_none() {
            self.capture();
        }
        self.s.out.px().fill(0);
        self.s.present();
        self.s.show(true);
        if !crate::testing() {
            unsafe {
                let _ = SetForegroundWindow(self.s.hwnd);
            }
        }
        self.reload();
    }

    pub fn close(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.cancel();
        // Fechado por um clique em outra janela, o foco já é dela
        unsafe {
            if GetForegroundWindow() == self.s.hwnd {
                let _ = SetForegroundWindow(self.prev);
            }
        }
        self.s.show(false);
        // As imagens do tamanho do painel não precisam ficar na memória com ele fechado
        self.s.release();
        (self.glass, self.page) = (vec![], vec![]);
        if self.icons.len() > KEEP {
            self.icons.clear();
            self.asked.clear();
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.s.hwnd
    }

    pub fn capture(&mut self) -> bool {
        let h = self.s.out.h;
        let changed = self.open && self.s.capture(0..h);
        self.stale |= changed;
        changed
    }

    /// Chegou uma imagem nova do que está atrás.
    pub fn accept(&mut self, back: glass::Backdrop) {
        if self.open && self.s.accept(back) {
            (self.stale, self.dirty) = (true, true);
            self.born = None;
        }
    }

    fn found(&self) -> Vec<usize> {
        rank(&self.apps, &self.query)
    }

    /// Peças da grade, com a posição sem rolagem, e a altura total.
    fn pieces(&self) -> (Vec<Piece>, f32) {
        let cols = self.size.cols;
        let mut out = vec![];
        let mut y = 0.0;
        let mut group = |label: &'static str, ids: Vec<usize>| {
            if ids.is_empty() {
                return;
            }
            out.push(Piece::Label(label, y));
            y += 30.0;
            for (n, i) in ids.iter().enumerate() {
                out.push(Piece::Cell(*i, (n % cols) as f32 * CELL_W, y + (n / cols) as f32 * CELL_H));
            }
            y += ids.len().div_ceil(cols) as f32 * CELL_H + 10.0;
        };
        if self.query.trim().is_empty() {
            let pins = self.pins.iter().filter_map(|p| self.apps.iter().position(|a| a.target.eq_ignore_ascii_case(p))).collect();
            group("Fixados", pins);
            group("Todos os aplicativos", (0..self.apps.len()).collect());
        } else {
            group("Resultados", self.found());
        }
        (out, y)
    }

    fn cells(&self) -> Vec<(usize, f32, f32)> {
        self.pieces().0.into_iter().filter_map(|p| if let Piece::Cell(i, x, y) = p { Some((i, x, y)) } else { None }).collect()
    }

    pub fn wheel(&mut self, by: i32) {
        let max = (self.pieces().1 - self.size.view()).max(0.0);
        self.scroll = (self.scroll - by as f32 / 120.0 * CELL_H).clamp(0.0, max);
        self.dirty = true;
    }

    pub fn typed(&mut self, c: char) {
        match c {
            '\u{8}' => {
                self.query.pop();
            }
            // Ctrl+Backspace apaga tudo
            '\u{7f}' => self.query.clear(),
            c if !c.is_control() && self.query.chars().count() < 60 => self.query.push(c),
            _ => return,
        }
        (self.scroll, self.glide) = (0.0, Spring::at(0.0));
        self.picked = (!self.query.trim().is_empty()).then_some(0);
        self.dirty = true;
    }

    pub fn key(&mut self, vk: u16) -> Act {
        self.dirty = true;
        let cells = self.cells();
        match VIRTUAL_KEY(vk) {
            VK_ESCAPE if self.dragging().is_some() => self.cancel(),
            VK_ESCAPE if !self.query.is_empty() => {
                self.query.clear();
                (self.scroll, self.picked) = (0.0, None);
            }
            VK_ESCAPE => return Act::Close,
            VK_RETURN => return self.picked.and_then(|p| cells.get(p)).map_or(Act::None, |c| Act::Open(self.apps[c.0].target.clone())),
            k @ (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) if !cells.is_empty() => {
                let to = walk(&cells, self.picked, k);
                self.picked = Some(to);
                let y = cells[to].2;
                self.scroll = self.scroll.clamp((y + CELL_H - self.size.view() + 8.0).max(0.0), (y - 34.0).max(0.0));
            }
            _ => {}
        }
        Act::None
    }

    pub fn at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().find(|h| h.1.has(x, y)).map(|h| h.0.clone())
    }

    pub fn moved(&mut self, at: Option<(f32, f32)>) {
        if let (Some(h), Some(p)) = (&mut self.hold, at) {
            h.at = p;
            h.moving |= matches!(h.hit, Hit::App(_)) && (p.0 - h.from.0).hypot(p.1 - h.from.1) > 7.0 * self.k;
            if h.moving {
                (self.hover, self.dirty) = (None, true);
                return self.arrange();
            }
        }
        let h = at.and_then(|(x, y)| self.at(x, y));
        self.dirty |= h != self.hover;
        self.hover = h;
    }

    pub fn press(&mut self, x: f32, y: f32) {
        self.hold = self.at(x, y).map(|hit| Hold { hit, from: (x, y), at: (x, y), moving: false, away: false, before: self.pins.clone() });
    }

    /// Soltou: um clique faz algo; um arrasto só fica com a arrumação nova.
    pub fn release(&mut self, x: f32, y: f32) -> Act {
        self.dirty = true;
        let Some(h) = self.hold.take() else { return Act::None };
        if h.moving {
            if self.pins != h.before {
                self.save_pins();
            }
            return Act::None;
        }
        match self.at(x, y) {
            Some(now) if now == h.hit => match now {
                Hit::App(t) => Act::Open(t),
                foot => Act::Foot(foot),
            },
            _ => Act::None,
        }
    }

    /// Programa que está sendo arrastado.
    pub fn dragging(&self) -> Option<&str> {
        match self.hold.as_ref()? {
            Hold { hit: Hit::App(t), moving: true, .. } => Some(t),
            _ => None,
        }
    }

    /// O ícone na mão entrou no Dock, ou saiu dele.
    pub fn send_away(&mut self, on: bool) {
        if let Some(h) = self.hold.as_mut().filter(|h| h.away != on) {
            h.away = on;
            self.dirty = true;
            self.arrange();
        }
    }

    /// Desiste do arrasto e volta a como estava.
    fn cancel(&mut self) {
        if let Some(h) = self.hold.take() {
            (self.pins, self.dirty) = (h.before, true);
        }
        self.slips.clear();
    }

    /// Fixados que existem, na ordem, com a posição de cada um na grade.
    fn pin_cells(&self) -> Vec<(String, f32, f32)> {
        let cols = self.size.cols;
        let there = self.pins.iter().filter(|p| self.apps.iter().any(|a| a.target.eq_ignore_ascii_case(p)));
        there.enumerate().map(|(n, p)| (p.clone(), (n % cols) as f32 * CELL_W, 30.0 + (n / cols) as f32 * CELL_H)).collect()
    }

    /// Com um programa na mão por cima dos fixados, eles abrem espaço; fora dali, tudo volta.
    fn arrange(&mut self) {
        let Some(target) = self.dragging().map(String::from) else { return };
        let h = self.hold.as_ref().unwrap();
        let (x, y) = (h.at.0 / self.k - EDGE - PAD, h.at.1 / self.k - EDGE - TOP + self.glide.x);
        let seen = h.at.1 / self.k - EDGE;
        let cells = self.pin_cells();
        let others = cells.iter().filter(|c| !c.0.eq_ignore_ascii_case(&target)).count();
        let rows = (others + 1).div_ceil(self.size.cols) as f32;
        let inside = !h.away && self.query.trim().is_empty() && (TOP..self.size.h - FOOT).contains(&seen);
        let inside = inside && (0.0..self.size.cols as f32 * CELL_W).contains(&x) && (0.0..30.0 + rows * CELL_H).contains(&y);
        let mut pins = h.before.clone();
        if inside {
            let cell = ((y - 30.0).max(0.0) / CELL_H) as usize * self.size.cols + (x / CELL_W) as usize;
            pins.retain(|p| !p.eq_ignore_ascii_case(&target));
            // O lugar é entre os que aparecem; um fixado de programa que já não existe não conta
            let there: Vec<usize> = (0..pins.len()).filter(|i| self.apps.iter().any(|a| a.target.eq_ignore_ascii_case(&pins[*i]))).collect();
            let to = there.get(cell).copied().unwrap_or(there.last().map_or(0, |l| l + 1));
            pins.insert(to, target.clone());
        }
        if pins == self.pins {
            return;
        }
        self.pins = pins;
        for (p, x, y) in self.pin_cells() {
            let Some(old) = cells.iter().find(|c| c.0 == p) else { continue };
            let s = self.slips.entry(p).or_default();
            (s.0.x, s.1.x) = (s.0.x + old.1 - x, s.1.x + old.2 - y);
        }
    }

    fn save_pins(&self) {
        write(&pins_file(), &self.pins.iter().map(|p| format!("fixo={p}\n")).collect::<String>());
    }

    pub fn pinned(&self, target: &str) -> bool {
        self.pins.iter().any(|p| p.eq_ignore_ascii_case(target))
    }

    pub fn pin(&mut self, target: &str) {
        if self.pinned(target) {
            self.pins.retain(|p| !p.eq_ignore_ascii_case(target));
        } else {
            self.pins.push(target.into());
        }
        self.save_pins();
        self.dirty = true;
    }

    /// Só nos testes: espera a lista e os ícones pedidos.
    #[cfg(debug_assertions)]
    pub fn wait_loaded(&mut self) {
        if let Some(v) = self.list.take().and_then(|l| l.recv().ok()) {
            self.receive(v);
        }
        while self.icons.len() < self.asked.len() {
            let Some(l) = self.loader.wait() else { return };
            self.icons.insert(l.key, (l.icon, Spring::at(1.0)));
        }
    }

    /// Só nos testes: programas à vista e o meio de cada um na janela.
    #[cfg(debug_assertions)]
    pub fn spots(&self) -> Vec<(String, i32, i32)> {
        let mid = |r: &Rect| ((r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
        self.hits.iter().filter_map(|(h, r)| if let Hit::App(t) = h { Some((t.clone(), mid(r).0, mid(r).1)) } else { None }).collect()
    }

    /// Só para as fotos da página do projeto: programas inventados, no lugar dos instalados.
    #[cfg(debug_assertions)]
    pub fn pose(&mut self, apps: Vec<(String, String)>, pins: usize, user: &str) {
        (self.list, self.user) = (None, user.into());
        let px = (ICON * self.k / 2.0).round() as i32 * 2;
        self.icons.clear();
        for (_, image) in &apps {
            self.asked.insert(image.clone());
            self.icons.insert(image.clone(), (apps::icon_from(image, px), Spring::at(1.0)));
        }
        self.pins = apps.iter().take(pins).map(|a| a.1.clone()).collect();
        self.apps = apps.into_iter().map(|(name, target)| App { name, target }).collect();
        self.apps.sort_by_key(|a| plain(&a.name));
        self.dirty = true;
    }

    #[cfg(debug_assertions)]
    pub fn pin_order(&self) -> Vec<String> {
        self.pin_cells().into_iter().map(|c| c.0).collect()
    }

    #[cfg(debug_assertions)]
    pub fn set_pins(&mut self, pins: Vec<String>) {
        self.pins = pins;
        self.save_pins();
    }

    #[cfg(debug_assertions)]
    pub fn names(&self) -> &[App] {
        &self.apps
    }

    /// Ainda sem a primeira imagem do fundo?
    pub fn waiting(&self) -> bool {
        self.open && self.born.is_some_and(|t| t.elapsed() < FIRST)
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.open || self.waiting() {
            return false;
        }
        self.tend();
        let feel = self.feel;
        let mut moving = self.grow.step(dt, 24.0, if self.entry == 2 { feel.calm() } else { feel });
        self.glide.to = self.scroll;
        let mut inside = self.glide.step(dt, 22.0, feel.calm());
        for (_, fade) in self.icons.values_mut() {
            inside |= fade.step(dt, 20.0, feel.calm());
        }
        for (x, y) in self.slips.values_mut() {
            inside |= x.step(dt, 19.0, feel.calm()) | y.step(dt, 19.0, feel.calm());
        }
        self.slips.retain(|_, s| !s.0.done() || !s.1.done());
        if self.falling() {
            self.age += dt * feel.speed;
            inside = true;
        }
        // O conteúdo mudou: a página precisa ser refeita, não só deslocada
        self.dirty |= inside;
        moving |= inside;
        moving
    }

    /// Ainda há ícones entrando em cascata?
    fn falling(&self) -> bool {
        self.cascade && self.entry != 3 && !self.feel.off() && self.age < CASCADE.0 * 60.0 + CASCADE.1
    }

    /// Mostra o quadro atual. O conteúdo só é refeito se algo nele mudou.
    pub fn show_frame(&mut self, t: &mut Text) {
        if self.dirty || self.page.is_empty() {
            self.dirty = false;
            self.draw(t);
        }
        let (k, x) = (self.k, self.grow.x);
        let mut c = self.s.out.canvas();
        let alpha = (x * 1.25).clamp(0.0, 1.0);
        let about = (c.w as f32 / 2.0, c.h as f32 - EDGE * k);
        match self.entry {
            _ if self.grow.done() => c.px.copy_from_slice(&self.page),
            1 => glass::zoom(&mut c, &self.page, about, 0.84 + 0.16 * x, alpha),
            entry => {
                c.px.copy_from_slice(&self.page);
                let shift = if entry == 0 { (1.0 - x) * 34.0 * k } else { 0.0 };
                glass::appear(&mut c, shift.round() as i32, alpha);
            }
        }
        self.s.present();
    }

    /// Refaz a página: vidro, ícones e textos.
    fn draw(&mut self, t: &mut Text) {
        let (k, w, h) = (self.k, self.size.w, self.size.h);
        let (glide, accent, falling) = (self.glide.x, self.accent, self.falling());
        let (pieces, total) = self.pieces();
        let grid = if self.query.trim().is_empty() { self.pin_cells().len() } else { 0 };
        let held = self.dragging().map(String::from);
        let mut hits = vec![];
        let r = |x: f32, y: f32, w: f32, h: f32| Rect { x: (EDGE + x) * k, y: (EDGE + y) * k, w: w * k, h: h * k };
        let (cx, cy) = (EDGE * k, EDGE * k);
        let mut c = self.s.out.canvas();
        if self.stale || self.glass.len() != c.px.len() {
            self.stale = false;
            c.px.fill(0);
            let shape = Shape { r: r(0.0, 0.0, w, h), radius: 24.0 * k, bezel: 20.0 * k, scale: k, shadow: 0.36 };
            glass::pane(&mut c, &self.s.back, &self.style, &shape);
            self.glass.clear();
            self.glass.extend_from_slice(c.px);
        } else {
            c.px.copy_from_slice(&self.glass);
        }

        // Grade primeiro: o que rolar para fora é coberto depois pelo corte
        let (x0, y0) = (PAD, TOP);
        let clip = (((EDGE + TOP) * k) as i32, ((EDGE + h - FOOT) * k) as i32);
        let mut wanted = vec![];
        let (mut n, mut seen) = (0, 0);
        c.clip = Some(clip);
        for p in &pieces {
            match *p {
                Piece::Label(s, y) => {
                    let y = y0 + y - glide + 14.0;
                    t.draw(&mut c, Font::Bold, s, cx + (x0 + 6.0) * k, cy + y * k, 300.0 * k, 0xffffff, 0.58);
                }
                Piece::Cell(i, x, y) => {
                    let at = n;
                    n += 1;
                    let slip = if at < grid { self.slips.get(&self.apps[i].target).map_or((0.0, 0.0), |s| (s.0.x, s.1.x)) } else { (0.0, 0.0) };
                    let (x, y) = (x0 + x + slip.0, y0 + y - glide + slip.1);
                    if y + CELL_H < TOP || y > h - FOOT {
                        continue;
                    }
                    let a = &self.apps[i];
                    // Na cascata cada ícone entra um pouco depois do anterior, vindo de baixo
                    let turn = if falling { ((self.age - seen as f32 * CASCADE.0) / CASCADE.1).clamp(0.0, 1.0) } else { 1.0 };
                    let turn = 1.0 - (1.0 - turn).powi(3);
                    seen += 1;
                    let cell = r(x + 2.0, y + 1.0 + (1.0 - turn) * 26.0, CELL_W - 4.0, CELL_H - 4.0);
                    let hit = Hit::App(a.target.clone());
                    // O que está na mão deixa o lugar marcado entre os fixados
                    if at < grid && held.as_ref().is_some_and(|h| h.eq_ignore_ascii_case(&a.target)) {
                        glass::fill(&mut c, cell, 14.0 * k, 0xffffff, 0.08);
                        continue;
                    }
                    if self.picked == Some(at) {
                        glass::fill(&mut c, cell, 14.0 * k, accent, 0.75 * turn);
                    } else if self.hover.as_ref() == Some(&hit) {
                        glass::fill(&mut c, cell, 14.0 * k, 0xffffff, 0.13);
                    }
                    let (ix, iy) = (cell.x + (cell.w - ICON * k) / 2.0, cell.y + 9.0 * k);
                    match self.icons.get(&a.target) {
                        Some((Some(icon), fade)) => {
                            let (a, side) = (turn * fade.x, ICON * k);
                            let size = side * (0.72 + 0.28 * a);
                            // Terminou de entrar: tamanho exato, para sair nítido
                            let size = if a >= 1.0 { side } else { size };
                            icon.put(&mut c, (ix + side / 2.0, iy + side / 2.0), (size, size), 0.0, a);
                        }
                        Some((None, _)) => letter(&mut c, t, &a.name, ix, iy, ICON * k),
                        None => wanted.push(a.target.clone()),
                    }
                    let room = cell.w - 8.0 * k;
                    let (first, second) = wrap(&a.name, |s| t.width(Font::Normal, s) <= room);
                    for (s, y) in [(Some(first), 70.0), (second, 86.0)] {
                        let Some(s) = s else { continue };
                        let tw = t.width(Font::Normal, &s).min(room);
                        t.draw(&mut c, Font::Normal, &s, cell.x + (cell.w - tw) / 2.0, cell.y + y * k, tw + 1.0, 0xffffff, 0.94 * turn);
                    }
                    // Só a parte à vista recebe cliques
                    let (top, end) = (cell.y.max(clip.0 as f32), (cell.y + cell.h).min(clip.1 as f32));
                    hits.push((hit, Rect { y: top, h: (end - top).max(0.0), ..cell }));
                }
            }
        }
        if n == 0 {
            let s = if self.query.is_empty() { "Procurando seus programas…" } else { "Nada com esse nome" };
            let tw = t.width(Font::Normal, s);
            t.draw(&mut c, Font::Normal, s, cx + (w * k - tw) / 2.0, cy + 220.0 * k, tw + 2.0, 0xffffff, 0.6);
        }
        let view = self.size.view();
        if total > view {
            let bar = (view * view / total).max(30.0);
            let y = TOP + (view - bar) * glide / (total - view);
            glass::fill(&mut c, r(w - 12.0, y, 4.0, bar), 2.0 * k, 0xffffff, 0.28);
        }
        c.clip = None;

        // Busca
        glass::fill(&mut c, r(22.0, 20.0, w - 44.0, 42.0), 21.0 * k, 0x000000, 0.28);
        t.draw(&mut c, Font::Symbol, "\u{E721}", cx + 40.0 * k, cy + 41.0 * k, 20.0 * k, 0xffffff, 0.75);
        let (s, a) = if self.query.is_empty() { ("Buscar programas", 0.5) } else { (&*self.query, 1.0) };
        t.draw(&mut c, Font::Normal, s, cx + 66.0 * k, cy + 41.0 * k, (w - 130.0) * k, 0xffffff, a);
        let caret = if self.query.is_empty() { 0.0 } else { t.width(Font::Normal, &self.query).min((w - 130.0) * k) };
        glass::fill(&mut c, Rect { x: cx + 65.0 * k + caret, y: cy + 32.0 * k, w: 1.5 * k, h: 18.0 * k }, 0.0, accent, 1.0);

        // Rodapé
        glass::fill(&mut c, r(22.0, h - FOOT, w - 44.0, 1.0), 0.0, 0xffffff, 0.12);
        let fy = h - FOOT / 2.0;
        let first: String = self.user.chars().take(1).collect::<String>().to_uppercase();
        glass::fill(&mut c, r(28.0, fy - 14.0, 28.0, 28.0), 14.0 * k, accent, 0.9);
        let iw = t.width(Font::Bold, &first);
        t.draw(&mut c, Font::Bold, &first, cx + 42.0 * k - iw / 2.0, cy + fy * k, iw + 2.0, 0xffffff, 1.0);
        t.draw(&mut c, Font::Normal, &self.user, cx + 66.0 * k, cy + fy * k, 200.0 * k, 0xffffff, 0.92);
        let foot = [(Hit::Files, "\u{E8B7}"), (Hit::Pictures, "\u{EB9F}"), (Hit::Tray, "\u{E70E}"), (Hit::Settings, "\u{E713}"), (Hit::Power, "\u{E7E8}")];
        for (i, (hit, glyph)) in foot.into_iter().enumerate() {
            let b = r(w - 28.0 - (5 - i) as f32 * 42.0 + 4.0, fy - 18.0, 36.0, 36.0);
            if self.hover.as_ref() == Some(&hit) {
                glass::fill(&mut c, b, 18.0 * k, 0xffffff, 0.15);
                let name = tip(&hit);
                let tw = t.width(Font::Normal, name);
                t.draw(&mut c, Font::Normal, name, cx + (w - 28.0 - 5.0 * 42.0 - 10.0) * k - tw, cy + fy * k, tw + 2.0, 0xffffff, 0.62);
            }
            let w = t.width(Font::Symbol, glyph);
            t.draw(&mut c, Font::Symbol, glyph, b.x + (b.w - w) / 2.0, b.y + b.h / 2.0, w + 2.0, 0xffffff, 0.92);
            hits.push((hit, b));
        }
        if let (Some(t), Some(h)) = (&held, self.hold.as_ref().filter(|h| !h.away)) {
            if let Some((Some(icon), _)) = self.icons.get(t) {
                icon.put(&mut c, h.at, (ICON * k * 1.12, ICON * k * 1.12), 0.0, 0.95);
            }
        }
        self.page.clear();
        self.page.extend_from_slice(c.px);
        wanted.into_iter().for_each(|t| self.ask(t));
        self.hits = hits;
    }
}

/// Próximo programa na direção da seta. Para cima e para baixo vai ao mais perto da outra linha, mesmo
/// que seja de outro grupo.
fn walk(cells: &[(usize, f32, f32)], from: Option<usize>, key: VIRTUAL_KEY) -> usize {
    let last = cells.len() - 1;
    let Some(at) = from.map(|f| f.min(last)) else { return 0 };
    let (_, x, y) = cells[at];
    let near = |down: bool| {
        let other = |c: &&(usize, f32, f32)| if down { c.2 > y } else { c.2 < y };
        let rows = cells.iter().filter(other).map(|c| c.2);
        let row = if down { rows.reduce(f32::min) } else { rows.reduce(f32::max) }?;
        (0..cells.len()).filter(|i| cells[*i].2 == row).min_by(|a, b| (cells[*a].1 - x).abs().total_cmp(&(cells[*b].1 - x).abs()))
    };
    match key {
        VK_LEFT => at.saturating_sub(1),
        VK_RIGHT => (at + 1).min(last),
        VK_UP => near(false).unwrap_or(at),
        _ => near(true).unwrap_or(at),
    }
}

fn tip(h: &Hit) -> &'static str {
    match h {
        Hit::Files => "Arquivos",
        Hit::Pictures => "Imagens",
        Hit::Tray => "Ícones perto do relógio",
        Hit::Settings => "Configurações",
        Hit::Power => "Energia",
        Hit::App(_) => "",
    }
}

fn letter(c: &mut glass::Canvas, t: &mut Text, name: &str, x: f32, y: f32, side: f32) {
    glass::fill(c, Rect { x, y, w: side, h: side }, side * 0.24, 0x8a8f9c, 1.0);
    let l: String = name.chars().take(1).collect::<String>().to_uppercase();
    let w = t.width(Font::Title, &l);
    t.draw(c, Font::Title, &l, x + (side - w) / 2.0, y + side / 2.0, w + 2.0, 0xffffff, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_ignora_acento_e_aceita_iniciais() {
        assert_eq!(score("Visual Studio Code", "vsc"), Some(2));
        assert_eq!(score("Visual Studio Code", "code"), Some(1));
        assert_eq!(score("Configurações", "configuracoes"), Some(0));
        assert_eq!(score("Obsidian", "sid"), Some(3));
        assert_eq!(score("Obsidian", "xyz"), None);
        assert_eq!(score("Obsidian", "  "), None);
    }

    #[test]
    fn nome_curto_vem_primeiro() {
        let apps: Vec<App> = ["Configuração do Sistema", "Configurações", "Painel de Configuração"].map(|n| App { name: n.into(), target: n.into() }).into();
        assert_eq!(rank(&apps, "conf"), [1, 0, 2]);
        assert!(rank(&apps, "xyz").is_empty());
    }

    #[test]
    fn nomes_em_duas_linhas() {
        let fits = |s: &str| s.chars().count() <= 14;
        assert_eq!(wrap("Obsidian", fits), ("Obsidian".into(), None));
        assert_eq!(wrap("Visual Studio Code", fits), ("Visual Studio".into(), Some("Code".into())));
        assert_eq!(wrap("Palavraenormesemespaco", fits), ("Palavraenormesemespaco".into(), None));
        assert_eq!(wrap("Área  de Transferência", fits), ("Área  de".into(), Some("Transferência".into())));
    }

    #[test]
    fn setas_andam_pela_grade() {
        // Dois grupos: 3 fixados e, abaixo, uma linha cheia de 6 e outra de 1
        let mut cells: Vec<(usize, f32, f32)> = (0..3).map(|i| (i, i as f32 * CELL_W, 30.0)).collect();
        cells.extend((0..7).map(|i| (i, (i % 6) as f32 * CELL_W, 170.0 + (i / 6) as f32 * CELL_H)));
        assert_eq!(walk(&cells, None, VK_DOWN), 0);
        assert_eq!(walk(&cells, Some(1), VK_DOWN), 4);
        assert_eq!(walk(&cells, Some(4), VK_UP), 1);
        assert_eq!(walk(&cells, Some(8), VK_UP), 2, "não há nada em cima: o mais perto");
        assert_eq!(walk(&cells, Some(8), VK_DOWN), 9);
        assert_eq!(walk(&cells, Some(9), VK_DOWN), 9);
        assert_eq!(walk(&cells, Some(0), VK_LEFT), 0);
        assert_eq!(walk(&cells, Some(9), VK_RIGHT), 9);
        assert_eq!(walk(&cells, Some(99), VK_LEFT), 8, "a lista encolheu");
    }

    #[test]
    fn desinstaladores_ficam_de_fora() {
        assert!(!useful("Uninstall Git"));
        assert!(useful("Git Bash"));
    }
}
