//! Controle de mídia pela sessão de mídia do Windows (SMTC). Os comandos vão direto para o app que
//! está tocando. O Windows avisa quando algo muda, então não é preciso ficar perguntando.
use crate::theme::{Rgb, hsv_to_rgb, rgb_to_hsv};
use egui::{Color32, ColorImage, Context};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Props,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::Result;

const COVER_PX: u32 = 256;
/// O app às vezes publica o título antes da capa, então vale insistir um pouco.
const COVER_TRIES: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub dur: f64,
    pub cover: Option<Arc<ColorImage>>,
    /// Cores vivas da capa, da mais presente para a menos
    pub palette: Vec<Rgb>,
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    /// Identificador do app de origem
    pub source: String,
    pos: f64,
    /// Momento (segundos desde 1970) em que `pos` valia
    at: f64,
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl Track {
    /// Posição estimada para agora, em segundos.
    pub fn position(&self) -> f64 {
        let pos = if self.playing { self.pos + (now() - self.at).max(0.0) } else { self.pos };
        if self.dur > 0.0 { pos.min(self.dur) } else { pos }
    }

    pub fn tint(&self) -> Option<Rgb> {
        self.palette.first().copied()
    }

    #[cfg(test)]
    pub fn fake(pos: f64, at: f64, dur: f64, playing: bool) -> Self {
        Self { pos, at, dur, playing, ..Default::default() }
    }

    /// Música inventada para as fotos de teste, com a capa lida de um arquivo.
    #[cfg(debug_assertions)]
    pub fn demo(cover: Option<&std::path::Path>) -> Self {
        let cover = cover.and_then(|p| image::open(p).ok()).map(|i| {
            let i = i.resize_to_fill(COVER_PX, COVER_PX, image::imageops::FilterType::Triangle).to_rgba8();
            Arc::new(ColorImage::from_rgba_unmultiplied([COVER_PX as usize; 2], i.as_raw()))
        });
        Self {
            title: "Maré alta".into(),
            artist: "Orla".into(),
            album: "Vidro e sal".into(),
            playing: true,
            dur: 214.0,
            palette: cover.as_ref().map_or(vec![], |c| palette(c.pixels())),
            cover,
            shuffle: Some(true),
            repeat: Some(Repeat::Off),
            source: "Exemplo".into(),
            pos: 83.0,
            at: now(),
        }
    }
}

#[derive(Clone, Default)]
pub struct State {
    pub track: Option<Track>,
    /// Apps com mídia agora: identificadores, na ordem do Windows
    pub sources: Vec<String>,
}

pub enum Cmd {
    Toggle,
    Next,
    Prev,
    Seek(f64),
    Shuffle(bool),
    Repeat(Repeat),
    /// Passa a controlar outro app. None volta a seguir o Windows
    Source(Option<String>),
    Refresh,
}

pub struct Media {
    state: Arc<Mutex<State>>,
    tx: Sender<Cmd>,
}

