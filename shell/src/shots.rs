//! Só em debug: com `PRISM_SHELL_FOTO=pasta` e `PRISM_SHELL_FUNDO=imagem.bmp`, passa pelas peças sem
//! mostrar nada na tela, salva uma imagem de cada, simula o uso e sai. Falhou uma conferência, para ali.
use crate::{About, Event, Go, QUEUE, Shell, Who, push};
use prism_shell::config::{self, Pin};
use prism_shell::dock::Kind;
use prism_shell::glass::STYLES;
use prism_shell::popup::Reply;
use prism_shell::surface::staged;
use prism_shell::sys::Cover;
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub fn take(s: &mut Shell, dir: &str) {
    assert!(staged(), "as fotos precisam de PRISM_SHELL_FUNDO");
    s.quit = true;
    if let Ok(icons) = std::env::var("PRISM_VITRINE") {
        return showcase(s, dir, &icons);
    }
    s.dock.as_mut().unwrap().wait_loaded();
    settle(s);
    // Cada parte começa com o Dock como estava
    let start = s.cfg.clone();
    type Part = fn(&mut Shell, &str);
    let parts: [(&str, Part); 15] = [
        ("aparência", looks),
        ("efeitos do Dock", effects),
        ("menus de botão direito", popups),
        ("arrastar", drags),
        ("edição", editing),
        ("menu Iniciar", menu),
        ("canto", corner),
        ("Dock que se esconde", hiding),
        ("tela cheia", covers),
        ("vibração", shake),
        ("de fora", outside),
        ("Alt+Tab", tabs),
        ("ligar e desligar", switches),
        ("uso aleatório", chaos),
        ("velocidade", speed),
    ];
    // Pedaços de nome separados por vírgula: dá para dividir o roteiro entre vários processos
    let only = std::env::var("PRISM_SHELL_PARTE").unwrap_or_default();
    for (name, f) in parts.into_iter().filter(|p| only.split(',').any(|o| p.0.contains(o))) {
        f(s, dir);
        s.cfg = start.clone();
        s.cfg.save();
        s.rebuild();
        s.dock.as_mut().unwrap().wait_loaded();
        settle(s);
        println!("{name}: certo");
    }
    println!("tudo certo");
}

/// Deixa as animações terminarem, no ritmo de um monitor de 100 Hz.
fn settle(s: &mut Shell) {
    for _ in 0..1500 {
        if !s.frame(0.01) {
            return;
        }
    }
    panic!("a animação não termina");
}

fn run(s: &mut Shell, frames: usize) {
    (0..frames).for_each(|_| {
        s.frame(0.01);
    });
}

fn id(s: &Shell, who: Who) -> isize {
    let hwnd = match who {
        Who::Dock => s.dock.as_ref().unwrap().s.hwnd,
        Who::Menu => s.menu.as_ref().unwrap().s.hwnd,
        Who::Popup => s.popup.as_ref().expect("nenhum menu aberto").0.s.hwnd,
        Who::Corner => s.corner.as_ref().unwrap().s.hwnd,
        Who::Switch => s.switcher.as_ref().unwrap().s.hwnd,
        Who::Bar | Who::Nobody => unreachable!(),
    };
    hwnd.0 as isize
}

fn click(s: &mut Shell, who: Who, x: i32, y: i32) {
    let id = id(s, who);
    s.handle(Event::Down(id, x, y));
    s.handle(Event::Up(id, x, y));
}

fn photo(s: &mut Shell, dir: &str, name: &str) {
    s.dock.as_mut().unwrap().s.photo(&format!("{dir}/{name}.bmp"));
}

/// Meio de um ícone, dentro da janela do Dock.
fn spot(s: &Shell, at: usize) -> (i32, i32) {
    let d = s.dock.as_ref().unwrap();
    (d.anchor(at).0 - d.s.x, d.top() - d.s.y + 26)
}

fn find(s: &Shell, what: impl Fn(&prism_shell::dock::Item) -> bool) -> usize {
    s.dock.as_ref().unwrap().items.iter().position(what).expect("ícone que devia existir")
}

/// Programas fixados, na ordem em que aparecem.
fn order(s: &Shell) -> Vec<String> {
    s.dock.as_ref().unwrap().pins().into_iter().map(|p| p.id).collect()
}

fn pinned_app(s: &Shell, n: usize) -> usize {
    let all: Vec<usize> = s.dock.as_ref().unwrap().items.iter().enumerate().filter(|(_, i)| i.pinned && i.kind == Kind::App).map(|(i, _)| i).collect();
    all[n]
}

fn looks(s: &mut Shell, dir: &str) {
    for (i, _) in STYLES.iter().enumerate() {
        s.cfg.theme = i;
        s.cfg.glass = config::Glass::of(i);
        s.apply();
        settle(s);
        photo(s, dir, &format!("tema-{i}"));
    }
    // Ajustes nos extremos
    s.cfg.glass = config::Glass { color: Some(0xe0407b), cover: 45, blur: 9, bend: 100, chroma: 100, rim: 100 };
    s.cfg.n.round = 50;
    s.apply();
    settle(s);
    photo(s, dir, "ajuste-rosa");
    s.cfg.glass = config::Glass { color: None, cover: 0, blur: 1, bend: 0, chroma: 0, rim: 0 };
    (s.cfg.n.round, s.cfg.n.gap, s.cfg.n.size, s.cfg.n.margin) = (0, 0, 28, 0);
    s.apply();
    s.dock.as_mut().unwrap().wait_loaded();
    settle(s);
    photo(s, dir, "ajuste-minimo");
    (s.cfg.n.gap, s.cfg.n.size, s.cfg.n.margin, s.cfg.n.round) = (60, 84, 40, 40);
    s.cfg.glass = config::Glass::of(5);
    s.apply();
    s.dock.as_mut().unwrap().wait_loaded();
    settle(s);
    photo(s, dir, "ajuste-maximo");
    for place in [0, 2] {
        (s.cfg.n.gap, s.cfg.n.size, s.cfg.n.margin, s.cfg.n.place) = (17, 48, 8, place);
        s.apply();
        s.dock.as_mut().unwrap().wait_loaded();
        settle(s);
        // Com o ponteiro na ponta, o Dock cresce mas não sai da tela
        let last = s.dock.as_ref().unwrap().items.len() - 1;
        let (x, y) = spot(s, if place == 0 { 0 } else { last });
        s.handle(Event::Move(id(s, Who::Dock), x, y));
        settle(s);
        photo(s, dir, &format!("lado-{place}"));
        s.handle(Event::Leave(id(s, Who::Dock)));
        settle(s);
    }
}

