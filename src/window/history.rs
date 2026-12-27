//! The page with past questions and answers.

use gtk::prelude::*;
use tokio::sync::mpsc;

use super::{SPACING, heading, on_click, scrolled, submit, text_label, vertical};
use crate::{backend::Request, history::Entry};

pub struct HistoryPage {
    requests: mpsc::Sender<Request>,
    list: gtk::Box,
    clear: gtk::MenuButton,
}

impl HistoryPage {
    pub fn new(requests: mpsc::Sender<Request>) -> Self {
        // Asks again, because deleted answers cannot be brought back.
        let confirm = gtk::Button::with_label("Delete everything for good");
        confirm.add_css_class("destructive-action");
        on_click(&confirm, &requests, || Request::ClearHistory);
        let popover = gtk::Popover::builder().child(&confirm).build();
        let shown = popover.clone();
        confirm.connect_clicked(move |_| shown.popdown());
        let clear = gtk::MenuButton::builder()
            .label("Delete all")
            .popover(&popover)
            .halign(gtk::Align::End)
            .build();
        Self { requests, list: vertical(SPACING * 2), clear }
    }

    pub fn widget(&self) -> gtk::ScrolledWindow {
        let top = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        let title = heading("Past questions");
        title.set_hexpand(true);
        top.append(&title);
        top.append(&self.clear);
        scrolled(&[top.upcast_ref(), self.list.upcast_ref()])
    }

    /// The newest answer goes to the top.
    pub fn show(&self, entries: &[Entry]) {
        while let Some(old) = self.list.first_child() {
            self.list.remove(&old);
        }
        self.clear.set_visible(!entries.is_empty());
        if entries.is_empty() {
            self.list
                .append(&text_label("Nothing yet. Your questions and the answers appear here."));
        }
        for entry in entries.iter().rev() {
            self.list.append(&self.row(entry));
        }
    }

    fn row(&self, entry: &Entry) -> gtk::Box {
        let answer = text_label(&entry.text());
        answer.set_selectable(true);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        let id = entry.id;
        if !entry.picture().is_empty() {
            buttons
                .append(&self.button("Show the picture again", move || Request::ShowPicture(id)));
        }
        buttons.append(&self.button("Delete", move || Request::DeleteEntry(id)));
        let details = vertical(SPACING / 2);
        details.append(&answer);
        details.append(&buttons);

        let question = heading(&entry.question);
        let expander = gtk::Expander::builder().label_widget(&question).child(&details).build();
        let row = vertical(2);
        row.append(&text_label(&entry.time));
        row.append(&expander);
        row
    }

    fn button(&self, label: &str, request: impl Fn() -> Request + 'static) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        let requests = self.requests.clone();
        button.connect_clicked(move |_| submit(&requests, request()));
        button
    }
}
