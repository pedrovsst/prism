//! Alt+Tab: as janelas abertas num painel de vidro, cada uma ao vivo. Quem desenha as miniaturas é o Windows, sem
//! custo para nós. Elas ficam por cima do painel, com cantos retos.
use crate::apps::{Job, Loader};
use crate::config::Config;
use crate::glass::{self, Backdrop, Icon, Rect, Shape, Style};
use crate::motion::{Feel, Spring};
use crate::surface::{Font, Surface, Text, staged};
use crate::sys::screen;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: &str = "Prism Shell Janelas";
const EDGE: f32 = 16.0;
const PAD: f32 = 18.0;
/// Folga entre a borda do cartão e a miniatura
const IN: f32 = 10.0;
const LINE: f32 = 34.0;
const MOST: usize = 24;
/// Um toque rápido troca de janela sem o painel chegar a aparecer
const WAIT: Duration = Duration::from_millis(110);

pub struct Win {
    pub hwnd: HWND,
    pub id: String,
    pub launch: String,
    pub title: String,
    pub hidden: bool,
}

struct Card {
    win: Win,
    /// Cartão e miniatura, sem a folga da sombra
    r: Rect,
    view: Rect,
    thumb: Option<isize>,
    /// Já pedimos para fechar; ela pode ainda estar perguntando se salva
    closing: bool,
}

/// Lado do botão de fechar
const X: f32 = 24.0;

impl Card {
    fn cross(&self) -> Rect {
        Rect { x: self.r.x + self.r.w - IN - X, y: self.r.y + IN + (LINE - X) / 2.0 - 3.0, w: X, h: X }
    }

    fn forget(&mut self) {
        if let Some(t) = self.thumb.take() {
            unsafe {
                let _ = DwmUnregisterThumbnail(t);
            }
        }
    }
}

pub struct Switcher {
    pub s: Surface,
    k: f32,
    cards: Vec<Card>,
    pub at: usize,
    /// O ponteiro está no X do cartão escolhido
    over: bool,
    /// Onde o ponteiro estava quando o painel abriu: parado, ele não escolhe nada
    rest: Option<(f32, f32)>,
    pub open: bool,
    since: Option<Instant>,
    born: Option<Instant>,
    shown: bool,
    /// O destaque desliza de um cartão para o outro: esquerda, topo, largura e altura
    mark: [Spring; 4],
    grow: Spring,
    size: (f32, f32),
    icons: HashMap<String, Option<Icon>>,
    asked: HashSet<String>,
    loader: Loader,
    style: Style,
    accent: u32,
    feel: Feel,
    blur: i32,
    glass: Vec<u32>,
    stale: bool,
    pub dirty: bool,
}

/// Divide `n` cartões em linhas e escolhe a altura da miniatura para tudo caber. Devolve colunas e altura.
fn plan(n: usize, screen: (f32, f32)) -> (usize, f32) {
    let ratio = screen.0 / screen.1;
    let (room_w, room_h) = (screen.0 * 0.88 - (EDGE + PAD) * 2.0, screen.1 * 0.84 - (EDGE + PAD) * 2.0);
    let fit = |cols: usize| {
        let rows = n.div_ceil(cols) as f32;
        let by_w = (room_w / cols as f32 - IN * 2.0) / ratio;
        let by_h = room_h / rows - IN * 2.0 - LINE;
        by_w.min(by_h).min(168.0)
    };
    // A maior miniatura; entre iguais, a que deixa menos vagas na última linha, e depois a mais larga
    let holes = |cols: usize| n.div_ceil(cols) * cols - n;
    let best = (1..=n.max(1)).max_by(|a, b| fit(*a).total_cmp(&fit(*b)).then(holes(*b).cmp(&holes(*a))).then(a.cmp(b))).unwrap_or(1);
    (best, fit(best).max(40.0))
}

