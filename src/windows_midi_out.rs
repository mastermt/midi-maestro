//! Saída MIDI virtual no Windows, sem depender do loopMIDI.
//!
//! O Windows MIDI Services cria um par de portas em laço. O programa envia
//! pela ponta interna; os outros aplicativos abrem a ponta com o nome do nó.

use crate::midi2_bindings::Windows::Devices::Midi2::Transports::Loopback::{
    MidiLoopbackCreationConfig, MidiLoopbackEndpointDefinition, MidiLoopbackManager,
    MidiLoopbackRemovalConfig,
};
use crate::midi2_bindings::Windows::Devices::Midi2::{
    MidiApi, MidiClock, MidiEndpointConnection, MidiSession,
};
use crate::ump::midi1_to_ump;
use std::sync::atomic::{AtomicU64, Ordering};
use windows_core::HSTRING;
use windows_sys::Win32::System::Com::CoInitializeEx;

const MINIMUM_WINDOWS_BUILD: u32 = 26200;
const COINIT_MULTITHREADED: u32 = 0x0;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;
const WINMM_NAME_LIMIT: usize = 31;

static HOST_NAMES: AtomicU64 = AtomicU64::new(1);

pub struct LoopbackOut {
    session: MidiSession,
    connection: MidiEndpointConnection,
    association: windows_core::GUID,
}

impl LoopbackOut {
    pub fn send(&self, message: &[u8]) -> Result<(), String> {
        let packets = midi1_to_ump(message).map_err(|err| err.to_string())?;
        let timestamp = MidiClock::TimestampConstantSendImmediately().unwrap_or(0);
        for packet in packets {
            let result = if packet.len == 1 {
                self.connection
                    .SendSingleMessageWords(timestamp, packet.words[0])
            } else {
                self.connection
                    .SendSingleMessageWords2(timestamp, packet.words[0], packet.words[1])
            };
            let sent = crate::midi2_bindings::Windows::Devices::Midi2::MidiEndpointConnection::SendMessageSucceeded(result)
                .unwrap_or(false);
            if !sent {
                return Err(crate::i18n::t(
                    "Windows MIDI Services refused the send",
                    "o Windows MIDI Services recusou o envio",
                    "Windows MIDI Services rechazó el envío",
                )
                .into());
            }
        }
        Ok(())
    }
}

impl Drop for LoopbackOut {
    fn drop(&mut self) {
        self.session
            .DisconnectEndpointConnection(self.connection.ConnectionId());
        if let Ok(removal) = MidiLoopbackRemovalConfig::CreateInstance(self.association) {
            let _ = MidiLoopbackManager::RemoveTransientLoopback(&removal);
        }
        let _ = self.session.Close();
    }
}

pub fn service_available() -> bool {
    prepare().is_ok()
}

/// O envio e o fechamento da porta acontecem na thread do roteador.
pub fn prepare_thread() -> Result<(), String> {
    ensure_com()
}

pub fn open_output(name: &str) -> Result<LoopbackOut, String> {
    prepare()?;
    let visible = winmm_name(name);
    let host = host_name(&visible);
    let host_def = MidiLoopbackEndpointDefinition::CreateInstance(&HSTRING::from(host.as_str()))
        .map_err(|err| {
            format!(
                "{}: {err}",
                crate::i18n::t(
                    "could not describe the virtual output",
                    "não foi possível descrever a saída virtual",
                    "no se pudo describir la salida virtual",
                )
            )
        })?;
    let visible_def =
        MidiLoopbackEndpointDefinition::CreateInstance(&HSTRING::from(visible.as_str()))
            .map_err(|err| {
                format!(
                    "{}: {err}",
                    crate::i18n::t(
                        "could not describe the virtual output",
                        "não foi possível descrever a saída virtual",
                        "no se pudo describir la salida virtual",
                    )
                )
            })?;
    let config = MidiLoopbackCreationConfig::CreateInstance(&host_def, &visible_def)
        .map_err(|err| {
            format!(
                "{}: {err}",
                crate::i18n::t(
                    "could not prepare the virtual output",
                    "não foi possível preparar a saída virtual",
                    "no se pudo preparar la salida virtual",
                )
            )
        })?;
    let response = MidiLoopbackManager::CreateTransientLoopback(&config)
        .map_err(|err| {
            format!(
                "{}: {err}",
                crate::i18n::t(
                    "Windows MIDI Services refused the virtual output",
                    "o Windows MIDI Services recusou a saída virtual",
                    "Windows MIDI Services rechazó la salida virtual",
                )
            )
        })?
        .ok_or_else(|| {
            crate::i18n::t(
                "Windows MIDI Services did not create the virtual output",
                "o Windows MIDI Services não criou a saída virtual",
                "Windows MIDI Services no creó la salida virtual",
            )
            .to_string()
        })?;
    let association = config.AssociationId();
    if !response.Success() {
        remove_loopback(association);
        return Err(crate::i18n::t(
            "Windows MIDI Services did not create the virtual output",
            "o Windows MIDI Services não criou a saída virtual",
            "Windows MIDI Services no creó la salida virtual",
        )
        .into());
    }
    match connect_loopback(&response, association, &visible) {
        Ok(port) => Ok(port),
        Err(err) => {
            remove_loopback(association);
            Err(err)
        }
    }
}

