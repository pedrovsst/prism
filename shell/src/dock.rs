//! O Dock: ícones que reagem ao ponteiro, se mexem ao abrir programas e podem ser arrastados e editados.
use crate::apps::{Job, Loader, Owner, State};
use crate::config::{Config, LINE, Pin};
use crate::drop::Zone;
use crate::glass::{self, Canvas, Icon, Rect, Shape, Style};
use crate::motion::{Feel, Spring};
use crate::surface::{Font, Surface, Text};
use crate::sys::{Reserve, screen};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, RECT};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Start,
    App,
    /// Divisória. A que vem antes da Lixeira é do próprio Dock; as outras, da pessoa
    Line,
    /// Botões do modo de edição
    Add,
    Done,
    Trash,
}

pub struct Item {
    pub kind: Kind,
    pub pin: Pin,
    /// Nome mostrado
    pub name: String,
    pub pinned: bool,
    pub windows: Vec<HWND>,
    icon: Option<Icon>,
    /// A imagem já chegou, mesmo que o programa não tenha nenhuma
    loaded: bool,
    /// Segundos que ainda vai passar se mexendo por estar abrindo
    bounce: f32,
    /// Saindo do Dock: some quando a animação terminar
    pub gone: bool,
    /// Conferências seguidas em que o programa não estava no PC
    missing: u8,
    /// Como o arquivo dele estava na última conferência
    seen: Option<String>,
    /// Está sendo arrastado para cá e ainda não foi solto
    guest: bool,
    /// 0 fora, 1 no lugar
    show: Spring,
    /// Quanto falta para chegar ao lugar novo, em pontos
    slip: Spring,
    /// Distância até onde foi solto
    fly: (Spring, Spring),
    /// Ponteiro em cima
    over: Spring,
    /// Botão apertado
    push: Spring,
    /// Indicador: 0 fechado, 1 aberto, 2 em uso
    mark: Spring,
    /// Aparece aos poucos quando a imagem chega
    fade: Spring,
}

impl Item {
    fn new(kind: Kind, pin: Pin, name: &str, pinned: bool, show: Spring) -> Self {
        let zero = Spring::at(0.0);
        // Sem imagem para esperar, já nasce pronto
        let ready = matches!(kind, Kind::Line | Kind::Add | Kind::Done);
        Item {
            kind,
            name: name.into(),
            pin,
            pinned,
            windows: vec![],
            icon: None,
            loaded: ready,
            bounce: 0.0,
            gone: false,
            missing: 0,
            seen: None,
            guest: false,
            show,
            slip: zero,
            fly: (zero, zero),
            over: zero,
            push: zero,
            mark: zero,
            fade: Spring::at(ready as i32 as f32),
        }
    }

    /// Já tem o que mostrar?
    pub fn ready(&self) -> bool {
        self.loaded && (self.icon.is_some() || matches!(self.kind, Kind::Line | Kind::Add | Kind::Done))
    }

    /// Fixado, mas o programa saiu do PC. Fica guardado sem aparecer: se voltar, volta para o mesmo lugar.
    fn absent(&self) -> bool {
        self.pinned && self.gone
    }

    /// Pode ser mudado de lugar, renomeado e removido.
    pub fn editable(&self) -> bool {
        self.pinned && !self.gone
    }

    fn springs(&mut self) -> [(&mut Spring, f32, bool); 8] {
        // (mola, rapidez, pode balançar)
        [
            (&mut self.show, 17.0, true),
            (&mut self.slip, 19.0, true),
            (&mut self.fly.0, 20.0, true),
            (&mut self.fly.1, 20.0, true),
            (&mut self.over, 24.0, true),
            (&mut self.push, 34.0, true),
            (&mut self.mark, 20.0, false),
            (&mut self.fade, 18.0, false),
        ]
    }
}

/// Aumento de um ícone com a opção "Força do efeito" em 100%
const GROW: f32 = 1.0;
/// Alcance da onda, em ícones para cada lado
const REACH: f32 = 2.5;
const JUMP: f32 = 0.62;
/// Duração de um pulo
const BEAT: f32 = 0.52;
/// Conferências sem achar o programa até o ícone sair: uma só pode ter caído no meio de uma atualização
const LOST: u8 = 2;
pub const TRASH: &str = "shell:RecycleBinFolder";
const START: &str = "inicio";

struct Cell {
    /// Pedaço do Dock que é deste ícone
    left: f32,
    width: f32,
    /// Meio e lado do ícone, já com o aumento
    mid: f32,
    side: f32,
}

/// Medidas de um quadro.
struct Layout {
    pill: Rect,
    cells: Vec<Cell>,
    /// Altura em que os ícones se apoiam
    floor: f32,
}

struct Drag {
    id: String,
    from: (f32, f32),
    /// Do meio do ícone até o ponteiro
    grab: (f32, f32),
    at: (f32, f32),
    moving: bool,
    /// Longe o bastante para ser removido
    out: bool,
}

/// O que o botão do mouse acabou de fazer.
#[derive(Clone, PartialEq, Debug)]
pub enum Release {
    None,
    Click(usize),
    /// O "menos" do modo de edição
    Remove(usize),
    Moved,
    /// Arrastado para fora
    Thrown(usize),
}

pub struct Dock {
    pub s: Surface,
    reserve: Option<Reserve>,
    pub items: Vec<Item>,
    /// Escala da tela
    k: f32,
    /// Lado de um ícone parado: o escolhido, ou menos se o Dock não couber na tela
    unit: f32,
    cfg: Config,
    style: Style,
    feel: Feel,
    loader: Loader,
    /// Conferência dos programas em andamento, noutra linha de execução
    looking: Option<Receiver<Vec<(String, String, State)>>>,
    pub mouse: Option<(f32, f32)>,
    /// O ponteiro, na horizontal, alisado: o mouse manda posições aos trancos. Quando ele sai, fica no
    /// último lugar, e os ícones encolhem ali mesmo
    glide: Spring,
    hover: Spring,
    /// 0 à vista, 1 escondido
    slide: Spring,
    tip: Option<(String, Spring)>,
    drag: Option<Drag>,
    /// Algo vindo de fora está em cima: o ícone que vai receber, se for um, e desde quando
    into: Option<(String, Instant)>,
    visiting: bool,
    /// O ponteiro parou com algo na mão em cima de um programa aberto: a janela dele deve vir para a frente
    pub spring: Option<HWND>,
    pub editing: bool,
    wobble: Spring,
    clock: f32,
    /// Um menu dele está aberto: não se esconde
    pub hold: bool,
    /// O menu Iniciar está aberto: os dois ficam à vista juntos
    pub with_menu: bool,
    /// Quando o ponteiro encostado embaixo o chamou
    called: Option<Instant>,
    /// Desde quando o ponteiro está encostado embaixo
    resting: Option<Instant>,
    /// Um vídeo tomou a tela: ele se esconde mesmo sem essa opção
    away: bool,
    /// Onde o quadro é montado antes de ir para a janela
    page: Vec<u32>,
    pub dirty: bool,
}

impl Dock {
    pub fn new(cfg: &Config, k: f32) -> windows::core::Result<Self> {
        Ok(Self::on(Surface::new(crate::class(), "Prism Shell Dock")?, cfg, k))
    }

    fn on(s: Surface, cfg: &Config, k: f32) -> Self {
        let mut d = Dock {
            s,
            reserve: None,
            items: vec![],
            k,
            unit: 0.0,
            cfg: cfg.clone(),
            style: cfg.style(),
            feel: cfg.feel(),
            loader: Loader::new(),
            looking: None,
            mouse: None,
            glide: Spring::at(0.0),
            hover: Spring::at(0.0),
            // Entra em cena subindo
            slide: Spring::from(1.0, 0.0),
            tip: None,
            drag: None,
            into: None,
            visiting: false,
            spring: None,
            editing: false,
            wobble: Spring::at(0.0),
            clock: 0.0,
            hold: false,
            with_menu: false,
            called: None,
            resting: None,
            away: false,
            page: vec![],
            dirty: true,
        };
        for p in cfg.pins.iter().flatten() {
            let item = d.item_of(p.clone(), true, Spring::at(1.0));
            d.items.push(item);
        }
        d.fixtures(Spring::at(1.0));
        d.place();
        d
    }

