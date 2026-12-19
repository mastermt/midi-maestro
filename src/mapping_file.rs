//! Arquivo JSON do mapeamento atual, para abrir o mesmo grafo em outro computador.

use crate::mapping::MapRule;
use crate::patch::{connection_allowed, NodeKind, SavedPatch, MAX_NODES_PER_KIND};
use crate::settings::BAUD_RATES;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const FORMAT: &str = "midi-maestro-mapping";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct MappingFile {
    format: String,
    version: u32,
    patch: SavedPatch,
}

pub fn encode(patch: &SavedPatch) -> Result<String, String> {
    let patch = prepare(patch.clone())?;
    let file = MappingFile {
        format: FORMAT.into(),
        version: VERSION,
        patch,
    };
    serde_json::to_string_pretty(&file).map_err(|err| err.to_string())
}

pub fn decode(text: &str) -> Result<SavedPatch, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| format!("o arquivo não é um JSON válido: {err}"))?;
    let patch = if value.get("format").is_some() || value.get("patch").is_some() {
        let file: MappingFile = serde_json::from_value(value)
            .map_err(|err| format!("o arquivo de mapeamento está incompleto: {err}"))?;
        if file.format != FORMAT {
            return Err("este arquivo não é um mapeamento do MIDI Maestro".into());
        }
        if file.version != VERSION {
            return Err(format!(
                "este mapeamento usa a versão {}, e este programa lê a versão {VERSION}",
                file.version
            ));
        }
        file.patch
    } else if is_bare_patch(&value) {
        serde_json::from_value(value)
            .map_err(|err| format!("o arquivo não contém um mapeamento: {err}"))?
    } else {
        return Err("este arquivo não é um mapeamento do MIDI Maestro".into());
    };
    prepare(patch)
}

pub fn save_to_path(path: &Path, patch: &SavedPatch) -> Result<(), String> {
    let text = encode(patch)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
    }
    fs::write(path, text).map_err(|err| format!("não foi possível gravar o mapeamento: {err}"))
}

pub fn load_from_path(path: &Path) -> Result<SavedPatch, String> {
    let text = fs::read_to_string(path)
        .map_err(|err| format!("não foi possível ler o mapeamento: {err}"))?;
    decode(&text)
}

pub fn with_json_extension(path: &Path) -> std::path::PathBuf {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        path.to_path_buf()
    } else {
        let mut owned = path.to_path_buf();
        owned.set_extension("json");
        owned
    }
}

fn is_bare_patch(value: &serde_json::Value) -> bool {
    value
        .as_object()
        .and_then(|object| object.get("nodes"))
        .is_some_and(serde_json::Value::is_array)
}

fn prepare(mut patch: SavedPatch) -> Result<SavedPatch, String> {
    let mut ids = HashSet::new();
    let mut counts = [0usize; 6];
    let mut max_id = 0u64;
    for saved in &patch.nodes {
        let node = &saved.node;
        if node.id == 0 {
            return Err("há um nó sem identificador".into());
        }
        if !ids.insert(node.id) {
            return Err(format!("o nó {} aparece mais de uma vez", node.id));
        }
        max_id = max_id.max(node.id);
        let index = NodeKind::PALETTE
            .iter()
            .position(|kind| *kind == node.kind)
            .ok_or_else(|| "há um tipo de nó desconhecido".to_string())?;
        counts[index] += 1;
        if counts[index] > MAX_NODES_PER_KIND {
            return Err(format!(
                "há mais de {MAX_NODES_PER_KIND} nós de {}",
                node.kind.title()
            ));
        }
        if !saved.x.is_finite() || !saved.y.is_finite() {
            return Err(format!("o nó {} tem uma posição inválida", node.id));
        }
        validate_node(node)?;
    }

    let mut accepted = Vec::new();
    for wire in &patch.wires {
        let Some(from) = patch.node(wire.from) else {
            return Err(format!("um cabo sai do nó {}, que não existe", wire.from));
        };
        let Some(to) = patch.node(wire.to) else {
            return Err(format!("um cabo chega ao nó {}, que não existe", wire.to));
        };
        connection_allowed(from, to, &accepted).map_err(|reason| {
            format!(
                "o cabo de {} para {} não pode ser aberto: {reason}",
                wire.from, wire.to
            )
        })?;
        accepted.push(*wire);
    }

    if patch.next_id <= max_id {
        patch.next_id = max_id + 1;
    }
    Ok(patch)
}

fn validate_node(node: &crate::patch::PatchNode) -> Result<(), String> {
    if node.kind == NodeKind::Serial && !BAUD_RATES.contains(&node.baud_rate) {
        return Err(format!(
            "o nó {} usa uma taxa serial que este programa não oferece",
            node.id
        ));
    }
    if node.kind == NodeKind::Rtp && (node.rtp_port == 0 || node.rtp_remote_port == 0) {
        return Err(format!("o nó {} tem uma porta RTP-MIDI inválida", node.id));
    }
    for rule in &node.rules {
        validate_rule(rule).map_err(|reason| format!("o nó {}: {reason}", node.id))?;
    }
    Ok(())
}

