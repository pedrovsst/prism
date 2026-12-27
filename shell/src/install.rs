//! O instalador do Prism: um arquivo só, com os programas dentro. Atualiza, começa do zero ou remove.
//! Para montar: `Instalar --empacotar saida.exe PrismCentral.exe PrismShell.exe Prism.exe`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use prism_shell::config::BLUE;
use prism_shell::glass::{self, Canvas, Icon, Rect, Shape, Style};
use prism_shell::setup::{self, Found, Plan, Roots};
use prism_shell::surface::{Font, Surface, Text, staged};
use prism_shell::{apps, chain, sys};
use std::cell::RefCell;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("PrismInstalar");
const TITLE: &str = "Instalar o Prism";
const W: f32 = 560.0;
const H: f32 = 500.0;
const EDGE: f32 = 16.0;
const PAD: f32 = 28.0;
const PANEL: Style = Style { tint: [24.0, 24.0, 32.0], cover: 0.74, chroma: 0.14, saturation: 1.4, bend: 1.5, rim: 1.0 };
const RED: u32 = 0xe5484d;
const GREEN: u32 = 0x30d158;

#[derive(Clone, Copy)]
enum Event {
    Move(i32, i32),
    Down(i32, i32),
    Up,
    Enter,
    Tick,
    Paint,
    Close,
}

thread_local!(static QUEUE: RefCell<Vec<Event>> = const { RefCell::new(vec![]) });

unsafe extern "system" fn window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let e = match msg {
        WM_MOUSEMOVE => Event::Move(x, y),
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
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => Event::Close,
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize => Event::Enter,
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
    Card(usize),
    Switch,
    Go,
    Close,
}

#[derive(Clone, PartialEq, Debug)]
enum Stage {
    Choose,
    /// Pediu algo que apaga: o botão pergunta mais uma vez
    Sure,
    Work(String),
    Done,
    Fail(String),
}

enum News {
    Step(String),
    End(Result<(), String>),
}

struct App {
    s: Surface,
    /// Emprestado durante o desenho
    text: Option<Text>,
    k: f32,
    icon: Option<Icon>,
    found: Found,
    roots: Roots,
    pick: usize,
    auto: bool,
    /// Ao remover: leva as configurações junto
    all: bool,
    stage: Stage,
    news: Option<Receiver<News>>,
    hits: Vec<(Hit, Rect)>,
    hover: Option<Hit>,
    drag: Option<(POINT, i32, i32)>,
    ticks: u32,
    dirty: bool,
    quit: bool,
}

/// Título e explicação de cada escolha.
const CARDS: [(&str, &str); 3] = [
    ("Atualizar", "Troca a versão antiga por esta. Suas configurações continuam."),
    ("Começar do zero", "Apaga a versão antiga com temas, notas e ajustes, e instala limpo."),
    ("Remover", "Tira o Prism deste PC."),
];

impl App {
    fn new(found: Found, roots: Roots, remove: bool) -> windows::core::Result<Self> {
        let k = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let mut s = Surface::with(CLASS, TITLE, WS_EX_APPWINDOW)?;
        let (w, h) = (((W + EDGE * 2.0) * k) as i32, ((H + EDGE * 2.0) * k) as i32);
        let (sw, sh) = sys::screen();
        s.place((sw - w) / 2, (sh - h) / 2, w, h);
        s.back.radius = 6;
        s.capture(0..h);
        let me = std::env::current_exe().unwrap_or_default();
        Ok(App {
            s,
            text: Some(Text::new(k)),
            k,
            icon: apps::icon_of(&me.to_string_lossy(), (56.0 * k / 2.0) as i32 * 2),
            pick: if remove && found.any() { 2 } else { 0 },
            auto: found.auto || !found.any(),
            all: false,
            found,
            roots,
            stage: Stage::Choose,
            news: None,
            hits: vec![],
            hover: None,
            drag: None,
            ticks: 0,
            dirty: true,
            quit: false,
        })
    }

