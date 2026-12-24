//! Aba Assistente: conversa com a resposta chegando ao vivo e blocos de código para copiar.
use crate::config::Config;
use crate::core::Core;
use crate::services::ai::{self, Local, Msg};
use crate::theme::{RED, Weight, accent_ink, font, ink, mono, solid};
use crate::ui::widgets::*;
use egui::{Align, Context, Label, Rect, RichText, ScrollArea, Ui, UiBuilder, pos2, vec2};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const MAX_HISTORY: usize = 20;
const POLL: Duration = Duration::from_secs(4);

enum Event {
    Text(String),
    Done(Result<(), String>),
    State(Local),
    Power(Result<&'static str, String>),
}

enum Line {
    User(String),
    Bot(String),
    Error(String),
}

pub struct Page {
    tx: Sender<Event>,
    rx: Receiver<Event>,
    log: Vec<Line>,
    draft: String,
    /// Conversa em andamento. Marcar como verdadeiro interrompe
    busy: Option<Arc<AtomicBool>>,
    powering: bool,
    checking: bool,
    checked: Option<Instant>,
    local: Local,
    want_focus: bool,
}

impl Default for Page {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, log: vec![], draft: String::new(), busy: None, powering: false, checking: false, checked: None, local: Local::default(), want_focus: false }
    }
}

impl Page {
    pub fn focus(&mut self) {
        self.want_focus = true;
    }

    fn spawn(&self, ctx: &Context, cfg: &Config, work: impl FnOnce(&Config, &dyn Fn(Event)) + Send + 'static) {
        let (tx, ctx, cfg) = (self.tx.clone(), ctx.clone(), cfg.clone());
        std::thread::spawn(move || {
            work(&cfg, &|e| {
                let _ = tx.send(e);
                ctx.request_repaint();
            })
        });
    }

