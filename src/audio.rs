//! Microphone and loudspeaker, through PipeWire's own `pw-cat` program.

use std::{process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    sync::{mpsc, watch},
    task::JoinHandle,
};

/// Speech recognition expects 16,000 samples a second.
pub const RECORDING_RATE: u32 = 16_000;

/// One channel of sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub rate: u32,
    pub samples: Vec<i16>,
}

impl Sound {
    pub fn length(&self) -> Duration {
        Duration::from_secs_f64(self.samples.len() as f64 / f64::from(self.rate.max(1)))
    }
}

#[async_trait]
pub trait AudioDevice: Send + Sync {
    async fn record(&self) -> Result<Box<dyn Recording>>;
    /// Plays everything that arrives, without gaps, and returns once it has been heard.
    async fn play(&self, sounds: mpsc::Receiver<Sound>) -> Result<()>;
}

/// A running recording. Dropping it stops the microphone.
#[async_trait]
pub trait Recording: Send + Sync {
    async fn stop(self: Box<Self>) -> Result<Sound>;
    /// For how long nobody has spoken.
    fn quiet(&self) -> Duration;
    /// How loud the voice is, from 0 to 1, whenever new sound arrives.
    fn loudness(&self) -> watch::Receiver<f64>;
}

pub struct PipeWire;

fn pw_cat(direction: &str, role: &str, rate: u32) -> Command {
    let mut command = Command::new("pw-cat");
    command
        .args([direction, "--raw", "--format", "s16", "--channels", "1"])
        .args([
            "--rate",
            &rate.to_string(),
            "--media-role",
            role,
            "--latency",
            "40ms",
            "-",
        ])
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

#[async_trait]
impl AudioDevice for PipeWire {
    async fn record(&self) -> Result<Box<dyn Recording>> {
        let mut process = pw_cat("--record", "Communication", RECORDING_RATE)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .context("could not start pw-cat to listen to the microphone")?;
        let mut output = process.stdout.take().context("pw-cat has no output")?;
        let (quiet, heard_quiet) = watch::channel(Duration::ZERO);
        let (loudness, heard_loudness) = watch::channel(0.0);
        let reader = tokio::spawn(async move {
            let mut bytes = Vec::new();
            let mut silence = Silence::default();
            let mut checked = 0;
            let mut meter = Meter::default();
            let mut measured = 0;
            while output.read_buf(&mut bytes).await? > 0 {
                while let Some(part) = bytes.get(checked..checked + 2 * SILENCE_PART) {
                    silence.hear(&from_bytes(part));
                    checked += part.len();
                }
                quiet.send_replace(silence.length());
                // pw-cat hands over several parts at once. The loudest one shows the voice best.
                let mut loudest: Option<f64> = None;
                while let Some(part) = bytes.get(measured..measured + 2 * METER_PART) {
                    let now = meter.hear(&from_bytes(part));
                    loudest = Some(loudest.map_or(now, |before| before.max(now)));
                    measured += part.len();
                }
                if let Some(loudest) = loudest {
                    loudness.send_replace(loudest);
                }
            }
            Ok(bytes)
        });
        Ok(Box::new(PipeWireRecording {
            process,
            reader,
            quiet: heard_quiet,
            loudness: heard_loudness,
        }))
    }

    async fn play(&self, mut sounds: mpsc::Receiver<Sound>) -> Result<()> {
        let Some(first) = sounds.recv().await else {
            return Ok(());
        };
        let rate = first.rate;
        let mut process = pw_cat("--playback", "Communication", rate)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .context("could not start pw-cat to play the answer")?;
        let mut input = process.stdin.take().context("pw-cat has no input")?;
        let mut next = Some(first);
        while let Some(sound) = next {
            ensure!(sound.rate == rate, "the voice changed its sample rate");
            input
                .write_all(&to_bytes(&sound.samples))
                .await
                .context("playback stopped")?;
            next = sounds.recv().await;
        }
        drop(input);
        let status = process.wait().await?;
        ensure!(
            status.success(),
            "the answer could not be played. Is a loudspeaker connected?"
        );
        Ok(())
    }
}

struct PipeWireRecording {
    process: Child,
    reader: JoinHandle<std::io::Result<Vec<u8>>>,
    quiet: watch::Receiver<Duration>,
    loudness: watch::Receiver<f64>,
}

#[async_trait]
impl Recording for PipeWireRecording {
    async fn stop(mut self: Box<Self>) -> Result<Sound> {
        if let Some(status) = self.process.try_wait()? {
            anyhow::bail!("the microphone could not be opened ({status})");
        }
        self.process
            .kill()
            .await
            .context("could not stop the recording")?;
        let bytes = self.reader.await?.context("could not read the recording")?;
        Ok(Sound {
            rate: RECORDING_RATE,
            samples: from_bytes(&bytes),
        })
    }

    fn quiet(&self) -> Duration {
        *self.quiet.borrow()
    }

    fn loudness(&self) -> watch::Receiver<f64> {
        self.loudness.clone()
    }
}

/// Samples that are judged together: a tenth of a second.
const SILENCE_PART: usize = RECORDING_RATE as usize / 10;
/// Speech is at least this much louder than the room.
const SPEECH_OVER_ROOM: f64 = 3.0;
/// Loudness of a very quiet room. Some microphones deliver nothing at all between words.
const QUIET_ROOM: f64 = 20.0;

/// Tells how long nobody has spoken. The quietest moment so far shows how loud the room is.
#[derive(Default)]
struct Silence {
    room: Option<f64>,
    parts: u32,
}

impl Silence {
    fn hear(&mut self, samples: &[i16]) {
        let loudness = average(samples).max(QUIET_ROOM);
        let room = self.room.map_or(loudness, |room| room.min(loudness));
        self.room = Some(room);
        self.parts = if loudness > room * SPEECH_OVER_ROOM {
            0
        } else {
            self.parts + 1
        };
    }

    fn length(&self) -> Duration {
        Duration::from_millis(100) * self.parts
    }
}

/// Samples that are measured together: 40 milliseconds.
const METER_PART: usize = RECORDING_RATE as usize / 25;
/// A loud voice is this many decibels above the room.
const LOUD_VOICE: f64 = 32.0;
/// How much louder the room is taken to be with each part, until something quieter shows that it
/// isn't.
const ROOM_GROWTH: f64 = 1.006;

/// Measures the voice for the display. It leaves out the noise of the room, such as a fan.
#[derive(Default)]
struct Meter {
    room: Option<f64>,
}

impl Meter {
    fn hear(&mut self, samples: &[i16]) -> f64 {
        let average = average(samples);
        // Some microphones begin with nothing at all, which says nothing about the room.
        if average == 0.0 {
            return 0.0;
        }
        let loudness = average.max(QUIET_ROOM);
        let room = self
            .room
            .map_or(loudness, |room| (room * ROOM_GROWTH).min(loudness));
        self.room = Some(room);
        (20.0 * (loudness / room).log10() / LOUD_VOICE).clamp(0.0, 1.0)
    }
}

/// The root of the mean square.
fn average(samples: &[i16]) -> f64 {
    let power: f64 = samples.iter().map(|&s| f64::from(s).powi(2)).sum();
    (power / samples.len().max(1) as f64).sqrt()
}

fn to_bytes(samples: &[i16]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect()
}

fn from_bytes(bytes: &[u8]) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect()
}

