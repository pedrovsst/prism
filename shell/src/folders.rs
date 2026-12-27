//! Transparência das janelas do Explorador de Arquivos, igual na janela inteira.
//! Nada é injetado e nada muda de lugar: a janela dele fica um pouco transparente e, logo atrás, vai uma
//! folha de vidro fosco nossa. Sem a folha (durante um arrasto, por exemplo) a janela fica quase opaca,
//! para o que está atrás não atrapalhar a leitura.
use crate::apps;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, s, w};

/// Níveis para escolher, com a opacidade da janela (255 é opaca).
pub const LEVELS: [(&str, u8); 4] = [("Desligada", 255), ("Leve", 236), ("Média", 216), ("Forte", 190)];
/// Opacidade sem a folha atrás
const BARE: f32 = 246.0;
/// Mínimo quando não há desfoque nenhum
const PLAIN: f32 = 236.0;
/// Tempo parada até a folha entrar: passa das animações de abrir e maximizar
const CALM: Duration = Duration::from_millis(260);

/// O que aconteceu com uma janela de pasta.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    Drag,
    Drop,
    Moved,
    Gone,
}

thread_local!(static KNOWN: RefCell<Vec<isize>> = const { RefCell::new(vec![]) });

/// Já cuidamos desta janela? O Explorador avisa de milhares de coisas; só interessa o que é delas.
pub fn known(h: HWND) -> bool {
    KNOWN.with_borrow(|k| k.contains(&(h.0 as isize)))
}

pub fn is_folder(h: HWND) -> bool {
    apps::class_of(h) == "CabinetWClass"
}

#[repr(C)]
struct Accent {
    state: u32,
    flags: u32,
    /// 0xAABBGGRR
    color: u32,
    animation: u32,
}

#[repr(C)]
struct Attribute {
    kind: u32,
    data: *mut Accent,
    size: usize,
}

const OFF: u32 = 0;
const ACRYLIC: u32 = 4;

/// Vidro fosco do próprio Windows, feito pela placa de vídeo. A função existe, mas não está documentada.
fn accent(h: HWND, state: u32) -> bool {
    type Set = unsafe extern "system" fn(HWND, *mut Attribute) -> i32;
    unsafe {
        let Some(f) = GetModuleHandleW(w!("user32.dll")).ok().and_then(|m| GetProcAddress(m, s!("SetWindowCompositionAttribute"))) else { return false };
        let set: Set = std::mem::transmute(f);
        // Cor quase nula: só o desfoque
        let mut a = Accent { state, flags: 0, color: 0x01000000, animation: 0 };
        let mut d = Attribute { kind: 19, data: &mut a, size: size_of::<Accent>() };
        set(h, &mut d) != 0
    }
}

fn opacity(h: HWND, v: f32) {
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if ex as u32 & WS_EX_LAYERED.0 == 0 {
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), v.round() as u8, LWA_ALPHA);
    }
}

/// Deixa a janela como o Windows a criou.
fn undress(h: HWND) {
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return;
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
        let _ = RedrawWindow(Some(h), None, None, RDW_ERASE | RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN);
    }
}

/// Conserta as janelas que uma queda do Prism tenha deixado transparentes.
pub fn undress_all() {
    unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
        if is_folder(h) {
            accent(h, OFF);
            undress(h);
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(0));
    }
}

/// À vista: nem minimizada, nem em outra área de trabalho virtual.
fn visible(h: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && cloaked == 0
    }
}

/// A moldura que se vê, sem as bordas invisíveis de redimensionar.
fn frame(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    r
}

struct Folder {
    h: HWND,
    sheet: Option<HWND>,
    /// Onde a folha está, quando está à vista
    at: Option<RECT>,
    /// 0 quase opaca, 1 na transparência escolhida
    glass: f32,
    /// Quando a folha pode entrar
    due: Option<Instant>,
    drag: bool,
}

impl Folder {
    /// Tira a folha e deixa a janela quase opaca, de uma vez.
    fn bare(&mut self) {
        if self.glass > 0.0 {
            self.glass = 0.0;
            opacity(self.h, BARE);
        }
        self.due = None;
        if self.at.take().is_some() {
            if let Some(s) = self.sheet {
                unsafe {
                    let _ = ShowWindow(s, SW_HIDE);
                }
            }
        }
    }

    fn wait(&mut self, time: Duration) {
        self.due = Some(Instant::now() + time);
    }

    /// Põe a folha exatamente atrás da janela. Devolve `false` se o Windows não deixou criar o vidro.
    fn cover(&mut self, class: PCWSTR) -> bool {
        let r = frame(self.h);
        if self.sheet.is_none() {
            self.sheet = sheet(class);
        }
        let Some(s) = self.sheet else { return false };
        unsafe {
            // Um ponto para dentro, para nunca aparecer em volta da janela
            let (x, y, w, h) = (r.left + 1, r.top + 1, r.right - r.left - 2, r.bottom - r.top - 2);
            if SetWindowPos(s, Some(self.h), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW).is_ok() {
                blank(s, w, h);
                self.at = Some(r);
            }
        }
        true
    }

