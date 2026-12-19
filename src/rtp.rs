//! Sessão RTP-MIDI (AppleMIDI) para uma porta de rede.
//!
//! Implementação própria, sem diário de recuperação. Aceita convites e também
//! convida um participante remoto. As portas de controle e de dados são consecutivas.

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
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

#[derive(Debug, Clone)]
pub struct RtpConfig {
    pub name: String,
    pub control_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
}

pub struct RtpSession {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    outgoing: Sender<Vec<u8>>,
}

impl RtpSession {
    pub fn start(
        config: RtpConfig,
        on_midi: impl Fn(Vec<u8>) + Send + 'static,
        on_status: impl Fn(String) + Send + 'static,
    ) -> Result<Self, String> {
        let control = bind_port(config.control_port)?;
        let data = bind_port(config.control_port.saturating_add(1))?;
        control
            .set_read_timeout(Some(Duration::from_millis(40)))
            .map_err(|err| err.to_string())?;
        data.set_read_timeout(Some(Duration::from_millis(40)))
            .map_err(|err| err.to_string())?;

        let (outgoing, outgoing_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            run_session(
                config,
                control,
                data,
                outgoing_rx,
                on_midi,
                on_status,
                thread_stop,
            );
        });
        Ok(Self {
            stop,
            thread: Some(thread),
            outgoing,
        })
    }

    pub fn send(&self, message: &[u8]) {
        let _ = self.outgoing.send(message.to_vec());
    }
}

impl Drop for RtpSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn bind_port(port: u16) -> Result<UdpSocket, String> {
    UdpSocket::bind(("0.0.0.0", port)).map_err(|err| {
        format!("Não foi possível abrir a porta UDP {port}: {err}")
    })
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

fn run_session(
    config: RtpConfig,
    control: UdpSocket,
    data: UdpSocket,
    outgoing: Receiver<Vec<u8>>,
    on_midi: impl Fn(Vec<u8>),
    on_status: impl Fn(String),
    stop: Arc<AtomicBool>,
) {
    let ssrc = random_u32();
    let started = Instant::now();
    let mut peer: Option<Peer> = None;
    let mut last_sync = Instant::now() - Duration::from_secs(1);
    let mut buf = [0u8; 2048];
    on_status(format!(
        "RTP-MIDI {} escutando nas portas {}/{}",
        config.name,
        config.control_port,
        config.control_port.saturating_add(1)
    ));

    if !config.remote_host.trim().is_empty() {
        match resolve_peer(&config.remote_host, config.remote_port) {
            Ok(addr) => {
                let token = random_u32();
                let packet = invitation(CMD_IN, token, ssrc, &config.name);
                let _ = control.send_to(&packet, addr);
                peer = Some(Peer {
                    control: addr,
                    data: SocketAddr::new(addr.ip(), addr.port().saturating_add(1)),
                    token,
                    role: Role::Initiator,
                    control_ok: false,
                    data_ok: false,
                    synced: false,
                    seq: 1,
                    last_invite: Instant::now(),
                    invites: 1,
                });
                on_status(format!(
                    "RTP-MIDI {} convidou {}:{}",
                    config.name, config.remote_host, config.remote_port
                ));
            }
            Err(err) => on_status(err),
        }
    }

    while !stop.load(Ordering::SeqCst) {
        if let Ok((len, addr)) = control.recv_from(&mut buf) {
            handle_control(
                &buf[..len],
                addr,
                &control,
                &data,
                ssrc,
                &config.name,
                &mut peer,
                &on_status,
            );
        }
        if let Ok((len, addr)) = data.recv_from(&mut buf) {
            handle_data(
                &buf[..len],
                addr,
                &data,
                ssrc,
                &config.name,
                started,
                &mut peer,
                &on_midi,
                &on_status,
            );
        }

        if let Some(current) = peer.as_mut() {
            if current.role == Role::Initiator
                && !current.control_ok
                && current.invites < 12
                && current.last_invite.elapsed() >= Duration::from_secs(1)
            {
                let packet = invitation(CMD_IN, current.token, ssrc, &config.name);
                let _ = control.send_to(&packet, current.control);
                current.invites += 1;
                current.last_invite = Instant::now();
            }
            if current.role == Role::Initiator
                && current.control_ok
                && !current.data_ok
                && current.last_invite.elapsed() >= Duration::from_millis(400)
            {
                let packet = invitation(CMD_IN, current.token, ssrc, &config.name);
                let _ = data.send_to(&packet, current.data);
                current.last_invite = Instant::now();
            }
            if current.role == Role::Initiator
                && current.data_ok
                && last_sync.elapsed() >= Duration::from_millis(500)
                && (!current.synced || last_sync.elapsed() >= Duration::from_secs(15))
            {
                let packet = sync_packet(ssrc, 0, [clock_ticks(started), 0, 0]);
                let _ = data.send_to(&packet, current.data);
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
                    let _ = data.send_to(&packet, current.data);
                }
            }
        }
    }

