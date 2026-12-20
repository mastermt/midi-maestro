use eframe::egui::{self, Color32, RichText};
use egui_snarl::ui::{PinInfo, SnarlStyle, SnarlViewer, WireStyle};
use egui_snarl::{InPin, NodeId, OutPin, Snarl};
use midi_maestro::bridge::{list_midi_inputs, list_midi_outputs, list_serial_ports};
use midi_maestro::engine::{publish_live, Engine, EngineConfig, EngineEvent};
use midi_maestro::rtp::{validate_control_port, PortAllocator, RtpConfig, RtpStatus};
use midi_maestro::mapping::{default_rule, MapRule, RuleTemplate, VoiceKind};
use midi_maestro::mapping_file;
use midi_maestro::palette_icon::{button_rgb, tintable_midi_din_svg};
use midi_maestro::patch::{
    connection_allowed, NodeKind, PatchNode, SavedNode, SavedPatch, SavedWire, MAX_NODES_PER_KIND,
};
use midi_maestro::settings::{FlowControl, Parity, Settings, BAUD_RATES};
use midi_maestro::theme::{self, ButtonStyle, FontChoice, ThemeColors, ThemePreset, ThemeSettings};
use midi_maestro::transcription::{
    save_smf, with_mid_extension, CurveKind, PianoNote, TakeRecorder, Transport,
};
use midi_maestro::window_place::{
    fill_monitor, maximize_on_monitor, maximized_placement_is_wrong, monitor_for_window,
    monitor_work_areas, window_rect, ScreenRect,
};
use midi_maestro::virtual_midi::{virtual_output_help, virtual_port_help, virtual_ports_available};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};


#[derive(Clone, Copy)]
enum MappingDialog {
    Save,
    Open,
}

pub struct SerialMidiApp {
    settings: Settings,
    snarl: Snarl<PatchNode>,
    serial_ports: Vec<String>,
    midi_ins: Vec<String>,
    midi_outs: Vec<String>,
    engine: Option<Engine>,
    live: Arc<Mutex<SavedPatch>>,
    log: Vec<String>,
    show_settings: bool,
    show_theme: bool,
    show_about: bool,
    mapping_dialog: Option<MappingDialog>,
    mapping_path: String,
    applied_theme: Option<ThemeSettings>,
    lit_until: HashMap<u64, Instant>,
    last_error: Option<String>,
    debug_enabled: Arc<AtomicBool>,
    ports_dirty: bool,
    graph_dirty: bool,
    rtp_ports: PortAllocator,
    rtp_edits: HashMap<u64, String>,
    home_monitor: Option<ScreenRect>,
    maximize_fixes: u8,
    show_transcription: bool,
    take: Arc<Mutex<TakeRecorder>>,
    playback_stop: Option<Arc<AtomicBool>>,
    playback_done: Option<Arc<AtomicBool>>,
    playback_thread: Option<JoinHandle<()>>,
    midi_save_path: String,
    midi_save_open: bool,
    pending_midi: Option<Vec<u8>>,
}

impl SerialMidiApp {
    fn keep_maximize_on_one_monitor(&mut self, frame: &eframe::Frame) {
        let Some(window) = frame.winit_window() else {
            return;
        };
        let monitors = monitor_work_areas(window);
        let Some(rect) = window_rect(window) else {
            return;
        };
        if !window.is_maximized() {
            self.home_monitor = monitor_for_window(rect, &monitors);
            self.maximize_fixes = 0;
            return;
        }
        if !maximized_placement_is_wrong(rect, &monitors, self.home_monitor) {
            self.maximize_fixes = 0;
            return;
        }
        let Some(home) = self.home_monitor.or_else(|| monitor_for_window(rect, &monitors)) else {
            return;
        };
        if self.maximize_fixes == 0 {
            self.maximize_fixes = 1;
            maximize_on_monitor(window, home);
        } else {
            fill_monitor(window, home);
        }
        window.request_redraw();
    }

    pub fn new() -> Self {
        let mut settings = Settings::load();
        midi_maestro::i18n::set_current(midi_maestro::i18n::resolve(settings.language));
        settings.normalize_outputs();
        settings.ensure_patch();
        let snarl = snarl_from_patch(&settings.patch);
        let live = Arc::new(Mutex::new(settings.patch.clone()));
        let debug_enabled = Arc::new(AtomicBool::new(settings.debug));
        let mut app = Self {
            settings,
            snarl,
            serial_ports: Vec::new(),
            midi_ins: Vec::new(),
            midi_outs: Vec::new(),
            engine: None,
            live,
            log: Vec::new(),
            show_settings: false,
            show_theme: false,
            show_about: false,
            mapping_dialog: None,
            mapping_path: String::new(),
            applied_theme: None,
            lit_until: HashMap::new(),
            last_error: None,
            debug_enabled,
            ports_dirty: false,
            graph_dirty: false,
            rtp_ports: PortAllocator::new(),
            rtp_edits: HashMap::new(),
            home_monitor: None,
            maximize_fixes: 0,
            show_transcription: false,
            take: Arc::new(Mutex::new(TakeRecorder::new())),
            playback_stop: None,
            playback_done: None,
            playback_thread: None,
            midi_save_path: String::new(),
            midi_save_open: false,
            pending_midi: None,
        };
        app.refresh_ports();
        close_serial_nodes(&mut app.snarl);
        app.adopt_rtp_nodes();
        app.sync_engine();
        app.push_log(
            tr("Click a bar icon to create a node. Drag from an output to an input to connect the cable.", "Clique num ícone da barra para criar um nó. Arraste de uma saída até uma entrada para ligar o cabo.", "Pulse un icono de la barra para crear un nodo. Arrastre de una salida a una entrada para conectar el cable.")
                .into(),
        );
        if !virtual_ports_available() {
            app.push_log(
                tr("On Windows, virtual output needs Windows MIDI Services (Windows 11 25H2) or loopMIDI. Virtual input needs loopMIDI.", "No Windows, a saída virtual precisa do Windows MIDI Services (Windows 11 25H2) ou do loopMIDI. A entrada virtual precisa do loopMIDI.", "En Windows, la salida virtual necesita Windows MIDI Services (Windows 11 25H2) o loopMIDI. La entrada virtual necesita loopMIDI.")
                    .into(),
            );
        }
        app
    }

