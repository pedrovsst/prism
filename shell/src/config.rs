//! Configurações do Dock e dos menus, num arquivo de texto simples: `~/.prism/shell.txt`, uma `chave=valor` por linha.
use crate::glass::{STYLES, Style};
use crate::motion::Feel;
use std::path::PathBuf;

/// Começo do identificador das divisórias, que não são programas.
pub const LINE: &str = "divisoria:";

/// Ícone fixado: `id` é o que identifica as janelas dele, `launch` é o que se abre.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Pin {
    pub id: String,
    pub launch: String,
    /// Nome e imagem escolhidos pela pessoa; vazios usam os do programa
    pub name: String,
    pub icon: String,
}

impl Pin {
    pub fn new(id: impl Into<String>, launch: impl Into<String>) -> Self {
        Pin { id: id.into(), launch: launch.into(), ..Default::default() }
    }

    pub fn is_line(&self) -> bool {
        self.id.starts_with(LINE)
    }

    fn parse(v: &str) -> Option<Self> {
        let mut p = v.splitn(4, '|').map(String::from);
        let (id, launch) = (p.next()?, p.next()?);
        Some(Pin { id, launch, name: p.next().unwrap_or_default(), icon: p.next().unwrap_or_default() })
    }

    fn text(&self) -> String {
        // A barra separa os campos: não pode aparecer num nome
        let clean = |s: &str| s.replace(['|', '\n', '\r'], " ");
        let mut t = format!("{}|{}", self.id, self.launch);
        if !self.name.is_empty() || !self.icon.is_empty() {
            t += &format!("|{}|{}", clean(&self.name), self.icon);
        }
        t
    }
}

/// O que acontece com o ícone embaixo do ponteiro.
pub const HOVER: [&str; 5] = ["Onda", "Crescer", "Subir", "Brilho", "Nenhum"];
/// O que o ícone faz enquanto o programa abre.
pub const LAUNCH: [&str; 5] = ["Pulo", "Elástico", "Girar", "Pulsar", "Nenhum"];
/// Como os menus entram em cena.
pub const ENTRY: [&str; 4] = ["Subir", "Crescer", "Esmaecer", "Nenhuma"];
pub const MARKS: [&str; 4] = ["Traço", "Ponto", "Brilho", "Nenhum"];
pub const SPEED: [&str; 4] = ["Desligada", "Lenta", "Normal", "Rápida"];
pub const PLACE: [&str; 3] = ["Esquerda", "Centro", "Direita"];
pub const FLOW: [&str; 3] = ["Economia", "Normal", "Máxima"];
/// Tamanho dos ícones da área de trabalho e o nome de cada um; 0 deixa como o Windows está
pub const DESK: [(&str, i32); 5] = [("O do Windows", 0), ("Pequeno", 32), ("Médio", 48), ("Grande", 72), ("Enorme", 96)];
pub const MENU: [&str; 3] = ["Compacto", "Médio", "Grande"];

/// Todas as opções numéricas ou de escolha: campo, chave no arquivo, valor inicial, mínimo e máximo.
macro_rules! numbers {
    ($go:ident) => {
        $go! {
            size "tamanho" 48 28 84;
            gap "espaco" 17 0 60;
            margin "distancia" 8 0 40;
            place "lugar" 1 0 2;
            marks "indicador" 0 0 3;
            grow "ampliar" 55 0 120;
            hover "ponteiro" 0 0 4;
            launch "abrir" 0 0 4;
            entry "entrada" 0 0 3;
            speed "velocidade" 2 0 3;
            elastic "elastico" 25 0 100;
            flow "fluidez" 1 0 2;
            round "cantos" 32 0 50;
            menu_size "menu_tamanho" 1 0 2;
            folders "pastas" 2 0 3;
            desk_size "tamanho_mesa" 0 0 4;
        }
    };
}

