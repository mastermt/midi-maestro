//! Grafo de portas: nós, cabos e cópia de mensagens MIDI.

use crate::mapping::{apply_rules, MapRule};
use serde::{Deserialize, Serialize};

pub const MAX_NODES_PER_KIND: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Serial,
    MidiIn,
    MidiOut,
    VirtualIn,
    VirtualOut,
    Rtp,
}

impl NodeKind {
    pub const PALETTE: [Self; 6] = [
        Self::Serial,
        Self::MidiIn,
        Self::MidiOut,
        Self::VirtualIn,
        Self::VirtualOut,
        Self::Rtp,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Serial => "Serial",
            Self::MidiIn => "MIDI entrada",
            Self::MidiOut => "MIDI saída",
            Self::VirtualIn => "MIDI virtual entrada",
            Self::VirtualOut => "MIDI virtual saída",
            Self::Rtp => "RTP-MIDI",
        }
    }

    pub fn has_input(self) -> bool {
        matches!(
            self,
            Self::Serial | Self::MidiOut | Self::VirtualOut | Self::Rtp
        )
    }

    pub fn has_output(self) -> bool {
        matches!(
            self,
            Self::Serial | Self::MidiIn | Self::VirtualIn | Self::Rtp
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PatchNode {
    pub id: u64,
    pub kind: NodeKind,
    pub name: String,
    #[serde(default)]
    pub port: String,
    #[serde(default = "default_baud")]
    pub baud_rate: u32,
    #[serde(default)]
    pub expanded: bool,
    /// Abre a porta deste nó serial. Os outros tipos de nó ignoram este campo.
    #[serde(default)]
    pub serial_open: bool,
    #[serde(default)]
    pub rules: Vec<MapRule>,
    #[serde(default)]
    pub rtp_host: String,
    #[serde(default = "default_rtp_port")]
    pub rtp_port: u16,
    #[serde(default = "default_rtp_port")]
    pub rtp_remote_port: u16,
    /// Cliente convida o endereço remoto. Servidor só aceita convites.
    #[serde(default)]
    pub rtp_client: bool,
}

fn default_baud() -> u32 {
    115_200
}

fn default_rtp_port() -> u16 {
    5004
}

impl PatchNode {
    pub fn new(id: u64, kind: NodeKind, index: usize) -> Self {
        let name = match kind {
            NodeKind::VirtualIn => format!("MIDI Maestro In {index}"),
            NodeKind::VirtualOut => format!("MIDI Maestro Out {index}"),
            NodeKind::Rtp => format!("RTP-MIDI {index}"),
            other => format!("{} {index}", other.title()),
        };
        Self {
            id,
            kind,
            name,
            port: String::new(),
            baud_rate: 115_200,
            expanded: false,
            serial_open: false,
            rules: Vec::new(),
            rtp_host: String::new(),
            rtp_port: 5004,
            rtp_remote_port: 5004,
            rtp_client: false,
        }
    }

    /// O modo cliente só convida quando há um endereço.
    pub fn rtp_invites(&self) -> bool {
        self.rtp_client && !self.rtp_host.trim().is_empty()
    }

    /// Mapeamento antigo não gravava o modo: endereço preenchido era cliente.
    /// Porta ímpar vira a porta par do mesmo par.
    fn adopt_saved_rtp(&mut self, legacy_mode: bool) {
        if self.kind != NodeKind::Rtp {
            return;
        }
        if legacy_mode && !self.rtp_host.trim().is_empty() {
            self.rtp_client = true;
        }
        self.rtp_port = crate::rtp::saved_control_port(self.rtp_port);
    }
}

#[derive(Deserialize)]
struct PatchNodeFile {
    id: u64,
    kind: NodeKind,
    name: String,
    #[serde(default)]
    port: String,
    #[serde(default = "default_baud")]
    baud_rate: u32,
    #[serde(default)]
    expanded: bool,
    #[serde(default)]
    serial_open: bool,
    #[serde(default)]
    rules: Vec<MapRule>,
    #[serde(default)]
    rtp_host: String,
    #[serde(default = "default_rtp_port")]
    rtp_port: u16,
    #[serde(default = "default_rtp_port")]
    rtp_remote_port: u16,
    #[serde(default)]
    rtp_client: Option<bool>,
}

impl<'de> Deserialize<'de> for PatchNode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let file = PatchNodeFile::deserialize(deserializer)?;
        let legacy_mode = file.rtp_client.is_none();
        let mut node = Self {
            id: file.id,
            kind: file.kind,
            name: file.name,
            port: file.port,
            baud_rate: file.baud_rate,
            expanded: file.expanded,
            serial_open: file.serial_open,
            rules: file.rules,
            rtp_host: file.rtp_host,
            rtp_port: file.rtp_port,
            rtp_remote_port: file.rtp_remote_port,
            rtp_client: file.rtp_client.unwrap_or(false),
        };
        node.adopt_saved_rtp(legacy_mode);
        Ok(node)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedNode {
    pub x: f32,
    pub y: f32,
    pub node: PatchNode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWire {
    pub from: u64,
    pub to: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SavedPatch {
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub nodes: Vec<SavedNode>,
    #[serde(default)]
    pub wires: Vec<SavedWire>,
}

impl SavedPatch {
    pub fn cables(&self) -> Vec<(u64, u64)> {
        self.wires.iter().map(|wire| (wire.from, wire.to)).collect()
    }

    pub fn node(&self, id: u64) -> Option<&PatchNode> {
        self.nodes
            .iter()
            .find(|saved| saved.node.id == id)
            .map(|saved| &saved.node)
    }
}

/// Copia uma mensagem da origem para cada destino ligado, aplicando as regras do destino.
pub fn route_message(
    from: u64,
    message: &[u8],
    patch: &SavedPatch,
) -> Vec<(u64, Vec<u8>)> {
    let mut delivered = Vec::new();
    for wire in patch.wires.iter().filter(|wire| wire.from == from) {
        let Some(dest) = patch.node(wire.to) else {
            continue;
        };
        if let Some(mapped) = apply_rules(message, &dest.rules) {
            delivered.push((wire.to, mapped));
        }
    }
    delivered
}

pub fn would_cycle(wires: &[SavedWire], from: u64, to: u64) -> bool {
    if from == to {
        return true;
    }
    let mut stack = vec![to];
    let mut seen = Vec::new();
    while let Some(current) = stack.pop() {
        if current == from {
            return true;
        }
        if seen.contains(&current) {
            continue;
        }
        seen.push(current);
        for wire in wires.iter().filter(|wire| wire.from == current) {
            stack.push(wire.to);
        }
    }
    false
}

pub fn connection_allowed(from: &PatchNode, to: &PatchNode, wires: &[SavedWire]) -> Result<(), &'static str> {
    if !from.kind.has_output() {
        return Err("esta porta não tem saída");
    }
    if !to.kind.has_input() {
        return Err("esta porta não tem entrada");
    }
    if would_cycle(wires, from.id, to.id) {
        return Err("esse cabo fecharia um ciclo");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::MapRule;

    fn patch_with(nodes: Vec<PatchNode>, wires: Vec<SavedWire>) -> SavedPatch {
        SavedPatch {
            next_id: 10,
            nodes: nodes
                .into_iter()
                .enumerate()
                .map(|(index, node)| SavedNode {
                    x: index as f32,
                    y: 0.0,
                    node,
                })
                .collect(),
            wires,
        }
    }

    #[test]
    fn one_input_copies_to_two_outputs() {
        let mut source = PatchNode::new(1, NodeKind::Serial, 1);
        source.id = 1;
        let mut left = PatchNode::new(2, NodeKind::MidiOut, 1);
        left.id = 2;
        let mut right = PatchNode::new(3, NodeKind::MidiOut, 2);
        right.id = 3;
        let patch = patch_with(
            vec![source, left, right],
            vec![SavedWire { from: 1, to: 2 }, SavedWire { from: 1, to: 3 }],
        );
        let routed = route_message(1, &[0x90, 60, 100], &patch);
        assert_eq!(routed.len(), 2);
        assert_eq!(routed[0].1, vec![0x90, 60, 100]);
        assert_eq!(routed[1].1, vec![0x90, 60, 100]);
    }

    #[test]
    fn destination_rules_change_the_copied_message() {
        let source = PatchNode::new(1, NodeKind::MidiIn, 1);
        let mut dest = PatchNode::new(2, NodeKind::MidiOut, 1);
        dest.rules = vec![
            MapRule::Transpose { semitones: 2 },
            MapRule::BlockController { controller: 64 },
        ];
        let patch = patch_with(vec![source, dest], vec![SavedWire { from: 1, to: 2 }]);
        assert_eq!(
            route_message(1, &[0x90, 60, 90], &patch),
            vec![(2, vec![0x90, 62, 90])]
        );
        assert!(route_message(1, &[0xB0, 64, 127], &patch).is_empty());
    }

    #[test]
    fn a_serial_node_starts_with_the_port_closed() {
        let node = PatchNode::new(1, NodeKind::Serial, 1);
        assert!(!node.serial_open);
        let loaded: PatchNode = serde_json::from_str(
            r#"{"id":1,"kind":"serial","name":"Serial 1","port":"COM3","baud_rate":115200}"#,
        )
        .unwrap();
        assert!(!loaded.serial_open);
    }

    #[test]
    fn an_old_rtp_node_with_a_host_becomes_a_client() {
        let loaded: PatchNode = serde_json::from_str(
            r#"{"id":3,"kind":"rtp","name":"RTP-MIDI 1","rtp_host":"192.168.1.50","rtp_port":5005,"rtp_remote_port":5004}"#,
        )
        .unwrap();
        assert!(loaded.rtp_client);
        assert_eq!(loaded.rtp_port, 5004);
    }

    #[test]
    fn a_saved_server_keeps_its_host_without_becoming_a_client() {
        let loaded: PatchNode = serde_json::from_str(
            r#"{"id":3,"kind":"rtp","name":"RTP-MIDI 1","rtp_host":"192.168.1.50","rtp_port":5004,"rtp_remote_port":5004,"rtp_client":false}"#,
        )
        .unwrap();
        assert!(!loaded.rtp_client);
        assert_eq!(loaded.rtp_host, "192.168.1.50");
    }

    #[test]
    fn cables_cannot_close_a_cycle() {
        let wires = [SavedWire { from: 1, to: 2 }, SavedWire { from: 2, to: 3 }];
        assert!(would_cycle(&wires, 3, 1));
        assert!(!would_cycle(&wires, 1, 3));
        assert!(would_cycle(&wires, 2, 2));
    }
}