    fn item_of(&self, pin: Pin, pinned: bool, show: Spring) -> Item {
        let kind = if pin.is_line() { Kind::Line } else { Kind::App };
        let stem = std::path::Path::new(&pin.launch).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // Até o nome de verdade chegar
        let name = if kind == Kind::Line { "Divisória".into() } else if pin.name.is_empty() { stem } else { pin.name.clone() };
        Item::new(kind, pin, &name, pinned, show)
    }

    /// Põe ou tira as peças que são do próprio Dock, conforme as opções.
    fn fixtures(&mut self, show: Spring) {
        let want = [
            (Kind::Start, self.cfg.on.start, Pin::new(START, ""), "Iniciar"),
            (Kind::Add, self.editing, Pin::new("editar:mais", ""), "Adicionar ao Dock"),
            (Kind::Done, self.editing, Pin::new("editar:pronto", ""), "Concluir a edição"),
            (Kind::Line, self.cfg.on.trash, Pin::new(LINE, ""), ""),
            (Kind::Trash, self.cfg.on.trash, Pin::new(TRASH.to_lowercase(), TRASH), "Lixeira"),
        ];
        for (kind, on, pin, name) in want {
            let at = self.items.iter().position(|i| i.pin.id == pin.id);
            match at {
                Some(at) => {
                    self.items[at].gone = !on;
                    self.items[at].show.to = on as i32 as f32;
                }
                None if on => {
                    let id = pin.id.clone();
                    let item = Item::new(kind, pin, name, false, show);
                    let to = if kind == Kind::Start { 0 } else { self.items.iter().position(|i| rank(i) > rank(&item)).unwrap_or(self.items.len()) };
                    self.items.insert(to, item);
                    if kind == Kind::Start {
                        self.draw_start();
                    }
                    self.load(&id);
                }
                None => {}
            }
        }
        self.dirty = true;
    }

    // ---------- medidas ----------

    fn unit(&self) -> f32 {
        self.unit
    }

    /// O maior ícone com que tudo cabe na tela, sem passar do tamanho escolhido.
    fn fit(&self) -> f32 {
        let gap = self.cfg.n.gap as f32 / 100.0;
        let cells: f32 = self.items.iter().filter(|i| !i.gone).map(|i| if i.kind == Kind::Line { 0.24 } else { 1.0 } + gap).sum();
        let ends = (0.20 - gap / 2.0).max(0.10) * 2.0;
        let room = screen().0 as f32 - 24.0 * self.k;
        (self.cfg.n.size as f32 * self.k).round().min((room / (cells + ends)).floor()).max(16.0)
    }

    fn gap(&self) -> f32 {
        (self.unit() * self.cfg.n.gap as f32 / 100.0).round()
    }

    /// Folga entre os ícones e a borda do vidro.
    fn pad(&self) -> f32 {
        (self.unit() * 0.20).round()
    }

    /// Distância da borda da tela.
    fn margin(&self) -> f32 {
        (self.cfg.n.margin as f32 * self.k).round()
    }

    fn pill_h(&self) -> f32 {
        self.unit() + self.pad() * 2.0
    }

    /// Quanto o ícone apontado cresce, de 0 a 1,2.
    fn power(&self) -> f32 {
        self.cfg.n.grow as f32 / 100.0 * GROW
    }

    fn grows(&self) -> bool {
        self.cfg.n.hover <= 1 && self.cfg.n.grow > 0
    }

    /// Espaço acima do vidro para o ícone crescer, pular e mostrar o nome.
    fn head(&self) -> f32 {
        self.unit() * if self.grows() { self.power().max(JUMP) } else { JUMP } + 44.0 * self.k
    }

    fn icon_sizes(&self) -> (i32, i32) {
        let unit = self.unit() as i32;
        let big = self.unit() * if self.grows() { 1.0 + self.power() } else { 1.12 };
        // Par, para a versão com metade do tamanho ficar exata
        // Antes da primeira medida ainda não há tamanho nenhum
        (((big / 2.0).ceil() as i32 * 2).clamp(unit.max(2), 256.max(unit)), unit.max(2))
    }

    fn width_of(&self, i: &Item) -> f32 {
        let full = if i.kind == Kind::Line { (self.unit() * 0.24).round() + self.gap() } else { self.unit() + self.gap() };
        full * i.show.x.max(0.0)
    }

    /// Folga nas pontas: a primeira célula já traz metade do espaço entre ícones.
    fn end(&self) -> f32 {
        (self.pad() - self.gap() / 2.0).max(self.unit() * 0.10).round()
    }

    /// Reserva a faixa de baixo e põe a janela no lugar.
    pub fn place(&mut self) {
        let (sw, sh) = screen();
        let sizes = self.icon_sizes();
        self.unit = self.fit();
        if self.icon_sizes() != sizes {
            self.load_all();
        }
        let need = (self.pill_h() + self.margin() + 4.0 * self.k).round() as i32;
        let bottom = if self.cfg.on.autohide {
            self.reserve = None;
            sh
        } else {
            self.reserve.get_or_insert_with(|| Reserve::new(self.s.hwnd)).set(false, need).bottom
        };
        // Folga para a onda e para mais alguns ícones: mudar o tamanho da janela a cada um que entra custaria caro
        let cell = self.unit() + self.gap();
        let full: f32 = self.items.iter().filter(|i| !i.absent()).map(|i| if i.kind == Kind::Line { cell * 0.5 } else { cell }).sum::<f32>() + self.end() * 2.0;
        let more = if self.grows() { self.unit() * self.power() * 2.8 } else { 0.0 } + 150.0 * self.k;
        let step = cell * 4.0;
        let w = (((full + more) / step).ceil() * step).ceil() as i32;
        let w = ((w + 1) / 2 * 2).min(sw);
        let h = (self.head() + self.pill_h() + self.margin()).ceil() as i32;
        let x = match self.cfg.n.place {
            0 => 0,
            1 => (sw - w) / 2,
            _ => sw - w,
        };
        self.s.place(x, bottom - h, w, h);
        self.dirty = true;
    }

    /// Largura do vidro, sem o aumento do ponteiro.
    fn total(&self) -> f32 {
        self.items.iter().map(|i| self.width_of(i)).sum::<f32>() + self.end() * 2.0
    }

    /// Onde o vidro começa, sem o aumento do ponteiro.
    fn base(&self) -> f32 {
        let w = self.s.out.w as f32;
        let side = (12.0 * self.k).round();
        match self.cfg.n.place {
            0 => side,
            1 => {
                // Uma largura ímpar pararia no meio de um ponto da tela, e tudo sairia borrado
                let odd: f32 = self.items.iter().filter(|i| !i.gone).map(|i| if i.kind == Kind::Line { (self.unit * 0.24).round() + self.gap() } else { self.unit + self.gap() }).sum();
                (w - self.total()) / 2.0 + (odd as i32 % 2) as f32 / 2.0
            }
            _ => w - self.total() - side,
        }
    }

    /// Onde cada célula começa, sem o aumento do ponteiro.
    fn lefts(&self) -> Vec<f32> {
        let mut x = self.base() + self.end();
        self.items
            .iter()
            .map(|i| {
                let left = x + i.slip.x;
                x += self.width_of(i);
                left
            })
            .collect()
    }

    fn layout(&self) -> Layout {
        self.layout_at(self.slide.x)
    }