/// Todas as opções de liga e desliga: campo, chave e valor inicial.
macro_rules! switches {
    ($go:ident) => {
        $go! {
            dock "dock" true;
            bar "barra" false;
            menu "menu" true;
            hide_taskbar "esconder_windows" true;
            corner "canto" true;
            autohide "auto_esconder" false;
            tips "nomes" true;
            start "iniciar" true;
            trash "lixeira" true;
            cascade "cascata" true;
            labels "nomes_mesa" true;
            arrows "setinha" true;
            switch "alt_tab" true;
        }
    };
}

/// Ajustes do vidro. Vêm do tema e podem ser mudados um a um; trocar de tema volta aos dele.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Glass {
    /// Cor própria, no lugar da cor do tema
    pub color: Option<u32>,
    pub cover: i32,
    pub blur: i32,
    pub bend: i32,
    pub chroma: i32,
    pub rim: i32,
}

impl Glass {
    pub fn of(theme: usize) -> Self {
        let s = STYLES[theme].1;
        Glass { color: None, cover: (s.cover * 100.0).round() as i32, blur: 3, bend: (s.bend * 40.0) as i32, chroma: (s.chroma * 100.0).round() as i32, rim: (s.rim * 50.0) as i32 }
    }
}

macro_rules! fields {
    ($($field:ident $key:literal $start:literal $min:literal $max:literal;)*) => {
        #[derive(Clone, PartialEq, Debug)]
        pub struct Numbers { $(pub $field: i32,)* }
        impl Default for Numbers {
            fn default() -> Self { Numbers { $($field: $start,)* } }
        }
        impl Numbers {
            fn read(&mut self, key: &str, v: &str) {
                match key { $($key => if let Ok(n) = v.parse::<i32>() { self.$field = n.clamp($min, $max) },)* _ => {} }
            }
            fn write(&self, s: &mut String) { $(*s += &format!("{}={}\n", $key, self.$field);)* }
        }
    };
}
numbers!(fields);

macro_rules! toggles {
    ($($field:ident $key:literal $start:literal;)*) => {
        #[derive(Clone, PartialEq, Debug)]
        pub struct Switches { $(pub $field: bool,)* }
        impl Default for Switches {
            fn default() -> Self { Switches { $($field: $start,)* } }
        }
        impl Switches {
            fn read(&mut self, key: &str, v: &str) {
                match key { $($key => self.$field = v == "sim",)* _ => {} }
            }
            fn write(&self, s: &mut String) { $(*s += &format!("{}={}\n", $key, if self.$field { "sim" } else { "nao" });)* }
        }
    };
}
switches!(toggles);

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub theme: usize,
    pub glass: Glass,
    /// Cor dos realces: item escolhido, indicador e brilho
    pub accent: u32,
    pub n: Numbers,
    pub on: Switches,
    /// Como a barra do Windows estava antes de ser escondida, para devolver igual
    pub taskbar_before: Option<u32>,
    /// `None` na primeira vez: aí os fixados vêm da barra do Windows
    pub pins: Option<Vec<Pin>>,
}

pub const BLUE: u32 = 0x0a91ff;

impl Default for Config {
    fn default() -> Self {
        Config { theme: 0, glass: Glass::of(0), accent: BLUE, n: Default::default(), on: Default::default(), taskbar_before: None, pins: None }
    }
}

