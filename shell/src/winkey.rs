//! A tecla Windows sozinha abre o menu do Prism. Com outra tecla (Win+E, Win+D...) nada muda.
use crate::sys;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const HOTKEY: i32 = 77;

/// Códigos que não pertencem a tecla nenhuma, para servir de ponte entre a escuta e o menu; vale o primeiro
/// livre. As teclas F13 a F24 parecem boas para isso, mas não são: o Windows recusa várias (F14, F15, F16,
/// F21, F22 e F24) e aceita outras que já têm uso, como Win+F20, o botão da caneta, que abre a Captura de Tela.
const BRIDGES: [VIRTUAL_KEY; 2] = [VIRTUAL_KEY(0xE8), VIRTUAL_KEY(0x9F)];

/// Ponte em uso; 0 quando não há.
static BRIDGE: AtomicU32 = AtomicU32::new(0);
/// Alt+Tab: abrir ou avançar, voltar (com Shift) e escolher (com ou sem Shift, ao soltar o Alt).
pub const NEXT: i32 = 78;
pub const BACK: i32 = 79;
pub const DONE: i32 = 80;
pub const DONE_TOO: i32 = 81;
/// Mensagem com a tecla apertada enquanto o painel do Alt+Tab está aberto
pub const WM_KEY: u32 = WM_APP + 7;
/// Pontes do Alt+Tab. O Windows só deixa trazer uma janela para a frente a quem recebe um atalho de verdade
const TAB: VIRTUAL_KEY = VIRTUAL_KEY(0x97);
const LET: VIRTUAL_KEY = VIRTUAL_KEY(0x9A);
static MENU: AtomicBool = AtomicBool::new(true);
static SWITCH: AtomicBool = AtomicBool::new(false);
static HOST: AtomicIsize = AtomicIsize::new(0);

/// Linha de execução que escuta; 0 quando não há.
static THREAD: AtomicU32 = AtomicU32::new(0);

/// Decide se a tecla Windows foi apertada e solta sozinha.
#[derive(Default)]
struct Solo {
    down: bool,
    alone: bool,
    last: u32,
}

impl Solo {
    /// `held`: Ctrl, Alt ou Shift já estavam presas. Devolve `true` quando a tecla Windows acaba de ser solta sozinha.
    fn key(&mut self, win: bool, down: bool, time: u32, held: bool) -> bool {
        if !win {
            // Só apertar outra tecla cancela. Soltar uma que já estava presa, como a de andar num jogo, não
            self.alone &= !down;
            return false;
        }
        if down {
            // Segurar repete o aviso. Se o de soltar se perdeu (tela de bloqueio), o tempo desfaz a dúvida
            let repeat = self.down && time.wrapping_sub(self.last) < 1000;
            (self.down, self.last) = (true, time);
            if !repeat {
                self.alone = !held;
            }
            return false;
        }
        self.down = false;
        std::mem::take(&mut self.alone)
    }
}

/// O que fazer com uma tecla no Alt+Tab.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Do {
    Pass,
    Eat,
    /// Abre o painel ou avança
    Step,
    /// Alt solto: vale a janela escolhida
    Finish,
    /// Setas, Esc e Enter, com o painel aberto
    Tell,
}

/// Alt+Tab em curso?
#[derive(Default)]
struct Tabbing(bool);

