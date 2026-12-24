//! O que as abas compartilham com a ilha: configurações, serviços, avisos e pedidos.
use crate::app::Tab;
use crate::config::{Config, action};
use crate::services::apps::Apps;
use crate::services::audio::{Audio, Levels};
use crate::services::capture::{self, Done, Loupe, Outbox};
use crate::services::clipboard::History;
use crate::services::lyrics::Finder;
use crate::services::media::{Media, Track};
use crate::services::notes::Notes;
use crate::services::pomodoro::Pomodoro;
use crate::services::record::Recorder;
use crate::services::shelf::Shelf;
use crate::services::stats::Monitor;
use crate::services::system;
use crate::theme::Rgb;
use egui::{ColorImage, Context, TextureHandle, TextureId};
use lucide_icons::Icon;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Aviso curto. Com a ilha fechada, ela abre um pouco para mostrar.
#[derive(Clone)]
pub struct Toast {
    pub icon: Icon,
    pub text: String,
    /// Bolinha de cor, para a pipeta
    pub color: Option<Rgb>,
    /// O que abrir ao clicar
    pub open: Option<String>,
    pub born: Instant,
    pub secs: f32,
}

impl Toast {
    pub fn left(&self) -> f32 {
        self.secs - self.born.elapsed().as_secs_f32()
    }
}

pub struct Core {
    pub cfg: Config,
    pub media: Media,
    pub audio: Audio,
    pub clips: History,
    pub pomodoro: Pomodoro,
    pub apps: Apps,
    pub lyrics: Finder,
    pub notes: Notes,
    pub shelf: Shelf,
    pub stats: Monitor,
    pub out: Outbox,
    done: Receiver<Done>,
    pub recorder: Option<Recorder>,
    pub loupe: Arc<Mutex<Option<Loupe>>>,
    pub picking: bool,
    pub awake: bool,
    pub toast: Option<Toast>,
    /// Estado lido uma vez por quadro
    pub track: Option<Track>,
    pub sources: Vec<String>,
    pub levels: Levels,
    pub bands: [f32; 5],
    cover: Option<(Arc<ColorImage>, TextureHandle)>,
    /// Música inventada das fotos de teste
    #[cfg(debug_assertions)]
    pub demo: Option<Track>,
    // Pedidos das abas, atendidos pela ilha
    pub go: Option<Tab>,
    pub ask_browse: bool,
    pub ask_quit: bool,
    pub ask_collapse: bool,
    pub drag_out: Option<Vec<String>>,
    save_at: Option<Instant>,
}

impl Core {
    pub fn new(ctx: &Context) -> Self {
        let cfg = Config::load();
        let (tx, done) = channel();
        Self {
            media: Media::start(ctx.clone()),
            audio: Audio::start(ctx.clone()),
            clips: History::start(ctx.clone()),
            pomodoro: Pomodoro::new(&cfg),
            apps: Apps::start(ctx.clone()),
            lyrics: Finder::default(),
            notes: Notes::load(),
            shelf: Shelf::load(),
            stats: Monitor::start(ctx.clone()),
            out: Outbox { tx, ctx: ctx.clone() },
            done,
            recorder: None,
            loupe: Arc::default(),
            picking: false,
            awake: false,
            toast: None,
            track: None,
            sources: vec![],
            levels: Levels::default(),
            bands: [0.0; 5],
            cover: None,
            #[cfg(debug_assertions)]
            demo: None,
            go: None,
            ask_browse: false,
            ask_quit: false,
            ask_collapse: false,
            drag_out: None,
            save_at: None,
            cfg,
        }
    }

