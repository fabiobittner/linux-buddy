"""Runs Linux Buddy from the repository on a small GNOME desktop in a window.

Builds and restarts it after every change, the extension included. It has copies of your
settings and history, and uses your microphone, loudspeaker and Claude key.
"""

import os
import shutil
import signal
import sys
from pathlib import Path

from repository import PROGRAM, ROOT, Buddy, add_loader, environment_of, say

sys.path.insert(0, str(ROOT / "tests/automatic"))
from desktop import APP_ID, Desktop

SIZE = os.environ.get("BUDDY_WINDOW_SIZE", "1600x1000")
RUNTIME = os.environ["XDG_RUNTIME_DIR"]


class Window(Desktop):
    def __init__(self, tools):
        super().__init__(tools, None)
        self.output = self.folder / "output"

    def start_sound(self):
        """Uses the sound of the real desktop."""
        self.environment["PIPEWIRE_RUNTIME_DIR"] = RUNTIME
        self.environment["PULSE_SERVER"] = f"unix:{RUNTIME}/pulse/native"

    def add_sound_devices(self):
        pass

    def start_shell(self):
        self._install()
        parent = Path(RUNTIME) / os.environ["WAYLAND_DISPLAY"]
        self.shell = self.start(
            "gnome-shell",
            [
                *("gnome-shell", "--devkit", "--wayland", "--unsafe-mode"),
                *("--wayland-display", "linux-buddy"),
                *("--devkit-args", f"--monitor-size={SIZE}"),
            ],
            {"WAYLAND_DISPLAY": str(parent)},
        )
        self.environment["WAYLAND_DISPLAY"] = "linux-buddy"

    def _install(self):
        """Puts into the home folder what the package would install."""
        share = self.home / ".local/share"
        add_loader(share, ROOT / "extension")
        icons = share / "icons/hicolor/scalable/apps"
        apps = share / "applications"
        for folder in (icons, apps):
            folder.mkdir(parents=True)
        shutil.copy(ROOT / f"data/{APP_ID}.svg", icons)
        entry = (ROOT / f"data/{APP_ID}.desktop").read_text()
        entry = entry.replace("Exec=linux-buddy", f"Exec={PROGRAM}")
        (apps / f"{APP_ID}.desktop").write_text(entry)

        real = Path.home()
        data = Path(os.environ.get("XDG_DATA_HOME") or real / ".local/share")
        config = Path(os.environ.get("XDG_CONFIG_HOME") or real / ".config")
        if (data / "linux-buddy/models").is_dir():
            (self.data / "models").symlink_to(data / "linux-buddy/models")
        for source, target in (
            (config / "linux-buddy/config.toml", self.config),
            (data / "linux-buddy/history.json", self.data / "history.json"),
            (data / "linux-buddy/usage.toml", self.data / "usage.toml"),
        ):
            if source.exists():
                shutil.copy(source, target)


def main():
    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, signal.default_int_handler)
    tools = {
        name: os.environ[f"BUDDY_TEST_{name.upper()}"]
        for name in ("data_dirs", "portals", "portal", "portal_gnome", "bus_config")
    }
    # The apps of the real desktop, to have something to ask about.
    tools["data_dirs"] += ":" + os.environ.get("XDG_DATA_DIRS", "")
    say("Opening the window…")
    desktop = Window(tools)
    with desktop:
        buddy = Buddy(
            desktop.environment["XDG_RUNTIME_DIR"],
            environment_of()
            | desktop.environment
            | {"LINUX_BUDDY_KEYRING_BUS": os.environ["DBUS_SESSION_BUS_ADDRESS"]},
        )
        try:
            buddy.follow(goes_on=lambda: desktop.shell.poll() is None)
        except KeyboardInterrupt:
            pass
        finally:
            if desktop.shell.poll() is None:
                buddy.stop_app()
            say("Closed.")


if __name__ == "__main__":
    main()
