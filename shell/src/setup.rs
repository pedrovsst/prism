//! Instalar, atualizar e remover o Prism. Só mexe em coisas da própria pessoa: nada pede administrador, e o que é
//! apagado vai para a Lixeira.
use crate::{apps, config::write, tiles};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::Compression::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, w};

/// Os programas do Prism, como se chamam no disco.
pub const FILES: [&str; 3] = ["PrismCentral.exe", "PrismShell.exe", "Prism.exe"];
/// Nome do próprio instalador na pasta instalada, para remover depois
pub const SELF: &str = "Instalar-Prism.exe";

/// Onde cada coisa fica. Os testes usam uma pasta e uma chave só deles.
#[derive(Clone, Debug)]
pub struct Roots {
    /// Pasta dos programas
    pub dest: PathBuf,
    /// Pasta da pessoa, com `.prism` e `.island` dentro
    pub home: PathBuf,
    /// Menu Iniciar da pessoa
    pub menu: PathBuf,
    /// Começo das chaves do registro
    pub reg: String,
    /// Programas de verdade: fecha e abre. Desligado nos testes
    pub live: bool,
}

impl Roots {
    pub fn real() -> Self {
        let var = |k: &str| PathBuf::from(std::env::var_os(k).unwrap_or_default());
        Roots {
            dest: var("LOCALAPPDATA").join("Programs").join("Prism"),
            home: var("USERPROFILE"),
            menu: var("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs"),
            reg: r"Software\Microsoft\Windows\CurrentVersion".into(),
            live: true,
        }
    }

    fn run(&self) -> String {
        format!(r"{}\Run", self.reg)
    }

    fn uninstall(&self) -> String {
        format!(r"{}\Uninstall\Prism", self.reg)
    }

    /// A setinha é uma opção do Windows inteiro: só conta na instalação de verdade, nunca num ensaio
    fn arrow_hidden(&self) -> bool {
        self.live && self.home == Roots::real().home && !tiles::arrows()
    }

    fn link(&self) -> PathBuf {
        self.menu.join("Prism.lnk")
    }
}

/// O que a pessoa escolheu.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Plan {
    /// Põe ou troca os programas e mantém as configurações
    Update,
    /// Apaga a versão antiga com as configurações e instala limpo
    Fresh,
    /// Tira o Prism; `true` leva as configurações junto
    Remove(bool),
}

/// O que já existe no PC.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Found {
    /// Pastas com programas do Prism
    pub dirs: Vec<PathBuf>,
    pub version: Option<String>,
    pub settings: bool,
    /// Abre com o Windows
    pub auto: bool,
}

impl Found {
    pub fn any(&self) -> bool {
        !self.dirs.is_empty()
    }
}

fn get(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut b = [0u16; 1024];
    let mut n = size_of_val(&b) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()? };
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}

fn set(key: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2).ok() }
}

fn set_number(key: &str, name: &str, v: u32) -> windows::core::Result<()> {
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_DWORD.0, Some(&v as *const _ as _), 4).ok() }
}

fn unset(key: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name));
    }
}

/// O programa de uma linha de comando, com ou sem aspas.
fn program(cmd: &str) -> Option<PathBuf> {
    let cmd = cmd.trim();
    let p = match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => &cmd[..cmd.to_lowercase().find(".exe")? + 4],
    };
    Some(p.into())
}

/// Procura o Prism pelas marcas que ele deixa: a instalação, o início automático e as fichas do Prism Central.
pub fn look(r: &Roots) -> Found {
    let run = [get(&r.run(), "Prism"), get(&r.run(), "Prism Central")];
    let cards = std::fs::read_dir(r.home.join(r".prism\extensoes")).into_iter().flatten().flatten();
    let cards = cards.filter_map(|f| std::fs::read_to_string(f.path()).ok()?.lines().find_map(|l| l.strip_prefix("programa=").map(String::from)));
    let programs = run.iter().flatten().cloned().chain(cards).filter_map(|c| program(&c));
    let ours = |p: &Path| p.file_name().is_some_and(|n| FILES.iter().any(|f| n.eq_ignore_ascii_case(f)));
    let mut dirs = vec![];
    let known = programs.filter(|p| ours(p)).filter_map(|p| p.parent().map(Path::to_path_buf));
    for d in [r.dest.clone()].into_iter().chain(known) {
        let same = |o: &PathBuf| o.to_string_lossy().eq_ignore_ascii_case(&d.to_string_lossy());
        if FILES.iter().any(|f| d.join(f).exists()) && !dirs.iter().any(same) {
            dirs.push(d);
        }
    }
    Found {
        dirs,
        version: get(&r.uninstall(), "DisplayVersion"),
        settings: [".prism", ".island"].iter().any(|d| r.home.join(d).exists()),
        auto: run.iter().any(|c| c.is_some()),
    }
}

