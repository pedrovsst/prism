//! Extensões: programas independentes, cada um com uma ficha em `~/.prism/extensoes/<id>.txt`.
//! A ficha diz o nome, o programa e as opções; o app principal monta a tela a partir dela.
use crate::config::{self, folder};
use std::path::PathBuf;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Toggle,
    /// (valor gravado, texto mostrado)
    List(Vec<(String, String)>),
    /// Número de um mínimo a um máximo, com a unidade
    Range(i32, i32, String),
    /// Cores para escolher, em hexadecimal; vazia é "a do tema"
    Color(Vec<String>),
    /// Não guarda nada: pede uma ação à extensão, pelo número que está no valor inicial
    Button,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Opt {
    pub key: String,
    pub label: String,
    pub kind: Kind,
    pub default: String,
    /// Aba em que aparece
    pub section: usize,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub about: String,
    pub program: String,
    /// Título da janela que recebe os pedidos de fechar e recarregar
    pub window: String,
    /// Arquivo de configuração dentro de `~/.prism`, se o app principal puder mudá-lo
    pub config: Option<String>,
    pub sections: Vec<String>,
    pub options: Vec<Opt>,
}

fn opt(key: &str, label: &str, kind: Kind, default: impl Into<String>) -> Opt {
    Opt { key: key.into(), label: label.into(), kind, default: default.into(), section: 0 }
}

pub fn toggle(key: &str, label: &str, on: bool) -> Opt {
    opt(key, label, Kind::Toggle, if on { "sim" } else { "nao" })
}

/// Lista em que o valor gravado é a posição de cada nome.
pub fn list(key: &str, label: &str, names: &[&str], default: i32) -> Opt {
    opt(key, label, Kind::List(names.iter().enumerate().map(|(i, n)| (i.to_string(), n.to_string())).collect()), default.to_string())
}

pub fn range(key: &str, label: &str, min: i32, max: i32, unit: &str, default: i32) -> Opt {
    opt(key, label, Kind::Range(min, max, unit.into()), default.to_string())
}

pub fn color(key: &str, label: &str, colors: &[&str], default: &str) -> Opt {
    opt(key, label, Kind::Color(colors.iter().map(|c| c.to_string()).collect()), default)
}

pub fn button(key: &str, label: &str, action: usize) -> Opt {
    opt(key, label, Kind::Button, action.to_string())
}

impl Opt {
    /// O que vem depois de `opcao=`, separado por barras: chave, texto, tipo, valor inicial e o resto.
    fn parse(v: &str) -> Option<Self> {
        let p: Vec<&str> = v.split('|').collect();
        let (key, label, kind, default) = (*p.first()?, *p.get(1)?, *p.get(2)?, *p.get(3)?);
        let more = p.get(4).copied().unwrap_or("");
        let kind = match kind {
            "liga" => return Some(toggle(key, label, default == "sim")),
            "lista" => {
                let items: Vec<(String, String)> = more.split(';').filter_map(|i| i.split_once(':')).map(|(a, b)| (a.into(), b.into())).collect();
                (!items.is_empty()).then_some(Kind::List(items))?
            }
            "faixa" => {
                let mut n = more.splitn(3, ':');
                let (min, max) = (n.next()?.parse().ok()?, n.next()?.parse().ok()?);
                (min < max).then_some(Kind::Range(min, max, n.next().unwrap_or("").into()))?
            }
            "cor" => Kind::Color(more.split(':').map(String::from).collect()),
            "botao" => Kind::Button,
            _ => return None,
        };
        Some(opt(key, label, kind, default))
    }

