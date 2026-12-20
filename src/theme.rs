//! Temas de estilo: fonte, cores e formato dos botões.
//!
//! O tema Prophet-5 é uma leitura própria de um painel de sintetizador:
//! face escura, texto creme, detalhes em nogueira e chaves liga/desliga.
//! Não reproduz marca, logotipo nem desenho de um instrumento específico.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    #[default]
    Padrao,
    Claro,
    Prophet5,
    Personalizado,
}

impl ThemePreset {
    pub fn label(self) -> &'static str {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(self, language: crate::i18n::Language) -> &'static str {
        use crate::i18n::pick;
        match self {
            Self::Padrao => pick(language, "Default", "Padrão", "Predeterminado"),
            Self::Claro => pick(language, "Light", "Claro", "Claro"),
            Self::Prophet5 => "Prophet-5",
            Self::Personalizado => pick(language, "Custom", "Personalizado", "Personalizado"),
        }
    }

    pub const ALL: [Self; 4] = [Self::Padrao, Self::Claro, Self::Prophet5, Self::Personalizado];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FontChoice {
    #[default]
    Padrao,
    SemSerifa,
    Serifada,
    Monoespacada,
}

impl FontChoice {
    pub fn label(self) -> &'static str {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(self, language: crate::i18n::Language) -> &'static str {
        use crate::i18n::pick;
        match self {
            Self::Padrao => pick(language, "Default", "Padrão", "Predeterminada"),
            Self::SemSerifa => pick(language, "Sans serif", "Sem serifa", "Sin serifa"),
            Self::Serifada => pick(language, "Serif", "Serifada", "Con serifa"),
            Self::Monoespacada => pick(language, "Monospace", "Mono espaçada", "Monoespaciada"),
        }
    }

    pub const ALL: [Self; 4] = [
        Self::Padrao,
        Self::SemSerifa,
        Self::Serifada,
        Self::Monoespacada,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ButtonStyle {
    #[default]
    Arredondado,
    Reto,
    Pilula,
    Prophet,
}

impl ButtonStyle {
    pub fn label(self) -> &'static str {
        self.label_in(crate::i18n::current())
    }

    pub fn label_in(self, language: crate::i18n::Language) -> &'static str {
        use crate::i18n::pick;
        match self {
            Self::Arredondado => pick(language, "Rounded", "Arredondado", "Redondeado"),
            Self::Reto => pick(language, "Square", "Reto", "Recto"),
            Self::Pilula => pick(language, "Pill", "Pílula", "Píldora"),
            Self::Prophet => pick(language, "Prophet-5 switch", "Chave Prophet-5", "Interruptor Prophet-5"),
        }
    }

    pub const ALL: [Self; 4] = [Self::Arredondado, Self::Reto, Self::Pilula, Self::Prophet];