    fn plan(&self) -> Plan {
        match self.pick {
            1 => Plan::Fresh,
            2 => Plan::Remove(self.all),
            _ => Plan::Update,
        }
    }

    fn removing(&self) -> bool {
        self.pick == 2
    }

    fn at(&self, x: i32, y: i32) -> Option<Hit> {
        self.hits.iter().find(|h| h.1.has(x as f32, y as f32)).map(|h| h.0.clone())
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Move(x, y) => {
                if let Some((from, wx, wy)) = self.drag {
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    let (w, h) = (self.s.out.w, self.s.out.h);
                    self.s.place(wx + p.x - from.x, wy + p.y - from.y, w, h);
                    return self.s.settle();
                }
                let h = self.at(x, y);
                self.dirty |= h != self.hover;
                self.hover = h;
            }
            Event::Down(x, y) => match self.at(x, y) {
                Some(h) => self.press(h),
                None => {
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    self.drag = Some((p, self.s.x, self.s.y));
                }
            },
            Event::Up => {
                if self.drag.take().is_some() {
                    // No lugar novo, o vidro mostra o que está atrás agora
                    let h = self.s.out.h;
                    self.s.capture(0..h);
                    self.dirty = true;
                }
            }
            Event::Enter => self.press(Hit::Go),
            Event::Tick => self.tick(),
            Event::Paint => self.dirty = true,
            // No meio do trabalho, fechar deixaria tudo pela metade
            Event::Close => self.quit = !matches!(self.stage, Stage::Work(_)),
        }
    }

    fn press(&mut self, h: Hit) {
        self.dirty = true;
        let free = matches!(self.stage, Stage::Choose | Stage::Sure);
        match h {
            Hit::Close => self.handle(Event::Close),
            Hit::Card(i) if free => (self.pick, self.stage) = (i, Stage::Choose),
            Hit::Switch if free => {
                let v = if self.removing() { &mut self.all } else { &mut self.auto };
                *v = !*v;
                self.stage = Stage::Choose;
            }
            Hit::Go => match self.stage {
                Stage::Choose if matches!(self.plan(), Plan::Fresh | Plan::Remove(true)) && self.found.settings => self.stage = Stage::Sure,
                Stage::Choose | Stage::Sure => self.begin(),
                Stage::Done => {
                    if !self.removing() && self.roots.live {
                        apps::open(&self.roots.dest.join(setup::FILES[0]).to_string_lossy());
                        // O programa abre por outra linha de execução: espera ela terminar
                        std::thread::sleep(std::time::Duration::from_millis(700));
                    }
                    self.quit = true;
                }
                Stage::Fail(_) => self.quit = true,
                Stage::Work(_) => {}
            },
            _ => {}
        }
    }

    fn begin(&mut self) {
        let (tx, rx) = channel();
        self.news = Some(rx);
        self.stage = Stage::Work("Preparando…".into());
        let (roots, plan, auto) = (self.roots.clone(), self.plan(), self.auto);
        std::thread::spawn(move || {
            let done = apps::with_com(|| {
                let files = if matches!(plan, Plan::Remove(_)) {
                    vec![]
                } else {
                    let me = std::env::current_exe().and_then(std::fs::read).unwrap_or_default();
                    setup::inside(&me).and_then(setup::unpack).ok_or("O instalador veio incompleto. Baixe de novo.")?
                };
                setup::run(&roots, plan, auto, &files, &|s| {
                    let _ = tx.send(News::Step(s.into()));
                })?;
                if roots.live && !matches!(plan, Plan::Remove(_)) {
                    // Abre o que já estava ligado
                    start(&roots.dest.join(setup::FILES[0]));
                }
                Ok(())
            });
            let _ = tx.send(News::End(done));
        });
    }

    fn tick(&mut self) {
        let Some(rx) = &self.news else { return };
        self.ticks += 1;
        self.dirty = true;
        for n in rx.try_iter().collect::<Vec<_>>() {
            match n {
                News::Step(s) => self.stage = Stage::Work(s),
                News::End(r) => {
                    self.stage = r.map_or_else(Stage::Fail, |_| Stage::Done);
                    self.news = None;
                }
            }
        }
    }

    fn draw(&mut self) {
        let (k, free) = (self.k, matches!(self.stage, Stage::Choose | Stage::Sure));
        let mut hits = vec![];
        let r = |x: f32, y: f32, w: f32, h: f32| Rect { x: (EDGE + x) * k, y: (EDGE + y) * k, w: w * k, h: h * k };
        let mut c = self.s.out.canvas();
        c.px.fill(0);
        glass::pane(&mut c, &self.s.back, &PANEL, &Shape { r: r(0.0, 0.0, W, H), radius: 24.0 * k, bezel: 18.0 * k, scale: k, shadow: 0.36 });
        let text = RefCell::new(self.text.take().expect("texto devolvido no fim do desenho"));
        let write = |c: &mut Canvas, f: Font, s: &str, x: f32, y: f32, max: f32, rgb: u32, a: f32| text.borrow_mut().draw(c, f, s, (EDGE + x) * k, (EDGE + y) * k, max * k, rgb, a);
        let wide = |f: Font, s: &str| text.borrow().width(f, s) / k;
        let removing = self.pick == 2;

        if let Some(i) = &self.icon {
            i.draw(&mut c, (EDGE + PAD) * k, (EDGE + PAD) * k, 56.0 * k, 1.0);
        }
        write(&mut c, Font::Title, "Prism", PAD + 72.0, PAD + 18.0, 300.0, 0xffffff, 1.0);
        let new = env!("CARGO_PKG_VERSION");
        let about = match &self.found.version {
            Some(v) => format!("Versão {new}. A instalada é a {v}."),
            None if self.found.any() => format!("Versão {new}. Achei uma mais antiga neste PC."),
            None => format!("Versão {new}. Ilha, Dock e menu Iniciar de vidro."),
        };
        write(&mut c, Font::Normal, &about, PAD + 72.0, PAD + 42.0, W - PAD * 2.0 - 100.0, 0xffffff, 0.66);
        let x = r(W - 44.0, 12.0, 32.0, 28.0);
        if self.hover == Some(Hit::Close) {
            glass::fill(&mut c, x, 8.0 * k, RED, 0.9);
        }
        write(&mut c, Font::Chrome, "\u{E8BB}", W - 28.0 - wide(Font::Chrome, "\u{E8BB}") / 2.0, 26.0, 20.0, 0xffffff, 0.9);
        hits.push((Hit::Close, x));

        let top = PAD + 78.0;
        match &self.stage {
            Stage::Choose | Stage::Sure if self.found.any() => {
                for (i, (name, what)) in CARDS.iter().enumerate() {
                    let b = r(PAD, top + i as f32 * 78.0, W - PAD * 2.0, 70.0);
                    let on = i == self.pick;
                    glass::fill(&mut c, b, 14.0 * k, 0xffffff, if on { 0.16 } else if self.hover == Some(Hit::Card(i)) { 0.10 } else { 0.06 });
                    let y = top + i as f32 * 78.0;
                    let rgb = if i == 0 { BLUE } else { RED };
                    glass::fill(&mut c, r(PAD + 18.0, y + 25.0, 20.0, 20.0), 10.0 * k, if on { rgb } else { 0xffffff }, if on { 1.0 } else { 0.22 });
                    if on {
                        glass::fill(&mut c, r(PAD + 24.0, y + 31.0, 8.0, 8.0), 4.0 * k, 0xffffff, 1.0);
                    }
                    write(&mut c, Font::Bold, name, PAD + 54.0, y + 25.0, 300.0, 0xffffff, 1.0);
                    write(&mut c, Font::Normal, what, PAD + 54.0, y + 46.0, W - PAD * 2.0 - 70.0, 0xffffff, 0.66);
                    hits.push((Hit::Card(i), b));
                }
            }
            Stage::Choose | Stage::Sure => {
                glass::fill(&mut c, r(PAD, top, W - PAD * 2.0, 226.0), 14.0 * k, 0xffffff, 0.07);
                let lines = [
                    ("\u{E946}", "Nada pede administrador, e só o seu usuário ganha o Prism."),
                    ("\u{E8B7}", "Fica na pasta dos seus programas, com um atalho no menu Iniciar."),
                    ("\u{E7F4}", "Com o Dock ligado, a barra do Windows some. Desligou, ela volta."),
                    ("\u{E74D}", "Para tirar, abra este instalador de novo ou use Aplicativos do Windows."),
                ];
                for (i, (g, s)) in lines.iter().enumerate() {
                    let y = top + 34.0 + i as f32 * 53.0;
                    write(&mut c, Font::Symbol, g, PAD + 20.0, y, 24.0, 0xffffff, 0.85);
                    write(&mut c, Font::Normal, s, PAD + 54.0, y, W - PAD * 2.0 - 70.0, 0xffffff, 0.85);
                }
            }
            Stage::Work(s) => {
                write(&mut c, Font::Bold, s, PAD, top + 92.0, W - PAD * 2.0, 0xffffff, 1.0);
                glass::fill(&mut c, r(PAD, top + 120.0, W - PAD * 2.0, 6.0), 3.0 * k, 0xffffff, 0.16);
                let t = (self.ticks as f32 * 0.05).sin() * 0.5 + 0.5;
                glass::fill(&mut c, r(PAD + t * (W - PAD * 2.0 - 140.0), top + 120.0, 140.0, 6.0), 3.0 * k, BLUE, 1.0);
            }
            Stage::Done | Stage::Fail(_) => {
                let ok = self.stage == Stage::Done;
                glass::fill(&mut c, r(W / 2.0 - 32.0, top + 26.0, 64.0, 64.0), 32.0 * k, if ok { GREEN } else { RED }, 1.0);
                let g = if ok { "\u{E73E}" } else { "\u{E711}" };
                write(&mut c, Font::Symbol, g, W / 2.0 - wide(Font::Symbol, g) / 2.0, top + 58.0, 40.0, 0xffffff, 1.0);
                let (a, b) = match &self.stage {
                    Stage::Fail(e) => ("Não deu certo", e.as_str()),
                    _ if removing => ("O Prism foi removido", if self.all { "O que foi apagado está na Lixeira." } else { "Suas configurações continuam aqui, caso mude de ideia." }),
                    _ => ("Pronto!", "O Prism Central liga e ajusta cada parte."),
                };
                write(&mut c, Font::Title, a, W / 2.0 - wide(Font::Title, a) / 2.0, top + 124.0, W - PAD * 2.0, 0xffffff, 1.0);
                let room = W - PAD * 2.0;
                write(&mut c, Font::Normal, b, W / 2.0 - wide(Font::Normal, b).min(room) / 2.0, top + 154.0, room + 2.0, 0xffffff, 0.7);
            }
        }

        let foot = H - 82.0;
        if free {
            let (name, on) = if removing { ("Apagar também as configurações", self.all) } else { ("Abrir com o Windows", self.auto) };
            let y = foot - 14.0;
            write(&mut c, Font::Normal, name, PAD + 4.0, y, 300.0, 0xffffff, 0.9);
            let b = r(W - PAD - 44.0, y - 13.0, 44.0, 26.0);
            glass::fill(&mut c, b, b.h / 2.0, if on { GREEN } else { 0xffffff }, if on { 1.0 } else { 0.22 });
            let d = b.h - 4.0 * k;
            let dot = Rect { x: if on { b.x + b.w - d - 2.0 * k } else { b.x + 2.0 * k }, y: b.y + 2.0 * k, w: d, h: d };
            glass::fill(&mut c, dot, d / 2.0, 0xffffff, 1.0);
            hits.push((Hit::Switch, r(PAD, y - 18.0, W - PAD * 2.0, 36.0)));
        }
        let label = match (&self.stage, self.pick) {
            (Stage::Work(_), _) => "",
            (Stage::Sure, _) => "Apagar mesmo? Clique de novo",
            (Stage::Choose, _) if !self.found.any() => "Instalar",
            (Stage::Choose, i) => CARDS[i].0,
            (Stage::Done, i) if i != 2 => "Abrir o Prism",
            _ => "Fechar",
        };
        if !label.is_empty() {
            let b = r(PAD, foot + 16.0, W - PAD * 2.0, 44.0);
            let bad = self.stage == Stage::Sure || self.stage == Stage::Choose && self.pick > 0;
            glass::fill(&mut c, b, 14.0 * k, if bad { RED } else { BLUE }, if self.hover == Some(Hit::Go) { 1.0 } else { 0.88 });
            write(&mut c, Font::Bold, label, W / 2.0 - wide(Font::Bold, label) / 2.0, foot + 38.0, W - PAD * 2.0, 0xffffff, 1.0);
            hits.push((Hit::Go, b));
        }
        self.hits = hits;
        self.text = Some(text.into_inner());
        self.s.present();
    }
}