    if let Some(current) = peer {
        let packet = invitation(CMD_BY, current.token, ssrc, "");
        let _ = control.send_to(&packet, current.control);
        let _ = data.send_to(&packet, current.data);
    }
}

fn handle_control(
    packet: &[u8],
    addr: SocketAddr,
    control: &UdpSocket,
    data: &UdpSocket,
    ssrc: u32,
    name: &str,
    peer: &mut Option<Peer>,
    on_status: &impl Fn(String),
) {
    let Some(command) = parse_command(packet) else {
        return;
    };
    match command.kind {
        CMD_IN => {
            if peer.as_ref().is_some_and(|current| current.data_ok) {
                let reject = invitation(CMD_NO, command.token, ssrc, "");
                let _ = control.send_to(&reject, addr);
                return;
            }
            let accept = invitation(CMD_OK, command.token, ssrc, name);
            let _ = control.send_to(&accept, addr);
            *peer = Some(Peer {
                control: addr,
                data: SocketAddr::new(addr.ip(), addr.port().saturating_add(1)),
                token: command.token,
                role: Role::Responder,
                control_ok: true,
                data_ok: false,
                synced: false,
                seq: 1,
                last_invite: Instant::now(),
                invites: 0,
            });
            on_status(format!("RTP-MIDI aceitou convite de {addr}"));
        }
        CMD_OK => {
            if let Some(current) = peer.as_mut() {
                if current.role == Role::Initiator && command.token == current.token {
                    current.control_ok = true;
                    current.control = addr;
                    let invite = invitation(CMD_IN, current.token, ssrc, name);
                    let _ = data.send_to(&invite, current.data);
                    current.last_invite = Instant::now();
                    on_status("RTP-MIDI: convite de controle aceito".into());
                }
            }
        }
        CMD_NO => on_status(format!("RTP-MIDI: convite recusado por {addr}")),
        CMD_BY => {
            *peer = None;
            on_status(format!("RTP-MIDI: sessão encerrada por {addr}"));
        }
        _ => {}
    }
}

fn handle_data(
    packet: &[u8],
    addr: SocketAddr,
    data: &UdpSocket,
    ssrc: u32,
    name: &str,
    started: Instant,
    peer: &mut Option<Peer>,
    on_midi: &impl Fn(Vec<u8>),
    on_status: &impl Fn(String),
) {
    if let Some(command) = parse_command(packet) {
        match command.kind {
            CMD_IN => {
                if let Some(current) = peer.as_mut() {
                    if command.token == current.token || current.role == Role::Responder {
                        let accept = invitation(CMD_OK, command.token, ssrc, name);
                        let _ = data.send_to(&accept, addr);
                        current.data = addr;
                        current.data_ok = true;
                        current.token = command.token;
                        on_status("RTP-MIDI: porta de dados aceita".into());
                    }
                }
            }
            CMD_OK => {
                if let Some(current) = peer.as_mut() {
                    if current.role == Role::Initiator && command.token == current.token {
                        current.data = addr;
                        current.data_ok = true;
                        let sync = sync_packet(ssrc, 0, [clock_ticks(started), 0, 0]);
                        let _ = data.send_to(&sync, addr);
                        on_status("RTP-MIDI: sessão de dados aberta".into());
                    }
                }
            }
            CMD_BY => {
                *peer = None;
                on_status("RTP-MIDI: sessão de dados encerrada".into());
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
                    let _ = data.send_to(&reply, addr);
                }
                1 if current.role == Role::Initiator => {
                    let reply = sync_packet(
                        ssrc,
                        2,
                        [sync.stamps[0], sync.stamps[1], clock_ticks(started)],
                    );
                    let _ = data.send_to(&reply, addr);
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

fn resolve_peer(host: &str, port: u16) -> Result<SocketAddr, String> {
    (host, port)
        .to_socket_addrs()
        .map_err(|err| format!("Endereço RTP-MIDI inválido {host}:{port}: {err}"))?
        .next()
        .ok_or_else(|| format!("Não achei o endereço RTP-MIDI {host}:{port}"))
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
}
