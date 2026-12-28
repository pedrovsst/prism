//! Conversa com o Windows: abrir programas, posição, forma e visibilidade da janela, menu e avisos.
use std::cell::RefCell;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

// ---------- janela ----------

/// Canto de cima, à esquerda, de uma janela com `width` pixels centralizada no monitor principal.
pub fn top_center(width: i32) -> (i32, i32) {
    // Nas fotos com fundo próprio a janela fica fora da tela, para não atrapalhar quem usa o PC
    #[cfg(debug_assertions)]
    if crate::shots::staged() {
        return (-width - 200, 0);
    }
    unsafe { ((GetSystemMetrics(SM_CXSCREEN) - width) / 2, 0) }
}

/// Pedaço da janela que existe de verdade, em pixels: (esquerda, topo, direita, base, raio).
/// Fora dele os cliques passam para o que estiver atrás.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region(pub Vec<(i32, i32, i32, i32, i32)>);

impl Region {
    fn bounds(&self) -> (i32, i32, i32, i32) {
        self.0.iter().fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |a, r| {
            (a.0.min(r.0), a.1.min(r.1), a.2.max(r.2), a.3.max(r.3))
        })
    }
}

/// Aplica a região. Com `only_if_growing`, só mexe se a nova cobrir a antiga; devolve se já está valendo.
pub fn apply_region(hwnd: HWND, region: &Region, only_if_growing: bool) -> bool {
    thread_local!(static LAST: RefCell<Region> = const { RefCell::new(Region(Vec::new())) });
    LAST.with_borrow_mut(|last| {
        if last == region {
            return true;
        }
        let (a, b) = (region.bounds(), last.bounds());
        let covers = last.0.is_empty() || (a.0 <= b.0 && a.1 <= b.1 && a.2 >= b.2 && a.3 >= b.3);
        if only_if_growing && !covers {
            return false;
        }
        unsafe {
            let all = CreateRectRgn(0, 0, 0, 0);
            for &(l, t, r, b, radius) in &region.0 {
                let part = CreateRoundRectRgn(l, t, r + 1, b + 1, radius * 2, radius * 2);
                CombineRgn(Some(all), Some(all), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
            }
            SetWindowRgn(hwnd, Some(all), false); // o Windows passa a ser dono da região
        }
        *last = region.clone();
        true
    })
}

/// Janela de ferramenta: some do Alt+Tab e da barra de tarefas. O winit refaz os estilos quando
/// mexe na janela, então isto é conferido a cada quadro e só age se algo mudou.
pub fn hide_from_switcher(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        if ex != want {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
        }
    }
}

/// Tira a ilha de prints, gravações e da própria captura do fundo.
pub fn set_hidden_from_capture(hwnd: HWND, hidden: bool) -> bool {
    let mode = if hidden { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    unsafe { SetWindowDisplayAffinity(hwnd, mode).is_ok() }
}

/// Espera o Windows desenhar a tela com a mudança que acabou de ser feita.
pub fn wait_for_screen() {
    unsafe {
        let _ = windows::Win32::Graphics::Dwm::DwmFlush();
        let _ = windows::Win32::Graphics::Dwm::DwmFlush();
    }
}

pub fn error_box(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("Prism"), MB_OK | MB_ICONERROR);
    }
}

/// Abre outra ilha no lugar desta.
pub fn restart() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--reaberta").spawn();
    }
}

// ---------- programas ----------

/// Renova as variáveis de ambiente (o PATH, por exemplo) com o que o Windows tem agora. Quem é aberto herda as
/// nossas, e as nossas são de quando a ilha ligou: um terminal aberto por ela não acharia um programa instalado
/// depois. As que só este processo tem continuam como estão.
pub fn renew_env() {
    for (name, value) in current_env() {
        // No Windows isto pode ser feito com outras linhas em execução
        unsafe { std::env::set_var(name, value) };
    }
}

/// As variáveis que um programa receberia se a pessoa entrasse no Windows agora.
fn current_env() -> Vec<(String, String)> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut out = vec![];
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token).is_err() {
            return out;
        }
        let mut block = std::ptr::null_mut();
        if CreateEnvironmentBlock(&mut block, Some(token), false).is_ok() {
            // Textos `nome=valor` em sequência; um vazio marca o fim
            let mut at = block as *const u16;
            while *at != 0 {
                let line = PCWSTR(at);
                at = at.add(line.len() + 1);
                let Ok(line) = line.to_string() else { continue };
                if let Some((name, value)) = line.split_once('=').filter(|l| !l.0.is_empty()) {
                    out.push((name.into(), value.into()));
                }
            }
            let _ = DestroyEnvironmentBlock(block);
        }
        let _ = CloseHandle(token);
    }
    out
}

