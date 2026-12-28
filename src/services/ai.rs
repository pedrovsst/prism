//! Assistente de IA: Claude (nuvem, pelo SDK oficial) ou um modelo local (Ollama ou LM Studio).
//! A resposta chega aos poucos. As funções bloqueiam: chame sempre numa thread separada.
use crate::config::Config;
use anthropic::types::beta::messages::{BetaFallbacksParam, BetaMessageParam, BetaStopReason, MessageCreateParams};
use anthropic::{ApiErrorKind, CallError, Client};
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const SYSTEM_PROMPT: &str = "Você é um assistente dentro de um painel pequeno na tela do usuário. Responda em \
    português, de forma direta e curta. Quando ajudar, mostre código em blocos ``` com a linguagem indicada.";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Modelos do Claude oferecidos na tela: (identificador, nome).
pub const CLAUDE_MODELS: [(&str, &str); 4] = [
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-sonnet-5-5", "Sonnet 5.5"),
    ("claude-haiku-5-5", "Haiku 5.5"),
];

/// O erro já vem com a mensagem pronta para mostrar na interface.
type Res<T> = Result<T, String>;

#[derive(Clone, Serialize)]
pub struct Msg {
    pub role: &'static str,
    pub content: String,
}

pub fn is_claude(cfg: &Config) -> bool {
    cfg.ai_provider == "anthropic"
}

/// Manda a conversa e chama `on` a cada pedaço de texto. Para quando `stop` vira verdadeiro.
pub fn chat(messages: &[Msg], cfg: &Config, stop: &AtomicBool, on: &mut dyn FnMut(&str)) -> Res<()> {
    if is_claude(cfg) { claude(messages, cfg, stop, on) } else { local(messages, cfg, stop, on) }
}

// ---------- Claude ----------

fn claude(messages: &[Msg], cfg: &Config, stop: &AtomicBool, on: &mut dyn FnMut(&str)) -> Res<()> {
    // Sem chave no config, o SDK procura ANTHROPIC_API_KEY ou o login feito pelo programa `ant`
    let key = cfg.anthropic_key.trim();
    let client = if key.is_empty() { Client::from_env() } else { Client::new(key) };
    let client = client.map_err(|_| "Falta entrar na sua conta: coloque a chave da API em Config › Assistente.".to_string())?;
    let list = messages.iter().map(|m| match m.role {
        "assistant" => BetaMessageParam::assistant(m.content.clone()),
        _ => BetaMessageParam::user(m.content.clone()),
    });
    let mut params = MessageCreateParams::new(cfg.anthropic_model.clone(), list, 16000).system(SYSTEM_PROMPT);
    // Se o modelo recusar um pedido por engano, outro assume a resposta
    if ["claude-opus-5", "claude-sonnet-5-", "claude-fable-5"].iter().any(|p| cfg.anthropic_model.starts_with(p)) {
        params = params.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        let mut stream = client.beta().messages().create_stream(params).accumulate().await.map_err(explain)?;
        while let Some(event) = stream.try_next().await.map_err(|e| format!("A resposta foi interrompida: {e}"))? {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            if let Some(text) = event.text_delta() {
                on(text);
            }
        }
        let message = stream.final_message().await.map_err(|e| format!("A resposta foi interrompida: {e}"))?;
        match message.stop_reason {
            Some(BetaStopReason::Refusal) => Err("O Claude preferiu não responder a esse pedido.".into()),
            Some(BetaStopReason::MaxTokens) => {
                on("\n\n(resposta cortada por ser longa demais)");
                Ok(())
            }
            _ => Ok(()),
        }
    })
}

fn explain(e: CallError) -> String {
    match &e {
        CallError::Api(a) => match a.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => {
                "A chave da API não foi aceita. Confira em Config › Assistente.".into()
            }
            ApiErrorKind::NotFound => "Esse modelo não existe ou não está liberado para a sua conta.".into(),
            ApiErrorKind::RateLimit => "Muitos pedidos seguidos. Espere um pouco e tente de novo.".into(),
            ApiErrorKind::PaymentRequired => "A conta da API está sem créditos.".into(),
            _ => format!("O Claude devolveu um erro: {a}"),
        },
        CallError::Timeout(_) => "O Claude demorou demais para responder.".into(),
        CallError::Connection(_) => "Sem conexão com o Claude. Confira a internet.".into(),
        _ => format!("Não consegui falar com o Claude: {e}"),
    }
}

// ---------- modelo local ----------

fn send(url: &str, body: Value, secs: u64) -> Res<ureq::Response> {
    match ureq::post(url).timeout(Duration::from_secs(secs)).send_json(body) {
        Ok(resp) => Ok(resp),
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().or(v["error"].as_str()).map(str::to_owned))
                .unwrap_or_else(|| text.chars().take(200).collect());
            Err(format!("O servidor local devolveu o erro {code}: {detail}"))
        }
        Err(_) => Err("O modelo local não respondeu. O Ollama está ligado?".into()),
    }
}

