//! Componentes interativos, posicionados por retângulo. Vidro nos controles, véu liso nos grupos.
use super::anim::ease_out;
use super::glass::{self, Drop};
use crate::theme::{self, Rgb, Weight, accent, font, icon_font, ink, rgba};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Galley, Id, Pos2, Rect, Response, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, pos2, vec2,
};
pub use lucide_icons::Icon;
use std::sync::Arc;

/// O que serve de identificador para um componente dentro da tela atual.
pub trait Key: std::hash::Hash + std::fmt::Debug {}
impl<T: std::hash::Hash + std::fmt::Debug> Key for T {}

/// Retângulo a partir do canto e do tamanho.
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// Anima um valor até o alvo, com desaceleração.
pub fn ease(ui: &Ui, id: Id, on: bool, secs: f32) -> f32 {
    let secs = if motion(ui) { secs } else { 0.0 };
    ease_out(ui.ctx().animate_bool_with_time(id, on, secs))
}

fn motion_id() -> Id {
    Id::unique("movimento")
}

/// Liga ou desliga as animações de todos os componentes.
pub fn set_motion(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(motion_id(), on));
}

pub fn motion(ui: &Ui) -> bool {
    ui.ctx().data(|d| d.get_temp(motion_id())).unwrap_or(true)
}

// ---------- texto e ícones ----------

pub fn layout(ui: &Ui, s: &str, font: FontId, color: Color32, width: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(s.to_owned(), TextFormat::simple(font, color));
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

/// Texto numa linha só, centralizado na vertical e cortado com "…" se não couber.
pub fn text(ui: &Ui, r: Rect, align: Align, s: &str, size: f32, w: Weight, color: Color32) {
    text_font(ui, r, align, s, font(size, w), color);
}

pub fn text_font(ui: &Ui, r: Rect, align: Align, s: &str, font: FontId, color: Color32) {
    let galley = layout(ui, s, font, color, r.width(), 1);
    let pos = Align2([align, Align::Center]).align_size_within_rect(galley.size(), r).min;
    ui.painter().galley(pos, galley, color);
}

pub fn text_width(ui: &Ui, s: &str, size: f32, w: Weight) -> f32 {
    layout(ui, s, font(size, w), Color32::WHITE, f32::INFINITY, 1).size().x
}

/// Título comprido que não cabe: passa devagar, volta e espera.
pub fn marquee(ui: &Ui, r: Rect, s: &str, size: f32, w: Weight, color: Color32) {
    let full = text_width(ui, s, size, w);
    let extra = full - r.width();
    if extra <= 1.0 || !motion(ui) {
        return text(ui, r, Align::LEFT, s, size, w, color);
    }
    let (wait, go) = (2.2, extra / 28.0);
    let t = (ui.input(|i| i.time) as f32) % (2.0 * (wait + go));
    let k = if t < wait {
        0.0
    } else if t < wait + go {
        (t - wait) / go
    } else if t < 2.0 * wait + go {
        1.0
    } else {
        1.0 - (t - 2.0 * wait - go) / go
    };
    let k = k * k * (3.0 - 2.0 * k);
    let galley = layout(ui, s, font(size, w), color, f32::INFINITY, 1);
    let y = r.center().y - galley.size().y / 2.0;
    let clip = ui.clip_rect().intersect(r);
    ui.painter().with_clip_rect(clip).galley(pos2(r.left() - extra * k, y), galley, color);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(if k > 0.0 && k < 1.0 { 16 } else { 100 }));
}

pub fn title(ui: &Ui, r: Rect, s: &str) {
    text(ui, r, Align::LEFT, s, 15.0, Weight::Semi, ink(1.0));
}

pub fn label(ui: &Ui, r: Rect, s: &str) {
    text(ui, r, Align::LEFT, s, 13.0, Weight::Normal, ink(0.95));
}

pub fn hint(ui: &Ui, r: Rect, s: &str) {
    text(ui, r, Align::LEFT, s, 12.0, Weight::Normal, ink(0.58));
}

