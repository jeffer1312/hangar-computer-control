//! Jev/LLM client behavior that the goldens do not pin: failures, redaction, secrets.

use std::time::Duration;

use hcc_laco::candidatos::{candidatos, segredos};
use hcc_laco::estado::estado_compacto;
use hcc_laco::jev::{JEV_MODEL, Jev};
use base64::Engine;
use hcc_laco::llm::{Imagem, Llm};
use hcc_protocolo::{Button, MouseMode, Observation};
use serde_json::{Value, json};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

const T: Duration = Duration::from_secs(5);
/// Enough time left for the screenshot to go (20 s or more).
const COM_IMAGEM: Duration = Duration::from_secs(30);
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x02";

async fn responde(r: ResponseTemplate) -> MockServer {
    let s = MockServer::start().await;
    Mock::given(method("POST")).respond_with(r).mount(&s).await;
    s
}

/// The local fallback points nowhere: a test never reaches the account logged in on the machine.
fn llm(s: &MockServer, key: Option<&str>) -> Llm {
    let mut l = Llm::new(s.uri(), "m".into(), None, key.map(str::to_owned));
    l.comando_local = vec!["/caminho/inexistente/claude".into()];
    l
}

/// Stands in for `claude -p` in stream-json: keeps what came on stdin in `entrada` and prints a result line.
fn comando_local(dir: &std::path::Path, resposta: &str) -> (Vec<String>, std::path::PathBuf) {
    let entrada = dir.join("entrada.jsonl");
    let saida = dir.join("saida.jsonl");
    let linhas = [json!({"type": "system", "subtype": "init"}),
        json!({"type": "result", "subtype": "success", "is_error": false, "result": resposta})];
    std::fs::write(&saida, linhas.map(|l| l.to_string()).join("\n")).unwrap();
    let cmd = ["sh", "-c", r#"cat > "$0"; cat "$1""#].map(str::to_owned).into_iter()
        .chain([entrada.display().to_string(), saida.display().to_string()]).collect();
    (cmd, entrada)
}

// Credit gone (a 400 whose reason comes after the first 2000 bytes): the help comes from the local command, with
// the screenshot, and later calls skip the provider.
#[tokio::test]
async fn llm_account_refusal_falls_back_to_local_command() {
    let corpo = format!(r#"{{"error":{{"message":"{} Your credit balance is too low"}}}}"#, "x".repeat(2100));
    let s = responde(ResponseTemplate::new(400).set_body_string(corpo)).await;
    let dir = tempfile::tempdir().unwrap();
    let (cmd, entrada) = comando_local(dir.path(), r#"{"interpretacao": "pela conta local", "acoes": []}"#);
    let mut cliente = llm(&s, Some("KEY"));
    cliente.comando_local = cmd;
    assert_eq!(cliente.ajudar(&json!({}), PNG, T).await.interpretacao, "pela conta local");
    assert_eq!(cliente.ajudar(&json!({}), PNG, T).await.interpretacao, "pela conta local");
    assert_eq!(s.received_requests().await.unwrap().len(), 1, "the provider is asked once");
    let pedido: Value = serde_json::from_str(std::fs::read_to_string(entrada).unwrap().trim()).unwrap();
    assert_eq!(pedido["type"], "user");
    let imagem = pedido["message"]["content"].as_array().unwrap().iter().find(|b| b["type"] == "image").cloned();
    let png = base64::engine::general_purpose::STANDARD.encode(PNG);
    assert_eq!(imagem, Some(json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png}})));
}

// Without the local command the hint says the status and what is missing, never the provider's body.
#[tokio::test]
async fn llm_refusal_without_local_command_names_only_the_status() {
    let s = responde(ResponseTemplate::new(401).set_body_string("chave sk-ant-123 inválida")).await;
    let a = llm(&s, Some("KEY")).ajudar(&json!({}), PNG, T).await;
    assert_eq!(a.interpretacao, "ajuda visual indisponível: RuntimeError: o auxiliar visual recusou a conta (HTTP 401) \
        e o comando local (/caminho/inexistente/claude) não está instalado");
}

