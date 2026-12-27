//! Copia o que está atrás das peças numa linha de execução própria. Cada cópia espera a placa de vídeo por
//! uns 16 ms: feita junto com o desenho, travaria as animações.
use crate::glass::Backdrop;
use crate::surface::Dib;
use std::ops::Range;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

/// Acorda o laço principal: chegou algo de outra linha de execução.
pub const WM_WAKE: u32 = WM_APP + 2;

/// Um pedaço da tela para acompanhar.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// Janela que vai receber as imagens
    pub id: isize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Linhas em que uma mudança importa
    pub rows: Range<i32>,
    pub blur: i32,
}

enum Order {
    Watch(View),
    Forget(isize),
    /// Intervalo entre cópias enquanto o fundo muda
    Pace(Duration),
    /// Algo está se mexendo na tela
    Busy(bool),
}

pub struct Eye {
    orders: Sender<Order>,
    news: Receiver<(isize, Backdrop)>,
}

impl Eye {
    /// Quem chama é quem vai receber os avisos.
    pub fn new() -> Self {
        let (orders, inbox) = channel();
        let (out, news) = channel();
        let main = unsafe { GetCurrentThreadId() };
        std::thread::spawn(move || look(inbox, out, main));
        Eye { orders, news }
    }

    pub fn watch(&self, v: View) {
        let _ = self.orders.send(Order::Watch(v));
    }

    pub fn forget(&self, id: isize) {
        let _ = self.orders.send(Order::Forget(id));
    }

    pub fn pace(&self, ms: u64) {
        let _ = self.orders.send(Order::Pace(Duration::from_millis(ms)));
    }

    /// Cada cópia custa um quadro ao Windows inteiro: durante uma animação elas ficam raras.
    pub fn busy(&self, on: bool) {
        let _ = self.orders.send(Order::Busy(on));
    }

    /// Imagens novas, só a última de cada janela.
    pub fn news(&self) -> Vec<(isize, Backdrop)> {
        let mut all: Vec<(isize, Backdrop)> = vec![];
        while let Ok(n) = self.news.try_recv() {
            all.retain(|a| a.0 != n.0);
            all.push(n);
        }
        all
    }
}

impl Default for Eye {
    fn default() -> Self {
        Self::new()
    }
}

struct Watched {
    view: View,
    shot: Dib,
    back: Backdrop,
    /// Cópias seguidas sem mudança
    still: u32,
}

/// Quanto esperar entre cópias. Fundo parado: olha cada vez menos.
fn rest(pace: Duration, busy: bool, still: u32) -> Duration {
    let ms = Duration::from_millis;
    let calm = if still < 8 { pace } else if still < 20 { pace.max(ms(90)) } else { pace.max(ms(180)) };
    if busy { calm.max((pace * 8).clamp(ms(120), ms(500))) } else { calm }
}

fn look(inbox: Receiver<Order>, out: Sender<(isize, Backdrop)>, main: u32) {
    let mut all: Vec<Watched> = vec![];
    let (mut pace, mut busy) = (Duration::from_millis(33), false);
    // `None`: já
    let mut last: Option<Instant> = None;
    loop {
        // Nada para olhar: dorme até receber um pedido
        let order = match (all.iter().map(|w| w.still).min(), last) {
            (None, _) => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            (Some(_), None) => inbox.try_recv().map_err(|e| if e == TryRecvError::Empty { RecvTimeoutError::Timeout } else { RecvTimeoutError::Disconnected }),
            (Some(n), Some(t)) => inbox.recv_timeout((t + rest(pace, busy, n)).saturating_duration_since(Instant::now())),
        };
        match order {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(first) => {
                for o in std::iter::once(first).chain(inbox.try_iter()) {
                    match o {
                        Order::Pace(p) => pace = p,
                        Order::Busy(b) => {
                            busy = b;
                            // Parou de se mexer: o vidro se atualiza na hora
                            if !b {
                                last = None;
                            }
                        }
                        Order::Forget(id) => all.retain(|w| w.view.id != id),
                        Order::Watch(v) => {
                            all.retain(|w| w.view.id != v.id);
                            let back = Backdrop::new(v.blur);
                            all.push(Watched { shot: Dib::new(v.w, v.h), view: v, back, still: 0 });
                            last = None;
                        }
                    }
                }
                if last.is_some() {
                    continue;
                }
            }
        }
        last = Some(Instant::now());
        for w in &mut all {
            let v = &w.view;
            let ok = unsafe {
                let screen = GetDC(None);
                let ok = BitBlt(w.shot.dc, 0, 0, v.w, v.h, Some(screen), v.x, v.y, SRCCOPY).is_ok();
                ReleaseDC(None, screen);
                ok
            };
            if ok && w.back.update(w.shot.px(), v.w, v.h, v.rows.clone()) {
                w.still = 0;
                if out.send((v.id, w.back.clone())).is_err() {
                    return;
                }
                unsafe {
                    let _ = PostThreadMessageW(main, WM_WAKE, WPARAM(0), LPARAM(0));
                }
            } else {
                w.still = w.still.saturating_add(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copias_ficam_raras_enquanto_algo_se_mexe() {
        let ms = Duration::from_millis;
        assert_eq!(rest(ms(33), false, 0), ms(33));
        assert_eq!(rest(ms(33), true, 0), ms(264));
        assert_eq!(rest(ms(10), true, 0), ms(120));
        assert_eq!(rest(ms(80), true, 30), ms(500));
        assert_eq!(rest(ms(33), false, 30), ms(180));
    }

    /// Copia um pedacinho da tela só na memória, para ver se o caminho todo funciona.
    #[test]
    #[ignore = "mexe em janelas, no teclado ou na tela: rodar com `--ignored`, sem jogo aberto"]
    fn a_imagem_chega_e_para_quando_pedido() {
        let eye = Eye::new();
        eye.watch(View { id: 7, x: 0, y: 0, w: 64, h: 48, rows: 0..48, blur: 3 });
        let wait = |ms: u64| {
            let end = std::time::Instant::now() + Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                if let Some(n) = eye.news().pop() {
                    return Some(n);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        };
        let (id, back) = wait(3000).expect("nenhuma imagem chegou");
        assert_eq!((id, back.w, back.h, back.radius), (7, 64, 48, 3));
        eye.forget(7);
        std::thread::sleep(Duration::from_millis(120));
        eye.news();
        assert!(wait(150).is_none(), "continuou olhando");
    }
}
