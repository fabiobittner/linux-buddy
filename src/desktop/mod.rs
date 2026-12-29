//! What the conversation needs from a desktop. Each family of desktops gets one implementation.

pub mod gnome;

use anyhow::Result;
use async_trait::async_trait;

use crate::{
    drawing::Drawing,
    page::Page,
    screen::{Screen, Target, Trace},
};

/// What the arrow shows the user while they wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Listening,
    Thinking,
    Speaking,
    /// The arrow stays where it is until the user has clicked there.
    Waiting,
    WaitingForScroll,
    Dictating,
    /// The dictation is over, and its text will appear in a moment.
    Writing,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Listening => "listening",
            Self::Thinking => "thinking",
            Self::Speaking => "speaking",
            Self::Waiting => "waiting",
            Self::WaitingForScroll => "waitingForScroll",
            Self::Dictating => "dictating",
            Self::Writing => "writing",
        }
    }
}

#[async_trait]
pub trait Desktop: Send + Sync {
    async fn capture(&self) -> Result<Vec<Screen>>;
    /// The title of the window that the user is working in.
    async fn window(&self) -> Result<Option<String>>;
    /// Reads the whole text of a window, also what is only visible after scrolling.
    async fn read_page(&self, window: &str) -> Result<Page>;
    /// Where the mouse went while the user was speaking.
    async fn trail(&self) -> Result<Vec<Trace>>;
    async fn show(&self, phase: Phase) -> Result<()>;
    async fn point(&self, target: &Target) -> Result<()>;
    /// Shows an empty picture board, in place of the one before.
    async fn open_board(&self, title: &str) -> Result<()>;
    async fn close_board(&self) -> Result<()>;
    async fn draw(&self, drawing: &Drawing) -> Result<()>;
    /// Whether the user surely still holds the key.
    async fn is_key_held(&self) -> bool;
    /// Shows the sentence that is being read out.
    async fn caption(&self, text: &str) -> Result<()>;
    /// Offers questions to click on. The choice comes back as a command.
    async fn suggest(&self, questions: &[String]) -> Result<()>;
    /// Returns once the user has clicked at the spot that the arrow points to. A click since the
    /// arrow set off counts as well.
    async fn wait_for_click(&self) -> Result<()>;
    /// Returns once the user has scrolled the window in front or under the mouse and has stopped.
    /// Scrolling since the last picture counts as well.
    async fn wait_for_scroll(&self) -> Result<()>;
    /// Gives menus and windows time to open after a click.
    async fn settle(&self);
    /// Puts text into the app that the user is working in.
    async fn insert(&self, text: &str) -> Result<()>;
}
