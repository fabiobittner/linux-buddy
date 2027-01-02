//! A test of every feature on the user's computer. It runs the real conversation, screen,
//! microphone and voice, but with answers written in advance. Claude itself is tested apart, with a
//! made-up picture. The report names durations and results, never anything from the user's screen.

mod guides;

use std::{
    fmt::Write as _,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use async_trait::async_trait;
use futures_util::FutureExt;
use image::imageops::FilterType;
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::{Instant, timeout},
};

pub use guides::{LAST_LINE, SPOT_COLORS, TITLE};

use crate::{
    answer::{AnswerEngine, AnswerError, Claude, Exchange},
    checks::{Check, check_microphone},
    desktop::{Desktop, Phase, gnome::Gnome},
    page::{Page, SHOWN_FROM_HERE, SHOWN_TO_HERE, Unread},
    reply::{ReplyParser, ReplyPart},
    screen::Screen,
    session::{Command, Event, Parts},
    timing::{Times, describe},
};

/// How long the user has for each thing to do.
const PATIENCE: Duration = Duration::from_secs(60);
/// A bit less than SUGGESTIONS_SECONDS in extension.js.
const OFFER_TIME: Duration = Duration::from_secs(14);
/// How long the finished picture stays.
const LOOK_TIME: Duration = Duration::from_secs(4);
/// Enough for the conversation to stop.
const STOP_TIME: Duration = Duration::from_secs(2);
const TEST_SCREEN: &[u8] = include_bytes!("../data/test-screen.png");
/// The top of a long page. The answer to the question about it is further down.
const TEST_PAGE: &[u8] = include_bytes!("../data/test-page.png");
/// The last rule that the picture of the page shows.
const LAST_SHOWN_RULE: usize = 16;
const VOICE_QUESTION: &str = "Where can I change the sound volume?";
const DICTATION: &str = "This is a test of the dictation.";
const SUGGESTION: &str = "Show me the picture";
/// Rows of the made-up settings window: left, top, right, bottom.
const WIFI_ROW: [u32; 4] = [372, 250, 688, 300];
const BLUETOOTH_ROW: [u32; 4] = [372, 312, 688, 362];
const SOUND_ROW: [u32; 4] = [372, 436, 688, 486];
const DIM_ROW: [u32; 4] = [760, 430, 1501, 495];
const TEST_SCREEN_WIDTH: u32 = 1920;
const HAIKU: &str = "claude-haiku-5-5";

/// What the test window shows, and what it asks for.
#[derive(Debug)]
pub enum Update {
    /// The next part begins. The user can skip it at any time.
    Part(String, Arc<Notify>),
    /// What happens now, or what the user has to do.
    Todo(String),
    Question(String, oneshot::Sender<bool>),
    /// Puts the cursor into the text field and sends what arrives there.
    WantText(oneshot::Sender<String>),
    Practice(Practice),
    Finished(String),
    /// The test could not start.
    Problem(String),
}

/// Something in the test window to try a guide on.
#[derive(Debug)]
pub enum Practice {
    /// A long list with a colored spot near its beginning and another one at its end.
    List,
    /// A page that is not there yet.
    Loading,
    /// Looks like a terminal, but runs nothing.
    Terminal {
        command: &'static str,
        /// The user has typed the command and pressed Enter.
        started: oneshot::Sender<()>,
        /// Its output is complete.
        finished: oneshot::Sender<()>,
    },
}

/// What the user can skip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Basics,
    Question,
    Typing,
    Suggestion,
    Board,
    Circle,
    Stop,
    Steps,
    Follow,
    Scroll,
    Loading,
    Command,
    WholePage,
    Menu,
    Dictation,
    Claude,
}

impl Part {
    const ALL: [Self; 16] = [
        Self::Basics,
        Self::Question,
        Self::Typing,
        Self::Suggestion,
        Self::Board,
        Self::Circle,
        Self::Stop,
        Self::Steps,
        Self::Follow,
        Self::Scroll,
        Self::Loading,
        Self::Command,
        Self::WholePage,
        Self::Menu,
        Self::Dictation,
        Self::Claude,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Basics => "Microphone, screen and speech",
            Self::Question => "Question by voice",
            Self::Typing => "Typed question",
            Self::Suggestion => "Suggested question",
            Self::Board => "Picture board",
            Self::Circle => "Circling while speaking",
            Self::Stop => "Stopping an answer",
            Self::Steps => "Step by step",
            Self::Follow => "Marks that stay on their target",
            Self::Scroll => "Scrolling when asked",
            Self::Loading => "Waiting for a page",
            Self::Command => "Typing a command",
            Self::WholePage => "Reading a whole page",
            Self::Menu => "Menu in the top bar",
            Self::Dictation => "Dictation",
            Self::Claude => "Claude",
        }
    }

    /// Whether it asks a question, which comes with a picture of the screen.
    fn needs_screenshots(self) -> bool {
        !matches!(
            self,
            Self::Basics | Self::WholePage | Self::Menu | Self::Dictation | Self::Claude
        )
    }
}

