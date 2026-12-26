//! Connects the window, the settings and the conversation. Runs beside the user interface.

use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::mpsc;

use crate::{
    answer::Claude,
    audio::PipeWire,
    config::{Config, SpeechMode, config_file, data_dir},
    desktop::{Desktop, gnome::Gnome},
    secrets::{self, Service},
    session::{Command, Event, Parts, Session},
    speech::{
        SpeechToText, TextToSpeech,
        cloud::{AssemblyAi, ElevenLabs},
        models,
        offline::{Parakeet, Supertonic},
    },
};

/// What the window asks for.
pub enum Request {
    InstallModels,
    SaveKey(Service, String),
    AllowScreenshots,
    SetUpShortcut,
    SetSpeech(SpeechMode),
    Conversation(Command),
}

/// What the window shows.
#[derive(Debug)]
pub enum Update {
    Status(Status),
    /// From 0 to 1.
    Download(f64),
    ScreenshotsAllowed,
    /// The key, as the desktop describes it.
    Shortcut(String),
    Conversation(Event),
    Problem(String),
}

/// What is ready, and what the user still has to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub speech: SpeechMode,
    pub has_models: bool,
    pub has_claude_key: bool,
    pub is_ready: bool,
}

struct Backend {
    gnome: Arc<Gnome>,
    config: Config,
    session: mpsc::Sender<Command>,
    updates: async_channel::Sender<Update>,
    has_shortcut: bool,
}

/// Runs until the window drops its end of `requests`.
pub async fn run(mut requests: mpsc::Receiver<Request>, updates: async_channel::Sender<Update>) {
    let mut backend = match Backend::start(updates.clone()).await {
        Ok(backend) => backend,
        Err(error) => {
            tracing::error!("{error:#}");
            report(&updates, Update::Problem(format!("{error:#}"))).await;
            return;
        }
    };
    while let Some(request) = requests.recv().await {
        if let Err(error) = backend.handle(request).await {
            tracing::warn!("{error:#}");
            report(&updates, Update::Problem(format!("{error:#}"))).await;
        }
    }
}

async fn report(updates: &async_channel::Sender<Update>, update: Update) {
    if updates.send(update).await.is_err() {
        tracing::debug!("the window is gone");
    }
}

impl Backend {
    async fn start(updates: async_channel::Sender<Update>) -> Result<Self> {
        let config = Config::load(&config_file())?;
        let gnome = Arc::new(
            Gnome::connect().await.context("Linux Buddy could not connect to the GNOME desktop")?,
        );
        let (events_in, mut events_out) = mpsc::channel(64);
        let (session, commands) = mpsc::channel(16);
        tokio::spawn(Session::new(events_in).run(commands));
        let forward = updates.clone();
        tokio::spawn(async move {
            while let Some(event) = events_out.recv().await {
                report(&forward, Update::Conversation(event)).await;
            }
        });

        let mut backend = Self { gnome, config, session, updates, has_shortcut: false };
        if let Err(error) = backend.gnome.start_overlay().await {
            report(&backend.updates, Update::Problem(format!("{error:#}"))).await;
        }
        if backend.gnome.may_take_screenshots().await {
            report(&backend.updates, Update::ScreenshotsAllowed).await;
        }
        if let Err(error) = backend.refresh().await {
            report(&backend.updates, Update::Problem(format!("{error:#}"))).await;
        }
        Ok(backend)
    }

    async fn handle(&mut self, request: Request) -> Result<()> {
        match request {
            Request::InstallModels => {
                let updates = self.updates.clone();
                models::install_missing(&data_dir(), move |share| {
                    // A skipped step does no harm, so a full queue is not a problem.
                    drop(updates.try_send(Update::Download(share)));
                })
                .await?;
                self.refresh().await
            }
            Request::SaveKey(service, key) => {
                secrets::save(service, key.trim()).await?;
                self.refresh().await
            }
            Request::AllowScreenshots => {
                self.gnome.capture().await?;
                report(&self.updates, Update::ScreenshotsAllowed).await;
                Ok(())
            }
            Request::SetUpShortcut => self.set_up_shortcut().await,
            Request::SetSpeech(speech) => {
                if speech == self.config.speech {
                    return Ok(());
                }
                self.config.speech = speech;
                self.config.save(&config_file())?;
                self.refresh().await
            }
            Request::Conversation(command) => {
                self.session.send(command).await.ok().context("the conversation stopped")
            }
        }
    }

    async fn set_up_shortcut(&mut self) -> Result<()> {
        if self.has_shortcut {
            return Ok(());
        }
        let key =
            self.gnome.listen_for_shortcut(&self.config.shortcut, self.session.clone()).await?;
        self.has_shortcut = true;
        report(&self.updates, Update::Shortcut(key)).await;
        Ok(())
    }

    /// Looks at what is set up, and starts the conversation once everything is there.
    async fn refresh(&mut self) -> Result<()> {
        let data = data_dir();
        let has_models =
            models::RECOGNITION.is_installed(&data) && models::VOICE.is_installed(&data);
        let claude_key = secrets::load(Service::Claude).await;
        let mut status = Status {
            speech: self.config.speech,
            has_models,
            has_claude_key: matches!(claude_key, Ok(Some(_))),
            is_ready: false,
        };
        report(&self.updates, Update::Status(status.clone())).await;
        let Some(key) = claude_key? else {
            return Ok(());
        };
        if self.config.speech == SpeechMode::Offline && !has_models {
            return Ok(());
        }
        let (ears, voice) = self.speech().await?;
        let parts = Parts {
            desktop: Arc::clone(&self.gnome) as Arc<dyn Desktop>,
            audio: Arc::new(PipeWire),
            ears,
            brain: Arc::new(Claude::with_key(&key, self.config.claude_model.as_str())?),
            voice,
        };
        self.session.send(Command::Use(Arc::new(parts))).await.ok().context("no conversation")?;
        status.is_ready = true;
        report(&self.updates, Update::Status(status)).await;
        self.set_up_shortcut().await
    }

    /// Never falls back from one mode to the other: cloud speech costs money, and offline speech
    /// is what keeps recordings on this computer.
    async fn speech(&self) -> Result<(Arc<dyn SpeechToText>, Arc<dyn TextToSpeech>)> {
        match self.config.speech {
            SpeechMode::Offline => {
                let voice = self.config.offline_voice;
                tokio::task::spawn_blocking(move || {
                    let data = data_dir();
                    let ears = Parakeet::load(&models::RECOGNITION.folder(&data))?;
                    let voice = Supertonic::load(&models::VOICE.folder(&data), voice)?;
                    Ok((Arc::new(ears) as Arc<dyn SpeechToText>, Arc::new(voice) as _))
                })
                .await?
            }
            SpeechMode::Cloud => {
                let key = async |service: Service| {
                    secrets::load(service)
                        .await?
                        .with_context(|| format!("Cloud speech needs your {} key.", service.name()))
                };
                let voice = self
                    .config
                    .elevenlabs_voice
                    .clone()
                    .context("Cloud speech needs an ElevenLabs voice ID in config.toml.")?;
                Ok((
                    Arc::new(AssemblyAi::new(key(Service::AssemblyAi).await?)?),
                    Arc::new(ElevenLabs::new(key(Service::ElevenLabs).await?, voice)?),
                ))
            }
        }
    }
}
