//! Ações que olham para a tela: print, ler texto, ler QR e pipeta. Cada uma roda numa thread e manda
//! o resultado de volta pelo canal.
use super::{clipboard, system};
use crate::gfx::screenshot;
use crate::theme::{Rgb, to_hex};
use egui::Context;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum Done {
    /// Imagem salva neste caminho
    Shot(PathBuf),
    Text(String),
    Qr(Vec<String>),
    Color(Rgb),
    Video(PathBuf),
    /// Nada para mostrar além do aviso
    Note(String),
    Failed(String),
}

/// Para onde as ações mandam o resultado.
#[derive(Clone)]
pub struct Outbox {
    pub tx: Sender<Done>,
    pub ctx: Context,
}

impl Outbox {
    pub fn send(&self, d: Done) {
        let _ = self.tx.send(d);
        self.ctx.request_repaint();
    }

    fn run(&self, work: impl FnOnce() -> Option<Done> + Send + 'static) {
        let me = self.clone();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            if let Some(d) = work() {
                me.send(d);
            }
        });
    }
}

/// Área que cobre todos os monitores.
fn whole_desktop() -> RECT {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        RECT { left: x, top: y, right: x + w, bottom: y + h }
    }
}

fn primary() -> RECT {
    unsafe { RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) } }
}

fn grab(r: RECT) -> windows::core::Result<image::RgbaImage> {
    let mut px = screenshot(r)?;
    px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    Ok(image::RgbaImage::from_raw((r.right - r.left) as u32, (r.bottom - r.top) as u32, px).expect("tamanho certo"))
}

/// Print do monitor principal: salva em Imagens\Ilha e copia.
pub fn fullscreen(out: &Outbox) {
    out.run(|| {
        // Dá tempo de a ilha recolher
        std::thread::sleep(Duration::from_millis(260));
        let img = match grab(primary()) {
            Ok(i) => i,
            Err(e) => return Some(Done::Failed(format!("Não consegui fotografar a tela: {e}"))),
        };
        let path = system::media_folder("Pictures").join(format!("Tela {}.png", system::file_stamp()));
        if let Err(e) = img.save(&path) {
            return Some(Done::Failed(format!("Não consegui salvar a imagem: {e}")));
        }
        clipboard::set_image(&img);
        Some(Done::Shot(path))
    });
}

/// Abre o recorte do Windows e espera a imagem. None se o usuário desistir.
fn snip() -> Option<image::RgbaImage> {
    let before = unsafe { GetClipboardSequenceNumber() };
    clipboard::SKIP_IMAGE.store(true, Ordering::Relaxed);
    let start = Instant::now();
    let mut found = None;
    if system::launch("ms-screenclip:").is_ok() {
        while start.elapsed() < Duration::from_secs(45) && found.is_none() {
            std::thread::sleep(Duration::from_millis(120));
            if unsafe { GetClipboardSequenceNumber() } != before {
                found = clipboard::image();
            }
        }
    }
    // O histórico olha a área de transferência a cada meio segundo: espera ele passar pela imagem
    std::thread::sleep(Duration::from_millis(650));
    clipboard::SKIP_IMAGE.store(false, Ordering::Relaxed);
    found
}

/// O usuário recorta um pedaço da tela e o texto dele vai para a área de transferência.
pub fn read_text(out: &Outbox) {
    out.run(|| {
        let img = snip()?;
        Some(match ocr(&img) {
            Ok(t) if t.trim().is_empty() => Done::Note("Não achei texto nesse recorte".into()),
            Ok(t) => {
                clipboard::set_text(&t);
                Done::Text(t)
            }
            Err(e) => Done::Failed(e),
        })
    });
}

