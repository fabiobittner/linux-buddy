//! What the conversation needs from a desktop. Each family of desktops gets one implementation.

pub mod gnome;

use anyhow::Result;
use async_trait::async_trait;

use crate::{
    drawing::Drawing,
    screen::{Screen, Target},
};

/// What the arrow shows the user while they wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Listening,
    Thinking,
    Speaking,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Listening => "listening",
            Self::Thinking => "thinking",
            Self::Speaking => "speaking",
        }
    }
}

#[async_trait]
pub trait Desktop: Send + Sync {
    async fn capture(&self) -> Result<Vec<Screen>>;
    async fn show(&self, phase: Phase) -> Result<()>;
    async fn point(&self, target: &Target) -> Result<()>;
    /// Shows an empty picture board, in place of the one before.
    async fn open_board(&self, title: &str) -> Result<()>;
    async fn close_board(&self) -> Result<()>;
    async fn draw(&self, drawing: &Drawing) -> Result<()>;
}