    /// Serve para esta opção? O arquivo pode ser de outra versão ou ter sido mudado à mão.
    fn fits(&self, v: &str) -> bool {
        match &self.kind {
            Kind::Toggle => v == "sim" || v == "nao",
            Kind::List(items) => items.iter().any(|i| i.0 == v),
            Kind::Range(min, max, _) => v.parse().is_ok_and(|n: i32| (*min..=*max).contains(&n)),
            Kind::Color(_) => v.is_empty() || v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()),
            Kind::Button => true,
        }
    }

    fn text(&self) -> String {
        let (kind, more) = match &self.kind {
            Kind::Toggle => ("liga", None),
            Kind::List(items) => ("lista", Some(items.iter().map(|(v, t)| format!("{v}:{t}")).collect::<Vec<_>>().join(";"))),
            Kind::Range(min, max, unit) => ("faixa", Some(format!("{min}:{max}:{unit}"))),
            Kind::Color(all) => ("cor", Some(all.join(":"))),
            Kind::Button => ("botao", None),
        };
        let mut s = format!("opcao={}|{}|{kind}|{}", self.key, self.label, self.default);
        if let Some(m) = more {
            s += &format!("|{m}");
        }
        s + "\n"
    }
}

impl Extension {
    pub fn parse(id: &str, text: &str) -> Option<Self> {
        let mut e = Extension { id: id.into(), ..Default::default() };
        for line in text.lines() {
            let Some((key, v)) = line.trim_start_matches('\u{feff}').split_once('=') else { continue };
            let v = v.trim();
            match key.trim() {
                "nome" => e.name = v.into(),
                "descricao" => e.about = v.into(),
                "programa" => e.program = v.into(),
                "janela" => e.window = v.into(),
                // Só um nome de arquivo: a ficha não pode apontar para fora da pasta
                "config" => e.config = (!v.is_empty() && !v.contains(['/', '\\', ':'])).then(|| v.into()),
                "secao" => e.sections.push(v.into()),
                "opcao" => {
                    let section = e.sections.len().saturating_sub(1);
                    e.options.extend(Opt::parse(v).map(|o| Opt { section, ..o }));
                }
                _ => {}
            }
        }
        (!e.name.is_empty() && !e.program.is_empty()).then_some(e)
    }

    pub fn text(&self) -> String {
        let mut s = format!("nome={}\ndescricao={}\nprograma={}\njanela={}\n", self.name, self.about, self.program, self.window);
        if let Some(c) = &self.config {
            s += &format!("config={c}\n");
        }
        for (i, name) in self.sections.iter().enumerate() {
            s += &format!("secao={name}\n");
            self.options.iter().filter(|o| o.section == i).for_each(|o| s += &o.text());
        }
        if self.sections.is_empty() {
            self.options.iter().for_each(|o| s += &o.text());
        }
        s
    }

    /// Acrescenta uma aba com as opções dela.
    fn page(&mut self, name: &str, options: Vec<Opt>) {
        self.sections.push(name.into());
        let section = self.sections.len() - 1;
        self.options.extend(options.into_iter().map(|o| Opt { section, ..o }));
    }

    pub fn register(&self) {
        let path = cards().join(format!("{}.txt", self.id));
        let text = self.text();
        if std::fs::read_to_string(&path).ok().as_deref() != Some(&text) {
            let _ = std::fs::create_dir_all(cards());
            let _ = std::fs::write(path, text);
        }
    }

    /// Janelas da extensão. Confere o programa, porque o título sozinho pode coincidir com o de outro.
    pub fn windows(&self) -> Vec<HWND> {
        let file = |p: &str| p.rsplit('\\').next().unwrap_or("").to_lowercase();
        let title = HSTRING::from(&*self.window);
        let (mut all, mut last) = (vec![], None);
        if self.window.is_empty() {
            return all;
        }
        while let Ok(w) = unsafe { FindWindowExW(None, last, None, &title) } {
            last = Some(w);
            if crate::apps::path_of(crate::apps::pid_of(w)).is_some_and(|p| file(&p) == file(&self.program)) {
                all.push(w);
            }
        }
        all
    }

    pub fn running(&self) -> bool {
        !self.windows().is_empty()
    }

    pub fn start(&self) {
        if !crate::testing() && !self.running() {
            crate::apps::open(&self.program);
        }
    }

