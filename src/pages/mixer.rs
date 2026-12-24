//! Aba Volume: saída de som, volume geral, cada app com medidor ao vivo e o microfone.
use crate::app::speaker;
use crate::core::Core;
use crate::theme::{RED, Weight, ink, rgba};
use crate::ui::widgets::*;
use egui::{Align, Color32, Image, Rect, Ui, Vec2, pos2, vec2};

const ROW: f32 = 44.0;

pub fn size(core: &Core) -> Vec2 {
    let rows = core.levels.apps.len().max(1) as f32;
    vec2(560.0, (54.0 + 42.0 + 50.0 + rows * ROW + 24.0).min(470.0))
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

pub fn show(ui: &mut Ui, r: Rect, core: &mut Core) {
    // Saída de som: clicar passa para a próxima
    let head = rect(r.left(), r.top(), r.width(), 30.0);
    let devices = core.levels.devices.clone();
    let at = devices.iter().position(|d| d.current).unwrap_or(0);
    let name = devices.get(at).map_or("Nenhuma saída de som", |d| d.name.as_str());
    let mic = core.levels.mic_muted;
    let mic_w = if mic.is_some() { 112.0 } else { 0.0 };
    let w = (text_width(ui, name, 13.0, Weight::Semi) + 66.0).min(head.width() - mic_w - 10.0);
    let chip = Rect::from_min_size(head.min, vec2(w, 30.0));
    let more = devices.len() > 1;
    let resp = hit(ui, chip, "saída", more);
    let hot = ease(ui, resp.id, more && resp.hovered(), 0.14);
    ui.painter().rect_filled(chip, 15.0, ink(0.08 + 0.07 * hot));
    icon(ui, Icon::Headphones, pos2(chip.left() + 18.0, chip.center().y), 15.0, ink(0.9));
    text(ui, Rect::from_min_max(pos2(chip.left() + 34.0, chip.top()), pos2(chip.right() - 26.0, chip.bottom())), Align::LEFT, name, 13.0, Weight::Semi, ink(0.95));
    if more {
        icon(ui, Icon::ChevronsUpDown, pos2(chip.right() - 15.0, chip.center().y), 12.0, ink(0.6));
        tooltip(ui, &resp, "Trocar a saída de som");
    }
    if resp.clicked() {
        let next = &devices[(at + 1) % devices.len()];
        core.audio.set_output(&next.id);
        core.say(Icon::Headphones, next.name.clone());
    }
    if let Some(muted) = mic {
        let b = Rect::from_min_size(pos2(head.right() - mic_w, head.top()), vec2(mic_w, 30.0));
        let (i, s) = if muted { (Icon::MicOff, "Mic mudo") } else { (Icon::Mic, "Mic ligado") };
        if button(ui, b, "mic", Some(i), s, if muted { Kind::Danger } else { Kind::Glass }, true) {
            core.run("mic");
        }
    }

    let l = core.levels.clone();
    let top = head.bottom() + 12.0;
    let muted = l.muted;
    let mut v = l.master.unwrap_or(0.0);
    let line = rect(r.left(), top, r.width(), 38.0);
    row(ui, line, "geral", "PC inteiro", &mut v, l.peak, muted, l.master.is_some(), |ui, c| icon(ui, speaker(l.master.unwrap_or(0.0), muted), c, 18.0, ink(0.95)), |change| match change {
        Change::Level(v) => core.audio.set_master(v),
        Change::Mute => core.audio.set_muted(!muted),
    });
    hairline(ui, r.left() + 46.0, r.right(), top + 45.0);

    let view = Rect::from_min_max(pos2(r.left(), top + 52.0), r.max);
    if l.apps.is_empty() {
        return empty(ui, view, Icon::AudioLines, "Nenhum app com som agora", "Dê play em algo e ele aparece aqui");
    }
    scroll(ui, view, "apps", l.apps.len() as f32 * ROW, |ui, c| {
        for (i, a) in l.apps.iter().enumerate() {
            let line = rect(c.left(), c.top() + i as f32 * ROW, c.width(), 38.0);
            let mut v = a.volume;
            let tex = core.apps.icon(ui.ctx(), &a.path);
            let audio = &core.audio;
            row(ui, line, &a.name, &capitalized(&a.name), &mut v, a.peak, a.muted, true, |ui, c| match tex {
                Some(t) => Image::new((t, Vec2::splat(26.0)))
                    .tint(Color32::WHITE.gamma_multiply(ui.opacity()))
                    .paint_at(ui, Rect::from_center_size(c, Vec2::splat(26.0))),
                None => icon(ui, Icon::AppWindow, c, 18.0, ink(0.8)),
            }, |change| match change {
                Change::Level(v) => audio.set_app(&a.name, v),
                Change::Mute => audio.set_app_muted(&a.name, !a.muted),
            });
        }
    });
}

enum Change {
    Level(f32),
    Mute,
}

/// Ícone, cápsula com o nome dentro e botão de mudo.
#[allow(clippy::too_many_arguments)]
fn row(ui: &Ui, r: Rect, id: &str, name: &str, v: &mut f32, peak: f32, muted: bool, enabled: bool, draw: impl Fn(&Ui, egui::Pos2), mut on: impl FnMut(Change)) {
    draw(ui, pos2(r.left() + 19.0, r.center().y));
    let bar = Rect::from_min_max(pos2(r.left() + 46.0, r.top() + 3.0), pos2(r.right() - 40.0, r.bottom() - 3.0));
    // O medidor sobe na hora e desce devagar
    let key = ui.scope_id().with(("pico", id));
    let old: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
    let level = peak.sqrt().max(old * 0.86);
    ui.data_mut(|d| d.insert_temp(key, level));
    if fader(ui, bar, ("volume", id), v, level, muted, enabled).changed {
        on(Change::Level(*v));
    }
    text(ui, bar.shrink2(vec2(15.0, 0.0)), Align::LEFT, name, 12.5, Weight::Semi, ink(if muted { 0.45 } else { 0.95 }));
    let label = if muted { "mudo".into() } else { format!("{}%", (*v * 100.0).round()) };
    text(ui, bar.shrink2(vec2(15.0, 0.0)), Align::RIGHT, &label, 12.0, Weight::Normal, ink(0.7));
    let color = if muted { rgba(RED, 1.0) } else { ink(0.55) };
    let i = if muted { Icon::VolumeX } else { Icon::Volume2 };
    if icon_button_color(ui, pos2(r.right() - 15.0, r.center().y), 16.0, ("mudo", id), i, if muted { "Ligar o som" } else { "Silenciar" }, color, enabled) {
        on(Change::Mute);
    }
}