/// Abre um .exe, atalho, arquivo ou endereço como "ms-screenclip:".
pub fn launch(target: &str) -> Result<(), String> {
    renew_env();
    // Caminhos salvos pela versão em Python usam "/"; endereços como https:// ficam como estão
    let target_h =
        HSTRING::from(if target.contains("://") { target.into() } else { target.replace('/', "\\") });
    let r = unsafe { ShellExecuteW(None, w!("open"), &target_h, None, None, SW_SHOWNORMAL) };
    // Pela documentação do Windows, valores até 32 são códigos de erro
    match r.0 as usize {
        0..=32 => Err(format!("Não consegui abrir {target} (código {})", r.0 as usize)),
        _ => Ok(()),
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

// ---------- pastas e datas ----------

/// Pasta do Prism dentro de Imagens ou Vídeos, criada se faltar.
pub fn media_folder(kind: &str) -> std::path::PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_CREATE, SHGetKnownFolderPath};
    let id = if kind == "Videos" { &FOLDERID_Videos } else { &FOLDERID_Pictures };
    let base = unsafe {
        SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok().map(|p| {
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
            s
        })
    };
    let base = base.map_or_else(crate::config::folder, Into::into).join("Prism");
    let _ = std::fs::create_dir_all(&base);
    base
}

fn local_time() -> windows::Win32::Foundation::SYSTEMTIME {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }
}

/// Data e hora para nome de arquivo: "2026-12-24 10.22.05".
pub fn file_stamp() -> String {
    let t = local_time();
    format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// "2026-12-24".
pub fn today() -> String {
    file_stamp()[..10].into()
}

/// Hora e data para mostrar: ("14:32", "qui, 24 de dez").
pub fn clock() -> (String, String) {
    const DAYS: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
    const MONTHS: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
    let t = local_time();
    let (d, m) = (DAYS[t.wDayOfWeek as usize % 7], MONTHS[(t.wMonth as usize + 11) % 12]);
    (format!("{:02}:{:02}", t.wHour, t.wMinute), format!("{d}, {} de {m}", t.wDay))
}

/// Segundos até o próximo minuto, para o relógio só redesenhar quando muda.
pub fn secs_to_next_minute() -> u64 {
    60 - local_time().wSecond.min(59) as u64
}

// ---------- ações do PC ----------

pub fn lock() -> Result<(), String> {
    unsafe { windows::Win32::System::Shutdown::LockWorkStation() }.map_err(|e| format!("Não consegui bloquear: {e}"))
}

/// Aperta uma combinação de teclas pelo usuário, como Win+D.
fn press(keys: &[windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let key = |vk, up| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() },
        },
    };
    let down = keys.iter().map(|&k| key(k, false));
    let all: Vec<INPUT> = down.chain(keys.iter().rev().map(|&k| key(k, true))).collect();
    unsafe { SendInput(&all, std::mem::size_of::<INPUT>() as i32) };
}

pub fn show_desktop() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_D, VK_LWIN};
    press(&[VK_LWIN, VK_D]);
}

/// Impede a tela de apagar e o PC de dormir enquanto estiver ligado. Precisa ser sempre na mesma thread.
pub fn keep_awake(on: bool) {
    use windows::Win32::System::Power::*;
    let extra = if on { ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { EXECUTION_STATE(0) };
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | extra) };
}

/// Abre um terminal e roda o comando nele. A janela fica aberta para ver o resultado.
pub fn run_command(cmd: &str) -> Result<(), String> {
    renew_env();
    let args = HSTRING::from(format!("/k {cmd}"));
    let home = HSTRING::from(std::env::var("USERPROFILE").unwrap_or_default());
    let r = unsafe { ShellExecuteW(None, w!("open"), w!("cmd.exe"), &args, &home, SW_SHOWNORMAL) };
    if r.0 as usize > 32 { Ok(()) } else { Err("Não consegui abrir o terminal".into()) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Off,
    Restart,
    Sleep,
}

pub fn power(p: Power) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if p == Power::Sleep {
        let ok = unsafe { windows::Win32::System::Power::SetSuspendState(false, false, false) };
        return if ok { Ok(()) } else { Err("O Windows não deixou suspender".into()) };
    }
    // Sem forçar: programas com trabalho aberto ainda podem pedir para salvar
    let flag = if p == Power::Off { "/s" } else { "/r" };
    std::process::Command::new("shutdown")
        .args([flag, "/t", "0"])
        .creation_flags(0x0800_0000)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("O Windows não deixou: {e}"))
}

