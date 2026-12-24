//! Aba Copiados: histórico com busca, fixados, links, cores, imagens, arquivos e QR para o celular.
use crate::core::Core;
use crate::services::apps::plain;
use crate::services::capture::make_qr;
use crate::services::clipboard::{Body, Item, Kind as What};
use crate::services::notes::ago;
use crate::theme::{self, Weight, accent_ink, ink};
use crate::ui::widgets::*;
use egui::{Align, Color32, Image, Rect, Stroke, TextureHandle, Ui, Vec2, pos2, vec2};
use std::collections::HashMap;

#[derive(Default)]
pub struct Page {
    query: String,
    /// Texto mostrado como QR
    qr: Option<String>,
    thumbs: HashMap<u64, TextureHandle>,
}

impl Page {
    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        if let Some(t) = self.qr.clone() {
            return self.qr_view(ui, r, &t);
        }
        let items = core.clips.items();
        self.thumbs.retain(|id, _| items.iter().any(|i| i.id == *id));
        let key = plain(self.query.trim());
        let shown: Vec<&Item> = items.iter().filter(|i| key.is_empty() || plain(&i.line()).contains(&key)).collect();

        let clear_w = button_width(ui, Some(Icon::Trash2), "Limpar");
        let field = rect(r.left(), r.top(), r.width() - clear_w - 10.0, 36.0);
        input(ui, field, "filtro", Some(Icon::Search), &mut self.query, "Procurar no que você copiou", true, false);
        let some = items.iter().any(|i| !i.pinned);
        if button(ui, rect(r.right() - clear_w, r.top(), clear_w, 36.0), "limpar", Some(Icon::Trash2), "Limpar", Kind::Glass, some) {
            core.clips.clear();
            core.say(Icon::Trash2, "Histórico limpo. Os fixados ficaram");
        }

