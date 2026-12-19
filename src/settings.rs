//! Preferências persistidas em JSON no diretório de configuração do usuário.

use crate::mapping::MidiOutputRoute;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const BAUD_RATES: &[u32] = &[
    50, 75, 110, 134, 150, 200, 300, 600, 1200, 1800, 2400, 4800, 9600, 14400, 19200, 31250, 38400,
    57600, 115200, 230400,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Parity {
    None,
    Odd,
    Even,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowControl {
    None,
    Hardware,
    Software,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub last_serial_port: String,
    pub last_midi_in: String,
    pub last_midi_out: String,
    #[serde(default)]
    pub midi_outputs: Vec<MidiOutputRoute>,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop_bits: u8,
    pub flow_control: FlowControl,
    pub scrollback: usize,
    pub debug: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            last_serial_port: String::new(),
            last_midi_in: String::new(),
            last_midi_out: String::new(),
            midi_outputs: vec![MidiOutputRoute::default()],
            baud_rate: 115_200,
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow_control: FlowControl::None,
            scrollback: 75,
            debug: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let Some(path) = settings_path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut settings: Self = serde_json::from_str(&text).unwrap_or_default();
        settings.normalize_outputs();
        settings
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = settings_path() else {
            return Err("não foi possível localizar o diretório de configuração".into());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        fs::write(path, text).map_err(|err| err.to_string())
    }

    pub fn normalize_outputs(&mut self) {
        if self.midi_outputs.is_empty() {
            self.midi_outputs.push(MidiOutputRoute {
                port: self.last_midi_out.clone(),
                enabled: true,
                rules: Vec::new(),
            });
        }
        self.midi_outputs.truncate(crate::mapping::MAX_MIDI_OUTPUTS);
        if let Some(first) = self.midi_outputs.first() {
            self.last_midi_out = first.port.clone();
        }
    }

    pub fn reset_serial_defaults(&mut self) {
        self.baud_rate = 115_200;
        self.data_bits = 8;
        self.parity = Parity::None;
        self.stop_bits = 1;
        self.flow_control = FlowControl::None;
    }
}

pub fn settings_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("br", "serial-midi", "serial-midi")
        .map(|dirs| dirs.config_dir().join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_original_bridge() {
        let settings = Settings::default();
        assert_eq!(settings.baud_rate, 115_200);
        assert_eq!(settings.data_bits, 8);
        assert_eq!(settings.parity, Parity::None);
        assert_eq!(settings.stop_bits, 1);
        assert_eq!(settings.flow_control, FlowControl::None);
        assert_eq!(settings.scrollback, 75);
        assert!(!settings.debug);
    }

    #[test]
    fn settings_round_trip_through_json() {
        let mut settings = Settings::default();
        settings.last_serial_port = "/dev/ttyUSB0".into();
        settings.baud_rate = 31_250;
        settings.debug = true;
        let text = serde_json::to_string(&settings).unwrap();
        let loaded: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded, settings);
    }
}
