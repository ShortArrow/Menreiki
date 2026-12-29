//! User-level settings, stored under `~/.config/menreiki/`:
//! `config.toml` for preferences (theme) and `session.json` for
//! transient UI state (window placement).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// `~/.config/menreiki`, overridable with `MENREIKI_CONFIG_DIR`.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("MENREIKI_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".config").join("menreiki"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// Which language the UI renders in. `Auto` follows the OS language
/// (Japanese stays Japanese, everything else falls back to English).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLanguage {
    #[default]
    Auto,
    Ja,
    En,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub ui_language: UiLanguage,
    #[serde(default)]
    pub inference: InferenceConfig,
}

/// Where the optional local model lives. `model` empty means the LLM
/// features are unconfigured and stay off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InferenceConfig {
    #[serde(default = "default_inference_url")]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
}

fn default_inference_url() -> String {
    "http://localhost:11434/v1".to_string()
}

impl Default for InferenceConfig {
    fn default() -> Self {
        Self {
            base_url: default_inference_url(),
            model: String::new(),
        }
    }
}

pub fn load_config() -> Config {
    config_dir()
        .map(|dir| dir.join("config.toml"))
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| parse_config(&text))
        .unwrap_or_default()
}

/// Parses `config.toml`; unknown or missing fields fall back to defaults so
/// an old or hand-edited file never locks the user out. A field that cannot
/// be read falls back alone, so the next save keeps the fields that could.
pub fn parse_config(text: &str) -> Config {
    let table: toml::Table = toml::from_str(text).unwrap_or_default();
    let inference = table
        .get("inference")
        .and_then(|value| value.as_table())
        .cloned()
        .unwrap_or_default();
    Config {
        theme: field(&table, "theme").unwrap_or_default(),
        ui_language: field(&table, "ui_language").unwrap_or_default(),
        inference: InferenceConfig {
            base_url: field(&inference, "base_url").unwrap_or_else(default_inference_url),
            model: field(&inference, "model").unwrap_or_default(),
        },
    }
}

fn field<T: serde::de::DeserializeOwned>(table: &toml::Table, key: &str) -> Option<T> {
    table.get(key)?.clone().try_into().ok()
}

pub fn save_config(config: &Config) -> Result<(), String> {
    let dir = config_dir().ok_or("home directory not found")?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let text = toml::to_string_pretty(config).map_err(|error| error.to_string())?;
    fs::write(dir.join("config.toml"), text).map_err(|error| error.to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub window: Option<WindowState>,
}

pub fn load_session() -> Session {
    config_dir()
        .map(|dir| dir.join("session.json"))
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_session(session: &Session) -> Result<(), String> {
    let dir = config_dir().ok_or("home directory not found")?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let text = serde_json::to_string_pretty(session).expect("session is always serializable");
    fs::write(dir.join("session.json"), text).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_falls_back_to_light_theme() {
        assert_eq!(parse_config("").theme, Theme::Light);
    }

    #[test]
    fn dark_theme_round_trips_through_toml() {
        let config = parse_config("theme = \"dark\"\n");

        assert_eq!(config.theme, Theme::Dark);
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(parse_config(&text), config);
    }

    #[test]
    fn broken_config_never_locks_the_user_out() {
        assert_eq!(parse_config("theme = 12345").theme, Theme::Light);
    }

    #[test]
    fn one_broken_field_keeps_the_other_settings() {
        let config = parse_config(
            "theme = 12345\nui_language = \"en\"\n[inference]\nbase_url = 7\nmodel = \"qwen\"\n",
        );

        assert_eq!(config.theme, Theme::Light);
        assert_eq!(config.ui_language, UiLanguage::En);
        assert_eq!(config.inference.base_url, "http://localhost:11434/v1");
        assert_eq!(config.inference.model, "qwen");
    }

    #[test]
    fn inference_settings_round_trip_and_default_sanely() {
        let config = parse_config("");
        assert_eq!(config.inference.base_url, "http://localhost:11434/v1");
        assert_eq!(config.inference.model, "");

        let config =
            parse_config("[inference]\nbase_url = \"http://localhost:1234/v1\"\nmodel = \"qwen\"\n");
        assert_eq!(config.inference.base_url, "http://localhost:1234/v1");
        assert_eq!(config.inference.model, "qwen");
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(parse_config(&text), config);
    }

    #[test]
    fn ui_language_defaults_to_auto_and_round_trips() {
        assert_eq!(parse_config("").ui_language, UiLanguage::Auto);

        let config = parse_config("ui_language = \"en\"\n");
        assert_eq!(config.ui_language, UiLanguage::En);
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(parse_config(&text), config);

        assert_eq!(parse_config("ui_language = \"ja\"\n").ui_language, UiLanguage::Ja);
        assert_eq!(
            parse_config("ui_language = \"klingon\"").ui_language,
            UiLanguage::Auto
        );
    }

    #[test]
    fn session_round_trips_through_json() {
        let session = Session {
            window: Some(WindowState {
                x: -8,
                y: 120,
                width: 1400,
                height: 900,
                maximized: false,
            }),
        };

        let text = serde_json::to_string(&session).unwrap();

        assert_eq!(serde_json::from_str::<Session>(&text).unwrap(), session);
    }
}
