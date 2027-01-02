//! The app. A second start passes its command on to the copy that already runs.

use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
};

use adw::prelude::*;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use cresco::{
    APP_ID,
    backend::{self, Request},
    former,
    session::Command,
    window::{Window, send_command},
};
use gtk::{gio, glib};
use tokio::sync::mpsc;

/// Hold a key, ask out loud, and an arrow shows you where to click.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Start without opening the window
    #[arg(long)]
    background: bool,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Start or stop listening, for keys that your desktop manages itself
    Listen { step: Step },
    /// Start or stop writing down what you say, for keys that your desktop manages itself
    Dictate { step: Step },
    /// Ask a question in writing
    Ask { question: Vec<String> },
    /// Open a line to type a question
    Type,
    /// Open the settings
    Settings,
    /// Show how much you have used
    Usage,
    /// Show the version
    About,
    /// Stop the current answer
    Cancel,
    /// Close Cresco
    Quit,
}

#[derive(Clone, Copy, ValueEnum)]
enum Step {
    Start,
    Stop,
    Toggle,
}

/// Lives as long as the app.
struct Running {
    window: Rc<Window>,
    requests: mpsc::Sender<Request>,
    _stays_open: gio::ApplicationHoldGuard,
}

fn main() -> Result<glib::ExitCode> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,cresco=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    // Answers --help and mistakes right here, before anything starts.
    Cli::parse();

    // GNOME recognizes the about dialog by this name.
    glib::set_prgname(Some(APP_ID));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("could not start the background work")?;
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let running: Rc<OnceCell<Running>> = Rc::default();
    let handle = runtime.handle().clone();
    app.connect_command_line(move |app, line| {
        let cli = match Cli::try_parse_from(line.arguments()) {
            Ok(cli) => cli,
            Err(error) => {
                tracing::warn!("{error}");
                return glib::ExitCode::from(2);
            }
        };
        if running.get().is_none() && former::is_running(app.dbus_connection().as_ref()) {
            ask_to_quit_former(app);
            return glib::ExitCode::FAILURE;
        }
        let running = running.get_or_init(|| start(app, &handle));
        act(running, cli);
        glib::ExitCode::SUCCESS
    });
    let code = app.run();
    runtime.shutdown_background();
    Ok(code)
}

fn start(app: &adw::Application, runtime: &tokio::runtime::Handle) -> Running {
    // Before anything reads or writes a file.
    if let Err(error) = former::take_over(&glib::user_config_dir(), &glib::user_data_dir()) {
        tracing::warn!("{error:#}");
    }
    let (requests, receiver) = mpsc::channel(16);
    let (sender, updates) = async_channel::bounded(256);
    runtime.spawn(backend::run(receiver, sender));
    let window = Window::new(app, requests.clone());
    let shown = Rc::clone(&window);
    glib::spawn_future_local(async move {
        while let Ok(update) = updates.recv().await {
            shown.update(update);
        }
    });
    Running {
        window,
        requests,
        _stays_open: app.hold(),
    }
}

/// Both at once would want the same keys, and the files can't move while Linux Buddy uses them.
fn ask_to_quit_former(app: &adw::Application) {
    let question = adw::AlertDialog::new(
        Some("Please Quit Linux Buddy First"),
        Some(
            "Cresco is the new name of Linux Buddy, which is still running. Choose Quit in the \
             menu of its icon in the top bar, or log out and log in again. Then open Cresco. It \
             takes over your settings, history and API keys.",
        ),
    );
    question.add_response("close", "Close");
    // Keeps the app open until the answer, and not longer.
    let stays_open = RefCell::new(Some(app.hold()));
    question.connect_closed(move |_| drop(stays_open.take()));
    question.present(None::<&gtk::Widget>);
}

fn act(running: &Running, cli: Cli) {
    match cli.action {
        None if cli.background => (),
        None => running.window.present_settings(),
        Some(Action::Listen { step }) => {
            let command = match step {
                Step::Start => Command::StartListening,
                Step::Stop => Command::StopListening,
                Step::Toggle => Command::ToggleListening,
            };
            send_command(&running.requests, command);
        }
        Some(Action::Dictate { step }) => {
            let command = match step {
                Step::Start => Command::StartDictation,
                Step::Stop => Command::StopListening,
                Step::Toggle => Command::ToggleDictation,
            };
            send_command(&running.requests, command);
        }
        Some(Action::Ask { question }) => {
            send_command(&running.requests, Command::Ask(question.join(" ")));
        }
        Some(Action::Type) => running.window.present_line(None),
        Some(Action::Settings) => running.window.present_settings(),
        Some(Action::Usage) => running.window.present_usage(),
        Some(Action::About) => running.window.present_about(),
        Some(Action::Cancel) => send_command(&running.requests, Command::Cancel),
        Some(Action::Quit) => running.window.quit(),
    }
}
