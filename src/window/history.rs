//! The page with past questions and answers.

use adw::prelude::*;
use tokio::sync::mpsc;

use super::{SPACING, on_click, scrolled, submit, text_label, vertical};
use crate::{backend::Request, history::Entry};

pub struct HistoryPage {
    requests: mpsc::Sender<Request>,
    list: gtk::Box,
    empty: adw::StatusPage,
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
            .label("Delete All…")
            .css_classes(["flat"])
            .popover(&popover)
            .halign(gtk::Align::End)
            .build();
        let empty = adw::StatusPage::builder()
            .icon_name("document-open-recent-symbolic")
            .title("No Questions Yet")
            .description("Your questions and the answers appear here.")
            .vexpand(true)
            .build();
        Self { requests, list: vertical(0), empty, clear }
    }

    pub fn widget(&self) -> gtk::ScrolledWindow {
        scrolled(&[self.empty.upcast_ref(), self.list.upcast_ref()])
    }

    /// The newest answer goes to the top.
    pub fn show(&self, entries: &[Entry]) {
        while let Some(old) = self.list.first_child() {
            self.list.remove(&old);
        }
        self.empty.set_visible(entries.is_empty());
        self.list.set_visible(!entries.is_empty());
        self.clear.unparent();
        let group = adw::PreferencesGroup::builder().title("Past Questions").build();
        group.set_header_suffix(Some(&self.clear));
        for entry in entries.iter().rev() {
            group.add(&self.row(entry));
        }
        self.list.append(&group);
    }

    fn row(&self, entry: &Entry) -> adw::ExpanderRow {
        let answer = text_label(&entry.text());
        answer.set_selectable(true);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        let id = entry.id;
        if !entry.picture().is_empty() {
            buttons
                .append(&self.button("Show the Picture Again", move || Request::ShowPicture(id)));
        }
        buttons.append(&self.button("Delete", move || Request::DeleteEntry(id)));
        let details = vertical(SPACING);
        details.set_margin_top(SPACING);
        details.set_margin_bottom(SPACING);
        details.set_margin_start(SPACING);
        details.set_margin_end(SPACING);
        details.append(&answer);
        details.append(&buttons);

        // The question may contain characters that would count as markup.
        let row = adw::ExpanderRow::builder()
            .use_markup(false)
            .title(&entry.question)
            .subtitle(&entry.time)
            .title_lines(2)
            .build();
        row.add_row(&gtk::ListBoxRow::builder().activatable(false).child(&details).build());
        row
    }

    fn button(&self, label: &str, request: impl Fn() -> Request + 'static) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        let requests = self.requests.clone();
        button.connect_clicked(move |_| submit(&requests, request()));
        button
    }
}
