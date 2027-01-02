//! GNOME: the Shell extension draws the arrow, portals provide the shortcut and screenshots.

use std::{collections::HashMap, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use ashpd::{
    AppID,
    desktop::{
        CreateSessionOptions, Session,
        global_shortcuts::{
            BindShortcutsOptions, ConfigureShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut,
        },
        screenshot::Screenshot,
    },
};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::{
    sync::{Mutex, mpsc},
    time::Instant,
};
use zbus::{Connection, OwnedVariant, proxy};

use super::{Desktop, Phase};
use crate::look::Look;
use crate::{
    APP_ID,
    drawing::{Drawing, Surface},
    history::Entry,
    page::{self, Page},
    screen::{Monitor, Screen, Target, Trace, split_by_monitor},
    session::Command,
};

/// The extension obeys only the program that owns this name.
const OVERLAY_CLIENT: &str = "io.github.fabiobittner.Cresco.Core";
/// Must match `VERSION` in extension.js.
const OVERLAY_VERSION: u32 = 20;
const EXTENSION: &str = "cresco@fabiobittner.github.io";
/// Stands for the picture board where a monitor is expected.
const BOARD: i32 = -1;
/// Enough for a menu to open.
const MIN_SETTLE_TIME: Duration = Duration::from_millis(350);
const SETTLE_CHECK: Duration = Duration::from_millis(60);
/// Some apps and pages take long to start.
const MAX_SETTLE_TIME: Duration = Duration::from_secs(6);
/// Claude has already seen that something is still loading.
const MAX_CHANGE_TIME: Duration = Duration::from_secs(10);
const TALK: &str = "talk";
const DICTATE: &str = "dictate";
const TYPE: &str = "type";
const CHANGE_KEYS_BY_HAND: &str = "Please set the keys in the GNOME settings, under Apps, Cresco.";

#[proxy(
    interface = "io.github.fabiobittner.Cresco.Overlay",
    default_service = "org.gnome.Shell",
    default_path = "/io/github/fabiobittner/Cresco/Overlay"
)]
trait Overlay {
    fn get_state(&self) -> zbus::Result<String>;
    fn get_trail(&self) -> zbus::Result<Vec<(u32, f64, f64)>>;
    fn set_phase(&self, phase: &str) -> zbus::Result<()>;
    fn hear(&self, loudness: f64) -> zbus::Result<()>;
    fn set_look(&self, size: f64, is_always_visible: bool, has_icon: bool) -> zbus::Result<()>;
    fn set_recent(&self, entries: &[(u64, String, String, bool, bool)]) -> zbus::Result<()>;
    fn open_board(&self, title: &str) -> zbus::Result<()>;
    fn close_board(&self) -> zbus::Result<()>;
    fn show_command(&self, command: &str) -> zbus::Result<()>;
    fn hide_command(&self) -> zbus::Result<()>;
    fn caption(&self, text: &str) -> zbus::Result<()>;
    fn suggest(&self, questions: &[String]) -> zbus::Result<()>;
    fn keys_changed(&self) -> zbus::Result<()>;
    fn watch_target(&self) -> zbus::Result<()>;
    /// Remembers what the windows show now, to notice later that the user has scrolled.
    fn remember_windows(&self) -> zbus::Result<()>;
    fn watch_scroll(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn scrolled(&self) -> zbus::Result<()>;
    fn watch_keys(&self, pause: u32) -> zbus::Result<()>;
    #[zbus(signal)]
    fn typed(&self) -> zbus::Result<()>;
    fn watch_finish(&self, pause: u32, patience: u32) -> zbus::Result<()>;
    #[zbus(signal)]
    fn finished(&self) -> zbus::Result<()>;
    /// Looks out for what appears after the last picture.
    fn watch_change(&self) -> zbus::Result<()>;
    /// Whether something new has appeared and stands still.
    fn has_changed(&self) -> zbus::Result<bool>;
    fn is_settled(&self) -> zbus::Result<bool>;
    fn is_held(&self) -> zbus::Result<bool>;
    #[zbus(signal)]
    fn keys_released(&self) -> zbus::Result<()>;
    fn insert(&self, text: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn target_clicked(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn suggestion_chosen(&self, question: String) -> zbus::Result<()>;
    #[zbus(signal)]
    fn menu_chosen(&self, choice: String, entry: u64) -> zbus::Result<()>;
    fn draw(
        &self,
        monitor: i32,
        shape: &str,
        color: &str,
        is_filled: bool,
        points: &[(f64, f64)],
        label: (&str, &[(f64, f64, f64, f64)]),
    ) -> zbus::Result<()>;
    fn point_at(&self, monitor: u32, x: f64, y: f64, label: &str) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.gnome.Shell.Extensions",
    default_service = "org.gnome.Shell.Extensions",
    default_path = "/org/gnome/Shell/Extensions"
)]
trait Extensions {
    fn enable_extension(&self, uuid: &str) -> zbus::Result<bool>;
    #[zbus(property)]
    fn user_extensions_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_user_extensions_enabled(&self, enabled: bool) -> zbus::Result<()>;
}

/// Where the desktop remembers which app may do what.
#[proxy(
    interface = "org.freedesktop.impl.portal.PermissionStore",
    default_service = "org.freedesktop.impl.portal.PermissionStore",
    default_path = "/org/freedesktop/impl/portal/PermissionStore"
)]
trait PermissionStore {
    fn lookup(
        &self,
        table: &str,
        id: &str,
    ) -> zbus::Result<(HashMap<String, Vec<String>>, OwnedVariant)>;
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OverlayState {
    #[serde(default)]
    version: u32,
    pointer_monitor: u32,
    monitors: Vec<Monitor>,
    /// The title of the window that the user is working in.
    #[serde(default)]
    window: Option<String>,
}

/// What the menu in the top bar offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuChoice {
    /// Open the line for a typed question.
    Type,
    Settings,
    Usage,
    About,
    /// Show the picture of this answer again.
    Picture(u64),
    /// Show the command of this answer again.
    Command(u64),
    Stop,
    ToggleArrow,
    Quit,
}

