//! Aba Ações: a grade de atalhos e os seus apps.
use super::stem;
use crate::config::action;
use crate::core::Core;
use crate::theme::{Weight, ink};
use crate::ui::widgets::*;
use egui::{Align, Color32, Image, Rect, Ui, Vec2, pos2, vec2};

const COLS: usize = 4;
const CELL: f32 = 86.0;
const APP: f32 = 74.0;

#[derive(Default)]
pub struct Page;

impl Page {
    pub fn size(&self, core: &Core) -> Vec2 {
        let rows = core.cfg.actions.len().div_ceil(COLS).max(1) as f32;
        let apps = if core.cfg.apps.is_empty() { 0.0 } else { APP + 18.0 };
        vec2(560.0, (54.0 + rows * CELL - 8.0 + apps + 22.0).min(480.0))
    }

    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        let rows = core.cfg.actions.len().div_ceil(COLS).max(1) as f32;
        let has_apps = !core.cfg.apps.is_empty();
        let bottom = r.bottom() - if has_apps { APP + 14.0 } else { 0.0 };
        let view = Rect::from_min_max(r.min, pos2(r.right(), bottom));
        if core.cfg.actions.is_empty() {
            empty(ui, view, Icon::LayoutGrid, "Nenhuma ação escolhida", "Escolha as suas em Ajustes › Ações");
        }
        scroll(ui, view, "acoes", rows * CELL - 8.0, |ui, c| {
            let w = (c.width() + 8.0) / COLS as f32 - 8.0;
            for (i, id) in core.cfg.actions.clone().iter().enumerate() {
                let Some(a) = action(id) else { continue };
                let (col, row) = ((i % COLS) as f32, (i / COLS) as f32);
                let b = rect(c.left() + col * (w + 8.0), c.top() + row * CELL, w, CELL - 8.0);
                let on = core.action_on(id);
                let icon = match id.as_str() {
                    "record" if on => Icon::CircleStop,
                    "mic" if on => Icon::MicOff,
                    _ => a.2,
                };
                if tile(ui, b, id, icon, core.action_label(id), on) {
                    core.run(a.0);
                }
            }
        });
        if has_apps {
            self.apps(ui, rect(r.left(), r.bottom() - APP, r.width(), APP), core);
        }
    }

    fn apps(&self, ui: &Ui, r: Rect, core: &mut Core) {
        hairline(ui, r.left(), r.right(), r.top() - 6.0);
        let step = 70.0;
        for (i, path) in core.cfg.apps.clone().iter().take((r.width() / step) as usize).enumerate() {
            let cell = rect(r.left() + i as f32 * step, r.top() + 4.0, step - 4.0, r.height() - 6.0);
            let resp = hit(ui, cell, path, true);
            let hot = ease(ui, resp.id, resp.hovered(), 0.14);
            let down = ease(ui, resp.id.with("aperta"), resp.is_pointer_button_down_on(), 0.08);
            ui.painter().rect_filled(cell, 14.0, ink(0.09 * hot));
            let c = pos2(cell.center().x, cell.top() + 25.0 - 1.5 * hot);
            let side = 36.0 * (1.0 - 0.08 * down);
            match core.apps.icon(ui.ctx(), path) {
                Some(tex) => Image::new((tex, Vec2::splat(side)))
                    .tint(Color32::WHITE.gamma_multiply(ui.opacity()))
                    .paint_at(ui, Rect::from_center_size(c, Vec2::splat(side))),
                None => icon(ui, Icon::AppWindow, c, 24.0, ink(0.7)),
            }
            text(ui, rect(cell.left() + 2.0, cell.bottom() - 19.0, cell.width() - 4.0, 16.0), Align::Center, stem(path), 11.0, Weight::Normal, ink(0.75));
            if resp.clicked() {
                core.open(path);
            }
        }
    }
}
