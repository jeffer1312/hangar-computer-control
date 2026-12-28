# Controle por acessibilidade do Windows

O agente `windows-agent.exe` roda na sessão gráfica do usuário. O MCP fica junto ao
cliente (Codex/Claude/Hangar) e usa `HCC_AGENT_CONFIG` (obrigatória) para escolher
o agente local ou remoto.

O agente não tem Jev nem LLM: fornece janelas, controles e ações pela UI Automation.
O laço (crate `hcc-laco`) monta as ações possíveis a partir da árvore e o Jev escolhe uma
por ciclo. O LLM (`LLM_PROXY_URL`, `LLM_PROXY_KEY`, `LLM_MODEL`) só entra quando o Jev
não acha saída ou a árvore vem vazia: recebe a imagem, interpreta e propõe ações que
voltam para o Jev escolher. Ação com risco (apagar, sobrescrever, enviar) não pedida
no objetivo para e volta para o chamador.
Referências valem para uma observação e uma ação. Mudança de foco, expiração e
desconexão precisam de nova observação; captura antiga não é resposta válida.

## Empacotar no Windows

O `windows-agent.exe` da release é o binário `hangar-computer-control` compilado para
Windows: o mesmo arquivo é MCP sem argumentos e agente com `--config`. Para gerar à mão,
`cargo build --release` num Windows produz `target\release\hangar-computer-control.exe`.
A máquina de destino não precisa instalar nada além dele.
O executável ainda não possui assinatura digital.

## Agente na mesma máquina

Crie um arquivo JSON apontando para o executável:

```json
{"transport":"local","command":["C:\\HangarComputerControl\\windows-agent.exe"]}
```

O MCP inicia o processo na sessão em que está rodando, gera a credencial de retorno
e encerra o processo ao fechar a conexão. Não há código de pareamento manual.
É necessário usuário logado no desktop; não iniciar como serviço na sessão 0.

## Agente remoto

`exemplo-agent.json` é o modelo. Uma configuração usa `transport: ssh`, `host` e `agent_path` (executável disponível no
controlador). `proxy_command` é opcional. `shared_executable` é um caminho visível
no Windows para copiar pelo compartilhamento; sem ele, o envio é feito por SCP.

Requisitos: SSH previamente autorizado, usuário com sessão gráfica ativa e permissão
para criar sua tarefa interativa. A conexão SSH abre um túnel temporário de loopback.
O agente é copiado para uma pasta identificada pelo SHA-256, conferido e iniciado por
uma tarefa temporária. A credencial é enviada pelo canal SSH, sem reaproveitar o token
do Hangar. Ao encerrar, o controlador remove sua tarefa e fecha o túnel; o binário fica
para reutilização. Não altera serviços nem abre porta pública.

Isso não instala SSH nem configura RDP automaticamente em uma máquina desconhecida.
Tela bloqueada/UAC e aplicativos que não expõem controles podem impedir uma ação.

## Agente Linux (Hyprland)

O agente Linux é o próprio binário (`hangar-computer-control agent --config <arquivo>`) e fala
o mesmo protocolo do agente Windows; o laço e o MCP não mudam.
Roda só com transporte `local`, dentro da sessão Hyprland do usuário (precisa de
`HYPRLAND_INSTANCE_SIGNATURE` e `WAYLAND_DISPLAY` no ambiente do MCP). Lê o AT-SPI direto pelo
D-Bus, sem Python. Programas do sistema: `hyprctl`, `pgrep` (procps), `grim`, `ydotool` (com o serviço do usuário
ativo) e `wtype`; o que faltar aparece no erro da conexão. O alvo `linux` é automático (ver README);
`linux-agent.json` é o modelo para apontar outro binário.

- Janelas e foco: `hyprctl` (`clients`, `activewindow`, `monitors`; `dispatch` na sintaxe
  Lua `hl.dsp.*` do Hyprland 0.56; com config hyprlang, que responde `Invalid dispatcher`, repete no formato
  clássico `movecursor`/`focuswindow`/`exec`). Programas abrem por `hl.dsp.exec_cmd` ou `exec`.
- Controles: AT-SPI, com os papéis traduzidos para os nomes da UIA (Button, Edit, MenuItem...).
  No Wayland o AT-SPI só dá posição dentro da janela; a da janela vem do `hyprctl`.
- Barramento de acessibilidade órfão: um `dbus-run-session` (ou outra sessão gráfica) com o mesmo
  `XDG_RUNTIME_DIR` e o mesmo `DISPLAY` sobe outro `at-spi-bus-launcher`, que apaga o socket do usuário, cria o
  dele no lugar e, ao terminar, deixa o endereço anunciado sem dono. O agente percebe na conexão (recusada ou
  arquivo apagado), encerra o lançador do usuário e o D-Bus sobe outro, com `IsEnabled` e `ScreenReaderEnabled`
  de volta. Enquanto a outra sessão está viva não há erro: o agente se conecta ao barramento dela.
- Programa aberto antes desse reinício: GTK3 e Chromium que já estavam no barramento antigo voltam sozinhos;
  GTK4, Qt e qualquer um aberto durante a falha só voltam se forem fechados e abertos de novo. `estado`, `act` e
  `objetivo` dizem isso quando a janela lida é um deles e veio sem controles.
- Prova com `dbus-run-session`: use um `XDG_RUNTIME_DIR` próprio, para não tomar o socket da sessão.
- Coordenadas: lógicas, relativas ao monitor da janela ativa (escala do monitor já aplicada).
  O print (`grim -o <monitor> -s`) é desse monitor, com no máximo 1280 px de largura.
- Mouse: `hl.dsp.cursor.move` posiciona e `ydotool click` clica (serviço `ydotool` do usuário).
  Teclas: `ydotool key` com códigos evdev. Texto: `wtype`, que digita acento em qualquer layout.
- Tela bloqueada (`hyprlock` rodando) faz o agente recusar.

Aplicativo sem árvore (Chrome sem `--force-renderer-accessibility`, vários Electron) chega
sem controles e cai no fallback de imagem do laço. Campo sem interface Text (WebKitGTK)
recebe o texto, mas o valor não é lido de volta.

## Usar no Hangar

O Hangar já inicia os MCPs configurados no harness; não precisa carregar a automação
no seu backend. A tela Configurações > Controle do Windows registra o MCP
`hangar-computer-control`; à mão, o registro é o do README (`command` = caminho
do binário, `args` vazio). `TYPESAFE_API_KEY` deve
estar no ambiente da sessão; `JEV_ENDPOINT` e `JEV_MODEL` são opcionais (vazios usam
`https://api.typesafe.ai/v1/systemone` e `jev-latest`). No Hangar, isso corresponde à opção Jev do navegador.
As chaves do LLM/Jev permanecem no controlador, não são enviadas ao agente Windows.

Novas sessões carregam o registro; processos MCP já abertos não recarregam o binário
automaticamente. Esta integração não altera nem publica os instaladores do Hangar.

## Verificação

`cargo test --workspace` executa os testes locais. O teste com modelos e Windows reais
deve usar um processo MCP novo e registrar os tempos e a captura final. Simulações
de contrato não comprovam autonomia nem comportamento em telas Delphi.
