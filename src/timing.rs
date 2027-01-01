//! Measures where the time of an answer goes. Holds durations only, never any content.

use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

use tokio::time::Instant;

/// The moments of an answer, in their usual order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// Menus and windows have stopped opening after a click.
    Settled,
    /// The spoken question became text.
    Understood,
    /// The picture of the screen is ready.
    Pictured,
    /// Claude wrote the first word.
    FirstWord,
    /// Claude finished the first sentence.
    FirstSentence,
    /// The voice for the first sentence is ready, and the user hears it.
    Heard,
}

impl Moment {
    pub fn title(self) -> &'static str {
        match self {
            Self::Settled => "screen settled",
            Self::Understood => "speech understood",
            Self::Pictured => "picture ready",
            Self::FirstWord => "Claude's first word",
            Self::FirstSentence => "Claude's first sentence",
            Self::Heard => "voice starts",
        }
    }
}

/// How long after the start each moment came.
pub type Times = Vec<(Moment, Duration)>;

/// Starts when the user lets go of the key, sends a question, or clicks.
#[derive(Debug)]
pub struct Stopwatch {
    start: Instant,
    moments: Mutex<Times>,
}

impl Stopwatch {
    pub fn since(start: Instant) -> Self {
        Self {
            start,
            moments: Mutex::default(),
        }
    }

    /// Only the first time counts.
    pub fn note(&self, moment: Moment) {
        let mut moments = self.moments.lock().unwrap_or_else(PoisonError::into_inner);
        if moments.iter().all(|(known, _)| *known != moment) {
            moments.push((moment, self.start.elapsed()));
        }
    }

    pub fn times(&self) -> Times {
        self.moments
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Writes `picture ready 0.42 s, voice starts 2.10 s`.
pub fn describe(times: &Times) -> String {
    let parts = times
        .iter()
        .map(|(moment, time)| format!("{} {:.2} s", moment.title(), time.as_secs_f64()));
    parts.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn notes_each_moment_once() {
        let watch = Stopwatch::since(Instant::now());
        tokio::time::sleep(Duration::from_millis(500)).await;
        watch.note(Moment::Pictured);
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        watch.note(Moment::Pictured);
        watch.note(Moment::Heard);
        assert_eq!(
            describe(&watch.times()),
            "picture ready 0.50 s, voice starts 1.50 s"
        );
    }
}
