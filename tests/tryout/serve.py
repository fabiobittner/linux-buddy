"""Opens the tryout page in the browser. It needs a server, because browsers load no
modules from files."""

import re
import subprocess
import webbrowser
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
# Asks GNOME for the accent color. Browsers don't all pass it on to pages.
ASK_FOR_ACCENT = [
    *("gdbus", "call", "--session", "--dest", "org.freedesktop.portal.Desktop"),
    *("--object-path", "/org/freedesktop/portal/desktop"),
    *(
        "--method",
        "org.freedesktop.portal.Settings.ReadOne",
        "org.freedesktop.appearance",
        "accent-color",
    ),
]
FOLDERS = {"extension": HERE.parents[1] / "extension", "tryout": HERE}


def accent():
    """The accent color of the desktop, like `#3584e4`. Empty if there is none."""
    try:
        answer = subprocess.run(
            ASK_FOR_ACCENT, capture_output=True, text=True, timeout=2, check=False
        ).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""
    shares = [float(share) for share in re.findall(r"[-+.\de]+", answer)]
    if len(shares) != 3 or not all(0 <= share <= 1 for share in shares):
        return ""
    return "#" + "".join(f"{round(share * 255):02x}" for share in shares)


class Handler(SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/accent":
            super().do_GET()
            return
        color = accent().encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(color)))
        self.end_headers()
        self.wfile.write(color)

    def translate_path(self, path):
        """Serves only the page and the extension."""
        _, folder, name = (path.split("?")[0] + "//").split("/")[:3]
        return str(
            FOLDERS.get(folder, HERE / "missing") / (Path(name).name or "index.html")
        )

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def log_message(self, *_):
        pass


with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
    address = f"http://127.0.0.1:{server.server_port}/tryout/"
    print(f"{address}  (stop with Ctrl+C)", flush=True)
    webbrowser.open(address)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
