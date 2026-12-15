//! Vision LLM fallback: interprets the screen and proposes actions; Jev still decides (laco_uia.py:318-338).

use std::process::Stdio;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use base64::Engine;
use serde_json::{Value, json};

use crate::http::{self, Falha, py_dumps};
use crate::prompts::{AJUDA, AJUDA_SCHEMA};
use crate::tipos::Ajuda;
use hcc_protocolo::Action;

pub const LLM_URL: &str = "http://127.0.0.1:8317/v1/chat/completions";
pub const LLM_MODELO: &str = "gpt-5.6-luna";
/// Reads one stream-json user message (text and image) on stdin and prints stream-json; runs on the account
/// logged in on the machine. Safe mode keeps the user's CLAUDE.md, hooks, plugins and MCP servers out.
pub const LLM_LOCAL_CMD: &str = "claude -p --safe-mode --input-format stream-json --output-format stream-json --verbose --tools= --no-session-persistence --model sonnet";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const LADO_MIN: u64 = 280;
const LADO_MAX: u64 = 1568;

/// AJUDA_SCHEMA as strict mode takes it (Anthropic's and OpenAI's): no length or count limits, which ler_ajuda
/// applies, and every property required (nullable ones are already `anyOf` null).
static FORMATO: LazyLock<Value> = LazyLock::new(|| {
    fn estrito(v: &mut Value) {
        match v {
            Value::Object(m) => {
                for k in ["maxItems", "minItems", "maxLength", "minimum", "maximum", "default", "title"] { m.remove(k); }
                if let Some(Value::Object(p)) = m.get("properties") {
                    let mut chaves: Vec<&String> = p.keys().collect();
                    chaves.sort();
                    let chaves = json!(chaves);
                    m.insert("required".into(), chaves);
                }
                m.values_mut().for_each(estrito);
            }
            Value::Array(a) => a.iter_mut().for_each(estrito),
            _ => {}
        }
    }
    let mut esquema: Value = serde_json::from_str(AJUDA_SCHEMA).expect("AJUDA_SCHEMA é JSON");
    estrito(&mut esquema);
    json!({"type": "json_schema", "json_schema": {"name": "ajuda", "strict": true, "schema": esquema}})
});

pub struct Llm {
    pub url: String,
    pub model: String,
    pub effort: Option<String>,
    pub key: Option<String>,
    /// Program and arguments of the fallback when the provider refuses the account or key.
    pub comando_local: Vec<String>,
    http: reqwest::Client,
    /// The endpoint refused `response_format` once: later requests go without it.
    sem_formato: AtomicBool,
    /// HTTP status of the provider's account refusal (0: none yet); from then on the help comes from `comando_local`.
    recusada: AtomicU16,
}

fn be(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, &x| (n << 8) | u64::from(x))
}

/// Width and height from IHDR (bytes 16-23), without decoding; None without the PNG signature.
pub(crate) fn dimensoes(png: &[u8]) -> Option<(u64, u64)> {
    let parte = |a: usize, b: usize| be(png.get(a..b.min(png.len())).unwrap_or_default());
    png.starts_with(PNG).then(|| (parte(16, 20), parte(20, 24)))
}

/// Screenshot that goes to Jev with a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct Imagem {
    pub png: Vec<u8>,
    pub largura: u64,
    pub altura: u64,
}

