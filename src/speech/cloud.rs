//! Optional paid speech services: AssemblyAI listens, ElevenLabs speaks. Used only when the
//! user switches to cloud speech, with the user's own keys.

use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;
use serde_json::json;

use super::{SpeechToText, TextToSpeech};
use crate::audio::Sound;

const ASSEMBLYAI: &str = "https://api.assemblyai.com";
const ELEVENLABS: &str = "https://api.elevenlabs.io";
const ELEVENLABS_MODEL: &str = "eleven_flash_v2_5";
/// Higher rates need a more expensive ElevenLabs plan.
const VOICE_RATE: u32 = 24_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// AssemblyAI allows 60 status requests a minute.
const POLL_PAUSE: Duration = Duration::from_millis(1_000);
const MAX_POLLS: usize = 60;

fn http_client() -> Result<Client> {
    Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("could not prepare the connection")
}

/// Turns an error status into a sentence that never contains the key.
fn check(response: Response, service: &str) -> Result<Response> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            bail!("{service} did not accept the API key, or the account has no credit")
        }
        StatusCode::PAYMENT_REQUIRED => bail!("your {service} credit is used up"),
        StatusCode::TOO_MANY_REQUESTS => bail!("{service} has too many requests right now"),
        status => bail!("{service} reported an error ({status})"),
    }
}

pub struct AssemblyAi {
    http: Client,
    key: String,
    base: String,
}

#[derive(Deserialize)]
struct Upload {
    upload_url: String,
}

#[derive(Deserialize)]
struct Transcript {
    id: String,
    status: String,
    text: Option<String>,
}

impl AssemblyAi {
    pub fn new(key: String) -> Result<Self> {
        Ok(Self {
            http: http_client()?,
            key,
            base: ASSEMBLYAI.into(),
        })
    }
}

#[async_trait]
impl SpeechToText for AssemblyAi {
    async fn transcribe(&self, recording: Sound) -> Result<String> {
        let upload: Upload = check(
            self.http
                .post(format!("{}/v2/upload", self.base))
                .header("authorization", &self.key)
                .body(wav(&recording))
                .send()
                .await
                .context("could not reach AssemblyAI")?,
            "AssemblyAI",
        )?
        .json()
        .await?;
        let mut transcript: Transcript = check(
            self.http
                .post(format!("{}/v2/transcript", self.base))
                .header("authorization", &self.key)
                .json(&json!({"audio_url": upload.upload_url, "language_detection": true}))
                .send()
                .await
                .context("could not reach AssemblyAI")?,
            "AssemblyAI",
        )?
        .json()
        .await?;
        for _ in 0..MAX_POLLS {
            match transcript.status.as_str() {
                "completed" => return Ok(transcript.text.unwrap_or_default().trim().to_owned()),
                "error" => bail!("AssemblyAI could not understand the recording"),
                _ => tokio::time::sleep(POLL_PAUSE).await,
            }
            transcript = check(
                self.http
                    .get(format!("{}/v2/transcript/{}", self.base, transcript.id))
                    .header("authorization", &self.key)
                    .send()
                    .await
                    .context("could not reach AssemblyAI")?,
                "AssemblyAI",
            )?
            .json()
            .await?;
        }
        bail!("AssemblyAI took too long")
    }
}

