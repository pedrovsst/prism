//! Histórico do que foi copiado: textos, imagens e arquivos. Fica só na memória; o que o usuário
//! fixa é a única coisa gravada em disco.
use crate::config::{load_json, save_json};
use crate::theme::{Rgb, parse_hex};
use egui::{ColorImage, Context};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::w;

const LIMIT: usize = 40;
const IMAGES: usize = 8;

#[derive(Clone)]
pub enum Body {
    Text(String),
    Image { thumb: Arc<ColorImage>, png: Arc<Vec<u8>>, size: (u32, u32) },
    Files(Vec<String>),
}

#[derive(Clone)]
pub struct Item {
    pub id: u64,
    pub body: Body,
    pub at: Instant,
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Text,
    Link,
    Color(Rgb),
    Image,
    Files,
}

impl Item {
    pub fn kind(&self) -> Kind {
        match &self.body {
            Body::Image { .. } => Kind::Image,
            Body::Files(_) => Kind::Files,
            Body::Text(t) => text_kind(t),
        }
    }

    /// Começo do conteúdo numa linha só.
    pub fn line(&self) -> String {
        match &self.body {
            Body::Text(t) => {
                let mut out = String::new();
                for word in t.split_whitespace() {
                    if out.len() > 200 {
                        break;
                    }
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(word);
                }
                out.chars().take(200).collect()
            }
            Body::Image { size, .. } => format!("Imagem {} × {}", size.0, size.1),
            Body::Files(f) if f.len() == 1 => name(&f[0]).into(),
            Body::Files(f) => format!("{} arquivos: {}", f.len(), name(&f[0])),
        }
    }
}

fn name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn text_kind(t: &str) -> Kind {
    let t = t.trim();
    if (t.starts_with("http://") || t.starts_with("https://")) && !t.contains(char::is_whitespace) {
        return Kind::Link;
    }
    match parse_hex(t) {
        Some(c) if t.starts_with('#') => Kind::Color(c),
        _ => Kind::Text,
    }
}

#[derive(Default)]
struct Store {
    items: Vec<Item>,
    next: u64,
    /// Aumenta a cada cópia feita fora da ilha
    copies: u32,
}

impl Store {
    /// O mais novo fica em cima, sem repetir.
    fn push(&mut self, body: Body) {
        let same = |a: &Body, b: &Body| match (a, b) {
            (Body::Text(a), Body::Text(b)) => a == b,
            (Body::Files(a), Body::Files(b)) => a == b,
            (Body::Image { png: a, .. }, Body::Image { png: b, .. }) => a == b,
            _ => false,
        };
        let pinned = self.items.iter().any(|i| i.pinned && same(&i.body, &body));
        self.items.retain(|i| !same(&i.body, &body));
        self.next += 1;
        self.items.insert(0, Item { id: self.next, body, at: Instant::now(), pinned });
        // Os fixados não contam para o limite
        let (mut all, mut images) = (0, 0);
        self.items.retain(|i| {
            if i.pinned {
                return true;
            }
            all += 1;
            images += matches!(i.body, Body::Image { .. }) as usize;
            all <= LIMIT && (images <= IMAGES || !matches!(i.body, Body::Image { .. }))
        });
    }

    fn save_pins(&self) {
        let pins: Vec<&String> =
            self.items.iter().filter(|i| i.pinned).filter_map(|i| if let Body::Text(t) = &i.body { Some(t) } else { None }).collect();
        save_json("fixados.json", &pins);
    }
}

/// A próxima imagem copiada é só um meio para ler texto ou QR: não entra no histórico.
pub static SKIP_IMAGE: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
pub struct History(Arc<Mutex<Store>>);