/// Abre as partes que já estavam ligadas, sem mostrar o Prism Central.
fn start(central: &Path) {
    let _ = std::process::Command::new(central).arg("--iniciar").spawn();
}

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--empacotar") {
        return wrap(&args[2..]);
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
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
        #[cfg(debug_assertions)]
        if let Ok(dir) = std::env::var("PRISM_INSTALA_FOTO") {
            return shots(&dir);
        }
        #[cfg(debug_assertions)]
        if args.get(1).is_some_and(|a| a == "--testar") {
            return rehearse(Path::new(&args[2]), args.get(3).is_some());
        }
        let roots = Roots::real();
        let mut app = App::new(setup::look(&roots), roots, args.iter().any(|a| a == "--remover"))?;
        app.draw();
        let _ = ShowWindow(app.s.hwnd, SW_SHOW);
        let _ = SetForegroundWindow(app.s.hwnd);
        SetTimer(Some(app.s.hwnd), 1, 30, None);
        let mut msg = MSG::default();
        while !app.quit && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
            for e in QUEUE.take() {
                app.handle(e);
            }
            if std::mem::take(&mut app.dirty) {
                app.draw();
            }
        }
        drop(app);
        chain::exit()
    }
}

/// Monta o instalador: este mesmo programa, com os outros no fim.
fn wrap(args: &[String]) -> windows::core::Result<()> {
    let read = |p: &String| Some((Path::new(p).file_name()?.to_string_lossy().into_owned(), std::fs::read(p).ok()?));
    let files: Option<Vec<_>> = args[1..].iter().map(read).collect();
    let me = std::env::current_exe().and_then(std::fs::read).unwrap_or_default();
    let done = files.and_then(|f| {
        let all = setup::glue(&me, &setup::pack(&f)?);
        // Confere antes de entregar: o que sai tem que voltar igual
        (setup::unpack(setup::inside(&all)?)? == f).then_some(all)
    });
    match done.map(|d| std::fs::write(&args[0], d)) {
        Some(Ok(())) => Ok(()),
        _ => Err(E_FAIL.into()),
    }
}