fn local(messages: &[Msg], cfg: &Config, stop: &AtomicBool, on: &mut dyn FnMut(&str)) -> Res<()> {
    let mut all = vec![Msg { role: "system", content: SYSTEM_PROMPT.into() }];
    all.extend_from_slice(messages);
    let body = json!({"model": cfg.local_model, "stream": true, "messages": all});
    let reader = BufReader::new(send(&cfg.local_url, body, 600)?.into_reader());
    let mut any = false;
    for line in reader.lines() {
        let line = line.map_err(|e| format!("A resposta foi interrompida: {e}"))?;
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        match delta(&line) {
            Some(text) => {
                any = true;
                on(&text);
            }
            None if line.trim() == "data: [DONE]" => break,
            None => {}
        }
    }
    if any { Ok(()) } else { Err("O servidor local não mandou nenhum texto.".into()) }
}

/// Texto novo numa linha do fluxo de eventos no formato da OpenAI, que o Ollama e o LM Studio usam.
fn delta(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line.strip_prefix("data:")?.trim()).ok()?;
    v["choices"][0]["delta"]["content"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// "http://localhost:11434", a partir do local_url do config.
fn base(url: &str) -> &str {
    let host = url.find("://").map_or(0, |i| i + 3);
    url[host..].find('/').map_or(url, |i| &url[..host + i])
}

fn get(url: &str) -> Option<ureq::Response> {
    ureq::get(url).timeout(Duration::from_secs(2)).call().ok()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub up: bool,
    /// O modelo escolhido está na memória agora
    pub loaded: bool,
    /// Modelos instalados
    pub models: Vec<String>,
}

pub fn local_state(cfg: &Config) -> Local {
    let host = base(&cfg.local_url);
    if get(&format!("{host}/")).is_none() {
        return Local::default();
    }
    let names = |path: &str| -> Vec<String> {
        let data: Option<Value> = get(&format!("{host}{path}")).and_then(|r| r.into_json().ok());
        let list = data.and_then(|d| d["models"].as_array().cloned()).unwrap_or_default();
        list.iter().filter_map(|m| m["name"].as_str().or(m["model"].as_str()).map(str::to_owned)).collect()
    };
    let same = |n: &String| *n == cfg.local_model || n.strip_suffix(":latest") == Some(&cfg.local_model);
    Local { up: true, loaded: names("/api/ps").iter().any(same), models: names("/api/tags") }
}

/// Pedido sem texto: só muda por quanto tempo o modelo fica na memória.
fn keep_alive(cfg: &Config, value: Value, secs: u64) -> Res<()> {
    let body = json!({"model": cfg.local_model, "prompt": "", "stream": false, "keep_alive": value});
    send(&format!("{}/api/generate", base(&cfg.local_url)), body, secs).map(|_| ())
}

/// Carrega o modelo, subindo o Ollama antes se ele estiver desligado.
pub fn power_on(cfg: &Config) -> Res<()> {
    let up = || get(&format!("{}/", base(&cfg.local_url))).is_some();
    if !up() {
        // O Ollama pode ter sido instalado com a ilha já aberta
        crate::services::system::renew_env();
        Command::new("ollama")
            .arg("serve")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|_| "Não encontrei o Ollama neste PC. Instale em ollama.com.")?;
        let started = (0..30).any(|_| {
            std::thread::sleep(Duration::from_millis(500));
            up()
        });
        if !started {
            return Err("O Ollama não respondeu em 15 segundos.".into());
        }
    }
    keep_alive(cfg, json!("10m"), 300)
}

/// Tira o modelo da memória. O servidor continua rodando, só que ocioso.
pub fn power_off(cfg: &Config) -> Res<()> {
    keep_alive(cfg, json!(0), 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn base_keeps_scheme_and_host() {
        assert_eq!(base("http://localhost:11434/v1/chat/completions"), "http://localhost:11434");
        assert_eq!(base("http://localhost:1234"), "http://localhost:1234");
    }

    #[test]
    fn reads_only_text_events() {
        assert_eq!(delta(r#"data: {"choices":[{"delta":{"content":"oi"}}]}"#).as_deref(), Some("oi"));
        assert_eq!(delta(r#"data: {"choices":[{"delta":{"role":"assistant"}}]}"#), None);
        assert_eq!(delta("data: [DONE]"), None);
        assert_eq!(delta(": ping"), None);
    }

    /// Conversa inteira contra um servidor de mentira na própria máquina.
    #[test]
    fn streams_from_a_local_server() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/chat/completions", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let mut buf = [0; 8192];
            let _ = s.read(&mut buf);
            let part = |t: &str| format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{t}\"}}}}]}}\n\n");
            let body = part("Olá") + &part(", mundo") + "data: [DONE]\n\n";
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        });
        let cfg = Config { local_url: url, ..Default::default() };
        let mut got = String::new();
        let ask = [Msg { role: "user", content: "oi".into() }];
        chat(&ask, &cfg, &AtomicBool::new(false), &mut |t| got += t).unwrap();
        assert_eq!(got, "Olá, mundo");
    }
}