    /// Lê o estado dos serviços para este quadro.
    pub fn refresh(&mut self, ctx: &Context) {
        let media = self.media.state();
        self.track = media.track;
        self.sources = media.sources;
        self.levels = self.audio.levels();
        self.bands = self.audio.bands();
        #[cfg(debug_assertions)]
        if let Some(t) = &self.demo {
            self.track = Some(t.clone());
            self.sources.clear();
            let t = ctx.input(|i| i.time) as f32;
            self.bands = std::array::from_fn(|i| 0.45 + 0.4 * (t * (5.0 + i as f32 * 1.7) + i as f32).sin());
        }
        let img = self.track.as_ref().and_then(|t| t.cover.clone());
        let same = match (&self.cover, &img) {
            (Some((old, _)), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.cover = img.map(|i| (i.clone(), ctx.load_texture("capa", i, Default::default())));
        }
    }

    pub fn cover(&self) -> Option<TextureId> {
        self.cover.as_ref().map(|(_, t)| t.id())
    }

    pub fn playing(&self) -> bool {
        self.track.as_ref().is_some_and(|t| t.playing)
    }

    // ---------- avisos ----------

    pub fn say(&mut self, icon: Icon, text: impl Into<String>) {
        self.toast(Toast { icon, text: text.into(), color: None, open: None, born: Instant::now(), secs: 2.6 });
    }

    pub fn toast(&mut self, t: Toast) {
        self.toast = Some(t);
        self.out.ctx.request_repaint();
    }

    // ---------- configurações ----------

    /// Salva depois de 400 ms parado, para não gravar a cada pixel de um slider.
    pub fn save_soon(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(400));
        self.out.ctx.request_repaint_after(Duration::from_millis(410));
    }

