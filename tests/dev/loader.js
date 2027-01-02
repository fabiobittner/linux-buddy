// Stands in for the extension while you develop it. GNOME reads the code of an
// extension only once per login. This one shows the installed extension, or the
// copy that `just dev` names, and changes between them without a logout.
import Gio from "gi://Gio";
import GLib from "gi://GLib";

import { Extension } from "resource:///org/gnome/shell/extensions/extension.js";

const FOLDER = `${GLib.get_user_runtime_dir()}/linux-buddy-dev`;
// Names the folder of the copy to show. Without it, that is the installed one.
const WANTED = `${FOLDER}/wanted`;
// Tells `just dev` which folder is shown, and what went wrong.
const LOADED = `${FOLDER}/loaded`;

const findInstalled = (uuid) =>
  GLib.get_system_data_dirs()
    .map((folder) => `${folder}/gnome-shell/extensions/${uuid}`)
    .find((path) => GLib.file_test(path, GLib.FileTest.IS_DIR));

const findWanted = (uuid) => {
  if (!GLib.file_test(WANTED, GLib.FileTest.EXISTS)) return findInstalled(uuid);
  const [, content] = GLib.file_get_contents(WANTED);
  return new TextDecoder().decode(content);
};

export default class Loader extends Extension {
  async enable() {
    this._isEnabled = true;
    GLib.mkdir_with_parents(FOLDER, 0o700);
    this._monitor = Gio.File.new_for_path(WANTED).monitor_file(
      Gio.FileMonitorFlags.WATCH_MOVES,
      null,
    );
    this._monitor.connect("changed", () => this._update());
    await this._update();
  }

  disable() {
    this._isEnabled = false;
    this._monitor.cancel();
    this._monitor = null;
    this._unload();
  }

  // One after the other, because loading takes a moment.
  _update() {
    this._turn = (this._turn ?? Promise.resolve()).then(() => this._load());
    return this._turn;
  }

  async _load() {
    const path = findWanted(this.uuid);
    if (!this._isEnabled || !path || path === this._path) return;
    let report = path;
    try {
      const { default: Shown } = await import(`file://${path}/extension.js`);
      if (!this._isEnabled) return;
      this._unload();
      this._path = path;
      const dir = Gio.File.new_for_path(path);
      this._shown = new Shown({ ...this.metadata, dir, path });
      this._shown.enable();
    } catch (error) {
      logError(error, "Linux Buddy");
      report += `\n${error}\n${error.stack}`;
    }
    GLib.file_set_contents(LOADED, report);
  }

  _unload() {
    const shown = this._shown;
    this._shown = null;
    this._path = null;
    try {
      shown?.disable();
    } catch (error) {
      logError(error, "Linux Buddy");
    }
  }
}
