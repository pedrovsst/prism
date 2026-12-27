//! Aba Ajustes: lista de seções à esquerda e as opções à direita.
use super::file_name;
use crate::app::TABS;
use crate::config::{ACTIONS, Idle, Shape};
use crate::core::Core;
use crate::services::system::{self, Watch};
use crate::theme::{Weight, ink};
use crate::ui::widgets::*;
use egui::{Align, Rect, Ui, pos2, vec2};
use std::sync::atomic::Ordering;

const SECTIONS: [(Icon, &str); 6] = [
    (Icon::PanelTop, "Ilha"),
    (Icon::Bell, "Avisos"),
    (Icon::LayoutGrid, "Ações"),
    (Icon::Rows3, "Abas"),
    (Icon::Rocket, "Meus apps"),
    (Icon::Sparkles, "Assistente"),
];
const ROW: f32 = 50.0;

#[derive(Default)]
pub struct Page {
    at: usize,
    path: String,
    autostart: Option<bool>,
}

/// Uma opção: nome, explicação e o espaço do controle à direita.
fn row(ui: &Ui, c: Rect, y: &mut f32, name: &str, sub: &str) -> Rect {
    let r = rect(c.left(), *y, c.width(), ROW);
    if *y > c.top() + 1.0 {
        hairline(ui, r.left(), r.right(), r.top());
    }
    *y += ROW;
    let w = r.width() - 60.0;
    if sub.is_empty() {
        label(ui, r, name);
    } else {
        label(ui, rect(r.left(), r.top() + 7.0, w, 19.0), name);
        text(ui, rect(r.left(), r.top() + 26.0, w, 16.0), Align::LEFT, sub, 11.5, Weight::Normal, ink(0.52));
    }
    r
}

