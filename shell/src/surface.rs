//! Janela transparente ponto a ponto, a cópia do que está atrás dela e o texto.
use crate::eye::View;
use crate::chain::Chain;
use crate::glass::{Backdrop, Canvas, over, premul};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR};

/// Imagem de 32 bits que o Windows também consegue desenhar.
pub struct Dib {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Dib {
    pub fn new(w: i32, h: i32) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        let info = BITMAPINFO { bmiHeader: header(w, h), ..Default::default() };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("sem memória para a imagem");
            let old = SelectObject(dc, bmp.into());
            Dib { dc, bmp, old, bits: bits as _, w, h }
        }
    }

    pub fn px(&mut self) -> &mut [u32] {
        // O Windows pode ter desenhos na fila para esta imagem
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        let (w, h) = (self.w, self.h);
        Canvas { px: self.px(), w, h, clip: None }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub fn header(w: i32, h: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h, // de cima para baixo
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    }
}

/// Só nos testes: uma imagem faz o papel da tela, e nenhuma janela aparece no monitor.
/// `PRISM_SHELL_FUNDO=arquivo.bmp`, com 32 bits por ponto e do tamanho da tela.
#[cfg(debug_assertions)]
mod stage {
    use std::sync::OnceLock;

    pub struct Stage {
        pub w: i32,
        pub h: i32,
        px: Vec<u32>,
    }

    impl Stage {
        pub fn copy(&self, x: i32, y: i32, to: &mut super::Dib) {
            let w = to.w;
            for (i, p) in to.px().iter_mut().enumerate() {
                let (sx, sy) = (x + i as i32 % w, y + i as i32 / w);
                let inside = sx >= 0 && sy >= 0 && sx < self.w && sy < self.h;
                *p = if inside { self.px[(sy * self.w + sx) as usize] } else { 0 };
            }
        }
    }

    pub fn get() -> Option<&'static Stage> {
        static STAGE: OnceLock<Option<Stage>> = OnceLock::new();
        let load = || {
            let b = std::fs::read(std::env::var_os("PRISM_SHELL_FUNDO")?).ok()?;
            let n = |i: usize| i32::from_le_bytes(b[i..i + 4].try_into().unwrap());
            let (at, w, h) = (n(10) as usize, n(18), n(22));
            let row = |y: i32| if h > 0 { h - 1 - y } else { y }; // costuma vir de baixo para cima
            let px = (0..h.abs()).flat_map(|y| (0..w).map(move |x| (row(y) * w + x) as usize * 4 + at)).map(|i| n(i) as u32 & 0xffffff).collect();
            Some(Stage { w, h: h.abs(), px })
        };
        STAGE.get_or_init(load).as_ref()
    }
}

/// Tamanho da tela de mentira dos testes.
pub fn stage_size() -> Option<(i32, i32)> {
    #[cfg(debug_assertions)]
    return stage::get().map(|s| (s.w, s.h));
    #[cfg(not(debug_assertions))]
    None
}

/// Teste sem tela em andamento?
pub fn staged() -> bool {
    #[cfg(debug_assertions)]
    return stage::get().is_some();
    #[cfg(not(debug_assertions))]
    false
}

/// Número no lugar de uma janela, para os testes sem tela: cada peça tem o seu, e nenhum existe no Windows.
pub fn nowhere() -> HWND {
    use std::sync::atomic::{AtomicIsize, Ordering};
    static NEXT: AtomicIsize = AtomicIsize::new(0x7ff1_0001);
    HWND(NEXT.fetch_add(1, Ordering::Relaxed) as _)
}

pub struct Surface {
    pub hwnd: HWND,
    pub x: i32,
    pub y: i32,
    pub out: Dib,
    shot: Dib,
    pub back: Backdrop,
    /// Entrega em fila; sem ela, vale o jeito antigo
    chain: Option<Chain>,
    /// O Windows aceitou deixar a janela fora das capturas (Windows 10 2004 em diante)
    live: bool,
    /// Posição e tamanho já aplicados na janela
    applied: (i32, i32, i32, i32),
    region: Option<RECT>,
}

impl Surface {
    /// Peça do desktop: sempre visível, fora do Alt+Tab e sem tomar o foco.
    pub fn new(class: PCWSTR, title: &str) -> windows::core::Result<Self> {
        Self::with(class, title, WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE)
    }

