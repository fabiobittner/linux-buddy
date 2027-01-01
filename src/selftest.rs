//! A test of every feature on the user's computer. It runs the real conversation, screen,
//! microphone and voice, but with answers written in advance. Claude itself is tested apart, with a
//! made-up picture. The report names durations and results, never anything from the user's screen.

use std::{
    collections::VecDeque,
    fmt::Write as _,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use async_trait::async_trait;
use image::imageops::FilterType;
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::{Instant, timeout},
};

use crate::{
    answer::{AnswerEngine, AnswerError, Claude, Exchange},
    checks::{Check, check_microphone},
    desktop::{Desktop, Phase, gnome::Gnome},
    page::Unread,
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
const TEST_SCREEN: &[u8] = include_bytes!("../data/test-screen.png");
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
    /// The test works on its own.
    Busy(String),
    /// Something to do. The user can skip it.
    Todo(String, Arc<Notify>),
    Question(String, oneshot::Sender<bool>),
    /// Puts the cursor into the text field and sends what arrives there.
    WantText(oneshot::Sender<String>),
    Finished(String),
    /// The test could not start.
    Problem(String),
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
}

/// Makes an engine for a model.
pub type EngineMaker = Box<dyn Fn(&str) -> Result<Claude> + Send + Sync>;

pub struct ClaudeBench {
    pub model: String,
    pub engine: EngineMaker,
}

/// Gives the answers that were written in advance, one after the other.
#[derive(Clone, Default)]
struct Script {
    answers: Arc<Mutex<VecDeque<String>>>,
    has_seen_circle: Arc<AtomicBool>,
}

impl Script {
    fn set(&self, answers: &[&str]) {
        *self.answers.lock().unwrap_or_else(PoisonError::into_inner) =
            answers.iter().map(|answer| (*answer).to_owned()).collect();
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
        let has_circle = screens.iter().any(|screen| screen.circled.is_some());
        self.has_seen_circle.store(has_circle, Ordering::Relaxed);
        let answer = self
            .answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        let answer = answer.unwrap_or_else(|| "[LANG:en]This part of the test is over.".into());
        // A closed channel means that the user moved on.
        text.send(answer).await.ok();
        Ok(())
    }
}

enum Waited<T> {
    Found(T),
    Skipped,
    TooLong,
}

impl Bench {
    /// Runs all parts and returns the report.
    pub async fn run(mut self) -> String {
        let mut report = format!("Linux Buddy {} test report\n", env!("CARGO_PKG_VERSION"));
        self.add_recent(&mut report);
        self.update(Update::Busy("Checking the parts…".to_owned()))
            .await;
        self.check_parts(&mut report).await;
        self.check_voice(&mut report).await;
        let script = Script::default();
        let width_and_height = self.check_screenshots(&mut report).await;
        let parts = Parts {
            desktop: Arc::clone(&self.real.desktop),
            audio: Arc::clone(&self.real.audio),
            ears: Arc::clone(&self.real.ears),
            brain: Arc::new(script.clone()),
            voice: Arc::clone(&self.real.voice),
            has_captions: true,
            reads_pages: false,
        };
        if self
            .session
            .send(Command::Use(Arc::new(parts)))
            .await
            .is_err()
        {
            return report + "The conversation stopped.\n";
        }
        if let Some((width, height)) = width_and_height {
            self.test_question(&script, width, height, &mut report)
                .await;
            self.test_circle(&script, &mut report).await;
            self.test_guide(&script, width, &mut report).await;
        }
        self.test_dictation(&mut report).await;
        if let Some(claude) = self.claude.take() {
            self.test_claude(&claude, &mut report).await;
        }
        report
    }

