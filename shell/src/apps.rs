//! Janelas abertas, programas, ícones, atalhos fixados e a escolha de arquivos.
use crate::config::Pin;
use crate::glass::Icon;
use crate::surface::header;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
use windows::Win32::Storage::EnhancedStorage::{PKEY_FileDescription, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR, w};

pub const APPS_FOLDER: &str = r"shell:AppsFolder\";

/// Pasta em que o Windows pôs um programa da Loja (`System.AppUserModel.PackageInstallPath`)
const PACKAGE_PATH: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 15 };

/// Programa dono de uma janela.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    pub id: String,
    pub launch: String,
}

pub fn class_of(hwnd: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

pub fn title_of(hwnd: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

pub fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Caminho comparável: minúsculo e sem a pasta da versão (`app-1.2.3`), que muda a cada atualização.
pub fn normal(path: &str) -> String {
    path.to_lowercase().split('\\').filter(|p| !versioned(p)).collect::<Vec<_>>().join("\\")
}

/// Pasta de uma versão, como `app-1.2.3`?
fn versioned(part: &str) -> bool {
    part.strip_prefix("app-").is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
}

/// O mesmo programa na pasta da versão mais nova, se o caminho tiver uma pasta de versão.
fn newest(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('\\').collect();
    let at = parts.iter().position(|p| versioned(&p.to_lowercase()))?;
    let (dir, rest) = (parts[..at].join("\\"), parts[at + 1..].join("\\"));
    let number = |v: &str| v.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect::<Vec<u64>>();
    let names = std::fs::read_dir(&dir).ok()?.flatten().map(|f| f.file_name().to_string_lossy().into_owned());
    let all = names.filter(|n| versioned(&n.to_lowercase())).map(|n| (number(&n), format!("{dir}\\{n}\\{rest}")));
    all.filter(|v| std::path::Path::new(&v.1).is_file()).max().map(|v| v.1)
}

/// O que o disco diz de um programa do Dock.
#[derive(Clone, PartialEq, Debug)]
pub enum State {
    /// Está lá. O texto muda quando o programa é trocado por outra versão
    There(String),
    /// Continua no PC, mas agora se abre por este caminho
    Moved(String),
    Missing,
    /// Não dá para saber: o disco dele pode estar desligado
    Unknown,
}

/// Data e tamanho de um arquivo. Numa pasta não valem: mudam com o que há dentro, e o ícone é o mesmo.
fn stamp(path: &str) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    Some(if m.is_dir() { path.into() } else { format!("{path}|{:?}|{}", m.modified().ok(), m.len()) })
}

/// Confere se um programa ainda existe. Lê o disco: só fora da linha do desenho.
pub fn state_of(id: &str, launch: &str) -> State {
    if launch.starts_with("shell:") {
        let Ok(it) = item(launch) else {
            return if launch.starts_with(APPS_FOLDER) { State::Missing } else { State::Unknown };
        };
        // Nos da Loja a pasta traz a versão; nos outros vale o arquivo para onde o atalho aponta
        let read = |key| unsafe { it.GetString(key) }.map(take).unwrap_or_default();
        let file = read(&PKEY_Link_TargetParsingPath);
        return State::There(format!("{}|{}", read(&PACKAGE_PATH), stamp(&file).unwrap_or_default()));
    }
    // Só caminhos de um disco deste PC; endereços e pastas da rede ficam como estão
    let local = |p: &str| p.as_bytes().get(1..3) == Some(b":\\");
    if !local(launch) {
        return State::Unknown;
    }
    let lost = |p: &str| if std::path::Path::new(&p[..3]).exists() { State::Missing } else { State::Unknown };
    let newer = |p: &str| newest(p).filter(|n| !n.eq_ignore_ascii_case(p));
    if let Some(n) = newer(launch) {
        return State::Moved(n);
    }
    let Some(own) = stamp(launch) else {
        // O atalho foi apagado, mas o programa não
        return if local(id) && std::path::Path::new(id).is_file() { State::Moved(id.into()) } else { lost(launch) };
    };
    let target = if launch.to_lowercase().ends_with(".lnk") { follow(launch).map(|f| f.0).unwrap_or_default() } else { String::new() };
    if !local(&target) {
        return State::There(own);
    }
    match stamp(&target) {
        Some(t) => State::There(format!("{own}|{t}")),
        None => newer(&target).map_or_else(|| lost(&target), State::Moved),
    }
}

/// Confere vários de uma vez, em outra linha de execução. Cada resposta traz o que foi perguntado.
pub fn states(all: Vec<(String, String)>) -> Receiver<Vec<(String, String, State)>> {
    let (tx, rx) = channel();
    let main = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
        let _ = tx.send(with_com(|| {
            all.into_iter()
                .map(|(id, launch)| {
                    let s = state_of(&id, &launch);
                    (id, launch, s)
                })
                .collect()
        }));
        wake(main);
    });
    rx
}

/// O Prism Central fixado é o desta cópia do Prism: depois de instalar em outra pasta, o antigo ficaria para trás.
pub fn own_central(pins: &mut Vec<Pin>, central: &str) {
    let id = normal(central);
    let is = |p: &Pin| p.id.ends_with(r"\prismcentral.exe");
    let Some(at) = pins.iter().position(|p| p.id == id).or_else(|| pins.iter().position(is)) else { return };
    if pins[at].id != id {
        (pins[at].id, pins[at].launch) = (id.clone(), central.into());
    }
    let mut n = 0;
    pins.retain(|p| {
        n += 1;
        n - 1 == at || !is(p)
    });
}

