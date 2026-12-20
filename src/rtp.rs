//! Sessão RTP-MIDI (AppleMIDI) para uma porta de rede.
//!
//! Implementação própria, sem diário de recuperação. Aceita convites e também
//! convida um participante remoto. As portas de controle e de dados são consecutivas.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use socket2::{Domain, Protocol, Socket, Type};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const SIGNATURE: u16 = 0xFFFF;
const CMD_IN: u16 = 0x494E;
const CMD_OK: u16 = 0x4F4B;
const CMD_NO: u16 = 0x4E4F;
const CMD_BY: u16 = 0x4259;
const CMD_CK: u16 = 0x434B;
const PROTOCOL: u32 = 2;
const RTP_MIDI_PT: u8 = 0x61;

/// Primeira porta de controle. A porta de dados é sempre a seguinte.
pub const FIRST_CONTROL_PORT: u16 = 5004;

#[derive(Debug, Clone)]
pub struct RtpConfig {
    pub name: String,
    pub control_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RtpStatus {
    Stopped,
    Listening,
    Connecting,
    Connected(String),
    Error(String),
}

impl RtpStatus {
    pub fn label(&self) -> String {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(&self, language: crate::i18n::Language) -> String {
        use crate::i18n::pick;
        match self {
            Self::Stopped => pick(language, "Stopped", "Parado", "Detenido").into(),
            Self::Listening => pick(language, "Waiting for an invitation", "Aguardando convite", "Esperando invitación").into(),
            Self::Connecting => pick(language, "Connecting", "Conectando", "Conectando").into(),
            Self::Connected(peer) => format!(
                "{} {peer}",
                pick(language, "Connected to", "Conectado a", "Conectado a")
            ),
            Self::Error(err) => err.clone(),
        }
    }
}

enum WorkerCommand {
    Reconfigure(RtpConfig),
    Shutdown,
}

/// Reserva pares de portas UDP `(controle, dados)` para os nós RTP-MIDI.
#[derive(Debug, Default)]
pub struct PortAllocator {
    reserved: HashSet<u16>,
}

impl PortAllocator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reserved(&self, control_port: u16) -> bool {
        self.reserved.contains(&control_port)
    }

    /// Próximo par livre a partir de 5004, pulando portas reservadas ou ocupadas no sistema.
    pub fn allocate(&mut self) -> Result<u16, String> {
        let mut port = FIRST_CONTROL_PORT;
        while port <= 65534 {
            if !self.reserved.contains(&port) && pair_is_free(port) {
                self.reserved.insert(port);
                return Ok(port);
            }
            port = match port.checked_add(2) {
                Some(next) => next,
                None => break,
            };
        }
        Err(crate::i18n::t(
            "No free UDP port pair is available for RTP-MIDI.",
            "Não há um par de portas UDP livre para RTP-MIDI.",
            "No hay un par de puertos UDP libre para RTP-MIDI.",
        )
        .into())
    }

    /// Reserva um par escolhido. A porta de controle precisa ser par.
    pub fn reserve(&mut self, control_port: u16) -> Result<(), String> {
        validate_control_port(control_port)?;
        if self.reserved.contains(&control_port) {
            return Err(format!(
                "{} {control_port} {}",
                crate::i18n::t("Port", "A porta", "El puerto"),
                crate::i18n::t(
                    "is already reserved by another RTP-MIDI node.",
                    "já está reservada por outro nó RTP-MIDI.",
                    "ya está reservado por otro nodo RTP-MIDI.",
                )
            ));
        }
        if !pair_is_free(control_port) {
            return Err(format!(
                "{} {control_port}/{} {}.",
                crate::i18n::t("UDP ports", "As portas UDP", "Los puertos UDP"),
                control_port + 1,
                crate::i18n::t("are already in use", "já estão em uso", "ya están en uso")
            ));
        }
        self.reserved.insert(control_port);
        Ok(())
    }

    /// Marca a porta de um mapeamento salvo, mesmo que o sistema ainda não a tenha liberado.
    pub fn remember(&mut self, control_port: u16) {
        if control_port >= 1024 && control_port % 2 == 0 {
            self.reserved.insert(control_port);
        }
    }

    pub fn release(&mut self, control_port: u16) {
        self.reserved.remove(&control_port);
    }

