//! Abre as portas do grafo e copia cada mensagem pelos cabos.

use crate::bridge::{list_midi_inputs, list_midi_outputs, open_serial};
use crate::describe::describe_midi;
use crate::parser::{ParseEvent, SerialMidiParser};
use crate::patch::{route_message, NodeKind, SavedPatch};
use crate::rtp::{RtpConfig, RtpSession, RtpStatus};
use crate::settings::Settings;
use crate::transcription::TakeRecorder;
use crate::virtual_midi::{
    open_virtual_input, open_virtual_output, prepare_virtual_output_thread, VirtualOut,
};
use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use serialport::SerialPort;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Status(String),
    Debug(String),
    Activity(u64),
}

pub struct EngineConfig {
    pub patch: SavedPatch,
    pub settings: Settings,
    pub debug: Arc<AtomicBool>,
    pub live: Arc<Mutex<SavedPatch>>,
    pub take: Arc<Mutex<TakeRecorder>>,
}

pub struct Engine {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    _inputs: Vec<MidiInputConnection<()>>,
    _virtual_ins: Vec<crate::virtual_midi::VirtualIn>,
    events: Receiver<EngineEvent>,
    rtp: HashMap<u64, Arc<RtpSession>>,
    play_tx: Sender<Vec<u8>>,
    open_inputs: usize,
}

enum Sink {
    Midi(MidiOutputConnection),
    Virtual(VirtualOut),
    Serial(Arc<Mutex<Box<dyn SerialPort>>>),
    Rtp(Arc<RtpSession>),
}