    pub fn corner_radius(self) -> u8 {
        match self {
            Self::Arredondado => 6,
            Self::Reto | Self::Prophet => 1,
            Self::Pilula => 16,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeColors {
    pub background: [u8; 3],
    pub panel: [u8; 3],
    pub text: [u8; 3],
    pub accent: [u8; 3],
    pub button: [u8; 3],
    pub button_text: [u8; 3],
    pub on: [u8; 3],
    pub off: [u8; 3],
}

impl ThemeColors {
    pub fn color(rgb: [u8; 3]) -> Color32 {
        Color32::from_rgb(rgb[0], rgb[1], rgb[2])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeSettings {
    #[serde(default)]
    pub preset: ThemePreset,
    #[serde(default)]
    pub font: FontChoice,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default)]
    pub button_style: ButtonStyle,
    #[serde(default = "default_colors")]
    pub colors: ThemeColors,
}

fn default_font_size() -> f32 {
    14.0
}

fn default_colors() -> ThemeColors {
    preset_theme(ThemePreset::Padrao).colors
}

impl Default for ThemeSettings {
    fn default() -> Self {
        preset_theme(ThemePreset::Padrao)
    }
}

impl ThemeSettings {
    pub fn apply_preset(&mut self, preset: ThemePreset) {
        if preset == ThemePreset::Personalizado {
            self.preset = ThemePreset::Personalizado;
            return;
        }
        *self = preset_theme(preset);
    }

    pub fn mark_custom(&mut self) {
        self.preset = ThemePreset::Personalizado;
        self.font_size = self.font_size.clamp(11.0, 22.0);
    }

    pub fn uses_prophet_switch(&self) -> bool {
        self.button_style == ButtonStyle::Prophet || self.preset == ThemePreset::Prophet5
    }
}

pub fn preset_theme(preset: ThemePreset) -> ThemeSettings {
    match preset {
        ThemePreset::Claro => ThemeSettings {
            preset,
            font: FontChoice::SemSerifa,
            font_size: 14.0,
            button_style: ButtonStyle::Arredondado,
            colors: ThemeColors {
                background: [244, 241, 234],
                panel: [255, 252, 246],
                text: [32, 30, 28],
                accent: [36, 99, 140],
                button: [226, 220, 208],
                button_text: [28, 26, 24],
                on: [46, 140, 78],
                off: [150, 146, 138],
            },
        },
        ThemePreset::Prophet5 => ThemeSettings {
            preset,
            font: FontChoice::SemSerifa,
            font_size: 14.0,
            button_style: ButtonStyle::Prophet,
            colors: ThemeColors {
                background: [22, 18, 14],
                panel: [36, 30, 24],
                text: [243, 232, 208],
                accent: [196, 132, 58],
                button: [58, 46, 34],
                button_text: [243, 232, 208],
                on: [232, 156, 42],
                off: [72, 62, 50],
            },
        },
        ThemePreset::Personalizado | ThemePreset::Padrao => ThemeSettings {
            preset: ThemePreset::Padrao,
            font: FontChoice::Padrao,
            font_size: 14.0,
            button_style: ButtonStyle::Arredondado,
            colors: ThemeColors {
                background: [27, 27, 27],
                panel: [35, 35, 35],
                text: [220, 220, 220],
                accent: [90, 170, 220],
                button: [55, 55, 55],
                button_text: [230, 230, 230],
                on: [80, 200, 90],
                off: [70, 70, 70],
            },
        },
    }
}

/// Aplica o tema no contexto do egui. As fontes do sistema entram na frente
/// das fontes embutidas; se o arquivo não existir, o texto continua legível.
pub fn apply(ctx: &egui::Context, theme: &ThemeSettings) {
    let light = theme.preset == ThemePreset::Claro
        || (theme.preset == ThemePreset::Personalizado && luminance(theme.colors.background) > 140);
    ctx.set_theme(if light {
        egui::ThemePreference::Light
    } else {
        egui::ThemePreference::Dark
    });

    let mut style = (*ctx.global_style()).clone();
    let colors = theme.colors;
    let text = ThemeColors::color(colors.text);
    let button = ThemeColors::color(colors.button);
    let button_text = ThemeColors::color(colors.button_text);
    let accent = ThemeColors::color(colors.accent);
    let radius = CornerRadius::from(theme.button_style.corner_radius());
    let visuals = &mut style.visuals;
    visuals.dark_mode = !light;
    visuals.override_text_color = Some(text);
    visuals.window_fill = ThemeColors::color(colors.panel);
    visuals.panel_fill = ThemeColors::color(colors.background);
    visuals.extreme_bg_color = ThemeColors::color(colors.background);
    visuals.faint_bg_color = button;
    visuals.hyperlink_color = accent;
    visuals.selection.bg_fill = accent.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, text);
    visuals.window_stroke = Stroke::new(1.0, accent.gamma_multiply(0.6));
    visuals.widgets.noninteractive.bg_fill = ThemeColors::color(colors.panel);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text);
    visuals.widgets.inactive.weak_bg_fill = button;
    visuals.widgets.inactive.bg_fill = button;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, button_text);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, accent.gamma_multiply(0.55));
    visuals.widgets.inactive.corner_radius = radius;
    visuals.widgets.hovered.weak_bg_fill = accent.gamma_multiply(0.75);
    visuals.widgets.hovered.bg_fill = accent.gamma_multiply(0.75);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, button_text);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, accent);
    visuals.widgets.hovered.corner_radius = radius;
    visuals.widgets.active.weak_bg_fill = accent;
    visuals.widgets.active.bg_fill = accent;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, button_text);
    visuals.widgets.active.corner_radius = radius;
    visuals.widgets.open.weak_bg_fill = button;
    visuals.widgets.open.bg_fill = button;
    visuals.widgets.open.corner_radius = radius;
    if theme.button_style == ButtonStyle::Prophet {
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.interact_size.y = 22.0;
    } else if theme.button_style == ButtonStyle::Pilula {
        style.spacing.button_padding = egui::vec2(12.0, 4.0);
    } else {
        style.spacing.button_padding = egui::vec2(8.0, 3.0);
    }

    let size = theme.font_size.clamp(11.0, 22.0);
    let family = match theme.font {
        FontChoice::Monoespacada => FontFamily::Monospace,
        _ => FontFamily::Proportional,
    };
    style.text_styles.insert(TextStyle::Small, FontId::new(size - 2.0, family.clone()));
    style.text_styles.insert(TextStyle::Body, FontId::new(size, family.clone()));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::new(size, family.clone()));
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::new(size + 6.0, family));
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(size, FontFamily::Monospace),
    );
    ctx.set_global_style(style);
    ctx.set_fonts(font_definitions(theme.font));
}