pub fn icon(ui: &Ui, i: Icon, center: Pos2, size: f32, color: Color32) {
    ui.painter().text(center, Align2::CENTER_CENTER, i.unicode(), icon_font(size), color);
}

/// Símbolos cheios do player.
#[derive(Clone, Copy, PartialEq)]
pub enum Solid {
    Play,
    Pause,
    Prev,
    Next,
}

/// `t` de 0 a 1 serve para a troca suave entre tocar e pausar.
pub fn solid_icon(ui: &Ui, s: Solid, c: Pos2, size: f32, color: Color32) {
    let k = size / 24.0;
    let p = ui.painter();
    let poly = |pts: &[(f32, f32)]| {
        // O traço da mesma cor arredonda os cantos
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| c + vec2(x - 12.0, y - 12.0) * k).collect();
        p.add(Shape::convex_polygon(pts, color, Stroke::new(2.4 * k, color)));
    };
    match s {
        Solid::Play => poly(&[(7.4, 4.6), (19.6, 12.0), (7.4, 19.4)]),
        Solid::Pause => {
            for x in [5.2, 14.2] {
                let r = Rect::from_min_size(c + vec2(x - 12.0, 3.2 - 12.0) * k, vec2(4.8, 17.6) * k);
                p.rect_filled(r, 1.7 * k, color);
            }
        }
        Solid::Prev => {
            poly(&[(11.0, 6.4), (11.0, 17.6), (3.2, 12.0)]);
            poly(&[(20.8, 6.4), (20.8, 17.6), (13.0, 12.0)]);
        }
        Solid::Next => {
            poly(&[(3.2, 6.4), (11.0, 12.0), (3.2, 17.6)]);
            poly(&[(13.0, 6.4), (20.8, 12.0), (13.0, 17.6)]);
        }
    }
}

// ---------- superfícies ----------

/// Fundo liso de um grupo de coisas. O vidro fica só nos controles.
pub fn group(ui: &Ui, r: Rect, radius: f32) {
    ui.painter().rect(r, radius, fill(0.055), Stroke::new(1.0, ink(0.05)), StrokeKind::Inside);
}

/// Véu para grupos e linhas: escurece um pouco o vidro claro e clareia o escuro.
pub fn fill(a: f32) -> Color32 {
    ink(a)
}

/// Linha fina entre itens de uma lista.
pub fn hairline(ui: &Ui, x0: f32, x1: f32, y: f32) {
    ui.painter().line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(0.7, ink(0.10)));
}

pub fn drop(ui: &Ui, r: Rect, radius: f32, d: Drop) {
    let d = Drop { opacity: d.opacity * ui.opacity(), ..d };
    ui.painter().add(glass::drop(r, radius, &theme::current(), d));
}

/// Aviso de lista vazia.
pub fn empty(ui: &Ui, r: Rect, i: Icon, head: &str, body: &str) {
    let c = r.center();
    icon(ui, i, c - vec2(0.0, 26.0), 28.0, ink(0.32));
    text(ui, rect(r.left(), c.y - 4.0, r.width(), 20.0), Align::Center, head, 13.5, Weight::Semi, ink(0.8));
    text(ui, rect(r.left(), c.y + 16.0, r.width(), 18.0), Align::Center, body, 12.0, Weight::Normal, ink(0.5));
}

// ---------- botões ----------