    fn receive(&mut self, core: &mut Core) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Text(t) => match self.log.last_mut() {
                    Some(Line::Bot(s)) => s.push_str(&t),
                    _ => self.log.push(Line::Bot(t)),
                },
                Event::Done(r) => {
                    self.busy = None;
                    self.checked = None;
                    if let Err(e) = r {
                        self.log.push(Line::Error(e));
                    }
                }
                Event::State(l) => {
                    self.checking = false;
                    self.local = l;
                }
                Event::Power(r) => {
                    self.powering = false;
                    self.checked = None;
                    match r {
                        Ok(s) => core.say(Icon::Check, s),
                        Err(e) => self.log.push(Line::Error(e)),
                    }
                }
            }
        }
    }

    /// Conversa no formato dos modelos: começa pelo usuário e alterna os papéis.
    fn history(&self) -> Vec<Msg> {
        let mut out: Vec<Msg> = vec![];
        for l in &self.log {
            let (role, s) = match l {
                Line::User(s) => ("user", s),
                Line::Bot(s) => ("assistant", s),
                Line::Error(_) => continue,
            };
            // Pergunta que ficou sem resposta é substituída pela seguinte
            if out.last().is_some_and(|m| m.role == role) {
                out.pop();
            }
            out.push(Msg { role, content: s.clone() });
        }
        let cut = out.len().saturating_sub(MAX_HISTORY);
        out.drain(..cut);
        if out.first().is_some_and(|m| m.role == "assistant") {
            out.remove(0);
        }
        out
    }

    fn send(&mut self, ctx: &Context, cfg: &Config) {
        let msg = self.draft.trim().to_owned();
        if msg.is_empty() || self.busy.is_some() {
            return;
        }
        self.draft.clear();
        self.log.push(Line::User(msg));
        let (msgs, stop) = (self.history(), Arc::new(AtomicBool::new(false)));
        self.busy = Some(stop.clone());
        self.spawn(ctx, cfg, move |cfg, out| {
            let r = ai::chat(&msgs, cfg, &stop, &mut |t| out(Event::Text(t.into())));
            out(Event::Done(r));
        });
    }

    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        self.receive(core);
        let ctx = ui.ctx().clone();
        let local = !ai::is_claude(&core.cfg);
        if local && !self.checking && self.checked.is_none_or(|t| t.elapsed() >= POLL) {
            self.checking = true;
            self.checked = Some(Instant::now());
            self.spawn(&ctx, &core.cfg, |cfg, out| out(Event::State(ai::local_state(cfg))));
        }
        if local {
            ctx.request_repaint_after(POLL);
        }

        // Topo: modelo (clicar troca), ligar ou desligar e limpar
        let options: Vec<(String, String)> = if local {
            self.local.models.iter().map(|m| (m.clone(), m.clone())).collect()
        } else {
            ai::CLAUDE_MODELS.iter().map(|m| (m.0.into(), format!("Claude {}", m.1))).collect()
        };
        let now = if local { &core.cfg.local_model } else { &core.cfg.anthropic_model };
        let at = options.iter().position(|o| o.0 == *now);
        let name = at.map_or(now.clone(), |i| options[i].1.clone());
        let more = options.len() > 1 || (at.is_none() && !options.is_empty());
        let w = text_width(ui, &name, 13.0, Weight::Semi) + 56.0;
        let chip = rect(r.left(), r.top(), w.min(300.0), 32.0);
        if button(ui, chip, "modelo", Some(if local { Icon::Cpu } else { Icon::Sparkles }), &name, Kind::Glass, more) {
            let next = options[at.map_or(0, |i| (i + 1) % options.len())].0.clone();
            if local { core.cfg.local_model = next } else { core.cfg.anthropic_model = next }
            self.checked = None;
            core.save_soon();
        }
        let mut x = r.right();
        let mut b = |i: Icon, s: &str, on: bool| {
            let w = button_width(ui, Some(i), s);
            x -= w + 8.0;
            button(ui, rect(x + 8.0, r.top(), w, 32.0), s, Some(i), s, Kind::Glass, on)
        };
        if b(Icon::Trash2, "Limpar", self.busy.is_none() && !self.log.is_empty()) {
            self.log.clear();
        }
        if local {
            let on = self.local.loaded;
            if b(Icon::Power, if on { "Desligar" } else { "Ligar" }, !self.powering && self.busy.is_none()) {
                self.powering = true;
                self.spawn(&ctx, &core.cfg, move |cfg, out| {
                    out(Event::Power(if on { ai::power_off(cfg).map(|_| "Modelo fora da memória") } else { ai::power_on(cfg).map(|_| "Modelo pronto") }))
                });
            }
            let state = match (self.powering, self.local.up, on) {
                (true, ..) => "Aguarde…",
                (_, false, _) => "Ollama desligado",
                (_, _, true) => "Na memória",
                _ => "Em espera",
            };
            text(ui, Rect::from_min_max(pos2(chip.right() + 10.0, r.top()), pos2(x - 4.0, r.top() + 32.0)), Align::RIGHT, state, 12.0, Weight::Normal, ink(0.55));
        }

        // Conversa
        let bottom = r.bottom() - 52.0;
        let card = Rect::from_min_max(pos2(r.left(), r.top() + 44.0), pos2(r.right(), bottom));
        group(ui, card, 20.0);
        if self.log.is_empty() {
            empty(ui, card, Icon::Sparkles, "Pergunte qualquer coisa", if local { "Roda no seu PC, sem internet" } else { "Responde o Claude, pela internet" });
        }
        let inner = card.shrink2(vec2(18.0, 14.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("conversa"));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        ScrollArea::vertical().id_salt("conversa").auto_shrink(false).stick_to_bottom(true).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.set_max_width(inner.width() - 10.0);
            for (i, line) in self.log.iter().enumerate() {
                match line {
                    Line::User(s) => {
                        ui.label(RichText::new("Você").font(font(12.0, Weight::Semi)).color(accent_ink()));
                        ui.add(Label::new(RichText::new(s).font(font(13.5, Weight::Normal)).color(ink(1.0))).wrap());
                    }
                    Line::Bot(s) => {
                        ui.label(RichText::new(if local { "Modelo local" } else { "Claude" }).font(font(12.0, Weight::Semi)).color(ink(0.6)));
                        answer(ui, s, i, core);
                    }
                    Line::Error(s) => {
                        ui.add(Label::new(RichText::new(s).font(font(13.0, Weight::Normal)).color(solid(RED))).wrap());
                    }
                }
                ui.add_space(8.0);
            }
            if self.busy.is_some() && matches!(self.log.last(), Some(Line::User(_))) {
                // Três pontos que pulsam em sequência
                let (area, _) = ui.allocate_exact_size(vec2(40.0, 16.0), egui::Sense::hover());
                let t = ui.input(|i| i.time) as f32;
                for k in 0..3 {
                    let a = 0.3 + 0.6 * (t * 4.0 - k as f32 * 0.7).sin().max(0.0);
                    ui.painter().circle_filled(pos2(area.left() + 5.0 + k as f32 * 11.0, area.center().y), 3.4, ink(a));
                }
                ui.ctx().request_repaint_after(Duration::from_millis(33));
            }
        });

        // Entrada
        let field = Rect::from_min_max(pos2(r.left(), bottom + 12.0), pos2(r.right() - 50.0, r.bottom()));
        let enter = input(ui, field, "mensagem", None, &mut self.draft, "Escreva e aperte Enter", true, false);
        if std::mem::take(&mut self.want_focus) {
            let id = ui.scope_id().with("mensagem");
            ui.memory_mut(|m| m.request_focus(id));
        }
        let b = rect(r.right() - 40.0, bottom + 12.0, 40.0, 40.0);
        if let Some(stop) = &self.busy {
            if button(ui, b, "parar", Some(Icon::Square), "", Kind::Glass, true) {
                stop.store(true, Ordering::Relaxed);
            }
        } else if button(ui, b, "enviar", Some(Icon::ArrowUp), "", Kind::Primary, !self.draft.trim().is_empty()) || enter {
            if !local && core.cfg.anthropic_key.is_empty() && std::env::var_os("ANTHROPIC_API_KEY").is_none() && self.log.is_empty() {
                core.say(Icon::KeyRound, "Sem chave no config: tentando o login do sistema");
            }
            self.send(&ctx, &core.cfg);
        }
    }

    #[cfg(debug_assertions)]
    pub fn demo(&mut self) {
        self.log = vec![
            Line::User("Como inverter um texto em Rust?".into()),
            Line::Bot("Use um iterador de trás para frente:\n\n```rust\nlet s: String = \"ilha\".chars().rev().collect();\nprintln!(\"{s}\");\n```\n\nIsso funciona com acentos também.".into()),
        ];
    }
}

