//! Connection to the accessibility bus (AT-SPI), rebuilt when the announced address leads nowhere.
//!
//! `at-spi-bus-launcher` unlinks the socket it finds at `$XDG_RUNTIME_DIR/at-spi/bus*` without checking who owns
//! it. A second launcher with the same runtime dir and display (a `dbus-run-session` in the user's session) takes
//! the path and, when it ends, leaves the user's launcher announcing a socket nobody listens on. Nothing repairs
//! that by itself: the launcher keeps running and keeps its name on the session bus.

use atspi::AccessibilityConnection;
use atspi::proxy::bus::{BusProxy, StatusProxy};
use rustix::process::{Pid, Signal, kill_process};
use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout};
use zbus::address::transport::{Transport, UnixSocket};
use zbus::fdo::DBusProxy;
use zbus::names::BusName;

const LANCADOR: &str = "org.a11y.Bus";
const PRAZO_LEITURA: Duration = Duration::from_secs(4);
const PRAZO_REFAZER: Duration = Duration::from_secs(15);
const PAUSA: Duration = Duration::from_millis(50);

fn texto(erro: impl std::fmt::Display) -> String { erro.to_string() }

async fn no_prazo<R, E: std::fmt::Display>(futuro: impl Future<Output = Result<R, E>>) -> Result<R, String> {
    timeout(PRAZO_LEITURA, futuro).await.map_err(|_| "sem resposta em 4 segundos".to_owned())?.map_err(texto)
}

/// Connects to the user's accessibility bus, restarting it when its socket is dead.
pub async fn conectar() -> Result<AccessibilityConnection, String> {
    let sessao = no_prazo(zbus::Connection::session()).await?;
    let lancador = no_prazo(BusProxy::new(&sessao)).await?;
    let mut endereco = no_prazo(lancador.get_address()).await?;
    if let Some(causa) = sem_dono(&endereco) {
        endereco = timeout(PRAZO_REFAZER, refazer(&sessao, &lancador)).await
            .unwrap_or_else(|_| Err("o serviço não voltou em 15 segundos".into()))
            .map_err(|erro| format!("{causa}: outra sessão gráfica ou um dbus-run-session tomou o endereço {endereco} e \
                terminou. Não consegui refazer o serviço: {erro}. Encerre o processo at-spi-bus-launcher ou saia e entre \
                de novo na sessão"))?;
    }
    let endereco = endereco.parse::<zbus::Address>().map_err(texto)?;
    no_prazo(AccessibilityConnection::from_address(endereco)).await
}

/// Why nobody answers at the address; `None` when someone does or it cannot be told (not a unix socket, no access).
pub fn sem_dono(endereco: &str) -> Option<String> {
    let endereco: zbus::Address = endereco.parse().ok()?;
    let Transport::Unix(unix) = endereco.transport() else { return None };
    let tentativa = match unix.path() {
        UnixSocket::File(caminho) => UnixStream::connect(caminho),
        UnixSocket::Abstract(nome) => SocketAddr::from_abstract_name(nome.as_encoded_bytes()).and_then(|a| UnixStream::connect_addr(&a)),
        _ => return None,
    };
    match tentativa.err()?.kind() {
        ErrorKind::ConnectionRefused => Some("o socket está sem dono".into()),
        ErrorKind::NotFound => Some("o socket foi apagado".into()),
        _ => None,
    }
}

fn no_runtime(nome: &str) -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(|d| Path::new(&d).join(nome))
}

