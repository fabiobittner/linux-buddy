//! Takes over what the app stored while it was called Linux Buddy, up to version 0.5.
//!
//! The keys in the keyring move when they are first needed, see [`crate::secrets`].

use std::path::Path;

use anyhow::{Context, Result};
use gtk::{gio, glib, prelude::*};

use crate::autostart;

/// The app id of that time.
pub const APP_ID: &str = "org.linuxbuddy.App";
const FOLDER: &str = "linux-buddy";

/// Whether the app still runs under its old name, which an update alone does not change.
pub fn is_running(bus: Option<&gio::DBusConnection>) -> bool {
    let Some(bus) = bus else { return false };
    bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(APP_ID,).to_variant()),
        glib::VariantTy::new("(b)").ok(),
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
    )
    .is_ok_and(|answer| answer.get() == Some((true,)))
}

/// Moves the settings, the history, the usage and the speech models, and renews the start at login.
/// `config` and `data` are the folders of the user, for example `~/.config` and `~/.local/share`.
pub fn take_over(config: &Path, data: &Path) -> Result<()> {
    for parent in [config, data] {
        move_folder(&parent.join(FOLDER), &parent.join(crate::FOLDER))?;
    }
    let entry = config.join(format!("autostart/{APP_ID}.desktop"));
    if entry.exists() {
        let new = config.join(format!("autostart/{}.desktop", crate::APP_ID));
        autostart::set(&new, true)?;
        autostart::set(&entry, false)?;
    }
    Ok(())
}

/// Never touches a folder that is already there.
fn move_folder(old: &Path, new: &Path) -> Result<()> {
    if !old.is_dir() || new.exists() {
        return Ok(());
    }
    std::fs::rename(old, new)
        .with_context(|| format!("could not rename {} to {}", old.display(), new.display()))?;
    tracing::info!("renamed {} to {}", old.display(), new.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn keeps_everything_from_before_the_new_name() {
        let home = tempfile::tempdir().unwrap();
        let (config, data) = (home.path().join("config"), home.path().join("data"));
        let autostart = config.join("autostart");
        write(&config.join("linux-buddy/config.toml"), "offline_voice = 2");
        write(&data.join("linux-buddy/history.json"), "[]");
        write(&autostart.join("org.linuxbuddy.App.desktop"), "old");

        take_over(&config, &data).unwrap();

        let settings = std::fs::read_to_string(config.join("cresco/config.toml")).unwrap();
        assert_eq!(settings, "offline_voice = 2");
        assert!(data.join("cresco/history.json").exists());
        assert!(!config.join("linux-buddy").exists());
        assert!(!data.join("linux-buddy").exists());
        assert!(
            autostart
                .join(format!("{}.desktop", crate::APP_ID))
                .exists()
        );
        assert!(!autostart.join("org.linuxbuddy.App.desktop").exists());
    }

    #[test]
    fn does_not_overwrite_newer_files() {
        let home = tempfile::tempdir().unwrap();
        write(&home.path().join("linux-buddy/config.toml"), "old");
        write(&home.path().join("cresco/config.toml"), "new");
        take_over(home.path(), home.path()).unwrap();
        let settings = std::fs::read_to_string(home.path().join("cresco/config.toml")).unwrap();
        assert_eq!(settings, "new");
        assert!(home.path().join("linux-buddy/config.toml").exists());
    }

    #[test]
    fn does_nothing_for_a_new_user() {
        let home = tempfile::tempdir().unwrap();
        take_over(home.path(), home.path()).unwrap();
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
    }
}
