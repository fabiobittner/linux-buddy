//! Starts Linux Buddy at login, with an entry in `~/.config/autostart`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::APP_ID;

const PROGRAM: &str = "linux-buddy";

pub fn autostart_file() -> PathBuf {
    gtk::glib::user_config_dir().join(format!("autostart/{APP_ID}.desktop"))
}

pub fn set(file: &Path, is_on: bool) -> Result<()> {
    if !is_on {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).context("could not switch off the start at login")
            }
            _ => Ok(()),
        };
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = stable_program(std::env::split_paths(&path))
        .map_or_else(std::env::current_exe, Ok)
        .context("could not find the Linux Buddy program")?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, entry(&program)).context("could not switch on the start at login")
}

/// Nix gives every version a folder of its own and removes old ones. A profile keeps its place.
fn stable_program(mut folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    folders.find_map(|folder| {
        let program = folder.join(PROGRAM);
        (folder.is_absolute() && !folder.starts_with("/nix/store") && program.is_file())
            .then_some(program)
    })
}

fn entry(program: &Path) -> String {
    let program = program.to_string_lossy();
    // The rules for desktop entries: escape these inside quotes, and double every percent sign.
    let mut quoted = String::new();
    for character in program.chars() {
        match character {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', '\\', character]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(character),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Linux Buddy\nIcon={APP_ID}\n\
         Exec=\"{quoted}\" --background\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_on_and_off_again() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("autostart/app.desktop");
        set(&file, true).unwrap();
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("--background")
        );
        set(&file, false).unwrap();
        assert!(!file.exists());
        set(&file, false).unwrap();
    }

    #[test]
    fn prefers_a_place_that_survives_an_update() {
        let profile = tempfile::tempdir().unwrap();
        std::fs::write(profile.path().join(PROGRAM), "").unwrap();
        let folders = [
            "/nix/store/abc/bin".into(),
            "relative".into(),
            profile.path().to_path_buf(),
        ];
        assert_eq!(
            stable_program(folders.into_iter()),
            Some(profile.path().join(PROGRAM))
        );
    }

    #[test]
    fn quotes_unusual_paths() {
        assert!(entry(Path::new("/a b/100%")).contains("Exec=\"/a b/100%%\" --background\n"));
    }
}
