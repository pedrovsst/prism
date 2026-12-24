//! Movimento com mola: segue o alvo de forma contínua, mesmo se ele mudar no meio do caminho.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub to: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Self { x, v: 0.0, to: x }
    }

    pub fn jump(&mut self, x: f32) {
        *self = Self::at(x);
    }

    /// `response` é o tempo aproximado do movimento em segundos; `damping` 1 não balança, menos balança.
    pub fn step(&mut self, dt: f32, response: f32, damping: f32) {
        if self.done() {
            self.x = self.to;
            self.v = 0.0;
            return;
        }
        // Passos curtos deixam a conta estável mesmo se um quadro demorar
        let steps = (dt / 0.004).ceil().max(1.0);
        let h = dt / steps;
        let w = std::f32::consts::TAU / response.max(0.01);
        for _ in 0..steps as u32 {
            let a = w * w * (self.to - self.x) - 2.0 * damping * w * self.v;
            self.v += a * h;
            self.x += self.v * h;
        }
    }

    pub fn done(&self) -> bool {
        // Tolerância proporcional: vale para pixels e para valores de 0 a 1
        let e = (self.to.abs() * 0.0008).max(0.0015);
        (self.x - self.to).abs() < e && self.v.abs() < e * 12.0
    }
}

/// Começa rápido e desacelera.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(damping: f32, dt: f32) -> (f32, bool) {
        let mut s = Spring::at(0.0);
        s.to = 100.0;
        let mut peak: f32 = 0.0;
        for _ in 0..(2.0 / dt) as u32 {
            s.step(dt, 0.4, damping);
            peak = peak.max(s.x);
        }
        (peak, s.done())
    }

    #[test]
    fn settles_on_target_at_any_frame_rate() {
        for dt in [1.0 / 144.0, 1.0 / 60.0, 1.0 / 15.0] {
            let (peak, done) = run(0.75, dt);
            assert!(done && peak > 100.5 && peak < 110.0, "dt {dt}: pico {peak}");
            let (peak, done) = run(1.0, dt);
            assert!(done && peak < 100.5, "dt {dt}: pico {peak}");
        }
    }
}