impl Imagem {
    /// TypeSafe takes 280 <= side <= 1568 (which also keeps the area within its 78,400..=2,458,624) and refuses,
    /// never resizes, anything else: a bigger print is scaled down, a thinner one padded at the bottom and right.
    pub fn de_png(png: Vec<u8>) -> Result<Imagem, String> {
        let (largura, altura) = dimensoes(&png).ok_or("sem assinatura PNG")?;
        if largura.max(altura) <= LADO_MAX && largura.min(altura) >= LADO_MIN {
            return Ok(Imagem { png, largura, altura });
        }
        let mut img = image::load_from_memory(&png).map_err(|e| format!("{largura}x{altura}: {e}"))?.to_rgba8();
        if largura.max(altura) > LADO_MAX {
            let f = LADO_MAX as f64 / largura.max(altura) as f64;
            let (l, a) = (((largura as f64 * f).round() as u32).max(1), ((altura as f64 * f).round() as u32).max(1));
            img = image::imageops::resize(&img, l, a, image::imageops::FilterType::Triangle);
        }
        if img.width().min(img.height()) < LADO_MIN as u32 {
            let mut fundo = image::RgbaImage::from_pixel(img.width().max(LADO_MIN as u32), img.height().max(LADO_MIN as u32), image::Rgba([0, 0, 0, 255]));
            image::imageops::replace(&mut fundo, &img, 0, 0);
            img = fundo;
        }
        let mut saida = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut saida), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        Ok(Imagem { largura: u64::from(img.width()), altura: u64::from(img.height()), png: saida })
    }
}

impl Llm {
    pub fn new(url: String, model: String, effort: Option<String>, key: Option<String>) -> Llm {
        let comando_local = LLM_LOCAL_CMD.split_whitespace().map(str::to_owned).collect();
        Llm { url, model, effort, key, comando_local, http: http::cliente(), sem_formato: AtomicBool::new(false),
              recusada: AtomicU16::new(0) }
    }

    /// Unset URL/model fall back to the defaults; empty effort or key count as absent, empty LLM_LOCAL_CMD as unset.
    pub fn from_env() -> Llm {
        let var = |k| std::env::var(k).ok();
        let cheio = |k| var(k).filter(|v: &String| !v.is_empty());
        let mut llm = Llm::new(
            var("LLM_PROXY_URL").unwrap_or_else(|| LLM_URL.into()),
            var("LLM_MODEL").unwrap_or_else(|| LLM_MODELO.into()),
            cheio("LLM_EFFORT"),
            cheio("LLM_PROXY_KEY"),
        );
        if let Some(c) = cheio("LLM_LOCAL_CMD") { llm.comando_local = c.split_whitespace().map(str::to_owned).collect(); }
        llm
    }

    /// Never fails: any error becomes the hint `ajuda visual indisponível: <Tipo>: <msg[:300]>`.
    pub async fn ajudar(&self, estado: &Value, png: &[u8], timeout: Duration) -> Ajuda {
        self.pedir(estado, png, timeout).await.unwrap_or_else(|f| Ajuda {
            interpretacao: format!("ajuda visual indisponível: {}: {}", f.tipo, f.msg.chars().take(300).collect::<String>()),
            acoes: vec![],
            impedimento: String::new(),
        })
    }

    pub(crate) async fn pedir(&self, estado: &Value, png: &[u8], timeout: Duration) -> Result<Ajuda, Falha> {
        let mut estado = estado.clone();
        if let Some((largura, altura)) = dimensoes(png)
            && let Value::Object(m) = &mut estado
        {
            m.insert("imageSize".into(), json!({"width": largura, "height": altura}));
        }
        let mut conteudo = vec![json!({"type": "text", "text": py_dumps(&estado)})];
        if !png.is_empty() {
            let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
            conteudo.push(json!({"type": "image_url", "image_url": {"url": url}}));
        }
        let mut mensagens = vec![
            json!({"role": "system", "content": format!("{AJUDA}{AJUDA_SCHEMA}")}),
            json!({"role": "user", "content": conteudo})];
        // A reply without the object is asked once more, quoting it back.
        let mut recusadas = Vec::new();
        for tentativa in 0..2 {
            let resposta = self.responder(&mensagens, timeout).await?;
            let bruto = resposta.trim();
            if let Some(ajuda) = ler_ajuda(bruto) { return Ok(ajuda); }
            recusadas.push(bruto.chars().take(200).collect::<String>());
            if tentativa == 1 { break; }
            mensagens.push(json!({"role": "assistant", "content": bruto}));
            mensagens.push(json!({"role": "user", "content": "Reply again with only the JSON object of the schema, nothing else."}));
        }
        Err(Falha::new("ValidationError", format!("resposta sem o objeto JSON pedido: {}", recusadas.join(" | "))))
    }

