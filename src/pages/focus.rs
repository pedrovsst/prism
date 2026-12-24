//! Aba Foco: Pomodoro com ciclos, ajuste rápido e contagem do dia.
use crate::core::Core;
use crate::services::pomodoro::Phase;
use crate::services::system;
use crate::theme::{Weight, accent, ink};
use crate::ui::widgets::*;
use egui::{Align, Rect, Ui, pos2, vec2};
use std::time::Duration;

#[derive(Default)]
pub struct Page;

impl Page {
    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        let cfg = core.cfg.clone();
        let p = &mut core.pomodoro;
        let c = pos2(r.left() + 106.0, r.center().y);
        let frac = 1.0 - p.progress();
        let shown = ui.ctx().animate_value_with_time(ui.scope_id().with("anel"), frac, if motion(ui) { 0.35 } else { 0.0 });
        ring(ui, c, 92.0, 9.0, shown, accent(1.0), ink(0.11));
        text(ui, Rect::from_center_size(c - vec2(0.0, 5.0), vec2(170.0, 50.0)), Align::Center, &p.text(), if p.text().len() > 5 { 32.0 } else { 40.0 }, Weight::Semi, ink(1.0));
        let state = if p.running() { p.phase.name() } else if p.active() { "Pausado" } else { "Pronto" };
        text(ui, Rect::from_center_size(c + vec2(0.0, 27.0), vec2(150.0, 18.0)), Align::Center, state, 12.5, Weight::Normal, ink(0.6));

        let x = r.left() + 238.0;
        let w = r.right() - x;
        let phases = [Phase::Focus, Phase::Break, Phase::LongBreak];
        let mut at = phases.iter().position(|f| *f == p.phase).unwrap_or(0);
        if segmented(ui, rect(x, r.top() + 8.0, w, 32.0), "fase", &["Foco", "Pausa", "Longa"], &mut at) {
            p.go(phases[at], &cfg);
        }

        let y = r.top() + 56.0;
        let (s, i) = if p.running() { ("Pausar", Icon::Pause) } else { ("Começar", Icon::Play) };
        if button(ui, rect(x, y, w - 100.0, 44.0), "começar", Some(i), s, Kind::Primary, true) {
            p.toggle();
        }
        if button(ui, rect(x + w - 92.0, y, 44.0, 44.0), "zerar", Some(Icon::RotateCcw), "", Kind::Glass, true) {
            let phase = if p.phase == Phase::Timer { Phase::Focus } else { p.phase };
            p.go(phase, &cfg);
        }
        if button(ui, rect(x + w - 44.0, y, 44.0, 44.0), "pular", Some(Icon::SkipForward), "", Kind::Glass, true) {
            let next = p.next_phase();
            p.go(next, &cfg);
        }
        let y = y + 56.0;
        let bw = (w - 18.0) / 4.0;
        for (i, (label, mins)) in [("-5 min", -5), ("-1 min", -1), ("+1 min", 1), ("+5 min", 5)].into_iter().enumerate() {
            if button(ui, rect(x + i as f32 * (bw + 6.0), y, bw, 32.0), label, None, label, Kind::Glass, true) {
                p.adjust(mins);
            }
        }

        // Quatro focos até a pausa longa
        let y = y + 54.0;
        let round = p.round % 4;
        for i in 0..4 {
            let dot = pos2(x + 8.0 + i as f32 * 20.0, y);
            ui.painter().circle_filled(dot, 5.0, if i < round { accent(1.0) } else { ink(0.17) });
        }
        let today = p.done_on(&system::today());
        let line = match today {
            0 => "Nenhum foco hoje ainda".into(),
            1 => "1 foco hoje".into(),
            n => format!("{n} focos hoje"),
        };
        text(ui, rect(x + 92.0, y - 9.0, w - 92.0, 18.0), Align::RIGHT, &line, 12.5, Weight::Normal, ink(0.6));
        if p.running() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }
}
