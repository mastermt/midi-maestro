//! Ponte serial ↔ MIDI.
//!
//! A lógica de enquadramento MIDI fica em [`parser`] e pode ser testada sem hardware.

pub mod bridge;
pub mod describe;
pub mod mapping;
pub mod parser;
pub mod settings;

pub use parser::{ParseEvent, SerialMidiParser};