/// Área clicável. Desligada, não reage nem muda o cursor.
pub fn hit(ui: &Ui, r: Rect, id: impl Key, enabled: bool) -> Response {
    let resp = ui.interact(r, ui.scope_id().with(Id::unique(id)), if enabled { Sense::click() } else { Sense::hover() });
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// Mouse em cima e apertado, de 0 a 1, já animados.
fn feel(ui: &Ui, resp: &Response, enabled: bool) -> (f32, f32) {
    let hot = ease(ui, resp.id.with("hover"), enabled && resp.hovered(), 0.14);
    let down = ease(ui, resp.id.with("aperta"), enabled && resp.is_pointer_button_down_on(), 0.09);
    (hot, down)
}

fn squeeze(r: Rect, down: f32) -> Rect {
    // Encolhe no máximo 3 px, para botões grandes não darem um salto
    let by = (r.width().min(r.height()) * 0.04).min(3.0) * down;
    r.shrink(by)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Glass,
    /// A ação principal: uma só por tela
    Primary,
    Danger,
    /// Sem fundo até o mouse passar
    Plain,
    /// Escolhido
    On,
}

/// Botão de vidro com texto, ícone ou os dois.
pub fn button(ui: &Ui, r: Rect, id: impl Key, i: Option<Icon>, s: &str, kind: Kind, enabled: bool) -> bool {
    let resp = hit(ui, r, id, enabled);
    let (hot, down) = feel(ui, &resp, enabled);
    let r = squeeze(r, down);
    let a = if enabled { 1.0 } else { 0.4 };
    let radius = r.height().min(r.width()) / 2.0;
    let (veil, fill, color): (f32, Option<Rgb>, Color32) = match kind {
        Kind::Glass => (0.09 + 0.08 * hot, None, ink(0.95 * a)),
        Kind::On => (0.24 + 0.05 * hot, None, ink(a)),
        Kind::Plain => (0.0, None, ink((0.62 + 0.38 * hot) * a)),
        Kind::Primary => (0.0, Some(theme::accent_rgb()), theme::on(theme::accent_rgb())),
        Kind::Danger => (0.09, Some(theme::RED), Color32::WHITE),
    };
    if kind == Kind::Plain {
        ui.painter().rect_filled(r, radius, ink(0.10 * hot));
    } else {
        let fill = fill.map(|c| (c, (0.82 + 0.12 * hot) * a));
        drop(ui, r, radius, Drop { veil, see: 0.55, shine: 1.0 * a, fill, opacity: 1.0 });
    }
    let color = if enabled { color } else { color.gamma_multiply(0.6) };
    match (i, s) {
        (Some(i), "") => icon(ui, i, r.center(), (r.height() * 0.48).clamp(13.0, 20.0), color),
        (Some(i), s) => {
            let w = text_width(ui, s, 12.5, Weight::Semi).min(r.width() - 34.0);
            let x = r.center().x - (w + 20.0) / 2.0;
            icon(ui, i, pos2(x + 7.0, r.center().y), 14.0, color);
            text(ui, rect(x + 20.0, r.top(), w + 2.0, r.height()), Align::LEFT, s, 12.5, Weight::Semi, color);
        }
        (None, s) => text(ui, r.shrink2(vec2(6.0, 0.0)), Align::Center, s, 12.5, Weight::Semi, color),
    }
    resp.clicked()
}

/// Largura que um botão precisa para o texto.
pub fn button_width(ui: &Ui, i: Option<Icon>, s: &str) -> f32 {
    (text_width(ui, s, 12.5, Weight::Semi) + if i.is_some() { 48.0 } else { 30.0 }).ceil()
}

/// Ícone clicável sem fundo; o mouse acende um círculo suave.
pub fn icon_button(ui: &Ui, c: Pos2, size: f32, id: impl Key, i: Icon, tip: &str, alpha: f32) -> bool {
    icon_button_color(ui, c, size, id, i, tip, ink(alpha), true)
}

#[allow(clippy::too_many_arguments)]
pub fn icon_button_color(
    ui: &Ui,
    c: Pos2,
    size: f32,
    id: impl Key,
    i: Icon,
    tip: &str,
    color: Color32,
    enabled: bool,
) -> bool {
    let r = Rect::from_center_size(c, Vec2::splat(size + 14.0));
    let resp = hit(ui, r, id, enabled);
    let (hot, down) = feel(ui, &resp, enabled);
    if hot > 0.0 {
        ui.painter().circle_filled(c, r.width() / 2.0 - 1.0 - down, ink(0.11 * hot));
    }
    let lit = ink(1.0);
    let color = if enabled { color.lerp_to_gamma(lit, hot * 0.6) } else { color.gamma_multiply(0.4) };
    icon(ui, i, c, size * (1.0 - 0.08 * down), color);
    tooltip(ui, &resp, tip);
    resp.clicked()
}

/// Botão do player, com símbolo cheio.
pub fn solid_button(ui: &Ui, c: Pos2, size: f32, id: impl Key, s: Solid, alpha: f32) -> bool {
    let resp = hit(ui, Rect::from_center_size(c, Vec2::splat(size + 20.0)), id, true);
    let (hot, down) = feel(ui, &resp, true);
    if hot > 0.0 {
        ui.painter().circle_filled(c, (size + 20.0) / 2.0, ink(0.09 * hot));
    }
    solid_icon(ui, s, c, size * (1.0 - 0.14 * down), ink(alpha + (1.0 - alpha) * hot));
    resp.clicked()
}

/// Bloco grande: ícone em cima, nome embaixo.
pub fn tile(ui: &Ui, r: Rect, id: impl Key, i: Icon, s: &str, on: bool) -> bool {
    let resp = hit(ui, r, id, true);
    let (hot, down) = feel(ui, &resp, true);
    let r = squeeze(r, down);
    let fill = on.then(|| (theme::accent_rgb(), 0.85));
    drop(ui, r, 18.0, Drop { veil: 0.065 + 0.07 * hot, see: 0.4, shine: 0.75 + 0.35 * hot, fill, opacity: 1.0 });
    let color = if on { theme::on(theme::accent_rgb()) } else { ink(0.95) };
    icon(ui, i, pos2(r.center().x, r.top() + r.height() * 0.38 - 1.5 * hot), 20.0, color);
    let line = rect(r.left() + 6.0, r.bottom() - 27.0, r.width() - 12.0, 17.0);
    text(ui, line, Align::Center, s, 11.5, Weight::Normal, if on { color } else { ink(0.78) });
    resp.clicked()
}

/// Nome curto que aparece embaixo do ícone depois de um instante com o mouse parado.
pub fn tooltip(ui: &Ui, resp: &Response, s: &str) {
    if s.is_empty() || !resp.hovered() {
        return;
    }
    let id = resp.id.with("dica");
    let now = ui.input(|i| i.time);
    let since: f64 = ui.ctx().data_mut(|d| {
        let last: Option<(f64, f64)> = d.get_temp(id);
        // Conta de novo se o mouse saiu e voltou
        let start = last.filter(|(_, seen)| now - seen < 0.25).map_or(now, |(start, _)| start);
        d.insert_temp(id, (start, now));
        start
    });
    let age = (now - since) as f32;
    if age < 0.45 {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        return;
    }
    ui.ctx().data_mut(|d| d.insert_temp(Id::unique("dica-atual"), (resp.rect, s.to_owned(), ease_out((age - 0.45) / 0.14), now)));
    if age < 0.6 {
        ui.ctx().request_repaint();
    }
}

/// Desenha a dica pedida neste quadro, por cima de tudo. `inside` é a área visível da ilha.
pub fn draw_tooltip(ui: &Ui, inside: Rect) {
    let now = ui.input(|i| i.time);
    let tip: Option<(Rect, String, f32, f64)> = ui.ctx().data(|d| d.get_temp(Id::unique("dica-atual")));
    let Some((at, s, k, _)) = tip.filter(|t| t.3 == now) else { return };
    let w = text_width(ui, &s, 11.5, Weight::Normal) + 20.0;
    let mut r = Rect::from_center_size(pos2(at.center().x, at.bottom() + 15.0 - 3.0 * (1.0 - k)), vec2(w, 23.0));
    if r.bottom() > inside.bottom() - 4.0 {
        r = r.translate(vec2(0.0, at.top() - 15.0 - r.center().y));
    }
    let dx = (inside.left() + 6.0 - r.left()).max(0.0) + (inside.right() - 6.0 - r.right()).min(0.0);
    let r = r.translate(vec2(dx, 0.0));
    let back = theme::mix(theme::current().tint, if theme::current().light { [255; 3] } else { [44; 3] }, 0.6);
    ui.painter().rect(r, 11.5, rgba(back, 0.97 * k), Stroke::new(1.0, ink(0.14 * k)), StrokeKind::Inside);
    text(ui, r, Align::Center, &s, 11.5, Weight::Normal, ink(0.95 * k));
}

// ---------- escolhas ----------

/// Interruptor no estilo iOS (44 x 26), alinhado à direita de `r`. Devolve true se mudou.
pub fn toggle(ui: &Ui, r: Rect, id: impl Key, on: &mut bool) -> bool {
    let full = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(44.0, 26.0));
    let resp = hit(ui, full, id, true);
    if resp.clicked() {
        *on = !*on;
    }
    let t = ease(ui, resp.id, *on, 0.22);
    let (_, down) = feel(ui, &resp, true);
    let r = full.shrink(1.0);
    let off = ink(0.17);
    ui.painter().rect_filled(r, r.height() / 2.0, off.lerp_to_gamma(accent(1.0), t));
    // O puxador estica enquanto está apertado
    let (kh, kw) = (r.height() - 4.0, r.height() - 4.0 + 5.0 * down);
    let x = r.left() + 2.0 + (r.width() - 4.0 - kw) * t;
    let knob = rect(x, r.top() + 2.0, kw, kh);
    ui.painter().rect_filled(knob.translate(vec2(0.0, 1.0)).expand(0.5), kh / 2.0, Color32::from_black_alpha(46));
    ui.painter().rect_filled(knob, kh / 2.0, Color32::WHITE);
    resp.clicked()
}

