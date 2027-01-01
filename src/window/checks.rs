//! The part of the settings that checks what works.

use adw::prelude::*;
use tokio::sync::mpsc;

use super::{SPACING, on_click};
use crate::{backend::Request, checks::Check};

pub struct ChecksPart {
    run: gtk::Button,
    /// Opens the test of all features.
    pub test: gtk::Button,
    rows: [Row; Check::ALL.len()],
}

struct Row {
    check: Check,
    line: adw::ActionRow,
    icon: gtk::Image,
    fix: gtk::Button,
}

impl ChecksPart {
    pub fn new(requests: &mpsc::Sender<Request>, key_entry: &adw::PreferencesGroup) -> Self {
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
            let line = adw::ActionRow::builder().title(check.title()).build();
            let icon = gtk::Image::builder().visible(false).build();
            line.add_suffix(&fix);
            line.add_suffix(&icon);
            Row {
                check,
                line,
                icon,
                fix,
            }
        });
        let test = gtk::Button::with_mnemonic("_Test every feature…");
        let part = Self { run, test, rows };
        let states: Vec<_> = part
            .rows
            .iter()
            .map(|row| (row.line.clone(), row.icon.clone()))
            .collect();
        part.run.connect_clicked(move |run| {
            run.set_sensitive(false);
            for (line, icon) in &states {
                line.set_subtitle("Checking…");
                icon.set_visible(false);
            }
        });
        part
    }

    pub fn widget(&self) -> adw::PreferencesGroup {
        let area = adw::PreferencesGroup::builder()
            .title("Does Everything Work?")
            .build();
        for row in &self.rows {
            area.add(&row.line);
        }
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        buttons.set_margin_top(SPACING);
        buttons.append(&self.run);
        buttons.append(&self.test);
        area.add(&buttons);
        area
    }

    pub fn show(&self, check: Check, problem: Option<&str>) {
        let Some(row) = self.rows.iter().find(|row| row.check == check) else {
            return;
        };
        row.line.set_subtitle(problem.unwrap_or("Works"));
        let (icon, class) = match problem {
            None => ("object-select-symbolic", "success"),
            Some(_) => ("dialog-warning-symbolic", "error"),
        };
        row.icon.set_icon_name(Some(icon));
        row.icon.set_css_classes(&[class]);
        row.icon.set_visible(true);
        row.fix
            .set_visible(problem.is_some() && check != Check::Extension);
        if Check::ALL.last() == Some(&check) {
            self.run.set_sensitive(true);
        }
    }
}