fn ocr(img: &image::RgbaImage) -> Result<String, String> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| "O Windows não tem leitura de texto instalada para o seu idioma.".to_string())?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600);
    // Letra pequena é lida bem melhor com o dobro do tamanho
    let (w, h) = img.dimensions();
    let k = if w * 2 <= max && h * 2 <= max && h < 900 { 2.0 } else { (max as f32 / w.max(h) as f32).min(1.0) };
    let (w, h) = (((w as f32 * k) as u32).max(40), ((h as f32 * k) as u32).max(40));
    let mut px = image::imageops::resize(img, w, h, image::imageops::FilterType::CatmullRom).into_raw();
    px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    (|| -> windows::core::Result<String> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(&px)?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, w as i32, h as i32)?;
        let result = engine.RecognizeAsync(&bmp)?.get()?;
        let lines: Vec<String> = result.Lines()?.into_iter().filter_map(|l| l.Text().ok().map(|t| t.to_string())).collect();
        Ok(lines.join("\r\n"))
    })()
    .map_err(|e| format!("A leitura do texto falhou: {e}"))
}

/// Procura códigos QR em toda a tela, sem precisar recortar.
pub fn read_qr(out: &Outbox) {
    out.run(|| {
        std::thread::sleep(Duration::from_millis(260));
        let img = match grab(whole_desktop()) {
            Ok(i) => i,
            Err(e) => return Some(Done::Failed(format!("Não consegui olhar a tela: {e}"))),
        };
        let found = decode_qr(&img);
        Some(if found.is_empty() { Done::Note("Nenhum código QR na tela".into()) } else { Done::Qr(found) })
    });
}

fn decode_qr(img: &image::RgbaImage) -> Vec<String> {
    let gray = image::imageops::grayscale(img);
    let try_size = |g: &image::GrayImage| -> Vec<String> {
        let (w, h) = (g.width() as usize, g.height() as usize);
        let mut p = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| g.get_pixel(x as u32, y as u32).0[0]);
        p.detect_grids().into_iter().filter_map(|g| g.decode().ok().map(|(_, s)| s)).collect()
    };
    let mut found = try_size(&gray);
    if found.is_empty() {
        // Código muito pequeno: tenta de novo ampliado
        let big = image::imageops::resize(&gray, gray.width() * 2, gray.height() * 2, image::imageops::FilterType::Triangle);
        found = try_size(&big);
    }
    found.dedup();
    found
}

/// Tira a formatação do texto copiado, para colar puro em qualquer lugar.
pub fn clean_text(out: &Outbox) {
    out.run(|| {
        let Some(t) = clipboard::text().filter(|t| !t.trim().is_empty()) else {
            return Some(Done::Note("Não há texto copiado".into()));
        };
        clipboard::set_text(&clean(&t));
        Some(Done::Note("Texto limpo e pronto para colar".into()))
    });
}

/// Sem caracteres invisíveis, espaços especiais nem espaço sobrando no fim das linhas.
fn clean(t: &str) -> String {
    let t: String = t
        .chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{feff}' | '\u{ad}'))
        .map(|c| if matches!(c, '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}') { ' ' } else { c })
        .collect();
    t.lines().map(str::trim_end).collect::<Vec<_>>().join("\r\n").trim().to_owned()
}

// ---------- pipeta ----------

/// Lado do quadrado ampliado em volta do cursor, em pixels da tela.
pub const LOUPE: usize = 11;

/// O que está embaixo do cursor enquanto a pipeta está aberta.
#[derive(Clone)]
pub struct Loupe {
    pub px: Vec<Rgb>,
}

impl Loupe {
    pub fn center(&self) -> Rgb {
        self.px.get(LOUPE * LOUPE / 2).copied().unwrap_or_default()
    }
}

const IDLE: u32 = 0;
const PICKED: u32 = 1;
const CANCELED: u32 = 2;
static CLICK: AtomicU32 = AtomicU32::new(IDLE);