    /// A folha continua logo atrás? Trazer a janela para a frente a deixa para trás.
    fn stack(&self) {
        let Some(s) = self.sheet else { return };
        unsafe {
            if GetWindow(self.h, GW_HWNDNEXT).unwrap_or_default() != s {
                let _ = SetWindowPos(s, Some(self.h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
}

/// Janela vazia que só mostra o que está atrás dela, desfocado.
fn sheet(class: PCWSTR) -> Option<HWND> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let h = CreateWindowExW(ex, class, w!("Prism Shell Folha"), WS_POPUP | WS_DISABLED, 0, 0, 1, 1, None, None, Some(module.into()), None).ok()?;
        if accent(h, ACRYLIC) {
            return Some(h);
        }
        let _ = DestroyWindow(h);
        None
    }
}

/// Preto com transparência total: o conteúdo da folha é só o vidro.
fn blank(h: HWND, w: i32, t: i32) {
    unsafe {
        let dc = GetDC(Some(h));
        let _ = PatBlt(dc, 0, 0, w, t, BLACKNESS);
        ReleaseDC(Some(h), dc);
    }
}

pub struct Folders {
    class: PCWSTR,
    level: f32,
    /// O Windows está com o vidro fosco ligado
    frosted: bool,
    open: Vec<Folder>,
}

impl Folders {
    pub fn new(class: PCWSTR, level: i32) -> Self {
        let frosted = crate::sys::transparency();
        let level = LEVELS[(level.max(0) as usize).min(LEVELS.len() - 1)].1 as f32;
        // Sem desfoque, só o que não atrapalha a leitura
        Folders { class, level: if frosted { level } else { level.max(PLAIN) }, frosted, open: vec![] }
    }

    /// Muda o nível com as janelas abertas: elas vão aos poucos para a transparência nova.
    pub fn set_level(&mut self, level: i32) {
        let new = Folders::new(self.class, level).level;
        if new != self.level {
            self.level = new;
            self.open.iter_mut().for_each(|f| f.glass = f.glass.min(0.6));
        }
    }

    /// Cuida das janelas novas, solta as que fecharam e confere as outras.
    pub fn sync(&mut self, windows: &[HWND]) {
        self.open.retain_mut(|f| {
            let alive = unsafe { IsWindow(Some(f.h)).as_bool() };
            if !alive {
                if let Some(s) = f.sheet.take() {
                    unsafe {
                        let _ = DestroyWindow(s);
                    }
                }
            }
            alive
        });
        for h in windows {
            if !self.open.iter().any(|f| f.h == *h) {
                // Sobra da versão anterior, que usava outro tipo de vidro
                accent(*h, OFF);
                opacity(*h, BARE);
                self.open.push(Folder { h: *h, sheet: None, at: None, glass: 0.0, due: None, drag: false });
            }
        }
        KNOWN.set(self.open.iter().map(|f| f.h.0 as isize).collect());
        for f in &mut self.open {
            match f.at {
                _ if !visible(f.h) => f.bare(),
                Some(at) if at != frame(f.h) => {
                    f.bare();
                    f.wait(CALM);
                }
                Some(_) => f.stack(),
                None if f.due.is_none() && !f.drag => f.wait(CALM),
                None => {}
            }
        }
    }

    pub fn change(&mut self, h: HWND, what: Change) {
        let Some(f) = self.open.iter_mut().find(|f| f.h == h) else { return };
        match what {
            Change::Drag => {
                f.drag = true;
                f.bare();
            }
            Change::Drop => {
                f.drag = false;
                f.wait(CALM / 2);
            }
            Change::Gone => f.bare(),
            Change::Moved => {
                if f.drag || f.at.is_some_and(|at| at == frame(f.h)) {
                    return;
                }
                f.bare();
                if visible(f.h) {
                    f.wait(CALM);
                }
            }
        }
    }

    /// Alguma janela espera a folha?
    pub fn waiting(&self) -> bool {
        self.open.iter().any(|f| f.due.is_some())
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for f in &mut self.open {
            if f.due.is_some_and(|t| Instant::now() >= t) {
                f.due = None;
                if !f.drag && visible(f.h) {
                    if self.frosted && !f.cover(self.class) {
                        crate::config::note("Pastas: o Windows recusou o vidro fosco; fica só a transparência");
                        (self.frosted, self.level) = (false, self.level.max(PLAIN));
                    }
                    if !self.frosted {
                        f.at = Some(frame(f.h));
                    }
                }
            }
            if f.at.is_some() && f.glass < 1.0 {
                f.glass = (f.glass + dt * 6.0).min(1.0);
                let ease = f.glass * f.glass * (3.0 - 2.0 * f.glass);
                opacity(f.h, BARE + (self.level - BARE) * ease);
                moving |= f.glass < 1.0;
            }
        }
        moving
    }
}

impl Drop for Folders {
    /// Devolve as janelas como eram.
    fn drop(&mut self) {
        KNOWN.take();
        for f in self.open.drain(..) {
            undress(f.h);
            if let Some(s) = f.sheet {
                unsafe {
                    let _ = DestroyWindow(s);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLASS: PCWSTR = w!("STATIC");

    /// Janela de verdade, mas fora do monitor e sem tomar o foco.
    fn window(x: i32) -> HWND {
        unsafe {
            let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, CLASS, w!("pasta de teste"), WS_POPUP, x, -4000, 400, 300, None, None, None, None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            h
        }
    }

    fn alpha(h: HWND) -> Option<u8> {
        let mut a = 0;
        unsafe {
            let layered = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 != 0;
            (layered && GetLayeredWindowAttributes(h, None, Some(&mut a), None).is_ok()).then_some(a)
        }
    }

    fn below(h: HWND) -> HWND {
        unsafe { GetWindow(h, GW_HWNDNEXT).unwrap_or_default() }
    }

    fn shown(h: HWND) -> bool {
        unsafe { IsWindowVisible(h).as_bool() }
    }

    /// Deixa o tempo passar como no programa, com um quadro a cada 10 ms.
    fn run(f: &mut Folders, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        let mut m = MSG::default();
        while Instant::now() < end {
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            f.step(0.01);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A folha está à vista, logo atrás e um ponto para dentro da moldura.
    fn covered(f: &Folders, h: HWND) -> bool {
        let Some(s) = f.open.iter().find(|x| x.h == h).and_then(|x| x.sheet) else { return false };
        let (a, mut b) = (frame(h), RECT::default());
        unsafe {
            let _ = GetWindowRect(s, &mut b);
        }
        shown(s) && below(h) == s && (b.left, b.top, b.right, b.bottom) == (a.left + 1, a.top + 1, a.right - 1, a.bottom - 1)
    }

    #[test]
    #[ignore = "mexe em janelas, no teclado ou na tela: rodar com `--ignored`, sem jogo aberto"]
    fn a_folha_acompanha_a_janela() {
        let (h, other) = (window(-4000), window(-3900));
        let mut f = Folders::new(CLASS, 2);
        f.frosted = true;
        f.level = LEVELS[2].1 as f32;

        f.sync(&[h]);
        assert_eq!(alpha(h), Some(BARE as u8), "quase opaca até a folha entrar");
        assert!(known(h) && f.waiting() && !covered(&f, h));
        run(&mut f, 700);
        assert!(covered(&f, h));
        assert_eq!(alpha(h), Some(LEVELS[2].1));
        let sheet = f.open[0].sheet.unwrap();

        // Mudou de lugar de uma vez (encaixar na lateral, maximizar)
        unsafe { SetWindowPos(h, None, -3700, -3800, 500, 350, SWP_NOACTIVATE | SWP_NOZORDER) }.unwrap();
        f.change(h, Change::Moved);
        assert!(!shown(sheet));
        assert_eq!(alpha(h), Some(BARE as u8));
        run(&mut f, 700);
        assert!(covered(&f, h));

        // Arrasto: nada de folha até soltar, por mais que demore
        f.change(h, Change::Drag);
        assert!(!shown(sheet));
        for x in [-3650, -3600] {
            unsafe { SetWindowPos(h, None, x, -3800, 500, 350, SWP_NOACTIVATE | SWP_NOZORDER) }.unwrap();
            f.change(h, Change::Moved);
            run(&mut f, 350);
            f.sync(&[h]);
            assert!(!shown(sheet), "folha no meio do arrasto");
        }
        f.change(h, Change::Drop);
        run(&mut f, 500);
        assert!(covered(&f, h));

        // Outra janela entre as duas: a folha volta para logo atrás
        unsafe { SetWindowPos(other, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
        assert_eq!(below(h), other);
        f.sync(&[h]);
        assert!(covered(&f, h));

        // Escondida e de volta
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
        f.sync(&[]);
        assert!(!shown(sheet));
        run(&mut f, 400);
        assert!(!shown(sheet));
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        f.sync(&[h]);
        run(&mut f, 700);
        assert!(covered(&f, h));

        // Fechada: não sobra nada
        unsafe { DestroyWindow(h) }.unwrap();
        f.sync(&[]);
        assert!(!unsafe { IsWindow(Some(sheet)) }.as_bool());
        assert!(!known(h) && !f.waiting());

        // Ao desligar, a janela volta a ser como era
        f.sync(&[other]);
        run(&mut f, 700);
        assert!(covered(&f, other));
        let sheet = f.open[0].sheet.unwrap();
        drop(f);
        assert_eq!(alpha(other), None);
        assert!(!unsafe { IsWindow(Some(sheet)) }.as_bool());
        unsafe { DestroyWindow(other) }.unwrap();
    }
}
