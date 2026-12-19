//! Texto curto para o registro de depuração.

pub fn describe_midi(buf: &[u8]) -> String {
    let Some(&status) = buf.first() else {
        return "mensagem MIDI vazia".into();
    };
    let tag = status & 0xF0;
    let channel = status & 0x0F;
    let data = |index: usize| buf.get(index).copied().unwrap_or(0);

    match tag {
        0x80 => format!(
            "Canal {}: nota {} off, velocidade {}",
            channel + 1,
            data(1),
            data(2)
        ),
        0x90 => format!(
            "Canal {}: nota {} on, velocidade {}",
            channel + 1,
            data(1),
            data(2)
        ),
        0xA0 => format!(
            "Canal {}: pressão da nota {} = {}",
            channel + 1,
            data(1),
            data(2)
        ),
        0xB0 => format!(
            "Canal {}: controlador {} = {}",
            channel + 1,
            data(1),
            data(2)
        ),
        0xC0 => format!("Canal {}: mudança de programa {}", channel + 1, data(1)),
        0xD0 => format!("Canal {}: pressão {}", channel + 1, data(1)),
        0xE0 => {
            let bend = u16::from(data(1)) | (u16::from(data(2)) << 7);
            format!("Canal {}: pitch bend {bend}", channel + 1)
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
        0xF0 => format!("Mensagem de sistema 0x{status:02X}"),
        _ => format!(
            "Mensagem MIDI desconhecida {}",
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
            describe_midi(&[0x91, 60, 100]),
            "Canal 2: nota 60 on, velocidade 100"
        );
    }

    #[test]
    fn pitch_bend_combines_lsb_and_msb() {
        assert_eq!(describe_midi(&[0xE0, 0x00, 0x40]), "Canal 1: pitch bend 8192");
    }
}
