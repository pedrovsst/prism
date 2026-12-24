//! Programas instalados e ícones, como o menu Iniciar mostra.
use egui::{ColorImage, Context, TextureHandle, TextureId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP,
    ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::core::{HSTRING, Interface, Result, w};

const ICON_PX: i32 = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// O que abrir: "shell:AppsFolder\..."
    pub target: String,
    /// Nome sem acentos e em minúsculas, para a busca
    pub plain: String,
}

pub struct Apps {
    list: Arc<Mutex<Vec<App>>>,
    ask: Sender<(String, bool)>,
    got: Receiver<(String, Option<ColorImage>)>,
    cache: RefCell<HashMap<String, Option<TextureHandle>>>,
}

impl Apps {
    pub fn start(ctx: Context) -> Self {
        let list = Arc::new(Mutex::new(vec![]));
        let (ask, asked) = channel::<(String, bool)>();
        let (send, got) = channel();
        let shared = list.clone();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            *shared.lock().unwrap() = installed().unwrap_or_default();
            while let Ok((key, thumb)) = asked.recv() {
                let icon = load(&key, thumb);
                if send.send((key, icon)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self { list, ask, got, cache: Default::default() }
    }

    /// Ícone de um programa ou arquivo. None enquanto carrega ou se não houver.
    pub fn icon(&self, ctx: &Context, key: &str) -> Option<TextureId> {
        self.image(ctx, key, false)
    }

    /// Miniatura do conteúdo (foto, vídeo, PDF) ou, se não houver, o ícone.
    pub fn thumb(&self, ctx: &Context, key: &str) -> Option<TextureId> {
        self.image(ctx, key, true)
    }

    fn image(&self, ctx: &Context, key: &str, thumb: bool) -> Option<TextureId> {
        let mut cache = self.cache.borrow_mut();
        while let Ok((k, img)) = self.got.try_recv() {
            let tex = img.map(|i| ctx.load_texture(format!("ícone {k}"), i, Default::default()));
            cache.insert(k, tex);
        }
        if !cache.contains_key(key) {
            cache.insert(key.into(), None);
            let _ = self.ask.send((key.into(), thumb));
        }
        cache.get(key).and_then(|t| t.as_ref()).map(|t| t.id())
    }

    /// Programas que combinam com a busca, do melhor para o pior.
    pub fn search(&self, query: &str, limit: usize) -> Vec<App> {
        let q = plain(query);
        let list = self.list.lock().unwrap();
        let mut found: Vec<(u32, &App)> = list.iter().filter_map(|a| Some((score(&a.plain, &q)?, a))).collect();
        found.sort_by_key(|(s, a)| (*s, a.name.len()));
        found.into_iter().take(limit).map(|(_, a)| a.clone()).collect()
    }
}

/// Sem acentos e em minúsculas.
pub fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Quanto menor, melhor. None quando não combina.
pub fn score(name: &str, q: &str) -> Option<u32> {
    if q.is_empty() {
        return None;
    }
    if name == q {
        return Some(0);
    }
    if name.starts_with(q) {
        return Some(1);
    }
    let words: Vec<&str> = name.split([' ', '-', '_', '.', '(', ':']).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w.starts_with(q)) {
        return Some(2);
    }
    // Iniciais: "vsc" encontra "visual studio code"
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if q.len() > 1 && initials.starts_with(q) {
        return Some(3);
    }
    if name.contains(q) {
        return Some(4);
    }
    // Letras na ordem, começando no início de uma palavra: "phshop" encontra "photoshop"
    let mut rest = name.chars();
    (q.len() > 2 && name.starts_with(&q[..q.chars().next().map_or(0, char::len_utf8)]) && q.chars().all(|c| rest.any(|n| n == c)))
        .then_some(6)
}

fn name_of(item: &IShellItem, kind: SIGDN) -> Result<String> {
    unsafe {
        let p = item.GetDisplayName(kind)?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(s)
    }
}

fn installed() -> Result<Vec<App>> {
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut out: Vec<App> = vec![];
        loop {
            let mut item = [None];
            let mut n = 0;
            let _ = items.Next(&mut item, Some(&mut n));
            let Some(item) = item[0].take().filter(|_| n == 1) else { break };
            let (Ok(name), Ok(id)) = (name_of(&item, SIGDN_NORMALDISPLAY), name_of(&item, SIGDN_PARENTRELATIVEPARSING)) else {
                continue;
            };
            // Atalhos de ajuda e sites que os instaladores largam no menu
            let low = plain(&name);
            let junk = ["desinstalar", "uninstall", "readme", "leia-me", "website", "release notes"];
            if id.starts_with("http") || junk.iter().any(|j| low.contains(j)) {
                continue;
            }
            out.push(App { plain: low, name, target: format!("shell:AppsFolder\\{id}") });
        }
        out.sort_by(|a, b| a.plain.cmp(&b.plain));
        out.dedup_by(|a, b| a.plain == b.plain);
        Ok(out)
    }
}

fn load(key: &str, thumb: bool) -> Option<ColorImage> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(key.replace('/', "\\")), None).ok()?;
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let (size, flags) = if thumb {
            (SIZE { cx: 160, cy: 160 }, SIIGBF_RESIZETOFIT)
        } else {
            (SIZE { cx: ICON_PX, cy: ICON_PX }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
        };
        let bmp = factory.GetImage(size, flags).ok()?;
        let img = pixels(bmp);
        let _ = DeleteObject(bmp.into());
        img
    }
}

/// Converte um bitmap do Windows, que já vem com as cores multiplicadas pela transparência.
unsafe fn pixels(bmp: HBITMAP) -> Option<ColorImage> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(bmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as _)) == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut head = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut head, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        let opaque = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
        }
        Some(ColorImage::from_rgba_premultiplied([w as usize, h as usize], &px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_matches_come_first() {
        let q = |name: &str, q: &str| score(&plain(name), &plain(q));
        assert!(q("Spotify", "spo") < q("Discord Spotify Tool", "spo"));
        assert!(q("Visual Studio Code", "vsc").is_some());
        assert!(q("Configurações", "config").is_some());
        assert!(q("Configurações", "acoes").is_some());
        assert_eq!(q("Spotify", "word"), None);
        assert_eq!(q("Spotify", ""), None);
    }

    #[test]
    fn this_computer_has_programs_with_icons() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let all = installed().unwrap();
        assert!(all.len() > 5);
        let icon = load(&all[0].target, false).expect("ícone");
        assert!(icon.pixels().iter().any(|p| p.a() > 0));
    }
}
