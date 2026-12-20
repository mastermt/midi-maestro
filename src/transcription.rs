//! Gravação de uma execução MIDI, desenho em piano roll e arquivo MIDI padrão.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Resolução do arquivo MIDI, em pulsos por semínima.
pub const PPQ: u16 = 480;
/// Andamento gravado no arquivo: 120 batidas por minuto.
pub const TEMPO_US_PER_QUARTER: u32 = 500_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Idle,
    Recording,
    Playing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedEvent {
    pub at_us: u64,
    pub message: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PianoNote {
    pub channel: u8,
    pub pitch: u8,
    pub velocity: u8,
    pub start_us: u64,
    pub end_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveKind {
    Expression,
    Modulation,
    Pressure,
    PitchBend,
    Controller(u8),
}

impl CurveKind {
    pub fn label(self) -> &'static str {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(self, language: crate::i18n::Language) -> &'static str {
        use crate::i18n::pick;
        match self {
            Self::Expression => pick(language, "Expression", "Expressão", "Expresión"),
            Self::Modulation => pick(language, "Modulation", "Modulação", "Modulación"),
            Self::Pressure => pick(language, "Pressure", "Pressão", "Presión"),
            Self::PitchBend => "Pitch bend",
            Self::Controller(_) => pick(language, "Controller", "Controle", "Control"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint {
    pub at_us: u64,
    /// Valor normalizado de 0 a 1.
    pub value: f32,
}

/// Uma tomada: mensagens com o instante em que chegaram.
#[derive(Debug)]
pub struct TakeRecorder {
    transport: Transport,
    events: Vec<TimedEvent>,
    origin: Option<Instant>,
    duration_us: u64,
    play_origin: Option<Instant>,
    sounding: HashMap<(u8, u8), u8>,
}

impl Default for TakeRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl TakeRecorder {
    pub fn new() -> Self {
        Self {
            transport: Transport::Idle,
            events: Vec::new(),
            origin: None,
            duration_us: 0,
            play_origin: None,
            sounding: HashMap::new(),
        }
    }

    pub fn transport(&self) -> Transport {
        self.transport
    }

    pub fn events(&self) -> &[TimedEvent] {
        &self.events
    }

    pub fn duration_us(&self) -> u64 {
        match self.transport {
            Transport::Recording => self
                .origin
                .map(|origin| origin.elapsed().as_micros() as u64)
                .unwrap_or(self.duration_us)
                .max(self.duration_us),
            Transport::Playing | Transport::Idle => self.duration_us,
        }
    }

    pub fn playhead_us(&self) -> u64 {
        match self.transport {
            Transport::Recording => self.duration_us(),
            Transport::Playing => self
                .play_origin
                .map(|origin| (origin.elapsed().as_micros() as u64).min(self.duration_us))
                .unwrap_or(0),
            Transport::Idle => 0,
        }
    }

    pub fn start_record(&mut self) {
        self.transport = Transport::Recording;
        self.events.clear();
        self.sounding.clear();
        self.duration_us = 0;
        self.play_origin = None;
        self.origin = Some(Instant::now());
    }

    /// Guarda a mensagem se uma gravação estiver em andamento.
    pub fn capture(&mut self, message: &[u8]) {
        if self.transport != Transport::Recording {
            return;
        }
        let Some(origin) = self.origin else {
            return;
        };
        self.capture_at(origin.elapsed().as_micros() as u64, message);
    }

    pub fn capture_at(&mut self, at_us: u64, message: &[u8]) {
        if self.transport != Transport::Recording || message.is_empty() || is_realtime(message[0]) {
            return;
        }
        self.remember_note(message);
        self.events.push(TimedEvent {
            at_us,
            message: message.to_vec(),
        });
        self.duration_us = self.duration_us.max(at_us);
    }

    pub fn stop(&mut self) {
        match self.transport {
            Transport::Recording => {
                let end = self.duration_us();
                self.close_sounding(end);
                self.duration_us = end;
                self.transport = Transport::Idle;
                self.origin = None;
            }
            Transport::Playing => {
                self.transport = Transport::Idle;
                self.play_origin = None;
            }
            Transport::Idle => {}
        }
    }

    /// Começa a reprodução e devolve as mensagens a enviar, se houver tomada.
    pub fn begin_play(&mut self) -> Option<Vec<TimedEvent>> {
        if self.transport != Transport::Idle || self.events.is_empty() {
            return None;
        }
        self.transport = Transport::Playing;
        self.play_origin = Some(Instant::now());
        Some(self.events.clone())
    }

    pub fn finish_play(&mut self) {
        if self.transport == Transport::Playing {
            self.transport = Transport::Idle;
            self.play_origin = None;
        }
    }

    pub fn notes(&self) -> Vec<PianoNote> {
        notes_from_events(&self.events, self.duration_us())
    }

    pub fn performance_curve(&self) -> Option<(CurveKind, Vec<CurvePoint>)> {
        performance_curve(&self.events)
    }

    pub fn to_smf(&self) -> Vec<u8> {
        write_smf(&self.events, self.duration_us())
    }

    fn remember_note(&mut self, message: &[u8]) {
        let Some((channel, pitch, velocity, on)) = note_parts(message) else {
            return;
        };
        let key = (channel, pitch);
        if on {
            self.sounding.insert(key, velocity);
        } else {
            self.sounding.remove(&key);
        }
    }

    fn close_sounding(&mut self, at_us: u64) {
        let mut held: Vec<(u8, u8)> = self.sounding.keys().copied().collect();
        held.sort_unstable();
        for (channel, pitch) in held {
            self.events.push(TimedEvent {
                at_us,
                message: vec![0x80 | channel, pitch, 0],
            });
        }
        self.sounding.clear();
    }
}

pub fn notes_from_events(events: &[TimedEvent], end_us: u64) -> Vec<PianoNote> {
    let mut open: HashMap<(u8, u8), (u64, u8)> = HashMap::new();
    let mut notes = Vec::new();
    for event in events {
        let Some((channel, pitch, velocity, on)) = note_parts(&event.message) else {
            continue;
        };
        let key = (channel, pitch);
        if on {
            if let Some((start_us, previous_velocity)) = open.remove(&key) {
                notes.push(PianoNote {
                    channel,
                    pitch,
                    velocity: previous_velocity,
                    start_us,
                    end_us: event.at_us.max(start_us),
                });
            }
            open.insert(key, (event.at_us, velocity));
        } else if let Some((start_us, previous_velocity)) = open.remove(&key) {
            notes.push(PianoNote {
                channel,
                pitch,
                velocity: previous_velocity,
                start_us,
                end_us: event.at_us.max(start_us),
            });
        }
    }
    let mut leftover: Vec<_> = open.into_iter().collect();
    leftover.sort_by_key(|((channel, pitch), (start, _))| (*start, *channel, *pitch));
    for ((channel, pitch), (start_us, velocity)) in leftover {
        notes.push(PianoNote {
            channel,
            pitch,
            velocity,
            start_us,
            end_us: end_us.max(start_us),
        });
    }
    notes.sort_by_key(|note| (note.start_us, note.pitch, note.channel));
    notes
}

pub fn performance_curve(events: &[TimedEvent]) -> Option<(CurveKind, Vec<CurvePoint>)> {
    let mut expression = Vec::new();
    let mut modulation = Vec::new();
    let mut pressure = Vec::new();
    let mut bend = Vec::new();
    let mut other: HashMap<u8, Vec<CurvePoint>> = HashMap::new();
    for event in events {
        let message = &event.message;
        if message.len() < 2 {
            continue;
        }
        let status = message[0];
        let tag = status & 0xF0;
        match tag {
            0xB0 if message.len() >= 3 => {
                let point = CurvePoint {
                    at_us: event.at_us,
                    value: f32::from(message[2]) / 127.0,
                };
                match message[1] {
                    11 => expression.push(point),
                    1 => modulation.push(point),
                    number if number < 120 => other.entry(number).or_default().push(point),
                    _ => {}
                }
            }
            0xD0 => pressure.push(CurvePoint {
                at_us: event.at_us,
                value: f32::from(message[1]) / 127.0,
            }),
            0xE0 if message.len() >= 3 => {
                let bend_value = u16::from(message[1]) | (u16::from(message[2]) << 7);
                bend.push(CurvePoint {
                    at_us: event.at_us,
                    value: f32::from(bend_value) / 16383.0,
                });
            }
            _ => {}
        }
    }
    if !expression.is_empty() {
        return Some((CurveKind::Expression, expression));
    }
    if !modulation.is_empty() {
        return Some((CurveKind::Modulation, modulation));
    }
    if !pressure.is_empty() {
        return Some((CurveKind::Pressure, pressure));
    }
    if !bend.is_empty() {
        return Some((CurveKind::PitchBend, bend));
    }
    other
        .into_iter()
        .max_by_key(|(_, points)| points.len())
        .map(|(number, points)| (CurveKind::Controller(number), points))
}

pub fn write_smf(events: &[TimedEvent], duration_us: u64) -> Vec<u8> {
    let mut track = Vec::new();
    push_delta(&mut track, 0);
    track.extend_from_slice(&[0xFF, 0x51, 0x03]);
    track.extend_from_slice(&TEMPO_US_PER_QUARTER.to_be_bytes()[1..]);
    let mut previous_tick = 0u32;
    for event in events {
        if event.message.is_empty() || is_realtime(event.message[0]) {
            continue;
        }
        let tick = us_to_ticks(event.at_us);
        push_delta(&mut track, tick.saturating_sub(previous_tick));
        previous_tick = tick;
        write_track_event(&mut track, &event.message);
    }
    let end_tick = us_to_ticks(duration_us).max(previous_tick);
    push_delta(&mut track, end_tick.saturating_sub(previous_tick));
    track.extend_from_slice(&[0xFF, 0x2F, 0x00]);

    let mut file = Vec::new();
    file.extend_from_slice(b"MThd");
    file.extend_from_slice(&6u32.to_be_bytes());
    file.extend_from_slice(&0u16.to_be_bytes());
    file.extend_from_slice(&1u16.to_be_bytes());
    file.extend_from_slice(&PPQ.to_be_bytes());
    file.extend_from_slice(b"MTrk");
    file.extend_from_slice(&(track.len() as u32).to_be_bytes());
    file.extend_from_slice(&track);
    file
}

pub fn with_mid_extension(path: &Path) -> PathBuf {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("mid") || ext.eq_ignore_ascii_case("midi") => {
            path.to_path_buf()
        }
        _ => {
            let mut owned = path.as_os_str().to_os_string();
            owned.push(".mid");
            PathBuf::from(owned)
        }
    }
}

pub fn save_smf(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|err| {
        format!(
            "{}: {err}",
            crate::i18n::pick(
                crate::i18n::current(),
                "Could not save the MIDI file",
                "Não foi possível salvar o MIDI",
                "No se pudo guardar el MIDI",
            )
        )
    })
}

fn write_track_event(track: &mut Vec<u8>, message: &[u8]) {
        if message[0] == 0xF0 {
        let mut payload = message[1..].to_vec();
        if payload.last() != Some(&0xF7) {
            payload.push(0xF7);
        }
        track.push(0xF0);
        push_vlq(track, payload.len() as u32);
        track.extend_from_slice(&payload);
        return;
    }
    track.extend_from_slice(message);
}

fn us_to_ticks(us: u64) -> u32 {
    let ticks = (u128::from(us) * u128::from(PPQ)) / u128::from(TEMPO_US_PER_QUARTER);
    ticks.min(u128::from(u32::MAX)) as u32
}

fn push_delta(track: &mut Vec<u8>, delta: u32) {
    push_vlq(track, delta);
}

fn push_vlq(out: &mut Vec<u8>, mut value: u32) {
    let mut bytes = [0u8; 4];
    let mut count = 0;
    loop {
        bytes[count] = (value & 0x7F) as u8;
        count += 1;
        value >>= 7;
        if value == 0 {
            break;
        }
    }
    for index in (0..count).rev() {
        let mut byte = bytes[index];
        if index != 0 {
            byte |= 0x80;
        }
        out.push(byte);
    }
}

fn note_parts(message: &[u8]) -> Option<(u8, u8, u8, bool)> {
    if message.len() < 3 {
        return None;
    }
    let status = message[0];
    let channel = status & 0x0F;
    let pitch = message[1] & 0x7F;
    let velocity = message[2] & 0x7F;
    match status & 0xF0 {
        0x90 if velocity > 0 => Some((channel, pitch, velocity, true)),
        0x90 | 0x80 => Some((channel, pitch, velocity, false)),
        _ => None,
    }
}

fn is_realtime(status: u8) -> bool {
    status >= 0xF8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording() -> TakeRecorder {
        let mut take = TakeRecorder::new();
        take.transport = Transport::Recording;
        take.origin = Some(Instant::now());
        take
    }

    #[test]
    fn records_velocity_and_note_length() {
        let mut take = recording();
        take.capture_at(0, &[0x90, 60, 100]);
        take.capture_at(250_000, &[0x80, 60, 40]);
        take.stop();
        let notes = take.notes();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].pitch, 60);
        assert_eq!(notes[0].velocity, 100);
        assert_eq!(notes[0].start_us, 0);
        assert_eq!(notes[0].end_us, 250_000);
    }

    #[test]
    fn note_on_with_velocity_zero_ends_the_note() {
        let mut take = recording();
        take.capture_at(10_000, &[0x91, 64, 80]);
        take.capture_at(40_000, &[0x91, 64, 0]);
        take.stop();
        let notes = take.notes();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].channel, 1);
        assert_eq!(notes[0].end_us, 40_000);
    }

    #[test]
    fn stop_closes_a_note_that_is_still_held() {
        let mut take = recording();
        take.capture_at(0, &[0x90, 67, 90]);
        take.stop();
        let notes = take.notes();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].end_us >= notes[0].start_us);
        assert_eq!(take.events().last().unwrap().message, vec![0x80, 67, 0]);
        assert_eq!(take.transport(), Transport::Idle);
    }

    #[test]
    fn ignores_messages_when_not_recording_and_skips_clock() {
        let mut take = TakeRecorder::new();
        take.capture_at(0, &[0x90, 60, 100]);
        assert!(take.events().is_empty());
        let mut take = recording();
        take.capture_at(0, &[0xF8]);
        take.capture_at(0, &[0xFE]);
        assert!(take.events().is_empty());
    }

    #[test]
    fn keeps_expression_for_the_performance_curve() {
        let mut take = recording();
        take.capture_at(0, &[0xB0, 11, 20]);
        take.capture_at(100_000, &[0xB0, 11, 110]);
        take.stop();
        let (kind, points) = take.performance_curve().expect("curva");
        assert_eq!(kind, CurveKind::Expression);
        assert_eq!(points.len(), 2);
        assert!(points[1].value > points[0].value);
    }

    #[test]
    fn midi_file_has_header_tempo_note_and_end() {
        let mut take = recording();
        take.capture_at(0, &[0x90, 60, 100]);
        take.capture_at(500_000, &[0x80, 60, 0]);
        take.stop();
        let file = take.to_smf();
        assert_eq!(&file[..4], b"MThd");
        assert_eq!(&file[8..10], &0u16.to_be_bytes());
        assert_eq!(&file[10..12], &1u16.to_be_bytes());
        assert_eq!(&file[12..14], &PPQ.to_be_bytes());
        assert_eq!(&file[14..18], b"MTrk");
        let track_len = u32::from_be_bytes(file[18..22].try_into().unwrap()) as usize;
        assert_eq!(file.len(), 22 + track_len);
        assert!(file.windows(3).any(|window| window == [0xFF, 0x51, 0x03]));
        assert!(file.windows(3).any(|window| window == [0x90, 60, 100]));
        assert!(file.windows(3).any(|window| window == [0x80, 60, 0]));
        assert_eq!(&file[file.len() - 3..], &[0xFF, 0x2F, 0x00]);
    }

    #[test]
    fn half_second_is_one_quarter_at_the_file_tempo() {
        assert_eq!(us_to_ticks(500_000), u32::from(PPQ));
    }

    #[test]
    fn variable_length_uses_continuation_bits() {
        let mut out = Vec::new();
        push_vlq(&mut out, 0x80);
        assert_eq!(out, vec![0x81, 0x00]);
    }

    #[test]
    fn adds_mid_extension_when_missing() {
        assert_eq!(
            with_mid_extension(Path::new("/tmp/tomada")),
            PathBuf::from("/tmp/tomada.mid")
        );
        assert_eq!(
            with_mid_extension(Path::new("/tmp/tomada.MIDI")),
            PathBuf::from("/tmp/tomada.MIDI")
        );
    }

    #[test]
    fn sysex_is_written_with_a_length() {
        let events = [TimedEvent {
            at_us: 0,
            message: vec![0xF0, 0x7D, 0x01, 0xF7],
        }];
        let file = write_smf(&events, 0);
        assert!(file.windows(5).any(|window| window == [0xF0, 0x03, 0x7D, 0x01, 0xF7]));
    }
}