    fn refresh_ports(&mut self) {
        self.serial_ports = list_serial_ports();
        match list_midi_inputs() {
            Ok(ports) => self.midi_ins = ports,
            Err(err) => self.push_log(format!("{}: {err}", tr("Could not list MIDI inputs", "Falha ao listar entradas MIDI", "No se pudieron listar las entradas MIDI"))),
        }
        match list_midi_outputs() {
            Ok(ports) => self.midi_outs = ports,
            Err(err) => self.push_log(format!("{}: {err}", tr("Could not list MIDI outputs", "Falha ao listar saídas MIDI", "No se pudieron listar las salidas MIDI"))),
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

    fn snapshot_patch(&self) -> SavedPatch {
        let mut patch = SavedPatch {
            next_id: self.settings.patch.next_id,
            nodes: Vec::new(),
            wires: Vec::new(),
        };
        let mut id_of = HashMap::new();
        for (node_id, pos, node) in self.snarl.nodes_pos_ids() {
            id_of.insert(node_id, node.id);
            patch.nodes.push(SavedNode {
                x: pos.x,
                y: pos.y,
                node: node.clone(),
            });
        }
        for (from, to) in self.snarl.wires() {
            if let (Some(from_id), Some(to_id)) = (id_of.get(&from.node), id_of.get(&to.node)) {
                patch.wires.push(SavedWire {
                    from: *from_id,
                    to: *to_id,
                });
            }
        }
        patch
    }

    fn choose_language(&mut self, language: Option<midi_maestro::i18n::Language>) {
        self.settings.language = language;
        midi_maestro::i18n::set_current(midi_maestro::i18n::resolve(language));
        self.persist();
    }

    fn persist(&mut self) {
        self.settings.patch = self.snapshot_patch();
        publish_live(&self.live, &self.settings.patch);
        if let Err(err) = self.settings.save() {
            self.last_error = Some(err);
        }
    }

    fn begin_mapping_dialog(&mut self, dialog: MappingDialog) {
        self.mapping_dialog = Some(dialog);
        if self.mapping_path.trim().is_empty() {
            self.mapping_path = default_mapping_path();
        }
    }

    fn browse_mapping_path(&mut self, dialog: MappingDialog) {
        let picked = match dialog {
            MappingDialog::Save => rfd::FileDialog::new()
                .set_title(tr("Save mapping", "Salvar mapeamento", "Guardar mapeo"))
                .add_filter(tr("JSON mapping", "Mapeamento JSON", "Mapeo JSON"), &["json"])
                .set_file_name(tr("mapping.json", "mapeamento.json", "mapeo.json"))
                .save_file(),
            MappingDialog::Open => rfd::FileDialog::new()
                .set_title(tr("Open mapping", "Abrir mapeamento", "Abrir mapeo"))
                .add_filter(tr("JSON mapping", "Mapeamento JSON", "Mapeo JSON"), &["json"])
                .pick_file(),
        };
        if let Some(path) = picked {
            self.mapping_path = path.display().to_string();
        }
    }

    fn save_mapping_to_path(&mut self) {
        let path = mapping_file::with_json_extension(std::path::Path::new(self.mapping_path.trim()));
        self.settings.patch = self.snapshot_patch();
        match mapping_file::save_to_path(&path, &self.settings.patch) {
            Ok(()) => {
                self.last_error = None;
                self.mapping_path = path.display().to_string();
                self.mapping_dialog = None;
                self.push_log(format!("{} {}.", tr("Mapping saved to", "Mapeamento salvo em", "Mapeo guardado en"), path.display()));
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                self.push_log(err);
            }
        }
    }

    fn open_mapping_from_path(&mut self) {
        let path = std::path::PathBuf::from(self.mapping_path.trim());
        match mapping_file::load_from_path(&path) {
            Ok(patch) => {
                self.apply_loaded_mapping(patch, &path.display().to_string());
                self.mapping_dialog = None;
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                self.push_log(err);
            }
        }
    }

    fn mapping_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.mapping_dialog else {
            return;
        };
        let mut open = true;
        let title = match dialog {
            MappingDialog::Save => tr("Save mapping", "Salvar mapeamento", "Guardar mapeo"),
            MappingDialog::Open => tr("Open mapping", "Abrir mapeamento", "Abrir mapeo"),
        };
        let mut browse = false;
        let mut confirm = false;
        egui::Window::new(title)
            .id(egui::Id::unique("mapping-dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .default_pos(egui::pos2(80.0, 160.0))
            .show(ctx, |ui| {
                ui.label(tr("JSON file of the current mapping.", "Arquivo JSON do mapeamento atual.", "Archivo JSON del mapeo actual."));
                ui.label(
                    RichText::new(tr("It carries the nodes, cables, ports, and MIDI changes.", "Leva os nós, os cabos, as portas e as alterações MIDI.", "Lleva los nodos, los cables, los puertos y los cambios MIDI."))
                        .weak(),
                );
                ui.horizontal(|ui| {
                    ui.label(tr("Path", "Caminho", "Ruta"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.mapping_path)
                            .desired_width(ui.available_width()),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button(tr("Browse...", "Procurar...", "Examinar...")).clicked() {
                        browse = true;
                    }
                    let action = match dialog {
                        MappingDialog::Save => tr("Save", "Salvar", "Guardar"),
                        MappingDialog::Open => tr("Open", "Abrir", "Abrir"),
                    };
                    if ui.button(action).clicked() {
                        confirm = true;
                    }
                });
            });
        if browse {
            self.browse_mapping_path(dialog);
        }
        if confirm {
            match dialog {
                MappingDialog::Save => self.save_mapping_to_path(),
                MappingDialog::Open => self.open_mapping_from_path(),
            }
        } else if !open {
            self.mapping_dialog = None;
        }
    }

    fn apply_loaded_mapping(&mut self, patch: midi_maestro::patch::SavedPatch, source: &str) {
        if self.engine.is_some() {
            self.halt_playback();
            self.engine = None;
            self.push_log(tr("Ports closed to open the mapping.", "Portas fechadas para abrir o mapeamento.", "Puertos cerrados para abrir el mapeo.").into());
        }
        let mut patch = patch;
        close_serial_patch(&mut patch);
        self.snarl = snarl_from_patch(&patch);
        self.settings.patch = patch;
        self.graph_dirty = false;
        self.ports_dirty = false;
        self.rtp_ports = PortAllocator::new();
        self.rtp_edits.clear();
        self.adopt_rtp_nodes();
        self.persist();
        self.sync_engine();
        self.last_error = None;
        self.push_log(format!("{} {source}.", tr("Mapping opened from", "Mapeamento aberto de", "Mapeo abierto desde")));
        let missing = self.missing_saved_ports();
        if !missing.is_empty() {
            self.push_log(format!(
                "{}: {}. {}",
                tr("These ports are not on this computer", "Neste computador não aparecem estas portas", "Estos puertos no aparecen en este equipo"),
                missing.join(", "),
                tr("Choose the port again on each node.", "Escolha a porta de novo em cada nó.", "Elija el puerto de nuevo en cada nodo.")
            ));
        }
    }

    fn missing_saved_ports(&self) -> Vec<String> {
        let mut missing = Vec::new();
        for saved in &self.settings.patch.nodes {
            let port = saved.node.port.trim();
            if port.is_empty() {
                continue;
            }
            let present = match saved.node.kind {
                NodeKind::Serial => self.serial_ports.iter().any(|name| name == port),
                NodeKind::MidiIn => self.midi_ins.iter().any(|name| name == port),
                NodeKind::MidiOut => self.midi_outs.iter().any(|name| name == port),
                NodeKind::VirtualIn | NodeKind::VirtualOut | NodeKind::Rtp => true,
            };
            if !present {
                missing.push(format!("{} ({port})", saved.node.name));
            }
        }
        missing
    }

    fn sync_engine(&mut self) {
        self.halt_playback();
        let was_running = self.engine.is_some();
        self.engine = None;
        self.settings.patch = self.snapshot_patch();
        publish_live(&self.live, &self.settings.patch);
        if !engine_needed(&self.settings.patch) {
            if was_running {
                self.push_log(tr("Ports closed.", "Portas fechadas.", "Puertos cerrados.").into());
            }
            return;
        }
        self.debug_enabled
            .store(self.settings.debug, Ordering::Relaxed);
        match Engine::start(EngineConfig {
            patch: self.settings.patch.clone(),
            settings: self.settings.clone(),
            debug: self.debug_enabled.clone(),
            live: self.live.clone(),
            take: self.take.clone(),
        }) {
            Ok(engine) => {
                self.engine = Some(engine);
                if !was_running {
                    self.push_log(tr("Ports open.", "Portas abertas.", "Puertos abiertos.").into());
                }
            }
            Err(err) => {
                self.push_log(err);
            }
        }
    }

    fn drain_engine(&mut self) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let events = engine.poll();
        let now = Instant::now();
        for event in events {
            match event {
                EngineEvent::Status(line) => self.push_log(line),
                EngineEvent::Debug(line) => {
                    if self.settings.debug {
                        self.push_log(line);
                    }
                }
                EngineEvent::Activity(id) => {
                    self.lit_until
                        .insert(id, now + Duration::from_millis(140));
                }
            }
        }
    }

    fn add_node(&mut self, kind: NodeKind) {
        let count = self
            .snarl
            .nodes()
            .filter(|node| node.kind == kind)
            .count();
        if count >= MAX_NODES_PER_KIND {
            self.push_log(format!(
                "{} {MAX_NODES_PER_KIND} {} {}.",
                tr("The limit is", "O limite é de", "El límite es de"),
                tr("nodes of", "nós de", "nodos de"),
                kind.title()
            ));
            return;
        }
        if self.settings.patch.next_id == 0 {
            self.settings.patch.next_id = 1;
        }
        let id = self.settings.patch.next_id;
        self.settings.patch.next_id += 1;
        let mut node = PatchNode::new(id, kind, count + 1);
        if kind == NodeKind::Serial {
            node.baud_rate = self.settings.baud_rate;
        }
        if kind == NodeKind::Rtp {
            match self.rtp_ports.allocate() {
                Ok(port) => node.rtp_port = port,
                Err(err) => {
                    self.push_log(err.clone());
                    self.last_error = Some(err);
                    return;
                }
            }
            node.rtp_remote_port = 5004;
            self.rtp_edits
                .insert(node.id, node.rtp_port.to_string());
        }
        let offset = self.snarl.nodes().count() as f32;
        self.snarl.insert_node(
            egui::pos2(80.0 + (offset % 4.0) * 40.0, 90.0 + (offset % 5.0) * 36.0),
            node,
        );
        self.graph_dirty = true;
        self.ports_dirty = true;
    }
}

impl eframe::App for SerialMidiApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.drain_engine();
        self.finish_playback_if_done();
        self.keep_maximize_on_one_monitor(frame);
        let transport = self.take_transport();
        if self.engine.is_some()
            || transport == Transport::Recording
            || transport == Transport::Playing
        {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.apply_theme_if_needed(ui.ctx());
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button(tr("File", "Arquivo", "Archivo"), |ui| {
                    if ui.button(tr("Save mapping...", "Salvar mapeamento...", "Guardar mapeo...")).clicked() {
                        ui.close();
                        self.begin_mapping_dialog(MappingDialog::Save);
                    }
                    if ui.button(tr("Open mapping...", "Abrir mapeamento...", "Abrir mapeo...")).clicked() {
                        ui.close();
                        self.begin_mapping_dialog(MappingDialog::Open);
                    }
                    if ui.button(tr("Preferences...", "Preferências...", "Preferencias...")).clicked() {
                        self.show_settings = true;
                        ui.close();
                    }
                    if ui.button(tr("Quit", "Sair", "Salir")).clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button(tr("Transcription", "Transcrição", "Transcripción"), |ui| {
                    if ui.button("Piano roll...").clicked() {
                        self.show_transcription = true;
                        ui.close();
                    }
                });
                ui.menu_button(tr("Style", "Estilo", "Estilo"), |ui| {
                    if ui.button(tr("Themes...", "Temas...", "Temas...")).clicked() {
                        self.show_theme = true;
                        ui.close();
                    }
                    for preset in ThemePreset::ALL {
                        if preset == ThemePreset::Personalizado {
                            continue;
                        }
                        if ui
                            .selectable_label(self.settings.theme.preset == preset, preset.label())
                            .clicked()
                        {
                            self.settings.theme.apply_preset(preset);
                            self.applied_theme = None;
                            self.persist();
                            ui.close();
                        }
                    }
                });
                ui.menu_button(tr("Help", "Ajuda", "Ayuda"), |ui| {
                    if ui.button(tr("About", "Sobre", "Acerca de")).clicked() {
                        self.show_about = true;
                        ui.close();
                    }
                });
                ui.menu_button(tr("Language", "Idioma", "Idioma"), |ui| {
                    if ui
                        .selectable_label(
                            self.settings.language.is_none(),
                            tr("System", "Sistema", "Sistema"),
                        )
                        .clicked()
                    {
                        self.choose_language(None);
                        ui.close();
                    }
                    for language in midi_maestro::i18n::Language::ALL {
                        if ui
                            .selectable_label(
                                self.settings.language == Some(language),
                                language.native_name(),
                            )
                            .clicked()
                        {
                            self.choose_language(Some(language));
                            ui.close();
                        }
                    }
                });
            });
        });

        egui::Panel::bottom("log").resizable(true).default_size(140.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                if theme::on_off_button(
                    ui,
                    &mut self.settings.debug,
                    tr("Debug MIDI messages", "Depurar mensagens MIDI", "Depurar mensajes MIDI"),
                    &self.settings.theme,
                ) {
                    self.debug_enabled
                        .store(self.settings.debug, Ordering::Relaxed);
                    self.persist();
                }
                if ui.button(tr("Clear log", "Limpar registro", "Limpiar registro")).clicked() {
                    self.log.clear();
                }
            });
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.log.is_empty() {
                        ui.label(RichText::new(tr("No messages.", "Sem mensagens.", "Sin mensajes.")).weak());
                    }
                    for line in &self.log {
                        ui.monospace(line);
                    }
                });
            if let Some(err) = &self.last_error {
                ui.colored_label(Color32::LIGHT_RED, err);
            }
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let mut style = SnarlStyle::new();
            style.bg_pattern = Some(egui_snarl::ui::BackgroundPattern::NoPattern);
            style.wire_style = Some(WireStyle::Bezier5);
            style.wire_width = Some(3.0);
            style.bg_frame = Some(
                egui::Frame::canvas(ui.style())
                    .fill(ThemeColors::color(self.settings.theme.colors.background)),
            );
            style.node_frame = Some(
                egui::Frame::window(ui.style())
                    .fill(ThemeColors::color(self.settings.theme.colors.panel)),
            );

            let rtp_status = self.rtp_statuses();
            let mut viewer = PatchViewer {
                serial_ports: &self.serial_ports,
                midi_ins: &self.midi_ins,
                midi_outs: &self.midi_outs,
                lit_until: &self.lit_until,
                theme: &self.settings.theme,
                rtp_status: &rtp_status,
                rtp_edits: &mut self.rtp_edits,
                ports_dirty: false,
                rules_dirty: false,
                refresh_ports: false,
                serial_notice: None,
                rtp_apply: None,
                rtp_connect: None,
                rtp_mode: None,
                remove: None,
            };
            self.snarl.show(&mut viewer, &style, "patch", ui);
            let remove = viewer.remove;
            let rules_dirty = viewer.rules_dirty;
            let ports_dirty = viewer.ports_dirty;
            let refresh_ports = viewer.refresh_ports;
            let serial_notice = viewer.serial_notice.take();
            let rtp_apply = viewer.rtp_apply;
            let rtp_connect = viewer.rtp_connect;
            let rtp_mode = viewer.rtp_mode;
            drop(viewer);
            if let Some(node_id) = rtp_apply {
                self.apply_rtp_port(node_id);
            }
            if let Some(node_id) = rtp_mode {
                self.reconfigure_rtp_node(node_id);
                self.graph_dirty = true;
            }
            if let Some(node_id) = rtp_connect {
                self.connect_rtp(node_id);
            }
            if let Some(node_id) = remove {
                if let Some(node) = self.snarl.get_node(node_id) {
                    if node.kind == NodeKind::Rtp {
                        self.rtp_ports.release(node.rtp_port);
                        self.rtp_edits.remove(&node.id);
                    }
                }
                self.snarl.remove_node(node_id);
                self.ports_dirty = true;
            }
            if rules_dirty {
                self.graph_dirty = true;
                self.settings.patch = self.snapshot_patch();
                publish_live(&self.live, &self.settings.patch);
            }
            if ports_dirty {
                self.ports_dirty = true;
            }
            if refresh_ports {
                self.refresh_ports();
            }
            if let Some(notice) = serial_notice {
                self.last_error = Some(notice.clone());
                self.push_log(notice);
            }
        });

        egui::Area::new(egui::Id::unique("midi-maestro-palette"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 36.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for kind in NodeKind::PALETTE {
                            if palette_button(ui, kind, &self.settings.theme).clicked() {
                                self.add_node(kind);
                            }
                        }
                    });
                });
            });

        if self.ports_dirty {
            self.ports_dirty = false;
            self.persist();
            self.sync_engine();
        } else if self.graph_dirty {
            self.graph_dirty = false;
            self.persist();
        }

        if self.show_settings {
            self.settings_window(ui.ctx());
        }
        if self.show_theme {
            self.theme_window(ui.ctx());
        }
        if self.show_about {
            self.about_window(ui.ctx());
        }
        self.mapping_window(ui.ctx());
        if self.show_transcription {
            self.transcription_window(ui.ctx());
        }
        self.midi_save_window(ui.ctx());
    }

    fn on_exit(&mut self) {
        self.halt_playback();
        self.engine = None;
        self.persist();
    }
}