/// Wraps the samples in the smallest possible WAV header.
fn wav(sound: &Sound) -> Vec<u8> {
    let data_bytes = (sound.samples.len() * 2) as u32;
    let mut file = Vec::with_capacity(44 + sound.samples.len() * 2);
    file.extend(b"RIFF");
    file.extend((36 + data_bytes).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes()); // uncompressed
    file.extend(1_u16.to_le_bytes()); // one channel
    file.extend(sound.rate.to_le_bytes());
    file.extend((sound.rate * 2).to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(data_bytes.to_le_bytes());
    file.extend(sound.samples.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}

pub struct ElevenLabs {
    http: Client,
    key: String,
    voice: String,
    base: String,
}

impl ElevenLabs {
    pub fn new(key: String, voice: String) -> Result<Self> {
        ensure!(
            !voice.is_empty() && voice.bytes().all(|b| b.is_ascii_alphanumeric()),
            "the ElevenLabs voice ID may only contain letters and digits"
        );
        Ok(Self {
            http: http_client()?,
            key,
            voice,
            base: ELEVENLABS.into(),
        })
    }
}

#[async_trait]
impl TextToSpeech for ElevenLabs {
    async fn speak(&self, text: &str, language: &str) -> Result<Sound> {
        let bytes = check(
            self.http
                .post(format!(
                    "{}/v1/text-to-speech/{}/stream",
                    self.base, self.voice
                ))
                .query(&[("output_format", format!("pcm_{VOICE_RATE}"))])
                .header("xi-api-key", &self.key)
                .json(&json!({
                    "text": text, "model_id": ELEVENLABS_MODEL, "language_code": language,
                }))
                .send()
                .await
                .context("could not reach ElevenLabs")?,
            "ElevenLabs",
        )?
        .bytes()
        .await?;
        let samples = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        Ok(Sound {
            rate: VOICE_RATE,
            samples,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::mpsc,
    };

    /// Answers one request after the other and reports what was asked.
    async fn serve(answers: Vec<(u16, Vec<u8>)>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (sender, receiver) = mpsc::channel(8);
        tokio::spawn(async move {
            for (status, body) in answers {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut chunk = [0; 4096];
                loop {
                    let count = socket.read(&mut chunk).await.unwrap();
                    request.extend(&chunk[..count]);
                    let text = String::from_utf8_lossy(&request).to_lowercase();
                    let Some((head, _)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length: usize = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .map_or(0, |value| value.parse().unwrap());
                    let head_bytes = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    if request.len() >= head_bytes + length {
                        break;
                    }
                }
                sender
                    .send(String::from_utf8_lossy(&request).into_owned())
                    .await
                    .unwrap();
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        (base, receiver)
    }

    fn recording() -> Sound {
        Sound {
            rate: 16_000,
            samples: vec![1, -1],
        }
    }

    #[tokio::test]
    async fn assemblyai_uploads_submits_and_waits() {
        let (base, mut requests) = serve(vec![
            (200, br#"{"upload_url":"https://cdn/a"}"#.to_vec()),
            (200, br#"{"id":"7","status":"queued","text":null}"#.to_vec()),
            (
                200,
                br#"{"id":"7","status":"completed","text":" Hallo. "}"#.to_vec(),
            ),
        ])
        .await;
        let service = AssemblyAi {
            base,
            ..AssemblyAi::new("secret".into()).unwrap()
        };
        assert_eq!(service.transcribe(recording()).await.unwrap(), "Hallo.");
        assert!(
            requests
                .recv()
                .await
                .unwrap()
                .starts_with("POST /v2/upload")
        );
        assert!(
            requests
                .recv()
                .await
                .unwrap()
                .contains(r#""audio_url":"https://cdn/a""#)
        );
        assert!(
            requests
                .recv()
                .await
                .unwrap()
                .starts_with("GET /v2/transcript/7")
        );
    }

    #[tokio::test]
    async fn elevenlabs_returns_sound_in_the_requested_language() {
        let (base, mut requests) = serve(vec![(200, vec![1, 0, 255, 255])]).await;
        let service = ElevenLabs {
            base,
            ..ElevenLabs::new("secret".into(), "abc1".into()).unwrap()
        };
        let sound = service.speak("Hallo", "de").await.unwrap();
        assert_eq!(
            sound,
            Sound {
                rate: VOICE_RATE,
                samples: vec![1, -1]
            }
        );
        let request = requests.recv().await.unwrap();
        assert!(request.starts_with("POST /v1/text-to-speech/abc1/stream?output_format=pcm_24000"));
        assert!(request.contains(r#""language_code":"de""#));
    }

    #[tokio::test]
    async fn errors_never_contain_the_key() {
        let (base, _requests) = serve(vec![(401, b"secret".to_vec())]).await;
        let service = AssemblyAi {
            base,
            ..AssemblyAi::new("secret".into()).unwrap()
        };
        let error = format!("{:?}", service.transcribe(recording()).await.unwrap_err());
        assert!(
            error.contains("API key") && !error.contains("secret"),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_voice_that_would_change_the_address() {
        assert!(ElevenLabs::new("key".into(), "../v2/x".into()).is_err());
    }

    #[test]
    fn writes_a_valid_wav_header() {
        let file = wav(&recording());
        assert_eq!(file.len(), 48);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(file[4..8], 40_u32.to_le_bytes());
        assert_eq!(file[40..44], 4_u32.to_le_bytes());
    }
}
