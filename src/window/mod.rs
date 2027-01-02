//! The settings, with the setup and the usage, and the about dialog.

mod checks;
mod claude;
mod line;
mod practice;
mod test;

use std::{cell::Cell, rc::Rc, time::Duration};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use tokio::sync::mpsc;

use self::{
    checks::ChecksPart,
    claude::{ClaudeSteps, KeyField},
    line::Line,
    test::TestWindow,
};
use crate::{
    APP_ID,
    backend::{Change, LANGUAGES, Request, Status, Update},
    config::SpeechMode,
    desktop::gnome::{Keys, MenuChoice},
    greeting::Greeting,
    look::Look,
    secrets::Service,
    session::{Command, Event},
    usage::{Period, Summary},
};

const SPACING: i32 = 12;
const MARGIN: i32 = 24;
const PAGE_WIDTH: i32 = 640;
/// The models to choose from. Another one can be named in the settings file.
const MODELS: [(&str, &str); 3] = [
    (
        "claude-haiku-5-5",
        "Haiku 5.5 (fast, about 1/20 of the price)",
    ),
    ("claude-sonnet-5-6", "Sonnet 5.6 (recommended)"),
    (
        "claude-opus-5-6",
        "Opus 5.6 (most thorough, twice the price)",
    ),
];
/// The offline voices, in the order of the voice model: F1 to F5, then M1 to M5. The words come
/// from its makers: <https://github.com/supertone-inc/supertonic-py/blob/main/docs/voices.md>
const VOICES: [(&str, [&str; 5]); 2] = [
    (
        "Female",
        ["Calm", "Cheerful", "Clear", "Confident", "Gentle"],
    ),
    ("Male", ["Lively", "Deep", "Confident", "Friendly", "Warm"]),
];
const SPEEDS: [(f32, &str); 4] = [
    (0.85, "Slower"),
    (1.0, "Normal"),
    (1.15, "Faster"),
    (1.3, "Much faster"),
];
const SIZES: [(f64, &str); 5] = [
    (0.75, "Small"),
    (1.0, "Normal"),
    (1.5, "Large"),
    (2.0, "Very large"),
    (3.0, "Huge"),
];
/// The highest monthly limit in dollars that can be set in the window.
const MAX_LIMIT: f64 = 1_000.0;
/// Enough to read one word.
const FAREWELL_TIME: Duration = Duration::from_millis(1500);
const WEBSITE: &str = "https://github.com/fabiobittner/cresco";
const BILLING: &str = "https://platform.claude.com/spending/billing";

pub struct Window {
    window: adw::ApplicationWindow,
    pages: adw::ViewStack,
    /// The last problem, above everything else.
    problem: gtk::Label,
    requests: mpsc::Sender<Request>,
    setup: Setup,
    line: Rc<Line>,
    keys: [gtk::Box; 3],
    usage: UsagePage,
    settings: Rc<Settings>,
    checks: ChecksPart,
    test: Rc<TestWindow>,
    claude_key: KeyField,
}

/// The steps before the first question. Each one disappears once it is done.
struct Setup {
    area: gtk::Box,
    steps: adw::PreferencesGroup,
    models: Step,
    download: gtk::ProgressBar,
    claude: ClaudeSteps,
    screenshots: Step,
    shortcut: Step,
}

struct UsagePage {
    today: gtk::Label,
    month: gtk::Label,
    total: gtk::Label,
    is_incomplete: gtk::Label,
    limit_state: gtk::Label,
    limit_bar: gtk::ProgressBar,
    limit: Cell<Option<f64>>,
    month_dollars: Cell<f64>,
}

struct Settings {
    requests: mpsc::Sender<Request>,
    model: gtk::DropDown,
    model_names: gtk::StringList,
    captions: gtk::Switch,
    whole_pages: gtk::Switch,
    login: gtk::Switch,
    history: gtk::Switch,
    language: gtk::DropDown,
    style: adw::EntryRow,
    limit: gtk::SpinButton,
    size: gtk::DropDown,
    visibility: gtk::DropDown,
    top_bar_icon: gtk::Switch,
    speech: gtk::DropDown,
    /// One bar for each line of [`VOICES`].
    voices: [adw::ToggleGroup; 2],
    speed: gtk::DropDown,
    offline: [adw::PreferencesRow; 2],
    cloud: gtk::Box,
    /// While the window shows a stored value, that is no choice of the user.
    is_updating: Cell<bool>,
}

/// One line of the setup: what to do, why, and what to press.
struct Step {
    row: adw::ActionRow,
    button: gtk::Button,
}

impl Step {
    fn new(title: &str, text: &str, button: &str) -> Self {
        let button = gtk::Button::with_mnemonic(button);
        button.set_valign(gtk::Align::Center);
        button.add_css_class("suggested-action");
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(text)
            .build();
        row.add_suffix(&button);
        row.set_activatable_widget(Some(&button));
        Self { row, button }
    }

