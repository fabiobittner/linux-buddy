//! Connects the window, the settings and the conversation. Runs beside the user interface.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use tokio::{sync::mpsc, task::JoinHandle};

use crate::{
    answer::{AnswerError, Claude, Exchange, Style},
    audio::{AudioDevice, PipeWire},
    autostart::{self, autostart_file},
    checks::{Check, check_microphone},
    config::{Config, SpeechMode, config_file, data_dir},
    desktop::{
        Desktop,
        gnome::{Gnome, Keys, MenuChoice, Shortcuts},
    },
    drawing::Cue,
    greeting::FAREWELL,
    history::{History, history_file, now},
    look::Look,
    secrets::{self, Service},
    selftest::{self, Bench, ClaudeBench},
    session::{Command, Event, PRESSED, Parts, SCROLLED, STEP_DONE, Session, TYPED, WAITED},
    speech::{
        SpeechToText, TextToSpeech,
        cloud::{AssemblyAi, ElevenLabs},
        models,
        offline::{Parakeet, Supertonic},
        on_demand::OnDemand,
    },
    timing::Times,
    usage::{Budget, Spent, Summary, UsageLog, is_getting_close, today, usage_file},
};

/// Languages to choose from for the answers. The code is stored in the settings.
pub const LANGUAGES: [(&str, &str); 8] = [
    ("en", "English"),
    ("de", "German"),
    ("fr", "French"),
    ("it", "Italian"),
    ("es", "Spanish"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
];
/// How many questions the menu in the top bar lists.
const RECENT: usize = 3;
const VOICE_SAMPLE: &str = "Hello, this is how I sound now.";

/// What the window asks for.
pub enum Request {
    InstallModels,
    SaveKey(Service, String),
    /// The user says that the account with Anthropic has credit now.
    CheckCredit,
    AllowScreenshots,
    SetUpShortcut,
    ChangeShortcuts,
    Change(Change),
    StartAtLogin(bool),
    ShowUsage,
    ShowPicture(u64),
    ShowCommand(u64),
    ClearHistory,
    RunChecks,
    OpenSoundSettings,
    StartTest {
        with_claude: bool,
    },
    StopTest,
    SayGoodbye,
    Conversation(Command),
}

/// A setting that the user picked.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Speech(SpeechMode),
    Captions(bool),
    TypedAloud(bool),
    WholePages(bool),
    Model(String),
    Voice(u8),
    Speed(f32),
    AnswerStyle(String),
    AnswerLanguage(Option<String>),
    MonthlyLimit(Option<f64>),
    History(bool),
    Look(Look),
}

impl Change {
    fn apply(self, config: &mut Config) {
        match self {
            Self::Speech(speech) => config.speech = speech,
            Self::Captions(captions) => config.captions = captions,
            Self::TypedAloud(is_on) => config.typed_aloud = is_on,
            Self::WholePages(is_on) => config.whole_pages = is_on,
            Self::Model(model) => config.claude_model = model,
            Self::Voice(voice) => config.offline_voice = voice,
            Self::Speed(speed) => config.speaking_speed = speed,
            Self::AnswerStyle(style) => config.answer_style = style,
            Self::AnswerLanguage(language) => config.answer_language = language,
            Self::MonthlyLimit(limit) => config.monthly_limit = limit,
            Self::History(is_on) => config.history = is_on,
            Self::Look(look) => config.look = look,
        }
    }
}

/// What the window shows.
#[derive(Debug)]
pub enum Update {
    Status(Status),
    Key(KeyCheck),
    /// From 0 to 1.
    Download(f64),
    ScreenshotsAllowed,
    Shortcuts(Keys),
    /// The user pressed the key to type a question. Comes with what lets a window come to the
    /// front.
    Type(Option<String>),
    Usage(Summary),
    /// `None` means that it works.
    Checked(Check, Option<String>),
    /// Something to know that is not a problem yet.
    Notice(String),
    AnswerStyle(String),
    Test(selftest::Update),
    /// The user picked something from the menu in the top bar.
    Menu(MenuChoice),
    Conversation(Event),
    Problem(String),
}

