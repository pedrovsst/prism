//! Aba Sistema: uso do PC com gráficos e os programas mais pesados.
use crate::core::Core;
use crate::services::stats::size;
use crate::theme::{GREEN, ORANGE, RED, Rgb, Weight, accent_rgb, ink, solid};
use crate::ui::widgets::*;
use egui::{Align, Color32, Image, Rect, Ui, Vec2, pos2, vec2};
use std::collections::VecDeque;

pub fn show(ui: &mut Ui, r: Rect, core: &mut Core) {
    let s = core.stats.get();
    if s.mem_total == 0 {
        return empty(ui, r, Icon::Activity, "Medindo", "Só um segundo");
    }
    // Verde até a metade, laranja quando pesa, vermelho no limite
    let level = |v: f32| -> Rgb { if v > 0.88 { RED } else if v > 0.65 { ORANGE } else { GREEN } };
    let w = (r.width() - 30.0) / 4.0;
    let mem = s.mem_used as f32 / s.mem_total as f32;
    let pct = |v: f32| format!("{}%", (v * 100.0).round());
    let cards: [(Icon, &str, String, String, &VecDeque<f32>, Rgb); 4] = [
        (Icon::Cpu, "Processador", pct(s.cpu), "agora".into(), &s.cpu_log, level(s.cpu)),
        (Icon::MemoryStick, "Memória", pct(mem), format!("{} de {}", size(s.mem_used as f64), size(s.mem_total as f64)), &s.mem_log, level(mem)),
        (Icon::Monitor, "Vídeo", s.gpu.map_or("n/d".into(), pct), "agora".into(), &s.gpu_log, level(s.gpu.unwrap_or(0.0))),
        (Icon::Download, "Rede", format!("{}/s", size(s.down)), format!("envio {}/s", size(s.up)), &s.down_log, accent_rgb()),
    ];
    for (i, (ic, name, value, sub, log, color)) in cards.into_iter().enumerate() {
        let c = rect(r.left() + i as f32 * (w + 10.0), r.top(), w, 128.0);
        group(ui, c, 18.0);
        icon(ui, ic, c.min + vec2(20.0, 21.0), 14.0, ink(0.6));
        text(ui, rect(c.left() + 32.0, c.top() + 12.0, w - 40.0, 18.0), Align::LEFT, name, 12.0, Weight::Normal, ink(0.65));
        text(ui, rect(c.left() + 13.0, c.top() + 34.0, w - 20.0, 26.0), Align::LEFT, &value, 20.0, Weight::Semi, ink(1.0));
        text(ui, rect(c.left() + 13.0, c.top() + 59.0, w - 20.0, 15.0), Align::LEFT, &sub, 10.8, Weight::Normal, ink(0.48));
        let data: Vec<f32> = log.iter().copied().collect();
        sparkline(ui, Rect::from_min_max(pos2(c.left() + 10.0, c.bottom() - 48.0), pos2(c.right() - 10.0, c.bottom() - 10.0)), &data, color);
    }

    let y = r.top() + 142.0;
    let left = Rect::from_min_max(pos2(r.left(), y), pos2(r.right() - 196.0, r.bottom()));
    group(ui, left, 18.0);
    text(ui, rect(left.left() + 14.0, left.top() + 10.0, 200.0, 18.0), Align::LEFT, "Mais pesados", 12.5, Weight::Semi, ink(0.75));
    let row = (left.height() - 40.0) / 5.0;
    for (i, p) in s.top.iter().enumerate() {
        let line = rect(left.left() + 12.0, left.top() + 34.0 + i as f32 * row, left.width() - 24.0, row);
        let c = pos2(line.left() + 12.0, line.center().y);
        match core.apps.icon(ui.ctx(), &p.path) {
            Some(t) => Image::new((t, Vec2::splat(20.0))).tint(Color32::WHITE.gamma_multiply(ui.opacity())).paint_at(ui, Rect::from_center_size(c, Vec2::splat(20.0))),
            None => icon(ui, Icon::AppWindow, c, 15.0, ink(0.6)),
        }
        text(ui, Rect::from_min_max(pos2(line.left() + 30.0, line.top()), pos2(line.right() - 150.0, line.bottom())), Align::LEFT, &p.name, 12.8, Weight::Normal, ink(0.95));
        text(ui, Rect::from_min_max(line.min, pos2(line.right() - 84.0, line.bottom())), Align::RIGHT, &format!("{:.0}%", p.cpu * 100.0), 12.0, Weight::Normal, ink(if p.cpu > 0.2 { 1.0 } else { 0.55 }));
        text(ui, line, Align::RIGHT, &size(p.memory as f64), 12.0, Weight::Normal, ink(0.7));
    }

    let right = Rect::from_min_max(pos2(left.right() + 10.0, y), r.max);
    group(ui, right, 18.0);
    let used = 1.0 - s.disk_free as f32 / s.disk_total.max(1) as f32;
    let c = pos2(right.center().x, right.top() + 58.0);
    ring(ui, c, 38.0, 7.0, used, solid(level(used)), ink(0.12));
    text(ui, Rect::from_center_size(c, vec2(70.0, 20.0)), Align::Center, &pct(used), 15.0, Weight::Semi, ink(1.0));
    text(ui, rect(right.left(), c.y + 44.0, right.width(), 18.0), Align::Center, &format!("{} livres no disco C", size(s.disk_free as f64)), 11.5, Weight::Normal, ink(0.6));
    let up = (s.uptime / 86400, s.uptime / 3600 % 24, s.uptime / 60 % 60);
    let up = if up.0 > 0 { format!("ligado há {} d {} h", up.0, up.1) } else { format!("ligado há {} h {} min", up.1, up.2) };
    let last = s.battery.map_or(up, |(v, plugged)| format!("bateria {}{}", pct(v), if plugged { ", na tomada" } else { "" }));
    text(ui, rect(right.left(), c.y + 62.0, right.width(), 18.0), Align::Center, &last, 11.5, Weight::Normal, ink(0.45));
}