/// Nome apresentável do app a partir do identificador que o Windows informa.
pub fn source_name(id: &str) -> String {
    let low = id.to_lowercase();
    let known = [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("308046b0af4a39cb", "Firefox"),
        ("firefox", "Firefox"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("vlc", "VLC"),
        ("zunemusic", "Reprodutor"),
        ("youtube", "YouTube Music"),
        ("deezer", "Deezer"),
        ("tidal", "TIDAL"),
        ("discord", "Discord"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
    ];
    if let Some((_, name)) = known.iter().find(|(k, _)| low.contains(k)) {
        return (*name).into();
    }
    let s = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let s = s.split(['!', '_']).next().unwrap_or(s);
    let s = s.trim_end_matches(".exe").rsplit('.').next().unwrap_or(s);
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

impl Media {
    pub fn start(ctx: Context) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let (tx, rx) = channel();
        let (shared, events) = (state.clone(), tx.clone());
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut me = Worker { manager: None, watch: None, cover: Cover::default(), chosen: None, tx: events };
            loop {
                let new = me.read().unwrap_or_default();
                // O Explorador reiniciado leva junto a ligação com o Windows, sem avisar: ela só passa a não achar
                // nada. Sem música à vista, a próxima leitura começa do zero
                if new.track.is_none() {
                    me.renew();
                }
                let missing_cover = new.track.as_ref().is_some_and(|t| t.cover.is_none()) && me.cover.tries < COVER_TRIES;
                let changed = {
                    let mut old = shared.lock().unwrap();
                    let key = |s: &State| {
                        let t = s.track.as_ref();
                        (
                            s.sources.clone(),
                            t.map(|t| (t.title.clone(), t.artist.clone(), t.playing, t.cover.is_some(), t.shuffle, t.repeat)),
                        )
                    };
                    let changed = key(&old) != key(&new);
                    *old = new;
                    changed
                };
                if changed {
                    ctx.request_repaint();
                }
                // Os eventos acordam na hora. A espera é só uma garantia para apps que não avisam
                let wait = if missing_cover { Duration::from_millis(350) } else { Duration::from_secs(4) };
                let mut next = rx.recv_timeout(wait);
                let started = Instant::now();
                loop {
                    match next {
                        Ok(Cmd::Refresh) => {}
                        Ok(cmd) => {
                            if let Err(e) = me.control(cmd) {
                                eprintln!("[mídia] comando falhou: {e}");
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    // Junta a rajada de avisos que vem a cada troca de música numa leitura só
                    if started.elapsed() > Duration::from_millis(150) {
                        break;
                    }
                    next = rx.recv_timeout(Duration::from_millis(40));
                }
            }
        });
        Self { state, tx }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn send(&self, cmd: Cmd) {
        // Muda na hora o que já se sabe, sem esperar o app responder
        if let Some(t) = &mut self.state.lock().unwrap().track {
            match &cmd {
                Cmd::Toggle => {
                    t.pos = t.position();
                    t.at = now();
                    t.playing = !t.playing;
                }
                Cmd::Seek(s) => (t.pos, t.at) = (*s, now()),
                Cmd::Shuffle(on) => t.shuffle = Some(*on),
                Cmd::Repeat(r) => t.repeat = Some(*r),
                _ => {}
            }
        }
        let _ = self.tx.send(cmd);
    }
}

/// Avisos registrados numa sessão. Ao sair, cancela todos.
struct Watch {
    session: Session,
    id: String,
    tokens: [i64; 3],
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

#[derive(Default)]
struct Cover {
    key: (String, String),
    tries: u8,
    image: Option<Arc<ColorImage>>,
    palette: Vec<Rgb>,
}

struct Worker {
    manager: Option<Manager>,
    watch: Option<Watch>,
    cover: Cover,
    chosen: Option<String>,
    tx: Sender<Cmd>,
}

impl Worker {
    fn manager(&mut self) -> Result<Manager> {
        if self.manager.is_none() {
            let m = Manager::RequestAsync()?.get()?;
            let (a, b) = (self.tx.clone(), self.tx.clone());
            m.SessionsChanged(&TypedEventHandler::new(move |_, _| {
                let _ = a.send(Cmd::Refresh);
                Ok(())
            }))?;
            m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                let _ = b.send(Cmd::Refresh);
                Ok(())
            }))?;
            self.manager = Some(m);
        }
        Ok(self.manager.clone().expect("acabou de criar"))
    }

    /// Esquece a ligação com o Windows; a próxima leitura pede outra.
    fn renew(&mut self) {
        (self.manager, self.watch) = (None, None);
    }

    fn session(&mut self) -> Result<Session> {
        let m = self.manager()?;
        if let Some(id) = &self.chosen {
            for s in m.GetSessions()? {
                if s.SourceAppUserModelId()? == id.as_str() {
                    return Ok(s);
                }
            }
            self.chosen = None; // o app escolhido fechou
        }
        m.GetCurrentSession()
    }

    fn watch(&mut self, session: &Session, id: &str) -> Result<()> {
        if self.watch.as_ref().is_some_and(|w| w.id == id && &w.session == session) {
            return Ok(());
        }
        let send = || {
            let tx = self.tx.clone();
            move || {
                let _ = tx.send(Cmd::Refresh);
            }
        };
        let (a, b, c) = (send(), send(), send());
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                a();
                Ok(())
            }))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                b();
                Ok(())
            }))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                c();
                Ok(())
            }))?,
        ];
        self.watch = Some(Watch { session: session.clone(), id: id.into(), tokens });
        Ok(())
    }

    fn read(&mut self) -> Result<State> {
        let sources = self
            .manager()?
            .GetSessions()?
            .into_iter()
            .filter_map(|s| s.SourceAppUserModelId().ok().map(|h| h.to_string()))
            .collect();
        Ok(State { track: self.track().ok(), sources })
    }

    fn track(&mut self) -> Result<Track> {
        let session = self.session()?;
        let source = session.SourceAppUserModelId()?.to_string();
        self.watch(&session, &source)?;
        let props = session.TryGetMediaPropertiesAsync()?.get()?;
        let line = session.GetTimelineProperties()?;
        let info = session.GetPlaybackInfo()?;
        let title = props.Title()?.to_string();
        let title = if title.is_empty() { "Sem título".into() } else { title };
        let artist = props.Artist()?.to_string();

        let key = (title.clone(), artist.clone());
        if key != self.cover.key {
            self.cover = Cover { key, ..Default::default() };
        }
        if self.cover.image.is_none() && self.cover.tries < COVER_TRIES {
            self.cover.tries += 1;
            self.cover.image = read_cover(&props).map(Arc::new);
            self.cover.palette = self.cover.image.as_ref().map_or(vec![], |i| palette(i.pixels()));
        }

        let controls = info.Controls()?;
        let shuffle = controls.IsShuffleEnabled()?.then(|| info.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false));
        let repeat = controls.IsRepeatEnabled()?.then(|| match info.AutoRepeatMode().and_then(|v| v.Value()) {
            Ok(RepeatMode::Track) => Repeat::One,
            Ok(RepeatMode::List) => Repeat::All,
            _ => Repeat::Off,
        });
        // O Windows conta em unidades de 100 ns desde 1601
        let updated = line.LastUpdatedTime()?.UniversalTime as f64 / 1e7 - 11_644_473_600.0;
        Ok(Track {
            title,
            artist,
            album: props.AlbumTitle()?.to_string(),
            playing: info.PlaybackStatus()? == Status::Playing,
            dur: line.EndTime()?.Duration as f64 / 1e7,
            cover: self.cover.image.clone(),
            palette: self.cover.palette.clone(),
            shuffle,
            repeat,
            source,
            pos: line.Position()?.Duration as f64 / 1e7,
            at: if updated > 0.0 { updated } else { now() },
        })
    }

    fn control(&mut self, cmd: Cmd) -> Result<()> {
        if let Cmd::Source(id) = cmd {
            self.chosen = id;
            return Ok(());
        }
        let s = self.session()?;
        match cmd {
            Cmd::Toggle => s.TryTogglePlayPauseAsync()?.get()?,
            Cmd::Next => s.TrySkipNextAsync()?.get()?,
            Cmd::Prev => s.TrySkipPreviousAsync()?.get()?,
            Cmd::Seek(sec) => s.TryChangePlaybackPositionAsync((sec * 1e7) as i64)?.get()?,
            Cmd::Shuffle(on) => s.TryChangeShuffleActiveAsync(on)?.get()?,
            Cmd::Repeat(r) => s
                .TryChangeAutoRepeatModeAsync(match r {
                    Repeat::Off => RepeatMode::None,
                    Repeat::All => RepeatMode::List,
                    Repeat::One => RepeatMode::Track,
                })?
                .get()?,
            Cmd::Source(_) | Cmd::Refresh => true,
        };
        Ok(())
    }
}

