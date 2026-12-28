#![cfg(target_os = "linux")]

use hcc_agente_linux::LinuxDesktop;
use hcc_agente_linux::arvore::{Arvore, NoInfo, TreeError, choose_frame, element_from, element_rect, nome_papel, walk, walk_ate, achar_regiao};
use hcc_agente_linux::comandos::Comandos;
use hcc_agente_linux::entrada::{evdev, keys, lua_string};
use hcc_agente_linux::hypr::{dispatch, monitor_logico, reference_monitor, windows_from};
use hcc_protocolo::{Action, ActionType, Delivery, Desktop, ElementAction, ErrorKind, Rect, RootSpec, Scope};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone)]
struct FakeNo {
    info: NoInfo,
    children: Vec<usize>,
    vanish: bool,
    children_vanish: bool,
    focus: bool,
    pid: Option<u32>,
    read_error: Option<String>,
    children_error: Option<String>,
    focus_error: Option<String>,
    pid_error: Option<String>,
    wake_children: Option<Vec<usize>>,
}

fn node(role: &str, name: &str) -> FakeNo {
    FakeNo {
        info: NoInfo {
            role: role.into(), name: name.as_bytes().to_vec(),
            states: vec!["showing".into(), "enabled".into()], actions: vec![],
            extents: Some((0, 0, 10, 10)), text: None,
        },
        children: vec![], vanish: false, children_vanish: false, focus: true, pid: None,
        read_error: None, children_error: None, focus_error: None, pid_error: None, wake_children: None,
    }
}

#[derive(Clone, Default)]
struct FakeTree {
    nodes: Rc<RefCell<Vec<FakeNo>>>,
    events: Rc<RefCell<Vec<String>>>,
    readback: Rc<RefCell<Option<String>>>,
    /// Read before `readback`, one per call: a field that changes between two readings.
    readbacks: Rc<RefCell<std::collections::VecDeque<String>>>,
    /// Every process is from before the accessibility service was rebuilt.
    anterior_ao_reinicio: bool,
}

impl Arvore for FakeTree {
    type Node = usize;
    fn apps(&self) -> Result<Vec<usize>, TreeError> { Ok(vec![0]) }
    fn pid(&self, node: &usize) -> Result<Option<u32>, TreeError> {
        let nodes = self.nodes.borrow();
        if let Some(error) = &nodes[*node].pid_error { return Err(TreeError::Other(error.clone())); }
        Ok(nodes[*node].pid)
    }
    fn read(&self, node: &usize) -> Result<NoInfo, TreeError> {
        let nodes = self.nodes.borrow();
        if nodes[*node].vanish { return Err(TreeError::Vanished("sumiu".into())); }
        if let Some(error) = &nodes[*node].read_error { return Err(TreeError::Other(error.clone())); }
        let mut info = nodes[*node].info.clone();
        if info.role == "password text" { info.text = None; }
        Ok(info)
    }
    fn children(&self, node: &usize) -> Result<Vec<usize>, TreeError> {
        let nodes = self.nodes.borrow();
        if nodes[*node].children_vanish { return Err(TreeError::Vanished("filhos sumiram".into())); }
        if let Some(error) = &nodes[*node].children_error { return Err(TreeError::Other(error.clone())); }
        Ok(nodes[*node].children.clone())
    }
    fn focus(&self, node: &usize) -> Result<bool, TreeError> {
        self.events.borrow_mut().push(format!("focus:{node}"));
        let mut nodes = self.nodes.borrow_mut();
        if let Some(error) = &nodes[*node].focus_error { return Err(TreeError::Other(error.clone())); }
        if nodes[*node].focus { nodes[*node].info.states.push("focused".into()); }
        Ok(nodes[*node].focus)
    }
    fn invoke(&self, node: &usize, index: usize) -> Result<bool, TreeError> {
        self.events.borrow_mut().push(format!("invoke:{node}:{index}"));
        Ok(true)
    }
    fn despertar(&self, node: &usize) -> Result<(), TreeError> {
        self.events.borrow_mut().push(format!("despertar:{node}"));
        let mut nodes = self.nodes.borrow_mut();
        if let Some(children) = nodes[*node].wake_children.take() { nodes[*node].children = children; }
        Ok(())
    }
    fn set_text(&self, node: &usize, text: &str) -> Result<bool, TreeError> {
        self.events.borrow_mut().push(format!("set_text:{node}:{text}"));
        *self.readback.borrow_mut() = Some(text.into());
        Ok(true)
    }
    fn anterior_ao_reinicio(&self, _: u32) -> bool { self.anterior_ao_reinicio }
    fn text(&self, node: &usize) -> Result<String, TreeError> {
        self.events.borrow_mut().push(format!("text:{node}"));
        if let Some(lido) = self.readbacks.borrow_mut().pop_front() { return Ok(lido); }
        Ok(self.readback.borrow().clone().unwrap_or_else(|| self.nodes.borrow()[*node].info.text.clone().unwrap_or_default()))
    }
}

type RecordedCall = (Vec<String>, Option<Vec<u8>>);
/// One type offered on the clipboard and its bytes.
type Copiado = (String, Vec<u8>);

#[derive(Clone)]
struct FakeCommands {
    calls: Rc<RefCell<Vec<RecordedCall>>>,
    active: Rc<RefCell<Value>>,
    monitors: Rc<RefCell<Value>>,
    clients: Rc<RefCell<Value>>,
    dispatch_output: Rc<RefCell<Vec<u8>>>,
    locked: Rc<RefCell<bool>>,
    fail_keys: Rc<RefCell<bool>>,
    fail_press: Rc<RefCell<bool>>,
    active_error: Rc<RefCell<Option<String>>>,
    fail_release: Rc<RefCell<bool>>,
    classico: Rc<RefCell<bool>>,
    cursor: Rc<RefCell<(i64, i64)>>,
    cursor_stuck: Rc<RefCell<bool>>,
    /// The user's clipboard: offered types and the bytes of each; `None` is empty.
    clipboard: Rc<RefCell<Option<Vec<Copiado>>>>,
    clipboard_quebrado: Rc<RefCell<bool>>,
}

impl Default for FakeCommands {
    fn default() -> Self {
        Self {
            calls: Rc::default(),
            active: Rc::new(RefCell::new(json!({"address":"0xa", "title":"Editor", "pid":7, "monitor":1, "at":[1542,51], "size":[800,600]}))),
            monitors: Rc::new(RefCell::new(json!([{"id":0,"name":"DP-1","focused":true,"x":0,"y":0,"width":1920,"height":1080,"scale":1.25}, {"id":1,"name":"DP-2","focused":false,"x":1536,"y":0,"width":1920,"height":1080,"scale":1}]))),
            clients: Rc::new(RefCell::new(json!([{"address":"0xa","title":"Editor","pid":7,"class":"editor","monitor":1,"at":[1542,51],"size":[800,600],"mapped":true,"hidden":false}]))),
            dispatch_output: Rc::new(RefCell::new(b"ok\n".to_vec())),
            locked: Rc::default(), fail_keys: Rc::default(), fail_press: Rc::default(), active_error: Rc::default(), fail_release: Rc::default(), classico: Rc::default(),
            cursor: Rc::default(), cursor_stuck: Rc::default(), clipboard: Rc::default(), clipboard_quebrado: Rc::default(),
        }
    }
}