    /// `slide`: 0 com o Dock à vista, 1 com ele escondido.
    fn layout_at(&self, slide: f32) -> Layout {
        let (unit, gap) = (self.unit(), self.gap());
        let lefts = self.lefts();
        let widths: Vec<f32> = self.items.iter().map(|i| self.width_of(i)).collect();
        let reach = REACH * (unit + gap);
        let at = self.glide.x;
        let scale = |i: usize| {
            let item = &self.items[i];
            if matches!(item.kind, Kind::Line) {
                return 1.0;
            }
            match self.cfg.n.hover {
                0 => {
                    let d = ((at - lefts[i] - widths[i] / 2.0).abs() / reach).min(1.0);
                    let c = (d * std::f32::consts::FRAC_PI_2).cos();
                    1.0 + self.power() * self.hover.x * c * c
                }
                1 => 1.0 + self.power() * item.over.x,
                // Nos outros efeitos ele só responde de leve
                2 | 3 => 1.0 + 0.07 * item.over.x,
                _ => 1.0,
            }
        };
        // Só quem cresce de verdade empurra os vizinhos; uma resposta leve não mexe no resto da barra
        let push = if self.grows() { 1.0 } else { 0.0 };
        let mores: Vec<f32> = (0..self.items.len()).map(|i| (scale(i) - 1.0) * unit * self.items[i].show.x.max(0.0) * push).collect();
        let total = self.total();
        let extra: f32 = mores.iter().sum();
        let base = self.base();
        // Quanto do aumento vai para a esquerda. Tem que ser uma conta lisa: se cada ícone cruzado mudasse a
        // divisão, a barra inteira balançaria debaixo do ponteiro
        let anchor = extra * if self.cfg.n.hover == 0 { wave(base + self.end(), base + total - self.end(), at, reach) } else { 0.5 };
        // Encostado num lado da tela, não pode passar dela
        let side = 6.0 * self.k;
        let anchor = match self.cfg.n.place {
            0 => anchor.min(base - side),
            1 => anchor,
            _ => anchor.max(extra - (12.0 * self.k - side)),
        };
        let top = self.s.out.h as f32 - self.margin() - self.pill_h() + slide * (self.pill_h() + self.margin() + 6.0 * self.k);
        // Com um espaço ímpar, o ícone parado cairia no meio de um ponto
        let nudge = (gap / 2.0).fract();
        let mut pushed = -anchor;
        let cells = (0..self.items.len())
            .map(|i| {
                let (left, width) = (lefts[i] + pushed, widths[i] + mores[i]);
                pushed += mores[i];
                let side = if self.items[i].kind == Kind::Line { unit } else { unit * scale(i) } * self.items[i].show.x.max(0.0);
                Cell { left, width, mid: left + width / 2.0 - nudge, side }
            })
            .collect();
        Layout { pill: Rect { x: base - anchor, y: top, w: total + extra, h: self.pill_h() }, cells, floor: top + self.pad() + unit }
    }

    /// Altura da tela em que o Dock começa, quando está à vista.
    pub fn top(&self) -> i32 {
        self.s.y + (self.s.out.h as f32 - self.margin() - self.pill_h()) as i32
    }

    /// De onde sai o menu de um ícone, na tela: o meio dele, um pouco acima do Dock.
    pub fn anchor(&self, at: usize) -> (i32, i32) {
        let l = self.layout();
        let mid = l.cells.get(at).map_or(l.pill.x + l.pill.w / 2.0, |c| c.mid);
        (self.s.x + mid as i32, self.top() - (10.0 * self.k) as i32)
    }

    /// Linhas da janela que interessam ao vidro parado.
    pub fn rows(&self) -> std::ops::Range<i32> {
        self.head() as i32..self.s.out.h
    }

    /// Onde fica o meio de cada ícone na tela, com o ponteiro longe.
    pub fn spots(&self) -> Vec<(String, i32, i32)> {
        let y = self.top() + (self.pill_h() / 2.0) as i32;
        let mid = |i: &Item, left: f32| self.s.x + (left + self.width_of(i) / 2.0) as i32;
        self.items.iter().zip(self.lefts()).filter(|(i, _)| !(i.absent() && i.show.done())).map(|(i, left)| (i.pin.id.clone(), mid(i, left), y)).collect()
    }

    /// Um vídeo tomou a tela, ou acabou. A espera do ponteiro na borda recomeça do zero.
    pub fn step_aside(&mut self, on: bool) {
        (self.away, self.resting, self.dirty) = (on, None, true);
    }

    /// Só para os testes: onde o vidro começa, a largura dele, a altura, e o meio e o lado de cada ícone.
    pub fn trace(&self) -> (f32, f32, f32, Vec<(f32, f32)>) {
        let l = self.layout();
        (l.pill.x, l.pill.w, l.pill.y, l.cells.iter().map(|c| (c.mid, c.side)).collect())
    }

    /// Sai da tela quando não está em uso?
    fn tucks(&self) -> bool {
        self.cfg.on.autohide || self.away
    }

    /// Todo escondido: nada para desenhar nem para acompanhar atrás.
    pub fn hidden(&self) -> bool {
        self.slide.x >= 0.999
    }

    // ---------- imagens ----------

    fn load(&self, id: &str) {
        let Some(i) = self.items.iter().find(|i| i.pin.id == id) else { return };
        if matches!(i.kind, Kind::App | Kind::Trash) {
            let (size, rest) = self.icon_sizes();
            self.loader.ask(Job { key: i.pin.id.clone(), target: i.pin.launch.clone(), image: i.pin.icon.clone(), size, rest, named: true });
        }
    }

    fn load_all(&mut self) {
        let ids: Vec<String> = self.items.iter().map(|i| i.pin.id.clone()).collect();
        ids.iter().for_each(|id| self.load(id));
        self.draw_start();
    }

    /// O quadrado colorido do menu, desenhado aqui mesmo nos dois tamanhos.
    fn draw_start(&mut self) {
        let (size, rest) = self.icon_sizes();
        if let Some(i) = self.items.iter_mut().find(|i| i.kind == Kind::Start) {
            i.icon = Some(Icon::new(size, start_px(size)).with_rest(rest, start_px(rest)));
            i.loaded = true;
            i.fade.jump(1.0);
        }
    }

    /// Põe nos lugares o que as outras linhas terminaram. Devolve se algum fixado passou a abrir por outro caminho.
    pub fn tend(&mut self) -> bool {
        let (size, _) = self.icon_sizes();
        for l in self.loader.take() {
            self.receive(l, size);
        }
        match self.looking.as_ref().map(|l| l.try_recv()) {
            Some(Ok(all)) => {
                self.looking = None;
                self.learn(all)
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.looking = None;
                false
            }
            _ => false,
        }
    }

    /// Pede para conferir se os programas ainda estão no PC e se mudaram. A resposta chega depois, em `tend`.
    pub fn look_over(&mut self) {
        if self.looking.is_none() {
            let apps = self.items.iter().filter(|i| i.kind == Kind::App && !i.guest && !i.pin.launch.is_empty());
            self.looking = Some(crate::apps::states(apps.map(|i| (i.pin.id.clone(), i.pin.launch.clone())).collect()));
        }
    }

    /// Usa o que a conferência achou. Quem sumiu sai na próxima atualização da lista.
    fn learn(&mut self, all: Vec<(String, String, State)>) -> bool {
        let (mut again, mut moved) = (vec![], false);
        for (id, launch, state) in all {
            // Pode ter mudado enquanto era conferido
            let Some(i) = self.items.iter_mut().find(|i| i.pin.id == id && i.pin.launch == launch) else { continue };
            let back = i.missing >= LOST;
            match state {
                State::There(now) => {
                    i.missing = 0;
                    if i.seen.as_ref().is_some_and(|was| *was != now) || back {
                        again.push(id);
                    }
                    i.seen = Some(now);
                }
                State::Moved(to) => {
                    (i.missing, i.seen, i.pin.launch) = (0, None, to);
                    moved |= i.pinned;
                    again.push(id);
                }
                State::Missing => i.missing = (i.missing + 1).min(LOST),
                State::Unknown => {}
            }
        }
        again.iter().for_each(|id| self.load(id));
        moved
    }

    fn receive(&mut self, l: crate::apps::Loaded, size: i32) {
        // Pedida antes de mudar o tamanho: a nova já vem
        if l.size != size {
            return;
        }
        let Some(i) = self.items.iter_mut().find(|i| i.pin.id == l.key) else { return };
        // Lido no meio de uma atualização pode vir vazio: vale o que já estava
        i.icon = l.icon.or(i.icon.take());
        i.loaded = true;
        i.fade.to = 1.0;
        if i.kind == Kind::App {
            i.name = if i.pin.name.is_empty() { l.name } else { i.pin.name.clone() };
        }
        self.dirty = true;
    }