    /// The provider's reply, or the local command's once the provider refused the account.
    async fn responder(&self, mensagens: &[Value], timeout: Duration) -> Result<String, Falha> {
        let mut status = self.recusada.load(Ordering::Relaxed);
        if status == 0 {
            match self.remoto(mensagens, timeout).await {
                Err(Falha { recusa: Some(s), .. }) => {
                    self.recusada.store(s, Ordering::Relaxed);
                    status = s;
                    // Only the status: the provider's body may echo part of the key.
                    eprintln!("o auxiliar visual recusou a conta (HTTP {s}); a ajuda sai do comando local ({})",
                              self.comando_local.first().map_or("", String::as_str));
                }
                r => return r,
            }
        }
        self.local(mensagens, status, timeout).await
    }

    async fn remoto(&self, mensagens: &[Value], timeout: Duration) -> Result<String, Falha> {
        let chave = self.key.as_deref().filter(|k| !k.is_empty()).ok_or_else(|| {
            Falha::new("RuntimeError", "falta LLM_PROXY_KEY no ambiente para o fallback de interpretação")
        })?;
        let mut corpo = json!({"model": self.model, "messages": mensagens});
        if let Some(e) = self.effort.as_deref().filter(|e| !e.is_empty()) {
            corpo["reasoning_effort"] = json!(e);
        }
        let formato = !self.sem_formato.load(Ordering::Relaxed);
        if formato { corpo["response_format"] = FORMATO.clone(); }
        let r = match http::post(&self.http, &self.url, &corpo, chave, &[], timeout).await {
            // An endpoint without structured output still gets the request; the reply is parsed from the text.
            // Endpoints name the refusal differently (response_format, json_schema, schema): any 400 counts.
            Err(f) if formato && f.recusa.is_none() && f.msg.starts_with("HTTP 400") => {
                self.sem_formato.store(true, Ordering::Relaxed);
                if let Value::Object(m) = &mut corpo { m.remove("response_format"); }
                http::post(&self.http, &self.url, &corpo, chave, &[], timeout).await?
            }
            r => r?,
        };
        let campo = |v: &Value, k: &str| v.get(k).cloned().ok_or_else(|| Falha::new("KeyError", format!("'{k}'")));
        let primeira = campo(&r, "choices")?
            .get(0)
            .cloned()
            .ok_or_else(|| Falha::new("IndexError", "list index out of range"))?;
        let conteudo = campo(&campo(&primeira, "message")?, "content")?;
        conteudo
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Falha::new("AttributeError", "'NoneType' object has no attribute 'strip'"))
    }

    /// `comando_local` with the messages as one stream-json user turn on stdin; the reply is its `result` line.
    async fn local(&self, mensagens: &[Value], status: u16, timeout: Duration) -> Result<String, Falha> {
        let (programa, args) = self.comando_local.split_first().map_or(("", &[][..]), |(p, a)| (p.as_str(), a));
        let falhou = |detalhe: String| Falha::new("RuntimeError", format!("o comando local ({programa}) falhou: {detalhe}"));
        let mut filho = tokio::process::Command::new(programa)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Falha::new("RuntimeError", format!(
                    "o auxiliar visual recusou a conta (HTTP {status}) e o comando local ({programa}) não está instalado")),
                _ => falhou(e.to_string()),
            })?;
        let mut stdin = filho.stdin.take().expect("stdin piped");
        let entrada = format!("{}\n", mensagem_local(mensagens));
        // Written while the output is read, so neither pipe fills up waiting for the other.
        let escrever = async move { stdin.write_all(entrada.as_bytes()).await };
        let (escrita, saida) = tokio::time::timeout(timeout, async { tokio::join!(escrever, filho.wait_with_output()) })
            .await
            .map_err(|_| Falha::new("TimeoutError", "timed out"))?;
        let saida = saida.map_err(|e| falhou(e.to_string()))?;
        if !saida.status.success() {
            let texto = String::from_utf8_lossy(if saida.stderr.is_empty() { &saida.stdout } else { &saida.stderr });
            return Err(falhou(format!("{}: {}", saida.status, texto.trim().chars().take(200).collect::<String>())));
        }
        escrita.map_err(|e| falhou(e.to_string()))?;
        let resultado = String::from_utf8_lossy(&saida.stdout)
            .lines()
            .rev()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| v["type"] == "result")
            .ok_or_else(|| falhou("saída sem a linha de resultado".into()))?;
        let texto = resultado["result"].as_str().unwrap_or_default();
        if resultado["is_error"] == true {
            return Err(falhou(texto.chars().take(200).collect()));
        }
        Ok(texto.to_owned())
    }
}