/// Texto da resposta, com os blocos ``` em caixas separadas e botão de copiar.
fn answer(ui: &mut Ui, s: &str, i: usize, core: &mut Core) {
    for (k, part) in s.split("```").enumerate() {
        if k % 2 == 0 {
            let part = part.trim();
            if !part.is_empty() {
                ui.add(Label::new(RichText::new(part.replace("**", "")).font(font(13.5, Weight::Normal)).color(ink(0.96))).wrap());
            }
            continue;
        }
        let (lang, code) = part.split_once('\n').unwrap_or(("", part));
        let code = code.trim_end();
        let frame = egui::Frame::NONE.fill(ink(0.07)).corner_radius(12.0).inner_margin(egui::Margin::symmetric(13, 10));
        let shown = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(if lang.trim().is_empty() { "código" } else { lang.trim() }).font(font(11.0, Weight::Normal)).color(ink(0.5)));
            ui.add(Label::new(RichText::new(code).font(mono(12.0)).color(ink(0.95))).wrap());
        });
        let r = shown.response.rect;
        if icon_button(ui, pos2(r.right() - 17.0, r.top() + 17.0), 14.0, ("copiar", i, k), Icon::Copy, "Copiar código", 0.65) {
            crate::services::clipboard::set_text(code);
            core.say(Icon::Check, "Código copiado");
        }
    }
}