/// Segura os cliques enquanto a pipeta está aberta, para não apertar o que está embaixo.
unsafe extern "system" fn on_mouse(code: i32, what: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        match what.0 as u32 {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => return LRESULT(1),
            WM_LBUTTONUP => {
                CLICK.store(PICKED, Ordering::Relaxed);
                return LRESULT(1);
            }
            WM_RBUTTONUP => {
                CLICK.store(CANCELED, Ordering::Relaxed);
                return LRESULT(1);
            }
            _ => {}
        }
    }
    unsafe { CallNextHookEx(None, code, what, data) }
}

/// Abre a pipeta. A lente fica em `view` até o usuário clicar (copia a cor) ou apertar Esc.
pub fn pick_color(out: &Outbox, view: Arc<Mutex<Option<Loupe>>>) {
    let me = out.clone();
    std::thread::spawn(move || unsafe {
        CLICK.store(IDLE, Ordering::Relaxed);
        let module = GetModuleHandleW(None).unwrap_or_default();
        let Ok(hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(module.into()), 0) else {
            return me.send(Done::Failed("A pipeta não conseguiu abrir".into()));
        };
        let start = Instant::now();
        let end = loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, Some(HWND::default()), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            let (x, y) = system::cursor();
            let half = LOUPE as i32 / 2;
            if let Ok(px) = screenshot(RECT { left: x - half, top: y - half, right: x + half + 1, bottom: y + half + 1 }) {
                let px = px.chunks_exact(4).map(|p| [p[2], p[1], p[0]]).collect();
                *view.lock().unwrap() = Some(Loupe { px });
                me.ctx.request_repaint();
            }
            match CLICK.load(Ordering::Relaxed) {
                IDLE if GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0 || start.elapsed() > Duration::from_secs(60) => break CANCELED,
                IDLE => {}
                c => break c,
            }
            // Espera curta que ainda atende o gancho do mouse
            MsgWaitForMultipleObjects(None, false, 12, QS_ALLINPUT);
        };
        let _ = UnhookWindowsHookEx(hook);
        let last = view.lock().unwrap().take();
        match last {
            Some(l) if end == PICKED => {
                clipboard::set_text(&to_hex(l.center()).to_uppercase());
                me.send(Done::Color(l.center()));
            }
            _ => me.ctx.request_repaint(),
        }
    });
}

/// Quadradinhos de um código QR com este texto: lado e, para cada um, se é escuro.
pub fn make_qr(text: &str) -> Option<(usize, Vec<bool>)> {
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let n = qr.size();
    Some((n as usize, (0..n * n).map(|i| qr.get_module(i % n, i / n)).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw_qr(text: &str, scale: u32) -> image::RgbaImage {
        let (n, dark) = make_qr(text).unwrap();
        let side = (n as u32 + 8) * scale;
        image::RgbaImage::from_fn(side + 200, side + 120, |x, y| {
            let (cx, cy) = ((x / scale) as i32 - 4, (y / scale) as i32 - 4);
            let on = cx >= 0 && cy >= 0 && cx < n as i32 && cy < n as i32 && dark[cy as usize * n + cx as usize];
            let v = if on { 20 } else { 245 };
            image::Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn reads_the_codes_it_makes() {
        for scale in [2, 4, 7] {
            assert_eq!(decode_qr(&draw_qr("https://exemplo.com/á?x=1", scale)), ["https://exemplo.com/á?x=1"], "escala {scale}");
        }
        assert!(decode_qr(&image::RgbaImage::new(300, 300)).is_empty());
    }

    #[test]
    fn cleans_invisible_characters() {
        assert_eq!(clean("\u{feff}Olá\u{a0}mundo\u{200b}  \nfim \n\n"), "Olá mundo\r\nfim");
    }

    #[test]
    fn grabs_the_screen() {
        let img = grab(RECT { left: 0, top: 0, right: 64, bottom: 48 }).unwrap();
        assert_eq!(img.dimensions(), (64, 48));
        assert!(img.pixels().all(|p| p.0[3] == 255));
    }
}
