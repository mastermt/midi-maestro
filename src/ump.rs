//! Conversão de mensagens MIDI 1.0 em pacotes UMP.
//!
//! O Windows MIDI Services envia e recebe Universal MIDI Packets. A saída
//! virtual monta esses pacotes a partir dos bytes MIDI que o roteador entrega.

/// Um pacote UMP de uma ou duas palavras.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ump {
    pub words: [u32; 2],
    pub len: u8,
}

impl Ump {
    fn one(word: u32) -> Self {
        Self {
            words: [word, 0],
            len: 1,
        }
    }

    fn two(first: u32, second: u32) -> Self {
        Self {
            words: [first, second],
            len: 2,
        }
    }
}

const MT_SYSTEM: u32 = 0x1;
const MT_MIDI1_CHANNEL_VOICE: u32 = 0x2;
const MT_SYSEX7: u32 = 0x3;

const SYSEX7_COMPLETE: u32 = 0x0;
const SYSEX7_START: u32 = 0x1;
const SYSEX7_CONTINUE: u32 = 0x2;
const SYSEX7_END: u32 = 0x3;

/// Converte uma mensagem MIDI 1.0 completa em um ou mais pacotes UMP do grupo 0.
pub fn midi1_to_ump(message: &[u8]) -> Result<Vec<Ump>, &'static str> {
    if message.is_empty() {
        return Err(crate::i18n::t(
            "empty MIDI message",
            "mensagem MIDI vazia",
            "mensaje MIDI vacío",
        ));
    }
    if message[0] == 0xF0 {
        return sysex_to_ump(message);
    }
    let status = message[0];
    let count = data_byte_count(status).ok_or(crate::i18n::t(
        "status byte that cannot be sent on its own",
        "byte de status que não pode ser enviado sozinho",
        "byte de estado que no se puede enviar solo",
    ))?;
    if message.len() != 1 + count {
        return Err(crate::i18n::t(
            "MIDI message with an unexpected length",
            "mensagem MIDI com tamanho inesperado",
            "mensaje MIDI con un tamaño inesperado",
        ));
    }
    if message[1..].iter().any(|&byte| byte >= 0x80) {
        return Err(crate::i18n::t(
            "invalid data byte",
            "byte de dados inválido",
            "byte de datos inválido",
        ));
    }
    let d1 = message.get(1).copied().unwrap_or(0);
    let d2 = message.get(2).copied().unwrap_or(0);
    let message_type = if status < 0xF0 {
        MT_MIDI1_CHANNEL_VOICE
    } else {
        MT_SYSTEM
    };
    Ok(vec![Ump::one(
        (message_type << 28) | ((status as u32) << 16) | ((d1 as u32) << 8) | d2 as u32,
    )])
}

fn data_byte_count(status: u8) -> Option<usize> {
    match status {
        0x80..=0xBF | 0xE0..=0xEF => Some(2),
        0xC0..=0xDF => Some(1),
        0xF1 | 0xF3 => Some(1),
        0xF2 => Some(2),
        0xF6 | 0xF8 | 0xFA | 0xFB | 0xFC | 0xFE | 0xFF => Some(0),
        _ => None,
    }
}

fn sysex_to_ump(message: &[u8]) -> Result<Vec<Ump>, &'static str> {
    if message.len() < 2 || message[message.len() - 1] != 0xF7 {
        return Err("SysEx sem o byte final 0xF7");
    }
    let data = &message[1..message.len() - 1];
    if data.iter().any(|&byte| byte >= 0x80) {
        return Err(crate::i18n::t(
            "SysEx with a status byte in the middle",
            "SysEx com byte de status no meio",
            "SysEx con un byte de estado en el medio",
        ));
    }
    if data.is_empty() {
        return Ok(vec![sysex7_packet(SYSEX7_COMPLETE, &[])]);
    }
    let mut packets = Vec::new();
    let mut offset = 0;
    while offset < data.len() {
        let end = (offset + 6).min(data.len());
        let chunk = &data[offset..end];
        let status = if offset == 0 && end == data.len() {
            SYSEX7_COMPLETE
        } else if offset == 0 {
            SYSEX7_START
        } else if end == data.len() {
            SYSEX7_END
        } else {
            SYSEX7_CONTINUE
        };
        packets.push(sysex7_packet(status, chunk));
        offset = end;
    }
    Ok(packets)
}

fn sysex7_packet(status: u32, data: &[u8]) -> Ump {
    let mut bytes = [0u8; 6];
    bytes[..data.len()].copy_from_slice(data);
    let first = (MT_SYSEX7 << 28)
        | (status << 20)
        | ((data.len() as u32) << 16)
        | ((bytes[0] as u32) << 8)
        | bytes[1] as u32;
    let second = ((bytes[2] as u32) << 24)
        | ((bytes[3] as u32) << 16)
        | ((bytes[4] as u32) << 8)
        | bytes[5] as u32;
    Ump::two(first, second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_on_becomes_one_midi1_packet() {
        let packets = midi1_to_ump(&[0x90, 60, 100]).unwrap();
        assert_eq!(packets, vec![Ump::one(0x2090_3C64)]);
    }

    #[test]
    fn program_change_and_clock_keep_their_status() {
        assert_eq!(
            midi1_to_ump(&[0xC3, 12]).unwrap(),
            vec![Ump::one(0x20C3_0C00)]
        );
        assert_eq!(midi1_to_ump(&[0xF8]).unwrap(), vec![Ump::one(0x10F8_0000)]);
        assert_eq!(midi1_to_ump(&[0xFF]).unwrap(), vec![Ump::one(0x10FF_0000)]);
    }

    #[test]
    fn short_sysex_is_one_complete_packet() {
        let packets = midi1_to_ump(&[0xF0, 0x7E, 0x7F, 0xF7]).unwrap();
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].len, 2);
        assert_eq!(packets[0].words[0] >> 28, 0x3);
        assert_eq!((packets[0].words[0] >> 20) & 0xF, SYSEX7_COMPLETE);
        assert_eq!((packets[0].words[0] >> 16) & 0xF, 2);
    }

    #[test]
    fn long_sysex_is_split_into_start_continue_and_end() {
        let mut message = vec![0xF0];
        message.extend(1..=13);
        message.push(0xF7);
        let packets = midi1_to_ump(&message).unwrap();
        assert_eq!(packets.len(), 3);
        assert_eq!((packets[0].words[0] >> 20) & 0xF, SYSEX7_START);
        assert_eq!((packets[1].words[0] >> 20) & 0xF, SYSEX7_CONTINUE);
        assert_eq!((packets[2].words[0] >> 20) & 0xF, SYSEX7_END);
        assert_eq!((packets[2].words[0] >> 16) & 0xF, 1);
    }
}