/// "0a91ff" ou "#0a91ff".
pub fn hex(v: &str) -> Option<u32> {
    let v = v.trim().trim_start_matches('#');
    (v.len() == 6).then(|| u32::from_str_radix(v, 16).ok()).flatten()
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut c = Config::default();
        let find = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|l| l.0 == k).map(|l| l.1);
        for line in text.lines() {
            let Some((key, v)) = line.split_once('=') else { continue };
            c.n.read(key, v);
            c.on.read(key, v);
            match key {
                "tema" => c.theme = v.parse().unwrap_or(0).min(STYLES.len() - 1),
                "destaque" => c.accent = hex(v).unwrap_or(BLUE),
                // Estas duas já foram só liga e desliga
                "ampliar" if v == "nao" => c.n.grow = 0,
                "pastas" if v == "nao" => c.n.folders = 0,
                "windows_antes" => c.taskbar_before = v.parse().ok(),
                "fixos" => c.pins = Some(c.pins.unwrap_or_default()),
                "fixo" => c.pins.get_or_insert_default().extend(Pin::parse(v)),
                _ => {}
            }
        }
        // Os ajustes finos valem para o tema em que foram feitos
        c.glass = Glass::of(c.theme);
        if find("vidro_de").and_then(|v| v.parse().ok()) == Some(c.theme) {
            let g = &mut c.glass;
            g.color = find("cor").and_then(hex);
            let read = |k: &str, to: &mut i32, max: i32| {
                if let Some(n) = find(k).and_then(|v| v.parse::<i32>().ok()) {
                    *to = n.clamp(0, max);
                }
            };
            read("cobertura", &mut g.cover, 95);
            read("desfoque", &mut g.blur, 10);
            read("curva", &mut g.bend, 100);
            read("arco", &mut g.chroma, 100);
            read("brilho", &mut g.rim, 100);
        }
        // Arquivo da primeira versão: a barra do topo vinha ligada, e o que ela mostrava agora está na ilha
        if !text.is_empty() && find("menu").is_none() {
            c.on.bar = false;
        }
        // Sem nenhuma das duas não haveria onde clicar para voltar
        if !c.on.dock && !c.on.bar {
            c.on.dock = true;
        }
        c
    }

    pub fn text(&self) -> String {
        let g = &self.glass;
        let mut s = format!("tema={}\nvidro_de={}\ncor={}\n", self.theme, self.theme, g.color.map_or(String::new(), |c| format!("{c:06x}")));
        s += &format!("cobertura={}\ndesfoque={}\ncurva={}\narco={}\nbrilho={}\ndestaque={:06x}\n", g.cover, g.blur, g.bend, g.chroma, g.rim, self.accent);
        self.n.write(&mut s);
        self.on.write(&mut s);
        if let Some(v) = self.taskbar_before {
            s += &format!("windows_antes={v}\n");
        }
        if let Some(pins) = &self.pins {
            s += "fixos=sim\n";
            pins.iter().for_each(|p| s += &format!("fixo={}\n", p.text()));
        }
        s
    }

    fn path() -> PathBuf {
        folder().join("shell.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::path()).unwrap_or_default())
    }

    pub fn save(&self) {
        write(&Self::path(), &self.text());
    }

    /// O vidro com os ajustes da pessoa.
    pub fn style(&self) -> Style {
        let g = &self.glass;
        let base = STYLES[self.theme].1;
        let tint = g.color.map_or(base.tint, |c| [c >> 16 & 255, c >> 8 & 255, c & 255].map(|v| v as f32));
        Style { tint, cover: g.cover as f32 / 100.0, chroma: g.chroma as f32 / 100.0, bend: g.bend as f32 / 40.0, rim: g.rim as f32 / 50.0, ..base }
    }

    pub fn feel(&self) -> Feel {
        Feel::new(self.n.speed, self.n.elastic)
    }
}

/// Pasta das configurações do app principal e das extensões.
pub fn folder() -> PathBuf {
    // `PRISM_CASA` separa as configurações dos testes das de verdade
    let home = std::env::var_os("PRISM_CASA").or_else(|| std::env::var_os("USERPROFILE"));
    PathBuf::from(home.unwrap_or_default()).join(".prism")
}

/// Anota um problema em `~/.prism/avisos.txt`: sem isso, uma parte que não liga passa despercebida.
pub fn note(text: &str) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let path = folder().join("avisos.txt");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    // Só os últimos, para o arquivo não crescer sem fim
    let skip = old.lines().count().saturating_sub(99);
    let mut all: String = old.lines().skip(skip).map(|l| format!("{l}\n")).collect();
    all += &format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} {text}\n", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    write(&path, &all);
}