struct PatchViewer<'a> {
    serial_ports: &'a [String],
    midi_ins: &'a [String],
    midi_outs: &'a [String],
    lit_until: &'a HashMap<u64, Instant>,
    theme: &'a ThemeSettings,
    rtp_status: &'a HashMap<u64, RtpStatus>,
    rtp_edits: &'a mut HashMap<u64, String>,
    ports_dirty: bool,
    rules_dirty: bool,
    refresh_ports: bool,
    serial_notice: Option<String>,
    rtp_apply: Option<NodeId>,
    rtp_connect: Option<NodeId>,
    rtp_mode: Option<NodeId>,
    remove: Option<NodeId>,
}

impl SnarlViewer<PatchNode> for PatchViewer<'_> {
    fn title(&mut self, node: &PatchNode) -> String {
        node.name.clone()
    }

    fn inputs(&mut self, node: &PatchNode) -> usize {
        usize::from(node.kind.has_input())
    }

    fn outputs(&mut self, node: &PatchNode) -> usize {
        usize::from(node.kind.has_output())
    }

    fn show_input(
        &mut self,
        _pin: &InPin,
        ui: &mut egui::Ui,
        _snarl: &mut Snarl<PatchNode>,
    ) -> impl egui_snarl::ui::SnarlPin + 'static {
        ui.label(tr("in", "entra", "entra"));
        PinInfo::circle()
            .with_fill(ThemeColors::color(self.theme.colors.accent))
            .with_wire_color(ThemeColors::color(self.theme.colors.on))
    }

    fn show_output(
        &mut self,
        _pin: &OutPin,
        ui: &mut egui::Ui,
        _snarl: &mut Snarl<PatchNode>,
    ) -> impl egui_snarl::ui::SnarlPin + 'static {
        ui.label(tr("out", "sai", "sale"));
        PinInfo::circle()
            .with_fill(ThemeColors::color(self.theme.colors.on))
            .with_wire_color(ThemeColors::color(self.theme.colors.on))
    }

    fn has_body(&mut self, _node: &PatchNode) -> bool {
        true
    }

    fn show_header(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        snarl: &mut Snarl<PatchNode>,
    ) {
        let Some(item) = snarl.get_node(node).cloned() else {
            return;
        };
        ui.horizontal(|ui| {
            let lit = self
                .lit_until
                .get(&item.id)
                .is_some_and(|until| Instant::now() < *until);
            led(ui, lit, self.theme);
            ui.label(RichText::new(&item.name).strong());
            let gear = if item.expanded { "▾" } else { "⚙" };
            if ui
                .button(gear)
                .on_hover_text(tr("Configure port and MIDI changes", "Configurar porta e alterações MIDI", "Configurar puerto y cambios MIDI"))
                .clicked()
            {
                if let Some(node) = snarl.get_node_mut(node) {
                    node.expanded = !node.expanded;
                }
                self.rules_dirty = true;
            }
        });
    }

    fn show_body(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        snarl: &mut Snarl<PatchNode>,
    ) {
        let Some(kind) = snarl.get_node(node).map(|item| item.kind) else {
            return;
        };
        let expanded = snarl.get_node(node).is_some_and(|item| item.expanded);
        if !expanded {
            ui.vertical(|ui| {
                if kind == NodeKind::Serial {
                    self.serial_controls(node, ui, snarl);
                }
                ui.horizontal(|ui| {
                    if let Some(item) = snarl.get_node(node) {
                        if item.kind == NodeKind::Rtp {
                            rtp_status_label(ui, self.rtp_status.get(&item.id));
                        } else {
                            ui.label(RichText::new(short_status(item)).weak());
                        }
                    }
                    if ui
                        .button("⚙")
                        .on_hover_text(tr("Configure port and MIDI changes", "Configurar porta e alterações MIDI", "Configurar puerto y cambios MIDI"))
                        .clicked()
                    {
                        if let Some(item) = snarl.get_node_mut(node) {
                            item.expanded = true;
                        }
                        self.rules_dirty = true;
                    }
                });
            });
            return;
        }

        ui.vertical(|ui| {
        ui.set_min_width(280.0);
        ui.set_max_width(320.0);
        if kind == NodeKind::Serial {
            self.serial_controls(node, ui, snarl);
        }
        let ports = match kind {
            NodeKind::Serial => self.serial_ports,
            NodeKind::MidiIn => self.midi_ins,
            NodeKind::MidiOut => self.midi_outs,
            _ => &[],
        };
        let mut ports_changed = false;
        let mut rules_changed = false;
        if let Some(item) = snarl.get_node_mut(node) {
            ui.horizontal(|ui| {
                ui.label(tr("Name", "Nome", "Nombre"));
                if ui.text_edit_singleline(&mut item.name).changed() {
                    ports_changed = true;
                }
            });
            match item.kind {
                NodeKind::Serial | NodeKind::MidiIn | NodeKind::MidiOut => {
                    let previous = item.port.clone();
                    port_combo(ui, &format!("port-{}", item.id), &mut item.port, ports);
                    if item.port != previous {
                        ports_changed = true;
                    }
                }
                NodeKind::VirtualIn => {
                    ui.label(virtual_port_help());
                }
                NodeKind::VirtualOut => {
                    ui.label(virtual_output_help());
                }
                NodeKind::Rtp => {
                    self.rtp_controls(ui, node, item);
                }
            }
            if item.kind == NodeKind::Serial {
                let previous = item.baud_rate;
                egui::ComboBox::from_id_salt(format!("baud-{}", item.id))
                    .selected_text(item.baud_rate.to_string())
                    .show_ui(ui, |ui| {
                        for rate in BAUD_RATES {
                            ui.selectable_value(&mut item.baud_rate, *rate, rate.to_string());
                        }
                    });
                if item.baud_rate != previous {
                    ports_changed = true;
                }
            }

            ui.separator();
            ui.label(tr("MIDI changes on this node", "Alterações MIDI neste nó", "Cambios MIDI en este nodo"));
            ui.label(
                RichText::new(tr("They apply to what arrives at this node, in list order.", "Valem para o que chega neste nó, na ordem da lista.", "Valen para lo que llega a este nodo, en el orden de la lista."))
                    .weak(),
            );
            let mut remove_rule = None;
            for (rule_index, rule) in item.rules.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{}. {}", rule_index + 1, rule.label()));
                    if edit_rule(ui, item.id, rule_index, rule) {
                        rules_changed = true;
                    }
                    if ui.button(tr("Remove", "Tirar", "Quitar")).clicked() {
                        remove_rule = Some(rule_index);
                    }
                });
            }
            if let Some(rule_index) = remove_rule {
                item.rules.remove(rule_index);
                rules_changed = true;
            }
            ui.horizontal_wrapped(|ui| {
                for template in RuleTemplate::ALL {
                    if ui.button(template.label()).clicked() {
                        item.rules.push(default_rule(template));
                        rules_changed = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Collapse", "Recolher", "Contraer")).clicked() {
                    item.expanded = false;
                    rules_changed = true;
                }
                if ui.button(tr("Remove node", "Remover nó", "Quitar nodo")).clicked() {
                    self.remove = Some(node);
                }
            });
        }
        if ports_changed {
            self.ports_dirty = true;
        }
        if rules_changed {
            self.rules_dirty = true;
        }
        });
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, snarl: &mut Snarl<PatchNode>) {
        let wires = current_wires(snarl);
        let allowed = match (snarl.get_node(from.id.node), snarl.get_node(to.id.node)) {
            (Some(source), Some(dest)) => connection_allowed(source, dest, &wires).is_ok(),
            _ => false,
        };
        if allowed {
            snarl.connect(from.id, to.id);
            self.rules_dirty = true;
        }
    }

    fn has_node_menu(&mut self, _node: &PatchNode) -> bool {
        true
    }

    fn show_node_menu(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        _snarl: &mut Snarl<PatchNode>,
    ) {
        if ui.button(tr("Remove node", "Remover nó", "Quitar nodo")).clicked() {
            self.remove = Some(node);
            ui.close();
        }
    }
}

