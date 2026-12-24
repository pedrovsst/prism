//! Vidro líquido: descreve cada superfície; quem pinta é o shader em `gfx/shaders.hlsl`.
use crate::theme::Rgb;
use egui::{Pos2, Rect, Shape, Vec2, epaint::PaintCallback};
use std::sync::Arc;

/// Constantes de uma superfície, no mesmo formato do shader.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Pane {
    pub quad: [f32; 4],
    pub body: [f32; 4],
    pub geom: [f32; 4],
    pub bub: [[f32; 4]; 2],
    pub bub_r: [f32; 4],
    pub tint: [f32; 4],
    pub tint2: [f32; 4],
    pub optic: [f32; 4],
    pub look: [f32; 4],
    pub fx: [f32; 4],
    pub glow: [[f32; 4]; 3],
    pub drop: [f32; 4],
    pub fill: [f32; 4],
}

/// O que vale para o quadro inteiro. Posições em pontos.
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub time: f32,
    pub mouse: Pos2,
    pub mouse_on: f32,
    /// x, y, idade em segundos, força
    pub ripples: [[f32; 4]; 4],
    /// Brilho médio do que está atrás, 0 a 1
    pub luma: f32,
}

/// Uma superfície na lista de desenho do egui. As medidas são relativas ao retângulo do callback.
pub struct Draw {
    pane: Pane,
    size: Vec2,
}

impl Draw {
    /// Converte para pixels, já com o deslocamento e a escala que o egui aplicou.
    pub fn resolve(&self, rect: Rect, ppp: f32) -> Pane {
        let k = if self.size.x > 0.0 { rect.width() / self.size.x } else { 1.0 } * ppp;
        let place = |b: [f32; 4]| [rect.min.x * ppp + b[0] * k, rect.min.y * ppp + b[1] * k, b[2] * k, b[3] * k];
        let mut p = self.pane;
        p.quad = place(p.quad);
        p.body = place(p.body);
        p.bub = p.bub.map(place);
        p.geom[0] *= k;
        p.geom[1] *= k;
        (0..3).for_each(|i| p.bub_r[i] *= k);
        p.optic[0] *= k;
        p.optic[1] *= k;
        if p.geom[3] == 0.0 {
            p.drop[0] *= k; // na ilha é uma distância; na gota, uma transparência
        }
        p
    }
}

/// Centro e metade do tamanho, relativos a `o`.
fn boxed(r: Rect, o: Pos2) -> [f32; 4] {
    let c = r.center() - o;
    [c.x, c.y, r.width() / 2.0, r.height() / 2.0]
}

fn rgba(c: Rgb, a: f32) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a]
}

/// Receita do vidro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Sem captura do fundo: só a cor
    pub solid: bool,
    /// Vidro claro com texto escuro
    pub light: bool,
    pub tint: Rgb,
    pub tint2: Rgb,
    /// Quanto a cor cobre o fundo, 0 a 1
    pub cover: f32,
    /// Desvio na borda, 0 a 2
    pub bend: f32,
    /// Separação de cores na borda, 0 a 0.4
    pub prism: f32,
    /// Quanto do fundo nítido aparece na borda
    pub crisp: f32,
    pub saturation: f32,
    pub dim: f32,
    pub shine: f32,
    pub film: f32,
    pub aurora: f32,
    pub flow: f32,
    pub glow: [Rgb; 3],
}

/// Bolha que se solta da ilha: retângulo e raio.
pub type Bubble = (Rect, f32);

/// Curvatura das "orelhas" que ligam a ilha à borda de cima da tela.
pub const EAR: f32 = 11.0;
/// Espaço em volta da ilha para a sombra.
pub const SHADOW: f32 = 40.0;

/// Como a forma se relaciona com a borda de cima da tela.
#[derive(Clone, Copy, PartialEq)]
pub enum Anchor {
    /// Sai da borda, com orelhas
    Top,
    /// Perto da borda: gruda nela como uma gota quando encosta
    Near,
    /// Não tem nada a ver com a borda
    Free,
}