impl Page {
    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core, watch: &Watch) {
        for (i, (ic, name)) in SECTIONS.iter().enumerate() {
            let line = rect(r.left(), r.top() + i as f32 * 40.0, 150.0, 36.0);
            let kind = if i == self.at { Kind::On } else { Kind::Plain };
            if button(ui, line, ("seção", i), None, "", kind, true) {
                self.at = i;
            }
            let a = if i == self.at { 1.0 } else { 0.7 };
            icon(ui, *ic, pos2(line.left() + 20.0, line.center().y), 15.0, ink(a));
            text(ui, Rect::from_min_max(pos2(line.left() + 38.0, line.top()), line.max), Align::LEFT, name, 13.0, if i == self.at { Weight::Semi } else { Weight::Normal }, ink(a));
        }
        if button(ui, rect(r.left(), r.bottom() - 34.0, 150.0, 34.0), "sair", Some(Icon::LogOut), "Sair do Prism", Kind::Glass, true) {
            core.ask_quit = true;
        }

        let card = Rect::from_min_max(pos2(r.left() + 166.0, r.top()), r.max);
        group(ui, card, 20.0);
        let view = card.shrink2(vec2(18.0, 8.0));
        let rows = match self.at {
            0 => 9.0,
            1 => 5.0,
            2 => ACTIONS.len() as f32,
            3 => TABS.len() as f32 - 2.0,
            4 => core.cfg.apps.len() as f32 + 2.0,
            _ => 4.0,
        };
        scroll(ui, view, SECTIONS[self.at].1, rows * ROW + 4.0, |ui, c| {
            let mut y = c.top();
            match self.at {
                0 => self.island(ui, c, &mut y, core, watch),
                1 => notices(ui, c, &mut y, core),
                2 => {
                    for (id, name, ic) in ACTIONS {
                        let line = row(ui, c, &mut y, "", "");
                        icon(ui, ic, pos2(line.left() + 11.0, line.center().y), 16.0, ink(0.8));
                        label(ui, line.with_min_x(line.left() + 32.0), name);
                        let mut on = core.cfg.actions.iter().any(|a| a == id);
                        if toggle(ui, line, id, &mut on) {
                            if on { core.cfg.actions.push(id.into()) } else { core.cfg.actions.retain(|a| a != id) }
                            core.save_soon();
                        }
                    }
                }
                3 => {
                    for (_, ic, name, id) in &TABS[..TABS.len() - 2] {
                        let line = row(ui, c, &mut y, "", "");
                        icon(ui, *ic, pos2(line.left() + 11.0, line.center().y), 16.0, ink(0.8));
                        label(ui, line.with_min_x(line.left() + 32.0), name);
                        let mut on = !core.cfg.tabs_off.iter().any(|t| t == id);
                        if toggle(ui, line, id, &mut on) {
                            if on { core.cfg.tabs_off.retain(|t| t != id) } else { core.cfg.tabs_off.push((*id).into()) }
                            core.save_soon();
                        }
                    }
                }
                4 => self.apps(ui, c, &mut y, core),
                _ => assistant(ui, c, &mut y, core),
            }
        });
    }

    fn island(&mut self, ui: &Ui, c: Rect, y: &mut f32, core: &mut Core, watch: &Watch) {
        let line = row(ui, c, y, "Formato", "Presa no topo ou solta, como no iPhone");
        let mut at = (core.cfg.shape == Shape::Ilha) as usize;
        if segmented(ui, rect(line.right() - 170.0, line.center().y - 15.0, 170.0, 30.0), "formato", &["Presa", "Solta"], &mut at) {
            core.cfg.shape = if at == 0 { Shape::Notch } else { Shape::Ilha };
            core.save_soon();
        }
        let line = row(ui, c, y, "Quando parada", "");
        let mut at = core.cfg.idle as usize;
        if segmented(ui, rect(line.right() - 310.0, line.center().y - 15.0, 310.0, 30.0), "parada", &["Filete", "Pílula", "Escondida", "Relógio"], &mut at) {
            core.cfg.idle = [Idle::Filete, Idle::Pilula, Idle::Escondida, Idle::Relogio][at];
            core.save_soon();
        }
        let line = row(ui, c, y, "Tamanho", "");
        let sizes = [0.9, 1.0, 1.12, 1.25];
        let mut at = sizes.iter().position(|s| (s - core.cfg.scale).abs() < 0.03).unwrap_or(1);
        if segmented(ui, rect(line.right() - 250.0, line.center().y - 15.0, 250.0, 30.0), "tamanho", &["P", "M", "G", "GG"], &mut at) {
            core.cfg.scale = sizes[at];
            core.save_soon();
        }
        let mut changed = false;
        let line = row(ui, c, y, "Abrir ao passar o mouse", "Sem precisar clicar");
        changed |= toggle(ui, line, "hover", &mut core.cfg.open_on_hover);
        let line = row(ui, c, y, "Animações", "");
        changed |= toggle(ui, line, "motion", &mut core.cfg.motion);
        let line = row(ui, c, y, "Esconder em tela cheia", "Some durante jogos e vídeos");
        changed |= toggle(ui, line, "cheia", &mut core.cfg.hide_fullscreen);
        let line = row(ui, c, y, "Aparecer em prints e gravações", "O vidro passa a usar uma foto do fundo, não a imagem ao vivo");
        changed |= toggle(ui, line, "prints", &mut core.cfg.in_captures);
        let taken = watch.hotkey_taken.load(Ordering::Relaxed);
        let sub = if taken { "Outro programa já usa esse atalho" } else { "Abre a busca de qualquer lugar. Vale ao reabrir o Prism" };
        let line = row(ui, c, y, "Atalho Ctrl + Alt + Espaço", sub);
        changed |= toggle(ui, line, "atalho", &mut core.cfg.hotkey);
        let line = row(ui, c, y, "Abrir com o Windows", "");
        let mut on = *self.autostart.get_or_insert_with(system::autostart);
        if toggle(ui, line, "auto", &mut on) {
            match system::set_autostart(on) {
                Ok(()) => self.autostart = Some(on),
                Err(e) => core.say(Icon::TriangleAlert, e),
            }
        }
        if changed {
            core.save_soon();
        }
    }

    fn apps(&mut self, ui: &mut Ui, c: Rect, y: &mut f32, core: &mut Core) {
        let line = row(ui, c, y, "", "");
        let w = button_width(ui, Some(Icon::FolderOpen), "Procurar");
        let field = Rect::from_min_max(pos2(line.left(), line.top() + 7.0), pos2(line.right() - w - 10.0, line.bottom() - 7.0));
        if input(ui, field, "caminho", None, &mut self.path, "Caminho do programa, e Enter", true, false) {
            core.add_app(&std::mem::take(&mut self.path));
        }
        if button(ui, rect(line.right() - w, line.top() + 7.0, w, 36.0), "procurar", Some(Icon::FolderOpen), "Procurar", Kind::Glass, true) {
            core.ask_browse = true;
        }
        if core.cfg.apps.is_empty() {
            let line = row(ui, c, y, "", "");
            return hint(ui, line, "Os apps daqui aparecem na aba Ações e na busca");
        }
        for path in core.cfg.apps.clone() {
            let line = row(ui, c, y, file_name(&path), &path);
            if icon_button(ui, pos2(line.right() - 14.0, line.center().y), 15.0, ("tirar", path.clone()), Icon::X, "Tirar", 0.6) {
                core.cfg.apps.retain(|p| *p != path);
                core.save_soon();
            }
        }
    }
}

