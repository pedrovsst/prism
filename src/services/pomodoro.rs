//! Relógio do Pomodoro: foco, pausa curta e pausa longa a cada quatro focos.
use crate::config::{Config, load_json, save_json};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Focus,
    Break,
    LongBreak,
    /// Tempo avulso, criado pela busca ("10 min")
    Timer,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Focus => "Foco",
            Phase::Break => "Pausa",
            Phase::LongBreak => "Pausa longa",
            Phase::Timer => "Timer",
        }
    }
}

/// Focos completos por dia.
#[derive(Default, Serialize, Deserialize)]
struct Log(BTreeMap<String, u32>);

pub struct Pomodoro {
    pub phase: Phase,
    total: Duration,
    left: Duration,
    /// Quando termina. None = parado
    ends: Option<Instant>,
    /// Focos completos desde a última pausa longa
    pub round: u32,
    log: Log,
}

fn minutes(cfg: &Config, p: Phase) -> Duration {
    Duration::from_secs(60 * match p {
        Phase::Focus | Phase::Timer => cfg.pomodoro_minutes,
        Phase::Break => cfg.break_minutes,
        Phase::LongBreak => cfg.long_break_minutes,
    } as u64)
}

impl Pomodoro {
    pub fn new(cfg: &Config) -> Self {
        let total = minutes(cfg, Phase::Focus);
        Self { phase: Phase::Focus, total, left: total, ends: None, round: 0, log: load_json("focos.json") }
    }

    pub fn running(&self) -> bool {
        self.ends.is_some()
    }

    /// Começou e ainda não terminou, mesmo pausado.
    pub fn active(&self) -> bool {
        self.running() || (self.left < self.total && !self.left.is_zero())
    }

    pub fn left(&self) -> Duration {
        self.ends.map_or(self.left, |e| e.saturating_duration_since(Instant::now()))
    }

    pub fn toggle(&mut self) {
        if self.running() {
            self.left = self.left();
            self.ends = None;
        } else {
            if self.left.is_zero() {
                self.left = self.total;
            }
            self.ends = Some(Instant::now() + self.left);
        }
    }

    /// Vai para uma fase, parado no começo dela.
    pub fn go(&mut self, phase: Phase, cfg: &Config) {
        self.phase = phase;
        self.total = minutes(cfg, phase);
        self.left = self.total;
        self.ends = None;
    }

    /// Começa um tempo avulso.
    pub fn timer(&mut self, total: Duration) {
        self.phase = Phase::Timer;
        self.total = total;
        self.left = total;
        self.ends = Some(Instant::now() + total);
    }

    /// Soma ou tira minutos do tempo atual, sem passar do que resta.
    pub fn adjust(&mut self, mins: i64) {
        let was = self.running();
        let left = self.left().as_secs_f64().ceil() as i64 + mins * 60;
        let left = Duration::from_secs(left.clamp(60, 180 * 60) as u64);
        self.total = self.total.max(left);
        if !was {
            self.total = left;
        }
        self.left = left;
        self.ends = was.then(|| Instant::now() + left);
    }

    /// Fase que vem depois desta.
    pub fn next_phase(&self) -> Phase {
        match self.phase {
            Phase::Focus if self.round > 0 && self.round.is_multiple_of(4) => Phase::LongBreak,
            Phase::Focus => Phase::Break,
            _ => Phase::Focus,
        }
    }

    /// Devolve true uma única vez, quando o tempo acaba.
    pub fn just_finished(&mut self, today: &str) -> bool {
        let done = self.running() && self.left().is_zero();
        if done {
            self.left = Duration::ZERO;
            self.ends = None;
            if self.phase == Phase::Focus {
                self.round += 1;
                *self.log.0.entry(today.into()).or_default() += 1;
                while self.log.0.len() > 60 {
                    self.log.0.pop_first();
                }
                save_json("focos.json", &self.log);
            }
        }
        done
    }

    pub fn done_on(&self, day: &str) -> u32 {
        self.log.0.get(day).copied().unwrap_or(0)
    }

    /// Quanto do tempo já passou, de 0 a 1.
    pub fn progress(&self) -> f32 {
        1.0 - self.left().as_secs_f32() / self.total.as_secs_f32().max(1.0)
    }

    pub fn text(&self) -> String {
        let s = self.left().as_secs_f64().ceil() as u64;
        if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> Pomodoro {
        let cfg = Config::default();
        let total = minutes(&cfg, Phase::Focus);
        Pomodoro { phase: Phase::Focus, total, left: total, ends: None, round: 0, log: Log::default() }
    }

    #[test]
    fn start_pause_and_adjust() {
        let mut p = clock();
        assert_eq!(p.text(), "25:00");
        p.toggle();
        assert!(p.running() && p.active());
        p.toggle();
        assert!(!p.running());
        p.adjust(5);
        assert_eq!(p.text(), "30:00");
        p.adjust(-500);
        assert_eq!(p.text(), "01:00");
    }

    #[test]
    fn long_break_comes_after_four_rounds() {
        let mut p = clock();
        for round in 1..=4 {
            p.round = round;
            let want = if round == 4 { Phase::LongBreak } else { Phase::Break };
            assert_eq!(p.next_phase(), want);
        }
        p.phase = Phase::Break;
        assert_eq!(p.next_phase(), Phase::Focus);
    }
}
