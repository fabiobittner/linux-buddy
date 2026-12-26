//! The conversation: listen, think, speak and point. One question at a time, and a new question
//! always interrupts the previous answer.

use std::{collections::VecDeque, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use tokio::{
    sync::mpsc,
    task::JoinHandle,
    time::{Instant, sleep_until},
};

use crate::{
    answer::{AnswerEngine, Exchange},
    audio::{AudioDevice, Recording, Sound},
    desktop::{Desktop, Phase},
    reply::{ReplyParser, ReplyPart},
    screen::{Screen, locate},
    speech::{SpeechToText, TextToSpeech},
};

/// A shorter press is a slip of the finger.
const MIN_RECORDING: Duration = Duration::from_millis(300);
/// Stops a recording whose key release got lost.
const MAX_RECORDING: Duration = Duration::from_secs(60);
/// While a key is held, GNOME reports it as pressed again every few milliseconds.
const KEY_REPEAT: Duration = Duration::from_millis(200);
/// Older questions are forgotten, which keeps the cost of each question flat.
const REMEMBERED_EXCHANGES: usize = 6;
const DEFAULT_LANGUAGE: &str = "en";

/// Everything the conversation needs from the outside.
pub struct Parts {
    pub desktop: Arc<dyn Desktop>,
    pub audio: Arc<dyn AudioDevice>,
    pub ears: Arc<dyn SpeechToText>,
    pub brain: Arc<dyn AnswerEngine>,
    pub voice: Arc<dyn TextToSpeech>,
}

pub enum Command {
    /// Starts to work, or swaps the parts after the settings changed.
    Use(Arc<Parts>),
    StartListening,
    StopListening,
    /// For desktops and keyboards that cannot report a key release.
    ToggleListening,
    /// A typed question.
    Ask(String),
    Cancel,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Phase(Phase),
    Heard(String),
    /// One more sentence of the answer.
    Said(String),
    Problem(String),
}

/// Stops the task as soon as it is no longer needed.
struct Task<T>(JoinHandle<T>);

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum State {
    Idle,
    Listening {
        recording: Box<dyn Recording>,
        screens: Task<Result<Vec<Screen>>>,
        since: Instant,
    },
    /// Ends with `None` if there was no question.
    Answering(Task<Result<Option<Exchange>>>),
}

enum Question {
    Spoken(Box<dyn Recording>),
    Typed(String),
}

pub struct Session {
    parts: Option<Arc<Parts>>,
    state: State,
    /// When the key was last reported as pressed. Empty once it is released.
    last_press: Option<Instant>,
    history: VecDeque<Exchange>,
    events: mpsc::Sender<Event>,
}

impl Session {
    pub fn new(events: mpsc::Sender<Event>) -> Self {
        Self { parts: None, state: State::Idle, last_press: None, history: VecDeque::new(), events }
    }

    /// Runs until every sender of commands is gone.
    pub async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(command) => self.handle(command).await,
                    None => break,
                },
                result = next_result(&mut self.state) => self.finish(result).await,
            }
        }
    }

    async fn handle(&mut self, command: Command) {
        let result = match command {
            Command::Use(parts) => {
                self.cancel().await;
                self.parts = Some(parts);
                Ok(())
            }
            Command::StartListening if self.is_key_repeat() => Ok(()),
            Command::StartListening => self.start_listening().await,
            Command::StopListening => {
                self.last_press = None;
                self.stop_listening().await
            }
            Command::ToggleListening if matches!(self.state, State::Listening { .. }) => {
                self.stop_listening().await
            }
            Command::ToggleListening => self.start_listening().await,
            Command::Ask(question) => self.ask(question).await,
            Command::Cancel => {
                self.cancel().await;
                Ok(())
            }
        };
        if let Err(error) = result {
            self.fail(&error).await;
        }
    }

    fn is_key_repeat(&mut self) -> bool {
        let last = self.last_press.replace(Instant::now());
        matches!(self.state, State::Listening { .. })
            || last.is_some_and(|last| last.elapsed() < KEY_REPEAT)
    }

    fn parts(&self) -> Result<Arc<Parts>> {
        self.parts.clone().context("Please finish the setup in the Linux Buddy window first.")
    }

    async fn start_listening(&mut self) -> Result<()> {
        let parts = self.parts()?;
        // Dropping the old state silences an answer that is still being read.
        self.state = State::Idle;
        let recording = parts.audio.record().await?;
        // The picture shows the moment the key went down, and is ready when the question ends.
        let desktop = Arc::clone(&parts.desktop);
        let screens = Task(tokio::spawn(async move { desktop.capture().await }));
        self.state = State::Listening { recording, screens, since: Instant::now() };
        announce(&parts, &self.events, Phase::Listening).await;
        Ok(())
    }

    async fn stop_listening(&mut self) -> Result<()> {
        if !matches!(self.state, State::Listening { .. }) {
            return Ok(());
        }
        let State::Listening { recording, screens, since } =
            std::mem::replace(&mut self.state, State::Idle)
        else {
            return Ok(());
        };
        if since.elapsed() < MIN_RECORDING {
            self.cancel().await;
            return Ok(());
        }
        self.start_answer(Question::Spoken(recording), screens).await
    }

    async fn ask(&mut self, question: String) -> Result<()> {
        let parts = self.parts()?;
        self.state = State::Idle;
        let desktop = Arc::clone(&parts.desktop);
        let screens = Task(tokio::spawn(async move { desktop.capture().await }));
        self.start_answer(Question::Typed(question), screens).await
    }

    async fn start_answer(
        &mut self,
        question: Question,
        screens: Task<Result<Vec<Screen>>>,
    ) -> Result<()> {
        let parts = self.parts()?;
        announce(&parts, &self.events, Phase::Thinking).await;
        let turn = Turn {
            parts,
            history: self.history.iter().cloned().collect(),
            events: self.events.clone(),
        };
        self.state = State::Answering(Task(tokio::spawn(turn.run(question, screens))));
        Ok(())
    }

    async fn finish(&mut self, result: Result<Option<Exchange>>) {
        self.state = State::Idle;
        match result {
            Ok(exchange) => {
                self.history.extend(exchange);
                while self.history.len() > REMEMBERED_EXCHANGES {
                    self.history.pop_front();
                }
                self.cancel().await;
            }
            Err(error) => self.fail(&error).await,
        }
    }

    async fn cancel(&mut self) {
        self.state = State::Idle;
        match &self.parts {
            Some(parts) => announce(parts, &self.events, Phase::Idle).await,
            None => send(&self.events, Event::Phase(Phase::Idle)).await,
        }
    }

    async fn fail(&mut self, error: &anyhow::Error) {
        tracing::warn!("{error:#}");
        send(&self.events, Event::Problem(error.to_string())).await;
        self.cancel().await;
    }
}

