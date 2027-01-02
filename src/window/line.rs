//! The line to type a question into. It is gone before Claude gets its picture of the screen.

use std::{cell::Cell, rc::Rc, time::Duration};

use adw::prelude::*;
use gtk::{gdk, glib};
use tokio::sync::mpsc;

use super::{SPACING, send_command, submit};
use crate::{
    backend::{Change, Request},
    session::Command,
};

const TITLE: &str = "Ask Cresco";
const WIDTH: i32 = 560;
/// GNOME fades a closed window out, which takes 150 milliseconds.
const FADE_TIME: Duration = Duration::from_millis(250);

pub struct Line {
    window: adw::ApplicationWindow,
    entry: gtk::Entry,
    aloud: gtk::ToggleButton,
    /// While the button shows the stored value, that is no choice of the user.
    is_updating: Cell<bool>,
}

impl Line {
    pub fn new(app: &adw::Application, requests: &mpsc::Sender<Request>) -> Rc<Self> {
        let entry = gtk::Entry::builder()
            .placeholder_text("Ask about what you see")
            .hexpand(true)
            .css_classes(["question"])
            .build();
        let aloud = gtk::ToggleButton::builder()
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        let area = gtk::Box::new(gtk::Orientation::Horizontal, SPACING / 2);
        area.set_margin_top(SPACING);
        area.set_margin_bottom(SPACING);
        area.set_margin_start(SPACING);
        area.set_margin_end(SPACING);
        area.append(&entry);
        area.append(&aloud);
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(TITLE)
            .default_width(WIDTH)
            // Otherwise it is at least 200 pixels high.
            .height_request(1)
            .resizable(false)
            .hide_on_close(true)
            .content(&area)
            .build();
        let this = Rc::new(Self {
            window,
            entry,
            aloud,
            is_updating: Cell::new(false),
        });
        this.show_sound();
        this.connect(requests);
        this
    }

    fn connect(self: &Rc<Self>, requests: &mpsc::Sender<Request>) {
        let (this, commands) = (Rc::downgrade(self), requests.clone());
        self.entry.connect_activate(move |_| {
            if let Some(this) = this.upgrade() {
                this.ask(&commands);
            }
        });
        let (this, changes) = (Rc::downgrade(self), requests.clone());
        self.aloud.connect_toggled(move |button| {
            let Some(this) = this.upgrade() else {
                return;
            };
            this.show_sound();
            if !this.is_updating.get() {
                submit(
                    &changes,
                    Request::Change(Change::TypedAloud(button.is_active())),
                );
                // Typing goes on right away.
                this.entry.grab_focus_without_selecting();
            }
        });
        let keys = gtk::EventControllerKey::new();
        // Before the text field sees it.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let window = self.window.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| match window.upgrade() {
            Some(window) if key == gdk::Key::Escape => {
                window.set_visible(false);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        self.window.add_controller(keys);
    }

    fn ask(&self, requests: &mpsc::Sender<Request>) {
        let question = self.entry.text().trim().to_owned();
        if question.is_empty() {
            return;
        }
        self.window.set_visible(false);
        self.entry.set_text("");
        let command = if self.aloud.is_active() {
            Command::Ask(question)
        } else {
            Command::AskQuietly(question)
        };
        let requests = requests.clone();
        glib::timeout_add_local_once(FADE_TIME, move || send_command(&requests, command));
    }

    /// `token` is what the desktop hands over with a key, so that the window may come to the front.
    pub fn present(&self, token: Option<&str>) {
        if let Some(token) = token {
            self.window.set_startup_id(token);
        }
        // What was typed before is selected, so that a new question replaces it.
        self.entry.grab_focus();
        self.window.present();
    }

    pub fn show_aloud(&self, is_aloud: bool) {
        self.is_updating.set(true);
        self.aloud.set_active(is_aloud);
        self.is_updating.set(false);
    }

    fn show_sound(&self) {
        let (icon, text) = if self.aloud.is_active() {
            ("audio-volume-high-symbolic", "The answer is read aloud")
        } else {
            ("audio-volume-muted-symbolic", "The answer appears as text")
        };
        self.aloud.set_icon_name(icon);
        self.aloud.set_tooltip_text(Some(text));
        self.aloud
            .update_property(&[gtk::accessible::Property::Label("Read the answer aloud")]);
    }
}
