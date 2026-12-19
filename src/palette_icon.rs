//! Ícone MIDI DIN da barra flutuante e a cor de cada botão de porta.

use crate::patch::NodeKind;
use std::sync::OnceLock;

/// SVG do conector MIDI de 5 pinos, como está no arquivo.
pub const MIDI_DIN_SVG: &[u8] = include_bytes!("../assets/midi-din.svg");

/// O mesmo desenho, com preenchimento e traço em branco, para a barra tingir cada botão.
pub fn tintable_midi_din_svg() -> &'static [u8] {
    static SVG: OnceLock<Vec<u8>> = OnceLock::new();
    SVG.get_or_init(|| whiten_paint(MIDI_DIN_SVG)).as_slice()
}

/// Troca as cores de `fill` e `stroke` por branco. `none` e `transparent` ficam como estão.
fn whiten_paint(svg: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(svg).expect("midi-din.svg precisa ser UTF-8");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((at, attr)) = next_paint_attr(rest) {
        out.push_str(&rest[..at]);
        out.push_str(attr);
        let after_name = &rest[at + attr.len()..];
        let Some(eq) = after_name.find('=') else {
            out.push_str(after_name);
            return out.into_bytes();
        };
        out.push_str(&after_name[..eq + 1]);
        let value_src = after_name[eq + 1..].trim_start();
        let skipped = after_name[eq + 1..].len() - value_src.len();
        out.push_str(&after_name[eq + 1..eq + 1 + skipped]);
        let Some((quote, value, consumed)) = quoted_value(value_src) else {
            rest = value_src;
            continue;
        };
        out.push(quote);
        if keeps_paint(value) {
            out.push_str(value);
        } else {
            out.push_str("#ffffff");
        }
        out.push(quote);
        rest = &value_src[consumed..];
    }
    out.push_str(rest);
    out.into_bytes()
}

fn next_paint_attr(text: &str) -> Option<(usize, &'static str)> {
    let fill = find_attr(text, "fill");
    let stroke = find_attr(text, "stroke");
    match (fill, stroke) {
        (Some(fill), Some(stroke)) if fill <= stroke => Some((fill, "fill")),
        (Some(_), Some(stroke)) => Some((stroke, "stroke")),
        (Some(fill), None) => Some((fill, "fill")),
        (None, Some(stroke)) => Some((stroke, "stroke")),
        (None, None) => None,
    }
}

fn find_attr(text: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(rel) = text[from..].find(name) {
        let at = from + rel;
        let before_ok = at == 0 || !is_name_char(text.as_bytes()[at - 1]);
        let after = at + name.len();
        let after_ok = after >= text.len() || !is_name_char(text.as_bytes()[after]);
        if before_ok && after_ok {
            let tail = text[after..].trim_start();
            if tail.starts_with('=') {
                return Some(at);
            }
        }
        from = at + name.len();
    }
    None
}

fn is_name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

fn quoted_value(text: &str) -> Option<(char, &str, usize)> {
    let mut chars = text.char_indices();
    let (_, quote) = chars.next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let start = quote.len_utf8();
    let end = text[start..].find(quote)? + start;
    Some((quote, &text[start..end], end + quote.len_utf8()))
}

fn keeps_paint(value: &str) -> bool {
    matches!(value.trim(), "none" | "transparent")
}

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
        assert!(svg.contains("<title>MIDI</title>"));
        assert!(svg.contains("<path"));
    }

    #[test]
    fn floating_bar_svg_is_white_so_each_button_can_tint_it() {
        let painted = std::str::from_utf8(tintable_midi_din_svg()).expect("svg utf-8");
        assert!(painted.contains("fill=\"#ffffff\""));
        assert!(painted.contains("stroke=\"#ffffff\""));
        assert!(!painted.contains("#0096da"));
        assert!(!painted.contains("#211e1f"));
        assert!(painted.contains("<path"));
        assert!(painted.contains("fill-rule=\"evenodd\""));
    }

    #[test]
    fn whitening_keeps_unpainted_shapes() {
        let svg = br##"<svg><circle fill="none" stroke="#211e1f"/><path fill='#0096da'/></svg>"##;
        let painted = String::from_utf8(whiten_paint(svg)).unwrap();
        assert_eq!(
            painted,
            "<svg><circle fill=\"none\" stroke=\"#ffffff\"/><path fill='#ffffff'/></svg>"
        );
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