/// How far the check of a Claude key is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyCheck {
    Running,
    Works,
    /// The key works and is saved, but nobody has paid for answers yet.
    LacksCredit,
    Failed(String),
}

/// What is ready, and what the user still has to do.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub config: Config,
    pub starts_at_login: bool,
    pub has_models: bool,
    pub has_claude_key: bool,
    pub lacks_credit: bool,
}

/// How long a check of a Claude key may take.
const KEY_CHECK_TIME: Duration = Duration::from_secs(20);

/// Answers of which the durations are kept, for the test report.
const REMEMBERED_TIMES: usize = 20;

/// Looks at the events on their way to the window.
#[derive(Default)]
struct Observer {
    /// Gets a copy of everything while a test runs.
    test: Option<mpsc::UnboundedSender<Event>>,
    recent: VecDeque<Times>,
}

impl Observer {
    /// Returns whether the event belongs to a test.
    fn see(&mut self, event: &Event) -> bool {
        if let Some(test) = &self.test {
            // A test that is over does not listen any more.
            test.send(event.clone()).ok();
            return true;
        }
        if let Event::Timed(times) = event {
            self.recent.push_back(times.clone());
            if self.recent.len() > REMEMBERED_TIMES {
                self.recent.pop_front();
            }
        }
        false
    }
}

/// The speech engines, kept until their settings change. The offline ones unload while not in use.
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
    budget: Arc<Budget>,
    style: Arc<Style>,
    history: History,
    observer: Arc<Mutex<Observer>>,
    parts: Option<Arc<Parts>>,
    keys: Arc<Mutex<Option<Keys>>>,
    test: Option<JoinHandle<()>>,
    /// Known once a key was checked. After a restart, the first question tells.
    lacks_credit: bool,
}

