//! Portas MIDI virtuais criadas pelo próprio programa.
//!
//! No Linux e no macOS o sistema cria a porta. No Windows, a saída virtual
//! usa o Windows MIDI Services e não depende do loopMIDI. A entrada virtual
//! no Windows ainda pede o driver teVirtualMIDI, que o loopMIDI instala.

use midir::{MidiInputConnection, MidiOutputConnection};

/// Prepara a thread que envia e fecha a saída virtual no Windows.
pub fn prepare_virtual_output_thread() -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_midi_out::prepare_thread()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

pub fn virtual_ports_available() -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        true
    }
    #[cfg(windows)]
    {
        windows_midi_out::service_available() || windows_driver::driver_present()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        false
    }
}

pub fn virtual_output_help() -> &'static str {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        crate::i18n::t(
            "This virtual output appears in other programs while routing is on.",
            "Esta saída virtual aparece nos outros programas enquanto o roteamento estiver ligado.",
            "Esta salida virtual aparece en los otros programas mientras el enrutado esté activo.",
        )
    }
    #[cfg(windows)]
    {
        crate::i18n::t(
            "This virtual output appears in other programs. On Windows it does not depend on loopMIDI.",
            "Esta saída virtual aparece nos outros programas. No Windows ela não depende do loopMIDI.",
            "Esta salida virtual aparece en los otros programas. En Windows no depende de loopMIDI.",
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        crate::i18n::t(
            "This system does not create a virtual MIDI port.",
            "Este sistema não cria porta MIDI virtual.",
            "Este sistema no crea un puerto MIDI virtual.",
        )
    }
}

pub fn virtual_port_help() -> &'static str {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        crate::i18n::t(
            "This virtual port appears in other programs while routing is on.",
            "Esta porta virtual aparece nos outros programas enquanto o roteamento estiver ligado.",
            "Este puerto virtual aparece en los otros programas mientras el enrutado esté activo.",
        )
    }
    #[cfg(windows)]
    {
        crate::i18n::t(
            "On Windows, virtual input still needs loopMIDI. Without it, create the port in loopMIDI and choose it on a regular MIDI node.",
            "No Windows, a entrada virtual ainda precisa do loopMIDI. Sem ele, crie a porta no loopMIDI e escolha-a num nó MIDI comum.",
            "En Windows, la entrada virtual todavía necesita loopMIDI. Sin él, cree el puerto en loopMIDI y elíjalo en un nodo MIDI común.",
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        crate::i18n::t(
            "This system does not create a virtual MIDI port.",
            "Este sistema não cria porta MIDI virtual.",
            "Este sistema no crea un puerto MIDI virtual.",
        )
    }
}

pub enum VirtualIn {
    Midir(MidiInputConnection<()>),
    #[cfg(windows)]
    Driver(windows_driver::DriverPort),
}

pub enum VirtualOut {
    Midir(MidiOutputConnection),
    #[cfg(windows)]
    Loopback(windows_midi_out::LoopbackOut),
    #[cfg(windows)]
    Driver(windows_driver::DriverPort),
}

impl VirtualOut {
    pub fn send(&mut self, message: &[u8]) -> Result<(), String> {
        match self {
            Self::Midir(connection) => connection.send(message).map_err(|err| err.to_string()),
            #[cfg(windows)]
            Self::Loopback(port) => port.send(message),
            #[cfg(windows)]
            Self::Driver(port) => port.send(message),
        }
    }
}

pub fn open_virtual_input(
    name: &str,
    callback: impl FnMut(&[u8]) + Send + 'static,
) -> Result<VirtualIn, String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use midir::ext::VirtualInput;
        let mut input = midir::MidiInput::new("midi-maestro-virtual-in").map_err(|err| err.to_string())?;
        input.ignore(midir::Ignore::None);
        let mut callback = callback;
        let connection = input
            .create_virtual(
                name,
                move |_stamp, message, _| callback(message),
                (),
            )
            .map_err(|err| err.to_string())?;
        Ok(VirtualIn::Midir(connection))
    }
    #[cfg(windows)]
    {
        windows_driver::open_input(name, callback).map(VirtualIn::Driver)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (name, callback);
        Err(virtual_port_help().into())
    }
}

pub fn open_virtual_output(name: &str) -> Result<VirtualOut, String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use midir::ext::VirtualOutput;
        let output =
            midir::MidiOutput::new("midi-maestro-virtual-out").map_err(|err| err.to_string())?;
        let connection = output
            .create_virtual(name)
            .map_err(|err| err.to_string())?;
        Ok(VirtualOut::Midir(connection))
    }
    #[cfg(windows)]
    {
        match windows_midi_out::open_output(name) {
            Ok(port) => Ok(VirtualOut::Loopback(port)),
            Err(service_error) => match windows_driver::open_output(name) {
                Ok(port) => Ok(VirtualOut::Driver(port)),
                Err(driver_error) => Err(format!("{service_error} {driver_error}")),
            },
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = name;
        Err(virtual_port_help().into())
    }
}

#[cfg(windows)]
use crate::windows_midi_out;

#[cfg(windows)]
mod windows_driver {
    use std::ffi::c_void;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    const PARSE_RX: u32 = 1;
    const PARSE_TX: u32 = 2;
    const RX_ONLY: u32 = 4;
    const TX_ONLY: u32 = 8;

