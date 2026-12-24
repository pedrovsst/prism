//! Letra sincronizada da música, do serviço aberto lrclib.net. Só pergunta quando o usuário liga a
//! letra, e manda apenas título, artista, álbum e duração.
use egui::Context;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Lyrics {
    #[default]
    Unknown,
    Loading,
    /// Linhas com o segundo em que cada uma começa
    Synced(Vec<(f64, String)>),
    Plain(Vec<String>),
    None,
    Offline,
}

#[derive(Clone, Default)]
pub struct Finder(Arc<Mutex<(String, Lyrics)>>);

impl Finder {
    /// Letra da música atual. Pede ao serviço na primeira vez que vê cada música.
    pub fn get(&self, ctx: &Context, title: &str, artist: &str, album: &str, dur: f64) -> Lyrics {
        let key = format!("{artist}\n{title}");
        let mut now = self.0.lock().unwrap();
        if now.0 == key {
            return now.1.clone();
        }
        // Nas fotos de teste nada sai para a internet
        #[cfg(debug_assertions)]
        if std::env::var_os("ISLAND_SHOT").is_some() {
            drop(now);
            self.demo(title, artist);
            return self.0.lock().unwrap().1.clone();
        }
        *now = (key.clone(), Lyrics::Loading);
        let (me, ctx) = (self.clone(), ctx.clone());
        let (title, artist, album) = (title.to_owned(), artist.to_owned(), album.to_owned());
        std::thread::spawn(move || {
            let found = fetch(&title, &artist, &album, dur);
            let mut now = me.0.lock().unwrap();
            if now.0 == key {
                now.1 = found;
                ctx.request_repaint();
            }
        });
        Lyrics::Loading
    }

    /// Esquece o resultado, para tentar de novo.
    pub fn retry(&self) {
        *self.0.lock().unwrap() = Default::default();
    }

    #[cfg(debug_assertions)]
    pub fn demo(&self, title: &str, artist: &str) {
        let verses = ["A maré subiu devagar", "e levou a noite embora", "A cidade virou vidro", "do outro lado da janela", "O sol se parte em cores", "na borda de cada onda", "Fica mais um pouco", "que a ilha ainda brilha"];
        let lines = (0..40).map(|i| (i as f64 * 6.0, verses[i % verses.len()].to_string())).collect();
        *self.0.lock().unwrap() = (format!("{artist}\n{title}"), Lyrics::Synced(lines));
    }
}

fn fetch(title: &str, artist: &str, album: &str, dur: f64) -> Lyrics {
    let ask = |with_album: bool| {
        let mut req = ureq::get("https://lrclib.net/api/get")
            .timeout(Duration::from_secs(10))
            .set("User-Agent", "ilha-dinamica (app pessoal)")
            .query("track_name", clean(title))
            .query("artist_name", artist);
        if with_album {
            req = req.query("album_name", clean(album));
        }
        if dur > 0.0 {
            req = req.query("duration", &format!("{}", dur.round()));
        }
        req.call()
    };
    // Com o álbum acerta a versão certa; sem ele, acha mais coisas
    let found = match ask(!album.is_empty()) {
        Err(ureq::Error::Status(404, _)) if !album.is_empty() => ask(false),
        r => r,
    };
    match found {
        Ok(resp) => resp.into_json::<Value>().map_or(Lyrics::None, |v| read(&v)),
        Err(ureq::Error::Status(..)) => Lyrics::None,
        Err(_) => Lyrics::Offline,
    }
}

/// Tira do título o que os serviços acrescentam: "- Remastered 2011", "(Ao Vivo)".
fn clean(title: &str) -> &str {
    let low = title.to_lowercase();
    if low.len() != title.len() {
        return title; // índices não valeriam para os dois
    }
    let cut = [" - remaster", " - 20", " - 19", " (remaster", " (feat", " - ao vivo", " - live", " - single"]
        .iter()
        .filter_map(|m| low.find(m))
        .min();
    cut.filter(|&i| i > 0).map_or(title, |i| &title[..i])
}

fn read(v: &Value) -> Lyrics {
    if let Some(s) = v["syncedLyrics"].as_str().filter(|s| !s.is_empty()) {
        let lines = parse(s);
        if !lines.is_empty() {
            return Lyrics::Synced(lines);
        }
    }
    match v["plainLyrics"].as_str().filter(|s| !s.is_empty()) {
        Some(s) => Lyrics::Plain(s.lines().map(str::to_owned).collect()),
        None => Lyrics::None,
    }
}

/// Linhas no formato LRC: "[01:23.45] texto". Uma linha pode ter vários tempos.
fn parse(s: &str) -> Vec<(f64, String)> {
    let mut out = vec![];
    for line in s.lines() {
        let (mut rest, mut times) = (line.trim(), vec![]);
        while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let time = stamp.split_once(':').and_then(|(m, s)| Some(m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?));
            let Some(t) = time else { break };
            times.push(t);
            rest = after;
        }
        out.extend(times.into_iter().map(|t| (t, rest.trim().to_owned())));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Linha que está sendo cantada em `pos` segundos.
pub fn current(lines: &[(f64, String)], pos: f64) -> Option<usize> {
    lines.partition_point(|l| l.0 <= pos + 0.15).checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times_and_finds_the_line() {
        let l = parse("[ar:Alguém]\n[00:05.50] um\n[00:10.00][00:20.00] refrão\n[00:15.00]\n");
        assert_eq!(l.len(), 4);
        assert_eq!((l[0].0, l[0].1.as_str()), (5.5, "um"));
        assert_eq!((l[3].0, l[3].1.as_str()), (20.0, "refrão"));
        assert_eq!(current(&l, 1.0), None);
        assert_eq!(current(&l, 12.0), Some(1));
        assert_eq!(current(&l, 99.0), Some(3));
    }

    #[test]
    fn cleans_only_known_suffixes() {
        assert_eq!(clean("Nome - Remastered 2011"), "Nome");
        assert_eq!(clean("Nome (feat. Fulano)"), "Nome");
        assert_eq!(clean("Amor - Perfeito"), "Amor - Perfeito");
    }
}