/// Uma pasta de compilação do Rust é de quem mexe no código: os programas dela ficam onde estão.
fn workshop(dir: &Path) -> bool {
    dir.ancestors().nth(2).is_some_and(|p| p.join("Cargo.toml").exists())
}

/// Manda para a Lixeira, sem perguntas. Nos testes apaga direto, para não encher a da pessoa.
fn bin(r: &Roots, paths: &[PathBuf]) -> windows::core::Result<()> {
    let all: Vec<&PathBuf> = paths.iter().filter(|p| p.exists()).collect();
    if !r.live {
        for p in all {
            let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        }
        return Ok(());
    }
    if all.is_empty() {
        return Ok(());
    }
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOFX_EARLYFAILURE)?;
        for p in all {
            let it: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None)?;
            op.DeleteItem(&it, None)?;
        }
        op.PerformOperations()?;
        if op.GetAnyOperationsAborted()?.as_bool() { Err(E_ABORT.into()) } else { Ok(()) }
    }
}

/// Janelas dos programas do Prism que estão nestas pastas.
fn windows_in(dirs: &[PathBuf]) -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    let main = |h: &HWND| ["Prism", "Prism Shell", "Prism Central"].contains(&&*apps::title_of(*h));
    let ours = |h: &HWND| {
        let Some(p) = apps::path_of(apps::pid_of(*h)).map(|p| p.to_lowercase()) else { return false };
        FILES.iter().any(|f| dirs.iter().any(|d| p == d.join(f).to_string_lossy().to_lowercase()))
    };
    all.into_iter().filter(|h| main(h) && ours(h)).collect()
}

/// Pede para o Prism fechar, do jeito normal, e espera. O Dock precisa disso para devolver a barra do Windows.
fn close(dirs: &[PathBuf]) -> Result<(), String> {
    let since = Instant::now();
    loop {
        let open = windows_in(dirs);
        if open.is_empty() {
            // A janela some um pouco antes de o arquivo ser solto
            std::thread::sleep(Duration::from_millis(400));
            return Ok(());
        }
        if since.elapsed() > Duration::from_secs(15) {
            return Err("O Prism não fechou. Saia dele e tente de novo.".into());
        }
        for h in open {
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

/// Grava ao lado e troca. Um arquivo que ainda esteja preso sai do lugar em vez de travar a instalação.
fn place(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let new = path.with_extension("novo");
    std::fs::write(&new, data)?;
    if path.exists() && std::fs::remove_file(path).is_err() {
        let old = path.with_extension(format!("velho{}", std::process::id()));
        std::fs::rename(path, &old)?;
    }
    std::fs::rename(new, path)
}

fn shortcut(at: &Path, to: &Path) -> windows::core::Result<()> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(to.as_os_str()))?;
        l.SetWorkingDirectory(&HSTRING::from(to.parent().unwrap_or(Path::new("")).as_os_str()))?;
        l.SetDescription(w!("Ilha, Dock e menu Iniciar de vidro"))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
    }
}