/// Everything that the test works with.
pub struct Bench {
    pub gnome: Arc<Gnome>,
    pub session: mpsc::Sender<Command>,
    pub events: mpsc::UnboundedReceiver<Event>,
    pub updates: async_channel::Sender<crate::backend::Update>,
    pub real: Arc<Parts>,
    /// Missing if the user does not want to spend anything.
    pub claude: Option<ClaudeBench>,
    pub recent: Vec<Times>,
    pub talk_key: String,
    pub dictation_key: String,
    pub typing_key: String,
    /// Whether the icon in the top bar is switched on.
    pub has_icon: bool,
}

/// Makes an engine for a model.
pub type EngineMaker = Box<dyn Fn(&str) -> Result<Claude> + Send + Sync>;

pub struct ClaudeBench {
    pub model: String,
    pub engine: EngineMaker,
}

/// Writes the answer to the question with this number, counted from 0, about these screens.
type Writer = Arc<dyn Fn(usize, &[Screen]) -> String + Send + Sync>;

/// Gives the answers that were written in advance, one after the other.
#[derive(Clone)]
struct Script(Arc<Mutex<(usize, Writer)>>);

impl Default for Script {
    fn default() -> Self {
        let writer: Writer = Arc::new(|_, _| String::new());
        Self(Arc::new(Mutex::new((0, writer))))
    }
}

impl Script {
    fn set(&self, writer: impl Fn(usize, &[Screen]) -> String + Send + Sync + 'static) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = (0, Arc::new(writer));
    }

    fn next(&self, screens: &[Screen]) -> String {
        let (number, writer) = {
            let mut script = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            script.0 += 1;
            (script.0 - 1, Arc::clone(&script.1))
        };
        writer(number, screens)
    }
}

#[async_trait]
impl AnswerEngine for Script {
    async fn answer(
        &self,
        _: &str,
        screens: &[Screen],
        _: &[Exchange],
        _: Option<Unread<'_>>,
        text: mpsc::Sender<String>,
    ) -> Result<(), AnswerError> {
        // A closed channel means that the user moved on.
        text.send(self.next(screens)).await.ok();
        Ok(())
    }
}

impl Bench {
    /// Runs all parts and returns the report.
    pub async fn run(mut self) -> String {
        let mut report = format!("Cresco {} test report\n", env!("CARGO_PKG_VERSION"));
        self.add_recent(&mut report);
        let script = Script::default();
        let parts = Parts {
            desktop: Arc::clone(&self.real.desktop),
            audio: Arc::clone(&self.real.audio),
            ears: Arc::clone(&self.real.ears),
            brain: Arc::new(script.clone()),
            voice: Arc::clone(&self.real.voice),
            has_captions: true,
            reads_pages: false,
        };
        if !self.send(Command::Use(Arc::new(parts))).await {
            return report + "The conversation stopped.\n";
        }
        let may_take_screenshots = self.gnome.may_take_screenshots().await;
        let mut parts = Vec::new();
        for part in Part::ALL {
            match self.obstacle(part, may_take_screenshots) {
                Some(reason) => line(&mut report, part.title(), reason),
                None => parts.push(part),
            }
        }
        for (index, part) in parts.iter().enumerate() {
            let title = format!("{} of {}: {}", index + 1, parts.len(), part.title());
            let skip = Arc::new(Notify::new());
            self.update(Update::Part(title, Arc::clone(&skip))).await;
            let is_skipped = tokio::select! {
                () = skip.notified() => true,
                () = self.test(*part, &script, &mut report) => false,
            };
            if is_skipped {
                line(&mut report, part.title(), "skipped");
            }
            self.calm_down().await;
        }
        report
    }

