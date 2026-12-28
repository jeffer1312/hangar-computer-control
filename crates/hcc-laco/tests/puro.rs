//! Loop logic that lives inline in laco_uia.executar, pinned with the cases the Python tests use.

use std::collections::HashSet;

use hcc_laco::barreiras::{Barreiras, atalho_de_sessao, aviso, fecha_janela, itens_pendentes, objetivo_pede_fechar, pendente, segurar_segredos};
use hcc_laco::candidatos::{apps_do_objetivo, candidatos, descrever_acao, mesmo_alvo, segredos, sem_app_aberto, texto_no_editavel};
use hcc_laco::descrever::intencao;
use hcc_laco::estado::{assinatura_tela, estado_compacto};
use hcc_laco::geometria::para_tela;
use hcc_laco::tipos::{Candidato, Registro};
use hcc_protocolo::{Action, ActionType, Button, Element, ElementAction, MouseMode, Observation, Rect, Screen, Window};
use serde_json::{Map, Value, json};

fn el(id: &str, name: &str, role: &str, actions: &[ElementAction], value: Option<&str>, rect: Option<Rect>) -> Element {
    Element {
        id: id.into(),
        name: name.into(),
        role: role.into(),
        value: value.map(Into::into),
        enabled: true,
        rect,
        covered: false,
        focused: false,
        actions: actions.to_vec(),
        password: false,
        unread: None,
    }
}

fn obs(elements: Vec<Element>) -> Observation {
    Observation {
        observation_id: "o1".into(),
        connected: true,
        session_id: 1,
        foreground: "w1".into(),
        windows: vec![Window { id: "w1".into(), name: "Editor".into(), process_id: 1, class_name: "TMainForm".into(), process: String::new(), rect: Rect(0, 0, 800, 600) }],
        elements,
        apps: vec![],
        truncated: false,
        timestamp: 0.0,
        screen: Screen { width: 800, height: 600 },
        aviso: None,
    }
}