    fn on_click(&self, requests: &mpsc::Sender<Request>, request: fn() -> Request) {
        on_click(&self.button, requests, request);
    }
}

fn vertical(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn text_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

/// A text that screen readers read out as soon as it appears.
fn alert_label() -> gtk::Label {
    gtk::Label::builder()
        .accessible_role(gtk::AccessibleRole::Alert)
        .xalign(0.0)
        .wrap(true)
        .build()
}

/// A line with a name on the left and its control on the right. A click anywhere on it counts.
fn setting(name: &str, control: &impl IsA<gtk::Widget>) -> adw::ActionRow {
    control.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder()
        .title(name)
        .use_underline(true)
        .build();
    row.add_suffix(control);
    row.set_activatable_widget(Some(control));
    row
}

/// A line with a name on the left and a value on the right.
fn fact(name: &str, value: &impl IsA<gtk::Widget>) -> adw::ActionRow {
    value.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder().title(name).build();
    row.add_suffix(value);
    row
}

/// A bar of radio buttons for the female voices and one for the male voices.
fn voice_choice() -> (adw::PreferencesRow, [adw::ToggleGroup; 2]) {
    let area = vertical(SPACING / 2);
    area.set_margin_top(SPACING);
    area.set_margin_bottom(SPACING);
    area.set_margin_start(SPACING);
    area.set_margin_end(SPACING);
    area.append(&text_label("Voice"));
    let bars = VOICES.map(|(who, voices)| {
        let bar = adw::ToggleGroup::builder()
            // Each part is as wide as its name needs, so that all of them fit into a narrow window.
            .can_shrink(false)
            .css_classes(["voices"])
            .build();
        for voice in voices {
            bar.add(adw::Toggle::builder().label(voice).build());
        }
        // The first one is selected otherwise, in both bars.
        bar.set_active(gtk::INVALID_LIST_POSITION);
        bar.upcast_ref::<gtk::Widget>()
            .update_property(&[gtk::accessible::Property::Label(&format!("{who} voice"))]);
        let who_label = text_label(who);
        who_label.add_css_class("dim-label");
        who_label.set_margin_top(SPACING / 2);
        area.append(&who_label);
        area.append(&bar);
        bar
    });
    let row = adw::PreferencesRow::builder()
        .title("Voice")
        .activatable(false)
        .child(&area)
        .build();
    (row, bars)
}

fn group(title: &str, rows: &[adw::ActionRow]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(title).build();
    for row in rows {
        group.add(row);
    }
    group
}

/// Shows keys like on a keyboard. Anything that does not look like keys stays as it is.
fn show_keys(area: &gtk::Box, text: &str) {
    while let Some(old) = area.first_child() {
        area.remove(&old);
    }
    let keys = Some(text).filter(|keys| keys.contains('+') && !keys.ends_with('+'));
    let Some(keys) = keys else {
        area.append(&gtk::Label::new(Some(text)));
        return;
    };
    for key in keys.split('+') {
        let mut letters = key.chars();
        let first = letters
            .next()
            .map(|letter| letter.to_uppercase().to_string());
        let cap = gtk::Label::new(Some(&(first.unwrap_or_default() + letters.as_str())));
        cap.add_css_class("keycap");
        area.append(&cap);
    }
}

fn on_click(
    button: &impl IsA<gtk::Button>,
    requests: &mpsc::Sender<Request>,
    request: impl Fn() -> Request + 'static,
) {
    let requests = requests.clone();
    button
        .as_ref()
        .connect_clicked(move |_| submit(&requests, request()));
}

/// A field for a key, which is stored in the keyring and never shown again.
fn key_entry(
    requests: &mpsc::Sender<Request>,
    service: Service,
    text: &str,
) -> adw::PreferencesGroup {
    let entry = adw::PasswordEntryRow::builder()
        .title(format!("{} API key", service.name()))
        .show_apply_button(true)
        .build();
    let requests = requests.clone();
    entry.connect_apply(move |entry| {
        let key = entry.text();
        if !key.trim().is_empty() {
            submit(&requests, Request::SaveKey(service, key.into()));
            entry.set_text("");
        }
    });
    let area = adw::PreferencesGroup::builder().description(text).build();
    area.add(&entry);
    area
}

fn scrolled(sections: &[&gtk::Widget]) -> gtk::ScrolledWindow {
    let page = vertical(SPACING * 2);
    page.set_margin_top(MARGIN);
    page.set_margin_bottom(MARGIN);
    page.set_margin_start(MARGIN);
    page.set_margin_end(MARGIN);
    for section in sections {
        page.append(*section);
    }
    let clamp = adw::Clamp::builder()
        .maximum_size(PAGE_WIDTH)
        .child(&page)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .build()
}

/// The first line of a letter, above the first steps.
fn greeting() -> gtk::Box {
    let greeting = Greeting::for_user();
    let latin = text_label(&greeting.latin);
    latin.add_css_class("title-1");
    let meaning = text_label(&greeting.meaning);
    meaning.add_css_class("dimmed");
    let area = vertical(SPACING / 2);
    area.append(&latin);
    area.append(&meaning);
    area
}

impl Setup {
    fn new(requests: &mpsc::Sender<Request>) -> Self {
        let models = Step::new(
            "Offline speech",
            "Needs a one-time download of 620 MB. After that, your voice stays on this computer.",
            "_Download",
        );
        models.on_click(requests, || Request::InstallModels);
        let screenshots = Step::new(
            "Screenshots",
            "A picture of your screens is sent to Claude with each question, then deleted here.",
            "_Allow",
        );
        screenshots.on_click(requests, || Request::AllowScreenshots);
        let shortcut = Step::new(
            "Keys",
            "To ask, to dictate into any app, and to type a question.",
            "S_et up",
        );
        shortcut.on_click(requests, || Request::SetUpShortcut);
        let claude = ClaudeSteps::new(requests);
        let download = gtk::ProgressBar::new();
        download.set_visible(false);

        let area = vertical(SPACING * 2);
        area.append(&greeting());
        let steps = group("Almost There", &[]);
        steps.set_description(Some("Please finish these steps."));
        for step in [&models, &screenshots, &shortcut] {
            steps.add(&step.row);
        }
        area.append(&steps);
        area.append(&download);
        area.append(claude.widget());
        Self {
            area,
            steps,
            models,
            download,
            claude,
            screenshots,
            shortcut,
        }
    }

    fn refresh(&self) {
        let steps: [&gtk::Widget; 4] = [
            self.models.row.upcast_ref(),
            self.claude.widget().upcast_ref(),
            self.screenshots.row.upcast_ref(),
            self.shortcut.row.upcast_ref(),
        ];
        let has_open_step = steps.iter().any(|step| step.get_visible());
        self.area.set_visible(has_open_step);
        let rows = [&self.models.row, &self.screenshots.row, &self.shortcut.row];
        self.steps
            .set_visible(rows.iter().any(|row| row.get_visible()));
    }
}

impl UsagePage {
    fn new() -> Self {
        let is_incomplete = text_label(
            "Some answers came from a model whose price this version does not know. They are \
             counted, but not included in the cost.",
        );
        is_incomplete.set_visible(false);
        let value = || gtk::Label::new(Some("Nothing yet"));
        Self {
            today: value(),
            month: value(),
            total: value(),
            is_incomplete,
            limit_state: text_label(""),
            limit_bar: gtk::ProgressBar::new(),
            limit: Cell::new(None),
            month_dollars: Cell::new(0.0),
        }
    }

    fn widget(&self, limit: &gtk::SpinButton) -> gtk::ScrolledWindow {
        let facts = group(
            "Answers From Claude",
            &[
                fact("Today", &self.today),
                fact("This month", &self.month),
                fact("In total", &self.total),
            ],
        );
        let row = setting("_Stop at", limit);
        row.set_subtitle("Dollars per month. 0 means no limit.");
        let budget = group("Monthly Limit", &[row]);
        let state = vertical(SPACING / 2);
        state.set_margin_top(SPACING);
        state.append(&self.limit_bar);
        state.append(&self.limit_state);
        budget.add(&state);
        let note = text_label(
            "The cost is an estimate from Anthropic’s list prices of December 2026, \
             before taxes. Dictation and offline speech cost nothing. AssemblyAI and ElevenLabs \
             bill you separately. These numbers stay on this computer.",
        );
        note.add_css_class("caption");
        let link = gtk::LinkButton::with_label(BILLING, "See your exact bill and credit");
        link.set_halign(gtk::Align::Start);
        let details = vertical(SPACING / 2);
        details.append(&self.is_incomplete);
        details.append(&note);
        details.append(&link);
        scrolled(&[
            facts.upcast_ref(),
            budget.upcast_ref(),
            details.upcast_ref(),
        ])
    }

    fn show(&self, summary: &Summary) {
        self.today.set_text(&describe(summary.today));
        self.month.set_text(&describe(summary.month));
        self.total.set_text(&describe(summary.total));
        self.is_incomplete.set_visible(summary.total.is_incomplete);
        self.month_dollars.set(summary.month.dollars);
        self.show_limit();
    }

    fn set_limit(&self, limit: Option<f64>) {
        self.limit.set(limit);
        self.show_limit();
    }

    fn show_limit(&self) {
        let share = self
            .limit
            .get()
            .map(|limit| (self.month_dollars.get() / limit).min(1.0));
        self.limit_bar.set_visible(share.is_some());
        self.limit_bar.set_fraction(share.unwrap_or(0.0));
        self.limit_state.set_text(&match self.limit.get() {
            None => "No limit is set.".to_owned(),
            Some(limit) => {
                let left = (limit - self.month_dollars.get()).max(0.0);
                format!("About ${left:.2} of ${limit:.2} left this month.")
            }
        });
    }
}

fn describe(period: Period) -> String {
    let answers = match period.answers {
        0 => return "Nothing yet".to_owned(),
        1 => "1 answer".to_owned(),
        count => format!("{count} answers"),
    };
    if period.dollars < 0.01 {
        format!("{answers}, less than $0.01")
    } else {
        format!("{answers}, about ${:.2}", period.dollars)
    }
}

impl Settings {
    fn new(requests: mpsc::Sender<Request>) -> Rc<Self> {
        let model_names = gtk::StringList::new(&MODELS.map(|(_, name)| name));
        let languages: Vec<_> = ["The language I ask in"]
            .into_iter()
            .chain(LANGUAGES.iter().map(|(_, name)| *name))
            .collect();
        let (voice_row, voices) = voice_choice();
        let speed = gtk::DropDown::from_strings(&SPEEDS.map(|(_, name)| name));
        let limit = gtk::SpinButton::with_range(0.0, MAX_LIMIT, 1.0);
        limit.set_digits(2);
        let this = Rc::new(Self {
            requests,
            model: gtk::DropDown::builder().model(&model_names).build(),
            model_names,
            captions: gtk::Switch::new(),
            whole_pages: gtk::Switch::new(),
            login: gtk::Switch::new(),
            history: gtk::Switch::new(),
            style: adw::EntryRow::builder()
                .title("How you like your answers")
                .show_apply_button(true)
                .build(),
            language: gtk::DropDown::from_strings(&languages),
            limit,
            size: gtk::DropDown::from_strings(&SIZES.map(|(_, name)| name)),
            top_bar_icon: gtk::Switch::builder().halign(gtk::Align::Start).build(),
            visibility: gtk::DropDown::from_strings(&["Only while I use it", "Always"]),
            speech: gtk::DropDown::from_strings(&[
                "On this computer (free)",
                "AssemblyAI and ElevenLabs (paid)",
            ]),
            offline: [voice_row, setting("S_peed", &speed).upcast()],
            voices,
            speed,
            cloud: vertical(SPACING),
            is_updating: Cell::new(false),
        });
        this.connect();
        this
    }

    fn connect(self: &Rc<Self>) {
        self.on_select(&self.model, |index| {
            MODELS
                .get(index)
                .map(|(model, _)| Change::Model((*model).to_owned()))
        });
        self.on_select(&self.speech, |index| {
            let mode = if index == 1 {
                SpeechMode::Cloud
            } else {
                SpeechMode::Offline
            };
            Some(Change::Speech(mode))
        });
        for line in 0..self.voices.len() {
            self.on_voice(line);
        }
        self.on_select(&self.speed, |index| {
            SPEEDS.get(index).map(|(speed, _)| Change::Speed(*speed))
        });
        self.on_switch(&self.captions, |is_on| {
            Request::Change(Change::Captions(is_on))
        });
        self.on_switch(&self.whole_pages, |is_on| {
            Request::Change(Change::WholePages(is_on))
        });
        self.on_switch(&self.login, Request::StartAtLogin);
        self.on_switch(&self.history, |is_on| {
            Request::Change(Change::History(is_on))
        });
        self.on_select(&self.language, |index| {
            let code = index.checked_sub(1).and_then(|index| LANGUAGES.get(index));
            Some(Change::AnswerLanguage(
                code.map(|(code, _)| (*code).to_owned()),
            ))
        });
        let this = Rc::downgrade(self);
        self.style.connect_apply(move |style| {
            if let Some(this) = this.upgrade() {
                this.change(Change::AnswerStyle(style.text().trim().to_owned()));
            }
        });
        let this = Rc::downgrade(self);
        self.limit.connect_value_changed(move |_| {
            if let Some(this) = this.upgrade() {
                this.change(Change::MonthlyLimit(this.limit()));
            }
        });
        for list in [&self.size, &self.visibility] {
            let this = Rc::downgrade(self);
            list.connect_selected_notify(move |_| {
                if let Some(this) = this.upgrade() {
                    this.change(Change::Look(this.look()));
                }
            });
        }
        let this = Rc::downgrade(self);
        self.top_bar_icon.connect_active_notify(move |_| {
            if let Some(this) = this.upgrade() {
                this.change(Change::Look(this.look()));
            }
        });
    }

    /// Passes on what the user picked.
    fn change(&self, change: Change) {
        if !self.is_updating.get() {
            submit(&self.requests, Request::Change(change));
        }
    }

    fn limit(&self) -> Option<f64> {
        let dollars = self.limit.value();
        (dollars > 0.0).then_some(dollars)
    }

    /// The look that the controls show.
    fn look(&self) -> Look {
        let size = self.size.selected() as usize;
        Look {
            size: SIZES.get(size).map_or(1.0, |(size, _)| *size),
            always_visible: self.visibility.selected() == 1,
            top_bar_icon: self.top_bar_icon.is_active(),
            ..Look::default()
        }
    }

    fn on_select(self: &Rc<Self>, list: &gtk::DropDown, change: fn(usize) -> Option<Change>) {
        let this = Rc::downgrade(self);
        list.connect_selected_notify(move |list| {
            if let Some(this) = this.upgrade()
                && let Some(change) = change(list.selected() as usize)
            {
                this.change(change);
            }
        });
    }

    /// Saves the chosen voice and plays it. Another click on it plays it again.
    fn on_voice(self: &Rc<Self>, line: usize) {
        let bar = &self.voices[line];
        // A click that selects a voice has played it already.
        let is_played = Rc::new(Cell::new(false));
        let this = Rc::downgrade(self);
        bar.connect_active_notify({
            let is_played = Rc::clone(&is_played);
            move |bar| {
                if let Some(this) = this.upgrade()
                    && !this.is_updating.get()
                    && let Some(voice) = voice_at(line, bar.active())
                {
                    is_played.set(true);
                    this.is_updating.set(true);
                    this.show_voice(voice);
                    this.is_updating.set(false);
                    this.change(Change::Voice(voice));
                }
            }
        });
        // The bar itself doesn't tell when its selected button is clicked.
        let mut child = bar.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            let Ok(button) = widget.downcast::<gtk::ToggleButton>() else {
                continue;
            };
            let this = Rc::downgrade(self);
            let is_played = Rc::clone(&is_played);
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade()
                    && !is_played.take()
                    && let Some(voice) = voice_at(line, this.voices[line].active())
                {
                    this.change(Change::Voice(voice));
                }
            });
        }
    }

    /// Selects the voice in its bar, and nothing in the other one.
    fn show_voice(&self, voice: u8) {
        for (line, bar) in self.voices.iter().enumerate() {
            let position = (0..bar.n_toggles())
                .find(|position| voice_at(line, *position) == Some(voice))
                .unwrap_or(gtk::INVALID_LIST_POSITION);
            bar.set_active(position);
        }
    }

    fn on_switch(self: &Rc<Self>, switch: &gtk::Switch, request: fn(bool) -> Request) {
        let this = Rc::downgrade(self);
        switch.connect_active_notify(move |switch| {
            if let Some(this) = this.upgrade()
                && !this.is_updating.get()
            {
                submit(&this.requests, request(switch.is_active()));
            }
        });
    }

    fn widget(
        &self,
        top: &[&gtk::Widget],
        [talk, dictate, typing]: &[gtk::Box; 3],
        key: &adw::PreferencesGroup,
        checks: &adw::PreferencesGroup,
    ) -> gtk::ScrolledWindow {
        for list in [
            &self.model,
            &self.language,
            &self.speed,
            &self.speech,
            &self.size,
            &self.visibility,
        ] {
            list.add_css_class("flat");
        }
        let captions = setting("Show the answer as _text", &self.captions);
        captions.set_subtitle("At the bottom of the screen, while Cresco speaks");
        let answers = group(
            "Answers",
            &[
                setting("Claude _model", &self.model),
                setting("Answer _in", &self.language),
                captions,
            ],
        );

        answers.add(&self.style);
        answers.set_description(Some(
            "To change how Cresco answers, you can also just say it, for example “shorter \
             answers from now on”.",
        ));

        self.cloud.set_visible(false);
        for service in [Service::AssemblyAi, Service::ElevenLabs] {
            self.cloud
                .append(&key_entry(&self.requests, service, "Kept in your keyring."));
        }
        let speech = group("Speech", &[setting("Speech _runs", &self.speech)]);
        for row in &self.offline {
            speech.add(row);
        }
        self.cloud.set_margin_top(SPACING);
        speech.add(&self.cloud);

        let change = gtk::Button::builder()
            .label("Change…")
            .css_classes(["flat"])
            .build();
        change.set_valign(gtk::Align::Center);
        on_click(&change, &self.requests, || Request::ChangeShortcuts);
        let general = group(
            "Keys",
            &[
                fact("Hold to ask", talk),
                fact("Hold to dictate", dictate),
                fact("Press to type a question", typing),
                setting("Start when I _log in", &self.login),
            ],
        );
        general.set_header_suffix(Some(&change));

        let look = group(
            "Arrow",
            &[
                setting("Si_ze", &self.size),
                setting("Show it _next to the mouse", &self.visibility),
                setting("Icon in the top _bar", &self.top_bar_icon),
            ],
        );

        let whole_pages = setting("Read _whole pages", &self.whole_pages);
        whole_pages.set_subtitle(
            "If the answer is not on the screen, Claude gets all the text of the window you are \
             using",
        );
        let privacy = group(
            "Privacy",
            &[whole_pages, setting("_Keep past questions", &self.history)],
        );
        privacy.set_description(Some(
            "With each question, Claude gets your question, a picture of each screen, where your \
             mouse is and what you circled, and the last few questions and answers. Your voice \
             stays on this computer, unless you choose AssemblyAI. The pictures are deleted here \
             right away.",
        ));

        let clear = self.clear_history();
        privacy.add(&clear);
        let mut sections = top.to_vec();
        sections.extend::<[&gtk::Widget; 7]>([
            answers.upcast_ref(),
            speech.upcast_ref(),
            look.upcast_ref(),
            general.upcast_ref(),
            privacy.upcast_ref(),
            key.upcast_ref(),
            checks.upcast_ref(),
        ]);
        scrolled(&sections)
    }

    /// Asks again, because deleted answers cannot be brought back.
    fn clear_history(&self) -> adw::ActionRow {
        let confirm = gtk::Button::with_label("Delete everything for good");
        confirm.add_css_class("destructive-action");
        on_click(&confirm, &self.requests, || Request::ClearHistory);
        let popover = gtk::Popover::builder().child(&confirm).build();
        let shown = popover.clone();
        confirm.connect_clicked(move |_| shown.popdown());
        let button = gtk::MenuButton::builder()
            .label("_Delete All…")
            .use_underline(true)
            .css_classes(["flat"])
            .popover(&popover)
            .build();
        let row = fact("Past questions", &button);
        row.set_subtitle("The last three are in the menu of the top bar icon");
        row
    }

    fn show_style(&self, style: &str) {
        // Setting the same text again would disturb the user while they type.
        if self.style.text() != style {
            self.style.set_text(style);
        }
    }

    fn show(&self, status: &Status) {
        let config = &status.config;
        self.is_updating.set(true);
        let known = MODELS
            .iter()
            .position(|(model, _)| *model == config.claude_model);
        // A model from the settings file gets a line of its own.
        let extra = known.is_none().then_some(config.claude_model.as_str());
        let additions = self.model_names.n_items() - MODELS.len() as u32;
        self.model_names
            .splice(MODELS.len() as u32, additions, extra.as_slice());
        self.model
            .set_selected(known.unwrap_or(MODELS.len()) as u32);
        self.captions.set_active(config.captions);
        self.whole_pages.set_active(config.whole_pages);
        self.login.set_active(status.starts_at_login);
        self.history.set_active(config.history);
        let language = LANGUAGES
            .iter()
            .position(|(code, _)| config.answer_language.as_deref() == Some(*code))
            .map_or(0, |index| index + 1);
        self.language.set_selected(language as u32);
        self.show_style(&config.answer_style);
        self.limit.set_value(config.monthly_limit.unwrap_or(0.0));
        let look = &config.look;
        self.size
            .set_selected(nearest(&SIZES.map(|(size, _)| size), look.size));
        self.visibility.set_selected(u32::from(look.always_visible));
        self.top_bar_icon.set_active(look.top_bar_icon);
        self.speech
            .set_selected(u32::from(config.speech == SpeechMode::Cloud));
        self.show_voice(config.offline_voice);
        let speeds = SPEEDS.map(|(speed, _)| f64::from(speed));
        self.speed
            .set_selected(nearest(&speeds, f64::from(config.speaking_speed)));
        for row in &self.offline {
            row.set_visible(config.speech == SpeechMode::Offline);
        }
        self.cloud.set_visible(config.speech == SpeechMode::Cloud);
        self.is_updating.set(false);
    }
}

