//! Conversa com o Windows: barra de tarefas, espaço reservado, som, bateria, rede e início automático.
use std::sync::atomic::{AtomicI64, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

// ---------- barra do Windows ----------

/// Estado original da barra enquanto ela está escondida; -1 quando não está.
/// Fica fora do programa principal para poder ser devolvido até numa queda.
static HIDDEN: AtomicI64 = AtomicI64::new(-1);

pub fn taskbar() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None).ok() }
}

fn taskbar_state(set: Option<u32>) -> u32 {
    if crate::surface::staged() {
        return 0; // teste sem tela: não mexe em nada da pessoa
    }
    let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: taskbar().unwrap_or_default(), ..Default::default() };
    unsafe {
        match set {
            Some(v) => {
                d.lParam = LPARAM(v as isize);
                SHAppBarMessage(ABM_SETSTATE, &mut d) as u32
            }
            None => SHAppBarMessage(ABM_GETSTATE, &mut d) as u32,
        }
    }
}

/// Esconde a barra do Windows e devolve como ela estava. `before` vem de uma sessão que não fechou direito.
pub fn hide_taskbar(before: Option<u32>) -> u32 {
    let was = before.unwrap_or_else(|| taskbar_state(None));
    HIDDEN.store(was as i64, Ordering::SeqCst);
    // Só escondida ela continua ocupando espaço; no modo automático o espaço é liberado
    taskbar_state(Some(was | ABS_AUTOHIDE));
    show_taskbar(false);
    was
}

pub fn show_taskbar(on: bool) {
    if crate::surface::staged() {
        return; // teste sem tela: não mexe em nada da pessoa
    }
    if let Some(h) = taskbar() {
        unsafe {
            let _ = ShowWindow(h, if on { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

pub fn taskbar_visible() -> bool {
    taskbar().is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() })
}

pub fn restore_taskbar() {
    let was = HIDDEN.swap(-1, Ordering::SeqCst);
    if was >= 0 {
        force_taskbar(was as u32);
    }
}

pub fn force_taskbar(state: u32) {
    show_taskbar(true);
    taskbar_state(Some(state));
}

// ---------- espaço reservado ----------

/// Reserva uma faixa da tela, para as janelas maximizadas não ficarem por baixo.
#[derive(Default)]
pub struct Reserve {
    hwnd: HWND,
    last: RECT,
}

impl Reserve {
    fn data(&self) -> APPBARDATA {
        APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, uCallbackMessage: crate::WM_APPBAR, ..Default::default() }
    }

    pub fn new(hwnd: HWND) -> Self {
        if crate::surface::staged() {
            return Reserve::default();
        }
        let r = Reserve { hwnd, last: RECT::default() };
        unsafe { SHAppBarMessage(ABM_NEW, &mut r.data()) };
        r
    }

    /// Pede a faixa e devolve onde ela ficou de fato.
    pub fn set(&mut self, top: bool, height: i32) -> RECT {
        let (w, h) = screen();
        let mut d = self.data();
        d.uEdge = if top { ABE_TOP } else { ABE_BOTTOM };
        d.rc = if top { RECT { left: 0, top: 0, right: w, bottom: height } } else { RECT { left: 0, top: h - height, right: w, bottom: h } };
        if self.hwnd.is_invalid() {
            return d.rc;
        }
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            if top {
                d.rc.bottom = d.rc.top + height;
            } else {
                d.rc.top = d.rc.bottom - height;
            }
            // Repetir o mesmo pedido faria as duas peças se avisarem sem parar
            if d.rc != self.last {
                SHAppBarMessage(ABM_SETPOS, &mut d);
                self.last = d.rc;
            }
        }
        d.rc
    }
}

impl Drop for Reserve {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() {
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut self.data()) };
        }
    }
}

pub fn screen() -> (i32, i32) {
    crate::surface::stage_size().unwrap_or_else(|| unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) })
}

/// Maximizada comum, com borda ou título. Sem nada reservado na tela (Dock que se esconde), ela também
/// ocupa o monitor todo, mas não é tela cheia: jogos e vídeos tiram a borda da janela.
fn maximized(hwnd: HWND) -> bool {
    unsafe { IsZoomed(hwnd).as_bool() && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0 }
}

/// O que está tomando o monitor inteiro.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Cover {
    #[default]
    Nothing,
    /// Vídeo, site ou apresentação: o Dock sai da frente, mas continua ao alcance
    App,
    /// Jogo, ou algo que pode ser um: o Prism sai do caminho
    Game,
}

pub fn cover(hwnd: HWND) -> Cover {
    if !fullscreen(hwnd) {
        Cover::Nothing
    } else if surely_app(&crate::apps::class_of(hwnd)) {
        Cover::App
    } else {
        Cover::Game
    }
}