/// Ends the launcher and lets D-Bus activation start another, which creates the socket again. The same request
/// works with and without systemd. Returns the new address.
async fn refazer(sessao: &zbus::Connection, lancador: &BusProxy<'_>) -> Result<String, String> {
    // Two agents starting together: the second waits and finds the bus rebuilt.
    let _trava = travar().await?;
    let endereco = lancador.get_address().await.map_err(texto)?;
    if sem_dono(&endereco).is_none() { return Ok(endereco); }

    let bus = DBusProxy::new(sessao).await.map_err(texto)?;
    let nome = BusName::try_from(LANCADOR).map_err(texto)?;
    let dono = bus.get_name_owner(nome.clone()).await.map_err(texto)?;
    let pid = bus.get_connection_unix_process_id(nome.clone()).await.map_err(texto)?;
    let programa = std::fs::read_to_string(format!("/proc/{pid}/comm")).map_err(texto)?;
    // comm is cut at 15 bytes.
    if !programa.contains("at-spi-bus") { return Err(format!("quem atende por {LANCADOR} é {} (pid {pid})", programa.trim())); }

    // The new launcher starts with the toolkits' switches off: Qt and Chromium apps would leave the bus.
    let estado = StatusProxy::new(sessao).await.map_err(texto)?;
    let ligado = estado.is_enabled().await.unwrap_or(false);
    let leitor = estado.screen_reader_enabled().await.unwrap_or(false);

    eprintln!("hcc-agente-linux: acessibilidade sem dono em {endereco}; reiniciando o serviço (pid {pid})");
    let alvo = i32::try_from(pid).ok().and_then(Pid::from_raw).ok_or("pid inválido do serviço")?;
    kill_process(alvo, Signal::TERM).map_err(texto)?;
    while bus.get_name_owner(nome.clone()).await.is_ok_and(|atual| atual == dono) { sleep(PAUSA).await; }

    let endereco = loop {
        // The call activates the service. While the old one is still leaving, activation may fail once.
        match lancador.get_address().await {
            Ok(novo) if sem_dono(&novo).is_none() => break novo,
            Ok(_) => {}
            Err(erro) => eprintln!("hcc-agente-linux: acessibilidade ainda não voltou: {erro}"),
        }
        sleep(PAUSA).await;
    };
    if ligado && let Err(erro) = estado.set_is_enabled(true).await { eprintln!("hcc-agente-linux: IsEnabled não restaurado: {erro}"); }
    if leitor && let Err(erro) = estado.set_screen_reader_enabled(true).await { eprintln!("hcc-agente-linux: ScreenReaderEnabled não restaurado: {erro}"); }
    match bus.get_connection_unix_process_id(nome).await {
        Ok(novo) => anotar(novo),
        Err(erro) => eprintln!("hcc-agente-linux: reinício da acessibilidade não anotado: {erro}"),
    }
    Ok(endereco)
}

async fn travar() -> Result<Option<File>, String> {
    let Some(caminho) = no_runtime("hangar-computer-control-acessibilidade.lock") else { return Ok(None) };
    let arquivo = File::options().create(true).append(true).open(&caminho).map_err(|e| format!("{}: {e}", caminho.display()))?;
    let limite = Instant::now() + PRAZO_REFAZER;
    loop {
        match arquivo.try_lock() {
            Ok(()) => return Ok(Some(arquivo)),
            Err(TryLockError::WouldBlock) if Instant::now() < limite => sleep(PAUSA).await,
            Err(erro) => return Err(texto(erro)),
        }
    }
}

/// When the process started, in clock ticks since boot (field 22 of `/proc/<pid>/stat`).
fn inicio(pid: u32) -> Option<u64> { inicio_em(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?) }

/// The program name, in parentheses, may itself have spaces and parentheses.
pub fn inicio_em(stat: &str) -> Option<u64> { stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok() }

fn marca() -> Option<PathBuf> { no_runtime("hangar-computer-control-acessibilidade.inicio") }

/// Keeps when the rebuilt service started; the runtime dir does not outlive the login.
fn anotar(lancador: u32) {
    let (Some(marca), Some(inicio)) = (marca(), inicio(lancador)) else { return };
    if let Err(erro) = std::fs::write(&marca, inicio.to_string()) { eprintln!("hcc-agente-linux: {}: {erro}", marca.display()); }
}

/// The process was already running when the service was rebuilt. Only a GTK3 or Chromium app that had reached the
/// old bus comes to the new one by itself; GTK4 and Qt apps, and any app opened while the socket was dead, have to
/// be reopened.
pub fn anterior_ao_reinicio(pid: u32) -> bool {
    let refeito = marca().and_then(|m| std::fs::read_to_string(m).ok()).and_then(|t| t.parse::<u64>().ok());
    refeito.zip(inicio(pid)).is_some_and(|(refeito, inicio)| inicio < refeito)
}
