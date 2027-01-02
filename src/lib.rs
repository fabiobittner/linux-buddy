//! Cresco: hold a key, ask out loud, hear the answer, and see where to click.
//!
//! [`session`] runs the conversation and knows nothing about the desktop. The parts it needs are
//! traits: [`speech::SpeechToText`], [`speech::TextToSpeech`], [`answer::AnswerEngine`],
//! [`audio::AudioDevice`] and [`desktop::Desktop`].

pub mod answer;
pub mod audio;
pub mod autostart;
pub mod backend;
pub mod checks;
pub mod config;
pub mod content;
pub mod desktop;
pub mod drawing;
pub mod former;
pub mod gesture;
pub mod greeting;
pub mod history;
pub mod look;
pub mod pacing;
pub mod page;
pub mod reply;
pub mod screen;
pub mod secrets;
pub mod selftest;
pub mod session;
pub mod speech;
pub mod timing;
pub mod usage;
pub mod window;

/// Desktop file name, D-Bus name and portal identity of the app.
pub const APP_ID: &str = "io.github.fabiobittner.Cresco";
/// Holds the files of the app, in the folders of the user for settings and for data.
pub const FOLDER: &str = "cresco";