/// Navegadores e programas feitos com eles, tocadores de vídeo e o PowerPoint. Na dúvida, é jogo.
/// Olha só a classe da janela: não toca no programa, o que os antitrapaças vigiam.
fn surely_app(class: &str) -> bool {
    matches!(class, "Chrome_WidgetWin_1" | "MozillaWindowClass" | "MediaPlayerClassicW" | "mpv" | "screenClass")
}

/// Jogo ou vídeo ocupando o monitor inteiro.
fn fullscreen(hwnd: HWND) -> bool {
    let mut r = RECT::default();
    let (w, h) = screen();
    unsafe {
        !hwnd.is_invalid()
            && IsWindowVisible(hwnd).as_bool()
            && GetWindowRect(hwnd, &mut r).is_ok()
            && r.left <= 0
            && r.top <= 0
            && r.right >= w
            && r.bottom >= h
            && !maximized(hwnd)
            && !matches!(
                crate::apps::class_of(hwnd).as_str(),
                "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow" | "MultitaskingViewFrame" | "XamlExplorerHostIslandWindow" | "ForegroundStaging"
            )
    }
}

// ---------- som, bateria e rede ----------

#[derive(Default)]
pub struct Volume {
    end: Option<IAudioEndpointVolume>,
    age: u32,
}

impl Volume {
    fn end(&mut self) -> Option<&IAudioEndpointVolume> {
        // De tempos em tempos confere de novo qual é a saída padrão
        self.age += 1;
        if self.end.is_none() || self.age > 10 {
            self.age = 0;
            self.end = unsafe {
                CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eMultimedia))
                    .and_then(|d| d.Activate(CLSCTX_ALL, None))
                    .ok()
            };
        }
        self.end.as_ref()
    }

    /// Volume de 0 a 100 e se está mudo.
    pub fn get(&mut self) -> Option<(i32, bool)> {
        let e = self.end()?;
        unsafe { Some(((e.GetMasterVolumeLevelScalar().ok()? * 100.0).round() as i32, e.GetMute().ok()?.as_bool())) }
    }

    pub fn step(&mut self, by: i32) {
        if let (Some((v, _)), Some(e)) = (self.get(), &self.end) {
            unsafe {
                let _ = e.SetMasterVolumeLevelScalar((v + by).clamp(0, 100) as f32 / 100.0, std::ptr::null());
            }
        }
    }

    pub fn toggle_mute(&mut self) {
        if let (Some((_, m)), Some(e)) = (self.get(), &self.end) {
            unsafe {
                let _ = e.SetMute(!m, std::ptr::null());
            }
        }
    }
}

/// Carga de 0 a 100 e se está na tomada. `None` em PC de mesa.
pub fn battery() -> Option<(u8, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then_some((s.BatteryLifePercent, s.ACLineStatus == 1))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Net {
    Off,
    Wifi,
    Cable,
}

pub fn network() -> Net {
    unsafe {
        let mut row = MIB_IF_ROW2::default();
        // Só consulta a tabela de rotas do PC: nada é enviado para esse endereço
        if GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut row.InterfaceIndex) != 0 || GetIfEntry2(&mut row).is_err() {
            return Net::Off;
        }
        if row.OperStatus != IfOperStatusUp {
            Net::Off
        } else if row.Type == IF_TYPE_IEEE80211 {
            Net::Wifi
        } else {
            Net::Cable
        }
    }
}

// ---------- teclado, área de trabalho e início automático ----------

/// Marca nas teclas que o Prism manda, para ele mesmo não reagir a elas.
pub const OURS: usize = 0x5052_534d;

/// Manda uma sequência de teclas; `true` é soltar. Devolve se o Windows aceitou todas.
pub fn send(keys: &[(VIRTUAL_KEY, bool)]) -> bool {
    if crate::surface::staged() {
        return false; // teste sem tela: não mexe em nada da pessoa
    }
    let key = |&(k, up): &(VIRTUAL_KEY, bool)| {
        // As teclas Windows e o Alt da direita ficam na parte "estendida" do teclado
        let far = if [VK_LWIN, VK_RWIN, VK_RMENU].contains(&k) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        let ki = KEYBDINPUT { wVk: k, dwFlags: if up { far | KEYEVENTF_KEYUP } else { far }, dwExtraInfo: OURS, ..Default::default() };
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
    };
    let all: Vec<INPUT> = keys.iter().map(key).collect();
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) == all.len() as u32 }
}

/// Aperta um conjunto de teclas e solta na ordem contrária.
pub fn press(keys: &[VIRTUAL_KEY]) -> bool {
    let all: Vec<(VIRTUAL_KEY, bool)> = keys.iter().map(|k| (*k, false)).chain(keys.iter().rev().map(|k| (*k, true))).collect();
    send(&all)
}

/// Mostra a área de trabalho; chamado de novo, traz as janelas de volta.
pub fn toggle_desktop() {
    if crate::surface::staged() {
        return; // teste sem tela: não mexe em nada da pessoa
    }
    let done = unsafe { CoCreateInstance::<_, IShellDispatch4>(&Shell, None, CLSCTX_ALL).and_then(|s| s.ToggleDesktop()) };
    if done.is_err() {
        press(&[VK_LWIN, VIRTUAL_KEY(b'D' as u16)]);
    }
}

