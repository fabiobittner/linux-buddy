//! The steps to a Claude key: an account, credit, and the key itself.

use std::{cell::Cell, rc::Rc};

use adw::prelude::*;
use tokio::sync::mpsc;

use super::{BILLING, SPACING, alert_label, on_click, submit};
use crate::{
    backend::{KeyCheck, Request, Status},
    secrets::Service,
};

const CONSOLE: &str = "https://platform.claude.com/";
const KEYS: &str = "https://platform.claude.com/keys/api-keys";
/// The price is from <https://platform.claude.com/docs/en/about-claude/pricing> of January 2027. An
/// answer of the recommended model costs about 1.5 cents.
const CREDIT: &str = "$5 is the smallest amount and lasts for about 300 questions. With a Claude \
    <a href=\"https://platform.claude.com/docs/en/about-claude/api-credits-for-subscribers\">Max, \
    Ultra or Team</a> plan, claim your monthly credit instead.";
const NO_CREDIT: &str =
    "Your key works and is saved, but your account has no credit yet. Add some, then check again.";

/// A field for a Claude key. It says below whether the key works.
pub struct KeyField {
    pub group: adw::PreferencesGroup,
    entry: adw::PasswordEntryRow,
    note: gtk::Box,
    spinner: adw::Spinner,
    icon: gtk::Image,
    text: gtk::Label,
    /// Whether the check that runs was started here.
    is_waiting: Rc<Cell<bool>>,
}

impl KeyField {
    pub fn new(requests: &mpsc::Sender<Request>, title: &str) -> Self {
        let group = adw::PreferencesGroup::new();
        let field = Self::within(&group, requests, title);
        group.add(&field.entry);
        group.add(&field.note);
        field
    }

    /// Leaves it to the caller to add the parts to the group.
    fn within(
        group: &adw::PreferencesGroup,
        requests: &mpsc::Sender<Request>,
        title: &str,
    ) -> Self {
        let entry = adw::PasswordEntryRow::builder()
            .title(title)
            .show_apply_button(true)
            .build();
        let is_waiting = Rc::new(Cell::new(false));
        let save = {
            let (requests, is_waiting) = (requests.clone(), Rc::clone(&is_waiting));
            move |entry: &adw::PasswordEntryRow| {
                let key = entry.text();
                if !key.trim().is_empty() {
                    is_waiting.set(true);
                    submit(&requests, Request::SaveKey(Service::Claude, key.into()));
                }
            }
        };
        entry.connect_apply(save.clone());
        // Enter tries the same key once more, for example when the connection is back.
        entry.connect_entry_activated(save);

        let note = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        note.set_margin_top(SPACING);
        note.set_visible(false);
        let spinner = adw::Spinner::new();
        let icon = gtk::Image::builder().valign(gtk::Align::Start).build();
        let text = alert_label();
        text.set_hexpand(true);
        note.append(&spinner);
        note.append(&icon);
        note.append(&text);
        Self {
            group: group.clone(),
            entry,
            note,
            spinner,
            icon,
            text,
            is_waiting,
        }
    }

    pub fn show(&self, check: &KeyCheck) {
        if !self.is_waiting.get() {
            return;
        }
        let is_running = *check == KeyCheck::Running;
        self.is_waiting.set(is_running);
        self.entry.set_sensitive(!is_running);
        if matches!(check, KeyCheck::Works | KeyCheck::LacksCredit) {
            self.entry.set_text("");
        }
        if matches!(check, KeyCheck::Failed(_)) {
            // The check took the focus away. This also selects the key, ready for another one.
            self.entry.grab_focus();
        }
        let (text, class) = match check {
            KeyCheck::Running => ("Checking…", None),
            KeyCheck::Works => ("", None),
            KeyCheck::LacksCredit => (NO_CREDIT, Some("warning")),
            KeyCheck::Failed(problem) => (problem.as_str(), Some("error")),
        };
        self.spinner.set_visible(is_running);
        self.icon.set_visible(!is_running);
        self.icon.set_icon_name(Some("dialog-warning-symbolic"));
        let classes: Vec<_> = class
            .into_iter()
            .flat_map(|class| ["note", class])
            .collect();
        self.note.set_css_classes(&classes);
        self.note.set_visible(!text.is_empty());
        self.text.set_text(text);
    }
}

/// One numbered line with a button that opens a page in the browser.
struct Step {
    row: adw::ActionRow,
    number: gtk::Label,
    tick: gtk::Image,
    open: gtk::Button,
}

