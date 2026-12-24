//! Aba Notas: tarefas para marcar e notas de texto, salvas sozinhas.
use crate::core::Core;
use crate::services::notes::{Notes, heading};
use crate::theme::{Weight, accent, accent_rgb, font, ink, on};
use crate::ui::widgets::*;
use egui::{Align, Rect, Stroke, TextEdit, Ui, pos2, vec2};

#[derive(Default)]
pub struct Page {
    /// 0 tarefas, 1 notas
    view: usize,
    draft: String,
    open: Option<u64>,
    want_focus: bool,
}

impl Page {
    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        segmented(ui, rect(r.left(), r.top(), 210.0, 32.0), "modo", &["Tarefas", "Notas"], &mut self.view);
        let body = Rect::from_min_max(pos2(r.left(), r.top() + 46.0), r.max);
        if self.view == 0 { self.tasks(ui, r, body, core) } else { self.notes(ui, r, body, core) }
    }

    fn tasks(&mut self, ui: &mut Ui, r: Rect, body: Rect, core: &mut Core) {
        let done = core.notes.tasks().iter().filter(|t| t.done).count();
        if done > 0 {
            let s = "Tirar as feitas";
            let w = button_width(ui, Some(Icon::ListChecks), s);
            if button(ui, rect(r.right() - w, r.top(), w, 32.0), "limpar", Some(Icon::ListChecks), s, Kind::Glass, true) {
                core.notes.clear_done();
            }
        }
        let field = Rect::from_min_size(body.min, vec2(body.width(), 40.0));
        if input(ui, field, "nova", Some(Icon::Plus), &mut self.draft, "Nova tarefa, e Enter", true, false) {
            core.notes.add_task(&std::mem::take(&mut self.draft));
        }
        let view = Rect::from_min_max(pos2(body.left(), field.bottom() + 10.0), body.max);
        let tasks = core.notes.tasks().to_vec();
        if tasks.is_empty() {
            return empty(ui, view, Icon::CircleCheck, "Tudo em dia", "Escreva a primeira tarefa ali em cima");
        }
        const ROW: f32 = 40.0;
        scroll(ui, view, "tarefas", tasks.len() as f32 * ROW, |ui, c| {
            for (i, t) in tasks.iter().enumerate() {
                let row = rect(c.left(), c.top() + i as f32 * ROW, c.width(), ROW - 4.0);
                let resp = hit(ui, row, ("tarefa", t.id), true);
                let hot = ease(ui, resp.id, resp.contains_pointer(), 0.12);
                ui.painter().rect_filled(row, 12.0, ink(0.07 * hot));
                let k = ease(ui, resp.id.with("feita"), t.done, 0.2);
                let dot = pos2(row.left() + 20.0, row.center().y);
                ui.painter().circle_stroke(dot, 9.0, Stroke::new(1.6, ink(0.45 * (1.0 - k))));
                if k > 0.0 {
                    ui.painter().circle_filled(dot, 9.8 * k, accent(1.0));
                    icon(ui, Icon::Check, dot, 13.0 * k, on(accent_rgb()));
                }
                let line = Rect::from_min_max(pos2(row.left() + 40.0, row.top()), pos2(row.right() - 40.0, row.bottom()));
                text(ui, line, Align::LEFT, &t.text, 13.5, Weight::Normal, ink(0.95 - 0.5 * k));
                if k > 0.0 {
                    // O risco atravessa o texto da esquerda para a direita
                    let w = text_width(ui, &t.text, 13.5, Weight::Normal).min(line.width());
                    let y = line.center().y + 1.0;
                    ui.painter().line_segment([pos2(line.left(), y), pos2(line.left() + w * k, y)], Stroke::new(1.2, ink(0.5)));
                }
                if hot > 0.05 && icon_button_color(ui, pos2(row.right() - 18.0, row.center().y), 14.0, ("apagar", t.id), Icon::X, "Apagar", ink(0.7 * hot), true) {
                    core.notes.delete_task(t.id);
                } else if resp.clicked() {
                    core.notes.toggle_task(t.id);
                }
            }
        });
    }

    fn notes(&mut self, ui: &mut Ui, r: Rect, body: Rect, core: &mut Core) {
        let notes: &mut Notes = &mut core.notes;
        let w = button_width(ui, Some(Icon::Plus), "Nova nota");
        if button(ui, rect(r.right() - w, r.top(), w, 32.0), "nova", Some(Icon::Plus), "Nova nota", Kind::Primary, true) {
            self.open = Some(notes.add_note());
            self.want_focus = true;
        }
        if notes.trash.is_some() {
            let uw = button_width(ui, Some(Icon::Undo2), "Desfazer");
            if button(ui, rect(r.right() - w - 8.0 - uw, r.top(), uw, 32.0), "desfazer", Some(Icon::Undo2), "Desfazer", Kind::Glass, true) {
                self.open = notes.undo();
            }
        }
        if notes.notes().is_empty() {
            return empty(ui, body, Icon::NotebookPen, "Nenhuma nota ainda", "O que você escrever é salvo sozinho");
        }
        if !self.open.is_some_and(|id| notes.notes().iter().any(|n| n.id == id)) {
            self.open = Some(notes.notes()[0].id);
        }
        let list = Rect::from_min_size(body.min, vec2(190.0, body.height()));
        const ROW: f32 = 50.0;
        let all = notes.notes().to_vec();
        scroll(ui, list, "lista", all.len() as f32 * ROW, |ui, c| {
            for (i, n) in all.iter().enumerate() {
                let row = rect(c.left(), c.top() + i as f32 * ROW, c.width(), ROW - 4.0);
                let resp = hit(ui, row, ("nota", n.id), true);
                let on = self.open == Some(n.id);
                let hot = ease(ui, resp.id, resp.hovered() || on, 0.12);
                ui.painter().rect_filled(row, 12.0, ink(if on { 0.14 } else { 0.07 * hot }));
                text(ui, rect(row.left() + 12.0, row.top() + 6.0, row.width() - 24.0, 18.0), Align::LEFT, heading(&n.text), 13.0, Weight::Semi, ink(0.95));
                text(ui, rect(row.left() + 12.0, row.top() + 24.0, row.width() - 24.0, 15.0), Align::LEFT, &n.age(), 11.0, Weight::Normal, ink(0.48));
                if resp.clicked() {
                    self.open = Some(n.id);
                    self.want_focus = true;
                }
            }
        });

        let Some(id) = self.open else { return };
        let page = Rect::from_min_max(pos2(list.right() + 14.0, body.top()), body.max);
        group(ui, page, 18.0);
        let inner = page.shrink2(vec2(16.0, 14.0));
        let area = Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - 26.0));
        let edit_id = ui.scope_id().with(("texto", id));
        let mut changed = false;
        if let Some(n) = notes.note_mut(id) {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("editor"));
            child.set_clip_rect(area.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(&mut child, |ui| {
                let edit = TextEdit::multiline(&mut n.text)
                    .id(edit_id)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .font(font(13.5, Weight::Normal))
                    .text_color(ink(0.95))
                    .hint_text(egui::RichText::new("Escreva aqui").color(ink(0.4)))
                    .desired_width(area.width() - 6.0)
                    .desired_rows((area.height() / 19.0) as usize);
                changed = ui.add(edit).changed();
            });
            let words = n.text.split_whitespace().count();
            let foot = rect(inner.left(), inner.bottom() - 18.0, inner.width() - 40.0, 18.0);
            hint(ui, foot, &format!("{words} {}", if words == 1 { "palavra" } else { "palavras" }));
        }
        if std::mem::take(&mut self.want_focus) {
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
        if changed {
            notes.edited(id);
        }
        if icon_button(ui, pos2(inner.right() - 8.0, inner.bottom() - 9.0), 15.0, "apagar", Icon::Trash2, "Apagar nota", 0.6) {
            notes.delete_note(id);
            self.open = None;
        }
    }

    #[cfg(debug_assertions)]
    pub fn demo(&mut self, view: usize) {
        self.view = view;
    }
}