    pub fn with(class: PCWSTR, title: &str, ex: WINDOW_EX_STYLE) -> windows::core::Result<Self> {
        if staged() {
            return Ok(Self::around(nowhere(), false));
        }
        let queued = std::env::var("PRISM_ENTREGA").map_or(true, |v| v != "gdi") && Chain::possible();
        let ex = if queued { ex | WS_EX_NOREDIRECTIONBITMAP } else { ex };
        unsafe {
            let hwnd = CreateWindowExW(
                ex,
                class,
                &HSTRING::from(title),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            // Transparência por pixel numa janela comum. As do tipo "layered" seriam mais simples,
            // mas o Windows não deixa tirá-las das capturas, e o vidro fotografaria a si mesmo.
            // Na entrega em fila a transparência já vem de fábrica
            let chain = if queued {
                Some(Chain::new(hwnd)?)
            } else {
                let none = CreateRectRgn(0, 0, -1, -1);
                let blur = DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION, fEnable: true.into(), hRgnBlur: none, ..Default::default() };
                let r = DwmEnableBlurBehindWindow(hwnd, &blur);
                let _ = DeleteObject(none.into());
                r?;
                None
            };
            // Só nos testes: deixa aparecer num print comum, com o vidro parado
            #[cfg(debug_assertions)]
            let live = std::env::var_os("PRISM_SHELL_VISIVEL").is_none() && SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok();
            #[cfg(not(debug_assertions))]
            let live = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok();
            Ok(Surface { chain, ..Self::around(hwnd, live) })
        }
    }

    fn around(hwnd: HWND, live: bool) -> Self {
        Surface {
            hwnd,
            x: 0,
            y: 0,
            out: Dib::new(1, 1),
            shot: Dib::new(1, 1),
            back: Backdrop::default(),
            chain: None,
            live,
            applied: (0, 0, 0, 0),
            region: None,
        }
    }

    /// Sem janela nenhuma, para os testes.
    #[cfg(test)]
    pub fn nowhere() -> Self {
        Self::around(nowhere(), false)
    }

    pub fn place(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let (dx, dy) = (x - self.x, y - self.y);
        (self.x, self.y) = (x, y);
        if (self.out.w, self.out.h) != (w.max(1), h.max(1)) {
            self.out = Dib::new(w, h);
            self.shot = Dib::new(w, h);
            // Até a próxima imagem chegar, vale a que já existe, no lugar certo
            self.back = self.back.moved(dx, dy, w.max(1), h.max(1));
        }
    }