impl Comandos for FakeCommands {
    fn run(&self, argv: &[&str], stdin: Option<&[u8]>) -> Result<Vec<u8>, String> {
        self.calls.borrow_mut().push((argv.iter().map(|s| s.to_string()).collect(), stdin.map(Vec::from)));
        if let ["hyprctl", "dispatch", comando] = argv && !*self.cursor_stuck.borrow() {
            let numeros: Vec<i64> = comando.split(|c: char| !c.is_ascii_digit() && c != '-').filter_map(|n| n.parse().ok()).collect();
            if (comando.contains("cursor.move") || comando.starts_with("movecursor")) && numeros.len() == 2 && !(*self.classico.borrow() && comando.starts_with("hl.")) {
                *self.cursor.borrow_mut() = (numeros[0], numeros[1]);
            }
        }
        match argv {
            ["hyprctl", "-j", "cursorpos"] => { let (x, y) = *self.cursor.borrow(); Ok(serde_json::to_vec(&json!({"x": x, "y": y})).unwrap()) }
            ["pgrep", "-x", "hyprlock"] => if *self.locked.borrow() { Ok(vec![]) } else { Err("pgrep falhou (1): ".into()) },
            ["hyprctl", "-j", "activewindow"] => match &*self.active_error.borrow() { Some(error) => Err(error.clone()), None => Ok(serde_json::to_vec(&*self.active.borrow()).unwrap()) },
            ["hyprctl", "-j", "monitors"] => Ok(serde_json::to_vec(&*self.monitors.borrow()).unwrap()),
            ["hyprctl", "-j", "clients"] => Ok(serde_json::to_vec(&*self.clients.borrow()).unwrap()),
            ["hyprctl", "dispatch", lua] if *self.classico.borrow() && lua.starts_with("hl.") => Ok(b"Invalid dispatcher".to_vec()),
            ["hyprctl", "dispatch", comando] => {
                // A focus dispatch brings that window to the front, as Hyprland does.
                let comando = comando.replace("\\058", ":");
                if let Some(endereco) = comando.split("address:").nth(1).map(|e| e.trim_end_matches(['"', ' ', '}', ')'])) {
                    let novo = self.clients.borrow().as_array().and_then(|cs| cs.iter().find(|c| c["address"] == endereco).cloned());
                    if let Some(c) = novo { *self.active.borrow_mut() = c; }
                }
                Ok(self.dispatch_output.borrow().clone())
            }
            ["ydotool", "key", events @ ..] if events.iter().all(|e| e.ends_with(":0")) && self.fail_release.replace(false) => Err("ydotool falhou (3): release falhou".into()),
            ["ydotool", "click", "0x80"] if self.fail_release.replace(false) => Err("ydotool falhou (3): release falhou".into()),
            ["ydotool", "key", ..] if self.fail_keys.replace(false) => Err("ydotool falhou (2): falhou".into()),
            ["ydotool", "click", "0x40"] if self.fail_press.replace(false) => Err("ydotool falhou (2): press falhou".into()),
            ["ydotool", ..] | ["wtype", "-"] | ["wtype", "-d", _, "-"] | ["wtype", "-M", "ctrl", "v", "-m", "ctrl"] | ["sh", "-c", "exec wl-copy --sensitive 2>/dev/null"] => Ok(vec![]),
            ["grim", ..] => Ok(b"PNG".to_vec()),
            ["wl-paste", "--list-types"] if *self.clipboard_quebrado.borrow() => Err("wl-paste falhou (2): protocolo".into()),
            ["wl-paste", "--list-types"] => match &*self.clipboard.borrow() {
                Some(tipos) => Ok(tipos.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n").into_bytes()),
                None => Err("wl-paste falhou (1): Nothing is copied".into()),
            },
            ["wl-paste", "-n", "-t", tipo] => Ok(self.clipboard.borrow().iter().flatten().find(|(t, _)| t == tipo).map(|(_, b)| b.clone()).unwrap_or_default()),
            ["sh", "-c", "exec wl-copy --sensitive -t \"$0\" 2>/dev/null", _] | ["wl-copy", "--clear"] => Ok(vec![]),
            _ => panic!("comando inesperado: {argv:?}"),
        }
    }
    fn exists(&self, name: &str) -> bool { name == "editor" || name == "wl-copy" || name == "wl-paste" }
}

fn desktop(elements: Vec<FakeNo>) -> (LinuxDesktop<FakeCommands, FakeTree>, FakeCommands, FakeTree) {
    let commands = FakeCommands::default();
    let mut app = node("application", "Editor");
    app.pid = Some(7); app.children = vec![1];
    let mut frame = node("frame", "Editor");
    frame.children = (2..2 + elements.len()).collect();
    let tree = FakeTree { nodes: Rc::new(RefCell::new([vec![app, frame], elements].concat())), ..Default::default() };
    (LinuxDesktop::with_backends(commands.clone(), tree.clone(), 1000), commands, tree)
}

fn action(kind: ActionType, target: Option<&str>) -> Action {
    Action { kind, target: target.map(str::to_owned), ..Default::default() }
}

#[test]
fn monitor_com_escala_e_rotacao_em_coordenada_logica() {
    assert_eq!(monitor_logico(&json!({"x":0,"y":0,"width":1920,"height":1080,"scale":1.25,"transform":0})).unwrap(), Rect(0,0,1536,864));
    assert_eq!(monitor_logico(&json!({"x":1536,"y":0,"width":1920,"height":1080,"scale":1,"transform":1})).unwrap(), Rect(1536,0,2616,1920));
}

#[test]
fn monitor_transform_odd_swaps_and_scale_1_25() {
    assert_eq!(monitor_logico(&json!({"x":-864,"y":10,"width":1920,"height":1080,"scale":1.25,"transform":3})).unwrap(), Rect(-864,10,0,1546));
    assert_eq!(monitor_logico(&json!({"x":0,"y":0,"width":5,"height":5,"scale":2})).unwrap(), Rect(0,0,2,2));
}

#[test]
fn monitor_de_referencia_e_o_da_janela_ativa() {
    let monitors = json!([{"id":0,"focused":true},{"id":1,"focused":false}]);
    assert_eq!(reference_monitor(&monitors, &json!({"address":"0x1","monitor":1})).unwrap()["id"], 1);
    assert_eq!(reference_monitor(&monitors, &json!({})).unwrap()["id"], 0);
    assert!(reference_monitor(&json!([]), &json!({})).unwrap_err().contains("nenhum monitor"));
}

#[test]
fn janelas_relativas_ao_monitor_sem_ocultas() {
    let clients = json!([{"address":"0xa","title":"Editor","pid":7,"class":"gedit","at":[1542,51],"size":[800,600],"mapped":true,"hidden":false}, {"address":"0xb","mapped":true,"hidden":true}]);
    let windows = windows_from(&clients, (1536,0)).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!((windows[0].id.as_str(), windows[0].name.as_str(), windows[0].process_id, windows[0].class_name.as_str(), windows[0].rect), ("w0xa","Editor",7,"gedit",Rect(6,51,806,651)));
}

#[test]
fn controle_soma_posicao_da_janela() {
    assert_eq!(element_rect((10,20,30,40), Rect(6,51,806,651)), Some(Rect(16,71,46,111)));
    assert_eq!(element_rect((-1,-1,-1,-1), Rect(0,0,9,9)), None);
}

#[test]
fn monta_controles_no_vocabulario_da_uia() {
    let mut campo = node("entry", "Nome");
    campo.info.states.extend(["editable".into(), "focusable".into()]); campo.info.text = Some("Ana".into());
    let mut senha = node("password text", "Senha"); senha.info.states.push("editable".into()); senha.info.text = Some("•••".into());
    let mut botao = node("push button", "Salvar"); botao.info.actions = vec!["click".into()];
    let mut caixa = node("check box", "Lembrar"); caixa.info.states.extend(["checkable".into(), "checked".into()]); caixa.info.actions = vec!["Toggle".into(), "Press".into()];
    let mut item = node("list item", "Downloads"); item.info.states.push("selectable".into()); item.info.actions.push("Toggle".into());
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![campo,senha,botao,caixa,item])), ..Default::default() };
    let (controls, nodes, cut) = walk(&tree, vec![0,1,2,3,4], Rect(100,100,600,500), 1.0, Duration::from_secs(4),800).unwrap();
    assert!(!cut); assert_eq!(nodes.iter().map(|n| n.0).collect::<Vec<_>>(), vec![0,1,2,3,4]);
    assert_eq!(controls.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec!["e0","e1","e2","e3","e4"]);
    assert_eq!((controls[0].role.as_str(), controls[0].value.as_deref(), controls[0].rect), ("Edit",Some("Ana"),Some(Rect(100,100,110,110))));
    assert_eq!(controls[0].actions, vec![ElementAction::SetValue,ElementAction::Focus]);
    assert!(controls[1].password); assert_eq!(controls[1].value, None);
    assert_eq!(controls[2].actions, vec![ElementAction::Invoke]);
    assert_eq!((controls[3].actions.clone(),controls[3].value.as_deref()), (vec![ElementAction::Toggle],Some("on")));
    assert_eq!((controls[4].actions.clone(),controls[4].value.as_deref()), (vec![ElementAction::Select],Some("not selected")));
}

#[test]
fn subarvore_oculta_fora_da_janela_e_no_que_sumiu_ficam_de_fora() {
    let mut hidden = node("panel", ""); hidden.info.states = vec!["enabled".into()]; hidden.children = vec![4];
    let mut outside = node("push button", "Rolado"); outside.info.extents = Some((0,-200,50,20));
    let mut vanished = node("push button", "Fantasma"); vanished.vanish = true;
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![hidden,outside,vanished,node("label","Pronto"),node("push button","Escondido")])), ..Default::default() };
    let (controls,_,_) = walk(&tree,vec![0,1,2,3],Rect(100,100,600,500), 1.0,Duration::from_secs(4),800).unwrap();
    assert_eq!(controls.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),vec!["Pronto"]);
}

#[test]
fn secao_web_fora_da_janela_nao_esconde_os_filhos() {
    // Chromium: a primeira section da página do Meta for Developers vem em x=2213 e contém o formulário inteiro.
    // Chromium gives nearly every web node the actions click and showContextMenu.
    let mut secao = node("section", ""); secao.info.extents = Some((2213,190,64,40)); secao.children = vec![1, 2];
    secao.info.actions = vec!["click".into(), "showContextMenu".into()];
    let mut campo = node("entry", "URL de callback"); campo.info.states.push("editable".into()); campo.info.extents = Some((50,50,300,30));
    let mut fora = node("push button", "Fora"); fora.info.extents = Some((2213,190,64,40));
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![secao, campo, fora])), ..Default::default() };
    let (controls,_,_) = walk(&tree,vec![0],Rect(100,100,600,500), 1.0,Duration::from_secs(4),800).unwrap();
    assert_eq!(controls.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),vec!["URL de callback"]);
}

#[test]
fn no_cujos_filhos_somem_continua_valendo() {
    let mut list = node("list", "Lista"); list.children_vanish = true;
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![list])), ..Default::default() };
    let (controls,_,_) = walk(&tree,vec![0],Rect(100,100,600,500), 1.0,Duration::from_secs(4),800).unwrap();
    assert_eq!(controls[0].name, "Lista");
}

#[test]
fn corte_por_limite_e_informado() {
    let tree = FakeTree { nodes: Rc::new(RefCell::new((0..5).map(|i| node("label", &i.to_string())).collect())), ..Default::default() };
    let (controls,_,cut) = walk(&tree,vec![0,1,2,3,4],Rect(100,100,600,500), 1.0,Duration::from_secs(4),3).unwrap();
    assert!(cut); assert_eq!(controls.len(),3);
    let (controls,_,cut) = walk(&tree,vec![0],Rect(100,100,600,500), 1.0,Duration::ZERO,800).unwrap();
    assert!(cut); assert!(controls.is_empty());
}

#[test]
fn corte_soma_filhos_nao_lidos_no_controle_ancestral() {
    // lista (controle) > painel (não vira controle) > 3 itens; limite 3 lê lista, painel e um item.
    let mut lista = node("list", "Resultados"); lista.children = vec![1];
    let mut painel = node("panel", ""); painel.children = vec![2, 3, 4];
    let mut quebrado = node("push button", "Quebrado"); quebrado.read_error = Some("timeout".into());
    let mut raiz = node("panel", ""); raiz.children = vec![0, 5];
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![lista, painel, node("label","a"), node("label","b"), node("label","c"), quebrado, raiz])), ..Default::default() };
    let (controls,_,cut) = walk(&tree,vec![6],Rect(100,100,600,500), 1.0,Duration::from_secs(4),5).unwrap();
    assert!(cut);
    let lista = controls.iter().find(|e| e.name == "Resultados").unwrap();
    assert_eq!(lista.unread, Some(2), "b e c ficaram na fila, abaixo da lista");
    assert!(controls.iter().all(|e| e.name == "Resultados" || e.unread.is_none()));

    // Sem corte, nó que falhou ao ler conta no ancestral (a leitura não vira cortada); o que sumiu não conta.
    let mut lista = node("list", "Resultados"); lista.children = vec![1, 2];
    let mut quebrado = node("push button", "Quebrado"); quebrado.read_error = Some("timeout".into());
    let mut sumiu = node("push button", "Sumiu"); sumiu.vanish = true;
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![lista, quebrado, sumiu])), ..Default::default() };
    let (controls,_,cut) = walk(&tree,vec![0],Rect(100,100,600,500), 1.0,Duration::from_secs(4),800).unwrap();
    assert!(!cut);
    assert_eq!(controls[0].unread, Some(1));
}