/// Escolha entre poucas opções, com um puxador de vidro que desliza.
pub fn segmented(ui: &Ui, r: Rect, id: impl Key, options: &[&str], at: &mut usize) -> bool {
    let base = Id::unique(id);
    ui.painter().rect_filled(r, r.height() / 2.0, ink(0.08));
    let w = (r.width() - 4.0) / options.len() as f32;
    let secs = if motion(ui) { 0.22 } else { 0.0 };
    let x = ui.ctx().animate_value_with_time(ui.scope_id().with(base.with("puxador")), *at as f32, secs);
    let thumb = rect(r.left() + 2.0 + x * w, r.top() + 2.0, w, r.height() - 4.0);
    drop(ui, thumb, thumb.height() / 2.0, Drop { veil: 0.2, see: 0.5, shine: 1.0, fill: None, opacity: 1.0 });
    let mut changed = false;
    for (i, s) in options.iter().enumerate() {
        let cell = rect(r.left() + 2.0 + i as f32 * w, r.top(), w, r.height());
        let resp = hit(ui, cell, base.with(i), true);
        let on = i == *at;
        let a = if on { 1.0 } else if resp.hovered() { 0.85 } else { 0.62 };
        text(ui, cell, Align::Center, s, 12.0, if on { Weight::Semi } else { Weight::Normal }, ink(a));
        if resp.clicked() && !on {
            *at = i;
            changed = true;
        }
    }
    changed
}