fn effects(s: &mut Shell, dir: &str) {
    let dock = id(s, Who::Dock);
    for hover in 0..5 {
        s.cfg.n.hover = hover;
        s.cfg.n.marks = hover.min(3);
        s.apply();
        s.dock.as_mut().unwrap().wait_loaded();
        settle(s);
        let (x, y) = spot(s, pinned_app(s, 2));
        s.handle(Event::Move(dock, x, y));
        settle(s);
        photo(s, dir, &format!("ponteiro-{hover}"));
        // O ícone embaixo do ponteiro continua sendo o mesmo depois de crescer
        let d = s.dock.as_ref().unwrap();
        assert_eq!(d.at(x as f32, y as f32), Some(pinned_app(s, 2)), "efeito {hover} tirou o ícone do lugar");
        s.handle(Event::Leave(dock));
        settle(s);
    }
    s.cfg.n.hover = 0;
    for launch in 0..5 {
        s.cfg.n.launch = launch;
        s.apply();
        settle(s);
        let at = pinned_app(s, 1);
        s.dock.as_mut().unwrap().bounce(at);
        for shot in 0..4 {
            run(s, 9);
            photo(s, dir, &format!("abrir-{launch}-{shot}"));
        }
        settle(s);
    }
    // Animações desligadas: tudo vai direto para o lugar
    s.cfg.n.speed = 0;
    s.apply();
    s.frame(0.01);
    let (x, y) = spot(s, pinned_app(s, 1));
    s.handle(Event::Move(dock, x, y));
    s.frame(0.01);
    assert!(!s.frame(0.01), "ainda se mexe com as animações desligadas");
    let at = pinned_app(s, 1);
    s.dock.as_mut().unwrap().bounce(at);
    assert!({ s.frame(0.01); !s.frame(0.01) });
}

fn popups(s: &mut Shell, dir: &str) {
    let dock = id(s, Who::Dock);
    let before = order(s);
    let (x, y) = spot(s, pinned_app(s, 3));
    s.handle(Event::Move(dock, x, y));
    settle(s);
    s.handle(Event::Right(dock, x, y));
    assert!(matches!(&s.popup, Some((_, About::Icon(..)))), "o menu do ícone não abriu");
    settle(s);
    let popup = id(s, Who::Popup);
    s.handle(Event::Move(popup, 60, 16 + 6 + 16));
    settle(s);
    s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/menu-icone.bmp"));
    // Um clique no Dock com o menu aberto só o fecha
    click(s, Who::Dock, x, y);
    assert!(s.popup.is_none() && s.pressed == Who::Nobody);

    // "Manter no Dock" tira um que está fechado e, num aberto, só deixa de fixar
    let at = pinned_app(s, 3);
    let (gone, open) = (s.dock.as_ref().unwrap().items[at].pin.id.clone(), !s.dock.as_ref().unwrap().items[at].windows.is_empty());
    s.icon_menu(at);
    s.reply(Reply::Pick(3));
    assert!(!order(s).contains(&gone));
    settle(s);
    assert_eq!(s.dock.as_ref().unwrap().items.iter().any(|i| i.pin.id == gone), open, "sobrou um ícone de programa fechado");
    s.cfg.pins = Some(before.iter().map(|b| Pin::new(b.as_str(), b.as_str())).collect());

    // Programa com janela aberta: lista as janelas e marca a que está em uso
    if let Some(at) = s.dock.as_ref().unwrap().items.iter().position(|i| !i.windows.is_empty()) {
        s.front = s.dock.as_ref().unwrap().items[at].windows.first().map(|h| (*h, String::new()));
        s.icon_menu(at);
        settle(s);
        s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/menu-janelas.bmp"));
        let (d, p) = (s.dock.as_ref().unwrap(), &s.popup.as_ref().unwrap().0.s);
        assert!(p.y + p.out.h - 16 <= d.top() && p.y >= 0, "menu fora do lugar");
        s.close_popup();
    }
    s.prism_menu();
    settle(s);
    for _ in 0..3 {
        s.handle(Event::Key(VK_DOWN.0));
    }
    settle(s);
    s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/menu-prism.bmp"));
    // Esc fecha; Alt+F4 fecha só o menu
    s.handle(Event::Key(VK_ESCAPE.0));
    assert!(s.popup.is_none());
    s.prism_menu();
    let popup = id(s, Who::Popup);
    s.handle(Event::Shut(popup));
    assert!(s.popup.is_none());
    // Clicar na borda da sombra, fora do painel, também fecha
    s.prism_menu();
    click(s, Who::Popup, 2, 2);
    assert!(s.popup.is_none());
    // As quatro entradas, no meio do caminho
    for entry in 0..4 {
        s.cfg.n.entry = entry;
        s.prism_menu();
        run(s, 5);
        s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/entrada-{entry}.bmp"));
        settle(s);
        s.close_popup();
    }
}

fn drags(s: &mut Shell, dir: &str) {
    let dock = id(s, Who::Dock);
    let before = order(s);
    // Leva o primeiro fixado para depois do terceiro
    let (from, to) = (spot(s, pinned_app(s, 0)), spot(s, pinned_app(s, 2)));
    s.handle(Event::Down(dock, from.0, from.1));
    for step in 1..=20 {
        s.handle(Event::Move(dock, from.0 + (to.0 + 14 - from.0) * step / 20, from.1 - 6));
        run(s, 2);
        if step == 13 {
            photo(s, dir, "arrastando");
        }
    }
    s.handle(Event::Up(dock, to.0 + 14, to.1 - 6));
    let mut want = before.clone();
    let first = want.remove(0);
    want.insert(2, first);
    assert_eq!(order(s), want, "a ordem não mudou como devia");
    assert_eq!(config::Config::load().pins.unwrap().into_iter().map(|p| p.id).collect::<Vec<_>>(), want, "a ordem não foi salva");
    settle(s);
    // Um clique que treme um pouco continua sendo clique
    let p = spot(s, pinned_app(s, 0));
    s.handle(Event::Down(dock, p.0, p.1));
    s.handle(Event::Move(dock, p.0 + 3, p.1 + 2));
    assert_eq!(s.dock.as_mut().unwrap().release(), prism_shell::dock::Release::Click(pinned_app(s, 0)));
    s.handle(Event::Leave(dock));
    // Para fora do Dock: remove
    let gone = order(s)[1].clone();
    let p = spot(s, pinned_app(s, 1));
    s.handle(Event::Down(dock, p.0, p.1));
    for step in 1..=12 {
        s.handle(Event::Move(dock, p.0, p.1 - step * 6));
        run(s, 2);
    }
    photo(s, dir, "arrastando-fora");
    s.handle(Event::Up(dock, p.0, p.1 - 72));
    run(s, 8);
    photo(s, dir, "removido");
    settle(s);
    assert!(!order(s).contains(&gone), "soltar fora não removeu");
    // Os que não são da pessoa não saem do lugar
    let trash = find(s, |i| i.kind == Kind::Trash);
    let (n, p) = (order(s), spot(s, trash));
    s.handle(Event::Down(dock, p.0, p.1));
    s.handle(Event::Move(dock, p.0 - 200, p.1 - 60));
    s.handle(Event::Up(dock, p.0 - 200, p.1 - 60));
    assert_eq!(order(s), n);
    assert_eq!(find(s, |i| i.kind == Kind::Trash), trash);
}