#[test]
fn esqueleto_le_ate_dois_niveis_e_conta_o_resto_no_conteiner() {
    // painel (0) > lista (1) > painel (2) > três itens: os itens ficam de fora e contam na lista.
    let mut raiz = node("panel", ""); raiz.children = vec![1];
    let mut lista = node("list", "Resultados"); lista.children = vec![2];
    let mut grupo = node("panel", ""); grupo.children = vec![3, 4, 5];
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![raiz, lista, grupo, node("label","a"), node("label","b"), node("label","c")])), ..Default::default() };
    let (controls,_,cut) = walk_ate(&tree,vec![(0,1.0)],Rect(100,100,600,500), 1.0,Duration::from_secs(4),800, Some(2)).unwrap();
    assert!(cut);
    assert_eq!(controls.iter().map(|e| (e.name.as_str(), e.unread)).collect::<Vec<_>>(), vec![("Resultados", Some(3))]);
    let (controls,_,cut) = walk_ate(&tree,vec![(0,1.0)],Rect(100,100,600,500), 1.0,Duration::from_secs(4),800, None).unwrap();
    assert!(!cut); assert_eq!(controls.len(), 4);
}

#[test]
fn regiao_e_achada_por_papel_nome_e_ordem_entre_iguais() {
    let mut raiz = node("panel", ""); raiz.children = vec![1, 2];
    let mut primeira = node("list", "Resultados"); primeira.children = vec![3];
    let mut segunda = node("list", "Resultados"); segunda.children = vec![4];
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![raiz, primeira, segunda, node("label","um"), node("label","dois")])), ..Default::default() };
    let janela = Rect(100,100,600,500);
    let segunda = RootSpec { role: "List".into(), name: "Resultados".into(), index: 1 };
    let achado = achar_regiao(&tree, vec![0], janela, 1.0, &segunda).unwrap();
    let (controls,_,_) = walk_ate(&tree, vec![achado], janela, 1.0, Duration::from_secs(4), 800, None).unwrap();
    assert_eq!(controls.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["Resultados", "dois"]);
    let terceira = RootSpec { index: 2, ..segunda };
    assert!(achar_regiao(&tree, vec![0], janela, 1.0, &terceira).is_none());
}

#[test]
fn frame_pelo_titulo_senao_o_ativo() {
    assert_eq!(choose_frame(&[("Outra".into(),vec!["showing".into()]),("Editor".into(),vec!["showing".into()])],"Editor"),Some(1));
    assert_eq!(choose_frame(&[("a".into(),vec![]),("b".into(),vec!["active".into()])],"x"),Some(1));
    assert_eq!(choose_frame(&[("a".into(),vec![]),("b".into(),vec![])],"x"),None);
    assert_eq!(choose_frame(&[("a".into(),vec![])],"x"),Some(0));
}

#[test]
fn node_name_with_invalid_utf8_does_not_panic() {
    let mut n = node("entry", ""); n.info.name = vec![b'a',0xff,b'b'];
    let e = element_from(&n.info,Rect(0,0,100,100)).unwrap();
    assert_eq!(e.name,"a�b");
}

#[test]
fn lua_string_nao_deixa_escapar_do_literal() {
    assert_eq!(lua_string("ação\n\"'\\"), "\"a\\195\\167\\195\\163o\\010\\034\\039\\092\"");
    assert_eq!(lua_string("app/dir-a ._09"),"\"app/dir-a ._09\"");
}

#[test]
fn teclas_viram_codigos_evdev() {
    assert_eq!(evdev(&["Ctrl".into(),"a".into()]).unwrap(),vec![29,30]);
    assert_eq!(evdev(&["F13".into(),"Enter".into(),"0".into()]).unwrap(),vec![183,28,11]);
    assert!(evdev(&["ç".into()]).unwrap_err().contains("desconhecida"));
    assert_eq!(evdev(&["ctrl".into(),"comma".into()]).unwrap(),vec![29,51]);
    assert_eq!(evdev(&["period".into(),"minus".into(),"equal".into(),"slash".into(),"semicolon".into()]).unwrap(),vec![52,12,13,53,39]);
    assert_eq!(evdev(&[",".into(),".".into(),"-".into(),"=".into()]).unwrap(),vec![51,52,12,13]);
    assert!(evdev(&[]).is_err()); assert!(evdev(&vec!["a".into();9]).is_err());
    assert!(evdev(&["f01".into()]).is_err()); assert!(evdev(&["f+1".into()]).is_err());
}

#[test]
fn keys_pressiona_e_solta_em_ordem_inversa() {
    let commands = FakeCommands::default(); keys(&commands,&["ctrl".into(),"shift".into(),"t".into()]).unwrap();
    assert_eq!(commands.calls.borrow()[0].0,vec!["ydotool","key","29:1","42:1","20:1","20:0","42:0","29:0"]);
    commands.calls.borrow_mut().clear(); *commands.fail_keys.borrow_mut() = true;
    assert!(keys(&commands,&["ctrl".into(),"a".into()]).is_err());
    assert_eq!(commands.calls.borrow()[1].0,vec!["ydotool","key","30:0","29:0"]);
}

#[test]
fn texto_com_alvo_desconhecido_e_programa_inexistente_falham() {
    let (mut desktop, commands, _) = desktop(vec![]);
    let observed = desktop.observe(&Scope::default()).unwrap(); commands.calls.borrow_mut().clear();
    let mut text = action(ActionType::Text,Some("e9")); text.value = Some("x".into());
    let error = desktop.act(&observed,&text).unwrap_err(); assert_eq!(error.kind,ErrorKind::ValueError); assert!(error.msg.contains("não pertence"));
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "wtype" || c.0.get(1).is_some_and(|s| s == "dispatch")));
    let observed = desktop.observe(&Scope::default()).unwrap();
    let mut launch = action(ActionType::Launch,None); launch.application = Some("programa-que-nao-existe-hcc".into());
    assert!(desktop.act(&observed,&launch).unwrap_err().msg.contains("não encontrado"));
}

#[test]
fn exec_cmd_refuses_missing_program_before_dispatch() {
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap();
    commands.calls.borrow_mut().clear();
    let mut launch = action(ActionType::Launch,None); launch.application = Some("missing".into());
    assert_eq!(desktop.act(&observed,&launch).unwrap_err().to_string(),"ValueError: programa não encontrado: missing");
    assert!(!commands.calls.borrow().iter().any(|c| c.0.get(1).is_some_and(|s| s == "dispatch")));
}

#[test]
fn dispatch_exit_0_with_error_text_is_failure() {
    let commands = FakeCommands::default(); *commands.dispatch_output.borrow_mut() = b"error: invalid dispatcher\n".to_vec();
    assert_eq!(dispatch(&commands,"x","y").unwrap_err(),"hyprctl dispatch falhou: error: invalid dispatcher");
    assert_eq!(commands.calls.borrow().iter().map(|c| c.0[2].as_str()).collect::<Vec<_>>(), ["x", "y"]);
}

#[test]
fn config_classica_do_hyprland_recebe_o_dispatcher_classico() {
    let (mut desktop, commands, _) = desktop(vec![]); *commands.classico.borrow_mut() = true;
    let observed = desktop.observe(&Scope::default()).unwrap();
    let click: Action = serde_json::from_value(json!({"type":"mouse","x":10,"y":20,"button":"left","mode":"click"})).unwrap();
    desktop.act(&observed,&click).unwrap();
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed,&action(ActionType::Activate,Some("w0xa"))).unwrap();
    let observed = desktop.observe(&Scope::default()).unwrap();
    let mut launch = action(ActionType::Launch,None); launch.application = Some("editor".into());
    desktop.act(&observed,&launch).unwrap();
    let calls = commands.calls.borrow();
    for esperado in [vec!["hyprctl","dispatch","movecursor 1546 20"], vec!["hyprctl","dispatch","focuswindow address:0xa"], vec!["hyprctl","dispatch","exec editor"]] {
        assert!(calls.iter().any(|c| c.0 == esperado), "faltou {esperado:?}");
    }
    let clique = calls.iter().position(|c| c.0 == vec!["ydotool","click","0xc0"]).unwrap();
    assert!(calls[..clique].iter().any(|c| c.0 == ["hyprctl","dispatch","movecursor 1546 20"]));
}

#[test]
fn erro_do_lua_que_nao_e_dispatcher_invalido_nao_repete_no_classico() {
    let commands = FakeCommands::default(); *commands.dispatch_output.borrow_mut() = b"error: no such window\n".to_vec();
    assert_eq!(dispatch(&commands,"x","exec app").unwrap_err(),"hyprctl dispatch falhou: error: no such window");
    assert_eq!(commands.calls.borrow().len(), 1);
}

#[test]
fn botao_visivel_recebe_clique_real_e_item_de_lista_a_acao() {
    let mut button = node("push button","Configurações"); button.info.actions = vec!["click".into()]; button.info.extents = Some((1872,7,28,28));
    let mut item = node("list item","Downloads"); item.info.actions = vec!["open".into()]; item.info.extents = Some((5,43,170,60));
    let (mut desktop, commands, tree) = desktop(vec![button,item]);
    commands.active.borrow_mut()["size"] = json!([1908,958]); commands.clients.borrow_mut()[0]["size"] = json!([1908,958]);
    let observed = desktop.observe(&Scope::default()).unwrap(); commands.calls.borrow_mut().clear();
    desktop.act(&observed,&action(ActionType::Invoke,Some("e0"))).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 3428, y = 72 })"]));
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["ydotool","click","0xc0"]));
    let observed = desktop.observe(&Scope::default()).unwrap(); commands.calls.borrow_mut().clear();
    desktop.act(&observed,&action(ActionType::Invoke,Some("e1"))).unwrap();
    assert_eq!(*tree.events.borrow(),vec!["invoke:3:0"]);
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool"));
}

