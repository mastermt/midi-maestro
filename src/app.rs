use serial_midi::bridge::{
    list_midi_inputs, list_midi_outputs, list_serial_ports, Bridge, BridgeConfig, BridgeEvent,
};
use serial_midi::mapping::{
    default_rule, MapRule, MidiOutputRoute, RuleTemplate, VoiceKind, MAX_MIDI_OUTPUTS,
};
use serial_midi::settings::{FlowControl, Parity, Settings, BAUD_RATES};
use eframe::egui::{self, Color32, RichText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const NOT_CONNECTED: &str = "(não conectado)";

pub struct SerialMidiApp {
    settings: Settings,
    bridge_on: bool,
    serial_ports: Vec<String>,
    midi_ins: Vec<String>,
    midi_outs: Vec<String>,
    bridge: Option<Bridge>,
    log: Vec<String>,
    show_settings: bool,
    show_about: bool,
    serial_lit_until: Option<Instant>,
    midi_in_lit_until: Option<Instant>,
    midi_out_lit_until: Option<Instant>,
    last_error: Option<String>,
    debug_enabled: Arc<AtomicBool>,
    output_routes: Arc<Mutex<Vec<MidiOutputRoute>>>,
    show_maps: bool,
}

impl SerialMidiApp {
    pub fn new() -> Self {
        let mut settings = Settings::load();
        settings.normalize_outputs();
        let debug_enabled = Arc::new(AtomicBool::new(settings.debug));
        let output_routes = Arc::new(Mutex::new(settings.midi_outputs.clone()));
        let mut app = Self {
            settings,
            debug_enabled,
            output_routes,
            show_maps: false,
            bridge_on: false,
            serial_ports: Vec::new(),
            midi_ins: Vec::new(),
            midi_outs: Vec::new(),
            bridge: None,
            log: Vec::new(),
            show_settings: false,
            show_about: false,
            serial_lit_until: None,
            midi_in_lit_until: None,
            midi_out_lit_until: None,
            last_error: None,
        };
        app.refresh_ports();
        app
    }

    fn refresh_ports(&mut self) {
        self.serial_ports = list_serial_ports();
        match list_midi_inputs() {
            Ok(ports) => self.midi_ins = ports,
            Err(err) => self.push_log(format!("Falha ao listar entradas MIDI: {err}")),
        }
        match list_midi_outputs() {
            Ok(ports) => self.midi_outs = ports,
            Err(err) => self.push_log(format!("Falha ao listar saídas MIDI: {err}")),
        }
        if !self.settings.last_serial_port.is_empty()
            && !self.serial_ports.contains(&self.settings.last_serial_port)
        {
            // Mantém o nome salvo mesmo se a porta sumiu, para o usuário ver a escolha anterior.
        }
    }

    fn push_log(&mut self, line: String) {
        self.log.push(line);
        let limit = self.settings.scrollback.max(2);
        if self.log.len() > limit {
            let extra = self.log.len() - limit;
            self.log.drain(..extra);
        }
    }

    fn persist(&mut self) {
        self.settings.normalize_outputs();
        self.sync_routes();
        if let Err(err) = self.settings.save() {
            self.last_error = Some(err);
        }
    }

    fn sync_routes(&mut self) {
        if let Ok(mut routes) = self.output_routes.lock() {
            *routes = self.settings.midi_outputs.clone();
        }
    }

    fn restart_bridge(&mut self) {
        self.bridge = None;
        if !self.bridge_on {
            return;
        }
        let serial = empty_to_none(&self.settings.last_serial_port);
        let midi_in = empty_to_none(&self.settings.last_midi_in);
        let has_output = self
            .settings
            .midi_outputs
            .iter()
            .any(|route| route.enabled && !route.port.is_empty());
        if serial.is_none() && midi_in.is_none() && !has_output {
            self.bridge_on = false;
            self.push_log("Escolha ao menos uma porta antes de ligar a ponte.".into());
            return;
        }
        self.log.clear();
        self.debug_enabled
            .store(self.settings.debug, Ordering::Relaxed);
        self.sync_routes();
        match Bridge::start(BridgeConfig {
            serial_port: serial,
            midi_in,
            settings: self.settings.clone(),
            debug: self.debug_enabled.clone(),
            outputs: self.output_routes.clone(),
        }) {
            Ok(bridge) => self.bridge = Some(bridge),
            Err(err) => {
                self.bridge_on = false;
                self.push_log(err);
            }
        }
        self.persist();
    }

    fn drain_bridge(&mut self) {
        let Some(bridge) = self.bridge.as_ref() else {
            return;
        };
        let events = bridge.poll();
        let now = Instant::now();
        for event in events {
            match event {
                BridgeEvent::Status(line) => self.push_log(line),
                BridgeEvent::Debug(line) => {
                    if self.settings.debug {
                        self.push_log(line);
                    }
                }
                BridgeEvent::SerialActivity => {
                    self.serial_lit_until = Some(now + Duration::from_millis(120));
                }
                BridgeEvent::MidiInActivity => {
                    self.midi_in_lit_until = Some(now + Duration::from_millis(120));
                }
                BridgeEvent::MidiOutActivity => {
                    self.midi_out_lit_until = Some(now + Duration::from_millis(120));
                }
            }
        }
    }
}

impl eframe::App for SerialMidiApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_bridge();
        if self.bridge.is_some() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("Arquivo", |ui| {
                    if ui.button("Preferências...").clicked() {
                        self.show_settings = true;
                        ui.close();
                    }
                    if ui.button("Sair").clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Ajuda", |ui| {
                    if ui.button("Sobre").clicked() {
                        self.show_about = true;
                        ui.close();
                    }
                });
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Ponte Serial ↔ MIDI");
            ui.label(
                RichText::new(
                    "Reimplementação independente para ligar dispositivos seriais, como Arduinos, a portas MIDI.",
                )
                .weak(),
            );
            ui.add_space(8.0);

            let mut changed = false;
            ui.horizontal(|ui| {
                let mut on = self.bridge_on;
                if ui.checkbox(&mut on, "Ponte serial ↔ MIDI ligada").changed() {
                    self.bridge_on = on;
                    changed = true;
                }
                if ui.button("Atualizar portas").clicked() {
                    self.refresh_ports();
                }
                if ui.button("Abrir").clicked() {
                    self.bridge_on = true;
                    changed = true;
                }
                if ui.button("Fechar").clicked() {
                    self.bridge_on = false;
                    changed = true;
                }
            });

            ui.add_space(8.0);
            ui.columns(2, |columns| {
                columns[0].group(|ui| {
                    ui.label("Porta serial");
                    let previous = self.settings.last_serial_port.clone();
                    port_combo(
                        ui,
                        "serial",
                        &mut self.settings.last_serial_port,
                        &self.serial_ports,
                    );
                    if self.settings.last_serial_port != previous {
                        changed = true;
                    }
                    ui.horizontal(|ui| {
                        ui.label("Baud");
                        let previous_baud = self.settings.baud_rate;
                        egui::ComboBox::from_id_salt("baud")
                            .selected_text(self.settings.baud_rate.to_string())
                            .show_ui(ui, |ui| {
                                for rate in BAUD_RATES {
                                    ui.selectable_value(
                                        &mut self.settings.baud_rate,
                                        *rate,
                                        rate.to_string(),
                                    );
                                }
                            });
                        if self.settings.baud_rate != previous_baud {
                            changed = true;
                        }
                        led(ui, lit(self.serial_lit_until));
                        ui.label("serial");
                    });
                });

                columns[1].group(|ui| {
                    ui.label("MIDI Out  (serial → MIDI)");
                    let active = self
                        .settings
                        .midi_outputs
                        .iter()
                        .filter(|route| route.enabled && !route.port.is_empty())
                        .count();
                    ui.horizontal(|ui| {
                        ui.label(format!("{active} de {} saídas", MAX_MIDI_OUTPUTS));
                        led(ui, lit(self.midi_out_lit_until));
                    });
                    if ui.button("Saídas e mapas...").clicked() {
                        self.show_maps = true;
                    }

                    ui.add_space(6.0);
                    ui.label("MIDI In  (MIDI → serial)");
                    let previous_in = self.settings.last_midi_in.clone();
                    ui.horizontal(|ui| {
                        port_combo(
                            ui,
                            "midi-in",
                            &mut self.settings.last_midi_in,
                            &self.midi_ins,
                        );
                        led(ui, lit(self.midi_in_lit_until));
                    });
                    if self.settings.last_midi_in != previous_in {
                        changed = true;
                    }
                });
            });

            ui.add_space(8.0);
            if ui
                .checkbox(&mut self.settings.debug, "Depurar mensagens MIDI")
                .changed()
            {
                self.debug_enabled
                    .store(self.settings.debug, Ordering::Relaxed);
                self.persist();
                if self.settings.debug {
                    self.push_log("Depuração de mensagens MIDI ligada.".into());
                } else {
                    self.push_log("Depuração de mensagens MIDI desligada.".into());
                }
            }

            ui.separator();
            ui.label("Registro");
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.log.is_empty() {
                        ui.label(RichText::new("Sem mensagens.").weak());
                    }
                    for line in &self.log {
                        ui.monospace(line);
                    }
                });

            if let Some(err) = &self.last_error {
                ui.colored_label(Color32::LIGHT_RED, err);
            }

            if changed {
                self.persist();
                self.restart_bridge();
            }
        });

        if self.show_maps {
            self.maps_window(ui.ctx());
        }
        if self.show_settings {
            self.settings_window(ui.ctx());
        }
        if self.show_about {
            self.about_window(ui.ctx());
        }
    }

    fn on_exit(&mut self) {
        self.bridge = None;
        self.persist();
    }
}

