//! The window: the conversation with the remaining setup, the history, the usage, and the settings.

mod checks;
mod history;
mod test;

use std::{cell::Cell, rc::Rc};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use tokio::sync::mpsc;

use self::{checks::ChecksPart, history::HistoryPage, test::TestWindow};
use crate::{
    APP_ID,
    backend::{Change, LANGUAGES, Request, Status, Update},
    config::SpeechMode,
    desktop::{
        Phase,
        gnome::{Keys, MenuChoice},
    },
    look::{CursorShape, Look},
    secrets::Service,
    session::{Command, Event},
    usage::{Period, Summary},
};

const SPACING: i32 = 12;
const MARGIN: i32 = 24;
const PAGE_WIDTH: i32 = 640;
/// The models to choose from. Another one can be named in the settings file.
const MODELS: [(&str, &str); 3] = [
    ("claude-haiku-5-5", "Haiku 5.5 (fast, about 1/20 of the price)"),
    ("claude-sonnet-5-6", "Sonnet 5.6 (recommended)"),
    ("claude-opus-5-6", "Opus 5.6 (most thorough, twice the price)"),
];
const VOICES: u8 = 10;
const SPEEDS: [(f32, &str); 4] =
    [(0.85, "Slower"), (1.0, "Normal"), (1.15, "Faster"), (1.3, "Much faster")];
const SIZES: [(f64, &str); 5] =
    [(0.75, "Small"), (1.0, "Normal"), (1.5, "Large"), (2.0, "Very large"), (3.0, "Huge")];
/// The highest monthly limit in dollars that can be set in the window.
const MAX_LIMIT: f64 = 1_000.0;
const BILLING: &str = "https://platform.claude.com/spending/billing";

pub struct Window {
    window: adw::ApplicationWindow,
    requests: mpsc::Sender<Request>,
    conversation: Conversation,
    setup: Setup,
    keys: [gtk::Box; 4],
    history: HistoryPage,
    usage: UsagePage,
    settings: Rc<Settings>,
    checks: ChecksPart,
    test: Rc<TestWindow>,
    claude_key: adw::PreferencesGroup,
    is_ready: Cell<bool>,
}

struct Conversation {
    picture: gtk::Image,
    hint: gtk::Label,
    /// The last question with its answer.
    card: gtk::Box,
    phase: gtk::Label,
    stop: gtk::Button,
    question: gtk::Label,
    answer: gtk::Label,
    problem: gtk::Label,
    suggestions: gtk::Box,
}

/// The steps before the first question. Each one disappears once it is done.
struct Setup {
    area: gtk::Box,
    steps: adw::PreferencesGroup,
    /// Shown instead, once everything is done.
    keys: adw::PreferencesGroup,
    models: Step,
    download: gtk::ProgressBar,
    claude: adw::PreferencesGroup,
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
    color: gtk::ColorDialogButton,
    size: gtk::DropDown,
    shape: gtk::DropDown,
    visibility: gtk::DropDown,
    top_bar_icon: gtk::Switch,
    speech: gtk::DropDown,
    voice: gtk::DropDown,
    speed: gtk::DropDown,
    offline: [adw::ActionRow; 2],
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
        let row = adw::ActionRow::builder().title(title).subtitle(text).build();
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
    gtk::Label::builder().accessible_role(gtk::AccessibleRole::Alert).xalign(0.0).wrap(true).build()
}

/// A line with a name on the left and its control on the right. A click anywhere on it counts.
fn setting(name: &str, control: &impl IsA<gtk::Widget>) -> adw::ActionRow {
    control.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder().title(name).use_underline(true).build();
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
        let first = letters.next().map(|letter| letter.to_uppercase().to_string());
        let cap = gtk::Label::new(Some(&(first.unwrap_or_default() + letters.as_str())));
        cap.add_css_class("keycap");
        area.append(&cap);
    }
}

fn on_click(button: &gtk::Button, requests: &mpsc::Sender<Request>, request: fn() -> Request) {
    let requests = requests.clone();
    button.connect_clicked(move |_| submit(&requests, request()));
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
    let clamp = adw::Clamp::builder().maximum_size(PAGE_WIDTH).child(&page).build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&clamp).build()
}

