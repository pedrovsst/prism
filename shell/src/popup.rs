//! Menus de botão direito com o mesmo vidro do menu Iniciar, no lugar dos cinza do Windows.
use crate::config::Config;
use crate::glass::{self, Rect, Shape, Style};
use crate::motion::{Feel, Spring};
use crate::surface::{Font, Surface, Text};
use crate::sys::screen;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

pub const TITLE: &str = "Prism Shell Opcoes";
/// Folga em volta do painel, para a sombra
const EDGE: f32 = 16.0;
const PAD: f32 = 6.0;
const ROW: f32 = 32.0;
const LINE: f32 = 11.0;
/// Onde o texto começa, depois do símbolo
const TEXT: f32 = 38.0;
/// Altura da linha em que se escreve
const FIELD: f32 = 46.0;
/// Maior texto que se pode escrever
const MAX: usize = 60;

struct Item {
    id: usize,
    glyph: &'static str,
    text: String,
    on: bool,
    enabled: bool,
}

enum Row {
    Item(Item),
    Line,
    /// Título e o texto em edição
    Field(String, String),
}

/// O que vai no menu, em ordem.
#[derive(Default)]
pub struct List(Vec<Row>);

impl List {
    pub fn add(&mut self, id: usize, glyph: &'static str, text: &str) {
        self.item(id, glyph, text, false, true);
    }

    /// `on` põe a marca de ligado; sem `enabled` a linha fica apagada.
    pub fn item(&mut self, id: usize, glyph: &'static str, text: &str, on: bool, enabled: bool) {
        self.0.push(Row::Item(Item { id, glyph, text: text.into(), on, enabled }));
    }

    /// Caixa para escrever, já com um texto. Enter devolve o que ficou nela.
    pub fn field(&mut self, title: &str, text: &str) {
        self.0.push(Row::Field(title.into(), text.into()));
    }

    /// Divisória. Só entra depois de um item: grupos vazios não deixam linhas soltas.
    pub fn line(&mut self) {
        if matches!(self.0.last(), Some(Row::Item(_) | Row::Field(..))) {
            self.0.push(Row::Line);
        }
    }

    fn done(mut self) -> Vec<Row> {
        if matches!(self.0.last(), Some(Row::Line)) {
            self.0.pop();
        }
        self.0
    }
}

/// De onde o menu nasce, na tela.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub x: i32,
    pub y: i32,
    /// Abre para cima do ponto
    pub up: bool,
    /// Centrado no ponto, em vez de começar nele
    pub center: bool,
}

/// O que fazer depois de uma tecla ou clique.
#[derive(Clone, PartialEq, Debug)]
pub enum Reply {
    None,
    Close,
    Pick(usize),
    /// Texto confirmado com Enter
    Text(String),
}

pub struct Popup {
    pub s: Surface,
    k: f32,
    rows: Vec<Row>,
    /// Lugar de cada linha dentro do painel: altura em que começa e tamanho
    spots: Vec<(f32, f32)>,
    size: (f32, f32),
    picked: Option<usize>,
    up: bool,
    style: Style,
    accent: u32,
    feel: Feel,
    entry: i32,
    grow: Spring,
    /// O texto está todo selecionado: a primeira letra o substitui
    whole: bool,
    glass: Vec<u32>,
    page: Vec<u32>,
    /// Espera a imagem do fundo, que vem de outra linha
    born: Option<Instant>,
    pub dirty: bool,
    /// Janela que estava em uso, para devolver o foco
    prev: HWND,
}

/// Tamanho do painel e lugar das linhas, sem contar a escala da tela.
fn lay(rows: &[Row], width: impl Fn(&str) -> f32) -> ((f32, f32), Vec<(f32, f32)>) {
    let marks = rows.iter().any(|r| matches!(r, Row::Item(i) if i.on));
    let text = rows.iter().map(|r| match r {
        Row::Item(i) => width(&i.text),
        Row::Field(..) => 230.0,
        Row::Line => 0.0,
    }).fold(0.0, f32::max);
    let w = (TEXT + text + if marks { 44.0 } else { 20.0 }).clamp(190.0, 380.0).ceil();
    let mut y = PAD;
    let spots = rows
        .iter()
        .map(|r| {
            let h = match r {
                Row::Line => LINE,
                Row::Item(_) => ROW,
                Row::Field(..) => FIELD + 18.0,
            };
            y += h;
            (y - h, h)
        })
        .collect();
    ((w, y + PAD), spots)
}

