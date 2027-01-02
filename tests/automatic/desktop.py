"""A complete GNOME desktop that nobody sees, with its own loudspeaker, microphone,
mouse and keyboard.

It has its own message bus, sound server and home folder. Nothing in it can reach the
real desktop, except that Cresco may read its Claude key from the real keyring.
"""

import ctypes
import json
import os
import shutil
import signal
import subprocess
import tempfile
import time
from pathlib import Path

from jeepney import DBusAddress, MessageType, new_method_call
from jeepney.io.blocking import open_dbus_connection

APP_ID = "io.github.fabiobittner.Cresco"
EXTENSION = "cresco@fabiobittner.github.io"
SCREEN = "1920x1200"
HERE = Path(__file__).parent
SHORTCUTS = f"""
[org/gnome/settings-daemon/global-shortcuts/{APP_ID}]
shortcuts=[('talk', {{'shortcuts': <['<Control><Alt>space']>, \
'description': <'Hold to ask Cresco'>}}), \
('dictate', {{'shortcuts': <['<Control><Alt>v']>, \
'description': <'Hold to dictate'>}}), \
('type', {{'shortcuts': <['<Control><Alt>a']>, 'description': <'Type a question'>}})]

[org/gnome/settings-daemon/global-shortcuts]
applications=['{APP_ID}']

[org/gnome/shell]
welcome-dialog-last-shown-version='99'
enabled-extensions=['{EXTENSION}']
"""
# The real loudspeakers, microphones and cameras stay out of it.
NO_HARDWARE = """
wireplumber.profiles = {
  main = {
    hardware.audio = disabled
    hardware.bluetooth = disabled
    hardware.video-capture = disabled
  }
}
"""
KEPT_VARIABLES = (
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_MESSAGES",
    "LOCALE_ARCHIVE",
    "TZDIR",
    "TZ",
    "USER",
    "LOGNAME",
    "SSL_CERT_FILE",
    "NIX_SSL_CERT_FILE",
    "FONTCONFIG_FILE",
    "LIBGL_DRIVERS_PATH",
    "LIBGL_ALWAYS_SOFTWARE",
    "__EGL_VENDOR_LIBRARY_DIRS",
    "GBM_BACKENDS_PATH",
    "GSK_RENDERER",
)
PR_SET_CHILD_SUBREAPER = 36


class Problem(Exception):
    """Something that keeps the test from going on."""


def wait_until(check, seconds, what):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if result := check():
            return result
        time.sleep(0.05)
    raise Problem(f"{what} did not happen within {seconds} seconds")


def stored(parent):
    """The folder of the app in `parent`. It has the former name until Cresco has
    started for the first time."""
    former = parent / "linux-buddy"
    new = parent / "cresco"
    return former if former.is_dir() and not new.exists() else new