pub struct Drag {
    pub changed: bool,
    pub released: bool,
    /// Mouse em cima ou arrastando
    pub hot: bool,
    pub held: bool,
}

const PAD: f32 = 7.0;

/// Arraste horizontal de 0 a 1, sem desenho. A roda do mouse também muda o valor.
pub fn drag(ui: &Ui, r: Rect, id: impl Key, value: &mut f32, enabled: bool, pad: f32) -> Drag {
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let resp = ui.interact(r, ui.scope_id().with(Id::unique(id)), sense);
    let held = enabled && resp.is_pointer_button_down_on();
    let released = resp.drag_stopped() || resp.clicked();
    let old = *value;
    if held || released {
        if let Some(p) = resp.interact_pointer_pos() {
            *value = ((p.x - r.left() - pad) / (r.width() - 2.0 * pad).max(1.0)).clamp(0.0, 1.0);
        }
    }
    let hot = enabled && (held || resp.hovered());
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    Drag { changed: *value != old, released, hot, held }
}

/// Barra fina de 0 a 1. A gota aparece com o mouse em cima.
pub fn slider(ui: &Ui, r: Rect, id: impl Key + Clone, value: &mut f32, enabled: bool) -> bool {
    let key = ui.scope_id().with(Id::unique(id.clone())).with("quente");
    let d = drag(ui, r, id, value, enabled, PAD);
    let hot = ease(ui, key, d.hot, 0.14);
    let (y, x0, x1) = (r.center().y, r.left() + PAD, r.right() - PAD);
    let x = x0 + (x1 - x0) * value.clamp(0.0, 1.0);
    let h = 2.0 + hot;
    let bar = |to: f32, c: Color32| {
        ui.painter().rect_filled(Rect::from_min_max(pos2(x0, y - h), pos2(to, y + h)), h, c);
    };
    bar(x1, ink(0.17));
    bar(x, ink(if enabled { 0.95 } else { 0.3 }));
    if hot > 0.01 {
        let k = Rect::from_center_size(pos2(x, y), vec2(18.0 + 6.0 * d.held as u8 as f32, 15.0) * (0.5 + 0.5 * hot));
        ui.painter().rect_filled(k.translate(vec2(0.0, 1.0)).expand(0.5), k.height() / 2.0, Color32::from_black_alpha((60.0 * hot) as u8));
        ui.painter().rect_filled(k, k.height() / 2.0, Color32::WHITE.gamma_multiply(hot));
    }
    d.changed
}

