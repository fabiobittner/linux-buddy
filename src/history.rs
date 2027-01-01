//! Past questions and answers. They stay on this computer, and the user can delete them.

use std::{
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use gtk::glib;
use serde::{Deserialize, Serialize};

use crate::{
    answer::Exchange,
    config::data_dir,
    drawing::Cue,
    reply::{ReplyParser, ReplyPart},
};

const MAX_ENTRIES: usize = 300;
/// Nobody else on this computer may read the history.
const PRIVATE: u32 = 0o600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// Date and time as the user reads them.
    pub time: String,
    pub question: String,
    /// With its tags, so that the picture can be shown again.
    answer: String,
}

impl Entry {
    fn parts(&self) -> Vec<ReplyPart> {
        let mut parser = ReplyParser::default();
        let mut parts = parser.push(&self.answer);
        parts.extend(parser.finish());
        parts
    }

    /// What was read out, with each command on a line of its own.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for part in self.parts() {
            let (part, is_command) = match part {
                ReplyPart::Sentence(sentence) => (sentence, false),
                ReplyPart::Command(command) => (command, true),
                _ => continue,
            };
            if !text.is_empty() && !text.ends_with('\n') {
                text.push(if is_command { '\n' } else { ' ' });
            }
            text.push_str(&part);
            if is_command {
                text.push('\n');
            }
        }
        text.trim_end().to_owned()
    }

    /// The last command that this answer showed.
    pub fn command(&self) -> Option<String> {
        self.parts().into_iter().rev().find_map(|part| match part {
            ReplyPart::Command(command) => Some(command),
            _ => None,
        })
    }

    /// The picture board of this answer. Marks on the screen are left out, because the screen has
    /// changed since then.
    pub fn picture(&self) -> Vec<Cue> {
        let cues = self.parts().into_iter().filter_map(|part| match part {
            ReplyPart::Board(title) => Some(Cue::Board(title)),
            ReplyPart::Draw(tag) => tag.place(&[]).map(Cue::Draw),
            _ => None,
        });
        cues.collect()
    }
}

pub struct History {
    path: PathBuf,
    entries: Vec<Entry>,
}

impl History {
    /// Reads the history. A damaged file is set aside instead of being overwritten.
    pub fn load(path: PathBuf) -> Self {
        let entries = fs::read_to_string(&path).ok().and_then(|text| {
            serde_json::from_str(&text)
                .inspect_err(|error| {
                    tracing::warn!("{} is damaged: {error}", path.display());
                    if let Err(error) = fs::rename(&path, path.with_extension("damaged")) {
                        tracing::warn!("could not set it aside: {error}");
                    }
                })
                .ok()
        });
        Self {
            path,
            entries: entries.unwrap_or_default(),
        }
    }

    /// The oldest entry comes first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn find(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn add(&mut self, exchange: Exchange, time: String) -> Result<()> {
        let id = self.entries.last().map_or(1, |entry| entry.id + 1);
        let Exchange { question, answer } = exchange;
        self.entries.push(Entry {
            id,
            time,
            question,
            answer,
        });
        let surplus = self.entries.len().saturating_sub(MAX_ENTRIES);
        self.entries.drain(..surplus);
        self.save()
    }

    pub fn clear(&mut self) -> Result<()> {
        self.entries.clear();
        self.save()
    }

    fn save(&self) -> Result<()> {
        write_private(&self.path, &serde_json::to_string(&self.entries)?)
            .context("could not save the history")
    }
}

fn write_private(path: &Path, text: &str) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // Written beside the old file first, so that a crash cannot leave half a history.
    let draft = path.with_extension("new");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(PRIVATE)
        .open(&draft)?;
    file.write_all(text.as_bytes())?;
    fs::rename(&draft, path)?;
    Ok(())
}

pub fn history_file() -> PathBuf {
    data_dir().join("history.json")
}

/// The current date and time in the user's time zone.
pub fn now() -> String {
    glib::DateTime::now_local()
        .and_then(|now| now.format("%Y-%m-%d %H:%M"))
        .map_or_else(|_| String::new(), Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn exchange(question: &str) -> Exchange {
        Exchange {
            question: question.into(),
            answer: "[LANG:en][BOARD:Pump][DRAW:box|0,0,10,10|red||board]This is a pump. \
                     [DRAW:box|0,0,10,10|red||screen1]It pumps water."
                .into(),
        }
    }

    #[test]
    fn keeps_and_forgets() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/history.json");
        let mut history = History::load(path.clone());
        for question in ["a", "b", "c"] {
            history
                .add(exchange(question), "2026-12-27 14:00".into())
                .unwrap();
        }
        let questions = |history: &History| {
            history
                .entries()
                .iter()
                .map(|entry| entry.question.clone())
                .collect::<String>()
        };
        assert_eq!(questions(&History::load(path.clone())), "abc");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            PRIVATE
        );
        history.clear().unwrap();
        assert_eq!(questions(&History::load(path)), "");
    }

    #[test]
    fn drops_the_oldest_when_it_is_full() {
        let folder = tempfile::tempdir().unwrap();
        let mut history = History::load(folder.path().join("history.json"));
        for _ in 0..MAX_ENTRIES + 2 {
            history.add(exchange("a"), String::new()).unwrap();
        }
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        assert_eq!(history.entries()[0].id, 3);
    }

    #[test]
    fn shows_the_text_and_the_picture_again() {
        let folder = tempfile::tempdir().unwrap();
        let mut history = History::load(folder.path().join("history.json"));
        history.add(exchange("a"), String::new()).unwrap();
        let entry = history.find(1).unwrap();
        assert_eq!(entry.text(), "This is a pump. It pumps water.");
        assert_eq!(entry.picture().len(), 2);
    }

    #[test]
    fn keeps_commands_in_full() {
        let answer = "[COMMAND]cd /etc/nixos[/COMMAND]First go to the folder. \
                      [COMMAND]nix flake update[/COMMAND]Then update the pin. [TYPE]";
        let exchange = Exchange {
            question: "a".into(),
            answer: answer.into(),
        };
        let folder = tempfile::tempdir().unwrap();
        let mut history = History::load(folder.path().join("history.json"));
        history.add(exchange, String::new()).unwrap();
        let entry = history.find(1).unwrap();
        let text = "cd /etc/nixos\nFirst go to the folder.\nnix flake update\nThen update the pin.";
        assert_eq!(entry.text(), text);
        assert_eq!(entry.command().as_deref(), Some("nix flake update"));
    }

    #[test]
    fn sets_a_damaged_file_aside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.json");
        fs::write(&path, "[{").unwrap();
        assert!(History::load(path.clone()).entries().is_empty());
        assert!(path.with_extension("damaged").exists());
    }
}
