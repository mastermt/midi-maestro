//! Encaminhamento bidirecional entre a porta serial e as portas MIDI.

use crate::describe::describe_midi;
use crate::parser::{ParseEvent, SerialMidiParser};
use crate::settings::{FlowControl, Parity, Settings};
use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use serialport::{DataBits, SerialPort};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum BridgeEvent {
    Status(String),
    Debug(String),
    SerialActivity,
    MidiInActivity,
    MidiOutActivity,
}

pub struct BridgeConfig {
    pub serial_port: Option<String>,
    pub midi_in: Option<String>,
    pub midi_out: Option<String>,
    pub settings: Settings,
    /// Pode ser alterado enquanto a ponte está ligada.
    pub debug: Arc<AtomicBool>,
}

pub struct Bridge {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    _midi_in: Option<MidiInputConnection<()>>,
    events: Receiver<BridgeEvent>,
}

impl Bridge {
    pub fn start(config: BridgeConfig) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let started = Instant::now();
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();

        let serial = if let Some(name) = config.serial_port.as_deref().filter(|name| !name.is_empty())
        {
            Some(open_serial(name, &config.settings)?)
        } else {
            None
        };
        let serial = serial.map(|port| Arc::new(Mutex::new(port)));

        if let Some(port) = serial.as_ref() {
            let _ = tx.send(BridgeEvent::Status(stamp(
                started,
                &format!(
                    "Porta serial aberta em {} baud",
                    config.settings.baud_rate
                ),
            )));
            #[cfg(target_os = "linux")]
            if let Some(name) = config.serial_port.as_deref() {
                match set_linux_low_latency(name, true) {
                    Ok(true) => {
                        let _ = tx.send(BridgeEvent::Debug(stamp(
                            started,
                            "Porta serial em modo de baixa latência",
                        )));
                    }
                    Ok(false) => {}
                    Err(err) => {
                        let _ = tx.send(BridgeEvent::Status(stamp(started, &err)));
                    }
                }
            }
            let _ = port;
        }

        let midi_out = if let Some(name) = config.midi_out.as_deref().filter(|name| !name.is_empty())
        {
            Some(Arc::new(Mutex::new(open_midi_out(name)?)))
        } else {
            None
        };

        if let (Some(serial_port), Some(_)) = (serial.clone(), config.serial_port.as_ref()) {
            let tx = tx.clone();
            let stop = stop.clone();
            let midi_out = midi_out.clone();
            let debug = config.debug.clone();
            threads.push(thread::spawn(move || {
                serial_reader(serial_port, midi_out, tx, stop, started, debug);
            }));
        }

        let midi_in = if let Some(name) = config.midi_in.as_deref().filter(|name| !name.is_empty()) {
            Some(open_midi_in(
                name,
                serial.clone(),
                tx.clone(),
                started,
                config.debug.clone(),
            )?)
        } else {
            None
        };

        let _ = tx.send(BridgeEvent::Status(stamp(
            started,
            "Ponte serial ↔ MIDI iniciada",
        )));

        Ok(Self {
            stop,
            threads,
            _midi_in: midi_in,
            events: rx,
        })
    }

    pub fn poll(&self) -> Vec<BridgeEvent> {
        self.events.try_iter().collect()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn serial_reader(
    serial: Arc<Mutex<Box<dyn SerialPort>>>,
    midi_out: Option<Arc<Mutex<MidiOutputConnection>>>,
    tx: Sender<BridgeEvent>,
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
                let _ = tx.send(BridgeEvent::SerialActivity);
                for event in parser.push_bytes(&buf[..count]) {
                    match event {
                        ParseEvent::Midi(message) => {
                            if debug.load(Ordering::Relaxed) {
                                let _ = tx.send(BridgeEvent::Debug(stamp(
                                    started,
                                    &format!(
                                        "Serial → MIDI: {}  [{}]",
                                        describe_midi(&message),
                                        hex_bytes(&message)
                                    ),
                                )));
                            }
                            if let Some(output) = midi_out.as_ref() {
                                if let Ok(mut connection) = output.lock() {
                                    if connection.send(&message).is_ok() {
                                        let _ = tx.send(BridgeEvent::MidiOutActivity);
                                    }
                                }
                            }
                        }
                        ParseEvent::DebugText(text) => {
                            let _ = tx.send(BridgeEvent::Status(stamp(
                                started,
                                &format!("Serial diz: {text}"),
                            )));
                        }
                        ParseEvent::Warning(text) => {
                            let _ = tx.send(BridgeEvent::Status(stamp(started, &text)));
                        }
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {}
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2));
            }
            Err(err) => {
                let _ = tx.send(BridgeEvent::Status(stamp(
                    started,
                    &format!("Erro de leitura serial: {err}"),
                )));
                break;
            }
        }
    }
}

fn open_serial(name: &str, settings: &Settings) -> Result<Box<dyn SerialPort>, String> {
    let data_bits = match settings.data_bits {
        5 => DataBits::Five,
        6 => DataBits::Six,
        7 => DataBits::Seven,
        _ => DataBits::Eight,
    };
    let parity = match settings.parity {
        Parity::None => serialport::Parity::None,
        Parity::Odd => serialport::Parity::Odd,
        Parity::Even => serialport::Parity::Even,
    };
    let stop_bits = if settings.stop_bits == 2 {
        serialport::StopBits::Two
    } else {
        serialport::StopBits::One
    };
    let flow = match settings.flow_control {
        FlowControl::None => serialport::FlowControl::None,
        FlowControl::Hardware => serialport::FlowControl::Hardware,
        FlowControl::Software => serialport::FlowControl::Software,
    };

    serialport::new(name, settings.baud_rate)
        .data_bits(data_bits)
        .parity(parity)
        .stop_bits(stop_bits)
        .flow_control(flow)
        .timeout(Duration::from_millis(20))
        .open()
        .map_err(|err| format!("Não foi possível abrir {name}: {err}"))
}