#[test]
fn real_click_uses_current_window_position() {
    let mut button = node("push button","Salvar"); button.info.actions = vec!["click".into()];
    let (mut desktop, commands, _) = desktop(vec![button]); let observed = desktop.observe(&Scope::default()).unwrap();
    commands.active.borrow_mut()["at"] = json!([1600,100]); commands.calls.borrow_mut().clear();
    desktop.act(&observed,&action(ActionType::Invoke,Some("e0"))).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 1605, y = 105 })"]));
}

#[test]
fn mouse_soma_origem_do_monitor_e_rolagem_desce_com_delta_positivo() {
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap(); commands.calls.borrow_mut().clear();
    let mouse: Action = serde_json::from_value(json!({"type":"mouse","x":10,"y":20,"button":"left","mode":"scroll","delta":3})).unwrap();
    desktop.act(&observed,&mouse).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 1546, y = 20 })"]));
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["ydotool","mousemove","--wheel","-x","0","-y","-3"]));
    let observed = desktop.observe(&Scope::default()).unwrap();
    assert!(desktop.act(&observed,&Action { x:Some(1920), ..mouse }).unwrap_err().msg.contains("fora da tela"));
}

#[test]
fn observation_consumed_even_when_action_fails_and_focus_changes_block_input() {
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap();
    let invalid = action(ActionType::Invoke,Some("e99")); assert!(desktop.act(&observed,&invalid).is_err());
    assert_eq!(desktop.act(&observed,&invalid).unwrap_err().msg,"observação expirada; observe novamente");
    let observed = desktop.observe(&Scope::default()).unwrap(); commands.active.borrow_mut()["address"] = json!("0xb");
    let error = desktop.act(&observed,&invalid).unwrap_err(); assert_eq!(error.msg,"o foco mudou; observe novamente antes de agir");
}

#[test]
fn desktop_empty_and_locked_screen() {
    let (mut desktop, commands, _) = desktop(vec![]); *commands.active.borrow_mut() = json!({}); *commands.clients.borrow_mut() = json!([]);
    let observed = desktop.observe(&Scope::default()).unwrap(); assert_eq!(observed.foreground,"desktop"); assert_eq!(observed.windows[0].name,"Área de trabalho");
    assert_eq!(observed.screen.width,1536); *commands.locked.borrow_mut() = true;
    assert_eq!(desktop.observe(&Scope::default()).unwrap_err().msg,"tela bloqueada");
}

#[test]
fn screenshot_uses_reference_monitor_and_caps_width() {
    let (mut desktop, commands, _) = desktop(vec![]); assert_eq!(desktop.screenshot_png(None).unwrap(),b"PNG");
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["grim","-o","DP-2","-s","0.6666666666666666","-"]));
    commands.monitors.borrow_mut()[1].as_object_mut().unwrap().remove("name");
    assert!(desktop.screenshot_png(None).is_err());
}

#[test]
fn set_value_confirms_readback_and_text_uses_stdin() {
    let mut field = node("entry","Nome"); field.info.states.push("editable".into()); field.info.text = Some("old".into());
    let (mut desktop, commands, tree) = desktop(vec![field]); *tree.readback.borrow_mut() = Some(" ação\r\n".into());
    let observed = desktop.observe(&Scope::default()).unwrap();
    let set = Action { value:Some("ação\n".into()), ..action(ActionType::SetValue,Some("e0")) };
    assert_eq!(desktop.act(&observed,&set).unwrap(), Delivery::DeliveredVerified);
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["wtype","-"] && c.1.as_deref() == Some("ação\n".as_bytes())));
    let observed = desktop.observe(&Scope::default()).unwrap(); *tree.readback.borrow_mut() = Some("errado".into());
    assert!(desktop.act(&observed,&set).unwrap_err().msg.contains("valor digitado não confirmado"));
}

#[test]
fn set_value_without_text_requires_confirmed_focus() {
    let mut field = node("entry","Nome"); field.focus = false; field.info.states.push("editable".into());
    let (mut desktop, commands, _) = desktop(vec![field]); let observed = desktop.observe(&Scope::default()).unwrap();
    let set = Action { value:Some("ação".into()), ..action(ActionType::SetValue,Some("e0")) };
    assert_eq!(desktop.act(&observed,&set).unwrap_err().msg,"campo não recebeu o foco; nada foi digitado");
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "wtype" || c.0.get(1).is_some_and(|s| s == "key")));
}

#[test]
fn password_values_are_never_returned_or_read_back() {
    let mut field = node("password text","Senha"); field.info.states.push("editable".into()); field.info.text = Some("secret".into());
    let (mut desktop, _, tree) = desktop(vec![field]); let observed = desktop.observe(&Scope::default()).unwrap();
    assert!(observed.elements[0].password); assert_eq!(observed.elements[0].value,None);
    let set = Action { value:Some("secret".into()), ..action(ActionType::SetValue,Some("e0")) };
    assert_eq!(desktop.act(&observed,&set).unwrap(), Delivery::DeliveredUnverified, "senha não é relida");
    assert!(!tree.events.borrow().iter().any(|e| e.starts_with("text:")));
}

#[test]
fn failed_drag_still_releases_button() {
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap();
    let drag: Action = serde_json::from_value(json!({"type":"mouse","x":1,"y":2,"x2":-1,"y2":2,"button":"left","mode":"drag"})).unwrap();
    assert!(desktop.act(&observed,&drag).is_err());
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["ydotool","click","0x80"]));
}

#[test]
fn traversal_keeps_children_after_the_fortieth() {
    let mut root = node("panel", ""); root.children = (1..=45).collect();
    let tree = FakeTree { nodes: Rc::new(RefCell::new([vec![root], (1..=45).map(|n| node("label", &n.to_string())).collect()].concat())), ..Default::default() };
    let (controls,_,cut) = walk(&tree, vec![0], Rect(0,0,100,100), 1.0, Duration::from_secs(4),800).unwrap();
    assert_eq!(controls.len(),45); assert_eq!(controls[44].name,"45"); assert!(!cut);
}

#[test]
fn observation_uses_own_pid_and_includes_visible_popups() {
    let (mut desktop, _, tree) = desktop(vec![node("label","Editor content")]);
    let mut popup = node("menu", "Menu"); popup.children = vec![4];
    tree.nodes.borrow_mut()[0].children.push(3);
    tree.nodes.borrow_mut().extend([popup,node("menu item","Abrir")]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    assert_eq!(observed.elements.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),vec!["Editor content","Abrir"]);
    tree.nodes.borrow_mut()[0].pid = Some(8);
    assert!(desktop.observe(&Scope::default()).unwrap().elements.is_empty());
}

#[test]
fn check_on_a_box_already_checked_touches_nothing() {
    let mut caixa = node("check box", "Lembrar"); caixa.info.states.extend(["checkable".into(), "checked".into()]); caixa.info.actions = vec!["Toggle".into()];
    let (mut desktop, commands, tree) = desktop(vec![caixa]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    commands.calls.borrow_mut().clear();
    assert_eq!(desktop.act(&observed, &action(ActionType::Check, Some("e0"))).unwrap(), Delivery::DeliveredVerified);
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool"));
    assert!(!tree.events.borrow().iter().any(|e| e.starts_with("invoke")));

    let observed = desktop.observe(&Scope::default()).unwrap();
    commands.calls.borrow_mut().clear();
    assert_eq!(desktop.act(&observed, &action(ActionType::Uncheck, Some("e0"))).unwrap(), Delivery::DeliveredUnverified, "a caixa do fake não muda");
    assert!(commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool"), "desmarcar alterna pelo caminho de hoje");
}

#[test]
fn changed_control_is_not_clicked() {
    let (mut desktop, commands, tree) = desktop(vec![node("push button","Salvar")]);
    let observed = desktop.observe(&Scope::default()).unwrap(); tree.nodes.borrow_mut()[2].info.name = b"Apagar".to_vec();
    commands.calls.borrow_mut().clear();
    let erro = desktop.act(&observed,&action(ActionType::Invoke,Some("e0"))).unwrap_err();
    assert_eq!((erro.msg.as_str(), erro.delivery), ("controle mudou; observe novamente", Delivery::NotDelivered));
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool"));
}

#[test]
fn missing_action_is_failure_not_success() {
    let mut button = node("push button", "Salvar"); button.info.extents = None;
    let (mut desktop, _, _) = desktop(vec![button]); let observed = desktop.observe(&Scope::default()).unwrap();
    let error = desktop.act(&observed,&action(ActionType::Invoke,Some("e0"))).unwrap_err();
    assert!(error.msg.starts_with("controle sem ação click:"));
}

#[test]
fn text_length_uses_characters_and_invalid_keys_never_press() {
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed,&Action { value:Some("ç".repeat(20000)), ..action(ActionType::Text,None) }).unwrap();
    let observed = desktop.observe(&Scope::default()).unwrap(); commands.calls.borrow_mut().clear();
    assert_eq!(desktop.act(&observed,&Action { value:Some("ç".repeat(20001)), ..action(ActionType::Text,None) }).unwrap_err().msg,"texto inválido");
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "wtype"));
    assert!(keys(&commands,&["ctrl".into(),"unknown".into()]).is_err());
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool"));
}

#[test]
fn focus_fallback_uses_current_geometry_for_text_and_set_value() {
    for kind in [ActionType::Text, ActionType::SetValue] {
        let mut field = node("entry", "Nome"); field.focus = false;
        field.info.states.push("editable".into()); field.info.text = Some("old".into());
        field.info.extents = Some((10,20,30,40));
        let (mut desktop, commands, tree) = desktop(vec![field]);
        let observed = desktop.observe(&Scope::default()).unwrap();
        commands.active.borrow_mut()["at"] = json!([1600,100]);
        tree.nodes.borrow_mut()[2].info.extents = Some((30,40,20,20));
        *tree.readback.borrow_mut() = Some("new".into());
        commands.calls.borrow_mut().clear();
        desktop.act(&observed, &Action { value:Some("new".into()), ..action(kind,Some("e0")) }).unwrap();
        assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 1640, y = 150 })"]), "{kind}: stale focus coordinates");
        assert!(!commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 1567, y = 91 })"]));
    }
}