/// The number of a voice in the voice model, by its place in [`VOICES`].
fn voice_at(line: usize, position: u32) -> Option<u8> {
    let (_, voices) = VOICES.get(line)?;
    let position = usize::try_from(position).ok()?;
    voices.get(position)?;
    u8::try_from(line * voices.len() + position).ok()
}

/// The position of the choice that is closest to a value from the settings file.
fn nearest(choices: &[f64], value: f64) -> u32 {
    let distance = |index: &usize| (choices[*index] - value).abs();
    (0..choices.len())
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(0) as u32
}

impl Window {
    pub fn new(app: &adw::Application, requests: mpsc::Sender<Request>) -> Rc<Self> {
        load_style();
        let keys = [(); 3].map(|()| {
            let keys = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            show_keys(&keys, "Not set up yet");
            keys
        });
        let claude_key = KeyField::new(&requests, "Claude API key");
        claude_key.group.set_description(Some(
            "Saved in your keyring. Enter a new key to replace it.",
        ));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Cresco Settings")
            .default_width(600)
            .default_height(720)
            .hide_on_close(true)
            .build();
        let this = Rc::new(Self {
            test: TestWindow::new(&window, &requests),
            window,
            pages: adw::ViewStack::new(),
            problem: alert_label(),
            setup: Setup::new(&requests),
            line: Line::new(app, &requests),
            usage: UsagePage::new(),
            settings: Settings::new(requests.clone()),
            checks: ChecksPart::new(&requests, &claude_key.group),
            claude_key,
            keys,
            requests,
        });
        this.build();
        this
    }