/// A janela pode ser do Iniciar do próprio Windows? Aberto pelo teclado, ele dá o foco à Pesquisa.
pub fn may_be_old_start(h: HWND) -> bool {
    let ours = |p: String| [r"\startmenuexperiencehost.exe", r"\searchapp.exe"].iter().any(|e| p.to_lowercase().ends_with(e));
    crate::apps::class_of(h) == "Windows.UI.Core.CoreWindow" && crate::apps::path_of(crate::apps::pid_of(h)).is_some_and(ours)
}

/// O Iniciar do próprio Windows está aberto agora? A Pesquisa sozinha (Win+S) não conta. A janela dele existe
/// sempre; fechado, o Windows só a deixa encoberta.
pub fn old_start_open() -> bool {
    let mut last = None;
    // Limite só por garantia: são meia dúzia de janelas desse tipo
    for _ in 0..100 {
        let Ok(h) = (unsafe { FindWindowExW(None, last, w!("Windows.UI.Core.CoreWindow"), None) }) else { return false };
        let mut cloaked = 1u32;
        unsafe {
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        }
        if cloaked == 0 && crate::apps::path_of(crate::apps::pid_of(h)).is_some_and(|p| p.to_lowercase().ends_with(r"\startmenuexperiencehost.exe")) {
            return true;
        }
        last = Some(h);
    }
    false
}

/// Pede ao Explorador para refazer as imagens dos ícones.
pub fn refresh_icons() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_FLUSH, None, None) };
}

/// Os "efeitos de transparência" do Windows estão ligados? Sem eles não há vidro fosco.
pub fn transparency() -> bool {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let (mut v, mut n) = (1u32, 4u32);
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, key, w!("EnableTransparency"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n));
    }
    v != 0
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("Prism Central");

pub fn autostart() -> bool {
    run_value(NAME).is_some()
}

/// Comando que o Windows roda ao entrar, guardado com um nome.
pub fn run_value(name: PCWSTR) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = size_of_val(&b) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, name, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()? };
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}

/// Ao entrar no Windows, o app principal só abre as extensões ligadas e sai.
pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
        } else if let Ok(exe) = std::env::current_exe() {
            let cmd: Vec<u16> = format!("\"{}\" --iniciar", exe.display()).encode_utf16().chain([0]).collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(cmd.as_ptr() as _), cmd.len() as u32 * 2);
        }
    }
}

/// Dados do Windows sobre o que está fixado na barra, com os nomes dos atalhos em ordem.
pub fn taskbar_list() -> Vec<u8> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband");
    let mut n = 0u32;
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, key, w!("Favorites"), RRF_RT_REG_BINARY, None, None, Some(&mut n));
        let mut b = vec![0u8; n as usize];
        if n == 0 || RegGetValueW(HKEY_CURRENT_USER, key, w!("Favorites"), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr() as _), Some(&mut n)).is_err() {
            return vec![];
        }
        b
    }
}

/// A ilha fica por cima da barra de menus, como o recorte da câmera nos MacBooks.
pub fn raise_island(above: HWND) {
    unsafe {
        let mut h = GetWindow(above, GW_HWNDNEXT);
        for _ in 0..300 {
            let Ok(w) = h else { return };
            if IsWindowVisible(w).as_bool()
                && GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
                && crate::apps::owner(w).is_some_and(|o| o.id.ends_with(r"\prism.exe"))
            {
                let _ = SetWindowPos(w, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                return;
            }
            h = GetWindow(w, GW_HWNDNEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn na_duvida_e_jogo() {
        assert!(surely_app("Chrome_WidgetWin_1") && surely_app("MozillaWindowClass"));
        for game in ["UnrealWindow", "VALORANTUnrealWindow", "WINDOWSCLIENT", "LaunchUnrealUWindowsClient", "SDL_app", "UnityWndClass", "ApplicationFrameWindow", ""] {
            assert!(!surely_app(game), "{game}");
        }
    }

    /// Janelas do tamanho da tela, mas nunca mostradas: só o estilo delas interessa.
    #[test]
    #[ignore = "mexe em janelas, no teclado ou na tela: rodar com `--ignored`, sem jogo aberto"]
    fn maximizada_nao_e_tela_cheia() {
        let make = |style: WINDOW_STYLE| unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), None, style, 0, 0, 10, 10, None, None, None, None).unwrap() };
        for (style, want) in [
            (WS_OVERLAPPEDWINDOW | WS_MAXIMIZE, true),
            (WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true), // Obsidian, Discord e parecidos
            (WS_POPUP | WS_MAXIMIZE, false),                  // jogo sem borda
            (WS_OVERLAPPEDWINDOW, false),
        ] {
            let h = make(style);
            assert_eq!(maximized(h), want, "{style:?}");
            unsafe { DestroyWindow(h) }.unwrap();
        }
    }
}
