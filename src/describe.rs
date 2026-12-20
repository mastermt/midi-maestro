//! Texto curto para o registro de depuração.

pub fn describe_midi(buf: &[u8]) -> String {
    describe_midi_in(buf, crate::i18n::current())
}

pub fn describe_midi_in(buf: &[u8], language: crate::i18n::Language) -> String {
    use crate::i18n::pick;
    let Some(&status) = buf.first() else {
        return pick(language, "empty MIDI message", "mensagem MIDI vazia", "mensaje MIDI vacío").into();
    };
    let tag = status & 0xF0;
    let channel = status & 0x0F;
    let data = |index: usize| buf.get(index).copied().unwrap_or(0);
    let channel_word = pick(language, "Channel", "Canal", "Canal");

    match tag {
        0x80 => format!(
            "{channel_word} {}: {} {} off, {} {}",
            channel + 1,
            pick(language, "note", "nota", "nota"),
            data(1),
            pick(language, "velocity", "velocidade", "velocidad"),
            data(2)
        ),
        0x90 => format!(
            "{channel_word} {}: {} {} on, {} {}",
            channel + 1,
            pick(language, "note", "nota", "nota"),
            data(1),
            pick(language, "velocity", "velocidade", "velocidad"),
            data(2)
        ),
        0xA0 => format!(
            "{channel_word} {}: {} {} = {}",
            channel + 1,
            pick(language, "note pressure", "pressão da nota", "presión de nota"),
            data(1),
            data(2)
        ),
        0xB0 => format!(
            "{channel_word} {}: {} {} = {}",
            channel + 1,
            pick(language, "controller", "controlador", "controlador"),
            data(1),
            data(2)
        ),
        0xC0 => format!(
            "{channel_word} {}: {} {}",
            channel + 1,
            pick(language, "program change", "mudança de programa", "cambio de programa"),
            data(1)
        ),
        0xD0 => format!(
            "{channel_word} {}: {} {}",
            channel + 1,
            pick(language, "pressure", "pressão", "presión"),
            data(1)
        ),
        0xE0 => {
            let bend = u16::from(data(1)) | (u16::from(data(2)) << 7);
            format!("{channel_word} {}: pitch bend {bend}", channel + 1)
        }
        0xF0 if status == 0xF0 => {
            let mut text = String::from("SysEx:");
            for byte in buf.iter().skip(1) {
                if *byte == 0xF7 {
                    break;
                }
                text.push_str(&format!(" {byte:02X}"));
            }
            text
        }
        0xF0 => format!(
            "{} 0x{status:02X}",
            pick(language, "System message", "Mensagem de sistema", "Mensaje de sistema")
        ),
        _ => format!(
            "{} {}",
            pick(language, "Unknown MIDI message", "Mensagem MIDI desconhecida", "Mensaje MIDI desconocido"),
            buf.iter()
                .map(|byte| format!("{byte:02X}"))
                .collect::<Vec<_>>()
                .join(" ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_note_on_with_channel_numbers_starting_at_one() {
        assert_eq!(
            describe_midi_in(&[0x91, 60, 100], crate::i18n::Language::Portuguese),
            "Canal 2: nota 60 on, velocidade 100"
        );
        assert_eq!(
            describe_midi_in(&[0x91, 60, 100], crate::i18n::Language::English),
            "Channel 2: note 60 on, velocity 100"
        );
        assert_eq!(
            describe_midi_in(&[0x91, 60, 100], crate::i18n::Language::Spanish),
            "Canal 2: nota 60 on, velocidad 100"
        );
    }

    #[test]
    fn pitch_bend_combines_lsb_and_msb() {
        assert_eq!(
            describe_midi_in(&[0xE0, 0x00, 0x40], crate::i18n::Language::Portuguese),
            "Canal 1: pitch bend 8192"
        );
    }
}