fn open_midi_out(name: &str) -> Result<MidiOutputConnection, String> {
    let output = MidiOutput::new("Serial->MIDI").map_err(|err| err.to_string())?;
    let port = output
        .ports()
        .into_iter()
        .find(|port| output.port_name(port).ok().as_deref() == Some(name))
        .ok_or_else(|| format!("Porta MIDI de saída não encontrada: {name}"))?;
    output
        .connect(&port, "serial-midi-out")
        .map_err(|err| err.to_string())
}

fn open_midi_in(
    name: &str,
    serial: Option<Arc<Mutex<Box<dyn SerialPort>>>>,
    tx: Sender<BridgeEvent>,
    started: Instant,
    debug: Arc<AtomicBool>,
) -> Result<MidiInputConnection<()>, String> {
    let mut input = MidiInput::new("MIDI->Serial").map_err(|err| err.to_string())?;
    input.ignore(midir::Ignore::None);
    let port = input
        .ports()
        .into_iter()
        .find(|port| input.port_name(port).ok().as_deref() == Some(name))
        .ok_or_else(|| format!("Porta MIDI de entrada não encontrada: {name}"))?;

    input
        .connect(
            &port,
            "serial-midi-in",
            move |_stamp, message, _| {
                let _ = tx.send(BridgeEvent::MidiInActivity);
                if debug.load(Ordering::Relaxed) {
                    let _ = tx.send(BridgeEvent::Debug(stamp(
                        started,
                        &format!(
                            "MIDI → serial: {}  [{}]",
                            describe_midi(message),
                            hex_bytes(message)
                        ),
                    )));
                }
                if let Some(serial) = serial.as_ref() {
                    if let Ok(mut port) = serial.lock() {
                        if port.write_all(message).is_ok() {
                            let _ = port.flush();
                            let _ = tx.send(BridgeEvent::SerialActivity);
                        }
                    }
                }
            },
            (),
        )
        .map_err(|err| err.to_string())
}

pub fn list_serial_ports() -> Vec<String> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|port| port.port_name)
        .collect()
}

pub fn list_midi_inputs() -> Result<Vec<String>, String> {
    let input = MidiInput::new("serial-midi-scan-in").map_err(|err| err.to_string())?;
    Ok(input
        .ports()
        .iter()
        .filter_map(|port| input.port_name(port).ok())
        .collect())
}

pub fn list_midi_outputs() -> Result<Vec<String>, String> {
    let output = MidiOutput::new("serial-midi-scan-out").map_err(|err| err.to_string())?;
    Ok(output
        .ports()
        .iter()
        .filter_map(|port| output.port_name(port).ok())
        .collect())
}

fn stamp(started: Instant, message: &str) -> String {
    format!("+{:.3}  {message}", started.elapsed().as_secs_f32())
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(target_os = "linux")]
const TIOCGSERIAL: libc::c_ulong = 0x541E;
#[cfg(target_os = "linux")]
const TIOCSSERIAL: libc::c_ulong = 0x541F;
#[cfg(target_os = "linux")]
const ASYNC_LOW_LATENCY: libc::c_int = 1 << 13;

#[cfg(target_os = "linux")]
#[repr(C)]
struct SerialStruct {
    type_: libc::c_int,
    line: libc::c_int,
    port: libc::c_uint,
    irq: libc::c_int,
    flags: libc::c_int,
    xmit_fifo_size: libc::c_int,
    custom_divisor: libc::c_int,
    baud_base: libc::c_int,
    close_delay: libc::c_ushort,
    io_type: libc::c_char,
    reserved_char: [libc::c_char; 1],
    hub6: libc::c_int,
    closing_wait: libc::c_ushort,
    closing_wait2: libc::c_ushort,
    iomem_base: *mut libc::c_uchar,
    iomem_reg_shift: libc::c_ushort,
    port_high: libc::c_uint,
    iomap_base: libc::c_ulong,
}

#[cfg(target_os = "linux")]
fn set_linux_low_latency(port_name: &str, enable: bool) -> Result<bool, String> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let path = CString::new(std::ffi::OsStr::new(port_name).as_bytes())
        .map_err(|_| "nome de porta serial inválido".to_string())?;
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK);
        if fd < 0 {
            return Err(format!(
                "Não foi possível ajustar a latência de {port_name}"
            ));
        }
        let mut info: SerialStruct = std::mem::zeroed();
        if libc::ioctl(fd, TIOCGSERIAL, &mut info) != 0 {
            libc::close(fd);
            return Ok(false);
        }
        let already = (info.flags & ASYNC_LOW_LATENCY) != 0;
        if already == enable {
            libc::close(fd);
            return Ok(false);
        }
        if enable {
            info.flags |= ASYNC_LOW_LATENCY;
        } else {
            info.flags &= !ASYNC_LOW_LATENCY;
        }
        let ok = libc::ioctl(fd, TIOCSSERIAL, &info) == 0;
        libc::close(fd);
        if ok {
            Ok(true)
        } else {
            Ok(false)
        }
    }
}