fn conteudo(texto: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"choices": [{"message": {"content": texto}}]}))
}

#[tokio::test]
async fn llm_failure_degrades_to_hint() {
    let s = responde(ResponseTemplate::new(500).set_body_string("falhou")).await;
    let a = llm(&s, Some("KEY")).ajudar(&json!({}), PNG, T).await;
    assert_eq!(a.interpretacao, format!("ajuda visual indisponível: RuntimeError: HTTP 500 em {}: falhou", s.uri()));
    assert!(a.acoes.is_empty() && a.impedimento.is_empty());
}

#[tokio::test]
async fn llm_timeout_degrades_to_hint() {
    let s = responde(conteudo("{}").set_delay(Duration::from_secs(3))).await;
    let a = llm(&s, Some("KEY")).ajudar(&json!({}), PNG, Duration::from_millis(200)).await;
    assert_eq!(a.interpretacao, "ajuda visual indisponível: TimeoutError: timed out");
}

// One bad action used to throw away the whole help, and the loop gave up: now only that action goes.
#[tokio::test]
async fn llm_bad_actions_are_dropped_and_incomplete_mouse_gets_defaults() {
    let resposta = json!({"interpretacao": "tabela de campos", "motivo": "extra", "acoes": [
        {"type": "mouse", "x": 10, "y": 20, "rotulo": "interruptor", "motivo": "campo a mais"},
        {"type": "mouse", "x": 10, "y": 20, "delta": -5},
        {"type": "invoke"},
        {"type": "text", "value": "sem o clique de foco antes"}]});
    let s = responde(conteudo(&resposta.to_string())).await;
    let a = llm(&s, Some("KEY")).ajudar(&json!({}), PNG, T).await;
    assert!(a.interpretacao.starts_with("tabela de campos [2 ação(ões) da ajuda descartada(s): invoke exige"), "{}", a.interpretacao);
    assert_eq!(a.acoes.len(), 2, "the list stops at the first bad action: what follows depended on it");
    assert_eq!((a.acoes[0].button, a.acoes[0].mode, a.acoes[0].rotulo.as_deref()), (Some(Button::Left), Some(MouseMode::Click), Some("interruptor")));
    assert_eq!((a.acoes[1].mode, a.acoes[1].delta), (Some(MouseMode::Scroll), Some(-5)));
}

