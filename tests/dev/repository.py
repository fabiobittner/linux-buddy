"""Keeps a running Linux Buddy at the state of the repository."""

import os
import shutil
import subprocess
import time
from pathlib import Path

APP_ID = "org.linuxbuddy.App"
CLIENT = "org.linuxbuddy.Core"
EXTENSION = "linux-buddy@linuxbuddy.org"
ROOT = Path(__file__).parents[2]
LOADER = Path(__file__).with_name("loader.js")
SOURCES = ("Cargo.toml", "Cargo.lock", "data", "extension", "src")
PROGRAM = ROOT / "target/debug/linux-buddy"
EXTENSIONS = Path("gnome-shell/extensions")


def say(text):
    print(f"\033[1m{text}\033[0m", flush=True)


def add_loader(data_home, installed):
    """Lets GNOME load the loader instead of the installed extension, from the next
    login on. Returns whether anything changed."""
    folder = data_home / EXTENSIONS / EXTENSION
    code, metadata = folder / "extension.js", folder / "metadata.json"
    target = installed / "metadata.json"
    if (
        code.exists()
        and code.read_bytes() == LOADER.read_bytes()
        and metadata.is_symlink()
        and metadata.readlink() == target
    ):
        return False
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(LOADER, code)
    # A link, so that an update also brings the new list of GNOME versions.
    metadata.unlink(missing_ok=True)
    metadata.symlink_to(target)
    return True


class Buddy:
    def __init__(self, runtime, environment):
        """`environment` is that of the desktop, and `runtime` its XDG_RUNTIME_DIR."""
        self.folder = Path(runtime) / "linux-buddy-dev"
        self.environment = environment
        self.app = None
        self.seen = None

    def is_loader_active(self):
        return (self.folder / "loaded").exists()

    def follow(self, goes_on=lambda: True):
        """Builds and restarts after every change, until `goes_on` says no."""
        while goes_on():
            if (now := self._stamps()) != self.seen:
                # Git and editors may still be writing.
                time.sleep(0.3)
                if now == self._stamps():
                    self.seen = now
                    self._update()
            elif self.app and self.app.poll() is not None:
                say(f"Linux Buddy has ended with {self.app.returncode}.")
                say("It starts again after the next change.")
                self.app = None
            time.sleep(0.5)

    def _stamps(self):
        stamps = {}
        for source in SOURCES:
            path = ROOT / source
            for file in [path, *path.rglob("*")]:
                try:
                    stamps[file] = file.stat().st_mtime_ns
                except FileNotFoundError:
                    continue
        return stamps

    def _update(self):
        say("Building…")
        if subprocess.run(
            ["cargo", "build", "--locked"], cwd=ROOT, check=False
        ).returncode:
            say("That did not work. The last version stays until the next change.")
            return
        self.stop_app()
        self._show_extension()
        self.app = subprocess.Popen(
            [PROGRAM, "--background"],
            env=self.environment,
            stdin=subprocess.DEVNULL,
            # Ctrl+C is for this script, which then closes the app properly.
            start_new_session=True,
        )
        say("Linux Buddy runs from the repository. Press Ctrl+C to stop.")

    def _show_extension(self):
        # GNOME remembers code by its path, so every version needs a new one.
        copy = self.folder / str(time.time_ns())
        shutil.copytree(ROOT / "extension", copy)
        draft = self.folder / "draft"
        draft.write_text(str(copy))
        draft.replace(self.folder / "wanted")
        self._wait_for_extension(str(copy))
        for old in self.folder.iterdir():
            if old.is_dir() and old != copy:
                shutil.rmtree(old)

    def show_installed_extension(self):
        (self.folder / "wanted").unlink(missing_ok=True)
        self._wait_for_extension(None)
        for old in self.folder.iterdir():
            if old.is_dir():
                shutil.rmtree(old)

    def _wait_for_extension(self, path):
        end = time.monotonic() + 5
        while time.monotonic() < end:
            loaded, *problem = (self.folder / "loaded").read_text().split("\n")
            if loaded == path or (not path and Path(loaded).parent != self.folder):
                if problem:
                    say("The extension has a mistake:")
                    print("\n".join(problem), flush=True)
                return
            time.sleep(0.05)
        say("GNOME did not load the extension. Is the screen locked?")

    def is_running(self):
        """Whether any Linux Buddy runs on this desktop."""
        answer = subprocess.run(
            [
                *("gdbus", "call", "--session", "--dest", "org.freedesktop.DBus"),
                *("--object-path", "/org/freedesktop/DBus"),
                *("--method", "org.freedesktop.DBus.NameHasOwner", CLIENT),
            ],
            check=False,
            env=self.environment,
            capture_output=True,
            text=True,
        )
        return "true" in answer.stdout

    def stop_app(self):
        """Ends the app from the repository, or asks the installed one to quit."""
        if self.app:
            self.app.terminate()
            self.app.wait()
            self.app = None
        elif self.is_running():
            subprocess.run(
                [PROGRAM, "quit"], check=False, env=self.environment, timeout=20
            )
        end = time.monotonic() + 5
        while self.is_running() and time.monotonic() < end:
            time.sleep(0.1)


def environment_of(**more):
    return os.environ | {"RUST_LOG": "warn,linux_buddy=debug"} | more