#[test]
fn failed_drag_press_still_releases_and_preserves_original_error() {
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap();
    *commands.fail_press.borrow_mut() = true; commands.calls.borrow_mut().clear();
    let drag: Action = serde_json::from_value(json!({"type":"mouse","x":1,"y":2,"x2":3,"y2":4,"button":"left","mode":"drag"})).unwrap();
    let error = desktop.act(&observed,&drag).unwrap_err();
    assert_eq!(error.to_string(),"RuntimeError: ydotool falhou (2): press falhou");
    assert_eq!(commands.calls.borrow().last().unwrap().0, vec!["ydotool","click","0x80"]);
}

#[test]
fn stderr_timeout_words_do_not_change_runtime_error_kind() {
    let (mut desktop, commands, _) = desktop(vec![]);
    *commands.active_error.borrow_mut() = Some("hyprctl falhou (1): excedeu 15 segundos".into());
    assert_eq!(desktop.observe(&Scope::default()).unwrap_err().kind,ErrorKind::RuntimeError);
    *commands.active_error.borrow_mut() = Some("hyprctl falhou (1): AT-SPI excedeu 4 segundos".into());
    assert_eq!(desktop.observe(&Scope::default()).unwrap_err().kind,ErrorKind::RuntimeError);
    *commands.active_error.borrow_mut() = Some("hyprctl excedeu 15 segundos".into());
    assert_eq!(desktop.observe(&Scope::default()).unwrap_err().kind,ErrorKind::RuntimeError);
    *commands.active_error.borrow_mut() = Some("AT-SPI excedeu 4 segundos".into());
    assert_eq!(desktop.observe(&Scope::default()).unwrap_err().kind,ErrorKind::RuntimeError);
}

fn captured_stderr(test: &str) -> Option<String> {
    if std::env::var("HCC_LINUX_STDERR_CAPTURE").as_deref() == Ok(test) { return None; }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"]).env("HCC_LINUX_STDERR_CAPTURE", test).output().unwrap();
    assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    Some(String::from_utf8_lossy(&output.stderr).into_owned())
}

#[test]
fn role_enum_matches_libatspi_and_preserves_extended_names() {
    assert_eq!(nome_papel(atspi::Role::Frame,Some("window".into())),"frame");
    assert_eq!(nome_papel(atspi::Role::Entry,Some("text box".into())),"entry");
    assert_eq!(nome_papel(atspi::Role::PasswordText,None),"password text");
    assert_eq!(nome_papel(atspi::Role::Button,None),"button");
    assert_eq!(nome_papel(atspi::Role::PageTabList,Some("tab list".into())),"page tab list");
    assert_eq!(nome_papel(atspi::Role::Extended,Some("Custom Role".into())),"Custom Role");
}

#[test]
fn walk_skips_node_with_any_dbus_error() {
    if let Some(stderr) = captured_stderr("walk_skips_node_with_any_dbus_error") {
        assert!(stderr.contains("hcc-agente-linux: ignorado walk.read: org.freedesktop.DBus.Error.Failed: x"));
        assert!(stderr.contains("hcc-agente-linux: ignorado walk.read: AT-SPI excedeu 4 segundos"));
        assert!(stderr.contains("hcc-agente-linux: ignorado walk.children: filhos indisponíveis"));
        assert!(stderr.contains("hcc-agente-linux: ignorado walk.read: erro\\nmultilinha"));
        return;
    }
    for error in ["org.freedesktop.DBus.Error.Failed: x","org.freedesktop.DBus.Error.AccessDenied: x","AT-SPI excedeu 4 segundos","erro\nmultilinha"] {
        let mut failed = node("label","Indisponível"); failed.read_error = Some(error.into());
        let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![failed,node("label","Pronto")])), ..Default::default() };
        let (elements, _, cut) = walk(&tree,vec![0,1],Rect(0,0,100,100), 1.0,Duration::from_secs(4),800).unwrap();
        assert_eq!(elements.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),vec!["Pronto"]); assert!(!cut);
    }
    let mut list = node("list","Lista"); list.children_error = Some("filhos indisponíveis".into());
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![list])), ..Default::default() };
    let (elements, _, _) = walk(&tree,vec![0],Rect(0,0,100,100), 1.0,Duration::from_secs(4),800).unwrap();
    assert_eq!(elements[0].name,"Lista");
}

#[test]
fn focus_error_falls_back_to_click() {
    if let Some(stderr) = captured_stderr("focus_error_falls_back_to_click") {
        assert!(stderr.contains("hcc-agente-linux: ignorado focus_field.focus: foco indisponível"));
        assert!(!stderr.contains("private-typed-value"));
        return;
    }
    for kind in [ActionType::Text,ActionType::SetValue] {
        let mut field = node("entry","Nome"); field.focus_error = Some("foco indisponível".into());
        field.info.text = Some("old".into()); field.info.states.push("editable".into());
        let (mut desktop, commands, tree) = desktop(vec![field]); let observed = desktop.observe(&Scope::default()).unwrap();
        *tree.readback.borrow_mut() = Some("private-typed-value".into());
        desktop.act(&observed,&Action { value:Some("private-typed-value".into()), ..action(kind,Some("e0")) }).unwrap();
        assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 1547, y = 56 })"]));
        assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["ydotool","click","0xc0"]));
    }
}

#[test]
fn pid_error_skips_app_and_reports_it() {
    if let Some(stderr) = captured_stderr("pid_error_skips_app_and_reports_it") {
        assert!(stderr.contains("hcc-agente-linux: ignorado roots.pid: pid indisponível")); return;
    }
    let (mut desktop, _, tree) = desktop(vec![node("label","Pronto")]);
    tree.nodes.borrow_mut()[0].pid_error = Some("pid indisponível".into());
    assert!(desktop.observe(&Scope::default()).unwrap().elements.is_empty());
}

#[test]
fn double_release_failure_preserves_original_and_reports_secondary() {
    if let Some(stderr) = captured_stderr("double_release_failure_preserves_original_and_reports_secondary") {
        assert!(stderr.contains("hcc-agente-linux: ignorado keys.release: ydotool falhou (3): release falhou"));
        assert!(stderr.contains("hcc-agente-linux: ignorado mouse.release: RuntimeError: ydotool falhou (3): release falhou")); return;
    }
    let commands = FakeCommands::default(); *commands.fail_keys.borrow_mut() = true; *commands.fail_release.borrow_mut() = true;
    assert_eq!(keys(&commands,&["ctrl".into(),"a".into()]).unwrap_err(),"ydotool falhou (2): falhou");
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap();
    *commands.fail_press.borrow_mut() = true; *commands.fail_release.borrow_mut() = true;
    let drag: Action = serde_json::from_value(json!({"type":"mouse","x":1,"y":2,"x2":3,"y2":4,"button":"left","mode":"drag"})).unwrap();
    assert_eq!(desktop.act(&observed,&drag).unwrap_err().to_string(),"RuntimeError: ydotool falhou (2): press falhou");
}

#[test]
fn password_without_confirmed_focus_does_not_type() {
    let mut field = node("password text","Senha"); field.focus = false;
    field.info.text = Some("secret".into()); field.info.states.push("editable".into());
    let (mut desktop, commands, _) = desktop(vec![field]); let observed = desktop.observe(&Scope::default()).unwrap();
    let set = Action { value:Some("secret".into()), ..action(ActionType::SetValue,Some("e0")) };
    assert_eq!(desktop.act(&observed,&set).unwrap_err().msg,"campo não recebeu o foco; nada foi digitado");
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "wtype"));
}

fn with_xdg_apps(test: &str, populate: impl FnOnce(&std::path::Path)) -> bool {
    if std::env::var("HCC_APPS_TEST").as_deref() == Ok(test) { return false; }
    let pasta = tempfile::tempdir().unwrap();
    let root = pasta.path();
    for dir in ["user", "system", "extra"] { std::fs::create_dir_all(root.join(dir).join("applications")).unwrap(); }
    populate(root);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"]).env("HCC_APPS_TEST", test)
        .env("XDG_DATA_HOME", root.join("user"))
        .env("XDG_DATA_DIRS", std::env::join_paths([root.join("system"), root.join("extra")]).unwrap())
        .output().unwrap();
    pasta.close().unwrap();
    assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"), "child test did not run: {}", String::from_utf8_lossy(&output.stdout));
    true
}

#[test]
fn installed_apps_from_xdg_are_cached_and_filtered() {
    if with_xdg_apps("installed_apps_from_xdg_are_cached_and_filtered", |root| {
        for (file, text) in [
            ("user/applications/editor.desktop", "[Desktop Entry]\nName=Editor de Texto\nExec=gnome-text-editor %U\n[Desktop Action Other]\nName=Other\nExec=other\n"),
            ("system/applications/files.desktop", "[Desktop Entry]\nName=Arquivos\nExec=\"/opt/My App/files\" %f\n"),
            ("extra/applications/duplicate.desktop", "[Desktop Entry]\nName=Editor de Texto\nExec=gnome-text-editor %U\n"),
            ("user/applications/nodisplay.desktop", "[Desktop Entry]\nName=Invisible\nExec=invisible\nNoDisplay=true\n"),
            ("system/applications/hidden.desktop", "[Desktop Entry]\nName=Hidden\nExec=hidden\nHidden=true\n"),
            ("user/applications/empty.desktop", "[Desktop Entry]\nName=Empty\nExec=%U\n"),
            ("user/applications/not-desktop.txt", "[Desktop Entry]\nName=Not Desktop\nExec=not-desktop\n"),
        ] { std::fs::write(root.join(file), text).unwrap(); }
    }) { return; }
    let (mut desktop, commands, _) = desktop(vec![]);
    let expected = json!([r#"Arquivos => "/opt/My App/files""#, "Editor de Texto => gnome-text-editor"]);
    assert_eq!(serde_json::to_value(desktop.observe(&Scope::default()).unwrap()).unwrap()["apps"], expected);
    let home = std::env::var_os("XDG_DATA_HOME").unwrap();
    std::fs::write(std::path::PathBuf::from(home).join("applications/editor.desktop"), "[Desktop Entry]\nName=Changed\nExec=changed\n").unwrap();
    assert_eq!(serde_json::to_value(desktop.observe(&Scope::default()).unwrap()).unwrap()["apps"], expected);
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] != "pgrep" && c.0 != ["hyprctl", "-j", "activewindow"] && c.0 != ["hyprctl", "-j", "monitors"] && c.0 != ["hyprctl", "-j", "clients"]));
}