/// Programas em que a janela é de um arquivo e o atalho abre outro.
fn alias(id: String) -> String {
    if let Some(dir) = id.strip_suffix("blender-launcher.exe") {
        return format!("{dir}blender.exe");
    }
    match id.split_once(r"\bin\") {
        Some((dir, rest)) if rest.ends_with("steamwebhelper.exe") => format!(r"{dir}\steam.exe"),
        _ => id,
    }
}

pub fn path_of(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok().map(|_| String::from_utf16_lossy(&b[..n as usize]))
    }
}

fn process(pid: u32) -> Option<Owner> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let path = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n)
            .map(|_| String::from_utf16_lossy(&b[..n as usize]));
        // Os da Loja não abrem pelo caminho: precisam do identificador deles
        let mut n = b.len() as u32;
        let store = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(p);
        let path = path.ok()?;
        if store == ERROR_SUCCESS && n > 1 && path.to_lowercase().contains(r"\windowsapps\") || path.to_lowercase().contains(r"\systemapps\") {
            let launch = format!("{APPS_FOLDER}{}", String::from_utf16_lossy(&b[..n.saturating_sub(1) as usize]));
            return Some(Owner { id: launch.to_lowercase(), launch });
        }
        Some(Owner { id: alias(normal(&path)), launch: path })
    }
}

pub fn owner(hwnd: HWND) -> Option<Owner> {
    let own = process(pid_of(hwnd))?;
    if !own.id.ends_with(r"\applicationframehost.exe") {
        return Some(own);
    }
    // Moldura dos apps modernos: o dono de verdade está na janela de dentro
    unsafe {
        let core = FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None).ok()?;
        let pid = pid_of(core);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 512];
        let mut n = b.len() as u32;
        let r = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(p);
        if r != ERROR_SUCCESS || n < 2 {
            return None;
        }
        let launch = format!("{APPS_FOLDER}{}", String::from_utf16_lossy(&b[..n as usize - 1]));
        Some(Owner { id: launch.to_lowercase(), launch })
    }
}

/// A regra da barra do Windows para os estilos de uma janela. A marca de "programa" vence todas as outras:
/// há jogos que se dizem janela de ferramenta e programa ao mesmo tempo (Batman: Arkham City).
fn wanted(ex: WINDOW_EX_STYLE, owned: bool) -> bool {
    ex.contains(WS_EX_APPWINDOW) || !(owned || ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE))
}

/// A janela apareceria na barra do Windows?
fn counts(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if !wanted(ex, owned) {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        cloaked == 0 && !matches!(class_of(hwnd).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd")
    }
}

#[derive(Default)]
pub struct Watcher {
    known: HashMap<isize, Option<Owner>>,
}

impl Watcher {
    /// Janelas abertas, a mais recente primeiro.
    pub fn list(&mut self) -> Vec<(HWND, Owner)> {
        unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
            if counts(hwnd) {
                unsafe { (*(out.0 as *mut Vec<HWND>)).push(hwnd) };
            }
            true.into()
        }
        let mut all: Vec<HWND> = vec![];
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
        self.known.retain(|h, o| o.is_some() && all.iter().any(|a| a.0 as isize == *h));
        all.into_iter()
            .filter_map(|h| {
                let o = self.known.entry(h.0 as isize).or_insert_with(|| owner(h)).clone()?;
                // O próprio Prism (a ilha) já está sempre à vista
                (!o.id.ends_with(r"\prism.exe") && !o.id.ends_with(r"\prismshell.exe")).then_some((h, o))
            })
            .collect()
    }
}

pub fn item(target: &str) -> windows::core::Result<IShellItem2> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(target), None) }
}

fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

pub fn name_of(target: &str) -> String {
    let stem = || std::path::Path::new(target).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(it) = item(target) else { return stem() };
    unsafe {
        let exe = target.to_lowercase().ends_with(".exe");
        let described = if exe { it.GetString(&PKEY_FileDescription).map(take).unwrap_or_default() } else { String::new() };
        if !described.trim().is_empty() {
            return described.trim().into();
        }
        if target.contains(":\\") && !target.starts_with("shell:") {
            let path = std::path::Path::new(target);
            // Numa pasta, o que vem depois do ponto faz parte do nome
            return if path.is_dir() { path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(stem) } else { stem() };
        }
        it.GetDisplayName(SIGDN_NORMALDISPLAY).map(take).unwrap_or_else(|_| stem())
    }
}

/// Pontos do ícone de um programa, pasta ou arquivo.
pub fn icon_px(target: &str, size: i32) -> Option<Vec<u32>> {
    // Os da Loja (com `!` no identificador) vêm pequenos no meio de uma placa: pede grande e recorta
    if target.starts_with(APPS_FOLDER) && target.contains('!') {
        if let Some(px) = pixels_of(target, 256) {
            return Some(unplate(&px, 256, size));
        }
    }
    let px = pixels_of(target, size)?;
    // Programa que só tem ícones pequenos: o Windows devolve um deles perdido no meio de uma moldura
    if size > SMALL {
        if let Some(small) = pixels_of(target, SMALL).filter(|p| lost(&px, size, p)) {
            return Some(stretch(&small, SMALL, size));
        }
    }
    Some(px)
}

