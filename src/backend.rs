//! Connects the window, the settings and the conversation. Runs beside the user interface.

use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::mpsc;

use crate::{
    answer::Claude,
    audio::{AudioDevice, PipeWire},
    autostart::{self, autostart_file},
    config::{Config, SpeechMode, config_file, data_dir},
    desktop::{
        Desktop,
        gnome::{Gnome, Keys, Shortcuts},
    },
    secrets::{self, Service},
    session::{Command, Event, Parts, Session},
    speech::{
        SpeechToText, TextToSpeech,
        cloud::{AssemblyAi, ElevenLabs},
        models,
        offline::{Parakeet, Supertonic},
    },
    usage::{Spent, Summary, UsageLog, today, usage_file},
};

const VOICE_SAMPLE: &str = "Hello, this is how I sound now.";

/// What the window asks for.
pub enum Request {
    InstallModels,
    SaveKey(Service, String),
    AllowScreenshots,
    SetUpShortcut,
    ChangeShortcuts,
    Change(Change),
    StartAtLogin(bool),
    ShowUsage,
    Conversation(Command),
}

/// A setting that the user picked.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Speech(SpeechMode),
    Captions(bool),
    Model(String),
    Voice(u8),
    Speed(f32),
}

impl Change {
    fn apply(self, config: &mut Config) {
        match self {
            Self::Speech(speech) => config.speech = speech,
            Self::Captions(captions) => config.captions = captions,
            Self::Model(model) => config.claude_model = model,
            Self::Voice(voice) => config.offline_voice = voice,
            Self::Speed(speed) => config.speaking_speed = speed,
        }
    }

    /// Whether the user wants to hear what they picked.
    fn is_audible(&self) -> bool {
        matches!(self, Self::Voice(_) | Self::Speed(_))
    }
}

/// What the window shows.
#[derive(Debug)]
pub enum Update {
    Status(Status),
    /// From 0 to 1.
    Download(f64),
    ScreenshotsAllowed,
    Shortcuts(Keys),
    Usage(Summary),
    Conversation(Event),
    Problem(String),
}

/// What is ready, and what the user still has to do.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub config: Config,
    pub starts_at_login: bool,
    pub has_models: bool,
    pub has_claude_key: bool,
    pub is_ready: bool,
}

/// The loaded speech engines. Loading takes seconds, so they are kept until their settings change.
struct Engines {
    config: Config,
    ears: Arc<dyn SpeechToText>,
    voice: Arc<dyn TextToSpeech>,
}

struct Backend {
    gnome: Arc<Gnome>,
    config: Config,
    session: mpsc::Sender<Command>,
    updates: async_channel::Sender<Update>,
    shortcuts: Option<Shortcuts>,
    engines: Option<Engines>,
    usage: UsageLog,
    reports: mpsc::UnboundedSender<Spent>,
}