    type MidiCallback = unsafe extern "system" fn(*mut c_void, *mut u8, u32, usize);
    type CreatePort = unsafe extern "system" fn(*const u16, Option<MidiCallback>, usize, u32, u32) -> *mut c_void;
    type ClosePort = unsafe extern "system" fn(*mut c_void);
    type SendData = unsafe extern "system" fn(*mut c_void, *const u8, u32) -> i32;

    struct Api {
        module: HMODULE,
        create: CreatePort,
        close: ClosePort,
        send: SendData,
    }

    // O driver permanece carregado enquanto a porta existir.
    unsafe impl Send for Api {}

    pub struct DriverPort {
        api: Api,
        handle: *mut c_void,
        _callback: Option<Box<Mutex<Box<dyn FnMut(&[u8]) + Send>>>>,
    }

    unsafe impl Send for DriverPort {}

    impl DriverPort {
        pub fn send(&self, message: &[u8]) -> Result<(), String> {
            let ok = unsafe { (self.api.send)(self.handle, message.as_ptr(), message.len() as u32) };
            if ok == 0 {
                Err(crate::i18n::t(
                    "the virtual port driver refused the send",
                    "o driver da porta virtual recusou o envio",
                    "el controlador del puerto virtual rechazó el envío",
                )
                .into())
            } else {
                Ok(())
            }
        }
    }

    impl Drop for DriverPort {
        fn drop(&mut self) {
            unsafe {
                (self.api.close)(self.handle);
                FreeLibrary(self.api.module);
            }
        }
    }

    pub fn driver_present() -> bool {
        load_api().is_ok()
    }

    pub fn open_input(
        name: &str,
        callback: impl FnMut(&[u8]) + Send + 'static,
    ) -> Result<DriverPort, String> {
        let api = load_api()?;
        let boxed = Box::new(Mutex::new(Box::new(callback) as Box<dyn FnMut(&[u8]) + Send>));
        let instance = Box::into_raw(boxed);
        let wide = wide_name(name);
        let handle = unsafe {
            (api.create)(
                wide.as_ptr(),
                Some(driver_callback),
                instance as usize,
                65535,
                PARSE_RX | RX_ONLY,
            )
        };
        if handle.is_null() {
            unsafe {
                drop(Box::from_raw(instance));
                FreeLibrary(api.module);
            }
            return Err(format!(
                "{} {name}",
                crate::i18n::t(
                    "could not create the virtual input",
                    "não foi possível criar a entrada virtual",
                    "no se pudo crear la entrada virtual",
                )
            ));
        }
        Ok(DriverPort {
            api,
            handle,
            _callback: Some(unsafe { Box::from_raw(instance) }),
        })
    }

    pub fn open_output(name: &str) -> Result<DriverPort, String> {
        let api = load_api()?;
        let wide = wide_name(name);
        let handle = unsafe { (api.create)(wide.as_ptr(), None, 0, 65535, PARSE_TX | TX_ONLY) };
        if handle.is_null() {
            unsafe {
                FreeLibrary(api.module);
            }
            return Err(format!(
                "{} {name}",
                crate::i18n::t(
                    "could not create the virtual output",
                    "não foi possível criar a saída virtual",
                    "no se pudo crear la salida virtual",
                )
            ));
        }
        Ok(DriverPort {
            api,
            handle,
            _callback: None,
        })
    }

    unsafe extern "system" fn driver_callback(
        _port: *mut c_void,
        data: *mut u8,
        length: u32,
        instance: usize,
    ) {
        if data.is_null() || length == 0 || instance == 0 {
            return;
        }
        let callback = &*(instance as *const Mutex<Box<dyn FnMut(&[u8]) + Send>>);
        if let Ok(mut callback) = callback.lock() {
            let bytes = std::slice::from_raw_parts(data, length as usize);
            callback(bytes);
        }
    }

    fn load_api() -> Result<Api, String> {
        let dll = wide_name("teVirtualMIDI64.dll");
        let module = unsafe { LoadLibraryW(dll.as_ptr()) };
        if module.is_null() {
            return Err(crate::i18n::t(
                "install loopMIDI to create a virtual input on this Windows",
                "instale o loopMIDI para criar a entrada virtual neste Windows",
                "instale loopMIDI para crear la entrada virtual en este Windows",
            )
            .into());
        }
        let create = load_fn(module, b"virtualMIDICreatePortEx2\0")?;
        let close = load_fn(module, b"virtualMIDIClosePort\0")?;
        let send = load_fn(module, b"virtualMIDISendData\0")?;
        Ok(Api {
            module,
            create: unsafe { std::mem::transmute(create) },
            close: unsafe { std::mem::transmute(close) },
            send: unsafe { std::mem::transmute(send) },
        })
    }

    fn load_fn(module: HMODULE, name: &[u8]) -> Result<*const c_void, String> {
        let symbol = unsafe { GetProcAddress(module, name.as_ptr()) };
        symbol
            .map(|func| func as *const c_void)
            .ok_or_else(|| {
                crate::i18n::t(
                    "the teVirtualMIDI driver is incomplete",
                    "o driver teVirtualMIDI está incompleto",
                    "el controlador teVirtualMIDI está incompleto",
                )
                .to_string()
            })
    }

    fn wide_name(name: &str) -> Vec<u16> {
        name.encode_utf16().chain(std::iter::once(0)).collect()
    }
}