fn editing(s: &mut Shell, dir: &str) {
    let before = order(s);
    s.edit(true);
    run(s, 60);
    photo(s, dir, "editar");
    // O "mais" abre o que dá para acrescentar
    let p = spot(s, find(s, |i| i.kind == Kind::Add));
    click(s, Who::Dock, p.0, p.1);
    assert!(matches!(&s.popup, Some((_, About::Add))));
    settle_popup(s);
    s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/menu-mais.bmp"));
    s.reply(Reply::Pick(3));
    assert_eq!(order(s).len(), before.len() + 1, "a divisória não entrou");
    assert!(order(s).last().unwrap().starts_with(config::LINE));
    run(s, 60);
    photo(s, dir, "editar-divisoria");
    // O "menos" remove
    let at = pinned_app(s, 0);
    let (gone, p) = (order(s)[0].clone(), spot(s, at));
    let unit = s.cfg.n.size;
    click(s, Who::Dock, p.0 - unit * 38 / 100, p.1 - 26 + unit * 28 / 100);
    assert!(!order(s).contains(&gone), "o menos não removeu");
    run(s, 80);
    // Renomear pela caixa de texto
    let at = pinned_app(s, 0);
    let who = s.dock.as_ref().unwrap().items[at].pin.id.clone();
    let p = spot(s, at);
    click(s, Who::Dock, p.0 + 8, p.1 + 8);
    assert!(matches!(&s.popup, Some((_, About::Icon(..)))), "editando, o clique devia mostrar as opções");
    s.reply(Reply::Pick(5));
    settle_popup(s);
    s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/renomear.bmp"));
    "Meu | app".chars().for_each(|c| s.handle(Event::Char(c)));
    settle_popup(s);
    s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/renomear-digitado.bmp"));
    s.handle(Event::Key(VK_RETURN.0));
    assert!(s.popup.is_none());
    assert_eq!(s.dock.as_ref().unwrap().items[pinned_app(s, 0)].name, "Meu | app");
    assert_eq!(config::Config::load().pins.unwrap().iter().find(|p| p.id == who).unwrap().name, "Meu   app");
    // Imagem própria, a partir de um arquivo
    let image = format!("{dir}/tema-0.bmp");
    s.dock.as_mut().unwrap().customize(&who, None, Some(image));
    std::thread::sleep(std::time::Duration::from_millis(600));
    s.news();
    run(s, 30);
    // Arquivos soltos entram perto do ponteiro
    let p = spot(s, pinned_app(s, 2));
    let two = [r"C:\Windows\Fonts", r"C:\Windows\regedit.exe"].map(prism_shell::apps::pin_from);
    let d = s.dock.as_mut().unwrap();
    let x = d.s.x + p.0 - 20;
    d.visit(Some(&two[0]), x, None);
    d.welcome(&two, x);
    s.save_pins();
    assert!(order(s).iter().any(|i| i.ends_with("regedit.exe")) && order(s).iter().any(|i| i.ends_with("fonts")));
    assert!(order(s).iter().position(|i| i.ends_with("fonts")).unwrap() < order(s).len() - 1);
    std::thread::sleep(std::time::Duration::from_millis(600));
    s.news();
    run(s, 80);
    photo(s, dir, "editar-soltos");
    // O "pronto" termina
    let p = spot(s, find(s, |i| i.kind == Kind::Done));
    click(s, Who::Dock, p.0, p.1);
    assert!(!s.dock.as_ref().unwrap().editing);
    settle(s);
    assert!(s.dock.as_ref().unwrap().items.iter().all(|i| !matches!(i.kind, Kind::Add | Kind::Done)));
    photo(s, dir, "editado");
}

/// O Dock em edição nunca para de balançar: espera só o menu.
fn settle_popup(s: &mut Shell) {
    run(s, 80);
}

fn menu(s: &mut Shell, dir: &str) {
    s.menu.as_mut().unwrap().wait_loaded();
    let names: String = s.menu.as_ref().unwrap().names().iter().map(|a| format!("{}|{}\n", a.name, a.target)).collect();
    let _ = std::fs::write(format!("{dir}/programas.txt"), names);
    // A tecla Windows chega como este aviso
    for entry in 0..4 {
        s.cfg.n.entry = entry;
        s.apply();
        s.handle(Event::Menu);
        run(s, 7);
        s.menu.as_mut().unwrap().s.photo(&format!("{dir}/menu-entrada-{entry}.bmp"));
        settle(s);
        s.handle(Event::Menu);
    }
    for size in [0, 2, 1] {
        s.cfg.n.menu_size = size;
        s.apply();
        s.handle(Event::Menu);
        s.frame(0.01);
        s.menu.as_mut().unwrap().wait_loaded();
        s.menu.as_mut().unwrap().dirty = true;
        settle(s);
        let m = &mut s.menu.as_mut().unwrap().s;
        assert!(m.x >= 0 && m.y >= 0 && m.x + m.out.w <= 1920 && m.y + m.out.h <= 1090, "menu fora da tela");
        m.photo(&format!("{dir}/menu-{size}.bmp"));
        if size != 1 {
            s.handle(Event::Menu);
        }
    }
    assert!(s.menu.as_ref().unwrap().open);
    // Enter sem escolher nada não pode abrir o primeiro programa por acidente
    s.handle(Event::Key(VK_RETURN.0));
    assert!(s.menu.as_ref().unwrap().open);
    "conf".chars().for_each(|c| s.handle(Event::Char(c)));
    s.frame(0.01);
    s.menu.as_mut().unwrap().wait_loaded();
    s.menu.as_mut().unwrap().dirty = true;
    settle(s);
    s.menu.as_mut().unwrap().s.photo(&format!("{dir}/menu-busca.bmp"));
    // Botão direito num resultado: abre por cima e o painel continua aberto
    let m = id(s, Who::Menu);
    s.handle(Event::Right(m, 16 + 28 + 50, 16 + 76 + 30 + 40));
    assert!(matches!(&s.popup, Some((_, About::Program(_)))), "o menu do programa não abriu");
    settle(s);
    s.popup.as_mut().unwrap().0.s.photo(&format!("{dir}/menu-programa.bmp"));
    // "Fixar no Dock"
    let n = order(s).len();
    s.reply(Reply::Pick(3));
    assert_eq!(order(s).len(), n + 1, "não fixou no Dock");
    s.handle(Event::Right(m, 16 + 28 + 50, 16 + 76 + 30 + 40));
    click(s, Who::Menu, 300, 300);
    assert!(s.popup.is_none() && s.menu.as_ref().unwrap().open, "o clique devia só fechar o menu de cima");
    // Primeiro Esc limpa a busca, o segundo fecha
    s.handle(Event::Key(VK_ESCAPE.0));
    assert!(s.menu.as_ref().unwrap().open);
    s.handle(Event::Key(VK_ESCAPE.0));
    assert!(!s.menu.as_ref().unwrap().open);
}