impl MenuChoice {
    /// The names are those in indicator.js.
    fn from_name(name: &str, entry: u64) -> Option<Self> {
        match name {
            "type" => Some(Self::Type),
            "settings" => Some(Self::Settings),
            "usage" => Some(Self::Usage),
            "about" => Some(Self::About),
            "picture" => Some(Self::Picture(entry)),
            "command" => Some(Self::Command(entry)),
            "stop" => Some(Self::Stop),
            "arrow" => Some(Self::ToggleArrow),
            "quit" => Some(Self::Quit),
            _ => None,
        }
    }
}

/// The keys, as GNOME describes them. That text is in the system language, so it is only ever
/// shown, never interpreted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys {
    pub talk: String,
    /// Empty if the user did not want one.
    pub dictate: String,
    /// Opens the line for a typed question. Empty if the user did not want one.
    pub typing: String,
}

impl From<&[Shortcut]> for Keys {
    fn from(shortcuts: &[Shortcut]) -> Self {
        let describe = |id: &str| {
            let shortcut = shortcuts.iter().find(|shortcut| shortcut.id() == id);
            shortcut
                .map(|shortcut| readable(shortcut.trigger_description()))
                .unwrap_or_default()
        };
        Self {
            talk: describe(TALK),
            dictate: describe(DICTATE),
            typing: describe(TYPE),
        }
    }
}

/// GNOME describes keys with words in the language of the system, such as `Trykk på
/// Ctrl+Alt+space`, or in its technical spelling, such as `<Control><Alt>space`. Only the keys fit
/// into a sentence.
fn readable(description: &str) -> String {
    let text = [
        ("<Control>", "Ctrl+"),
        ("<Alt>", "Alt+"),
        ("<Shift>", "Shift+"),
        ("<Super>", "Super+"),
    ]
    .into_iter()
    .fold(description.to_owned(), |text, (technical, plain)| {
        text.replace(technical, plain)
    });
    let is_keys = |word: &&str| word.trim_matches('+').contains('+');
    text.split_whitespace()
        .find(is_keys)
        .map_or(text.clone(), str::to_owned)
}

