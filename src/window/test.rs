//! The window that leads through the test of all features.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use adw::prelude::*;
use tokio::sync::{Notify, mpsc, oneshot};

use super::{MARGIN, SPACING, submit, text_label, vertical};
use crate::{backend::Request, selftest::Update};

const INTRODUCTION: &str = "This goes through every feature in about three minutes. You will be \
    asked to speak, click and look. At the end you get a text with the results to copy.\n\nIt uses \
    your microphone and takes pictures of your screen, but keeps none of \
    that and sends none of it to Claude. The text contains only results and times. The test \
    changes no settings and leaves no files behind.";

const TODO_WIDTH: i32 = 36;

pub struct TestWindow {
    window: adw::Window,
    todo: gtk::Label,
    start: gtk::Button,
    with_claude: gtk::CheckButton,
    skip: gtk::Button,
    yes: gtk::Button,
    no: gtk::Button,
    field: gtk::Entry,
    comment: gtk::Entry,
    result: gtk::TextView,
    end: gtk::Box,
    waiting: RefCell<Waiting>,
}

/// What the test waits for.
#[derive(Default)]
struct Waiting {
    skip: Option<Arc<Notify>>,
    answer: Option<oneshot::Sender<bool>>,
    text: Option<oneshot::Sender<String>>,
}

impl TestWindow {
    pub fn new(parent: &adw::ApplicationWindow, requests: &mpsc::Sender<Request>) -> Rc<Self> {
        let todo = text_label(INTRODUCTION);
        todo.set_halign(gtk::Align::Start);
        todo.set_accessible_role(gtk::AccessibleRole::Status);
        let this = Rc::new(Self {
            window: adw::Window::builder()
                .title("Test every feature")
                .transient_for(parent)
                .modal(true)
                .default_width(560)
                .default_height(420)
                .hide_on_close(true)
                .build(),
            todo,
            start: gtk::Button::with_mnemonic("_Start the test"),
            with_claude: gtk::CheckButton::builder()
                .label("Also test Claude with a made-up picture (costs about $0.10)")
                .active(true)
                .build(),
            skip: gtk::Button::with_mnemonic("S_kip this"),
            yes: gtk::Button::with_mnemonic("_Yes"),
            no: gtk::Button::with_mnemonic("_No"),
            field: gtk::Entry::builder()
                .placeholder_text("Dictated text appears here")
                .build(),
            comment: gtk::Entry::builder()
                .placeholder_text("What should be better?")
                .build(),
            result: gtk::TextView::builder()
                .editable(false)
                .wrap_mode(gtk::WrapMode::WordChar)
                .build(),
            end: vertical(SPACING),
            waiting: RefCell::default(),
        });
        this.build();
        this.connect(requests);
        this
    }

    fn build(&self) {
        let page = vertical(SPACING);
        page.set_margin_top(MARGIN);
        page.set_margin_bottom(MARGIN);
        page.set_margin_start(MARGIN);
        page.set_margin_end(MARGIN);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        for button in [&self.start, &self.yes, &self.no, &self.skip] {
            buttons.append(button);
        }
        let scroller = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .child(&self.result)
            .build();
        self.end.append(&scroller);
        self.end.append(&self.comment);
        let copy = gtk::Button::with_mnemonic("_Copy the result");
        copy.set_halign(gtk::Align::Start);
        let (result, comment) = (self.result.clone(), self.comment.clone());
        copy.connect_clicked(move |copy| {
            let buffer = result.buffer();
            let mut text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            if !comment.text().trim().is_empty() {
                text.push_str(&format!("- Comment: {}\n", comment.text().trim()));
            }
            copy.clipboard().set_text(&text);
            copy.set_label("Copied");
        });
        self.end.append(&copy);
        page.append(&self.todo);
        page.append(&self.with_claude);
        page.append(&buttons);
        page.append(&self.field);
        page.append(&self.end);
        self.start.add_css_class("suggested-action");
        for button in [&self.start, &self.yes, &self.no, &self.skip] {
            button.add_css_class("pill-small");
        }
        self.todo.add_css_class("hint");
        let view = adw::ToolbarView::builder().content(&page).build();
        view.add_top_bar(&adw::HeaderBar::new());
        self.window.set_content(Some(&view));
    }

    fn connect(self: &Rc<Self>, requests: &mpsc::Sender<Request>) {
        let (this, sender) = (Rc::downgrade(self), requests.clone());
        self.start.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                submit(
                    &sender,
                    Request::StartTest {
                        with_claude: this.with_claude.is_active(),
                    },
                );
                // Leaves room for the picture board on the right.
                this.todo.set_max_width_chars(TODO_WIDTH);
                this.start.set_visible(false);
                this.with_claude.set_visible(false);
            }
        });
        let sender = requests.clone();
        self.window.connect_close_request(move |_| {
            submit(&sender, Request::StopTest);
            gtk::glib::Propagation::Proceed
        });
        let this = Rc::downgrade(self);
        self.skip.connect_clicked(move |_| {
            if let Some(this) = this.upgrade()
                && let Some(skip) = this.waiting.borrow_mut().skip.take()
            {
                skip.notify_one();
            }
        });
        for (button, is_yes) in [(&self.yes, true), (&self.no, false)] {
            let this = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                let answer = this
                    .upgrade()
                    .and_then(|this| this.waiting.borrow_mut().answer.take());
                if let Some(answer) = answer {
                    // The test may have stopped waiting meanwhile.
                    answer.send(is_yes).ok();
                }
            });
        }
        let this = Rc::downgrade(self);
        self.field.connect_changed(move |field| {
            let text = field.text();
            let waiting = this.upgrade().filter(|_| !text.is_empty());
            if let Some(sender) = waiting.and_then(|this| this.waiting.borrow_mut().text.take()) {
                sender.send(text.into()).ok();
            }
        });
    }

    pub fn present(&self) {
        self.todo.set_text(INTRODUCTION);
        self.todo.set_max_width_chars(-1);
        self.start.set_visible(true);
        self.with_claude.set_visible(true);
        self.show_controls(false, false, false);
        self.end.set_visible(false);
        self.window.present();
    }

    fn show_controls(&self, skip: bool, question: bool, field: bool) {
        self.skip.set_visible(skip);
        self.yes.set_visible(question);
        self.no.set_visible(question);
        self.field.set_visible(field);
    }

    pub fn update(&self, update: Update) {
        match update {
            Update::Busy(text) => {
                self.todo.set_text(&text);
                self.show_controls(false, false, false);
            }
            Update::Todo(text, skip) => {
                self.todo.set_text(&text);
                self.waiting.borrow_mut().skip = Some(skip);
                self.show_controls(true, false, false);
            }
            Update::Question(text, answer) => {
                self.todo.set_text(&text);
                self.waiting.borrow_mut().answer = Some(answer);
                self.show_controls(false, true, false);
            }
            Update::WantText(text) => {
                self.show_controls(true, false, true);
                self.field.set_text("");
                self.waiting.borrow_mut().text = Some(text);
                self.window.present();
                self.field.grab_focus();
            }
            Update::Problem(problem) => {
                self.present();
                self.todo.set_text(&problem);
            }
            Update::Finished(report) => {
                self.todo
                    .set_text("Done. Please copy the result and send it back.");
                self.show_controls(false, false, false);
                self.result.buffer().set_text(&report);
                self.end.set_visible(true);
                self.window.present();
            }
        }
    }
}