fn corner(s: &mut Shell, dir: &str) {
    let Some(c) = &mut s.corner else { panic!("sem o canto da área de trabalho") };
    let (w, h, hwnd) = (c.s.out.w, c.s.out.h, c.s.hwnd.0 as isize);
    assert!(c.has(w - 1, h - 1) && !c.has(0, h - 1) && !c.has(w - 1, 0));
    s.handle(Event::Move(hwnd, w - 1, h - 1));
    settle(s);
    s.corner.as_mut().unwrap().s.capture(0..h);
    s.corner.as_mut().unwrap().s.photo(&format!("{dir}/canto.bmp"));
    s.handle(Event::Leave(hwnd));
    settle(s);
}

/// O menu não cobre o Dock, e ele espera o menu de botão direito fechar.
fn hiding(s: &mut Shell, _: &str) {
    s.cfg.on.autohide = true;
    s.apply();
    settle(s);
    assert!(s.dock.as_ref().unwrap().hidden(), "não se escondeu");
    s.handle(Event::Menu);
    let (top, menu) = (s.dock.as_ref().unwrap().top(), &s.menu.as_ref().unwrap().s);
    assert!(menu.y + menu.out.h - 16 <= top && menu.y >= 0, "o menu cobre o Dock: {} e {top}", menu.y + menu.out.h);
    s.handle(Event::Menu);
    // Encostou embaixo e saiu depressa: ele sobe, percebe e se esconde de novo
    s.dock.as_mut().unwrap().peek(960, 1079);
    run(s, 10);
    s.dock.as_mut().unwrap().check(false);
    assert!(s.dock.as_ref().unwrap().mouse.is_some(), "desistiu cedo demais");
    std::thread::sleep(std::time::Duration::from_millis(320));
    s.dock.as_mut().unwrap().check(false);
    settle(s);
    assert!(s.dock.as_ref().unwrap().hidden(), "ficou preso aberto");
    // Chamado, o ponteiro já sobe junto: não pode desistir no meio do caminho
    let dock = id(s, Who::Dock);
    s.dock.as_mut().unwrap().peek(960, 1079);
    run(s, 2);
    let d = s.dock.as_ref().unwrap();
    let (x, y) = (960 - d.s.x, d.top() - d.s.y + 20);
    for _ in 0..40 {
        s.handle(Event::Move(dock, x, y));
        s.frame(0.01);
    }
    assert!(s.dock.as_ref().unwrap().mouse.is_some() && s.dock.as_ref().unwrap().trace().2 as i32 <= y, "desceu com o ponteiro em cima");
    s.handle(Event::Leave(dock));
    settle(s);
    // A tecla Windows traz os dois, e os dois saem juntos
    s.handle(Event::Menu);
    settle(s);
    assert!(s.menu_open() && !s.dock.as_ref().unwrap().hidden(), "o Dock não veio com o menu");
    s.handle(Event::Menu);
    settle(s);
    assert!(s.dock.as_ref().unwrap().hidden(), "o Dock ficou depois do menu");
    // Ponteiro encostado embaixo: aparece; longe: some
    s.dock.as_mut().unwrap().peek(960, 1079);
    settle(s);
    assert!(!s.dock.as_ref().unwrap().hidden());
    s.icon_menu(2);
    settle(s);
    assert!(!s.dock.as_ref().unwrap().hidden(), "sumiu com o menu dele aberto");
    s.handle(Event::Key(VK_ESCAPE.0));
    settle(s);
    assert!(s.dock.as_ref().unwrap().hidden());
}

/// Fotos para a página do projeto, só com ícones e nomes inventados: nada do que a pessoa tem no PC aparece.
/// Imprime onde cada peça fica na tela, para montar a imagem.
fn showcase(s: &mut Shell, dir: &str, icons: &str) {
    use prism_shell::switcher::Win;
    let file = |n: &str| format!(r"{icons}\{n}.png");
    let app = |n: &str| Pin { name: n.into(), icon: file(n), ..Pin::new(n.to_lowercase(), file(n)) };
    s.cfg.pins = Some(["Pastas", "Navegar", "Música", "Conversas", "Notas", "Fotos", "Código", "Agenda", "Jogos"].map(app).to_vec());
    s.cfg.n = Default::default();
    s.cfg.save();
    s.rebuild();
    let own = |n: &str| (prism_shell::surface::nowhere(), prism_shell::apps::Owner { id: n.to_lowercase(), launch: file(n) });
    let open = [own("Música"), own("Navegar"), own("Notas")];
    let sync = |s: &mut Shell| s.dock.as_mut().unwrap().sync(&open, "navegar");
    // A foto precisa do fundo da janela toda, não só do que o vidro usa
    let shoot = |s: &mut Shell, name: &str| {
        let d = s.dock.as_mut().unwrap();
        let h = d.s.out.h;
        d.s.capture(0..h);
        photo(s, dir, name);
    };
    let at = |what: &str, s: &prism_shell::surface::Surface| println!("{what} {} {} {} {}", s.x, s.y, s.out.w, s.out.h);
    s.dock.as_mut().unwrap().customize("shell:recyclebinfolder", None, Some(file("Lixeira")));
    sync(s);
    settle(s);
    s.dock.as_mut().unwrap().wait_loaded();
    std::thread::sleep(std::time::Duration::from_millis(300));
    s.news();
    settle(s);
    shoot(s, "v-dock");
    at("v-dock", &s.dock.as_ref().unwrap().s);
    let (x, y) = spot(s, 4);
    let dock = id(s, Who::Dock);
    println!("mouse {} {}", s.dock.as_ref().unwrap().s.x + x, s.dock.as_ref().unwrap().s.y + y);
    s.handle(Event::Move(dock, x, y));
    settle(s);
    shoot(s, "v-onda");
    at("v-onda", &s.dock.as_ref().unwrap().s);
    s.handle(Event::Leave(dock));
    settle(s);
    // Um arquivo em cima das Notas
    let z = s.dock.as_ref().unwrap().zones().into_iter().find(|z| z.id == "notas").unwrap();
    let x = (z.x.0 + z.x.1) / 2;
    println!("ponteiro {x} {}", z.top + 26);
    for _ in 0..60 {
        s.dock.as_mut().unwrap().visit(None, x, Some("notas"));
        s.frame(0.01);
    }
    shoot(s, "v-arquivo");
    at("v-arquivo", &s.dock.as_ref().unwrap().s);
    s.dock.as_mut().unwrap().visit_over();
    s.edit(true);
    run(s, 60);
    shoot(s, "v-editar");
    at("v-editar", &s.dock.as_ref().unwrap().s);
    s.edit(false);
    settle(s);
    let all = ["Navegar", "Música", "Fotos", "Notas", "Conversas", "Código", "Agenda", "Desenho", "Filmes", "Jogos", "Pastas", "Planilhas"];
    s.menu.as_mut().unwrap().pose(all.iter().map(|n| (n.to_string(), file(n))).collect(), 9, "você");
    // Escondendo-se sozinho, o Dock sobe junto, e o menu abre acima dele
    s.cfg.on.autohide = true;
    s.apply();
    settle(s);
    s.handle(Event::Menu);
    sync(s);
    settle(s);
    shoot(s, "v-dock2");
    at("v-dock2", &s.dock.as_ref().unwrap().s);
    s.menu.as_mut().unwrap().s.photo(&format!("{dir}/v-menu.bmp"));
    at("v-menu", &s.menu.as_ref().unwrap().s);
    s.handle(Event::Menu);
    settle(s);
    let win = |n: &str, title: &str, hidden| Win { hwnd: prism_shell::surface::nowhere(), id: n.to_lowercase(), launch: file(n), title: title.into(), hidden };
    let w = s.switcher.as_mut().unwrap();
    w.show(vec![win("Navegar", "Receita de pão caseiro", false), win("Música", "Maré alta, de Orla", false), win("Notas", "Lista da viagem", false), win("Fotos", "Fim de tarde", false), win("Código", "principal.rs", false)], 1);
    w.wait_loaded();
    let views = w.pose();
    settle(s);
    let w = s.switcher.as_mut().unwrap();
    w.s.photo(&format!("{dir}/v-alttab.bmp"));
    at("v-alttab", &w.s);
    views.iter().for_each(|v| println!("janela {} {} {} {}", v.0, v.1, v.2, v.3));
}