        let view = Rect::from_min_max(pos2(r.left(), r.top() + 48.0), r.max);
        if shown.is_empty() {
            return if items.is_empty() {
                empty(ui, view, Icon::ClipboardList, "Nada copiado ainda", "O histórico fica só na memória. O que você fixa é guardado")
            } else {
                empty(ui, view, Icon::SearchX, "Nada com esse texto", "Tente outra palavra")
            };
        }
        let height = |i: &Item| if i.kind() == What::Image { 76.0 } else { 48.0 };
        let total: f32 = shown.iter().map(|i| height(i) + 6.0).sum();
        scroll(ui, view, "lista", total, |ui, c| {
            let mut y = c.top();
            for item in shown {
                let line = rect(c.left(), y, c.width(), height(item));
                y += height(item) + 6.0;
                if line.bottom() > ui.clip_rect().top() && line.top() < ui.clip_rect().bottom() {
                    self.row(ui, line, item, core);
                }
            }
        });
    }

    fn row(&mut self, ui: &Ui, r: Rect, item: &Item, core: &mut Core) {
        let resp = hit(ui, r, ("item", item.id), true);
        // O mouse em cima de um botão da linha ainda conta como em cima da linha
        let over = resp.hovered() || resp.contains_pointer();
        let hot = ease(ui, resp.id, over, 0.12);
        ui.painter().rect(r, 14.0, ink(0.055 + 0.055 * hot), Stroke::new(1.0, ink(0.05)), egui::StrokeKind::Inside);
        let c = pos2(r.left() + 25.0, r.center().y);
        let kind = item.kind();
        let mut x = r.left() + 48.0;
        match (&item.body, kind) {
            (Body::Image { thumb, .. }, _) => {
                let tex = self.thumbs.entry(item.id).or_insert_with(|| ui.ctx().load_texture("miniatura", thumb.clone(), Default::default()));
                let [w, h] = thumb.resolution();
                let k = (r.height() - 16.0) / h as f32;
                let size = vec2((w as f32 * k).min(150.0), r.height() - 16.0);
                let at = Rect::from_min_size(r.min + vec2(9.0, 8.0), size);
                Image::new((tex.id(), size)).corner_radius(8.0).tint(Color32::WHITE.gamma_multiply(ui.opacity())).paint_at(ui, at);
                x = at.right() + 14.0;
            }
            (_, What::Color(rgb)) => {
                ui.painter().circle_filled(c, 11.0, theme::solid(rgb));
                ui.painter().circle_stroke(c, 11.0, Stroke::new(1.0, ink(0.25)));
            }
            (_, k) => {
                let i = match k {
                    What::Link => Icon::Link,
                    What::Files => Icon::Files,
                    _ => Icon::Type,
                };
                icon(ui, i, c, 16.0, ink(0.6));
            }
        }

        // Botões à direita, que surgem com o mouse em cima
        let mut right = r.right() - 20.0;
        let mut tool = |i: Icon, tip: &str, color: Color32, show: f32| -> bool {
            if show < 0.05 {
                return false;
            }
            let clicked = icon_button_color(ui, pos2(right, r.center().y), 15.0, (tip.to_owned(), item.id), i, tip, color.gamma_multiply(show), true);
            right -= 30.0;
            clicked
        };
        let pin = if item.pinned { accent_ink() } else { ink(0.6) };
        if tool(Icon::Trash2, "Apagar", ink(0.6), hot) {
            core.clips.remove(item.id);
        }
        if tool(if item.pinned { Icon::PinOff } else { Icon::Pin }, if item.pinned { "Soltar" } else { "Fixar" }, pin, if item.pinned { 1.0 } else { hot }) {
            core.clips.pin(item.id);
        }
        if let Body::Text(t) = &item.body {
            if t.len() < 900 && tool(Icon::QrCode, "QR para o celular", ink(0.6), hot) {
                self.qr = Some(t.clone());
            }
            if kind == What::Link && tool(Icon::ExternalLink, "Abrir", ink(0.6), hot) {
                core.open(t.trim());
            }
        }
        let line = Rect::from_min_max(pos2(x, r.top()), pos2(right + 4.0, r.bottom()));
        if hot < 0.05 {
            let age = ago(item.at.elapsed().as_secs());
            let w = if item.pinned { 30.0 } else { 0.0 };
            text(ui, line.translate(vec2(-w - 6.0 + 30.0 * item.pinned as u8 as f32, 0.0)), Align::RIGHT, &age, 11.5, Weight::Normal, ink(0.42));
            text(ui, Rect::from_min_max(line.min, line.max - vec2(80.0, 0.0)), Align::LEFT, &item.line(), 13.0, Weight::Normal, ink(0.95));
        } else {
            text(ui, line, Align::LEFT, &item.line(), 13.0, Weight::Normal, ink(0.95));
        }
        if resp.clicked() {
            core.clips.copy(item.id);
            core.say(Icon::Check, "Copiado de novo");
        }
    }

    fn qr_view(&mut self, ui: &Ui, r: Rect, t: &str) {
        if button(ui, rect(r.left(), r.top(), 96.0, 32.0), "voltar", Some(Icon::ChevronLeft), "Voltar", Kind::Glass, true) {
            self.qr = None;
        }
        let Some((n, dark)) = make_qr(t) else {
            return empty(ui, r, Icon::QrCode, "Texto grande demais para um QR", "Tente um trecho menor");
        };
        let side = (r.height() - 74.0).min(260.0);
        let board = Rect::from_center_size(pos2(r.center().x, r.top() + 40.0 + side / 2.0), Vec2::splat(side));
        // Sempre preto no branco: a câmera precisa do contraste
        ui.painter().rect_filled(board, 18.0, Color32::WHITE);
        let cell = (side - 28.0) / n as f32;
        for (i, _) in dark.iter().enumerate().filter(|(_, d)| **d) {
            let at = board.min + Vec2::splat(14.0) + vec2((i % n) as f32, (i / n) as f32) * cell;
            ui.painter().rect_filled(Rect::from_min_size(at, Vec2::splat(cell + 0.35)), 0.0, Color32::from_rgb(14, 14, 18));
        }
        text(ui, rect(r.left(), board.bottom() + 8.0, r.width(), 20.0), Align::Center, "Aponte a câmera do celular", 12.5, Weight::Normal, ink(0.65));
    }

    #[cfg(debug_assertions)]
    pub fn demo_qr(&mut self) {
        self.qr = Some("https://exemplo.com/pagina".into());
    }
}
