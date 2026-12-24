//! Cores, fontes, temas prontos e a "tinta" do texto, que muda com o vidro claro ou escuro.
use crate::config::{Glass, Look};
use crate::ui::glass::Material;
use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::cell::Cell;
use std::sync::Arc;

pub type Rgb = [u8; 3];

/// Cores de destaque: (id, nome, cor).
pub const ACCENTS: [(&str, &str, Rgb); 9] = [
    ("azul", "Azul", [0x0a, 0x91, 0xff]),
    ("ciano", "Ciano", [0x3c, 0xd3, 0xfe]),
    ("verde", "Verde", [0x30, 0xd1, 0x58]),
    ("amarelo", "Amarelo", [0xff, 0xd6, 0x00]),
    ("laranja", "Laranja", [0xff, 0x92, 0x30]),
    ("vermelho", "Vermelho", [0xff, 0x42, 0x45]),
    ("rosa", "Rosa", [0xff, 0x37, 0x8f]),
    ("roxo", "Roxo", [0xbf, 0x5a, 0xf2]),
    ("branco", "Branco", [0xf5, 0xf5, 0xf7]),
];
/// Destaque que segue a cor da capa.
pub const ACCENT_COVER: &str = "capa";

pub const RED: Rgb = [0xff, 0x42, 0x45];
pub const GREEN: Rgb = [0x30, 0xd1, 0x58];
pub const ORANGE: Rgb = [0xff, 0x92, 0x30];

/// Aparência em uso neste quadro. Só a thread da interface desenha, então não precisa de trava.
#[derive(Clone, Copy)]
struct Now {
    material: Material,
    /// 0 = vidro escuro com texto branco, 1 = vidro claro com texto preto
    light: f32,
    accent: Rgb,
}

thread_local!(static NOW: Cell<Option<Now>> = const { Cell::new(None) });

pub fn set_now(material: Material, light: f32, accent: Rgb) {
    NOW.set(Some(Now { material, light, accent }));
}

fn now() -> Now {
    NOW.get().unwrap_or(Now { material: material(&Glass::default(), false, false, [[0; 3]; 3]), light: 0.0, accent: ACCENTS[0].2 })
}

pub fn current() -> Material {
    now().material
}

/// Cor com transparência de 0 a 1.
pub fn rgba(c: Rgb, alpha: f32) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    let [r, g, b] = c.map(|x| (x as f32 * a).round() as u8);
    Color32::from_rgba_premultiplied(r, g, b, (a * 255.0).round() as u8)
}

pub fn solid(c: Rgb) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Tinta de texto e ícones: branca no vidro escuro, quase preta no claro.
pub fn ink(alpha: f32) -> Color32 {
    let k = now().light;
    let c = mix([255; 3], [18, 18, 22], k);
    rgba(c, alpha + (1.0 - alpha) * alpha * 0.25 * k)
}

pub fn accent_rgb() -> Rgb {
    now().accent
}

pub fn accent(alpha: f32) -> Color32 {
    rgba(now().accent, alpha)
}

/// Destaque para texto: no vidro claro escurece, para continuar legível.
pub fn accent_ink() -> Color32 {
    solid(mix(now().accent, [0; 3], 0.35 * now().light))
}

/// Branco ou preto, o que tiver mais contraste em cima da cor.
pub fn on(c: Rgb) -> Color32 {
    if luma(c) > 0.62 { Color32::from_rgb(16, 16, 20) } else { Color32::WHITE }
}

pub fn accent_of(id: &str) -> Rgb {
    ACCENTS.iter().find(|a| a.0 == id).map_or(ACCENTS[0].2, |a| a.2)
}

/// Brilho percebido, de 0 a 1.
pub fn luma(c: Rgb) -> f32 {
    (c[0] as f32 * 0.299 + c[1] as f32 * 0.587 + c[2] as f32 * 0.114) / 255.0
}

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

pub fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// Matiz, saturação e brilho, todos de 0 a 1.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgb {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        let x = v - v * s * k.min(4.0 - k).clamp(0.0, 1.0);
        (x * 255.0).round() as u8
    };
    [f(5.0), f(3.0), f(1.0)]
}

pub fn rgb_to_hsv(c: Rgb) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|x| x as f32 / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, if max == 0.0 { 0.0 } else { d / max }, max)
}