/// The chat messages as one stream-json user turn: the local command takes neither system nor assistant turns.
fn mensagem_local(mensagens: &[Value]) -> Value {
    let mut blocos = Vec::new();
    for m in mensagens {
        let partes = match &m["content"] {
            Value::Array(p) => p.clone(),
            texto => vec![json!({"type": "text", "text": texto})],
        };
        for p in partes {
            if let Some(dados) = p["image_url"]["url"].as_str().and_then(|u| u.strip_prefix("data:image/png;base64,")) {
                blocos.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": dados}}));
            } else {
                let rotulo = if m["role"] == "assistant" { "Your previous reply:\n" } else { "" };
                blocos.push(json!({"type": "text", "text": format!("{rotulo}{}", p["text"].as_str().unwrap_or_default())}));
            }
        }
    }
    json!({"type": "user", "message": {"role": "user", "content": blocos}})
}

const CAMPOS: &[&str] = &["type", "target", "value", "keys", "application", "args", "direction", "amount", "x", "y",
    "button", "mode", "x2", "y2", "delta", "rotulo"];

/// The first `{` of the reply that holds `interpretacao`, wherever the model put it (after a sentence, in a ```
/// block). Unknown fields are ignored, a mouse action missing button/mode gets left/click (scroll with a delta),
/// and the list stops at the first action that still does not validate (what follows depended on it), with a note
/// in `interpretacao`; at most 6 are kept.
fn ler_ajuda(bruto: &str) -> Option<Ajuda> {
    let objeto = bruto.match_indices('{').find_map(|(i, _)| {
        serde_json::Deserializer::from_str(&bruto[i..]).into_iter::<Value>().next()?.ok()
            .filter(|v| v.get("interpretacao").is_some_and(Value::is_string))
    })?;
    let texto = |k: &str| objeto.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    let lidas: Vec<Result<Action, String>> = objeto.get("acoes").and_then(Value::as_array).into_iter().flatten().map(|a| {
        let mut a: serde_json::Map<String, Value> = a.as_object().ok_or("ação não é um objeto")?.iter()
            .filter(|(k, v)| CAMPOS.contains(&k.as_str()) && !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect();
        if a.get("type").and_then(Value::as_str) == Some("mouse") {
            a.entry("button").or_insert_with(|| json!("left"));
            let modo = if a.contains_key("delta") { "scroll" } else { "click" };
            a.entry("mode").or_insert_with(|| json!(modo));
        }
        let acao: Action = serde_json::from_value(Value::Object(a)).map_err(|e| e.to_string())?;
        acao.validate().map(|()| acao)
    }).collect();
    let validas = lidas.iter().take_while(|a| a.is_ok()).count();
    let mut interpretacao: String = texto("interpretacao").chars().take(1500).collect();
    if let Some(Err(motivo)) = lidas.get(validas) {
        interpretacao.push_str(&format!(" [{} ação(ões) da ajuda descartada(s): {motivo}]", lidas.len() - validas));
    }
    let acoes = lidas.into_iter().take(validas.min(6)).flatten().collect();
    Some(Ajuda { interpretacao, acoes, impedimento: texto("impedimento") })
}