/// Waits for the running answer. While listening, waits for the longest allowed recording.
async fn next_result(state: &mut State) -> Result<Option<Exchange>> {
    match state {
        State::Idle => std::future::pending().await,
        State::Listening { since, .. } => {
            sleep_until(*since + MAX_RECORDING).await;
            anyhow::bail!("I stopped listening after one minute. Please ask a shorter question.")
        }
        State::Answering(task) => (&mut task.0).await.context("the answer stopped unexpectedly")?,
    }
}

async fn send(events: &mpsc::Sender<Event>, event: Event) {
    if events.send(event).await.is_err() {
        tracing::debug!("the window is closed");
    }
}

/// The arrow is only a display. If it fails, the spoken answer must still go on.
async fn announce(parts: &Parts, events: &mpsc::Sender<Event>, phase: Phase) {
    send(events, Event::Phase(phase)).await;
    if let Err(error) = parts.desktop.show(phase).await {
        tracing::warn!("could not update the arrow: {error:#}");
    }
}

/// One question and its answer.
struct Turn {
    parts: Arc<Parts>,
    history: Vec<Exchange>,
    events: mpsc::Sender<Event>,
}

struct Sentence {
    text: String,
    language: String,
}

impl Turn {
    async fn run(
        self,
        question: Question,
        mut screens: Task<Result<Vec<Screen>>>,
    ) -> Result<Option<Exchange>> {
        let question = match question {
            Question::Typed(text) => text.trim().to_owned(),
            Question::Spoken(recording) => {
                self.parts.ears.transcribe(recording.stop().await?).await?
            }
        };
        if question.is_empty() {
            anyhow::bail!("I did not hear a question. Hold the key while you speak.");
        }
        send(&self.events, Event::Heard(question.clone())).await;
        let screens = (&mut screens.0).await.context("the screenshot stopped unexpectedly")??;

        let (text_in, text_out) = mpsc::channel(64);
        let (sentence_in, sentence_out) = mpsc::channel(32);
        // Prepares at most two sentences ahead of the one being read.
        let (sound_in, sound_out) = mpsc::channel(2);
        let (answer, (), (), ()) = tokio::try_join!(
            self.understand(text_out, &screens, sentence_in),
            async {
                let brain = &self.parts.brain;
                Ok(brain.answer(&question, &screens, &self.history, text_in).await?)
            },
            self.read_out(sentence_out, sound_in),
            self.parts.audio.play(sound_out),
        )?;
        Ok(Some(Exchange { question, answer }))
    }

