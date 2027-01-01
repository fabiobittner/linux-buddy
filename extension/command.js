// A command that the user has to type. It stays on the screen, close to where
// they type, until it is done.
import Clutter from "gi://Clutter";
import GLib from "gi://GLib";
import Pango from "gi://Pango";
import St from "gi://St";

import * as Main from "resource:///org/gnome/shell/ui/main.js";

import { makeMovable } from "./movable.js";

const MAX_WIDTH_SHARE = 0.6;
const MARGIN = 16;
// Room for the lines that a long command needs in the terminal, and for what
// the shell suggests there.
const GAP_ABOVE = 70;
const GAP_BELOW = 110;
// Spoken sentences appear there.
const CAPTION_HEIGHT = 130;
const COPIED_MS = 2000;
// A forgotten card goes away by itself. A guide waits for five minutes at most.
const FORGOTTEN_SECONDS = 600;
const PANE =
  "background-color: rgba(30, 30, 36, 0.96); color: white; " +
  "border: 1px solid rgba(255, 255, 255, 0.3); border-radius: 14px; " +
  "padding: 10px 10px 10px 16px; spacing: 10px;";
const BUTTON =
  "color: white; background-color: rgba(255, 255, 255, 0.16); " +
  "border-radius: 99px;";

/**
 * The upper edge of a card with this height. `line` is the line that the user
 * types in, or null.
 */
function findPlace(height, area, line, scale) {
  const lowest = area.y + area.height - CAPTION_HEIGHT * scale - height;
  const highest = area.y + MARGIN * scale;
  if (!line) return Math.round(Math.max(highest, lowest));
  const above = Math.min(line.y - GAP_ABOVE * scale - height, lowest);
  const below = line.y + line.height + GAP_BELOW * scale;
  // A long command grows downwards in a terminal, so above is better.
  if (above >= highest) return Math.round(above);
  return Math.round(Math.max(highest, Math.min(below, lowest)));
}

export class CommandCard {
  constructor(scale) {
    this._scale = scale;
    this._actor = null;
    this._cursor = null;
    // Only apps that support GNOME's text input tell where their text cursor
    // is.
    Main.inputMethod.connectObject(
      "cursor-location-changed",
      (_method, rect) => {
        this._cursor = {
          window: global.display.focus_window,
          x: rect.origin.x,
          y: rect.origin.y,
          height: rect.size.height,
        };
        this._keepClear();
      },
      this,
    );
  }

  get isVisible() {
    return this._actor !== null;
  }

  /** `target` is the spot that the arrow points to, or null. */
  show(command, target) {
    this.hide();
    this._target = target;
    this._isMoved = false;
    const actor = new St.BoxLayout({
      accessible_name: "Command to type",
      style: PANE,
    });
    this._actor = actor;
    const label = new St.Label({
      reactive: true,
      y_align: Clutter.ActorAlign.CENTER,
      x_expand: true,
      style: "font-family: monospace; font-size: 17px;",
    });
    // No hyphens where a long word is split, and no two characters drawn as
    // one: what the user sees is what they have to type.
    const text = GLib.markup_escape_text(command, -1);
    label.clutter_text.set_markup(
      '<span insert_hyphens="false" font_features="liga=0,calt=0">' +
        `${text}</span>`,
    );
    label.clutter_text.set({
      line_wrap: true,
      line_wrap_mode: Pango.WrapMode.WORD_CHAR,
      ellipsize: Pango.EllipsizeMode.NONE,
    });
    const close = new St.Button({
      accessible_name: "Close",
      y_align: Clutter.ActorAlign.CENTER,
      style: `${BUTTON} padding: 6px;`,
      child: new St.Icon({ icon_name: "window-close-symbolic", icon_size: 14 }),
    });
    close.connect("clicked", () => this.hide());
    actor.add_child(label);
    // Some terminals run each pasted line at once, before the user has pressed
    // Enter.
    if (!command.includes("\n")) actor.add_child(this._copyButton(command));
    actor.add_child(close);

    // Top chrome gets clicks, without taking the keyboard from the app.
    Main.layoutManager.addTopChrome(actor);
    const monitor = this._monitor();
    const width = Math.ceil(
      Math.min(
        actor.get_preferred_width(-1)[1],
        monitor.width * MAX_WIDTH_SHARE,
      ),
    );
    actor.width = width;
    // The theme only knows the height once the text has its width.
    actor.height = Math.ceil(actor.get_preferred_height(width)[1]);
    this._place(monitor);
    // Not the whole card, which would take the clicks on its buttons.
    makeMovable(label, actor, 2 * MARGIN * this._scale, () => {
      this._isMoved = true;
    });
    this._forgetTimer = GLib.timeout_add_seconds(
      GLib.PRIORITY_DEFAULT,
      FORGOTTEN_SECONDS,
      () => {
        this._forgetTimer = 0;
        this.hide();
        return GLib.SOURCE_REMOVE;
      },
    );
  }