/// As duas cores do vidro. Sem a segunda, ou sem degradê, usa a primeira um pouco mudada.
pub fn colors(g: &Glass, light: bool) -> (Rgb, Rgb) {
    let c = parse_hex(&g.color).unwrap_or([22, 22, 27]);
    let c2 = g.color2.as_deref().and_then(parse_hex).filter(|_| g.gradient);
    let c2 = c2.unwrap_or(mix(c, if light { [255; 3] } else { [0; 3] }, 0.25));
    // Cor escura num vidro claro (ou o contrário) ficaria ilegível: aproxima do lado certo
    let fit = |c: Rgb| {
        if light && luma(c) < 0.7 {
            mix(c, [255; 3], 0.86)
        } else if !light && luma(c) > 0.45 {
            mix(c, [0; 3], 0.72)
        } else {
            c
        }
    };
    (fit(c), fit(c2))
}

/// Transforma a receita no material que o shader usa. `cover_glow` são as cores da capa atual.
pub fn material(g: &Glass, solid: bool, light: bool, cover_glow: [Rgb; 3]) -> Material {
    let (tint, tint2) = colors(g, light);
    let own: Vec<Rgb> = g.glow.iter().filter_map(|s| parse_hex(s)).collect();
    let glow = if own.is_empty() { cover_glow } else { std::array::from_fn(|i| own[i % own.len()]) };
    Material {
        solid,
        light,
        tint,
        tint2,
        cover: g.cover,
        bend: g.bend,
        prism: g.prism,
        crisp: (0.85 - g.blur * 0.16).clamp(0.12, 0.8),
        saturation: if light { 1.5 } else { 1.65 },
        dim: if light { 0.55 } else { 0.62 },
        shine: g.shine,
        film: g.film,
        aurora: g.aurora,
        flow: if solid { 0.0 } else { g.flow },
        glow,
    }
}

/// Temas prontos.
pub fn presets() -> Vec<Glass> {
    let base = Glass::default();
    let theme = |name: &str, color: &str, color2: &str| Glass {
        name: Some(name.into()),
        color: color.into(),
        color2: Some(color2.into()),
        ..base.clone()
    };
    let hexes = |list: [&str; 3]| list.map(String::from).to_vec();
    vec![
        theme("Liquid Glass", "#16161b", "#0c0c0f"),
        Glass { cover: 0.62, blur: 2.4, bend: 1.0, prism: 0.05, shine: 0.9, ..theme("Fumê", "#141418", "#0a0a0d") },
        Glass { cover: 0.16, blur: 0.8, bend: 1.7, prism: 0.14, shine: 1.35, ..theme("Cristal", "#101014", "#101014") },
        Glass { cover: 0.24, blur: 0.7, bend: 1.7, prism: 0.18, shine: 1.2, flow: 0.75, ..theme("Líquido", "#0c1016", "#080a10") },
        Glass { cover: 0.22, blur: 0.5, bend: 1.9, prism: 0.38, shine: 1.5, ..theme("Prisma", "#121218", "#0c0c12") },
        Glass { cover: 0.34, blur: 2.2, film: 0.75, prism: 0.2, shine: 1.3, flow: 0.25, ..theme("Furta-cor", "#141020", "#0a0c18") },
        Glass {
            cover: 0.55,
            blur: 2.8,
            aurora: 0.75,
            glow: hexes(["#19d3a2", "#4b6bff", "#a04bff"]),
            ..theme("Aurora", "#0a1220", "#070a14")
        },
        Glass { cover: 0.52, blur: 2.8, aurora: 0.85, ..theme("Capa do álbum", "#101014", "#08080b") },
        Glass { look: Look::Claro, cover: 0.46, blur: 2.2, shine: 1.25, ..theme("Gelo", "#f6f8fd", "#e9edf6") },
        Glass { look: Look::Claro, cover: 0.55, blur: 2.6, ..theme("Areia", "#fff6e9", "#f8e6d2") },
        Glass { look: Look::Auto, cover: 0.44, blur: 2.0, ..theme("Automático", "#16161b", "#0c0c0f") },
        Glass { cover: 0.60, blur: 2.2, ..theme("Oceano", "#0a2a4a", "#04101f") },
        Glass { cover: 0.60, blur: 2.2, ..theme("Ametista", "#2f1550", "#0f0719") },
        Glass { cover: 0.60, blur: 2.2, ..theme("Floresta", "#123b2a", "#06130d") },
        Glass {
            cover: 0.50,
            blur: 2.4,
            aurora: 0.6,
            glow: hexes(["#ff5a3c", "#ff9d3c", "#ff3c8e"]),
            ..theme("Pôr do sol", "#3a1620", "#140810")
        },
    ]
}