    /// Copia a tela atrás da janela. Devolve se algo mudou nas linhas `rows`.
    pub fn capture(&mut self, rows: std::ops::Range<i32>) -> bool {
        #[cfg(debug_assertions)]
        if let Some(s) = stage::get() {
            s.copy(self.x, self.y, &mut self.shot);
            let (w, h) = (self.shot.w, self.shot.h);
            return self.back.update(self.shot.px(), w, h, rows);
        }
        // Sem captura ao vivo, vale a foto tirada antes de a janela aparecer
        if !self.live && unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            return false;
        }
        unsafe {
            let screen = GetDC(None);
            let (w, h) = (self.shot.w, self.shot.h);
            let ok = BitBlt(self.shot.dc, 0, 0, w, h, Some(screen), self.x, self.y, SRCCOPY).is_ok();
            ReleaseDC(None, screen);
            ok && self.back.update(self.shot.px(), w, h, rows)
        }
    }

    /// O pedaço da tela atrás da janela, para acompanhar ao vivo. `None` quando ela não pode sair das capturas.
    pub fn view(&self, rows: std::ops::Range<i32>, blur: i32) -> Option<View> {
        (self.live && !staged()).then(|| View { id: self.hwnd.0 as isize, x: self.x, y: self.y, w: self.out.w, h: self.out.h, rows, blur })
    }

    /// Recebe uma imagem nova. Uma do tamanho antigo chegou tarde e não serve.
    pub fn accept(&mut self, back: Backdrop) -> bool {
        let fits = (back.w, back.h) == (self.out.w, self.out.h);
        if fits {
            self.back = back;
        }
        fits
    }

    /// Leva a janela para onde `place` mandou, sem redesenhar.
    pub fn settle(&mut self) {
        let now = (self.x, self.y, self.out.w, self.out.h);
        if self.applied != now && !staged() {
            self.applied = now;
            unsafe {
                let _ = SetWindowPos(self.hwnd, None, now.0, now.1, now.2, now.3, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS);
            }
        }
    }

    /// Solta as imagens; o próximo `place` cria outras.
    pub fn release(&mut self) {
        self.out = Dib::new(1, 1);
        self.shot = Dib::new(1, 1);
        self.back = Backdrop::default();
        if let Some(c) = &mut self.chain {
            c.release();
        }
    }

    pub fn present(&mut self) {
        if staged() {
            return;
        }
        self.settle();
        let now = (self.x, self.y, self.out.w, self.out.h);
        #[cfg(debug_assertions)]
        self.mark();
        if let Some(c) = &mut self.chain {
            if let Err(e) = c.put(self.out.px(), now.2, now.3) {
                crate::config::note(&format!("Um quadro não foi entregue: {e}"));
            }
            return;
        }
        unsafe {
            let dc = GetDC(Some(self.hwnd));
            let _ = BitBlt(dc, 0, 0, now.2, now.3, Some(self.out.dc), 0, 0, SRCCOPY);
            ReleaseDC(Some(self.hwnd), dc);
        }
    }

    /// Só nos testes, com `PRISM_SHELL_VISIVEL=conta`: numera os quadros num ponto do meio da primeira linha,
    /// para quem observa a tela saber quais apareceram.
    #[cfg(debug_assertions)]
    fn mark(&mut self) {
        thread_local!(static COUNT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        if std::env::var("PRISM_SHELL_VISIVEL").is_ok_and(|v| v == "conta") {
            let n = COUNT.get() + 1;
            COUNT.set(n);
            let at = (self.out.w / 2) as usize;
            self.out.px()[at] = 0xff000000 | n & 0xffffff;
        }
    }

    /// Parte da janela que existe para o mouse; fora dela os cliques vão para o que está atrás.
    pub fn clip(&mut self, r: RECT) {
        if self.region != Some(r) {
            self.region = Some(r);
            if staged() {
                return;
            }
            unsafe {
                // O Windows passa a ser dono da região
                SetWindowRgn(self.hwnd, Some(CreateRectRgn(r.left, r.top, r.right, r.bottom)), false);
            }
        }
    }

    pub fn show(&self, on: bool) {
        if staged() {
            return;
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    /// Fundo e janela juntos, para conferir o resultado: ela não aparece nos prints.
    #[cfg(debug_assertions)]
    pub fn photo(&mut self, path: &str) {
        let (w, h) = (self.out.w, self.out.h);
        let top = self.out.px().to_vec();
        let mut all = self.shot.px().to_vec();
        for (d, s) in all.iter_mut().zip(top) {
            *d |= 0xff000000;
            over(d, s, 1.0);
        }
        let mut f = b"BM".to_vec();
        f.extend((54 + all.len() as u32 * 4).to_le_bytes());
        f.extend([0; 4]);
        for v in [54u32, 40, w as u32, (-h) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            f.extend(v.to_le_bytes());
        }
        all.iter().for_each(|p| f.extend(p.to_le_bytes()));
        let _ = std::fs::write(path, f);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    Normal,
    Bold,
    Symbol,
    Title,
    /// Símbolos pequenos, como os botões das janelas
    Chrome,
}

/// Desenha texto usando o Windows só para a forma das letras: o GDI não entende transparência.
pub struct Text {
    mask: Dib,
    fonts: [HFONT; 5],
}

impl Text {
    pub fn new(scale: f32) -> Self {
        let font = |name: &str, px: f32, weight: i32| unsafe {
            CreateFontW(
                -(px * scale).round() as i32,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                &HSTRING::from(name),
            )
        };
        let mask = Dib::new((700.0 * scale) as i32, (30.0 * scale) as i32);
        unsafe {
            SetBkMode(mask.dc, TRANSPARENT);
            SetTextColor(mask.dc, COLORREF(0x00ffffff));
        }
        Text { mask, fonts: [font("Segoe UI", 13.0, 400), font("Segoe UI", 13.0, 700), font("Segoe MDL2 Assets", 14.0, 400), font("Segoe UI", 20.0, 600), font("Segoe MDL2 Assets", 10.0, 400)] }
    }

    pub fn width(&self, font: Font, text: &str) -> f32 {
        let t: Vec<u16> = text.encode_utf16().collect();
        let mut s = SIZE::default();
        unsafe {
            SelectObject(self.mask.dc, self.fonts[font as usize].into());
            let _ = GetTextExtentPoint32W(self.mask.dc, &t, &mut s);
        }
        s.cx as f32
    }

    /// Escreve a partir de `x`, centrado na altura em `cy`. O que passa de `max` vira reticências.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, c: &mut Canvas, font: Font, text: &str, x: f32, cy: f32, max: f32, rgb: u32, alpha: f32) {
        let mut t: Vec<u16> = text.encode_utf16().collect();
        let w = (max.ceil() as i32).min(self.mask.w);
        if w <= 0 || t.is_empty() {
            return;
        }
        let (first, last) = c.rows();
        if cy + self.mask.h as f32 / 2.0 < first as f32 || cy - self.mask.h as f32 / 2.0 > last as f32 {
            return; // fora do corte
        }
        self.mask.px().fill(0);
        let mut r = RECT { left: 0, top: 0, right: w, bottom: self.mask.h };
        unsafe {
            SelectObject(self.mask.dc, self.fonts[font as usize].into());
            DrawTextW(self.mask.dc, &mut t, &mut r, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        let (mw, mh) = (self.mask.w, self.mask.h);
        let (x0, y0) = (x.round() as i32, (cy - mh as f32 / 2.0).round() as i32);
        let src = premul(rgb, 1.0);
        let (top, end) = c.rows();
        let m = self.mask.px();
        for my in 0..mh {
            for mx in 0..w {
                let v = m[(my * mw + mx) as usize] & 255;
                let (px, py) = (x0 + mx, y0 + my);
                if v > 0 && px >= 0 && py >= top && px < c.w && py < end {
                    over(&mut c.px[(py * c.w + px) as usize], src, v as f32 / 255.0 * alpha);
                }
            }
        }
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        for f in self.fonts {
            unsafe {
                let _ = DeleteObject(f.into());
            }
        }
    }
}