/// Só em debug e sem tela: uma foto de cada passo, passando pelos botões como a pessoa faria.
#[cfg(debug_assertions)]
fn shots(dir: &str) -> windows::core::Result<()> {
    assert!(staged(), "as fotos precisam de PRISM_SHELL_FUNDO");
    let roots = || Roots { live: false, ..Roots::real() };
    let old = Found { dirs: vec![r"C:\antigo".into()], version: Some("0.3.0".into()), settings: true, auto: true };
    let shot = |a: &mut App, n: &str| {
        a.draw();
        a.s.photo(&format!("{dir}/instala-{n}.bmp"));
    };
    let click = |a: &mut App, h: Hit| {
        let b = a.hits.iter().find(|x| x.0 == h).unwrap_or_else(|| panic!("sem {h:?}")).1;
        a.handle(Event::Down((b.x + b.w / 2.0) as i32, (b.y + b.h / 2.0) as i32));
        a.handle(Event::Up);
    };
    let mut a = App::new(Found::default(), roots(), false)?;
    shot(&mut a, "novo");
    let mut a = App::new(old.clone(), roots(), false)?;
    assert_eq!((a.plan(), a.auto), (Plan::Update, true));
    shot(&mut a, "atualizar");
    click(&mut a, Hit::Card(1));
    shot(&mut a, "zero");
    click(&mut a, Hit::Go);
    assert!(a.stage == Stage::Sure && a.news.is_none(), "apagou sem perguntar de novo");
    shot(&mut a, "certeza");
    // Mudar de ideia volta ao começo
    click(&mut a, Hit::Card(0));
    assert_eq!(a.stage, Stage::Choose);
    let mut a = App::new(old, roots(), true)?;
    a.draw();
    assert_eq!(a.plan(), Plan::Remove(false));
    click(&mut a, Hit::Switch);
    assert_eq!(a.plan(), Plan::Remove(true));
    shot(&mut a, "remover");
    a.stage = Stage::Work("Copiando os programas…".into());
    shot(&mut a, "copiando");
    a.handle(Event::Close);
    assert!(!a.quit, "fechou no meio");
    (a.stage, a.pick) = (Stage::Done, 0);
    shot(&mut a, "pronto");
    a.stage = Stage::Fail("O Prism não fechou. Saia dele e tente de novo.".into());
    shot(&mut a, "falhou");
    println!("tudo certo");
    Ok(())
}

