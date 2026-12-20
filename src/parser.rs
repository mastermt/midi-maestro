//! Enquadramento de bytes seriais em mensagens MIDI.
//!
//! Reimplementa o comportamento da ponte original: status corrente, mensagens
//! de sistema, SysEx, mensagens de tempo real e o quadro de depuração
//! `{ 0xFF, 0, 0, len, texto }` usado por ttymidi.

const STATUS_MASK: u8 = 0x80;
const TAG_MASK: u8 = 0xF0;
const CHANNEL_MASK: u8 = 0x0F;

const TAG_NOTE_OFF: u8 = 0x80;
const TAG_NOTE_ON: u8 = 0x90;
const TAG_KEY_PRESSURE: u8 = 0xA0;
const TAG_CONTROLLER: u8 = 0xB0;
const TAG_PROGRAM: u8 = 0xC0;
const TAG_CHANNEL_PRESSURE: u8 = 0xD0;
const TAG_PITCH_BEND: u8 = 0xE0;
const TAG_SPECIAL: u8 = 0xF0;

pub const MSG_SYSEX_START: u8 = 0xF0;
pub const MSG_SYSEX_END: u8 = 0xF7;
pub const MSG_DEBUG: u8 = 0xFF;

const SYSEX_LIMIT: usize = 65535;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseEvent {
    /// Mensagem MIDI completa, pronta para a porta de saída.
    Midi(Vec<u8>),
    /// Texto de depuração vindo do dispositivo serial (ttymidi).
    DebugText(String),
    Warning(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expected {
    Idle,
    Data(usize),
    SysEx,
    DebugPayload(usize),
}

/// Monta mensagens MIDI a partir de um fluxo de bytes.
#[derive(Debug, Default)]
pub struct SerialMidiParser {
    running_status: u8,
    expected: Expected,
    msg: Vec<u8>,
}

impl Default for Expected {
    fn default() -> Self {
        Self::Idle
    }
}

impl SerialMidiParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Consome um byte e devolve zero ou mais eventos concluídos.
    pub fn push(&mut self, byte: u8) -> Vec<ParseEvent> {
        let mut events = Vec::new();
        if byte & STATUS_MASK != 0 {
            self.on_status(byte, &mut events);
        } else {
            self.on_data(byte, &mut events);
        }
        events
    }

    pub fn push_bytes(&mut self, bytes: &[u8]) -> Vec<ParseEvent> {
        let mut events = Vec::new();
        for &byte in bytes {
            events.extend(self.push(byte));
        }
        events
    }

    fn on_status(&mut self, byte: u8, events: &mut Vec<ParseEvent>) {
        // Tempo real pode aparecer no meio de outra mensagem e não altera
        // o status corrente nem o quadro em montagem.
        if is_realtime(byte) {
            events.push(ParseEvent::Midi(vec![byte]));
            return;
        }

        if byte == MSG_SYSEX_END && self.msg.first() == Some(&MSG_SYSEX_START) {
            self.msg.push(byte);
            self.finish(events);
            return;
        }

        if !matches!(self.expected, Expected::Idle) {
            events.push(ParseEvent::Warning(format!(
                "{} 0x{byte:02X} {}",
                crate::i18n::t("status byte", "byte de status", "byte de estado"),
                crate::i18n::t(
                    "arrived before the message ended; sending what was already assembled",
                    "chegou antes do fim da mensagem; enviando o que já foi montado",
                    "llegó antes del final del mensaje; se envía lo que ya estaba armado",
                )
            )));
            self.finish(events);
        }

        if is_voice(byte) {
            self.running_status = byte;
        } else if is_system_common(byte) {
            self.running_status = 0;
        }

        self.msg.clear();
        self.msg.push(byte);

        match data_length(byte) {
            DataLength::Unknown => {
                events.push(ParseEvent::Warning(format!(
                    "{} 0x{byte:02X}",
                    crate::i18n::t(
                        "unexpected status byte",
                        "byte de status inesperado",
                        "byte de estado inesperado",
                    )
                )));
                self.expected = Expected::Idle;
                self.msg.clear();
            }
            DataLength::SysEx => self.expected = Expected::SysEx,
            DataLength::Count(0) => self.finish(events),
            DataLength::Count(n) => self.expected = Expected::Data(n),
        }
    }

    fn on_data(&mut self, byte: u8, events: &mut Vec<ParseEvent>) {
        if matches!(self.expected, Expected::Idle) && self.running_status != 0 {
            self.on_status(self.running_status, events);
        }

        match self.expected {
            Expected::Idle => {
                events.push(ParseEvent::Warning(format!(
                    "{} 0x{byte:02X}",
                    crate::i18n::t(
                        "unexpected data byte",
                        "byte de dados inesperado",
                        "byte de datos inesperado",
                    )
                )));
            }
            Expected::SysEx => {
                if self.msg.len() >= SYSEX_LIMIT {
                    events.push(ParseEvent::Warning(
                        crate::i18n::t(
                            "SysEx exceeded the limit and was discarded",
                            "SysEx excedeu o limite e foi descartado",
                            "SysEx superó el límite y se descartó",
                        )
                        .into(),
                    ));
                    self.msg.clear();
                    self.expected = Expected::Idle;
                    return;
                }
                self.msg.push(byte);
            }
            Expected::Data(remaining) => {
                self.msg.push(byte);
                let left = remaining.saturating_sub(1);
                if left == 0 {
                    if self.msg.first() == Some(&MSG_DEBUG) && self.msg.len() == 4 {
                        let payload = self.msg[3] as usize;
                        if payload == 0 {
                            self.finish(events);
                        } else {
                            self.expected = Expected::DebugPayload(payload);
                        }
                    } else {
                        self.finish(events);
                    }
                } else {
                    self.expected = Expected::Data(left);
                }
            }
            Expected::DebugPayload(remaining) => {
                self.msg.push(byte);
                let left = remaining.saturating_sub(1);
                if left == 0 {
                    self.finish(events);
                } else {
                    self.expected = Expected::DebugPayload(left);
                }
            }
        }
    }

    fn finish(&mut self, events: &mut Vec<ParseEvent>) {
        if self.msg.is_empty() {
            self.expected = Expected::Idle;
            return;
        }
        if self.msg.first() == Some(&MSG_DEBUG) {
            events.push(debug_event(&self.msg));
        } else {
            events.push(ParseEvent::Midi(self.msg.clone()));
        }
        self.msg.clear();
        self.expected = Expected::Idle;
    }
}

fn debug_event(msg: &[u8]) -> ParseEvent {
    if msg.len() < 4 {
        return ParseEvent::Warning(
            crate::i18n::t(
                "incomplete serial debug frame",
                "quadro de depuração serial incompleto",
                "cuadro de depuración serial incompleto",
            )
            .into(),
        );
    }
    let len = msg[3] as usize;
    let payload = msg.get(4..4 + len).unwrap_or(&[]);
    ParseEvent::DebugText(String::from_utf8_lossy(payload).into_owned())
}

#[derive(Debug, Clone, Copy)]
enum DataLength {
    Count(usize),
    SysEx,
    Unknown,
}

fn data_length(status: u8) -> DataLength {
    match status & TAG_MASK {
        TAG_PROGRAM | TAG_CHANNEL_PRESSURE => DataLength::Count(1),
        TAG_NOTE_ON | TAG_NOTE_OFF | TAG_KEY_PRESSURE | TAG_CONTROLLER | TAG_PITCH_BEND => {
            DataLength::Count(2)
        }
        TAG_SPECIAL => {
            if status == MSG_DEBUG {
                // Cabeçalho ttymidi: três bytes de dados, o último é o tamanho do texto.
                DataLength::Count(3)
            } else if status == MSG_SYSEX_START {
                DataLength::SysEx
            } else {
                let channel = status & CHANNEL_MASK;
                if channel < 3 {
                    DataLength::Count(2)
                } else if channel < 6 {
                    DataLength::Count(1)
                } else {
                    DataLength::Count(0)
                }
            }
        }
        _ => DataLength::Unknown,
    }
}

fn is_voice(byte: u8) -> bool {
    (0x80..=0xEF).contains(&byte)
}

fn is_system_common(byte: u8) -> bool {
    (0xF0..=0xF7).contains(&byte)
}

fn is_realtime(byte: u8) -> bool {
    (0xF8..=0xFE).contains(&byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn midi_only(events: Vec<ParseEvent>) -> Vec<Vec<u8>> {
        events
            .into_iter()
            .filter_map(|event| match event {
                ParseEvent::Midi(message) => Some(message),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn note_on_is_assembled_from_serial_bytes() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0x90, 0x3C, 0x7F]);
        assert_eq!(midi_only(events), vec![vec![0x90, 0x3C, 0x7F]]);
    }

    #[test]
    fn running_status_repeats_the_last_voice_status() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0x90, 0x3C, 0x40, 0x3E, 0x41]);
        assert_eq!(
            midi_only(events),
            vec![vec![0x90, 0x3C, 0x40], vec![0x90, 0x3E, 0x41]]
        );
    }

    #[test]
    fn program_change_uses_one_data_byte() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0xC2, 0x05, 0x07]);
        assert_eq!(
            midi_only(events),
            vec![vec![0xC2, 0x05], vec![0xC2, 0x07]]
        );
    }

    #[test]
    fn system_common_clears_running_status() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0x90, 0x3C, 0x40, 0xF6, 0x3E, 0x41]);
        let midi = midi_only(events.clone());
        assert_eq!(midi, vec![vec![0x90, 0x3C, 0x40], vec![0xF6]]);
        assert!(events.iter().any(|event| matches!(
            event,
            ParseEvent::Warning(text) if text.contains("0x3E")
        )));
    }

    #[test]
    fn realtime_bytes_pass_through_without_breaking_a_message() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0x90, 0x3C, 0xF8, 0x40, 0xFE]);
        assert_eq!(
            midi_only(events),
            vec![vec![0xF8], vec![0x90, 0x3C, 0x40], vec![0xFE]]
        );
    }

    #[test]
    fn realtime_does_not_clear_running_status() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0xB0, 0x07, 0x64, 0xF8, 0x07, 0x65]);
        assert_eq!(
            midi_only(events),
            vec![vec![0xB0, 0x07, 0x64], vec![0xF8], vec![0xB0, 0x07, 0x65]]
        );
    }

    #[test]
    fn sysex_runs_until_end_marker() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0xF0, 0x7D, 0x01, 0x02, 0xF7]);
        assert_eq!(midi_only(events), vec![vec![0xF0, 0x7D, 0x01, 0x02, 0xF7]]);
    }

    #[test]
    fn fragmented_input_waits_for_the_rest_of_the_message() {
        let mut parser = SerialMidiParser::new();
        assert!(parser.push_bytes(&[0xE0, 0x00]).is_empty());
        let events = parser.push(0x40);
        assert_eq!(midi_only(events), vec![vec![0xE0, 0x00, 0x40]]);
    }

    #[test]
    fn unexpected_data_byte_is_ignored() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push(0x40);
        assert!(midi_only(events.clone()).is_empty());
        assert!(matches!(events.as_slice(), [ParseEvent::Warning(_)]));
    }

    #[test]
    fn ttymidi_debug_frame_becomes_text_not_midi() {
        let mut parser = SerialMidiParser::new();
        let mut frame = vec![0xFF, 0x00, 0x00, 0x05];
        frame.extend_from_slice(b"hello");
        let events = parser.push_bytes(&frame);
        assert_eq!(events, vec![ParseEvent::DebugText("hello".into())]);
    }

    #[test]
    fn song_position_and_tune_request_have_the_original_lengths() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0xF2, 0x01, 0x02, 0xF6]);
        assert_eq!(midi_only(events), vec![vec![0xF2, 0x01, 0x02], vec![0xF6]]);
    }

    #[test]
    fn interrupted_message_is_emitted_before_the_new_status() {
        let mut parser = SerialMidiParser::new();
        let events = parser.push_bytes(&[0x90, 0x3C, 0x80, 0x3C, 0x00]);
        let midi = midi_only(events);
        assert_eq!(midi, vec![vec![0x90, 0x3C], vec![0x80, 0x3C, 0x00]]);
    }
}