    /// Why a part can't be tested.
    fn obstacle(&self, part: Part, may_take_screenshots: bool) -> Option<&'static str> {
        match part {
            _ if part.needs_screenshots() && !may_take_screenshots => {
                Some("not tested, because screenshots are not allowed yet")
            }
            Part::WholePage if !self.real.reads_pages => Some("switched off in the settings"),
            Part::Menu if !self.has_icon => Some("the icon is switched off in the settings"),
            Part::Typing if self.typing_key.is_empty() => Some("no key is set"),
            Part::Dictation if self.dictation_key.is_empty() => Some("no key is set"),
            Part::Claude if self.claude.is_none() => Some("not chosen"),
            _ => None,
        }
    }

    async fn test(&mut self, part: Part, script: &Script, report: &mut String) {
        match part {
            Part::Basics => self.test_basics(report).await,
            Part::Question => self.test_question(script, report).await,
            Part::Typing => self.test_typing(script, report).await,
            Part::Suggestion => self.test_suggestion(script, report).await,
            Part::Board => self.test_board(script, report).await,
            Part::Circle => self.test_circle(script, report).await,
            Part::Stop => self.test_stop(script, report).await,
            Part::Steps => self.test_steps(script, report).await,
            Part::Follow => self.test_follow(script, report).await,
            Part::Scroll => self.test_scroll(script, report).await,
            Part::Loading => self.test_loading(script, report).await,
            Part::Command => self.test_command(script, report).await,
            Part::WholePage => self.test_whole_page(report).await,
            Part::Menu => self.test_menu(report).await,
            Part::Dictation => self.test_dictation(report).await,
            Part::Claude => self.test_claude(report).await,
        }
    }

    /// Returns whether the conversation still runs.
    async fn send(&self, command: Command) -> bool {
        self.session.send(command).await.is_ok()
    }

    /// Asks a question for which the script has the answer.
    async fn start(&mut self, question: &str) {
        while self.events.try_recv().is_ok() {}
        self.send(Command::Ask(question.to_owned())).await;
    }

    /// Takes away what a part has left on the screen, also when it was skipped halfway.
    async fn calm_down(&mut self) {
        while self.events.try_recv().is_ok() {}
        self.send(Command::Cancel).await;
        self.wait_for(STOP_TIME, is_idle).await;
        while self.events.try_recv().is_ok() {}
    }

    async fn say(&self, text: &str) {
        self.update(Update::Todo(text.to_owned())).await;
    }

    async fn update(&self, update: Update) {
        if self
            .updates
            .send(crate::backend::Update::Test(update))
            .await
            .is_err()
        {
            tracing::debug!("the window is gone");
        }
    }

    async fn ask(&self, question: &str) -> &'static str {
        let (answer, answered) = oneshot::channel();
        self.update(Update::Question(question.to_owned(), answer))
            .await;
        match timeout(PATIENCE, answered).await {
            Ok(Ok(true)) => "yes",
            Ok(Ok(false)) => "NO",
            _ => "no answer",
        }
    }

    fn add_recent(&self, report: &mut String) {
        for times in &self.recent {
            line(report, "Earlier answer", &describe(times));
        }
    }

    async fn test_basics(&self, report: &mut String) {
        self.say("This part runs by itself. It takes a few seconds.")
            .await;
        self.check_parts(report).await;
        self.check_voice(report).await;
        self.check_screenshots(report).await;
    }

    async fn check_parts(&self, report: &mut String) {
        for check in [Check::Extension, Check::Microphone, Check::Screenshots] {
            let result = match check {
                Check::Extension => self.gnome.start_overlay().await,
                Check::Microphone => check_microphone().await,
                _ if self.gnome.may_take_screenshots().await => Ok(()),
                _ => Err(anyhow::anyhow!("not allowed yet")),
            };
            line(
                report,
                check.title(),
                &outcome(result.map(|()| "works".into())),
            );
        }
    }

    /// Lets the recognition listen to the voice.
    async fn check_voice(&self, report: &mut String) {
        for (language, text) in [
            ("en", VOICE_QUESTION),
            ("de", "Wo kann ich die Lautstärke ändern?"),
        ] {
            let result = async {
                let start = Instant::now();
                let sound = self.real.voice.speak(text, language).await?;
                let spoken = start.elapsed();
                let length = sound.length();
                let start = Instant::now();
                let heard = self.real.ears.transcribe(sound).await?;
                Ok(format!(
                    "{:.2} s to speak {:.1} s, {:.2} s to understand, {}% of the words right",
                    spoken.as_secs_f64(),
                    length.as_secs_f64(),
                    start.elapsed().as_secs_f64(),
                    likeness(text, &heard),
                ))
            };
            line(
                report,
                &format!("Speech ({language})"),
                &outcome(result.await),
            );
        }
    }

    async fn check_screenshots(&self, report: &mut String) {
        for _ in 0..2 {
            let start = Instant::now();
            let result = self.gnome.capture().await.map(|screens| {
                let sizes = screens.iter().map(|screen| {
                    format!(
                        "{}x{} {} KB",
                        screen.width,
                        screen.height,
                        screen.jpeg.len() / 1024
                    )
                });
                let sizes = sizes.collect::<Vec<_>>().join(", ");
                format!("{:.2} s ({sizes})", start.elapsed().as_secs_f64())
            });
            line(report, "Picture of the screen", &outcome(result));
        }
    }

    async fn test_question(&mut self, script: &Script, report: &mut String) {
        script.set(|_, screens| {
            let (w, h) = screens
                .first()
                .map_or((0, 0), |screen| (screen.width, screen.height));
            let (x, y) = (w / 2, h / 2);
            format!(
                "[LANG:en][POINT:{x},{y}:Middle:screen1]I heard you, and I am pointing at the \
                 middle of your screen. [DRAW:circle|{x},{y},{r},{r}|red|Circle|screen1]\
                 [DRAW:arrow|{a},{y},{b},{y}|green|Arrow|screen1]Now I draw a red circle and a \
                 green arrow.",
                r = h / 6,
                a = w / 10,
                b = w / 2 - h / 5,
            )
        });
        self.say(&format!(
            "Hold your key to ask ({}) and say: “{VOICE_QUESTION}” Then let go.",
            self.talk_key
        ))
        .await;
        let heard = self.wait(|event| match event {
            Event::Heard(text) => Some(likeness(VOICE_QUESTION, text)),
            _ => None,
        });
        let name = Part::Question.title();
        let Some(share) = heard.await else {
            line(report, name, "nothing was heard");
            return;
        };
        let times = self.wait_for_times().await;
        line(
            report,
            name,
            &format!("{share}% of the words right, {times}"),
        );
        let seen = self
            .ask(
                "Did you hear the voice, and see the arrow in the middle, the red circle, the \
                 green arrow, and the text at the bottom?",
            )
            .await;
        line(report, "Voice, arrow, marks and captions seen", seen);
        let seen = self
            .ask("And while you spoke: was the arrow a sound wave that moved with your voice?")
            .await;
        line(report, "Sound wave seen", seen);
    }

    async fn test_typing(&mut self, script: &Script, report: &mut String) {
        script.set(|_, _| {
            "[LANG:en]This is the answer to your question. It also appears as text.".to_owned()
        });
        self.say(&format!(
            "Press your key to type ({}). Type any question into the line that opens, and press \
             Enter.",
            self.typing_key
        ))
        .await;
        let name = Part::Typing.title();
        let heard = self.wait(|event| matches!(event, Event::Heard(_)).then_some(()));
        if heard.await.is_none() {
            line(report, name, "nothing was typed");
            return;
        }
        let times = self.wait_for_times().await;
        line(report, name, &times);
        let seen = self
            .ask(
                "Did the line close, and did the answer appear as text at the bottom? It is only \
                 read aloud if you switched on the loudspeaker in the line.",
            )
            .await;
        line(report, "Typed question answered as text", seen);
    }

    async fn test_suggestion(&mut self, script: &Script, report: &mut String) {
        script.set(|number, _| match number {
            0 => format!(
                "[LANG:en]You can click on the question that appears now. [SUGGEST:{SUGGESTION}]"
            ),
            _ => "[LANG:en]That click worked.".to_owned(),
        });
        self.say(&format!(
            "Click “{SUGGESTION}” at the bottom of the screen, as soon as it appears."
        ))
        .await;
        self.start("Test the suggestions").await;
        // They vanish after a while, but reading what to do takes time too.
        let suggestions = [SUGGESTION.to_owned()];
        let mut has_clicked = false;
        for _ in 0..4 {
            let clicked = self.wait_for(OFFER_TIME, |event| {
                matches!(event, Event::Heard(text) if text == SUGGESTION).then_some(())
            });
            has_clicked = clicked.await.is_some();
            if has_clicked {
                break;
            }
            if let Err(error) = self.gnome.suggest(&suggestions).await {
                tracing::warn!("could not show the suggestion again: {error:#}");
            }
        }
        let state = if has_clicked {
            self.wait(is_idle).await;
            "works"
        } else {
            "was not clicked"
        };
        line(report, Part::Suggestion.title(), state);
    }

    async fn test_board(&mut self, script: &Script, report: &mut String) {
        script.set(|_, _| BOARD_ANSWER.to_owned());
        self.say("Look at the picture that builds up.").await;
        self.start("Show me the picture").await;
        self.wait_for_times().await;
        // The board may cover the buttons of the test.
        tokio::time::sleep(LOOK_TIME).await;
        if let Err(error) = self.gnome.close_board().await {
            tracing::warn!("could not close the picture: {error:#}");
        }
        let seen = self
            .ask(
                "Did the picture show a box, a circle, a triangle, a line, moving dashes and an \
                 arrow, and could you read all the labels?",
            )
            .await;
        line(report, Part::Board.title(), seen);
    }

    async fn test_circle(&mut self, script: &Script, report: &mut String) {
        let has_circle = Arc::new(AtomicBool::new(false));
        let found = Arc::clone(&has_circle);
        script.set(move |_, screens| {
            let has_circle = screens.iter().any(|screen| screen.circled.is_some());
            found.store(has_circle, Ordering::Relaxed);
            "[LANG:en]Thank you.".to_owned()
        });
        self.say(&format!(
            "Hold your key to ask ({}), draw a circle around these words with the mouse, and say: \
             “What is this?” Then let go.",
            self.talk_key
        ))
        .await;
        let answered = self.wait(|event| matches!(event, Event::Timed(_)).then_some(()));
        let state = match answered.await {
            None => "nothing was heard",
            Some(()) if has_circle.load(Ordering::Relaxed) => "found the circle",
            Some(()) => "did NOT find the circle",
        };
        line(report, Part::Circle.title(), state);
    }

    async fn test_stop(&mut self, script: &Script, report: &mut String) {
        script.set(|_, _| TALKATIVE_ANSWER.to_owned());
        self.say(&format!(
            "Cresco talks now. Stop it with a short tap on your key to ask ({}).",
            self.talk_key
        ))
        .await;
        self.start("Talk until I stop you").await;
        // The question itself is heard as well.
        self.wait(|event| matches!(event, Event::Heard(_)).then_some(()))
            .await;
        let mut has_tapped = false;
        let stopped = self.wait(|event| match event {
            Event::Phase(Phase::Listening) => {
                has_tapped = true;
                None
            }
            Event::Phase(Phase::Idle) if has_tapped => Some("a tap stopped it"),
            Event::Phase(Phase::Thinking) if has_tapped => {
                Some("the key was held too long for a tap")
            }
            Event::Timed(_) => Some("nobody tapped the key before the end"),
            _ => None,
        });
        let state = stopped.await.unwrap_or("did NOT stop");
        line(report, Part::Stop.title(), state);
    }

    async fn test_menu(&mut self, report: &mut String) {
        let seen = self
            .ask(
                "Click the icon of Cresco in the top bar. Does a menu open, with Settings, \
                 Usage and Quit?",
            )
            .await;
        line(report, Part::Menu.title(), seen);
    }

    async fn test_dictation(&mut self, report: &mut String) {
        let todo = format!(
            "Hold your key to dictate ({}) and say: “{DICTATION}” \
             The text should appear in the field below.",
            self.dictation_key
        );
        self.say(&todo).await;
        let (text, arrived) = oneshot::channel();
        self.update(Update::WantText(text)).await;
        while self.events.try_recv().is_ok() {}
        let name = Part::Dictation.title();
        let Ok(Ok(text)) = timeout(PATIENCE, arrived).await else {
            let state = missing_dictation(std::iter::from_fn(|| self.events.try_recv().ok()));
            line(report, name, &state);
            return;
        };
        line(report, name, &compare_dictation(&text));
        let seen = self
            .ask(&format!(
                "This text arrived in the field: “{}” Is that what you said?",
                text.trim()
            ))
            .await;
        line(report, "Dictated text is what was said", seen);
    }

    async fn test_claude(&self, report: &mut String) {
        let Some(claude) = &self.claude else {
            return;
        };
        self.say(
            "This part runs by itself. Claude gets a made-up picture, and needs about a minute.",
        )
        .await;
        let screen = match test_screen(TEST_SCREEN_WIDTH) {
            Ok(screen) => screen,
            Err(error) => {
                line(report, "Claude", &format!("{error:#}"));
                return;
            }
        };
        let model = claude.model.as_str();
        let variants = [(model, true), (HAIKU, true), (HAIKU, false)];
        for (index, (name, can_think)) in variants.into_iter().enumerate() {
            if index == 1 && model == HAIKU {
                continue;
            }
            let engine = (claude.engine)(name).map(|engine| {
                if can_think {
                    engine
                } else {
                    engine.without_thinking()
                }
            });
            let engine = match engine {
                Ok(engine) => engine,
                Err(error) => {
                    line(report, name, &format!("{error:#}"));
                    return;
                }
            };
            let title = if can_think {
                name.to_owned()
            } else {
                format!("{name}, no thinking")
            };
            for case in &CASES {
                let result = examine(&engine, case, &screen).await;
                line(report, &format!("{title}, {}", case.name), &outcome(result));
            }
            if index == 0 {
                let result = draw(&engine, &screen).await;
                line(report, &format!("{title}, picture"), &outcome(result));
                let result = read_page(&engine).await;
                line(report, &format!("{title}, whole page"), &outcome(result));
                let result = wish(&engine, &screen).await;
                line(report, &format!("{title}, answer style"), &outcome(result));
            }
        }
    }

    /// Waits for an event that matters. `None` if the user takes too long.
    async fn wait<T>(&mut self, find: impl FnMut(&Event) -> Option<T>) -> Option<T> {
        self.wait_for(PATIENCE, find).await
    }

    async fn wait_for<T>(
        &mut self,
        patience: Duration,
        mut find: impl FnMut(&Event) -> Option<T>,
    ) -> Option<T> {
        let search = async {
            while let Some(event) = self.events.recv().await {
                if let Some(found) = find(&event) {
                    return Some(found);
                }
            }
            None
        };
        timeout(patience, search).await.ok().flatten()
    }

    async fn wait_for_times(&mut self) -> String {
        let times = self.wait(|event| match event {
            Event::Timed(times) => Some(describe(times)),
            _ => None,
        });
        times
            .await
            .unwrap_or_else(|| "it did not finish".to_owned())
    }
}

