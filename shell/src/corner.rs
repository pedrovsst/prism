//! O canto inferior direito da tela: um clique mostra a área de trabalho, outro traz as janelas de volta.
use crate::glass::{self, Rect};
use crate::motion::{Feel, Spring};
use crate::surface::{Font, Surface, Text};
use crate::sys::screen;
use windows::Win32::Foundation::RECT;
use windows::core::PCWSTR;

const W: f32 = 180.0;
const H: f32 = 56.0;
const HINT: &str = "Área de trabalho";

pub struct Corner {
    pub s: Surface,
    k: f32,
    /// A faixa de baixo é do Dock: há lugar para uma área maior sem cobrir nenhuma janela
    roomy: bool,
    over: bool,
    feel: Feel,
    grow: Spring,
    pub dirty: bool,
}

/// Tamanho do pedaço que aceita o clique, encostado no canto.
fn zone(roomy: bool, k: f32) -> (i32, i32) {
    let (w, h) = if roomy { (14.0, 44.0) } else { (6.0, 6.0) };
    ((w * k).round() as i32, (h * k).round() as i32)
}

impl Corner {
    pub fn new(class: PCWSTR, k: f32, roomy: bool, feel: Feel) -> windows::core::Result<Self> {
        let s = Surface::new(class, "Prism Shell Canto")?;
        let mut c = Corner { s, k, roomy, over: false, feel, grow: Spring::at(0.0), dirty: true };
        c.place();
        Ok(c)
    }

    pub fn apply(&mut self, roomy: bool, feel: Feel) {
        (self.roomy, self.feel, self.dirty) = (roomy, feel, true);
    }

    pub fn place(&mut self) {
        let (w, h) = ((W * self.k).round() as i32, (H * self.k).round() as i32);
        let (sw, sh) = screen();
        self.s.place(sw - w, sh - h, w, h);
        self.dirty = true;
    }

    /// O ponto da janela está no canto que aceita o clique?
    pub fn has(&self, x: i32, y: i32) -> bool {
        let (w, h) = zone(self.roomy, self.k);
        x >= self.s.out.w - w && y >= self.s.out.h - h
    }

    pub fn hover(&mut self, at: Option<(i32, i32)>) {
        let over = at.is_some_and(|(x, y)| self.has(x, y));
        self.dirty |= over != self.over;
        self.over = over;
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.grow.to = self.over as i32 as f32;
        self.grow.step(dt, 26.0, self.feel.calm())
    }

    pub fn draw(&mut self, t: &mut Text) {
        let (k, g) = (self.k, self.grow.x);
        let (w, h) = (self.s.out.w, self.s.out.h);
        // Escondida, a janela existe só no canto: o resto dela não pode segurar cliques
        let (zw, zh) = zone(self.roomy, k);
        self.s.clip(if self.over || g > 0.0 {
            RECT { left: 0, top: 0, right: w, bottom: h }
        } else {
            RECT { left: w - zw, top: h - zh, right: w, bottom: h }
        });
        let mut c = self.s.out.canvas();
        c.px.fill(0);
        if g > 0.0 {
            let (w, h) = (w as f32, h as f32);
            glass::fill(&mut c, Rect { x: w - 6.0 * k, y: h - 42.0 * k, w: 3.0 * k, h: 34.0 * k }, 1.5 * k, 0xffffff, 0.9 * g);
            let tw = t.width(Font::Normal, HINT);
            let (pw, ph) = (tw + 22.0 * k, 26.0 * k);
            let r = Rect { x: (w - 14.0 * k - pw).round(), y: (h - 25.0 * k - ph / 2.0).round(), w: pw, h: ph };
            glass::fill(&mut c, r, ph / 2.0, 0x16161c, 0.80 * g);
            t.draw(&mut c, Font::Normal, HINT, r.x + 11.0 * k, r.y + ph / 2.0, tw + 1.0, 0xffffff, g);
        }
        self.s.present();
    }
}
