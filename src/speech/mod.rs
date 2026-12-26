//! Speech recognition and voices. Offline is the default, cloud services are a setting.

pub mod cloud;
pub mod models;
pub mod offline;

use anyhow::Result;
use async_trait::async_trait;

use crate::audio::Sound;

#[async_trait]
pub trait SpeechToText: Send + Sync {
    /// Returns an empty text when nobody spoke.
    async fn transcribe(&self, recording: Sound) -> Result<String>;
}

#[async_trait]
pub trait TextToSpeech: Send + Sync {
    /// `language` is a two-letter code such as "de".
    async fn speak(&self, text: &str, language: &str) -> Result<Sound>;
}