impl SerialMidiApp {
    fn apply_theme_if_needed(&mut self, ctx: &egui::Context) {
        if self.applied_theme.as_ref() == Some(&self.settings.theme) {
            return;
        }
        theme::apply(ctx, &self.settings.theme);
        self.applied_theme = Some(self.settings.theme.clone());
    }

    fn theme_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut changed = false;
        egui::Window::new(tr("Style themes", "Temas de estilo", "Temas de estilo")).id(egui::Id::unique("style-themes"))
            .open(&mut open)
            .collapsible(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(tr("Choose a theme and, if you want, adjust font, colors, and buttons.", "Escolha um tema e, se quiser, ajuste fonte, cores e botões.", "Elija un tema y, si quiere, ajuste la fuente, los colores y los botones."));
                ui.horizontal_wrapped(|ui| {
                    for preset in ThemePreset::ALL {
                        if preset == ThemePreset::Personalizado {
                            continue;
                        }
                        if ui
                            .selectable_label(self.settings.theme.preset == preset, preset.label())
                            .clicked()
                        {
                            self.settings.theme.apply_preset(preset);
                            changed = true;
                        }
                    }
                });
                if self.settings.theme.preset == ThemePreset::Personalizado {
                    ui.label(tr("This theme was customized.", "Este tema foi personalizado.", "Este tema fue personalizado."));
                }
                ui.separator();
                ui.label(tr("Font", "Fonte", "Fuente"));
                ui.horizontal_wrapped(|ui| {
                    for font in FontChoice::ALL {
                        if ui
                            .selectable_label(self.settings.theme.font == font, font.label())
                            .clicked()
                        {
                            self.settings.theme.font = font;
                            self.settings.theme.mark_custom();
                            changed = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Size", "Tamanho", "Tamaño"));
                    if ui
                        .add(egui::Slider::new(&mut self.settings.theme.font_size, 11.0..=22.0))
                        .changed()
                    {
                        self.settings.theme.mark_custom();
                        changed = true;
                    }
                });
                ui.separator();
                ui.label(tr("Buttons", "Botões", "Botones"));
                ui.horizontal_wrapped(|ui| {
                    for style in ButtonStyle::ALL {
                        if ui
                            .selectable_label(
                                self.settings.theme.button_style == style,
                                style.label(),
                            )
                            .clicked()
                        {
                            self.settings.theme.button_style = style;
                            self.settings.theme.mark_custom();
                            changed = true;
                        }
                    }
                });
                ui.separator();
                ui.label(tr("Colors", "Cores", "Colores"));
                let mut colors_changed = false;
                egui::Grid::new("theme-colors").show(ui, |ui| {
                    colors_changed |=
                        color_row(ui, tr("Background", "Fundo", "Fondo"), &mut self.settings.theme.colors.background);
                    colors_changed |= color_row(ui, tr("Panel", "Painel", "Panel"), &mut self.settings.theme.colors.panel);
                    colors_changed |= color_row(ui, tr("Text", "Texto", "Texto"), &mut self.settings.theme.colors.text);
                    colors_changed |=
                        color_row(ui, tr("Accent", "Destaque", "Acento"), &mut self.settings.theme.colors.accent);
                    colors_changed |= color_row(ui, tr("Button", "Botão", "Botón"), &mut self.settings.theme.colors.button);
                    colors_changed |= color_row(
                        ui,
                        tr("Button text", "Texto do botão", "Texto del botón"),
                        &mut self.settings.theme.colors.button_text,
                    );
                    colors_changed |= color_row(ui, tr("On", "Ligado", "Encendido"), &mut self.settings.theme.colors.on);
                    colors_changed |=
                        color_row(ui, tr("Off", "Desligado", "Apagado"), &mut self.settings.theme.colors.off);
                });
                if colors_changed {
                    self.settings.theme.mark_custom();
                    changed = true;
                }
                ui.separator();
                ui.label(tr("Preview", "Prévia", "Vista previa"));
                let mut preview_on = true;
                theme::on_off_button(ui, &mut preview_on, tr("On", "Ligado", "Encendido"), &self.settings.theme);
                let _ = ui.button(tr("Sample button", "Botão de exemplo", "Botón de ejemplo"));
            });
        if changed {
            self.applied_theme = None;
            self.persist();
        }
        self.show_theme = open;
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut apply = false;
        egui::Window::new(tr("Preferences", "Preferências", "Preferencias")).id(egui::Id::unique("preferences"))
            .open(&mut open)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(tr("These values apply to open serial ports.", "Estes valores valem para as portas seriais abertas.", "Estos valores valen para los puertos seriales abiertos."));
                egui::Grid::new("serial-settings").show(ui, |ui| {
                    ui.label(tr("Data bits", "Bits de dados", "Bits de datos"));
                    egui::ComboBox::from_id_salt("data-bits")
                        .selected_text(self.settings.data_bits.to_string())
                        .show_ui(ui, |ui| {
                            for bits in [5, 6, 7, 8] {
                                ui.selectable_value(
                                    &mut self.settings.data_bits,
                                    bits,
                                    bits.to_string(),
                                );
                            }
                        });
                    ui.end_row();

                    ui.label(tr("Parity", "Paridade", "Paridad"));
                    egui::ComboBox::from_id_salt("parity")
                        .selected_text(parity_label(self.settings.parity))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.parity, Parity::None, tr("None", "Nenhuma", "Ninguna"));
                            ui.selectable_value(&mut self.settings.parity, Parity::Odd, tr("Odd", "Ímpar", "Impar"));
                            ui.selectable_value(&mut self.settings.parity, Parity::Even, tr("Even", "Par", "Par"));
                        });
                    ui.end_row();