/// Faz o que a pessoa escolheu. `tell` recebe cada passo, para mostrar na tela.
pub fn run(r: &Roots, plan: Plan, auto: bool, files: &[(String, Vec<u8>)], tell: &dyn Fn(&str)) -> Result<(), String> {
    let found = look(r);
    let err = |what: &str| {
        let what = what.to_string();
        move |e: windows::core::Error| format!("{what}: {}", e.message())
    };
    if r.live && found.any() {
        tell("Fechando o Prism que está aberto…");
        close(&found.dirs)?;
    }
    let settings = [r.home.join(".prism"), r.home.join(".island")];
    if plan == Plan::Remove(true) || plan == Plan::Remove(false) {
        return remove(r, &found, plan == Plan::Remove(true), &settings, tell);
    }
    if plan == Plan::Fresh {
        tell("Mandando as configurações antigas para a Lixeira…");
        bin(r, &settings).map_err(err("Não consegui apagar as configurações"))?;
        keep_arrow(r);
    }
    tell("Copiando os programas…");
    std::fs::create_dir_all(&r.dest).map_err(|e| format!("Não consegui criar a pasta: {e}"))?;
    for (name, data) in files {
        place(&r.dest.join(name), data).map_err(|e| format!("Não consegui gravar {name}: {e}"))?;
    }
    if r.live {
        if let Ok(me) = std::env::current_exe().and_then(std::fs::read) {
            let _ = place(&r.dest.join(SELF), &me);
        }
    }
    // Só agora, com o novo no lugar, o antigo de outra pasta sai
    let old: Vec<PathBuf> = found.dirs.iter().filter(|d| **d != r.dest && !workshop(d)).flat_map(|d| FILES.iter().map(|f| d.join(f))).collect();
    if old.iter().any(|p| p.exists()) {
        tell("Tirando a versão antiga…");
        bin(r, &old).map_err(err("O novo foi instalado, mas não consegui apagar o antigo"))?;
    }
    tell("Criando o atalho…");
    let central = r.dest.join(FILES[0]);
    let _ = std::fs::create_dir_all(&r.menu);
    shortcut(&r.link(), &central).map_err(err("Não consegui criar o atalho"))?;
    // A ilha tinha o próprio início automático; agora quem abre tudo é o Prism Central
    unset(&r.run(), "Prism");
    if auto {
        set(&r.run(), "Prism Central", &format!("\"{}\" --iniciar", central.display())).map_err(err("Não consegui ligar o início automático"))?;
    } else {
        unset(&r.run(), "Prism Central");
    }
    let key = r.uninstall();
    let exe = r.dest.join(SELF);
    let texts = [
        ("DisplayName", "Prism".to_string()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        ("Publisher", "pedrovsst".into()),
        ("DisplayIcon", central.display().to_string()),
        ("InstallLocation", r.dest.display().to_string()),
        ("UninstallString", format!("\"{}\" --remover", exe.display())),
        ("URLInfoAbout", "https://github.com/pedrovsst/prism".into()),
    ];
    for (n, v) in &texts {
        set(&key, n, v).map_err(err("Não consegui registrar o programa"))?;
    }
    let size: usize = files.iter().map(|f| f.1.len()).sum();
    for (n, v) in [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", (size / 1024) as u32)] {
        let _ = set_number(&key, n, v);
    }
    // Quem só tinha a ilha continua com ela ligada no Prism Central
    let list = r.home.join(r".prism\central.txt");
    if plan == Plan::Update && found.any() && !list.exists() {
        write(&list, "ligada=ilha\n");
    }
    Ok(())
}

/// Com a setinha dos atalhos escondida, o Windows usa uma imagem da pasta de configurações: sem ela, todo atalho
/// ganharia um quadrado preto.
fn keep_arrow(r: &Roots) {
    if r.arrow_hidden() {
        tiles::blank();
    }
}

fn remove(r: &Roots, found: &Found, all: bool, settings: &[PathBuf], tell: &dyn Fn(&str)) -> Result<(), String> {
    let shell = r.dest.join("PrismShell.exe");
    if r.arrow_hidden() && shell.exists() {
        tell("Devolvendo a setinha dos atalhos…");
        apps::admin(&shell, "--setinha sim");
    }
    tell("Apagando os programas…");
    let mut old: Vec<PathBuf> = found.dirs.iter().filter(|d| !workshop(d)).flat_map(|d| FILES.iter().map(|f| d.join(f))).collect();
    old.push(r.link());
    if all {
        old.extend(settings.iter().cloned());
    }
    bin(r, &old).map_err(|e| format!("Não consegui apagar tudo: {}", e.message()))?;
    keep_arrow(r);
    unset(&r.run(), "Prism");
    unset(&r.run(), "Prism Central");
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(r.uninstall()));
    }
    // O próprio instalador está aberto: sai da pasta agora, e o Windows o apaga quando puder
    let me = r.dest.join(SELF);
    if me.exists() && std::fs::remove_file(&me).is_err() {
        let away = std::env::temp_dir().join(format!("Prism-removido-{}.exe", std::process::id()));
        if std::fs::rename(&me, &away).is_ok() {
            unsafe {
                let _ = MoveFileExW(&HSTRING::from(away.as_os_str()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
            }
        }
    }
    // Só se ficou vazia: algo que a pessoa tenha posto ali continua
    let _ = std::fs::remove_dir(&r.dest);
    Ok(())
}

// ---------- o pacote dentro do instalador ----------

const MARK: &[u8; 8] = b"PRISMPAC";

/// Junta os programas num bloco só: nome, tamanho e conteúdo de cada um, comprimidos.
pub fn pack(files: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut raw = vec![];
    for (n, d) in files {
        raw.extend((n.len() as u32).to_le_bytes());
        raw.extend(n.as_bytes());
        raw.extend((d.len() as u32).to_le_bytes());
        raw.extend(d);
    }
    unsafe {
        let mut h = COMPRESSOR_HANDLE::default();
        CreateCompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h).ok()?;
        let mut need = 0;
        let _ = Compress(h, Some(raw.as_ptr() as _), raw.len(), None, 0, &mut need);
        let mut out = vec![0u8; need];
        let done = Compress(h, Some(raw.as_ptr() as _), raw.len(), Some(out.as_mut_ptr() as _), out.len(), &mut need);
        let _ = CloseCompressor(h);
        done.ok()?;
        out.truncate(need);
        Some(out)
    }
}

