//! Configurações salvas em JSON em ~/.island/config.json (o mesmo arquivo da versão em Python).
//! Chave que falta, ou com tipo errado, usa o padrão.
use lucide_icons::Icon;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// Ações da grade: (id, nome, ícone).
pub const ACTIONS: [(&str, &str, Icon); 18] = [
    ("area", "Recortar tela", Icon::Crop),
    ("fullscreen", "Tela inteira", Icon::Maximize),
    ("ocr", "Texto da tela", Icon::ScanText),
    ("qr", "Ler QR", Icon::ScanQrCode),
    ("picker", "Pipeta", Icon::Pipette),
    ("record", "Gravar tela", Icon::Video),
    ("clean_text", "Texto limpo", Icon::Eraser),
    ("command", "Buscar", Icon::Search),
    ("calculator", "Calculadora", Icon::Calculator),
    ("task_manager", "Gerenciador", Icon::Activity),
    ("lock", "Bloquear", Icon::Lock),
    ("terminal", "Terminal", Icon::Terminal),
    ("mic", "Microfone", Icon::Mic),
    ("awake", "Não dormir", Icon::Coffee),
    ("dark_mode", "Tema do Windows", Icon::Moon),
    ("desktop", "Mostrar mesa", Icon::Monitor),
    ("downloads", "Downloads", Icon::Download),
    ("settings", "Ajustes do PC", Icon::Settings),
];

pub fn action(id: &str) -> Option<&'static (&'static str, &'static str, Icon)> {
    ACTIONS.iter().find(|a| a.0 == id)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    Escuro,
    Claro,
    /// Muda conforme o que está atrás da ilha
    Auto,
}

/// Receita de um tema de vidro. As três primeiras chaves são as da versão em Python.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Glass {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub color: String,
    pub color2: Option<String>,
    pub gradient: bool,
    pub look: Look,
    /// Quanto a cor cobre o fundo, 0 a 1
    pub cover: f32,
    /// Desfoque, 0 (nítido) a 5
    pub blur: f32,
    /// Curvatura na borda, 0 a 2
    pub bend: f32,
    /// Separação de cores na borda, 0 a 0.4
    pub prism: f32,
    /// Brilho do contorno, 0 a 2
    pub shine: f32,
    /// Película furta-cor, 0 a 1
    pub film: f32,
    /// Manchas de luz coloridas, 0 a 1
    pub aurora: f32,
    /// Ondulação lenta, 0 a 1
    pub flow: f32,
    /// Cores da aurora. Vazio usa as cores da capa que está tocando
    pub glow: Vec<String>,
}

impl Default for Glass {
    fn default() -> Self {
        Self {
            name: None,
            color: "#16161b".into(),
            color2: Some("#0c0c0f".into()),
            gradient: true,
            look: Look::Escuro,
            cover: 0.36,
            blur: 1.25,
            bend: 1.5,
            prism: 0.12,
            shine: 1.15,
            film: 0.0,
            aurora: 0.0,
            flow: 0.0,
            glow: vec![],
        }
    }
}

/// Formato da ilha aberta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// Presa na borda de cima
    #[default]
    Notch,
    /// Solta, com um espaço em volta
    Ilha,
}

/// O que aparece quando ninguém está mexendo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Idle {
    #[default]
    Filete,
    Pilula,
    Escondida,
    /// Hora, data, rede, volume e bateria sempre à vista
    Relogio,
}

impl Idle {
    /// Tem vidro e texto mesmo parada
    pub fn pill(self) -> bool {
        matches!(self, Idle::Pilula | Idle::Relogio)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub accent: String,
    pub alpha: f64,
    /// false = tema sólido, sem vidro
    pub glass: bool,
    pub glass_theme: Glass,
    pub theme_slots: Vec<Option<Glass>>,
    pub actions: Vec<String>,
    pub apps: Vec<String>,
    pub pomodoro_minutes: u32,
    pub ai_provider: String,
    pub anthropic_key: String,
    pub anthropic_model: String,
    pub local_url: String,
    pub local_model: String,
    // ----- só da versão em Rust -----
    pub shape: Shape,
    pub idle: Idle,
    /// O relógio já foi ligado uma vez por causa do Prism Shell
    pub clock_offered: bool,
    /// Tamanho da interface, 0.8 a 1.4
    pub scale: f32,
    pub tabs_off: Vec<String>,
    pub open_on_hover: bool,
    pub motion: bool,
    /// Aparecer em prints e gravações. O vidro então usa uma foto do fundo em vez da imagem ao vivo
    pub in_captures: bool,
    pub hide_fullscreen: bool,
    pub hotkey: bool,
    pub show_track: bool,
    pub show_volume: bool,
    pub show_copied: bool,
    pub break_minutes: u32,
    pub long_break_minutes: u32,
    pub auto_cycle: bool,
    pub sounds: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            accent: "laranja".into(),
            alpha: 1.0,
            glass: true,
            glass_theme: Glass::default(),
            theme_slots: vec![None; 6],
            actions: ["area", "fullscreen", "ocr", "qr", "picker", "record", "clean_text", "awake"]
                .map(String::from)
                .to_vec(),
            apps: vec![],
            pomodoro_minutes: 25,
            ai_provider: "local".into(),
            anthropic_key: String::new(),
            anthropic_model: "claude-sonnet-5-5".into(),
            local_url: "http://localhost:11434/v1/chat/completions".into(),
            local_model: "qwen2.5-coder:3b".into(),
            shape: Shape::Notch,
            idle: Idle::Filete,
            clock_offered: false,
            scale: 1.0,
            tabs_off: vec![],
            open_on_hover: false,
            motion: true,
            in_captures: false,
            hide_fullscreen: true,
            hotkey: true,
            show_track: true,
            show_volume: true,
            show_copied: false,
            break_minutes: 5,
            long_break_minutes: 15,
            auto_cycle: false,
            sounds: true,
        }
    }
}

