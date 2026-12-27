//! The part of the settings that checks what works.

use gtk::prelude::*;
use tokio::sync::mpsc;

use super::{SPACING, heading, on_click, text_label, vertical};
use crate::{backend::Request, checks::Check};

pub struct ChecksPart {
    run: gtk::Button,
    /// Opens the test of all features.
    pub test: gtk::Button,
    rows: [Row; Check::ALL.len()],
}

struct Row {
    check: Check,
    state: gtk::Label,
    fix: gtk::Button,
}

impl ChecksPart {
    pub fn new(requests: &mpsc::Sender<Request>, key_entry: &gtk::Box) -> Self {
        let run = gtk::Button::with_mnemonic("Check _everything");
        on_click(&run, requests, || Request::RunChecks);
        let rows = Check::ALL.map(|check| {
            let fix = gtk::Button::with_label("Fix");
            fix.set_valign(gtk::Align::Center);
            fix.set_visible(false);
            fix.update_property(&[gtk::accessible::Property::Label(&format!(
                "Fix: {}",
                check.title()
            ))]);
            match check {
                // The text says what to do.
                Check::Extension => (),
                Check::Microphone => on_click(&fix, requests, || Request::OpenSoundSettings),
                Check::Screenshots => on_click(&fix, requests, || Request::AllowScreenshots),
                Check::Speech => on_click(&fix, requests, || Request::InstallModels),
                Check::Claude => {
                    let entry = key_entry.clone();
                    fix.connect_clicked(move |_| {
                        entry.child_focus(gtk::DirectionType::TabForward);
                    });
                }
            }
            Row { check, state: text_label(""), fix }
        });
        let test = gtk::Button::with_mnemonic("_Test every feature…");
        let part = Self { run, test, rows };
        let states: Vec<_> = part.rows.iter().map(|row| row.state.clone()).collect();
        part.run.connect_clicked(move |run| {
            run.set_sensitive(false);
            for state in &states {
                state.set_text("Checking…");
                state.remove_css_class("error");
                state.set_visible(true);
            }
        });
        part
    }

    pub fn widget(&self) -> gtk::Box {
        let area = vertical(SPACING);
        area.append(&heading("Does everything work?"));
        for row in &self.rows {
            let texts = vertical(2);
            texts.set_hexpand(true);
            texts.append(&text_label(row.check.title()));
            texts.append(&row.state);
            row.state.set_visible(false);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
            line.append(&texts);
            line.append(&row.fix);
            area.append(&line);
        }
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        buttons.append(&self.run);
        buttons.append(&self.test);
        area.append(&buttons);
        area
    }

    pub fn show(&self, check: Check, problem: Option<&str>) {
        let Some(row) = self.rows.iter().find(|row| row.check == check) else {
            return;
        };
        match problem {
            None => {
                row.state.remove_css_class("error");
                row.state.set_text("✓ Works");
            }
            Some(problem) => {
                row.state.add_css_class("error");
                row.state.set_text(problem);
            }
        }
        row.fix.set_visible(problem.is_some() && check != Check::Extension);
        if Check::ALL.last() == Some(&check) {
            self.run.set_sensitive(true);
        }
    }
}