pub fn unpack(data: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let raw = unsafe {
        let mut h = DECOMPRESSOR_HANDLE::default();
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h).ok()?;
        let mut need = 0;
        let _ = Decompress(h, Some(data.as_ptr() as _), data.len(), None, 0, Some(&mut need));
        let mut out = vec![0u8; need];
        let done = Decompress(h, Some(data.as_ptr() as _), data.len(), Some(out.as_mut_ptr() as _), out.len(), Some(&mut need));
        let _ = CloseDecompressor(h);
        done.ok()?;
        out.truncate(need);
        out
    };
    let (mut v, mut at) = (vec![], 0);
    let mut part = || -> Option<Vec<u8>> {
        let n = u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?) as usize;
        let d = raw.get(at + 4..at + 4 + n)?.to_vec();
        at += 4 + n;
        Some(d)
    };
    while let Some(name) = part() {
        v.push((String::from_utf8(name).ok()?, part()?));
    }
    (!v.is_empty()).then_some(v)
}

/// O instalador com o pacote no fim: conteúdo, tamanho e marca.
pub fn glue(exe: &[u8], pack: &[u8]) -> Vec<u8> {
    [exe, pack, &(pack.len() as u64).to_le_bytes(), MARK].concat()
}

pub fn inside(exe: &[u8]) -> Option<&[u8]> {
    let body = exe.strip_suffix(MARK)?;
    let (body, n) = body.split_at_checked(body.len().checked_sub(8)?)?;
    let n = u64::from_le_bytes(n.try_into().ok()?) as usize;
    body.get(body.len().checked_sub(n)?..)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lab(Roots);

    impl Lab {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("prism-instala-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let r = Roots { dest: root.join(r"Programs\Prism"), home: root.join("casa"), menu: root.join("menu"), reg: format!(r"Software\PrismTeste\{name}"), live: false };
            std::fs::create_dir_all(&r.home).unwrap();
            Lab(r)
        }

        fn file(&self, p: &str, s: &str) -> PathBuf {
            let p = self.0.home.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, s).unwrap();
            p
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0.reg));
            }
            let _ = std::fs::remove_dir_all(self.0.home.parent().unwrap());
        }
    }

    fn files(v: &str) -> Vec<(String, Vec<u8>)> {
        FILES.map(|f| (f.to_string(), format!("{f} {v}").into_bytes())).to_vec()
    }

    fn go(l: &Lab, p: Plan, auto: bool, v: &str) {
        apps::with_com(|| run(&l.0, p, auto, &files(v), &|_| {}).unwrap());
    }

    fn read(p: PathBuf) -> String {
        std::fs::read_to_string(p).unwrap_or_default()
    }

    #[test]
    fn instala_num_pc_limpo() {
        let l = Lab::new("limpo");
        assert_eq!(look(&l.0), Found::default());
        go(&l, Plan::Update, false, "1");
        let f = look(&l.0);
        assert!(f.any() && !f.auto && f.version.as_deref() == Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(read(l.0.dest.join("Prism.exe")), "Prism.exe 1");
        assert!(l.0.link().exists() && !l.0.home.join(".prism").exists());
    }

    #[test]
    fn atualiza_tira_o_antigo_e_mantem_as_configuracoes() {
        let l = Lab::new("atualiza");
        let old = l.file(r"Downloads\Prism.exe", "Prism.exe 0");
        let mine = l.file(r"Downloads\foto.jpg", "minha");
        l.file(r".island\config.json", "meu tema");
        set(&l.0.run(), "Prism", &format!("\"{}\"", old.display())).unwrap();
        let f = look(&l.0);
        assert!(f.any() && f.auto && f.settings && f.version.is_none());
        go(&l, Plan::Update, true, "2");
        assert!(!old.exists() && mine.exists(), "só o Prism antigo sai");
        assert_eq!((read(l.0.home.join(r".island\config.json")), read(l.0.home.join(r".prism\central.txt"))), ("meu tema".into(), "ligada=ilha\n".into()));
        let run = get(&l.0.run(), "Prism Central").unwrap();
        assert!(get(&l.0.run(), "Prism").is_none() && program(&run) == Some(l.0.dest.join(FILES[0])) && run.ends_with("--iniciar"));
        // De novo por cima, com a versão seguinte
        go(&l, Plan::Update, false, "3");
        assert_eq!((read(l.0.dest.join("PrismShell.exe")), look(&l.0).dirs.len()), ("PrismShell.exe 3".into(), 1));
        assert!(get(&l.0.run(), "Prism Central").is_none());
    }

    #[test]
    fn do_zero_apaga_as_configuracoes() {
        let l = Lab::new("zero");
        go(&l, Plan::Update, true, "1");
        l.file(r".prism\shell.txt", "tema=3");
        l.file(r".island\notas.json", "x");
        let other = l.file(r"Documentos\nota.txt", "fica");
        go(&l, Plan::Fresh, true, "2");
        assert!(!l.0.home.join(".prism").exists() && !l.0.home.join(".island").exists() && other.exists());
        assert_eq!(read(l.0.dest.join("Prism.exe")), "Prism.exe 2");
    }

    #[test]
    fn remove_com_e_sem_as_configuracoes() {
        for all in [false, true] {
            let l = Lab::new(if all { "tudo" } else { "programas" });
            go(&l, Plan::Update, true, "1");
            l.file(r".prism\shell.txt", "tema=3");
            std::fs::write(l.0.dest.join("coisa minha.txt"), "x").unwrap();
            go(&l, Plan::Remove(all), false, "");
            assert_eq!(l.0.home.join(".prism").exists(), !all);
            assert!(!look(&l.0).any() && !l.0.link().exists() && get(&l.0.uninstall(), "DisplayName").is_none() && get(&l.0.run(), "Prism Central").is_none());
            // O que não é do Prism fica
            assert!(l.0.dest.join("coisa minha.txt").exists() && !l.0.dest.join("Prism.exe").exists());
        }
    }

    #[test]
    fn nao_apaga_a_pasta_de_quem_programa() {
        let l = Lab::new("oficina");
        l.file(r"codigo\Cargo.toml", "");
        let exe = l.file(r"codigo\target\release\Prism.exe", "compilado");
        set(&l.0.run(), "Prism", &format!("\"{}\"", exe.display())).unwrap();
        go(&l, Plan::Fresh, true, "1");
        go(&l, Plan::Remove(true), true, "");
        assert!(exe.exists());
    }

    #[test]
    fn pacote_vai_e_volta() {
        let f = files("com bastante texto repetido repetido repetido");
        let p = pack(&f).unwrap();
        let exe = glue(b"MZ programa", &p);
        assert_eq!(unpack(inside(&exe).unwrap()).unwrap(), f);
        assert!(inside(b"MZ sem nada").is_none() && inside(MARK).is_none() && unpack(b"lixo").is_none());
    }

    #[test]
    fn le_a_linha_de_comando() {
        for (c, p) in [(r#""C:\A b\Prism.exe" --iniciar"#, r"C:\A b\Prism.exe"), (r"C:\x\Prism.exe -y", r"C:\x\Prism.exe"), (r"D:\Y z\PRISM.EXE", r"D:\Y z\PRISM.EXE")] {
            assert_eq!(program(c), Some(p.into()));
        }
        assert_eq!(program("nada"), None);
    }
}