    pub fn present_settings(&self) {
        self.present("settings");
    }

    /// Opens the line for a typed question.
    pub fn present_line(&self, token: Option<&str>) {
        self.line.present(token);
    }

    pub fn present_usage(&self) {
        // The day may have changed since the last answer.
        submit(&self.requests, Request::ShowUsage);
        self.present("usage");
    }

    /// Says goodbye on the screen first, but never waits for an answer from the desktop.
    pub fn quit(&self) {
        let Some(app) = self.window.application() else {
            return;
        };
        self.window.set_visible(false);
        if self.requests.try_send(Request::SayGoodbye).is_err() {
            app.quit();
            return;
        }
        glib::timeout_add_local_once(FAREWELL_TIME, move || app.quit());
    }

    pub fn present_about(&self) {
        let about = adw::AboutDialog::builder()
            .application_name("Cresco")
            .application_icon(APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .comments(env!("CARGO_PKG_DESCRIPTION"))
            .website(WEBSITE)
            .issue_url(format!("{WEBSITE}/issues"))
            .copyright("© 2026 Fabio Bittner")
            .license_type(gtk::License::Gpl30)
            .build();
        about.add_acknowledgement_section(
            Some("Inspired by"),
            &["Clicky by Farza https://github.com/farzaa/clicky"],
        );
        // Without a parent, it gets a window of its own.
        about.present(None::<&gtk::Widget>);
    }

    fn present(&self, page: &str) {
        self.pages.set_visible_child_name(page);
        self.window.present();
    }

    fn build(&self) {
        let test = Rc::clone(&self.test);
        self.checks.test.connect_clicked(move |_| test.present());
        self.problem.add_css_class("error");
        self.problem.set_visible(false);
        let settings = self.settings.widget(
            &[self.problem.upcast_ref(), self.setup.area.upcast_ref()],
            &self.keys,
            &self.claude_key.group,
            &self.checks.widget(),
        );
        let usage = self.usage.widget(&self.settings.limit);
        for (page, name, title, icon) in [
            (&settings, "settings", "Settings", "emblem-system-symbolic"),
            (
                &usage,
                "usage",
                "Usage",
                "power-profile-performance-symbolic",
            ),
        ] {
            self.pages
                .add_titled_with_icon(page, Some(name), title, icon);
        }
        let switcher = adw::ViewSwitcher::builder()
            .stack(&self.pages)
            .policy(adw::ViewSwitcherPolicy::Wide)
            .build();
        let view = adw::ToolbarView::builder().content(&self.pages).build();
        view.add_top_bar(&adw::HeaderBar::builder().title_widget(&switcher).build());
        self.window.set_content(Some(&view));
    }

    pub fn update(&self, update: Update) {
        match update {
            Update::Status(status) => self.show_status(&status),
            Update::Key(check) => {
                self.setup.claude.show_check(&check);
                self.claude_key.show(&check);
            }
            Update::Download(share) => {
                self.setup.models.button.set_sensitive(false);
                self.setup.download.set_visible(true);
                self.setup.download.set_fraction(share);
            }
            Update::ScreenshotsAllowed => {
                self.setup.screenshots.row.set_visible(false);
                self.setup.refresh();
            }
            Update::Shortcuts(keys) => self.show_keys(&keys),
            Update::Type(token) => self.present_line(token.as_deref()),
            Update::Usage(summary) => {
                self.usage.set_limit(self.settings.limit());
                self.usage.show(&summary);
            }
            Update::Checked(check, problem) => self.checks.show(check, problem.as_deref()),
            Update::Test(update) => self.test.update(update),
            Update::AnswerStyle(style) => self.settings.show_style(&style),
            Update::Menu(choice) => self.obey(choice),
            Update::Notice(notice) => self.notify("Your monthly limit", &notice),
            Update::Conversation(event) => self.show_event(event),
            Update::Problem(problem) => {
                self.setup.models.button.set_sensitive(true);
                self.setup.download.set_visible(false);
                self.show_problem(&problem);
            }
        }
    }

    fn obey(&self, choice: MenuChoice) {
        match choice {
            MenuChoice::Type => self.present_line(None),
            MenuChoice::Settings => self.present_settings(),
            MenuChoice::Usage => self.present_usage(),
            MenuChoice::About => self.present_about(),
            MenuChoice::Picture(id) => submit(&self.requests, Request::ShowPicture(id)),
            MenuChoice::Command(id) => submit(&self.requests, Request::ShowCommand(id)),
            MenuChoice::Stop => send_command(&self.requests, Command::Cancel),
            MenuChoice::ToggleArrow => {
                let list = &self.settings.visibility;
                list.set_selected(u32::from(list.selected() == 0));
            }
            MenuChoice::Quit => self.quit(),
        }
    }

    fn show_keys(&self, keys: &Keys) {
        for (label, key) in self
            .keys
            .iter()
            .zip([&keys.talk, &keys.dictate, &keys.typing])
        {
            show_keys(label, if key.is_empty() { "None" } else { key });
        }
        self.setup.shortcut.row.set_visible(false);
        self.setup.refresh();
    }

    fn show_status(&self, status: &Status) {
        self.settings.show(status);
        self.line.show_aloud(status.config.typed_aloud);
        self.usage.set_limit(status.config.monthly_limit);
        self.problem.set_visible(false);
        let needs_models = status.config.speech == SpeechMode::Offline && !status.has_models;
        self.setup.models.row.set_visible(needs_models);
        if status.has_models {
            self.setup.download.set_visible(false);
        }
        self.setup.claude.show_status(status);
        self.setup.refresh();
    }

    fn show_event(&self, event: Event) {
        match event {
            Event::Heard(_) => self.problem.set_visible(false),
            Event::Problem(problem) => self.show_problem(&problem),
            Event::Style(style) => {
                submit(&self.requests, Request::Change(Change::AnswerStyle(style)));
            }
            // The extension shows these, and the backend keeps them.
            Event::Phase(_)
            | Event::Said(_)
            | Event::Suggestions(_)
            | Event::Answered(_)
            | Event::Timed(_) => (),
        }
    }

    fn show_problem(&self, problem: &str) {
        self.problem.set_text(problem);
        self.problem.set_visible(true);
        // Most questions are asked from another app, where this window can't be seen.
        if !self.window.is_active() {
            self.notify("There is a problem", problem);
        }
    }

    fn notify(&self, title: &str, text: &str) {
        if let Some(app) = self.window.application() {
            let notification = gio::Notification::new(title);
            notification.set_body(Some(text));
            app.send_notification(Some(title), &notification);
        }
    }
}

/// The few things that GNOME's own style does not have.
const STYLE: &str = "
    :root { --dim-opacity: 75%; }
    dropdown.flat > button { font-weight: normal; }
    .voices {
        --active-toggle-bg-color: var(--accent-bg-color);
        --active-toggle-fg-color: var(--accent-fg-color);
    }
    .voices > toggle { font-weight: normal; }
    .question { font-size: 1.2em; min-height: 40px; }
    .keycap {
        font-weight: bold; font-size: 0.9em; padding: 3px 9px; border-radius: 7px;
        background: alpha(currentColor, 0.08);
        box-shadow: inset 0 -2px alpha(currentColor, 0.14);
    }
    .step-number {
        min-width: 28px; min-height: 28px; border-radius: 99px; font-weight: bold;
        background: alpha(currentColor, 0.1);
    }
    .step-number.current { background: var(--accent-bg-color); color: var(--accent-fg-color); }
    .step-number.done { background: var(--success-bg-color); color: var(--success-fg-color); }
    .note { padding: 12px; border-radius: 12px; }
    .note.warning { background: alpha(var(--warning-bg-color), 0.16); color: inherit; }
    .note.error { background: alpha(var(--error-bg-color), 0.18); color: inherit; }
";

fn load_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(STYLE);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn submit(requests: &mpsc::Sender<Request>, request: Request) {
    let requests = requests.clone();
    glib::spawn_future_local(async move {
        if requests.send(request).await.is_err() {
            tracing::warn!("Cresco is not connected to the desktop");
        }
    });
}

/// Passes a command from the command line on to the conversation.
pub fn send_command(requests: &mpsc::Sender<Request>, command: Command) {
    submit(requests, Request::Conversation(command));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case(0.1, 0)]
    #[case(1.4, 2)]
    #[case(9.0, 4)]
    fn finds_the_closest_choice(#[case] value: f64, #[case] index: u32) {
        assert_eq!(nearest(&SIZES.map(|(size, _)| size), value), index);
    }

    #[rstest]
    #[case(0, 0, Some(0))]
    #[case(0, 4, Some(4))]
    #[case(1, 0, Some(5))]
    #[case(1, 4, Some(9))]
    #[case(0, 5, None)]
    #[case(1, gtk::INVALID_LIST_POSITION, None)]
    fn numbers_the_voices(#[case] line: usize, #[case] position: u32, #[case] voice: Option<u8>) {
        assert_eq!(voice_at(line, position), voice);
    }

    #[rstest]
    #[case(0, 0.0, "Nothing yet")]
    #[case(1, 0.004, "1 answer, less than $0.01")]
    #[case(12, 0.256, "12 answers, about $0.26")]
    fn describes_the_usage(#[case] answers: u64, #[case] dollars: f64, #[case] text: &str) {
        assert_eq!(
            describe(Period {
                answers,
                dollars,
                is_incomplete: false
            }),
            text
        );
    }
}
