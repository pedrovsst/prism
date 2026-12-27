//! A barra de menus no topo: programa em uso à esquerda, rede, som, bateria e relógio à direita.
use crate::apps;
use crate::dock::ink_dark;
use crate::glass::{self, Icon, Rect, Shape, Style};
use crate::surface::{Font, Surface, Text};
use crate::sys::{Net, Reserve, screen};
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Menu,
    App,
    Tray,
    Net,
    Volume,
    Battery,
    Clock,
}

/// Tudo que aparece escrito. Só redesenha quando muda.
#[derive(Clone, PartialEq, Default)]
pub struct Info {
    pub app: String,
    pub title: String,
    pub volume: Option<(i32, bool)>,
    pub battery: Option<(u8, bool)>,
    pub net: Option<Net>,
    pub clock: String,
}

pub struct Bar {
    pub s: Surface,
    reserve: Reserve,
    scale: f32,
    pub info: Info,
    logo: Option<Icon>,
    spots: Vec<(Spot, Rect)>,
    hover: Option<Spot>,
    pub dirty: bool,
}

pub const HEIGHT: f32 = 28.0;

impl Bar {
    pub fn new(scale: f32) -> windows::core::Result<Self> {
        let s = Surface::new(crate::class(), "Prism Shell Barra")?;
        let exe = std::env::current_exe().unwrap_or_default();
        let logo = apps::icon_of(&exe.to_string_lossy(), (18.0 * scale / 2.0).round() as i32 * 2);
        let reserve = Reserve::new(s.hwnd);
        let mut b = Bar { s, reserve, scale, info: Info::default(), logo, spots: vec![], hover: None, dirty: true };
        b.place();
        Ok(b)
    }

    pub fn place(&mut self) {
        let h = (HEIGHT * self.scale).round() as i32;
        let r = self.reserve.set(true, h);
        self.s.place(0, r.top, screen().0, h);
        self.dirty = true;
    }

    pub fn capture(&mut self) -> bool {
        let h = self.s.out.h;
        self.s.capture(0..h)
    }

    pub fn set(&mut self, info: Info) {
        self.dirty |= info != self.info;
        self.info = info;
    }

    pub fn at(&self, x: f32) -> Option<(Spot, Rect)> {
        self.spots.iter().find(|(_, r)| x >= r.x && x < r.x + r.w).copied()
    }

    pub fn hover(&mut self, x: Option<f32>) {
        let h = x.and_then(|x| self.at(x)).map(|s| s.0);
        self.dirty |= h != self.hover;
        self.hover = h;
    }

