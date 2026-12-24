//! Aba Temas: galeria com prévias de vidro de verdade, ajustes finos e seus temas salvos.
use crate::config::{Config, Glass, Look};
use crate::core::Core;
use crate::theme::{self, ACCENT_COVER, ACCENTS, Rgb, Weight, colors, hsv_to_rgb, ink, presets, rgb_to_hsv, solid, to_hex};
use crate::ui::glass::{self, Anchor};
use crate::ui::widgets::*;
use egui::{Align, Color32, ColorImage, CursorIcon, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, pos2, vec2};
use std::f32::consts::TAU;

const WHEEL: f32 = 112.0;

pub struct Page {
    presets: Vec<Glass>,
    hsv: (f32, f32, f32),
    /// Tema para o qual `hsv` foi calculado
    synced: String,
    wheel: Option<TextureHandle>,
}

/// Roda: o ângulo é o matiz e a distância do centro é a saturação.
fn wheel_image() -> ColorImage {
    let n = WHEEL as usize * 2;
    let r = n as f32 / 2.0;
    let px = (0..n * n)
        .map(|i| {
            let d = vec2((i % n) as f32 + 0.5 - r, (i / n) as f32 + 0.5 - r);
            let edge = (r - d.length()).clamp(0.0, 1.0);
            let hue = (-d.y).atan2(d.x).rem_euclid(TAU) / TAU;
            solid(hsv_to_rgb(hue, (d.length() / r).min(1.0), 1.0)).gamma_multiply(edge)
        })
        .collect();
    ColorImage::new([n, n], px)
}