/// O desenho está perdido no meio de uma moldura ou de uma placa, e a versão pequena não?
fn lost(px: &[u32], size: i32, small: &[u32]) -> bool {
    framed(px, size) && !framed(small, SMALL) || plated(px, size) && !plated(small, SMALL)
}

/// Maior tamanho que quase todo programa tem.
const SMALL: i32 = 48;

/// Há uma linha fina e apagada em toda a volta e nada logo depois dela?
fn framed(px: &[u32], size: i32) -> bool {
    let n = size as usize;
    let at = |x: usize, y: usize| px[y * n + x] >> 24;
    let ring = |d: usize| (d..n - d).flat_map(move |i| [(i, d), (i, n - 1 - d), (d, i), (n - 1 - d, i)]);
    let empty = |d: usize| ring(d).filter(|(x, y)| at(*x, *y) > 0).count() * 50 < n * 4;
    let line = |d: usize| ring(d).filter(|(x, y)| at(*x, *y) > 0).count() * 10 > (n - 2 * d) * 4 * 9;
    // A linha engrossa nos tamanhos maiores
    let clear = (n / 24).max(4);
    n > 16 && (0..2).any(line) && empty(clear) && empty(clear + 1)
}

/// Um desenho pequeno no meio de uma placa lisa, como os programas da Loja em tamanhos grandes?
fn plated(px: &[u32], size: i32) -> bool {
    let n = size as usize;
    let plate = px[n / 8 * n + n / 2];
    let same = |p: u32| [24, 16, 8, 0].iter().all(|s| (p >> s & 255).abs_diff(plate >> s & 255) < 10);
    // Lisa em toda a volta, bem para dentro da borda
    let ring = |d: usize| (d..n - d).flat_map(move |i| [(i, d), (i, n - 1 - d), (d, i), (n - 1 - d, i)]);
    let smooth = [n / 8, n / 6, n / 5].into_iter().all(|d| ring(d).all(|(x, y)| same(px[y * n + x])));
    // E com algo no meio
    let inner = n / 3..n - n / 3;
    plate >> 24 > 240 && smooth && inner.clone().any(|y| inner.clone().any(|x| !same(px[y * n + x])))
}

/// Aumenta uma imagem pequena suavizando os pontos.
fn stretch(px: &[u32], from: i32, to: i32) -> Vec<u32> {
    let mut out = vec![0; (to * to) as usize];
    let c = &mut crate::glass::Canvas { px: &mut out, w: to, h: to, clip: None };
    Icon::new(from, px.to_vec()).draw(c, 0.0, 0.0, to as f32, 1.0);
    out
}

pub fn icon_of(target: &str, size: i32) -> Option<Icon> {
    icon_px(target, size).map(|px| Icon::new(size, px))
}

/// Só para as fotos da página do projeto: um ícone feito de uma imagem.
#[cfg(debug_assertions)]
pub fn icon_from(path: &str, size: i32) -> Option<Icon> {
    Some(Icon::new(size, image_px(path, size)?).with_rest(size, image_px(path, size)?))
}

/// Imagem escolhida pela pessoa (PNG, JPG, ICO...), inteira dentro de um quadrado.
fn image_px(path: &str, size: i32) -> Option<Vec<u32>> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        // Um .ico traz vários tamanhos: vale o maior
        let mut best: Option<(u32, u32, IWICBitmapFrameDecode)> = None;
        for i in 0..d.GetFrameCount().ok()?.min(32) {
            let Ok(frame) = d.GetFrame(i) else { continue };
            let (mut w, mut h) = (0, 0);
            if frame.GetSize(&mut w, &mut h).is_ok() && best.as_ref().is_none_or(|b| w * h > b.0 * b.1) {
                best = Some((w, h, frame));
            }
        }
        let (w, h, frame) = best.filter(|b| b.0 > 0 && b.1 > 0)?;
        let flat = f.CreateFormatConverter().ok()?;
        flat.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let k = size as f32 / w.max(h) as f32;
        let (tw, th) = (((w as f32 * k).round() as u32).clamp(1, size as u32), ((h as f32 * k).round() as u32).clamp(1, size as u32));
        let small = f.CreateBitmapScaler().ok()?;
        small.Initialize(&flat, tw, th, WICBitmapInterpolationModeFant).ok()?;
        let mut bytes = vec![0u8; (tw * th * 4) as usize];
        small.CopyPixels(std::ptr::null(), tw * 4, &mut bytes).ok()?;
        let mut px = vec![0u32; (size * size) as usize];
        let (ox, oy) = ((size as u32 - tw) / 2, (size as u32 - th) / 2);
        for (i, p) in bytes.chunks_exact(4).enumerate() {
            let (x, y) = (i as u32 % tw + ox, i as u32 / tw + oy);
            px[(y * size as u32 + x) as usize] = u32::from_le_bytes(p.try_into().unwrap());
        }
        soften(&mut px, size);
        Some(px)
    }
}