fn luminance(rgb: [u8; 3]) -> u16 {
    (u16::from(rgb[0]) * 3 + u16::from(rgb[1]) * 6 + u16::from(rgb[2])) / 10
}

fn font_definitions(choice: FontChoice) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let proportional = match choice {
        FontChoice::Padrao => None,
        FontChoice::SemSerifa => read_first(sans_candidates()),
        FontChoice::Serifada => read_first(serif_candidates()),
        FontChoice::Monoespacada => read_first(mono_candidates()),
    };
    if let Some(bytes) = proportional {
        fonts.font_data.insert(
            "tema-proporcional".into(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "tema-proporcional".into());
        }
    }
    if let Some(bytes) = read_first(mono_candidates()) {
        fonts.font_data.insert(
            "tema-mono".into(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.insert(0, "tema-mono".into());
        }
    }
    fonts
}

fn read_first(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|path| {
        let path = Path::new(path);
        path.is_file().then(|| fs::read(path).ok()).flatten()
    })
}

fn sans_candidates() -> &'static [&'static str] {
    &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ]
}

fn serif_candidates() -> &'static [&'static str] {
    &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
        "C:\\Windows\\Fonts\\georgia.ttf",
        "C:\\Windows\\Fonts\\times.ttf",
        "/System/Library/Fonts/Supplemental/Georgia.ttf",
        "/Library/Fonts/Georgia.ttf",
    ]
}

fn mono_candidates() -> &'static [&'static str] {
    &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
        "C:\\Windows\\Fonts\\cour.ttf",
        "/System/Library/Fonts/Supplemental/Courier New.ttf",
    ]
}

/// Chave liga/desliga. No estilo Prophet-5, o desenho é uma chave retangular
/// com lâmpada âmbar; nos outros estilos, um interruptor acompanha o tema.
pub fn on_off_button(ui: &mut egui::Ui, on: &mut bool, label: &str, theme: &ThemeSettings) -> bool {
    let before = *on;
    if theme.uses_prophet_switch() {
        prophet_switch(ui, on, label, theme);
    } else {
        plain_switch(ui, on, label, theme);
    }
    *on != before
}

fn plain_switch(ui: &mut egui::Ui, on: &mut bool, label: &str, theme: &ThemeSettings) {
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(34.0, 18.0), egui::Sense::click());
        if response.clicked() {
            *on = !*on;
        }
        let radius = match theme.button_style {
            ButtonStyle::Reto | ButtonStyle::Prophet => 1.0,
            ButtonStyle::Pilula => 9.0,
            ButtonStyle::Arredondado => 6.0,
        };
        let fill = if *on {
            ThemeColors::color(theme.colors.on)
        } else {
            ThemeColors::color(theme.colors.off)
        };
        ui.painter().rect_filled(rect, radius, fill);
        let knob_x = if *on {
            rect.right() - 9.0
        } else {
            rect.left() + 9.0
        };
        ui.painter().circle_filled(
            egui::pos2(knob_x, rect.center().y),
            6.0,
            ThemeColors::color(theme.colors.button_text),
        );
        if !label.is_empty() {
            ui.label(label);
        }
        let language = crate::i18n::current();
        response.on_hover_text(if *on {
            crate::i18n::pick(language, "On", "Ligado", "Encendido")
        } else {
            crate::i18n::pick(language, "Off", "Desligado", "Apagado")
        });
    });
}