    /// Splits the answer into sentences, points as soon as a spot is named, and returns the text.
    async fn understand(
        &self,
        mut text: mpsc::Receiver<String>,
        screens: &[Screen],
        sentences: mpsc::Sender<Sentence>,
    ) -> Result<String> {
        let mut parser = ReplyParser::default();
        let mut language = DEFAULT_LANGUAGE.to_owned();
        let mut spoken: Vec<String> = Vec::new();
        loop {
            let piece = text.recv().await;
            let is_last = piece.is_none();
            let parts = match piece {
                Some(piece) => parser.push(&piece),
                None => parser.finish(),
            };
            for part in parts {
                match part {
                    ReplyPart::Language(code) => language = code,
                    ReplyPart::Sentence(text) => {
                        send(&self.events, Event::Said(text.clone())).await;
                        spoken.push(text.clone());
                        let sentence = Sentence { text, language: language.clone() };
                        sentences.send(sentence).await.context("the voice stopped")?;
                    }
                    ReplyPart::Point(tag) => match locate(&tag, screens) {
                        Some(target) => {
                            if let Err(error) = self.parts.desktop.point(&target).await {
                                tracing::warn!("could not point: {error:#}");
                            }
                        }
                        None => tracing::info!(?tag, "ignored a spot outside the screens"),
                    },
                }
            }
            if is_last {
                anyhow::ensure!(!spoken.is_empty(), "Claude gave an empty answer.");
                return Ok(spoken.join(" "));
            }
        }
    }