fn is_idle(event: &Event) -> Option<()> {
    (*event == Event::Phase(Phase::Idle)).then_some(())
}

const TALKATIVE_ANSWER: &str = "[LANG:en]Please stop me with a short tap on your key. \
    Until then, I simply go on talking, and I have a lot to say about nothing at all. \
    The sun comes up in the morning, and it goes down again in the evening. \
    Water is wet, stones are hard, and most cats do what they want. \
    A week has seven days, and after the last one it starts all over again. \
    If you can still hear this, the tap has not arrived, or you like to listen to me. \
    This was the last thing that I had to say.";

const BOARD_ANSWER: &str = "[LANG:en][BOARD:Test picture]\
    [DRAW:box|60,100,240,180|blue fill|Box|board]\
    [DRAW:circle|500,190,110,90|purple fill|Circle|board]\
    This is a box and a circle. \
    [DRAW:area|700,280,920,280,810,100|green fill|Triangle|board]\
    [DRAW:line|60,380,300,380|gray|Line|board]Here come a triangle and a line. \
    [DRAW:flow|360,400,500,340,640,400|orange|Moving dashes|board]\
    [DRAW:arrow|720,440,920,360|red|Arrow|board]\
    [DRAW:text|500,560|black|This is a text|board]And moving dashes, an arrow, and a text.";