impl Conversation {
    fn new(requests: &mpsc::Sender<Request>) -> Self {
        let picture =
            gtk::Image::builder().icon_name(APP_ID).pixel_size(96).height_request(96).build();
        let centered = |label: &gtk::Label| {
            label.set_xalign(0.5);
            label.set_justify(gtk::Justification::Center);
        };
        let phase = text_label("Starting…");
        phase.add_css_class("title-1");
        centered(&phase);
        let hint = text_label("");
        hint.add_css_class("hint");
        centered(&hint);
        let question = text_label("");
        question.add_css_class("heading");
        let answer = text_label("");
        answer.set_selectable(true);
        let problem = alert_label();
        problem.add_css_class("error");
        for label in [&question, &answer, &problem] {
            label.set_visible(false);
        }
        let stop = gtk::Button::with_mnemonic("_Stop");
        stop.add_css_class("pill");
        stop.set_halign(gtk::Align::Center);
        stop.set_visible(false);
        on_click(&stop, requests, || Request::Conversation(Command::Cancel));
        let suggestions = vertical(SPACING / 2);
        suggestions.set_visible(false);
        let card = vertical(SPACING);
        card.add_css_class("card");
        card.add_css_class("answer");
        card.append(&question);
        card.append(&answer);
        card.append(&suggestions);
        card.set_visible(false);
        Self { picture, hint, card, phase, stop, question, answer, problem, suggestions }
    }

    fn widget(&self) -> gtk::Box {
        let state = vertical(SPACING / 2);
        state.append(&self.picture);
        state.append(&self.phase);
        state.append(&self.hint);
        let area = vertical(SPACING * 2);
        area.append(&state);
        area.append(&self.stop);
        area.append(&self.problem);
        area.append(&self.card);
        area
    }

    fn clear(&self) {
        self.problem.set_visible(false);
        self.card.set_visible(false);
    }

    fn hear(&self, question: &str) {
        self.problem.set_visible(false);
        self.question.set_text(question);
        self.question.set_visible(true);
        self.card.set_visible(true);
        self.answer.set_text("");
    }

    fn say(&self, sentence: &str) {
        let text = format!("{} {sentence}", self.answer.text());
        self.answer.set_text(text.trim());
        self.answer.set_visible(true);
        self.card.set_visible(true);
    }

    fn suggest(&self, requests: &mpsc::Sender<Request>, questions: Vec<String>) {
        while let Some(old) = self.suggestions.first_child() {
            self.suggestions.remove(&old);
        }
        self.suggestions.set_visible(!questions.is_empty());
        for question in questions {
            let button = gtk::Button::with_label(&question);
            button.set_halign(gtk::Align::Start);
            button.add_css_class("pill-small");
            let requests = requests.clone();
            button.connect_clicked(move |_| {
                send_command(&requests, Command::Ask(question.clone()));
            });
            self.suggestions.append(&button);
        }
    }
}

impl Setup {
    fn new(requests: &mpsc::Sender<Request>, talk: &gtk::Box, dictate: &gtk::Box) -> Self {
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
        let shortcut =
            Step::new("Keys to hold", "One to ask, and one to dictate into any app.", "S_et up");
        shortcut.on_click(requests, || Request::SetUpShortcut);
        let claude = key_entry(
            requests,
            Service::Claude,
            "Claude answers the questions. Create a key at platform.claude.com. It is kept in your \
             keyring.",
        );
        let download = gtk::ProgressBar::new();
        download.set_visible(false);

        let area = vertical(SPACING * 2);
        let steps = group("", &[]);
        for step in [&models, &screenshots, &shortcut] {
            steps.add(&step.row);
        }
        area.append(&steps);
        area.append(&download);
        area.append(&claude);
        let keys = group(
            "",
            &[
                fact("Ask about anything on your screen", talk),
                fact("Write into the app you are using", dictate),
            ],
        );
        keys.set_visible(false);
        Self { area, steps, keys, models, download, claude, screenshots, shortcut }
    }

    fn refresh(&self) {
        let steps: [&gtk::Widget; 4] = [
            self.models.row.upcast_ref(),
            self.claude.upcast_ref(),
            self.screenshots.row.upcast_ref(),
            self.shortcut.row.upcast_ref(),
        ];
        let has_open_step = steps.iter().any(|step| step.get_visible());
        self.area.set_visible(has_open_step);
        let rows = [&self.models.row, &self.screenshots.row, &self.shortcut.row];
        self.steps.set_visible(rows.iter().any(|row| row.get_visible()));
        self.keys.set_visible(!has_open_step);
    }