/// Até onde vai a sombra de uma ilha com esta altura: curta na pílula, mais larga no painel.
fn shadow_size(height: f32) -> f32 {
    (10.0 + height * 0.10).clamp(13.0, 26.0)
}

/// Espaço que a janela precisa deixar em volta para a sombra terminar sozinha, sem ser cortada.
pub fn shadow_reach(height: f32) -> f32 {
    shadow_size(height) + 5.0
}

/// O corpo da ilha.
pub fn island(r: Rect, radius: f32, anchor: Anchor, bubbles: &[Bubble], m: &Material, shadow: f32, opacity: f32) -> Shape {
    let mut area = r.expand(SHADOW);
    for (b, _) in bubbles {
        area = area.union(b.expand(SHADOW));
    }
    area.min.y = area.min.y.max(0.0);
    // Preso ao topo, o corpo continua para fora da tela: a borda de cima não aparece
    let body = if anchor == Anchor::Top { Rect::from_min_max(Pos2::new(r.min.x, r.min.y - radius * 2.0 - 8.0), r.max) } else { r };
    let bezel = (radius * 0.62).clamp(5.0, 22.0).min(r.height() * 0.34);
    let mut p = Pane {
        quad: [0.0, 0.0, area.width(), area.height()],
        body: boxed(body, area.min),
        geom: [radius, EAR, (anchor != Anchor::Free) as u8 as f32, 0.0],
        bub_r: [0.0, 0.0, 13.0, bubbles.len().min(2) as f32],
        tint: rgba(m.tint, if m.solid { 1.0 } else { m.cover }),
        tint2: rgba(m.tint2, if m.solid { 1.0 } else { m.cover }),
        optic: [bezel, bezel * 0.6 * m.bend, m.prism, m.crisp],
        look: [m.saturation, m.dim, m.shine, if m.solid { 0.0 } else { 0.075 * m.shine }],
        fx: [m.film, m.aurora, shadow * if m.light { 0.13 } else { 0.19 }, opacity],
        glow: m.glow.map(|c| rgba(c, 1.0)),
        drop: [shadow_size(r.height()), 0.0, m.flow, m.light as u8 as f32],
        ..Default::default()
    };
    for (i, (b, radius)) in bubbles.iter().take(2).enumerate() {
        p.bub[i] = boxed(*b, area.min);
        p.bub_r[i] = *radius;
    }
    shape(area, p)
}

fn shape(area: Rect, pane: Pane) -> Shape {
    PaintCallback { rect: area, callback: Arc::new(Draw { pane, size: area.size() }) }.into()
}

/// Aparência de uma gota de vidro: botões, indicadores e puxadores.
#[derive(Clone, Copy)]
pub struct Drop {
    /// Véu claro, 0 a 1
    pub veil: f32,
    /// Quanto mostra do fundo entortado, 0 a 1
    pub see: f32,
    pub shine: f32,
    /// Cor de destaque e força
    pub fill: Option<(Rgb, f32)>,
    pub opacity: f32,
}

/// Uma gota de vidro por cima do painel.
pub fn drop(r: Rect, radius: f32, m: &Material, d: Drop) -> Shape {
    let area = r.expand(2.0);
    let bezel = (radius * 0.7).clamp(3.0, 14.0).min(r.height().min(r.width()) * 0.42);
    let pane = Pane {
        quad: [0.0, 0.0, area.width(), area.height()],
        body: boxed(r, area.min),
        geom: [radius, 0.0, 0.0, 1.0],
        tint: rgba(m.tint, m.cover * 0.45),
        tint2: rgba(m.tint2, m.cover * 0.45),
        optic: [bezel, bezel * 0.75 * m.bend.max(0.6), m.prism * 1.4, m.crisp],
        look: [m.saturation, m.dim, d.shine, 0.0],
        fx: [m.film * 0.5, 0.0, 0.0, d.opacity],
        drop: [d.veil, if m.solid { 0.0 } else { d.see }, 0.0, m.light as u8 as f32],
        fill: d.fill.map_or([0.0; 4], |(c, a)| rgba(c, a)),
        ..Default::default()
    };
    shape(area, pane)
}