/// O painel do Alt+Tab, com janelas de mentira e depois com a lista de verdade.
fn tabs(s: &mut Shell, dir: &str) {
    use prism_shell::switcher::Win;
    let pins: Vec<Pin> = s.dock.as_ref().unwrap().pins().into_iter().filter(|p| !p.is_line()).collect();
    let wins = |n: usize| -> Vec<Win> {
        let one = |i: usize| {
            let p = &pins[i % pins.len()];
            let title = format!("Janela {} com um nome comprido o bastante para não caber", i + 1);
            Win { hwnd: prism_shell::surface::nowhere(), id: p.id.clone(), launch: p.launch.clone(), title, hidden: i % 5 == 4 }
        };
        (0..n).map(one).collect()
    };
    for n in [1, 3, 8, 14] {
        let w = s.switcher.as_mut().unwrap();
        w.show(wins(n), 1);
        w.wait_loaded();
        settle(s);
        let at = s.switcher.as_ref().unwrap().at;
        s.handle(Event::Tab(Go::Next));
        assert_eq!(s.switcher.as_ref().unwrap().at, (at + 1) % n);
        s.handle(Event::Tab(Go::Back));
        run(s, 3);
        settle(s);
        s.switcher.as_mut().unwrap().s.photo(&format!("{dir}/alt-tab-{n}.bmp"));
        // O X do cartão embaixo do ponteiro: fecha só aquela janela, e o painel continua
        let who = id(s, Who::Switch);
        let w = s.switcher.as_ref().unwrap();
        let ((x, y), left) = (w.cross_at(0), w.len());
        // Abriu embaixo do ponteiro parado: a escolha do Tab continua valendo
        let at = w.at;
        s.handle(Event::Move(who, x - 9, y));
        s.handle(Event::Move(who, x - 8, y));
        assert_eq!(s.switcher.as_ref().unwrap().at, at, "o ponteiro parado roubou a escolha");
        s.handle(Event::Move(who, x, y));
        s.frame(0.01);
        assert!(s.switcher.as_ref().unwrap().on_cross() && s.switcher.as_ref().unwrap().at == 0);
        s.switcher.as_mut().unwrap().s.photo(&format!("{dir}/alt-tab-x-{n}.bmp"));
        s.handle(Event::Down(who, x, y));
        s.frame(0.01);
        settle(s);
        let w = s.switcher.as_ref().unwrap();
        assert_eq!((w.open, w.len()), (n > 1, left - 1), "o X não fechou só uma");
        if n == 1 {
            continue;
        }
        let n = n - 1;
        // Dá a volta nas pontas, e as setas para cima e para baixo não saem do painel
        for k in [VK_UP, VK_UP, VK_DOWN, VK_DOWN, VK_DOWN, VK_LEFT, VK_RIGHT] {
            s.handle(Event::Tab(Go::Key(k.0)));
            s.frame(0.01);
        }
        (0..n * 2 + 1).for_each(|_| s.handle(Event::Tab(Go::Back)));
        assert!(s.switcher.as_ref().unwrap().at < n);
        s.handle(Event::Tab(Go::Key(VK_ESCAPE.0)));
        assert!(!s.switcher.as_ref().unwrap().open);
        settle(s);
    }
    s.handle(Event::Tab(Go::Done));
    // Com a lista de verdade: abre, avança e escolhe. Sem tela, nada vai para a frente
    s.handle(Event::Menu);
    s.handle(Event::Tab(Go::Next));
    assert!(!s.menu_open(), "o menu ficou aberto por baixo");
    settle(s);
    s.handle(Event::Tab(Go::Next));
    s.handle(Event::Tab(Go::Done));
    assert!(!s.switcher.as_ref().unwrap().open);
}

