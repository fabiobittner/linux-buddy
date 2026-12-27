//! The window: setup on the first start, the text of the conversation, and the speech setting.

use std::{cell::Cell, rc::Rc};

use gtk::{gio, glib, prelude::*};
use tokio::sync::mpsc;

use crate::{
    backend::{Request, Status, Update},
    config::SpeechMode,
    desktop::Phase,
    secrets::Service,
    session::{Command, Event},
};

const SPACING: i32 = 12;
const MARGIN: i32 = 24;

pub struct Window {
    window: gtk::ApplicationWindow,
    requests: mpsc::Sender<Request>,
    models: Step,
    download: gtk::ProgressBar,
    claude: Step,
    screenshots: Step,
    shortcut: Step,
    cloud_keys: gtk::Box,
    speech: gtk::DropDown,
    phase: gtk::Label,
    question: gtk::Label,
    answer: gtk::Label,
    problem: gtk::Label,
    is_ready: Cell<bool>,
}

/// One line of the setup: what it is, how it stands, and what to press.
struct Step {
    row: gtk::Box,
    state: gtk::Label,
    button: gtk::Button,
}

impl Step {
    fn new(title: &str, state: &str, button: &str) -> Self {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
        texts.set_hexpand(true);
        let title = text_label(title);
        title.add_css_class("heading");
        let state = text_label(state);
        texts.append(&title);
        texts.append(&state);
        let button = gtk::Button::with_mnemonic(button);
        button.set_valign(gtk::Align::Center);
        row.append(&texts);
        row.append(&button);
        Self { row, state, button }
    }

    fn done(&self, state: &str) {
        self.state.set_text(state);
        self.button.set_visible(false);
    }
}

fn text_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

/// A text that screen readers read out as soon as it appears.
fn alert_label() -> gtk::Label {
    gtk::Label::builder().accessible_role(gtk::AccessibleRole::Alert).xalign(0.0).wrap(true).build()
}

impl Window {
    pub fn new(app: &gtk::Application, requests: mpsc::Sender<Request>) -> Rc<Self> {
        let this = Rc::new(Self {
            window: gtk::ApplicationWindow::builder()
                .application(app)
                .title("Linux Buddy")
                .default_width(560)
                .default_height(640)
                .hide_on_close(true)
                .build(),
            requests,
            models: Step::new(
                "Offline speech",
                "Needs a one-time download of 620 MB. After that, your voice stays on this computer.",
                "_Download",
            ),
            download: gtk::ProgressBar::new(),
            claude: Step::new(
                "Claude API key",
                "Claude answers the questions. Create a key at platform.claude.com. It is kept in \
                 your keyring.",
                "_Save key",
            ),
            screenshots: Step::new(
                "Screenshots",
                "A picture of your screens is sent to Claude with each question, then deleted here.",
                "_Allow",
            ),
            shortcut: Step::new("Key to hold while you speak", "Not set up yet", "S_et up"),
            cloud_keys: gtk::Box::new(gtk::Orientation::Vertical, SPACING),
            speech: gtk::DropDown::from_strings(&[
                "On this computer (free)",
                "AssemblyAI and ElevenLabs (paid)",
            ]),
            phase: text_label("Starting…"),
            question: text_label(""),
            answer: text_label(""),
            problem: alert_label(),
            is_ready: Cell::new(false),
        });
        this.build();
        this
    }

    pub fn present(&self) {
        self.window.present();
    }