                    ui.label(tr("Stop bits", "Bits de parada", "Bits de parada"));
                    egui::ComboBox::from_id_salt("stop-bits")
                        .selected_text(self.settings.stop_bits.to_string())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.settings.stop_bits, 1, "1");
                            ui.selectable_value(&mut self.settings.stop_bits, 2, "2");
                        });
                    ui.end_row();

                    ui.label(tr("Flow control", "Controle de fluxo", "Control de flujo"));
                    egui::ComboBox::from_id_salt("flow")
                        .selected_text(flow_label(self.settings.flow_control))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.settings.flow_control,
                                FlowControl::None,
                                tr("None", "Nenhum", "Ninguno"),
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

                    ui.label(tr("Log lines", "Linhas do registro", "Líneas del registro"));
                    ui.add(egui::DragValue::new(&mut self.settings.scrollback).range(2..=2000));
                    ui.end_row();
                });

                ui.horizontal(|ui| {
                    if ui.button(tr("Restore defaults", "Restaurar padrões", "Restaurar valores")).clicked() {
                        self.settings.reset_serial_defaults();
                    }
                    if ui.button(tr("Apply", "Aplicar", "Aplicar")).clicked() {
                        apply = true;
                    }
                });
            });
        if apply {
            self.persist();
            self.sync_engine();
            self.show_settings = false;
        } else {
            self.show_settings = open;
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        egui::Window::new(tr("About", "Sobre", "Acerca de")).id(egui::Id::unique("about"))
            .open(&mut open)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(tr("MIDI Maestro connects serial, MIDI, virtual MIDI, and RTP-MIDI ports.", "MIDI Maestro liga portas seriais, MIDI, portas virtuais e RTP-MIDI.", "MIDI Maestro conecta puertos seriales, MIDI, MIDI virtuales y RTP-MIDI."));
                ui.label(tr("Each port is a node. A cable copies messages from one port to another.", "Cada porta é um nó. Um cabo copia as mensagens de uma porta para outra.", "Cada puerto es un nodo. Un cable copia los mensajes de un puerto a otro."));
                ui.label(tr("This program is an independent reimplementation in Rust and egui.", "Este programa é uma reimplementação independente em Rust e egui.", "Este programa es una reimplementación independiente en Rust y egui."));
                ui.label(tr("It is not the original Hairless MIDI<->Serial Bridge project.", "Não é o projeto original Hairless MIDI<->Serial Bridge.", "No es el proyecto original Hairless MIDI<->Serial Bridge."));
            });
        self.show_about = open;
    }

    fn take_transport(&self) -> Transport {
        self.take
            .lock()
            .map(|take| take.transport())
            .unwrap_or(Transport::Idle)
    }

    fn start_recording(&mut self) {
        let input_open = self
            .engine
            .as_ref()
            .is_some_and(Engine::has_open_input);
        if !input_open {
            let notice = tr("Open an input port before recording.", "Abra uma porta de entrada antes de gravar.", "Abra un puerto de entrada antes de grabar.").to_string();
            self.last_error = Some(notice.clone());
            self.push_log(notice);
            return;
        }
        self.halt_playback();
        if let Ok(mut take) = self.take.lock() {
            take.start_record();
        }
        self.last_error = None;
        self.push_log(tr("MIDI recording started.", "Gravação MIDI iniciada.", "Grabación MIDI iniciada.").into());
    }

    fn start_playback(&mut self) {
        self.halt_playback();
        let played = {
            let Ok(mut take) = self.take.lock() else {
                return;
            };
            let duration_us = take.duration_us();
            take.begin_play().map(|events| (events, duration_us))
        };
        let Some((events, duration_us)) = played else {
            let notice = tr("Record a performance before starting.", "Grave uma execução antes de iniciar.", "Grabe una ejecución antes de iniciar.").to_string();
            self.last_error = Some(notice.clone());
            self.push_log(notice);
            return;
        };
        let sender = self.engine.as_ref().map(Engine::playback_sender);
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let thread_done = done.clone();
        self.playback_thread = Some(thread::spawn(move || {
            play_take(events, duration_us, sender, thread_stop);
            thread_done.store(true, Ordering::SeqCst);
        }));
        self.playback_stop = Some(stop);
        self.playback_done = Some(done);
        self.last_error = None;
        if self.engine.is_some() {
            self.push_log(tr("Playing the recording on the open outputs.", "Reproduzindo a gravação nas saídas abertas.", "Reproduciendo la grabación en las salidas abiertas.").into());
        } else {
            self.push_log(tr("Playing the recording on the piano roll.", "Reproduzindo a gravação no piano roll.", "Reproduciendo la grabación en el piano roll.").into());
        }
    }

    fn stop_transport(&mut self) {
        let recording = self.take_transport() == Transport::Recording;
        if recording {
            if let Ok(mut take) = self.take.lock() {
                take.stop();
            }
            self.push_log(tr("MIDI recording stopped.", "Gravação MIDI parada.", "Grabación MIDI detenida.").into());
            return;
        }
        if self.take_transport() == Transport::Playing || self.playback_thread.is_some() {
            self.halt_playback();
            self.push_log(tr("Playback stopped.", "Reprodução parada.", "Reproducción detenida.").into());
        }
    }

    fn halt_playback(&mut self) {
        if let Some(stop) = self.playback_stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(thread) = self.playback_thread.take() {
            let _ = thread.join();
        }
        self.playback_done = None;
        if let Ok(mut take) = self.take.lock() {
            if take.transport() == Transport::Playing {
                take.stop();
            }
        }
    }

    fn finish_playback_if_done(&mut self) {
        let done = self
            .playback_done
            .as_ref()
            .is_some_and(|done| done.load(Ordering::SeqCst));
        if !done {
            return;
        }
        if let Some(thread) = self.playback_thread.take() {
            let _ = thread.join();
        }
        self.playback_stop = None;
        self.playback_done = None;
        if let Ok(mut take) = self.take.lock() {
            take.finish_play();
        }
    }

    fn begin_midi_save(&mut self) {
        if self.take_transport() != Transport::Idle {
            self.stop_transport();
        }
        let bytes = self.take.lock().ok().and_then(|take| {
            if take.events().is_empty() {
                None
            } else {
                Some(take.to_smf())
            }
        });
        let Some(bytes) = bytes else {
            let notice = tr("There are no recorded messages to save.", "Não há mensagens gravadas para salvar.", "No hay mensajes grabados para guardar.").to_string();
            self.last_error = Some(notice.clone());
            self.push_log(notice);
            return;
        };
        if self.midi_save_path.trim().is_empty() {
            self.midi_save_path = default_midi_path();
        }
        self.pending_midi = Some(bytes);
        self.midi_save_open = true;
        self.last_error = None;
    }

    fn browse_midi_path(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title(tr("Save MIDI file", "Salvar arquivo MIDI", "Guardar archivo MIDI"))
            .add_filter(tr("MIDI file", "Arquivo MIDI", "Archivo MIDI"), &["mid", "midi"])
            .set_file_name(tr("transcription.mid", "transcricao.mid", "transcripcion.mid"))
            .save_file();
        if let Some(path) = picked {
            self.midi_save_path = with_mid_extension(&path).display().to_string();
        }
    }

    fn save_pending_midi(&mut self) {
        let Some(bytes) = self.pending_midi.clone() else {
            return;
        };
        let path = with_mid_extension(std::path::Path::new(self.midi_save_path.trim()));
        match save_smf(&path, &bytes) {
            Ok(()) => {
                self.midi_save_path = path.display().to_string();
                self.midi_save_open = false;
                self.pending_midi = None;
                self.last_error = None;
                self.push_log(format!("{} {}.", tr("MIDI file saved to", "Arquivo MIDI salvo em", "Archivo MIDI guardado en"), path.display()));
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                self.push_log(err);
            }
        }
    }

    fn midi_save_window(&mut self, ctx: &egui::Context) {
        if !self.midi_save_open {
            return;
        }
        let mut open = true;
        let mut browse = false;
        let mut confirm = false;
        egui::Window::new(tr("Save MIDI file", "Salvar arquivo MIDI", "Guardar archivo MIDI")).id(egui::Id::unique("save-midi"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(tr("The current take goes to a standard MIDI file.", "A tomada atual vai para um arquivo MIDI padrão.", "La toma actual va a un archivo MIDI estándar."));
                ui.horizontal(|ui| {
                    ui.label(tr("Path", "Caminho", "Ruta"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.midi_save_path)
                            .desired_width(ui.available_width()),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button(tr("Browse...", "Procurar...", "Examinar...")).clicked() {
                        browse = true;
                    }
                    if ui.button(tr("Save", "Salvar", "Guardar")).clicked() {
                        confirm = true;
                    }
                });
                if let Some(err) = &self.last_error {
                    ui.colored_label(Color32::LIGHT_RED, err);
                }
            });
        if browse {
            self.browse_midi_path();
        }
        if confirm {
            self.save_pending_midi();
        } else if !open {
            self.midi_save_open = false;
            self.pending_midi = None;
        }
    }

    fn transcription_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut record = false;
        let mut start = false;
        let mut stop = false;
        let mut save = false;
        let snapshot = self.take.lock().ok().map(|take| TakeView {
            transport: take.transport(),
            duration_us: take.duration_us(),
            playhead_us: take.playhead_us(),
            event_count: take.events().len(),
            notes: take.notes(),
            curve: take.performance_curve(),
        });
        egui::Window::new(tr("MIDI transcription", "Transcrição MIDI", "Transcripción MIDI")).id(egui::Id::unique("midi-transcription"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(760.0)
            .default_pos(egui::pos2(120.0, 90.0))
            .show(ctx, |ui| {
                ui.label(
                    tr("Records messages from the open inputs, with timing, velocity, and the performance controls.", "Grava as mensagens que chegam das entradas abertas, com o tempo, a velocidade e os controles da execução.", "Graba los mensajes que llegan de las entradas abiertas, con el tiempo, la velocidad y los controles de la ejecución."),
                );
                ui.horizontal(|ui| {
                    if ui.button(tr("Record", "Gravar", "Grabar")).clicked() {
                        record = true;
                    }
                    if ui.button(tr("Start", "Iniciar", "Iniciar")).clicked() {
                        start = true;
                    }
                    if ui.button(tr("Stop", "Parar", "Detener")).clicked() {
                        stop = true;
                    }
                    if ui.button(tr("Save MIDI...", "Salvar MIDI...", "Guardar MIDI...")).clicked() {
                        save = true;
                    }
                });
                if let Some(view) = &snapshot {
                    ui.label(transport_label(view));
                    draw_piano_roll(ui, view, &self.settings.theme);
                }
            });
        if record {
            self.start_recording();
        }
        if start {
            self.start_playback();
        }
        if stop {
            self.stop_transport();
        }
        if save {
            self.begin_midi_save();
        }
        if !open {
            self.show_transcription = false;
        }
    }
}

struct TakeView {
    transport: Transport,
    duration_us: u64,
    playhead_us: u64,
    event_count: usize,
    notes: Vec<PianoNote>,
    curve: Option<(CurveKind, Vec<midi_maestro::transcription::CurvePoint>)>,
}

fn transport_label(view: &TakeView) -> String {
    let seconds = view.duration_us as f32 / 1_000_000.0;
    let state = match view.transport {
        Transport::Idle if view.event_count == 0 => tr("Stopped", "Parado", "Detenido"),
        Transport::Idle => tr("Take ready", "Tomada pronta", "Toma lista"),
        Transport::Recording => tr("Recording", "Gravando", "Grabando"),
        Transport::Playing => tr("Playing", "Reproduzindo", "Reproduciendo"),
    };
    format!(
        "{state} · {:.1} s · {} {} · {} {}",
        seconds,
        view.event_count,
        tr("messages", "mensagens", "mensajes"),
        view.notes.len(),
        tr("notes", "notas", "notas")
    )
}

fn draw_piano_roll(ui: &mut egui::Ui, view: &TakeView, theme: &ThemeSettings) {
    let width = ui.available_width().max(320.0);
    let roll_height = 260.0;
    let curve_height = 64.0;
    let (roll, _) = ui.allocate_exact_size(egui::vec2(width, roll_height), egui::Sense::hover());
    let (curve_rect, _) =
        ui.allocate_exact_size(egui::vec2(width, curve_height), egui::Sense::hover());
    let painter = ui.painter();
    let background = ThemeColors::color(theme.colors.background);
    let panel = ThemeColors::color(theme.colors.panel);
    let text = ThemeColors::color(theme.colors.text);
    let accent = ThemeColors::color(theme.colors.accent);
    painter.rect_filled(roll, 4.0, background);
    painter.rect_filled(curve_rect, 4.0, panel);

    let keys = 42.0;
    let (low, high) = pitch_span(&view.notes);
    let span = f32::from(high - low + 1);
    let plot = egui::Rect::from_min_max(
        egui::pos2(roll.left() + keys, roll.top() + 8.0),
        egui::pos2(roll.right() - 8.0, roll.bottom() - 8.0),
    );
    let duration = view.duration_us.max(1_000_000) as f32;
    for pitch in low..=high {
        let y = pitch_y(plot, pitch, low, span);
        let row_h = plot.height() / span;
        let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
        let shade = if black {
            background.gamma_multiply(0.75)
        } else {
            panel.gamma_multiply(0.9)
        };
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(plot.left(), y - row_h),
                egui::pos2(plot.right(), y),
            ),
            0.0,
            shade,
        );
        if pitch % 12 == 0 {
            painter.text(
                egui::pos2(roll.left() + 6.0, y - row_h * 0.5),
                egui::Align2::LEFT_CENTER,
                format!("C{}", i16::from(pitch) / 12 - 1),
                egui::FontId::proportional(11.0),
                text,
            );
        }
    }
    for note in &view.notes {
        if note.pitch < low || note.pitch > high {
            continue;
        }
        let x0 = plot.left() + plot.width() * (note.start_us as f32 / duration);
        let x1 = plot.left() + plot.width() * (note.end_us.max(note.start_us + 20_000) as f32 / duration);
        let y = pitch_y(plot, note.pitch, low, span);
        let row_h = (plot.height() / span - 1.0).max(2.0);
        let strength = 0.35 + 0.65 * (f32::from(note.velocity) / 127.0);
        let color = accent.gamma_multiply(strength);
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x0, y - row_h),
                egui::pos2(x1.min(plot.right()).max(x0 + 2.0), y),
            ),
            1.0,
            color,
        );
    }
    let head = if view.transport == Transport::Idle {
        0.0
    } else {
        view.playhead_us as f32 / duration
    };
    let head_x = plot.left() + plot.width() * head.clamp(0.0, 1.0);
    painter.line_segment(
        [egui::pos2(head_x, plot.top()), egui::pos2(head_x, plot.bottom())],
        egui::Stroke::new(1.5, text),
    );

    let curve_plot = curve_rect.shrink(8.0);
    if let Some((kind, points)) = &view.curve {
        painter.text(
            curve_plot.left_top(),
            egui::Align2::LEFT_TOP,
            kind.label(),
            egui::FontId::proportional(11.0),
            text,
        );
        let mut previous: Option<egui::Pos2> = None;
        for point in points {
            let x = curve_plot.left() + curve_plot.width() * (point.at_us as f32 / duration);
            let y = curve_plot.bottom() - curve_plot.height() * point.value.clamp(0.0, 1.0);
            let pos = egui::pos2(x, y);
            if let Some(prev) = previous {
                painter.line_segment([prev, pos], egui::Stroke::new(1.5, accent));
            }
            previous = Some(pos);
        }
    } else {
        painter.text(
            curve_plot.center(),
            egui::Align2::CENTER_CENTER,
            tr("Expression, pressure, and pitch bend appear here.", "Expressão, pressão e pitch bend aparecem aqui.", "Expresión, presión y pitch bend aparecen aquí."),
            egui::FontId::proportional(12.0),
            text.gamma_multiply(0.7),
        );
    }
}