/// Coisas que chegam ao Dock: arquivos do Windows, programas abertos e o menu Iniciar.
fn outside(s: &mut Shell, dir: &str) {
    let screen = |s: &Shell, at: usize| s.dock.as_ref().unwrap().spots()[at].1;
    let before = order(s);
    let file = Pin::new(r"c:\teste\nota.txt", r"C:\Windows\System32\notepad.exe");
    // Entre o segundo e o terceiro fixado: já aparece ali, e a ordem salva não muda ainda
    let (b, c) = (pinned_app(s, 1), pinned_app(s, 2));
    let x = (screen(s, b) + screen(s, c)) / 2;
    for _ in 0..30 {
        s.dock.as_mut().unwrap().visit(Some(&file), x, None);
        s.frame(0.01);
    }
    s.dock.as_mut().unwrap().wait_loaded();
    settle(s);
    photo(s, dir, "visita");
    assert_eq!(order(s), before);
    let at = find(s, |i| i.pin.id == file.id);
    assert!((screen(s, at) - x).abs() <= 2, "o visitante não está embaixo do ponteiro");
    // Parado, nada se mexe: o espaço aberto não pode fugir do ponteiro
    for _ in 0..50 {
        s.dock.as_mut().unwrap().visit(Some(&file), x, None);
        s.frame(0.01);
        assert_eq!(find(s, |i| i.pin.id == file.id), at, "o visitante pula de lugar");
    }
    // Em cima de um ícone: ele se oferece, e o espaço continua onde estava
    let near = s.dock.as_ref().unwrap().zones().into_iter().find(|z| z.id == before[2]).expect("ícone sem lugar para soltar");
    let mid = (near.x.0 + near.x.1) / 2;
    for _ in 0..40 {
        s.dock.as_mut().unwrap().visit(Some(&file), mid, Some(&near.id));
        s.frame(0.01);
    }
    assert_eq!(s.dock.as_ref().unwrap().zones().into_iter().find(|z| z.id == before[2]), Some(near.clone()), "o alvo fugiu do ponteiro");
    photo(s, dir, "visita-abrir");
    // Saiu sem soltar: tudo como antes
    s.dock.as_mut().unwrap().visit_over();
    settle(s);
    assert_eq!(order(s), before);
    assert!(s.dock.as_ref().unwrap().items.iter().all(|i| i.pin.id != file.id));
    // Solto em cima do ícone não fixa; solto entre dois, fixa ali, com os outros que vieram junto
    s.dock.as_mut().unwrap().visit(Some(&file), mid, Some(&near.id));
    s.dock.as_mut().unwrap().welcome(&[file.clone()], mid);
    settle(s);
    assert_eq!(order(s), before);
    let other = Pin::new(r"c:\teste\outra.txt", r"C:\Windows\notepad.exe");
    s.dock.as_mut().unwrap().visit(Some(&file), x, None);
    s.dock.as_mut().unwrap().welcome(&[file.clone(), other.clone()], x);
    let mut want = before.clone();
    want.insert(2, file.id.clone());
    want.insert(3, other.id.clone());
    assert_eq!(order(s), want);
    settle(s);
    // Um já fixado, arrastado de novo do Explorador, só muda de lugar
    let first = s.dock.as_ref().unwrap().pins()[0].clone();
    let end = screen(s, find(s, |i| i.pin.id == other.id)) + 24;
    s.dock.as_mut().unwrap().visit(Some(&first), end, None);
    s.dock.as_mut().unwrap().welcome(std::slice::from_ref(&first), end);
    let first = want.remove(0);
    want.insert(3, first);
    assert_eq!(order(s), want);
    settle(s);

    // Do menu Iniciar: some do menu, aparece no Dock, e solto ali fica
    s.handle(Event::Menu);
    s.menu.as_mut().unwrap().wait_loaded();
    settle(s);
    let taken = order(s);
    let (mx, my) = (s.menu.as_ref().unwrap().s.x, s.menu.as_ref().unwrap().s.y);
    let spot = |s: &Shell, n: usize| s.menu.as_ref().unwrap().spots()[n].clone();
    let app = (0..s.menu.as_ref().unwrap().spots().len()).map(|n| spot(s, n)).find(|a| !taken.contains(&prism_shell::apps::pin_of_app(&a.0).id)).expect("programa fora do Dock");
    let menu = id(s, Who::Menu);
    s.handle(Event::Down(menu, app.1, app.2));
    s.handle(Event::Move(menu, app.1 + 40, app.2 + 10));
    run(s, 3);
    s.menu.as_mut().unwrap().s.photo(&format!("{dir}/menu-na-mao.bmp"));
    let to = (screen(s, pinned_app(s, 1)) + 24, s.dock.as_ref().unwrap().top() + 25);
    for _ in 0..30 {
        s.handle(Event::Move(menu, to.0 - mx, to.1 - my));
        s.frame(0.01);
    }
    photo(s, dir, "do-menu");
    assert_eq!(order(s), taken);
    s.handle(Event::Up(menu, to.0 - mx, to.1 - my));
    settle(s);
    assert!(s.menu_open() && order(s).len() == taken.len() + 1 && order(s)[2] == prism_shell::apps::pin_of_app(&app.0).id, "o programa do menu não ficou no Dock");
    // Dentro do menu: o primeiro fixado vai para depois do terceiro, e Esc no meio desfaz
    let pins = s.menu.as_ref().unwrap().pin_order();
    let (a, c) = (spot(s, 0), spot(s, 2));
    let go = |s: &mut Shell| {
        s.handle(Event::Down(menu, a.1, a.2));
        for i in 1..=10 {
            s.handle(Event::Move(menu, a.1 + (c.1 - a.1) * i / 10, a.2));
            run(s, 2);
        }
    };
    go(s);
    s.handle(Event::Key(VK_ESCAPE.0));
    assert!(s.menu_open() && s.menu.as_ref().unwrap().pin_order() == pins, "Esc não desfez o arrasto");
    s.handle(Event::Up(menu, c.1, c.2));
    settle(s);
    go(s);
    s.menu.as_mut().unwrap().s.photo(&format!("{dir}/menu-arrumando.bmp"));
    s.handle(Event::Up(menu, c.1, c.2));
    settle(s);
    let now = s.menu.as_ref().unwrap().pin_order();
    assert!(now[2] == pins[0] && now[0] == pins[1] && now.len() == pins.len(), "a ordem do menu não mudou: {now:?}");
    s.handle(Event::Menu);
    settle(s);

    // Programa aberto e não fixado: arrastar já o deixa no Dock
    if let Some(at) = s.dock.as_ref().unwrap().items.iter().position(|i| i.kind == Kind::App && !i.pinned) {
        let who = s.dock.as_ref().unwrap().items[at].pin.id.clone();
        let (from, to, dock) = (spot_of(s, at), spot_of(s, pinned_app(s, 0)), id(s, Who::Dock));
        s.handle(Event::Down(dock, from.0, from.1));
        for i in 1..=20 {
            s.handle(Event::Move(dock, from.0 + (to.0 - 14 - from.0) * i / 20, from.1));
            run(s, 2);
        }
        s.handle(Event::Up(dock, to.0 - 14, to.1));
        settle(s);
        assert_eq!(order(s)[0], who, "programa aberto não ficou onde foi solto");
    }
    // Deixa os fixados do menu como estavam
    s.menu.as_mut().unwrap().set_pins(pins);
}

fn spot_of(s: &Shell, at: usize) -> (i32, i32) {
    spot(s, at)
}

/// Vai e vem de um valor ao longo do tempo: quantas viradas e o tamanho da maior volta, de ponta a ponta.
fn wobble(v: &[f32]) -> (usize, f32) {
    let (mut turns, mut worst, mut dir, mut peak, mut last) = (0, 0.0f32, 0.0f32, v[0], v[0]);
    for x in v {
        let d = x - peak;
        if dir == 0.0 {
            if d.abs() > 0.05 {
                (dir, peak) = (d.signum(), *x);
            }
        } else if d * dir >= 0.0 {
            peak = *x;
        } else if d.abs() > 0.05 {
            if turns > 0 {
                worst = worst.max((peak - last).abs());
            }
            (turns, last, dir, peak) = (turns + 1, peak, -dir, *x);
        }
    }
    (turns, worst.max(if turns > 0 { (peak - last).abs() } else { 0.0 }))
}

