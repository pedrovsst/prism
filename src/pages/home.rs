//! Aba Música: capa, controles, tempo, volume e letra. As cores vêm da capa.
use crate::app::{mmss, speaker};
use crate::core::Core;
use crate::services::lyrics::{self, Lyrics};
use crate::services::media::{Cmd, Repeat, source_name};
use crate::theme::{self, Weight, accent_ink, ink, rgba};
use crate::ui::anim::Spring;
use crate::ui::widgets::*;
use egui::epaint::RectShape;
use egui::{Align, Color32, CornerRadius, Image, Rect, Shape, Stroke, TextureId, Ui, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// Por esse tempo depois de soltar, a barra não volta sozinha para a posição antiga.
const HOLD_AFTER_SEEK: Duration = Duration::from_millis(1800);

pub struct Page {
    /// Posição escolhida pelo usuário, de 0 a 1. O instante diz até quando ela vale (None = arrastando)
    seek: Option<(f32, Option<Instant>)>,
    lyrics: bool,
    scroll: Spring,
}

impl Default for Page {
    fn default() -> Self {
        Self { seek: None, lyrics: false, scroll: Spring::at(0.0) }
    }
}

/// Cor da música: a da capa ou, sem capa colorida, o destaque.
pub fn tint(core: &Core) -> Color32 {
    let c = core.track.as_ref().and_then(|t| t.tint()).unwrap_or(theme::accent_rgb());
    if theme::current().light { theme::solid(theme::mix(c, [0; 3], 0.38)) } else { theme::solid(c) }
}

/// Capa com cantos arredondados, ou uma nota musical quando não houver.
pub fn cover(ui: &Ui, r: Rect, radius: f32, tex: Option<TextureId>) {
    match tex {
        Some(id) => Image::new((id, r.size())).corner_radius(radius).tint(Color32::WHITE.gamma_multiply(ui.opacity())).paint_at(ui, r),
        None => {
            ui.painter().rect_filled(r, radius, ink(0.10));
            icon(ui, Icon::Music, r.center(), r.width() * 0.42, ink(0.55));
        }
    }
}

/// De onde tirar o ícone do app que está tocando.
fn source_icon(core: &Core, id: &str) -> String {
    let name = source_name(id).to_lowercase();
    let open = core.levels.apps.iter().find(|a| a.name.to_lowercase().contains(&name) || name.contains(&a.name.to_lowercase()));
    open.map_or_else(|| format!("shell:AppsFolder\\{id}"), |a| a.path.clone())
}

impl Page {
    pub fn size(&self, core: &Core) -> Vec2 {
        vec2(568.0, if self.lyrics && core.track.is_some() { 462.0 } else { 230.0 })
    }

    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        let track = core.track.clone();
        let color = tint(core);
        let playing = core.playing();

        // Capa: respira quando toca e encolhe quando para
        let k = ease(ui, ui.scope_id().with("tocando"), playing, 0.35);
        let slot = rect(r.left(), r.top() - 1.0, 104.0, 104.0);
        let beat = core.bands[0] * 0.02 * k;
        let art = Rect::from_center_size(slot.center(), slot.size() * (0.90 + 0.10 * k + beat));
        if let Some(c) = track.as_ref().and_then(|t| t.tint()) {
            let glow = RectShape::filled(art.expand(2.0).translate(vec2(0.0, 5.0)), CornerRadius::same(22), rgba(c, 0.20 + 0.24 * k)).with_blur_width(30.0);
            ui.painter().add(glow);
        }
        cover(ui, art, 17.0, core.cover());
        if let Some(t) = &track {
            self.badge(ui, core, art, &t.source);
        }

        // Textos
        let x = slot.right() + 20.0;
        let w = r.right() - x - 176.0;
        let (title, artist, album) = track.as_ref().map_or(("Nada tocando", "Dê play em qualquer app", ""), |t| (&t.title, &t.artist, &t.album));
        marquee(ui, rect(x, r.top() + 12.0, w, 26.0), title, 19.0, Weight::Bold, ink(1.0));
        text(ui, rect(x, r.top() + 39.0, w, 20.0), Align::LEFT, artist, 14.0, Weight::Semi, color);
        self.source(ui, rect(x, r.top() + 62.0, w, 20.0), core, album);

        // Controles
        let cx = r.right() - 78.0;
        let y = r.top() + 36.0;
        if solid_button(ui, pos2(cx - 56.0, y), 21.0, "anterior", Solid::Prev, 0.72) {
            core.media.send(Cmd::Prev);
        }
        if solid_button(ui, pos2(cx, y), 29.0, "tocar", if playing { Solid::Pause } else { Solid::Play }, 1.0) {
            core.media.send(Cmd::Toggle);
        }
        if solid_button(ui, pos2(cx + 56.0, y), 21.0, "próxima", Solid::Next, 0.72) {
            core.media.send(Cmd::Next);
        }
        let y = y + 48.0;
        let on = |v: bool| if v { accent_ink() } else { ink(0.55) };
        let (shuffle, repeat) = track.as_ref().map_or((None, None), |t| (t.shuffle, t.repeat));
        if icon_button_color(ui, pos2(cx - 56.0, y), 15.0, "aleatório", Icon::Shuffle, "Aleatório", on(shuffle == Some(true)), shuffle.is_some()) {
            core.media.send(Cmd::Shuffle(shuffle != Some(true)));
        }
        if icon_button_color(ui, pos2(cx, y), 15.0, "letra", Icon::MicVocal, "Letra", on(self.lyrics), track.is_some()) {
            self.lyrics = !self.lyrics;
            core.lyrics.retry();
        }
        let icon_ = if repeat == Some(Repeat::One) { Icon::Repeat1 } else { Icon::Repeat };
        if icon_button_color(ui, pos2(cx + 56.0, y), 15.0, "repetir", icon_, "Repetir", on(repeat.is_some_and(|r| r != Repeat::Off)), repeat.is_some()) {
            core.media.send(Cmd::Repeat(match repeat {
                Some(Repeat::Off) => Repeat::All,
                Some(Repeat::All) => Repeat::One,
                _ => Repeat::Off,
            }));
        }

        self.progress(ui, rect(r.left(), r.top() + 112.0, r.width(), 24.0), core, color);
        if self.lyrics && track.is_some() {
            self.lyrics(ui, Rect::from_min_max(pos2(r.left(), r.top() + 176.0), r.max), core);
        }
    }

    /// Ícone do app de origem no canto da capa. Clicar volta para ele.
    fn badge(&self, ui: &Ui, core: &mut Core, art: Rect, source: &str) {
        let b = Rect::from_center_size(art.max - vec2(6.0, 6.0), Vec2::splat(28.0));
        let back = theme::mix(theme::current().tint, if theme::current().light { [255; 3] } else { [28; 3] }, 0.7);
        ui.painter().rect_filled(b.expand(2.5), 10.5, rgba(back, 0.96));
        let key = source_icon(core, source);
        match core.apps.icon(ui.ctx(), &key) {
            Some(tex) => Image::new((tex, b.size())).corner_radius(7.0).tint(Color32::WHITE.gamma_multiply(ui.opacity())).paint_at(ui, b),
            None => {
                ui.painter().rect_filled(b, 8.5, tint(core));
                bars(ui, b.shrink(7.5), &core.bands, Color32::from_gray(24));
            }
        }
        let name = source_name(source);
        let browser = ["Chrome", "Edge", "Firefox", "Opera", "Brave"].contains(&name.as_str());
        let resp = hit(ui, b, "origem", !browser);
        tooltip(ui, &resp, &name);
        if resp.clicked() {
            let target = if key.starts_with("shell:") { key } else { format!("shell:AppsFolder\\{source}") };
            if crate::services::system::launch(&target).is_ok() {
                core.ask_collapse = true;
            }
        }
    }

    /// Álbum e, com mais de um app tocando, a troca entre eles.
    fn source(&self, ui: &Ui, r: Rect, core: &mut Core, album: &str) {
        let Some(now) = core.track.as_ref().map(|t| t.source.clone()) else { return };
        if core.sources.len() < 2 {
            return text(ui, r, Align::LEFT, album, 12.0, Weight::Normal, ink(0.45));
        }
        let at = core.sources.iter().position(|s| *s == now).unwrap_or(0);
        let label = format!("{}  {}/{}", source_name(&now), at + 1, core.sources.len());
        let w = text_width(ui, &label, 11.5, Weight::Semi) + 34.0;
        let chip = Rect::from_min_size(r.min, vec2(w.min(r.width()), 21.0));
        let resp = hit(ui, chip, "fonte", true);
        ui.painter().rect_filled(chip, 10.5, ink(0.09 + 0.07 * resp.hovered() as u8 as f32));
        text(ui, chip.shrink2(vec2(10.0, 0.0)), Align::LEFT, &label, 11.5, Weight::Semi, ink(0.85));
        icon(ui, Icon::ChevronsUpDown, pos2(chip.right() - 12.0, chip.center().y), 11.0, ink(0.6));
        tooltip(ui, &resp, "Controlar outro app");
        if resp.clicked() {
            core.media.send(Cmd::Source(Some(core.sources[(at + 1) % core.sources.len()].clone())));
        }
    }

    fn progress(&mut self, ui: &Ui, r: Rect, core: &mut Core, color: Color32) {
        let track = core.track.as_ref();
        let dur = track.map_or(0.0, |t| t.dur);
        if self.seek.is_some_and(|(_, until)| until.is_some_and(|t| t <= Instant::now())) {
            self.seek = None;
        }
        let real = track.map_or(0.0, |t| if dur > 0.0 { t.position() / dur } else { 0.0 }) as f32;
        let mut frac = self.seek.map_or(real, |(f, _)| f);
        let d = drag(ui, r, "tempo", &mut frac, dur > 0.0, 0.0);
        if d.changed && d.held {
            self.seek = Some((frac, None));
        }
        if d.released && dur > 0.0 {
            core.media.send(Cmd::Seek(frac as f64 * dur));
            self.seek = Some((frac, Some(Instant::now() + HOLD_AFTER_SEEK)));
        }

        // Trilha, onda do que já tocou e o marcador
        let (x0, x1, y) = (r.left(), r.right(), r.center().y);
        let x = x0 + (x1 - x0) * frac;
        if x < x1 - 5.0 {
            ui.painter().line_segment([pos2(x + 5.0, y), pos2(x1, y)], Stroke::new(3.0, ink(0.17)));
        }
        let playing = core.playing();
        let live = ease(ui, ui.scope_id().with("onda"), playing && !d.held, 0.4);
        let phase = ui.input(|i| (i.time * 4.2 % std::f64::consts::TAU) as f32);
        // A onda fica mais alta com o grave da música
        let height = (2.0 + 3.4 * core.bands[0]) * live;
        let n = ((x - x0) / 1.6) as usize;
        if n > 1 {
            let wave = (0..=n)
                .map(|i| {
                    let dx = (x - x0) * i as f32 / n as f32;
                    // Achata nas pontas, para a onda nascer e morrer na linha
                    let ends = (dx.min(x - x0 - dx) / 10.0).min(1.0);
                    pos2(x0 + dx, y + height * ends * (dx * 0.27 - phase).sin())
                })
                .collect();
            ui.painter().add(Shape::line(wave, Stroke::new(3.0, color)));
        }
        let hot = ease(ui, ui.scope_id().with("marca"), d.hot, 0.14);
        let mark = Rect::from_center_size(pos2(x, y), vec2(4.5 + 2.0 * hot, 14.0 + 5.0 * hot));
        ui.painter().rect_filled(mark, 2.5, ink(1.0));

        // Tempos e volume geral
        let row = rect(r.left(), r.bottom() + 2.0, r.width(), 22.0);
        let now = frac as f64 * dur;
        text_font(ui, row, Align::LEFT, &mmss(now.max(0.0) as u64), theme::mono(12.0), ink(0.7));
        text_font(ui, row, Align::RIGHT, &format!("-{}", mmss((dur - now).max(0.0) as u64)), theme::mono(12.0), ink(0.7));
        let (c, y) = (row.center().x, row.center().y);
        let muted = core.levels.muted;
        let mut v = core.levels.master.unwrap_or(0.0);
        if icon_button(ui, pos2(c - 92.0, y), 15.0, "mudo", speaker(v, muted), if muted { "Ligar o som" } else { "Silenciar" }, 0.7) {
            core.audio.set_muted(!muted);
        }
        if slider(ui, rect(c - 78.0, y - 9.0, 170.0, 18.0), "volume", &mut v, core.levels.master.is_some()) {
            core.audio.set_master(v);
        }
    }

    fn lyrics(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        let Some(t) = core.track.clone() else { return };
        hairline(ui, r.left(), r.right(), r.top() - 8.0);
        let found = core.lyrics.get(ui.ctx(), &t.title, &t.artist, &t.album, t.dur);
        let (lines, at): (Vec<(f64, String)>, Option<usize>) = match found {
            Lyrics::Synced(l) => {
                let at = lyrics::current(&l, t.position());
                (l, at)
            }
            Lyrics::Plain(l) => (l.into_iter().map(|s| (-1.0, s)).collect(), None),
            Lyrics::Loading | Lyrics::Unknown => return empty(ui, r, Icon::LoaderCircle, "Procurando a letra", &t.title),
            Lyrics::None => return empty(ui, r, Icon::MicOff, "Sem letra para esta música", "Nem toda música está no lrclib.net"),
            Lyrics::Offline => return empty(ui, r, Icon::WifiOff, "Sem conexão", "Não consegui falar com o lrclib.net"),
        };
        const LINE: f32 = 32.0;
        if at.is_none() && lines.first().is_some_and(|l| l.0 < 0.0) {
            // Letra sem tempo: rola à vontade
            return scroll(ui, r, "letra", lines.len() as f32 * 24.0, |ui, c| {
                for (i, (_, s)) in lines.iter().enumerate() {
                    text(ui, rect(c.left(), c.top() + i as f32 * 24.0, c.width(), 24.0), Align::LEFT, s, 14.0, Weight::Normal, ink(0.85));
                }
            });
        }
        self.scroll.to = at.map_or(0.0, |i| i as f32);
        if (self.scroll.to - self.scroll.x).abs() > 12.0 || !motion(ui) {
            self.scroll.jump(self.scroll.to);
        }
        self.scroll.step(ui.input(|i| i.stable_dt).min(0.05), 0.55, 0.9);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("letra"));
        child.set_clip_rect(r.intersect(ui.clip_rect()));
        let mid = r.center().y - 14.0;
        for (i, (time, s)) in lines.iter().enumerate() {
            let y = mid + (i as f32 - self.scroll.x) * LINE;
            if y < r.top() - LINE || y > r.bottom() + LINE {
                continue;
            }
            let edge = ((y - r.top()).min(r.bottom() - y) / 46.0).clamp(0.0, 1.0);
            let now = (1.0 - (i as f32 - self.scroll.x).abs()).clamp(0.0, 1.0);
            let row = Rect::from_center_size(pos2(r.center().x, y), vec2(r.width(), LINE));
            let resp = hit(&child, row, i, true);
            let a = (0.36 + 0.64 * now + 0.2 * resp.hovered() as u8 as f32).min(1.0) * edge;
            let s = if s.is_empty() { "•••" } else { s };
            text(&child, row, Align::LEFT, s, 16.5 + 1.5 * now, Weight::Semi, ink(a));
            if resp.clicked() {
                core.media.send(Cmd::Seek(*time));
            }
        }
        if core.playing() {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
    }

    #[cfg(debug_assertions)]
    pub fn demo_lyrics(&mut self) {
        self.lyrics = true;
    }
}
