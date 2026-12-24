//! Só em debug: com ISLAND_SHOT=<pasta>, a ilha passa pelos estados, salva um PNG de cada e sai.
//! Usa conteúdo de exemplo e não grava configurações. Opções:
//! ISLAND_THEME=<nome do tema>, ISLAND_COVER=<capa da música>, ISLAND_ZOOM=<tamanho>,
//! ISLAND_BACK=<imagem> (fundo no lugar da tela; a janela fica fora do monitor) e
//! ISLAND_FILM=1 (em vez de fotos, grava o roteiro `SCRIPT` em film.rgb e film.txt).
use crate::app::{App, TABS, Tab};
use crate::gfx::Gpu;
use egui::Context;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Shots {
    dir: PathBuf,
    index: usize,
    next_at: Instant,
    ready: bool,
    film: Option<Film>,
}

struct Film {
    start: Instant,
    last: Option<f32>,
    pixels: std::fs::File,
    times: std::fs::File,
}

/// Roteiro do filme: (segundo, mouse em cima, aba aberta).
const SCRIPT: [(f32, bool, Option<Tab>); 8] = [
    (0.0, false, None),
    (1.0, true, None),
    (2.3, true, Some(Tab::Home)),
    (4.8, true, Some(Tab::Search)),
    (6.6, true, Some(Tab::Focus)),
    (8.4, true, Some(Tab::Home)),
    (10.0, false, None),
    (11.4, false, None),
];
/// Pedaço da janela que entra no filme, em pontos: largura e altura a partir do topo, no meio.
const FILM: (f32, f32) = (760.0, 372.0);

fn option(name: &str) -> Option<String> {
    std::env::var("ISLAND_SHOT").ok()?;
    std::env::var(name).ok()
}

pub fn zoom() -> Option<f32> {
    option("ISLAND_ZOOM")?.parse().ok()
}

pub fn staged() -> bool {
    option("ISLAND_BACK").is_some()
}

/// Fundo das fotos no lugar da tela de verdade, em BGRA.
pub fn backdrop(w: u32, h: u32) -> Option<Vec<u8>> {
    let img = image::open(option("ISLAND_BACK")?).ok()?;
    let mut px = img.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgba8().into_raw();
    px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    Some(px)
}

/// Estados além das abas: parada, mouse em cima, aviso, timer, letra, notas, QR.
const EXTRA: usize = 7;

impl Shots {
    pub fn from_env() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("ISLAND_SHOT")?);
        let _ = std::fs::create_dir_all(&dir);
        let next_at = Instant::now() + Duration::from_millis(2600);
        let film = option("ISLAND_FILM").and_then(|_| {
            let file = |name: &str| std::fs::File::create(dir.join(name)).ok();
            Some(Film { start: next_at, last: None, pixels: file("film.rgb")?, times: file("film.txt")? })
        });
        Some(Self { dir, index: 0, next_at, ready: false, film })
    }
}

pub fn before(app: &mut App, ctx: &Context) {
    let Some(s) = &mut app.shots else { return };
    ctx.request_repaint();
    if !s.ready {
        s.ready = true;
        // As fotos não dependem do que está aberto no PC
        app.core.cfg.hide_fullscreen = false;
        app.core.demo = Some(crate::services::media::Track::demo(std::env::var_os("ISLAND_COVER").map(PathBuf::from).as_deref()));
        app.core.clips.demo();
        app.core.notes.demo();
        app.core.shelf.files = vec!["C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg".into(), "C:\\Windows\\notepad.exe".into(), "C:\\Windows\\win.ini".into()];
        if let Ok(name) = std::env::var("ISLAND_THEME") {
            if let Some(t) = crate::theme::presets().into_iter().find(|t| t.name.as_deref() == Some(&name)) {
                app.core.cfg.glass_theme = t;
            }
            app.core.cfg.glass = name != "Preto";
        }
        if let Some(t) = &app.core.demo {
            app.core.lyrics.demo(&t.title, &t.artist);
        }
    }
}

pub fn force(app: &mut App) {
    if let Some(f) = app.shots.as_ref().and_then(|s| s.film.as_ref()) {
        let t = Instant::now().saturating_duration_since(f.start).as_secs_f32();
        let now = SCRIPT.iter().rev().find(|s| t >= s.0).unwrap_or(&SCRIPT[0]);
        app.hovered = now.1;
        app.open = now.2.is_some();
        app.tab = now.2.unwrap_or(app.tab);
        app.demo(None);
        return;
    }
    let Some(i) = app.shots.as_ref().map(|s| s.index) else { return };
    app.hovered = i == 1;
    app.open = i >= 4;
    match i {
        2 if app.core.toast.is_none() => app.core.say(lucide_icons::Icon::Check, "Texto limpo e pronto para colar"),
        3 => {
            app.core.toast = None;
            app.hovered = true;
            if !app.core.pomodoro.running() {
                app.core.pomodoro.toggle();
            }
        }
        4.. => app.tab = TABS.get(i - 4).map_or(app.tab, |t| t.0),
        _ => {}
    }
    app.demo(i.checked_sub(4 + TABS.len()));
}

pub fn after(app: &mut App, ctx: &Context, gpu: &mut Gpu) {
    let settled = app.settled();
    let Some(s) = &mut app.shots else { return };
    if let Some(f) = &mut s.film {
        let end = SCRIPT[SCRIPT.len() - 1].0;
        let t = Instant::now().saturating_duration_since(f.start).as_secs_f32();
        if t > 0.0 && f.last.is_none_or(|l| t - l >= 0.031) {
            if let Some(img) = photo(gpu) {
                let k = ctx.pixels_per_point();
                let (w, h) = ((FILM.0 * k) as u32, (FILM.1 * k) as u32);
                let part = image::imageops::crop_imm(&img, (img.width() - w) / 2, 0, w, h).to_image();
                let _ = f.pixels.write_all(part.as_raw());
                let _ = writeln!(f.times, "{t:.3} {w} {h}");
            }
            f.last = Some(t);
        }
        if t > end {
            app.core.ask_quit = true;
        }
        ctx.request_repaint();
        return;
    }
    if Instant::now() < s.next_at || !settled {
        return;
    }
    if let Some(img) = photo(gpu) {
        let _ = img.save(s.dir.join(format!("{:02}.png", s.index)));
    }
    s.index += 1;
    s.next_at = Instant::now() + Duration::from_millis(if s.index > 4 { 750 } else { 900 });
    if s.index >= 4 + TABS.len() + EXTRA - 4 {
        app.core.ask_quit = true;
    }
    ctx.request_repaint();
}

/// O quadro atual da ilha por cima do fundo.
fn photo(gpu: &Gpu) -> Option<image::RgbImage> {
    let (w, h, px) = gpu.read_frame().ok()?;
    let back = gpu.read_backdrop();
    Some(image::RgbImage::from_fn(w, h, |x, y| {
        let i = ((y * w + x) * 4) as usize;
        let a = 255 - px[i + 3] as u32;
        let over = |k: usize| {
            let b = back.as_ref().map_or(90, |b| b[i + k] as u32);
            (px[i + k] as u32 + b * a / 255).min(255) as u8
        };
        image::Rgb([over(2), over(1), over(0)])
    }))
}
