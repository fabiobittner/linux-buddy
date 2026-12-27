//! GNOME: the Shell extension draws the arrow, portals provide the shortcut and screenshots.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use ashpd::{
    AppID,
    desktop::{
        CreateSessionOptions, Session,
        global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut},
        screenshot::Screenshot,
    },
};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::sync::mpsc;
use zbus::{Connection, OwnedVariant, proxy};

use super::{Desktop, Phase};
use crate::{
    APP_ID,
    drawing::{Drawing, Surface},
    screen::{Monitor, Screen, Target, split_by_monitor},
    session::Command,
};

/// The extension obeys only the program that owns this name.
const OVERLAY_CLIENT: &str = "org.linuxbuddy.Core";
/// Must match `VERSION` in extension.js.
const OVERLAY_VERSION: u32 = 2;
const EXTENSION: &str = "linux-buddy@linuxbuddy.org";
/// Stands for the picture board where a monitor is expected.
const BOARD: i32 = -1;
const SHORTCUT_ID: &str = "talk";

#[proxy(
    interface = "org.linuxbuddy.Overlay",
    default_service = "org.gnome.Shell",
    default_path = "/org/linuxbuddy/Overlay"
)]
trait Overlay {
    fn get_state(&self) -> zbus::Result<String>;
    fn set_phase(&self, phase: &str) -> zbus::Result<()>;
    fn open_board(&self, title: &str) -> zbus::Result<()>;
    fn close_board(&self) -> zbus::Result<()>;
    fn draw(
        &self,
        monitor: i32,
        shape: &str,
        color: &str,
        is_filled: bool,
        points: &[(f64, f64)],
        label: &str,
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
}

pub struct Gnome {
    connection: Connection,
    overlay: OverlayProxy<'static>,
}

impl Gnome {
    pub async fn connect() -> Result<Self> {
        let connection = Connection::session().await.context("no connection to the desktop")?;
        connection
            .request_name(OVERLAY_CLIENT)
            .await
            .context("another copy of Linux Buddy is already running")?;
        // Lets GNOME remember permissions and the shortcut for this app.
        let app_id = AppID::try_from(APP_ID).context("the app id is invalid")?;
        ashpd::register_host_app_with_connection(connection.clone(), app_id)
            .await
            .context("the desktop portal did not accept the app. Is its desktop file installed?")?;
        let overlay = OverlayProxy::new(&connection).await?;
        Ok(Self { connection, overlay })
    }

    /// Makes sure that the extension runs, and says what to do if it can't.
    pub async fn start_overlay(&self) -> Result<()> {
        if self.overlay.get_state().await.is_ok() {
            // After an update, GNOME keeps the old extension until the next login.
            ensure!(
                self.state().await?.version == OVERLAY_VERSION,
                "Linux Buddy was updated. Please log out and log in again to finish."
            );
            return Ok(());
        }
        let extensions = ExtensionsProxy::new(&self.connection).await?;
        ensure!(
            extensions.user_extensions_enabled().await.unwrap_or(true),
            "GNOME extensions are switched off. Please switch them on in the Extensions app."
        );
        let found = extensions.enable_extension(EXTENSION).await.unwrap_or(false);
        ensure!(
            found,
            "GNOME has not loaded the Linux Buddy extension yet. Please log out and log in again."
        );
        for _ in 0..20 {
            if self.overlay.get_state().await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        anyhow::bail!("The Linux Buddy extension did not start. Please log out and log in again.")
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
            apps.get(APP_ID).is_some_and(|answer| answer.iter().any(|word| word == "yes"))
        })
    }

    /// Registers the hold-to-talk key and turns it into commands until the app quits.
    ///
    /// Returns GNOME's description of the key. It is written in the system language, so it is only
    /// ever shown, never interpreted.
    pub async fn listen_for_shortcut(
        &self,
        preferred: &str,
        commands: mpsc::Sender<Command>,
    ) -> Result<String> {
        let portal = GlobalShortcuts::with_connection(self.connection.clone())
            .await
            .context("this desktop offers no global shortcuts")?;
        let mut pressed = portal.receive_activated().await?;
        let mut released = portal.receive_deactivated().await?;
        let session: Session<GlobalShortcuts> =
            portal.create_session(CreateSessionOptions::default()).await?;
        let shortcut = NewShortcut::new(SHORTCUT_ID, "Hold to ask Linux Buddy")
            .preferred_trigger(Some(preferred));
        let bound = portal
            .bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default())
            .await?
            .response()
            .context("the shortcut was not allowed")?;
        let description = bound
            .shortcuts()
            .iter()
            .find(|shortcut| shortcut.id() == SHORTCUT_ID)
            .map(|shortcut| shortcut.trigger_description().to_owned())
            .filter(|description| !description.is_empty())
            .context("GNOME assigned no key. Please set one in Settings, Apps, Linux Buddy.")?;

        tokio::spawn(async move {
            // The key stops working as soon as the session is dropped.
            let _session = session;
            loop {
                let command = tokio::select! {
                    Some(event) = pressed.next() => (event.shortcut_id() == SHORTCUT_ID)
                        .then_some(Command::StartListening),
                    Some(event) = released.next() => (event.shortcut_id() == SHORTCUT_ID)
                        .then_some(Command::StopListening),
                    else => break,
                };
                if let Some(command) = command
                    && commands.send(command).await.is_err()
                {
                    break;
                }
            }
        });
        Ok(description)
    }

    async fn state(&self) -> Result<OverlayState> {
        let json =
            self.overlay.get_state().await.context("the Linux Buddy extension does not answer")?;
        serde_json::from_str(&json).context("the Linux Buddy extension has a different version")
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
        .context(
            "GNOME did not allow the screenshot. Please allow it in the Linux Buddy window.",
        )?;
    let path = url::Url::parse(&answer.uri().to_string())
        .ok()
        .and_then(|url| url.to_file_path().ok())
        .context("the desktop returned no screenshot file")?;
    let bytes = tokio::fs::read(&path).await.context("could not read the screenshot");
    // Never leave a picture of the screen behind, even if it could not be read.
    tokio::fs::remove_file(&path).await.context("could not delete the screenshot after use")?;
    bytes
}

#[async_trait]
impl Desktop for Gnome {
    async fn capture(&self) -> Result<Vec<Screen>> {
        let state = self.state().await?;
        // A task of its own, so that the file is deleted even if the question is cancelled.
        let bytes = tokio::spawn(take_screenshot(self.connection.clone())).await??;
        tokio::task::spawn_blocking(move || {
            let picture = image::load_from_memory(&bytes).context("the screenshot is damaged")?;
            split_by_monitor(&picture, &state.monitors, state.pointer_monitor)
        })
        .await?
    }

    async fn show(&self, phase: Phase) -> Result<()> {
        Ok(self.overlay.set_phase(phase.name()).await?)
    }

    async fn point(&self, target: &Target) -> Result<()> {
        Ok(self.overlay.point_at(target.monitor, target.x, target.y, &target.label).await?)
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
                &drawing.label,
            )
            .await?)
    }
}