impl History {
    pub fn start(ctx: Context) -> Self {
        let mut store = Store::default();
        for text in load_json::<Vec<String>>("fixados.json").into_iter().rev() {
            store.push(Body::Text(text));
            store.items[0].pinned = true;
        }
        let me = Self(Arc::new(Mutex::new(store)));
        let shared = me.clone();
        std::thread::spawn(move || {
            // Gerenciadores de senha marcam o que copiam com este formato, para não entrar em históricos
            let private = unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) };
            // O que já estava copiado antes de a ilha abrir entra, mas não conta como cópia nova
            let mut last = 0;
            loop {
                let seq = unsafe { GetClipboardSequenceNumber() };
                if seq != last {
                    let first = last == 0;
                    last = seq;
                    if unsafe { IsClipboardFormatAvailable(private) }.is_err() {
                        if let Some(body) = read() {
                            let skip = matches!(body, Body::Image { .. }) && SKIP_IMAGE.load(Ordering::Relaxed);
                            if !skip {
                                let mut s = shared.0.lock().unwrap();
                                s.push(body);
                                s.copies += !first as u32;
                                ctx.request_repaint();
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        me
    }

    pub fn items(&self) -> Vec<Item> {
        let mut v = self.0.lock().unwrap().items.clone();
        v.sort_by_key(|i| !i.pinned); // estável: mantém a ordem dentro de cada grupo
        v
    }

    pub fn copies(&self) -> u32 {
        self.0.lock().unwrap().copies
    }

    /// Copia de novo um item do histórico.
    pub fn copy(&self, id: u64) {
        let Some(item) = self.0.lock().unwrap().items.iter().find(|i| i.id == id).cloned() else { return };
        std::thread::spawn(move || match item.body {
            Body::Text(t) => set_text(&t),
            Body::Image { png, .. } => set_png(&png),
            Body::Files(f) => {
                if let Err(e) = super::shelf::copy_files(&f) {
                    eprintln!("[cópia] {e}");
                }
            }
        });
    }

    pub fn pin(&self, id: u64) {
        let mut s = self.0.lock().unwrap();
        if let Some(i) = s.items.iter_mut().find(|i| i.id == id) {
            i.pinned = !i.pinned;
        }
        s.save_pins();
    }

    pub fn remove(&self, id: u64) {
        let mut s = self.0.lock().unwrap();
        s.items.retain(|i| i.id != id);
        s.save_pins();
    }

    /// Limpa tudo, menos o que está fixado.
    pub fn clear(&self) {
        self.0.lock().unwrap().items.retain(|i| i.pinned);
    }

    /// Conteúdo de exemplo para as fotos de teste, no lugar do que o usuário copiou.
    #[cfg(debug_assertions)]
    pub fn demo(&self) {
        let mut s = Store::default();
        for t in ["Reunião na sexta às 15h, levar o relatório", "#ff7a59", "https://exemplo.com/pagina", "fn main() {\n    println!(\"oi\");\n}"] {
            s.push(Body::Text(t.into()));
        }
        s.push(Body::Files(vec!["C:\\Fotos\\praia.jpg".into(), "C:\\Fotos\\serra.jpg".into()]));
        s.items[2].pinned = true;
        *self.0.lock().unwrap() = s;
    }
}

pub fn text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub fn set_text(t: &str) {
    if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(t)) {
        eprintln!("[cópia] {e}");
    }
}

pub fn set_png(png: &[u8]) {
    let Ok(img) = image::load_from_memory(png) else { return };
    set_image(&img.to_rgba8());
}

pub fn set_image(img: &image::RgbaImage) {
    let data = arboard::ImageData { width: img.width() as usize, height: img.height() as usize, bytes: img.as_raw().into() };
    if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_image(data)) {
        eprintln!("[cópia] {e}");
    }
}

pub fn image() -> Option<image::RgbaImage> {
    let img = arboard::Clipboard::new().ok()?.get_image().ok()?;
    image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
}

fn read() -> Option<Body> {
    if let Some(files) = files().filter(|f| !f.is_empty()) {
        return Some(Body::Files(files));
    }
    if let Some(t) = text().filter(|t| !t.trim().is_empty()) {
        return Some(Body::Text(t));
    }
    let img = image()?;
    let size = img.dimensions();
    let small = image::DynamicImage::from(img.clone()).thumbnail(320, 160).to_rgba8();
    let dims = [small.width() as usize, small.height() as usize];
    let thumb = Arc::new(ColorImage::from_rgba_unmultiplied(dims, small.as_raw()));
    let mut png = std::io::Cursor::new(vec![]);
    img.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(Body::Image { thumb, png: Arc::new(png.into_inner()), size })
}

/// Arquivos copiados no Explorador.
fn files() -> Option<Vec<String>> {
    unsafe {
        IsClipboardFormatAvailable(CF_HDROP.0 as u32).ok()?;
        OpenClipboard(Some(HWND::default())).ok()?;
        let list = GetClipboardData(CF_HDROP.0 as u32).ok().map(|h| {
            let drop = HDROP(HGLOBAL(h.0).0);
            (0..DragQueryFileW(drop, u32::MAX, None))
                .map(|i| {
                    let mut buf = [0u16; 1024];
                    let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                    String::from_utf16_lossy(&buf[..n])
                })
                .collect()
        });
        let _ = CloseClipboard();
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &Store) -> Vec<String> {
        s.items.iter().map(|i| i.line()).collect()
    }

    #[test]
    fn newest_first_without_repeats_and_pins_survive() {
        let mut s = Store::default();
        for t in ["a", "b", "a"] {
            s.push(Body::Text(t.into()));
        }
        assert_eq!(lines(&s), ["a", "b"]);
        s.items[1].pinned = true;
        (0..60).for_each(|i| s.push(Body::Text(i.to_string())));
        assert_eq!(s.items.len(), LIMIT + 1);
        assert!(s.items.iter().any(|i| i.pinned && i.line() == "b"));
        // Copiar de novo algo fixado não tira o alfinete
        s.push(Body::Text("b".into()));
        assert!(s.items[0].pinned);
    }

    #[test]
    fn knows_links_and_colors() {
        assert_eq!(text_kind(" https://a.com/x "), Kind::Link);
        assert_eq!(text_kind("https://a.com e mais"), Kind::Text);
        assert_eq!(text_kind("#ff0000"), Kind::Color([255, 0, 0]));
        assert_eq!(text_kind("123456"), Kind::Text);
    }
}