impl SerialMidiApp {
    fn maps_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut ports_changed = false;
        let mut rules_changed = false;
        egui::Window::new("Saídas MIDI e mapas")
            .open(&mut open)
            .default_size([720.0, 520.0])
            .show(ctx, |ui| {
                ui.label("A serial pode ser copiada para até 16 saídas. Cada saída tem uma lista de regras, aplicadas em ordem, como no Data Mapping do MIDI-OX.");
                ui.label("Transposição e oitavas se somam. Notas fora de 0–127 não são copiadas. Sustain é o controle 64.");
                ui.add_space(6.0);
                if self.settings.midi_outputs.len() < MAX_MIDI_OUTPUTS
                    && ui.button("Adicionar saída").clicked()
                {
                    self.settings.midi_outputs.push(MidiOutputRoute::default());
                    ports_changed = true;
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut remove_output = None;
                    for (index, route) in self.settings.midi_outputs.iter_mut().enumerate() {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .checkbox(&mut route.enabled, format!("Saída {}", index + 1))
                                    .changed()
                                {
                                    ports_changed = true;
                                }
                                let previous = route.port.clone();
                                port_combo(
                                    ui,
                                    &format!("map-out-{index}"),
                                    &mut route.port,
                                    &self.midi_outs,
                                );
                                if route.port != previous {
                                    ports_changed = true;
                                }
                                if ui.button("Remover").clicked() {
                                    remove_output = Some(index);
                                }
                            });
                            let mut remove_rule = None;
                            for (rule_index, rule) in route.rules.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{}. {}", rule_index + 1, rule.label()));
                                    if edit_rule(ui, index, rule_index, rule) {
                                        rules_changed = true;
                                    }
                                    if ui.button("Tirar").clicked() {
                                        remove_rule = Some(rule_index);
                                    }
                                });
                            }
                            if let Some(rule_index) = remove_rule {
                                route.rules.remove(rule_index);
                                rules_changed = true;
                            }
                            ui.horizontal(|ui| {
                                for template in RuleTemplate::ALL {
                                    if ui.button(template.label()).clicked() {
                                        route.rules.push(default_rule(template));
                                        rules_changed = true;
                                    }
                                }
                            });
                        });
                    }
                    if let Some(index) = remove_output {
                        self.settings.midi_outputs.remove(index);
                        ports_changed = true;
                    }
                });
            });
        self.show_maps = open;
        if ports_changed || rules_changed {
            self.persist();
        }
        if ports_changed && self.bridge_on {
            self.restart_bridge();
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut apply = false;
        egui::Window::new("Preferências")
            .open(&mut open)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label("Porta serial");
                egui::Grid::new("serial-settings").show(ui, |ui| {
                    ui.label("Bits de dados");
                    egui::ComboBox::from_id_salt("data-bits")
                        .selected_text(self.settings.data_bits.to_string())
                        .show_ui(ui, |ui| {
                            for bits in [5, 6, 7, 8] {
                                ui.selectable_value(&mut self.settings.data_bits, bits, bits.to_string());
                            }
                        });
                    ui.end_row();

                    ui.label("Paridade");
                    egui::ComboBox::from_id_salt("parity")
                        .selected_text(parity_label(self.settings.parity))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.parity, Parity::None, "Nenhuma");
                            ui.selectable_value(&mut self.settings.parity, Parity::Odd, "Ímpar");
                            ui.selectable_value(&mut self.settings.parity, Parity::Even, "Par");
                        });
                    ui.end_row();

                    ui.label("Bits de parada");
                    egui::ComboBox::from_id_salt("stop-bits")
                        .selected_text(self.settings.stop_bits.to_string())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.stop_bits, 1, "1");
                            ui.selectable_value(&mut self.settings.stop_bits, 2, "2");
                        });
                    ui.end_row();

                    ui.label("Controle de fluxo");
                    egui::ComboBox::from_id_salt("flow")
                        .selected_text(flow_label(self.settings.flow_control))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.settings.flow_control,
                                FlowControl::None,
                                "Nenhum",
                            );
                            ui.selectable_value(
                                &mut self.settings.flow_control,
                                FlowControl::Hardware,
                                "Hardware",
                            );
                            ui.selectable_value(
                                &mut self.settings.flow_control,
                                FlowControl::Software,
                                "XON/XOFF",
                            );
                        });
                    ui.end_row();

                    ui.label("Linhas do registro");
                    ui.add(egui::DragValue::new(&mut self.settings.scrollback).range(2..=2000));
                    ui.end_row();
                });

                ui.horizontal(|ui| {
                    if ui.button("Restaurar padrões").clicked() {
                        self.settings.reset_serial_defaults();
                    }
                    if ui.button("Aplicar").clicked() {
                        apply = true;
                    }
                });
            });
        if apply {
            self.persist();
            if self.bridge_on {
                self.restart_bridge();
            }
            self.show_settings = false;
        } else {
            self.show_settings = open;
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        egui::Window::new("Sobre")
            .open(&mut open)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label("serial-midi é uma ponte gráfica entre porta serial e MIDI.");
                ui.label("O objetivo é o mesmo de pontes como a Hairless MIDI-Serial Bridge:");
                ui.label("fazer um Arduino ou outro dispositivo serial enviar e receber MIDI.");
                ui.label("Este programa é uma reimplementação independente em Rust e egui.");
                ui.label("Não é o projeto original Hairless MIDI<->Serial Bridge.");
            });
        self.show_about = open;
    }
}