/// Canto do painel na tela: do lado pedido, ou do outro se não couber.
fn spot(at: &Anchor, w: i32, h: i32, screen: (i32, i32)) -> (i32, i32) {
    const GAP: i32 = 6;
    let x = if at.center { at.x - w / 2 } else { at.x };
    let (above, below) = (at.y - h, at.y);
    let fits = |y: i32| y >= GAP && y + h <= screen.1 - GAP;
    let y = match at.up {
        true if fits(above) || !fits(below) => above,
        false if !fits(below) && fits(above) => above,
        _ => below,
    };
    (x.clamp(GAP, (screen.0 - w - GAP).max(GAP)), y.clamp(GAP, (screen.1 - h - GAP).max(GAP)))
}

impl Popup {
    pub fn open(class: PCWSTR, k: f32, cfg: &Config, list: List, at: Anchor, text: &Text) -> windows::core::Result<Self> {
        let rows = list.done();
        let (size, spots) = lay(&rows, |s| text.width(Font::Normal, s) / k);
        let mut s = Surface::with(class, TITLE, WS_EX_TOOLWINDOW | WS_EX_TOPMOST)?;
        let (w, h) = ((size.0 * k).round() as i32, (size.1 * k).round() as i32);
        let (x, y) = spot(&at, w, h, screen());
        let e = (EDGE * k).round() as i32;
        s.place(x - e, y - e, w + e * 2, h + e * 2);
        s.back.radius = cfg.glass.blur;
        let born = s.view(0..1, cfg.glass.blur).map(|_| Instant::now());
        if born.is_none() {
            s.capture(0..h + e * 2);
        }
        s.out.px().fill(0);
        s.present();
        s.show(true);
        let prev = unsafe { GetForegroundWindow() };
        if !crate::testing() {
            unsafe {
                let _ = SetForegroundWindow(s.hwnd);
            }
        }
        // Pressionado antes de o menu existir não conta como clique fora
        for b in [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON] {
            unsafe { GetAsyncKeyState(b.0 as i32) };
        }
        Ok(Popup {
            s,
            k,
            rows,
            spots,
            size,
            picked: None,
            up: at.up,
            style: glass::panel(&cfg.style()),
            accent: cfg.accent,
            feel: cfg.feel(),
            entry: cfg.n.entry,
            grow: if cfg.n.entry == 3 { Spring::at(1.0) } else { Spring::from(0.0, 1.0) },
            whole: true,
            glass: vec![],
            page: vec![],
            born,
            dirty: true,
            prev,
        })
    }

    /// Fecha e devolve o foco a quem estava com ele.
    pub fn close(self) {
        unsafe {
            if GetForegroundWindow() == self.s.hwnd {
                let _ = SetForegroundWindow(self.prev);
            }
            if !crate::surface::staged() {
                let _ = DestroyWindow(self.s.hwnd);
            }
        }
    }