struct Case {
    name: &'static str,
    question: &'static str,
    language: &'static str,
    /// Where the arrow must land.
    row: [u32; 4],
    is_guide: bool,
}

const CASES: [Case; 4] = [
    Case {
        name: "pointing",
        question: "Where do I change the sound volume?",
        language: "en",
        row: SOUND_ROW,
        is_guide: false,
    },
    Case {
        name: "guide",
        question: "Run me through it: how do I connect my Bluetooth headphones?",
        language: "en",
        row: BLUETOOTH_ROW,
        is_guide: true,
    },
    Case {
        name: "German",
        question: "Wo kann ich das WLAN ausschalten?",
        language: "de",
        row: WIFI_ROW,
        is_guide: false,
    },
    Case {
        name: "described",
        question: "My screen gets darker when I am reading. Where can I stop that?",
        language: "en",
        row: DIM_ROW,
        is_guide: false,
    },
];

fn test_screen(width: u32) -> Result<Screen> {
    made_up_screen(TEST_SCREEN, width)
}

fn made_up_screen(picture: &[u8], width: u32) -> Result<Screen> {
    let picture = image::load_from_memory(picture).context("the test picture is damaged")?;
    let height = width * picture.height() / picture.width();
    crate::screen::whole_picture(&picture.resize_exact(width, height, FilterType::Triangle))
}