    /// Só para os testes: espera todas as imagens pedidas.
    pub fn wait_loaded(&mut self) {
        let (size, _) = self.icon_sizes();
        while self.items.iter().any(|i| !i.loaded) {
            let Some(l) = self.loader.wait() else { return };
            self.receive(l, size);
        }
    }

    pub fn reload_trash(&mut self) {
        self.load(&TRASH.to_lowercase());
    }

    // ---------- configurações ----------

    /// Usa opções novas sem montar tudo de novo.
    pub fn apply(&mut self, cfg: &Config) {
        let sizes = self.icon_sizes();
        self.cfg = cfg.clone();
        (self.style, self.feel) = (cfg.style(), cfg.feel());
        self.fixtures(Spring::from(0.0, 1.0));
        // Um efeito que cresce mais pede imagens maiores, mesmo com o ícone do mesmo tamanho
        if self.icon_sizes() != sizes {
            self.load_all();
        }
        self.place();
    }

    /// Entra ou sai do modo de edição.
    pub fn edit(&mut self, on: bool) {
        self.editing = on;
        self.fixtures(Spring::from(0.0, 1.0));
        self.wobble.to = on as i32 as f32;
        self.place();
    }

    // ---------- lista ----------

    fn index(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|i| i.pin.id == id)
    }

    /// Faz uma mudança na ordem com os ícones deslizando do lugar antigo para o novo.
    fn shuffle(&mut self, change: impl FnOnce(&mut Self)) {
        let before: HashMap<String, f32> = self.items.iter().map(|i| i.pin.id.clone()).zip(self.lefts()).collect();
        change(self);
        let after = self.lefts();
        for (i, now) in self.items.iter_mut().zip(after) {
            if let Some(was) = before.get(&i.pin.id) {
                i.slip.x += was - now;
                i.slip.to = 0.0;
            }
        }
        self.dirty = true;
    }

    /// Lugar de um programa novo: depois dos fixados ou depois de tudo que está aberto.
    fn slot(&self, pinned: bool) -> usize {
        let want = if pinned { 1 } else { 2 };
        self.items.iter().rposition(|i| rank(i) <= want).map_or(0, |p| p + 1)
    }

    /// Atualiza as janelas de cada programa. `front` é o que está em uso.
    pub fn sync(&mut self, open: &[(HWND, Owner)], front: &str) {
        let before: Vec<(usize, bool)> = self.items.iter().map(|i| (i.windows.len(), i.gone)).collect();
        let absent = self.items.iter().filter(|i| i.absent()).count();
        for i in &mut self.items {
            i.windows.clear();
        }
        for (hwnd, own) in open {
            let at = match self.items.iter().position(|i| i.kind == Kind::App && i.pin.id == own.id) {
                Some(at) => at,
                None => {
                    let at = self.slot(false);
                    let item = self.item_of(Pin::new(&own.id, &own.launch), false, Spring::from(0.0, 1.0));
                    self.items.insert(at, item);
                    self.load(&own.id);
                    at
                }
            };
            self.items[at].windows.push(*hwnd);
        }
        for i in self.items.iter_mut().filter(|i| i.kind == Kind::App) {
            let open = !i.windows.is_empty();
            i.gone = !open && !i.guest && (!i.pinned || i.missing >= LOST);
            i.show.to = if i.gone { 0.0 } else { 1.0 };
            i.mark.to = if !open { 0.0 } else if i.pin.id == front { 2.0 } else { 1.0 };
            // Abriu: termina o movimento atual e para
            if (open && i.bounce > BEAT) || i.gone {
                i.bounce %= BEAT;
            }
        }
        #[cfg(debug_assertions)]
        if std::env::var_os("PRISM_SHELL_LISTA").is_some() && before.len() != self.items.len() {
            eprintln!("{:?}", self.items.iter().map(|i| (&i.pin.id, i.windows.len())).collect::<Vec<_>>());
        }
        let after: Vec<(usize, bool)> = self.items.iter().map(|i| (i.windows.len(), i.gone)).collect();
        if before.len() != after.len() || absent != self.items.iter().filter(|i| i.absent()).count() {
            self.place();
        }
        self.dirty |= before != after;
    }

    pub fn pins(&self) -> Vec<Pin> {
        self.items.iter().filter(|i| i.pinned).map(|i| i.pin.clone()).collect()
    }

    /// Fixa um programa que já está no Dock, ou deixa de fixar.
    pub fn set_pinned(&mut self, at: usize, on: bool) {
        if !on && self.items[at].windows.is_empty() {
            // Fechado e solto: encolhe até sumir, sem sair do lugar
            let i = &mut self.items[at];
            (i.pinned, i.gone, i.show.to) = (false, true, 0.0);
            self.dirty = true;
            return;
        }
        self.shuffle(|d| {
            let mut item = d.items.remove(at);
            (item.pinned, item.gone, item.show.to) = (on, false, 1.0);
            // Fixados ficam juntos, antes dos que só estão abertos
            let to = d.slot(on);
            d.items.insert(to, item);
        });
    }

    /// Acrescenta um ícone fixado, no fim ou perto de um ponto da janela.
    pub fn add(&mut self, pin: Pin, x: Option<f32>) {
        let near = x.map(|x| {
            let l = self.layout();
            l.cells.iter().position(|c| x < c.mid).unwrap_or(self.items.len())
        });
        let first = self.items.iter().position(|i| rank(i) >= 1).unwrap_or(self.items.len());
        self.shuffle(|d| {
            // Já está no Dock: só passa a ser fixo, no lugar pedido
            let mut item = match d.index(&pin.id) {
                Some(at) => d.items.remove(at),
                None => d.item_of(pin.clone(), true, Spring::from(0.0, 1.0)),
            };
            (item.pinned, item.gone, item.missing, item.show.to) = (true, false, 0, 1.0);
            let last = d.slot(true);
            d.items.insert(near.unwrap_or(last).clamp(first.min(last), last), item);
        });
        self.load(&pin.id);
        self.place();
    }

    // ---------- coisas que vêm de fora ----------

    /// O ponto da tela está no Dock?
    pub fn covers(&self, x: i32, y: i32) -> bool {
        !self.hidden() && self.over((x - self.s.x) as f32, (y - self.s.y) as f32)
    }

    /// Onde cada ícone pode receber um arquivo.
    pub fn zones(&self) -> Vec<Zone> {
        let top = self.s.y + self.layout_at(0.0).pill.y as i32;
        let takes = |i: &Item| matches!(i.kind, Kind::App | Kind::Trash) && !i.gone && !i.guest && !i.pin.launch.is_empty();
        // Uma sobra dos dois lados fica para pôr algo entre os ícones
        let half = self.unit() * 0.30;
        let zone = |(i, mid): (&Item, f32)| {
            let x = self.s.x as f32 + mid;
            Zone { id: i.pin.id.clone(), target: i.pin.launch.clone(), x: ((x - half) as i32, (x + half) as i32), top }
        };
        self.items.iter().zip(self.settled()).filter(|(i, _)| takes(i)).map(zone).collect()
    }

    /// Meio de cada ícone quando tudo parar de se mexer. Com algo na mão é o que vale: um ícone que desliza por
    /// baixo do ponteiro não pode contar como escolhido.
    fn settled(&self) -> Vec<f32> {
        let wide = |i: &Item| if i.gone { 0.0 } else { (if i.kind == Kind::Line { (self.unit * 0.24).round() } else { self.unit }) + self.gap() };
        let total = self.items.iter().map(wide).sum::<f32>() + self.end() * 2.0;
        let (w, side) = (self.s.out.w as f32, (12.0 * self.k).round());
        let base = match self.cfg.n.place {
            0 => side,
            1 => (w - total) / 2.0,
            _ => w - total - side,
        };
        let mut x = base + self.end();
        self.items
            .iter()
            .map(|i| {
                x += wide(i);
                x - wide(i) / 2.0
            })
            .collect()
    }

    /// Lugar entre os fixados para algo solto neste ponto, sem contar o próprio visitante.
    fn place_for(&self, x: f32) -> usize {
        let mids = self.settled();
        let first = self.items.iter().position(|i| rank(i) >= 1).unwrap_or(self.items.len());
        let group = (first..self.items.len()).filter(|i| rank(&self.items[*i]) == 1 && !self.items[*i].guest);
        group.filter(|i| x >= mids[*i]).count() + first
    }

    /// Algo passa por cima. Entre dois ícones, `pin` já aparece no lugar em que ficaria.
    pub fn visit(&mut self, pin: Option<&Pin>, x: i32, into: Option<&str>) {
        let x = (x - self.s.x) as f32;
        (self.visiting, self.dirty) = (true, true);
        if self.into.as_ref().map(|i| &*i.0) != into {
            self.into = into.map(|i| (i.to_string(), Instant::now()));
        }
        let known = pin.is_some_and(|p| self.items.iter().any(|i| i.pin.id == p.id && i.pinned && !i.gone));
        let Some(pin) = pin.filter(|_| !known) else { return self.unguest() };
        if into.is_some() {
            // O espaço aberto fica onde está: fechá-lo tiraria o ícone escolhido de baixo do ponteiro
            return;
        }
        let to = self.place_for(x);
        match self.items.iter().position(|i| i.guest) {
            Some(at) if self.items[at].pin.id == pin.id => {
                (self.items[at].gone, self.items[at].show.to) = (false, 1.0);
                if to != at {
                    self.shuffle(|d| {
                        let item = d.items.remove(at);
                        d.items.insert(to, item);
                    });
                }
            }
            _ => {
                self.unguest();
                // Aberto sem estar fixado: ele mesmo vira o visitante, em vez de aparecer duas vezes
                let mut item = match self.items.iter().position(|i| i.pin.id == pin.id) {
                    Some(at) => self.items.remove(at),
                    None => self.item_of(pin.clone(), false, Spring::from(0.0, 1.0)),
                };
                (item.guest, item.gone, item.show.to) = (true, false, 1.0);
                let to = self.place_for(x).min(self.items.len());
                self.items.insert(to, item);
                self.load(&pin.id);
                self.place();
            }
        }
    }

    /// O visitante vai embora: se era um programa aberto, volta para o grupo dele.
    fn unguest(&mut self) {
        let Some(at) = self.items.iter().position(|i| i.guest) else { return };
        self.items[at].guest = false;
        self.set_pinned(at, false);
    }

    /// Saiu sem soltar.
    pub fn visit_over(&mut self) {
        self.unguest();
        (self.visiting, self.into, self.dirty) = (false, None, true);
        self.mouse = None;
    }

    /// Soltou entre os ícones: ficam todos, a partir do lugar do primeiro.
    pub fn welcome(&mut self, pins: &[Pin], x: i32) {
        let into = self.into.take();
        self.visiting = false;
        self.dirty = true;
        if into.is_some() {
            return self.unguest();
        }
        let x = (x - self.s.x) as f32;
        let mut to = self.items.iter().position(|i| i.guest).unwrap_or_else(|| self.place_for(x));
        for p in pins {
            self.shuffle(|d| {
                let mut item = match d.index(&p.id) {
                    Some(at) => {
                        if at < to {
                            to -= 1;
                        }
                        d.items.remove(at)
                    }
                    None => d.item_of(p.clone(), true, Spring::from(0.0, 1.0)),
                };
                (item.pinned, item.guest, item.gone, item.missing, item.show.to) = (true, false, false, 0, 1.0);
                to = to.min(d.items.len());
                d.items.insert(to, item);
                to += 1;
            });
            self.load(&p.id);
        }
        self.place();
    }

    /// Divisória nova, com um número que ainda não existe.
    pub fn add_line(&mut self) {
        let n = (1..).find(|n| self.index(&format!("{LINE}{n}")).is_none()).unwrap_or(0);
        self.add(Pin::new(format!("{LINE}{n}"), ""), None);
    }

    /// Muda o nome ou a imagem de um ícone; vazio volta ao original.
    pub fn customize(&mut self, id: &str, name: Option<String>, icon: Option<String>) {
        let Some(at) = self.index(id) else { return };
        let i = &mut self.items[at];
        if let Some(n) = name {
            i.pin.name = n.trim().into();
            if !i.pin.name.is_empty() {
                i.name = i.pin.name.clone();
            }
        }
        if let Some(p) = icon {
            i.pin.icon = p;
        }
        self.load(id);
        self.dirty = true;
    }

    // ---------- mouse ----------

    /// Ícone embaixo de um ponto. A coluna inteira conta, até a borda da tela.
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        // Enquanto ele sobe ou desce, vale o lugar de quando está à vista: senão o ponteiro que acabou de
        // chamá-lo ficaria de fora, e ele se esconderia de novo
        let l = self.layout_at(0.0);
        let hit = |i: usize| {
            let (item, c) = (&self.items[i], &l.cells[i]);
            let own_line = item.kind == Kind::Line && !item.pinned;
            !item.gone && !item.guest && !own_line && x >= c.left && x < c.left + c.width && y >= (l.floor - c.side).min(l.pill.y)
        };
        (0..self.items.len()).find(|i| hit(*i))
    }

    /// O "menos" no canto de um ícone, no modo de edição.
    fn badge(&self, l: &Layout, i: usize) -> Option<((f32, f32), f32)> {
        let (item, c) = (&self.items[i], &l.cells[i]);
        let r = self.unit() * 0.19;
        (self.wobble.x > 0.01 && item.editable()).then(|| ((c.mid - if item.kind == Kind::Line { 0.0 } else { c.side * 0.38 }, l.floor - self.unit() * 0.92), r))
    }

    fn over(&self, x: f32, y: f32) -> bool {
        let l = self.layout_at(0.0);
        // Até a borda da tela: não é preciso mirar
        let wide = Rect { h: self.s.out.h as f32 - l.pill.y, ..l.pill };
        wide.has(x, y) || self.at(x, y).is_some_and(|i| y >= l.floor - l.cells[i].side)
    }

    /// O efeito segue o ponteiro; se ele acabou de entrar, já nasce no lugar certo.
    fn aim(&mut self, x: f32) {
        if self.hover.x < 0.02 {
            self.glide.jump(x);
        }
        self.glide.to = x;
    }

    pub fn moved(&mut self, x: f32, y: f32) {
        self.mouse = (self.over(x, y) || self.drag.is_some()).then_some((x, y));
        if self.mouse.is_some() && !self.drag.as_ref().is_some_and(|d| d.moving) {
            self.aim(x);
        }
        self.dragging(x, y);
        self.dirty = true;
    }

    fn dragging(&mut self, x: f32, y: f32) {
        let (k, unit) = (self.k, self.unit());
        let Some(mut d) = self.drag.take() else { return };
        let Some(from) = self.index(&d.id) else { return };
        d.at = (x, y);
        let mut from = from;
        let can = self.items[from].kind == Kind::App || self.items[from].editable();
        if !d.moving && can && (x - d.from.0).hypot(y - d.from.1) > 7.0 * k {
            d.moving = true;
            // Aberto sem estar fixado: arrastar é querer que ele fique
            if !self.items[from].pinned {
                self.set_pinned(from, true);
                from = self.index(&d.id).unwrap_or(from);
            }
        }
        if d.moving {
            let l = self.layout();
            d.out = y < l.pill.y - unit * 0.55;
            // Passou do meio de outro fixado: troca de lugar com ele
            let over = |c: &Cell| x >= c.left && x < c.left + c.width;
            let to = l.cells.iter().position(over).filter(|to| !d.out && *to != from && self.items[*to].editable());
            if let Some(to) = to {
                let past = if to > from { x > l.cells[to].mid } else { x < l.cells[to].mid };
                // Depois de trocar, só vale trocar de novo com o próximo
                if past {
                    self.shuffle(|d| {
                        let item = d.items.remove(from);
                        d.items.insert(to, item);
                    });
                }
            }
        }
        self.drag = Some(d);
    }

    pub fn left(&mut self) {
        if self.drag.is_none() {
            self.mouse = None;
            self.dirty = true;
        }
    }

    pub fn press(&mut self, x: f32, y: f32) {
        self.dirty = true;
        let Some(at) = self.at(x, y) else { return };
        let l = self.layout();
        let c = &l.cells[at];
        self.drag = Some(Drag { id: self.items[at].pin.id.clone(), from: (x, y), grab: (x - c.mid, y - (l.floor - c.side / 2.0)), at: (x, y), moving: false, out: false });
        self.items[at].push.to = 1.0;
    }

    pub fn release(&mut self) -> Release {
        self.dirty = true;
        for i in &mut self.items {
            i.push.to = 0.0;
        }
        let Some(d) = self.drag.take() else { return Release::None };
        let Some(at) = self.index(&d.id) else { return Release::None };
        // Soltou longe do Dock: o ponteiro já não está nele
        if !self.over(d.at.0, d.at.1) {
            self.mouse = None;
        }
        if !d.moving {
            // Apertou num ícone e soltou em outro lugar: desistiu
            if self.at(d.at.0, d.at.1) != Some(at) {
                return Release::None;
            }
            let l = self.layout();
            let hit = self.badge(&l, at).is_some_and(|((bx, by), r)| (d.from.0 - bx).hypot(d.from.1 - by) <= r * 1.35);
            return if hit { Release::Remove(at) } else { Release::Click(at) };
        }
        // Solto: volta voando do ponteiro para o lugar
        let l = self.layout();
        let home = (l.cells[at].mid, l.floor - l.cells[at].side / 2.0);
        let i = &mut self.items[at];
        i.fly = (Spring::from(d.at.0 - d.grab.0 - home.0, 0.0), Spring::from(d.at.1 - d.grab.1 - home.1, 0.0));
        if d.out {
            self.tip = None;
            Release::Thrown(at)
        } else {
            Release::Moved
        }
    }

    /// O botão foi solto fora ou a ação foi cancelada: nada muda.
    pub fn cancel(&mut self) {
        self.drag = None;
        self.items.iter_mut().for_each(|i| i.push.to = 0.0);
        self.dirty = true;
    }

    /// Ponteiro encostado embaixo da tela, na largura do Dock: ele sobe, se estiver escondido.
    pub fn peek(&mut self, x: i32, y: i32) {
        if y < screen().1 - 2 {
            self.resting = None;
            return;
        }
        let since = *self.resting.get_or_insert_with(Instant::now);
        // Num vídeo, o ponteiro passa pela borda a caminho dos botões dele: só vale quem para ali
        let enough = !self.away || since.elapsed() >= Duration::from_millis(280);
        if self.tucks() && self.slide.to > 0.5 && enough {
            let l = self.layout();
            let fx = (x - self.s.x) as f32;
            if fx >= l.pill.x && fx < l.pill.x + l.pill.w {
                self.mouse = Some((fx, self.s.out.h as f32 - 1.0));
                self.aim(fx);
                self.called = Some(Instant::now());
                self.dirty = true;
            }
        }
    }

    /// Confere se o ponteiro ainda está no Dock. O Windows só avisa a saída de quem entrou: um ponteiro que
    /// encosta embaixo e some depressa deixaria o Dock aberto para sempre.
    pub fn check(&mut self, over: bool) {
        let settling = self.called.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
        if !over && !settling && self.mouse.is_some() {
            self.left();
        }
    }

    // ---------- movimento ----------

    pub fn bounce(&mut self, at: usize) {
        if self.cfg.n.launch < 4 && !self.feel.off() {
            self.items[at].bounce = BEAT * 6.0;
            self.dirty = true;
        }
    }

    /// Anda com as animações. Devolve se algo se mexeu.
    pub fn step(&mut self, dt: f32) -> bool {
        let feel = self.feel;
        let moving_icon = self.drag.as_ref().is_some_and(|d| d.moving);
        let want = self.mouse.filter(|_| !moving_icon).and_then(|(x, y)| self.at(x, y));
        // Com algo na mão, a onda faria os ícones fugirem do ponteiro
        self.hover.to = (self.mouse.is_some() && !moving_icon && !self.editing && !self.visiting) as i32 as f32;
        if let Some((id, since)) = &mut self.into {
            moving_into(id, since, &self.items, &mut self.spring);
        }
        self.slide.to = (self.tucks() && self.mouse.is_none() && !self.hold && !self.with_menu && !self.visiting && !self.editing && self.drag.is_none()) as i32 as f32;
        let mut moving = self.hover.step(dt, 25.0, feel);
        moving |= self.slide.step(dt, 19.0, feel.calm());
        moving |= self.glide.step(dt, 65.0, if feel.off() { feel } else { Feel { speed: 1.0, damp: 1.0 } });
        moving |= self.wobble.step(dt, 20.0, feel.calm());
        if self.wobble.x > 0.0 && !feel.off() {
            self.clock += dt;
            moving = true;
        }
        for (n, i) in self.items.iter_mut().enumerate() {
            let chosen = self.into.as_ref().is_some_and(|t| t.0 == i.pin.id);
            i.over.to = (chosen || want == Some(n) && !self.editing && !self.visiting) as i32 as f32;
            for (s, rate, loose) in i.springs() {
                moving |= s.step(dt, rate, if loose { feel } else { feel.calm() });
            }
            if i.bounce > 0.0 {
                i.bounce = (i.bounce - dt * feel.speed.max(0.6)).max(0.0);
                moving = true;
            }
        }
        // Daqui em diante a lista pode encolher: guarda quem é, não a posição
        let named = want.map(|i| self.items[i].pin.id.clone());
        // Quem terminou de sair deixa a lista
        let n = self.items.len();
        self.items.retain(|i| i.pinned || !(i.gone && i.show.done()));
        if self.items.len() != n {
            self.place();
            moving = true;
        }
        moving |= self.step_tip(dt, named, moving_icon);
        moving
    }

    fn step_tip(&mut self, dt: f32, want: Option<String>, moving_icon: bool) -> bool {
        let id = match &self.drag {
            Some(d) if moving_icon => d.out.then(|| d.id.clone()),
            _ if self.visiting => self.into.as_ref().map(|i| i.0.clone()).or_else(|| self.items.iter().find(|i| i.guest && !i.gone).map(|i| i.pin.id.clone())),
            _ if !self.cfg.on.tips || self.hold => None,
            _ => want,
        };
        match (&mut self.tip, id) {
            (Some((old, s)), Some(id)) => {
                (*old, s.to) = (id, 1.0);
            }
            (None, Some(id)) => self.tip = Some((id, Spring::from(0.0, 1.0))),
            (Some((_, s)), None) => s.to = 0.0,
            (None, None) => {}
        }
        let Some((_, s)) = &mut self.tip else { return false };
        let moving = s.step(dt, 28.0, self.feel.calm());
        if s.done() && s.x == 0.0 {
            self.tip = None;
        }
        moving
    }

    // ---------- desenho ----------

    /// Parado, só o vidro e a sombra seguram cliques. Em movimento vale a janela toda.
    fn clip(&mut self, l: &Layout) {
        let (w, h) = (self.s.out.w, self.s.out.h);
        let busy = !self.hover.done()
            || self.hover.x > 0.0
            || self.tip.is_some()
            || self.drag.is_some()
            || self.editing
            || self.items.iter().any(|i| i.bounce > 0.0 || i.over.x > 0.0 || !i.fly.0.done() || !i.fly.1.done());
        let m = 14.0 * self.k;
        let p = l.pill;
        self.s.clip(if self.hidden() {
            RECT::default()
        } else if busy {
            // Um pouco além do Dock; o resto da janela é folga e não pode segurar cliques
            let more = self.unit() * 3.0;
            RECT { left: ((p.x - more) as i32).max(0), top: 0, right: ((p.x + p.w + more) as i32).min(w), bottom: h }
        } else {
            RECT { left: (p.x - m) as i32, top: (p.y - m) as i32, right: (p.x + p.w + m) as i32, bottom: h }
        });
    }

    pub fn draw(&mut self, text: &mut Text) {
        let l = self.layout();
        self.clip(&l);
        let (k, unit, accent) = (self.k, self.unit(), self.cfg.accent);
        if self.hidden() {
            self.s.out.px().fill(0);
            return self.s.present();
        }
        let mut page = std::mem::take(&mut self.page);
        page.clear();
        page.resize((self.s.out.w * self.s.out.h) as usize, 0);
        let mut c = Canvas { px: &mut page, w: self.s.out.w, h: self.s.out.h, clip: None };
        let dark = ink_dark(self.s.back.luma(l.pill), &self.style);
        let ink = if dark { 0x14141a } else { 0xffffff };
        let shape = Shape { r: l.pill, radius: l.pill.h * self.cfg.n.round as f32 / 100.0, bezel: (l.pill.h * 0.30).min(20.0 * k), scale: k, shadow: 0.26 };
        glass::pane(&mut c, &self.s.back, &self.style, &shape);

        let held = self.drag.as_ref().filter(|d| d.moving).map(|d| (d.id.clone(), (d.at.0 - d.grab.0, d.at.1 - d.grab.1), d.out));
        for (i, item) in self.items.iter().enumerate() {
            let cell = &l.cells[i];
            if held.as_ref().is_some_and(|h| h.0 == item.pin.id) || item.absent() && item.show.done() {
                continue;
            }
            self.mark(&mut c, &l, item, cell, ink);
            if self.cfg.n.hover == 3 && item.over.x > 0.0 {
                let at = (cell.mid, l.floor - unit * 0.5);
                glass::glow(&mut c, at, unit * 0.95, accent, 0.75 * item.over.x * self.power().min(1.0));
            }
            let turn = if item.editable() || item.kind == Kind::App { 0.055 * self.wobble.x * (self.clock * 19.0 + i as f32 * 2.4).sin() } else { 0.0 };
            let (dx, dy, sx, sy) = pose(self.cfg.n.launch, item.bounce, unit);
            let lift = if self.cfg.n.hover == 2 { unit * 0.42 * self.power() * item.over.x } else { 0.0 };
            let side = cell.side * (1.0 - 0.13 * item.push.x);
            // Ao se achatar, a base do ícone continua apoiada
            let at = (cell.mid + dx + item.fly.0.x, l.floor - cell.side / 2.0 - lift - dy + side * (1.0 - sy) / 2.0 + item.fly.1.x);
            let alpha = item.show.x.clamp(0.0, 1.0) * if item.guest { 0.65 } else { 1.0 };
            paint(&mut c, text, item, at, (side * sx, side * sy), turn, alpha, ink, k);
        }
        // Por cima dos ícones: os "menos" da edição, o ícone na mão e o nome
        for i in 0..self.items.len() {
            if let Some(((x, y), r)) = self.badge(&l, i).filter(|_| held.as_ref().is_none_or(|h| h.0 != self.items[i].pin.id)) {
                let r = r * self.wobble.x.min(1.0);
                glass::fill(&mut c, Rect { x: x - r, y: y - r, w: r * 2.0, h: r * 2.0 }, r, 0xe5484d, 1.0);
                glass::fill(&mut c, Rect { x: x - r * 0.5, y: y - r * 0.13, w: r, h: r * 0.26 }, 0.0, 0xffffff, 1.0);
            }
        }
        let held_at = held.as_ref().map(|h| h.1);
        if let Some((item, (id, at, out))) = held.as_ref().and_then(|h| Some((self.items.iter().find(|i| i.pin.id == h.0)?, h))) {
            debug_assert_eq!(&item.pin.id, id);
            paint(&mut c, text, item, *at, (unit * 1.14, unit * 1.14), 0.0, if *out { 0.5 } else { 0.96 }, ink, k);
        }
        if let Some((item, cell, a)) = self.tip.as_ref().and_then(|(id, s)| {
            let i = self.items.iter().position(|i| i.pin.id == *id)?;
            Some((&self.items[i], &l.cells[i], s.x.clamp(0.0, 1.0)))
        }) {
            let into = self.into.as_ref().is_some_and(|i| i.0 == item.pin.id);
            let text_of = |i: &Item| match i.kind {
                Kind::Trash => "Jogar na Lixeira".to_string(),
                _ if std::path::Path::new(&i.pin.launch).is_dir() => format!("Pôr em {}", i.name),
                _ => format!("Abrir com {}", i.name),
            };
            let name = &if held.as_ref().is_some_and(|h| h.2) {
                "Soltar para remover".to_string()
            } else if into {
                text_of(item)
            } else if item.guest {
                "Fixar aqui".to_string()
            } else {
                item.name.clone()
            };
            let lift = if self.cfg.n.hover == 2 { unit * 0.42 * self.power() * item.over.x } else { 0.0 };
            let (mid, top) = held_at.map_or((cell.mid, l.floor - cell.side - lift), |h| (h.0, h.1 - unit * 0.57));
            if !name.is_empty() {
                label(&mut c, text, name, mid, top - 7.0 * k + (1.0 - a) * 5.0 * k, a, k);
            }
        }
        self.s.out.px().copy_from_slice(&page);
        self.page = page;
        self.s.present();
    }

    /// Sinal de programa aberto, embaixo do ícone.
    fn mark(&self, c: &mut Canvas, l: &Layout, item: &Item, cell: &Cell, ink: u32) {
        let (k, unit) = (self.k, self.unit());
        let (open, active) = (item.mark.x.min(1.0) * item.show.x.clamp(0.0, 1.0), (item.mark.x - 1.0).clamp(0.0, 1.0));
        if open <= 0.0 || self.cfg.n.marks == 3 {
            return;
        }
        let y = l.pill.y + l.pill.h - self.pad() * 0.5;
        match self.cfg.n.marks {
            2 => {
                let r = unit * (0.30 + 0.16 * active);
                glass::glow(c, (cell.mid, l.pill.y + l.pill.h - 2.0 * k), r, self.cfg.accent, open * (0.55 + 0.45 * active));
            }
            style => {
                let w = if style == 0 { 4.0 + 8.0 * active } else { 4.0 + active } * k * open;
                let h = if style == 0 { 4.0 } else { 4.0 + active } * k;
                let rgb = if style == 1 && active > 0.5 { self.cfg.accent } else { ink };
                glass::fill(c, Rect { x: cell.mid - w / 2.0, y: y - h / 2.0, w, h }, h.min(w) / 2.0, rgb, open * (0.6 + 0.35 * active));
            }
        }
    }
}