/// Cápsula grossa de volume, como na Central de Controle. `meter` é o som saindo agora.
pub fn fader(ui: &Ui, r: Rect, id: impl Key, value: &mut f32, meter: f32, muted: bool, enabled: bool) -> Drag {
    let d = drag(ui, r, id, value, enabled, 0.0);
    let radius = r.height() / 2.0;
    ui.painter().rect_filled(r, radius, ink(0.09 + 0.03 * d.hot as u8 as f32));
    let a = if muted || !enabled { 0.16 } else { 0.34 };
    let level = |frac: f32, c: Color32| {
        let w = r.width() * frac.clamp(0.0, 1.0);
        if w > 0.5 {
            // Recorta uma cápsula inteira: a ponta fica reta, como um líquido num tubo
            let clip = Rect::from_min_size(r.min, vec2(w, r.height())).intersect(ui.clip_rect());
            ui.painter().with_clip_rect(clip).rect_filled(r, radius, c);
        }
    };
    level(*value, ink(a));
    if !muted {
        level(*value * meter, accent(0.55));
    }
    let x = r.left() + r.width() * value.clamp(0.0, 1.0);
    if enabled && x > r.left() + 4.0 {
        let k = 0.45 + 0.5 * d.hot as u8 as f32;
        ui.painter().rect_filled(Rect::from_center_size(pos2(x - 5.0, r.center().y), vec2(3.0, r.height() * 0.42)), 1.5, ink(k));
    }
    d
}

/// Bolinha de cor. A escolhida ganha um anel.
pub fn swatch(ui: &Ui, c: Pos2, id: impl Key, color: Rgb, on: bool, tip: &str) -> bool {
    let resp = hit(ui, Rect::from_center_size(c, Vec2::splat(28.0)), id, true);
    let (hot, down) = feel(ui, &resp, true);
    let t = ease(ui, resp.id, on, 0.18);
    ui.painter().circle_filled(c, 9.0 + hot - down, theme::solid(color));
    if t > 0.0 {
        ui.painter().circle_stroke(c, 10.0 + 3.0 * t, Stroke::new(2.0, ink(0.9 * t)));
    }
    tooltip(ui, &resp, tip);
    resp.clicked()
}