/// Runs until the window drops its end of `requests`.
pub async fn run(mut requests: mpsc::Receiver<Request>, updates: async_channel::Sender<Update>) {
    let (reports, mut spent) = mpsc::unbounded_channel();
    let (answers, mut answered) = mpsc::unbounded_channel();
    let mut backend = match Backend::start(updates.clone(), reports, answers).await {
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
            Some(exchange) = answered.recv() => backend.remember(exchange).await,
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

/// Without a connection, the client would try for minutes.
async fn in_time(check: impl Future<Output = Result<(), AnswerError>>) -> Result<(), AnswerError> {
    tokio::time::timeout(KEY_CHECK_TIME, check)
        .await
        .unwrap_or(Err(AnswerError::Unreachable))
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Puts the real Claude back, and lets no test answer leak into later questions.
async fn leave_test(session: &mpsc::Sender<Command>, observer: &Mutex<Observer>, real: Arc<Parts>) {
    for command in [Command::Cancel, Command::Use(real), Command::Forget] {
        if session.send(command).await.is_err() {
            tracing::warn!("the conversation stopped");
        }
    }
    lock(observer).test = None;
}

impl Backend {
    async fn start(
        updates: async_channel::Sender<Update>,
        reports: mpsc::UnboundedSender<Spent>,
        answers: mpsc::UnboundedSender<Exchange>,
    ) -> Result<Self> {
        let config = Config::load(&config_file())?;
        let gnome = Arc::new(
            Gnome::connect()
                .await
                .context("Cresco could not connect to the GNOME desktop")?,
        );
        let (events_in, mut events_out) = mpsc::channel(64);
        let (session, commands) = mpsc::channel(16);
        tokio::spawn(Session::new(events_in).run(commands));
        let forward = updates.clone();
        let observer = Arc::new(Mutex::new(Observer::default()));
        let observing = Arc::clone(&observer);
        tokio::spawn(async move {
            while let Some(event) = events_out.recv().await {
                let is_test = lock(&observing).see(&event);
                if let Event::Answered(exchange) = event {
                    if is_test {
                        continue;
                    }
                    if answers.send(exchange).is_err() {
                        break;
                    }
                    continue;
                }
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
            budget: Arc::default(),
            style: Arc::default(),
            history: History::load(history_file()),
            observer,
            parts: None,
            keys: Arc::default(),
            test: None,
            lacks_credit: false,
        };
        backend.style.set(&backend.config.answer_style);
        backend.show_usage().await;
        if let Err(error) = backend.gnome.start_overlay().await {
            report(&backend.updates, Update::Problem(format!("{error:#}"))).await;
        }
        backend.show_history().await;
        if let Err(error) = backend.gnome.set_look(&backend.config.look).await {
            tracing::warn!("{error:#}");
        }
        if let Err(error) = backend
            .gnome
            .listen_for_suggestions(backend.session.clone())
            .await
        {
            tracing::warn!("suggestions can't be clicked: {error:#}");
        }
        let menu = backend.updates.clone();
        let on_choice = move |choice| {
            if menu.try_send(Update::Menu(choice)).is_err() {
                tracing::warn!("the window does not react to the menu");
            }
        };
        if let Err(error) = backend.gnome.listen_to_menu(on_choice).await {
            tracing::warn!("the menu in the top bar does not work: {error:#}");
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
            Request::SaveKey(Service::Claude, key) => {
                report(&self.updates, Update::Key(KeyCheck::Running)).await;
                let result = self.connect_claude(key.trim()).await;
                self.finish_key_check(result).await
            }
            Request::SaveKey(service, key) => {
                secrets::save(service, key.trim()).await?;
                self.engines = None;
                self.refresh().await
            }
            Request::CheckCredit => {
                report(&self.updates, Update::Key(KeyCheck::Running)).await;
                let result = self.check_credit().await;
                self.finish_key_check(result).await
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
                change.clone().apply(&mut config);
                if config == self.config {
                    // Another click on the same voice repeats its sample.
                    return match change {
                        Change::Voice(_) => self.play_sample().await,
                        _ => Ok(()),
                    };
                }
                config.save(&config_file())?;
                self.config = config;
                match change {
                    Change::Look(look) => self.gnome.set_look(&look).await,
                    Change::MonthlyLimit(_) => {
                        self.show_usage().await;
                        Ok(())
                    }
                    Change::History(_) | Change::TypedAloud(_) => Ok(()),
                    Change::AnswerStyle(style) => {
                        self.style.set(&style);
                        report(&self.updates, Update::AnswerStyle(style)).await;
                        Ok(())
                    }
                    Change::Voice(_) | Change::Speed(_) => {
                        self.refresh().await?;
                        self.play_sample().await
                    }
                    _ => self.refresh().await,
                }
            }
            Request::StartAtLogin(is_on) => {
                autostart::set(&autostart_file(), is_on)?;
                Ok(())
            }
            Request::ShowUsage => {
                self.show_usage().await;
                Ok(())
            }
            Request::ShowPicture(id) => self.show_picture(id).await,
            Request::ShowCommand(id) => self.show_command(id).await,
            Request::ClearHistory => {
                self.history.clear()?;
                self.session
                    .send(Command::Forget)
                    .await
                    .ok()
                    .context("the conversation stopped")?;
                self.show_history().await;
                Ok(())
            }
            Request::RunChecks => {
                self.run_checks().await;
                Ok(())
            }
            Request::OpenSoundSettings => {
                tokio::process::Command::new("gnome-control-center")
                    .arg("sound")
                    .spawn()
                    .context("Please open the sound page in the GNOME settings.")?;
                Ok(())
            }
            Request::StartTest { with_claude } => {
                if let Err(error) = self.start_test(with_claude).await {
                    let problem = selftest::Update::Problem(format!("{error:#}"));
                    report(&self.updates, Update::Test(problem)).await;
                }
                Ok(())
            }
            Request::StopTest => self.stop_test().await,
            Request::SayGoodbye => {
                // Otherwise, the next sentence of an answer would replace the word.
                self.session
                    .send(Command::Cancel)
                    .await
                    .ok()
                    .context("the conversation stopped")?;
                self.gnome.caption(FAREWELL).await
            }
            Request::Conversation(command) => self
                .session
                .send(command)
                .await
                .ok()
                .context("the conversation stopped"),
        }
    }

    async fn count(&mut self, spent: &Spent) -> Result<()> {
        let day = today();
        let before = self.usage.summary(&day).month.dollars;
        self.usage.add(&day, spent);
        self.show_usage().await;
        let after = self.usage.summary(&day).month.dollars;
        let limit = self.config.monthly_limit;
        if is_getting_close(before, after, limit) {
            let limit = limit.unwrap_or_default();
            let notice = format!("You have used about ${after:.2} of your ${limit:.2} this month.");
            report(&self.updates, Update::Notice(notice)).await;
        }
        self.usage.save(&usage_file())
    }

    async fn show_usage(&self) {
        let day = today();
        let summary = self.usage.summary(&day);
        self.budget
            .update(&day, summary.month.dollars, self.config.monthly_limit);
        report(&self.updates, Update::Usage(summary)).await;
    }

    async fn remember(&mut self, mut exchange: Exchange) -> Result<()> {
        if !self.config.history {
            return Ok(());
        }
        match exchange.question.as_str() {
            STEP_DONE => "Next step".clone_into(&mut exchange.question),
            SCROLLED => "After scrolling".clone_into(&mut exchange.question),
            TYPED => "After typing".clone_into(&mut exchange.question),
            PRESSED => "After pressing a key".clone_into(&mut exchange.question),
            WAITED => "After waiting".clone_into(&mut exchange.question),
            _ => (),
        }
        self.history.add(exchange, now())?;
        self.show_history().await;
        Ok(())
    }

    async fn show_history(&self) {
        let newest: Vec<_> = self.history.entries().iter().rev().take(RECENT).collect();
        if let Err(error) = self.gnome.set_recent(&newest).await {
            tracing::warn!("{error:#}");
        }
    }

    async fn show_picture(&self, id: u64) -> Result<()> {
        let entry = self.history.find(id).context("this answer was deleted")?;
        for cue in entry.picture() {
            match cue {
                Cue::Board(title) => self.gnome.open_board(&title).await?,
                Cue::Draw(drawing) => self.gnome.draw(&drawing).await?,
                Cue::Point(_) | Cue::Command(_) => (),
            }
        }
        Ok(())
    }

    async fn show_command(&self, id: u64) -> Result<()> {
        let entry = self.history.find(id).context("this answer was deleted")?;
        let command = entry.command().context("this answer has no command")?;
        self.gnome.show_command(&command).await
    }

    async fn run_checks(&self) {
        for check in Check::ALL {
            let result = match check {
                Check::Extension => self.gnome.start_overlay().await,
                Check::Microphone => check_microphone().await,
                Check::Screenshots => self.check_screenshots().await,
                Check::Speech => self.check_speech(),
                Check::Claude => self.check_claude().await,
            };
            let problem = result.err().map(|error| format!("{error:#}"));
            report(&self.updates, Update::Checked(check, problem)).await;
        }
    }

    async fn check_screenshots(&self) -> Result<()> {
        ensure!(
            self.gnome.may_take_screenshots().await,
            "GNOME does not allow them yet."
        );
        Ok(())
    }

    fn check_speech(&self) -> Result<()> {
        ensure!(
            self.engines.is_some(),
            "The speech models or keys are missing."
        );
        Ok(())
    }

    async fn check_claude(&self) -> Result<()> {
        let key = secrets::load(Service::Claude)
            .await?
            .context("There is no API key yet.")?;
        ensure!(
            !self.budget.is_used_up(&today()),
            "Your monthly limit is used up."
        );
        Claude::with_key(&key, self.config.claude_model.as_str())?
            .check()
            .await?;
        Ok(())
    }

    /// Saves a key that works. One that does not is never stored, so the old one stays.
    async fn connect_claude(&mut self, key: &str) -> Result<()> {
        let claude = Claude::with_key(key, self.config.claude_model.as_str())?;
        in_time(claude.check()).await?;
        secrets::save(Service::Claude, key).await?;
        // Any other problem here says nothing about the key, and the first question shows it.
        self.lacks_credit = matches!(
            in_time(claude.check_credit()).await,
            Err(AnswerError::OutOfCredit)
        );
        Ok(())
    }

    async fn check_credit(&mut self) -> Result<()> {
        let key = secrets::load(Service::Claude)
            .await?
            .context("There is no API key yet.")?;
        let claude = Claude::with_key(&key, self.config.claude_model.as_str())?;
        self.lacks_credit = match in_time(claude.check_credit()).await {
            Ok(()) => false,
            Err(AnswerError::OutOfCredit) => true,
            Err(error) => return Err(error.into()),
        };
        Ok(())
    }

    async fn finish_key_check(&mut self, result: Result<()>) -> Result<()> {
        let check = match &result {
            Ok(()) if self.lacks_credit => KeyCheck::LacksCredit,
            Ok(()) => KeyCheck::Works,
            Err(error) => KeyCheck::Failed(match error.downcast_ref() {
                Some(AnswerError::BadKey) => "Claude did not accept this key. Please copy the \
                                              whole key again. It starts with “sk-ant-”."
                    .to_owned(),
                _ => format!("{error:#}"),
            }),
        };
        report(&self.updates, Update::Key(check)).await;
        match result {
            Ok(()) => self.refresh().await,
            // The window shows it next to the key.
            Err(_) => Ok(()),
        }
    }

    async fn start_test(&mut self, with_claude: bool) -> Result<()> {
        self.stop_test().await?;
        let real = self
            .parts
            .clone()
            .context("Please finish the setup first.")?;
        let keys = lock(&self.keys)
            .clone()
            .context("Please set up the keys first.")?;
        let claude = if with_claude {
            let key = secrets::load(Service::Claude)
                .await?
                .context("There is no API key yet.")?;
            let (reports, budget) = (self.reports.clone(), Arc::clone(&self.budget));
            Some(ClaudeBench {
                model: self.config.claude_model.clone(),
                engine: Box::new(move |model| {
                    let claude = Claude::with_key(&key, model)?;
                    Ok(claude
                        .reporting_to(reports.clone())
                        .within(Arc::clone(&budget)))
                }),
            })
        } else {
            None
        };
        let (observed, events) = mpsc::unbounded_channel();
        let recent = {
            let mut observer = lock(&self.observer);
            observer.test = Some(observed);
            observer.recent.iter().cloned().collect()
        };
        let bench = Bench {
            gnome: Arc::clone(&self.gnome),
            session: self.session.clone(),
            events,
            updates: self.updates.clone(),
            real: Arc::clone(&real),
            claude,
            recent,
            talk_key: keys.talk,
            dictation_key: keys.dictate,
            typing_key: keys.typing,
            has_icon: self.config.look.top_bar_icon,
        };
        let (session, observer) = (self.session.clone(), Arc::clone(&self.observer));
        let updates = self.updates.clone();
        self.test = Some(tokio::spawn(async move {
            let text = bench.run().await;
            leave_test(&session, &observer, real).await;
            report(&updates, Update::Test(selftest::Update::Finished(text))).await;
        }));
        Ok(())
    }

    /// Goes back to normal, also in the middle of a test.
    async fn stop_test(&mut self) -> Result<()> {
        if let Some(test) = self.test.take()
            && !test.is_finished()
        {
            test.abort();
            let real = self.parts.clone().context("the conversation is gone")?;
            leave_test(&self.session, &self.observer, real).await;
        }
        Ok(())
    }

    /// Lets the user hear the voice that they picked.
    async fn play_sample(&self) -> Result<()> {
        let Some(engines) = &self.engines else {
            return Ok(());
        };
        let sound = engines.voice.speak(VOICE_SAMPLE, "en").await?;
        let (sounds, playing) = mpsc::channel(1);
        sounds
            .send(sound)
            .await
            .ok()
            .context("the sound was lost")?;
        drop(sounds);
        PipeWire.play(playing).await
    }

    async fn set_up_shortcut(&mut self) -> Result<()> {
        if self.shortcuts.is_some() {
            return Ok(());
        }
        let Config {
            shortcut,
            dictation_shortcut,
            typing_shortcut,
            ..
        } = &self.config;
        let updates = self.updates.clone();
        let known = Arc::clone(&self.keys);
        let typing = self.updates.clone();
        let shortcuts = self
            .gnome
            .listen_for_shortcuts(
                [shortcut, dictation_shortcut, typing_shortcut],
                self.session.clone(),
                move |keys| {
                    *lock(&known) = Some(keys.clone());
                    if updates.try_send(Update::Shortcuts(keys)).is_err() {
                        tracing::warn!("the window does not show the new keys");
                    }
                },
                move |token| {
                    if typing.try_send(Update::Type(token)).is_err() {
                        tracing::warn!("the line for a question does not open");
                    }
                },
            )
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
        let status = Status {
            config: self.config.clone(),
            starts_at_login: autostart_file().exists(),
            has_models,
            has_claude_key: matches!(claude_key, Ok(Some(_))),
            lacks_credit: self.lacks_credit,
        };
        report(&self.updates, Update::Status(status)).await;
        let Some(key) = claude_key? else {
            return Ok(());
        };
        if self.config.speech == SpeechMode::Offline && !has_models {
            return Ok(());
        }
        // Before the speech models are loaded, because some browsers look only once, at their
        // start.
        if self.config.whole_pages
            && let Err(error) = self.gnome.ask_apps_to_share().await
        {
            tracing::warn!("{error:#}");
        }
        let (ears, voice) = self.engines().await?;
        let mut brain = Claude::with_key(&key, self.config.claude_model.as_str())?
            .reporting_to(self.reports.clone())
            .within(Arc::clone(&self.budget))
            .in_style(Arc::clone(&self.style));
        let language = self.config.answer_language.as_deref();
        if let Some((_, name)) = LANGUAGES.iter().find(|(code, _)| Some(*code) == language) {
            brain = brain.always_in(name);
        }
        let parts = Parts {
            desktop: Arc::clone(&self.gnome) as Arc<dyn Desktop>,
            audio: Arc::new(PipeWire),
            ears,
            brain: Arc::new(brain),
            voice,
            has_captions: self.config.captions,
            reads_pages: self.config.whole_pages,
        };
        let parts = Arc::new(parts);
        self.parts = Some(Arc::clone(&parts));
        self.session
            .send(Command::Use(parts))
            .await
            .ok()
            .context("no conversation")?;
        self.set_up_shortcut().await
    }

    async fn engines(&mut self) -> Result<(Arc<dyn SpeechToText>, Arc<dyn TextToSpeech>)> {
        let is_current = self.engines.as_ref().is_some_and(|engines| {
            let (old, new) = (&engines.config, &self.config);
            (
                old.speech,
                old.offline_voice,
                old.speaking_speed,
                &old.elevenlabs_voice,
            ) == (
                new.speech,
                new.offline_voice,
                new.speaking_speed,
                &new.elevenlabs_voice,
            )
        });
        if !is_current {
            let (ears, voice) = self.speech().await?;
            self.engines = Some(Engines {
                config: self.config.clone(),
                ears,
                voice,
            });
        }
        let engines = self
            .engines
            .as_ref()
            .context("the speech engines are missing")?;
        Ok((Arc::clone(&engines.ears), Arc::clone(&engines.voice)))
    }

    /// Never falls back from one mode to the other: cloud speech costs money, and offline speech
    /// is what keeps recordings on this computer.
    async fn speech(&self) -> Result<(Arc<dyn SpeechToText>, Arc<dyn TextToSpeech>)> {
        match self.config.speech {
            SpeechMode::Offline => {
                let Config {
                    offline_voice: voice,
                    speaking_speed: speed,
                    ..
                } = self.config;
                let data = data_dir();
                let folder = models::RECOGNITION.folder(&data);
                let ears = OnDemand::new(move || Parakeet::load(&folder));
                let folder = models::VOICE.folder(&data);
                let voice = OnDemand::new(move || Supertonic::load(&folder, voice, speed));
                // Right away, so that the first question is quick and a problem shows up early.
                tokio::try_join!(ears.get(), voice.get())?;
                Ok((Arc::new(ears), Arc::new(voice)))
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