    /// Coloca um nó salvo numa porta par. A porta par anterior só é usada
    /// quando nenhum outro nó já ficou com esse par.
    pub fn place_saved_port(&mut self, saved: u16) -> u16 {
        let preferred = saved_control_port(saved);
        if validate_control_port(preferred).is_ok() && !self.reserved.contains(&preferred) {
            self.reserved.insert(preferred);
            return preferred;
        }
        self.allocate().unwrap_or(preferred)
    }
}

/// Porta de controle salva por uma versão que aceitava número ímpar.
/// O par passa a começar na porta par imediatamente anterior.
pub fn saved_control_port(port: u16) -> u16 {
    if !(1024..=65535).contains(&port) {
        return port;
    }
    let port = port.min(65534);
    if port % 2 == 1 {
        port - 1
    } else {
        port
    }
}

pub fn validate_control_port(port: u16) -> Result<(), String> {
    if !(1024..=65534).contains(&port) {
        return Err(crate::i18n::t(
            "The control port must be between 1024 and 65534.",
            "A porta de controle precisa ficar entre 1024 e 65534.",
            "El puerto de control debe estar entre 1024 y 65534.",
        )
        .into());
    }
    if port % 2 != 0 {
        return Err(crate::i18n::t(
            "The control port must be even. The data port is the next one.",
            "A porta de controle precisa ser par. A porta de dados é a seguinte.",
            "El puerto de control debe ser par. El puerto de datos es el siguiente.",
        )
        .into());
    }
    Ok(())
}

fn pair_is_free(control_port: u16) -> bool {
    let Ok(control) = UdpSocket::bind(("0.0.0.0", control_port)) else {
        return false;
    };
    let Ok(data) = UdpSocket::bind(("0.0.0.0", control_port.saturating_add(1))) else {
        return false;
    };
    drop(control);
    drop(data);
    true
}

pub struct RtpSession {
    commands: Sender<WorkerCommand>,
    outgoing: Sender<Vec<u8>>,
    status: Arc<Mutex<RtpStatus>>,
    ports_open: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RtpSession {
    pub fn start(
        config: RtpConfig,
        on_midi: impl Fn(Vec<u8>) + Send + 'static,
        on_status: impl Fn(RtpStatus) + Send + 'static,
    ) -> Result<Self, String> {
        let (outgoing, outgoing_rx) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(RtpStatus::Stopped));
        let thread_status = status.clone();
        let ports_open = Arc::new(AtomicBool::new(false));
        let thread_ports = ports_open.clone();
        let thread = thread::spawn(move || {
            run_session(
                config,
                outgoing_rx,
                command_rx,
                on_midi,
                on_status,
                thread_status,
                thread_ports,
            );
        });
        Ok(Self {
            commands,
            outgoing,
            status,
            ports_open,
            thread: Some(thread),
        })
    }

    pub fn send(&self, message: &[u8]) {
        let _ = self.outgoing.send(message.to_vec());
    }

    pub fn reconfigure(&self, config: RtpConfig) {
        let _ = self.commands.send(WorkerCommand::Reconfigure(config));
    }

    pub fn status(&self) -> RtpStatus {
        self.status
            .lock()
            .map(|status| status.clone())
            .unwrap_or(RtpStatus::Stopped)
    }

    /// Verdadeiro só enquanto o par UDP desta sessão está aberto.
    pub fn ports_open(&self) -> bool {
        self.ports_open.load(Ordering::SeqCst)
    }
}

impl Drop for RtpSession {
    fn drop(&mut self) {
        let _ = self.commands.send(WorkerCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn bind_port(port: u16) -> Result<UdpSocket, String> {
    bind_udp(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)), false).map_err(|err| {
        format!(
            "{} {port}: {err}",
            crate::i18n::t(
                "Could not open UDP port",
                "Não foi possível abrir a porta UDP",
                "No se pudo abrir el puerto UDP",
            )
        )
    })
}

fn bind_udp(addr: SocketAddr, only_v6: bool) -> std::io::Result<UdpSocket> {
    let domain = if addr.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
    if only_v6 {
        socket.set_only_v6(true)?;
    }
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    let socket: UdpSocket = socket.into();
    ignore_udp_connreset(&socket);
    Ok(socket)
}

fn bind_v6(port: u16) -> Option<UdpSocket> {
    bind_udp(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)), true).ok()
}

#[cfg(windows)]
fn ignore_udp_connreset(socket: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    // _WSAIOW(IOC_VENDOR, 12): IOC_IN | IOC_VENDOR | 12.
    const SIO_UDP_CONNRESET: u32 = 0x9800_000C;
    #[link(name = "ws2_32")]
    extern "system" {
        fn WSAIoctl(
            socket: usize,
            code: u32,
            in_buf: *const u8,
            in_len: u32,
            out_buf: *mut u8,
            out_len: u32,
            returned: *mut u32,
            overlapped: *mut u8,
            routine: *mut u8,
        ) -> i32;
    }
    let enable: u32 = 0;
    let mut returned = 0u32;
    unsafe {
        WSAIoctl(
            socket.as_raw_socket() as usize,
            SIO_UDP_CONNRESET,
            &enable as *const u32 as *const u8,
            std::mem::size_of_val(&enable) as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
}

#[cfg(not(windows))]
fn ignore_udp_connreset(_socket: &UdpSocket) {}

struct BoundSockets {
    control4: UdpSocket,
    data4: UdpSocket,
    control6: Option<UdpSocket>,
    data6: Option<UdpSocket>,
}

impl BoundSockets {
    fn send_control(&self, packet: &[u8], addr: SocketAddr) {
        if let Some(socket) = socket_for(addr, &self.control4, self.control6.as_ref()) {
            let _ = socket.send_to(packet, addr);
        }
    }

    fn send_data(&self, packet: &[u8], addr: SocketAddr) {
        if let Some(socket) = socket_for(addr, &self.data4, self.data6.as_ref()) {
            let _ = socket.send_to(packet, addr);
        }
    }

    fn recv_control(&self, buf: &mut [u8]) -> Option<(usize, SocketAddr)> {
        recv_any(&self.control4, self.control6.as_ref(), buf)
    }

    fn recv_data(&self, buf: &mut [u8]) -> Option<(usize, SocketAddr)> {
        recv_any(&self.data4, self.data6.as_ref(), buf)
    }
}

fn socket_for<'a>(
    addr: SocketAddr,
    ipv4: &'a UdpSocket,
    ipv6: Option<&'a UdpSocket>,
) -> Option<&'a UdpSocket> {
    if addr.is_ipv4() {
        Some(ipv4)
    } else {
        ipv6
    }
}