impl Tabbing {
    fn key(&mut self, vk: VIRTUAL_KEY, down: bool, alt: bool, ctrl: bool) -> Do {
        match vk {
            VK_TAB if down && alt && !ctrl => {
                self.0 = true;
                Do::Step
            }
            // Sem o Alt preso, o aviso de soltar se perdeu (tela de bloqueio): recomeça
            _ if self.0 && down && !alt && !matches!(vk, VK_MENU | VK_LMENU | VK_RMENU) => {
                self.0 = false;
                Do::Pass
            }
            VK_TAB if self.0 => Do::Eat,
            VK_MENU | VK_LMENU | VK_RMENU if self.0 && !down => {
                self.0 = false;
                Do::Finish
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_ESCAPE | VK_RETURN | VK_DELETE if self.0 => if down { Do::Tell } else { Do::Eat },
            _ => Do::Pass,
        }
    }
}

thread_local! {
    static SOLO: RefCell<Solo> = RefCell::default();
    static TABS: RefCell<Tabbing> = RefCell::default();
}

/// Trata a tecla se for do Alt+Tab. `true` engole a original.
fn tabbing(k: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let vk = VIRTUAL_KEY(k.vkCode as u16);
    let held = |v: VIRTUAL_KEY| unsafe { GetAsyncKeyState(v.0 as i32) } < 0;
    match TABS.with_borrow_mut(|t| t.key(vk, down, k.flags.contains(LLKHF_ALTDOWN), held(VK_CONTROL))) {
        Do::Pass => false,
        Do::Eat => true,
        // Com o Alt preso, a ponte vira o atalho registrado
        Do::Step => sys::send(&[(TAB, false), (TAB, true)]),
        Do::Finish => sys::send(&[(LET, false), (LET, true), (vk, true)]),
        Do::Tell => {
            unsafe {
                let _ = PostMessageW(Some(HWND(HOST.load(SeqCst) as _)), WM_KEY, WPARAM(vk.0 as usize), LPARAM(0));
            }
            true
        }
    }
}

unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        // Ignora só o que o próprio Prism mandou: teclas remapeadas por outros programas valem
        if k.dwExtraInfo != sys::OURS {
            let down = !k.flags.contains(LLKHF_UP);
            if SWITCH.load(SeqCst) && tabbing(k, down) {
                return LRESULT(1);
            }
            let win = MENU.load(SeqCst) && (k.vkCode == VK_LWIN.0 as u32 || k.vkCode == VK_RWIN.0 as u32);
            let held = win && down && [VK_CONTROL, VK_MENU, VK_SHIFT].iter().any(|v| unsafe { GetAsyncKeyState(v.0 as i32) } < 0);
            // Win + ponte vira o atalho do menu e, de quebra, impede o Iniciar antigo de abrir. O soltar
            // original é trocado por um que chega depois. Se o Windows recusar a troca, passa o original:
            // engolir os dois deixaria a tecla presa
            if SOLO.with_borrow_mut(|s| s.key(win, down, k.time, held)) {
                let bridge = VIRTUAL_KEY(BRIDGE.load(SeqCst) as u16);
                if sys::send(&[(bridge, false), (bridge, true), (VIRTUAL_KEY(k.vkCode as u16), true)]) {
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Começa a escutar o que estiver ligado: a tecla Windows, o Alt+Tab ou os dois. Com erro, o menu ainda abre pelo
/// Dock e pela troca do Iniciar antigo, e o Alt+Tab continua o do Windows.
pub fn start(window: HWND, menu: bool, switch: bool) -> Result<(), String> {
    MENU.store(menu, SeqCst);
    HOST.store(window.0 as isize, SeqCst);
    if switch && !SWITCH.load(SeqCst) {
        let all = [(NEXT, MOD_ALT, TAB), (BACK, MOD_ALT | MOD_SHIFT, TAB), (DONE, MOD_ALT, LET), (DONE_TOO, MOD_ALT | MOD_SHIFT, LET)];
        let ok = all.iter().all(|(id, m, k)| unsafe { RegisterHotKey(Some(window), *id, *m, k.0 as u32) }.is_ok());
        SWITCH.store(ok, SeqCst);
        if !ok {
            free_tabs(window);
            crate::config::note("Alt+Tab: outro programa já usa os atalhos internos; fica o do Windows");
        }
    } else if !switch && SWITCH.swap(false, SeqCst) {
        free_tabs(window);
    }
    if !menu && !switch {
        stop(window);
        return Ok(());
    }
    if THREAD.load(SeqCst) != 0 {
        return Ok(());
    }
    if BRIDGE.load(SeqCst) == 0 {
        // O atalho registrado dá ao programa o direito de vir para a frente
        let free = |k: &VIRTUAL_KEY| unsafe { RegisterHotKey(Some(window), HOTKEY, MOD_WIN | MOD_NOREPEAT, k.0 as u32) }.is_ok();
        let bridge = BRIDGES.into_iter().find(free).ok_or("nenhum atalho interno livre")?;
        BRIDGE.store(bridge.0 as u32, SeqCst);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    // Linha própria e com prioridade: o Windows espera a resposta dela a cada tecla, em qualquer programa
    std::thread::spawn(move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let module = GetModuleHandleW(None).ok().map(|m| m.into());
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), module, 0) {
            Ok(h) => {
                THREAD.store(GetCurrentThreadId(), SeqCst);
                let _ = tx.send(Ok(()));
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {}
                let _ = UnhookWindowsHookEx(h);
            }
            Err(e) => {
                let _ = tx.send(Err(format!("o Windows recusou a escuta do teclado: {e}")));
            }
        }
    });
    rx.recv().unwrap_or_else(|_| Err("a escuta do teclado parou".into()))
}

fn free_tabs(window: HWND) {
    for id in [NEXT, BACK, DONE, DONE_TOO] {
        unsafe {
            let _ = UnregisterHotKey(Some(window), id);
        }
    }
}

pub fn stop(window: HWND) {
    if SWITCH.swap(false, SeqCst) {
        free_tabs(window);
    }
    let t = THREAD.swap(0, SeqCst);
    unsafe {
        if t != 0 {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if BRIDGE.swap(0, SeqCst) != 0 {
            let _ = UnregisterHotKey(Some(window), HOTKEY);
        }
    }
}

/// Chama o menu como se a tecla Windows tivesse sido tocada.
pub fn summon() -> bool {
    let bridge = VIRTUAL_KEY(BRIDGE.load(SeqCst) as u16);
    bridge.0 != 0 && sys::press(&[VK_LWIN, bridge])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_tab_do_comeco_ao_fim() {
        let mut t = Tabbing::default();
        assert_eq!(t.key(VK_TAB, true, false, false), Do::Pass);
        assert_eq!(t.key(VK_LMENU, false, true, false), Do::Pass);
        // Ctrl+Alt+Tab continua do Windows
        assert_eq!(t.key(VK_TAB, true, true, true), Do::Pass);
        assert_eq!(t.key(VK_LEFT, true, true, false), Do::Pass);
        let steps = [(VK_TAB, true, Do::Step), (VK_TAB, false, Do::Eat), (VK_TAB, true, Do::Step), (VK_LEFT, true, Do::Tell), (VK_LEFT, false, Do::Eat), (VK_LMENU, false, Do::Finish)];
        for (vk, down, want) in steps {
            assert_eq!(t.key(vk, down, true, false), want);
        }
        assert_eq!(t.key(VK_LEFT, true, false, false), Do::Pass);
        // O aviso de soltar o Alt se perdeu: a próxima tecla é da pessoa
        t.key(VK_TAB, true, true, false);
        assert_eq!(t.key(VK_RETURN, true, false, false), Do::Pass);
        assert_eq!(t.key(VK_RETURN, true, false, false), Do::Pass);
    }

    #[test]
    #[ignore = "mexe em janelas, no teclado ou na tela: rodar com `--ignored`, sem jogo aberto"]
    fn a_escuta_do_teclado_fica_de_pe() {
        assert_eq!(start(HWND::default(), true, false), Ok(()));
        assert_ne!(THREAD.load(SeqCst), 0);
        stop(HWND::default());
        assert_eq!((THREAD.load(SeqCst), BRIDGE.load(SeqCst)), (0, 0));
        // Desligar e ligar de novo, como quando as configurações mudam
        assert_eq!(start(HWND::default(), true, false), Ok(()));
        stop(HWND::default());
    }

    #[test]
    fn tecla_sozinha_abre() {
        let mut s = Solo::default();
        assert!(!s.key(true, true, 100, false));
        assert!(s.key(true, false, 180, false));
        assert!(!s.key(true, false, 190, false), "soltar de novo não conta");
    }

    #[test]
    fn combinacoes_continuam_do_windows() {
        let mut s = Solo::default();
        s.key(true, true, 100, false);
        s.key(false, true, 150, false); // Win+E
        s.key(false, false, 200, false);
        assert!(!s.key(true, false, 250, false));
        s.key(true, true, 300, true); // Ctrl+Win
        assert!(!s.key(true, false, 350, false));
    }

    #[test]
    fn tecla_presa_de_um_jogo_nao_atrapalha() {
        let mut s = Solo::default();
        s.key(false, true, 50, false); // andando
        s.key(true, true, 100, false);
        s.key(false, false, 130, false); // parou de andar com a tecla Windows apertada
        assert!(s.key(true, false, 180, false));
    }

    #[test]
    fn segurar_e_perder_o_aviso_de_soltar() {
        let mut s = Solo::default();
        s.key(true, true, 100, false);
        s.key(false, true, 200, false); // Win+L: a tela trava e o soltar não chega
        s.key(true, true, 260, false); // repetição da mesma tecla
        assert!(!s.key(true, false, 300, false));
        s.key(true, true, 400, false);
        s.key(false, true, 500, false);
        s.key(true, true, 9000, false); // outro toque, bem depois
        assert!(s.key(true, false, 9080, false));
    }
}