fn notices(ui: &Ui, c: Rect, y: &mut f32, core: &mut Core) {
    let cfg = &mut core.cfg;
    let mut changed = false;
    let line = row(ui, c, y, "Música nova", "Mostra a faixa quando ela troca");
    changed |= toggle(ui, line, "faixa", &mut cfg.show_track);
    let line = row(ui, c, y, "Volume", "Mostra a barra quando você muda pelo teclado");
    changed |= toggle(ui, line, "volume", &mut cfg.show_volume);
    let line = row(ui, c, y, "Copiar", "Confirma cada Ctrl + C");
    changed |= toggle(ui, line, "copiar", &mut cfg.show_copied);
    let line = row(ui, c, y, "Som no fim do foco", "");
    changed |= toggle(ui, line, "sons", &mut cfg.sounds);
    let line = row(ui, c, y, "Emendar foco e pausa", "Começa a próxima etapa sozinho");
    changed |= toggle(ui, line, "ciclo", &mut cfg.auto_cycle);
    if changed {
        core.save_soon();
    }
}

fn assistant(ui: &mut Ui, c: Rect, y: &mut f32, core: &mut Core) {
    let line = row(ui, c, y, "Quem responde", "");
    let mut at = (core.cfg.ai_provider == "anthropic") as usize;
    if segmented(ui, rect(line.right() - 230.0, line.center().y - 15.0, 230.0, 30.0), "ia", &["Meu PC", "Claude"], &mut at) {
        core.cfg.ai_provider = if at == 0 { "local".into() } else { "anthropic".into() };
        core.save_soon();
    }
    let field = |line: Rect| Rect::from_min_max(pos2(line.left() + 150.0, line.top() + 7.0), pos2(line.right(), line.bottom() - 7.0));
    let old = (core.cfg.anthropic_key.clone(), core.cfg.local_url.clone(), core.cfg.local_model.clone());
    let line = row(ui, c, y, "Chave do Claude", "");
    input(ui, field(line), "chave", Some(Icon::KeyRound), &mut core.cfg.anthropic_key, "Fica só neste PC", true, true);
    let line = row(ui, c, y, "Endereço local", "");
    input(ui, field(line), "endereço", None, &mut core.cfg.local_url, "http://localhost:11434/v1/chat/completions", true, false);
    let line = row(ui, c, y, "Modelo local", "");
    input(ui, field(line), "modelo", None, &mut core.cfg.local_model, "qwen2.5-coder:3b", true, false);
    if old != (core.cfg.anthropic_key.clone(), core.cfg.local_url.clone(), core.cfg.local_model.clone()) {
        core.save_soon();
    }
}
