//! Aba Buscar: abre programas, faz contas, cria timers, roda comandos e procura na web.
use crate::app::{TABS, Tab};
use crate::config::ACTIONS;
use crate::core::Core;
use crate::services::apps::{plain, score};
use crate::services::{clipboard, system};
use crate::theme::{Weight, ink};
use crate::ui::widgets::*;
use egui::{Align, Color32, Image, Key, Modifiers, Rect, Ui, Vec2, pos2, vec2};
use std::time::Duration;

const ROW: f32 = 46.0;
const MAX: usize = 7;

#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// Programa ou arquivo, aberto pelo Windows
    Open(String),
    Tab(Tab),
    Run(&'static str),
    Copy(String),
    Command(String),
    Timer(u64),
    Power(system::Power),
}

#[derive(Clone, Debug)]
struct Hit {
    icon: Icon,
    /// Mostra o ícone de verdade do programa
    image: Option<String>,
    title: String,
    sub: &'static str,
    act: Act,
}

#[derive(Default)]
pub struct Page {
    query: String,
    at: usize,
    hits: Vec<Hit>,
    built_for: Option<String>,
    want_focus: bool,
    /// Ação perigosa esperando a segunda confirmação
    armed: bool,
}

impl Page {
    pub fn focus(&mut self) {
        self.want_focus = true;
        self.built_for = None;
    }

    /// Esvazia a busca. Devolve false se já estava vazia.
    pub fn clear(&mut self) -> bool {
        let had = !self.query.is_empty();
        self.query.clear();
        had
    }

    #[cfg(debug_assertions)]
    pub fn demo(&mut self, q: &str) {
        self.query = q.into();
    }

    pub fn size(&self, _: &Core) -> Vec2 {
        let list = self.hits.len().clamp(1, MAX) as f32 * ROW;
        vec2(620.0, 54.0 + 48.0 + 12.0 + list + 18.0)
    }

    pub fn show(&mut self, ui: &mut Ui, r: Rect, core: &mut Core) {
        let field = Rect::from_min_size(r.min, vec2(r.width(), 48.0));
        // As setas andam na lista, não no texto
        let (up, down) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
        let enter = input(ui, field, "busca", Some(Icon::Search), &mut self.query, "Programas, contas, \"25 min\", > comando", true, false);
        if std::mem::take(&mut self.want_focus) {
            let id = ui.scope_id().with("busca");
            ui.memory_mut(|m| m.request_focus(id));
        }
        if self.built_for.as_deref() != Some(&self.query) {
            self.built_for = Some(self.query.clone());
            self.hits = build(&self.query, core);
            self.at = 0;
            self.armed = false;
        }
        let n = self.hits.len().min(MAX);
        if n > 0 && (up || down) {
            self.at = (self.at + n + down as usize - up as usize) % n;
            self.armed = false;
        }

        let top = field.bottom() + 12.0;
        if n == 0 {
            return hint(ui, rect(r.left() + 14.0, top, r.width(), ROW), "Nada encontrado");
        }
        // O realce desliza entre as linhas
        let y = ui.ctx().animate_value_with_time(ui.scope_id().with("linha"), self.at as f32, if motion(ui) { 0.10 } else { 0.0 });
        let mark = rect(r.left(), top + y * ROW, r.width(), ROW - 4.0);
        drop(ui, mark, 15.0, crate::ui::glass::Drop { veil: 0.13, see: 0.4, shine: 0.8, fill: None, opacity: 1.0 });
        let mut go = enter.then_some(self.at);
        for (i, h) in self.hits.iter().take(MAX).enumerate() {
            let row = rect(r.left(), top + i as f32 * ROW, r.width(), ROW - 4.0);
            let resp = hit(ui, row, ("achado", i), true);
            if resp.hovered() && ui.input(|i| i.pointer.velocity() != Vec2::ZERO) && self.at != i {
                self.at = i;
                self.armed = false;
            }
            let c = pos2(row.left() + 25.0, row.center().y);
            match h.image.as_ref().and_then(|k| core.apps.icon(ui.ctx(), k)) {
                Some(tex) => Image::new((tex, Vec2::splat(26.0)))
                    .tint(Color32::WHITE.gamma_multiply(ui.opacity()))
                    .paint_at(ui, Rect::from_center_size(c, Vec2::splat(26.0))),
                None => icon(ui, h.icon, c, 18.0, ink(0.9)),
            }
            let armed = self.armed && self.at == i;
            let title = if armed { "Aperte de novo para confirmar" } else { &h.title };
            text(ui, Rect::from_min_max(pos2(row.left() + 50.0, row.top()), pos2(row.right() - 130.0, row.bottom())), Align::LEFT, title, 14.0, Weight::Semi, ink(1.0));
            let sub = Rect::from_min_max(pos2(row.right() - 128.0, row.top()), pos2(row.right() - 16.0, row.bottom()));
            text(ui, sub, Align::RIGHT, h.sub, 12.0, Weight::Normal, ink(0.5));
            if resp.clicked() {
                go = Some(i);
            }
        }
        if let Some(h) = go.and_then(|i| self.hits.get(i)).cloned() {
            if matches!(h.act, Act::Power(_)) && !self.armed {
                self.armed = true;
                self.at = go.unwrap_or(0);
                return;
            }
            self.query.clear();
            act(h.act, core);
        }
    }
}