fn recv_any(
    ipv4: &UdpSocket,
    ipv6: Option<&UdpSocket>,
    buf: &mut [u8],
) -> Option<(usize, SocketAddr)> {
    if let Ok(received) = ipv4.recv_from(buf) {
        return Some(received);
    }
    ipv6.and_then(|socket| socket.recv_from(buf).ok())
}

fn open_pair(control_port: u16) -> Result<BoundSockets, String> {
    let control4 = bind_port(control_port)?;
    let data4 = bind_port(control_port.saturating_add(1))?;
    // As duas portas IPv6 precisam abrir juntas. Só a de controle não basta
    // para o convite de dados.
    let control6 = bind_v6(control_port);
    let data6 = bind_v6(control_port.saturating_add(1));
    let (control6, data6) = if control6.is_some() && data6.is_some() {
        (control6, data6)
    } else {
        (None, None)
    };
    Ok(BoundSockets {
        control4,
        data4,
        control6,
        data6,
    })
}

fn sibling_data_addr(control: SocketAddr) -> SocketAddr {
    let mut data = control;
    data.set_port(control.port().saturating_add(1));
    data
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Initiator,
    Responder,
}

struct Peer {
    control: SocketAddr,
    data: SocketAddr,
    token: u32,
    role: Role,
    control_ok: bool,
    data_ok: bool,
    synced: bool,
    seq: u16,
    last_invite: Instant,
    invites: u8,
}

fn publish(status: &Arc<Mutex<RtpStatus>>, on_status: &impl Fn(RtpStatus), next: RtpStatus) {
    if let Ok(mut current) = status.lock() {
        *current = next.clone();
    }
    on_status(next);
}

fn invite_peer(
    config: &RtpConfig,
    sockets: &BoundSockets,
    ssrc: u32,
    peer: &mut Option<Peer>,
    status: &Arc<Mutex<RtpStatus>>,
    on_status: &impl Fn(RtpStatus),
) {
    if config.remote_host.trim().is_empty() {
        publish(status, on_status, RtpStatus::Listening);
        return;
    }
    match resolve_peer(&config.remote_host, config.remote_port, sockets) {
        Ok(addr) => {
            let token = random_u32();
            let packet = invitation(CMD_IN, token, ssrc, &config.name);
            sockets.send_control(&packet, addr);
            *peer = Some(Peer {
                control: addr,
                data: sibling_data_addr(addr),
                token,
                role: Role::Initiator,
                control_ok: false,
                data_ok: false,
                synced: false,
                seq: 1,
                last_invite: Instant::now(),
                invites: 1,
            });
            publish(status, on_status, RtpStatus::Connecting);
        }
        Err(err) => publish(status, on_status, RtpStatus::Error(err)),
    }
}

