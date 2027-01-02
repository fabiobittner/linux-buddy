//! Stands in for the voice when an answer should only be read.

use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;

use super::TextToSpeech;
use crate::audio::Sound;

/// One sample for each millisecond.
const RATE: u32 = 1000;
/// Subtitles allow about 17 letters a second. Here, the eyes also follow the arrow.
const TIME_PER_LETTER: Duration = Duration::from_millis(65);
/// To notice that there is a new sentence.
const TIME_TO_NOTICE: Duration = Duration::from_millis(600);

/// Is silent for as long as it takes to read each sentence, so that everything else keeps its pace.
pub struct Silence;

#[async_trait]
impl TextToSpeech for Silence {
    async fn speak(&self, text: &str, _: &str) -> Result<Sound> {
        let letters = u32::try_from(text.chars().count())?;
        let time = TIME_TO_NOTICE + TIME_PER_LETTER * letters;
        Ok(Sound {
            rate: RATE,
            samples: vec![0; usize::try_from(time.as_millis())?],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn leaves_enough_time_to_read() {
        let sound = Silence.speak("Click on Sound.", "en").await.unwrap();
        assert_eq!(sound.length(), Duration::from_millis(600 + 15 * 65));
        assert!(sound.samples.iter().all(|sample| *sample == 0));
    }
}
