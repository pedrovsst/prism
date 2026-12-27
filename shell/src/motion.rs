//! Movimento: valores que perseguem um alvo como molas, iguais em qualquer ritmo de tela.

/// O jeito de se mover escolhido nas configurações.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// Rapidez, 1 é a normal; 0 desliga as animações
    pub speed: f32,
    /// 1 chega sem passar do ponto; menos que isso balança
    pub damp: f32,
}

impl Feel {
    /// Velocidade de 0 (desligada) a 3 (rápida) e elasticidade de 0 a 100.
    pub fn new(speed: i32, elastic: i32) -> Self {
        Feel { speed: [0.0, 0.6, 1.0, 1.7][speed.clamp(0, 3) as usize], damp: 1.0 - elastic.clamp(0, 100) as f32 * 0.0055 }
    }

    pub fn off(&self) -> bool {
        self.speed <= 0.0
    }

    /// O mesmo ritmo, sem balançar: para transparências e coisas que não podem passar do ponto.
    pub fn calm(self) -> Feel {
        Feel { damp: 1.0, ..self }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub to: f32,
    v: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Spring { x, to: x, v: 0.0 }
    }

    pub fn from(x: f32, to: f32) -> Self {
        Spring { x, to, v: 0.0 }
    }

    pub fn jump(&mut self, x: f32) {
        *self = Spring::at(x);
    }

    pub fn done(&self) -> bool {
        self.x == self.to && self.v == 0.0
    }

    /// Anda `dt` segundos; `rate` é a rapidez própria deste movimento. Devolve se o valor mudou.
    /// É a solução exata da mola, então o resultado não depende de quantos quadros a tela mostra.
    pub fn step(&mut self, dt: f32, rate: f32, feel: Feel) -> bool {
        if self.done() {
            return false;
        }
        if feel.off() {
            self.jump(self.to);
            return true;
        }
        let (w, z, a) = (rate * feel.speed, feel.damp, self.x - self.to);
        if z >= 0.999 {
            let (e, b) = ((-w * dt).exp(), self.v + w * a);
            self.x = self.to + (a + b * dt) * e;
            self.v = (self.v - w * b * dt) * e;
        } else {
            let wd = w * (1.0 - z * z).sqrt();
            let (e, (s, c)) = ((-z * w * dt).exp(), (wd * dt).sin_cos());
            let b = (self.v + z * w * a) / wd;
            self.x = self.to + e * (a * c + b * s);
            self.v = e * (wd * (b * c - a * s) - z * w * (a * c + b * s));
        }
        if (self.x - self.to).abs() < 0.0015 && self.v.abs() < 0.0015 * w {
            self.jump(self.to);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(feel: Feel, fps: f32, secs: f32) -> Vec<f32> {
        let mut s = Spring::from(0.0, 1.0);
        (0..(fps * secs) as usize)
            .map(|_| {
                s.step(1.0 / fps, 14.0, feel);
                s.x
            })
            .collect()
    }

    #[test]
    fn chega_e_para() {
        for elastic in [0, 40, 100] {
            let mut s = Spring::from(0.0, 1.0);
            let mut steps = 0;
            while s.step(0.01, 14.0, Feel::new(2, elastic)) {
                steps += 1;
                assert!(steps < 400, "não para: elasticidade {elastic}");
            }
            assert_eq!(s.x, 1.0);
        }
    }

    #[test]
    fn igual_em_qualquer_monitor() {
        for elastic in [0, 60] {
            let feel = Feel::new(2, elastic);
            let (a, b) = (run(feel, 60.0, 0.5), run(feel, 240.0, 0.5));
            for i in 0..a.len() {
                assert!((a[i] - b[i * 4 + 3]).abs() < 0.004, "quadro {i}: {} e {}", a[i], b[i * 4 + 3]);
            }
        }
    }

    #[test]
    fn sem_elasticidade_nao_passa_do_ponto() {
        assert!(run(Feel::new(2, 0), 100.0, 2.0).iter().all(|x| *x <= 1.0));
        assert!(run(Feel::new(2, 80), 100.0, 2.0).iter().any(|x| *x > 1.02));
    }

    #[test]
    fn desligada_vai_direto() {
        let mut s = Spring::from(0.0, 1.0);
        assert!(s.step(0.01, 14.0, Feel::new(0, 50)));
        assert_eq!(s.x, 1.0);
        assert!(!s.step(0.01, 14.0, Feel::new(0, 50)));
    }
}
