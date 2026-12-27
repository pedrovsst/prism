//! Só quando `PRISM_SONDA` aponta uma pasta: grava nela onde está cada ícone do Dock (`onde.txt`) e os quadros
//! de cada animação (`ritmo.txt`). É o que deixa testar o programa instalado, na tela de verdade, sem adivinhar.
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Um ícone e o ponto da tela em que fica o meio dele.
type Spot = (String, i32, i32);

pub struct Probe {
    dir: PathBuf,
    /// Começo do quadro anterior da animação em curso
    last: Option<Instant>,
    /// Hora em que ela começou
    began: String,
    /// Tempo desde o quadro anterior e trabalho deste, em milésimos de segundo
    frames: Vec<(f32, f32)>,
    /// Últimas posições gravadas
    spots: Vec<Spot>,
}

impl Probe {
    pub fn new() -> Option<Self> {
        std::env::var_os("PRISM_SONDA").map(|dir| Self::at(dir.into()))
    }

    fn at(dir: PathBuf) -> Self {
        Probe { dir, last: None, began: String::new(), frames: vec![], spots: vec![] }
    }

    /// Uma volta do laço principal, que começou em `start`. Os quadros só são gravados quando a animação
    /// termina, para não atrapalhar o que está sendo medido.
    pub fn tick(&mut self, moving: bool, start: Instant, spots: impl FnOnce() -> Vec<Spot>) {
        if moving {
            let gap = match self.last.replace(start) {
                Some(last) => (start - last).as_secs_f32() * 1000.0,
                None => {
                    let t = unsafe { GetLocalTime() };
                    self.began = format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
                    0.0
                }
            };
            self.frames.push((gap, start.elapsed().as_secs_f32() * 1000.0));
            // Na edição os ícones balançam sem parar: as posições não podem esperar o fim
            if self.frames.len() % 30 == 0 {
                self.mark(spots());
            }
        } else if self.last.take().is_some() {
            let frames: Vec<String> = self.frames.drain(..).map(|(gap, work)| format!("{gap:.2}/{work:.2}")).collect();
            let line = format!("{} {}\n", self.began, frames.join(" "));
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("ritmo.txt")).and_then(|mut f| f.write_all(line.as_bytes()));
            self.mark(spots());
        }
    }

    fn mark(&mut self, now: Vec<Spot>) {
        if now != self.spots {
            let text: String = now.iter().map(|(id, x, y)| format!("{id}|{x}|{y}\n")).collect();
            prism_shell::config::write(&self.dir.join("onde.txt"), &text);
            self.spots = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn grava_uma_linha_por_animacao() {
        let dir = std::env::temp_dir().join(format!("prism-sonda-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = Probe::at(dir.clone());
        let t = Instant::now();
        let spots = || vec![("inicio".to_string(), 10, 20)];
        for turn in 0..2 {
            for i in 0..3 {
                p.tick(true, t + Duration::from_millis(turn * 100 + i * 10), spots);
            }
            p.tick(false, t, spots);
            p.tick(false, t, || panic!("parado não grava de novo"));
        }
        let lines = std::fs::read_to_string(dir.join("ritmo.txt")).unwrap();
        assert_eq!(lines.lines().count(), 2);
        for l in lines.lines() {
            let gaps: Vec<&str> = l.split(' ').skip(1).map(|f| f.split('/').next().unwrap()).collect();
            assert_eq!(gaps, ["0.00", "10.00", "10.00"]);
        }
        assert_eq!(std::fs::read_to_string(dir.join("onde.txt")).unwrap(), "inicio|10|20\n");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