/// Runs until the window drops its end of `requests`.
pub async fn run(mut requests: mpsc::Receiver<Request>, updates: async_channel::Sender<Update>) {
    let (reports, mut spent) = mpsc::unbounded_channel();
    let mut backend = match Backend::start(updates.clone(), reports).await {
        Ok(backend) => backend,
        Err(error) => {
            tracing::error!("{error:#}");
            report(&updates, Update::Problem(format!("{error:#}"))).await;
            return;
        }
    };
    loop {
        let result = tokio::select! {
            request = requests.recv() => match request {
                Some(request) => backend.handle(request).await,
                None => break,
            },
            Some(spent) = spent.recv() => backend.count(&spent).await,
        };
        if let Err(error) = result {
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
    async fn start(
        updates: async_channel::Sender<Update>,
        reports: mpsc::UnboundedSender<Spent>,
    ) -> Result<Self> {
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

        let mut backend = Self {
            gnome,
            config,
            session,
            updates,
            shortcuts: None,
            engines: None,
            usage: UsageLog::load(&usage_file()),
            reports,
        };
        backend.show_usage().await;
        if let Err(error) = backend.gnome.start_overlay().await {
            report(&backend.updates, Update::Problem(format!("{error:#}"))).await;
        }
        if let Err(error) = backend.gnome.listen_for_suggestions(backend.session.clone()).await {
            tracing::warn!("suggestions can't be clicked: {error:#}");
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
                if service != Service::Claude {
                    self.engines = None;
                }
                self.refresh().await
            }
            Request::AllowScreenshots => {
                self.gnome.capture().await?;
                report(&self.updates, Update::ScreenshotsAllowed).await;
                Ok(())
            }
            Request::SetUpShortcut => self.set_up_shortcut().await,
            Request::ChangeShortcuts => match &self.shortcuts {
                Some(shortcuts) => shortcuts.change().await,
                None => self.set_up_shortcut().await,
            },
            Request::Change(change) => {
                let mut config = self.config.clone();
                let is_audible = change.is_audible();
                change.apply(&mut config);
                if config == self.config {
                    return Ok(());
                }
                config.save(&config_file())?;
                self.config = config;
                self.refresh().await?;
                if is_audible { self.play_sample().await } else { Ok(()) }
            }
            Request::StartAtLogin(is_on) => {
                autostart::set(&autostart_file(), is_on)?;
                Ok(())
            }
            Request::ShowUsage => {
                self.show_usage().await;
                Ok(())
            }
            Request::Conversation(command) => {
                self.session.send(command).await.ok().context("the conversation stopped")
            }
        }
    }

    async fn count(&mut self, spent: &Spent) -> Result<()> {
        self.usage.add(&today(), spent);
        self.show_usage().await;
        self.usage.save(&usage_file())
    }

    async fn show_usage(&self) {
        report(&self.updates, Update::Usage(self.usage.summary(&today()))).await;
    }

    /// Lets the user hear the voice that they picked.
    async fn play_sample(&self) -> Result<()> {
        let Some(engines) = &self.engines else {
            return Ok(());
        };
        let sound = engines.voice.speak(VOICE_SAMPLE, "en").await?;
        let (sounds, playing) = mpsc::channel(1);
        sounds.send(sound).await.ok().context("the sound was lost")?;
        drop(sounds);
        PipeWire.play(playing).await
    }

    async fn set_up_shortcut(&mut self) -> Result<()> {
        if self.shortcuts.is_some() {
            return Ok(());
        }
        let Config { shortcut, dictation_shortcut, .. } = &self.config;
        let updates = self.updates.clone();
        let shortcuts = self
            .gnome
            .listen_for_shortcuts(shortcut, dictation_shortcut, self.session.clone(), move |keys| {
                if updates.try_send(Update::Shortcuts(keys)).is_err() {
                    tracing::warn!("the window does not show the new keys");
                }
            })
            .await?;
        self.shortcuts = Some(shortcuts);
        Ok(())
    }

    /// Looks at what is set up, and starts the conversation once everything is there.
    async fn refresh(&mut self) -> Result<()> {
        let data = data_dir();
        let has_models =
            models::RECOGNITION.is_installed(&data) && models::VOICE.is_installed(&data);
        let claude_key = secrets::load(Service::Claude).await;
        let mut status = Status {
            config: self.config.clone(),
            starts_at_login: autostart_file().exists(),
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
        let (ears, voice) = self.engines().await?;
        let parts = Parts {
            desktop: Arc::clone(&self.gnome) as Arc<dyn Desktop>,
            audio: Arc::new(PipeWire),
            ears,
            brain: Arc::new(
                Claude::with_key(&key, self.config.claude_model.as_str())?
                    .reporting_to(self.reports.clone()),
            ),
            voice,
            has_captions: self.config.captions,
        };
        self.session.send(Command::Use(Arc::new(parts))).await.ok().context("no conversation")?;
        status.is_ready = true;
        report(&self.updates, Update::Status(status)).await;
        self.set_up_shortcut().await
    }

    async fn engines(&mut self) -> Result<(Arc<dyn SpeechToText>, Arc<dyn TextToSpeech>)> {
        let is_current = self.engines.as_ref().is_some_and(|engines| {
            let (old, new) = (&engines.config, &self.config);
            (old.speech, old.offline_voice, old.speaking_speed, &old.elevenlabs_voice)
                == (new.speech, new.offline_voice, new.speaking_speed, &new.elevenlabs_voice)
        });
        if !is_current {
            let (ears, voice) = self.speech().await?;
            self.engines = Some(Engines { config: self.config.clone(), ears, voice });
        }
        let engines = self.engines.as_ref().context("the speech engines are missing")?;
        Ok((Arc::clone(&engines.ears), Arc::clone(&engines.voice)))
    }

    /// Never falls back from one mode to the other: cloud speech costs money, and offline speech
    /// is what keeps recordings on this computer.
    async fn speech(&self) -> Result<(Arc<dyn SpeechToText>, Arc<dyn TextToSpeech>)> {
        match self.config.speech {
            SpeechMode::Offline => {
                let Config { offline_voice: voice, speaking_speed: speed, .. } = self.config;
                tokio::task::spawn_blocking(move || {
                    let data = data_dir();
                    let ears = Parakeet::load(&models::RECOGNITION.folder(&data))?;
                    let voice = Supertonic::load(&models::VOICE.folder(&data), voice, speed)?;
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
