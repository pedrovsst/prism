//! Aba Bandeja: solte arquivos na ilha e arraste para fora quando precisar.
use super::file_name;
use crate::core::Core;
use crate::services::shelf;
use crate::theme::{Weight, accent, ink};
use crate::ui::widgets::*;
use egui::{Align, Color32, CursorIcon, Image, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

const COLS: usize = 5;
const CELL: Vec2 = vec2(102.0, 104.0);

#[derive(Default)]
pub struct Page;

impl Page {
    pub fn size(&self, core: &Core) -> Vec2 {
        let rows = core.shelf.files.len().div_ceil(COLS).clamp(1, 3) as f32;
        let h = if core.shelf.files.is_empty() { 150.0 } else { rows * (CELL.y + 8.0) + 44.0 };
        vec2(580.0, 54.0 + h + 24.0)
    }

    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core, hot: bool) {
        let t = ease(ui, ui.scope_id().with("arrastando"), hot, 0.18);
        if core.shelf.files.is_empty() || t > 0.01 {
            // Tracejado que acende quando um arquivo passa por cima
            let zone = r.shrink(1.0 - 3.0 * t);
            ui.painter().rect_filled(zone, 22.0, accent(0.16 * t));
            let color = ink(0.28).lerp_to_gamma(accent(1.0), t);
            let dash = Shape::dashed_line(&outline(zone, 22.0), Stroke::new(1.5 + t, color), 7.0, 6.0);
            ui.painter().extend(dash);
        }
        if core.shelf.files.is_empty() || hot {
            let (a, b) = if hot { ("Pode soltar", "O arquivo continua no lugar dele") } else { ("Arraste arquivos para cá", "Depois é só arrastar para onde precisar") };
            return empty(ui, r, if hot { Icon::Download } else { Icon::Inbox }, a, b);
        }

        let head = rect(r.left(), r.top(), r.width(), 32.0);
        let n = core.shelf.files.len();
        text(ui, head, Align::LEFT, &format!("{n} {}", if n == 1 { "arquivo" } else { "arquivos" }), 13.0, Weight::Semi, ink(0.75));
        let (cw, lw) = (button_width(ui, Some(Icon::Copy), "Copiar todos"), button_width(ui, Some(Icon::Trash2), "Esvaziar"));
        if button(ui, rect(head.right() - lw, head.top(), lw, 32.0), "esvaziar", Some(Icon::Trash2), "Esvaziar", Kind::Glass, true) {
            core.shelf.clear();
            return core.say(Icon::Inbox, "Bandeja vazia. Os arquivos não foram apagados");
        }
        if button(ui, rect(head.right() - lw - 8.0 - cw, head.top(), cw, 32.0), "copiar", Some(Icon::Copy), "Copiar todos", Kind::Glass, true) {
            match shelf::copy_files(&core.shelf.files) {
                Ok(()) => core.say(Icon::Check, "Copiados. Cole em qualquer pasta"),
                Err(e) => core.say(Icon::TriangleAlert, format!("Não consegui copiar: {}", e.message())),
            }
        }

        let view = Rect::from_min_max(pos2(r.left(), r.top() + 44.0), r.max);
        let files = core.shelf.files.clone();
        let rows = files.len().div_ceil(COLS) as f32;
        scroll(ui, view, "arquivos", rows * (CELL.y + 8.0), |ui, c| {
            for (i, f) in files.iter().enumerate() {
                let at = c.min + vec2((i % COLS) as f32 * (CELL.x + 6.0), (i / COLS) as f32 * (CELL.y + 8.0));
                self.file(ui, Rect::from_min_size(at, CELL), f, core);
            }
        });
    }

    fn file(&self, ui: &Ui, r: Rect, path: &str, core: &mut Core) {
        let resp = ui.interact(r, ui.scope_id().with(path), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
        let hot = ease(ui, resp.id.with("hover"), resp.contains_pointer(), 0.12);
        ui.painter().rect(r, 16.0, ink(0.05 + 0.06 * hot), Stroke::new(1.0, ink(0.05)), egui::StrokeKind::Inside);
        let c = pos2(r.center().x, r.top() + 41.0);
        match core.apps.thumb(ui.ctx(), path) {
            Some(tex) => {
                let size = ui.ctx().tex_manager().read().meta(tex).map_or([1, 1], |m| m.resolution);
                let k = 58.0 / size[0].max(size[1]) as f32;
                let size = vec2(size[0] as f32, size[1] as f32) * k;
                Image::new((tex, size)).corner_radius(6.0).tint(Color32::WHITE.gamma_multiply(ui.opacity())).paint_at(ui, Rect::from_center_size(c, size));
            }
            None => icon(ui, Icon::File, c, 30.0, ink(0.6)),
        }
        text(ui, rect(r.left() + 7.0, r.bottom() - 26.0, r.width() - 14.0, 18.0), Align::Center, file_name(path), 11.5, Weight::Normal, ink(0.88));
        if hot > 0.05 && icon_button_color(ui, pos2(r.right() - 14.0, r.top() + 14.0), 13.0, ("tirar", path.to_owned()), Icon::X, "Tirar da bandeja", ink(0.8 * hot), true) {
            return core.shelf.remove(path);
        }
        if resp.drag_started() {
            core.drag_out = Some(vec![path.into()]);
        } else if resp.clicked() {
            core.open(path);
        }
    }
}

/// Contorno arredondado como lista de pontos, para o tracejado.
fn outline(r: Rect, radius: f32) -> Vec<egui::Pos2> {
    let corners = [
        (pos2(r.right() - radius, r.top() + radius), -90.0_f32),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
        (pos2(r.left() + radius, r.top() + radius), 180.0),
    ];
    let mut pts: Vec<_> = corners
        .iter()
        .flat_map(|(c, a)| (0..=8).map(move |i| *c + Vec2::angled((a + 90.0 * i as f32 / 8.0).to_radians()) * radius))
        .collect();
    pts.push(pts[0]);
    pts
}
