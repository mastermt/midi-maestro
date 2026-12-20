//! Interface language: English, Brazilian Portuguese, and Spanish.
//!
//! The first launch follows the operating system. An unsupported language falls back to English.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    English,
    Portuguese,
    Spanish,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::Portuguese, Self::Spanish];

    pub fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Portuguese => "Português (Brasil)",
            Self::Spanish => "Español",
        }
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Portuguese,
            2 => Self::Spanish,
            _ => Self::English,
        }
    }
}

pub fn set_current(language: Language) {
    CURRENT.store(language.code(), Ordering::SeqCst);
}

pub fn current() -> Language {
    Language::from_code(CURRENT.load(Ordering::SeqCst))
}

/// Maps a locale tag such as `pt_BR.UTF-8` or `es-MX` to a supported language.
pub fn language_from_tag(tag: &str) -> Option<Language> {
    let tag = tag.trim();
    if tag.is_empty() {
        return None;
    }
    let primary = tag
        .split(['.', '@'])
        .next()
        .unwrap_or(tag)
        .split(['_', '-'])
        .next()
        .unwrap_or(tag)
        .to_ascii_lowercase();
    match primary.as_str() {
        "en" => Some(Language::English),
        "pt" => Some(Language::Portuguese),
        "es" => Some(Language::Spanish),
        "c" | "posix" => None,
        _ => None,
    }
}

pub fn detect_os_language() -> Language {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(value) = std::env::var(key) {
            let first = value.split(':').next().unwrap_or(&value);
            if let Some(language) = language_from_tag(first) {
                return language;
            }
        }
    }
    #[cfg(windows)]
    if let Some(language) = windows_ui_language() {
        return language;
    }
    #[cfg(target_os = "macos")]
    if let Some(language) = macos_ui_language() {
        return language;
    }
    Language::English
}

pub fn resolve(saved: Option<Language>) -> Language {
    saved.unwrap_or_else(detect_os_language)
}

#[cfg(windows)]
fn windows_ui_language() -> Option<Language> {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    let langid = unsafe { GetUserDefaultUILanguage() };
    match langid & 0x3ff {
        0x09 => Some(Language::English),
        0x16 => Some(Language::Portuguese),
        0x0a => Some(Language::Spanish),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn macos_ui_language() -> Option<Language> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let tag = line.trim().trim_matches(|ch| ch == '"' || ch == ',' || ch == '(' || ch == ')');
        if let Some(language) = language_from_tag(tag) {
            return Some(language);
        }
    }
    None
}

pub fn pick(language: Language, english: &'static str, portuguese: &'static str, spanish: &'static str) -> &'static str {
    match language {
        Language::English => english,
        Language::Portuguese => portuguese,
        Language::Spanish => spanish,
    }
}

/// Text in the language that is active for this process.
pub fn t(english: &'static str, portuguese: &'static str, spanish: &'static str) -> &'static str {
    pick(current(), english, portuguese, spanish)
}

pub fn node_title(language: Language, kind: crate::patch::NodeKind) -> &'static str {
    use crate::patch::NodeKind;
    match kind {
        NodeKind::Serial => "Serial",
        NodeKind::MidiIn => pick(language, "MIDI input", "MIDI entrada", "Entrada MIDI"),
        NodeKind::MidiOut => pick(language, "MIDI output", "MIDI saída", "Salida MIDI"),
        NodeKind::VirtualIn => pick(language, "Virtual MIDI input", "MIDI virtual entrada", "Entrada MIDI virtual"),
        NodeKind::VirtualOut => pick(language, "Virtual MIDI output", "MIDI virtual saída", "Salida MIDI virtual"),
        NodeKind::Rtp => "RTP-MIDI",
    }
}

pub fn connect_reason(language: Language, reason: &str) -> String {
    match reason {
        "no-output" => pick(language, "this port has no output", "esta porta não tem saída", "este puerto no tiene salida").into(),
        "no-input" => pick(language, "this port has no input", "esta porta não tem entrada", "este puerto no tiene entrada").into(),
        "cycle" => pick(language, "that cable would close a cycle", "esse cabo fecharia um ciclo", "ese cable cerraría un ciclo").into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_tags_select_a_language() {
        assert_eq!(language_from_tag("en_US.UTF-8"), Some(Language::English));
        assert_eq!(language_from_tag("pt_BR"), Some(Language::Portuguese));
        assert_eq!(language_from_tag("pt-PT"), Some(Language::Portuguese));
        assert_eq!(language_from_tag("es_MX.UTF-8"), Some(Language::Spanish));
        assert_eq!(language_from_tag("es"), Some(Language::Spanish));
    }

    #[test]
    fn unsupported_or_neutral_tags_are_not_a_language() {
        assert_eq!(language_from_tag("fr_FR.UTF-8"), None);
        assert_eq!(language_from_tag("C"), None);
        assert_eq!(language_from_tag("POSIX"), None);
        assert_eq!(language_from_tag(""), None);
    }

    #[test]
    fn a_saved_choice_wins_over_detection() {
        assert_eq!(resolve(Some(Language::Spanish)), Language::Spanish);
    }
}