fn pitch_span(notes: &[PianoNote]) -> (u8, u8) {
    let mut low = 48u8;
    let mut high = 72u8;
    if let (Some(min), Some(max)) = (
        notes.iter().map(|note| note.pitch).min(),
        notes.iter().map(|note| note.pitch).max(),
    ) {
        low = min.saturating_sub(2);
        high = max.saturating_add(2).min(127);
        if high.saturating_sub(low) < 12 {
            high = low.saturating_add(12).min(127);
            low = high.saturating_sub(12);
        }
    }
    (low, high)
}

fn pitch_y(plot: egui::Rect, pitch: u8, low: u8, span: f32) -> f32 {
    let index = f32::from(pitch - low);
    plot.bottom() - index * (plot.height() / span)
}

fn play_take(
    events: Vec<midi_maestro::transcription::TimedEvent>,
    duration_us: u64,
    sender: Option<Sender<Vec<u8>>>,
    stop: Arc<AtomicBool>,
) {
    let started = Instant::now();
    let mut channels = [false; 16];
    for event in &events {
        if let Some(status) = event.message.first() {
            if status & 0x80 != 0 && *status < 0xF0 {
                channels[(status & 0x0F) as usize] = true;
            }
        }
        if !wait_until(started, event.at_us, &stop) {
            break;
        }
        if let Some(sender) = &sender {
            let _ = sender.send(event.message.clone());
        }
    }
    let _ = wait_until(started, duration_us, &stop);
    if let Some(sender) = &sender {
        for (channel, used) in channels.iter().enumerate() {
            if *used {
                let channel = channel as u8;
                let _ = sender.send(vec![0xB0 | channel, 64, 0]);
                let _ = sender.send(vec![0xB0 | channel, 123, 0]);
            }
        }
    }
}