/// Uma foto quadrada e opaca ganha cantos redondos, como os outros ícones.
fn soften(px: &mut [u32], size: i32) {
    let last = (size - 1) as usize;
    let n = size as usize;
    if ![0, last, last * n, last * n + last].iter().all(|i| px[*i] >> 24 == 255) {
        return;
    }
    let mut mask = vec![0u32; px.len()];
    let s = size as f32;
    let r = crate::glass::Rect { x: 0.0, y: 0.0, w: s, h: s };
    crate::glass::fill(&mut crate::glass::Canvas { px: &mut mask, w: size, h: size, clip: None }, r, s * 0.23, 0xffffff, 1.0);
    for (p, m) in px.iter_mut().zip(mask) {
        *p = crate::glass::premul(*p & 0xffffff, (m >> 24) as f32 / 255.0);
    }
}

/// Um ícone para carregar.
#[derive(Clone, Debug)]
pub struct Job {
    /// Quem pediu, para saber onde pôr o resultado
    pub key: String,
    pub target: String,
    /// Imagem escolhida pela pessoa; vazia usa a do programa
    pub image: String,
    /// Tamanho maior, para quando o ícone cresce
    pub size: i32,
    /// Tamanho em repouso, que sai nítido
    pub rest: i32,
    /// Também quer o nome do programa
    pub named: bool,
}

pub struct Loaded {
    pub key: String,
    pub size: i32,
    pub icon: Option<Icon>,
    pub name: String,
}

/// Carrega ícones numa linha à parte: ler um do disco pode demorar, e o desenho não espera.
pub struct Loader {
    jobs: Sender<Job>,
    done: Receiver<Loaded>,
}

impl Loader {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (out, done) = channel();
        let main = unsafe { GetCurrentThreadId() };
        std::thread::spawn(move || {
            with_com(|| {
                for j in inbox {
                    let read = |size: i32| {
                        let own = (!j.image.is_empty()).then(|| image_px(&j.image, size).or_else(|| icon_px(&j.image, size))).flatten();
                        own.or_else(|| icon_px(&j.target, size))
                    };
                    let icon = read(j.size).map(|px| {
                        let rest = if j.rest == j.size { Some(px.clone()) } else { read(j.rest) };
                        let icon = Icon::new(j.size, px);
                        match rest {
                            Some(px) => icon.with_rest(j.rest, px),
                            None => icon,
                        }
                    });
                    let name = if j.named { name_of(&j.target) } else { String::new() };
                    if out.send(Loaded { key: j.key, size: j.size, icon, name }).is_err() {
                        return;
                    }
                    wake(main);
                }
            })
        });
        Loader { jobs, done }
    }

    pub fn ask(&self, j: Job) {
        let _ = self.jobs.send(j);
    }

    pub fn take(&self) -> Vec<Loaded> {
        self.done.try_iter().collect()
    }

    /// Espera um resultado; só para os testes.
    pub fn wait(&self) -> Option<Loaded> {
        self.done.recv_timeout(std::time::Duration::from_secs(5)).ok()
    }
}

impl Default for Loader {
    fn default() -> Self {
        Self::new()
    }
}

/// Acorda o laço principal: chegou algo de outra linha.
fn wake(main: u32) {
    unsafe {
        let _ = PostThreadMessageW(main, crate::eye::WM_WAKE, WPARAM(0), LPARAM(0));
    }
}

/// Ícone sobre placa lisa: aproxima o desenho e arredonda os cantos da placa. Os outros só mudam de tamanho.
fn unplate(px: &[u32], from: i32, to: i32) -> Vec<u32> {
    let at = |x: i32, y: i32| px[(y * from + x) as usize];
    let bg = at(2, 2);
    let m = from - 3;
    let plate = bg >> 24 == 255 && [at(m, 2), at(2, m), at(m, m)].iter().all(|c| *c == bg);
    let (mut x0, mut y0, mut x1, mut y1) = (from, from, 0, 0);
    for y in 0..from {
        for x in 0..from {
            let c = at(x, y);
            if (if plate { c != bg } else { c >> 24 > 8 }) && (!plate || (2..=m).contains(&x) && (2..=m).contains(&y)) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 {
        (x0, y0, x1, y1) = (0, 0, from, from);
    }
    // Quadro em volta do desenho, com respiro se houver placa
    let side = ((x1 - x0).max(y1 - y0) as f32 * if plate { 1.55 } else { 1.0 }).min(from as f32);
    let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    let step = side / to as f32;
    let mut out = vec![0u32; (to * to) as usize];
    let margin = if plate { to as f32 * 0.06 } else { 0.0 };
    let tile = crate::glass::Rect { x: margin, y: margin, w: to as f32 - margin * 2.0, h: to as f32 - margin * 2.0 };
    if plate {
        let mut c = crate::glass::Canvas { px: &mut out, w: to, h: to, clip: None };
        crate::glass::fill(&mut c, tile, tile.w * 0.24, bg & 0xffffff, 1.0);
    }
    for y in 0..to {
        for x in 0..to {
            // Média de 4 x 4 amostras, para reduzir sem serrilhar
            let mut s = [0u32; 4];
            for k in 0..16 {
                let sx = cx - side / 2.0 + (x as f32 + ((k % 4) as f32 + 0.5) / 4.0) * step;
                let sy = cy - side / 2.0 + (y as f32 + ((k / 4) as f32 + 0.5) / 4.0) * step;
                if sx >= 0.0 && sy >= 0.0 && sx < from as f32 && sy < from as f32 {
                    let c = at(sx as i32, sy as i32);
                    if !plate || c != bg {
                        [24, 16, 8, 0].iter().zip(&mut s).for_each(|(sh, v)| *v += c >> sh & 255);
                    }
                }
            }
            crate::glass::over(&mut out[(y * to + x) as usize], s.iter().fold(0, |v, c| v << 8 | c / 16), 1.0);
        }
    }
    out
}

fn pixels_of(target: &str, size: i32) -> Option<Vec<u32>> {
    unsafe {
        let factory: IShellItemImageFactory = item(target).ok()?.cast().ok()?;
        let bmp = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY).ok()?;
        let mut px = vec![0u32; (size * size) as usize];
        let mut info = BITMAPINFO { bmiHeader: header(size, size), ..Default::default() };
        let dc = GetDC(None);
        let mut b = BITMAP::default();
        GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _));
        let n = if (b.bmWidth, b.bmHeight) == (size, size) {
            GetDIBits(dc, bmp, 0, size as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS)
        } else {
            0
        };
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        if n == 0 {
            return None;
        }
        fix_alpha(&mut px);
        Some(px)
    }
}