    async fn say(&self, text: &str) -> Arc<Notify> {
        let skip = Arc::new(Notify::new());
        self.update(Update::Todo(text.to_owned(), Arc::clone(&skip)))
            .await;
        skip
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

    /// Returns the size of the first screen.
    async fn check_screenshots(&self, report: &mut String) -> Option<(u32, u32)> {
        let mut size = None;
        for _ in 0..2 {
            let start = Instant::now();
            let result = self.gnome.capture().await.map(|screens| {
                size = screens.first().map(|screen| (screen.width, screen.height));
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
        size
    }

    async fn test_question(&mut self, script: &Script, w: u32, h: u32, report: &mut String) {
        let (x, y) = (w / 2, h / 2);
        script.set(&[
            &format!(
                "[LANG:en][POINT:{x},{y}:Middle:screen1]I heard you, and I am pointing at the \
                 middle of your screen. [DRAW:circle|{x},{y},{r},{r}|red|Circle|screen1]\
                 [DRAW:arrow|{a},{y},{b},{y}|green|Arrow|screen1]Now I draw a red circle and a \
                 green arrow. [SUGGEST:{SUGGESTION}]",
                r = h / 6,
                a = w / 10,
                b = w / 2 - h / 5,
            ),
            BOARD_ANSWER,
        ]);
        let todo = format!(
            "Hold your key to ask ({}) and say: “{VOICE_QUESTION}” Then let go.",
            self.talk_key
        );
        let skip = self.say(&todo).await;
        let heard = self.wait(&skip, |event| match event {
            Event::Heard(text) => Some(likeness(VOICE_QUESTION, text)),
            _ => None,
        });
        let Some(share) = heard.await else {
            line(report, "Question by voice", "skipped, or nothing was heard");
            return;
        };
        let times = self.wait_for_times(&skip).await;
        line(
            report,
            "Question by voice",
            &format!("{share}% of the words right, {times}"),
        );

        let skip = self
            .say(&format!(
                "Now click “{SUGGESTION}” at the bottom of the screen."
            ))
            .await;
        // They vanish after a while, but reading what to do takes time too.
        let suggestions = [SUGGESTION.to_owned()];
        let mut has_clicked = false;
        for _ in 0..4 {
            let clicked = self.wait_for(OFFER_TIME, &skip, |event| match event {
                Event::Heard(text) => Some(text == SUGGESTION),
                _ => None,
            });
            match clicked.await {
                Waited::Found(is_right) => has_clicked = is_right,
                Waited::Skipped => (),
                Waited::TooLong => {
                    if let Err(error) = self.gnome.suggest(&suggestions).await {
                        tracing::warn!("could not show the suggestion again: {error:#}");
                    }
                    continue;
                }
            }
            break;
        }
        let state = if has_clicked {
            "works"
        } else {
            "was not clicked"
        };
        line(report, "Suggested question", state);
        self.test_board(has_clicked, report).await;
        let seen = self
            .ask(
                "And before the picture: did you hear the voice, and see the arrow in the middle, \
                 the red circle, the green arrow, and the text at the bottom?",
            )
            .await;
        line(report, "Voice, arrow, marks and captions seen", seen);
    }

    /// The board opens as the answer to the suggested question.
    async fn test_board(&mut self, is_open: bool, report: &mut String) {
        if !is_open
            && self
                .session
                .send(Command::Ask(SUGGESTION.to_owned()))
                .await
                .is_err()
        {
            return;
        }
        let skip = self.say("Look at the picture that builds up.").await;
        self.wait_for_times(&skip).await;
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
        line(report, "Picture board", seen);
    }

    async fn test_circle(&mut self, script: &Script, report: &mut String) {
        script.set(&["[LANG:en]Thank you."]);
        let todo = format!(
            "Hold your key to ask ({}), draw a circle around these words with the mouse, and say: \
             “What is this?” Then let go.",
            self.talk_key
        );
        let skip = self.say(&todo).await;
        while self.events.try_recv().is_ok() {}
        let answered = self.wait(&skip, |event| {
            matches!(event, Event::Timed(_)).then_some(())
        });
        let state = match answered.await {
            None => "skipped, or nothing was heard",
            Some(()) if script.has_seen_circle.load(Ordering::Relaxed) => "found the circle",
            Some(()) => "did NOT find the circle",
        };
        line(report, "Circling while speaking", state);
        self.wait(&skip, |event| {
            (*event == Event::Phase(Phase::Idle)).then_some(())
        })
        .await;
    }

    async fn test_guide(&mut self, script: &Script, width: u32, report: &mut String) {
        script.set(&[
            &format!(
                "[LANG:en][POINT:{},14:Clock:screen1][NEXT]Click on the clock at the top of the \
                 screen, right now, while I am still talking. I will simply go on talking until \
                 you have clicked, because this is the part that did not work before. You do not \
                 have to wait until I am done, so please do not be polite.",
                width / 2
            ),
            "[LANG:en]Well done, that click counted.",
        ]);
        let skip = self
            .say("Click where the arrow points, while Linux Buddy is still talking.")
            .await;
        while self.events.try_recv().is_ok() {}
        if self
            .session
            .send(Command::Ask("Test the steps".to_owned()))
            .await
            .is_err()
        {
            return;
        }
        let mut has_waited = false;
        let mut has_spoken = false;
        let clicked = self.wait(&skip, |event| match event {
            Event::Phase(Phase::Speaking) => {
                has_spoken = true;
                None
            }
            Event::Phase(Phase::Waiting) => {
                has_waited = true;
                None
            }
            Event::Phase(Phase::Thinking) if has_spoken => Some(()),
            _ => None,
        });
        if clicked.await.is_none() {
            line(report, "Step by step", "no click arrived");
            self.session.send(Command::Cancel).await.ok();
            return;
        }
        let when = if has_waited {
            "only after the voice"
        } else {
            "during the voice"
        };
        let times = self.wait_for_times(&skip).await;
        line(
            report,
            "Step by step",
            &format!("click counted {when}, then {times}"),
        );
        self.wait(&skip, |event| {
            (*event == Event::Phase(Phase::Idle)).then_some(())
        })
        .await;
    }

    async fn test_dictation(&mut self, report: &mut String) {
        if self.dictation_key.is_empty() {
            line(report, "Dictation", "no key is set");
            return;
        }
        let todo = format!(
            "Hold your key to dictate ({}) and say: “{DICTATION}” \
             The text should appear in the field below.",
            self.dictation_key
        );
        let skip = self.say(&todo).await;
        let (text, arrived) = oneshot::channel();
        self.update(Update::WantText(text)).await;
        while self.events.try_recv().is_ok() {}
        let state = tokio::select! {
            result = timeout(PATIENCE, arrived) => match result {
                Ok(Ok(text)) => format!("{}% of the words right", likeness(DICTATION, &text)),
                _ => missing_dictation(std::iter::from_fn(|| self.events.try_recv().ok())),
            },
            () = skip.notified() => "skipped".to_owned(),
        };
        line(report, "Dictation", &state);
    }

    async fn test_claude(&self, claude: &ClaudeBench, report: &mut String) {
        self.update(Update::Busy(
            "Asking Claude about a made-up picture. This takes about a minute.".to_owned(),
        ))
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
            }
        }
    }

    /// Waits for an event that matters. `None` if the user skips or takes too long.
    async fn wait<T>(&mut self, skip: &Notify, find: impl FnMut(&Event) -> Option<T>) -> Option<T> {
        match self.wait_for(PATIENCE, skip, find).await {
            Waited::Found(found) => Some(found),
            Waited::Skipped | Waited::TooLong => None,
        }
    }

    async fn wait_for<T>(
        &mut self,
        patience: Duration,
        skip: &Notify,
        mut find: impl FnMut(&Event) -> Option<T>,
    ) -> Waited<T> {
        let search = async {
            while let Some(event) = self.events.recv().await {
                if let Some(found) = find(&event) {
                    return Waited::Found(found);
                }
            }
            Waited::Skipped
        };
        tokio::select! {
            found = timeout(patience, search) => found.unwrap_or(Waited::TooLong),
            () = skip.notified() => Waited::Skipped,
        }
    }

    async fn wait_for_times(&mut self, skip: &Notify) -> String {
        let times = self.wait(skip, |event| match event {
            Event::Timed(times) => Some(describe(times)),
            _ => None,
        });
        times
            .await
            .unwrap_or_else(|| "it did not finish".to_owned())
    }
}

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
    let picture = image::load_from_memory(TEST_SCREEN).context("the test picture is damaged")?;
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
async fn listen(engine: &Claude, question: &str, screen: &Screen) -> Result<(String, String)> {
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
    tokio::try_join!(engine.answer(question, screens, &[], None, sender), reading)?;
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
    let (answer, times) = listen(engine, case.question, screen).await?;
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
    let (answer, times) = listen(engine, "Show me how a heat pump works.", screen).await?;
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
    fn sends_the_made_up_picture_at_its_own_size() {
        let screen = test_screen(1920).unwrap();
        assert_eq!((screen.width, screen.height), (1920, 1200));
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