class Desktop:
    def __init__(self, tools, output):
        """`tools` holds the paths that the Nix package fills in."""
        self.tools = tools
        self.output = output
        self.processes = []
        self.folder = Path(tempfile.mkdtemp(prefix="cresco-test-"))
        self.home = self.folder / "home"
        self.data = self.home / ".local/share/cresco"
        self.config = self.home / ".config/cresco/config.toml"
        self.bus = None

    def __enter__(self):
        # Programs that the message bus starts become ours, so that none of them stays
        # behind.
        ctypes.CDLL(None).prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0)
        try:
            self._start()
        except BaseException:
            self.stop()
            raise
        return self

    def __exit__(self, *_):
        self.stop()

    def _start(self):
        runtime = self.folder / "run"
        for path in (
            runtime,
            self.data,
            self.config.parent,
            self.home / ".config/glib-2.0/settings",
            self.home / ".config/wireplumber/wireplumber.conf.d",
            self.output,
        ):
            path.mkdir(parents=True, exist_ok=True)
        runtime.chmod(0o700)
        (self.home / ".config/glib-2.0/settings/keyfile").write_text(SHORTCUTS)
        (
            self.home / ".config/wireplumber/wireplumber.conf.d/no-hardware.conf"
        ).write_text(NO_HARDWARE)
        self.environment = {
            name: os.environ[name] for name in KEPT_VARIABLES if name in os.environ
        }
        self.environment |= {
            "HOME": str(self.home),
            "PATH": os.environ["PATH"],
            "XDG_RUNTIME_DIR": str(runtime),
            "XDG_CONFIG_HOME": str(self.home / ".config"),
            "XDG_DATA_HOME": str(self.home / ".local/share"),
            "XDG_CACHE_HOME": str(self.home / ".cache"),
            "XDG_STATE_HOME": str(self.home / ".local/state"),
            "XDG_DATA_DIRS": self.tools["data_dirs"],
            "XDG_CURRENT_DESKTOP": "GNOME",
            "XDG_SESSION_TYPE": "wayland",
            "GSETTINGS_BACKEND": "keyfile",
            "XDG_DESKTOP_PORTAL_DIR": self.tools["portals"],
            "NIX_XDG_DESKTOP_PORTAL_DIR": self.tools["portals"],
            # On NixOS, the bus for screen readers would start its registry through
            # systemd, which this desktop does not have.
            "ATSPI_DBUS_IMPLEMENTATION": "dbus-daemon",
        }
        # GNOME finds an empty system bus, so it cannot talk to the login, power or
        # network services.
        for name in ("SYSTEM", "SESSION"):
            self.environment[f"DBUS_{name}_BUS_ADDRESS"] = self._start_bus(name.lower())
        self.start_sound()
        self.start_shell()
        self.bus = open_dbus_connection(self.environment["DBUS_SESSION_BUS_ADDRESS"])
        wait_until(self._is_ready, 40, "The start of the invisible desktop")
        self.evaluate((HERE / "input.js").read_text())
        self.add_sound_devices()
        self.start("portal-gnome", [self.tools["portal_gnome"]])
        time.sleep(1)
        self.start("portal", [self.tools["portal"]])
        self.call(
            "org.freedesktop.impl.portal.PermissionStore",
            "/org/freedesktop/impl/portal/PermissionStore",
            "org.freedesktop.impl.portal.PermissionStore",
            "SetPermission",
            "sbssas",
            ("screenshot", True, "screenshot", APP_ID, ["yes"]),
        )

    def start_sound(self):
        self.start("pipewire", ["pipewire"])
        time.sleep(0.5)
        self.start("wireplumber", ["wireplumber"])

    def start_shell(self):
        self.start(
            "gnome-shell",
            [
                "gnome-shell",
                "--headless",
                "--wayland",
                "--unsafe-mode",
                "--virtual-monitor",
                SCREEN,
            ],
        )
        self.environment["WAYLAND_DISPLAY"] = "wayland-0"

    def add_sound_devices(self):
        for name, kind in (
            ("fake-mic", "Audio/Source/Virtual"),
            ("fake-speaker", "Audio/Sink"),
        ):
            self.run(
                [
                    "pw-cli",
                    "create-node",
                    "adapter",
                    (
                        f"{{ factory.name=support.null-audio-sink "
                        f"node.name={name} media.class={kind} "
                        "object.linger=true audio.position=[MONO] }"
                    ),
                ]
            )

    def _start_bus(self, name):
        address = f"unix:path={self.folder}/{name}-bus"
        self.start(
            f"{name}-bus",
            [
                "dbus-daemon",
                f"--config-file={self.tools['bus_config']}",
                f"--address={address}",
                "--nofork",
            ],
        )
        wait_until(
            (self.folder / f"{name}-bus").exists, 5, "The start of the message bus"
        )
        return address

    def _is_ready(self):
        try:
            return self.evaluate("Main.layoutManager._startingUp === false")
        except (Problem, OSError):
            return False

    def start(self, name, command, more=None):
        with open(self.folder / f"{name}.log", "a") as log:
            process = subprocess.Popen(
                command,
                env=self.environment | (more or {}),
                stdout=log,
                stderr=log,
                stdin=subprocess.DEVNULL,
                start_new_session=True,
            )
        self.processes.append(process)
        return process

    def run(self, command, more=None, seconds=30):
        return subprocess.run(
            command,
            check=False,
            env=self.environment | (more or {}),
            capture_output=True,
            text=True,
            timeout=seconds,
            stdin=subprocess.DEVNULL,
        )

    def call(self, name, path, interface, method, signature=None, body=()):
        address = DBusAddress(path, bus_name=name, interface=interface)
        reply = self.bus.send_and_get_reply(
            new_method_call(address, method, signature, body), timeout=30
        )
        if reply.header.message_type is MessageType.error:
            raise Problem(f"{method}: {reply.body}")
        return reply.body

    def evaluate(self, script):
        worked, result = self.call(
            "org.gnome.Shell",
            "/org/gnome/Shell",
            "org.gnome.Shell",
            "Eval",
            "s",
            (script,),
        )
        if not worked:
            raise Problem(f"GNOME Shell: {result}")
        return json.loads(result) if result else None

    def state(self):
        return self.evaluate("test.state()") or {}

    def picture(self, name):
        path = self.output / f"{name}.png"
        self.call(
            "org.gnome.Shell.Screenshot",
            "/org/gnome/Shell/Screenshot",
            "org.gnome.Shell.Screenshot",
            "Screenshot",
            "bbs",
            (True, False, str(path)),
        )
        return path

    def stop(self):
        if self.bus:
            self.bus.close()
        for sign in (signal.SIGTERM, signal.SIGKILL):
            for child in _descendants():
                try:
                    os.kill(child, sign)
                except ProcessLookupError:
                    pass
            end = time.monotonic() + 3
            while time.monotonic() < end:
                try:
                    if os.waitpid(-1, os.WNOHANG)[0] == 0:
                        time.sleep(0.05)
                except ChildProcessError:
                    break
        for name in ("gnome-shell", "app"):
            log = self.folder / f"{name}.log"
            if log.exists():
                shutil.copy(log, self.output / log.name)
        shutil.rmtree(self.folder, ignore_errors=True)


def _descendants():
    """All programs that this test started, directly or not."""
    parents = {}
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                fields = (entry / "stat").read_text().rsplit(")", 1)[1].split()
            except OSError:
                continue
            if fields[0] != "Z":
                parents[int(entry.name)] = int(fields[1])
    found, waiting = [], [os.getpid()]
    while waiting:
        parent = waiting.pop()
        children = [child for child, above in parents.items() if above == parent]
        found += children
        waiting += children
    return found