impl Switcher {
    pub fn new(class: windows::core::PCWSTR, k: f32, cfg: &Config) -> windows::core::Result<Self> {
        let s = Surface::with(class, TITLE, WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE)?;
        let mut w = Switcher {
            s,
            k,
            cards: vec![],
            at: 0,
            over: false,
            rest: None,
            open: false,
            since: None,
            born: None,
            shown: false,
            mark: [Spring::at(0.0); 4],
            grow: Spring::at(0.0),
            size: (0.0, 0.0),
            icons: HashMap::new(),
            asked: HashSet::new(),
            loader: Loader::new(),
            style: Style { ..glass::panel(&cfg.style()) },
            accent: 0,
            feel: cfg.feel(),
            blur: 0,
            glass: vec![],
            stale: true,
            dirty: false,
        };
        w.apply(cfg);
        Ok(w)
    }

    pub fn apply(&mut self, cfg: &Config) {
        (self.style, self.accent, self.feel, self.blur) = (glass::panel(&cfg.style()), cfg.accent, cfg.feel(), cfg.glass.blur);
        (self.stale, self.dirty) = (true, true);
    }

    /// Começa com as janelas da mais recente para a mais antiga. `at` é a primeira escolhida.
    pub fn show(&mut self, mut wins: Vec<Win>, at: usize) {
        wins.truncate(MOST);
        if wins.is_empty() {
            return;
        }
        self.at = at.min(wins.len() - 1);
        let none = Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
        self.cards = wins.into_iter().map(|win| Card { win, r: none, view: none, thumb: None, closing: false }).collect();
        self.arrange();
        (self.over, self.rest) = (false, None);
        (self.open, self.shown, self.since) = (true, false, Some(Instant::now()));
        self.grow = Spring::from(0.0, 1.0);
        let r = &self.cards[self.at].r;
        self.mark = [r.x, r.y, r.w, r.h].map(Spring::at);
        self.s.back.radius = self.blur;
        self.born = self.s.view(0..1, self.blur).map(|_| Instant::now());
        if self.born.is_none() {
            let h = self.s.out.h;
            self.s.capture(0..h);
        }
        for c in &self.cards {
            if self.asked.insert(c.win.id.clone()) {
                let px = (22.0 * self.k / 2.0).round() as i32 * 2;
                self.loader.ask(Job { key: c.win.id.clone(), target: c.win.launch.clone(), image: String::new(), size: px * 2, rest: px, named: false });
            }
        }
    }

    /// Distribui os cartões e põe o painel do tamanho deles, no meio da tela.
    fn arrange(&mut self) {
        let k = self.k;
        let (sw, sh) = screen();
        let n = self.cards.len();
        let (cols, th) = plan(n, (sw as f32 / k, sh as f32 / k));
        let tw = (th * sw as f32 / sh as f32).round();
        let (cw, ch) = (tw + IN * 2.0, th + IN * 2.0 + LINE);
        let rows = n.div_ceil(cols);
        self.size = (cols.min(n) as f32 * cw + PAD * 2.0, rows as f32 * ch + PAD * 2.0);
        for (i, c) in self.cards.iter_mut().enumerate() {
            let (row, col) = (i / cols, i % cols);
            // A última linha, incompleta, fica no meio
            let less = if row == rows - 1 { cols.min(n) - (n - row * cols) } else { 0 } as f32 * cw / 2.0;
            c.r = Rect { x: PAD + less + col as f32 * cw, y: PAD + row as f32 * ch, w: cw, h: ch };
            c.view = Rect { x: c.r.x + IN, y: c.r.y + IN + LINE, w: tw, h: th };
        }
        let (w, h) = (((self.size.0 + EDGE * 2.0) * k).ceil() as i32 / 2 * 2, ((self.size.1 + EDGE * 2.0) * k).ceil() as i32 / 2 * 2);
        self.s.place((sw - w) / 2, (sh - h) / 2, w, h);
        (self.stale, self.dirty) = (true, true);
    }