fn dados(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn reg(action: &str, changed: Option<bool>) -> Registro {
    Registro {
        action: action.into(),
        result: "ok".into(),
        screen_changed: changed,
        target_rect: None,
        clique: None,
        executada: action != "WAIT",
    }
}

fn clique(x: i32, y: i32) -> Registro {
    Registro { clique: Some((MouseMode::Click, x, y)), ..reg(&format!("mouse 'link Mais' click ({x},{y})"), Some(true)) }
}

fn mouse(x: i32, y: i32, mode: MouseMode) -> Action {
    Action { kind: ActionType::Mouse, x: Some(x), y: Some(y), button: Some(Button::Left), mode: Some(mode), ..Default::default() }
}

fn candidato(acao: Action) -> hcc_laco::tipos::Candidato {
    let o = obs(vec![]);
    let d = hcc_laco::descrever::descrever(&acao, &o, &HashSet::new(), true);
    let i = hcc_laco::descrever::intencao(&acao, &o);
    hcc_laco::tipos::Candidato { acao, descricao: d, intencao: i }
}

#[test]
fn texto_sem_alvo_barrado_no_inicio() {
    let text = texto("ação, coração e pé");
    assert!(hcc_laco::barreiras::texto_sem_alvo_barrado(&text, false));
}

#[test]
fn texto_sem_alvo_liberado_depois_de_launch() {
    let launch = Action { kind: ActionType::Launch, application: Some("editor".into()), ..Default::default() };
    assert!(hcc_laco::barreiras::escolhe_foco(&launch));
    assert!(!hcc_laco::barreiras::texto_sem_alvo_barrado(&texto("ação"), hcc_laco::barreiras::escolhe_foco(&launch)));
}

#[test]
fn texto_sem_alvo_liberado_depois_de_ctrl_l() {
    let keys = Action { kind: ActionType::Keys, keys: Some(vec!["CTRL".into(), "L".into()]), ..Default::default() };
    assert!(hcc_laco::barreiras::escolhe_foco(&keys));
    assert!(!hcc_laco::barreiras::texto_sem_alvo_barrado(&texto("ação"), hcc_laco::barreiras::escolhe_foco(&keys)));
}

#[test]
fn texto_sem_alvo_nao_liberado_por_enter() {
    for keys in [vec!["Enter"], vec!["Escape"], vec!["Tab"], vec!["ENTER", "escape", "tab"], vec![]] {
        let keys = Action { kind: ActionType::Keys, keys: Some(keys.into_iter().map(Into::into).collect()), ..Default::default() };
        assert!(!hcc_laco::barreiras::escolhe_foco(&keys));
        assert!(hcc_laco::barreiras::texto_sem_alvo_barrado(&texto("ação"), hcc_laco::barreiras::escolhe_foco(&keys)));
    }
}

#[test]
fn texto_com_alvo_nunca_barrado() {
    for kind in [ActionType::Text, ActionType::SetValue] {
        let text = Action { kind, target: Some("e0".into()), value: Some("ação".into()), ..Default::default() };
        assert!(!hcc_laco::barreiras::texto_sem_alvo_barrado(&text, false));
        assert!(hcc_laco::barreiras::escolhe_foco(&text));
    }
}

#[test]
fn apenas_acoes_que_escolhem_foco_liberam_texto() {
    for kind in [ActionType::Activate, ActionType::Focus] {
        assert!(hcc_laco::barreiras::escolhe_foco(&Action { kind, target: Some("e0".into()), ..Default::default() }));
    }
    for (mode, expected) in [(MouseMode::Click, true), (MouseMode::Double, true), (MouseMode::Move, false),
        (MouseMode::Drag, false), (MouseMode::Scroll, false)] {
        assert_eq!(hcc_laco::barreiras::escolhe_foco(&mouse(10, 10, mode)), expected);
    }
    for kind in [ActionType::Invoke, ActionType::Select, ActionType::Scroll, ActionType::Toggle,
        ActionType::Expand, ActionType::Collapse] {
        assert!(!hcc_laco::barreiras::escolhe_foco(&Action { kind, target: Some("e0".into()), ..Default::default() }));
    }
    assert!(!hcc_laco::barreiras::escolhe_foco(&texto("ação")));
}

#[test]
fn pendente_texto_ausente() {
    let o = obs(vec![el("e0", "Nome", "Edit", &[], Some("outro texto"), None)]);
    for goal in ["digitar 'ação, coração e pé'", "digitar \"ação, coração e pé\"", "digitar “ação, coração e pé”"] {
        assert_eq!(pendente(goal, &o, &[], &HashSet::new()).as_deref(),
            Some("ainda falta: o texto 'ação, coração e pé' não aparece na tela"));
    }
    assert_eq!(pendente("digitar 'Ana' e 'Bia'", &o, &[], &HashSet::new()).as_deref(),
        Some("ainda falta: o texto 'Ana' não aparece na tela"));
}

#[test]
fn pendente_conta_itens() {
    let o = obs(vec![el("e0", "Busca", "Edit", &[], Some("x"), None)]);
    assert_eq!(itens_pendentes("abrir editor", &o), 0);
    assert_eq!(itens_pendentes("pressionar Ctrl+F e digitar 'segredo'", &o), 2);
    assert_eq!(itens_pendentes("digitar 'a'", &o), 0, "literal de 1 caractere não é checado");
    assert_eq!(itens_pendentes("pressionar Ctrl+F e digitar 'segredo'", &obs(vec![])), 1, "árvore vazia não checa literais");
}

#[test]
fn pendente_texto_presente() {
    let o = obs(vec![el("e0", "Nome de Ana", "Edit", &[], Some("antes ação, coração e pé depois"), None)]);
    assert_eq!(pendente("escrever 'ação, coração e pé' para \"Ana\"", &o, &[], &HashSet::new()), None);
    assert_eq!(pendente("digitar 'a'", &o, &[], &HashSet::new()), None);
    assert_eq!(pendente("abrir editor", &o, &[], &HashSet::new()), None);
    assert_eq!(pendente("digitar 'Ana' e 'Bia'", &o, &[], &HashSet::new()).as_deref(),
        Some("ainda falta: o texto 'Bia' não aparece na tela"));
}

#[test]
fn pendente_combo_ausente() {
    let o = obs(vec![]);
    for hist in [vec![], vec![reg("keys CTRL+X", Some(true))], vec![reg("text 'CTRL+F' no foco atual", Some(true))],
        vec![Registro { executada: false, ..reg("keys CTRL+F", Some(false)) }],
        vec![Registro { result: "{'ok': False}".into(), ..reg("keys CTRL+F", Some(false)) }]] {
        assert_eq!(pendente("pressionar Ctrl+F", &o, &hist, &HashSet::new()).as_deref(),
            Some("ainda falta: CTRL+F não foi pressionado"));
    }
}

#[test]
fn pendente_combo_presente() {
    let o = obs(vec![]);
    let hist = [reg("keys Control+f", Some(false)), reg("keys Shift+CTRL+s", Some(true)), reg("keys Win+r", Some(true))];
    assert_eq!(pendente("Ctrl+F, control+SHIFT+S e Super+R", &o, &hist, &HashSet::new()), None);
    assert_eq!(pendente("CTRL+F e ALT+F4", &o, &hist, &HashSet::new()).as_deref(),
        Some("ainda falta: ALT+F4 não foi pressionado"));
    assert_eq!(pendente("CTRL+F", &o, &[reg("keys CTRL+F+SHIFT", Some(true))], &HashSet::new()).as_deref(),
        Some("ainda falta: CTRL+F não foi pressionado"));
}

#[test]
fn pendente_combo_com_rotulo() {
    let o = obs(vec![]);
    let acao = Action { kind: ActionType::Keys, keys: Some(vec!["CTRL".into(), "F".into()]),
        rotulo: Some("abrir busca".into()), ..Default::default() };
    let descricao = hcc_laco::descrever::descrever(&acao, &o, &HashSet::new(), true);
    assert_eq!(pendente("pressionar Ctrl+F", &o, &[reg(&descricao, Some(true))], &HashSet::new()), None);
}

#[test]
fn pendente_segredo_mascarado() {
    let secret = "sëgredo-123";
    let secrets = HashSet::from([secret.to_string()]);
    let mut o = obs(vec![el("e0", "Nome", "Edit", &[], Some(""), None)]);
    for literal in [secret.to_string(), format!("antes {secret} depois")] {
        let pending = pendente(&format!("digitar '{literal}'"), &o, &[], &secrets).unwrap();
        assert!(!pending.contains(secret));
        assert!(pending.contains("<senha>"));
    }
    o.elements[0].value = Some(secret.into());
    assert_eq!(pendente(&format!("digitar '{secret}'"), &o, &[], &secrets), None);
}

#[test]
fn pendente_arvore_vazia_ignora_texto() {
    assert_eq!(pendente("escrever 'ação, coração e pé'", &obs(vec![]), &[], &HashSet::new()), None);
    assert_eq!(pendente("escrever 'ação, coração e pé' e Ctrl+F", &obs(vec![]), &[], &HashSet::new()).as_deref(),
        Some("ainda falta: CTRL+F não foi pressionado"));
}

#[test]
fn pendente_fragmento_segredo_com_aspa_mascarado() {
    let secret = "alpha'beta";
    let o = obs(vec![el("e0", "Nome", "Edit", &[], Some(""), None)]);
    assert_eq!(pendente(&format!("digitar '{secret}'"), &o, &[], &HashSet::from([secret.into()])).as_deref(),
        Some("ainda falta: o texto '<senha>' não aparece na tela"));
}

#[test]
fn pendente_fragmento_segredo_com_combo_mascarado() {
    let secret = "Ctrl+abc-xyz";
    assert_eq!(pendente(&format!("digitar '{secret}'"), &obs(vec![]), &[], &HashSet::from([secret.into()])).as_deref(),
        Some("ainda falta: <senha> não foi pressionado"));
}

#[test]
fn pendente_literal_curto_nao_desloca_aspas() {
    let o = obs(vec![el("e0", "Nome e sobrenome", "Edit", &[], None, None)]);
    assert_eq!(pendente("digitar 'a' e 'Bia'", &o, &[], &HashSet::new()).as_deref(),
        Some("ainda falta: o texto 'Bia' não aparece na tela"));
}

#[test]
fn pendente_combo_apos_oferta_de_reclique() {
    let o = obs(vec![]);
    let mut hist = [Registro { target_rect: Some(Rect(0, 0, 20, 20)), ..reg("keys CTRL+F", Some(false)) }];
    Barreiras::reclique(&mut hist, &o).unwrap();
    assert_eq!(pendente("pressionar Ctrl+F", &o, &hist, &HashSet::new()), None);
}

#[test]
fn pendente_fragmento_cruza_segredo_literal() {
    let o = obs(vec![el("e0", "Nome", "Edit", &[], Some(""), None)]);
    assert_eq!(pendente("digitar abc 'zzq12'xy", &o, &[], &HashSet::from(["q12'xy".into()])).as_deref(),
        Some("ainda falta: o texto '<senha>' não aparece na tela"));
}

#[test]
fn pendente_fragmento_cruza_segredo_combo() {
    assert_eq!(pendente("digite -Ctrl+ab9z", &obs(vec![]), &[], &HashSet::from(["-Ctrl+ab9".into()])).as_deref(),
        Some("ainda falta: <senha> não foi pressionado"));
}

#[test]
fn pendente_apostrofo_nao_abre_literal() {
    let o = obs(vec![el("e0", "Arquivo", "Edit", &[], Some("x"), None)]);
    assert_eq!(pendente("pegar copo d'água e pingo d'ouro", &o, &[], &HashSet::new()), None);
    assert_eq!(pendente("clicar em Don't Save e fechar o user's arquivo", &o, &[], &HashSet::new()), None);
    assert_eq!(pendente("copo d'água e digitar 'Bia'", &o, &[], &HashSet::new()).as_deref(),
        Some("ainda falta: o texto 'Bia' não aparece na tela"));
    assert_eq!(pendente("digitar 'Ana' 'Bia'", &o, &[], &HashSet::new()).as_deref(),
        Some("ainda falta: o texto 'Ana' não aparece na tela"));
}

#[test]
fn cut_tree_reaches_jev_as_incomplete_with_unread_children() {
    let mut lista = el("e0", "Resultados", "List", &[ElementAction::Scroll], None, None);
    lista.unread = Some(3);
    let mut cortada = obs(vec![lista, el("e1", "Ok", "Button", &[ElementAction::Invoke], None, None)]);
    cortada.truncated = true;
    let estado = estado_compacto("abrir o item", &Map::new(), &cortada, &[], None);
    assert_eq!(estado["incomplete"], true);
    assert_eq!(estado["elements"][0]["unreadChildren"], 3);
    assert!(estado["elements"][1].get("unreadChildren").is_none());

    let inteira = obs(vec![el("e1", "Ok", "Button", &[ElementAction::Invoke], None, None)]);
    assert!(estado_compacto("abrir o item", &Map::new(), &inteira, &[], None).get("incomplete").is_none());
}

#[test]
fn installed_apps_are_offered_to_jev_and_omitted_when_empty() {
    let original = obs(vec![]);
    let mut wire = serde_json::to_value(&original).unwrap();
    assert!(wire.get("apps").is_none());
    let without = estado_compacto("abrir editor", &Map::new(), &original, &[], None);
    assert!(without.get("installedApps").is_none());
    wire["apps"] = json!(["Editor de Texto => gnome-text-editor"]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    let state = estado_compacto("abrir editor", &Map::new(), &installed, &[], None);
    assert_eq!(state["installedApps"], json!(["Editor de Texto => gnome-text-editor"]));
    let mut old_wire = serde_json::to_value(installed).unwrap();
    old_wire.as_object_mut().unwrap().remove("apps");
    let old_agent: Observation = serde_json::from_value(old_wire).unwrap();
    assert_eq!(estado_compacto("abrir editor", &Map::new(), &old_agent, &[], None), without);
    assert!(serde_json::to_value(old_agent).unwrap().get("apps").is_none());
}

#[test]
fn a_refused_action_is_retargeted_only_on_the_screen_jev_saw() {
    let nome = el("e0", "Nome", "Edit", &[ElementAction::SetValue], None, None);
    let antes = obs(vec![nome.clone()]);
    let preencher = Action { kind: ActionType::SetValue, target: Some("e0".into()), value: Some("Ana".into()), ..Default::default() };
    let mut renumerada = obs(vec![Element { id: "e4".into(), ..nome.clone() }]);
    assert_eq!(mesmo_alvo(&preencher, &antes, &renumerada).unwrap().target.as_deref(), Some("e4"));

    renumerada.foreground = "w2".into();
    assert!(mesmo_alvo(&preencher, &antes, &renumerada).is_none(), "outra janela na frente");

    let enter = Action { kind: ActionType::Keys, keys: Some(vec!["Enter".into()]), ..Default::default() };
    assert!(mesmo_alvo(&enter, &antes, &antes.clone()).is_some());
    let mudou = obs(vec![el("e0", "Nome", "Edit", &[ElementAction::SetValue], Some("x"), None)]);
    assert!(mesmo_alvo(&enter, &antes, &mudou).is_none(), "tecla sem alvo só na mesma tela");

    let sem_nome = obs(vec![el("e0", "", "Edit", &[ElementAction::SetValue], None, None)]);
    assert!(mesmo_alvo(&preencher, &sem_nome, &sem_nome.clone()).is_none(), "campo sem nome não se distingue");
}

#[test]
fn checkbox_with_known_state_offers_check_or_uncheck_instead_of_toggle() {
    let caixas = obs(vec![
        el("e0", "Lembrar", "CheckBox", &[ElementAction::Toggle], Some("off"), None),
        el("e1", "Avisar", "CheckBox", &[ElementAction::Toggle], Some("on"), None),
        el("e2", "Talvez", "CheckBox", &[ElementAction::Toggle], Some("indeterminate"), None),
    ]);
    let todos = candidatos(&caixas, &Map::new(), &HashSet::new());
    let de = |id: &str| todos.iter().filter(|c| c.acao.target.as_deref() == Some(id)).map(|c| c.acao.kind).collect::<Vec<_>>();
    assert_eq!(de("e0"), [ActionType::Check]);
    assert_eq!(de("e1"), [ActionType::Uncheck]);
    assert_eq!(de("e2"), [ActionType::Toggle]);
    let marcar = todos.iter().find(|c| c.acao.target.as_deref() == Some("e0")).unwrap();
    assert_eq!(marcar.descricao, "check CheckBox 'Lembrar'");
}

#[test]
fn installed_apps_generate_launch_candidates_with_names() {
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Editor de Texto => gnome-text-editor", r#"Arquivo => "/opt/My App/editor""#, "invalid", " => "]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    let all = candidatos(&installed, &Map::new(), &HashSet::new());
    let launches: Vec<_> = all.iter().filter(|c| c.acao.kind == ActionType::Launch).collect();
    assert_eq!(launches.len(), 2);
    assert_eq!(launches[0].acao.application.as_deref(), Some("gnome-text-editor"));
    assert_eq!(launches[0].acao.rotulo.as_deref(), Some("Editor de Texto"));
    assert!(launches[0].descricao.contains("Editor de Texto"));
    assert!(launches[0].descricao.contains("gnome-text-editor"));
    assert_eq!(launches[0].intencao.aplicacao.as_deref(), Some("gnome-text-editor"));
    assert_eq!(launches[1].acao.application.as_deref(), Some("/opt/My App/editor"));
    let original = candidatos(&obs(vec![]), &Map::new(), &HashSet::new());
    let remaining: Vec<_> = all.iter().filter(|c| c.acao.kind != ActionType::Launch).map(|c| &c.acao).collect();
    assert_eq!(remaining, original.iter().map(|c| &c.acao).collect::<Vec<_>>());
}

#[test]
fn installed_name_with_separator_keeps_executable() {
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Conversor -> PDF => /usr/bin/editor"]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    let all = candidatos(&installed, &Map::new(), &HashSet::new());
    let launch = all.iter().find(|c| c.acao.kind == ActionType::Launch).unwrap();
    assert_eq!(launch.acao.application.as_deref(), Some("/usr/bin/editor"));
    assert_eq!(launch.acao.rotulo.as_deref(), Some("Conversor -> PDF"));
}

#[test]
fn launch_candidates_keep_exec_arguments() {
    for (entry, name, executable, args) in [
        ("A Flatpak => flatpak run org.x.App", "A Flatpak", "flatpak", vec!["run", "org.x.App"]),
        ("B Env => env VAR=x app", "B Env", "env", vec!["VAR=x", "app"]),
        (r#"C Quote => "/opt/My App/files""#, "C Quote", "/opt/My App/files", vec![]),
        ("Conversor -> PDF => app", "Conversor -> PDF", "app", vec![]),
        (r#"D Escape => app "a \"b\"""#, "D Escape", "app", vec![r#"a "b""#]),
        ("E Percent => app 100%", "E Percent", "app", vec!["100%"]),
        (r#"F Arrowarg => app "left => right""#, "F Arrowarg", "app", vec!["left => right"]),
    ] {
        let mut wire = serde_json::to_value(obs(vec![])).unwrap();
        wire["apps"] = json!([entry]);
        let installed: Observation = serde_json::from_value(wire).unwrap();
        let all = candidatos(&installed, &Map::new(), &HashSet::new());
        let launch = all.iter().find(|c| c.acao.kind == ActionType::Launch).unwrap();
        assert_eq!(launch.acao.application.as_deref(), Some(executable), "{entry}");
        assert_eq!(launch.acao.rotulo.as_deref(), Some(name), "{entry}");
        let expected_args = (!args.is_empty()).then(|| args.iter().map(|a| a.to_string()).collect());
        assert_eq!(launch.acao.args, expected_args, "{entry}");
        assert!(launch.descricao.contains(name), "{}", launch.descricao);
        for arg in args { assert!(launch.descricao.contains(arg), "{}", launch.descricao); }
    }
}

#[test]
fn malformed_installed_command_is_not_offered() {
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Broken => app \"unfinished", "Empty => \"\"", "Missing => "]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    assert!(!candidatos(&installed, &Map::new(), &HashSet::new()).iter().any(|c| c.acao.kind == ActionType::Launch));
}

#[test]
fn installed_apps_do_not_expose_secrets_in_compact_state() {
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Editor private-value => editor-private-value"]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    let state = estado_compacto("abrir editor", &dados(json!({"senha":"private-value"})), &installed, &[], None);
    assert_eq!(state["installedApps"], json!(["Editor <senha> => editor-<senha>"]));
    assert!(!state.to_string().contains("private-value"));
}

#[test]
fn secret_never_in_compact_state() {
    let d = dados(json!({"nome": "Ana", "senha": "s3gr3d0", "Token_API": 77}));
    let mut eco = el("e0", "s3gr3d0", "Edit", &[ElementAction::SetValue], Some("antes s3gr3d0 depois"), None);
    eco.password = true;
    let o = obs(vec![eco, el("e1", "77", "Text", &[], Some(&format!("{}x", "a".repeat(195) + "s3gr3d0")), None)]);
    let valor = estado_compacto("entrar", &d, &o, &[], None);
    let estado = serde_json::to_string(&valor).unwrap();
    assert!(!estado.contains("s3gr3"), "{estado}");
    assert!(!estado.contains("77"), "{estado}");
    assert!(estado.contains(r#""senha":"<senha>""#), "{estado}");
    assert!(estado.contains(r#""Token_API":"<senha>""#), "{estado}");
    assert_eq!(valor["elements"][1]["value"], format!("{}<senh", "a".repeat(195)));
}

#[test]
fn secret_masked_in_every_field() {
    let d = dados(json!({"usuario": "s3gr3d0", "senha": "s3gr3d0", "pin": "a"}));
    let mut o = obs(vec![el("e0", "Nome", "Edit", &[ElementAction::SetValue], Some("a"), None)]);
    o.windows[0].name = "Login s3gr3d0".into();
    o.windows.push(Window { id: "w2".into(), name: "s3gr3d0".into(), process_id: 2, class_name: "X".into(), process: String::new(), rect: Rect(0, 0, 1, 1) });
    let recentes = [Registro { result: "NOT executed: s3gr3d0".into(), ..reg("invoke Text 's3gr3d0'", Some(false)) }];
    let valor = estado_compacto("entrar com s3gr3d0", &d, &o, &recentes, Some("vi s3gr3d0"));
    let estado = serde_json::to_string(&valor).unwrap();
    assert!(!estado.contains("s3gr3d0"), "{estado}");
    assert_eq!(valor["data"], json!({"usuario": "<senha>", "senha": "<senha>", "pin": "<senha>"}));
    assert_eq!(valor["window"], "Login <senha>");
    assert_eq!(valor["elements"][0]["value"], "<senha>");
    assert_eq!(valor["recentActions"][0]["action"], "invoke Text '<senha>'");
}

#[test]
fn hostile_rect_does_not_overflow() {
    let o = obs(vec![el("e0", "Menu", "MenuItem", &[ElementAction::Invoke], None, Some(Rect(i32::MAX - 1, 0, i32::MAX, 10)))]);
    let cands = candidatos(&o, &Map::new(), &HashSet::new());
    assert_eq!(cands[0].acao.x, Some(i32::MAX - 1));
}

#[test]
fn secret_values_python_str() {
    let d = dados(json!({"senha": "s", "pin": 12, "PASSWORD": true, "x_token": 1.0, "passwd": null, "nome": "n"}));
    let want: HashSet<String> = ["s", "12", "True", "1.0", "None"].into_iter().map(String::from).collect();
    assert_eq!(segredos(&d), want);
}

#[test]
fn password_value_is_masked_and_menu_item_is_real_click() {
    let mut senha = el("e1", "", "Edit", &[ElementAction::SetValue], None, None);
    senha.password = true;
    let o = obs(vec![
        el("e0", "Internação", "MenuItem", &[ElementAction::Expand, ElementAction::Invoke], None, Some(Rect(180, 23, 240, 42))),
        senha,
    ]);
    let d = dados(json!({"senha": "segredo"}));
    let s = segredos(&d);
    let cands = candidatos(&o, &d, &s);
    assert!(cands.iter().any(|c| c.acao == Action { target: Some("e0".into()), ..mouse(210, 32, MouseMode::Click) }));
    assert!(!cands.iter().any(|c| matches!(c.acao.kind, ActionType::Expand | ActionType::Invoke)));
    assert!(cands.iter().all(|c| !c.descricao.contains("segredo")));
    let text = Action { kind: ActionType::Text, value: Some("segredo".into()), ..Default::default() };
    assert!(!hcc_laco::descrever::descrever(&text, &o, &s, true).contains("segredo"));
}

#[test]
fn three_clicks_within_15px_are_one() {
    let hist = [clique(500, 80), clique(502, 80)];
    let cands = vec![
        candidato(mouse(504, 80, MouseMode::Click)),
        candidato(mouse(515, 95, MouseMode::Click)),
        candidato(mouse(518, 80, MouseMode::Click)),
        candidato(mouse(504, 80, MouseMode::Double)),
    ];
    let restam: Vec<_> = Barreiras::barrar(cands, &hist).into_iter().map(|c| c.acao).collect();
    assert_eq!(restam, vec![mouse(518, 80, MouseMode::Click), mouse(504, 80, MouseMode::Double)]);
    let um = Barreiras::barrar(vec![candidato(mouse(504, 80, MouseMode::Click))], &hist[..1]);
    assert_eq!(um.len(), 1);
}

#[test]
fn hostile_click_history_does_not_overflow() {
    let hist = [clique(-1, 0), clique(-1, 0)];
    assert_eq!(Barreiras::barrar(vec![candidato(mouse(i32::MAX, 0, MouseMode::Click))], &hist).len(), 1);
    let hist = [clique(i32::MAX, 0), clique(i32::MAX, 0)];
    assert_eq!(Barreiras::barrar(vec![candidato(mouse(i32::MIN, 0, MouseMode::Click))], &hist).len(), 1);
}

#[test]
fn twice_executed_is_barred() {
    let x = candidato(Action { kind: ActionType::Keys, keys: Some(vec!["Enter".into()]), ..Default::default() });
    let y = candidato(Action { kind: ActionType::Keys, keys: Some(vec!["Tab".into()]), ..Default::default() });
    let z = candidato(Action { kind: ActionType::Keys, keys: Some(vec!["Escape".into()]), ..Default::default() });
    let hist = [
        reg("keys Enter", Some(true)),
        reg("keys Tab", Some(true)),
        reg("WAIT", None),
        reg("keys Enter", Some(true)),
        reg("keys Escape", Some(true)),
    ];
    let restam: Vec<_> = Barreiras::barrar(vec![x.clone(), y.clone(), z.clone()], &hist).into_iter().map(|c| c.descricao).collect();
    assert_eq!(restam, vec!["keys Tab", "keys Escape"]);
    // Sem efeito nas últimas 3 executadas também sai; mais antiga que isso, não.
    let hist = [reg("keys Tab", Some(false)), reg("a", Some(true)), reg("b", Some(true)), reg("keys Escape", Some(false))];
    let restam: Vec<_> = Barreiras::barrar(vec![y, z], &hist).into_iter().map(|c| c.descricao).collect();
    assert_eq!(restam, vec!["keys Tab"]);
}

#[test]
fn three_without_effect_stops() {
    let hist = [reg("a", Some(false)), reg("b", Some(false)), reg("WAIT", None), reg("c", Some(false))];
    assert_eq!(Barreiras::tres_sem_efeito(&hist).as_deref(), Some("três ações seguidas sem efeito na tela: a; b; c"));
    assert_eq!(Barreiras::tres_sem_efeito(&hist[..3]), None);
    let hist = [reg("a", Some(false)), reg("b", None), reg("c", Some(false))];
    assert_eq!(Barreiras::tres_sem_efeito(&hist), None);
}

#[test]
fn reclique_offered_once_with_suffix() {
    let o = obs(vec![]);
    let mut hist = vec![
        Registro { target_rect: Some(Rect(10, 20, 31, 41)), ..reg("invoke MenuItem 'Cadastro'", Some(false)) },
        reg("WAIT", None),
    ];
    let c = Barreiras::reclique(&mut hist, &o).unwrap();
    assert_eq!(c.acao, mouse(20, 30, MouseMode::Click));
    assert_eq!(c.descricao, "mouse click (20,30)");
    assert_eq!(hist[0].result, "ok; a real mouse click on the same control is now offered");
    Barreiras::reclique(&mut hist, &o).unwrap();
    assert_eq!(hist[0].result, "ok; a real mouse click on the same control is now offered");
    hist[0].screen_changed = Some(true);
    assert!(Barreiras::reclique(&mut hist, &o).is_none());
    let mut sem_rect = vec![reg("keys Enter", Some(false))];
    assert!(Barreiras::reclique(&mut sem_rect, &o).is_none());
}

#[test]
fn consecutive_same_warning_not_counted() {
    let texto = "Unexpected Memory Leak detected";
    let caixa = obs(vec![el("e0", texto, "Text", &[], None, None), el("e1", "OK", "Button", &[ElementAction::Invoke], None, None)]);
    let limpa = obs(vec![el("e0", "Nome", "Edit", &[ElementAction::SetValue], Some("Ana"), None)]);
    let mut b = Barreiras::default();
    assert_eq!(b.aviso_repetido(&caixa), None);
    assert_eq!(b.aviso_repetido(&caixa), None);
    assert_eq!(b.aviso_repetido(&limpa), None);
    assert_eq!(
        b.aviso_repetido(&caixa).as_deref(),
        Some("o aplicativo respondeu duas vezes com o mesmo aviso: Unexpected Memory Leak detected")
    );
}

#[test]
fn warning_text_rules() {
    let longo = "x".repeat(500);
    let o = obs(vec![
        el("e0", "curto demais 15", "Text", &[], None, None),
        el("e1", "nome ignorado", "Edit", &[], Some("valor do campo vence"), None),
        el("e2", "Botão com nome comprido", "Button", &[], None, None),
        el("e3", &longo, "Text", &[], Some(""), None),
    ]);
    assert_eq!(aviso(&o), Some(format!("valor do campo vence {longo}")));
    let mut b = Barreiras::default();
    b.aviso_repetido(&o);
    b.aviso_repetido(&obs(vec![]));
    let motivo = b.aviso_repetido(&o).unwrap();
    assert_eq!(motivo.chars().count(), "o aplicativo respondeu duas vezes com o mesmo aviso: ".chars().count() + 400);
    let muitos = obs((0..26).map(|i| el(&format!("e{i}"), "um aviso bem comprido aqui", "Text", &[], None, None)).collect());
    assert_eq!(aviso(&muitos), None);
}

#[test]
fn goal_close_regex_requires_window_word() {
    assert!(!objetivo_pede_fechar("fechar a aba Relatório pelo X dela"));
    assert!(!objetivo_pede_fechar("fechar a aba Escalas pelo X dela"));
    assert!(objetivo_pede_fechar("fechar o aplicativo"));
    assert!(objetivo_pede_fechar("Encerrar\na Aplicação"));
    assert!(objetivo_pede_fechar("please QUIT the app"));
    assert!(!objetivo_pede_fechar("abrir a janela e salvar"));
    assert!(!objetivo_pede_fechar("desfechar o aplicativo"));
}

#[test]
fn scaling_rounds_half_to_even() {
    let tela = Screen { width: 1920, height: 1080 };
    assert_eq!(para_tela(&mouse(695, 1, MouseMode::Click), &tela, "").x, Some(1042));
    assert_eq!(para_tela(&mouse(697, 3, MouseMode::Click), &tela, ""), mouse(1046, 4, MouseMode::Click));
    let pequena = Screen { width: 1024, height: 768 };
    assert_eq!(para_tela(&mouse(695, 1, MouseMode::Click), &pequena, ""), mouse(695, 1, MouseMode::Click));
}

#[test]
fn signature_includes_foreground_title() {
    let antes = obs(vec![]);
    let mut depois = antes.clone();
    assert_eq!(assinatura_tela(&antes), assinatura_tela(&depois));
    depois.windows[0].name = "Example Domain - Google Chrome".into();
    assert_ne!(assinatura_tela(&antes), assinatura_tela(&depois));
    depois.foreground = "w9".into();
    assert_eq!(assinatura_tela(&depois).1, "");
}

fn texto(v: &str) -> Action {
    Action { kind: ActionType::Text, value: Some(v.into()), ..Default::default() }
}

fn aba() -> Element {
    Element { focused: true, ..el("t1", "Documento", "TabItem", &[ElementAction::Select], None, None) }
}

#[test]
fn texto_sem_alvo_vira_alvo_unico_editavel() {
    let tela = obs(vec![aba(), el("e1", "Corpo", "Edit", &[ElementAction::Focus], None, None)]);
    let acoes = texto_no_editavel(texto("ação"), &tela);
    assert_eq!(acoes, vec![Action { target: Some("e1".into()), ..texto("ação") }]);
    assert_eq!(descrever_acao(&acoes[0], &tela, &HashSet::new(), true), "text 'ação' em Edit 'Corpo'");
    let segredo = HashSet::from(["ação".to_owned()]);
    assert_eq!(descrever_acao(&acoes[0], &tela, &segredo, true), "text *** em Edit 'Corpo'");
}

#[test]
fn texto_sem_alvo_varios_editaveis() {
    let tela = obs(vec![
        el("e1", "Nome", "Edit", &[ElementAction::SetValue], None, None),
        aba(),
        el("c1", "Cidade", "ComboBox", &[ElementAction::SetValue], None, None),
        Element { enabled: false, ..el("e2", "Travado", "Edit", &[], None, None) },
    ]);
    let alvos: Vec<Option<String>> = texto_no_editavel(texto("x"), &tela).into_iter().map(|a| a.target).collect();
    assert_eq!(alvos, vec![Some("e1".into()), Some("c1".into())]);
}

#[test]
fn texto_sem_alvo_foco_editavel_inalterado() {
    let foco = Element { focused: true, ..el("e1", "Nome", "Edit", &[ElementAction::SetValue], None, None) };
    let tela = obs(vec![foco, el("e2", "Outro", "Edit", &[ElementAction::SetValue], None, None)]);
    assert_eq!(texto_no_editavel(texto("x"), &tela), vec![texto("x")]);
    let sem_editavel = obs(vec![aba()]);
    assert_eq!(texto_no_editavel(texto("x"), &sem_editavel), vec![texto("x")]);
    let com_alvo = Action { target: Some("e2".into()), ..texto("x") };
    assert_eq!(texto_no_editavel(com_alvo.clone(), &obs(vec![aba(), el("e1", "N", "Edit", &[], None, None)])), vec![com_alvo]);
}

#[test]
fn texto_sem_alvo_arvore_vazia_inalterado() {
    let tela = obs(vec![]);
    assert_eq!(texto_no_editavel(texto("x"), &tela), vec![texto("x")]);
    assert_eq!(descrever_acao(&texto("x"), &tela, &HashSet::new(), true), "text 'x' no foco atual");
}

fn valor(kind: ActionType, v: &str) -> Candidato {
    let acao = Action { kind, target: Some("e1".into()), value: Some(v.into()), ..Default::default() };
    let tela = obs(vec![]);
    Candidato { descricao: descrever_acao(&acao, &tela, &HashSet::new(), true), intencao: intencao(&acao, &tela), acao }
}

#[test]
fn segredo_barrado_antes_do_combo() {
    let segredos = HashSet::from(["s3nh4".to_owned()]);
    let cands = vec![valor(ActionType::SetValue, "s3nh4"), valor(ActionType::Text, "x s3nh4 y"), valor(ActionType::SetValue, "Ana")];
    let objetivo = "pressionar Ctrl+F e digitar a senha";
    let ficou = segurar_segredos(cands.clone(), objetivo, &[], &segredos);
    assert_eq!(ficou, vec![cands[2].clone()]);
    let nao_executada = vec![Registro { executada: false, ..reg("keys CTRL+F", Some(false)) }];
    assert_eq!(segurar_segredos(cands, objetivo, &nao_executada, &segredos).len(), 1);
}

#[test]
fn segredo_liberado_depois_do_combo() {
    let segredos = HashSet::from(["s3nh4".to_owned()]);
    let cands = vec![valor(ActionType::SetValue, "s3nh4"), valor(ActionType::Text, "s3nh4")];
    let feito = vec![reg("keys CTRL+F", Some(true))];
    assert_eq!(segurar_segredos(cands.clone(), "pressionar Ctrl+F e digitar a senha", &feito, &segredos), cands);
    assert_eq!(segurar_segredos(cands.clone(), "digitar a senha", &[], &segredos), cands);
}

#[test]
fn valor_comum_nao_barrado() {
    let cands = vec![valor(ActionType::SetValue, "Ana"), valor(ActionType::Text, "Ana")];
    assert_eq!(segurar_segredos(cands.clone(), "pressionar Ctrl+F e digitar Ana", &[], &HashSet::new()), cands);
    let vazio = HashSet::from([String::new()]);
    assert_eq!(segurar_segredos(cands.clone(), "pressionar Ctrl+F e digitar Ana", &[], &vazio), cands);
}

#[test]
fn texto_foco_desabilitado_e_campo_senha() {
    let travado = Element { focused: true, enabled: false, ..el("e0", "Travado", "Edit", &[ElementAction::SetValue], None, None) };
    let senha = Element { password: true, ..el("p1", "Senha", "Edit", &[ElementAction::SetValue], None, None) };
    let tela = obs(vec![travado, senha]);
    let acoes = texto_no_editavel(Action { rotulo: Some("rot".into()), ..texto("visivel") }, &tela);
    assert_eq!(acoes.iter().map(|a| a.target.as_deref()).collect::<Vec<_>>(), vec![Some("p1")]);
    assert_eq!(descrever_acao(&acoes[0], &tela, &HashSet::new(), true), "text *** em Edit 'Senha'");
}

#[test]
fn combo_dentro_do_segredo_nao_segura() {
    let segredos = HashSet::from(["Ctrl+Q1".to_owned()]);
    let cands = vec![valor(ActionType::SetValue, "Ctrl+Q1")];
    assert_eq!(segurar_segredos(cands.clone(), "digitar Ctrl+Q1 no campo", &[], &segredos), cands);
}

#[test]
fn goal_naming_an_app_offers_only_that_launch() {
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Firefox => /usr/lib/firefox/firefox", "Google Chrome => /usr/bin/google-chrome-stable",
        "Chrome (CDP) => /home/x/chrome-cdp", "Calculator => gnome-calculator", "Bloco de Notas => C:\\Windows\\notepad.exe"]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    let all = candidatos(&installed, &Map::new(), &HashSet::new());
    let launches = |goal: &str| -> Vec<String> {
        apps_do_objetivo(all.clone(), goal).into_iter().filter(|c| c.acao.kind == ActionType::Launch)
            .filter_map(|c| c.acao.rotulo).collect()
    };
    assert_eq!(launches("no Google Chrome, abrir uma nova aba e ir para pt.wikipedia.org"), ["Google Chrome"]);
    assert_eq!(launches("abrir a Calculadora (gnome-calculator) e calcular 2+2"), ["Calculator"]);
    assert_eq!(launches("abrir o NOTEPAD e digitar oi"), ["Bloco de Notas"]);
    assert_eq!(launches("abrir o navegador e ir para o gitlab").len(), 5, "no app named: keep every launch");
    assert_eq!(launches("abrir o Firefoxzinho"), ["Calculator", "Bloco de Notas"], "partial word is not a name, and no browser was asked for");
    let outras = |v: Vec<hcc_laco::tipos::Candidato>| v.into_iter().filter(|c| c.acao.kind != ActionType::Launch).map(|c| c.acao).collect::<Vec<_>>();
    assert_eq!(outras(apps_do_objetivo(all.clone(), "no Google Chrome")), outras(all.clone()));
}

#[test]
fn launch_filter_keeps_what_the_goal_needs() {
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Firefox => firefox", "Google Chrome => google-chrome-stable", "Calculator => gnome-calculator"]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    let all = candidatos(&installed, &Map::new(), &HashSet::new());
    let launches = |goal: &str| -> Vec<String> {
        apps_do_objetivo(all.clone(), goal).into_iter().filter(|c| c.acao.kind == ActionType::Launch).filter_map(|c| c.acao.rotulo).collect()
    };
    assert_eq!(launches("abre o Firefox e fecha a janela"), ["Firefox"]);
    assert_eq!(launches("Use o Firefox e feche o popup"), ["Firefox"]);
    assert_eq!(launches("fechar a Calculadora"), ["Calculator"], "closing is decided by the loop, not by the goal's verbs; browsers only when asked");
    assert_eq!(launches("abrir o Chrome e calcular na calculator"), ["Google Chrome", "Calculator"]);
}

// Linux has no TitleBar: Chrome's "Fechar" sits in the window's top-right corner, and Ctrl+Q / Ctrl+Shift+W close too.
#[test]
fn fechar_no_canto_da_janela_e_atalhos_fecham_a_janela() {
    let tela = obs(vec![
        el("e1", "Fechar", "Button", &[ElementAction::Invoke], None, Some(Rect(765, 0, 800, 40))),
        el("e2", "Fechar", "Button", &[ElementAction::Invoke], None, Some(Rect(400, 300, 460, 330))),
    ]);
    let invoke = |id: &str| Action { kind: ActionType::Invoke, target: Some(id.into()), ..Default::default() };
    let keys = |k: &[&str]| Action { kind: ActionType::Keys, keys: Some(k.iter().map(|s| s.to_string()).collect()), ..Default::default() };
    assert!(fecha_janela(&invoke("e1"), &tela), "canto superior direito da janela");
    assert!(!fecha_janela(&invoke("e2"), &tela), "Fechar de um diálogo da página");
    for k in [&["ctrl", "q"][..], &["ctrl", "shift", "w"], &["alt", "f4"]] { assert!(fecha_janela(&keys(k), &tela), "{k:?}"); }
    assert!(!fecha_janela(&keys(&["ctrl", "w"]), &tela), "Ctrl+W fecha só a aba");
}

// "Chrome (CDP)" was launched while the user's Chrome was open, and later closed it.
#[test]
fn navegador_so_e_lancado_quando_o_objetivo_pede() {
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Firefox => firefox", "Google Chrome => google-chrome-stable", "Chrome (CDP) => /home/x/chrome-cdp", "Calculator => gnome-calculator"]);
    let installed: Observation = serde_json::from_value(wire).unwrap();
    let all = candidatos(&installed, &Map::new(), &HashSet::new());
    let launches = |goal: &str| -> Vec<String> {
        apps_do_objetivo(all.clone(), goal).into_iter().filter(|c| c.acao.kind == ActionType::Launch).filter_map(|c| c.acao.rotulo).collect()
    };
    assert_eq!(launches("preencher o campo URL de callback com https://x.dev"), ["Calculator"]);
    assert_eq!(launches("abrir o navegador e ir para o gitlab").len(), 4);
    let mut chrome_aberto = installed.clone();
    chrome_aberto.windows[0].class_name = "google-chrome".into();
    let abertos: Vec<String> = sem_app_aberto(all.clone(), &chrome_aberto, "no Chrome, ir para o gitlab").into_iter()
        .filter(|c| c.acao.kind == ActionType::Launch).filter_map(|c| c.acao.rotulo).collect();
    assert_eq!(abertos, ["Firefox", "Calculator"]);
}

// "Não fechar janela nem abrir outro navegador" read as a request to close and to open another window.
#[test]
fn pedido_negado_nao_autoriza_fechar_nem_abrir() {
    let goal = "No Google Chrome, preencher o campo URL. Não fechar janela nem abrir outro navegador. Parar depois.";
    assert!(!objetivo_pede_fechar(goal));
    assert!(!objetivo_pede_fechar("preencher o campo, sem fechar o aplicativo"));
    assert!(objetivo_pede_fechar("salvar e fechar a janela"));
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Firefox => firefox", "Google Chrome => google-chrome-stable", "Calculator => gnome-calculator"]);
    let mut installed: Observation = serde_json::from_value(wire).unwrap();
    let all = candidatos(&installed, &Map::new(), &HashSet::new());
    let launches = |v: Vec<Candidato>| -> Vec<String> { v.into_iter().filter(|c| c.acao.kind == ActionType::Launch).filter_map(|c| c.acao.rotulo).collect() };
    assert_eq!(launches(apps_do_objetivo(all.clone(), "preencher o campo URL. Não abrir outro navegador.")), ["Calculator"]);
    installed.windows[0].class_name = "google-chrome".into();
    assert_eq!(launches(sem_app_aberto(all.clone(), &installed, goal)), ["Firefox", "Calculator"]);
}

// Every "Assinar" switch of the Meta webhook table is a Button named 'Cancelou a assinatura': only the row tells them apart.
#[test]
fn controles_de_mesmo_nome_levam_o_rotulo_da_linha() {
    let tela = obs(vec![
        el("e0", "messages", "Hyperlink", &[ElementAction::Invoke], None, Some(Rect(10, 100, 120, 120))),
        el("e1", "Cancelou a assinatura", "Button", &[ElementAction::Invoke], None, Some(Rect(600, 98, 640, 122))),
        el("e2", "message_deliveries", "Hyperlink", &[ElementAction::Invoke], None, Some(Rect(10, 200, 160, 220))),
        el("e3", "Assinatura ativa", "Text", &[], None, Some(Rect(400, 200, 520, 220))),
        el("e4", "Cancelou a assinatura", "Button", &[ElementAction::Invoke], None, Some(Rect(600, 198, 640, 222))),
        el("e5", "Salvar", "Button", &[ElementAction::Invoke], None, Some(Rect(600, 300, 640, 320))),
    ]);
    let invoke = |id: &str| Action { kind: ActionType::Invoke, target: Some(id.into()), ..Default::default() };
    let d = |id: &str| descrever_acao(&invoke(id), &tela, &HashSet::new(), true);
    assert_eq!(d("e1"), "invoke Button 'Cancelou a assinatura' [linha: messages]");
    assert_eq!(d("e4"), "invoke Button 'Cancelou a assinatura' [linha: message_deliveries]");
    assert_eq!(d("e5"), "invoke Button 'Salvar'");
}

// Jev sees where each of two same-named controls is and which one is under something else.
#[test]
fn estado_mostra_onde_ficam_os_gemeos() {
    let atras = Element { covered: true, ..el("e1", "Atualizar", "Button", &[ElementAction::Invoke], None, Some(Rect(1145, 280, 1220, 304))) };
    let tela = obs(vec![atras, el("e2", "Atualizar", "Button", &[ElementAction::Invoke], None, Some(Rect(1100, 597, 1179, 629))),
        el("e3", "Salvar", "Button", &[ElementAction::Invoke], None, Some(Rect(0, 0, 10, 10)))]);
    let e = hcc_laco::estado::estado_compacto("g", &Map::new(), &tela, &[], None);
    assert_eq!((e["elements"][0]["at"].clone(), e["elements"][0]["covered"].clone()), (json!([1182, 292]), json!(true)));
    assert_eq!(e["elements"][1]["at"], json!([1139, 613]));
    assert!(e["elements"][1].get("covered").is_none(), "{}", e["elements"][1]);
    assert!(e["elements"][2].get("at").is_none(), "{}", e["elements"][2]);
}

// Settings page beside a sidebar: the sidebar item on the same height is another region, never the row's label.
#[test]
fn rotulo_da_linha_fica_na_mesma_regiao() {
    let tela = obs(vec![
        el("e0", "Configurações", "Tab", &[], None, Some(Rect(21, 141, 283, 973))),
        el("e1", "Beta", "TabItem", &[ElementAction::Select], None, Some(Rect(21, 282, 283, 314))),
        el("e2", "Atualização", "Text", &[], None, Some(Rect(400, 268, 1131, 294))),
        el("e3", "Atualizar", "Button", &[ElementAction::Invoke], None, Some(Rect(1145, 280, 1220, 304))),
        el("e4", "Connect", "TabItem", &[ElementAction::Select], None, Some(Rect(21, 594, 283, 626))),
        el("e5", "Cancelar", "Button", &[ElementAction::Invoke], None, Some(Rect(1012, 597, 1092, 629))),
        el("e6", "Atualizar", "Button", &[ElementAction::Invoke], None, Some(Rect(1100, 597, 1179, 629))),
    ]);
    let invoke = |id: &str| Action { kind: ActionType::Invoke, target: Some(id.into()), ..Default::default() };
    let d = |id: &str| descrever_acao(&invoke(id), &tela, &HashSet::new(), true);
    assert_eq!(d("e3"), "invoke Button 'Atualizar' [linha: Atualização]");
    assert_eq!(d("e6"), "invoke Button 'Atualizar' [linha: Cancelar]");
}

#[test]
fn negacao_nao_come_palavra_que_comeca_igual() {
    assert_eq!(hcc_laco::candidatos::afirmado("abrir a semana no calendário").trim(), "abrir a semana no calendário");
    assert!(!hcc_laco::candidatos::afirmado("salvar, sem fechar a janela").contains("fechar"));
}

// A value to type that also starts a name on the first screen ("Maria Silva") is still required at the end.
#[test]
fn texto_a_digitar_nao_vira_localizador() {
    let tela = obs(vec![el("e0", "Maria Silva", "ListItem", &[], None, None)]);
    assert_eq!(hcc_laco::barreiras::sem_localizadores("digitar \"Maria\" no campo", &tela), "digitar \"Maria\" no campo");
    assert_eq!(hcc_laco::barreiras::sem_localizadores("na lista \"Maria Silva\", clicar Abrir", &tela), "na lista Maria Silva, clicar Abrir");
}

#[test]
fn revisao_digitar_estrito_super_q_e_app_de_mesma_marca() {
    assert!(hcc_laco::objetivo::literais("abrir a página de informações, linha \"messages\"").is_empty());
    assert_eq!(hcc_laco::objetivo::literais("informe \"Ana\" no campo"), vec!["Ana"]);
    let keys = |k: &[&str]| Action { kind: ActionType::Keys, keys: Some(k.iter().map(|s| s.to_string()).collect()), ..Default::default() };
    assert!(fecha_janela(&keys(&["super", "q"]), &obs(vec![])));
    let mut wire = serde_json::to_value(obs(vec![])).unwrap();
    wire["apps"] = json!(["Google Calendar => /x/calendar", "Chrome (CDP) => /x/chrome-cdp"]);
    let mut aberto: Observation = serde_json::from_value(wire).unwrap();
    aberto.windows[0].class_name = "google-chrome".into();
    let todos = candidatos(&aberto, &Map::new(), &HashSet::new());
    let lancados: Vec<String> = sem_app_aberto(todos, &aberto, "abrir o calendário").into_iter()
        .filter(|c| c.acao.kind == ActionType::Launch).filter_map(|c| c.acao.rotulo).collect();
    assert_eq!(lancados, ["Google Calendar"]);
}


// /tmp/hcu-aE9uKG: the table rows were further down, and the third scroll was barred as "ran twice".
#[test]
fn scrolling_again_is_never_a_repeat_while_it_moves_the_screen() {
    let rolar = candidato(Action { kind: ActionType::Scroll, target: Some("e0".into()), direction: Some(hcc_protocolo::Direction::Down), ..Default::default() });
    let hist = [reg(&rolar.descricao, Some(true)), reg(&rolar.descricao, Some(true))];
    assert_eq!(Barreiras::barrar(vec![rolar.clone()], &hist).len(), 1);
    let roda = candidato(Action { delta: Some(5), ..mouse(830, 450, MouseMode::Scroll) });
    let hist = [Registro { clique: Some((MouseMode::Scroll, 830, 450)), ..reg("roda", Some(true)) },
        Registro { clique: Some((MouseMode::Scroll, 832, 452)), ..reg("roda 2", Some(true)) }];
    assert_eq!(Barreiras::barrar(vec![roda], &hist).len(), 1);
    // A scroll that stopped moving the screen (end of the page) still goes.
    assert!(Barreiras::barrar(vec![rolar.clone()], &[reg(&rolar.descricao, Some(false))]).is_empty());
}

// /tmp/hcu-n4UFzK, hcu-UHaPKO, hcu-ZhR6ZG: quoted texts that only located a row, a button or the window
// were demanded on the final screen.
#[test]
fn quoted_names_of_a_click_goal_are_not_proof_of_completion() {
    let o = obs(vec![el("e0", "Assinado", "Button", &[], None, None)]);
    let goal = "Na janela \"Webhooks - Chrome\", a tabela está rolada até as linhas \"marketing_message_...\". Ligar o interruptor da linha \"messages\" (atenção: \"marketing_message_reads\" é OUTRA linha, não ligar essa).";
    assert_eq!(pendente(goal, &o, &[], &HashSet::new()), None);
    let goal = "Clicar no botão \"Criar Página\" (o formulário já está preenchido com ProChat Teste). Cumprido quando o formulário \"Criar uma Página\" sumir.";
    assert_eq!(pendente(goal, &o, &[], &HashSet::new()), None);
}

#[test]
fn a_typed_value_counts_once_typed_even_after_the_field_clears() {
    let o = obs(vec![el("e0", "Mensagem", "Edit", &[], Some(""), None)]);
    let goal = "digitar 'bom dia' no campo e apertar Enter; não clicar em 'Apagar'";
    assert_eq!(pendente(goal, &o, &[], &HashSet::new()).as_deref(), Some("ainda falta: o texto 'bom dia' não aparece na tela"));
    let feito = [reg("set_value Edit 'Mensagem' = 'bom dia'", Some(true)), reg("keys Enter", Some(true))];
    assert_eq!(pendente(goal, &o, &feito, &HashSet::new()), None);
}

#[test]
fn a_state_word_is_not_a_request_to_act() {
    let o = obs(vec![el("e1", "Salvar", "Button", &[ElementAction::Invoke], None, None)]);
    assert_eq!(hcc_laco::barreiras::sem_acao_pedida("verificar se \"Salvar\" está ativo e marcado", &o, &[]), None);
    assert!(hcc_laco::barreiras::sem_acao_pedida("ativar \"Salvar\"", &o, &[]).is_some());
}

fn confirmacao() -> Observation {
    let i = [ElementAction::Invoke, ElementAction::Focus];
    obs(vec![
        el("e1", "Modo do aplicativo", "Button", &i, None, Some(Rect(900, 240, 930, 270))),
        el("e83", "Quer mesmo trocar para o modo de desenvolvimento?", "Window", &[ElementAction::Focus], None, Some(Rect(660, 375, 1260, 595))),
        el("e98", "Fechar \u{200b}", "Button", &i, None, Some(Rect(1212, 383, 1252, 419))),
        el("e99", "Cancelar", "Button", &i, None, Some(Rect(991, 543, 1080, 579))),
        el("e100", "Sim, tenho certeza.", "Button", &i, None, Some(Rect(1087, 543, 1244, 579))),
        el("e200", "Deletar", "MenuItem", &i, None, Some(Rect(10, 10, 60, 30))),
        el("e201", "Abrir conversa", "MenuItem", &i, None, Some(Rect(10, 40, 60, 60))),
    ])
}

fn invoke(id: &str) -> Action { Action { kind: ActionType::Invoke, target: Some(id.into()), ..Default::default() } }

#[test]
fn an_unrequested_confirmation_or_destructive_item_is_never_offered() {
    let o = confirmacao();
    let cands: Vec<Candidato> = [invoke("e100"), mouse(1150, 560, MouseMode::Click), invoke("e99"), invoke("e98"), invoke("e200"), invoke("e201")]
        .into_iter().map(candidato).collect();
    let (ficam, dica) = Barreiras::sem_confirmar(cands.clone(), &o, "abrir a conversa da Ana no ProChat");
    let alvos: Vec<Action> = ficam.into_iter().map(|c| c.acao).collect();
    assert_eq!(alvos, vec![invoke("e99"), invoke("e98"), invoke("e201")]);
    let dica = dica.unwrap();
    assert!(dica.contains("Quer mesmo trocar para o modo de desenvolvimento?") && dica.contains("Cancelar"), "{dica}");
    // Asked for in the goal, they stay.
    let (ficam, _) = Barreiras::sem_confirmar(cands.clone(), &o, "trocar para o modo de desenvolvimento e confirmar com \"Sim, tenho certeza.\"");
    assert!(ficam.iter().any(|c| c.acao == invoke("e100")));
    let (ficam, _) = Barreiras::sem_confirmar(cands, &o, "deletar a conversa da Ana");
    assert!(ficam.iter().any(|c| c.acao == invoke("e200")));
}

#[test]
fn an_unnamed_button_gets_no_blind_click() {
    let o = obs(vec![el("e1", "", "Button", &[ElementAction::Focus], None, Some(Rect(900, 240, 930, 270)))]);
    assert!(candidatos(&o, &Map::new(), &HashSet::new()).iter().all(|c| c.acao.kind != ActionType::Mouse));
}

#[test]
fn a_notice_over_the_screen_is_dismissed_first() {
    let i = [ElementAction::Invoke, ElementAction::Focus];
    let aviso = el("d1", "Processando arquivo", "Dialog", &[], None, Some(Rect(100, 100, 400, 300)));
    let fechar = el("b1", "Fechar", "Button", &i, None, Some(Rect(300, 250, 380, 280)));
    let (_, dica) = Barreiras::sem_confirmar(vec![], &obs(vec![aviso.clone(), fechar.clone()]), "salvar o formulário");
    assert!(dica.is_some_and(|d| d.contains("'Processando arquivo'") && d.contains("dismiss it with 'Fechar'")));
    // A form dialog with fields is the work itself, not a notice.
    let campo = el("c1", "Descrição", "Edit", &[ElementAction::SetValue], Some(""), Some(Rect(120, 150, 380, 200)));
    let (_, dica) = Barreiras::sem_confirmar(vec![], &obs(vec![aviso, fechar, campo]), "salvar o formulário");
    assert_eq!(dica, None);
}

#[test]
fn a_file_named_in_the_data_gets_a_double_click_in_any_file_list() {
    let o = obs(vec![
        el("e1", "video.mp4", "DataItem", &[ElementAction::Select], None, Some(Rect(100, 200, 300, 220))),
        el("e2", "outro.mp4", "ListItem", &[ElementAction::Select], None, Some(Rect(100, 230, 300, 250))),
    ]);
    let dados = json!({"video": "/home/ana/Vídeos/video.mp4"}).as_object().unwrap().clone();
    let duplos: Vec<Action> = candidatos(&o, &dados, &HashSet::new()).into_iter().map(|c| c.acao)
        .filter(|a| a.mode == Some(MouseMode::Double)).collect();
    assert_eq!(duplos, vec![Action { target: Some("e1".into()), ..mouse(200, 210, MouseMode::Double) }]);
}

// A click by coordinate is learned as a click on the named control under it, and replayed at its new place.
#[test]
fn a_click_is_learned_on_the_control_under_it_and_replayed_where_it_is_now() {
    let i = [ElementAction::Invoke];
    let antes = obs(vec![
        el("e1", "Painel", "Group", &[], None, Some(Rect(0, 0, 800, 600))),
        el("e2", "Começar", "Button", &i, None, Some(Rect(100, 100, 200, 140))),
    ]);
    let p = hcc_laco::roteiro::passo(&mouse(150, 120, MouseMode::Click), &antes, &Map::new());
    let depois = obs(vec![el("e9", "Começar", "Button", &i, None, Some(Rect(300, 400, 400, 440)))]);
    assert_eq!(hcc_laco::roteiro::resolver(&p, &depois, &Map::new()),
        Some(Action { target: Some("e9".into()), ..mouse(350, 420, MouseMode::Click) }));
    let vazio = hcc_laco::roteiro::passo(&mouse(700, 500, MouseMode::Click), &obs(vec![]), &Map::new());
    assert_eq!(hcc_laco::roteiro::resolver(&vazio, &depois, &Map::new()), None);
}

fn com_dialogo(nome: &str) -> Observation {
    let i = [ElementAction::Invoke];
    obs(vec![
        el("p1", "Salvar", "Button", &i, None, Some(Rect(10, 10, 60, 30))),
        el("d1", nome, "Dialog", &[], None, Some(Rect(100, 100, 500, 400))),
        el("c1", "Descrição", "Edit", &[ElementAction::SetValue], Some(""), Some(Rect(120, 150, 480, 200))),
        el("b1", "Salvar", "Button", &i, None, Some(Rect(400, 350, 480, 380))),
    ])
}

// Opening or closing a dialog ends a sub-task: a run is cut there, and the dialog's name takes the goal's values as slots.
#[test]
fn a_run_is_cut_where_a_dialog_opens_or_closes() {
    use hcc_laco::roteiro::passo;
    let invoke = |id: &str| Action { kind: ActionType::Invoke, target: Some(id.into()), ..Default::default() };
    let sem = obs(vec![el("a1", "Abrir permissão", "Button", &[ElementAction::Invoke], None, Some(Rect(10, 10, 60, 30)))]);
    let dentro = com_dialogo("Motivo para Ana");
    let mut passos = vec![passo(&invoke("a1"), &sem, &Map::new()),
        passo(&Action { value: Some("x".into()), ..invoke("c1") }, &dentro, &Map::new()), passo(&invoke("b1"), &dentro, &Map::new())];
    for p in &mut passos { p.mudou_tela = Some(true); }
    assert_eq!(passos[1].dialogo.as_deref(), Some("Motivo para Ana"));
    assert_eq!(passos[0].dialogo, None);
    let pecas = hcc_laco::trecho::cortar(&passos, &["Ana".to_owned()], None);
    assert_eq!(pecas.iter().map(|p| p.passos.len()).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(pecas[1].passos[0].dialogo.as_deref(), Some("Motivo para {p1}"));
}

// The page behind has another "Salvar" now: the one inside the open dialog is the recorded one.
#[test]
fn a_twin_inside_the_open_dialog_is_the_recorded_one() {
    use hcc_laco::roteiro::{passo, resolver};
    let invoke = Action { kind: ActionType::Invoke, target: Some("b1".into()), ..Default::default() };
    let mut gravado = com_dialogo("Motivo");
    gravado.elements.remove(0);
    let p = passo(&invoke, &gravado, &Map::new());
    assert_eq!(resolver(&p, &com_dialogo("Motivo"), &Map::new()), Some(invoke));
}

// A piece is offered on a screen of the same shape (the open dialog's controls), whatever the names the goal changes.
#[test]
fn a_piece_is_offered_only_on_a_screen_of_the_same_shape() {
    use hcc_laco::roteiro::passo;
    use hcc_laco::trecho::{Trecho, VarianteTrecho, VERSAO_TRECHO, forma, opcoes};
    let gravada = com_dialogo("Motivo para Ana");
    let f = forma(&gravada, &["Ana".to_owned()]);
    assert!(f.contains(&"Edit|descrição".to_owned()) && f.contains(&"Button|salvar".to_owned()), "{f:?}");
    assert!(!f.iter().any(|t| t.contains("ana")), "a goal value is not part of the shape: {f:?}");
    let mut p = passo(&Action { kind: ActionType::Invoke, target: Some("b1".into()), ..Default::default() }, &gravada, &Map::new());
    p.mudou_tela = Some(true);
    let peca = Trecho { versao: VERSAO_TRECHO, tipo: "trecho".into(), descricao: "invoke Button 'Salvar'".into(), parametros: Default::default(),
        contexto: "TMainForm".into(), forma: f, variantes: vec![VarianteTrecho { passos: vec![p], usos: 1 }] };
    let pecas = vec![(std::path::PathBuf::from("x"), peca)];
    assert_eq!(opcoes(&pecas, &com_dialogo("Motivo para Bia"), &Map::new(), &["Bia".to_owned()]).len(), 1);
    let mut outra = com_dialogo("Excluir conta");
    outra.elements.retain(|e| e.id != "c1");
    for (n, nome) in ["Senha", "Confirmar senha", "Motivo"].iter().enumerate() {
        outra.elements.push(el(&format!("x{n}"), nome, "Edit", &[ElementAction::SetValue], Some(""), Some(Rect(120, 210 + 30 * n as i32, 480, 230 + 30 * n as i32))));
    }
    assert!(opcoes(&pecas, &outra, &Map::new(), &[]).is_empty());
}

mod passos_bons {
    use super::*;
    use hcc_laco::roteiro::passo;
    use hcc_laco::trecho::{Feito, bons};

    fn feito(acao: Action, tela: u64, ok: bool, mudou: bool) -> Feito {
        let i = [ElementAction::Invoke, ElementAction::SetValue];
        let o = obs(vec![
            el("e1", "Entrada da pesquisa", "Edit", &i, Some(""), Some(Rect(0, 0, 100, 20))),
            el("e2", "Começar", "Button", &i, None, Some(Rect(0, 40, 100, 60))),
            el("e3", "Cancelar", "Button", &i, None, Some(Rect(0, 70, 100, 90))),
            el("e4", "Mais opções", "Button", &i, None, Some(Rect(0, 100, 100, 120))),
        ]);
        let mut p = passo(&acao, &o, &Map::new());
        p.mudou_tela = Some(mudou);
        Feito { passo: p, ok, tela }
    }
    fn alvo(kind: ActionType, id: &str) -> Action { Action { kind, target: Some(id.into()), ..Default::default() } }
    fn teclas(k: &[&str]) -> Action { Action { kind: ActionType::Keys, keys: Some(k.iter().map(|s| s.to_string()).collect()), ..Default::default() } }

    // A text typed into the wrong box and erased, a menu opened and cancelled, a step without effect: none is learned.
    #[test]
    fn undone_or_ineffective_steps_are_not_learned() {
        let digitar = Action { value: Some("descrição longa".into()), ..alvo(ActionType::SetValue, "e1") };
        let feitos = vec![
            feito(digitar, 1, true, true),
            feito(teclas(&["ctrl", "a"]), 2, true, true),
            feito(teclas(&["Delete"]), 3, true, true),
            feito(alvo(ActionType::Invoke, "e4"), 4, true, true),
            feito(alvo(ActionType::Invoke, "e3"), 5, true, true),
            feito(alvo(ActionType::Invoke, "e2"), 4, true, false),
            feito(alvo(ActionType::Invoke, "e2"), 4, true, true),
        ];
        assert_eq!(bons(&feitos, 9), vec![6]);
    }

    #[test]
    fn a_field_typed_again_keeps_only_the_last_typing() {
        let digitar = |v: &str| Action { value: Some(v.into()), ..alvo(ActionType::SetValue, "e1") };
        let feitos = vec![feito(digitar("Ana"), 1, true, true), feito(digitar("Ana Maria"), 2, true, true),
            feito(alvo(ActionType::Invoke, "e2"), 3, false, true)];
        assert_eq!(bons(&feitos, 9), vec![1]);
    }
}

#[test]
fn the_dialogs_of_the_requested_work_keep_their_buttons() {
    let i = [ElementAction::Invoke, ElementAction::Focus];
    let salvar_como = obs(vec![
        el("d1", "Salvar como", "Window", &[], None, Some(Rect(100, 100, 500, 400))),
        el("c1", "Nome do arquivo", "Edit", &[ElementAction::SetValue], Some("relatorio.pdf"), Some(Rect(120, 300, 480, 330))),
        el("b1", "Cancelar", "Button", &i, None, Some(Rect(300, 350, 380, 380))),
        el("b2", "Salvar", "Button", &i, None, Some(Rect(390, 350, 490, 380))),
    ]);
    let (ficam, _) = Barreiras::sem_confirmar(vec![candidato(invoke("b2"))], &salvar_como, "exportar o relatório em PDF");
    assert_eq!(ficam.len(), 1, "Salvar de um diálogo com campo é o trabalho, não uma confirmação");
    let pergunta = obs(vec![
        el("d1", "Confirma a gravação do cadastro?", "Dialog", &[], None, Some(Rect(100, 100, 500, 300))),
        el("b1", "Não", "Button", &i, None, Some(Rect(300, 250, 380, 280))),
        el("b2", "Sim", "Button", &i, None, Some(Rect(390, 250, 490, 280))),
    ]);
    let (ficam, _) = Barreiras::sem_confirmar(vec![candidato(invoke("b2"))], &pergunta, "gravar o cadastro do paciente Ana");
    assert_eq!(ficam.len(), 1, "a confirmação do que o objetivo pede é dele");
    let (ficam, _) = Barreiras::sem_confirmar(vec![candidato(invoke("b2"))], &pergunta, "abrir assim a agenda do dia");
    assert!(ficam.is_empty(), "'assim' não autoriza 'Sim'");
}

#[test]
fn a_page_named_with_a_destructive_word_still_takes_clicks() {
    let o = obs(vec![el("p1", "Excluir arquivos - Drive", "Document", &[ElementAction::Scroll], None, Some(Rect(0, 0, 800, 600)))]);
    let (ficam, _) = Barreiras::sem_confirmar(vec![candidato(mouse(200, 200, MouseMode::Click))], &o, "abrir a pasta Fotos");
    assert_eq!(ficam.len(), 1);
}

#[test]
fn element_actions_go_background_unless_the_app_taught_otherwise() {
    use hcc_laco::modo::{Aprendido, modo_entrada};
    use hcc_protocolo::InputMode;
    let mut tela = obs(vec![
        el("e0", "Lembrar", "CheckBox", &[ElementAction::Toggle], Some("off"), None),
        el("e1", "Salvar", "Button", &[ElementAction::Invoke], None, None),
    ]);
    tela.windows[0].process = "app.exe".into();
    let marcar = Action { kind: ActionType::Check, target: Some("e0".into()), ..Default::default() };
    let salvar = Action { kind: ActionType::Invoke, target: Some("e1".into()), ..Default::default() };
    let enter = Action { kind: ActionType::Keys, keys: Some(vec!["Enter".into()]), ..Default::default() };
    let mut aprendido = Aprendido::default();
    assert_eq!(modo_entrada(&marcar, &tela, &aprendido, false), Some(InputMode::Background));
    assert_eq!(modo_entrada(&enter, &tela, &aprendido, false), Some(InputMode::Polite));
    assert_eq!(modo_entrada(&marcar, &tela, &aprendido, true), None, "ver: entrada real de sempre");
    assert!(aprendido.aprender(&tela, &marcar));
    assert!(!aprendido.aprender(&tela, &marcar), "já sabia");
    assert_eq!(modo_entrada(&marcar, &tela, &aprendido, false), Some(InputMode::Polite));
    assert_eq!(modo_entrada(&salvar, &tela, &aprendido, false), Some(InputMode::Background), "outro controle do mesmo app");
    let pasta = tempfile::tempdir().unwrap();
    aprendido.gravar(pasta.path()).unwrap();
    let lido: Value = serde_json::from_str(&std::fs::read_to_string(pasta.path().join("entrada-real.json")).unwrap()).unwrap();
    assert_eq!(lido, json!({"versao": 1, "apps": {"app.exe": ["check:CheckBox"]}}));
    assert_eq!(modo_entrada(&marcar, &tela, &Aprendido::ler(Some(pasta.path())), false), Some(InputMode::Polite));
}

#[test]
fn a_click_on_a_window_print_lands_by_the_window_position() {
    use hcc_laco::geometria::para_janela;
    let clique = mouse(100, 50, MouseMode::Click);
    // A 1000-px-wide window at (200, 300) captured at 500 px: the image is half size.
    let tela = para_janela(&clique, Rect(200, 300, 1200, 900), 500, "clicar no botão");
    assert_eq!((tela.x, tela.y), (Some(400), Some(400)));
    let literal = para_janela(&mouse(10, 20, MouseMode::Click), Rect(200, 300, 1200, 900), 500, "clicar em 10,20");
    assert_eq!((literal.x, literal.y), (Some(10), Some(20)), "par escrito no objetivo já é da tela");
}

#[test]
fn the_action_print_marks_the_target_box_and_the_click_point() {
    let mut tela = Vec::new();
    image::RgbaImage::from_pixel(10, 10, image::Rgba([255, 255, 255, 255])).write_to(&mut std::io::Cursor::new(&mut tela), image::ImageFormat::Png).unwrap();
    // A 20x20 screen printed at 10x10: the box (4,4)-(12,12) lands on (2,2)-(6,6), the point (8,8) on (4,4).
    let marcado = hcc_laco::print::anotar(&tela, Some(Rect(4, 4, 12, 12)), Some((8, 8)), (0, 0), 0.5).unwrap();
    let img = image::load_from_memory(&marcado).unwrap().to_rgba8();
    let vermelho = |x, y| { let p = img.get_pixel(x, y).0; p[0] > 200 && p[1] < 80 && p[2] < 80 };
    assert!(vermelho(2, 2) && vermelho(6, 4), "borda da caixa");
    assert!(vermelho(4, 4), "ponto do clique");
    assert_eq!(img.get_pixel(0, 0).0, [255, 255, 255, 255], "fora da caixa intacto");
}

#[test]
fn an_unreadable_learning_file_is_kept_as_it_is() {
    use hcc_laco::modo::Aprendido;
    let pasta = tempfile::tempdir().unwrap();
    std::fs::write(pasta.path().join("entrada-real.json"), "{quebrado").unwrap();
    let mut aprendido = Aprendido::ler(Some(pasta.path()));
    let mut tela = obs(vec![el("e0", "Lembrar", "CheckBox", &[ElementAction::Toggle], Some("off"), None)]);
    tela.windows[0].process = "app.exe".into();
    aprendido.aprender(&tela, &Action { kind: ActionType::Check, target: Some("e0".into()), ..Default::default() });
    assert!(aprendido.gravar(pasta.path()).is_err());
    assert_eq!(std::fs::read_to_string(pasta.path().join("entrada-real.json")).unwrap(), "{quebrado");
}

#[test]
fn session_wrecking_shortcuts_are_never_offered() {
    let keys = |k: &[&str]| Action { kind: ActionType::Keys, keys: Some(k.iter().map(|s| s.to_string()).collect()), ..Default::default() };
    for k in [&["win", "l"][..], &["super", "d"], &["meta", "m"], &["win", "r"], &["win", "x"], &["win", "e"], &["win", "tab"], &["win"],
              &["alt", "tab"], &["alt", "escape"], &["ctrl", "shift", "escape"], &["ctrl", "alt", "delete"], &["Control", "Alt", "Delete"]] {
        assert!(atalho_de_sessao(&keys(k)), "{k:?}");
    }
    for k in [&["ctrl", "c"][..], &["alt", "f"], &["shift", "tab"], &["escape"], &["delete"], &["ctrl", "escape", "x"]] {
        assert!(!atalho_de_sessao(&keys(k)), "{k:?}");
    }
    // Asked in the goal or not, the shortcut never goes: it locks or hides the session the agent works in.
    let cands = vec![candidato(keys(&["win", "l"])), candidato(invoke("e1"))];
    let (ficam, dica) = Barreiras::sem_confirmar(cands, &obs(vec![]), "bloquear a tela com win+l");
    assert_eq!(ficam.into_iter().map(|c| c.acao).collect::<Vec<_>>(), vec![invoke("e1")]);
    assert!(dica.is_some_and(|d| d.contains("never sent")), "o descarte aparece na dica");
}
