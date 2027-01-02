"""Runs Linux Buddy from the repository, in place of the installed one.

Builds and restarts it after every change. The extension changes without a logout,
because a small loader takes its place in GNOME. That needs one logout, the first time.
"""

import argparse
import os
import shutil
import signal
import subprocess
import sys
import tomllib
from pathlib import Path

from repository import EXTENSION, EXTENSIONS, Buddy, add_loader, environment_of, say

HOME = Path.home()
DATA_HOME = Path(os.environ.get("XDG_DATA_HOME") or HOME / ".local/share")
CONFIG_HOME = Path(os.environ.get("XDG_CONFIG_HOME") or HOME / ".config")
SETTINGS = CONFIG_HOME / "linux-buddy/config.toml"


def find_installed():
    """The extension in a place that survives updates, unlike those in /nix/store."""
    folders = os.environ.get("XDG_DATA_DIRS", "/usr/local/share:/usr/share").split(":")
    for folder in folders:
        path = Path(folder) / EXTENSIONS / EXTENSION
        if not folder.startswith("/nix/store") and path.is_dir():
            return path
    sys.exit("Please install Linux Buddy first. GNOME needs its desktop file.")


def is_loader(folder):
    code = folder / "extension.js"
    return code.exists() and "class Loader extends" in code.read_text()


def names(settings, prefix=""):
    for name, value in settings.items():
        yield prefix + name
        if isinstance(value, dict):
            yield from names(value, f"{prefix}{name}.")


def read_settings():
    return SETTINGS.read_text() if SETTINGS.exists() else ""


def keep_settings_readable(before):
    """The installed version refuses a file with settings that it does not know."""
    after = read_settings()
    new = set(names(tomllib.loads(after))) - set(names(tomllib.loads(before)))
    if new:
        SETTINGS.write_text(before)
        say(f"Your settings are as before again, because of the new {', '.join(new)}.")


def start_installed():
    program = next(
        path
        for folder in os.get_exec_path()
        if not folder.startswith("/nix/store")
        and (path := Path(folder) / "linux-buddy").exists()
    )
    # Outlives this terminal, and gets nothing from the development shell.
    command = ["systemd-run", "--user", "--collect", "--quiet", program, "--background"]
    if subprocess.run(command, check=False).returncode:
        say("Please start the installed Linux Buddy yourself.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--remove", action="store_true", help="remove the loader from GNOME"
    )
    options = parser.parse_args()
    folder = DATA_HOME / EXTENSIONS / EXTENSION
    if (folder.exists() or folder.is_symlink()) and not is_loader(folder):
        sys.exit(f"{folder} is not from `just dev`. Please move it away first.")
    if options.remove:
        shutil.rmtree(folder, ignore_errors=True)
        say("Removed. From the next login on, GNOME loads the installed extension.")
        return
    buddy = Buddy(os.environ["XDG_RUNTIME_DIR"], environment_of())
    if add_loader(DATA_HOME, find_installed()) or not buddy.is_loader_active():
        say("Please log out and in again once, then run `just dev` again.")
        say("Until then, `just dev-window` shows the repository in a window.")
        return

    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, signal.default_int_handler)
    was_running = buddy.is_running()
    settings = read_settings()
    try:
        buddy.follow()
    except KeyboardInterrupt:
        say("Going back to the installed Linux Buddy…")
    finally:
        buddy.stop_app()
        buddy.show_installed_extension()
        keep_settings_readable(settings)
        if was_running:
            start_installed()


if __name__ == "__main__":
    main()