    /// Fecha a janela escolhida, como o X dela faria. O painel continua aberto.
    pub fn shut(&mut self) {
        let Some(c) = self.cards.get_mut(self.at).filter(|c| !c.closing) else { return };
        c.closing = staged() || unsafe { PostMessageW(Some(c.win.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
        self.dirty = true;
    }

    /// Alguma janela ainda está fechando?
    pub fn shutting(&self) -> bool {
        self.open && self.cards.iter().any(|c| c.closing)
    }

    /// Tira do painel as que já fecharam. A que perguntar se salva continua nele.
    fn sweep(&mut self) {
        let alive = |c: &Card| !c.closing || !staged() && unsafe { IsWindowVisible(c.win.hwnd).as_bool() };
        if self.cards.iter().all(alive) {
            return;
        }
        let before = self.cards[..self.at].iter().filter(|c| !alive(c)).count();
        self.cards.iter_mut().filter(|c| !alive(c)).for_each(Card::forget);
        self.cards.retain(alive);
        if self.cards.is_empty() {
            return self.close();
        }
        self.at = (self.at - before).min(self.cards.len() - 1);
        self.arrange();
        // Tudo mudou de lugar de uma vez: o destaque vai junto
        let r = &self.cards[self.at].r;
        self.mark = [r.x, r.y, r.w, r.h].map(Spring::at);
        self.over = false;
    }

    /// O ponto está no X do cartão escolhido?
    pub fn on_cross(&self) -> bool {
        self.over
    }

    pub fn close(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.cards.iter_mut().for_each(Card::forget);
        self.cards.clear();
        if self.shown {
            self.s.show(false);
        }
        self.s.release();
        self.glass = vec![];
    }

    /// Janela escolhida, se ainda existir.
    pub fn choice(&self) -> Option<HWND> {
        self.cards.get(self.at).map(|c| c.win.hwnd).filter(|h| staged() || unsafe { IsWindow(Some(*h)).as_bool() })
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn go(&mut self, by: isize) {
        let n = self.cards.len() as isize;
        if n > 0 {
            self.pick((self.at as isize + by).rem_euclid(n) as usize);
        }
    }

    /// Para cima ou para baixo: o cartão mais perto da outra linha.
    pub fn row(&mut self, down: bool) {
        let Some(now) = self.cards.get(self.at).map(|c| c.r) else { return };
        let step = if down { now.h } else { -now.h };
        let near = |r: &Rect| (r.x + r.w / 2.0 - now.x - now.w / 2.0).abs();
        let line = (0..self.cards.len()).filter(|i| (self.cards[*i].r.y - now.y - step).abs() < 1.0);
        if let Some(i) = line.min_by(|a, b| near(&self.cards[*a].r).total_cmp(&near(&self.cards[*b].r))) {
            self.pick(i);
        }
    }

    fn pick(&mut self, at: usize) {
        (self.at, self.over) = (at, false);
        let r = &self.cards[at].r;
        for (m, to) in self.mark.iter_mut().zip([r.x, r.y, r.w, r.h]) {
            m.to = to;
        }
        self.dirty = true;
    }

    /// O ponteiro passou por aqui; um clique vale mesmo sem ele ter se mexido antes. Devolve se há um cartão ali.
    pub fn hover(&mut self, x: f32, y: f32, click: bool) -> bool {
        let from = *self.rest.get_or_insert((x, y));
        if !click && (x - from.0).hypot(y - from.1) < 4.0 * self.k {
            return false;
        }
        // Mexeu uma vez, passa a valer sempre
        self.rest = Some((f32::MAX, f32::MAX));
        let (x, y) = (x / self.k - EDGE, y / self.k - EDGE);
        let hit = self.cards.iter().position(|c| c.r.has(x, y));
        if let Some(i) = hit.filter(|i| *i != self.at) {
            self.pick(i);
        }
        let over = hit.is_some() && self.cards[self.at].cross().has(x, y);
        self.dirty |= over != self.over;
        self.over = over;
        hit.is_some()
    }

    pub fn accept(&mut self, back: Backdrop) {
        if self.open && self.s.accept(back) {
            (self.stale, self.dirty) = (true, true);
            self.born = None;
        }
    }

    /// Ainda não é hora de aparecer: pode ser só um toque, ou falta a imagem do fundo.
    pub fn waiting(&self) -> bool {
        let early = self.since.is_some_and(|t| t.elapsed() < WAIT);
        self.open && !staged() && (early || self.born.is_some_and(|t| t.elapsed() < crate::launcher::FIRST + WAIT))
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.open || self.waiting() {
            return false;
        }
        self.sweep();
        if !self.open {
            return false;
        }
        for l in self.loader.take() {
            self.icons.insert(l.key, l.icon);
            self.dirty = true;
        }
        let mut moving = self.grow.step(dt, 30.0, self.feel.calm());
        for m in &mut self.mark {
            moving |= m.step(dt, 34.0, self.feel);
        }
        self.dirty |= moving;
        moving
    }

    /// Só para as fotos da página do projeto: ícones inventados, e onde fica cada miniatura na tela.
    #[cfg(debug_assertions)]
    pub fn pose(&mut self) -> Vec<(i32, i32, i32, i32)> {
        let px = (22.0 * self.k / 2.0).round() as i32 * 4;
        for c in &self.cards {
            self.icons.insert(c.win.id.clone(), crate::apps::icon_from(&c.win.launch, px));
        }
        self.dirty = true;
        let at = |v: f32, o: i32| o + ((EDGE + v) * self.k) as i32;
        self.cards.iter().map(|c| (at(c.view.x, self.s.x), at(c.view.y, self.s.y), (c.view.w * self.k) as i32, (c.view.h * self.k) as i32)).collect()
    }

    /// Só nos testes: o meio do X de um cartão, na janela.
    pub fn cross_at(&self, i: usize) -> (i32, i32) {
        let b = self.cards[i].cross();
        (((EDGE + b.x + b.w / 2.0) * self.k) as i32, ((EDGE + b.y + b.h / 2.0) * self.k) as i32)
    }

    /// Só nos testes: espera os ícones pedidos.
    pub fn wait_loaded(&mut self) {
        while self.icons.len() < self.asked.len() {
            let Some(l) = self.loader.wait() else { return };
            self.icons.insert(l.key, l.icon);
        }
        self.dirty = true;
    }

    pub fn show_frame(&mut self, t: &mut Text) {
        self.dirty = false;
        self.draw(t);
        self.s.present();
        self.thumbs();
        if !self.shown {
            self.shown = true;
            self.s.show(true);
        }
    }

    /// Miniaturas do Windows, com a mesma transparência do painel.
    fn thumbs(&mut self) {
        if staged() {
            return;
        }
        let (k, a) = (self.k, self.grow.x.clamp(0.0, 1.0));
        for c in self.cards.iter_mut().filter(|c| !c.win.hidden) {
            unsafe {
                if c.thumb.is_none() {
                    c.thumb = DwmRegisterThumbnail(self.s.hwnd, c.win.hwnd).ok();
                }
                let Some(t) = c.thumb else { continue };
                let Ok(size) = DwmQueryThumbnailSourceSize(t) else { continue };
                let r = fit(&c.view, size.cx as f32, size.cy as f32);
                let p = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
                    rcDestination: RECT {
                        left: ((EDGE + r.x) * k) as i32,
                        top: ((EDGE + r.y) * k) as i32,
                        right: ((EDGE + r.x + r.w) * k).ceil() as i32,
                        bottom: ((EDGE + r.y + r.h) * k).ceil() as i32,
                    },
                    opacity: (a * if c.closing { 90.0 } else { 255.0 }) as u8,
                    fVisible: true.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(t, &p);
            }
        }
    }

    fn draw(&mut self, t: &mut Text) {
        let (k, (w, h), a) = (self.k, self.size, self.grow.x.clamp(0.0, 1.0));
        let r = |b: &Rect, m: f32| Rect { x: (EDGE + b.x - m) * k, y: (EDGE + b.y - m) * k, w: (b.w + m * 2.0) * k, h: (b.h + m * 2.0) * k };
        let mut c = self.s.out.canvas();
        if self.stale || self.glass.len() != c.px.len() {
            self.stale = false;
            c.px.fill(0);
            let whole = Rect { x: 0.0, y: 0.0, w, h };
            glass::pane(&mut c, &self.s.back, &self.style, &Shape { r: r(&whole, 0.0), radius: 26.0 * k, bezel: 20.0 * k, scale: k, shadow: 0.36 });
            self.glass.clear();
            self.glass.extend_from_slice(c.px);
        } else {
            c.px.copy_from_slice(&self.glass);
        }
        let [x, y, mw, mh] = self.mark.map(|m| m.x);
        let mark = Rect { x: x + 2.0, y: y + 2.0, w: mw - 4.0, h: mh - 4.0 };
        glass::fill(&mut c, r(&mark, 0.0), 16.0 * k, 0xffffff, 0.16);
        for (i, card) in self.cards.iter().enumerate() {
            let on = i == self.at;
            let (hx, hy) = ((EDGE + card.r.x + IN) * k, (EDGE + card.r.y + IN + LINE / 2.0 - 3.0) * k);
            let side = 22.0 * k;
            let mut left = hx + 2.0 * k;
            if let Some(Some(icon)) = self.icons.get(&card.win.id) {
                icon.draw(&mut c, left, hy - side / 2.0, side, 1.0);
                left += side + 8.0 * k;
            }
            let room = (card.view.w - 4.0 - if on { X + 6.0 } else { 0.0 }) * k - (left - hx);
            let alpha = if card.closing { 0.4 } else if on { 1.0 } else { 0.8 };
            t.draw(&mut c, if on { Font::Bold } else { Font::Normal }, &card.win.title, left, hy, room, 0xffffff, alpha);
            if on && !card.closing {
                let b = r(&card.cross(), 0.0);
                let (rgb, a) = if self.over { (0xe5484d, 1.0) } else { (0xffffff, 0.14) };
                glass::fill(&mut c, b, b.h / 2.0, rgb, a);
                let glyph = "\u{E8BB}";
                let w = t.width(Font::Chrome, glyph);
                t.draw(&mut c, Font::Chrome, glyph, b.x + (b.w - w) / 2.0, b.y + b.h / 2.0, w + 2.0, 0xffffff, 1.0);
            }
            if card.win.hidden {
                // Minimizada: não há o que mostrar ao vivo
                glass::fill(&mut c, r(&card.view, 0.0), 10.0 * k, 0x000000, 0.24);
                if let Some(Some(icon)) = self.icons.get(&card.win.id) {
                    let v = r(&card.view, 0.0);
                    let big = (v.h * 0.42).min(44.0 * k);
                    icon.put(&mut c, (v.x + v.w / 2.0, v.y + v.h / 2.0), (big, big), 0.0, 0.9);
                }
                continue;
            }
            let size = card.thumb.and_then(|t| unsafe { DwmQueryThumbnailSourceSize(t) }.ok()).map_or((16.0, 9.0), |s| (s.cx as f32, s.cy as f32));
            let v = r(&fit(&card.view, size.0, size.1), 0.0);
            if on {
                glass::fill(&mut c, Rect { x: v.x - 2.5 * k, y: v.y - 2.5 * k, w: v.w + 5.0 * k, h: v.h + 5.0 * k }, 4.0 * k, self.accent, 1.0);
            }
            // Enquanto a miniatura não chega, o lugar dela já aparece
            glass::fill(&mut c, v, 2.0 * k, 0x000000, 0.35);
        }
        if a < 1.0 {
            glass::appear(&mut c, ((1.0 - a) * 10.0 * k) as i32, a);
        }
    }
}

/// O maior retângulo com esta proporção, no meio de outro.
fn fit(r: &Rect, w: f32, h: f32) -> Rect {
    if w <= 0.0 || h <= 0.0 {
        return *r;
    }
    let s = (r.w / w).min(r.h / h);
    let (w, h) = (w * s, h * s);
    Rect { x: r.x + (r.w - w) / 2.0, y: r.y + (r.h - h) / 2.0, w, h }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tudo_cabe_na_tela() {
        for n in 1..=MOST {
            let (cols, th) = plan(n, (1920.0, 1080.0));
            let (w, h) = (cols.min(n) as f32 * (th * 16.0 / 9.0 + IN * 2.0), n.div_ceil(cols) as f32 * (th + IN * 2.0 + LINE));
            assert!(w <= 1920.0 * 0.88 && h <= 1080.0 * 0.84 && th >= 60.0, "{n} janelas: {cols} colunas de {th}");
        }
        assert_eq!([3, 5, 8].map(|n| plan(n, (1920.0, 1080.0)).0), [3, 5, 4]);
    }
}
