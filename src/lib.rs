//! MIDI Maestro: mesa gráfica entre portas seriais, MIDI, portas virtuais e RTP-MIDI.
//!
//! A lógica de enquadramento MIDI fica em [`parser`] e pode ser testada sem hardware.

pub mod bridge;
pub mod describe;
pub mod engine;
pub mod mapping;
pub mod parser;
pub mod palette_icon;
pub mod patch;
pub mod rtp;
pub mod settings;
pub mod theme;
pub mod virtual_midi;
pub mod window_place;

pub use parser::{ParseEvent, SerialMidiParser};