    /// Pede para sair, como se a pessoa escolhesse sair nela: dá tempo de salvar e desfazer o que mudou.
    pub fn stop(&self) {
        if crate::testing() {
            return;
        }
        for w in self.windows() {
            unsafe {
                let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn config_path(&self) -> Option<PathBuf> {
        Some(folder().join(self.config.as_ref()?))
    }

    /// Valores atuais das opções, na ordem delas.
    pub fn values(&self) -> Vec<String> {
        self.read(&self.config_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
    }

    fn read(&self, text: &str) -> Vec<String> {
        let find = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|l| l.0 == k).map(|l| l.1.to_string());
        self.options.iter().map(|o| find(&o.key).filter(|v| o.fits(v)).unwrap_or_else(|| o.default.clone())).collect()
    }

    fn tell(&self, message: windows::core::PCWSTR, what: usize) {
        // Se a extensão precisar abrir uma pergunta do Windows, ela tem que aparecer na frente
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        // O teste não fala com o programa que a pessoa está usando
        if crate::testing() {
            return;
        }
        unsafe {
            let msg = RegisterWindowMessageW(message);
            for w in self.windows() {
                let _ = PostMessageW(Some(w), msg, WPARAM(what), LPARAM(0));
            }
        }
    }

    /// Grava uma opção e avisa a extensão, que se ajusta sem reabrir.
    pub fn set(&self, key: &str, value: &str) {
        let Some(path) = self.config_path() else { return };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        config::write(&path, &with_line(&text, key, value));
        self.tell(crate::RELOAD, 0);
    }

    /// Aperta um botão da extensão.
    pub fn ask(&self, action: &str) {
        self.tell(crate::ACTION, action.parse().unwrap_or(0));
    }
}

/// Troca uma linha `chave=valor`, ou acrescenta, sem tocar no resto do arquivo.
pub fn with_line(text: &str, key: &str, value: &str) -> String {
    let new = format!("{key}={value}");
    let mut done = false;
    let mut out: Vec<&str> = vec![];
    for l in text.lines() {
        let same = l.split_once('=').is_some_and(|x| x.0 == key);
        if !same {
            out.push(l);
        } else if !std::mem::replace(&mut done, true) {
            out.push(&new);
        }
    }
    if !done {
        out.push(&new);
    }
    out.join("\n") + "\n"
}

pub fn cards() -> PathBuf {
    folder().join("extensoes")
}

pub fn all() -> Vec<Extension> {
    let mut v: Vec<Extension> = std::fs::read_dir(cards())
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
        .filter_map(|p| Extension::parse(&p.file_stem()?.to_string_lossy(), &std::fs::read_to_string(&p).ok()?))
        .collect();
    v.sort_by_key(|e| e.name.to_lowercase());
    v
}

/// Botão "Editar os ícones" da ficha do Dock.
pub const EDIT: usize = 1;

/// Ficha do Dock, dos menus e das pastas.
pub fn shell_card(program: String) -> Extension {
    let c = config::Config::default();
    let g = c.glass;
    let mut e = Extension {
        id: "shell".into(),
        name: "Dock e menu".into(),
        about: "Dock, menu Iniciar de vidro e pastas transparentes".into(),
        program,
        window: "Prism Shell".into(),
        config: Some("shell.txt".into()),
        ..Default::default()
    };
    let themes: Vec<&str> = crate::glass::STYLES.iter().map(|s| s.0).collect();
    let levels: Vec<&str> = crate::folders::LEVELS.iter().map(|l| l.0).collect();
    e.page(
        "Vidro",
        vec![
            list("tema", "Tema", &themes, 0),
            color("cor", "Cor do vidro", &["", "f5f5f7", "1c1c22", "0a64ff", "12b5cb", "1f9d55", "e0a800", "f2761b", "e0383e", "e0407b", "7a4fe0"], ""),
            range("cobertura", "Cor por cima", 0, 95, "%", g.cover),
            range("desfoque", "Desfoque", 1, 10, "", g.blur),
            range("curva", "Curvatura da borda", 0, 100, "%", g.bend),
            range("arco", "Arco-íris na borda", 0, 100, "%", g.chroma),
            range("brilho", "Brilho do contorno", 0, 100, "%", g.rim),
            range("cantos", "Cantos arredondados", 0, 50, "%", c.n.round),
            color("destaque", "Cor de destaque", &["0a91ff", "3cd3fe", "30d158", "ffd600", "ff9230", "ff4245", "ff378f", "bf5af2", "f5f5f7"], "0a91ff"),
        ],
    );
    e.page(
        "Dock",
        vec![
            toggle("dock", "Mostrar o Dock", true),
            button("editar", "Editar os ícones do Dock", EDIT),
            range("tamanho", "Tamanho dos ícones", 28, 84, " px", c.n.size),
            range("espaco", "Espaço entre os ícones", 0, 60, "%", c.n.gap),
            range("distancia", "Distância da borda da tela", 0, 40, " px", c.n.margin),
            list("lugar", "Posição", &config::PLACE, c.n.place),
            list("indicador", "Programa aberto", &config::MARKS, c.n.marks),
            toggle("auto_esconder", "Esconder o Dock sozinho", c.on.autohide),
            toggle("nomes", "Mostrar o nome ao passar o ponteiro", c.on.tips),
            toggle("iniciar", "Quadrado do menu Iniciar", c.on.start),
            toggle("lixeira", "Lixeira", c.on.trash),
        ],
    );
    e.page(
        "Animações",
        vec![
            list("velocidade", "Velocidade", &config::SPEED, c.n.speed),
            range("elastico", "Elasticidade", 0, 100, "%", c.n.elastic),
            list("ponteiro", "Ao passar o ponteiro", &config::HOVER, c.n.hover),
            range("ampliar", "Força do efeito", 0, 120, "%", c.n.grow),
            list("abrir", "Ao abrir um programa", &config::LAUNCH, c.n.launch),
            list("entrada", "Entrada dos menus", &config::ENTRY, c.n.entry),
            toggle("cascata", "Ícones do menu entram em cascata", c.on.cascade),
            list("fluidez", "Atualização do vidro", &config::FLOW, c.n.flow),
        ],
    );
    e.page(
        "Menu e janelas",
        vec![
            toggle("menu", "Menu Iniciar do Prism (tecla Windows)", c.on.menu),
            toggle("alt_tab", "Alt+Tab de vidro", c.on.switch),
            list("menu_tamanho", "Tamanho do menu Iniciar", &config::MENU, c.n.menu_size),
            list("pastas", "Transparência das pastas", &levels, c.n.folders),
            toggle("canto", "Área de trabalho no canto inferior direito", c.on.corner),
            toggle("esconder_windows", "Esconder a barra do Windows", c.on.hide_taskbar),
            toggle("barra", "Barra de menus no topo", c.on.bar),
        ],
    );
    e.page(
        "Área de trabalho",
        vec![
            list("tamanho_mesa", "Tamanho dos ícones", &config::DESK.map(|d| d.0), c.n.desk_size),
            toggle("nomes_mesa", "Nomes dos ícones", c.on.labels),
            toggle("setinha", "Setinha nos atalhos (pede permissão do Windows)", c.on.arrows),
        ],
    );
    e
}

/// Ficha da ilha. As opções dela continuam nos Ajustes da própria ilha.
pub fn island_card(program: String) -> Extension {
    Extension {
        id: "ilha".into(),
        name: "Ilha".into(),
        about: "Ilha dinâmica no topo da tela: música, avisos, busca e atalhos".into(),
        program,
        window: "Prism".into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ficha_vai_e_volta() {
        let e = shell_card(r"C:\x\PrismShell.exe".into());
        assert_eq!(Extension::parse("shell", &e.text()), Some(e));
        let i = island_card(r"C:\x\Prism.exe".into());
        assert_eq!(Extension::parse("ilha", &i.text()), Some(i));
    }

    /// Cada opção da ficha precisa existir na configuração: gravar outro valor tem que mudar alguma coisa.
    #[test]
    fn toda_opcao_da_ficha_faz_efeito() {
        let base = config::Config { pins: Some(vec![]), ..Default::default() };
        let mut keys = std::collections::HashSet::new();
        for o in shell_card("x".into()).options {
            assert!(keys.insert(o.key.clone()), "{} repetida", o.key);
            let other = match &o.kind {
                Kind::Toggle => if o.default == "sim" { "nao" } else { "sim" }.to_string(),
                Kind::List(l) => l.iter().find(|i| i.0 != o.default).unwrap().0.clone(),
                Kind::Range(min, max, _) => {
                    let d: i32 = o.default.parse().unwrap();
                    assert!((*min..=*max).contains(&d), "{}", o.key);
                    if d == *max { *min } else { *max }.to_string()
                }
                Kind::Color(l) => l.iter().find(|c| **c != o.default).unwrap().clone(),
                Kind::Button => continue,
            };
            // O valor inicial da ficha é o mesmo do programa
            assert_eq!(config::Config::parse(&with_line(&base.text(), &o.key, &o.default)), base, "{}", o.key);
            // Sem o Dock e sem a barra o programa liga o Dock de volta: testa com a barra ligada
            let text = if o.key == "dock" { with_line(&base.text(), "barra", "sim") } else { base.text() };
            assert_ne!(config::Config::parse(&with_line(&text, &o.key, &other)), config::Config::parse(&text), "{} não faz nada", o.key);
        }
    }

    #[test]
    fn ficha_ruim_e_ignorada() {
        assert_eq!(Extension::parse("x", "nome=Sem programa"), None);
        let bad = "nome=A\nprograma=b.exe\nconfig=..\\fora.txt\nopcao=torta|x\nopcao=l|L|lista|0|\nopcao=f|F|faixa|1|9:2\nopcao=q|Q|nada|1";
        let e = Extension::parse("x", bad).unwrap();
        assert_eq!(e.config, None);
        assert!(e.options.is_empty());
    }

    #[test]
    fn ficha_simples_sem_abas() {
        let e = Extension::parse("x", "nome=A\nprograma=b.exe\nopcao=som|Som|liga|sim\nopcao=n|N|faixa|5|0:10: px").unwrap();
        assert_eq!(e.options[1].kind, Kind::Range(0, 10, " px".into()));
        assert_eq!(Extension::parse("x", &e.text()), Some(e));
    }

    #[test]
    fn valor_que_nao_serve_vira_o_padrao() {
        let e = Extension::parse("x", "nome=A\nprograma=b.exe\nopcao=f|F|faixa|55|0:120:%\nopcao=l|L|lista|2|0:A;1:B;2:C\nopcao=s|S|liga|sim\nopcao=c|C|cor||:0a91ff").unwrap();
        let normal = ["55", "2", "sim", ""];
        assert_eq!(e.read(""), normal);
        // `ampliar=sim` é de uma versão antiga, em que essa opção era de ligar
        assert_eq!(e.read("f=sim\nl=nao\ns=talvez\nc=azul"), normal);
        assert_eq!(e.read("f=999\nl=7\ns=\nc=12345"), normal);
        assert_eq!(e.read("f=0\nl=0\ns=nao\nc=FF4245"), ["0", "0", "nao", "FF4245"]);
    }

    #[test]
    fn trocar_uma_opcao_preserva_o_resto() {
        let t = "tema=0\nfixo=a|b\nfixo=c|d\n";
        assert_eq!(with_line(t, "tema", "3"), "tema=3\nfixo=a|b\nfixo=c|d\n");
        assert_eq!(with_line(t, "dock", "nao"), "tema=0\nfixo=a|b\nfixo=c|d\ndock=nao\n");
        assert_eq!(with_line("", "dock", "nao"), "dock=nao\n");
    }
}