    /// Clicaram fora sem o menu ficar sabendo? Só acontece se o Windows tiver negado o foco a ele.
    pub fn abandoned(&self) -> bool {
        unsafe {
            if crate::testing() || GetForegroundWindow() == self.s.hwnd {
                return false;
            }
            let (mut p, mut r) = (POINT::default(), RECT::default());
            let _ = GetCursorPos(&mut p);
            let _ = GetWindowRect(self.s.hwnd, &mut r);
            let inside = p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
            let pressed = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|b| GetAsyncKeyState(b.0 as i32) < 0);
            pressed && !inside
        }
    }

    fn panel(&self) -> Rect {
        let k = self.k;
        Rect { x: EDGE * k, y: EDGE * k, w: self.size.0 * k, h: self.size.1 * k }
    }

    /// Linha que pode ser escolhida naquele ponto da janela.
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.panel().has(x, y) {
            return None;
        }
        let y = y / self.k - EDGE;
        let i = self.spots.iter().position(|(top, h)| y >= *top && y < top + h)?;
        self.can(i).then_some(i)
    }

    fn can(&self, i: usize) -> bool {
        matches!(&self.rows[i], Row::Item(i) if i.enabled)
    }

    pub fn moved(&mut self, at: Option<(f32, f32)>) {
        let now = at.and_then(|(x, y)| self.at(x, y));
        self.dirty |= now != self.picked;
        self.picked = now;
    }

    pub fn click(&mut self, x: f32, y: f32) -> Reply {
        match self.at(x, y) {
            Some(i) => self.reply(i),
            None if self.panel().has(x, y) => Reply::None,
            None => Reply::Close,
        }
    }

    fn reply(&self, i: usize) -> Reply {
        if let Row::Item(i) = &self.rows[i] { Reply::Pick(i.id) } else { Reply::None }
    }

    pub fn key(&mut self, vk: u16) -> Reply {
        let n = self.rows.len();
        let step = match VIRTUAL_KEY(vk) {
            VK_ESCAPE => return Reply::Close,
            VK_RETURN => match (self.picked, self.text()) {
                (Some(i), _) => return self.reply(i),
                (None, Some(t)) => return Reply::Text(t.into()),
                _ => return Reply::None,
            },
            VK_DOWN => 1,
            VK_UP => n - 1,
            _ => return Reply::None,
        };
        // Dá a volta nas pontas e pula divisórias e linhas apagadas
        let from = self.picked.unwrap_or(if step == 1 { n - 1 } else { 0 });
        self.picked = (1..=n).map(|i| (from + i * step) % n).find(|i| self.can(*i));
        self.dirty = true;
        Reply::None
    }

    /// O que está escrito, se houver uma caixa de texto.
    pub fn text(&self) -> Option<&str> {
        self.rows.iter().find_map(|r| if let Row::Field(_, t) = r { Some(t.as_str()) } else { None })
    }

    pub fn typed(&mut self, c: char) {
        let whole = std::mem::take(&mut self.whole);
        let Some(t) = self.rows.iter_mut().find_map(|r| if let Row::Field(_, t) = r { Some(t) } else { None }) else { return };
        match c {
            '\u{8}' | '\u{7f}' if whole || c == '\u{7f}' => t.clear(),
            '\u{8}' => drop(t.pop()),
            c if !c.is_control() => {
                if whole {
                    t.clear();
                }
                if t.chars().count() < MAX {
                    t.push(c);
                }
            }
            _ => self.whole = whole,
        }
        self.picked = None;
        self.dirty = true;
    }

    /// Ainda sem a imagem do fundo?
    pub fn waiting(&self) -> bool {
        self.born.is_some_and(|t| t.elapsed() < crate::launcher::FIRST)
    }

    /// Chegou a imagem do que está atrás. Uma basta: o menu fica pouco tempo aberto.
    pub fn accept(&mut self, back: glass::Backdrop) {
        if self.s.accept(back) {
            self.born = None;
            self.glass.clear();
            self.dirty = true;
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.grow.step(dt, 30.0, if self.entry == 2 { self.feel.calm() } else { self.feel })
    }

    /// Mostra o quadro atual. O conteúdo só é refeito se algo nele mudou.
    pub fn show_frame(&mut self, t: &mut Text) {
        if self.dirty || self.page.is_empty() {
            self.dirty = false;
            self.draw(t);
        }
        let (k, x, up) = (self.k, self.grow.x, self.up);
        let mut c = self.s.out.canvas();
        let alpha = (x * 1.25).clamp(0.0, 1.0);
        // Nasce do lado de onde foi chamado
        let about = (c.w as f32 / 2.0, if up { c.h as f32 - EDGE * k } else { EDGE * k });
        match self.entry {
            _ if self.grow.done() => c.px.copy_from_slice(&self.page),
            1 => glass::zoom(&mut c, &self.page, about, 0.78 + 0.22 * x, alpha),
            entry => {
                c.px.copy_from_slice(&self.page);
                let shift = if entry == 0 { (1.0 - x) * 16.0 * k } else { 0.0 };
                glass::appear(&mut c, if up { shift } else { -shift }.round() as i32, alpha);
            }
        }
        self.s.present();
    }

    fn draw(&mut self, t: &mut Text) {
        let (k, panel, accent) = (self.k, self.panel(), self.accent);
        let mut c = self.s.out.canvas();
        // O fundo é o mesmo enquanto o menu está aberto: o vidro é feito uma vez
        if self.glass.is_empty() {
            c.px.fill(0);
            let shape = Shape { r: panel, radius: 13.0 * k, bezel: (11.0 * k).min(panel.h / 3.0), scale: k, shadow: 0.36 };
            glass::pane(&mut c, &self.s.back, &self.style, &shape);
            self.glass = c.px.to_vec();
        } else {
            c.px.copy_from_slice(&self.glass);
        }
        for (i, (row, (y, h))) in self.rows.iter().zip(&self.spots).enumerate() {
            let r = Rect { x: panel.x + PAD * k, y: panel.y + y * k, w: panel.w - PAD * 2.0 * k, h: h * k };
            let item = match row {
                Row::Item(item) => item,
                Row::Line => {
                    let line = Rect { x: r.x + 8.0 * k, y: (r.y + r.h / 2.0).floor(), w: r.w - 16.0 * k, h: k.max(1.0) };
                    glass::fill(&mut c, line, 0.0, 0xffffff, 0.14);
                    continue;
                }
                Row::Field(title, value) => {
                    t.draw(&mut c, Font::Bold, title, r.x + 10.0 * k, r.y + 13.0 * k, r.w - 20.0 * k, 0xffffff, 0.62);
                    let b = Rect { x: r.x + 6.0 * k, y: r.y + 26.0 * k, w: r.w - 12.0 * k, h: 30.0 * k };
                    glass::fill(&mut c, b, 8.0 * k, 0x000000, 0.34);
                    let (x, mid, room) = (b.x + 10.0 * k, b.y + b.h / 2.0, b.w - 22.0 * k);
                    let w = t.width(Font::Normal, value).min(room);
                    if self.whole && !value.is_empty() {
                        glass::fill(&mut c, Rect { x: x - 2.0 * k, y: mid - 9.0 * k, w: w + 4.0 * k, h: 18.0 * k }, 3.0 * k, accent, 0.65);
                    }
                    t.draw(&mut c, Font::Normal, value, x, mid, room, 0xffffff, 1.0);
                    if !self.whole || value.is_empty() {
                        glass::fill(&mut c, Rect { x: x + w + k, y: mid - 9.0 * k, w: 1.5 * k, h: 18.0 * k }, 0.0, accent, 1.0);
                    }
                    continue;
                }
            };
            if self.picked == Some(i) {
                glass::fill(&mut c, r, 8.0 * k, accent, 0.92);
            }
            let (mid, a) = (r.y + r.h / 2.0, if item.enabled { 1.0 } else { 0.35 });
            t.draw(&mut c, Font::Symbol, item.glyph, r.x + 9.0 * k, mid, 20.0 * k, 0xffffff, 0.82 * a);
            let end = if item.on { 28.0 } else { 8.0 };
            let x = panel.x + TEXT * k;
            t.draw(&mut c, Font::Normal, &item.text, x, mid, r.x + r.w - end * k - x, 0xffffff, a);
            if item.on {
                t.draw(&mut c, Font::Symbol, "\u{E73E}", r.x + r.w - 24.0 * k, mid, 20.0 * k, 0xffffff, a);
            }
        }
        self.page.clear();
        self.page.extend_from_slice(c.px);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Row> {
        let mut l = List::default();
        l.line();
        l.add(1, "", "Abrir");
        l.item(2, "", "Fixar no menu", true, true);
        l.line();
        l.line();
        l.item(3, "", "Apagada", false, false);
        l.line();
        l.done()
    }

    #[test]
    fn divisorias_so_entre_grupos() {
        let kinds: String = sample().iter().map(|r| if matches!(r, Row::Line) { '-' } else { 'i' }).collect();
        assert_eq!(kinds, "ii-i");
    }

    #[test]
    fn linhas_empilhadas_sem_buraco() {
        let ((w, h), spots) = lay(&sample(), |s| s.len() as f32 * 7.0);
        assert!(w >= 190.0);
        for p in spots.windows(2) {
            assert_eq!(p[0].0 + p[0].1, p[1].0);
        }
        assert_eq!(spots.last().map(|s| s.0 + s.1 + PAD), Some(h));
        assert_eq!(lay(&sample(), |_| 9000.0).0.0, 380.0);
    }

    #[test]
    fn nunca_sai_da_tela() {
        let screen = (1920, 1080);
        for (x, y) in [(0, 0), (1919, 0), (0, 1079), (1919, 1079), (960, 540), (960, 20)] {
            for (up, center) in [(true, true), (true, false), (false, true), (false, false)] {
                let (px, py) = spot(&Anchor { x, y, up, center }, 300, 260, screen);
                assert!(px >= 0 && py >= 0 && px + 300 <= 1920 && py + 260 <= 1080, "{x},{y} {up} {center}: {px},{py}");
            }
        }
        // Com espaço dos dois lados, obedece
        assert_eq!(spot(&Anchor { x: 960, y: 900, up: true, center: true }, 300, 260, screen), (810, 640));
        assert_eq!(spot(&Anchor { x: 100, y: 100, up: false, center: false }, 300, 260, screen), (100, 100));
        assert_eq!(spot(&Anchor { x: 100, y: 1000, up: false, center: false }, 300, 260, screen), (100, 740));
    }
}
