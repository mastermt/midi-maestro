//! Transformações MIDI por porta de saída.
//!
//! Cada saída tem uma lista de regras aplicada em ordem, no espírito do
//! Data Mapping do MIDI-OX: filtrar, transpor e alterar controles antes de copiar.

use serde::{Deserialize, Serialize};

pub const MAX_MIDI_OUTPUTS: usize = 16;
pub const SUSTAIN_CONTROLLER: u8 = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiOutputRoute {
    pub port: String,
    pub enabled: bool,
    pub rules: Vec<MapRule>,
}

impl Default for MidiOutputRoute {
    fn default() -> Self {
        Self {
            port: String::new(),
            enabled: true,
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MapRule {
    /// Soma semitons às notas. O intervalo pedido é de -12 a 12.
    Transpose { semitones: i8 },
    /// Soma oitavas às notas. Cada oitava vale 12 semitons.
    Octave { octaves: i8 },
    /// Não copia um controle, por exemplo o pedal de sustain (CC 64).
    BlockController { controller: u8 },
    /// Troca o número de um controle por outro.
    RemapController { from: u8, to: u8 },
    /// Troca o canal das mensagens de voz. `from` 0 significa qualquer canal.
    RemapChannel { from: u8, to: u8 },
    /// Não copia um tipo de mensagem de voz.
    BlockKind { message: VoiceKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceKind {
    Note,
    Control,
    Program,
    PitchBend,
    Aftertouch,
}

impl MapRule {
    pub fn label(&self) -> &'static str {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(&self, language: crate::i18n::Language) -> &'static str {
        use crate::i18n::pick;
        match self {
            Self::Transpose { .. } => pick(language, "Transpose notes", "Transpor notas", "Transponer notas"),
            Self::Octave { .. } => pick(language, "Shift octaves", "Deslocar oitavas", "Desplazar octavas"),
            Self::BlockController { .. } => pick(language, "Do not copy controller", "Não copiar controle", "No copiar control"),
            Self::RemapController { .. } => pick(language, "Change controller", "Trocar controle", "Cambiar control"),
            Self::RemapChannel { .. } => pick(language, "Change channel", "Trocar canal", "Cambiar canal"),
            Self::BlockKind { .. } => pick(language, "Do not copy type", "Não copiar tipo", "No copiar tipo"),
        }
    }
}

impl VoiceKind {
    pub fn label(self) -> &'static str {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(self, language: crate::i18n::Language) -> &'static str {
        use crate::i18n::pick;
        match self {
            Self::Note => pick(language, "Notes", "Notas", "Notas"),
            Self::Control => pick(language, "Controllers", "Controles", "Controles"),
            Self::Program => pick(language, "Program", "Programa", "Programa"),
            Self::PitchBend => "Pitch bend",
            Self::Aftertouch => "Aftertouch",
        }
    }
}

/// Aplica a lista de regras. `None` significa que a mensagem não deve ser copiada.
pub fn apply_rules(message: &[u8], rules: &[MapRule]) -> Option<Vec<u8>> {
    let mut current = message.to_vec();
    for rule in rules {
        current = apply_rule(&current, rule)?;
    }
    Some(current)
}

fn apply_rule(message: &[u8], rule: &MapRule) -> Option<Vec<u8>> {
    let Some(&status) = message.first() else {
        return Some(message.to_vec());
    };
    if status < 0x80 || status >= 0xF0 {
        return Some(message.to_vec());
    }

    let kind = status & 0xF0;
    let channel = (status & 0x0F) + 1;
    let mut out = message.to_vec();

    match rule {
        MapRule::BlockKind { message: blocked } if voice_kind(kind) == Some(*blocked) => None,
        MapRule::BlockController { controller }
            if kind == 0xB0 && message.get(1) == Some(controller) =>
        {
            None
        }
        MapRule::Transpose { semitones } => shift_note(&mut out, kind, i16::from(*semitones)),
        MapRule::Octave { octaves } => shift_note(&mut out, kind, i16::from(*octaves) * 12),
        MapRule::RemapController { from, to } if kind == 0xB0 && message.get(1) == Some(from) => {
            if let Some(slot) = out.get_mut(1) {
                *slot = *to & 0x7F;
            }
            Some(out)
        }
        MapRule::RemapChannel { from, to }
            if (*from == 0 || *from == channel) && (1..=16).contains(to) =>
        {
            out[0] = kind | ((*to - 1) & 0x0F);
            Some(out)
        }
        _ => Some(out),
    }
}

fn shift_note(message: &mut [u8], kind: u8, delta: i16) -> Option<Vec<u8>> {
    if !matches!(kind, 0x80 | 0x90 | 0xA0) {
        return Some(message.to_vec());
    }
    let note = *message.get(1)?;
    let shifted = i16::from(note) + delta;
    if !(0..=127).contains(&shifted) {
        return None;
    }
    message[1] = shifted as u8;
    Some(message.to_vec())
}

fn voice_kind(kind: u8) -> Option<VoiceKind> {
    match kind {
        0x80 | 0x90 => Some(VoiceKind::Note),
        0xB0 => Some(VoiceKind::Control),
        0xC0 => Some(VoiceKind::Program),
        0xE0 => Some(VoiceKind::PitchBend),
        0xA0 | 0xD0 => Some(VoiceKind::Aftertouch),
        _ => None,
    }
}

pub fn default_rule(kind: RuleTemplate) -> MapRule {
    match kind {
        RuleTemplate::Transpose => MapRule::Transpose { semitones: 0 },
        RuleTemplate::Octave => MapRule::Octave { octaves: 0 },
        RuleTemplate::BlockController => MapRule::BlockController {
            controller: SUSTAIN_CONTROLLER,
        },
        RuleTemplate::RemapController => MapRule::RemapController { from: 1, to: 11 },
        RuleTemplate::RemapChannel => MapRule::RemapChannel { from: 0, to: 1 },
        RuleTemplate::BlockKind => MapRule::BlockKind {
            message: VoiceKind::Control,
        },
    }
}

#[derive(Debug, Clone, Copy)]
pub enum RuleTemplate {
    Transpose,
    Octave,
    BlockController,
    RemapController,
    RemapChannel,
    BlockKind,
}

impl RuleTemplate {
    pub const ALL: [Self; 6] = [
        Self::Transpose,
        Self::Octave,
        Self::BlockController,
        Self::RemapController,
        Self::RemapChannel,
        Self::BlockKind,
    ];

    pub fn label(self) -> &'static str {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(self, language: crate::i18n::Language) -> &'static str {
        use crate::i18n::pick;
        match self {
            Self::Transpose => pick(language, "Transpose notes", "Transpor notas", "Transponer notas"),
            Self::Octave => pick(language, "Shift octaves", "Deslocar oitavas", "Desplazar octavas"),
            Self::BlockController => pick(language, "Do not copy controller", "Não copiar controle", "No copiar control"),
            Self::RemapController => pick(language, "Change controller", "Trocar controle", "Cambiar control"),
            Self::RemapChannel => pick(language, "Change channel", "Trocar canal", "Cambiar canal"),
            Self::BlockKind => pick(language, "Do not copy type", "Não copiar tipo", "No copiar tipo"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sustain_can_be_blocked_without_touching_notes() {
        let rules = [MapRule::BlockController {
            controller: SUSTAIN_CONTROLLER,
        }];
        assert_eq!(apply_rules(&[0xB0, 64, 127], &rules), None);
        assert_eq!(
            apply_rules(&[0x90, 60, 100], &rules),
            Some(vec![0x90, 60, 100])
        );
    }

    #[test]
    fn semitone_and_octave_shifts_combine() {
        let rules = [
            MapRule::Transpose { semitones: 2 },
            MapRule::Octave { octaves: -1 },
        ];
        assert_eq!(
            apply_rules(&[0x91, 60, 90], &rules),
            Some(vec![0x91, 50, 90])
        );
        assert_eq!(
            apply_rules(&[0x81, 60, 0], &rules),
            Some(vec![0x81, 50, 0])
        );
    }

    #[test]
    fn notes_shifted_outside_the_midi_range_are_dropped() {
        let rules = [MapRule::Octave { octaves: 1 }];
        assert_eq!(apply_rules(&[0x90, 120, 80], &rules), None);
    }

    #[test]
    fn controller_remap_and_channel_change_combine() {
        let rules = [
            MapRule::RemapController { from: 1, to: 11 },
            MapRule::RemapChannel { from: 1, to: 3 },
        ];
        assert_eq!(
            apply_rules(&[0xB0, 1, 40], &rules),
            Some(vec![0xB2, 11, 40])
        );
    }

    #[test]
    fn realtime_and_sysex_pass_through_unchanged() {
        let rules = [MapRule::Transpose { semitones: 5 }];
        assert_eq!(apply_rules(&[0xF8], &rules), Some(vec![0xF8]));
        assert_eq!(
            apply_rules(&[0xF0, 0x7D, 0xF7], &rules),
            Some(vec![0xF0, 0x7D, 0xF7])
        );
    }
}
