"""Opens the tryout page in the browser. It needs a server, because browsers load no modules from files."""

import webbrowser
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
FOLDERS = {"extension": HERE.parents[1] / "extension", "tryout": HERE}


class Handler(SimpleHTTPRequestHandler):
    def translate_path(self, path):
        """Serves only the page and the extension."""
        _, folder, name = (path.split("?")[0] + "//").split("/")[:3]
        return str(FOLDERS.get(folder, HERE / "missing") / (Path(name).name or "index.html"))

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