    fn build(self: &Rc<Self>) {
        let page = gtk::Box::new(gtk::Orientation::Vertical, SPACING * 2);
        page.set_margin_top(MARGIN);
        page.set_margin_bottom(MARGIN);
        page.set_margin_start(MARGIN);
        page.set_margin_end(MARGIN);

        self.phase.add_css_class("title-2");
        self.question.add_css_class("dim-label");
        self.answer.set_selectable(true);
        self.problem.add_css_class("error");
        for widget in [&self.problem, &self.question, &self.answer] {
            widget.set_visible(false);
        }
        self.download.set_visible(false);
        self.cloud_keys.set_visible(false);

        for widget in [&self.phase, &self.problem, &self.question, &self.answer] {
            page.append(widget);
        }
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        page.append(&self.models.row);
        page.append(&self.download);
        page.append(&self.key_entry(&self.claude, Service::Claude));
        page.append(&self.screenshots.row);
        page.append(&self.shortcut.row);
        page.append(&self.speech_row());
        for service in [Service::AssemblyAi, Service::ElevenLabs] {
            let step = Step::new(&format!("{} API key", service.name()), "", "Save");
            self.cloud_keys.append(&self.key_entry(&step, service));
        }
        page.append(&self.cloud_keys);

        self.on_click(&self.models.button, || Request::InstallModels);
        self.on_click(&self.screenshots.button, || Request::AllowScreenshots);
        self.on_click(&self.shortcut.button, || Request::SetUpShortcut);

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&page)
            .build();
        self.window.set_child(Some(&scroller));
    }

    fn on_click(&self, button: &gtk::Button, request: impl Fn() -> Request + 'static) {
        let requests = self.requests.clone();
        button.connect_clicked(move |_| submit(&requests, request()));
    }

    fn key_entry(&self, step: &Step, service: Service) -> gtk::Box {
        let entry = gtk::PasswordEntry::builder().show_peek_icon(true).hexpand(true).build();
        let name = format!("{} API key", service.name());
        entry.update_property(&[gtk::accessible::Property::Label(&name)]);
        let area = gtk::Box::new(gtk::Orientation::Vertical, SPACING / 2);
        area.append(&step.row);
        area.append(&entry);

        let requests = self.requests.clone();
        let button = step.button.clone();
        entry.connect_activate(move |_| button.emit_clicked());
        step.button.connect_clicked(move |_| {
            let key = entry.text();
            if !key.trim().is_empty() {
                submit(&requests, Request::SaveKey(service, key.into()));
                entry.set_text("");
            }
        });
        area
    }

    fn speech_row(&self) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        let label = gtk::Label::with_mnemonic("Speech _runs");
        label.set_mnemonic_widget(Some(&self.speech));
        label.set_hexpand(true);
        label.set_xalign(0.0);
        row.append(&label);
        row.append(&self.speech);
        let requests = self.requests.clone();
        self.speech.connect_selected_notify(move |list| {
            let mode = if list.selected() == 1 { SpeechMode::Cloud } else { SpeechMode::Offline };
            submit(&requests, Request::SetSpeech(mode));
        });
        row
    }

    pub fn update(&self, update: Update) {
        match update {
            Update::Status(status) => self.show_status(&status),
            Update::Download(share) => {
                self.models.button.set_sensitive(false);
                self.download.set_visible(true);
                self.download.set_fraction(share);
            }
            Update::ScreenshotsAllowed => self.screenshots.done("Allowed"),
            Update::Shortcut(key) => self.shortcut.done(&key),
            Update::Conversation(event) => self.show_event(event),
            Update::Problem(problem) => {
                self.models.button.set_sensitive(true);
                self.download.set_visible(false);
                self.show_problem(&problem);
            }
        }
    }

    fn show_status(&self, status: &Status) {
        let is_cloud = status.speech == SpeechMode::Cloud;
        self.speech.set_selected(u32::from(is_cloud));
        self.cloud_keys.set_visible(is_cloud);
        self.problem.set_visible(false);
        if status.has_models {
            self.download.set_visible(false);
            self.models.done("Ready");
        }
        if status.has_claude_key {
            self.claude.state.set_text("Saved in your keyring. Enter a new key to replace it.");
        }
        self.is_ready.set(status.is_ready);
        self.phase.set_text(self.resting_text());
    }

    fn resting_text(&self) -> &'static str {
        if self.is_ready.get() { "Ready" } else { "Please finish the setup below" }
    }

    fn show_event(&self, event: Event) {
        match event {
            Event::Phase(phase) => {
                if phase == Phase::Listening {
                    for widget in [&self.problem, &self.question, &self.answer] {
                        widget.set_visible(false);
                    }
                }
                self.phase.set_text(match phase {
                    Phase::Idle => self.resting_text(),
                    Phase::Listening => "Listening…",
                    Phase::Thinking => "Thinking…",
                    Phase::Speaking => "Speaking…",
                });
            }
            Event::Heard(question) => {
                self.problem.set_visible(false);
                self.question.set_text(&question);
                self.question.set_visible(true);
                self.answer.set_text("");
            }
            Event::Said(sentence) => {
                let text = format!("{} {sentence}", self.answer.text());
                self.answer.set_text(text.trim());
                self.answer.set_visible(true);
            }
            Event::Problem(problem) => self.show_problem(&problem),
        }
    }

    fn show_problem(&self, problem: &str) {
        self.problem.set_text(problem);
        self.problem.set_visible(true);
        // Most questions are asked from another app, where this window can't be seen.
        if !self.window.is_active()
            && let Some(app) = self.window.application()
        {
            let notification = gio::Notification::new("There is a problem");
            notification.set_body(Some(problem));
            app.send_notification(Some("problem"), &notification);
        }
    }
}

fn submit(requests: &mpsc::Sender<Request>, request: Request) {
    let requests = requests.clone();
    glib::spawn_future_local(async move {
        if requests.send(request).await.is_err() {
            tracing::warn!("Linux Buddy is not connected to the desktop");
        }
    });
}

/// Passes a command from the command line on to the conversation.
pub fn send_command(requests: &mpsc::Sender<Request>, command: Command) {
    submit(requests, Request::Conversation(command));
}