impl Step {
    fn new(number: u8, page: &'static str) -> Self {
        let number = gtk::Label::builder()
            .label(number.to_string())
            .valign(gtk::Align::Center)
            .css_classes(["step-number"])
            .build();
        let tick = gtk::Image::builder()
            .icon_name("object-select-symbolic")
            .valign(gtk::Align::Center)
            .css_classes(["step-number", "done"])
            .build();
        let open = gtk::Button::builder()
            .label("Open")
            .valign(gtk::Align::Center)
            .build();
        open.connect_clicked(move |button| {
            let window = button.root().and_downcast::<gtk::Window>();
            gtk::UriLauncher::new(page).launch(
                window.as_ref(),
                None::<&gtk::gio::Cancellable>,
                move |result| {
                    if let Err(error) = result {
                        tracing::warn!("could not open {page}: {error}");
                    }
                },
            );
        });
        let row = adw::ActionRow::new();
        row.add_prefix(&tick);
        row.add_prefix(&number);
        row.add_suffix(&open);
        Self {
            row,
            number,
            tick,
            open,
        }
    }

    fn describe(&self, title: &str, text: &str) {
        self.row.set_title(title);
        self.row.set_subtitle(text);
        // Several buttons with the same word are hard to tell apart by ear.
        self.open
            .update_property(&[gtk::accessible::Property::Label(&format!("Open: {title}"))]);
    }

    fn set_done(&self, is_done: bool) {
        self.number.set_visible(!is_done);
        self.tick.set_visible(is_done);
        self.open.set_visible(!is_done);
    }
}

pub struct ClaudeSteps {
    field: KeyField,
    account: Step,
    credit: Step,
    key: Step,
    check_again: gtk::Button,
}

impl ClaudeSteps {
    pub fn new(requests: &mpsc::Sender<Request>) -> Self {
        let group = adw::PreferencesGroup::builder()
            .title("Connect Claude")
            .build();
        let field = KeyField::within(&group, requests, "Paste the key here");
        let account = Step::new(1, CONSOLE);
        let credit = Step::new(2, BILLING);
        let key = Step::new(3, KEYS);
        let check_again = gtk::Button::builder()
            .label("Check again")
            .valign(gtk::Align::Center)
            .build();
        let is_waiting = Rc::clone(&field.is_waiting);
        check_again.connect_clicked(move |_| is_waiting.set(true));
        on_click(&check_again, requests, || Request::CheckCredit);
        credit.row.add_suffix(&check_again);
        for step in [&account, &credit, &key] {
            group.add(&step.row);
        }
        group.add(&field.entry);
        group.add(&field.note);
        let steps = Self {
            field,
            account,
            credit,
            key,
            check_again,
        };
        steps.show_open(false);
        steps
    }

    pub fn widget(&self) -> &adw::PreferencesGroup {
        &self.field.group
    }

    pub fn show_check(&self, check: &KeyCheck) {
        self.check_again.set_sensitive(*check != KeyCheck::Running);
        self.field.show(check);
    }

    pub fn show_status(&self, status: &Status) {
        self.show_open(status.has_claude_key);
        self.widget()
            .set_visible(!status.has_claude_key || status.lacks_credit);
    }

    /// Shows what is left. A key that works proves that there is an account.
    fn show_open(&self, has_key: bool) {
        self.widget().set_description(Some(if has_key {
            "Only the credit is missing."
        } else {
            "Cresco asks Claude with a key of your own, and keeps it in your keyring. Skip what \
             you have already done."
        }));
        self.credit.describe("Add credit", CREDIT);
        if has_key {
            self.account.describe("Account", "Done");
            self.key
                .describe("Key", "Works, and is saved in your keyring");
            self.credit.number.add_css_class("current");
            self.credit.open.add_css_class("suggested-action");
        } else {
            self.account.describe(
                "Create an account",
                "With Anthropic, the company behind Claude.",
            );
            self.key.describe(
                "Create a key",
                "If you are asked how to connect, choose “Somewhere else”. Then copy the key.",
            );
            self.credit.number.remove_css_class("current");
            self.credit.open.remove_css_class("suggested-action");
        }
        self.account.set_done(has_key);
        self.key.set_done(has_key);
        self.credit.set_done(false);
        self.check_again.set_visible(has_key);
        self.field.entry.set_visible(!has_key);
    }
}