#[test]
fn installed_exec_preserves_arguments_and_quotes() {
    if with_xdg_apps("installed_exec_preserves_arguments_and_quotes", |root| {
        for (i, (name, exec)) in [
            ("A Flatpak", "flatpak run org.x.App %U"),
            ("B Env", "env VAR=x app %f"),
            ("C Quote", r#""/opt/My App/files" %f"#),
            ("Conversor => PDF", "app %F %u %U %i %c %k %d %D %n %N %v %m"),
            ("D Escape", r#"app "a \\"b\\"""#),
            ("E Percent", "app 100%%"),
            ("F Arrowarg", r#"app "left => right""#),
            ("Z Invalid", "VAR=x app"),
            ("Z Unbalanced", "app \"unfinished"),
        ].into_iter().enumerate() {
            std::fs::write(root.join(format!("user/applications/{i}.desktop")), format!("[Desktop Entry]\nName={name}\nExec={exec}\n")).unwrap();
        }
    }) { return; }
    let (mut desktop, _, _) = desktop(vec![]);
    assert_eq!(serde_json::to_value(desktop.observe(&Scope::default()).unwrap()).unwrap()["apps"], json!([
        "A Flatpak => flatpak run org.x.App",
        "B Env => env VAR=x app",
        r#"C Quote => "/opt/My App/files""#,
        "Conversor -> PDF => app",
        r#"D Escape => app "a \"b\"""#,
        "E Percent => app 100%",
        r#"F Arrowarg => app "left => right""#,
    ]));
}

#[test]
#[should_panic(expected = "child test did not run")]
fn xdg_fixture_refuses_missing_child_test() {
    with_xdg_apps("missing_child_test_fixture", |_| {});
}

#[test]
fn user_hidden_desktop_entry_overrides_system() {
    if with_xdg_apps("user_hidden_desktop_entry_overrides_system", |root| {
        std::fs::write(root.join("user/applications/editor.desktop"), "[Desktop Entry]\nHidden=true\n").unwrap();
        std::fs::write(root.join("system/applications/editor.desktop"), "[Desktop Entry]\nName=Removed Editor\nExec=removed-editor\n").unwrap();
        std::fs::write(root.join("user/applications/files.desktop"), "[Desktop Entry]\nName=Files\nExec=user-files\n").unwrap();
        std::fs::write(root.join("system/applications/files.desktop"), "[Desktop Entry]\nName=System Files\nExec=system-files\n").unwrap();
    }) { return; }
    let (mut desktop, _, _) = desktop(vec![]);
    assert_eq!(serde_json::to_value(desktop.observe(&Scope::default()).unwrap()).unwrap()["apps"], json!(["Files => user-files"]));
}

#[test]
fn installed_apps_are_sorted_deduplicated_and_capped() {
    if with_xdg_apps("installed_apps_are_sorted_deduplicated_and_capped", |root| {
        for i in (0..155).rev() {
            std::fs::write(root.join(format!("user/applications/{i}.desktop")), format!("[Desktop Entry]\nName=App {i:03}\nExec=app{i:03} %f\n")).unwrap();
        }
        std::fs::write(root.join("system/applications/duplicate.desktop"), "[Desktop Entry]\nName=App 000\nExec=app000\n").unwrap();
    }) { return; }
    let (mut desktop, _, _) = desktop(vec![]);
    let wire = serde_json::to_value(desktop.observe(&Scope::default()).unwrap()).unwrap();
    let apps = wire["apps"].as_array().expect("installed apps missing");
    assert_eq!(apps.len(), 150);
    assert_eq!(apps[0], "App 000 => app000");
    assert_eq!(apps[149], "App 149 => app149");
    assert!(apps.windows(2).all(|pair| pair[0].as_str().unwrap() < pair[1].as_str().unwrap()));
}

#[test]
#[ignore = "desktop real"]
fn observe_real_desktop() {
    let mut desktop = LinuxDesktop::new().unwrap(); let observed = desktop.observe(&Scope::default()).unwrap();
    assert!(observed.screen.width > 0 && observed.screen.height > 0);
    assert!(observed.windows.iter().any(|w| w.id == observed.foreground));
    println!("{observed:?}");
}


// Slack/Discord (Electron) opened normally expose only frame -> null until an AT asks for attributes.
#[test]
fn frame_sem_filhos_desperta_a_acessibilidade_do_app() {
    let mut botao = node("push button", "Enviar"); botao.info.actions = vec!["click".into()];
    let (mut desk, _, tree) = desktop(vec![botao]);
    {
        let mut nodes = tree.nodes.borrow_mut();
        nodes[1].wake_children = Some(std::mem::take(&mut nodes[1].children));
    }
    let obs = desk.observe(&Scope::default()).unwrap();
    assert_eq!(obs.elements.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["Enviar"]);
    assert_eq!(tree.events.borrow().iter().filter(|e| e.starts_with("despertar")).count(), 1);
}

#[test]
fn frame_com_filhos_nao_e_despertado() {
    let (mut desk, _, tree) = desktop(vec![node("push button", "Enviar")]);
    desk.observe(&Scope::default()).unwrap();
    assert!(!tree.events.borrow().iter().any(|e| e.starts_with("despertar")));
}

// A long feed spent the 800-node budget below off-screen posts and cut the author links.
#[test]
fn subarvore_fora_da_janela_nao_e_percorrida() {
    let mut fora = node("section", "Post rolado"); fora.info.extents = Some((0, -900, 500, 200)); fora.children = vec![1];
    let mut link = node("link", "Autor"); link.info.actions = vec!["jump".into()];
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![fora, link])), ..Default::default() };
    let (controls, _, _) = walk(&tree, vec![0], Rect(100,100,600,500), 1.0, Duration::from_secs(4), 800).unwrap();
    assert!(controls.is_empty(), "{:?}", controls.iter().map(|e| &e.name).collect::<Vec<_>>());
}

// Chromium sections answer the Text interface with "" or U+FFFC: an empty Group carries nothing for Jev.
#[test]
fn grupo_sem_texto_nao_vira_controle() {
    for vazio in ["", "\u{fffc}", " \u{fffc} "] {
        let mut secao = node("section", ""); secao.info.text = Some(vazio.into());
        assert!(element_from(&secao.info, Rect(0,0,100,100)).is_none(), "{vazio:?}");
    }
    let mut msg = node("section", ""); msg.info.text = Some("Mensagem".into());
    assert_eq!(element_from(&msg.info, Rect(0,0,100,100)).unwrap().value.as_deref(), Some("Mensagem"));
}

// A page longer than the window: the document is scrolled by the wheel over its visible center.
#[test]
fn documento_rola_pela_roda_no_centro_visivel() {
    let mut pagina = node("document web", "Webhooks"); pagina.info.extents = Some((0, 0, 800, 2000));
    let (mut desktop, commands, _) = desktop(vec![pagina]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    assert!(observed.elements[0].actions.contains(&ElementAction::Scroll), "{:?}", observed.elements[0].actions);
    commands.calls.borrow_mut().clear();
    let rolar: Action = serde_json::from_value(json!({"type":"scroll","target":"e0","direction":"down","amount":"small"})).unwrap();
    desktop.act(&observed, &rolar).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 1942, y = 351 })"]), "{:?}", commands.calls.borrow());
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["ydotool","mousemove","--wheel","-x","0","-y","-3"]));
}

// Slack (Electron, Wayland) on eDP-1 at scale 1.25: frame 1524x742 logical, its web document 1905x890 physical.
#[test]
fn documento_web_em_pixel_fisico_volta_para_logico() {
    let mut painel = node("panel", ""); painel.info.extents = Some((0, 0, 1524, 742)); painel.children = vec![1];
    let mut doc = node("document web", "Junior (MD) - Acme"); doc.info.extents = Some((0, 37, 1905, 890)); doc.children = vec![2, 3];
    let mut filtro = node("entry", "Nome do canal ou do usuário"); filtro.info.states.push("editable".into()); filtro.info.extents = Some((124, 157, 387, 20));
    let mut caixa = node("entry", "Enviar mensagem para o canal Junior"); caixa.info.states.push("editable".into()); caixa.info.extents = Some((575, 792, 1298, 48));
    let tree = FakeTree { nodes: Rc::new(RefCell::new(vec![painel, doc, filtro, caixa])), ..Default::default() };
    let janela = Rect(6, 51, 1530, 793);
    let (controls, nodes, _) = walk(&tree, vec![0], janela, 1.25, Duration::from_secs(4), 800).unwrap();
    let rect = |nome: &str| controls.iter().find(|e| e.name == nome).and_then(|e| e.rect);
    assert_eq!(rect("Junior (MD) - Acme"), Some(Rect(6, 81, 1530, 793)));
    assert_eq!(rect("Nome do canal ou do usuário"), Some(Rect(105, 177, 415, 193)));
    assert_eq!(rect("Enviar mensagem para o canal Junior"), Some(Rect(466, 685, 1504, 723)), "inside the window, not below it");
    assert!(nodes.iter().all(|(_, f)| (*f - 0.8).abs() < 1e-9));
    // A Chrome window on a scale-1 monitor is left alone.
    let (controls, _, _) = walk(&tree, vec![0], janela, 1.0, Duration::from_secs(4), 800).unwrap();
    assert_eq!(controls.iter().find(|e| e.name == "Nome do canal ou do usuário").and_then(|e| e.rect), Some(Rect(130, 208, 517, 228)));
}