/// O ponteiro passa devagar pelo Dock e depois para: o vidro e os ícones longe dele não podem tremer.
fn shake(s: &mut Shell, _: &str) {
    let dock = id(s, Who::Dock);
    for hover in 0..5 {
        s.cfg.n.hover = hover;
        s.apply();
        settle(s);
        let (from, to) = (spot(s, 1), spot(s, 9));
        let mut all = vec![];
        let steps = 260;
        for i in 0..steps {
            s.handle(Event::Move(dock, from.0 + (to.0 - from.0) * i / steps, from.1));
            s.frame(0.01);
            all.push(s.dock.as_ref().unwrap().trace());
        }
        let left = wobble(&all.iter().map(|a| a.0).collect::<Vec<_>>());
        let wide = wobble(&all.iter().map(|a| a.1).collect::<Vec<_>>());
        let first = wobble(&all.iter().map(|a| a.3[0].0).collect::<Vec<_>>());
        let last = wobble(&all.iter().map(|a| a.3.last().unwrap().0).collect::<Vec<_>>());
        for (what, w) in [("a borda", left), ("a largura", wide), ("o primeiro ícone", first), ("o último ícone", last)] {
            // Uma virada só, de até um ponto e pouco, é a onda chegando perto da divisória; tremer é ir e voltar
            assert!(w.1 < 0.5 || w.0 <= 1 && w.1 < 1.5, "com o efeito {hover}, {what} balança: {w:?}");
        }
        for _ in 0..100 {
            s.handle(Event::Move(dock, to.0, to.1));
            s.frame(0.01);
        }
        let a = s.dock.as_ref().unwrap().trace();
        s.handle(Event::Move(dock, to.0, to.1));
        s.frame(0.01);
        assert_eq!(a, s.dock.as_ref().unwrap().trace(), "treme com o ponteiro parado");
        s.handle(Event::Leave(dock));
        settle(s);
    }
}

/// Vídeo e jogo em tela cheia: num o Dock continua ao alcance, no outro o Prism sai do caminho.
fn covers(s: &mut Shell, _: &str) {
    let hwnd = |s: &Shell| s.dock.as_ref().unwrap().s.hwnd;
    let hidden = |s: &mut Shell| {
        settle(s);
        let hidden = s.dock.as_ref().unwrap().hidden();
        // Escondido, não gasta nada copiando a tela
        assert_eq!(s.seen().contains(&Who::Dock), !hidden);
        hidden
    };
    let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    for autohide in [false, true] {
        s.cfg.on.autohide = autohide;
        s.apply();
        assert_eq!(hidden(s), autohide);
        s.cover(Cover::App);
        assert!(hidden(s), "ficou por cima do vídeo");
        // Passar pela borda a caminho dos botões do vídeo não o chama; parar nela, sim
        s.dock.as_mut().unwrap().peek(960, 1079);
        assert!(hidden(s), "subiu só de o ponteiro passar");
        wait(200);
        s.dock.as_mut().unwrap().peek(960, 1000);
        wait(100);
        s.dock.as_mut().unwrap().peek(960, 1079);
        assert!(hidden(s), "a contagem devia recomeçar");
        wait(300);
        s.dock.as_mut().unwrap().peek(960, 1079);
        assert!(!hidden(s), "não subiu num vídeo");
        wait(320);
        s.dock.as_mut().unwrap().check(false);
        assert!(hidden(s), "não voltou a se esconder");
        // O menu abre por cima do vídeo e traz o Dock junto
        s.handle(Event::Menu);
        assert!(!hidden(s) && s.seen() == [Who::Dock, Who::Menu]);
        s.handle(Event::Menu);
        s.cover(Cover::Nothing);
        assert_eq!(hidden(s), autohide, "o vídeo acabou e o Dock não voltou ao normal");
    }
    s.cfg.on.autohide = false;
    s.apply();
    assert!(!hidden(s));
    // Entrar num jogo encerra a edição e para tudo
    s.edit(true);
    run(s, 5);
    let before = hwnd(s);
    s.cover(Cover::Game);
    assert!(s.seen().is_empty() && !s.dock.as_ref().unwrap().editing);
    s.dock.as_mut().unwrap().dirty = true;
    assert!(!s.frame(0.01), "desenhou com um jogo na tela");
    // A tecla Windows no meio do jogo mostra os dois, e fechar o menu devolve a tela a ele
    s.handle(Event::Menu);
    assert!(!hidden(s) && s.seen() == [Who::Dock, Who::Menu], "o Dock não veio com o menu no jogo");
    s.handle(Event::Menu);
    s.frame(0.01);
    assert!(s.seen().is_empty() && !s.frame(0.01), "sobrou algo por cima do jogo");
    // Ele troca a resolução: as peças só são refeitas depois, e uma vez só
    for _ in 0..4 {
        s.handle(Event::Rebuild);
        s.handle(Event::Place);
    }
    assert!(hwnd(s) == before && s.stale, "refez as peças no meio do jogo");
    s.cover(Cover::Nothing);
    let after = hwnd(s);
    assert!(after != before && !s.stale, "não refez depois do jogo");
    s.dock.as_mut().unwrap().wait_loaded();
    assert!(!hidden(s) && s.seen() == [Who::Dock]);
    s.cover(Cover::Game);
    s.cover(Cover::Nothing);
    assert_eq!(hwnd(s), after, "refez sem precisar");
    // Do jogo direto para um vídeo, com a tela mudada
    s.cover(Cover::Game);
    s.handle(Event::Rebuild);
    s.cover(Cover::App);
    assert!(hidden(s) && hwnd(s) != after, "o Dock novo apareceu por cima do vídeo");
    s.cover(Cover::Nothing);
    assert!(!hidden(s));
    // Avisos repetidos viram um
    QUEUE.take();
    for e in [Event::Rebuild, Event::Place, Event::Rebuild, Event::Reload, Event::Place, Event::Rebuild] {
        push(e);
    }
    assert_eq!(QUEUE.take(), [Event::Rebuild, Event::Place, Event::Reload]);
}

/// Liga e desliga cada peça: o Dock não pode ser remontado por causa das outras.
fn switches(s: &mut Shell, dir: &str) {
    let hwnd = |s: &Shell| s.dock.as_ref().map(|d| d.s.hwnd.0 as isize);
    let before = hwnd(s);
    let set = |s: &mut Shell, key: &str, v: &str| {
        let path = config::folder().join("shell.txt");
        let text = std::fs::read_to_string(&path).unwrap();
        config::write(&path, &prism_shell::ext::with_line(&text, key, v));
        s.handle(Event::Reload);
        settle(s);
    };
    s.cfg.save();
    for key in ["canto", "menu", "alt_tab", "barra", "iniciar", "lixeira"] {
        for v in ["nao", "sim", "nao", "sim"] {
            set(s, key, v);
            assert_eq!(hwnd(s), before, "{key}={v} remontou o Dock");
        }
    }
    s.dock.as_mut().unwrap().wait_loaded();
    settle(s);
    assert!(s.menu.is_some() && s.corner.is_some() && s.bar.is_some());
    let d = s.dock.as_ref().unwrap();
    assert!(d.items.first().unwrap().ready() && d.items.last().unwrap().ready(), "voltou sem imagem");
    photo(s, dir, "religado");
    set(s, "barra", "nao");
    // Tema novo traz os ajustes dele e fica gravado
    set(s, "tema", "3");
    assert_eq!(s.cfg.glass, config::Glass::of(3));
    set(s, "cobertura", "77");
    assert_eq!((s.cfg.glass.cover, config::Config::load().glass.cover), (77, 77));
    set(s, "tema", "1");
    assert_eq!(config::Config::load().glass, config::Glass::of(1));
    // Dock desligado e de volta
    set(s, "barra", "sim");
    set(s, "dock", "nao");
    assert!(s.dock.is_none());
    set(s, "dock", "sim");
    assert!(s.dock.is_some());
    set(s, "barra", "nao");
}