fn act(a: Act, core: &mut Core) {
    match a {
        Act::Open(target) => core.open(&target),
        Act::Tab(t) => core.go = Some(t),
        Act::Run(id) => core.run(id),
        Act::Copy(s) => {
            clipboard::set_text(&s);
            core.say(Icon::Check, "Resultado copiado");
        }
        Act::Command(c) => match system::run_command(&c) {
            Ok(()) => core.ask_collapse = true,
            Err(e) => core.say(Icon::TriangleAlert, e),
        },
        Act::Timer(secs) => {
            core.pomodoro.timer(Duration::from_secs(secs));
            core.ask_collapse = true;
        }
        Act::Power(p) => {
            core.ask_collapse = true;
            if let Err(e) = system::power(p) {
                core.say(Icon::TriangleAlert, e);
            }
        }
    }
}

fn build(query: &str, core: &Core) -> Vec<Hit> {
    let q = query.trim();
    let hit = |icon, title: String, sub, act| Hit { icon, image: None, title, sub, act };
    let mut out: Vec<Hit> = vec![];
    if q.is_empty() {
        for path in core.cfg.apps.iter().take(3) {
            out.push(Hit { image: Some(path.clone()), ..hit(Icon::AppWindow, super::stem(path).into(), "Seu app", Act::Open(path.clone())) });
        }
        for id in ["picker", "ocr", "fullscreen", "record"] {
            if let Some((id, name, icon)) = crate::config::action(id) {
                out.push(hit(*icon, (*name).into(), "Ação", Act::Run(id)));
            }
        }
        return out;
    }
    if let Some(cmd) = q.strip_prefix('>') {
        let cmd = cmd.trim();
        if !cmd.is_empty() {
            out.push(hit(Icon::SquareTerminal, cmd.into(), "Rodar no terminal", Act::Command(cmd.into())));
        }
        return out;
    }
    if let Some(v) = calculate(q) {
        out.push(hit(Icon::Calculator, format!("= {v}"), "Copiar", Act::Copy(v)));
    }
    if let Some(secs) = duration(q) {
        out.push(hit(Icon::Timer, format!("Timer de {}", spoken(secs)), "Começar", Act::Timer(secs)));
    }
    let site = q.starts_with("http://") || q.starts_with("https://");
    let domain = !q.contains(' ') && q.rsplit_once('.').is_some_and(|(a, b)| !a.is_empty() && (2..=6).contains(&b.len()) && b.chars().all(|c| c.is_ascii_alphabetic()));
    if site || domain {
        let url = if site { q.to_owned() } else { format!("https://{q}") };
        out.push(hit(Icon::Globe, q.into(), "Abrir site", Act::Open(url)));
    }

    // Tudo que tem nome concorre junto, do melhor para o pior
    let key = plain(q);
    let mut named: Vec<(u32, Hit)> = vec![];
    for path in &core.cfg.apps {
        let name = super::stem(path);
        if let Some(s) = score(&plain(name), &key) {
            named.push((s, Hit { image: Some(path.clone()), ..hit(Icon::AppWindow, name.into(), "Seu app", Act::Open(path.clone())) }));
        }
    }
    for a in core.apps.search(q, MAX) {
        let s = score(&a.plain, &key).unwrap_or(9);
        named.push((s, Hit { image: Some(a.target.clone()), ..hit(Icon::AppWindow, a.name, "Programa", Act::Open(a.target)) }));
    }
    for (id, name, icon) in ACTIONS {
        if let Some(s) = score(&plain(name), &key) {
            named.push((s, hit(icon, name.into(), "Ação", Act::Run(id))));
        }
    }
    for (tab, icon, name, _) in TABS {
        if let Some(s) = score(&plain(name), &key) {
            named.push((s + 1, hit(icon, name.into(), "Aba do Prism", Act::Tab(tab))));
        }
    }
    for (p, name, icon) in [
        (system::Power::Off, "Desligar o PC", Icon::Power),
        (system::Power::Restart, "Reiniciar o PC", Icon::RotateCcw),
        (system::Power::Sleep, "Suspender o PC", Icon::Moon),
    ] {
        if q.len() > 3 {
            if let Some(s) = score(&plain(name), &key) {
                named.push((s + 1, hit(icon, name.into(), "Pede confirmação", Act::Power(p))));
            }
        }
    }
    named.sort_by_key(|(s, _)| *s);
    out.extend(named.into_iter().map(|(_, h)| h).take(MAX - 1 - out.len().min(MAX - 1)));
    out.push(hit(Icon::Globe, format!("Pesquisar \"{q}\""), "Google", Act::Open(format!("https://www.google.com/search?q={}", encode(q)))));
    out
}