    fn is_done(&self) -> bool {
        !self.area.get_visible()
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
            "The cost is an estimate from Anthropic’s list prices of December 2026, before taxes. \
             Dictation and offline speech cost nothing. AssemblyAI and ElevenLabs bill you \
             separately. These numbers stay on this computer.",
        );
        note.add_css_class("caption");
        let link = gtk::LinkButton::with_label(BILLING, "See your exact bill and credit");
        link.set_halign(gtk::Align::Start);
        let details = vertical(SPACING / 2);
        details.append(&self.is_incomplete);
        details.append(&note);
        details.append(&link);
        scrolled(&[facts.upcast_ref(), budget.upcast_ref(), details.upcast_ref()])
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
        let share = self.limit.get().map(|limit| (self.month_dollars.get() / limit).min(1.0));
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
        let voices: Vec<_> = (1..=VOICES).map(|number| format!("Voice {number}")).collect();
        let voices: Vec<_> = voices.iter().map(String::as_str).collect();
        let languages: Vec<_> = ["The language I ask in"]
            .into_iter()
            .chain(LANGUAGES.iter().map(|(_, name)| *name))
            .collect();
        let voice = gtk::DropDown::from_strings(&voices);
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
            color: gtk::ColorDialogButton::new(Some(
                gtk::ColorDialog::builder().title("Color of the arrow").with_alpha(false).build(),
            )),
            size: gtk::DropDown::from_strings(&SIZES.map(|(_, name)| name)),
            top_bar_icon: gtk::Switch::builder().halign(gtk::Align::Start).build(),
            visibility: gtk::DropDown::from_strings(&["Only while I use it", "Always"]),
            shape: gtk::DropDown::from_strings(&CursorShape::ALL.map(CursorShape::title)),
            speech: gtk::DropDown::from_strings(&[
                "On this computer (free)",
                "AssemblyAI and ElevenLabs (paid)",
            ]),
            offline: [setting("_Voice", &voice), setting("S_peed", &speed)],
            voice,
            speed,
            cloud: vertical(SPACING),
            is_updating: Cell::new(false),
        });
        this.connect();
        this
    }

    fn connect(self: &Rc<Self>) {
        self.on_select(&self.model, |index| {
            MODELS.get(index).map(|(model, _)| Change::Model((*model).to_owned()))
        });
        self.on_select(&self.speech, |index| {
            let mode = if index == 1 { SpeechMode::Cloud } else { SpeechMode::Offline };
            Some(Change::Speech(mode))
        });
        self.on_select(&self.voice, |index| u8::try_from(index).ok().map(Change::Voice));
        self.on_select(&self.speed, |index| {
            SPEEDS.get(index).map(|(speed, _)| Change::Speed(*speed))
        });
        self.on_switch(&self.captions, |is_on| Request::Change(Change::Captions(is_on)));
        self.on_switch(&self.whole_pages, |is_on| Request::Change(Change::WholePages(is_on)));
        self.on_switch(&self.login, Request::StartAtLogin);
        self.on_switch(&self.history, |is_on| Request::Change(Change::History(is_on)));
        self.on_select(&self.language, |index| {
            let code = index.checked_sub(1).and_then(|index| LANGUAGES.get(index));
            Some(Change::AnswerLanguage(code.map(|(code, _)| (*code).to_owned())))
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
        for list in [&self.size, &self.shape, &self.visibility] {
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
        let this = Rc::downgrade(self);
        self.color.connect_rgba_notify(move |_| {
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
        let (size, shape) = (self.size.selected() as usize, self.shape.selected() as usize);
        Look {
            color: hex(&self.color.rgba()),
            size: SIZES.get(size).map_or(1.0, |(size, _)| *size),
            shape: CursorShape::ALL.get(shape).copied().unwrap_or_default(),
            always_visible: self.visibility.selected() == 1,
            top_bar_icon: self.top_bar_icon.is_active(),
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
        talk: &gtk::Box,
        dictate: &gtk::Box,
        key: &adw::PreferencesGroup,
        checks: &adw::PreferencesGroup,
    ) -> gtk::ScrolledWindow {
        for list in [
            &self.model,
            &self.language,
            &self.voice,
            &self.speed,
            &self.speech,
            &self.size,
            &self.shape,
            &self.visibility,
        ] {
            list.add_css_class("flat");
        }
        let captions = setting("Show the answer as _text", &self.captions);
        captions.set_subtitle("At the bottom of the screen, while Linux Buddy speaks");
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
            "To change how Linux Buddy answers, you can also just say it, for example “shorter \
             answers from now on”.",
        ));

        self.cloud.set_visible(false);
        for service in [Service::AssemblyAi, Service::ElevenLabs] {
            self.cloud.append(&key_entry(&self.requests, service, "Kept in your keyring."));
        }
        let speech = group("Speech", &[setting("Speech _runs", &self.speech)]);
        for row in &self.offline {
            speech.add(row);
        }
        self.cloud.set_margin_top(SPACING);
        speech.add(&self.cloud);

        let change = gtk::Button::builder().label("Change…").css_classes(["flat"]).build();
        change.set_valign(gtk::Align::Center);
        on_click(&change, &self.requests, || Request::ChangeShortcuts);
        let general = group(
            "Keys",
            &[
                fact("Hold to ask", talk),
                fact("Hold to dictate", dictate),
                setting("Start when I _log in", &self.login),
            ],
        );
        general.set_header_suffix(Some(&change));

        let look = group(
            "Arrow",
            &[
                setting("_Color", &self.color),
                setting("Si_ze", &self.size),
                setting("S_hape", &self.shape),
                setting("Show it _next to the mouse", &self.visibility),
                setting("Icon in the top _bar", &self.top_bar_icon),
            ],
        );

        let whole_pages = setting("Read _whole pages", &self.whole_pages);
        whole_pages.set_subtitle(
            "If the answer is not on the screen, Claude gets all the text of the window you are \
             using",
        );
        let privacy =
            group("Privacy", &[whole_pages, setting("_Keep past questions", &self.history)]);
        privacy.set_description(Some(
            "With each question, Claude gets your question, a picture of each screen, where your \
             mouse is and what you circled, and the last few questions and answers. Your voice \
             stays on this computer, unless you choose AssemblyAI. The pictures are deleted here \
             right away.",
        ));

        let version = gtk::Label::builder()
            .label(env!("CARGO_PKG_VERSION"))
            .css_classes(["dim-label"])
            .selectable(true)
            .build();
        let about = group("About", &[fact("Linux Buddy version", &version)]);

        scrolled(&[
            answers.upcast_ref(),
            speech.upcast_ref(),
            look.upcast_ref(),
            general.upcast_ref(),
            privacy.upcast_ref(),
            key.upcast_ref(),
            checks.upcast_ref(),
            about.upcast_ref(),
        ])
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
        let known = MODELS.iter().position(|(model, _)| *model == config.claude_model);
        // A model from the settings file gets a line of its own.
        let extra = known.is_none().then_some(config.claude_model.as_str());
        let additions = self.model_names.n_items() - MODELS.len() as u32;
        self.model_names.splice(MODELS.len() as u32, additions, extra.as_slice());
        self.model.set_selected(known.unwrap_or(MODELS.len()) as u32);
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
        if let Ok(color) = gdk::RGBA::parse(&look.color) {
            self.color.set_rgba(&color);
        }
        self.size.set_selected(nearest(&SIZES.map(|(size, _)| size), look.size));
        let shape = CursorShape::ALL.iter().position(|shape| *shape == look.shape);
        self.shape.set_selected(shape.unwrap_or(0) as u32);
        self.visibility.set_selected(u32::from(look.always_visible));
        self.top_bar_icon.set_active(look.top_bar_icon);
        self.speech.set_selected(u32::from(config.speech == SpeechMode::Cloud));
        self.voice.set_selected(u32::from(config.offline_voice));
        let speeds = SPEEDS.map(|(speed, _)| f64::from(speed));
        self.speed.set_selected(nearest(&speeds, f64::from(config.speaking_speed)));
        for row in &self.offline {
            row.set_visible(config.speech == SpeechMode::Offline);
        }
        self.cloud.set_visible(config.speech == SpeechMode::Cloud);
        self.is_updating.set(false);
    }
}

/// The position of the choice that is closest to a value from the settings file.
fn nearest(choices: &[f64], value: f64) -> u32 {
    let distance = |index: &usize| (choices[*index] - value).abs();
    (0..choices.len()).min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap_or(0) as u32
}

fn hex(color: &gdk::RGBA) -> String {
    let byte = |share: f32| (share.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(color.red()), byte(color.green()), byte(color.blue()))
}

impl Window {
    pub fn new(app: &adw::Application, requests: mpsc::Sender<Request>) -> Rc<Self> {
        load_style();
        let keys = [(); 4].map(|()| {
            let keys = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            show_keys(&keys, "Not set up yet");
            keys
        });
        let claude_key = key_entry(
            &requests,
            Service::Claude,
            "Saved in your keyring. Enter a new key to replace it.",
        );
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Linux Buddy")
            .default_width(600)
            .default_height(720)
            .hide_on_close(true)
            .build();
        let this = Rc::new(Self {
            test: TestWindow::new(&window, &requests),
            window,
            conversation: Conversation::new(&requests),
            setup: Setup::new(&requests, &keys[0], &keys[1]),
            history: HistoryPage::new(requests.clone()),
            usage: UsagePage::new(),
            settings: Settings::new(requests.clone()),
            checks: ChecksPart::new(&requests, &claude_key),
            claude_key,
            keys,
            requests,
            is_ready: Cell::new(false),
        });
        this.build();
        this
    }

    pub fn present(&self) {
        // The day may have changed since the last answer.
        submit(&self.requests, Request::ShowUsage);
        self.window.present();
    }

    fn build(&self) {
        let test = Rc::clone(&self.test);
        self.checks.test.connect_clicked(move |_| test.present());
        let home = scrolled(&[
            self.conversation.widget().upcast_ref(),
            self.setup.area.upcast_ref(),
            self.setup.keys.upcast_ref(),
        ]);
        let settings = self.settings.widget(
            &self.keys[2],
            &self.keys[3],
            &self.claude_key,
            &self.checks.widget(),
        );
        let usage = self.usage.widget(&self.settings.limit);
        let pages = adw::ViewStack::new();
        for (page, name, icon) in [
            (&home, "Home", "user-home-symbolic"),
            (&self.history.widget(), "History", "document-open-recent-symbolic"),
            (&usage, "Usage", "power-profile-performance-symbolic"),
            (&settings, "Settings", "emblem-system-symbolic"),
        ] {
            pages.add_titled_with_icon(page, Some(name), name, icon);
        }
        let switcher = adw::ViewSwitcher::builder()
            .stack(&pages)
            .policy(adw::ViewSwitcherPolicy::Wide)
            .build();
        let bar = adw::HeaderBar::builder().title_widget(&switcher).build();
        // GTK selects the whole answer when its page gets the focus.
        let answer = self.conversation.answer.downgrade();
        pages.connect_visible_child_notify(move |_| {
            let answer = answer.clone();
            glib::idle_add_local_once(move || {
                if let Some(answer) = answer.upgrade() {
                    answer.select_region(0, 0);
                }
            });
        });
        let view = adw::ToolbarView::builder().content(&pages).build();
        view.add_top_bar(&bar);
        self.window.set_content(Some(&view));
    }

    pub fn update(&self, update: Update) {
        match update {
            Update::Status(status) => self.show_status(&status),
            Update::Download(share) => {
                self.setup.models.button.set_sensitive(false);
                self.setup.download.set_visible(true);
                self.setup.download.set_fraction(share);
            }
            Update::ScreenshotsAllowed => {
                self.setup.screenshots.row.set_visible(false);
                self.refresh_setup();
            }
            Update::Shortcuts(keys) => self.show_keys(&keys),
            Update::Usage(summary) => {
                self.usage.set_limit(self.settings.limit());
                self.usage.show(&summary);
            }
            Update::History(entries) => self.history.show(&entries),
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
            MenuChoice::Open => self.present(),
            MenuChoice::Stop => send_command(&self.requests, Command::Cancel),
            MenuChoice::ToggleArrow => {
                let list = &self.settings.visibility;
                list.set_selected(u32::from(list.selected() == 0));
            }
            MenuChoice::Quit => {
                if let Some(app) = self.window.application() {
                    app.quit();
                }
            }
        }
    }

    fn show_keys(&self, keys: &Keys) {
        for (label, key) in self.keys.iter().zip([&keys.talk, &keys.dictate].into_iter().cycle()) {
            show_keys(label, if key.is_empty() { "None" } else { key });
        }
        self.setup.shortcut.row.set_visible(false);
        self.refresh_setup();
    }

    fn show_status(&self, status: &Status) {
        self.settings.show(status);
        self.usage.set_limit(status.config.monthly_limit);
        self.conversation.problem.set_visible(false);
        let needs_models = status.config.speech == SpeechMode::Offline && !status.has_models;
        self.setup.models.row.set_visible(needs_models);
        if status.has_models {
            self.setup.download.set_visible(false);
        }
        self.setup.claude.set_visible(!status.has_claude_key);
        self.is_ready.set(status.is_ready);
        self.refresh_setup();
    }

    fn refresh_setup(&self) {
        self.setup.refresh();
        // The stop button is there while Linux Buddy is busy.
        if !self.conversation.stop.get_visible() {
            self.show_resting();
        }
    }

    fn show_resting(&self) {
        let is_ready = self.is_ready.get() && self.setup.is_done();
        self.conversation.picture.set_icon_name(Some(APP_ID));
        self.conversation.picture.set_pixel_size(96);
        self.conversation.picture.remove_css_class("accent");
        self.conversation.phase.set_text(if is_ready { "Ready" } else { "Almost There" });
        self.conversation.hint.set_text(if is_ready {
            "Hold a key, speak, and let go."
        } else {
            "Please finish these steps."
        });
    }

    fn show_event(&self, event: Event) {
        match event {
            Event::Phase(phase) => self.show_phase(phase),
            Event::Heard(question) => self.conversation.hear(&question),
            Event::Said(sentence) => self.conversation.say(&sentence),
            Event::Suggestions(questions) => self.conversation.suggest(&self.requests, questions),
            Event::Problem(problem) => self.show_problem(&problem),
            Event::Style(style) => {
                submit(&self.requests, Request::Change(Change::AnswerStyle(style)));
            }
            // The backend keeps these.
            Event::Answered(_) | Event::Timed(_) => (),
        }
    }

    fn show_phase(&self, phase: Phase) {
        if matches!(phase, Phase::Listening | Phase::Thinking | Phase::Dictating | Phase::Writing) {
            self.conversation.suggest(&self.requests, Vec::new());
        }
        if matches!(phase, Phase::Listening | Phase::Dictating) {
            self.conversation.clear();
        }
        self.conversation.stop.set_visible(phase != Phase::Idle);
        let (icon, text, hint) = match phase {
            Phase::Idle => {
                self.show_resting();
                return;
            }
            Phase::Listening => {
                ("audio-input-microphone-symbolic", "Listening", "Let go when you are done.")
            }
            Phase::Thinking => {
                ("content-loading-symbolic", "Thinking", "Claude looks at your screen.")
            }
            Phase::Speaking => ("audio-volume-high-symbolic", "Speaking", "Tap your key to stop."),
            Phase::Waiting => {
                ("input-mouse-symbolic", "Your Turn", "Click where the arrow points.")
            }
            Phase::Dictating => {
                ("audio-input-microphone-symbolic", "Dictating", "Let go when you are done.")
            }
            Phase::Writing => {
                ("document-edit-symbolic", "Writing", "The text appears in a moment.")
            }
        };
        self.conversation.picture.set_icon_name(Some(icon));
        self.conversation.picture.set_pixel_size(64);
        self.conversation.picture.add_css_class("accent");
        self.conversation.phase.set_text(text);
        self.conversation.hint.set_text(hint);
    }

    fn show_problem(&self, problem: &str) {
        self.conversation.problem.set_text(problem);
        self.conversation.problem.set_visible(true);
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
    .keycap {
        font-weight: bold; font-size: 0.9em; padding: 3px 9px; border-radius: 7px;
        background: alpha(currentColor, 0.08);
        box-shadow: inset 0 -2px alpha(currentColor, 0.14);
    }
    .answer { padding: 18px; }
    .hint { font-size: 1.1em; }
    .pill-small { border-radius: 99px; padding: 6px 14px; }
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
            tracing::warn!("Linux Buddy is not connected to the desktop");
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

    #[test]
    fn writes_colors_like_the_settings_file() {
        let color = gdk::RGBA::parse("#1a5fd6").unwrap();
        assert_eq!(hex(&color), "#1a5fd6");
    }

    #[rstest]
    #[case(0.1, 0)]
    #[case(1.4, 2)]
    #[case(9.0, 4)]
    fn finds_the_closest_choice(#[case] value: f64, #[case] index: u32) {
        assert_eq!(nearest(&SIZES.map(|(size, _)| size), value), index);
    }

    #[rstest]
    #[case(0, 0.0, "Nothing yet")]
    #[case(1, 0.004, "1 answer, less than $0.01")]
    #[case(12, 0.256, "12 answers, about $0.26")]
    fn describes_the_usage(#[case] answers: u64, #[case] dollars: f64, #[case] text: &str) {
        assert_eq!(describe(Period { answers, dollars, is_incomplete: false }), text);
    }
}