// ---------- registro ----------

use windows::Win32::System::Registry::*;
use windows::core::PCWSTR;

const THEME_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("Prism");
const OLD_RUN_NAME: PCWSTR = w!("Ilha");

/// O Windows está no tema escuro?
pub fn windows_dark() -> bool {
    let (mut v, mut size) = (1u32, 4u32);
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, THEME_KEY, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut size));
    }
    v == 0
}

pub fn set_windows_dark(dark: bool) {
    let v = (!dark as u32).to_le_bytes();
    unsafe {
        for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, THEME_KEY, name, REG_DWORD.0, Some(v.as_ptr() as _), 4);
        }
        // Avisa as janelas abertas para trocarem de cor já
        let what = w!("ImmersiveColorSet");
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(what.0 as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
}

fn runs_at_login(name: PCWSTR) -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, name, RRF_RT_REG_SZ, None, None, None).is_ok() }
}

/// O Prism abre junto com o Windows?
pub fn autostart() -> bool {
    runs_at_login(RUN_NAME)
}

/// Quem ligou "Abrir com o Windows" quando o programa se chamava Ilha continua com a opção ligada.
pub fn rename_autostart() {
    if runs_at_login(OLD_RUN_NAME) && set_autostart(true).is_ok() {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, OLD_RUN_NAME) };
    }
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    unsafe {
        let r = if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ.0, Some(cmd.as_ptr() as _), cmd.len() as u32 * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME)
        };
        r.ok().map_err(|e| format!("O Windows não deixou mudar: {e}"))
    }
}

// ---------- vigia ----------

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// O que acontece no Windows e interessa à ilha.
#[derive(Default)]
pub struct Watch {
    /// Jogo, vídeo ou apresentação ocupando o monitor inteiro
    pub fullscreen: AtomicBool,
    /// Sobe quando o monitor muda de tamanho
    pub display: AtomicU32,
    /// Sobe a cada vez que o usuário aperta o atalho
    pub hotkey: AtomicU32,
    /// O atalho pertence a outro programa
    pub hotkey_taken: AtomicBool,
}

/// Uma janela normal cobre o monitor principal inteiro?
fn covers_screen(ours: isize) -> bool {
    unsafe {
        let w = GetForegroundWindow();
        if w.0 as isize == ours || w.is_invalid() || w == GetDesktopWindow() || w == GetShellWindow() {
            return false;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(w, &mut class) as usize;
        // A área de trabalho também cobre a tela toda
        if matches!(String::from_utf16_lossy(&class[..n]).as_str(), "WorkerW" | "Progman" | "XamlExplorerHostIslandWindow") {
            return false;
        }
        // Maximizada comum, com borda ou título: sem barra do Windows na tela ela também cobre tudo, mas não é
        // tela cheia. Jogos e vídeos tiram a borda da janela
        if IsZoomed(w).as_bool() && GetWindowLongPtrW(w, GWL_STYLE) as u32 & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0 {
            return false;
        }
        let mut r = windows::Win32::Foundation::RECT::default();
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        GetWindowRect(w, &mut r).is_ok() && r.left <= 0 && r.top <= 0 && r.right >= sw && r.bottom >= sh
    }
}

pub fn watch(ctx: egui::Context, hwnd: HWND, hotkey: bool) -> Arc<Watch> {
    let w = Arc::new(Watch::default());
    let ours = hwnd.0 as isize;
    let (a, c) = (w.clone(), ctx.clone());
    std::thread::spawn(move || {
        let size = || unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let mut last = size();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(600));
            let full = covers_screen(ours);
            if a.fullscreen.swap(full, Ordering::Relaxed) != full {
                c.request_repaint();
            }
            if size() != last {
                last = size();
                a.display.fetch_add(1, Ordering::Relaxed);
                c.request_repaint();
            }
        }
    });
    if hotkey {
        let b = w.clone();
        std::thread::spawn(move || unsafe {
            use windows::Win32::UI::Input::KeyboardAndMouse::*;
            // Ctrl + Alt + Espaço
            if RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32).is_err() {
                b.hotkey_taken.store(true, Ordering::Relaxed);
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_HOTKEY {
                    // Só quem recebeu a tecla pode trazer a janela para a frente
                    let _ = SetForegroundWindow(HWND(ours as _));
                    b.hotkey.fetch_add(1, Ordering::Relaxed);
                    ctx.request_repaint();
                }
            }
        });
    }
    w
}