/// Asks about the made-up picture, shrunk to a width, and returns one line for each question.
pub async fn ask_about_test_screen(engine: &Claude, width: u32) -> Result<Vec<String>> {
    let screen = test_screen(width)?;
    let mut lines = Vec::new();
    for case in &CASES {
        let result = examine(engine, case, &screen).await;
        lines.push(format!("{}: {}", case.name, outcome(result)));
    }
    Ok(lines)
}

/// Collects a whole answer and the time to its first word, its first sentence and its end.
async fn listen(
    engine: &Claude,
    question: &str,
    screen: &Screen,
    page: Option<Unread<'_>>,
) -> Result<(String, String)> {
    let start = Instant::now();
    let (sender, mut pieces) = mpsc::channel::<String>(64);
    let mut parser = ReplyParser::default();
    let mut answer = String::new();
    let (mut word, mut sentence) = (None, None);
    let reading = async {
        while let Some(piece) = pieces.recv().await {
            word.get_or_insert_with(|| start.elapsed());
            let is_sentence = |part: &ReplyPart| matches!(part, ReplyPart::Sentence(_));
            if parser.push(&piece).iter().any(is_sentence) {
                sentence.get_or_insert_with(|| start.elapsed());
            }
            answer.push_str(&piece);
        }
        Ok(())
    };
    let screens = std::slice::from_ref(screen);
    tokio::try_join!(engine.answer(question, screens, &[], page, sender), reading)?;
    let end = start.elapsed();
    let seconds = |time: Option<Duration>| time.unwrap_or(end).as_secs_f64();
    let times = format!(
        "first word {:.2} s, first sentence {:.2} s, end {:.2} s",
        seconds(word),
        seconds(sentence),
        end.as_secs_f64()
    );
    Ok((answer, times))
}