/// The registered keys. They stop working as soon as this is dropped.
pub struct Shortcuts {
    portal: GlobalShortcuts,
    session: Session<GlobalShortcuts>,
}

impl Shortcuts {
    /// Opens the desktop's own window for changing the keys.
    pub async fn change(&self) -> Result<()> {
        self.portal
            .configure_shortcuts(&self.session, None, ConfigureShortcutsOptions::default())
            .await
            .context(CHANGE_KEYS_BY_HAND)
    }
}

pub struct Gnome {
    connection: Connection,
    overlay: OverlayProxy<'static>,
    /// Held while GNOME takes a picture, because it never answers a second request meanwhile.
    camera: Arc<Mutex<()>>,
}

impl Gnome {
    pub async fn connect() -> Result<Self> {
        let connection = Connection::session()
            .await
            .context("no connection to the desktop")?;
        connection
            .request_name(OVERLAY_CLIENT)
            .await
            .context("another copy of Cresco is already running")?;
        // Lets GNOME remember permissions and the shortcut for this app.
        let app_id = AppID::try_from(APP_ID).context("the app id is invalid")?;
        ashpd::register_host_app_with_connection(connection.clone(), app_id)
            .await
            .context("the desktop portal did not accept the app. Is its desktop file installed?")?;
        let overlay = OverlayProxy::new(&connection).await?;
        Ok(Self {
            connection,
            overlay,
            camera: Arc::default(),
        })
    }