impl Page {
    pub fn new(_: &Config) -> Self {
        Self { presets: presets(), hsv: (0.0, 0.0, 0.0), synced: String::new(), wheel: None }
    }

    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        let side = 250.0;
        let left = Rect::from_min_max(r.min, pos2(r.right() - side - 16.0, r.bottom()));
        self.gallery(ui, left, core);
        let right = Rect::from_min_max(pos2(r.right() - side, r.top()), r.max);
        group(ui, right, 20.0);
        self.adjust(ui, right.shrink2(vec2(16.0, 10.0)), core);
    }

    fn use_theme(&self, g: &Glass, core: &mut Core) {
        core.cfg.glass_theme = g.clone();
        core.cfg.glass = true;
        core.save_soon();
    }

    fn gallery(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        const COLS: usize = 4;
        let w = (r.width() - 10.0 + 10.0) / COLS as f32 - 10.0;
        let (h, step) = (62.0, 92.0);
        let rows = |n: usize| n.div_ceil(COLS) as f32 * step;
        let n = self.presets.len() + 1;
        let glow = std::array::from_fn(|i| core.track.as_ref().and_then(|t| t.palette.get(i).copied()).unwrap_or(theme::accent_rgb()));
        scroll(ui, r, "galeria", 26.0 + rows(n) + 30.0 + rows(6), |ui, c| {
            title(ui, rect(c.left(), c.top(), c.width(), 18.0), "Temas");
            let cell = |i: usize, y: f32| rect(c.left() + (i % COLS) as f32 * (w + 8.0), y + (i / COLS) as f32 * step, w, h);
            let top = c.top() + 28.0;
            for (i, g) in self.presets.iter().enumerate() {
                let same = core.cfg.glass && core.cfg.glass_theme.name == g.name && core.cfg.glass_theme == *g;
                let light = g.look == Look::Claro;
                if preview(ui, cell(i, top), i, g, light, false, glow, g.name.as_deref().unwrap_or(""), same) {
                    self.use_theme(g, core);
                }
            }
            let flat = Glass { name: Some("Preto".into()), color: "#08080a".into(), color2: Some("#08080a".into()), ..Default::default() };
            if preview(ui, cell(n - 1, top), "preto", &flat, false, true, glow, "Preto liso", !core.cfg.glass) {
                core.cfg.glass_theme = flat;
                core.cfg.glass = false;
                core.save_soon();
            }

            let y = top + rows(n) + 4.0;
            title(ui, rect(c.left(), y, c.width(), 18.0), "Seus temas");
            for i in 0..6 {
                let b = cell(i, y + 28.0);
                match core.cfg.theme_slots[i].clone() {
                    Some(g) => {
                        let name = g.name.clone().unwrap_or(format!("Tema {}", i + 1));
                        if preview(ui, b, ("meu", i), &g, g.look == Look::Claro, false, glow, &name, false) {
                            self.use_theme(&g, core);
                        }
                        if icon_button(ui, b.right_top() + vec2(-12.0, 12.0), 12.0, ("apagar", i), Icon::X, "Apagar", 0.7) {
                            core.cfg.theme_slots[i] = None;
                            core.save_soon();
                        }
                    }
                    None => {
                        let resp = hit(ui, b, ("vazio", i), true);
                        let hot = ease(ui, resp.id, resp.hovered(), 0.14);
                        ui.painter().rect(b, 16.0, ink(0.03 + 0.06 * hot), Stroke::new(1.0, ink(0.14)), StrokeKind::Inside);
                        icon(ui, Icon::Plus, b.center(), 17.0, ink(0.45 + 0.4 * hot));
                        text(ui, rect(b.left(), b.bottom() + 5.0, b.width(), 16.0), Align::Center, "Salvar o atual", 11.0, Weight::Normal, ink(0.45));
                        if resp.clicked() {
                            let g = Glass { name: Some(format!("Tema {}", i + 1)), ..core.cfg.glass_theme.clone() };
                            core.cfg.theme_slots[i] = Some(g);
                            core.save_soon();
                            core.say(Icon::Check, "Tema salvo");
                        }
                    }
                }
            }
        });
    }

    fn adjust(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        let light = theme::current().light;
        let mut g = core.cfg.glass_theme.clone();
        if self.synced != g.color {
            self.synced = g.color.clone();
            self.hsv = rgb_to_hsv(theme::parse_hex(&g.color).unwrap_or_default());
        }
        const SLIDERS: usize = 8;
        let height = 20.0 + 56.0 + 28.0 + WHEEL + 44.0 + 40.0 + SLIDERS as f32 * 40.0;
        scroll(ui, r, "ajustes", height, |ui, c| {
            let mut y = c.top() + 2.0;
            // Cor de destaque
            text(ui, rect(c.left(), y, c.width(), 18.0), Align::LEFT, "Destaque", 12.5, Weight::Semi, ink(0.8));
            y += 34.0;
            let step = c.width() / 5.0;
            for (i, (id, name, color)) in ACCENTS.iter().enumerate() {
                let at = pos2(c.left() + step * (i % 5) as f32 + step / 2.0, y + (i / 5) as f32 * 32.0);
                if swatch(ui, at, id, *color, core.cfg.accent == *id, name) {
                    core.cfg.accent = (*id).into();
                    core.save_soon();
                }
            }
            let at = pos2(c.left() + step * 4.5, y + 32.0);
            let cover: Rgb = core.track.as_ref().and_then(|t| t.tint()).unwrap_or([150, 150, 160]);
            if swatch(ui, at, "capa", cover, core.cfg.accent == ACCENT_COVER, "Cor da capa") {
                core.cfg.accent = ACCENT_COVER.into();
                core.save_soon();
            }
            icon(ui, Icon::Music, at, 10.0, theme::on(cover));
            y += 58.0;

            let mut look = g.look as usize;
            if segmented(ui, rect(c.left(), y, c.width(), 30.0), "claro", &["Escuro", "Claro", "Auto"], &mut look) {
                g.look = [Look::Escuro, Look::Claro, Look::Auto][look];
            }
            y += 42.0;

            // Cor do vidro
            let wheel = rect(c.left(), y, WHEEL, WHEEL);
            let tex = self.wheel.get_or_insert_with(|| ui.ctx().load_texture("roda", wheel_image(), Default::default()));
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(tex.id(), wheel, uv, Color32::WHITE);
            let resp = ui.interact(wheel, ui.scope_id().with("roda"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Crosshair);
            let mut touched = false;
            if resp.is_pointer_button_down_on() || resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let d = p - wheel.center();
                    self.hsv.1 = (d.length() / (WHEEL / 2.0)).min(1.0);
                    self.hsv.0 = (-d.y).atan2(d.x).rem_euclid(TAU) / TAU;
                    self.hsv.2 = self.hsv.2.max(0.16);
                    touched = true;
                }
            }
            let (h, s, v) = self.hsv;
            let mark = wheel.center() + vec2((h * TAU).cos(), -(h * TAU).sin()) * s * (WHEEL / 2.0);
            ui.painter().circle(mark, 6.5, solid(hsv_to_rgb(h, s, v.max(0.5))), Stroke::new(2.0, Color32::WHITE));
            let x = wheel.right() + 14.0;
            let (a, _) = colors(&g, light);
            let sample = rect(x, y + 4.0, c.right() - x, 40.0);
            ui.painter().rect_filled(sample, 12.0, solid(a));
            text(ui, sample, Align::Center, &to_hex(hsv_to_rgb(h, s, v)).to_uppercase(), 12.0, Weight::Semi, theme::on(a));
            text(ui, rect(x, y + 56.0, c.right() - x, 16.0), Align::LEFT, "Brilho da cor", 11.5, Weight::Normal, ink(0.6));
            if slider(ui, rect(x - 7.0, y + 74.0, c.right() - x + 14.0, 20.0), "brilho", &mut self.hsv.2, true) {
                touched = true;
            }
            if touched {
                let c1 = hsv_to_rgb(self.hsv.0, self.hsv.1, self.hsv.2);
                g.color = to_hex(c1);
                g.color2 = Some(to_hex(theme::mix(c1, [0; 3], 0.45)));
                self.synced = g.color.clone();
            }
            y += WHEEL + 16.0;

            for (name, value, max) in [
                ("Cor por cima", &mut g.cover, 1.0),
                ("Desfoque", &mut g.blur, 5.0),
                ("Curvatura da borda", &mut g.bend, 2.0),
                ("Arco-íris na borda", &mut g.prism, 0.4),
                ("Brilho do contorno", &mut g.shine, 2.0),
                ("Ondulação líquida", &mut g.flow, 1.0),
                ("Furta-cor", &mut g.film, 1.0),
                ("Aurora", &mut g.aurora, 1.0),
            ] {
                let mut v = *value / max;
                text(ui, rect(c.left(), y, c.width(), 16.0), Align::LEFT, name, 12.0, Weight::Normal, ink(0.75));
                text(ui, rect(c.left(), y, c.width(), 16.0), Align::RIGHT, &format!("{}%", (v * 100.0).round()), 11.5, Weight::Normal, ink(0.5));
                if slider(ui, rect(c.left() - 7.0, y + 16.0, c.width() + 14.0, 20.0), name, &mut v, true) {
                    *value = (v * max * 1000.0).round() / 1000.0;
                }
                y += 40.0;
            }
        });
        if g != core.cfg.glass_theme {
            // Mexeu num tema pronto: deixa de ser aquele tema
            g.name = None;
            core.cfg.glass_theme = g;
            core.cfg.glass = true;
            core.save_soon();
        }
    }
}