    pub fn save_if_due(&mut self, force: bool) {
        if self.save_at.is_some_and(|t| force || t <= Instant::now()) {
            self.save_at = None;
            self.cfg.save();
        }
        self.notes.save_if_due(force);
        if self.notes.dirty() {
            self.out.ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    pub fn add_app(&mut self, path: &str) {
        let path = path.trim().trim_matches('"').to_owned();
        if !path.is_empty() && !self.cfg.apps.contains(&path) {
            self.cfg.apps.push(path);
            self.save_soon();
        }
    }

    // ---------- ações ----------

    /// Está ligada agora? Vale para as ações de liga e desliga.
    pub fn action_on(&self, id: &str) -> bool {
        match id {
            "record" => self.recorder.is_some(),
            "awake" => self.awake,
            "mic" => self.levels.mic_muted == Some(true),
            "picker" => self.picking,
            _ => false,
        }
    }

    pub fn action_label(&self, id: &str) -> &'static str {
        match id {
            "record" if self.recorder.is_some() => "Parar gravação",
            "mic" if self.levels.mic_muted == Some(true) => "Mic mudo",
            _ => action(id).map_or("", |a| a.1),
        }
    }

    pub fn open(&mut self, target: &str) {
        match system::launch(target) {
            Ok(()) => self.ask_collapse = true,
            Err(e) => self.say(Icon::TriangleAlert, e),
        }
    }

    pub fn run(&mut self, id: &str) {
        match id {
            "area" => self.open("ms-screenclip:"),
            "fullscreen" => {
                self.ask_collapse = true;
                capture::fullscreen(&self.out);
            }
            "ocr" => {
                self.ask_collapse = true;
                capture::read_text(&self.out);
            }
            "qr" => {
                self.ask_collapse = true;
                capture::read_qr(&self.out);
            }
            "picker" => {
                self.ask_collapse = true;
                if !self.picking {
                    self.picking = true;
                    capture::pick_color(&self.out, self.loupe.clone());
                }
            }
            "record" => match self.recorder.take() {
                Some(r) => {
                    r.stop();
                    self.say(Icon::Video, "Salvando o vídeo…");
                }
                None => {
                    self.ask_collapse = true;
                    self.recorder = Some(Recorder::start(&self.out));
                }
            },
            "clean_text" => capture::clean_text(&self.out),
            "command" => self.go = Some(Tab::Search),
            "calculator" => self.open("calc.exe"),
            "task_manager" => self.open("taskmgr.exe"),
            "lock" => {
                if let Err(e) = system::lock() {
                    self.say(Icon::TriangleAlert, e);
                }
            }
            "terminal" => {
                if system::launch("wt.exe").is_ok() {
                    self.ask_collapse = true;
                } else {
                    self.open("cmd.exe");
                }
            }
            "mic" => match self.levels.mic_muted {
                Some(m) => {
                    self.audio.set_mic_muted(!m);
                    self.levels.mic_muted = Some(!m);
                    let (i, s) = if m { (Icon::Mic, "Microfone ligado") } else { (Icon::MicOff, "Microfone mudo") };
                    self.say(i, s);
                }
                None => self.say(Icon::MicOff, "Nenhum microfone encontrado"),
            },
            "awake" => {
                self.awake = !self.awake;
                system::keep_awake(self.awake);
                self.say(Icon::Coffee, if self.awake { "O PC não vai dormir" } else { "O PC pode dormir de novo" });
            }
            "dark_mode" => {
                let dark = !system::windows_dark();
                std::thread::spawn(move || system::set_windows_dark(dark));
                self.say(if dark { Icon::Moon } else { Icon::Sun }, if dark { "Windows no tema escuro" } else { "Windows no tema claro" });
            }
            "desktop" => {
                self.ask_collapse = true;
                system::show_desktop();
            }
            "downloads" => self.open("shell:Downloads"),
            "settings" => self.open("ms-settings:"),
            _ => {}
        }
    }

    /// Resultados que chegaram das ações.
    pub fn collect(&mut self) {
        while let Ok(d) = self.done.try_recv() {
            let base = Toast { icon: Icon::Check, text: String::new(), color: None, open: None, born: Instant::now(), secs: 4.0 };
            match d {
                Done::Shot(p) => self.toast(Toast {
                    icon: Icon::Image,
                    text: "Print salvo e copiado".into(),
                    open: Some(p.to_string_lossy().into()),
                    ..base
                }),
                Done::Video(p) => {
                    self.recorder = None;
                    self.toast(Toast {
                        icon: Icon::Video,
                        text: "Vídeo salvo. Clique para abrir".into(),
                        open: Some(p.to_string_lossy().into()),
                        secs: 6.0,
                        ..base
                    });
                }
                Done::Text(t) => {
                    let line: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
                    self.toast(Toast { icon: Icon::ScanText, text: format!("Copiado: {line}"), ..base });
                }
                Done::Qr(list) => {
                    let s = list[0].clone();
                    crate::services::clipboard::set_text(&s);
                    let link = s.starts_with("http://") || s.starts_with("https://");
                    let short: String = s.chars().take(46).collect();
                    // Só abre se o usuário clicar: o endereço vem de fora
                    self.toast(Toast {
                        icon: Icon::QrCode,
                        text: if link { format!("Abrir {short}") } else { format!("Copiado: {short}") },
                        open: link.then_some(s),
                        secs: 8.0,
                        ..base
                    });
                }
                Done::Color(c) => {
                    self.toast(Toast { icon: Icon::Pipette, text: format!("{} copiado", crate::theme::to_hex(c).to_uppercase()), color: Some(c), ..base });
                }
                Done::Note(s) => self.say(Icon::Info, s),
                Done::Failed(s) => {
                    if self.recorder.as_ref().is_some_and(|r| r.ended()) {
                        self.recorder = None;
                    }
                    self.toast(Toast { icon: Icon::TriangleAlert, text: s, ..base });
                }
            }
        }
        // A pipeta fecha sozinha quando a thread termina
        if self.picking && self.loupe.lock().unwrap().is_none() && self.pick_started() {
            self.picking = false;
        }
    }

    fn pick_started(&self) -> bool {
        // A lente existe enquanto a thread segura uma cópia do endereço dela
        Arc::strong_count(&self.loupe) == 1
    }

    pub fn close(&mut self) {
        self.save_if_due(true);
        if let Some(r) = self.recorder.take() {
            r.stop();
            // Espera o vídeo ser fechado direito
            let _ = self.done.recv_timeout(Duration::from_secs(5));
        }
        system::keep_awake(false);
    }
}