/// Parado com um arquivo em cima de um programa aberto: hora de mostrar a janela dele, para soltar lá dentro.
fn moving_into(id: &str, since: &mut Instant, items: &[Item], spring: &mut Option<HWND>) {
    if since.elapsed() > Duration::from_millis(750) {
        *spring = items.iter().find(|i| i.pin.id == id).and_then(|i| i.windows.first().copied());
        // Uma vez só enquanto não sair de cima
        *since += Duration::from_secs(3600);
    }
}

/// Parte da onda que fica à esquerda do ponteiro, de 0 a 1, quando ela só existe entre `from` e `to`.
fn wave(from: f32, to: f32, x: f32, reach: f32) -> f32 {
    use std::f32::consts::PI;
    // Área da curva cos² desde o ponteiro até `d`
    let area = |d: f32| {
        let d = d.clamp(-reach, reach);
        d / 2.0 + reach / (2.0 * PI) * (PI * d / reach).sin()
    };
    let (left, right) = (area(x - from).max(0.0), area(to - x).max(0.0));
    if left + right > 0.0 { left / (left + right) } else { 0.5 }
}

/// Ordem dos grupos: menu, fixados, abertos, botões da edição, divisória e Lixeira.
fn rank(i: &Item) -> u8 {
    match i.kind {
        Kind::Start => 0,
        _ if i.pinned || i.guest => 1,
        Kind::App => 2,
        Kind::Add => 3,
        Kind::Done => 4,
        Kind::Line => 5,
        Kind::Trash => 6,
    }
}