/// Pasta com tudo que a ilha guarda.
pub fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".island")
}

/// Ninguém usou o programa neste PC ainda.
pub fn first_time() -> bool {
    !folder().join("config.json").exists()
}

/// Grava num arquivo temporário e troca, para nunca deixar um JSON pela metade.
pub fn save_json<T: Serialize>(name: &str, value: &T) {
    let path = folder().join(name);
    let tmp = path.with_extension("json.tmp");
    let result = std::fs::create_dir_all(folder())
        .and_then(|_| std::fs::write(&tmp, serde_json::to_string_pretty(value)?))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(e) = result {
        eprintln!("[config] não consegui salvar {name}: {e}");
    }
}

pub fn load_json<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(folder().join(name))
        .ok()
        .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

/// Aplica o JSON salvo por cima dos padrões, chave por chave, ignorando as inválidas.
fn merge(saved: &str) -> Config {
    let mut cfg = Config::default();
    if let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(saved.trim_start_matches('\u{feff}')) {
        let is_new = saved.contains_key("shape");
        for (key, value) in saved {
            let mut attempt = serde_json::to_value(&cfg).expect("config sempre vira JSON");
            if attempt.get(&key).is_none() {
                continue;
            }
            attempt[&key] = value;
            if let Ok(ok) = serde_json::from_value(attempt) {
                cfg = ok;
            }
        }
        // Primeira vez nesta versão: mostra na grade as ações que antes não funcionavam
        if !is_new {
            for id in ["fullscreen", "ocr", "qr", "record", "clean_text", "awake"] {
                if !cfg.actions.iter().any(|a| a == id) {
                    cfg.actions.push(id.into());
                }
            }
        }
    }
    cfg.actions.retain(|a| action(a).is_some());
    cfg.theme_slots.resize(6, None);
    cfg.alpha = cfg.alpha.clamp(0.5, 1.0);
    cfg.scale = cfg.scale.clamp(0.8, 1.4);
    #[cfg(debug_assertions)]
    if let Some(z) = crate::shots::zoom() {
        cfg.scale = z;
    }
    cfg.pomodoro_minutes = cfg.pomodoro_minutes.clamp(1, 180);
    cfg.break_minutes = cfg.break_minutes.clamp(1, 60);
    cfg.long_break_minutes = cfg.long_break_minutes.clamp(1, 90);
    cfg
}

impl Config {
    pub fn load() -> Self {
        let mut cfg = merge(&std::fs::read_to_string(folder().join("config.json")).unwrap_or_default());
        // O Prism Shell esconde a barra do Windows, e o relógio dela passa a ser aqui. Só na primeira vez:
        // depois vale o que a pessoa escolher nos Ajustes
        if !cfg.clock_offered && folder().with_file_name(".prism").join("shell.txt").exists() {
            cfg.clock_offered = true;
            cfg.idle = Idle::Relogio;
        }
        cfg
    }

    pub fn save(&self) {
        save_json("config.json", self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_corrupt_uses_defaults() {
        assert_eq!(merge("").accent, "laranja");
        assert_eq!(merge("{quebrado").actions.len(), 8);
    }

    #[test]
    fn keeps_valid_keys_and_ignores_bad_ones() {
        let c = merge(
            r##"{"accent":"azul","alpha":"x","glass":false,"actions":["lock","nada"],"extra":1,
                 "theme_slots":[null,{"color":"#ffffff"}],"shape":"ilha","idle":"errado"}"##,
        );
        assert_eq!(c.accent, "azul");
        assert_eq!(c.alpha, 1.0);
        assert!(!c.glass);
        assert_eq!(c.actions, ["lock"]);
        assert_eq!(c.theme_slots.len(), 6);
        assert!(c.theme_slots[0].is_none());
        assert_eq!(c.shape, Shape::Ilha);
        assert_eq!(c.idle, Idle::Filete);
    }

    /// Tema salvo pela versão antiga: só três chaves. O resto vem do padrão.
    #[test]
    fn reads_old_themes() {
        let c = merge(r##"{"glass_theme":{"color":"#0d0709","color2":"#050506","gradient":true}}"##);
        assert_eq!(c.glass_theme.color, "#0d0709");
        assert_eq!(c.glass_theme.cover, Glass::default().cover);
    }

    #[test]
    fn old_configs_gain_the_new_actions_once() {
        let old = merge(r#"{"actions":["lock"]}"#);
        assert!(old.actions.len() == 7 && old.actions[0] == "lock");
        let new = merge(r#"{"actions":["lock"],"shape":"notch"}"#);
        assert_eq!(new.actions, ["lock"]);
    }
}