/// Texto para dentro de um endereço.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// "25 min", "1h30", "90s", "timer 10" -> segundos.
fn duration(q: &str) -> Option<u64> {
    let q = plain(q);
    let (named, body) = match q.strip_prefix("timer") {
        Some(b) => (true, b.trim().to_owned()),
        None => (false, q),
    };
    let (mut total, mut number, mut unit, mut any) = (0u64, String::new(), String::new(), false);
    let close = |number: &mut String, unit: &mut String| -> Option<u64> {
        let n: u64 = number.parse().ok()?;
        let k = match unit.trim() {
            "h" | "hora" | "horas" => 3600,
            "m" | "min" | "mins" | "minuto" | "minutos" => 60,
            "s" | "seg" | "segs" | "segundo" | "segundos" => 1,
            _ => return None,
        };
        number.clear();
        unit.clear();
        n.checked_mul(k)
    };
    for c in body.chars() {
        if c.is_ascii_digit() {
            if !unit.trim().is_empty() {
                total += close(&mut number, &mut unit)?;
                any = true;
            }
            number.push(c);
        } else if !number.is_empty() {
            unit.push(c);
        } else if !c.is_whitespace() {
            return None;
        }
    }
    if !number.is_empty() {
        if unit.trim().is_empty() {
            // "1h30" e "timer 10": número solto são minutos
            if !any && !named {
                return None;
            }
            unit = "min".into();
        }
        total += close(&mut number, &mut unit)?;
    }
    (1..=24 * 3600).contains(&total).then_some(total)
}

fn spoken(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let mut parts = vec![];
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    if s > 0 {
        parts.push(format!("{s} s"));
    }
    parts.join(" ")
}