/// Campo de texto de uma linha em cápsula. Devolve true quando o usuário aperta Enter.
#[allow(clippy::too_many_arguments)]
pub fn input(ui: &mut Ui, r: Rect, id: &str, i: Option<Icon>, value: &mut String, placeholder: &str, enabled: bool, secret: bool) -> bool {
    let id = ui.scope_id().with(id);
    let focused = ui.memory(|m| m.has_focus(id));
    let t = ease(ui, id.with("foco"), focused, 0.15);
    ui.painter().rect(
        r,
        (r.height() / 2.0).min(18.0),
        ink(0.075 + 0.03 * t),
        Stroke::new(1.0 + 0.4 * t, ink(0.10).lerp_to_gamma(accent(0.9), t)),
        StrokeKind::Inside,
    );
    let left = if let Some(i) = i {
        icon(ui, i, pos2(r.left() + 19.0, r.center().y), 15.0, ink(0.55 + 0.35 * t));
        36.0
    } else {
        15.0
    };
    let size = if r.height() > 40.0 { 17.0 } else { 13.0 };
    let edit = TextEdit::singleline(value)
        .id(id)
        .frame(egui::Frame::NONE)
        .interactive(enabled)
        .password(secret)
        .font(font(size, Weight::Normal))
        .text_color(ink(if enabled { 1.0 } else { 0.5 }))
        .hint_text(egui::RichText::new(placeholder).color(ink(0.42)).font(font(size, Weight::Normal)))
        .align(Align2::LEFT_CENTER)
        .margin(egui::Margin::ZERO);
    let area = Rect::from_min_max(pos2(r.left() + left, r.top() + 4.0), pos2(r.right() - 13.0, r.bottom() - 4.0));
    let resp = ui.put(area, edit.desired_width(area.width()));
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if enter {
        ui.memory_mut(|m| m.request_focus(id));
    }
    enter
}

/// Área com rolagem vertical. `height` é a altura do conteúdo; `add` recebe o retângulo dele.
pub fn scroll(ui: &mut Ui, view: Rect, id: &str, height: f32, add: impl FnOnce(&mut Ui, Rect)) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(view).id_salt(id));
    child.set_clip_rect(view.expand2(vec2(3.0, 0.0)).intersect(ui.clip_rect()));
    ScrollArea::vertical().id_salt(id).auto_shrink(false).show(&mut child, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(view.width(), height), Sense::hover());
        let room = if height > view.height() { 10.0 } else { 0.0 };
        add(ui, Rect::from_min_max(r.min, pos2(r.right() - room, r.bottom())));
    });
}

// ---------- gráficos ----------

/// Anel de progresso.
pub fn ring(ui: &Ui, c: Pos2, radius: f32, width: f32, frac: f32, color: Color32, track: Color32) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    ui.painter().circle_stroke(c, radius, Stroke::new(width, track));
    let frac = frac.clamp(0.0, 1.0);
    if frac < 0.002 {
        return;
    }
    let n = ((frac * radius * 1.6).ceil() as usize).max(3);
    let at = |i: usize| c + Vec2::angled(frac * TAU * i as f32 / n as f32 - FRAC_PI_2) * radius;
    ui.painter().add(Shape::line((0..=n).map(at).collect(), Stroke::new(width, color)));
    for i in [0, n] {
        ui.painter().circle_filled(at(i), width / 2.0, color);
    }
}

/// Barrinhas que dançam com a música.
pub fn bars(ui: &Ui, r: Rect, levels: &[f32], color: Color32) {
    let n = levels.len() as f32;
    let w = r.width() / (n * 1.75 - 0.75);
    for (i, l) in levels.iter().enumerate() {
        let h = (r.height() * l.clamp(0.0, 1.0)).max(w);
        let x = r.left() + i as f32 * w * 1.75;
        ui.painter().rect_filled(rect(x, r.center().y - h / 2.0, w, h), w / 2.0, color);
    }
}

/// Gráfico de área com os últimos valores (0 a 1).
pub fn sparkline(ui: &Ui, r: Rect, data: &[f32], color: Rgb) {
    if data.len() < 2 {
        return;
    }
    let step = r.width() / (data.len() - 1) as f32;
    let at = |i: usize| pos2(r.left() + i as f32 * step, r.bottom() - r.height() * data[i].clamp(0.0, 1.0));
    let mut m = egui::Mesh::default();
    for i in 0..data.len() {
        let p = at(i);
        let a = 0.34 * (r.bottom() - p.y) / r.height().max(1.0) + 0.05;
        m.colored_vertex(p, rgba(color, a));
        m.colored_vertex(pos2(p.x, r.bottom()), rgba(color, 0.0));
        if i > 0 {
            let k = i as u32 * 2;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k, k - 1, k + 1);
        }
    }
    ui.painter().add(Shape::mesh(m));
    ui.painter().add(Shape::line((0..data.len()).map(at).collect(), Stroke::new(1.6, theme::solid(color))));
}
