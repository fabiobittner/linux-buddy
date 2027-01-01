//! Writes sentences as sound files, with the voice that Linux Buddy already has. The automatic test
//! uses them as the person who asks.
//!
//! `speak <data folder> <output folder>` reads lines like `volume|en|Where is the sound?`.

use std::{io::BufRead as _, path::Path};

use anyhow::{Context, Result};
use linux_buddy::speech::{TextToSpeech as _, models, offline::Supertonic};

/// Another voice than the one that answers.
const VOICE: u8 = 3;

#[tokio::main]
async fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let data = arguments.next().context("where are the speech models?")?;
    let output = arguments.next().context("where do the files go?")?;
    let voice = Supertonic::load(&models::VOICE.folder(Path::new(&data)), VOICE, 1.0)?;
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let mut parts = line.splitn(3, '|');
        let mut next = || {
            parts
                .next()
                .context("a line needs a name, a language and a text")
        };
        let (name, language, text) = (next()?, next()?, next()?);
        let sound = voice.speak(text, language).await?;
        let samples: Vec<u8> = sound
            .samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        std::fs::write(
            Path::new(&output).join(format!("{name}-{}.raw", sound.rate)),
            samples,
        )?;
    }
    Ok(())
}