// ---------- fontes ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Normal,
    Semi,
    Bold,
}

pub fn font(size: f32, w: Weight) -> FontId {
    let family = match w {
        Weight::Normal => FontFamily::Proportional,
        Weight::Semi => FontFamily::Name("semi".into()),
        Weight::Bold => FontFamily::Name("bold".into()),
    };
    FontId::new(size, family)
}

/// Fonte de largura fixa, para os números não balançarem.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icon".into()))
}

/// Usa a Segoe UI do próprio Windows e os ícones do Lucide, que vão dentro do programa.
pub fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::empty();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let mut add = |name: &str, files: &[&str]| {
        for file in files {
            if let Ok(bytes) = std::fs::read(dir.clone() + file) {
                defs.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
                return true;
            }
        }
        false
    };
    let normal = add("normal", &["segoeui.ttf", "arial.ttf", "tahoma.ttf"]);
    let semi = add("semi", &["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]);
    let bold = add("bold", &["segoeuib.ttf", "seguisb.ttf", "arialbd.ttf"]);
    let mono = add("mono", &["CascadiaMono.ttf", "consola.ttf", "cour.ttf"]);
    let symbols = add("symbols", &["seguisym.ttf"]);
    let emoji = add("emoji", &["seguiemj.ttf"]);
    // Títulos de música em outros alfabetos
    let asian = add("asian", &["YuGothM.ttc", "msyh.ttc", "malgun.ttf"]);
    let icons = FontData::from_static(lucide_icons::LUCIDE_FONT_BYTES);
    defs.font_data.insert("icon".into(), Arc::new(icons));

    let extra = [("symbols", symbols), ("emoji", emoji), ("asian", asian), ("icon", true)];
    let list = |first: &str, has: bool| {
        let mut l = vec![];
        if has {
            l.push(first.to_owned());
        }
        if first != "normal" && normal {
            l.push("normal".into());
        }
        l.extend(extra.iter().filter(|e| e.1).map(|e| e.0.to_owned()));
        l
    };
    defs.families.insert(FontFamily::Proportional, list("normal", normal));
    defs.families.insert(FontFamily::Name("semi".into()), list("semi", semi));
    defs.families.insert(FontFamily::Name("bold".into()), list("bold", bold));
    defs.families.insert(FontFamily::Monospace, list("mono", mono));
    defs.families.insert(FontFamily::Name("icon".into()), vec!["icon".into()]);
    ctx.set_fonts(defs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_hsv_round_trip() {
        for hex in ["#3c3c4c", "#ff0000", "#00ff00", "#1240fe", "#000000", "#ffffff"] {
            let rgb = parse_hex(hex).unwrap();
            assert_eq!(to_hex(rgb), hex);
            let (h, s, v) = rgb_to_hsv(rgb);
            assert_eq!(hsv_to_rgb(h, s, v), rgb);
        }
        assert_eq!(parse_hex("#ação"), None);
        assert_eq!(parse_hex("nada"), None);
    }

    /// Texto branco precisa de um vidro escuro atrás, e texto preto de um claro.
    #[test]
    fn tints_stay_on_the_readable_side() {
        for g in presets() {
            let (a, b) = colors(&g, false);
            assert!(luma(a) < 0.5 && luma(b) < 0.5, "{:?} claro demais no modo escuro", g.name);
            let (a, b) = colors(&g, true);
            assert!(luma(a) > 0.7 && luma(b) > 0.7, "{:?} escuro demais no modo claro", g.name);
        }
    }

    #[test]
    fn text_on_accents_has_contrast() {
        assert_eq!(on(accent_of("amarelo")), Color32::from_rgb(16, 16, 20));
        assert_eq!(on(accent_of("roxo")), Color32::WHITE);
    }
}