    async fn read_out(
        &self,
        mut sentences: mpsc::Receiver<Sentence>,
        sounds: mpsc::Sender<Sound>,
    ) -> Result<()> {
        let mut has_started = false;
        while let Some(Sentence { text, language }) = sentences.recv().await {
            let sound = self.parts.voice.speak(&text, &language).await?;
            if !has_started {
                announce(&self.parts, &self.events, Phase::Speaking).await;
                has_started = true;
            }
            sounds.send(sound).await.context("the loudspeaker stopped")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{answer::AnswerError, screen::Target};
    use async_trait::async_trait;
    use std::sync::Mutex;

    /// Plays every outside part and writes down what happened.
    #[derive(Default)]
    struct World {
        log: Mutex<Vec<String>>,
        heard: Mutex<String>,
        reply: Mutex<Vec<&'static str>>,
        fails: Mutex<Option<AnswerError>>,
        never_ends: bool,
        capture_fails: bool,
        histories: Mutex<Vec<usize>>,
    }

    impl World {
        fn note(&self, text: impl Into<String>) {
            self.log.lock().unwrap().push(text.into());
        }
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
    }

    struct Handle(Arc<World>);

    #[async_trait]
    impl Desktop for Handle {
        async fn capture(&self) -> Result<Vec<Screen>> {
            anyhow::ensure!(!self.0.capture_fails, "no screenshot allowed");
            Ok(vec![Screen {
                monitor: 4,
                width: 100,
                height: 100,
                has_pointer: true,
                jpeg: vec![],
            }])
        }
        async fn show(&self, phase: Phase) -> Result<()> {
            self.0.note(phase.name());
            Ok(())
        }
        async fn point(&self, target: &Target) -> Result<()> {
            self.0.note(format!("point {} {}", target.monitor, target.label));
            Ok(())
        }
    }

    struct FakeRecording(Arc<World>);

    #[async_trait]
    impl Recording for FakeRecording {
        async fn stop(self: Box<Self>) -> Result<Sound> {
            Ok(Sound { rate: 1, samples: vec![] })
        }
    }

    impl Drop for FakeRecording {
        fn drop(&mut self) {
            self.0.note("microphone off");
        }
    }

    #[async_trait]
    impl AudioDevice for Handle {
        async fn record(&self) -> Result<Box<dyn Recording>> {
            self.0.note("microphone on");
            Ok(Box::new(FakeRecording(Arc::clone(&self.0))))
        }
        async fn play(&self, mut sounds: mpsc::Receiver<Sound>) -> Result<()> {
            while let Some(sound) = sounds.recv().await {
                self.0.note(format!("play {}", sound.rate));
            }
            Ok(())
        }
    }

    #[async_trait]
    impl SpeechToText for Handle {
        async fn transcribe(&self, _: Sound) -> Result<String> {
            Ok(self.0.heard.lock().unwrap().clone())
        }
    }

    #[async_trait]
    impl TextToSpeech for Handle {
        async fn speak(&self, text: &str, language: &str) -> Result<Sound> {
            self.0.note(format!("voice {language} {text}"));
            Ok(Sound { rate: text.len() as u32, samples: vec![] })
        }
    }

    #[async_trait]
    impl AnswerEngine for Handle {
        async fn answer(
            &self,
            _: &str,
            _: &[Screen],
            history: &[Exchange],
            text: mpsc::Sender<String>,
        ) -> Result<(), AnswerError> {
            self.0.histories.lock().unwrap().push(history.len());
            let pieces = self.0.reply.lock().unwrap().clone();
            for piece in pieces {
                text.send(piece.to_owned()).await.unwrap();
            }
            if self.0.never_ends {
                std::future::pending::<()>().await;
            }
            self.0.fails.lock().unwrap().take().map_or(Ok(()), Err)
        }
    }

    struct Rig {
        world: Arc<World>,
        commands: mpsc::Sender<Command>,
        events: mpsc::Receiver<Event>,
    }

    impl Rig {
        async fn start(world: World) -> Self {
            let world = Arc::new(world);
            let handle = || Arc::new(Handle(Arc::clone(&world)));
            let parts = Parts {
                desktop: handle(),
                audio: handle(),
                ears: handle(),
                brain: handle(),
                voice: handle(),
            };
            let (commands, receiver) = mpsc::channel(8);
            let (sender, events) = mpsc::channel(256);
            tokio::spawn(Session::new(sender).run(receiver));
            let mut rig = Self { world, commands, events };
            rig.send(Command::Use(Arc::new(parts))).await;
            rig.until_idle().await;
            rig.world.log.lock().unwrap().clear();
            rig
        }

        async fn send(&self, command: Command) {
            self.commands.send(command).await.unwrap_or_else(|_| panic!("session ended"));
        }

        async fn until(&mut self, phase: Phase) -> Vec<Event> {
            let mut seen = Vec::new();
            while seen.last() != Some(&Event::Phase(phase)) {
                seen.push(self.events.recv().await.unwrap());
            }
            seen
        }

        async fn until_idle(&mut self) -> Vec<Event> {
            self.until(Phase::Idle).await
        }

        async fn hold_key(&mut self, length: Duration) {
            self.send(Command::StartListening).await;
            self.until(Phase::Listening).await;
            tokio::time::sleep(length).await;
            self.send(Command::StopListening).await;
        }
    }

    fn german_answer() -> World {
        World {
            heard: Mutex::new("Wo sind die Einstellungen?".into()),
            reply: Mutex::new(vec![
                "[LANG:de] Klick oben rechts auf das Zahnrad.",
                " [POINT:50,50:Zahnrad:screen1]",
            ]),
            ..World::default()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn holds_a_whole_conversation() {
        let mut rig = Rig::start(german_answer()).await;
        rig.hold_key(Duration::from_secs(2)).await;
        let events = rig.until_idle().await;

        assert!(events.contains(&Event::Heard("Wo sind die Einstellungen?".into())));
        assert!(events.contains(&Event::Said("Klick oben rechts auf das Zahnrad.".into())));
        let log = rig.world.log();
        for expected in [
            "microphone off",
            "voice de Klick oben rechts auf das Zahnrad.",
            "point 4 Zahnrad",
            "speaking",
            "play 34",
        ] {
            assert!(log.iter().any(|entry| entry == expected), "{expected} missing in {log:?}");
        }
        assert_eq!(log.last().unwrap(), "idle");
    }

    #[tokio::test(start_paused = true)]
    async fn remembers_only_the_latest_exchanges() {
        let mut rig = Rig::start(german_answer()).await;
        for _ in 0..REMEMBERED_EXCHANGES + 2 {
            rig.send(Command::Ask("Und jetzt?".into())).await;
            rig.until_idle().await;
        }
        let histories = rig.world.histories.lock().unwrap().clone();
        assert_eq!(histories, [0, 1, 2, 3, 4, 5, 6, 6]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_question_silences_the_old_answer() {
        let mut rig = Rig::start(World { never_ends: true, ..german_answer() }).await;
        rig.send(Command::Ask("Erste Frage".into())).await;
        rig.until(Phase::Speaking).await;
        rig.send(Command::StartListening).await;
        rig.until(Phase::Listening).await;
        rig.send(Command::Cancel).await;
        rig.until_idle().await;
        let log = rig.world.log();
        assert_eq!(&log[log.len() - 2..], ["microphone off", "idle"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_short_tap_asks_nothing() {
        let mut rig = Rig::start(german_answer()).await;
        rig.hold_key(Duration::from_millis(100)).await;
        let events = rig.until_idle().await;
        assert_eq!(events, [Event::Phase(Phase::Idle)]);
        assert!(rig.world.histories.lock().unwrap().is_empty());
    }

    /// GNOME reports the key as pressed again and again for as long as it is held.
    #[tokio::test(start_paused = true)]
    async fn a_repeating_key_does_not_restart_the_recording() {
        let mut rig = Rig::start(german_answer()).await;
        for _ in 0..MAX_RECORDING.as_millis() / 30 + 50 {
            rig.send(Command::StartListening).await;
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        let starts = |rig: &Rig| rig.world.log().iter().filter(|e| *e == "microphone on").count();
        assert_eq!(starts(&rig), 1);

        rig.send(Command::StopListening).await;
        rig.send(Command::StartListening).await;
        rig.until(Phase::Listening).await;
        rig.until(Phase::Listening).await;
        assert_eq!(starts(&rig), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn toggling_starts_and_stops() {
        let mut rig = Rig::start(german_answer()).await;
        rig.send(Command::ToggleListening).await;
        rig.until(Phase::Listening).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        rig.send(Command::ToggleListening).await;
        rig.until(Phase::Speaking).await;
    }

    #[tokio::test(start_paused = true)]
    async fn stops_the_microphone_when_the_release_gets_lost() {
        let mut rig = Rig::start(german_answer()).await;
        rig.send(Command::StartListening).await;
        let events = rig.until_idle().await;
        assert!(events.iter().any(|e| matches!(e, Event::Problem(p) if p.contains("one minute"))));
        assert!(rig.world.log().contains(&"microphone off".to_owned()));
    }

    #[tokio::test(start_paused = true)]
    async fn explains_problems_and_is_ready_again() {
        let world = World { fails: Mutex::new(Some(AnswerError::OutOfCredit)), ..german_answer() };
        let mut rig = Rig::start(world).await;
        rig.send(Command::Ask("Hallo?".into())).await;
        let events = rig.until_idle().await;
        assert!(events.contains(&Event::Problem(AnswerError::OutOfCredit.to_string())));
        rig.send(Command::Ask("Hallo?".into())).await;
        assert!(!rig.until_idle().await.iter().any(|e| matches!(e, Event::Problem(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn asks_nothing_without_a_question_or_a_picture() {
        let mut silent = Rig::start(World::default()).await;
        silent.hold_key(Duration::from_secs(1)).await;
        assert!(silent.until_idle().await.iter().any(|e| matches!(e, Event::Problem(_))));

        let mut blind = Rig::start(World { capture_fails: true, ..german_answer() }).await;
        blind.send(Command::Ask("Hallo?".into())).await;
        let events = blind.until_idle().await;
        assert!(events.contains(&Event::Problem("no screenshot allowed".into())));
        assert!(blind.world.histories.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn asks_for_the_setup_first() {
        let (sender, mut events) = mpsc::channel(8);
        let (commands, receiver) = mpsc::channel(8);
        tokio::spawn(Session::new(sender).run(receiver));
        commands.send(Command::StartListening).await.unwrap_or_else(|_| panic!("ended"));
        assert!(matches!(events.recv().await, Some(Event::Problem(p)) if p.contains("setup")));
    }
}