// /tmp/hcu-HQzzwj: Chrome lost "l." of "jeffer1315@gmail.com" typed at full speed.
#[test]
fn set_value_retypes_slowly_once_when_the_field_lost_characters() {
    let mut field = node("entry","Email"); field.info.states.push("editable".into()); field.info.text = Some(String::new());
    let (mut desktop, commands, tree) = desktop(vec![field]);
    tree.readbacks.borrow_mut().extend(["a@gmaicom".to_owned(), "a@gmail.com".to_owned()]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    let set = Action { value:Some("a@gmail.com".into()), ..action(ActionType::SetValue,Some("e0")) };
    desktop.act(&observed,&set).unwrap();
    let wtypes: Vec<Vec<String>> = commands.calls.borrow().iter().filter(|c| c.0[0] == "wtype").map(|c| c.0.clone()).collect();
    assert_eq!(wtypes, vec![vec!["wtype","-"], vec!["wtype","-d","30","-"]]);
}

// A cursor that did not reach the point would click whatever is under it (a mode switch, a delete button).
#[test]
fn click_fails_when_the_cursor_did_not_reach_the_point() {
    let (mut desktop, commands, _) = desktop(vec![]); let observed = desktop.observe(&Scope::default()).unwrap();
    *commands.cursor_stuck.borrow_mut() = true; commands.calls.borrow_mut().clear();
    let click: Action = serde_json::from_value(json!({"type":"mouse","x":10,"y":20,"button":"left","mode":"click"})).unwrap();
    let error = desktop.act(&observed, &click).unwrap_err();
    assert!(error.msg.contains("cursor não chegou em (1546,20)"), "{}", error.msg);
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool"));
}

// A modal over the page: the wheel over the page's center would scroll the page behind it.
#[test]
fn scrolling_the_page_under_an_open_dialog_scrolls_the_dialog() {
    let mut pagina = node("document web", "Formulário"); pagina.info.extents = Some((0, 0, 800, 2000));
    let mut modal = node("dialog", "Diga-nos o motivo"); modal.info.extents = Some((200, 100, 400, 300));
    let (mut desktop, commands, _) = desktop(vec![pagina, modal]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    commands.calls.borrow_mut().clear();
    let rolar: Action = serde_json::from_value(json!({"type":"scroll","target":"e0","direction":"down","amount":"small"})).unwrap();
    desktop.act(&observed, &rolar).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["hyprctl","dispatch","hl.dsp.cursor.move({ x = 1942, y = 301 })"]), "{:?}", commands.calls.borrow());
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["ydotool","mousemove","--wheel","-x","0","-y","-3"]));
}

// wtype loses , { } > with a dead-key layout: such a value is pasted and read back exactly.
#[test]
fn paste_gives_the_user_clipboard_back_as_plain_text() {
    let valor = "POST /PAGE_ID/messages, {\"a\": 1} > 2";
    let mut field = node("entry","Descrição"); field.info.states.push("editable".into()); field.info.text = Some(String::new());
    let (mut desktop, commands, tree) = desktop(vec![field]); *tree.readback.borrow_mut() = Some(valor.into());
    *commands.clipboard.borrow_mut() = Some(vec![("text/html".into(), b"<b>antigo</b>".to_vec()), ("text/plain;charset=utf-8".into(), b"antigo".to_vec())]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed, &Action { value:Some(valor.into()), ..action(ActionType::SetValue,Some("e0")) }).unwrap();
    let calls = commands.calls.borrow();
    let pos = |f: &dyn Fn(&RecordedCall) -> bool| calls.iter().position(f).expect("chamada");
    let guarda = pos(&|c| c.0 == vec!["wl-paste","-n","-t","text/plain;charset=utf-8"]);
    let copia = pos(&|c| c.0[0] == "sh" && c.1.as_deref() == Some(valor.as_bytes()));
    let cola = pos(&|c| c.0 == vec!["wtype","-M","ctrl","v","-m","ctrl"]);
    let devolve = pos(&|c| c.0.last().is_some_and(|t| t == "text/plain;charset=utf-8") && c.0[0] == "sh" && c.1.as_deref() == Some(b"antigo".as_slice()));
    assert!(guarda < copia && copia < cola && cola < devolve, "{calls:?}");
    drop(calls);

    // Unreadable before: the pasted text does not stay behind.
    *commands.clipboard_quebrado.borrow_mut() = true;
    commands.calls.borrow_mut().clear();
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed, &Action { value:Some(valor.into()), ..action(ActionType::SetValue,Some("e0")) }).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["wl-copy","--clear"]));
    *commands.clipboard_quebrado.borrow_mut() = false;

    // Empty before: empty after.
    *commands.clipboard.borrow_mut() = None;
    commands.calls.borrow_mut().clear();
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed, &Action { value:Some(valor.into()), ..action(ActionType::SetValue,Some("e0")) }).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["wl-copy","--clear"]));
}

#[test]
fn set_value_pastes_a_value_with_symbols_and_checks_it() {
    let valor = "POST /PAGE_ID/messages, {\"a\": 1} > 2";
    let mut field = node("entry","Descrição"); field.info.states.push("editable".into()); field.info.text = Some(String::new());
    let (mut desktop, commands, tree) = desktop(vec![field]); *tree.readback.borrow_mut() = Some(valor.into());
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed, &Action { value:Some(valor.into()), ..action(ActionType::SetValue,Some("e0")) }).unwrap();
    let calls = commands.calls.borrow();
    let copia = calls.iter().position(|c| c.0[0] == "sh" && c.1.as_deref() == Some(valor.as_bytes())).expect("wl-copy");
    let cola = calls.iter().position(|c| c.0 == vec!["wtype","-M","ctrl","v","-m","ctrl"]).expect("ctrl+v");
    assert!(copia < cola);
    assert!(!calls.iter().any(|c| c.0 == vec!["wtype","-"] || c.0.get(1).is_some_and(|a| a == "-d")));
    drop(calls);
    let observed = desktop.observe(&Scope::default()).unwrap(); *tree.readback.borrow_mut() = Some("POST /PAGE_ID/messages  \"a\": 1  2".into());
    assert!(desktop.act(&observed, &Action { value:Some(valor.into()), ..action(ActionType::SetValue,Some("e0")) }).unwrap_err().msg.contains("valor digitado não confirmado"));
}

#[test]
fn set_value_pastes_a_short_value_after_both_typings_failed() {
    let mut field = node("entry","Email"); field.info.states.push("editable".into()); field.info.text = Some(String::new());
    let (mut desktop, commands, tree) = desktop(vec![field]);
    tree.readbacks.borrow_mut().extend(["a@gmaicom".to_owned(), "a@gmaicom".to_owned(), "a@gmail.com".to_owned()]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed, &Action { value:Some("a@gmail.com".into()), ..action(ActionType::SetValue,Some("e0")) }).unwrap();
    let wtypes: Vec<Vec<String>> = commands.calls.borrow().iter().filter(|c| c.0[0] == "wtype").map(|c| c.0.clone()).collect();
    assert_eq!(wtypes, vec![vec!["wtype","-"], vec!["wtype","-d","30","-"], vec!["wtype","-M","ctrl","v","-m","ctrl"]]);
}

// ctrl+a / ctrl+v aimed at a textarea went to whatever had the focus.
#[test]
fn keys_aimed_at_a_field_focus_it_first() {
    let mut field = node("entry","Descrição"); field.info.states.push("editable".into());
    let (mut desktop, commands, tree) = desktop(vec![field]);
    let observed = desktop.observe(&Scope::default()).unwrap(); commands.calls.borrow_mut().clear();
    let teclas = Action { keys:Some(vec!["ctrl".into(),"a".into()]), ..action(ActionType::Keys,Some("e0")) };
    desktop.act(&observed, &teclas).unwrap();
    assert_eq!(*tree.events.borrow(), vec!["focus:2"]);
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["ydotool","key","29:1","30:1","30:0","29:0"]));
    let observed = desktop.observe(&Scope::default()).unwrap();
    let error = desktop.act(&observed, &Action { target:Some("e9".into()), ..teclas }).unwrap_err();
    assert!(error.msg.contains("não pertence"));
}

#[test]
fn text_into_a_named_field_pastes_symbols_but_a_password_is_typed() {
    let mut field = node("entry","Descrição"); field.info.states.push("editable".into());
    let mut senha = node("password text","Senha"); senha.info.states.push("editable".into());
    let (mut desktop, commands, _) = desktop(vec![field, senha]);
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed, &Action { value:Some("a, {b}".into()), ..action(ActionType::Text,Some("e0")) }).unwrap();
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["wtype","-M","ctrl","v","-m","ctrl"]));
    commands.calls.borrow_mut().clear();
    let observed = desktop.observe(&Scope::default()).unwrap();
    desktop.act(&observed, &Action { value:Some("s3nh@,{x}".into()), ..action(ActionType::Text,Some("e1")) }).unwrap();
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "sh"));
    assert!(commands.calls.borrow().iter().any(|c| c.0 == vec!["wtype","-"]));
}

#[test]
#[ignore = "desktop real"]
fn wayland_real_identifies_a_window() {
    let ativa: Value = serde_json::from_slice(&std::process::Command::new("hyprctl").args(["-j", "activewindow"]).output().unwrap().stdout).unwrap();
    let id = hcc_agente_linux::wayland::identificador(ativa["title"].as_str().unwrap(), ativa["class"].as_str().unwrap()).unwrap();
    println!("identificador={id}");
    let png = std::process::Command::new("grim").args(["-T", &id, "-"]).output().unwrap();
    assert!(png.status.success() && png.stdout.starts_with(b"\x89PNG"), "{}", String::from_utf8_lossy(&png.stderr));
}

/// The Editor (0xa) plus the user's terminal (0xb) in front.
fn com_terminal_na_frente(desktop: &mut LinuxDesktop<FakeCommands, FakeTree>, commands: &FakeCommands) -> hcc_protocolo::Observation {
    let terminal = json!({"address":"0xb","title":"Terminal","pid":9,"class":"kitty","monitor":1,"at":[1542,51],"size":[800,600],"mapped":true,"hidden":false});
    commands.clients.borrow_mut().as_array_mut().unwrap().push(terminal.clone());
    *commands.active.borrow_mut() = terminal;
    let observed = desktop.observe(&Scope { window: Some("w0xa".into()), ..Default::default() }).unwrap();
    commands.calls.borrow_mut().clear();
    observed
}