/// Alguns ícones vêm sem transparência, ou sem a cor multiplicada por ela.
fn fix_alpha(px: &mut [u32]) {
    if px.iter().all(|p| p >> 24 == 0) {
        px.iter_mut().for_each(|p| *p |= 0xff000000);
        return;
    }
    let over = |p: &u32| [16, 8, 0].iter().any(|s| p >> s & 255 > p >> 24);
    if px.iter().any(over) {
        for p in px {
            *p = crate::glass::premul(*p & 0xffffff, (*p >> 24) as f32 / 255.0);
        }
    }
}

/// Roda algo que usa componentes do Windows numa linha de execução nova.
pub fn with_com<T>(f: impl FnOnce() -> T) -> T {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let r = f();
        CoUninitialize();
        r
    }
}

/// Todos os programas do menu Iniciar, os da Loja também.
pub fn installed() -> Vec<crate::launcher::App> {
    let mut out = vec![];
    unsafe {
        let Ok(dir) = SHCreateItemFromParsingName::<_, _, IShellItem>(w!("shell:AppsFolder"), None) else { return out };
        let Ok(all) = dir.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut one = [None];
            let mut n = 0;
            if all.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                return out;
            }
            let Some(i) = one[0].take() else { return out };
            let get = |k| i.GetDisplayName(k).map(take).unwrap_or_default();
            let (name, id) = (get(SIGDN_NORMALDISPLAY), get(SIGDN_PARENTRELATIVEPARSING));
            // Páginas da internet também aparecem nessa lista
            if !name.is_empty() && !id.is_empty() && !id.starts_with("http") {
                out.push(crate::launcher::App { name, target: format!("{APPS_FOLDER}{id}") });
            }
        }
    }
}

/// Abre um programa, pasta ou atalho sem travar a animação.
pub fn open(target: &str) {
    if crate::surface::staged() {
        return; // teste sem tela: não mexe em nada da pessoa
    }
    let target = target.to_string();
    // O clique foi aqui: passa adiante o direito de vir para a frente, senão o programa abriria escondido
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    std::thread::spawn(move || with_com(|| open_now(&target, SW_SHOWNORMAL)));
}

/// Abre este mesmo programa com permissão de administrador e espera ele terminar. O Windows pergunta à pessoa.
pub fn as_admin(args: &str) -> bool {
    std::env::current_exe().is_ok_and(|exe| admin(&exe, args))
}

pub fn admin(exe: &std::path::Path, args: &str) -> bool {
    let (exe, args) = (HSTRING::from(exe.as_os_str()), HSTRING::from(args));
    let mut x = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        // Sem uma janela da frente como dona, a pergunta nasceria escondida
        hwnd: unsafe { GetForegroundWindow() },
        lpVerb: windows::core::w!("runas"),
        lpFile: windows::core::PCWSTR(exe.as_ptr()),
        lpParameters: windows::core::PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut x).is_err() || x.hProcess.is_invalid() {
            return false;
        }
        WaitForSingleObject(x.hProcess, 20_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(x.hProcess, &mut code);
        let _ = CloseHandle(x.hProcess);
        code == 0
    }
}

/// Renova as variáveis de ambiente (o PATH, por exemplo) com o que o Windows tem agora. Quem é aberto herda as
/// nossas, e as nossas são de quando o Prism ligou: um terminal aberto pelo Dock não acharia um programa
/// instalado depois. As que só este processo tem continuam como estão.
pub fn renew_env() {
    for (name, value) in current_env() {
        // No Windows isto pode ser feito com outras linhas em execução
        unsafe { std::env::set_var(name, value) };
    }
}