/// Traz a ilha para a frente, para receber o teclado.
pub fn focus(hwnd: HWND) {
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Nome atual e o que o programa já teve, com o arquivo de cada um. Uma versão antiga também precisa sair.
const NAMES: [(&str, &str); 2] = [("Prism", "prism.exe"), ("Ilha", "island.exe")];

/// Nos testes o nome muda, para não mexer no programa do usuário.
fn tagged(name: &str) -> String {
    #[cfg(debug_assertions)]
    if let Ok(tag) = std::env::var("ISLAND_TROCA") {
        return format!("{name} {tag}");
    }
    name.into()
}

/// Nome da janela, que também identifica o programa aberto.
pub fn window_title() -> String {
    tagged(NAMES[0].0)
}

/// Pede para os outros abertos fecharem, como se o usuário escolhesse "Sair do Prism".
fn close_others() {
    for (name, file) in NAMES {
        let title = HSTRING::from(tagged(name));
        let mut last = None;
        unsafe {
            while let Ok(w) = FindWindowExW(None, last, None, &title) {
                last = Some(w);
                let mut pid = 0;
                GetWindowThreadProcessId(w, Some(&mut pid));
                let ours = super::audio::process_path(pid).is_some_and(|p| p.to_lowercase().ends_with(file));
                if ours && pid != std::process::id() {
                    let _ = PostMessageW(Some(w), WM_CLOSE, Default::default(), Default::default());
                }
            }
        }
    }
}

/// Garante um só: o que está abrindo substitui o que já estava aberto. Devolve false se o
/// antigo não fechar.
pub fn take_over() -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    let names = NAMES.map(|n| HSTRING::from(format!("Local\\{}-dinamica-rust", tagged(n.0).to_lowercase())));
    // Uma gravação em andamento leva alguns segundos para ser salva
    for turn in 0..80 {
        unsafe {
            // O Windows solta as travas sozinho quando o programa fecha
            let mut locks = vec![];
            let mut free = true;
            for name in &names {
                if let Ok(lock) = CreateMutexW(None, false, name) {
                    free &= GetLastError() != ERROR_ALREADY_EXISTS;
                    locks.push(lock);
                }
            }
            if free {
                return true;
            }
            for lock in locks {
                let _ = CloseHandle(lock);
            }
        }
        if turn % 10 == 0 {
            close_others();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

// ---------- som ----------

/// Toca duas notas suaves, feitas na hora.
pub fn chime() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
    std::thread::spawn(|| {
        const RATE: usize = 44100;
        let mut wav = Vec::with_capacity(RATE * 3);
        let n = RATE * 14 / 10;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend_from_slice(&(RATE as u32).to_le_bytes());
        wav.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
        wav.extend_from_slice(b"\x02\0\x10\0data");
        wav.extend_from_slice(&(n as u32 * 2).to_le_bytes());
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let note = |hz: f32, at: f32| {
                let t = t - at;
                if t < 0.0 {
                    return 0.0;
                }
                let w = std::f32::consts::TAU * hz * t;
                (w.sin() + 0.35 * (2.0 * w).sin() + 0.12 * (3.0 * w).sin()) * (-t * 4.2).exp() * (t * 90.0).min(1.0)
            };
            let v = (note(659.3, 0.0) + note(987.8, 0.17)) * 0.2;
            wav.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        unsafe {
            let _ = PlaySoundW(PCWSTR(wav.as_ptr() as _), None, SND_MEMORY | SND_NODEFAULT | SND_SYNC);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_have_the_expected_shape() {
        assert_eq!(file_stamp().len(), 19);
        assert_eq!(today().matches('-').count(), 2);
        let (hour, day) = clock();
        assert!(hour.len() == 5 && day.contains(" de "));
        assert!((1..=60).contains(&secs_to_next_minute()));
    }

    #[test]
    fn opened_programs_get_the_current_path() {
        unsafe {
            std::env::set_var("Path", r"C:\antigo");
            std::env::set_var("PRISM_SO_DAQUI", "1");
        }
        renew_env();
        let path = std::env::var("Path").unwrap().to_lowercase();
        assert!(path.contains(r"\system32") && !path.contains(r"c:\antigo"), "{path}");
        assert_eq!(std::env::var("PRISM_SO_DAQUI").as_deref(), Ok("1"));
    }

    #[test]
    fn region_bounds_cover_all_parts() {
        let r = Region(vec![(10, 0, 50, 20, 4), (60, 5, 90, 40, 4)]);
        assert_eq!(r.bounds(), (10, 0, 90, 40));
    }
}
