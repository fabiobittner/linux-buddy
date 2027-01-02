//! Speech on this computer: Parakeet v3 listens, Supertonic 3 speaks, both through sherpa-onnx.

use std::{collections::HashMap, path::Path, sync::Arc};

use anyhow::{Context, Result};
use async_trait::async_trait;
use sherpa_onnx::{
    GenerationConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig,
    OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig, OfflineTtsSupertonicModelConfig,
};

use super::{SpeechToText, TextToSpeech};
use crate::audio::{Sound, from_floats, to_floats};

/// More threads barely help, and the rest of the desktop stays responsive.
const RECOGNITION_THREADS: usize = 4;
/// Four take almost twice as long on a processor with only two fast cores.
const VOICE_THREADS: usize = 2;
/// Languages that the voice model knows. Anything else is read with the English rules.
const VOICE_LANGUAGES: [&str; 31] = [
    "ar", "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hi", "hr", "hu", "id", "it",
    "ja", "ko", "lt", "lv", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "tr", "uk", "vi",
];
const FALLBACK_LANGUAGE: &str = "en";

fn threads(most: usize) -> i32 {
    std::thread::available_parallelism().map_or(2, |count| count.get().min(most)) as i32
}

fn file(folder: &Path, name: &str) -> Option<String> {
    Some(folder.join(name).to_string_lossy().into_owned())
}

#[derive(Clone)]
pub struct Parakeet(Arc<OfflineRecognizer>);

impl Parakeet {
    /// Loads the model, which takes a second or two.
    pub fn load(folder: &Path) -> Result<Self> {
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer = OfflineTransducerModelConfig {
            encoder: file(folder, "encoder.int8.onnx"),
            decoder: file(folder, "decoder.int8.onnx"),
            joiner: file(folder, "joiner.int8.onnx"),
        };
        config.model_config.tokens = file(folder, "tokens.txt");
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.num_threads = threads(RECOGNITION_THREADS);
        let recognizer =
            OfflineRecognizer::create(&config).context("could not load the speech recognition")?;
        Ok(Self(Arc::new(recognizer)))
    }

    /// Each word with the second at which it begins. The automatic test compares them with what
    /// appeared on the screen.
    pub fn words(&self, recording: &Sound) -> Result<Vec<(f32, String)>> {
        let stream = self.0.create_stream();
        stream.accept_waveform(recording.rate as i32, &to_floats(&recording.samples));
        self.0.decode(&stream);
        let result = stream
            .get_result()
            .context("the speech recognition gave no result")?;
        let times = result
            .timestamps
            .context("the speech recognition gave no times")?;
        let mut words: Vec<(f32, String)> = Vec::new();
        for (token, time) in result.tokens.iter().zip(times) {
            match words.last_mut() {
                Some((_, word)) if !token.starts_with([' ', '▁']) => word.push_str(token),
                _ => words.push((time, token.trim_start_matches([' ', '▁']).to_owned())),
            }
        }
        Ok(words)
    }
}

#[async_trait]
impl SpeechToText for Parakeet {
    async fn transcribe(&self, recording: Sound) -> Result<String> {
        let recognizer = Arc::clone(&self.0);
        tokio::task::spawn_blocking(move || {
            let stream = recognizer.create_stream();
            stream.accept_waveform(recording.rate as i32, &to_floats(&recording.samples));
            recognizer.decode(&stream);
            let result = stream
                .get_result()
                .context("the speech recognition gave no result")?;
            Ok(result.text.trim().to_owned())
        })
        .await?
    }
}

#[derive(Clone)]
pub struct Supertonic {
    engine: Arc<OfflineTts>,
    voice: u8,
    speed: f32,
}

impl Supertonic {
    pub fn load(folder: &Path, voice: u8, speed: f32) -> Result<Self> {
        let supertonic = OfflineTtsSupertonicModelConfig {
            duration_predictor: file(folder, "duration_predictor.int8.onnx"),
            text_encoder: file(folder, "text_encoder.int8.onnx"),
            vector_estimator: file(folder, "vector_estimator.int8.onnx"),
            vocoder: file(folder, "vocoder.int8.onnx"),
            tts_json: file(folder, "tts.json"),
            unicode_indexer: file(folder, "unicode_indexer.bin"),
            voice_style: file(folder, "voice.bin"),
        };
        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                supertonic,
                num_threads: threads(VOICE_THREADS),
                ..OfflineTtsModelConfig::default()
            },
            ..OfflineTtsConfig::default()
        };
        let engine = OfflineTts::create(&config).context("could not load the voice")?;
        Ok(Self {
            engine: Arc::new(engine),
            voice,
            speed: speed.clamp(0.5, 2.0),
        })
    }
}

fn voice_language(language: &str) -> &str {
    if VOICE_LANGUAGES.contains(&language) {
        language
    } else {
        FALLBACK_LANGUAGE
    }
}

#[async_trait]
impl TextToSpeech for Supertonic {
    async fn speak(&self, text: &str, language: &str) -> Result<Sound> {
        let engine = Arc::clone(&self.engine);
        // The library cannot take text that contains a zero character.
        let text = text.replace('\0', " ");
        let config = GenerationConfig {
            sid: i32::from(self.voice),
            speed: self.speed,
            extra: Some(HashMap::from([(
                "lang".to_owned(),
                voice_language(language).into(),
            )])),
            ..GenerationConfig::default()
        };
        tokio::task::spawn_blocking(move || {
            let audio = engine
                .generate_with_config(&text, &config, None::<fn(&[f32], f32) -> bool>)
                .context("the voice could not read the answer")?;
            Ok(Sound {
                rate: audio.sample_rate() as u32,
                samples: from_floats(audio.samples()),
            })
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_unknown_languages_with_the_fallback() {
        assert_eq!(voice_language("de"), "de");
        assert_eq!(voice_language("no"), "en");
    }
}