    pub fn draw(&mut self, text: &mut Text, style: &Style) {
        let scale = self.scale;
        let mut c = self.s.out.canvas();
        let (w, h) = (c.w as f32, c.h as f32);
        c.px.fill(0);
        // Maior que a tela em cima e dos lados: só a borda de baixo aparece
        let far = 60.0 * scale;
        let shape = Shape { r: Rect { x: -far, y: -far, w: w + far * 2.0, h: h + far }, radius: 0.0, bezel: 7.0 * scale, scale, shadow: 0.0 };
        glass::pane(&mut c, &self.s.back, style, &shape);
        let ink = if ink_dark(self.s.back.luma(Rect { x: 0.0, y: 0.0, w, h }), style) { 0x101014 } else { 0xffffff };
        let (mid, pad) = (h / 2.0, 10.0 * scale);

        // As áreas são medidas antes, para o realce ficar por baixo do texto
        let i = &self.info;
        let mut right: Vec<(Spot, Font, String)> = vec![(Spot::Clock, Font::Normal, i.clock.clone())];
        if let Some((v, plugged)) = i.battery {
            right.push((Spot::Battery, Font::Normal, format!("{v}%")));
            right.push((Spot::Battery, Font::Symbol, battery_glyph(v, plugged).into()));
        }
        if let Some((v, mute)) = i.volume {
            right.push((Spot::Volume, Font::Normal, if mute { "Mudo".into() } else { format!("{v}%") }));
            let g = if mute { '\u{E74F}' } else { ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'][((v + 32) / 33).clamp(0, 3) as usize] };
            right.push((Spot::Volume, Font::Symbol, g.into()));
        }
        if let Some(n) = i.net {
            let g = match n {
                Net::Wifi => '\u{E701}',
                Net::Cable => '\u{E839}',
                Net::Off => '\u{EB55}',
            };
            right.push((Spot::Net, Font::Symbol, g.into()));
        }
        right.push((Spot::Tray, Font::Symbol, '\u{E70E}'.into()));

        self.spots.clear();
        let mut placed = vec![];
        let mut x = w - 6.0 * scale;
        for (k, (spot, font, s)) in right.iter().enumerate() {
            let tw = text.width(*font, s);
            // Símbolo e número da mesma peça dividem a área
            let same = k > 0 && right[k - 1].0 == *spot;
            x -= if same { 5.0 * scale } else { pad } + tw;
            placed.push((*font, s, x, tw));
            if same {
                let r = &mut self.spots.last_mut().unwrap().1;
                r.w += r.x - (x - pad);
                r.x = x - pad;
            } else {
                self.spots.push((*spot, Rect { x: x - pad, y: 0.0, w: tw + pad * 2.0, h }));
            }
            if right.get(k + 1).is_none_or(|n| n.0 != *spot) {
                x -= pad;
            }
        }
        let logo = 18.0 * scale;
        self.spots.push((Spot::Menu, Rect { x: 4.0 * scale, y: 0.0, w: logo + pad * 2.0, h }));
        let name_x = 4.0 * scale + logo + pad * 3.0;
        let name_w = text.width(Font::Bold, &i.app).min(220.0 * scale);
        if !i.app.is_empty() {
            self.spots.push((Spot::App, Rect { x: name_x - pad, y: 0.0, w: name_w + pad * 2.0, h }));
        }
        if let Some((_, r)) = self.spots.iter().find(|s| Some(s.0) == self.hover) {
            let r = Rect { x: r.x + 2.0, y: 3.0 * scale, w: r.w - 4.0, h: h - 6.0 * scale };
            glass::fill(&mut c, r, 6.0 * scale, ink, 0.16);
        }
        if let Some(l) = &self.logo {
            l.draw(&mut c, 4.0 * scale + pad, (mid - logo / 2.0).round(), logo, 1.0);
        }
        text.draw(&mut c, Font::Bold, &i.app, name_x, mid, name_w + 2.0, ink, 1.0);
        // O título para antes do centro, que é o lugar da ilha
        let title_x = name_x + name_w + pad * 1.8;
        let room = w / 2.0 - 190.0 * scale - title_x;
        if room > 60.0 * scale && i.title != i.app {
            text.draw(&mut c, Font::Normal, &i.title, title_x, mid, room, ink, 0.72);
        }
        for (font, s, x, tw) in placed {
            text.draw(&mut c, font, s, x, mid, tw + 2.0, ink, 0.95);
        }
        self.s.present();
    }
}

fn battery_glyph(v: u8, plugged: bool) -> char {
    let step = (v as u32 + 5) / 10;
    let base = if plugged { 0xEBAB } else { 0xEBA0 };
    char::from_u32(base + step.min(10)).unwrap_or('\u{EBA0}')
}

pub fn clock() -> String {
    let t = unsafe { GetLocalTime() };
    format_clock(t.wDayOfWeek, t.wDay, t.wMonth, t.wHour, t.wMinute)
}

fn format_clock(week: u16, day: u16, month: u16, hour: u16, min: u16) -> String {
    const WEEK: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
    const MONTH: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
    format!("{}, {day} de {}   {hour:02}:{min:02}", WEEK[week as usize % 7], MONTH[(month.max(1) as usize - 1) % 12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relogio_em_portugues() {
        assert_eq!(format_clock(5, 25, 12, 9, 5), "sex, 25 de dez   09:05");
    }

    #[test]
    fn bateria_dentro_da_fonte() {
        assert_eq!(battery_glyph(0, false), '\u{EBA0}');
        assert_eq!(battery_glyph(100, false), '\u{EBAA}');
        assert_eq!(battery_glyph(100, true), '\u{EBB5}');
    }
}