/// Milhares de ações ao acaso, sempre a mesma sequência: nada pode travar nem perder os ícones da pessoa.
fn chaos(s: &mut Shell, _: &str) {
    let mut seed = 0x2545f491u32;
    let mut roll = |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    for turn in 0..6000 {
        let (w, h) = { let d = &s.dock.as_ref().unwrap().s; (d.out.w, d.out.h) };
        let (x, y) = (roll(w as u32 + 40) as i32 - 20, roll(h as u32 + 40) as i32 - 20);
        let who = match roll(8) {
            0 if s.popup.is_some() => Who::Popup,
            1 if s.menu.as_ref().is_some_and(|m| m.open) => Who::Menu,
            2 if s.corner.is_some() => Who::Corner,
            _ => Who::Dock,
        };
        let id = id(s, who);
        match roll(30) {
            0..=11 => s.handle(Event::Move(id, x, y)),
            12 | 13 => s.handle(Event::Leave(id)),
            // Clicar abriria programas de verdade: aperta e solta em pontos diferentes, ou cancela
            14..=16 if who != Who::Menu => s.handle(Event::Down(id, x, y)),
            17 => s.dock.as_mut().unwrap().cancel(),
            18 | 19 => s.handle(Event::Right(id, x, y)),
            20 => s.handle(Event::Key([VK_DOWN, VK_UP, VK_ESCAPE, VK_LEFT, VK_RIGHT][roll(5) as usize].0)),
            21 => s.handle(Event::Char(['a', 'é', '\u{8}', '日'][roll(4) as usize])),
            22 if roll(3) == 0 => s.cover([Cover::Nothing, Cover::App, Cover::Game][roll(3) as usize]),
            22 => s.edit(roll(2) == 0),
            23 if roll(20) == 0 => s.handle(Event::Rebuild),
            23 => s.handle(Event::Wheel(id, if roll(2) == 0 { 120 } else { -120 })),
            24 => s.handle(Event::Menu),
            25 => {
                let n = &mut s.cfg.n;
                (n.size, n.gap, n.grow, n.hover, n.launch) = (28 + roll(57) as i32, roll(61) as i32, roll(121) as i32, roll(5) as i32, roll(5) as i32);
                (n.speed, n.elastic, n.place, n.marks, n.entry) = (roll(4) as i32, roll(101) as i32, roll(3) as i32, roll(4) as i32, roll(4) as i32);
                (s.cfg.on.trash, s.cfg.on.start, s.cfg.on.autohide) = (roll(2) == 0, roll(2) == 0, roll(2) == 0);
                s.apply();
            }
            26 => {
                let d = s.dock.as_mut().unwrap();
                if d.pins().len() < 14 {
                    d.add_line();
                }
            }
            27 => {
                // Arrasta e solta, que não abre nada
                let d = s.dock.as_mut().unwrap();
                d.press(x as f32, y as f32);
                d.moved(x as f32 + 60.0, y as f32);
                d.moved(x as f32 + roll(200) as f32 - 100.0, y as f32 - roll(80) as f32);
                d.release();
            }
            28 => {
                let d = s.dock.as_mut().unwrap();
                if let Some(at) = d.items.iter().position(|i| i.editable() && i.kind == Kind::Line) {
                    d.set_pinned(at, false);
                }
            }
            29 if roll(2) == 0 => {
                // Algo de fora passa por cima e desiste
                let d = s.dock.as_mut().unwrap();
                let into = d.zones().get(roll(12) as usize).map(|z| z.id.clone()).filter(|_| roll(2) == 0);
                let pin = Pin::new("c:\\x.txt", "C:\\x.txt");
                d.visit((roll(4) > 0).then_some(&pin), d.s.x + x, into.as_deref());
                if roll(2) == 0 {
                    d.visit_over();
                }
            }
            _ => s.handle(Event::Windows),
        }
        run(s, 1 + roll(3) as usize);
        assert!(s.dock.as_ref().unwrap().items.len() < 60, "ícones demais na volta {turn}");
    }
    // Nenhum programa fixado se perdeu; arrastar um aberto pode ter fixado outros
    s.dock.as_mut().unwrap().visit_over();
    let kept = order(s);
    for p in s.cfg.pins.iter().flatten().filter(|p| !p.is_line()) {
        assert!(kept.contains(&p.id), "sumiu dos fixados: {}", p.id);
    }
    assert_eq!(kept.iter().collect::<std::collections::HashSet<_>>().len(), kept.len(), "ícone repetido");
    s.close_popup();
    s.edit(false);
    s.cover(Cover::Nothing);
}

/// Tempo de um quadro de cada peça. O monitor de 100 Hz dá 10 ms para tudo.
fn speed(s: &mut Shell, _: &str) {
    let time = |s: &mut Shell, name: &str, n: usize, f: &mut dyn FnMut(&mut Shell, usize)| {
        let mut worst = 0.0f32;
        let all = Instant::now();
        for i in 0..n {
            let t = Instant::now();
            f(s, i);
            worst = worst.max(t.elapsed().as_secs_f32() * 1000.0);
        }
        println!("  {name}: {:.2} ms em média, {worst:.2} no pior", all.elapsed().as_secs_f32() * 1000.0 / n as f32);
    };
    let dock = id(s, Who::Dock);
    let (x, y) = spot(s, 1);
    time(s, "Dock com o ponteiro passando", 300, &mut |s, i| {
        s.handle(Event::Move(dock, x + i as i32 * 2, y));
        s.frame(0.01);
    });
    s.handle(Event::Leave(dock));
    settle(s);
    s.edit(true);
    time(s, "Dock em edição", 200, &mut |s, _| {
        s.frame(0.01);
    });
    s.edit(false);
    settle(s);
    time(s, "menu abrindo", 20, &mut |s, _| s.handle(Event::Menu));
    if !s.menu.as_ref().unwrap().open {
        s.handle(Event::Menu);
    }
    time(s, "menu, entrada em cascata", 60, &mut |s, _| {
        s.frame(0.01);
    });
    settle(s);
    time(s, "menu rolando", 100, &mut |s, i| {
        let m = id(s, Who::Menu);
        if i % 10 == 0 {
            s.handle(Event::Wheel(m, -120));
        }
        s.frame(0.01);
    });
    s.handle(Event::Menu);
}
