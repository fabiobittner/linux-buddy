//! Speech recognition and voices. Offline is the default, cloud services are a setting.

pub mod cloud;
pub mod models;
pub mod offline;
pub mod on_demand;
pub mod silence;

use anyhow::Result;
use async_trait::async_trait;

use crate::audio::Sound;

#[async_trait]
pub trait SpeechToText: Send + Sync {
    /// Gets ready in the background, because a recording comes soon.
    fn prepare(&self) {}

    /// Returns an empty text when nobody spoke.
    async fn transcribe(&self, recording: Sound) -> Result<String>;
}

#[async_trait]
pub trait TextToSpeech: Send + Sync {
    /// Gets ready in the background, because an answer comes soon.
    fn prepare(&self) {}

    /// `language` is a two-letter code such as "de".
    async fn speak(&self, text: &str, language: &str) -> Result<Sound>;
}
