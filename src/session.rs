//! The conversation: listen, think, speak and point. One question at a time, and a new question
//! always interrupts the previous answer.

use std::{collections::VecDeque, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use tokio::{
    sync::{Notify, OnceCell, mpsc},
    task::JoinHandle,
    time::{Instant, sleep_until, timeout},
};

use crate::{
    answer::{AnswerEngine, Exchange},
    audio::{AudioDevice, Recording, Sound},
    content::Contents,
    desktop::{Desktop, Phase},
    drawing::{Cue, Surface},
    pacing::{place, split_for_quick_start, split_late, wait_for_rest},
    reply::{ReplyParser, ReplyPart},
    screen::{Screen, add_trail, locate},
    speech::{SpeechToText, TextToSpeech, silence::Silence},
    timing::{Moment, Stopwatch, Times, describe},
};

/// A shorter press asks nothing. It stops the answer and closes the picture board.
const MIN_RECORDING: Duration = Duration::from_millis(300);
/// Stops a recording whose key release got lost.
const MAX_RECORDING: Duration = Duration::from_secs(60);
/// A dictation may be longer. When it reaches this length, it is written down as it is.
const MAX_DICTATION: Duration = Duration::from_secs(180);
/// Ends a recording after this much silence, unless the key is surely still held.
const MAX_QUIET: Duration = Duration::from_secs(10);
const QUIET_CHECK: Duration = Duration::from_millis(500);
/// Longest guide. It also limits how often Claude is asked without a new question.
const MAX_STEPS: usize = 15;
/// A guide ends if nothing is done for this long.
const STEP_TIMEOUT: Duration = Duration::from_secs(300);
/// A command that prints nothing for this long may have finished.
const FINISH_PAUSE: Duration = Duration::from_secs(2);
/// If nothing changes for this long, Claude looks anyway.
const FINISH_PATIENCE: Duration = Duration::from_secs(60);
/// Both get twice as long with each look, up to 32 seconds and 16 minutes.
const MAX_DOUBLINGS: u32 = 4;
const MAX_SUGGESTIONS: usize = 3;
/// Tells Claude why it is asked again.
pub const STEP_DONE: &str = "[The user clicked where the arrow pointed. This is the screen now.]";
pub const SCROLLED: &str = "[The user scrolled. This is the screen now.]";
pub const TYPED: &str = "[The user typed and then paused. This is the screen now.]";
pub const PRESSED: &str = "[The user pressed a key. This is the screen now.]";
pub const WAITED: &str = "[Some time has passed. This is the screen now.]";
/// People stop to think while they type. This long without a key means that they are done.
const TYPING_PAUSE: Duration = Duration::from_millis(2500);
/// Enough for shortcuts whose keys go down one after the other.
const PRESS_PAUSE: Duration = Duration::from_millis(700);
/// While a key is held, GNOME reports it as pressed again every few milliseconds.
const KEY_REPEAT: Duration = Duration::from_millis(200);
/// Older questions are forgotten, which keeps the cost of each question flat.
const REMEMBERED_EXCHANGES: usize = 6;
/// More drawings than this for one sentence can't be followed.
const MAX_CUES: usize = 30;
const DEFAULT_LANGUAGE: &str = "en";

/// Everything the conversation needs from the outside.
pub struct Parts {
    pub desktop: Arc<dyn Desktop>,
    pub audio: Arc<dyn AudioDevice>,
    pub ears: Arc<dyn SpeechToText>,
    pub brain: Arc<dyn AnswerEngine>,
    pub voice: Arc<dyn TextToSpeech>,
    pub has_captions: bool,
    /// Whether Claude may read the whole page that the user has open.
    pub reads_pages: bool,
}

pub enum Command {
    /// Starts to work, or swaps the parts after the settings changed.
    Use(Arc<Parts>),
    StartListening,
    StopListening,
    /// For desktops and keyboards that cannot report a key release.
    ToggleListening,
    /// Writes down what is said. `StopListening` ends it as well.
    StartDictation,
    ToggleDictation,
    /// A typed question.
    Ask(String),
    /// A typed question whose answer appears only as text.
    AskQuietly(String),
    /// A suggested question. It is answered like the one before, aloud or as text.
    FollowUp(String),
    Cancel,
    /// Later questions no longer build on earlier ones.
    Forget,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Phase(Phase),
    Heard(String),
    /// One more sentence of the answer.
    Said(String),
    Suggestions(Vec<String>),
    /// A finished answer with its tags, for the history.
    Answered(Exchange),
    /// How the user wants all answers from now on.
    Style(String),
    /// Where the time of an answer went.
    Timed(Times),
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
        purpose: Purpose,
        since: Instant,
        /// On its own, because a held key repeats itself and interrupts everything that waits here.
        _voice: Task<()>,
    },
    Busy(Task<Result<Outcome>>),
}

enum Purpose {
    Question(Task<Result<View>>),
    Dictation,
}

/// What the user was looking at when they asked.
struct View {
    screens: Vec<Screen>,
    /// The title of the window that they were working in.
    window: Option<String>,
}

/// What the user has to do before the answer goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Click where the arrow points.
    Click,
    Scroll,
    Type,
    /// Press a key or a shortcut.
    Press,
    /// Nothing. Something is still loading.
    Wait,
    /// Nothing, maybe for minutes. Claude has already looked this often and it was still running.
    Finish {
        looks: u32,
    },
}

impl Action {
    fn phase(self) -> Phase {
        match self {
            Self::Click => Phase::Waiting,
            Self::Scroll => Phase::WaitingForScroll,
            Self::Type | Self::Press => Phase::WaitingForKeys,
            Self::Wait => Phase::Thinking,
            Self::Finish { .. } => Phase::WaitingForEnd,
        }
    }

    /// What Claude is told once it is done.
    fn message(self) -> &'static str {
        match self {
            Self::Click => STEP_DONE,
            Self::Scroll => SCROLLED,
            Self::Type => TYPED,
            Self::Press => PRESSED,
            Self::Wait | Self::Finish { .. } => WAITED,
        }
    }

    async fn wait(self, desktop: &dyn Desktop) -> Result<()> {
        match self {
            Self::Click => desktop.wait_for_click().await,
            Self::Scroll => desktop.wait_for_scroll().await,
            Self::Type => desktop.wait_for_keys(TYPING_PAUSE).await,
            Self::Press => desktop.wait_for_keys(PRESS_PAUSE).await,
            Self::Wait => desktop.wait_for_change().await,
            Self::Finish { looks } => {
                let factor = 1 << looks.min(MAX_DOUBLINGS);
                desktop
                    .wait_for_finish(FINISH_PAUSE * factor, FINISH_PATIENCE * factor)
                    .await
            }
        }
    }

    /// The guide ends if nothing has happened after this time.
    fn timeout(self) -> Duration {
        match self {
            // The desktop ends this by itself.
            Self::Finish { .. } => Duration::MAX,
            _ => STEP_TIMEOUT,
        }
    }
}

/// How a piece of work ended.
enum Outcome {
    Answered(Answer),
    /// The user did what the answer asked for.
    Acted(Action),
    /// The screen shows what that did.
    StepDone(Action, Stopwatch),
    /// Nothing happened for a long time.
    GaveUp,
    Dictated(String),
    /// The recording ended without the user letting go of the key.
    Unattended,
}

struct Answer {
    exchange: Exchange,
    /// The answer goes on after the user has done this.
    next: Option<Action>,
    /// The user did not wait for the end of the sentence.
    has_acted: bool,
    suggestions: Vec<String>,
}

enum Question {
    Spoken(Box<dyn Recording>),
    Typed(String),
    /// Goes on with a guide. The time runs since the click, or since the user stopped scrolling or
    /// typing.
    StepDone(Action, Stopwatch),
}

pub struct Session {
    parts: Option<Arc<Parts>>,
    state: State,
    /// When the key was last reported as pressed. Empty once it is released.
    last_press: Option<Instant>,
    /// Steps of the guide that is running.
    steps: usize,
    /// How often Claude has seen in a row that something was still running.
    looks: u32,
    /// Whether answers appear only as text, also in all steps of a guide.
    is_quiet: bool,
    history: VecDeque<Exchange>,
    events: mpsc::Sender<Event>,
}

impl Session {
    pub fn new(events: mpsc::Sender<Event>) -> Self {
        Self {
            parts: None,
            state: State::Idle,
            last_press: None,
            steps: 0,
            looks: 0,
            is_quiet: false,
            history: VecDeque::new(),
            events,
        }
    }

