//! Speaks a sentence and listens to it, with the real models.
//!
//! Needs the models: `BUDDY_TEST_DATA=~/.local/share/linux-buddy cargo test -- --ignored`

use std::path::PathBuf;

use linux_buddy::speech::{
    SpeechToText, TextToSpeech, models,
    offline::{Parakeet, Supertonic},
};

#[tokio::test]
#[ignore = "needs the downloaded speech models"]
async fn understands_its_own_voice() {
    let data = PathBuf::from(std::env::var_os("BUDDY_TEST_DATA").unwrap());
    let ears = Parakeet::load(&models::RECOGNITION.folder(&data)).unwrap();
    let voice = Supertonic::load(&models::VOICE.folder(&data), 0, 1.0).unwrap();
    for (language, text) in [
        ("de", "Wo kann ich die Lautstärke ändern?"),
        ("en", "Where do I change the display settings?"),
    ] {
        let sound = voice.speak(text, language).await.unwrap();
        assert_eq!(ears.transcribe(sound).await.unwrap(), text);
    }
}