/// Só em debug: a instalação de verdade, com o pacote de dentro deste arquivo, numa pasta e numa chave à parte.
#[cfg(debug_assertions)]
fn rehearse(root: &Path, away: bool) -> windows::core::Result<()> {
    let r = Roots { dest: root.join(r"Programs\Prism"), home: root.join("casa"), menu: root.join("menu"), reg: r"Software\PrismTeste\ensaio".into(), live: true };
    let me = std::env::current_exe().and_then(std::fs::read).unwrap();
    let files = setup::inside(&me).and_then(setup::unpack).expect("sem pacote");
    let go = |p: Plan| apps::with_com(|| setup::run(&r, p, true, &files, &|s| println!("  {s}"))).unwrap();
    let whole = || files.iter().all(|(n, d)| std::fs::read(r.dest.join(n)).is_ok_and(|f| f == *d));
    if away {
        // Aberto de dentro da pasta instalada, como o Windows faz ao desinstalar
        go(Plan::Remove(true));
        assert!(!r.dest.exists() && !r.home.join(".prism").exists() && !setup::look(&r).any(), "sobrou algo");
        println!("removido por dentro: certo");
        return Ok(());
    }
    std::fs::create_dir_all(r.home.join(".prism")).unwrap();
    std::fs::write(r.home.join(r".prism\shell.txt"), "tema=4").unwrap();
    go(Plan::Update);
    assert!(whole() && r.dest.join(setup::SELF).exists() && setup::look(&r).auto);
    go(Plan::Update);
    assert!(whole() && r.home.join(r".prism\shell.txt").exists());
    go(Plan::Fresh);
    assert!(whole() && !r.home.join(r".prism\shell.txt").exists());
    println!("instalou, atualizou e começou do zero: certo");
    Ok(())
}