fn wait_until(started: Instant, at_us: u64, stop: &AtomicBool) -> bool {
    let target = Duration::from_micros(at_us);
    while started.elapsed() < target {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }
    !stop.load(Ordering::SeqCst)
}

fn default_midi_path() -> String {
    std::env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join(tr("transcription.mid", "transcricao.mid", "transcripcion.mid"))
        .display()
        .to_string()
}

fn default_mapping_path() -> String {
    std::env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join(tr("mapping.json", "mapeamento.json", "mapeo.json"))
        .display()
        .to_string()
}

impl PatchViewer<'_> {
    fn rtp_controls(&mut self, ui: &mut egui::Ui, node: NodeId, item: &mut PatchNode) {
        rtp_status_label(ui, self.rtp_status.get(&item.id));
        ui.horizontal(|ui| {
            ui.label(tr("Mode", "Modo", "Modo"));
            let mut client = item.rtp_client;
            ui.selectable_value(&mut client, false, tr("Server", "Servidor", "Servidor"));
            ui.selectable_value(&mut client, true, tr("Client", "Cliente", "Cliente"));
            if client != item.rtp_client {
                item.rtp_client = client;
                self.rtp_mode = Some(node);
            }
        });
        ui.label(tr("Local control port", "Porta local de controle", "Puerto local de control"));
        let edit = self
            .rtp_edits
            .entry(item.id)
            .or_insert_with(|| item.rtp_port.to_string());
        let response = ui.text_edit_singleline(edit);
        let data_port = edit
            .trim()
            .parse::<u16>()
            .unwrap_or(item.rtp_port)
            .saturating_add(1);
        ui.label(format!("{}: {data_port}", tr("Data", "Dados", "Datos")));
        let apply = ui.button(tr("Apply", "Aplicar", "Aplicar")).clicked()
            || (response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)));
        if apply {
            self.rtp_apply = Some(node);
        }
        if item.rtp_client {
            ui.label(tr("Remote IP", "IP remoto", "IP remoto"));
            ui.text_edit_singleline(&mut item.rtp_host);
            let mut remote = i32::from(item.rtp_remote_port);
            if ui
                .add(
                    egui::DragValue::new(&mut remote)
                        .range(1024..=65534)
                        .prefix(tr("remote port ", "porta remota ", "puerto remoto ")),
                )
                .changed()
            {
                item.rtp_remote_port = remote as u16;
            }
            ui.label(tr("Use the server IP and its control port.", "Use o IP do servidor e a porta de controle dele.", "Use la IP del servidor y su puerto de control."));
            if ui.button(tr("Connect", "Conectar", "Conectar")).clicked() {
                self.rtp_connect = Some(node);
            }
        } else {
            ui.label(tr("The server accepts an invitation from another computer.", "O servidor aceita o convite de outro computador.", "El servidor acepta la invitación de otro equipo."));
            ui.label(tr("The data port is the next one. Both must be free.", "A porta de dados é a seguinte. As duas precisam estar livres.", "El puerto de datos es el siguiente. Los dos deben estar libres."));
        }
    }

    fn serial_controls(&mut self, node: NodeId, ui: &mut egui::Ui, snarl: &mut Snarl<PatchNode>) {
        ui.horizontal(|ui| {
            let mut open = snarl.get_node(node).is_some_and(|item| item.serial_open);
            if theme::on_off_button(ui, &mut open, "", self.theme) {
                let port_missing = snarl
                    .get_node(node)
                    .is_some_and(|item| item.port.trim().is_empty());
                if open && port_missing {
                    open = false;
                    self.serial_notice =
                        Some(tr("Choose the serial port before turning this node on.", "Escolha a porta serial antes de ligar este nó.", "Elija el puerto serial antes de encender este nodo.").into());
                }
                if let Some(item) = snarl.get_node_mut(node) {
                    item.serial_open = open;
                }
                self.ports_dirty = true;
            }
            if ui.button(tr("Refresh ports", "Atualizar portas", "Actualizar puertos")).clicked() {
                self.refresh_ports = true;
            }
        });
    }
}

fn close_serial_patch(patch: &mut SavedPatch) {
    for saved in &mut patch.nodes {
        if saved.node.kind == NodeKind::Serial {
            saved.node.serial_open = false;
        }
    }
}

fn close_serial_nodes(snarl: &mut Snarl<PatchNode>) {
    let ids: Vec<NodeId> = snarl.nodes_pos_ids().map(|(id, _, _)| id).collect();
    for id in ids {
        if let Some(node) = snarl.get_node_mut(id) {
            if node.kind == NodeKind::Serial {
                node.serial_open = false;
            }
        }
    }
}

impl SerialMidiApp {
    fn adopt_rtp_nodes(&mut self) {
        let mut rtp: Vec<(NodeId, u64, u16)> = self
            .snarl
            .node_ids()
            .filter_map(|(id, node)| {
                (node.kind == NodeKind::Rtp).then_some((id, node.id, node.rtp_port))
            })
            .collect();
        rtp.sort_by_key(|(_, node_id, port)| (port % 2, *node_id));
        for (id, node_key, saved) in rtp {
            let port = self.rtp_ports.place_saved_port(saved);
            if let Some(node) = self.snarl.get_node_mut(id) {
                node.rtp_port = port;
            }
            self.rtp_edits.insert(node_key, port.to_string());
        }
    }

    fn rtp_statuses(&self) -> HashMap<u64, RtpStatus> {
        let mut statuses = HashMap::new();
        let Some(engine) = self.engine.as_ref() else {
            return statuses;
        };
        for node in self.snarl.nodes() {
            if node.kind == NodeKind::Rtp {
                if let Some(status) = engine.rtp_status(node.id) {
                    statuses.insert(node.id, status);
                }
            }
        }
        statuses
    }

    fn apply_rtp_port(&mut self, node_id: NodeId) {
        let Some(node) = self.snarl.get_node(node_id) else {
            return;
        };
        let node_key = node.id;
        let current = node.rtp_port;
        let text = self
            .rtp_edits
            .get(&node_key)
            .cloned()
            .unwrap_or_else(|| current.to_string());
        let port = match text.trim().parse::<u16>() {
            Ok(port) => port,
            Err(_) => {
                self.rtp_notice(tr("The control port must be a number.", "A porta de controle precisa ser um número.", "El puerto de control debe ser un número."));
                return;
            }
        };
        if let Err(err) = validate_control_port(port) {
            self.rtp_notice(&err);
            return;
        }
        if port != current {
            if let Err(err) = self.rtp_ports.reserve(port) {
                self.rtp_notice(&err);
                return;
            }
            self.rtp_ports.release(current);
            if let Some(node) = self.snarl.get_node_mut(node_id) {
                node.rtp_port = port;
            }
        }
        self.rtp_edits.insert(node_key, port.to_string());
        self.reconfigure_rtp_node(node_id);
        self.last_error = None;
        self.graph_dirty = true;
    }

