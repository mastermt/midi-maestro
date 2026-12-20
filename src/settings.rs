//! Preferências persistidas em JSON no diretório de configuração do usuário.

use crate::mapping::MidiOutputRoute;
use crate::patch::{NodeKind, PatchNode, SavedNode, SavedPatch, SavedWire};
use crate::theme::ThemeSettings;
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    #[serde(default)]
    pub patch: SavedPatch,
    #[serde(default)]
    pub theme: ThemeSettings,
    /// `None` follows the operating system. A saved choice stays until the user changes it.
    #[serde(default)]
    pub language: Option<crate::i18n::Language>,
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
            patch: SavedPatch::default(),
            theme: ThemeSettings::default(),
            language: None,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let text = settings_path()
            .and_then(|path| fs::read_to_string(path).ok())
            .or_else(|| legacy_settings_path().and_then(|path| fs::read_to_string(path).ok()));
        let Some(text) = text else {
            let settings = Self::default();
            crate::i18n::set_current(crate::i18n::resolve(settings.language));
            return settings;
        };
        let mut settings: Self = serde_json::from_str(&text).unwrap_or_default();
        crate::i18n::set_current(crate::i18n::resolve(settings.language));
        settings.normalize_outputs();
        settings.ensure_patch();
        settings
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = settings_path() else {
            return Err(crate::i18n::t(
                "could not find the configuration directory",
                "não foi possível localizar o diretório de configuração",
                "no se pudo encontrar el directorio de configuración",
            )
            .into());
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

    /// Se ainda não há grafo salvo, monta um a partir das portas da versão anterior.
    pub fn ensure_patch(&mut self) {
        if !self.patch.nodes.is_empty() {
            if self.patch.next_id == 0 {
                self.patch.next_id = self
                    .patch
                    .nodes
                    .iter()
                    .map(|saved| saved.node.id)
                    .max()
                    .unwrap_or(0)
                    + 1;
            }
            return;
        }
        let language = crate::i18n::resolve(self.language);
        let mut next_id = 1u64;
        let mut place = |kind: NodeKind, port: String, baud: u32, rules: Vec<crate::mapping::MapRule>, x: f32, y: f32| {
            let id = next_id;
            next_id += 1;
            let mut node = PatchNode::new_in(id, kind, id as usize, language);
            node.port = port;
            node.baud_rate = baud;
            node.rules = rules;
            self.patch.nodes.push(SavedNode { x, y, node });
            id
        };
        let serial = if self.last_serial_port.is_empty() && self.last_midi_in.is_empty() && self.midi_outputs.iter().all(|route| route.port.is_empty()) {
            None
        } else {
            Some(place(
                NodeKind::Serial,
                self.last_serial_port.clone(),
                self.baud_rate,
                Vec::new(),
                80.0,
                120.0,
            ))
        };
        if !self.last_midi_in.is_empty() {
            let midi_in = place(
                NodeKind::MidiIn,
                self.last_midi_in.clone(),
                self.baud_rate,
                Vec::new(),
                80.0,
                280.0,
            );
            if let Some(serial) = serial {
                self.patch.wires.push(SavedWire {
                    from: midi_in,
                    to: serial,
                });
            }
        }
        for (index, route) in self.midi_outputs.iter().enumerate() {
            if route.port.is_empty() && self.last_serial_port.is_empty() {
                continue;
            }
            let output = place(
                NodeKind::MidiOut,
                route.port.clone(),
                self.baud_rate,
                route.rules.clone(),
                420.0,
                80.0 + index as f32 * 140.0,
            );
            if let Some(serial) = serial {
                self.patch.wires.push(SavedWire {
                    from: serial,
                    to: output,
                });
            }
        }
        self.patch.next_id = next_id;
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
    directories::ProjectDirs::from("br", "midi-maestro", "midi-maestro")
        .map(|dirs| dirs.config_dir().join("settings.json"))
}

fn legacy_settings_path() -> Option<PathBuf> {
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
        assert!(settings.patch.nodes.is_empty());
        assert_eq!(settings.theme, crate::theme::ThemeSettings::default());
    }

    #[test]
    fn settings_without_a_theme_keep_the_default_look() {
        let loaded: Settings = serde_json::from_str(
            r#"{
                "last_serial_port": "",
                "last_midi_in": "",
                "last_midi_out": "",
                "baud_rate": 115200,
                "data_bits": 8,
                "parity": "none",
                "stop_bits": 1,
                "flow_control": "none",
                "scrollback": 75,
                "debug": false
            }"#,
        )
        .unwrap();
        assert_eq!(loaded.theme, crate::theme::ThemeSettings::default());
    }

    #[test]
    fn old_port_choices_become_a_patch() {
        let mut settings = Settings::default();
        settings.last_serial_port = "/dev/ttyUSB0".into();
        settings.last_midi_in = "Teclado".into();
        settings.midi_outputs[0].port = "Sintetizador".into();
        settings.ensure_patch();
        assert_eq!(settings.patch.nodes.len(), 3);
        assert_eq!(settings.patch.wires.len(), 2);
    }

    #[test]
    fn migrated_nodes_follow_the_saved_language() {
        let mut settings = Settings::default();
        settings.language = Some(crate::i18n::Language::Portuguese);
        settings.last_midi_in = "Teclado".into();
        settings.midi_outputs[0].port = "Sintetizador".into();
        settings.ensure_patch();
        let names: Vec<&str> = settings
            .patch
            .nodes
            .iter()
            .map(|saved| saved.node.name.as_str())
            .collect();
        assert!(names.iter().any(|name| name.starts_with("MIDI entrada")));
        assert!(names.iter().any(|name| name.starts_with("MIDI saída")));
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

    #[test]
    fn settings_without_a_language_follow_the_system() {
        let loaded: Settings = serde_json::from_str(
            r#"{
                "last_serial_port": "",
                "last_midi_in": "",
                "last_midi_out": "",
                "baud_rate": 115200,
                "data_bits": 8,
                "parity": "none",
                "stop_bits": 1,
                "flow_control": "none",
                "scrollback": 75,
                "debug": false
            }"#,
        )
        .unwrap();
        assert_eq!(loaded.language, None);
    }

    #[test]
    fn a_saved_language_round_trips() {
        let mut settings = Settings::default();
        settings.language = Some(crate::i18n::Language::Spanish);
        let text = serde_json::to_string(&settings).unwrap();
        let loaded: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded.language, Some(crate::i18n::Language::Spanish));
    }
}