fn parts(answer: &str) -> Vec<ReplyPart> {
    let mut parser = ReplyParser::default();
    let mut parts = parser.push(answer);
    parts.extend(parser.finish());
    parts
}

async fn examine(engine: &Claude, case: &Case, screen: &Screen) -> Result<String> {
    let (answer, times) = listen(engine, case.question, screen, None).await?;
    Ok(format!("{times}; {}", judge(case, &answer, screen.width)))
}

fn judge(case: &Case, answer: &str, width: u32) -> String {
    let parts = parts(answer);
    let spot = parts.iter().find_map(|part| match part {
        ReplyPart::Point(tag) => {
            Some([tag.x, tag.y].map(|value| value * TEST_SCREEN_WIDTH / width.max(1)))
        }
        _ => None,
    });
    let [left, top, right, bottom] = case.row;
    let mut notes = vec![match spot {
        None => "no arrow".to_owned(),
        Some([x, y]) if (left..=right).contains(&x) && (top..=bottom).contains(&y) => {
            "arrow right".to_owned()
        }
        Some([x, y]) => format!("arrow WRONG at {x},{y}"),
    }];
    let has_language = parts
        .iter()
        .any(|part| matches!(part, ReplyPart::Language(code) if code == case.language));
    if !has_language {
        notes.push("WRONG language".to_owned());
    }
    if parts.contains(&ReplyPart::Next) != case.is_guide {
        let note = if case.is_guide {
            "did NOT wait for a click"
        } else {
            "waits for a click"
        };
        notes.push(note.to_owned());
    }
    let count = |is_kind: fn(&ReplyPart) -> bool| parts.iter().filter(|part| is_kind(part)).count();
    let sentences = count(|part| matches!(part, ReplyPart::Sentence(_)));
    let suggestions = count(|part| matches!(part, ReplyPart::Suggestion(_)));
    notes.push(format!("{sentences} sentences, {suggestions} suggestions"));
    notes.join(", ")
}

/// The answer goes into the report, so that the picture can be looked at later. It is about a heat
/// pump and nothing else.
async fn draw(engine: &Claude, screen: &Screen) -> Result<String> {
    let (answer, times) = listen(engine, "Show me how a heat pump works.", screen, None).await?;
    let written = answer.matches("[DRAW:").count();
    let parts = parts(&answer);
    let usable = parts
        .iter()
        .filter(|part| matches!(part, ReplyPart::Draw(tag) if tag.clone().place(&[]).is_some()))
        .count();
    let board = if parts.iter().any(|part| matches!(part, ReplyPart::Board(_))) {
        "board opened"
    } else {
        "NO board"
    };
    Ok(format!(
        "{times}; {board}, {usable} of {written} drawings usable\n{answer}"
    ))
}

/// The answer is only in the text of a made-up page, and not in the picture of its top.
async fn read_page(engine: &Claude) -> Result<String> {
    let screen = made_up_screen(TEST_PAGE, TEST_SCREEN_WIDTH)?;
    let page = async { Ok(shop_rules()) }.boxed();
    let question = "What is the refund code on this page?";
    let (answer, times) = listen(engine, question, &screen, Some(page)).await?;
    Ok(format!("{times}; {}", judge_page_answer(&answer)))
}

fn shop_rules() -> Page {
    let rule = |number| format!("Rule {number}: Goods come back within a month.\n");
    let shown: String = (1..=LAST_SHOWN_RULE).map(rule).collect();
    let others: String = (LAST_SHOWN_RULE + 1..=100).map(rule).collect();
    Page {
        title: "Shop rules".to_owned(),
        text: format!(
            "{SHOWN_FROM_HERE}\n{shown}{SHOWN_TO_HERE}\n{others}The refund code is MARMALADE 42.\n"
        ),
        is_cut: false,
    }
}

/// Shows an answer that misses the code, because it tells why.
fn judge_page_answer(answer: &str) -> String {
    if answer.to_lowercase().contains("marmalade") {
        "found the answer".to_owned()
    } else {
        format!("did NOT find the answer: “{}”", answer.trim())
    }
}

/// Only looks at the answer. The wish does not get into the settings.
async fn wish(engine: &Claude, screen: &Screen) -> Result<String> {
    let question = "From now on, please give me shorter answers.";
    let (answer, times) = listen(engine, question, screen, None).await?;
    let is_noted = |part: &ReplyPart| matches!(part, ReplyPart::Style(style) if !style.is_empty());
    let state = if parts(&answer).iter().any(is_noted) {
        "noted the wish"
    } else {
        "did NOT note the wish"
    };
    Ok(format!("{times}; {state}"))
}