    fn connect_rtp(&mut self, node_id: NodeId) {
        let Some(node) = self.snarl.get_node(node_id) else {
            return;
        };
        if node.rtp_client && node.rtp_host.trim().is_empty() {
            self.rtp_notice(tr("Enter the remote IP before connecting.", "Informe o IP remoto antes de conectar.", "Indique la IP remota antes de conectar."));
            return;
        }
        self.reconfigure_rtp_node(node_id);
        self.last_error = None;
        self.graph_dirty = true;
    }

    fn reconfigure_rtp_node(&mut self, node_id: NodeId) {
        let Some(node) = self.snarl.get_node(node_id).cloned() else {
            return;
        };
        let config = RtpConfig {
            name: node.name.clone(),
            control_port: node.rtp_port,
            remote_host: if node.rtp_invites() {
                node.rtp_host.clone()
            } else {
                String::new()
            },
            remote_port: node.rtp_remote_port,
        };
        let reconfigured = self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.reconfigure_rtp(node.id, config));
        if !reconfigured {
            self.ports_dirty = true;
        }
        self.settings.patch = self.snapshot_patch();
        publish_live(&self.live, &self.settings.patch);
        self.persist();
    }

    fn rtp_notice(&mut self, message: &str) {
        self.last_error = Some(message.to_string());
        self.push_log(message.to_string());
    }
}

fn rtp_status_label(ui: &mut egui::Ui, status: Option<&RtpStatus>) {
    let status = status.cloned().unwrap_or(RtpStatus::Stopped);
    let color = match &status {
        RtpStatus::Connected(_) => Color32::from_rgb(46, 168, 92),
        RtpStatus::Listening | RtpStatus::Connecting => Color32::from_rgb(214, 168, 48),
        RtpStatus::Error(_) => Color32::from_rgb(196, 72, 64),
        RtpStatus::Stopped => Color32::from_rgb(140, 140, 140),
    };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, color);
        ui.label(status.label());
    });
}

fn engine_needed(patch: &SavedPatch) -> bool {
    patch.nodes.iter().any(|saved| {
        let node = &saved.node;
        match node.kind {
            NodeKind::Serial => node.serial_open && !node.port.trim().is_empty(),
            NodeKind::MidiIn | NodeKind::MidiOut => !node.port.trim().is_empty(),
            NodeKind::VirtualIn | NodeKind::VirtualOut | NodeKind::Rtp => true,
        }
    })
}

fn snarl_from_patch(patch: &SavedPatch) -> Snarl<PatchNode> {
    let mut snarl = Snarl::new();
    let mut ids = HashMap::new();
    for saved in &patch.nodes {
        let node_id = snarl.insert_node(egui::pos2(saved.x, saved.y), saved.node.clone());
        ids.insert(saved.node.id, node_id);
    }
    for wire in &patch.wires {
        if let (Some(from), Some(to)) = (ids.get(&wire.from), ids.get(&wire.to)) {
            snarl.connect(
                egui_snarl::OutPinId {
                    node: *from,
                    output: 0,
                },
                egui_snarl::InPinId {
                    node: *to,
                    input: 0,
                },
            );
        }
    }
    snarl
}

fn current_wires(snarl: &Snarl<PatchNode>) -> Vec<SavedWire> {
    let mut wires = Vec::new();
    for (from, to) in snarl.wires() {
        if let (Some(source), Some(dest)) = (snarl.get_node(from.node), snarl.get_node(to.node)) {
            wires.push(SavedWire {
                from: source.id,
                to: dest.id,
            });
        }
    }
    wires
}

fn short_status(node: &PatchNode) -> String {
    match node.kind {
        NodeKind::VirtualIn | NodeKind::VirtualOut => node.name.clone(),
        NodeKind::Rtp => format!("{} · {}/{}", node.name, node.rtp_port, node.rtp_port.saturating_add(1)),
        _ if node.port.is_empty() => not_connected().into(),
        _ => node.port.clone(),
    }
}

fn palette_button(ui: &mut egui::Ui, kind: NodeKind, theme: &ThemeSettings) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(44.0, 52.0), egui::Sense::click());
    let radius = f32::from(theme.button_style.corner_radius());
    let face = ThemeColors::color(theme.colors.button);
    ui.painter().rect_filled(rect, radius, face);
    if response.hovered() {
        ui.painter().rect_stroke(
            rect,
            radius,
            egui::Stroke::new(2.0, ThemeColors::color(theme.colors.accent)),
            egui::StrokeKind::Inside,
        );
    }
    let [r, g, b] = button_rgb(kind);
    let icon = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 18.0),
        egui::vec2(28.0, 28.0),
    );
    egui::Image::from_bytes(
        "bytes://midi-maestro/midi-din-tint.svg",
        tintable_midi_din_svg(),
    )
    .tint(Color32::from_rgb(r, g, b))
    .paint_at(ui, icon);
    let label = match kind {
        NodeKind::Serial => "SER",
        NodeKind::MidiIn => "IN",
        NodeKind::MidiOut => "OUT",
        NodeKind::VirtualIn => "vIN",
        NodeKind::VirtualOut => "vOUT",
        NodeKind::Rtp => "RTP",
    };
    ui.painter().text(
        egui::pos2(rect.center().x, rect.bottom() - 8.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(10.0),
        ThemeColors::color(theme.colors.button_text),
    );
    response.on_hover_text(kind.title())
}

fn edit_rule(ui: &mut egui::Ui, node: u64, rule: usize, item: &mut MapRule) -> bool {
    let id = format!("rule-{node}-{rule}");
    match item {
        MapRule::Transpose { semitones } => ui
            .add(
                egui::DragValue::new(semitones)
                    .range(-12..=12)
                    .suffix(tr(" semitones", " semitons", " semitonos")),
            )
            .changed(),
        MapRule::Octave { octaves } => ui
            .add(
                egui::DragValue::new(octaves)
                    .range(-4..=4)
                    .suffix(tr(" octaves", " oitavas", " octavas")),
            )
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
                .add(
                    egui::DragValue::new(&mut from_value)
                        .range(0..=127)
                        .prefix(tr("from CC ", "de CC ", "de CC ")),
                )
                .changed();
            let changed_to = ui
                .add(
                    egui::DragValue::new(&mut to_value)
                        .range(0..=127)
                        .prefix(tr("to CC ", "para CC ", "a CC ")),
                )
                .changed();
            *from = from_value as u8;
            *to = to_value as u8;
            changed_from || changed_to
        }
        MapRule::RemapChannel { from, to } => {
            let mut changed = false;
            egui::ComboBox::from_id_salt(format!("{id}-from"))
                .selected_text(if *from == 0 {
                    tr("any channel", "qualquer canal", "cualquier canal").to_string()
                } else {
                    format!("{} {from}", tr("channel", "canal", "canal"))
                })
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(from, 0, tr("any channel", "qualquer canal", "cualquier canal")).changed();
                    for channel in 1..=16 {
                        changed |= ui
                            .selectable_value(from, channel, format!("{} {channel}", tr("channel", "canal", "canal")))
                            .changed();
                    }
                });
            let mut to_value = i32::from(*to);
            changed |= ui
                .add(
                    egui::DragValue::new(&mut to_value)
                        .range(1..=16)
                        .prefix(tr("to ", "para ", "a ")),
                )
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
        not_connected().to_string()
    } else {
        current.clone()
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(220.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(current, String::new(), not_connected());
            for port in ports {
                ui.selectable_value(current, port.clone(), port);
            }
        });
}

fn color_row(ui: &mut egui::Ui, label: &str, rgb: &mut [u8; 3]) -> bool {
    ui.label(label);
    let changed = ui.color_edit_button_srgb(rgb).changed();
    ui.end_row();
    changed
}

fn led(ui: &mut egui::Ui, on: bool, theme: &ThemeSettings) {
    let color = if on {
        ThemeColors::color(theme.colors.on)
    } else {
        ThemeColors::color(theme.colors.off)
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
}

fn parity_label(parity: Parity) -> &'static str {
    match parity {
        Parity::None => tr("None", "Nenhuma", "Ninguna"),
        Parity::Odd => tr("Odd", "Ímpar", "Impar"),
        Parity::Even => tr("Even", "Par", "Par"),
    }
}

fn flow_label(flow: FlowControl) -> &'static str {
    match flow {
        FlowControl::None => tr("None", "Nenhum", "Ninguno"),
        FlowControl::Hardware => "Hardware",
        FlowControl::Software => "XON/XOFF",
    }
}

fn tr(english: &'static str, portuguese: &'static str, spanish: &'static str) -> &'static str {
    midi_maestro::i18n::t(english, portuguese, spanish)
}

fn not_connected() -> &'static str {
    tr("(not connected)", "(não conectado)", "(no conectado)")
}