fn validate_rule(rule: &MapRule) -> Result<(), String> {
    match rule {
        MapRule::Transpose { semitones } if !(-12..=12).contains(semitones) => {
            Err("a transposição precisa ficar entre -12 e 12 semitons".into())
        }
        MapRule::Octave { octaves } if !(-4..=4).contains(octaves) => {
            Err("o deslocamento de oitava precisa ficar entre -4 e 4".into())
        }
        MapRule::BlockController { controller } if *controller > 127 => {
            Err("o controle precisa ficar entre 0 e 127".into())
        }
        MapRule::RemapController { from, to } if *from > 127 || *to > 127 => {
            Err("o controle precisa ficar entre 0 e 127".into())
        }
        MapRule::RemapChannel { from, to } if *from > 16 || !(1..=16).contains(to) => {
            Err("o canal precisa ficar entre 1 e 16".into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::MapRule;
    use crate::patch::{PatchNode, SavedNode, SavedWire};

    fn sample_patch() -> SavedPatch {
        let mut source = PatchNode::new(1, NodeKind::Serial, 1);
        source.port = "COM3".into();
        source.baud_rate = 31_250;
        let mut dest = PatchNode::new(2, NodeKind::MidiOut, 1);
        dest.port = "Sintetizador".into();
        dest.rules = vec![
            MapRule::Transpose { semitones: 2 },
            MapRule::BlockController { controller: 64 },
        ];
        SavedPatch {
            next_id: 3,
            nodes: vec![
                SavedNode {
                    x: 40.0,
                    y: 80.0,
                    node: source,
                },
                SavedNode {
                    x: 360.0,
                    y: 80.0,
                    node: dest,
                },
            ],
            wires: vec![SavedWire { from: 1, to: 2 }],
        }
    }

    #[test]
    fn mapping_round_trips_through_json_text() {
        let patch = sample_patch();
        let text = encode(&patch).unwrap();
        assert!(text.contains("\"format\": \"midi-maestro-mapping\""));
        assert!(text.contains("\"semitones\": 2"));
        assert_eq!(decode(&text).unwrap(), patch);
    }

    #[test]
    fn a_bare_patch_can_still_be_opened() {
        let patch = sample_patch();
        let text = serde_json::to_string(&patch).unwrap();
        assert_eq!(decode(&text).unwrap(), patch);
    }

    #[test]
    fn mapping_file_can_move_to_another_folder() {
        let dir = std::env::temp_dir().join(format!(
            "midi-maestro-mapping-{}",
            std::process::id()
        ));
        let path = dir.join("estudio.json");
        let patch = sample_patch();
        save_to_path(&path, &patch).unwrap();
        let loaded = load_from_path(&path).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(loaded, patch);
    }

    #[test]
    fn a_cable_to_a_missing_node_is_rejected() {
        let mut patch = sample_patch();
        patch.wires.push(SavedWire { from: 1, to: 9 });
        let err = encode(&patch).unwrap_err();
        assert!(err.contains("não existe"));
    }

    #[test]
    fn a_cycle_is_rejected() {
        let mut patch = sample_patch();
        patch.nodes[0].node.kind = NodeKind::Rtp;
        patch.nodes[1].node.kind = NodeKind::Rtp;
        patch.wires.push(SavedWire { from: 2, to: 1 });
        let err = decode(&serde_json::to_string(&MappingFile {
            format: FORMAT.into(),
            version: VERSION,
            patch,
        }).unwrap())
        .unwrap_err();
        assert!(err.contains("ciclo"));
    }

    #[test]
    fn an_unknown_format_is_rejected() {
        let text = r#"{"format":"outro","version":1,"patch":{"nodes":[],"wires":[]}}"#;
        let err = decode(text).unwrap_err();
        assert!(err.contains("não é um mapeamento"));
    }

    #[test]
    fn unrelated_json_is_rejected() {
        let dir = std::env::temp_dir().join(format!(
            "midi-maestro-unrelated-{}",
            std::process::id()
        ));
        let path = dir.join("notas.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, r#"{"title":"lista","items":[1,2,3]}"#).unwrap();
        let err = load_from_path(&path).unwrap_err();
        let _ = fs::remove_dir_all(&dir);
        assert!(err.contains("não é um mapeamento"));
        assert!(decode("{}").is_err());
        assert!(decode(r#"{"next_id":1,"wires":[]}"#).is_err());
    }

    #[test]
    fn save_path_gets_a_json_extension() {
        let path = with_json_extension(Path::new("/tmp/mapeamento"));
        assert_eq!(path, Path::new("/tmp/mapeamento.json"));
    }
}
