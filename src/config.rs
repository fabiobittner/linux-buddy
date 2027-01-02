//! Settings, kept in `~/.config/cresco/config.toml`. API keys are never stored here.

use std::path::{Path, PathBuf};

use crate::{FOLDER, look::Look};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Where speech is recognised and spoken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeechMode {
    /// On this computer, at no cost.
    #[default]
    Offline,
    /// AssemblyAI and ElevenLabs, with the user's own paid keys. Only ever used when chosen here.
    Cloud,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub speech: SpeechMode,
    pub claude_model: String,
    /// Which of the offline voices speaks, from 0 to 9. The first five are female.
    pub offline_voice: u8,
    /// 1 is the normal pace, 1.2 is a fifth faster. Offline speech only.
    pub speaking_speed: f32,
    /// Voice ID from the ElevenLabs voice library. Needed for cloud speech.
    pub elevenlabs_voice: Option<String>,
    /// Suggested to the desktop once. The desktop decides, and the user can change it there.
    pub shortcut: String,
    pub dictation_shortcut: String,
    /// Opens the line for a typed question.
    pub typing_shortcut: String,
    /// Shows each sentence on the screen while it is read out.
    pub captions: bool,
    /// Reads the answers to typed questions aloud. Without it, they only appear as text.
    pub typed_aloud: bool,
    /// Lets Claude read the text of the whole page if the answer is not on the screen.
    pub whole_pages: bool,
    /// Two-letter code. Without it, answers come in the language of the question.
    pub answer_language: Option<String>,
    /// How the user wants the answers, in their words or Claude's. Empty for no wishes.
    pub answer_style: String,
    /// Dollars. Cresco stops asking Claude once the estimated cost of a month reaches this.
    pub monthly_limit: Option<f64>,
    /// Keeps past questions and answers on this computer.
    pub history: bool,
    pub look: Look,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            speech: SpeechMode::Offline,
            claude_model: "claude-sonnet-5-6".into(),
            offline_voice: 0,
            speaking_speed: 1.0,
            elevenlabs_voice: None,
            shortcut: "CTRL+ALT+space".into(),
            dictation_shortcut: "CTRL+ALT+v".into(),
            typing_shortcut: "CTRL+ALT+a".into(),
            captions: true,
            typed_aloud: false,
            whole_pages: true,
            answer_language: None,
            answer_style: String::new(),
            monthly_limit: None,
            history: true,
            look: Look::default(),
        }
    }
}

impl Config {
    /// Reads the settings. A missing file means the defaults.
    pub fn load(path: &Path) -> Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(error).with_context(|| format!("could not read {}", path.display()));
            }
        };
        toml::from_str(&text).with_context(|| format!("{} has a mistake", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("could not create {}", folder.display()))?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)
            .with_context(|| format!("could not write {}", path.display()))
    }
}

pub fn config_file() -> PathBuf {
    gtk::glib::user_config_dir()
        .join(FOLDER)
        .join("config.toml")
}

/// Downloaded speech models live here.
pub fn data_dir() -> PathBuf {
    gtk::glib::user_data_dir().join(FOLDER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_offline_unless_told_otherwise() {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::load(&folder.path().join("missing.toml")).unwrap();
        assert_eq!(config.speech, SpeechMode::Offline);
    }

    #[test]
    fn survives_saving_and_loading() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/config.toml");
        let config = Config {
            speech: SpeechMode::Cloud,
            offline_voice: 3,
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn keeps_defaults_for_settings_that_are_left_out() {
        let config: Config = toml::from_str("offline_voice = 2").unwrap();
        assert_eq!(
            config,
            Config {
                offline_voice: 2,
                ..Config::default()
            }
        );
    }

    #[test]
    fn ignores_the_former_color_and_shape_of_the_arrow() {
        let config: Config =
            toml::from_str("[look]\ncolor = \"#1a5fd6\"\nshape = \"heart\"\nsize = 2.0").unwrap();
        assert_eq!(config.look.size, 2.0);
        let saved = toml::to_string(&config).unwrap();
        assert!(!saved.contains("color") && !saved.contains("shape"));
    }

    #[test]
    fn reports_a_misspelled_setting() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        std::fs::write(&path, "speach = \"cloud\"").unwrap();
        assert!(Config::load(&path).is_err());
    }
}