    /// Runs until every sender of commands is gone.
    pub async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(command) => self.handle(command).await,
                    None => break,
                },
                result = next_result(&mut self.state, self.parts.as_deref()) => {
                    self.finish(result).await
                }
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
            Command::Forget => {
                self.history.clear();
                Ok(())
            }
            Command::StartDictation if self.is_key_repeat() => Ok(()),
            Command::StartDictation => self.start_dictation().await,
            Command::ToggleDictation if matches!(self.state, State::Listening { .. }) => {
                self.stop_listening().await
            }
            Command::ToggleDictation => self.start_dictation().await,
            Command::Ask(question) => {
                self.is_quiet = false;
                self.ask(Question::Typed(question)).await
            }
            Command::AskQuietly(question) => {
                self.is_quiet = true;
                self.ask(Question::Typed(question)).await
            }
            Command::FollowUp(question) => self.ask(Question::Typed(question)).await,
            Command::Cancel => {
                self.dismiss().await;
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
        self.parts
            .clone()
            .context("Please finish the setup in the Cresco window first.")
    }

    async fn start_listening(&mut self) -> Result<()> {
        let parts = self.parts()?;
        // Dropping the old state silences an answer that is still being read.
        self.state = State::Idle;
        self.is_quiet = false;
        // They load while the user speaks.
        parts.ears.prepare();
        parts.voice.prepare();
        let recording = parts.audio.record().await?;
        // The picture shows the moment the key went down, and is ready when the question ends.
        let purpose = Purpose::Question(take_picture(&parts));
        self.state = State::Listening {
            _voice: show_voice(recording.as_ref(), &parts),
            recording,
            purpose,
            since: Instant::now(),
        };
        announce(&parts, &self.events, Phase::Listening).await;
        Ok(())
    }

    async fn start_dictation(&mut self) -> Result<()> {
        let parts = self.parts()?;
        self.state = State::Idle;
        parts.ears.prepare();
        let recording = parts.audio.record().await?;
        let purpose = Purpose::Dictation;
        self.state = State::Listening {
            _voice: show_voice(recording.as_ref(), &parts),
            recording,
            purpose,
            since: Instant::now(),
        };
        announce(&parts, &self.events, Phase::Dictating).await;
        Ok(())
    }

    async fn stop_listening(&mut self) -> Result<()> {
        if !matches!(self.state, State::Listening { .. }) {
            return Ok(());
        }
        let State::Listening {
            recording,
            purpose,
            since,
            ..
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            return Ok(());
        };
        if since.elapsed() < MIN_RECORDING {
            self.dismiss().await;
            return Ok(());
        }
        match purpose {
            Purpose::Question(view) => self.start_answer(Question::Spoken(recording), view).await,
            Purpose::Dictation => {
                let parts = self.parts()?;
                announce(&parts, &self.events, Phase::Writing).await;
                let ears = Arc::clone(&parts.ears);
                self.state = State::Busy(Task(tokio::spawn(async move {
                    Ok(Outcome::Dictated(
                        ears.transcribe(recording.stop().await?).await?,
                    ))
                })));
                Ok(())
            }
        }
    }

    async fn ask(&mut self, question: Question) -> Result<()> {
        let parts = self.parts()?;
        self.state = State::Idle;
        if !self.is_quiet {
            parts.voice.prepare();
        }
        let view = take_picture(&parts);
        self.start_answer(question, view).await
    }

    async fn start_answer(&mut self, question: Question, view: Task<Result<View>>) -> Result<()> {
        let parts = self.parts()?;
        announce(&parts, &self.events, Phase::Thinking).await;
        let voice: Arc<dyn TextToSpeech> = if self.is_quiet {
            Arc::new(Silence)
        } else {
            Arc::clone(&parts.voice)
        };
        let turn = Turn {
            parts,
            voice,
            is_quiet: self.is_quiet,
            history: self.history.iter().cloned().collect(),
            events: self.events.clone(),
            looks: self.looks,
        };
        self.state = State::Busy(Task(tokio::spawn(turn.run(question, view))));
        Ok(())
    }

    async fn finish(&mut self, result: Result<Outcome>) {
        let next = match result {
            Ok(Outcome::Unattended) => self.stop_listening().await,
            Ok(outcome) => {
                self.state = State::Idle;
                self.go_on(outcome).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = next {
            self.fail(&error).await;
        }
    }

    async fn go_on(&mut self, outcome: Outcome) -> Result<()> {
        match outcome {
            Outcome::Answered(answer) => self.finish_answer(answer).await,
            Outcome::Acted(action) => self.go_to_next_step(action).await,
            Outcome::StepDone(action, watch) => self.ask(Question::StepDone(action, watch)).await,
            Outcome::Dictated(text) => {
                anyhow::ensure!(!text.is_empty(), "I did not hear anything to write down.");
                // The space lets the next dictation go on right behind this one.
                // The window keeps the text, in case the app does not take it.
                send(&self.events, Event::Heard(text.clone())).await;
                self.parts()?.desktop.insert(&format!("{text} ")).await?;
                self.cancel().await;
                Ok(())
            }
            Outcome::GaveUp | Outcome::Unattended => {
                self.steps = 0;
                self.cancel().await;
                Ok(())
            }
        }
    }

    async fn finish_answer(&mut self, answer: Answer) -> Result<()> {
        let Answer {
            exchange,
            next,
            has_acted,
            suggestions,
        } = answer;
        send(&self.events, Event::Answered(exchange.clone())).await;
        self.history.push_back(exchange);
        // A guide keeps its beginning, where the user said what they want.
        while self.history.len() > REMEMBERED_EXCHANGES + self.steps {
            self.history.pop_front();
        }
        self.looks = match next {
            Some(Action::Finish { looks }) => looks + 1,
            _ => 0,
        };
        let parts = self.parts()?;
        if let Some(action) = next.filter(|_| self.steps < MAX_STEPS) {
            self.steps += 1;
            if has_acted {
                return self.go_to_next_step(action).await;
            }
            announce(&parts, &self.events, action.phase()).await;
            let desktop = Arc::clone(&parts.desktop);
            self.state = State::Busy(Task(tokio::spawn(async move {
                let Ok(done) = timeout(action.timeout(), action.wait(&*desktop)).await else {
                    return Ok(Outcome::GaveUp);
                };
                done?;
                Ok(Outcome::Acted(action))
            })));
            return Ok(());
        }
        self.steps = 0;
        self.cancel().await;
        if !suggestions.is_empty() {
            if let Err(error) = parts.desktop.suggest(&suggestions).await {
                tracing::warn!("could not show the suggestions: {error:#}");
            }
            send(&self.events, Event::Suggestions(suggestions)).await;
        }
        Ok(())
    }

    async fn go_to_next_step(&mut self, action: Action) -> Result<()> {
        let watch = Stopwatch::since(Instant::now());
        let parts = self.parts()?;
        // Shows right away that it was noticed.
        announce(&parts, &self.events, Phase::Thinking).await;
        let desktop = Arc::clone(&parts.desktop);
        self.state = State::Busy(Task(tokio::spawn(async move {
            desktop.settle().await;
            watch.note(Moment::Settled);
            Ok(Outcome::StepDone(action, watch))
        })));
        Ok(())
    }

    async fn cancel(&mut self) {
        self.state = State::Idle;
        match &self.parts {
            Some(parts) => announce(parts, &self.events, Phase::Idle).await,
            None => send(&self.events, Event::Phase(Phase::Idle)).await,
        }
    }

    /// The user wants everything gone. A finished answer, in contrast, leaves its picture open.
    async fn dismiss(&mut self) {
        self.steps = 0;
        self.cancel().await;
        if let Some(parts) = &self.parts {
            hide_command(parts).await;
            if let Err(error) = parts.desktop.close_board().await {
                tracing::warn!("could not close the picture board: {error:#}");
            }
        }
    }

    async fn fail(&mut self, error: &anyhow::Error) {
        tracing::warn!("{error:#}");
        send(&self.events, Event::Problem(error.to_string())).await;
        self.cancel().await;
    }
}

fn take_picture(parts: &Parts) -> Task<Result<View>> {
    let desktop = Arc::clone(&parts.desktop);
    Task(tokio::spawn(async move {
        let (screens, window) = tokio::try_join!(desktop.capture(), desktop.window())?;
        Ok(View { screens, window })
    }))
}

/// Waits for the running work. While listening, waits for the longest allowed recording.
async fn next_result(state: &mut State, parts: Option<&Parts>) -> Result<Outcome> {
    match state {
        State::Idle => std::future::pending().await,
        State::Listening {
            recording,
            since,
            purpose,
            ..
        } => tokio::select! {
            () = silence(recording.as_ref(), parts) => Ok(Outcome::Unattended),
            result = longest_recording(*since, purpose) => result,
        },
        State::Busy(task) => (&mut task.0)
            .await
            .context("the answer stopped unexpectedly")?,
    }
}

async fn longest_recording(since: Instant, purpose: &Purpose) -> Result<Outcome> {
    if matches!(purpose, Purpose::Dictation) {
        sleep_until(since + MAX_DICTATION).await;
        return Ok(Outcome::Unattended);
    }
    sleep_until(since + MAX_RECORDING).await;
    anyhow::bail!("I stopped listening after one minute. Please ask a shorter question.")
}

/// Lets the arrow move with the voice. If that fails, listening goes on.
fn show_voice(recording: &dyn Recording, parts: &Parts) -> Task<()> {
    let mut loudness = recording.loudness();
    let desktop = Arc::clone(&parts.desktop);
    Task(tokio::spawn(async move {
        let mut shown = 0.0;
        while loudness.changed().await.is_ok() {
            let now = *loudness.borrow_and_update();
            if now == shown {
                continue;
            }
            if let Err(error) = desktop.hear(now).await {
                tracing::warn!("could not show the voice: {error:#}");
                break;
            }
            shown = now;
        }
    }))
}

/// Returns once nobody has spoken for a while. Whoever still holds the key may think in peace.
async fn silence(recording: &dyn Recording, parts: Option<&Parts>) {
    loop {
        tokio::time::sleep(QUIET_CHECK).await;
        if recording.quiet() < MAX_QUIET {
            continue;
        }
        let is_held = match parts {
            Some(parts) => parts.desktop.is_key_held().await,
            None => false,
        };
        if !is_held {
            tracing::info!("nobody has spoken for a while, so I stopped listening");
            return;
        }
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

async fn hide_command(parts: &Parts) {
    if let Err(error) = parts.desktop.hide_command().await {
        tracing::warn!("could not hide the command: {error:#}");
    }
}

/// One question and its answer.
struct Turn {
    parts: Arc<Parts>,
    voice: Arc<dyn TextToSpeech>,
    /// The answer appears only as text.
    is_quiet: bool,
    history: Vec<Exchange>,
    events: mpsc::Sender<Event>,
    looks: u32,
}

/// Everything an answer contained, apart from what is shown while it is read out.
#[derive(Default)]
struct Reply {
    /// With its tags.
    text: String,
    has_next: bool,
    has_pointed: bool,
    has_command: bool,
    /// What the user has to do instead of a click.
    action: Option<Action>,
    suggestions: Vec<String>,
}

impl Reply {
    fn next(&self) -> Option<Action> {
        self.action
            .or((self.has_next && self.has_pointed).then_some(Action::Click))
    }

    /// Whether a guide has gone on, so that the command of an earlier step is done. Who still has
    /// to type is not finished with it, even if Claude does not repeat the command.
    fn is_past_command(&self) -> bool {
        !self.has_command && self.action != Some(Action::Type)
    }
}

/// One sentence and what appears on the screen while it is read out.
struct Sentence {
    /// Empty if something is left to show after the last sentence.
    text: String,
    language: String,
    cues: Vec<Cue>,
    /// Drawings for earlier sentences, with the number of each sentence.
    late: Vec<(usize, Vec<Cue>)>,
}

/// Something that appears on the screen, and when.
struct Scene {
    at: Instant,
    what: Showing,
}

#[derive(Debug)]
enum Showing {
    Caption(String),
    Cue(Cue),
}

/// One sound of the voice: which letters of the sentence it reads out, and when.
struct Part {
    first: usize,
    count: usize,
    starts: Instant,
    length: Duration,
}

impl Part {
    fn new(first: usize, text: &str, starts: Instant, length: Duration) -> Self {
        Self {
            first,
            count: text.chars().count().max(1),
            starts,
            length,
        }
    }

    /// When the voice reaches this letter of the sentence.
    fn time_of(&self, position: usize) -> Instant {
        let share = position.saturating_sub(self.first) as f64 / self.count as f64;
        self.starts + self.length.mul_f64(share)
    }
}

/// The time line of the voice. Sounds are played without gaps, so their lengths tell when each of
/// them is heard.
struct Track {
    starts: Instant,
    ends: Option<Instant>,
}

impl Track {
    /// `place` says for the log where a pause before this sound would be.
    fn add(&mut self, length: Duration, place: &str) {
        let now = Instant::now();
        if let Some(ends) = self.ends {
            let silence = now.saturating_duration_since(ends).as_secs_f64();
            tracing::debug!("the voice paused for {silence:.2} s {place}");
        }
        self.starts = self.ends.map_or(now, |ends| ends.max(now));
        self.ends = Some(self.starts + length);
    }
}

impl Turn {
    async fn run(self, question: Question, mut view: Task<Result<View>>) -> Result<Outcome> {
        let mut is_new = true;
        let mut trail = Vec::new();
        let mut watch = Stopwatch::since(Instant::now());
        let question = match question {
            Question::StepDone(action, since) => {
                is_new = false;
                watch = since;
                action.message().to_owned()
            }
            Question::Typed(text) => text.trim().to_owned(),
            Question::Spoken(recording) => {
                trail = self.parts.desktop.trail().await.unwrap_or_else(|error| {
                    tracing::warn!("could not see what was circled: {error:#}");
                    Vec::new()
                });
                let text = self.parts.ears.transcribe(recording.stop().await?).await?;
                watch.note(Moment::Understood);
                text
            }
        };
        if question.is_empty() {
            anyhow::bail!("I did not hear a question. Hold the key while you speak.");
        }
        if is_new {
            send(&self.events, Event::Heard(question.clone())).await;
        }
        let View {
            mut screens,
            window,
        } = (&mut view.0)
            .await
            .context("the screenshot stopped unexpectedly")??;
        if trail.len() > 1 {
            screens = tokio::task::spawn_blocking(move || {
                if let Err(error) = add_trail(&mut screens, &trail) {
                    tracing::warn!("could not enlarge what was circled: {error:#}");
                }
                screens
            })
            .await?;
        }
        watch.note(Moment::Pictured);

        let (text_in, text_out) = mpsc::channel(64);
        let (sentence_in, sentence_out) = mpsc::channel(32);
        // Prepares at most two sentences ahead of the one being read.
        let (sound_in, sound_out) = mpsc::channel(2);
        let (scene_in, scene_out) = mpsc::channel(64);
        // The whole answer is known long before the voice has finished reading it.
        let reply = OnceCell::new();
        let (is_known, has_pointed) = (Notify::new(), Notify::new());
        let answering = async {
            tokio::try_join!(
                async {
                    let whole = self
                        .understand(text_out, &screens, sentence_in, &watch)
                        .await?;
                    if !is_new && whole.is_past_command() {
                        hide_command(&self.parts).await;
                    }
                    reply.set(whole).ok().context("the answer came twice")?;
                    is_known.notify_one();
                    Ok(())
                },
                async {
                    let Parts {
                        brain,
                        desktop,
                        reads_pages,
                        ..
                    } = &*self.parts;
                    let window = window.as_deref().filter(|_| *reads_pages);
                    let page = window.map(|window| desktop.read_page(window));
                    Ok(brain
                        .answer(&question, &screens, &self.history, page, text_in)
                        .await?)
                },
                self.read_out(sentence_out, sound_in, scene_in, &watch),
                self.perform(scene_out, &has_pointed),
                self.play(sound_out),
            )
        };
        let acting = async {
            is_known.notified().await;
            let Some(action) = reply.get().and_then(Reply::next) else {
                return std::future::pending().await;
            };
            if action == Action::Click {
                has_pointed.notified().await;
            }
            action.wait(&*self.parts.desktop).await
        };
        let has_acted = tokio::select! {
            result = answering => {
                result?;
                false
            }
            // Leaving here stops the voice.
            Ok(()) = acting => true,
        };
        tracing::debug!("answered: {}", describe(&watch.times()));
        send(&self.events, Event::Timed(watch.times())).await;
        let reply = reply.into_inner().context("the answer got lost")?;
        Ok(Outcome::Answered(Answer {
            next: reply.next(),
            has_acted,
            exchange: Exchange {
                question,
                answer: reply.text,
            },
            suggestions: reply.suggestions,
        }))
    }

    /// Splits the answer into sentences and what to show with them. Returns the whole answer.
    ///
    /// The answer is remembered with its tags. Otherwise Claude would copy its own earlier answers
    /// and stop drawing.
    async fn understand(
        &self,
        mut text: mpsc::Receiver<String>,
        screens: &[Screen],
        sentences: mpsc::Sender<Sentence>,
        watch: &Stopwatch,
    ) -> Result<Reply> {
        let mut parser = ReplyParser::default();
        let mut language = DEFAULT_LANGUAGE.to_owned();
        let mut reply = Reply::default();
        let mut cues = Vec::new();
        let mut contents = Contents::default();
        let mut said: Vec<String> = Vec::new();
        // The first sentence behind the drawings before.
        let mut since = 0;
        loop {
            let piece = text.recv().await;
            let is_last = piece.is_none();
            let parts = match piece {
                Some(piece) => {
                    watch.note(Moment::FirstWord);
                    reply.text.push_str(&piece);
                    parser.push(&piece)
                }
                None => parser.finish(),
            };
            for part in parts {
                let cue = match part {
                    ReplyPart::Language(code) => {
                        language = code;
                        continue;
                    }
                    ReplyPart::Sentence(text) => {
                        watch.note(Moment::FirstSentence);
                        send(&self.events, Event::Said(text.clone())).await;
                        let cues = std::mem::take(&mut cues);
                        let has_cues = !cues.is_empty();
                        let (cues, late) = split_late(cues, &said, since, &text);
                        if has_cues {
                            since = said.len();
                        }
                        said.push(text.clone());
                        let sentence = Sentence {
                            text,
                            language: language.clone(),
                            cues,
                            late,
                        };
                        sentences
                            .send(sentence)
                            .await
                            .context("the voice stopped")?;
                        continue;
                    }
                    ReplyPart::Next => {
                        reply.has_next = true;
                        continue;
                    }
                    ReplyPart::Scroll => {
                        reply.action = Some(Action::Scroll);
                        continue;
                    }
                    ReplyPart::Type => {
                        reply.action.get_or_insert(Action::Type);
                        continue;
                    }
                    ReplyPart::Press => {
                        reply.action.get_or_insert(Action::Press);
                        continue;
                    }
                    ReplyPart::Wait => {
                        reply.action.get_or_insert(Action::Wait);
                        continue;
                    }
                    ReplyPart::Running => {
                        reply
                            .action
                            .get_or_insert(Action::Finish { looks: self.looks });
                        continue;
                    }
                    ReplyPart::Style(style) => {
                        send(&self.events, Event::Style(style)).await;
                        continue;
                    }
                    ReplyPart::Suggestion(question) => {
                        if reply.suggestions.len() < MAX_SUGGESTIONS {
                            reply.suggestions.push(question);
                        }
                        continue;
                    }
                    ReplyPart::Board(title) => Some(Cue::Board(title)),
                    ReplyPart::Draw(tag) => {
                        let mut drawing = tag.place(screens);
                        if let Some(drawing) = &mut drawing
                            && let Surface::Monitor(monitor) = drawing.surface
                            && let Some(screen) = screens.iter().find(|s| s.monitor == monitor)
                        {
                            let size = (f64::from(screen.width), f64::from(screen.height));
                            drawing.fit(contents.of(monitor, &screen.jpeg).await, size);
                        }
                        drawing.map(Cue::Draw)
                    }
                    ReplyPart::Point(tag) => locate(&tag, screens).map(Cue::Point),
                    ReplyPart::Command(command) => {
                        reply.has_command = true;
                        Some(Cue::Command(command))
                    }
                };
                reply.has_pointed |= matches!(cue, Some(Cue::Point(_)));
                match cue {
                    Some(cue) if cues.len() < MAX_CUES => cues.push(cue),
                    Some(_) => tracing::info!("ignored a drawing, there are too many at once"),
                    None => tracing::info!("ignored something outside the screens"),
                }
            }
            if is_last {
                anyhow::ensure!(!said.is_empty(), "Claude gave an empty answer.");
                if !cues.is_empty() {
                    let (cues, late) = split_late(cues, &said, since, "");
                    let sentence = Sentence {
                        text: String::new(),
                        language,
                        cues,
                        late,
                    };
                    sentences
                        .send(sentence)
                        .await
                        .context("the voice stopped")?;
                }
                return Ok(reply);
            }
        }
    }

    async fn play(&self, mut sounds: mpsc::Receiver<Sound>) -> Result<()> {
        if !self.is_quiet {
            return self.parts.audio.play(sounds).await;
        }
        // Leaves the loudspeaker alone, and only gives the time to read.
        while let Some(sound) = sounds.recv().await {
            tokio::time::sleep(sound.length()).await;
        }
        Ok(())
    }

    async fn read_out(
        &self,
        mut sentences: mpsc::Receiver<Sentence>,
        sounds: mpsc::Sender<Sound>,
        scenes: mpsc::Sender<Scene>,
        watch: &Stopwatch,
    ) -> Result<()> {
        let mut has_started = false;
        let mut track = Track {
            starts: Instant::now(),
            ends: None,
        };
        // Every sentence so far, for drawings that arrive too late.
        let mut heard: Vec<(String, Vec<Part>)> = Vec::new();
        while let Some(Sentence {
            text,
            language,
            mut cues,
            late,
        }) = sentences.recv().await
        {
            for (index, cues) in late {
                let (text, parts) = &heard[index];
                let cues = place(text, cues).into_iter().map(|(position, cue)| {
                    let part = parts.iter().rfind(|part| part.first <= position);
                    (
                        part.map_or(track.starts, |part| part.time_of(position)),
                        cue,
                    )
                });
                self.show(&scenes, track.starts, "", cues.collect()).await?;
            }
            let is_first = !std::mem::replace(&mut has_started, true);
            if is_first {
                let phase = if self.is_quiet {
                    Phase::Answering
                } else {
                    Phase::Speaking
                };
                announce(&self.parts, &self.events, phase).await;
                // The arrow and an empty board do not wait for the voice. Drawings do.
                let early = cues.extract_if(.., |cue| !matches!(cue, Cue::Draw(_)));
                let early = early.map(|cue| (track.starts, cue)).collect();
                self.show(&scenes, track.starts, &text, early).await?;
            }
            let mut cues = place(&text, cues);
            if text.is_empty() {
                let cues = cues
                    .into_iter()
                    .map(|(_, cue)| (track.starts, cue))
                    .collect();
                self.show(&scenes, track.starts, &text, cues).await?;
                continue;
            }
            // The user hears the beginning while the voice still prepares the rest.
            let (beginning, rest) = if is_first {
                split_for_quick_start(&text)
            } else {
                (text.as_str(), "")
            };
            let speaking = Instant::now();
            let sound = self.voice.speak(beginning, &language).await?;
            let mut rest_sound = self.voice.speak(rest, &language);
            let mut early_rest = None;
            if !rest.is_empty() {
                // A pause in the middle of a sentence would be worse than a later start.
                let wait = wait_for_rest(beginning, rest, speaking.elapsed(), sound.length());
                early_rest = timeout(wait, &mut rest_sound).await.ok();
            }
            if is_first {
                watch.note(Moment::Heard);
            }
            let rest_starts = text.chars().count() - rest.chars().count();
            let rest_cues = cues.split_off(cues.partition_point(|(at, _)| *at < rest_starts));
            let caption = if is_first { "" } else { &text };
            track.add(sound.length(), "between sentences");
            let part = Part::new(0, beginning, track.starts, sound.length());
            let cues = cues
                .into_iter()
                .map(|(at, cue)| (part.time_of(at), cue))
                .collect();
            let mut parts = vec![part];
            self.show(&scenes, track.starts, caption, cues).await?;
            sounds
                .send(sound)
                .await
                .context("the loudspeaker stopped")?;
            if !rest.is_empty() {
                let sound = match early_rest {
                    Some(sound) => sound,
                    None => rest_sound.await,
                }?;
                track.add(sound.length(), "within a sentence");
                let part = Part::new(rest_starts, rest, track.starts, sound.length());
                let cues = rest_cues
                    .into_iter()
                    .map(|(at, cue)| (part.time_of(at), cue))
                    .collect();
                parts.push(part);
                self.show(&scenes, track.starts, "", cues).await?;
                sounds
                    .send(sound)
                    .await
                    .context("the loudspeaker stopped")?;
            }
            heard.push((text.clone(), parts));
        }
        Ok(())
    }

    /// Plans what appears during one part of a sentence.
    async fn show(
        &self,
        scenes: &mpsc::Sender<Scene>,
        starts: Instant,
        text: &str,
        cues: Vec<(Instant, Cue)>,
    ) -> Result<()> {
        let has_caption = (self.parts.has_captions || self.is_quiet) && !text.is_empty();
        let caption = has_caption.then(|| (starts, Showing::Caption(text.to_owned())));
        let cues = cues.into_iter().map(|(at, cue)| (at, Showing::Cue(cue)));
        for (at, what) in caption.into_iter().chain(cues) {
            scenes
                .send(Scene { at, what })
                .await
                .context("the drawing stopped")?;
        }
        Ok(())
    }

    /// Points and draws in step with the voice. If that fails, the spoken answer still goes on.
    async fn perform(&self, mut scenes: mpsc::Receiver<Scene>, has_pointed: &Notify) -> Result<()> {
        let desktop = &self.parts.desktop;
        // Sorted by time, because late drawings can come before what waits here.
        let mut waiting: VecDeque<Scene> = VecDeque::new();
        let mut is_open = true;
        while is_open || !waiting.is_empty() {
            let next = waiting.front().map_or_else(Instant::now, |scene| scene.at);
            tokio::select! {
                biased;
                scene = scenes.recv(), if is_open => {
                    match scene {
                        Some(scene) => {
                            let index = waiting.partition_point(|other| other.at <= scene.at);
                            waiting.insert(index, scene);
                        }
                        None => is_open = false,
                    }
                    continue;
                }
                () = sleep_until(next), if !waiting.is_empty() => {}
            }
            let Some(Scene { what, .. }) = waiting.pop_front() else {
                continue;
            };
            let result = match &what {
                Showing::Caption(text) => desktop.caption(text).await,
                Showing::Cue(Cue::Point(target)) => {
                    let result = desktop.point(target).await;
                    has_pointed.notify_one();
                    result
                }
                Showing::Cue(Cue::Board(title)) => desktop.open_board(title).await,
                Showing::Cue(Cue::Draw(drawing)) => desktop.draw(drawing).await,
                Showing::Cue(Cue::Command(command)) => desktop.show_command(command).await,
            };
            if let Err(error) = result {
                tracing::warn!("could not show {what:?}: {error:#}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        answer::AnswerError,
        drawing::Drawing,
        page::{Page, Unread},
        screen::{Target, Trace},
    };
    use async_trait::async_trait;
    use rstest::rstest;
    use std::sync::Mutex;

    /// Plays every outside part and writes down what happened.
    struct World {
        started: Instant,
        log: Mutex<Vec<String>>,
        /// What got ready before it was needed.
        prepared: Mutex<Vec<&'static str>>,
        heard: Mutex<String>,
        reply: Mutex<Vec<&'static str>>,
        fails: Mutex<Option<AnswerError>>,
        never_ends: bool,
        never_clicks: bool,
        scroll_after: Duration,
        /// When the user stops speaking, counted from the start.
        quiet_since: Option<Duration>,
        is_key_held: bool,
        loudness: f64,
        click_after: Duration,
        /// How long the voice prepares one letter.
        voice_takes: Duration,
        questions: Mutex<Vec<String>>,
        capture_fails: bool,
        reads_pages: bool,
        trail: Vec<Trace>,
        pointers: Mutex<Vec<Option<(u32, u32)>>>,
        histories: Mutex<Vec<usize>>,
        /// When each sound began, and how long it was, in seconds.
        sounds: Mutex<Vec<(f64, f64)>>,
    }

    impl Default for World {
        fn default() -> Self {
            Self {
                started: Instant::now(),
                log: Mutex::default(),
                prepared: Mutex::default(),
                heard: Mutex::default(),
                reply: Mutex::default(),
                fails: Mutex::default(),
                never_ends: false,
                never_clicks: false,
                scroll_after: Duration::from_secs(30),
                quiet_since: None,
                is_key_held: false,
                loudness: 0.0,
                click_after: Duration::from_secs(30),
                voice_takes: Duration::ZERO,
                questions: Mutex::default(),
                capture_fails: false,
                reads_pages: true,
                trail: Vec::new(),
                pointers: Mutex::default(),
                histories: Mutex::default(),
                sounds: Mutex::default(),
            }
        }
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
        async fn trail(&self) -> Result<Vec<Trace>> {
            Ok(self.0.trail.clone())
        }

        async fn capture(&self) -> Result<Vec<Screen>> {
            anyhow::ensure!(!self.0.capture_fails, "no screenshot allowed");
            Ok(vec![Screen {
                monitor: 4,
                width: 100,
                height: 100,
                has_pointer: true,
                pointer: None,
                circled: None,
                jpeg: vec![],
            }])
        }
        async fn window(&self) -> Result<Option<String>> {
            Ok(Some("Shop".into()))
        }
        async fn read_page(&self, window: &str) -> Result<Page> {
            self.0.note(format!("read {window}"));
            Ok(Page::default())
        }
        async fn is_key_held(&self) -> bool {
            self.0.is_key_held
        }
        async fn show(&self, phase: Phase) -> Result<()> {
            self.0.note(phase.name());
            Ok(())
        }
        async fn point(&self, target: &Target) -> Result<()> {
            self.0
                .note(format!("point {} {}", target.monitor, target.label));
            Ok(())
        }
        async fn open_board(&self, title: &str) -> Result<()> {
            self.0.note(format!("board {title}"));
            Ok(())
        }
        async fn caption(&self, text: &str) -> Result<()> {
            self.0.note(format!("caption {text}"));
            Ok(())
        }
        async fn suggest(&self, questions: &[String]) -> Result<()> {
            self.0.note(format!("suggest {}", questions.join("|")));
            Ok(())
        }
        async fn hear(&self, loudness: f64) -> Result<()> {
            self.0.note(format!("loudness {loudness}"));
            Ok(())
        }
        async fn wait_for_click(&self) -> Result<()> {
            if self.0.never_clicks {
                std::future::pending::<()>().await;
            }
            tokio::time::sleep(self.0.click_after).await;
            self.0.note("clicked");
            Ok(())
        }
        async fn wait_for_scroll(&self) -> Result<()> {
            tokio::time::sleep(self.0.scroll_after).await;
            self.0.note("scrolled");
            Ok(())
        }
        async fn wait_for_keys(&self, pause: Duration) -> Result<()> {
            tokio::time::sleep(self.0.click_after + pause).await;
            self.0.note(format!("typed, {} ms", pause.as_millis()));
            Ok(())
        }
        async fn wait_for_change(&self) -> Result<()> {
            tokio::time::sleep(self.0.click_after).await;
            self.0.note("changed");
            Ok(())
        }
        async fn wait_for_finish(&self, pause: Duration, patience: Duration) -> Result<()> {
            tokio::time::sleep(pause).await;
            self.0
                .note(format!("finish {} {}", pause.as_secs(), patience.as_secs()));
            Ok(())
        }
        async fn settle(&self) {}
        async fn insert(&self, text: &str) -> Result<()> {
            self.0.note(format!("insert {text}"));
            Ok(())
        }
        async fn show_command(&self, command: &str) -> Result<()> {
            self.0.note(format!("command {command}"));
            Ok(())
        }
        async fn hide_command(&self) -> Result<()> {
            self.0.note("hide command");
            Ok(())
        }
        async fn close_board(&self) -> Result<()> {
            self.0.note("close board");
            Ok(())
        }
        async fn draw(&self, drawing: &Drawing) -> Result<()> {
            let seconds = self.0.started.elapsed().as_secs();
            self.0.note(format!("draw {} at {seconds}", drawing.label));
            Ok(())
        }
    }

    struct FakeRecording(Arc<World>);

    #[async_trait]
    impl Recording for FakeRecording {
        async fn stop(self: Box<Self>) -> Result<Sound> {
            Ok(Sound {
                rate: 1,
                samples: vec![],
            })
        }
        fn quiet(&self) -> Duration {
            self.0.quiet_since.map_or(Duration::ZERO, |quiet| {
                self.0.started.elapsed().saturating_sub(quiet)
            })
        }
        fn loudness(&self) -> tokio::sync::watch::Receiver<f64> {
            let (sender, receiver) = tokio::sync::watch::channel(0.0);
            sender.send_replace(self.0.loudness);
            receiver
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
                let seconds = self.0.started.elapsed().as_secs_f64();
                self.0.note(format!("play {}", sound.rate));
                self.0
                    .sounds
                    .lock()
                    .unwrap()
                    .push((seconds, sound.length().as_secs_f64()));
                tokio::time::sleep(sound.length()).await;
            }
            Ok(())
        }
    }

    #[async_trait]
    impl SpeechToText for Handle {
        fn prepare(&self) {
            self.0.prepared.lock().unwrap().push("ears");
        }
        async fn transcribe(&self, _: Sound) -> Result<String> {
            Ok(self.0.heard.lock().unwrap().clone())
        }
    }

    #[async_trait]
    impl TextToSpeech for Handle {
        fn prepare(&self) {
            self.0.prepared.lock().unwrap().push("voice");
        }
        async fn speak(&self, text: &str, language: &str) -> Result<Sound> {
            self.0.note(format!("voice {language} {text}"));
            // Like the real voice, it is not much faster with a short text.
            tokio::time::sleep(self.0.voice_takes * (20 + text.len() as u32)).await;
            // Every sentence takes three seconds.
            let rate = text.len() as u32;
            Ok(Sound {
                rate,
                samples: vec![0; text.len() * 3],
            })
        }
    }

    #[async_trait]
    impl AnswerEngine for Handle {
        async fn answer(
            &self,
            question: &str,
            screens: &[Screen],
            history: &[Exchange],
            page: Option<Unread<'_>>,
            text: mpsc::Sender<String>,
        ) -> Result<(), AnswerError> {
            self.0.pointers.lock().unwrap().push(screens[0].pointer);
            self.0.questions.lock().unwrap().push(question.to_owned());
            self.0.histories.lock().unwrap().push(history.len());
            if question.contains("page")
                && let Some(page) = page
            {
                page.await.unwrap();
            }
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
                has_captions: true,
                reads_pages: world.reads_pages,
            };
            let (commands, receiver) = mpsc::channel(8);
            let (sender, events) = mpsc::channel(256);
            tokio::spawn(Session::new(sender).run(receiver));
            let mut rig = Self {
                world,
                commands,
                events,
            };
            rig.send(Command::Use(Arc::new(parts))).await;
            rig.until_idle().await;
            rig.world.log.lock().unwrap().clear();
            rig
        }

        async fn send(&self, command: Command) {
            self.commands
                .send(command)
                .await
                .unwrap_or_else(|_| panic!("session ended"));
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
            assert!(
                log.iter().any(|entry| entry == expected),
                "{expected} missing in {log:?}"
            );
        }
        assert_eq!(log.last().unwrap(), "idle");
    }

    #[tokio::test(start_paused = true)]
    async fn draws_in_step_with_the_voice() {
        let world = World {
            reply: Mutex::new(vec![
                "[BOARD:Pump][DRAW:box|1,1,9,9|red|A|board][DRAW:box|1,1,9,9|red|B|board]",
                "This is the first part of the pump. ",
                "[DRAW:box|1,1,9,9|red|C|board]",
                "[DRAW:box|900,1,9,9|red|outside|screen1]",
                "This is the second part of the pump. ",
                "[DRAW:box|1,1,9,9|red|D|screen1]",
            ]),
            ..World::default()
        };
        let mut rig = Rig::start(world).await;
        rig.send(Command::Ask("How does a pump work?".into())).await;
        rig.until_idle().await;
        let shown: Vec<_> = rig
            .world
            .log()
            .into_iter()
            .filter(|entry| entry.starts_with("board") || entry.starts_with("draw"))
            .collect();
        assert_eq!(
            shown,
            [
                "board Pump",
                "draw A at 0",
                "draw B at 1",
                "draw C at 3",
                "draw D at 3"
            ]
        );
        assert_eq!(rig.world.log().last().unwrap(), "idle");
    }

    /// Each sentence takes about three seconds, and the words stand at its beginning.
    #[rstest]
    #[case::before_their_sentences(&[
        "[BOARD:Pump][DRAW:box|1,1,9,9|red|Fan|board]", "The fan moves the cold air in there. ",
        "[DRAW:box|1,1,9,9|red|Pump|board]", "The pump makes it a lot warmer. ",
        "[DRAW:box|1,1,9,9|red|House|board]", "The house gets warm from that.",
    ])]
    #[case::after_their_sentences(&[
        "The fan moves the cold air in there. ", "[BOARD:Pump][DRAW:box|1,1,9,9|red|Fan|board]",
        "The pump makes it a lot warmer. ", "[DRAW:box|1,1,9,9|red|Pump|board]",
        "The house gets warm from that. ", "[DRAW:box|1,1,9,9|red|House|board]",
    ])]
    #[case::at_the_end(&[
        "The fan moves the cold air in there. ", "The pump makes it a lot warmer. ",
        "The house gets warm from that. ", "[BOARD:Pump][DRAW:box|1,1,9,9|red|Fan|board]",
        "[DRAW:box|1,1,9,9|red|Pump|board][DRAW:box|1,1,9,9|red|House|board]",
    ])]
    #[tokio::test(start_paused = true)]
    async fn draws_at_the_right_words_in_any_order(#[case] reply: &[&'static str]) {
        let world = World {
            reply: Mutex::new(reply.to_vec()),
            ..World::default()
        };
        let mut rig = Rig::start(world).await;
        rig.send(Command::Ask("How does it work?".into())).await;
        rig.until_idle().await;
        let mut log = rig.world.log();
        log.retain(|entry| entry.starts_with("board") || entry.starts_with("draw"));
        assert_eq!(
            log,
            [
                "board Pump",
                "draw Fan at 0",
                "draw Pump at 3",
                "draw House at 6"
            ]
        );
    }

    #[rstest]
    #[case::fast(0, 0.0)]
    // The beginning takes 5 s to prepare and 3 s to hear, and the rest takes 8.5 s with caution.
    #[case::slow(100, 10.5)]
    #[tokio::test(start_paused = true)]
    async fn a_split_sentence_has_no_pause_and_draws_at_the_right_words(
        #[case] voice_takes: u64,
        #[case] starts: f64,
    ) {
        let world = World {
            reply: Mutex::new(vec![
                "[BOARD:Pump][DRAW:box|1,1,9,9|red|Water|board][DRAW:box|1,1,9,9|red|Heater|board]",
                "The cold water flows in there, \
                 and then it gets to the red heater, which warms it.",
            ]),
            voice_takes: Duration::from_millis(voice_takes),
            ..World::default()
        };
        let mut rig = Rig::start(world).await;
        rig.send(Command::Ask("How does it work?".into())).await;
        rig.until_idle().await;
        let sounds = rig.world.sounds.lock().unwrap().clone();
        let [(first, length), (second, _)] = sounds[..] else {
            panic!("{sounds:?}")
        };
        assert!(
            (first + length - second).abs() < 0.01,
            "a pause in {sounds:?}"
        );
        assert!((first - starts).abs() < 0.3, "{sounds:?}");
        let log = rig.world.log();
        let (water, heater) = (first + 3.0 * 9.0 / 30.0, second + 3.0 * 28.0 / 51.0);
        for expected in [
            "board Pump".to_owned(),
            format!("draw Water at {}", water as u64),
            format!("draw Heater at {}", heater as u64),
        ] {
            assert!(log.contains(&expected), "{expected} missing in {log:?}");
        }
    }

    fn guide() -> World {
        World {
            reply: Mutex::new(vec![
                "Click on the menu there please. [POINT:5,5:Menu:screen1][NEXT]",
            ]),
            ..World::default()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_guide_goes_on_after_each_click_but_not_forever() {
        let mut rig = Rig::start(guide()).await;
        rig.send(Command::Ask("Guide me".into())).await;
        rig.until_idle().await;
        let questions = rig.world.questions.lock().unwrap().clone();
        assert_eq!(questions.len(), 1 + MAX_STEPS);
        assert_eq!(questions[0], "Guide me");
        assert!(questions[1..].iter().all(|question| question == STEP_DONE));
        // The first question is never forgotten on the way.
        assert_eq!(rig.world.histories.lock().unwrap().last(), Some(&MAX_STEPS));
    }

    #[tokio::test(start_paused = true)]
    async fn a_click_counts_while_the_voice_is_still_reading() {
        let world = World {
            click_after: Duration::from_millis(100),
            ..guide()
        };
        let mut rig = Rig::start(world).await;
        rig.send(Command::Ask("Guide me".into())).await;
        let events = rig.until_idle().await;
        // It never had to wait, because each click came before the end of the sentence.
        assert!(!events.contains(&Event::Phase(Phase::Waiting)));
        assert_eq!(rig.world.questions.lock().unwrap().len(), 1 + MAX_STEPS);
    }

    #[tokio::test(start_paused = true)]
    async fn a_guide_ends_when_nobody_clicks() {
        let mut rig = Rig::start(World {
            never_clicks: true,
            ..guide()
        })
        .await;
        rig.send(Command::Ask("Guide me".into())).await;
        rig.until(Phase::Waiting).await;
        rig.until_idle().await;
        assert_eq!(rig.world.questions.lock().unwrap().len(), 1);
    }

    #[rstest]
    #[case::after_the_voice(Duration::from_secs(30), true)]
    #[case::during_the_voice(Duration::from_millis(100), false)]
    #[tokio::test(start_paused = true)]
    async fn goes_on_after_scrolling(#[case] scroll_after: Duration, #[case] has_waited: bool) {
        let reply = Mutex::new(vec!["Scroll down to the refunds. [SCROLL]"]);
        let mut rig = Rig::start(World {
            reply,
            scroll_after,
            ..World::default()
        })
        .await;
        rig.send(Command::Ask("Where are the refunds?".into()))
            .await;
        let events = rig.until_idle().await;
        assert_eq!(
            events.contains(&Event::Phase(Phase::WaitingForScroll)),
            has_waited
        );
        let questions = rig.world.questions.lock().unwrap().clone();
        assert_eq!(questions.len(), 1 + MAX_STEPS);
        assert!(questions[1..].iter().all(|question| question == SCROLLED));
        assert!(!rig.world.log().contains(&"clicked".to_owned()));
    }

    #[rstest]
    #[case::typing(
        "Type your name in there. [POINT:5,5:Name:screen1][TYPE]",
        TYPED,
        "typed, 2500 ms"
    )]
    #[case::also_with_next("Type your name in there. [NEXT][TYPE]", TYPED, "typed, 2500 ms")]
    #[case::a_key("Now press the Enter key. [PRESS]", PRESSED, "typed, 700 ms")]
    #[tokio::test(start_paused = true)]
    async fn a_guide_goes_on_after_typing(
        #[case] reply: &'static str,
        #[case] message: &str,
        #[case] entry: &str,
    ) {
        let reply = Mutex::new(vec![reply]);
        let mut rig = Rig::start(World {
            reply,
            ..World::default()
        })
        .await;
        rig.send(Command::Ask("Guide me".into())).await;
        let events = rig.until_idle().await;
        assert!(events.contains(&Event::Phase(Phase::WaitingForKeys)));
        let questions = rig.world.questions.lock().unwrap().clone();
        assert_eq!(questions.len(), 1 + MAX_STEPS);
        assert!(questions[1..].iter().all(|question| question == message));
        let log = rig.world.log();
        assert!(log.contains(&entry.to_owned()) && !log.contains(&"clicked".to_owned()));
    }

    #[rstest]
    #[case::still_typing("The end is missing, so please go on. [TYPE]", false)]
    #[case::next_step("Now press the Enter key. [PRESS]", true)]
    #[case::done("That is it, the update has worked.", true)]
    #[tokio::test(start_paused = true)]
    async fn a_command_stays_until_it_is_typed(
        #[case] then: &'static str,
        #[case] is_hidden: bool,
    ) {
        let first = "[COMMAND]nix flake update[/COMMAND]Type the command that you see. [TYPE]";
        let mut rig = Rig::start(World {
            reply: Mutex::new(vec![first]),
            ..World::default()
        })
        .await;
        rig.send(Command::Ask("Guide me".into())).await;
        rig.until(Phase::WaitingForKeys).await;
        let log = rig.world.log();
        assert!(
            log.contains(&"command nix flake update".to_owned()),
            "{log:?}"
        );
        assert!(
            !log.iter()
                .any(|entry| entry.starts_with("voice") && entry.contains("flake"))
        );
        assert!(!log.contains(&"hide command".to_owned()));

        *rig.world.reply.lock().unwrap() = vec![then];
        rig.until(Phase::Speaking).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            rig.world.log().contains(&"hide command".to_owned()),
            is_hidden
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_question_about_a_command_leaves_it_there() {
        let mut rig = Rig::start(german_answer()).await;
        rig.send(Command::Ask("What does the last part do?".into()))
            .await;
        rig.until_idle().await;
        assert!(!rig.world.log().contains(&"hide command".to_owned()));
    }

    #[tokio::test(start_paused = true)]
    async fn looks_again_by_itself_while_a_page_is_loading() {
        let reply = Mutex::new(vec!["The page is still loading. [WAIT]"]);
        let mut rig = Rig::start(World {
            reply,
            ..World::default()
        })
        .await;
        rig.send(Command::Ask("Guide me".into())).await;
        rig.until_idle().await;
        let questions = rig.world.questions.lock().unwrap().clone();
        assert_eq!(questions.len(), 1 + MAX_STEPS);
        assert!(questions[1..].iter().all(|question| question == WAITED));
    }

    #[tokio::test(start_paused = true)]
    async fn looks_less_and_less_often_at_a_command_that_takes_long() {
        let reply = Mutex::new(vec!["The command is still running. [RUNNING]"]);
        let mut rig = Rig::start(World {
            reply,
            ..World::default()
        })
        .await;
        rig.send(Command::Ask("Guide me".into())).await;
        rig.until_idle().await;
        let mut log = rig.world.log();
        log.retain(|entry| entry.starts_with("finish"));
        log.dedup();
        let expected = [
            "finish 2 60",
            "finish 4 120",
            "finish 8 240",
            "finish 16 480",
            "finish 32 960",
        ];
        assert_eq!(log, expected);
        let questions = rig.world.questions.lock().unwrap().clone();
        assert!(questions.len() > 1 && questions[1..].iter().all(|question| question == WAITED));
    }

    #[tokio::test(start_paused = true)]
    async fn remembers_the_plan_of_a_guide_without_reading_it_out() {
        let answer = "Click on the menu there please. [PLAN:1 menu, 2 refunds, further down]";
        let mut rig = Rig::start(World {
            reply: Mutex::new(vec![answer]),
            ..World::default()
        })
        .await;
        rig.send(Command::Ask("Guide me".into())).await;
        let events = rig.until_idle().await;
        assert!(events.iter().any(|event| {
            matches!(event, Event::Answered(exchange) if exchange.answer == answer)
        }));
        assert!(
            !rig.world
                .log()
                .iter()
                .any(|entry| entry.contains("refunds"))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn shows_captions_and_offers_questions_at_the_end() {
        let world = World {
            reply: Mutex::new(vec![
                "That is the file manager. [SUGGEST:A][SUGGEST:B][SUGGEST:C][SUGGEST:D]",
            ]),
            ..World::default()
        };
        let mut rig = Rig::start(world).await;
        rig.send(Command::Ask("What is that?".into())).await;
        rig.until_idle().await;
        let mut offered = rig.events.recv().await.unwrap();
        while !matches!(offered, Event::Suggestions(_)) {
            offered = rig.events.recv().await.unwrap();
        }
        assert_eq!(
            offered,
            Event::Suggestions(["A", "B", "C"].map(String::from).to_vec())
        );
        let log = rig.world.log();
        assert!(log.contains(&"caption That is the file manager.".to_owned()));
        assert_eq!(&log[log.len() - 2..], ["idle", "suggest A|B|C"]);
    }

    #[tokio::test(start_paused = true)]
    async fn answers_quietly_until_the_user_speaks() {
        let world = World {
            reply: Mutex::new(vec!["Click on the gear. Then click on Sound."]),
            ..german_answer()
        };
        let mut rig = Rig::start(world).await;
        for command in [
            Command::AskQuietly("Where?".into()),
            Command::FollowUp("And then?".into()),
        ] {
            rig.send(command).await;
            let events = rig.until_idle().await;
            assert!(events.contains(&Event::Phase(Phase::Answering)));
        }
        let log = rig.world.log();
        assert!(
            log.contains(&"caption Click on the gear. Then click on Sound.".to_owned()),
            "{log:?}"
        );
        let is_sound = |entry: &String| entry.starts_with("voice") || entry.starts_with("play");
        assert!(!log.iter().any(is_sound), "{log:?}");
        assert!(rig.world.prepared.lock().unwrap().is_empty());

        rig.hold_key(Duration::from_secs(2)).await;
        rig.until(Phase::Speaking).await;
        rig.until_idle().await;
        assert!(rig.world.log().iter().any(is_sound));
    }

    #[tokio::test(start_paused = true)]
    async fn a_quiet_guide_stays_quiet() {
        let mut rig = Rig::start(guide()).await;
        rig.send(Command::AskQuietly("Guide me".into())).await;
        for _ in 0..2 {
            rig.until(Phase::Answering).await;
            rig.until(Phase::Waiting).await;
        }
        assert!(
            !rig.world
                .log()
                .iter()
                .any(|entry| entry.starts_with("play"))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn writes_down_a_dictation_without_asking_claude() {
        let mut rig = Rig::start(german_answer()).await;
        rig.send(Command::StartDictation).await;
        rig.until(Phase::Dictating).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        rig.send(Command::StopListening).await;
        rig.until_idle().await;
        assert!(
            rig.world
                .log()
                .contains(&"insert Wo sind die Einstellungen? ".to_owned())
        );
        assert!(rig.world.questions.lock().unwrap().is_empty());
    }

    #[rstest]
    #[case::question(Command::StartListening, Phase::Listening, &["ears", "voice"])]
    #[case::dictation(Command::StartDictation, Phase::Dictating, &["ears"])]
    #[case::typed_question(Command::Ask("Where?".into()), Phase::Thinking, &["voice"])]
    #[tokio::test(start_paused = true)]
    async fn prepares_only_what_is_needed(
        #[case] command: Command,
        #[case] phase: Phase,
        #[case] expected: &[&str],
    ) {
        let mut rig = Rig::start(german_answer()).await;
        rig.send(command).await;
        rig.until(phase).await;
        assert_eq!(*rig.world.prepared.lock().unwrap(), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn writes_down_a_dictation_that_gets_too_long() {
        let mut rig = Rig::start(german_answer()).await;
        rig.send(Command::ToggleDictation).await;
        rig.until_idle().await;
        assert!(
            rig.world
                .log()
                .iter()
                .any(|entry| entry.starts_with("insert"))
        );
    }

    #[rstest]
    #[case::question(Command::StartListening, "thinking")]
    #[case::dictation(Command::StartDictation, "writing")]
    #[tokio::test(start_paused = true)]
    async fn stops_after_a_long_silence_when_the_release_gets_lost(
        #[case] start: Command,
        #[case] next: &str,
    ) {
        let world = World {
            quiet_since: Some(Duration::from_secs(5)),
            ..german_answer()
        };
        let rig = Rig::start(world).await;
        let begin = Instant::now();
        rig.send(start).await;
        while !rig.world.log().iter().any(|entry| entry == next) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let waited = begin.elapsed();
        assert!((15..=16).contains(&waited.as_secs()), "{waited:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_someone_who_thinks_while_holding_the_key() {
        let world = World {
            quiet_since: Some(Duration::ZERO),
            is_key_held: true,
            ..german_answer()
        };
        let mut rig = Rig::start(world).await;
        rig.send(Command::StartDictation).await;
        rig.until(Phase::Dictating).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(!rig.world.log().contains(&"writing".to_owned()));
        rig.send(Command::StopListening).await;
        rig.until(Phase::Writing).await;
    }

    #[rstest]
    #[case::question(|| Command::StartListening)]
    #[case::dictation(|| Command::StartDictation)]
    #[tokio::test(start_paused = true)]
    async fn shows_the_voice_while_listening(#[case] start: fn() -> Command) {
        let world = World {
            loudness: 0.5,
            ..german_answer()
        };
        let rig = Rig::start(world).await;
        // A held key repeats itself.
        for _ in 0..30 {
            rig.send(start()).await;
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        let log = rig.world.log();
        // Only once, because it stays the same.
        assert_eq!(
            log.iter().filter(|entry| *entry == "loudness 0.5").count(),
            1,
            "{log:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn says_so_when_a_dictation_is_silent() {
        let mut rig = Rig::start(World::default()).await;
        rig.send(Command::ToggleDictation).await;
        rig.until(Phase::Dictating).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        rig.send(Command::ToggleDictation).await;
        let events = rig.until_idle().await;
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Problem(_)))
        );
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
    async fn tells_where_the_mouse_went_only_for_spoken_questions() {
        let trail = [0.25, 0.5]
            .map(|x| Trace {
                monitor: 4,
                x,
                y: 0.5,
            })
            .to_vec();
        let mut rig = Rig::start(World {
            trail,
            ..german_answer()
        })
        .await;
        rig.hold_key(Duration::from_secs(2)).await;
        rig.until_idle().await;
        rig.send(Command::Ask("Und jetzt?".into())).await;
        rig.until_idle().await;
        let pointers = rig.world.pointers.lock().unwrap().clone();
        assert!(
            pointers[0].is_some() && pointers[1].is_none(),
            "{pointers:?}"
        );
    }

    #[rstest]
    #[case::when_needed("What else is on this page?", true, 1)]
    #[case::when_not_needed("What is this?", true, 0)]
    #[case::when_switched_off("What else is on this page?", false, 0)]
    #[tokio::test(start_paused = true)]
    async fn reads_the_page_only(
        #[case] question: &str,
        #[case] reads_pages: bool,
        #[case] times: usize,
    ) {
        let mut rig = Rig::start(World {
            reads_pages,
            ..german_answer()
        })
        .await;
        rig.send(Command::Ask(question.into())).await;
        rig.until_idle().await;
        let reads = rig
            .world
            .log()
            .iter()
            .filter(|entry| *entry == "read Shop")
            .count();
        assert_eq!(reads, times);
    }

    #[tokio::test(start_paused = true)]
    async fn passes_on_how_the_user_likes_the_answers() {
        let mut rig = Rig::start(World {
            reply: Mutex::new(vec!["[LANG:en]Sure. [STYLE:Short.]"]),
            ..World::default()
        })
        .await;
        rig.send(Command::Ask("Shorter answers, please".into()))
            .await;
        let events = rig.until_idle().await;
        assert!(events.contains(&Event::Style("Short.".into())));
    }

    #[tokio::test(start_paused = true)]
    async fn forgets_earlier_exchanges_on_request() {
        let mut rig = Rig::start(german_answer()).await;
        for command in [Command::Ask("Eins?".into()), Command::Ask("Zwei?".into())] {
            rig.send(command).await;
            rig.until_idle().await;
            rig.send(Command::Forget).await;
        }
        assert_eq!(*rig.world.histories.lock().unwrap(), [0, 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_question_silences_the_old_answer() {
        let mut rig = Rig::start(World {
            never_ends: true,
            ..german_answer()
        })
        .await;
        rig.send(Command::Ask("Erste Frage".into())).await;
        rig.until(Phase::Speaking).await;
        rig.send(Command::StartListening).await;
        rig.until(Phase::Listening).await;
        rig.send(Command::Cancel).await;
        rig.until_idle().await;
        let log = rig.world.log();
        assert_eq!(
            &log[log.len() - 3..],
            ["idle", "hide command", "close board"]
        );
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
        let starts = |rig: &Rig| {
            rig.world
                .log()
                .iter()
                .filter(|e| *e == "microphone on")
                .count()
        };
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
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Problem(p) if p.contains("one minute")))
        );
        assert!(rig.world.log().contains(&"microphone off".to_owned()));
    }

    #[tokio::test(start_paused = true)]
    async fn explains_problems_and_is_ready_again() {
        let world = World {
            fails: Mutex::new(Some(AnswerError::OutOfCredit)),
            ..german_answer()
        };
        let mut rig = Rig::start(world).await;
        rig.send(Command::Ask("Hallo?".into())).await;
        let events = rig.until_idle().await;
        assert!(events.contains(&Event::Problem(AnswerError::OutOfCredit.to_string())));
        rig.send(Command::Ask("Hallo?".into())).await;
        assert!(
            !rig.until_idle()
                .await
                .iter()
                .any(|e| matches!(e, Event::Problem(_)))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn asks_nothing_without_a_question_or_a_picture() {
        let mut silent = Rig::start(World::default()).await;
        silent.hold_key(Duration::from_secs(1)).await;
        assert!(
            silent
                .until_idle()
                .await
                .iter()
                .any(|e| matches!(e, Event::Problem(_)))
        );

        let mut blind = Rig::start(World {
            capture_fails: true,
            ..german_answer()
        })
        .await;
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
        commands
            .send(Command::StartListening)
            .await
            .unwrap_or_else(|_| panic!("ended"));
        assert!(matches!(events.recv().await, Some(Event::Problem(p)) if p.contains("setup")));
    }
}
