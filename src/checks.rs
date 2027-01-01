//! Finds out what works and what does not, for the check in the settings.

use std::time::Duration;

use anyhow::{Result, ensure};

use crate::audio::{AudioDevice, PipeWire, Sound};

const LISTENING_TIME: Duration = Duration::from_millis(1_200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Extension,
    Microphone,
    Screenshots,
    Speech,
    Claude,
}

impl Check {
    pub const ALL: [Self; 5] = [
        Self::Extension,
        Self::Microphone,
        Self::Screenshots,
        Self::Speech,
        Self::Claude,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Extension => "Arrow and drawings",
            Self::Microphone => "Microphone",
            Self::Screenshots => "Screenshots",
            Self::Speech => "Speech",
            Self::Claude => "Claude",
        }
    }
}

/// Listens for a moment. The recording is thrown away.
pub async fn check_microphone() -> Result<()> {
    let recording = PipeWire.record().await?;
    tokio::time::sleep(LISTENING_TIME).await;
    ensure_sound(&recording.stop().await?)
}

/// Even in a quiet room, a working microphone never delivers perfect silence.
fn ensure_sound(sound: &Sound) -> Result<()> {
    ensure!(
        sound.samples.iter().any(|sample| *sample != 0),
        "No sound arrives. Is the microphone muted or unplugged?"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case(vec![], false)]
    #[case(vec![0, 0, 0], false)]
    #[case(vec![0, -3, 2], true)]
    fn tells_a_muted_microphone_from_a_quiet_room(#[case] samples: Vec<i16>, #[case] works: bool) {
        assert_eq!(
            ensure_sound(&Sound {
                rate: 16_000,
                samples
            })
            .is_ok(),
            works
        );
    }
}