/// Só com `PRISM_SONDA`: anota o que aconteceu e quando, para entender um teste na tela.
pub fn diary(text: &str) {
    let Some(dir) = std::env::var_os("PRISM_SONDA") else { return };
    use std::io::Write;
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let line = format!("{:02}:{:02}:{:02}.{:03} {text}\n", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    let _ = std::fs::OpenOptions::new().create(true).append(true).open(PathBuf::from(dir).join("diario.txt")).and_then(|mut f| f.write_all(line.as_bytes()));
}

/// Grava ao lado e troca: uma queda no meio não deixa o arquivo pela metade.
pub fn write(path: &std::path::Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vai_e_volta() {
        let mut c = Config { theme: 2, accent: 0x112233, taskbar_before: Some(2), ..Default::default() };
        c.glass = Glass { color: Some(0x0a0b0c), cover: 33, blur: 7, bend: 10, chroma: 90, rim: 0 };
        c.n = Numbers { size: 61, gap: 3, margin: 0, place: 2, marks: 3, grow: 120, hover: 4, launch: 2, entry: 1, speed: 3, elastic: 77, flow: 2, round: 50, menu_size: 0, folders: 3, desk_size: 2 };
        c.on.trash = false;
        c.on.menu = false;
        let mut custom = Pin::new(r"c:\a b\x=1.exe", r"C:\A b\x.lnk");
        (custom.name, custom.icon) = ("Meu jogo".into(), r"C:\img\x=y.png".into());
        c.pins = Some(vec![custom, Pin::new("divisoria:1", ""), Pin::new("b", "c")]);
        assert_eq!(Config::parse(&c.text()), c);
        let vazio = Config { pins: Some(vec![]), ..Default::default() };
        assert_eq!(Config::parse(&vazio.text()), vazio);
    }

    #[test]
    fn arquivos_das_versoes_antigas() {
        let c = Config::parse("tema=1\ntamanho=38\nampliar=sim\ndock=sim\nbarra=sim\npastas=sim\nfixos=sim\nfixo=a|b");
        assert_eq!((c.theme, c.n.size, c.n.grow, c.n.folders, c.on.bar), (1, 38, 55, 2, false));
        assert_eq!(c.glass, Glass::of(1));
        assert_eq!(c.pins, Some(vec![Pin::new("a", "b")]));
        let c = Config::parse("ampliar=nao\npastas=nao\nmenu=sim\nbarra=sim");
        assert_eq!((c.n.grow, c.n.folders, c.on.bar), (0, 0, true));
    }

    #[test]
    fn trocar_de_tema_volta_aos_ajustes_dele() {
        let mut c = Config { theme: 3, ..Default::default() };
        c.glass = Glass { cover: 80, ..Glass::of(3) };
        assert_eq!(Config::parse(&c.text()).glass.cover, 80);
        // O app principal só troca a linha do tema
        let changed = c.text().replacen("tema=3", "tema=4", 1);
        assert_eq!(Config::parse(&changed).glass, Glass::of(4));
    }

    #[test]
    fn ajuste_do_tema_da_o_mesmo_vidro() {
        for (i, (name, s)) in STYLES.iter().enumerate() {
            let c = Config { theme: i, glass: Glass::of(i), ..Default::default() };
            let t = c.style();
            assert!((t.cover - s.cover).abs() < 0.01 && (t.chroma - s.chroma).abs() < 0.01 && t.bend == s.bend && t.rim == s.rim, "{name}");
        }
    }

    #[test]
    fn arquivo_estranho_nao_quebra() {
        let c = Config::parse("tema=99\ntamanho=abc\nlixo\ndock=nao\nbarra=nao\nfixo=semseparador\nespaco=9999\ndestaque=xyz\nvidro_de=8\ncobertura=500");
        assert!(c.theme < STYLES.len());
        assert_eq!((c.n.size, c.n.gap, c.accent, c.glass.cover), (48, 60, BLUE, 95));
        assert!(c.on.dock);
        assert_eq!(c.pins, Some(vec![]));
    }

    #[test]
    fn nome_nao_quebra_o_arquivo() {
        let mut p = Pin::new("a", "b");
        p.name = "um|dois\ntres".into();
        assert_eq!(Pin::parse(&p.text()).unwrap().name, "um dois tres");
    }
}