// A reply without the JSON object is asked once more before giving up.
#[tokio::test]
async fn llm_reply_without_json_is_asked_again() {
    let s = MockServer::start().await;
    Mock::given(method("POST")).respond_with(conteudo("Vejo a tabela, mas não sei.")).up_to_n_times(1).mount(&s).await;
    Mock::given(method("POST")).respond_with(conteudo(r#"{"interpretacao": "segunda", "acoes": []}"#)).mount(&s).await;
    let a = llm(&s, Some("KEY")).ajudar(&json!({}), PNG, T).await;
    assert_eq!(a.interpretacao, "segunda");
    assert_eq!(s.received_requests().await.unwrap().len(), 2);
}

// Strict structured output, in the shape both Anthropic's and OpenAI's strict mode accept: no length or count
// limits (ler_ajuda applies them) and every property required (with optional ones Anthropic never answers).
#[tokio::test]
async fn llm_asks_for_strict_structured_output() {
    let s = responde(conteudo(r#"{"interpretacao": "ok", "acoes": [], "impedimento": ""}"#)).await;
    llm(&s, Some("KEY")).ajudar(&json!({}), PNG, T).await;
    let corpo: Value = serde_json::from_slice(&s.received_requests().await.unwrap()[0].body).unwrap();
    let f = &corpo["response_format"];
    assert_eq!((f["type"].as_str(), f["json_schema"]["strict"].as_bool()), (Some("json_schema"), Some(true)), "{f}");
    let esquema = &f["json_schema"]["schema"];
    let texto = esquema.to_string();
    for proibido in ["maxItems", "minItems", "maxLength", "minimum", "maximum", "\"default\""] {
        assert!(!texto.contains(proibido), "{proibido} in {texto}");
    }
    let acao = &esquema["$defs"]["Acao"];
    assert_eq!(acao["required"].as_array().unwrap().len(), acao["properties"].as_object().unwrap().len());
    assert_eq!(esquema["required"], json!(["acoes", "impedimento", "interpretacao"]));
}

// An endpoint that refuses structured output (any 400, whatever it names) still gets the help, asked once more
// without it; the client remembers, so later calls do not pay the refusal again.
#[tokio::test]
async fn llm_endpoint_without_response_format_is_asked_without_it() {
    let s = MockServer::start().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(400)
        .set_body_string(r#"{"error":{"message":"json_schema is not supported"}}"#)).up_to_n_times(1).mount(&s).await;
    Mock::given(method("POST")).respond_with(conteudo(r#"{"interpretacao": "sem formato", "acoes": []}"#)).mount(&s).await;
    let cliente = llm(&s, Some("KEY"));
    assert_eq!(cliente.ajudar(&json!({}), PNG, T).await.interpretacao, "sem formato");
    assert_eq!(cliente.ajudar(&json!({}), PNG, T).await.interpretacao, "sem formato");
    let pedidos = s.received_requests().await.unwrap();
    assert_eq!(pedidos.len(), 3, "one refusal, then no format");
    for p in &pedidos[1..] {
        let corpo: Value = serde_json::from_slice(&p.body).unwrap();
        assert!(corpo.get("response_format").is_none(), "{corpo}");
    }
}

#[tokio::test]
async fn llm_answer_after_a_sentence_is_read() {
    let objeto = r#"{"interpretacao": "formulário de webhook", "acoes": [{"type": "keys", "keys": ["Tab"]}]}"#;
    for texto in [format!("Vejo o formulário {{campo}}.\n```json\n{objeto}\n```"), format!("Vejo o formulário.\n{objeto}")] {
        let s = responde(conteudo(&texto)).await;
        let a = llm(&s, Some("KEY")).ajudar(&json!({}), PNG, T).await;
        assert_eq!((a.interpretacao.as_str(), a.acoes.len()), ("formulário de webhook", 1), "{texto}");
    }
}

#[tokio::test]
async fn llm_without_key_is_unavailable() {
    let s = responde(conteudo("{}")).await;
    for key in [None, Some("")] {
        let a = llm(&s, key).ajudar(&json!({}), PNG, T).await;
        assert_eq!(
            a.interpretacao,
            "ajuda visual indisponível: RuntimeError: falta LLM_PROXY_KEY no ambiente para o fallback de interpretação"
        );
    }
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn http_error_text_redacts_key() {
    let corpo = format!("token segredo-123 inválido {}", "x".repeat(3000));
    let s = responde(ResponseTemplate::new(403).set_body_string(corpo)).await;
    let e = Jev::new(s.uri(), "segredo-123".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap_err();
    let esperado = format!("token [redigido] inválido {}", "x".repeat(2000 - "token segredo-123 inválido ".len()));
    assert_eq!(e, format!("RuntimeError: HTTP 403 em {}: {esperado}", s.uri()));
    // A refused account leaves the body out of the help's hint altogether.
    let a = llm(&s, Some("segredo-123")).ajudar(&json!({}), PNG, T).await;
    assert!(!a.interpretacao.contains("segredo-123") && !a.interpretacao.contains("token"), "{}", a.interpretacao);

    // A key straddling byte 2000 is kept whole and redacted: no prefix of it survives.
    let s = responde(ResponseTemplate::new(500).set_body_string(format!("{}segredo-123", "x".repeat(1995)))).await;
    let e = Jev::new(s.uri(), "segredo-123".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap_err();
    assert_eq!(e, format!("RuntimeError: HTTP 500 em {}: {}[redigido]", s.uri(), "x".repeat(1995)));
    let s = responde(ResponseTemplate::new(500).set_body_string("token segredo-123 inválido")).await;
    let a = llm(&s, Some("segredo-123")).ajudar(&json!({}), PNG, T).await;
    assert!(!a.interpretacao.contains("segredo-123") && a.interpretacao.contains("[redigido]"), "{}", a.interpretacao);
}

#[tokio::test]
async fn http_error_key_twice_never_leaks() {
    let k = "K".repeat(50);
    let s = responde(ResponseTemplate::new(500).set_body_string(format!("{k}{}{k}", "x".repeat(1980)))).await;
    let e = Jev::new(s.uri(), k.clone(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap_err();
    assert!(!e.contains(&"K".repeat(10)), "vazou: ...{}", &e[e.len() - 40..]);
}

#[tokio::test]
async fn malformed_risk_answer_fails_closed() {
    for corpo in [json!({"answers": null}), json!({"answers": {"risky": null}}), json!({"answers": {"risky": 0.9}})] {
        let s = responde(ResponseTemplate::new(200).set_body_json(corpo.clone())).await;
        let r = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await;
        assert!(r.as_ref().is_err_and(|e| e.starts_with("AttributeError: ")), "{corpo} -> {r:?}");
    }
    let s = responde(ResponseTemplate::new(200).set_body_json(json!({"answers": {
        "action": {"probabilities": {"DONE": 0.9}}, "risky": 0.9}}))).await;
    let r = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).decidir(&json!({}), &[], None, T).await;
    assert_eq!(r.unwrap_err(), "AttributeError: 'float' object has no attribute 'get'");
}

#[tokio::test]
async fn redirect_is_an_http_error_not_followed() {
    let s = responde(ResponseTemplate::new(307).insert_header("location", "http://127.0.0.1:9/")).await;
    let e = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap_err();
    assert_eq!(e, format!("RuntimeError: HTTP 307 em {}: ", s.uri()));
}

#[tokio::test]
async fn llm_answer_shape_errors_name_the_python_exception() {
    for (resposta, esperado) in [
        (json!({}), "KeyError: 'choices'"),
        (json!({"choices": []}), "IndexError: list index out of range"),
        (json!({"choices": [{}]}), "KeyError: 'message'"),
        (json!({"choices": [{"message": {"content": null}}]}), "AttributeError: 'NoneType' object has no attribute 'strip'"),
        (json!({"choices": [{"message": {"content": "```sem quebra"}}]}), "ValidationError: resposta sem o objeto JSON pedido: ```sem quebra | ```sem quebra"),
    ] {
        let s = responde(ResponseTemplate::new(200).set_body_json(resposta)).await;
        let a = llm(&s, Some("KEY")).ajudar(&json!({}), PNG, T).await;
        assert_eq!(a.interpretacao, format!("ajuda visual indisponível: {esperado}"));
    }
}

#[tokio::test]
async fn empty_probabilities_is_an_error_not_a_panic() {
    let s = responde(ResponseTemplate::new(200).set_body_json(json!({"answers": {"action": {"probabilities": {}}}}))).await;
    let e = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).decidir(&json!({}), &[], None, T).await.unwrap_err();
    assert_eq!(e, "ValueError: max() iterable argument is empty");
}

#[tokio::test]
async fn unknown_choice_is_an_error_not_a_panic() {
    let s = responde(ResponseTemplate::new(200).set_body_json(json!({"answers": {"action": {"probabilities": {"7": 0.9}}}}))).await;
    let e = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).decidir(&json!({}), &[], None, T).await.unwrap_err();
    assert_eq!(e, "IndexError: list index out of range");
    let s = responde(ResponseTemplate::new(200).set_body_json(json!({"answers": {}}))).await;
    let (p, _) = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap();
    assert_eq!(p, 0.0);
    let s = responde(ResponseTemplate::new(200).set_body_json(json!({"sem": 1}))).await;
    let e = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap_err();
    assert_eq!(e, "KeyError: 'answers'");
}

#[tokio::test]
async fn secret_never_reaches_jev_or_llm() {
    let obs: Observation = serde_json::from_value(json!({
        "observation_id": "o1", "connected": true, "session_id": 1, "foreground": "w1",
        "windows": [{"id": "w1", "name": "Login s3gr3d0", "process_id": 1, "class_name": "TMainForm", "rect": [0, 0, 800, 600]}],
        "elements": [
            {"id": "e0", "name": "Senha", "role": "Edit", "value": "s3gr3d0", "enabled": true, "rect": [0, 0, 9, 9],
             "focused": true, "actions": ["set_value"], "password": true},
            {"id": "e1", "name": "Eco", "role": "Text", "value": "digitado: s3gr3d0", "enabled": true, "rect": null,
             "focused": false, "actions": ["set_value"]}],
        "truncated": false, "timestamp": 1.0, "screen": {"width": 1280, "height": 800}}))
    .unwrap();
    let dados = json!({"usuario": "ana", "senha": "s3gr3d0"}).as_object().unwrap().clone();
    let segredos = segredos(&dados);
    let estado = estado_compacto("entrar com a senha", &dados, &obs, &[], Some("dica"));
    let cands = candidatos(&obs, &dados, &segredos);
    assert!(cands.iter().any(|c| c.acao.value.as_deref() == Some("s3gr3d0")));

    let s = responde(ResponseTemplate::new(200).set_body_json(json!({
        "answers": {"action": {"probabilities": {"0": 0.9}}, "risky": {"noul": 0.1}},
        "choices": [{"message": {"content": "{\"interpretacao\": \"ok\"}"}}]}))).await;
    let jev = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into());
    jev.decidir(&estado, &cands, None, T).await.unwrap();
    jev.arriscado(&estado, &cands[0].descricao, None, T).await.unwrap();
    llm(&s, Some("KEY")).ajudar(&estado, PNG, T).await;
    let pedidos = s.received_requests().await.unwrap();
    assert_eq!(pedidos.len(), 3);
    for p in pedidos {
        assert!(!String::from_utf8_lossy(&p.body).contains("s3gr3d0"));
    }
}

#[tokio::test]
async fn fenced_json_answer_accepted() {
    let s = responde(conteudo("  ```json\n{\"interpretacao\": \"tela\", \"acoes\": [{\"type\": \"keys\", \"keys\": [\"Enter\"]}]}\n```  ")).await;
    let a = llm(&s, Some("KEY")).ajudar(&json!({}), &[], T).await;
    assert_eq!(a.interpretacao, "tela");
    assert_eq!(a.acoes.len(), 1);
    let corpo: Value = serde_json::from_slice(&s.received_requests().await.unwrap()[0].body).unwrap();
    assert_eq!(corpo["messages"][1]["content"], json!([{"type": "text", "text": "{}"}]));
}

#[tokio::test]
async fn text_after_json_answer_is_ignored() {
    let s = responde(conteudo("{\"interpretacao\": \"tela\", \"acoes\": [{\"type\": \"keys\", \"keys\": [\"Enter\"]}]}\n\nO botão Enviar está no canto.")).await;
    let a = llm(&s, Some("KEY")).ajudar(&json!({}), &[], T).await;
    assert_eq!(a.interpretacao, "tela");
    assert_eq!(a.acoes.len(), 1);
}

/// Signature and IHDR of a `largura`x`altura` PNG: all the client reads.
fn png(largura: u32, altura: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend(largura.to_be_bytes());
    b.extend(altura.to_be_bytes());
    b.extend(b"\x08\x06\0\0\0");
    b
}

fn risco_ok() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"answers": {"risky": {"noul": 0.1}}}))
}

// Through OpenRouter the image only counts as an `image_url` part inside `state`; `assets` is silently ignored there.
#[tokio::test]
async fn imagem_openrouter() {
    let s = responde(risco_ok()).await;
    let imagem = Imagem::de_png(png(1280, 720)).unwrap();
    let jev = Jev::new(format!("{}/openrouter.ai/api/alpha/decisions", s.uri()), "KEY".into(), JEV_MODEL.into());
    jev.arriscado(&json!({"goal": "g"}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    let pedido = &s.received_requests().await.unwrap()[0];
    let corpo: Value = serde_json::from_slice(&pedido.body).unwrap();
    let tela = &corpo["state"]["tela"];
    assert_eq!(tela["type"], "image_url", "{corpo}");
    let url = tela["image_url"]["url"].as_str().unwrap();
    assert_eq!(url, format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&imagem.png)));
    assert_eq!(corpo["state"]["goal"], "g");
    assert!(corpo.get("assets").is_none(), "{corpo}");
    assert!(!pedido.headers.contains_key("typesafe-danger-zone-images"));
}

// Typesafe direct: `state.tela` names an entry of the top-level `assets`, behind the opt-in header.
#[tokio::test]
async fn imagem_typesafe() {
    let s = responde(risco_ok()).await;
    let imagem = Imagem::de_png(png(1280, 720)).unwrap();
    Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    let pedido = &s.received_requests().await.unwrap()[0];
    let corpo: Value = serde_json::from_slice(&pedido.body).unwrap();
    let r = corpo["state"]["tela"].as_str().unwrap();
    assert!(r.starts_with("img-"), "{r}");
    let asset = &corpo["assets"][r];
    assert_eq!(asset["type"], "image", "{corpo}");
    assert_eq!(asset["data_base64"], base64::engine::general_purpose::STANDARD.encode(&imagem.png));
    assert_eq!(asset["format"], "png");
    assert_eq!(pedido.headers["typesafe-danger-zone-images"], "true");
}

fn png_de_verdade(largura: u32, altura: u32) -> Vec<u8> {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(largura, altura, image::Rgba([40, 40, 40, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    png
}

// The API refuses a side outside 280..=1568 and never resizes: a big print goes scaled down, a thin one padded.
#[test]
fn imagem_de_png_cabe_nos_limites() {
    use image::GenericImageView;
    let i = Imagem::de_png(png(1280, 720)).unwrap();
    assert_eq!((i.largura, i.altura), (1280, 720));
    assert!(Imagem::de_png(png(1568, 280)).is_ok());
    let alta = Imagem::de_png(png_de_verdade(1280, 2275)).unwrap();
    assert_eq!((alta.largura, alta.altura), (882, 1568));
    let fina = Imagem::de_png(png_de_verdade(1280, 200)).unwrap();
    assert_eq!((fina.largura, fina.altura), (1280, 280));
    let pequena = Imagem::de_png(png_de_verdade(150, 90)).unwrap();
    assert_eq!((pequena.largura, pequena.altura), (280, 280));
    for i in [&alta, &fina, &pequena] {
        assert_eq!(image::load_from_memory(&i.png).unwrap().dimensions(), (i.largura as u32, i.altura as u32));
    }
    assert!(Imagem::de_png(b"GIF89a\0\0\0\0\0\0\0\0\0\0\x05\0\0\0\x02\xd0".to_vec()).is_err());
}

// The long-context header only raises the limits: every TypeSafe request carries it, OpenRouter's none.
#[tokio::test]
async fn contexto_longo_em_todo_pedido_da_typesafe() {
    let s = responde(risco_ok()).await;
    Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap();
    let imagem = Imagem::de_png(png(1280, 720)).unwrap();
    Jev::new(format!("{}/openrouter.ai/x", s.uri()), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    let pedidos = s.received_requests().await.unwrap();
    assert_eq!(pedidos[0].headers["typesafe-danger-zone-long-context"], "true");
    assert!(!pedidos[1].headers.contains_key("typesafe-danger-zone-long-context"));
}

#[tokio::test]
async fn model_from_config_goes_in_body() {
    let s = responde(ResponseTemplate::new(200).set_body_json(json!({"answers": {"risky": {"noul": 0.1}}}))).await;
    Jev::new(s.uri(), "KEY".into(), "~typesafe/jev-latest".into()).arriscado(&json!({}), "p", None, T).await.unwrap();
    let pedidos = s.received_requests().await.unwrap();
    let corpo: Value = serde_json::from_slice(&pedidos[0].body).unwrap();
    assert_eq!(corpo["model"], "~typesafe/jev-latest");
}


async fn em_sequencia(respostas: Vec<(ResponseTemplate, u64)>) -> MockServer {
    let s = MockServer::start().await;
    for (r, n) in respostas {
        Mock::given(method("POST")).respond_with(r).up_to_n_times(n).mount(&s).await;
    }
    s
}

fn levou_imagem(pedido: &wiremock::Request) -> bool {
    serde_json::from_slice::<Value>(&pedido.body).unwrap().get("assets").is_some()
}

#[tokio::test]
async fn http_429_is_asked_again_until_it_answers() {
    let s = em_sequencia(vec![(ResponseTemplate::new(429), 1), (risco_ok(), 1)]).await;
    let (risco, _) = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap();
    assert_eq!(risco, 0.1);
    assert_eq!(s.received_requests().await.unwrap().len(), 2);
}

// `retry-after` sets the wait: one that fits the 5 s budget is asked again, one past it fails at once (the default
// 0.5 s would have asked again both times).
#[tokio::test]
async fn retry_after_decides_whether_to_ask_again() {
    for (espera, pedidos, ok) in [("1", 2, true), ("10", 1, false)] {
        let s = em_sequencia(vec![(ResponseTemplate::new(529).insert_header("retry-after", espera), 1), (risco_ok(), 1)]).await;
        let r = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await;
        assert_eq!((s.received_requests().await.unwrap().len(), r.is_ok()), (pedidos, ok), "retry-after {espera}: {r:?}");
    }
}

#[tokio::test]
async fn http_429_three_times_is_the_failure() {
    let s = responde(ResponseTemplate::new(429)).await;
    let e = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into()).arriscado(&json!({}), "p", None, T).await.unwrap_err();
    assert!(e.starts_with("RuntimeError: HTTP 429"), "{e}");
    assert_eq!(s.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn passing_failure_keeps_the_screenshot_until_twice_in_a_row() {
    let s = em_sequencia(vec![(ResponseTemplate::new(429), 3), (risco_ok(), 1), (ResponseTemplate::new(503), 3), (risco_ok(), 2)]).await;
    let imagem = Imagem::de_png(png(1280, 720)).unwrap();
    let jev = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into());
    let (_, envio) = jev.arriscado(&json!({}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    assert_eq!(envio.imagem, "falhou");
    jev.arriscado(&json!({}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    jev.arriscado(&json!({}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    let pedidos = s.received_requests().await.unwrap();
    assert_eq!(pedidos.len(), 9);
    assert!(levou_imagem(&pedidos[4]), "uma falha passageira não desliga o print");
    assert!(!levou_imagem(&pedidos[8]), "a segunda seguida desliga");
}

#[tokio::test]
async fn refused_screenshot_turns_it_off_at_once() {
    let s = em_sequencia(vec![(ResponseTemplate::new(400), 1), (risco_ok(), 2)]).await;
    let imagem = Imagem::de_png(png(1280, 720)).unwrap();
    let jev = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into());
    jev.arriscado(&json!({}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    jev.arriscado(&json!({}), "p", Some(&imagem), COM_IMAGEM).await.unwrap();
    let pedidos = s.received_requests().await.unwrap();
    assert_eq!(pedidos.len(), 3);
    assert!(!levou_imagem(&pedidos[2]));
}

#[tokio::test]
async fn answers_without_usage_are_counted_apart() {
    let s = em_sequencia(vec![(ResponseTemplate::new(200).set_body_json(json!({"answers": {"risky": {"noul": 0.1}},
        "model": "jev-1.14.0", "usage": {"input_tokens": 700}})), 1), (risco_ok(), 1)]).await;
    let jev = Jev::new(s.uri(), "KEY".into(), JEV_MODEL.into());
    jev.arriscado(&json!({}), "p", None, T).await.unwrap();
    jev.arriscado(&json!({}), "p", None, T).await.unwrap();
    assert_eq!(jev.uso(), json!({"modelo": "jev-1.14.0", "tokens_entrada": 700, "respostas_sem_uso": 1}));
}