  hide() {
    for (const timer of ["_forgetTimer", "_copiedTimer"]) {
      if (this[timer]) GLib.source_remove(this[timer]);
      this[timer] = 0;
    }
    this._actor?.destroy();
    this._actor = null;
  }

  _copyButton(command) {
    const button = new St.Button({
      label: "Copy",
      accessible_name: "Copy the command",
      y_align: Clutter.ActorAlign.CENTER,
      style: `${BUTTON} font-size: 14px; font-weight: 600; padding: 5px 14px;`,
    });
    button.connect("clicked", () => this._copy(command, button));
    return button;
  }

  _copy(command, button) {
    St.Clipboard.get_default().set_text(St.ClipboardType.CLIPBOARD, command);
    // The card must not change its size under the mouse.
    const { width } = button;
    button.width = width;
    button.label = "✓";
    if (this._copiedTimer) GLib.source_remove(this._copiedTimer);
    this._copiedTimer = GLib.timeout_add(
      GLib.PRIORITY_DEFAULT,
      COPIED_MS,
      () => {
        this._copiedTimer = 0;
        button.label = "Copy";
        return GLib.SOURCE_REMOVE;
      },
    );
  }

  /** The line that the user types in, as far as it is known. */
  _line() {
    const window = global.display.focus_window;
    if (
      this._cursor &&
      this._cursor.window === window &&
      Main.inputMethod.currentFocus
    )
      return this._cursor;
    return this._target
      ? { x: this._target.x, y: this._target.y, height: 0 }
      : null;
  }

  _monitor() {
    const line = this._line();
    return (
      Main.layoutManager.monitors.find(
        ({ x, y, width, height }) =>
          line &&
          line.x >= x &&
          line.x < x + width &&
          line.y >= y &&
          line.y < y + height,
      ) ?? Main.layoutManager.currentMonitor
    );
  }

  _place(monitor = this._monitor()) {
    const area = Main.layoutManager.getWorkAreaForMonitor(monitor.index);
    const frame = global.display.focus_window?.get_frame_rect();
    const isHere =
      frame && global.display.focus_window.get_monitor() === monitor.index;
    const middle = isHere ? frame.x + frame.width / 2 : area.x + area.width / 2;
    const left = Math.max(
      area.x,
      Math.min(
        middle - this._actor.width / 2,
        area.x + area.width - this._actor.width,
      ),
    );
    this._actor.set_position(
      Math.round(left),
      findPlace(this._actor.height, area, this._line(), this._scale),
    );
  }

  /**
   * Moves out of the way only if it covers the line, because a card that
   * follows each key is hard to read.
   */
  _keepClear() {
    if (
      !this._actor ||
      this._isMoved ||
      this._cursor.window !== global.display.focus_window
    )
      return;
    const { x, y, height } = this._cursor;
    const { x: left, y: top, width, height: cardHeight } = this._actor;
    if (
      x >= left &&
      x < left + width &&
      y + height > top &&
      y < top + cardHeight
    )
      this._place();
  }

  destroy() {
    Main.inputMethod.disconnectObject(this);
    this.hide();
  }
}