fn read_cover(props: &Props) -> Option<ColorImage> {
    let bytes = (|| -> Result<Vec<u8>> {
        let stream = props.Thumbnail()?.OpenReadAsync()?.get()?;
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        let got = reader.LoadAsync(size)?.get()?;
        let mut buf = vec![0; got as usize];
        reader.ReadBytes(&mut buf)?;
        Ok(buf)
    })()
    .ok()?;
    let img = trim_spotify(image::load_from_memory(&bytes).ok()?);
    let img = img.resize_to_fill(COVER_PX, COVER_PX, image::imageops::FilterType::Triangle).to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([COVER_PX as usize; 2], img.as_raw()))
}

/// O Spotify manda um quadrado transparente com a capa em cima e o logo dele embaixo. Fica só a capa.
fn trim_spotify(img: image::DynamicImage) -> image::DynamicImage {
    use image::GenericImageView;
    let (w, h) = img.dimensions();
    if w != h || w < 100 || img.get_pixel(1, h / 2)[3] != 0 {
        return img;
    }
    let side = w * 234 / 300;
    img.crop_imm((w - side) / 2, 0, side, side)
}

/// Agrupa os pixels por matiz e devolve até três cores vivas, clareadas o bastante para ler no preto.
/// Vazio quando a capa é praticamente sem cor.
fn palette(pixels: &[Color32]) -> Vec<Rgb> {
    const BINS: usize = 18;
    let mut bins = [(0.0_f32, [0.0_f32; 3]); BINS];
    for p in pixels.iter().step_by(7) {
        let c = [p.r(), p.g(), p.b()];
        let (h, s, v) = rgb_to_hsv(c);
        let w = s * s * v;
        let bin = &mut bins[((h * BINS as f32) as usize).min(BINS - 1)];
        bin.0 += w;
        (0..3).for_each(|i| bin.1[i] += c[i] as f32 * w);
    }
    let least = pixels.len() as f32 / 7.0 * 0.01;
    let mut order: Vec<usize> = (0..BINS).filter(|&i| bins[i].0 > least).collect();
    order.sort_by(|&a, &b| bins[b].0.total_cmp(&bins[a].0));
    let mut out: Vec<(usize, Rgb)> = vec![];
    for i in order {
        // Matizes vizinhos dariam três vezes a mesma cor
        let far = |j: &usize| i.abs_diff(*j).min(BINS - i.abs_diff(*j)) >= 2;
        if out.len() < 3 && out.iter().all(|(j, _)| far(j)) {
            let (w, sum) = bins[i];
            let (h, s, v) = rgb_to_hsv(sum.map(|x| (x / w) as u8));
            out.push((i, hsv_to_rgb(h, s.clamp(0.35, 0.68), v.max(0.9))));
        }
    }
    out.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_advances_only_while_playing() {
        let past = now() - 10.0;
        assert!((Track::fake(5.0, past, 100.0, true).position() - 15.0).abs() < 0.2);
        assert_eq!(Track::fake(5.0, past, 100.0, false).position(), 5.0);
        assert_eq!(Track::fake(95.0, past, 100.0, true).position(), 100.0);
    }

    #[test]
    fn trims_only_the_spotify_frame() {
        let framed = image::RgbaImage::new(300, 300);
        assert_eq!(trim_spotify(framed.into()).width(), 234);
        let full = image::RgbaImage::from_pixel(300, 300, image::Rgba([9, 9, 9, 255]));
        assert_eq!(trim_spotify(full.into()).width(), 300);
    }

    #[test]
    fn palette_picks_distinct_vivid_colors() {
        let mut px = vec![Color32::from_gray(30); 700];
        px.extend(vec![Color32::from_rgb(200, 40, 90); 400]);
        px.extend(vec![Color32::from_rgb(30, 90, 200); 200]);
        let p = palette(&px);
        assert_eq!(p.len(), 2);
        assert!(p[0][0] > 200 && p[0][0] > p[0][2]);
        assert!(p[1][2] > 200 && p[1][2] > p[1][0]);
        assert!(palette(&[Color32::from_gray(120); 500]).is_empty());
    }

    #[test]
    fn names_known_and_unknown_sources() {
        assert_eq!(source_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(source_name("308046B0AF4A39CB"), "Firefox");
        assert_eq!(source_name("C:\\x\\foobar2000.exe"), "Foobar2000");
        assert_eq!(source_name("Empresa.Tocador_abc!App"), "Tocador");
    }
}