#[test]
fn background_acts_by_accessibility_on_a_window_behind_without_touching_input() {
    let mut botao = node("push button", "Salvar"); botao.info.actions = vec!["click".into()];
    let mut campo = node("entry", "Nome"); campo.info.states.push("editable".into()); campo.info.text = Some(String::new());
    let (mut desktop, commands, tree) = desktop(vec![botao, campo]);
    let observed = com_terminal_na_frente(&mut desktop, &commands);
    assert_eq!(observed.foreground, "w0xa");
    let invocar = Action { input: Some(hcc_protocolo::InputMode::Background), ..action(ActionType::Invoke, Some("e0")) };
    desktop.act(&observed, &invocar).unwrap();
    assert!(tree.events.borrow().iter().any(|e| e.starts_with("invoke:2")), "{:?}", tree.events.borrow());
    let observed = desktop.observe(&Scope { window: Some("w0xa".into()), ..Default::default() }).unwrap();
    commands.calls.borrow_mut().clear();
    let preencher = Action { value: Some("Ana".into()), input: Some(hcc_protocolo::InputMode::Background), ..action(ActionType::SetValue, Some("e1")) };
    assert_eq!(desktop.act(&observed, &preencher).unwrap(), Delivery::DeliveredVerified);
    assert!(tree.events.borrow().iter().any(|e| e == "set_text:3:Ana"));
    let tocou: Vec<_> = commands.calls.borrow().iter().filter(|c| matches!(c.0[0].as_str(), "ydotool" | "wtype") || c.0.get(1).is_some_and(|a| a == "dispatch")).cloned().collect();
    assert!(tocou.is_empty(), "nada de mouse, tecla ou foco: {tocou:?}");
    assert_eq!(commands.active.borrow()["address"], "0xb", "o terminal continua na frente");
}

#[test]
fn background_refuses_keys_and_waits_for_an_idle_user() {
    let (mut desktop, commands, _) = desktop(vec![node("push button", "Salvar")]);
    let observed = com_terminal_na_frente(&mut desktop, &commands);
    let real = Action { keys: Some(vec!["Enter".into()]), ..action(ActionType::Keys, None) };
    let erro = desktop.act(&observed, &real).unwrap_err();
    assert_eq!(erro.delivery, Delivery::NotDelivered, "entrada real numa janela atrás cairia no terminal: {erro:?}");
    let observed = desktop.observe(&Scope { window: Some("w0xa".into()), ..Default::default() }).unwrap();
    let teclas = Action { keys: Some(vec!["Enter".into()]), input: Some(hcc_protocolo::InputMode::Background), ..action(ActionType::Keys, None) };
    let erro = desktop.act(&observed, &teclas).unwrap_err();
    assert_eq!((erro.msg.as_str(), erro.delivery), ("precisa de entrada real", Delivery::NotDelivered));
    let observed = desktop.observe(&Scope { window: Some("w0xa".into()), ..Default::default() }).unwrap();
    commands.calls.borrow_mut().clear();
    desktop.ocioso().store(false, std::sync::atomic::Ordering::Relaxed);
    let educado = Action { keys: Some(vec!["Enter".into()]), input: Some(hcc_protocolo::InputMode::Polite), ..action(ActionType::Keys, None) };
    let erro = desktop.act(&observed, &educado).unwrap_err();
    assert_eq!((erro.msg.as_str(), erro.delivery), ("usuário ativo", Delivery::NotDelivered));
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool" || c.0.get(1).is_some_and(|a| a == "dispatch")));
}

#[test]
fn polite_brings_the_app_types_and_gives_the_user_window_back() {
    let (mut desktop, commands, _) = desktop(vec![node("push button", "Salvar")]);
    let observed = com_terminal_na_frente(&mut desktop, &commands);
    let educado = Action { keys: Some(vec!["Enter".into()]), input: Some(hcc_protocolo::InputMode::Polite), ..action(ActionType::Keys, None) };
    desktop.act(&observed, &educado).unwrap();
    let chamadas: Vec<String> = commands.calls.borrow().iter().map(|c| c.0.join(" ")).collect();
    let traz = chamadas.iter().position(|c| c.contains("dispatch") && c.contains("0xa")).expect("traz o app");
    let tecla = chamadas.iter().position(|c| c.starts_with("ydotool key")).expect("tecla");
    let devolve = chamadas.iter().rposition(|c| c.contains("dispatch") && c.contains("0xb")).unwrap_or_else(|| panic!("devolve o terminal: {chamadas:#?}"));
    assert!(traz < tecla && tecla < devolve, "{chamadas:?}");
    assert_eq!(commands.active.borrow()["address"], "0xb");
}

#[test]
fn window_is_captured_by_its_toplevel_identifier() {
    let (desktop, commands, _) = desktop(vec![node("push button", "Salvar")]);
    let mut desktop = desktop.com_identificador(|titulo, classe| if (titulo, classe) == ("Editor", "editor") { Ok("abc123".into()) } else { Err("outra".into()) });
    commands.calls.borrow_mut().clear();
    assert_eq!(desktop.screenshot_png(Some("w0xa")).unwrap(), b"PNG");
    assert!(commands.calls.borrow().iter().any(|c| c.0[..3] == ["grim", "-T", "abc123"]), "{:?}", commands.calls.borrow());
}

#[test]
fn activating_the_app_from_the_user_window_gives_that_window_back() {
    let (mut desktop, commands, _) = desktop(vec![node("push button", "Salvar")]);
    let terminal = json!({"address":"0xb","title":"Terminal","pid":9,"class":"kitty","monitor":1,"at":[1542,51],"size":[800,600],"mapped":true,"hidden":false});
    commands.clients.borrow_mut().as_array_mut().unwrap().push(terminal.clone());
    *commands.active.borrow_mut() = terminal;
    let observed = desktop.observe(&Scope::default()).unwrap();
    assert_eq!(observed.foreground, "w0xb");
    commands.calls.borrow_mut().clear();
    let ativar = Action { input: Some(hcc_protocolo::InputMode::Polite), ..action(ActionType::Activate, Some("w0xa")) };
    desktop.act(&observed, &ativar).unwrap();
    let chamadas: Vec<String> = commands.calls.borrow().iter().map(|c| c.0.join(" ")).collect();
    assert!(chamadas.iter().any(|c| c.contains("dispatch") && c.contains("0xa")), "{chamadas:?}");
    assert_eq!(commands.active.borrow()["address"], "0xb", "o terminal do usuário volta: {chamadas:?}");
}

// Several agents on one session act one at a time; the turn is taken before anything is read about the user.
#[test]
fn an_act_waits_for_the_turn_held_by_another_agent() {
    let dir = tempfile::tempdir().unwrap();
    let caminho = dir.path().join("vez.lock");
    let (mut desktop, commands, _) = desktop(vec![node("push button", "Salvar")]);
    desktop.usar_vez(caminho.clone(), Duration::from_millis(50));
    let observed = com_terminal_na_frente(&mut desktop, &commands);
    let outro = hcc_protocolo::vez::Vez::pegar(&caminho, Duration::from_secs(5)).unwrap();
    desktop.ocioso().store(false, std::sync::atomic::Ordering::Relaxed);
    let educado = Action { keys: Some(vec!["Enter".into()]), input: Some(hcc_protocolo::InputMode::Polite), ..action(ActionType::Keys, None) };
    let erro = desktop.act(&observed, &educado).unwrap_err();
    assert_eq!((erro.msg.as_str(), erro.delivery), (hcc_protocolo::recusa::ENTRADA_OCUPADA, Delivery::NotDelivered));
    assert!(!commands.calls.borrow().iter().any(|c| c.0[0] == "ydotool" || c.0.get(1).is_some_and(|a| a == "dispatch")));
    drop(outro);
    desktop.ocioso().store(true, std::sync::atomic::Ordering::Relaxed);
    let observed = desktop.observe(&Scope { window: Some("w0xa".into()), ..Default::default() }).unwrap();
    desktop.act(&observed, &educado).unwrap();
    assert!(hcc_protocolo::vez::Vez::pegar(&caminho, Duration::from_millis(50)).is_ok(), "sem menu aberto, a vez é solta");
}

/// Two launchers on the same path: the second takes the socket and ends; the first still listens, out of reach.
#[test]
fn dead_accessibility_socket_is_told_from_a_live_one() {
    use hcc_agente_linux::acessibilidade::sem_dono;
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let caminho = dir.path().join("bus_1");
    let endereco = format!("unix:path={}", caminho.display());
    assert!(sem_dono(&endereco).is_some(), "socket apagado");
    let _do_usuario = UnixListener::bind(&caminho).unwrap();
    assert_eq!(sem_dono(&endereco), None);
    std::fs::remove_file(&caminho).unwrap();
    let da_prova = UnixListener::bind(&caminho).unwrap();
    assert_eq!(sem_dono(&endereco), None);
    drop(da_prova);
    assert!(sem_dono(&endereco).is_some(), "socket órfão");
    // dbus-daemon announces the guid after the path.
    assert!(sem_dono(&format!("{endereco},guid=7c38a2eb6f72099688d41bd26b321079")).is_some());
    assert_eq!(sem_dono("tcp:host=127.0.0.1,port=1"), None, "só socket unix é refeito");
}

#[test]
fn process_start_is_read_past_a_name_with_spaces_and_parentheses() {
    let campos: Vec<String> = (3..=52).map(|n| n.to_string()).collect();
    let stat = format!("41 (a (b) c) {}", campos.join(" "));
    assert_eq!(hcc_agente_linux::acessibilidade::inicio_em(&stat), Some(22));
}

#[test]
fn window_left_without_controls_by_the_rebuilt_service_comes_with_a_note() {
    let observar = |anterior, elementos| {
        let (_, commands, mut tree) = desktop(elementos);
        tree.anterior_ao_reinicio = anterior;
        commands.active.borrow_mut()["class"] = json!("editor");
        LinuxDesktop::with_backends(commands, tree, 1000).observe(&Scope::default()).unwrap().aviso
    };
    assert!(observar(true, vec![]).is_some_and(|a| a.contains("editor")));
    assert_eq!(observar(false, vec![]), None);
    assert_eq!(observar(true, vec![node("push button", "Ok")]), None, "voltou sozinho ao barramento");
}