/// As variáveis que um programa receberia se a pessoa entrasse no Windows agora.
fn current_env() -> Vec<(String, String)> {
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

pub fn open_now(target: &str, show: SHOW_WINDOW_CMD) -> bool {
    renew_env();
    unsafe {
        if target.starts_with(APPS_FOLDER) {
            // Alguns identificadores são caminhos ou endereços: abrir pelo item em si evita que o texto seja mal lido
            if let Ok(id) = item(target).and_then(|i| SHGetIDListFromObject(&i)) {
                let mut x = SHELLEXECUTEINFOW {
                    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_IDLIST | SEE_MASK_NOASYNC,
                    lpIDList: id as _,
                    nShow: show.0,
                    ..Default::default()
                };
                let ok = ShellExecuteExW(&mut x).is_ok();
                CoTaskMemFree(Some(id as _));
                return ok;
            }
        }
        ShellExecuteW(None, None, &HSTRING::from(target), None, None, show).0 as isize > 32
    }
}

pub fn focus(hwnd: HWND) {
    if crate::surface::staged() {
        return; // teste sem tela: não mexe em nada da pessoa
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Traz uma janela para a vista sem tomar o foco de quem está arrastando algo.
pub fn reveal(hwnd: HWND) {
    if crate::surface::staged() {
        return; // teste sem tela: não mexe em nada da pessoa
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
        // Passar por cima de tudo e voltar ao normal a deixa na frente das outras
        for z in [HWND_TOPMOST, HWND_NOTOPMOST] {
            let _ = SetWindowPos(hwnd, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
}

/// O que está fixado na barra do Windows, na mesma ordem, para o Dock já começar familiar.
pub fn taskbar_pins() -> Vec<Pin> {
    let root = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
        .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned");
    let inside = |d: std::path::PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path());
    // Alguns atalhos ficam cada um numa pasta própria, junto com outros que já foram desafixados
    let links = inside(root.join("TaskBar")).chain(inside(root.join("ImplicitAppShortcuts")).flat_map(inside));
    let list = crate::sys::taskbar_list();
    let mut found: Vec<(usize, Pin)> = links
        .filter_map(|l| {
            let at = if list.is_empty() { 0 } else { position(&list, &l.file_name()?.to_string_lossy())? };
            Some((at, resolve(&l)?))
        })
        .collect();
    found.sort_by_key(|f| f.0);
    let mut pins: Vec<Pin> = vec![];
    for (_, p) in found {
        if !pins.iter().any(|q| q.id == p.id) {
            pins.push(p);
        }
    }
    pins
}

/// Onde um nome aparece nos dados que o Windows guarda (texto de 16 bits no meio de outros bytes).
fn position(data: &[u8], name: &str) -> Option<usize> {
    let n: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    data.windows(n.len()).position(|w| w == n)
}

/// Para onde um atalho aponta: programa e argumentos.
fn follow(lnk: &str) -> Option<(String, String)> {
    let (mut path, mut args) = ([0u16; 1024], [0u16; 1024]);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(lnk), STGM_READ).ok()?;
        let _ = link.GetPath(&mut path, std::ptr::null_mut(), 0);
        let _ = link.GetArguments(&mut args);
    }
    let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]);
    Some((text(&path), text(&args)))
}

fn resolve(lnk: &std::path::Path) -> Option<Pin> {
    if !lnk.extension()?.eq_ignore_ascii_case("lnk") {
        return None;
    }
    let launch = lnk.to_string_lossy().into_owned();
    let (path, args) = follow(&launch)?;
    if path.is_empty() {
        let stem = lnk.file_stem()?.to_string_lossy().to_lowercase();
        let explorer = format!(r"{}\explorer.exe", std::env::var("WINDIR").ok()?);
        return ["file explorer", "explorador de arquivos"].contains(&&*stem).then(|| Pin::new(normal(&explorer), explorer));
    }
    Some(Pin::new(target_id(&path, &args), launch))
}

/// Ícone do Dock para um programa, pasta, arquivo ou atalho escolhido pela pessoa.
pub fn pin_from(path: &str) -> Pin {
    if path.to_lowercase().ends_with(".lnk") {
        if let Some((target, args)) = follow(path).filter(|f| !f.0.is_empty()) {
            // O atalho pode ser apagado depois: sem argumentos, vale mais guardar o destino
            let launch = if args.trim().is_empty() { target.clone() } else { path.to_string() };
            return Pin::new(target_id(&target, &args), launch);
        }
    }
    Pin::new(alias(normal(path)), path)
}

/// Ícone do Dock para um programa do menu Iniciar.
pub fn pin_of_app(target: &str) -> Pin {
    let read = |key| item(target).and_then(|i| unsafe { i.GetString(key) }).map(take).unwrap_or_default();
    let exe = read(&PKEY_Link_TargetParsingPath);
    // As janelas dos programas comuns se identificam pelo executável, não pelo nome no menu
    let id = if exe.to_lowercase().ends_with(".exe") { target_id(&exe, &read(&PKEY_Link_Arguments)) } else { target.to_lowercase() };
    Pin::new(id, target)
}

/// O que a pessoa vai escolher na janela de arquivos do Windows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    File,
    Folder,
    Image,
}

/// Abre a janela de arquivos do Windows em outra linha, para o Dock não congelar enquanto a pessoa escolhe.
pub fn pick(what: Pick) -> Receiver<Option<String>> {
    let (tx, rx) = channel();
    if crate::surface::staged() {
        return rx; // teste sem tela: não mexe em nada da pessoa
    }
    let main = unsafe { GetCurrentThreadId() };
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    std::thread::spawn(move || {
        let _ = tx.send(with_com(|| choose(what)));
        wake(main);
    });
    rx
}