/// Only shows the words if some of them differ.
fn compare_dictation(text: &str) -> String {
    let share = likeness(DICTATION, text);
    let result = format!("{share}% of the words right");
    if share == 100 {
        return result;
    }
    format!(
        "{result}, expected “{DICTATION}”, understood “{}”",
        text.trim()
    )
}

/// Says how far a dictation got whose text never reached the field.
fn missing_dictation(events: impl Iterator<Item = Event>) -> String {
    let (mut has_started, mut has_heard) = (false, false);
    for event in events {
        has_started |= event == Event::Phase(Phase::Dictating);
        has_heard |= matches!(event, Event::Heard(_));
    }
    match (has_started, has_heard) {
        (_, true) => "heard you, but NO text arrived in the field",
        (true, false) => "the key was held, but no words were heard",
        (false, false) => "not tried, nobody held the key",
    }
    .to_owned()
}

fn line(report: &mut String, name: &str, text: &str) {
    // Writing into a string cannot fail.
    writeln!(report, "- {name}: {text}").ok();
}

fn outcome(result: Result<String>) -> String {
    result.unwrap_or_else(|error| format!("PROBLEM: {error:#}"))
}

/// The share of the expected words that were heard, in percent.
fn likeness(expected: &str, heard: &str) -> usize {
    let words = |text: &str| {
        text.to_lowercase()
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let (expected, heard) = (words(expected), words(heard));
    let found = expected.iter().filter(|word| heard.contains(word)).count();
    found * 100 / expected.len().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("Where can I change the sound volume?", 100)]
    #[case("where can i change the sound", 85)]
    #[case("", 0)]
    fn compares_words(#[case] heard: &str, #[case] share: usize) {
        assert_eq!(likeness(VOICE_QUESTION, heard), share);
    }

    #[rstest]
    #[case(
        "[LANG:en][POINT:500,340:Bluetooth:screen1]Click on Bluetooth. [NEXT]",
        "arrow right, 1 sentences, 0 suggestions"
    )]
    #[case(
        "[LANG:de][POINT:5,5:Oops:screen1]Click there.",
        "arrow WRONG at 5,5, WRONG language, did NOT wait for a click, 1 sentences, 0 suggestions"
    )]
    fn judges_an_answer(#[case] answer: &str, #[case] expected: &str) {
        assert_eq!(judge(&CASES[1], answer, 1920), expected);
    }

    #[rstest]
    #[case(vec![], "not tried")]
    #[case(vec![Event::Phase(Phase::Dictating)], "the key was held")]
    #[case(vec![Event::Phase(Phase::Dictating), Event::Heard("Hi".into())], "heard you")]
    fn tells_an_untried_dictation_from_a_lost_one(
        #[case] events: Vec<Event>,
        #[case] expected: &str,
    ) {
        assert!(missing_dictation(events.into_iter()).starts_with(expected));
    }

    #[test]
    fn shows_only_a_dictation_that_differs() {
        assert_eq!(compare_dictation(DICTATION), "100% of the words right");
        assert_eq!(
            compare_dictation("This is a test of the station. "),
            "85% of the words right, expected “This is a test of the dictation.”, understood “This \
             is a test of the station.”"
        );
    }

    #[test]
    fn sends_the_made_up_picture_at_its_own_size() {
        let screen = test_screen(1920).unwrap();
        assert_eq!((screen.width, screen.height), (1920, 1200));
    }

    #[rstest]
    #[case("[LANG:en]The refund code is Marmalade 42.", "found the answer")]
    #[case(
        "[LANG:en]I cannot see one.",
        "did NOT find the answer: “[LANG:en]I cannot see one.”"
    )]
    fn judges_an_answer_about_a_page(#[case] answer: &str, #[case] expected: &str) {
        assert_eq!(judge_page_answer(answer), expected);
    }

    #[test]
    fn the_refund_code_is_below_the_visible_part() {
        let screen = made_up_screen(TEST_PAGE, TEST_SCREEN_WIDTH).unwrap();
        assert_eq!((screen.width, screen.height), (1920, 1200));
        let text = shop_rules().text;
        assert!(text.find("MARMALADE") > text.find(SHOWN_TO_HERE));
    }

    #[test]
    fn judges_an_answer_about_a_smaller_picture() {
        let answer = "[LANG:en][POINT:250,170:Bluetooth:screen1]Click on Bluetooth. [NEXT]";
        assert!(judge(&CASES[1], answer, 960).starts_with("arrow right"));
    }

    #[test]
    fn every_drawing_of_the_test_picture_is_valid() {
        let parts = parts(BOARD_ANSWER);
        let drawings = parts.iter().filter_map(|part| match part {
            ReplyPart::Draw(tag) => Some(tag.clone().place(&[]).is_some()),
            _ => None,
        });
        assert_eq!(drawings.collect::<Vec<_>>(), [true; 7]);
    }
}
