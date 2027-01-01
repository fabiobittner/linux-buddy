//! Writes down what a recording says, one word per line with the second at which it begins. The
//! automatic test uses it to compare the voice with the drawings.
//!
//! `listen <data folder> <file with 16-bit samples> <samples per second>`

use std::path::Path;

use anyhow::{Context, Result};
use linux_buddy::{
    audio::Sound,
    speech::{models, offline::Parakeet},
};

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [data, file, rate] = arguments.as_slice() else {
        anyhow::bail!("listen <data folder> <file> <samples per second>");
    };
    let bytes = std::fs::read(file).context("could not read the recording")?;
    let samples = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    let ears = Parakeet::load(&models::RECOGNITION.folder(Path::new(data)))?;
    for (seconds, word) in ears.words(&Sound {
        rate: rate.parse()?,
        samples,
    })? {
        println!("{seconds:.2} {word}");
    }
    Ok(())
}
