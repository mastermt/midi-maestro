//! Ícone MIDI DIN da barra flutuante e a cor de cada botão de porta.

use crate::patch::NodeKind;

/// SVG do conector MIDI de 5 pinos, em branco, para ser tingido em cada botão.
pub const MIDI_DIN_SVG: &[u8] = include_bytes!("../assets/midi-din.svg");

/// Cor do ícone de cada botão da barra. As seis cores são diferentes entre si.
pub fn button_rgb(kind: NodeKind) -> [u8; 3] {
    match kind {
        NodeKind::Serial => [196, 132, 58],
        NodeKind::MidiIn => [46, 168, 92],
        NodeKind::MidiOut => [214, 122, 48],
        NodeKind::VirtualIn => [42, 148, 158],
        NodeKind::VirtualOut => [176, 92, 168],
        NodeKind::Rtp => [72, 122, 204],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_din_svg_draws_the_five_pin_connector() {
        let svg = std::str::from_utf8(MIDI_DIN_SVG).expect("svg utf-8");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("stroke-width=\"5\""));
        assert_eq!(svg.matches("A8 8 0").count(), 5);
    }

    #[test]
    fn each_palette_button_has_its_own_color() {
        let colors: Vec<[u8; 3]> = NodeKind::PALETTE.iter().copied().map(button_rgb).collect();
        for (index, color) in colors.iter().enumerate() {
            for other in colors.iter().skip(index + 1) {
                assert_ne!(color, other);
            }
        }
    }
}