    /// Makes sure that the extension runs, and says what to do if it can't.
    pub async fn start_overlay(&self) -> Result<()> {
        if self.overlay.get_state().await.is_ok() {
            // After an update, GNOME keeps the old extension until the next login.
            ensure!(
                self.state().await?.version == OVERLAY_VERSION,
                "Cresco was updated. Please log out and log in again to finish."
            );
            return Ok(());
        }
        let extensions = ExtensionsProxy::new(&self.connection).await?;
        ensure!(
            extensions.user_extensions_enabled().await.unwrap_or(true),
            "GNOME extensions are switched off. Please switch them on in the Extensions app."
        );
        let found = extensions
            .enable_extension(EXTENSION)
            .await
            .unwrap_or(false);
        ensure!(
            found,
            "GNOME has not loaded the Cresco extension yet. Please log out and log in again."
        );
        for _ in 0..20 {
            if self.overlay.get_state().await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        anyhow::bail!("The Cresco extension did not start. Please log out and log in again.")
    }

    pub async fn set_look(&self, look: &Look) -> Result<()> {
        self.overlay
            .set_look(look.size, look.always_visible, look.top_bar_icon)
            .await
            .context("could not change the look of the arrow")
    }

    /// Lists the last answers in the menu of the top bar, newest first.
    pub async fn set_recent(&self, entries: &[&Entry]) -> Result<()> {
        let entries: Vec<_> = entries
            .iter()
            .map(|entry| {
                let has_picture = !entry.picture().is_empty();
                let has_command = entry.command().is_some();
                (
                    entry.id,
                    entry.question.clone(),
                    entry.text(),
                    has_picture,
                    has_command,
                )
            })
            .collect();
        self.overlay
            .set_recent(&entries)
            .await
            .context("could not show the last questions")
    }

    pub async fn ask_apps_to_share(&self) -> Result<()> {
        page::ask_apps_to_share(&self.connection)
            .await
            .context("Cresco can only see what is on the screen, not the whole page")
    }

    /// Whether the user has already allowed screenshots. Never asks.
    pub async fn may_take_screenshots(&self) -> bool {
        let permissions = async {
            PermissionStoreProxy::new(&self.connection)
                .await?
                .lookup("screenshot", "screenshot")
                .await
        };
        // Until an app has asked for the first time, the store has no entry and returns an error.
        permissions.await.is_ok_and(|(apps, _)| {
            apps.get(APP_ID)
                .is_some_and(|answer| answer.iter().any(|word| word == "yes"))
        })
    }

    /// Reports what the user picks from the menu in the top bar, until the app quits.
    pub async fn listen_to_menu(
        &self,
        on_choice: impl Fn(MenuChoice) + Send + 'static,
    ) -> Result<()> {
        let mut chosen = self.overlay.receive_menu_chosen().await?;
        tokio::spawn(async move {
            while let Some(signal) = chosen.next().await {
                let choice = signal.args().ok();
                match choice.and_then(|args| MenuChoice::from_name(&args.choice, args.entry)) {
                    Some(choice) => on_choice(choice),
                    None => tracing::warn!("the menu sent something unknown"),
                }
            }
        });
        Ok(())
    }

    /// Turns a click on a suggestion into a question until the app quits.
    pub async fn listen_for_suggestions(&self, commands: mpsc::Sender<Command>) -> Result<()> {
        let mut chosen = self.overlay.receive_suggestion_chosen().await?;
        tokio::spawn(async move {
            while let Some(signal) = chosen.next().await {
                let Ok(arguments) = signal.args() else {
                    continue;
                };
                if commands
                    .send(Command::FollowUp(arguments.question.clone()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        Ok(())
    }

    /// Registers the keys and turns them into commands until the app quits. Hands every later
    /// change that the user makes in the desktop's settings to `on_change`. The key for
    /// typing goes to `on_type`, with what lets a window come to the front.
    pub async fn listen_for_shortcuts(
        &self,
        [talk, dictate, typing]: [&str; 3],
        commands: mpsc::Sender<Command>,
        on_change: impl Fn(Keys) + Send + 'static,
        on_type: impl Fn(Option<String>) + Send + 'static,
    ) -> Result<Shortcuts> {
        let portal = GlobalShortcuts::with_connection(self.connection.clone())
            .await
            .context("this desktop offers no global shortcuts")?;
        let mut pressed = portal.receive_activated().await?;
        let mut released = portal.receive_deactivated().await?;
        let mut let_go = self.overlay.receive_keys_released().await?;
        let mut changed = portal.receive_shortcuts_changed().await?;
        let session: Session<GlobalShortcuts> = portal
            .create_session(CreateSessionOptions::default())
            .await?;
        let shortcuts = [
            NewShortcut::new(TALK, "Hold to ask Cresco").preferred_trigger(Some(talk)),
            NewShortcut::new(DICTATE, "Hold to dictate").preferred_trigger(Some(dictate)),
            NewShortcut::new(TYPE, "Type a question").preferred_trigger(Some(typing)),
        ];
        let bound = portal
            .bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default())
            .await?
            .response()
            .context("the shortcut was not allowed")?;
        let keys = Keys::from(bound.shortcuts());
        ensure!(
            !keys.talk.is_empty(),
            "GNOME assigned no key. {CHANGE_KEYS_BY_HAND}"
        );
        on_change(keys);
        self.let_keys_work_in_menus().await;

        let overlay = self.overlay.clone();
        tokio::spawn(async move {
            loop {
                let command = tokio::select! {
                    // A short tap arrives as both at once, and must not start after it has stopped.
                    biased;
                    Some(event) = pressed.next() => match event.shortcut_id() {
                        TALK => Command::StartListening,
                        DICTATE => Command::StartDictation,
                        TYPE => {
                            let token = event.options().get("activation_token");
                            on_type(token.and_then(|token| token.downcast_ref().ok()));
                            continue;
                        }
                        _ => continue,
                    },
                    Some(_) = released.next() => Command::StopListening,
                    // GNOME says nothing if Ctrl or Alt comes up first, so the extension does.
                    Some(_) = let_go.next() => Command::StopListening,
                    Some(change) = changed.next() => {
                        on_change(Keys::from(change.shortcuts()));
                        if let Err(error) = overlay.keys_changed().await {
                            tracing::debug!("the new keys will not work in menus: {error}");
                        }
                        continue;
                    }
                    else => break,
                };
                if commands.send(command).await.is_err() {
                    break;
                }
            }
        });
        Ok(Shortcuts { portal, session })
    }

    /// GNOME ignores the keys of apps while the calendar or another menu is open.
    async fn let_keys_work_in_menus(&self) {
        if let Err(error) = self.overlay.keys_changed().await {
            tracing::debug!("the keys will not work in menus: {error}");
        }
    }

    async fn state(&self) -> Result<OverlayState> {
        let json = self
            .overlay
            .get_state()
            .await
            .context("the Cresco extension does not answer")?;
        serde_json::from_str(&json).context("the Cresco extension has a different version")
    }
}

/// Takes one picture of all monitors. The desktop hands it over as a file, which is deleted.
async fn take_screenshot(connection: Connection) -> Result<Vec<u8>> {
    let answer = Screenshot::request()
        .interactive(false)
        .modal(false)
        .connection(Some(connection))
        .send()
        .await?
        .response()
        .context("GNOME did not allow the screenshot. Please allow it in the Cresco window.")?;
    let path = url::Url::parse(&answer.uri().to_string())
        .ok()
        .and_then(|url| url.to_file_path().ok())
        .context("the desktop returned no screenshot file")?;
    let bytes = tokio::fs::read(&path)
        .await
        .context("could not read the screenshot");
    // Never leave a picture of the screen behind, even if it could not be read.
    tokio::fs::remove_file(&path)
        .await
        .context("could not delete the screenshot after use")?;
    bytes
}

#[async_trait]
impl Desktop for Gnome {
    async fn capture(&self) -> Result<Vec<Screen>> {
        let state = self.state().await?;
        // A task of its own, so that the file is deleted even if the question is cancelled.
        let start = Instant::now();
        let (camera, connection) = (Arc::clone(&self.camera), self.connection.clone());
        let taking = tokio::spawn(async move {
            // The picture of a cancelled question may still be on its way.
            let _turn = camera.lock().await;
            take_screenshot(connection).await
        });
        let bytes = taking.await??;
        if let Err(error) = self.overlay.remember_windows().await {
            tracing::warn!("scrolling will go unnoticed: {error}");
        }
        tracing::debug!(
            "GNOME took {:.2} s for the picture",
            start.elapsed().as_secs_f64()
        );
        tokio::task::spawn_blocking(move || {
            let picture = image::load_from_memory(&bytes).context("the screenshot is damaged")?;
            split_by_monitor(&picture, &state.monitors, state.pointer_monitor)
        })
        .await?
    }

    async fn window(&self) -> Result<Option<String>> {
        Ok(self.state().await?.window)
    }

    async fn read_page(&self, window: &str) -> Result<Page> {
        // Another app may have switched it off. A browser that is opened again needs it.
        self.ask_apps_to_share().await?;
        page::read(&self.connection, window).await
    }

    async fn trail(&self) -> Result<Vec<Trace>> {
        let trail = self.overlay.get_trail().await?;
        Ok(trail
            .into_iter()
            .map(|(monitor, x, y)| Trace { monitor, x, y })
            .collect())
    }

    async fn show(&self, phase: Phase) -> Result<()> {
        Ok(self.overlay.set_phase(phase.name()).await?)
    }

    async fn hear(&self, loudness: f64) -> Result<()> {
        Ok(self.overlay.hear(loudness).await?)
    }

    async fn point(&self, target: &Target) -> Result<()> {
        Ok(self
            .overlay
            .point_at(target.monitor, target.x, target.y, &target.label)
            .await?)
    }

    async fn open_board(&self, title: &str) -> Result<()> {
        Ok(self.overlay.open_board(title).await?)
    }

    async fn close_board(&self) -> Result<()> {
        Ok(self.overlay.close_board().await?)
    }

    async fn draw(&self, drawing: &Drawing) -> Result<()> {
        let monitor = match drawing.surface {
            Surface::Board => BOARD,
            Surface::Monitor(index) => i32::try_from(index)?,
        };
        Ok(self
            .overlay
            .draw(
                monitor,
                drawing.shape.name(),
                drawing.color.name(),
                drawing.is_filled,
                &drawing.points,
                (&drawing.label, &drawing.content),
            )
            .await?)
    }

    async fn show_command(&self, command: &str) -> Result<()> {
        Ok(self.overlay.show_command(command).await?)
    }

    async fn hide_command(&self) -> Result<()> {
        Ok(self.overlay.hide_command().await?)
    }

    async fn caption(&self, text: &str) -> Result<()> {
        Ok(self.overlay.caption(text).await?)
    }

    async fn suggest(&self, questions: &[String]) -> Result<()> {
        Ok(self.overlay.suggest(questions).await?)
    }

    async fn wait_for_click(&self) -> Result<()> {
        // Listens first, so that a fast click is not missed.
        let mut clicked = self.overlay.receive_target_clicked().await?;
        self.overlay.watch_target().await?;
        clicked
            .next()
            .await
            .context("the Cresco extension stopped")?;
        Ok(())
    }

    async fn wait_for_scroll(&self) -> Result<()> {
        let mut scrolled = self.overlay.receive_scrolled().await?;
        self.overlay.watch_scroll().await?;
        scrolled
            .next()
            .await
            .context("the Cresco extension stopped")?;
        Ok(())
    }

    async fn wait_for_keys(&self, pause: Duration) -> Result<()> {
        let mut typed = self.overlay.receive_typed().await?;
        self.overlay
            .watch_keys(u32::try_from(pause.as_millis())?)
            .await?;
        typed.next().await.context("the Cresco extension stopped")?;
        Ok(())
    }

    async fn is_key_held(&self) -> bool {
        self.overlay.is_held().await.unwrap_or(false)
    }

    async fn wait_for_finish(&self, pause: Duration, patience: Duration) -> Result<()> {
        let mut finished = self.overlay.receive_finished().await?;
        let milliseconds = |time: Duration| u32::try_from(time.as_millis());
        self.overlay
            .watch_finish(milliseconds(pause)?, milliseconds(patience)?)
            .await?;
        finished
            .next()
            .await
            .context("the Cresco extension stopped")?;
        Ok(())
    }

    async fn wait_for_change(&self) -> Result<()> {
        self.overlay.watch_change().await?;
        let changed = async {
            while !self.overlay.has_changed().await? {
                tokio::time::sleep(SETTLE_CHECK).await;
            }
            anyhow::Ok(())
        };
        // Claude looks again even if nothing has changed, and then decides what to do.
        tokio::time::timeout(MAX_CHANGE_TIME, changed)
            .await
            .unwrap_or(Ok(()))
    }

    async fn settle(&self) {
        if let Err(error) = self.overlay.watch_change().await {
            tracing::warn!("a page that is still loading will go unnoticed: {error}");
        }
        tokio::time::sleep(MIN_SETTLE_TIME).await;
        let quiet = async {
            // An extension that does not answer is no reason to wait.
            while !self.overlay.is_settled().await.unwrap_or(true) {
                tokio::time::sleep(SETTLE_CHECK).await;
            }
        };
        if tokio::time::timeout(MAX_SETTLE_TIME, quiet).await.is_err() {
            tracing::info!("the screen is still changing, going on anyway");
        }
    }

    async fn insert(&self, text: &str) -> Result<()> {
        self.overlay
            .insert(text)
            .await
            .context("could not write the text into the app")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("Press Ctrl+Alt+space", "Ctrl+Alt+space")]
    #[case("Trykk på Ctrl+Alt+space", "Ctrl+Alt+space")]
    #[case("<Control><Alt>v", "Ctrl+Alt+v")]
    #[case("Press F9", "Press F9")]
    #[case("", "")]
    fn keeps_only_the_keys(#[case] description: &str, #[case] keys: &str) {
        assert_eq!(readable(description), keys);
    }

    #[test]
    fn knows_every_choice_of_the_menu() {
        // The formatter may break a line between the parenthesis and the name.
        let menu: String = include_str!("../../extension/indicator.js")
            .split_whitespace()
            .collect();
        let mut known = Vec::new();
        for call in ["onChoice(\"", "_addDialog(\""] {
            let choices = menu
                .split(call)
                .skip(1)
                .filter_map(|rest| rest.split('"').next());
            known.extend(choices.map(|name| MenuChoice::from_name(name, 1).is_some()));
        }
        assert_eq!(known, [true; 9]);
        assert_eq!(MenuChoice::from_name("explode", 1), None);
    }
}