/// Converts the speech engine's samples, which run from -1 to 1.
pub fn from_floats(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
        .collect()
}

pub fn to_floats(samples: &[i16]) -> Vec<f32> {
    samples.iter().map(|&s| f32::from(s) / 32_768.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[test]
    fn bytes_survive_a_round_trip_and_half_samples_are_dropped() {
        let samples = [0, 1, -1, i16::MAX, i16::MIN];
        let mut bytes = to_bytes(&samples);
        bytes.push(9);
        assert_eq!(from_bytes(&bytes), samples);
    }

    #[rstest]
    #[case::quiet_room(0)]
    #[case::fan(900)]
    fn silence_starts_after_the_last_word(#[case] room: i16) {
        let mut silence = Silence::default();
        let mut hear = |loudness: i16, parts: usize| {
            for _ in 0..parts {
                silence.hear(&[loudness, -loudness]);
            }
            silence.length()
        };
        assert_eq!(hear(room, 5), Duration::from_millis(500));
        assert_eq!(hear(6000, 20), Duration::ZERO);
        assert_eq!(hear(room, 30), Duration::from_secs(3));
        assert_eq!(hear(6000, 1), Duration::ZERO);
    }

    #[rstest]
    #[case::quiet_room(20)]
    #[case::fan(600)]
    fn meter_shows_the_voice_but_not_the_room(#[case] room: i16) {
        let mut meter = Meter::default();
        assert_eq!(meter.hear(&[0, 0]), 0.0);
        let hear = |meter: &mut Meter, loudness: i16| meter.hear(&[loudness, -loudness]);
        assert_eq!(hear(&mut meter, room), 0.0);
        let quiet_voice = hear(&mut meter, room * 5);
        let loud_voice = hear(&mut meter, room * 20);
        assert!(0.3 < quiet_voice && quiet_voice < loud_voice && loud_voice <= 1.0);
        assert_eq!(hear(&mut meter, room), 0.0);
    }

    #[test]
    fn loud_samples_are_limited_instead_of_wrapping() {
        assert_eq!(
            from_floats(&[2.0, -2.0, 0.0, f32::NAN]),
            [32767, -32767, 0, 0]
        );
        assert_eq!(to_floats(&[i16::MIN, 0]), [-1.0, 0.0]);
    }
}