fn connect_loopback(
    response: &crate::midi2_bindings::Windows::Devices::Midi2::Transports::Loopback::MidiLoopbackCreationResponse,
    association: windows_core::GUID,
    visible: &str,
) -> Result<LoopbackOut, String> {
    let entry = response
        .CreatedLoopbackEntry()
        .ok_or_else(|| {
            crate::i18n::t(
                "the virtual output was created without both ends",
                "a saída virtual foi criada sem as duas pontas",
                "la salida virtual se creó sin los dos extremos",
            )
            .to_string()
        })?;
    let host_end = entry
        .EndpointA()
        .ok_or_else(|| {
            crate::i18n::t(
                "the virtual output was left without the internal end",
                "a saída virtual ficou sem a ponta interna",
                "la salida virtual quedó sin el extremo interno",
            )
            .to_string()
        })?;
    let session = MidiSession::Create(&HSTRING::from("MIDI Maestro"))
        .map_err(|err| {
            format!(
                "{}: {err}",
                crate::i18n::t(
                    "could not open the MIDI session",
                    "não foi possível abrir a sessão MIDI",
                    "no se pudo abrir la sesión MIDI",
                )
            )
        })?
        .ok_or_else(|| {
            crate::i18n::t(
                "Windows MIDI Services refused the session",
                "o Windows MIDI Services recusou a sessão",
                "Windows MIDI Services rechazó la sesión",
            )
            .to_string()
        })?;
    let connection = session
        .CreateEndpointConnection(&host_end.EndpointDeviceId())
        .ok_or_else(|| {
            let _ = session.Close();
            crate::i18n::t(
                "could not connect the virtual output",
                "não foi possível ligar a saída virtual",
                "no se pudo conectar la salida virtual",
            )
            .to_string()
        })?;
    if !connection.Open() {
        session.DisconnectEndpointConnection(connection.ConnectionId());
        let _ = session.Close();
        return Err(format!(
            "{} {visible}",
            crate::i18n::t(
                "could not open the virtual output",
                "não foi possível abrir a saída virtual",
                "no se pudo abrir la salida virtual",
            )
        ));
    }
    Ok(LoopbackOut {
        session,
        connection,
        association,
    })
}

fn remove_loopback(association: windows_core::GUID) {
    if let Ok(removal) = MidiLoopbackRemovalConfig::CreateInstance(association) {
        let _ = MidiLoopbackManager::RemoveTransientLoopback(&removal);
    }
}

fn prepare() -> Result<(), String> {
    ensure_com()?;
    match windows_build() {
        Some(build) if build >= MINIMUM_WINDOWS_BUILD => {}
        Some(_) => {
            return Err(crate::i18n::t(
                "virtual output without loopMIDI needs Windows 11 25H2 or later",
                "a saída virtual sem loopMIDI pede o Windows 11 25H2 ou mais recente",
                "la salida virtual sin loopMIDI requiere Windows 11 25H2 o posterior",
            )
            .into());
        }
        None => {
            return Err(crate::i18n::t(
                "could not read the Windows version",
                "não foi possível ler a versão do Windows",
                "no se pudo leer la versión de Windows",
            )
            .into())
        }
    }
    match MidiApi::EnsureServiceAvailable() {
        Ok(true) => {}
        Ok(false) => {
            return Err(crate::i18n::t(
                "Windows MIDI Services is installed, but the MIDI service is not active",
                "o Windows MIDI Services está instalado, mas o serviço MIDI não está ativo",
                "Windows MIDI Services está instalado, pero el servicio MIDI no está activo",
            )
            .into());
        }
        Err(_) => {
            return Err(crate::i18n::t(
                "this Windows does not offer Windows MIDI Services yet",
                "este Windows ainda não oferece o Windows MIDI Services",
                "este Windows todavía no ofrece Windows MIDI Services",
            )
            .into());
        }
    }
    match MidiLoopbackManager::IsTransportAvailable() {
        Ok(true) => Ok(()),
        Ok(false) => Err(crate::i18n::t(
            "the Windows MIDI Services loopback port transport is off",
            "o transporte de portas em laço do Windows MIDI Services está desligado",
            "el transporte de puertos en bucle de Windows MIDI Services está apagado",
        )
        .into()),
        Err(_) => Err(crate::i18n::t(
            "could not query the Windows MIDI Services loopback ports",
            "não foi possível consultar as portas em laço do Windows MIDI Services",
            "no se pudieron consultar los puertos en bucle de Windows MIDI Services",
        )
        .into()),
    }
}

fn ensure_com() -> Result<(), String> {
    let result = unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED) };
    if result >= 0 || result == RPC_E_CHANGED_MODE {
        Ok(())
    } else {
        Err(crate::i18n::t(
            "could not start COM for the virtual output",
            "não foi possível iniciar o COM para a saída virtual",
            "no se pudo iniciar COM para la salida virtual",
        )
        .into())
    }
}

fn windows_build() -> Option<u32> {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    let status = unsafe { RtlGetVersion(&mut info) };
    if status >= 0 && info.dwMajorVersion == 10 {
        Some(info.dwBuildNumber)
    } else {
        None
    }
}

fn winmm_name(name: &str) -> String {
    let trimmed = name.trim();
    let source = if trimmed.is_empty() {
        "MIDI Maestro Out"
    } else {
        trimmed
    };
    source.chars().take(WINMM_NAME_LIMIT).collect()
}

fn host_name(visible: &str) -> String {
    let serial = HOST_NAMES.fetch_add(1, Ordering::Relaxed);
    let mut host = format!("MM{serial}");
    if host.eq_ignore_ascii_case(visible) {
        host.push('x');
    }
    host
}