impl Engine {
    pub fn start(config: EngineConfig) -> Result<Self, String> {
        let (events_tx, events_rx) = mpsc::channel();
        let (midi_tx, midi_rx) = mpsc::channel::<(u64, Vec<u8>)>();
        let (play_tx, play_rx) = mpsc::channel::<Vec<u8>>();
        let stop = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        let mut inputs = Vec::new();
        let mut virtual_ins = Vec::new();
        let mut rtp = HashMap::new();
        let mut sinks: HashMap<u64, Sink> = HashMap::new();
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut pending_virtual_outs: Vec<(u64, String)> = Vec::new();
        let mut threads = Vec::new();
        let mut serial_ports: HashMap<u64, Arc<Mutex<Box<dyn SerialPort>>>> = HashMap::new();
        let mut open_inputs = 0usize;

        for saved in &config.patch.nodes {
            let node = &saved.node;
            match node.kind {
                NodeKind::Serial => {
                    if !node.serial_open || node.port.is_empty() {
                        continue;
                    }
                    let mut settings = config.settings.clone();
                    settings.baud_rate = node.baud_rate;
                    match open_serial(&node.port, &settings) {
                        Ok(port) => {
                            let port = Arc::new(Mutex::new(port));
                            serial_ports.insert(node.id, port.clone());
                            sinks.insert(node.id, Sink::Serial(port.clone()));
                            open_inputs += 1;
                            let _ = events_tx.send(EngineEvent::Status(format!(
                                "{}: {} {} {} baud",
                                crate::i18n::t("Serial open", "Serial aberta", "Serial abierta"),
                                node.port,
                                crate::i18n::t("at", "a", "a"),
                                node.baud_rate
                            )));
                            #[cfg(target_os = "linux")]
                            {
                                let _ = crate::bridge::set_linux_low_latency(&node.port, true);
                            }
                            let reader_port = port;
                            let reader_tx = midi_tx.clone();
                            let reader_events = events_tx.clone();
                            let reader_stop = stop.clone();
                            let node_id = node.id;
                            let debug = config.debug.clone();
                            threads.push(thread::spawn(move || {
                                read_serial(
                                    node_id,
                                    reader_port,
                                    reader_tx,
                                    reader_events,
                                    reader_stop,
                                    started,
                                    debug,
                                );
                            }));
                        }
                        Err(err) => {
                            let _ = events_tx.send(EngineEvent::Status(err));
                        }
                    }
                }
                NodeKind::MidiIn => {
                    if node.port.is_empty() {
                        continue;
                    }
                    match open_midi_input(&node.port, node.id, midi_tx.clone(), events_tx.clone()) {
                        Ok(connection) => {
                            inputs.push(connection);
                            open_inputs += 1;
                            let _ = events_tx.send(EngineEvent::Status(format!(
                                "{}: {}",
                                crate::i18n::t("MIDI input open", "Entrada MIDI aberta", "Entrada MIDI abierta"),
                                node.port
                            )));
                        }
                        Err(err) => {
                            let _ = events_tx.send(EngineEvent::Status(err));
                        }
                    }
                }
                NodeKind::MidiOut => {
                    if node.port.is_empty() {
                        continue;
                    }
                    match open_midi_output(&node.port) {
                        Ok(connection) => {
                            sinks.insert(node.id, Sink::Midi(connection));
                            let _ = events_tx.send(EngineEvent::Status(format!(
                                "{}: {}",
                                crate::i18n::t("MIDI output open", "Saída MIDI aberta", "Salida MIDI abierta"),
                                node.port
                            )));
                        }
                        Err(err) => {
                            let _ = events_tx.send(EngineEvent::Status(err));
                        }
                    }
                }
                NodeKind::VirtualIn => {
                    let node_id = node.id;
                    let tx = midi_tx.clone();
                    let events = events_tx.clone();
                    match open_virtual_input(&node.name, move |message| {
                        let _ = events.send(EngineEvent::Activity(node_id));
                        let _ = tx.send((node_id, message.to_vec()));
                    }) {
                        Ok(connection) => {
                            virtual_ins.push(connection);
                            open_inputs += 1;
                            let _ = events_tx.send(EngineEvent::Status(format!(
                                "{}: {}",
                                crate::i18n::t("Virtual input created", "Entrada virtual criada", "Entrada virtual creada"),
                                node.name
                            )));
                        }
                        Err(err) => {
                            let _ = events_tx.send(EngineEvent::Status(err));
                        }
                    }
                }
                NodeKind::VirtualOut => {
                    // No Windows a porta WinRT precisa nascer na mesma thread que envia.
                    #[cfg(windows)]
                    pending_virtual_outs.push((node.id, node.name.clone()));
                    #[cfg(not(windows))]
                    match open_virtual_output(&node.name) {
                        Ok(connection) => {
                            sinks.insert(node.id, Sink::Virtual(connection));
                            let _ = events_tx.send(EngineEvent::Status(format!(
                                "{}: {}",
                                crate::i18n::t("Virtual output created", "Saída virtual criada", "Salida virtual creada"),
                                node.name
                            )));
                        }
                        Err(err) => {
                            let _ = events_tx.send(EngineEvent::Status(err));
                        }
                    }
                }
                NodeKind::Rtp => {
                    let node_id = node.id;
                    let tx = midi_tx.clone();
                    let events = events_tx.clone();
                    let status_events = events_tx.clone();
                    let remote_host = if node.rtp_invites() {
                        node.rtp_host.clone()
                    } else {
                        String::new()
                    };
                    match RtpSession::start(
                        RtpConfig {
                            name: node.name.clone(),
                            control_port: node.rtp_port,
                            remote_host,
                            remote_port: node.rtp_remote_port,
                        },
                        move |message| {
                            let _ = events.send(EngineEvent::Activity(node_id));
                            let _ = tx.send((node_id, message));
                        },
                        move |status| {
                            let _ = status_events.send(EngineEvent::Status(format!(
                                "RTP-MIDI {node_id}: {}",
                                status.label()
                            )));
                        },
                    ) {
                        Ok(session) => {
                            let session = Arc::new(session);
                            sinks.insert(node.id, Sink::Rtp(session.clone()));
                            rtp.insert(node.id, session);
                        }
                        Err(err) => {
                            let _ = events_tx.send(EngineEvent::Status(err));
                        }
                    }
                }
            }
        }

        let router_stop = stop.clone();
        let live = config.live.clone();
        let debug = config.debug.clone();
        let take = config.take.clone();
        let router_events = events_tx.clone();
        threads.push(thread::spawn(move || {
            #[cfg(windows)]
            if let Err(err) = prepare_virtual_output_thread() {
                let _ = router_events.send(EngineEvent::Status(err));
            }
            #[cfg(windows)]
            for (id, name) in pending_virtual_outs {
                match open_virtual_output(&name) {
                    Ok(connection) => {
                        sinks.insert(id, Sink::Virtual(connection));
                        let _ = router_events.send(EngineEvent::Status(format!(
                            "{}: {name}",
                            crate::i18n::t("Virtual output created", "Saída virtual criada", "Salida virtual creada")
                        )));
                    }
                    Err(err) => {
                        let _ = router_events.send(EngineEvent::Status(err));
                    }
                }
            }
            #[cfg(not(windows))]
            let _ = (&pending_virtual_outs, prepare_virtual_output_thread);
            while !router_stop.load(Ordering::SeqCst) {
                while let Ok(message) = play_rx.try_recv() {
                    for sink in sinks.values_mut() {
                        let _ = deliver(sink, &message);
                    }
                }
                match midi_rx.recv_timeout(Duration::from_millis(2)) {
                    Ok((from, message)) => {
                        if let Ok(mut take) = take.lock() {
                            take.capture(&message);
                        }
                        let patch = live.lock().map(|patch| patch.clone()).unwrap_or_default();
                        if debug.load(Ordering::Relaxed) {
                            let _ = router_events.send(EngineEvent::Debug(format!(
                                "{} {from}: {}  [{}]",
                                crate::i18n::t("node", "nó", "nodo"),
                                describe_midi(&message),
                                hex_bytes(&message)
                            )));
                        }
                        for (dest, mapped) in route_message(from, &message, &patch) {
                            if let Some(sink) = sinks.get_mut(&dest) {
                                if deliver(sink, &mapped) {
                                    let _ = router_events.send(EngineEvent::Activity(dest));
                                    if debug.load(Ordering::Relaxed) && mapped != message {
                                        let _ = router_events.send(EngineEvent::Debug(format!(
                                            "{} {dest}: {}  [{}]",
                                            crate::i18n::t("node", "nó", "nodo"),
                                            describe_midi(&mapped),
                                            hex_bytes(&mapped)
                                        )));
                                    }
                                }
                            }
                        }
                        let _ = router_events.send(EngineEvent::Activity(from));
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            // Entrega o que a reprodução ainda enfileirou, inclusive o corte das notas.
            while let Ok(message) = play_rx.try_recv() {
                for sink in sinks.values_mut() {
                    let _ = deliver(sink, &message);
                }
            }
        }));

        let _ = (list_midi_inputs, list_midi_outputs, serial_ports);

        Ok(Self {
            stop,
            threads,
            _inputs: inputs,
            _virtual_ins: virtual_ins,
            events: events_rx,
            rtp,
            play_tx,
            open_inputs,
        })
    }

    pub fn has_open_input(&self) -> bool {
        self.open_inputs > 0 || self.rtp.values().any(|session| session.ports_open())
    }

    pub fn playback_sender(&self) -> Sender<Vec<u8>> {
        self.play_tx.clone()
    }

    pub fn poll(&self) -> Vec<EngineEvent> {
        self.events.try_iter().collect()
    }

    pub fn rtp_status(&self, id: u64) -> Option<RtpStatus> {
        self.rtp.get(&id).map(|session| session.status())
    }

    pub fn reconfigure_rtp(&self, id: u64, config: RtpConfig) -> bool {
        let Some(session) = self.rtp.get(&id) else {
            return false;
        };
        session.reconfigure(config);
        true
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn deliver(sink: &mut Sink, message: &[u8]) -> bool {
    match sink {
        Sink::Midi(connection) => connection.send(message).is_ok(),
        Sink::Virtual(connection) => connection.send(message).is_ok(),
        Sink::Serial(port) => {
            if let Ok(mut port) = port.lock() {
                port.write_all(message).is_ok() && port.flush().is_ok()
            } else {
                false
            }
        }
        Sink::Rtp(session) => {
            session.send(message);
            true
        }
    }
}

fn read_serial(
    node_id: u64,
    serial: Arc<Mutex<Box<dyn SerialPort>>>,
    midi_tx: Sender<(u64, Vec<u8>)>,
    events: Sender<EngineEvent>,
    stop: Arc<AtomicBool>,
    started: Instant,
    debug: Arc<AtomicBool>,
) {
    let mut parser = SerialMidiParser::new();
    let mut buf = [0u8; 256];
    while !stop.load(Ordering::SeqCst) {
        let read = {
            let mut port = match serial.lock() {
                Ok(port) => port,
                Err(_) => break,
            };
            port.read(&mut buf)
        };
        match read {
            Ok(0) => thread::sleep(Duration::from_millis(2)),
            Ok(count) => {
                let _ = events.send(EngineEvent::Activity(node_id));
                for event in parser.push_bytes(&buf[..count]) {
                    match event {
                        ParseEvent::Midi(message) => {
                            let _ = midi_tx.send((node_id, message));
                        }
                        ParseEvent::DebugText(text) => {
                            let _ = events.send(EngineEvent::Status(format!(
                                "{}: {text}",
                                crate::i18n::t("Serial says", "Serial diz", "La serial dice")
                            )));
                        }
                        ParseEvent::Warning(text) => {
                            let _ = events.send(EngineEvent::Status(text));
                        }
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {}
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2));
            }
            Err(err) => {
                let _ = events.send(EngineEvent::Status(format!(
                    "{}: {err}",
                    crate::i18n::t("Serial read error", "Erro de leitura serial", "Error de lectura serial")
                )));
                break;
            }
        }
    }
    let _ = (started, debug);
}

fn open_midi_input(
    name: &str,
    node_id: u64,
    midi_tx: Sender<(u64, Vec<u8>)>,
    events: Sender<EngineEvent>,
) -> Result<MidiInputConnection<()>, String> {
    let mut input = MidiInput::new("midi-maestro-in").map_err(|err| err.to_string())?;
    input.ignore(midir::Ignore::None);
    let port = input
        .ports()
        .into_iter()
        .find(|port| input.port_name(port).ok().as_deref() == Some(name))
        .ok_or_else(|| {
            format!(
                "{}: {name}",
                crate::i18n::t(
                    "MIDI input port not found",
                    "Porta MIDI de entrada não encontrada",
                    "No se encontró el puerto de entrada MIDI",
                )
            )
        })?;
    input
        .connect(
            &port,
            "midi-maestro-in",
            move |_stamp, message, _| {
                let _ = events.send(EngineEvent::Activity(node_id));
                let _ = midi_tx.send((node_id, message.to_vec()));
            },
            (),
        )
        .map_err(|err| err.to_string())
}

fn open_midi_output(name: &str) -> Result<MidiOutputConnection, String> {
    let output = MidiOutput::new("midi-maestro-out").map_err(|err| err.to_string())?;
    let port = output
        .ports()
        .into_iter()
        .find(|port| output.port_name(port).ok().as_deref() == Some(name))
        .ok_or_else(|| {
            format!(
                "{}: {name}",
                crate::i18n::t(
                    "MIDI output port not found",
                    "Porta MIDI de saída não encontrada",
                    "No se encontró el puerto de salida MIDI",
                )
            )
        })?;
    output
        .connect(&port, "midi-maestro-out")
        .map_err(|err| err.to_string())
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Mantém regras e cabos visíveis para o roteador enquanto a interface edita o grafo.
pub fn publish_live(live: &Arc<Mutex<SavedPatch>>, patch: &SavedPatch) {
    if let Ok(mut slot) = live.lock() {
        *slot = patch.clone();
    }
}