fn edit_rule(ui: &mut egui::Ui, output: usize, rule: usize, item: &mut MapRule) -> bool {
    let id = format!("rule-{output}-{rule}");
    match item {
        MapRule::Transpose { semitones } => ui
            .add(egui::DragValue::new(semitones).range(-12..=12).suffix(" semitons"))
            .changed(),
        MapRule::Octave { octaves } => ui
            .add(egui::DragValue::new(octaves).range(-4..=4).suffix(" oitavas"))
            .changed(),
        MapRule::BlockController { controller } => {
            let mut value = i32::from(*controller);
            let changed = ui
                .add(egui::DragValue::new(&mut value).range(0..=127).prefix("CC "))
                .changed();
            *controller = value as u8;
            if *controller == 64 {
                ui.label("sustain");
            }
            changed
        }
        MapRule::RemapController { from, to } => {
            let mut from_value = i32::from(*from);
            let mut to_value = i32::from(*to);
            let changed_from = ui
                .add(egui::DragValue::new(&mut from_value).range(0..=127).prefix("de CC "))
                .changed();
            let changed_to = ui
                .add(egui::DragValue::new(&mut to_value).range(0..=127).prefix("para CC "))
                .changed();
            *from = from_value as u8;
            *to = to_value as u8;
            changed_from || changed_to
        }
        MapRule::RemapChannel { from, to } => {
            let mut changed = false;
            egui::ComboBox::from_id_salt(format!("{id}-from"))
                .selected_text(if *from == 0 {
                    "qualquer canal".to_string()
                } else {
                    format!("canal {from}")
                })
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(from, 0, "qualquer canal").changed();
                    for channel in 1..=16 {
                        changed |= ui
                            .selectable_value(from, channel, format!("canal {channel}"))
                            .changed();
                    }
                });
            let mut to_value = i32::from(*to);
            changed |= ui
                .add(egui::DragValue::new(&mut to_value).range(1..=16).prefix("para "))
                .changed();
            *to = to_value as u8;
            changed
        }
        MapRule::BlockKind { message } => {
            let mut changed = false;
            egui::ComboBox::from_id_salt(format!("{id}-kind"))
                .selected_text(message.label())
                .show_ui(ui, |ui| {
                    for kind in [
                        VoiceKind::Note,
                        VoiceKind::Control,
                        VoiceKind::Program,
                        VoiceKind::PitchBend,
                        VoiceKind::Aftertouch,
                    ] {
                        changed |= ui.selectable_value(message, kind, kind.label()).changed();
                    }
                });
            changed
        }
    }
}

fn port_combo(ui: &mut egui::Ui, id: &str, current: &mut String, ports: &[String]) {
    let selected = if current.is_empty() {
        NOT_CONNECTED.to_string()
    } else {
        current.clone()
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(260.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(current, String::new(), NOT_CONNECTED);
            for port in ports {
                ui.selectable_value(current, port.clone(), port);
            }
        });
}

fn led(ui: &mut egui::Ui, on: bool) {
    let color = if on {
        Color32::from_rgb(80, 200, 90)
    } else {
        Color32::from_rgb(70, 70, 70)
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
}

fn lit(until: Option<Instant>) -> bool {
    until.is_some_and(|instant| Instant::now() < instant)
}

fn empty_to_none(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn parity_label(parity: Parity) -> &'static str {
    match parity {
        Parity::None => "Nenhuma",
        Parity::Odd => "Ímpar",
        Parity::Even => "Par",
    }
}

fn flow_label(flow: FlowControl) -> &'static str {
    match flow {
        FlowControl::None => "Nenhum",
        FlowControl::Hardware => "Hardware",
        FlowControl::Software => "XON/XOFF",
    }
}