fn prophet_switch(ui: &mut egui::Ui, on: &mut bool, label: &str, theme: &ThemeSettings) {
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(34.0, 42.0), egui::Sense::click());
        if response.clicked() {
            *on = !*on;
        }
        let face = ThemeColors::color(theme.colors.button);
        let edge = ThemeColors::color(theme.colors.accent);
        ui.painter()
            .rect_filled(rect, 1.0, Color32::from_rgb(18, 14, 12));
        ui.painter().rect_stroke(
            rect,
            1.0,
            Stroke::new(1.0, edge),
            egui::StrokeKind::Inside,
        );
        let lamp = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 8.0),
            egui::vec2(12.0, 7.0),
        );
        let lamp_color = if *on {
            ThemeColors::color(theme.colors.on)
        } else {
            ThemeColors::color(theme.colors.off)
        };
        ui.painter().rect_filled(lamp, 1.0, lamp_color);
        let label_top = rect.bottom() - 14.0;
        let paddle = if *on {
            egui::Rect::from_min_max(
                egui::pos2(rect.left() + 6.0, rect.top() + 15.0),
                egui::pos2(rect.right() - 6.0, label_top - 7.0),
            )
        } else {
            egui::Rect::from_min_max(
                egui::pos2(rect.left() + 6.0, rect.top() + 22.0),
                egui::pos2(rect.right() - 6.0, label_top - 1.0),
            )
        };
        ui.painter().rect_filled(paddle, 1.0, face);
        ui.painter().text(
            egui::pos2(rect.center().x, rect.bottom() - 2.0),
            egui::Align2::CENTER_BOTTOM,
            if *on { "ON" } else { "OFF" },
            FontId::proportional(11.0),
            ThemeColors::color(theme.colors.text),
        );
        if !label.is_empty() {
            ui.label(label);
        }
        let language = crate::i18n::current();
        response.on_hover_text(if *on {
            crate::i18n::pick(
                language,
                "On. Click to turn off.",
                "Ligado. Clique para desligar.",
                "Encendido. Pulse para apagar.",
            )
        } else {
            crate::i18n::pick(
                language,
                "Off. Click to turn on.",
                "Desligado. Clique para ligar.",
                "Apagado. Pulse para encender.",
            )
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prophet_preset_uses_rectangular_switches_and_amber_on() {
        let theme = preset_theme(ThemePreset::Prophet5);
        assert_eq!(theme.button_style, ButtonStyle::Prophet);
        assert!(theme.uses_prophet_switch());
        assert_eq!(theme.colors.on, [232, 156, 42]);
        assert_eq!(theme.button_style.corner_radius(), 1);
    }

    #[test]
    fn choosing_a_preset_replaces_custom_colors() {
        let mut theme = preset_theme(ThemePreset::Padrao);
        theme.colors.accent = [1, 2, 3];
        theme.mark_custom();
        assert_eq!(theme.preset, ThemePreset::Personalizado);
        theme.apply_preset(ThemePreset::Prophet5);
        assert_eq!(theme, preset_theme(ThemePreset::Prophet5));
    }

    #[test]
    fn theme_round_trips_through_json() {
        let mut theme = preset_theme(ThemePreset::Claro);
        theme.font = FontChoice::Serifada;
        theme.font_size = 16.0;
        theme.mark_custom();
        let text = serde_json::to_string(&theme).unwrap();
        let loaded: ThemeSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded, theme);
    }

    #[test]
    fn missing_theme_fields_keep_readable_defaults() {
        let loaded: ThemeSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(loaded.font_size, 14.0);
        assert_eq!(loaded.colors.background, preset_theme(ThemePreset::Padrao).colors.background);
    }
}
