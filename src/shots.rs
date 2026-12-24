//! Só em debug: com ISLAND_SHOT=<pasta>, a ilha passa pelos estados, salva um PNG de cada e sai.
//! ISLAND_THEME escolhe o tema pelo nome. Usa conteúdo de exemplo e não grava configurações.
use crate::app::{App, TABS};
use crate::gfx::Gpu;
use egui::Context;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Shots {
    dir: PathBuf,
    index: usize,
    next_at: Instant,
    ready: bool,
}

/// Estados além das abas: parada, mouse em cima, aviso, timer, letra, notas, QR.
const EXTRA: usize = 7;

impl Shots {
    pub fn from_env() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("ISLAND_SHOT")?);
        let _ = std::fs::create_dir_all(&dir);
        Some(Self { dir, index: 0, next_at: Instant::now() + Duration::from_millis(2600), ready: false })
    }
}

pub fn before(app: &mut App, ctx: &Context) {
    let Some(s) = &mut app.shots else { return };
    ctx.request_repaint();
    if !s.ready {
        s.ready = true;
        app.core.clips.demo();
        app.core.notes.demo();
        app.core.shelf.files = vec!["C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg".into(), "C:\\Windows\\notepad.exe".into(), "C:\\Windows\\win.ini".into()];
        if let Ok(name) = std::env::var("ISLAND_THEME") {
            if let Some(t) = crate::theme::presets().into_iter().find(|t| t.name.as_deref() == Some(&name)) {
                app.core.cfg.glass_theme = t;
            }
            app.core.cfg.glass = name != "Preto";
        }
        if let Some(t) = &app.core.track {
            app.core.lyrics.demo(&t.title, &t.artist);
        }
    }
}

pub fn force(app: &mut App) {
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
    if Instant::now() < s.next_at || !settled {
        return;
    }
    if let Ok((w, h, px)) = gpu.read_frame() {
        let back = gpu.read_backdrop();
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            let i = ((y * w + x) * 4) as usize;
            let a = 255 - px[i + 3] as u32;
            let over = |k: usize| {
                let b = back.as_ref().map_or(90, |b| b[i + k] as u32);
                (px[i + k] as u32 + b * a / 255).min(255) as u8
            };
            image::Rgb([over(2), over(1), over(0)])
        });
        let _ = img.save(s.dir.join(format!("{:02}.png", s.index)));
    }
    s.index += 1;
    s.next_at = Instant::now() + Duration::from_millis(if s.index > 4 { 750 } else { 900 });
    if s.index >= 4 + TABS.len() + EXTRA - 4 {
        app.core.ask_quit = true;
    }
    ctx.request_repaint();
}