fn run_session(
    mut config: RtpConfig,
    outgoing: Receiver<Vec<u8>>,
    commands: Receiver<WorkerCommand>,
    on_midi: impl Fn(Vec<u8>),
    on_status: impl Fn(RtpStatus),
    status: Arc<Mutex<RtpStatus>>,
    ports_open: Arc<AtomicBool>,
) {
    let ssrc = random_u32();
    let started = Instant::now();
    let mut peer: Option<Peer> = None;
    let mut last_sync = Instant::now() - Duration::from_secs(1);
    let mut buf = [0u8; 2048];
    let mut sockets = match open_pair(config.control_port) {
        Ok(pair) => {
            ports_open.store(true, Ordering::SeqCst);
            invite_peer(&config, &pair, ssrc, &mut peer, &status, &on_status);
            Some(pair)
        }
        Err(err) => {
            ports_open.store(false, Ordering::SeqCst);
            publish(&status, &on_status, RtpStatus::Error(err));
            None
        }
    };

    loop {
        match commands.try_recv() {
            Ok(WorkerCommand::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => break,
            Ok(WorkerCommand::Reconfigure(next)) => {
                if let (Some(bound), Some(current)) = (sockets.as_ref(), peer.as_ref()) {
                    let packet = invitation(CMD_BY, current.token, ssrc, "");
                    bound.send_control(&packet, current.control);
                    bound.send_data(&packet, current.data);
                }
                peer = None;
                sockets = None;
                ports_open.store(false, Ordering::SeqCst);
                config = next;
                match open_pair(config.control_port) {
                    Ok(pair) => {
                        ports_open.store(true, Ordering::SeqCst);
                        invite_peer(&config, &pair, ssrc, &mut peer, &status, &on_status);
                        sockets = Some(pair);
                        last_sync = Instant::now() - Duration::from_secs(1);
                    }
                    Err(err) => {
                        ports_open.store(false, Ordering::SeqCst);
                        publish(&status, &on_status, RtpStatus::Error(err));
                    }
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }

        let Some(bound) = sockets.as_ref() else {
            thread::sleep(Duration::from_millis(40));
            continue;
        };

        let mut received = false;
        if let Some((len, addr)) = bound.recv_control(&mut buf) {
            received = true;
            handle_control(
                &buf[..len],
                addr,
                bound,
                ssrc,
                &config.name,
                &mut peer,
                &status,
                &on_status,
            );
        }
        if let Some((len, addr)) = bound.recv_data(&mut buf) {
            received = true;
            handle_data(
                &buf[..len],
                addr,
                bound,
                ssrc,
                &config.name,
                started,
                &mut peer,
                &on_midi,
                &status,
                &on_status,
            );
        }

        if let Some(current) = peer.as_mut() {
            if current.role == Role::Initiator
                && !current.control_ok
                && current.last_invite.elapsed() >= Duration::from_secs(1)
            {
                let packet = invitation(CMD_IN, current.token, ssrc, &config.name);
                bound.send_control(&packet, current.control);
                current.invites = current.invites.saturating_add(1);
                current.last_invite = Instant::now();
                if current.invites == 12 {
                    publish(
                        &status,
                        &on_status,
                        RtpStatus::Error(format!(
                            "Sem resposta de {} nas portas {} e {}.",
                            current.control.ip(),
                            current.control.port(),
                            current.data.port()
                        )),
                    );
                }
            }
            if current.role == Role::Initiator
                && current.control_ok
                && !current.data_ok
                && current.last_invite.elapsed() >= Duration::from_millis(400)
            {
                let packet = invitation(CMD_IN, current.token, ssrc, &config.name);
                bound.send_data(&packet, current.data);
                current.invites = current.invites.saturating_add(1);
                current.last_invite = Instant::now();
                if current.invites == 12 {
                    publish(
                        &status,
                        &on_status,
                        RtpStatus::Error(format!(
                            "{} {} {}.",
                            crate::i18n::t(
                                "The control port answered, but data port",
                                "A porta de controle respondeu, mas a porta de dados",
                                "El puerto de control respondió, pero el puerto de datos",
                            ),
                            current.data.port(),
                            crate::i18n::t("did not answer", "não respondeu", "no respondió")
                        )),
                    );
                }
            }
            if current.role == Role::Initiator
                && current.data_ok
                && last_sync.elapsed() >= Duration::from_millis(500)
                && (!current.synced || last_sync.elapsed() >= Duration::from_secs(15))
            {
                let packet = sync_packet(ssrc, 0, [clock_ticks(started), 0, 0]);
                bound.send_data(&packet, current.data);
                last_sync = Instant::now();
                if current.synced {
                    current.synced = false;
                }
            }
        }

        while let Ok(message) = outgoing.try_recv() {
            if let Some(current) = peer.as_mut() {
                if current.data_ok {
                    let packet = midi_packet(ssrc, current.seq, clock_ticks(started) as u32, &message);
                    current.seq = current.seq.wrapping_add(1);
                    bound.send_data(&packet, current.data);
                }
            }
        }

        if !received {
            thread::sleep(Duration::from_millis(10));
        }
    }

    if let (Some(bound), Some(current)) = (sockets.as_ref(), peer.as_ref()) {
        let packet = invitation(CMD_BY, current.token, ssrc, "");
        bound.send_control(&packet, current.control);
        bound.send_data(&packet, current.data);
    }
    ports_open.store(false, Ordering::SeqCst);
    publish(&status, &on_status, RtpStatus::Stopped);
}

fn handle_control(
    packet: &[u8],
    addr: SocketAddr,
    sockets: &BoundSockets,
    ssrc: u32,
    name: &str,
    peer: &mut Option<Peer>,
    status: &Arc<Mutex<RtpStatus>>,
    on_status: &impl Fn(RtpStatus),
) {
    let Some(command) = parse_command(packet) else {
        return;
    };
    match command.kind {
        CMD_IN => {
            if peer.as_ref().is_some_and(|current| current.data_ok) {
                let reject = invitation(CMD_NO, command.token, ssrc, "");
                sockets.send_control(&reject, addr);
                return;
            }
            let accept = invitation(CMD_OK, command.token, ssrc, name);
            sockets.send_control(&accept, addr);
            *peer = Some(Peer {
                control: addr,
                data: sibling_data_addr(addr),
                token: command.token,
                role: Role::Responder,
                control_ok: true,
                data_ok: false,
                synced: false,
                seq: 1,
                last_invite: Instant::now(),
                invites: 0,
            });
            publish(status, on_status, RtpStatus::Connecting);
        }
        CMD_OK => {
            if let Some(current) = peer.as_mut() {
                if current.role == Role::Initiator && command.token == current.token {
                    current.control_ok = true;
                    current.control = addr;
                    current.data = sibling_data_addr(addr);
                    current.invites = 1;
                    let invite = invitation(CMD_IN, current.token, ssrc, name);
                    sockets.send_data(&invite, current.data);
                    current.last_invite = Instant::now();
                    publish(status, on_status, RtpStatus::Connecting);
                }
            }
        }
        CMD_NO => publish(
            status,
            on_status,
            RtpStatus::Error(format!("Convite recusado por {addr}")),
        ),
        CMD_BY => {
            *peer = None;
            publish(status, on_status, RtpStatus::Listening);
        }
        _ => {}
    }
}

fn handle_data(
    packet: &[u8],
    addr: SocketAddr,
    sockets: &BoundSockets,
    ssrc: u32,
    name: &str,
    started: Instant,
    peer: &mut Option<Peer>,
    on_midi: &impl Fn(Vec<u8>),
    status: &Arc<Mutex<RtpStatus>>,
    on_status: &impl Fn(RtpStatus),
) {
    if let Some(command) = parse_command(packet) {
        match command.kind {
            CMD_IN => {
                if let Some(current) = peer.as_mut() {
                    if command.token == current.token || current.role == Role::Responder {
                        let accept = invitation(CMD_OK, command.token, ssrc, name);
                        sockets.send_data(&accept, addr);
                        current.data = addr;
                        current.data_ok = true;
                        current.token = command.token;
                        publish(
                            status,
                            on_status,
                            RtpStatus::Connected(addr.ip().to_string()),
                        );
                    }
                }
            }
            CMD_OK => {
                if let Some(current) = peer.as_mut() {
                    if current.role == Role::Initiator && command.token == current.token {
                        current.data = addr;
                        current.data_ok = true;
                        let sync = sync_packet(ssrc, 0, [clock_ticks(started), 0, 0]);
                        sockets.send_data(&sync, addr);
                        publish(
                            status,
                            on_status,
                            RtpStatus::Connected(addr.ip().to_string()),
                        );
                    }
                }
            }
            CMD_BY => {
                *peer = None;
                publish(status, on_status, RtpStatus::Listening);
            }
            _ => {}
        }
        return;
    }

    if let Some(sync) = parse_sync(packet) {
        if let Some(current) = peer.as_mut() {
            current.data = addr;
            match sync.count {
                0 => {
                    let reply = sync_packet(ssrc, 1, [sync.stamps[0], clock_ticks(started), 0]);
                    sockets.send_data(&reply, addr);
                }
                1 if current.role == Role::Initiator => {
                    let reply = sync_packet(
                        ssrc,
                        2,
                        [sync.stamps[0], sync.stamps[1], clock_ticks(started)],
                    );
                    sockets.send_data(&reply, addr);
                    current.synced = true;
                }
                2 => current.synced = true,
                _ => {}
            }
        }
        return;
    }

    if peer.as_ref().is_some_and(|current| current.data_ok) {
        for message in decode_midi_packet(packet) {
            on_midi(message);
        }
    }
}

struct Command {
    kind: u16,
    token: u32,
}

fn parse_command(packet: &[u8]) -> Option<Command> {
    if packet.len() < 16 || u16::from_be_bytes([packet[0], packet[1]]) != SIGNATURE {
        return None;
    }
    let kind = u16::from_be_bytes([packet[2], packet[3]]);
    if !matches!(kind, CMD_IN | CMD_OK | CMD_NO | CMD_BY) {
        return None;
    }
    let version = u32::from_be_bytes(packet[4..8].try_into().ok()?);
    if version != PROTOCOL {
        return None;
    }
    let token = u32::from_be_bytes(packet[8..12].try_into().ok()?);
    Some(Command { kind, token })
}

struct SyncPacket {
    count: u8,
    stamps: [u64; 3],
}

fn parse_sync(packet: &[u8]) -> Option<SyncPacket> {
    if packet.len() < 36 || u16::from_be_bytes([packet[0], packet[1]]) != SIGNATURE {
        return None;
    }
    if u16::from_be_bytes([packet[2], packet[3]]) != CMD_CK {
        return None;
    }
    let count = packet[8];
    let mut stamps = [0u64; 3];
    for (index, stamp) in stamps.iter_mut().enumerate() {
        let start = 12 + index * 8;
        *stamp = u64::from_be_bytes(packet[start..start + 8].try_into().ok()?);
    }
    Some(SyncPacket { count, stamps })
}

pub fn invitation(kind: u16, token: u32, ssrc: u32, name: &str) -> Vec<u8> {
    let mut packet = Vec::with_capacity(32 + name.len());
    packet.extend_from_slice(&SIGNATURE.to_be_bytes());
    packet.extend_from_slice(&kind.to_be_bytes());
    packet.extend_from_slice(&PROTOCOL.to_be_bytes());
    packet.extend_from_slice(&token.to_be_bytes());
    packet.extend_from_slice(&ssrc.to_be_bytes());
    if kind != CMD_NO && kind != CMD_BY {
        packet.extend_from_slice(name.as_bytes());
        packet.push(0);
    }
    packet
}

pub fn sync_packet(ssrc: u32, count: u8, stamps: [u64; 3]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(36);
    packet.extend_from_slice(&SIGNATURE.to_be_bytes());
    packet.extend_from_slice(&CMD_CK.to_be_bytes());
    packet.extend_from_slice(&ssrc.to_be_bytes());
    packet.push(count);
    packet.extend_from_slice(&[0, 0, 0]);
    for stamp in stamps {
        packet.extend_from_slice(&stamp.to_be_bytes());
    }
    packet
}

pub fn midi_packet(ssrc: u32, seq: u16, timestamp: u32, message: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(16 + message.len());
    packet.push(0x80); // V=2
    packet.push(0x80 | RTP_MIDI_PT); // M=1
    packet.extend_from_slice(&seq.to_be_bytes());
    packet.extend_from_slice(&timestamp.to_be_bytes());
    packet.extend_from_slice(&ssrc.to_be_bytes());
    if message.len() <= 15 {
        packet.push(message.len() as u8); // B=0 J=0 Z=0 P=0
    } else {
        let len = message.len().min(0x0FFF);
        packet.push(0x80 | ((len >> 8) as u8));
        packet.push((len & 0xFF) as u8);
    }
    packet.extend_from_slice(&message[..message.len().min(0x0FFF)]);
    packet
}

pub fn decode_midi_packet(packet: &[u8]) -> Vec<Vec<u8>> {
    if packet.len() < 13 || packet[0] >> 6 != 2 {
        return Vec::new();
    }
    let payload = &packet[12..];
    let Some((header_len, list_len)) = command_header(payload) else {
        return Vec::new();
    };
    if payload.len() < header_len + list_len {
        return Vec::new();
    }
    let list = &payload[header_len..header_len + list_len];
    let z_flag = payload[0] & 0x20 != 0;
    split_midi_list(list, z_flag)
}

fn command_header(payload: &[u8]) -> Option<(usize, usize)> {
    let first = *payload.first()?;
    if first & 0x80 == 0 {
        Some((1, usize::from(first & 0x0F)))
    } else {
        let second = *payload.get(1)?;
        let len = (usize::from(first & 0x0F) << 8) | usize::from(second);
        Some((2, len))
    }
}

fn split_midi_list(list: &[u8], z_flag: bool) -> Vec<Vec<u8>> {
    let mut messages = Vec::new();
    let mut index = 0;
    let mut first = true;
    let mut sysex = Vec::new();
    while index < list.len() {
        if !(first && !z_flag) {
            let Some(skip) = delta_len(&list[index..]) else {
                break;
            };
            index += skip;
        }
        first = false;
        if index >= list.len() {
            break;
        }
        let status = list[index];
        if status == 0xF0 || !sysex.is_empty() {
            if status == 0xF0 {
                sysex.clear();
            }
            sysex.push(status);
            index += 1;
            while index < list.len() {
                let byte = list[index];
                sysex.push(byte);
                index += 1;
                if byte == 0xF7 {
                    messages.push(std::mem::take(&mut sysex));
                    break;
                }
                if byte >= 0x80 && byte != 0xF0 {
                    break;
                }
            }
            continue;
        }
        let len = midi_message_len(status);
        if index + len > list.len() {
            break;
        }
        messages.push(list[index..index + len].to_vec());
        index += len;
    }
    messages
}

fn delta_len(bytes: &[u8]) -> Option<usize> {
    for (index, byte) in bytes.iter().take(4).enumerate() {
        if byte & 0x80 == 0 {
            return Some(index + 1);
        }
    }
    None
}

fn midi_message_len(status: u8) -> usize {
    match status {
        0xF1 | 0xF3 => 2,
        0xF2 => 3,
        0xF6 | 0xF8..=0xFE => 1,
        0x80..=0xEF => match status & 0xF0 {
            0xC0 | 0xD0 => 2,
            _ => 3,
        },
        _ => 1,
    }
}

fn resolve_peer(host: &str, port: u16, sockets: &BoundSockets) -> Result<SocketAddr, String> {
    let host = host.trim();
    let mut addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|err| {
            format!(
                "{} {host}:{port}: {err}",
                crate::i18n::t(
                    "Invalid RTP-MIDI address",
                    "Endereço RTP-MIDI inválido",
                    "Dirección RTP-MIDI inválida",
                )
            )
        })?
        .collect();
    if addrs.is_empty() {
        return Err(format!(
            "{} {host}:{port}",
            crate::i18n::t(
                "Could not find the RTP-MIDI address",
                "Não achei o endereço RTP-MIDI",
                "No encontré la dirección RTP-MIDI",
            )
        ));
    }
    // Um nome como localhost costuma devolver IPv6 primeiro. O par IPv4
    // precisa ser tentado quando o outro computador escuta nesse endereço.
    addrs.sort_by_key(|addr| match addr.ip() {
        IpAddr::V4(_) => 0,
        IpAddr::V6(_) => 1,
    });
    if let Some(addr) = addrs.iter().copied().find(|addr| addr.is_ipv4()) {
        return Ok(addr);
    }
    if sockets.control6.is_some() && sockets.data6.is_some() {
        if let Some(addr) = addrs.into_iter().find(|addr| addr.is_ipv6()) {
            return Ok(addr);
        }
    }
    Err(format!(
        "{} {host} {}",
        crate::i18n::t("The address", "O endereço", "La dirección"),
        crate::i18n::t(
            "resolved only to IPv6, and this port did not open on IPv6.",
            "resolveu só para IPv6, e esta porta não abriu em IPv6.",
            "se resolvió solo a IPv6, y este puerto no se abrió en IPv6.",
        )
    ))
}

fn clock_ticks(started: Instant) -> u64 {
    (started.elapsed().as_micros() / 100) as u64
}

fn random_u32() -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(1);
    (nanos as u32) ^ ((nanos >> 32) as u32) ^ 0xA5A5_5A5A
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_round_trip() {
        let packet = invitation(CMD_IN, 0x1122_3344, 0xAABB_CCDD, "Sala");
        let parsed = parse_command(&packet).unwrap();
        assert_eq!(parsed.kind, CMD_IN);
        assert_eq!(parsed.token, 0x1122_3344);
        assert!(packet.ends_with(&[b'S', b'a', b'l', b'a', 0]));
    }

    #[test]
    fn short_midi_packet_round_trip() {
        let packet = midi_packet(7, 3, 99, &[0x90, 60, 100]);
        assert_eq!(decode_midi_packet(&packet), vec![vec![0x90, 60, 100]]);
    }

    #[test]
    fn long_sysex_uses_the_extended_length() {
        let mut sysex = vec![0xF0];
        sysex.extend(std::iter::repeat(0x01).take(20));
        sysex.push(0xF7);
        let packet = midi_packet(1, 1, 1, &sysex);
        assert_eq!(decode_midi_packet(&packet), vec![sysex]);
    }

    #[test]
    fn sync_packet_keeps_three_timestamps() {
        let packet = sync_packet(9, 1, [10, 20, 0]);
        let parsed = parse_sync(&packet).unwrap();
        assert_eq!(parsed.count, 1);
        assert_eq!(parsed.stamps, [10, 20, 0]);
    }

    fn port_test_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|err| err.into_inner())
    }

    #[test]
    fn first_free_pair_starts_at_5004_and_the_next_is_5006() {
        let _guard = port_test_lock();
        let mut ports = PortAllocator::new();
        let first_pair_free = pair_is_free(FIRST_CONTROL_PORT);
        let second_pair_free = pair_is_free(FIRST_CONTROL_PORT + 2);
        let first = ports.allocate().expect("primeira porta");
        let second = ports.allocate().expect("segunda porta");
        assert_eq!(first % 2, 0);
        assert_eq!(second % 2, 0);
        assert!(second > first);
        if first_pair_free {
            assert_eq!(first, FIRST_CONTROL_PORT);
            if second_pair_free {
                assert_eq!(second, FIRST_CONTROL_PORT + 2);
            }
        }
    }

    #[test]
    fn changing_a_port_releases_the_previous_pair() {
        let _guard = port_test_lock();
        let mut ports = PortAllocator::new();
        let first = ports.allocate().expect("porta");
        let replacement = first + 6;
        if !pair_is_free(replacement) {
            return;
        }
        ports.reserve(replacement).expect("nova porta");
        ports.release(first);
        assert!(!ports.reserved(first));
        assert!(ports.reserved(replacement));
        let reused = ports.allocate().expect("porta liberada");
        assert_ne!(reused, replacement);
        assert!(ports.reserved(reused));
    }

    #[test]
    fn odd_control_ports_are_rejected() {
        assert!(validate_control_port(5005).is_err());
        assert!(validate_control_port(5010).is_ok());
        assert!(validate_control_port(1023).is_err());
    }

    #[test]
    fn a_saved_odd_port_moves_to_the_even_control_port() {
        assert_eq!(saved_control_port(5005), 5004);
        assert_eq!(saved_control_port(5004), 5004);
        assert_eq!(saved_control_port(0), 0);
    }

    #[test]
    fn an_odd_saved_port_does_not_take_a_pair_already_kept() {
        let _guard = port_test_lock();
        let mut ports = PortAllocator::new();
        assert_eq!(ports.place_saved_port(5004), 5004);
        let moved = ports.place_saved_port(5005);
        assert_ne!(moved, 5004);
        assert_eq!(moved % 2, 0);
        assert!(ports.reserved(5004));
        assert!(ports.reserved(moved));
    }

    #[test]
    fn a_session_that_cannot_bind_does_not_keep_its_ports_open() {
        let _guard = port_test_lock();
        let port = free_session_pair(5400);
        let held = UdpSocket::bind(("0.0.0.0", port)).expect("porta de controle");
        let session = RtpSession::start(
            RtpConfig {
                name: "Ocupada".into(),
                control_port: port,
                remote_host: String::new(),
                remote_port: port,
            },
            |_| {},
            |_| {},
        )
        .expect("a sessão começa mesmo se a porta falhar depois");
        let status = wait_for(&session, |status| matches!(status, RtpStatus::Error(_)));
        assert!(matches!(status, RtpStatus::Error(_)), "{status:?}");
        assert!(!session.ports_open());
        drop(held);
    }

    #[test]
    fn a_busy_pair_is_skipped() {
        let _guard = port_test_lock();
        let Ok(held) = UdpSocket::bind(("0.0.0.0", FIRST_CONTROL_PORT)) else {
            return;
        };
        let mut ports = PortAllocator::new();
        let allocated = ports.allocate().expect("porta livre");
        assert_ne!(allocated, FIRST_CONTROL_PORT);
        drop(held);
    }

    fn free_session_pair(start: u16) -> u16 {
        let mut port = start;
        while port < 60000 {
            if pair_is_free(port) && pair_is_free(port + 2) {
                return port;
            }
            port += 2;
        }
        panic!("não há par livre para o teste de sessão");
    }

    fn wait_for(session: &RtpSession, ready: impl Fn(&RtpStatus) -> bool) -> RtpStatus {
        let start = Instant::now();
        loop {
            let status = session.status();
            if ready(&status) || start.elapsed() > Duration::from_secs(3) {
                return status;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn client_connects_when_the_name_resolves_to_ipv6_first() {
        let _guard = port_test_lock();
        let server_port = free_session_pair(5600);
        let client_port = server_port + 2;
        let server = RtpSession::start(
            RtpConfig {
                name: "Servidor".into(),
                control_port: server_port,
                remote_host: String::new(),
                remote_port: server_port,
            },
            |_| {},
            |_| {},
        )
        .expect("servidor");
        let listening = wait_for(&server, |status| matches!(status, RtpStatus::Listening));
        assert_eq!(listening, RtpStatus::Listening);

        let client = RtpSession::start(
            RtpConfig {
                name: "Cliente".into(),
                control_port: client_port,
                remote_host: "localhost".into(),
                remote_port: server_port,
            },
            |_| {},
            |_| {},
        )
        .expect("cliente");
        let connected = wait_for(&client, |status| matches!(status, RtpStatus::Connected(_)));
        assert!(
            matches!(connected, RtpStatus::Connected(_)),
            "cliente ficou em {connected:?}, servidor em {:?}",
            server.status()
        );
    }

    #[test]
    fn unanswered_invite_stops_showing_only_connecting() {
        let _guard = port_test_lock();
        let client_port = free_session_pair(5700);
        let client = RtpSession::start(
            RtpConfig {
                name: "Cliente".into(),
                control_port: client_port,
                remote_host: "127.0.0.1".into(),
                remote_port: 5998,
            },
            |_| {},
            |_| {},
        )
        .expect("cliente");
        let start = Instant::now();
        let mut status = client.status();
        while start.elapsed() < Duration::from_secs(14) {
            status = client.status();
            if matches!(status, RtpStatus::Error(_)) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(
            matches!(status, RtpStatus::Error(_)),
            "depois das tentativas o cliente ainda mostra {status:?}"
        );
    }

    #[test]
    fn ipv6_peer_needs_both_control_and_data_sockets() {
        let _guard = port_test_lock();
        let port = free_session_pair(5800);
        let mut sockets = open_pair(port).expect("par local");
        if sockets.control6.is_none() || sockets.data6.is_none() {
            return;
        }
        let resolved = resolve_peer("::1", port, &sockets).expect("IPv6 com as duas portas");
        assert!(resolved.is_ipv6());

        sockets.data6 = None;
        let err = resolve_peer("::1", port, &sockets).expect_err("IPv6 sem a porta de dados");
        assert!(err.contains("IPv6"), "{err}");
    }

    #[test]
    fn ipv6_stays_closed_when_the_data_port_cannot_bind() {
        let _guard = port_test_lock();
        let port = free_session_pair(5820);
        let Ok(held) = bind_udp(
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, port.saturating_add(1))),
            true,
        ) else {
            return;
        };
        let sockets = open_pair(port).expect("par local");
        assert!(sockets.control6.is_none());
        assert!(sockets.data6.is_none());
        drop(held);
    }
}
