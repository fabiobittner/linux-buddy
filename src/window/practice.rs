//! What the test window shows to try a guide on: a list to scroll, a page that loads, and something
//! that looks like a terminal.

use std::{cell::RefCell, rc::Rc, time::Duration};

use gtk::{glib, prelude::*};
use tokio::sync::oneshot;

use super::{SPACING, vertical};
use crate::selftest::{LAST_LINE, Practice, SPOT_COLORS};

const LINES: usize = 60;
/// Visible without scrolling, but with room above it to scroll.
const SPOT_LINE: usize = 7;
const SPOT: &str = "      ";
const GOODS: [&str; 7] = [
    "apples", "bread", "cheese", "dates", "eggs", "flour", "grapes",
];
/// The output goes on longer than Linux Buddy needs to look at it.
const OUTPUT_LINES: usize = 24;
const OUTPUT_PAUSE: Duration = Duration::from_millis(800);

pub struct PracticeArea {
    pub widget: gtk::Box,
    text: gtk::TextView,
    prompt: gtk::Entry,
    terminal: RefCell<Option<Terminal>>,
}

struct Terminal {
    command: &'static str,
    started: Option<oneshot::Sender<()>>,
    finished: oneshot::Sender<()>,
    printed: usize,
}

impl PracticeArea {
    pub fn new() -> Rc<Self> {
        let text = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .left_margin(SPACING)
            .top_margin(SPACING)
            .build();
        let [pink, green] = SPOT_COLORS;
        for color in [pink, green] {
            let tag = gtk::TextTag::builder().name(color).background(color);
            text.buffer().tag_table().add(&tag.build());
        }
        let scroller = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .has_frame(true)
            .child(&text)
            .build();
        let prompt = gtk::Entry::builder()
            .placeholder_text("Type the command here")
            .build();
        prompt.add_css_class("monospace");
        let widget = vertical(SPACING);
        widget.append(&scroller);
        widget.append(&prompt);
        let this = Rc::new(Self {
            widget,
            text,
            prompt,
            terminal: RefCell::default(),
        });
        let weak = Rc::downgrade(&this);
        this.prompt.connect_activate(move |prompt| {
            if let Some(this) = weak.upgrade() {
                this.enter(prompt.text().trim());
            }
        });
        this
    }

    pub fn hide(&self) {
        self.widget.set_visible(false);
        // This also stops its output.
        self.terminal.take();
    }

    pub fn show(&self, practice: Practice) {
        self.hide();
        self.text.buffer().set_text("");
        self.prompt.set_text("");
        self.prompt
            .set_visible(matches!(practice, Practice::Terminal { .. }));
        self.widget.set_visible(true);
        match practice {
            Practice::List => self.fill(),
            Practice::Loading => self.print("Loading…", &[]),
            Practice::Terminal {
                command,
                started,
                finished,
            } => {
                self.terminal.replace(Some(Terminal {
                    command,
                    started: Some(started),
                    finished,
                    printed: 0,
                }));
                self.prompt.grab_focus();
            }
        }
    }

    /// Lines of different lengths, as in a real text. Otherwise scrolling would look like nothing.
    fn fill(&self) {
        let [pink, green] = SPOT_COLORS;
        for number in 1..=LINES {
            let goods = GOODS.iter().cycle().skip(number).take(number * 7 % 6);
            let goods: Vec<_> = goods.copied().collect();
            self.print(&format!("{number:2}  {} ", goods.join(", ")), &[]);
            if number == SPOT_LINE {
                self.print(SPOT, &[pink]);
                self.print(SPOT, &[green]);
            }
            self.print("\n", &[]);
        }
        self.print(SPOT, &[green]);
        self.print(SPOT, &[pink]);
        self.print(&format!("  {LAST_LINE}"), &[]);
        let buffer = self.text.buffer();
        buffer.place_cursor(&buffer.start_iter());
        // The window only knows the height of the text a moment later.
        if let Some(position) = self.text.vadjustment() {
            glib::idle_add_local_once(move || position.set_value(0.0));
        }
    }

    fn print(&self, text: &str, tags: &[&str]) {
        let buffer = self.text.buffer();
        buffer.insert_with_tags_by_name(&mut buffer.end_iter(), text, tags);
    }

    fn print_line(&self, text: &str) {
        self.print(&format!("{text}\n"), &[]);
        let buffer = self.text.buffer();
        let end = buffer.create_mark(None, &buffer.end_iter(), false);
        self.text.scroll_mark_onscreen(&end);
        buffer.delete_mark(&end);
    }

    /// Nothing that is typed here is ever run.
    fn enter(self: &Rc<Self>, typed: &str) {
        let started = {
            let mut terminal = self.terminal.borrow_mut();
            let Some(terminal) = terminal.as_mut() else {
                return;
            };
            if terminal.command == typed {
                // Empty if it runs already.
                terminal.started.take()
            } else {
                None
            }
        };
        self.prompt.set_text("");
        self.print_line(&format!("$ {typed}"));
        let Some(started) = started else {
            self.print_line("That is not the command on the card.");
            return;
        };
        // The test may have stopped waiting meanwhile.
        started.send(()).ok();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(OUTPUT_PAUSE, move || match weak.upgrade() {
            Some(this) => this.go_on(),
            None => glib::ControlFlow::Break,
        });
    }

    fn go_on(&self) -> glib::ControlFlow {
        let printed = {
            let mut terminal = self.terminal.borrow_mut();
            let Some(terminal) = terminal.as_mut() else {
                return glib::ControlFlow::Break;
            };
            terminal.printed += 1;
            terminal.printed
        };
        if printed <= OUTPUT_LINES {
            self.print_line(&format!("Pretending to update {printed} of {OUTPUT_LINES}"));
            return glib::ControlFlow::Continue;
        }
        self.print_line("$");
        if let Some(terminal) = self.terminal.take() {
            terminal.finished.send(()).ok();
        }
        glib::ControlFlow::Break
    }
}