/// Miniatura da ilha com o tema, entortando o que está atrás dela de verdade.
#[allow(clippy::too_many_arguments)]
fn preview(ui: &Ui, r: Rect, id: impl Key, g: &Glass, light: bool, flat: bool, glow: [Rgb; 3], name: &str, on: bool) -> bool {
    let resp = hit(ui, r, id, true);
    let hot = ease(ui, resp.id, resp.hovered(), 0.16);
    let sel = ease(ui, resp.id.with("on"), on, 0.2);
    let mut m = theme::material(g, flat, light, glow);
    // Na miniatura a borda precisa aparecer mais
    m.bend = (m.bend * 1.25).min(2.0);
    let shape = r.shrink(1.5 - 1.5 * hot);
    ui.painter().add(glass::island(shape, 17.0, Anchor::Free, &[], &m, 0.35, ui.opacity()));
    let c = if light { Color32::from_rgb(24, 24, 30) } else { Color32::WHITE };
    ui.painter().rect_filled(rect(shape.left() + 13.0, shape.top() + 14.0, 22.0, 22.0), 7.0, c.gamma_multiply(0.22));
    ui.painter().rect_filled(rect(shape.left() + 43.0, shape.top() + 17.0, shape.width() * 0.34, 5.0), 2.5, c.gamma_multiply(0.85));
    ui.painter().rect_filled(rect(shape.left() + 43.0, shape.top() + 28.0, shape.width() * 0.22, 4.0), 2.0, c.gamma_multiply(0.45));
    ui.painter().rect_filled(rect(shape.left() + 13.0, shape.bottom() - 15.0, shape.width() - 26.0, 3.0), 1.5, c.gamma_multiply(0.3));
    if sel > 0.0 {
        ui.painter().rect_stroke(r.expand(2.0 * sel), 19.0, Stroke::new(2.0, theme::accent(sel)), StrokeKind::Outside);
    }
    let w = if on { Weight::Semi } else { Weight::Normal };
    text(ui, rect(r.left(), r.bottom() + 5.0, r.width(), 16.0), Align::Center, name, 11.5, w, ink(0.6 + 0.4 * sel.max(hot)));
    resp.clicked()
}