/// Resultado de uma conta, no formato brasileiro. None quando o texto não é uma conta.
fn calculate(q: &str) -> Option<String> {
    let q = plain(q).replace(" de ", "*").replace('x', "*").replace('×', "*").replace('÷', "/");
    let has_op = q.chars().skip(1).any(|c| "+-*/^%".contains(c)) || q.contains("raiz");
    if !has_op || !q.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let tokens: Vec<char> = q.chars().filter(|c| !c.is_whitespace()).collect();
    let mut p = Parser { s: &tokens, at: 0 };
    let v = p.sum()?;
    (p.at == tokens.len() && v.is_finite()).then(|| number(v))
}

fn number(v: f64) -> String {
    let s = format!("{:.8}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let (sign, s) = s.strip_prefix('-').map_or(("", s), |s| ("-", s));
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    // Milhares com ponto
    let grouped: String = int.chars().enumerate().flat_map(|(i, c)| (i > 0 && (int.len() - i).is_multiple_of(3)).then_some('.').into_iter().chain([c])).collect();
    if frac.is_empty() { format!("{sign}{grouped}") } else { format!("{sign}{grouped},{frac}") }
}

struct Parser<'a> {
    s: &'a [char],
    at: usize,
}

impl Parser<'_> {
    fn eat(&mut self, c: char) -> bool {
        let ok = self.s.get(self.at) == Some(&c);
        self.at += ok as usize;
        ok
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v += self.product()?;
            } else if self.eat('-') {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            if self.eat('*') {
                v *= self.power()?;
            } else if self.eat('/') {
                v /= self.power()?;
            } else if self.s.get(self.at) == Some(&'(') {
                v *= self.power()?;
            } else {
                return Some(v);
            }
        }
    }

    fn power(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.power()?);
        }
        let mut v = self.atom()?;
        while self.eat('%') {
            v /= 100.0;
        }
        if self.eat('^') { Some(v.powf(self.power()?)) } else { Some(v) }
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        if self.s[self.at..].starts_with(&['r', 'a', 'i', 'z']) {
            self.at += 4;
            return Some(self.atom()?.sqrt());
        }
        let start = self.at;
        while self.s.get(self.at).is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
            self.at += 1;
        }
        let raw: String = self.s[start..self.at].iter().collect();
        // Com vírgula, o ponto só separa milhares: "1.234,5"
        let raw = if raw.contains(',') { raw.replace('.', "").replace(',', ".") } else { raw };
        raw.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn does_the_math() {
        let c = |s: &str| calculate(s);
        assert_eq!(c("2+3*4").as_deref(), Some("14"));
        assert_eq!(c("(2+3)*4").as_deref(), Some("20"));
        assert_eq!(c("2^3^2").as_deref(), Some("512"));
        assert_eq!(c("10% de 250").as_deref(), Some("25"));
        assert_eq!(c("1.234,5 x 2").as_deref(), Some("2.469"));
        assert_eq!(c("7/2").as_deref(), Some("3,5"));
        assert_eq!(c("raiz(81)+1").as_deref(), Some("10"));
        assert_eq!(c("-5+2").as_deref(), Some("-3"));
        assert_eq!(c("1000000*3").as_deref(), Some("3.000.000"));
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        for s in ["spotify", "42", "1/0", "2+", "c++", "sexta-feira", "wi-fi 5"] {
            assert_eq!(calculate(s), None, "{s}");
        }
    }

    #[test]
    fn understands_durations() {
        assert_eq!(duration("25 min"), Some(1500));
        assert_eq!(duration("1h30"), Some(5400));
        assert_eq!(duration("1 hora 5 minutos"), Some(3900));
        assert_eq!(duration("90s"), Some(90));
        assert_eq!(duration("timer 10"), Some(600));
        for s in ["10", "spotify", "7 zip", "min", "5 maçãs"] {
            assert_eq!(duration(s), None, "{s}");
        }
        assert_eq!(spoken(5430), "1 h 30 min 30 s");
    }

    #[test]
    fn encodes_addresses() {
        assert_eq!(encode("olá mundo&x"), "ol%C3%A1+mundo%26x");
    }
}