fn choose(what: Pick) -> Option<String> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let (title, more) = match what {
            Pick::File => (w!("Escolha um programa ou arquivo para o Dock"), FOS_NODEREFERENCELINKS),
            Pick::Folder => (w!("Escolha uma pasta para o Dock"), FOS_PICKFOLDERS),
            Pick::Image => (w!("Escolha a imagem do ícone"), FOS_FILEMUSTEXIST),
        };
        d.SetTitle(title).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | more).ok()?;
        if what == Pick::Image {
            let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Imagens e ícones"), pszSpec: w!("*.png;*.jpg;*.jpeg;*.ico;*.bmp;*.webp;*.exe") }]);
        }
        d.Show(None).ok()?;
        Some(take(d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?))
    }
}

/// Discord e parecidos abrem por um `Update.exe --processStart Programa.exe`.
fn target_id(path: &str, args: &str) -> String {
    let id = normal(path);
    if let (Some(dir), Some(rest)) = (id.strip_suffix("update.exe"), args.split("--processStart").nth(1)) {
        if let Some(exe) = rest.split_whitespace().next() {
            return format!("{dir}{}", exe.trim_matches('"').to_lowercase());
        }
    }
    alias(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quem_abre_recebe_o_path_de_agora() {
        unsafe {
            std::env::set_var("Path", r"C:\antigo");
            std::env::set_var("PRISM_SO_DAQUI", "1");
        }
        renew_env();
        let path = std::env::var("Path").unwrap().to_lowercase();
        assert!(path.contains(r"\system32") && !path.contains(r"c:\antigo"), "{path}");
        assert_eq!(std::env::var("PRISM_SO_DAQUI").as_deref(), Ok("1"), "as que só este processo tem ficam");
    }

    /// Pasta só deste teste, apagada no fim.
    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("prism-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn file(&self, name: &str, from: &str) -> String {
            let to = self.0.join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(format!(r"C:\Windows\System32\{from}"), &to).unwrap();
            to.to_string_lossy().into_owned()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn programa_que_sai_do_pc_e_percebido() {
        let t = Temp::new("some");
        let p = t.file("a.exe", "charmap.exe");
        let see = |p: &str| with_com(|| state_of(&normal(p), p));
        let State::There(first) = see(&p) else { panic!("{:?}", see(&p)) };
        assert_eq!(see(&p), State::There(first.clone()), "parado, não muda");
        t.file("a.exe", "calc.exe");
        assert!(matches!(see(&p), State::There(s) if s != first), "versão nova");
        std::fs::remove_file(&p).unwrap();
        assert_eq!(see(&p), State::Missing);
        // Atalho apagado com o programa no lugar
        let p = t.file("b.exe", "charmap.exe");
        assert_eq!(with_com(|| state_of(&normal(&p), &format!("{p}.lnk"))), State::Moved(normal(&p)));
        // Disco desligado, rede e endereços: não dá para dizer que sumiu
        let free = (b'D'..=b'Z').map(|c| format!("{}:\\", c as char)).find(|d| !std::path::Path::new(d).exists()).unwrap();
        for p in [&*format!("{free}x.exe"), r"\\pc\x.exe", "https://x.com/a", "shell:RecycleBinFolder\\x"] {
            assert!(!matches!(see(p), State::Missing | State::Moved(_)), "{p}");
        }
        assert_eq!(see(r"shell:AppsFolder\Nao.Existe_123!App"), State::Missing);
        assert!(matches!(see(r"C:\Windows\Fonts"), State::There(_)));
    }

    #[test]
    fn versao_em_outra_pasta_e_seguida() {
        let t = Temp::new("versao");
        let old = t.file(r"app-1.9.0\a.exe", "charmap.exe");
        assert!(matches!(state_of("", &old), State::There(_)));
        let new = t.file(r"app-1.10.0\a.exe", "charmap.exe");
        std::fs::create_dir_all(t.0.join("app-2.0.0")).unwrap(); // ainda sendo copiada
        assert_eq!(state_of("", &old), State::Moved(new.clone()), "com a velha ainda no disco");
        std::fs::remove_dir_all(t.0.join("app-1.9.0")).unwrap();
        assert_eq!(state_of("", &old), State::Moved(new.clone()));
        assert!(matches!(state_of("", &new), State::There(_)));
    }

    #[test]
    fn icone_de_um_programa_trocado_e_o_novo() {
        let t = Temp::new("icone");
        let p = t.file("a.exe", "charmap.exe");
        let see = || with_com(|| icon_px(&p, 48)).unwrap();
        let first = see();
        t.file("a.exe", "mspaint.exe");
        assert!(see() != first);
    }

    #[test]
    fn central_fixado_e_o_desta_copia() {
        let new = r"C:\P\PrismCentral.exe";
        let named = Pin { name: "Meu".into(), ..Pin::new(r"c:\velho\prismcentral.exe", r"C:\x.lnk") };
        let mut p = vec![Pin::new("a", "a"), named, Pin::new("b", "b")];
        own_central(&mut p, new);
        assert_eq!((p.len(), &*p[1].id, &*p[1].launch, &*p[1].name), (3, r"c:\p\prismcentral.exe", new, "Meu"));
        p.push(Pin::new(r"c:\velho\prismcentral.exe", ""));
        own_central(&mut p, new);
        assert_eq!(p.len(), 3, "não fica repetido");
        let mut none = vec![Pin::new("a", "a")];
        own_central(&mut none, new);
        assert_eq!(none.len(), 1, "quem não o fixou continua sem ele");
    }

    #[test]
    fn versao_nao_muda_o_programa() {
        assert_eq!(normal(r"C:\X\Discord\app-1.0.9\Discord.exe"), r"c:\x\discord\discord.exe");
        assert_eq!(normal(r"C:\X\app-store\a.exe"), r"c:\x\app-store\a.exe");
        assert_eq!(target_id(r"C:\X\Discord\Update.exe", "--processStart Discord.exe"), normal(r"C:\X\Discord\app-2.0\Discord.exe"));
    }

    #[test]
    fn regra_da_barra_do_windows() {
        let none = WINDOW_EX_STYLE(0);
        assert!(wanted(none, false));
        assert!(wanted(WS_EX_TOOLWINDOW | WS_EX_APPWINDOW, false), "Batman: Arkham City");
        assert!(wanted(WS_EX_APPWINDOW, true));
        assert!(!wanted(WS_EX_TOOLWINDOW, false));
        assert!(!wanted(WS_EX_NOACTIVATE, false));
        assert!(!wanted(none, true), "caixa de diálogo de outro programa");
    }

    #[test]
    fn janela_do_steam_e_do_steam() {
        assert_eq!(alias(r"c:\steam\bin\cef\x64\steamwebhelper.exe".into()), r"c:\steam\steam.exe");
        assert_eq!(target_id(r"C:\B\blender-launcher.exe", ""), r"c:\b\blender.exe");
        assert_eq!(alias(r"c:\git\bin\bash.exe".into()), r"c:\git\bin\bash.exe");
        assert_eq!(position(b"\x01S\0t\0e\0", "Ste"), Some(1));
    }

    #[test]
    fn imagem_da_pessoa_vira_icone() {
        // PNG de 2 x 1 pontos, vermelho e azul, feito com o próprio Windows
        let dir = std::env::temp_dir().join(format!("prism-teste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.bmp");
        let mut b = b"BM".to_vec();
        b.extend(62u32.to_le_bytes());
        b.extend([0; 4]);
        for v in [54u32, 40, 2, 1, 1 | 32 << 16, 0, 8, 0, 0, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        b.extend([0, 0, 255, 255, 255, 0, 0, 255]);
        std::fs::write(&file, b).unwrap();
        let px = with_com(|| image_px(&file.to_string_lossy(), 32)).expect("não leu a imagem");
        let at = |x: usize, y: usize| px[y * 32 + x];
        assert_eq!(at(16, 2), 0, "a sobra em cima fica transparente");
        assert!(at(4, 16) >> 16 & 255 > 150 && at(28, 16) & 255 > 150, "{:x} {:x}", at(4, 16), at(28, 16));
        assert!(with_com(|| image_px("C:/nao/existe.png", 32)).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn moldura_de_icone_pequeno_e_percebida() {
        let n = 96usize;
        // Linha apagada em volta e um desenho pequeno no meio
        let mut px = vec![0u32; n * n];
        for i in 0..n {
            for k in [i, (n - 1) * n + i, i * n, i * n + n - 1] {
                px[k] = 0x20202020;
            }
        }
        for y in 36..60 {
            for x in 36..60 {
                px[y * n + x] = 0xffcc2233;
            }
        }
        assert!(framed(&px, 96));
        // Sem a linha, ou com um desenho que ocupa tudo, não é moldura
        let bare: Vec<u32> = px.iter().map(|p| if p >> 24 == 0x20 { 0 } else { *p }).collect();
        assert!(!framed(&bare, 96));
        assert!(!framed(&vec![0xff336699; n * n], 96));
        let big = stretch(&vec![0xff336699; 48 * 48], 48, 96);
        assert_eq!(big[48 * 96 + 48], 0xff336699);
    }

    #[test]
    fn foto_quadrada_ganha_cantos() {
        let mut px = vec![0xff8899aa; 40 * 40];
        soften(&mut px, 40);
        assert_eq!((px[0], px[20 * 40 + 20]), (0, 0xff8899aa));
        // Com transparência nos cantos já é um desenho recortado: não mexe
        let mut px = vec![0xff8899aa; 40 * 40];
        px[0] = 0;
        soften(&mut px, 40);
        assert_eq!(px[39], 0xff8899aa);
    }

    #[test]
    fn fixar_arquivos_e_pastas() {
        let p = with_com(|| pin_from(r"C:\Windows\explorer.exe"));
        assert_eq!((p.id.as_str(), p.launch.as_str()), (r"c:\windows\explorer.exe", r"C:\Windows\explorer.exe"));
        let p = with_com(|| pin_from(r"C:\Windows\Fonts"));
        assert_eq!(p.launch, r"C:\Windows\Fonts");
        assert!(!p.is_line());
    }

    #[test]
    fn alfa_consertado() {
        let mut a = [0x00112233, 0x00445566];
        fix_alpha(&mut a);
        assert_eq!(a[0], 0xff112233);
        let mut b = [0x80ffffff, 0xff000000];
        fix_alpha(&mut b);
        assert_eq!(b[0], 0x80808080);
    }
}