/// Posição e forma do ícone enquanto o programa abre: deslocamento, altura, largura e altura relativas.
fn pose(effect: i32, left: f32, unit: f32) -> (f32, f32, f32, f32) {
    use std::f32::consts::{PI, TAU};
    if left <= 0.0 {
        return (0.0, 0.0, 1.0, 1.0);
    }
    let p = 1.0 - left % BEAT / BEAT;
    // Altura de um pulo: nunca negativa, nem por arredondamento
    let arc = (p * PI).sin().max(0.0);
    match effect {
        0 => (0.0, arc * JUMP * unit, 1.0, 1.0),
        1 => {
            // Achata ao tocar o chão e estica no alto
            let ground = p.min(1.0 - p) / 0.16;
            let squash = 0.24 * (-ground * ground).exp();
            let sy = 1.0 - squash + 0.09 * arc;
            (0.0, arc.powf(0.85) * JUMP * unit * 0.92, 2.0 - sy, sy)
        }
        2 => (0.0, arc * 0.10 * unit, (p * TAU).cos().abs().max(0.04), 1.0),
        3 => {
            let s = 1.0 + 0.14 * (p * TAU).sin();
            (0.0, (s - 1.0) * unit / 2.0, s, s)
        }
        _ => (0.0, 0.0, 1.0, 1.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint(c: &mut Canvas, t: &mut Text, item: &Item, at: (f32, f32), size: (f32, f32), turn: f32, alpha: f32, ink: u32, k: f32) {
    let r = Rect { x: at.0 - size.0 / 2.0, y: at.1 - size.1 / 2.0, w: size.0, h: size.1 };
    match (&item.icon, item.kind) {
        (_, Kind::Line) => {
            let w = k.max(1.0) + 0.6 * k;
            glass::fill(c, Rect { x: at.0 - w / 2.0, y: r.y + r.h * 0.12, w, h: r.h * 0.76 }, w / 2.0, ink, 0.30 * alpha);
        }
        (_, Kind::Add | Kind::Done) => {
            let (rgb, glyph) = if item.kind == Kind::Add { (0x3a3a44, "\u{E710}") } else { (0x2fae5b, "\u{E73E}") };
            glass::fill(c, Rect { x: r.x + r.w * 0.05, y: r.y + r.h * 0.05, w: r.w * 0.9, h: r.h * 0.9 }, r.w * 0.24, rgb, 0.92 * alpha);
            let w = t.width(Font::Symbol, glyph);
            t.draw(c, Font::Symbol, glyph, at.0 - w / 2.0, at.1, w + 2.0, 0xffffff, alpha);
        }
        (Some(icon), _) => icon.put(c, at, size, turn, alpha * item.fade.x.clamp(0.0, 1.0)),
        (None, _) if item.loaded => {
            glass::fill(c, r, r.w * 0.24, 0x8a8f9c, alpha);
            let letter: String = item.name.chars().take(1).collect::<String>().to_uppercase();
            let w = t.width(Font::Bold, &letter);
            t.draw(c, Font::Bold, &letter, at.0 - w / 2.0, at.1, w + 2.0, 0xffffff, alpha);
        }
        _ => {}
    }
}

/// Nome num balão escuro, com a base em `bottom`.
fn label(c: &mut Canvas, t: &mut Text, name: &str, mid: f32, bottom: f32, a: f32, k: f32) {
    let tw = t.width(Font::Normal, name).min(260.0 * k);
    let (w, h) = (tw + 22.0 * k, 26.0 * k);
    let x = (mid - w / 2.0).clamp(4.0, (c.w as f32 - w - 4.0).max(4.0)).round();
    let y = (bottom - h).max(2.0).round();
    glass::fill(c, Rect { x, y, w, h }, h / 2.0, 0x16161c, 0.82 * a);
    t.draw(c, Font::Normal, name, x + 11.0 * k, y + h / 2.0, tw + 1.0, 0xffffff, a);
}

/// Com o fundo já misturado à cor do tema, texto escuro ou claro?
pub fn ink_dark(luma: f32, style: &Style) -> bool {
    let t = (style.tint[0] * 0.299 + style.tint[1] * 0.587 + style.tint[2] * 0.114) / 255.0;
    luma + (t - luma) * style.cover > 0.58
}

/// Nove pontos coloridos, como o Launchpad.
fn start_px(size: i32) -> Vec<u32> {
    let mut px = vec![0; (size * size) as usize];
    let c = &mut Canvas { px: &mut px, w: size, h: size, clip: None };
    let s = size as f32;
    let tile = Rect { x: s * 0.06, y: s * 0.06, w: s * 0.88, h: s * 0.88 };
    glass::fill(c, tile, tile.w * 0.24, 0xeef0f5, 1.0);
    const COLORS: [u32; 9] = [0xff4245, 0xff9230, 0xffd600, 0x30d158, 0x3cd3fe, 0x0a91ff, 0xbf5af2, 0xff378f, 0x8a8f9c];
    let (dot, step) = (tile.w * 0.18, tile.w * 0.27);
    for (i, rgb) in COLORS.into_iter().enumerate() {
        let x = s / 2.0 + ((i % 3) as f32 - 1.0) * step - dot / 2.0;
        let y = s / 2.0 + ((i / 3) as f32 - 1.0) * step - dot / 2.0;
        glass::fill(c, Rect { x, y, w: dot, h: dot }, dot * 0.32, rgb, 1.0);
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um Dock sem janela nem tela, com estes programas fixados.
    fn dock(ids: &[&str]) -> Dock {
        let cfg = Config { pins: Some(ids.iter().map(|i| Pin::new(*i, *i)).collect()), ..Default::default() };
        Dock::on(Surface::nowhere(), &cfg, 1.0)
    }

    fn shown(d: &mut Dock) -> Vec<String> {
        for _ in 0..200 {
            d.step(0.02);
        }
        d.spots().into_iter().map(|s| s.0).filter(|s| s.len() == 1).collect()
    }

    fn told(d: &mut Dock, id: &str, s: State) -> bool {
        let launch = d.items.iter().find(|i| i.pin.id == id).unwrap().pin.launch.clone();
        let moved = d.learn(vec![(id.into(), launch, s)]);
        d.sync(&[], "");
        moved
    }

    #[test]
    fn desinstalado_sai_e_volta_para_o_mesmo_lugar() {
        let mut d = dock(&["a", "b", "c"]);
        assert_eq!(shown(&mut d), ["a", "b", "c"]);
        let wide = d.total();
        told(&mut d, "b", State::Missing);
        assert_eq!(shown(&mut d), ["a", "b", "c"], "uma falta só pode ser uma atualização");
        told(&mut d, "b", State::Unknown);
        assert_eq!(shown(&mut d), ["a", "b", "c"], "sem saber, nada muda");
        told(&mut d, "b", State::Missing);
        assert_eq!(shown(&mut d), ["a", "c"]);
        assert!(d.total() < wide, "não fica um buraco");
        assert_eq!(d.pins().len(), 3, "continua guardado");
        told(&mut d, "b", State::There("1".into()));
        assert_eq!(shown(&mut d), ["a", "b", "c"]);
        // Aberto, aparece de qualquer jeito
        for _ in 0..2 {
            told(&mut d, "b", State::Missing);
        }
        d.sync(&[(HWND(1 as _), Owner { id: "b".into(), launch: "b".into() })], "b");
        assert_eq!(shown(&mut d), ["a", "b", "c"]);
    }

    #[test]
    fn caminho_novo_fica_guardado() {
        let mut d = dock(&["a", "b"]);
        assert!(!told(&mut d, "a", State::There("1".into())));
        assert!(told(&mut d, "a", State::Moved("novo".into())));
        assert_eq!(d.pins()[0].launch, "novo");
        // Resposta de uma pergunta antiga não vale
        d.learn(vec![("a".into(), "a".into(), State::Missing); 3]);
        d.sync(&[], "");
        assert_eq!(shown(&mut d), ["a", "b"]);
    }

    #[test]
    fn todo_efeito_comeca_e_termina_no_lugar() {
        for e in 0..5 {
            assert_eq!(pose(e, 0.0, 48.0), (0.0, 0.0, 1.0, 1.0));
            for i in 1..200 {
                let (dx, dy, sx, sy) = pose(e, BEAT * 6.0 * i as f32 / 200.0, 48.0);
                assert!(dx.abs() < 48.0 && (-10.0..48.0).contains(&dy) && (0.03..1.4).contains(&sx) && (0.6..1.4).contains(&sy), "efeito {e}: {dx} {dy} {sx} {sy}");
            }
        }
        // O pulo encosta no chão entre uma volta e outra, para não dar tranco
        for e in [0, 1, 2, 3] {
            let (_, a, ..) = pose(e, BEAT * 3.0 + 0.001, 48.0);
            let (_, b, ..) = pose(e, BEAT * 3.0 - 0.001, 48.0);
            assert!((a - b).abs() < 1.5, "efeito {e}: {a} e {b}");
        }
    }
}
